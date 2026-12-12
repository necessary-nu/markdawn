import {expect, test} from 'bun:test';
import {mkdtemp, mkdir, rename, rm, symlink} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';

const packageRoot = resolve(import.meta.dir, '..');
async function run(command: string[], cwd: string) {
  const child = Bun.spawn(command, {cwd, stdout: 'pipe', stderr: 'pipe'});
  const [code, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  if (code !== 0) throw new Error(`${command[0]} exited ${code}: ${stderr}\n${stdout}`);
  return stdout;
}

// [spec:mw:req:bun-ink.package+1/test]
// [spec:mw:req:bun-ink.grammar-loading/test]
// [spec:mw:req:bun-ink.modularity-acceptance/test]
test('packed exports load outside the checkout with real Wasm', async () => {
  const temporary = await mkdtemp(resolve(tmpdir(), 'markdawn-ink-'));
  try {
    const fixture = resolve(temporary, 'consumer');
    const elsewhere = resolve(temporary, 'elsewhere');
    const installed = resolve(fixture, 'node_modules/@necessary/markdawn-ink');
    await mkdir(installed, {recursive: true});
    await mkdir(elsewhere);
    const archive = resolve(temporary, 'package.tgz');
    await run([process.execPath, 'pm', 'pack', '--ignore-scripts', '--filename', archive, '--quiet'], packageRoot);
    const listing = await run(['tar', '-tzf', archive], temporary);
    expect(listing).toContain('package/dist/index.d.ts');
    expect(listing).toContain('package/dist/ansi.d.ts');
    expect(listing).toContain('package/wasm/markdawn_wasm_bindgen_bg.wasm');
    expect(listing).not.toContain('.test.');
    await run(['tar', '-xzf', archive, '-C', installed, '--strip-components=1'], temporary);
    const builder = resolve(packageRoot, '../..');
    for (const name of listing.split('\n').filter(name => /^package\/dist\/.*\.js$/.test(name))) {
      expect(await Bun.file(resolve(installed, name.slice('package/'.length))).text()).not.toContain(builder);
    }
    const ansiConsumer = resolve(fixture, 'ansi.mjs');
    await Bun.write(ansiConsumer, `
      const localFetch = globalThis.fetch;
      globalThis.fetch = (input, init) => {
        if (!String(input).startsWith('data:')) throw new Error('Runtime network access');
        return localFetch(input, init);
      };
      const {AnsiParser, parseToAnsi, availableLanguages, loadedLanguages, loadLanguage} = await import('@necessary/markdawn-ink/ansi');
      const assert = (await import('node:assert/strict')).default;
      const fs = await import('node:fs');
      assert.deepEqual(loadedLanguages(), []);
      if (typeof window !== 'undefined') throw new Error('Browser dependency');
      const parser = new AnsiParser();
      parser.pushStr('**installed**'); parser.finish();
      if (parser.renderAnsi() !== parseToAnsi('**installed**')) throw new Error('Wasm mismatch');
      parser.free();
      assert.deepEqual(loadedLanguages(), []);
      const id = availableLanguages()[0];
      if (id) {
        const path = ${JSON.stringify(installed)} + '/wasm/grammars/' + id + '.wasm';
        const bytes = fs.readFileSync(path);
        const fence = String.fromCharCode(96).repeat(3);
        const source = [fence + id, 'const value = "hello";', fence].join('\\n');
        const plain = parseToAnsi(source, {highlight: false});
        const existing = new AnsiParser();
        fs.unlinkSync(path);
        existing.setSource(source);
        assert.equal(existing.renderAnsi(), plain);
        assert.ok(existing.takeDiagnostics().some(message => message.includes('Cannot load grammar')));
        fs.writeFileSync(path, 'corrupt module');
        assert.throws(() => loadLanguage(id), /Cannot load grammar/);
        assert.equal(parseToAnsi(source), plain);
        fs.writeFileSync(path, bytes);
        assert.equal(parseToAnsi(source), plain);
        assert.ok(!loadedLanguages().includes(id));
        assert.equal(loadLanguage(id), true);
        const cached = loadedLanguages();
        fs.unlinkSync(path);
        assert.equal(loadLanguage(id), true);
        assert.deepEqual(loadedLanguages(), cached);
        fs.writeFileSync(path, bytes);
        existing.setOptions({highlight: true});
        assert.equal(existing.renderAnsi(), parseToAnsi(source));
        assert.deepEqual(existing.takeDiagnostics().filter(message => message.includes('Cannot load grammar')), []);
        existing.free();
      }
      console.log('ansi okay');
    `);
    expect(await run([process.execPath, '--no-install', ansiConsumer], elsewhere)).toContain('ansi okay');
    for (const name of ['react', 'ink', '@types']) {
      await symlink(resolve(packageRoot, 'node_modules', name), resolve(fixture, 'node_modules', name), 'dir');
    }
    // Only the installed copy may serve the core Wasm: without it, both
    // entries fail to load even though this checkout still has one.
    const core = resolve(installed, 'wasm/markdawn_wasm_bindgen_bg.wasm');
    const hidden = core + '.hidden';
    await rename(core, hidden);
    try {
      for (const entry of ['@necessary/markdawn-ink/ansi', '@necessary/markdawn-ink']) {
        const probe = resolve(fixture, 'probe.mjs');
        await Bun.write(probe, `await import(${JSON.stringify(entry)});`);
        await expect(run([process.execPath, '--no-install', probe], elsewhere)).rejects.toThrow('node_modules/@necessary/markdawn-ink/wasm/markdawn_wasm_bindgen_bg.wasm');
      }
    } finally {
      await rename(hidden, core);
    }
    const inkConsumer = resolve(fixture, 'ink.mjs');
    await Bun.write(inkConsumer, `
      const localFetch = globalThis.fetch;
      globalThis.fetch = (input, init) => {
        if (!String(input).startsWith('data:')) throw new Error('Runtime network access');
        return localFetch(input, init);
      };
      const {Markdown} = await import('@necessary/markdawn-ink');
      const {availableLanguages, loadedLanguages, parseToAnsi, loadLanguage} = await import('@necessary/markdawn-ink/ansi');
      const assert = (await import('node:assert/strict')).default;
      assert.deepEqual(loadedLanguages(), []);
      const React = await import('react');
      const {render} = await import('ink');
      const {Writable} = await import('node:stream');
      let frames = '';
      const stdout = new Writable({write(chunk, encoding, callback) {frames += chunk; callback();}});
      stdout.columns = 80;
      const id = availableLanguages()[0];
      const fence = String.fromCharCode(96).repeat(3);
      const source = '**installed**' + (id ? ['','', fence + id, 'const value = "hello";', fence].join('\\n') : '');
      let completed = false;
      async function* chunks() {
        for (const piece of source.split('\\n')) yield piece + '\\n';
        completed = true;
      }
      const app = render(React.createElement(Markdown, {stream: chunks()}), {stdout, debug: true, patchConsole: false, exitOnCtrlC: false});
      for (let attempt = 0; attempt < 100; attempt++) {
        await app.waitUntilRenderFlush();
        if (completed && (!id || loadedLanguages().includes(id))) break;
        await Bun.sleep(5);
      }
      app.unmount();
      if (!Bun.stripANSI(frames).includes('installed')) throw new Error('Ink did not render');
      assert.ok(completed);
      if (id) {
        assert.ok(loadedLanguages().includes(id));
        assert.ok(Bun.stripANSI(frames).includes('const value'));
        const cached = loadedLanguages();
        loadLanguage(id);
        parseToAnsi(source);
        assert.deepEqual(loadedLanguages(), cached);
      }
      console.log('ink okay');
    `);
    expect(await run([process.execPath, '--no-install', inkConsumer], elsewhere)).toContain('ink okay');
    await Bun.write(resolve(fixture, 'consumer.tsx'), `
      import {Markdown, type MarkdownProps} from '@necessary/markdawn-ink';
      import {AnsiParser, parseToAnsi} from '@necessary/markdawn-ink/ansi';
      import {availableLanguages, loadedLanguages, loadLanguage} from '@necessary/markdawn-ink/ansi';
      const languages: string[] = availableLanguages();
      const loaded: string[] = loadedLanguages();
      const found: boolean = loadLanguage('rust');
      const props: MarkdownProps = {source: 'hello', width: 40, hyperlinks: true};
      const view = <Markdown {...props} />;
      using parser = new AnsiParser({colorDepth: 24});
      parser.pushStr('hello'); parser.finish(); parser.takeEvents(); parser.takeDiagnostics();
      const text: string = parseToAnsi('hello');
      // @ts-expect-error complete and streamed sources are mutually exclusive
      const invalid = <Markdown source="hello" stream={{async *[Symbol.asyncIterator]() {yield 'x';}}} />;
      // @ts-expect-error unsupported color depth
      parseToAnsi('hello', {colorDepth: 8});
    `);
    await Bun.write(resolve(fixture, 'tsconfig.json'), JSON.stringify({compilerOptions: {strict: true, noEmit: true,
      target: 'ESNext', module: 'ESNext', moduleResolution: 'bundler', jsx: 'react-jsx', types: ['bun', 'react'], skipLibCheck: true}, include: ['consumer.tsx']}));
    await run([process.execPath, resolve(packageRoot, 'node_modules/typescript/bin/tsc'), '-p', resolve(fixture, 'tsconfig.json')], elsewhere);
  } finally { await rm(temporary, {recursive: true, force: true}); }
}, 30_000);
