import {existsSync} from 'node:fs';
import {mkdir, readdir, rm} from 'node:fs/promises';
import {homedir} from 'node:os';
import {dirname, resolve} from 'node:path';
import type {BunPlugin} from 'bun';
import {buildGrammars} from './grammars';

const packageRoot = resolve(import.meta.dir, '..');
const repository = resolve(packageRoot, '../..');
const defaults = ['rust', 'javascript', 'typescript', 'tsx', 'json', 'python', 'bash'];

async function catalogLanguages(): Promise<string[]> {
  const command = Bun.spawn(['cargo', 'metadata', '--locked', '--format-version', '1',
    '--manifest-path', resolve(repository, 'Cargo.toml'), '--no-default-features', '--features', 'highlight',
    '--filter-platform', 'wasm32-unknown-unknown'], {stdout: 'pipe', stderr: 'inherit'});
  const output = await new Response(command.stdout).text();
  if (await command.exited !== 0) throw new Error('Cannot read ntreesitter catalog');
  const metadata = JSON.parse(output) as {packages: {name: string; features: Record<string, string[]>}[]};
  const languages = metadata.packages.find(pkg => pkg.name === 'ntreesitter-catalog')?.features.all;
  if (!languages?.length) throw new Error('ntreesitter catalog has no language list');
  return languages;
}

async function run(command: string[], env: Record<string, string | undefined>) {
  const child = Bun.spawn(command, {cwd: packageRoot, env, stdout: 'inherit', stderr: 'inherit'});
  if (await child.exited !== 0) throw new Error(`Build failed: ${command[0]}`);
}

function compilerEnvironment(languages: string[]) {
  const env = {...process.env};
  env.CARGO_TARGET_DIR ??= resolve(repository, 'target/bun');
  if (languages.length && !env.CC_wasm32_unknown_unknown && !env.CC) {
    const candidates = [
      '/opt/homebrew/opt/llvm/bin/clang', '/opt/homebrew/opt/llvm@22/bin/clang',
      '/usr/local/opt/llvm/bin/clang', Bun.which('clang'),
    ];
    const clang = candidates.find(path => path && existsSync(path)
      && Bun.spawnSync([path, '--print-targets']).stdout.toString().includes('wasm32'));
    if (!clang) throw new Error('A Clang build with wasm32 support is required; set CC_wasm32_unknown_unknown and AR_wasm32_unknown_unknown');
    env.CC_wasm32_unknown_unknown = clang;
    const ar = resolve(dirname(clang), 'llvm-ar');
    if (!env.AR_wasm32_unknown_unknown && !env.AR && existsSync(ar)) env.AR_wasm32_unknown_unknown = ar;
  }
  return env;
}

// The glue finds its Wasm through `__dirname`, which bundling would fix to
// this checkout's wasm/, so dist imports the glue where it is installed.
const externalGlue: BunPlugin = {
  name: 'external-wasm-glue',
  setup(builder) {
    builder.onResolve({filter: /^\.\.\/wasm\/markdawn_wasm_bindgen\.js$/}, ({path}) => ({path, external: true}));
  },
};

