import {copyFile, mkdir, rm} from 'node:fs/promises';
import {resolve} from 'node:path';

export type Grammar = {
  id: string;
  aliases: string[];
  injectionAliases: string[];
  injections: {id: string; required: boolean}[];
  file: string;
};

type Run = (command: string[], env: Record<string, string | undefined>) => Promise<void>;

// [spec:mw:req:bun-ink.grammar-modules]
export async function buildGrammars(repository: string, output: string, languages: string[],
  env: Record<string, string | undefined>, run: Run): Promise<void> {
  const directory = resolve(output, 'grammars');
  await rm(directory, {recursive: true, force: true});
  await mkdir(directory, {recursive: true});
  if (!languages.length) {
    await Bun.write(resolve(directory, 'manifest.json'), JSON.stringify({abi: 1, grammars: []}) + '\n');
    return;
  }
  // Grammar crates must take ntreesitter at the core's rev, or Cargo links a
  // second ntreesitter-provider whose descriptor type the core rejects.
  const rev = /^ntreesitter-catalog = \{ git = "[^"]*", rev = "([0-9a-f]{40})"/m
    .exec(await Bun.file(resolve(repository, 'Cargo.toml')).text())?.[1];
  if (!rev) throw new Error('Cargo.toml pins no ntreesitter-catalog rev');
  const project = resolve(repository, 'target/bun-grammar-project');
  await mkdir(resolve(project, 'src'), {recursive: true});
  const manifest = resolve(project, 'Cargo.toml');
  const feature = (language: string) => `lang-${language}`;
  const crate = (language: string) => `nts_lang_${language.replaceAll('-', '_')}`;
  await Bun.write(manifest, `[workspace]
[package]
name = "markdawn-grammar"
version = "0.1.0"
edition = "2024"
[lib]
crate-type = ["cdylib"]
[features]
${languages.map(language => `${feature(language)} = ["dep:nts-lang-${language}"]`).join('\n')}
[dependencies]
markdawn-wasm-provider = { path = ${JSON.stringify(resolve(repository, 'crates/markdawn-wasm-provider'))} }
${languages.map(language => `nts-lang-${language} = { git = "https://github.com/necessary-nu/ntreesitter", rev = "${rev}", optional = true }`).join('\n')}
[profile.release]
lto = true
codegen-units = 1
panic = "abort"
strip = false
[profile.release.build-override]
opt-level = 3
`);
  await copyFile(resolve(repository, 'Cargo.lock'), resolve(project, 'Cargo.lock'));
  await Bun.write(resolve(project, 'src/lib.rs'), languages.map(language =>
    `#[cfg(feature = "${feature(language)}")]\nmarkdawn_wasm_provider::export_provider!(nts_init_${language.replaceAll('-', '_')}, ${crate(language)}::DESCRIPTOR);`
  ).join('\n') + '\n');
  await Bun.write(resolve(project, 'src/main.rs'), `fn main() {
    println!("{}", markdawn_wasm_provider::manifest(&[
${languages.map(language => `#[cfg(feature = "${feature(language)}")] ${crate(language)}::DESCRIPTOR,`).join('\n')}
    ]));
}\n`);
  const native = Bun.spawn(['cargo', 'run', '--quiet', '--release', '--manifest-path', manifest,
    '--features', languages.map(feature).join(',')], {env, stdout: 'pipe', stderr: 'inherit'});
  const metadata = await new Response(native.stdout).text();
  if (await native.exited !== 0) throw new Error('Grammar metadata build failed');
  const grammars = JSON.parse(metadata) as Grammar[];
  for (const grammar of grammars) {
    for (const target of grammar.injections) {
      if (target.required && !grammars.some(candidate => candidate.id === target.id || candidate.injectionAliases.includes(target.id))) {
        throw new Error(`${grammar.id} requires the ${target.id} grammar; include it in --languages`);
      }
    }
  }
  const core = new WebAssembly.Module(await Bun.file(resolve(output, 'markdawn_wasm_bindgen_bg.wasm')).arrayBuffer());
  const hostSymbols = new Set(WebAssembly.Module.exports(core).map(value => value.name));
  const loaderSymbols = new Set(['memory', '__indirect_function_table', '__stack_pointer', '__memory_base', '__table_base']);
  const pluginEnv = {...env,
    CARGO_TARGET_DIR: resolve(repository, 'target/bun-grammar-modules'),
    CFLAGS_wasm32_unknown_unknown: `${env.CFLAGS_wasm32_unknown_unknown ?? ''} -fPIC`,
    RUSTFLAGS: `${env.RUSTFLAGS ?? ''} -C relocation-model=pic`,
  };
  for (const language of languages) {
    await run(['cargo', 'rustc', '--locked', '--manifest-path', manifest, '--lib', '--release',
      '--target', 'wasm32-unknown-unknown', '--features', feature(language), '--',
      '-C', 'link-arg=--shared', '-C', 'link-arg=--import-memory', '-C', 'link-arg=--import-table',
      '-C', 'link-arg=--unresolved-symbols=import-dynamic'], pluginEnv);
    const artifact = resolve(pluginEnv.CARGO_TARGET_DIR, 'wasm32-unknown-unknown/release/markdawn_grammar.wasm');
    const bytes = await Bun.file(artifact).arrayBuffer();
    const module = new WebAssembly.Module(bytes);
    const exports = WebAssembly.Module.exports(module);
    if (!WebAssembly.Module.customSections(module, 'dylink.0').length
      || exports.some(entry => entry.name.startsWith('ts_parser_') || entry.name === 'memory')
      || !exports.some(entry => entry.name === `nts_init_${language.replaceAll('-', '_')}`)) {
      throw new Error(`Invalid grammar side module: ${language}`);
    }
    for (const imported of WebAssembly.Module.imports(module)) {
      const provided = imported.module === 'env'
        ? loaderSymbols.has(imported.name) || hostSymbols.has(imported.name)
        : (imported.module === 'GOT.func' || imported.module === 'GOT.mem')
          && (hostSymbols.has(imported.name) || exports.some(value => value.name === imported.name));
      if (!provided) throw new Error(`Unresolved grammar import: ${language}: ${imported.module}.${imported.name}`);
    }
    await Bun.write(resolve(directory, `${language}.wasm`), bytes);
  }
  await Bun.write(resolve(directory, 'manifest.json'), JSON.stringify({abi: 1, grammars}, null, 2) + '\n');
}
