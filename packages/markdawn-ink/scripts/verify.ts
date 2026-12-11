import {resolve} from 'node:path';
import {build} from './build';

// [spec:mw:req:bun-ink.acceptance]
// [spec:mw:req:bun-ink.modularity-acceptance]
async function verify() {
  await build();
  const root = resolve(import.meta.dir, '..');
  const info = await Bun.file(resolve(root, 'wasm/build-info.json')).json();
  const env = {...process.env, MARKDAWN_TEST_LANGUAGES: info.languages.join(',') || 'none'};
  for (const command of [[process.execPath, 'run', 'typecheck'], [process.execPath, 'test', 'src', 'scripts', 'examples']]) {
    const child = Bun.spawn(command, {cwd: root, env, stdout: 'inherit', stderr: 'inherit'});
    if (await child.exited !== 0) throw new Error(`Verification failed: ${command.join(' ')}`);
  }
}

await verify();