// [spec:mw:req:bun-ink.package+1]
async function assertRelocatable(dist: string) {
  const roots = [repository, homedir()];
  for (const name of await readdir(dist)) {
    const text = await Bun.file(resolve(dist, name)).text();
    const root = roots.find(root => text.includes(root));
    if (root) throw new Error(`dist/${name} embeds the build path ${root}`);
    if (/\b(__dirname|__filename)\s*=\s*["'`]/.test(text)) throw new Error(`dist/${name} fixes __dirname at build time`);
    if (text.includes('__wbindgen_malloc')) throw new Error(`dist/${name} bundles the wasm-bindgen glue`);
  }
}

// [spec:mw:req:bun-ink.package+1]
export async function build(args = process.argv.slice(2)) {
  for (const arg of args) if (arg !== '--dev' && !arg.startsWith('--languages=')) throw new Error(`Unknown build option: ${arg}`);
  const selection = args.find(arg => arg.startsWith('--languages='))?.slice('--languages='.length);
  const languages = selection === 'all' ? await catalogLanguages()
    : selection === 'none' ? [] : selection === undefined ? defaults : [...new Set(selection.split(','))];
  const catalog = languages.every(language => defaults.includes(language)) ? defaults : await catalogLanguages();
  for (const language of languages) if (!/^[a-z0-9][a-z0-9-]*$/.test(language) || !catalog.includes(language)) throw new Error(`Unsupported grammar: ${language}`);
  const env = compilerEnvironment(['runtime']);
  const wasm = resolve(packageRoot, 'wasm');
  const command = ['wasm-pack', 'build', resolve(repository, 'crates/markdawn-wasm-bindgen'), '--target', 'nodejs',
    args.includes('--dev') ? '--dev' : '--release', '--no-opt', '--out-dir', wasm, '--no-default-features'];
  command.push('--features', 'dynamic-grammars');
  await run(command, env);
  // wasm-pack ignores its whole output directory, which makes npm pack drop
  // every Wasm file; this package's own .gitignore already keeps it out of git.
  await rm(resolve(wasm, '.gitignore'), {force: true});
  const gluePath = resolve(wasm, 'markdawn_wasm_bindgen.js');
  const glue = await Bun.file(gluePath).text();
  // `wasm` must be the instance's exports: 0.2.108 binds it directly, 0.2.130 by way of `wasmInstance`.
  if (!glue.includes('const wasm = new WebAssembly.Instance(')
    && !/\nlet wasmInstance = new WebAssembly\.Instance\([^\n]*\n(let|const) wasm = wasmInstance\.exports;\n/.test(glue)) {
    throw new Error('Unsupported wasm-bindgen Node glue');
  }
  await Bun.write(gluePath, glue + '\nmodule.exports.__pluginHost = wasm;\n');
  const declarationPath = resolve(wasm, 'markdawn_wasm_bindgen.d.ts');
  await Bun.write(declarationPath, await Bun.file(declarationPath).text() + '\nexport const __pluginHost: WebAssembly.Exports;\n');
  await buildGrammars(repository, wasm, languages, env, run);
  const metadataPath = resolve(wasm, 'package.json');
  const metadata = await Bun.file(metadataPath).json();
  await Bun.write(metadataPath, JSON.stringify({...metadata, type: 'commonjs'}, null, 2) + '\n');
  const lock = await Bun.file(resolve(repository, 'Cargo.lock')).text();
  const version = lock.match(/\[\[package\]\]\nname = "wasm-bindgen"\nversion = "([^"]+)"/)?.[1];
  if (!version) throw new Error('Cargo.lock does not identify wasm-bindgen');
  await Bun.write(resolve(wasm, 'build-info.json'), JSON.stringify({languages, wasmBindgen: version,
    selection: selection ?? 'default', profile: args.includes('--dev') ? 'dev' : 'release'}, null, 2) + '\n');
  await rm(resolve(packageRoot, 'dist'), {recursive: true, force: true});
  await mkdir(resolve(packageRoot, 'dist'), {recursive: true});
  const result = await Bun.build({entrypoints: [resolve(packageRoot, 'src/index.tsx'), resolve(packageRoot, 'src/ansi.ts')],
    outdir: resolve(packageRoot, 'dist'), target: 'bun', format: 'esm', splitting: true, packages: 'external',
    plugins: [externalGlue]});
  if (!result.success) throw new AggregateError(result.logs, 'JavaScript build failed');
  await run([process.execPath, 'x', '--no-install', 'tsc', '--project', 'tsconfig.build.json'], env);
  await assertRelocatable(resolve(packageRoot, 'dist'));
}

if (import.meta.main) await build();
