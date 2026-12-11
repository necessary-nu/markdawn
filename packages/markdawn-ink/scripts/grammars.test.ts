import {expect, test} from 'bun:test';
import {resolve} from 'node:path';
import type {Grammar} from './grammars';

const root = resolve(import.meta.dir, '..');

// [spec:mw:req:bun-ink.grammar-modules/test]
test('each selected grammar is a runtime-free side module', async () => {
  const manifest = await Bun.file(resolve(root, 'wasm/grammars/manifest.json')).json() as {grammars: Grammar[]};
  const info = await Bun.file(resolve(root, 'wasm/build-info.json')).json();
  expect(manifest.grammars.map(entry => entry.id)).toEqual(info.languages);
  const files = [...new Bun.Glob('*.wasm').scanSync(resolve(root, 'wasm/grammars'))].sort();
  expect(files).toEqual(info.languages.map((id: string) => `${id}.wasm`).sort());
  for (const entry of manifest.grammars) {
    const module = new WebAssembly.Module(await Bun.file(resolve(root, 'wasm/grammars', entry.file)).arrayBuffer());
    const exports = WebAssembly.Module.exports(module);
    expect(exports.some(value => value.name === `nts_init_${entry.id.replaceAll('-', '_')}`)).toBe(true);
    expect(exports.some(value => value.name.startsWith('ts_parser_') || value.kind === 'memory')).toBe(false);
    expect(WebAssembly.Module.imports(module).some(value => value.name === 'memory')).toBe(true);
    expect(WebAssembly.Module.customSections(module, 'dylink.0')).toHaveLength(1);
  }
  const dependencyTree = Bun.spawn(['cargo', 'tree', '--locked', '-p', 'markdawn-wasm-bindgen', '--no-default-features',
    '--features', 'dynamic-grammars', '--prefix', 'none'], {cwd: resolve(root, '../..'), stdout: 'pipe', stderr: 'pipe'});
  const output = await new Response(dependencyTree.stdout).text();
  const error = await new Response(dependencyTree.stderr).text();
  expect(await dependencyTree.exited, error).toBe(0);
  expect(output).not.toContain('nts-lang-');
});
