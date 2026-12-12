import {expect, test} from 'bun:test';
import {AnsiParser, availableLanguages, parseToAnsi} from './ansi';

const samples = {
  rust: 'fn main() { let x = "hello"; }',
  javascript: 'const x = "hello";',
  typescript: 'const x: string = "hello";',
  tsx: 'const App = () => <div title="hello" />;',
  json: '{"name": "hello", "count": 42}',
  python: 'def main():\n    return "hello"',
  bash: 'if true; then echo "hello"; fi',
  html: '<div title="hello">world</div>',
};

// [spec:mw:req:bun-ink.highlighting/test]
test('selected Wasm grammars highlight without changing source', () => {
  const selected = process.env.MARKDAWN_TEST_LANGUAGES?.split(',') ?? availableLanguages();
  for (const [language, code] of Object.entries(samples)) {
    const source = `\`\`\`${language}\n${code}\n\`\`\`\n`;
    const plain = parseToAnsi(source, {highlight: false});
    const colored = parseToAnsi(source);
    expect(Bun.stripANSI(colored)).toBe(Bun.stripANSI(plain));
    expect(colored.includes('\x1b[38;5;')).toBe(selected.includes(language));
    expect(plain).not.toContain('\x1b[38;5;');
    if (selected.includes(language)) {
      expect(parseToAnsi(source, {colorDepth: 24})).toContain('\x1b[38;2;');
      expect(parseToAnsi(source, {colorDepth: 16})).not.toContain('38;');
    }
  }
  const unknown = '```unrecognised-language\nplain source é\n```';
  expect(parseToAnsi(unknown)).toBe(parseToAnsi(unknown, {highlight: false}));
}, 30_000);

// [spec:mw:req:bun-ink.highlighting/test]
test('highlight options rerender retained source and expose diagnostics', () => {
  using parser = new AnsiParser({highlight: false});
  const source = '```rust\nfn main() {}\n```';
  parser.setSource(source);
  parser.setOptions({highlight: true});
  expect(parser.renderAnsi()).toBe(parseToAnsi(source));
  expect(Array.isArray(parser.takeDiagnostics())).toBe(true);
  expect(parser.takeDiagnostics()).toEqual([]);
});
