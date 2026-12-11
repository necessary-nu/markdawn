import {expect, test} from 'bun:test';
import {resolve} from 'node:path';

// [spec:mw:req:bun-ink.acceptance/test]
test('the example renders complete and streamed Markdown', async () => {
  const child = Bun.spawn([process.execPath, 'examples/demo.tsx', '--smoke'], {
    cwd: resolve(import.meta.dir, '..'), stdout: 'pipe', stderr: 'pipe',
  });
  const [code, output, error] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  expect(code, error).toBe(0);
  const plain = Bun.stripANSI(output);
  expect(plain).toContain('Complete document');
  expect(plain).toContain('Streamed document');
  expect(plain).toContain('Stream complete.');
  expect(plain).toContain('漢字');
  expect(output).toContain('\x1b]8;;https://example.com');
}, 15_000);
