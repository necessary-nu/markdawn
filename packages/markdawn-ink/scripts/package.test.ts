import {expect, test} from 'bun:test';
import {mkdtemp, mkdir, rm, symlink} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';

const packageRoot = resolve(import.meta.dir, '..');
async function run(command: string[], cwd: string) {
  const child = Bun.spawn(command, {cwd, stdout: 'pipe', stderr: 'pipe'});
  const [code, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  if (code !== 0) throw new Error(`${command[0]} exited ${code}: ${stderr}\n${stdout}`);
  return stdout;
}

// [spec:mw:req:bun-ink.package/test]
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
    const ansiConsumer = resolve(fixture, 'ansi.mjs');
    await Bun.write(ansiConsumer, `
      const localFetch = globalThis.fetch;
      globalThis.fetch = (input, init) => {
        if (!String(input).startsWith('data:')) throw new Error('Runtime network access');
        return localFetch(input, init);
      };
      const {AnsiParser, parseToAnsi} = await import('@necessary/markdawn-ink/ansi');
      if (typeof window !== 'undefined') throw new Error('Browser dependency');
      const parser = new AnsiParser();
      parser.pushStr('**installed**'); parser.finish();
      if (parser.renderAnsi() !== parseToAnsi('**installed**')) throw new Error('Wasm mismatch');
      parser.free(); console.log('ansi okay');
    `);
    expect(await run([process.execPath, '--no-install', ansiConsumer], elsewhere)).toContain('ansi okay');
    for (const name of ['react', 'ink', '@types']) {
      await symlink(resolve(packageRoot, 'node_modules', name), resolve(fixture, 'node_modules', name), 'dir');
    }
    const inkConsumer = resolve(fixture, 'ink.mjs');
    await Bun.write(inkConsumer, `
      const localFetch = globalThis.fetch;
      globalThis.fetch = (input, init) => {
        if (!String(input).startsWith('data:')) throw new Error('Runtime network access');
        return localFetch(input, init);
      };
      const {Markdown} = await import('@necessary/markdawn-ink');
      const React = await import('react');
      const {render} = await import('ink');
      const {Writable} = await import('node:stream');
      let frames = '';
      const stdout = new Writable({write(chunk, encoding, callback) {frames += chunk; callback();}});
      stdout.columns = 80;
      const app = render(React.createElement(Markdown, {source: '**installed**'}), {stdout, debug: true, patchConsole: false, exitOnCtrlC: false});
      await app.waitUntilRenderFlush();
      app.unmount();
      if (!Bun.stripANSI(frames).includes('installed')) throw new Error('Ink did not render');
      console.log('ink okay');
    `);
    expect(await run([process.execPath, '--no-install', inkConsumer], elsewhere)).toContain('ink okay');
    await Bun.write(resolve(fixture, 'consumer.tsx'), `
      import {Markdown, type MarkdownProps} from '@necessary/markdawn-ink';
      import {AnsiParser, parseToAnsi} from '@necessary/markdawn-ink/ansi';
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
