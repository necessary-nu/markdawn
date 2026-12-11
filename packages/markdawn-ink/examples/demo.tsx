import {Box, render} from 'ink';
import {Markdown} from '@necessary/markdawn-ink';

const smoke = process.argv.includes('--smoke');
let complete!: () => void;
const finished = new Promise<void>(resolve => {complete = resolve;});
async function* chunks() {
  try {
    for (const chunk of ['## Streamed document\n\n', 'Text arrives **incrementally**.\n\n', '```typescript\nconst answer = 42;\n```\n\n', '[Clickable link](https://example.com)\n\nStream complete.']) {
      if (!smoke) await Bun.sleep(350);
      yield chunk;
    }
  } finally { complete(); }
}
const stream = chunks();
const app = render(<Box flexDirection="column">
  <Markdown source={'# Complete document\n\nUnicode: 漢字, é, 👩‍💻.\n\n- One-shot Markdown\n- Sized to the terminal\n'} hyperlinks />
  <Markdown stream={stream} hyperlinks />
</Box>, {debug: smoke});
if (smoke) {
  await finished;
  await app.waitUntilRenderFlush();
  app.unmount();
} else {
  await app.waitUntilExit();
}
