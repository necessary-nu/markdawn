import {test} from 'bun:test';
import {resolve} from 'node:path';

const root = resolve(import.meta.dir, '..');

async function isolated(body: string) {
  const child = Bun.spawn([process.execPath, '--eval', `
    import assert from 'node:assert/strict';
    globalThis.fetch = () => { throw new Error('Network access'); };
    const api = await import(${JSON.stringify(resolve(root, 'src/ansi.ts'))});
    const manifest = await Bun.file(${JSON.stringify(resolve(root, 'wasm/grammars/manifest.json'))}).json();
    ${body}
  `], {stdout: 'pipe', stderr: 'pipe'});
  const [code, out, error] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  if (code !== 0) throw new Error(error + out);
}

// [spec:mw:req:bun-ink.grammar-loading/test]
test('grammar loading is local, lazy, cached, aliased and visible to existing parsers', async () => {
  await isolated(String.raw`
    assert.deepEqual(api.loadedLanguages(), []);
    assert.deepEqual(api.availableLanguages(), manifest.grammars.map(entry => entry.id));
    api.parseToAnsi('**ordinary Markdown**');
    api.parseToAnsi('\`\`\`unknown-grammar\nhello\n\`\`\`');
    for (const language of api.availableLanguages()) api.parseToAnsi('\`\`\`' + language + '\nhello\n\`\`\`', {highlight: false});
    assert.deepEqual(api.loadedLanguages(), []);
    assert.equal(api.loadLanguage('unknown-grammar'), false);
    const entry = manifest.grammars[0];
    if (entry) {
      using parser = new api.AnsiParser({highlight: false});
      const source = '\`\`\`' + entry.id + '\nconst value = "hello";\n\`\`\`';
      parser.setSource(source);
      const before = parser.takeEvents();
      assert.equal(api.loadLanguage(entry.aliases[0] ?? entry.id), true);
      const loaded = api.loadedLanguages();
      assert.ok(loaded.includes(entry.id));
      assert.equal(new Set(loaded).size, loaded.length);
      api.loadLanguage(entry.id);
      assert.deepEqual(api.loadedLanguages(), loaded);
      parser.setOptions({highlight: true});
      assert.equal(parser.renderAnsi(), api.parseToAnsi(source));
      assert.deepEqual(parser.takeEvents().map(event => event.id), before.map(event => event.id));
      assert.deepEqual(api.loadedLanguages(), loaded);
    }
  `);
}, 30_000);

// [spec:mw:req:bun-ink.grammar-loading/test]
test('rendering loads only the requested grammar and its selected injection dependencies', async () => {
  await isolated(String.raw`
    const entry = manifest.grammars[0];
    if (entry) {
      const expected = new Set();
      const visit = entry => {
        if (expected.has(entry.id)) return;
        expected.add(entry.id);
        for (const target of entry.injections) {
          const dependency = manifest.grammars.find(value => value.id === target.id || value.injectionAliases.includes(target.id));
          if (dependency) visit(dependency);
        }
      };
      visit(entry);
      using parser = new api.AnsiParser();
      parser.setSource('\`\`\`' + entry.id + '\nhello\n\`\`\`');
      assert.deepEqual(new Set(api.loadedLanguages()), expected);
      const errors = parser.takeDiagnostics().filter(message => message.includes('Cannot load grammar'));
      assert.deepEqual(errors, []);
    }
  `);
}, 30_000);

// [spec:mw:req:bun-ink.grammar-loading/test]
test('selected embedded JavaScript is highlighted through the shared registry', async () => {
  await isolated(String.raw`
    if (api.availableLanguages().includes('html') && api.availableLanguages().includes('javascript')) {
      using parser = new api.AnsiParser();
      const source = '\`\`\`html\n<script>const number = 42;</script>\n\`\`\`';
      parser.setSource(source);
      assert.ok(api.loadedLanguages().includes('javascript'));
      assert.ok(api.loadedLanguages().includes('html'));
      assert.ok(parser.renderAnsi().includes('\x1b[38;5;173m42'));
      assert.equal(Bun.stripANSI(parser.renderAnsi()), Bun.stripANSI(api.parseToAnsi(source, {highlight: false})));
      assert.deepEqual(parser.takeDiagnostics(), []);
    }
  `);
}, 30_000);
