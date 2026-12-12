import {expect, test} from 'bun:test';
import {dirname, resolve} from 'node:path';

const root = resolve(import.meta.dir, '..');
type Fixture = {id: string; path: string};

async function fixtures(): Promise<Fixture[]> {
  const child = Bun.spawn(['cargo', 'metadata', '--locked', '--format-version', '1',
    '--manifest-path', resolve(root, '../../Cargo.toml'), '--features', 'highlight-all-languages',
    '--filter-platform', 'wasm32-unknown-unknown'], {stdout: 'pipe', stderr: 'pipe'});
  const [output, error, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  expect(code, error).toBe(0);
  const metadata = JSON.parse(output) as {packages: {name: string; manifest_path: string; features: Record<string, string[]>}[]};
  const catalog = metadata.packages.find(pkg => pkg.name === 'ntreesitter-catalog')!.features.all!;
  const info = await Bun.file(resolve(root, 'wasm/build-info.json')).json();
  if (info.selection === 'all') expect([...info.languages].sort()).toEqual([...catalog].sort());
  const selected: Fixture[] = [];
  for (const id of info.languages as string[]) {
    const pkg = metadata.packages.find(pkg => pkg.name === `nts-lang-${id}`)!;
    expect(pkg, `provider metadata for ${id}`).toBeDefined();
    const directory = resolve(dirname(pkg.manifest_path), 'fixtures');
    const files = [...new Bun.Glob('**/*').scanSync({cwd: directory, onlyFiles: true})]
      .map(path => resolve(directory, path)).sort((a, b) => Bun.file(a).size - Bun.file(b).size || a.localeCompare(b));
    let path: string | undefined;
    for (const candidate of files) {
      const source = (await Bun.file(candidate).text()).trim();
      if (source && !/^(404:? Not Found|Bad Gateway)$/.test(source)) { path = candidate; break; }
    }
    expect(path, `nonempty source fixture for ${id}`).toBeDefined();
    selected.push({id, path: path!});
  }
  return selected;
}

async function exercise(selected: Fixture[], together: boolean): Promise<void> {
  const child = Bun.spawn([process.execPath, '--eval', `
    import assert from 'node:assert/strict';
    globalThis.fetch = () => { throw new Error('Network access'); };
    const {AnsiParser, parseToAnsi, availableLanguages, loadLanguage, loadedLanguages} = await import(${JSON.stringify(resolve(root, 'dist/ansi.js'))});
    const fixtures = ${JSON.stringify(selected)};
    const manifest = await Bun.file(${JSON.stringify(resolve(root, 'wasm/grammars/manifest.json'))}).json();
    assert.deepEqual(loadedLanguages(), []);
    if (${together}) {
      for (const fixture of fixtures) assert.equal(loadLanguage(fixture.id), true, fixture.id);
      assert.deepEqual([...loadedLanguages()].sort(), [...availableLanguages()].sort());
    }
    for (const fixture of fixtures) {
      const code = await Bun.file(fixture.path).text();
      const fence = '~'.repeat(Math.max(3, ...[...code.matchAll(/~+/g)].map(match => match[0].length + 1)));
      const source = fence + fixture.id + '\\n' + code + '\\n' + fence;
      using parser = new AnsiParser();
      parser.setSource(source);
      const rendered = parser.renderAnsi();
      const diagnostics = parser.takeDiagnostics();
      assert.ok(loadedLanguages().includes(fixture.id), fixture.id + ': provider did not load');
      assert.deepEqual(diagnostics.filter(message => /Cannot load grammar|highlight.*fail|unknown language/i.test(message)), [], fixture.id);
      const plain = parseToAnsi(source, {highlight: false});
      assert.equal(Bun.stripANSI(rendered), Bun.stripANSI(plain), fixture.id + ': source changed');
      assert.notEqual(rendered, plain, fixture.id + ': fixture has no syntax highlighting; ' + diagnostics.join('; '));
      const before = [...loadedLanguages()];
      assert.equal(loadLanguage(fixture.id), true);
      for (const alias of manifest.grammars.find(entry => entry.id === fixture.id).aliases) {
        assert.equal(loadLanguage(alias), true, fixture.id + ': alias ' + alias);
      }
      assert.deepEqual(loadedLanguages(), before);
    }
    console.log('verified ' + fixtures.map(fixture => fixture.id).join(','));
  `], {stdout: 'pipe', stderr: 'pipe'});
  const [output, error, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  expect(code, `${error}\n${output}`).toBe(0);
}

// [spec:mw:req:bun-ink.modularity-acceptance/test]
test('every selected grammar loads alone and highlights an upstream fixture', async () => {
  for (const fixture of await fixtures()) await exercise([fixture], false);
}, 300_000);

// [spec:mw:req:bun-ink.modularity-acceptance/test]
test('all selected grammars coexist and highlight through one shared registry', async () => {
  await exercise(await fixtures(), true);
}, 300_000);
