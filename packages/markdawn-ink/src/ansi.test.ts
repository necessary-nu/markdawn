import {describe, expect, test} from 'bun:test';
import {AnsiParser, availableLanguages, highlightToAnsi, parseToAnsi, type AnsiEvent} from './ansi';

const plain = (value: string) => Bun.stripANSI(value);
function reduce(blocks: Map<string, string>, events: AnsiEvent[]) {
  for (const event of events) {
    if (event.type === 'upsert') blocks.set(event.id, event.ansi);
    else blocks.delete(event.id);
  }
  return [...blocks.values()].join('');
}

describe('real Wasm ANSI bindings', () => {
  // [spec:mw:def:bun-ink.ansi-api+3/test]
  test('renders styles, links and validates all option values', () => {
    expect(parseToAnsi('**bold**')).toContain('\x1b[1m');
    expect(plain(parseToAnsi('[link](https://example.com)'))).toContain('link (https://example.com)');
    expect(parseToAnsi('[link](https://example.com)', {hyperlinks: true})).toContain('\x1b]8;;https://example.com');
    for (const options of [{width: 0}, {width: -1}, {width: 1.5}, {colorDepth: 8}, {maxInputBytes: 0}, {highlight: 'yes'}, {rawHtml: 'shown'}, {surprise: true},
      {theme: 'dark'}, {theme: {surprise: '#000000'}}, {theme: {mark: {fg: 'red'}}}, {theme: {tableBorder: '#12345'}},
      {theme: {syntax: {nope: '#000000'}}}, {theme: {heading: {h7: {}}}}, {theme: {heading: {h1: {bold: 'yes'}}}}]) {
      expect(() => parseToAnsi('x', options as never)).toThrow();
    }
    const document = '# x\n\n==y== `z`';
    expect(parseToAnsi(document, {theme: null})).toBe(parseToAnsi(document));
    expect(parseToAnsi(document, {theme: {mark: null, heading: {h1: null}, syntax: {keyword: null}}})).toBe(parseToAnsi(document));
    expect(parseToAnsi(document, {theme: {mark: {fg: '#0A0b0C'}}, colorDepth: 24})).toContain('\x1b[38;2;10;11;12;');
    expect(parseToAnsi('x', null)).toBe(parseToAnsi('x'));
    expect(parseToAnsi('x', {colorDepth: undefined, highlight: undefined, rawHtml: undefined})).toBe(parseToAnsi('x'));
    expect(parseToAnsi('x', {rawHtml: 'omit'})).toBe(parseToAnsi('x'));
    for (const colorDepth of [0, 16, 256, 24] as const) expect(plain(parseToAnsi('x', {colorDepth}))).toContain('x');
  });

  // [spec:mw:req:bun-ink.streaming/test]
  test('provisional updates reconcile to the one-shot document', () => {
    using parser = new AnsiParser();
    const source = '# Title\n\nSome **bold** text.\n\n- first\n- second\n\n```rust\nfn main() {}\n```\n';
    const blocks = new Map<string, string>();
    let provisional = false;
    let replaced = false;
    for (const chunk of source) {
      parser.pushStr(chunk);
      const events = parser.takeEvents();
      provisional ||= events.some(event => event.type === 'upsert' && event.provisional);
      replaced ||= events.some(event => event.type === 'upsert' && blocks.has(event.id));
      reduce(blocks, events);
    }
    parser.finish();
    const events = parser.takeEvents();
    expect(reduce(blocks, events)).toBe(parseToAnsi(source));
    expect(parser.renderAnsi()).toBe(parseToAnsi(source));
    expect(provisional).toBe(true);
    expect(replaced).toBe(true);
    expect(parser.takeEvents()).toEqual([]);
    parser.finish();
    expect(parser.takeEvents()).toEqual([]);
    expect(() => parser.pushStr('late')).toThrow('finished');
  });

  // [spec:mw:req:bun-ink.streaming/test]
  test('replacement deletes old blocks and options rerender stable IDs atomically', () => {
    using parser = new AnsiParser();
    const blocks = new Map<string, string>();
    parser.setSource('# Old\n\none\n\ntwo');
    reduce(blocks, parser.takeEvents());
    const oldIds = [...blocks.keys()];
    parser.setSource('alpha beta gamma delta epsilon');
    const events = parser.takeEvents();
    expect(events.filter(event => event.type === 'delete').map(event => event.id)).toEqual(oldIds);
    reduce(blocks, events);
    const ids = [...blocks.keys()];
    parser.setOptions({width: 12});
    expect(reduce(blocks, parser.takeEvents())).toBe(parseToAnsi('alpha beta gamma delta epsilon', {width: 12}));
    expect([...blocks.keys()]).toEqual(ids);
    const before = parser.renderAnsi();
    expect(() => parser.setOptions({width: 0})).toThrow();
    expect(parser.renderAnsi()).toBe(before);
    parser.setOptions({width: 60});
    expect(parser.renderAnsi()).toBe(parseToAnsi('alpha beta gamma delta epsilon', {width: 60}));
  });

  // [spec:mw:req:bun-ink.streaming/test]
  test('UTF-16 chunks may split an emoji surrogate pair', () => {
    const source = 'A 👩‍💻 and 漢字 é.';
    using parser = new AnsiParser();
    for (let i = 0; i < source.length; i++) parser.pushStr(source[i]!);
    parser.finish();
    expect(parser.renderAnsi()).toBe(parseToAnsi(source));
  });

  // [spec:mw:req:bun-ink.lifecycle/test]
  test('limits count original UTF-8 bytes and failures leave the parser usable', () => {
    using parser = new AnsiParser({maxInputBytes: 4});
    parser.pushStr('é');
    expect(() => parser.pushStr('été')).toThrow('maxInputBytes');
    parser.pushStr('é');
    parser.finish();
    expect(plain(parser.renderAnsi()).trim()).toBe('éé');
    const before = parser.renderAnsi();
    expect(() => parser.setSource('12345')).toThrow();
    expect(parser.renderAnsi()).toBe(before);
    expect(() => parser.setOptions({maxInputBytes: 5})).toThrow();
    parser.setSource('okay');
    expect(plain(parser.renderAnsi()).trim()).toBe('okay');
    expect(() => parseToAnsi('12345', {maxInputBytes: 4})).toThrow();
  });

  // [spec:mw:req:bun-ink.lifecycle/test]
  test('disposal is idempotent and all methods reject released state', () => {
    const parser = new AnsiParser();
    parser.free();
    parser.free();
    parser[Symbol.dispose]();
    for (const call of [() => parser.pushStr('x'), () => parser.finish(), () => parser.takeEvents(), () => parser.takeDiagnostics(), () => parser.renderAnsi(), () => parser.setSource('x'), () => parser.setOptions({})]) {
      expect(call).toThrow('disposed');
    }
  });

  // [spec:mw:req:bun-ink.fallbacks+1/test]
  test('rich content has terminal fallbacks and control traffic stays inert', () => {
    const source = '![a picture](https://example.com/a.png)\n\n$x^2$\n\n```dot\ndigraph { a -> b }\n```\n\n<div>hidden</div>\n\n```ansi\n\x1b[2Jtext\x07\n```\n\n&#27;[2J\n';
    const output = parseToAnsi(source);
    expect(plain(output)).toContain('[img: a picture]');
    expect(plain(output)).toContain('$x^2$');
    expect(plain(output)).toContain('digraph { a -> b }');
    expect(plain(output)).not.toContain('hidden');
    expect(output).not.toContain('\x1b[2J');
    expect(output).not.toContain('\x07');
  });

  // [spec:mw:req:bun-ink.fallbacks+1/test]
  // [spec:mw:req:ansi.adapter.raw-html/test]
  test('raw HTML can be shown literally, with controls still removed', () => {
    const source = 'Use the <Foo bar="1"> component.\n\n<Panel>\n&#27;[2J\n\nafter';
    expect(plain(parseToAnsi(source))).toBe('Use the  component.\n\nafter\n\n');
    const literal = parseToAnsi(source, {rawHtml: 'literal'});
    expect(plain(literal)).toBe('Use the <Foo bar="1"> component.\n\n<Panel>\n&#27;[2J\n\nafter\n\n');
    expect(parseToAnsi('<b>\x1b[2Jbold</b>', {rawHtml: 'literal'})).not.toContain('\x1b[2J');
    using parser = new AnsiParser();
    parser.setSource('<Foo>');
    parser.setOptions({rawHtml: 'literal'});
    expect(plain(parser.renderAnsi()).trim()).toBe('<Foo>');
  });

  // [spec:mw:def:bun-ink.ansi-api+3/test]
  test('colorDepth 0 removes every SGR sequence and nothing else', () => {
    const sgr = /\x1b\[[\d;:]*m/;
    const sgrs = new RegExp(sgr, 'g');
    const source = '# Title\n\nSome **bold**, *it*, ~~gone~~, ==mark==, `code` and [link](https://example.com).\n\n'
      + '> [!NOTE]\n> body\n\n- [x] done\n\n| a | b |\n|---|---|\n| **x** | y |\n\n---\n\n```rust\nfn main() {}\n```\n';
    for (const width of [undefined, 16]) {
      const bare = parseToAnsi(source, {width, hyperlinks: true, colorDepth: 0});
      expect(bare).not.toMatch(sgr);
      expect(bare).toContain('\x1b]8;;https://example.com');
      for (const colorDepth of [16, 256, 24] as const) {
        expect(bare).toBe(parseToAnsi(source, {width, hyperlinks: true, colorDepth}).replace(sgrs, ''));
      }
    }
    using parser = new AnsiParser({colorDepth: 0, width: 16});
    const blocks = new Map<string, string>();
    for (const chunk of source.match(/[\s\S]{1,7}/g)!) {
      parser.pushStr(chunk);
      const events = parser.takeEvents();
      expect(events.filter(event => event.type === 'upsert' && sgr.test(event.ansi))).toEqual([]);
      reduce(blocks, events);
    }
    parser.finish();
    expect(reduce(blocks, parser.takeEvents())).toBe(parseToAnsi(source, {colorDepth: 0, width: 16}));
    parser.setOptions({width: 16});
    expect(parser.renderAnsi()).toMatch(sgr);
    parser.setOptions({colorDepth: 0, width: 16});
    expect(parser.renderAnsi()).toBe(parseToAnsi(source, {colorDepth: 0, width: 16}));
    const code = 'fn main() {\n\tlet x = "hello";\n}';
    expect(highlightToAnsi(code, 'rust', {colorDepth: 0})).toBe(highlightToAnsi(code, 'rust', {highlight: false}));
  });

  // [spec:mw:def:bun-ink.ansi-api+3/test]
  test('highlightToAnsi colours code without Markdown framing', () => {
    const code = 'fn main() {\n\tlet x = "hello";\n}';
    const plainCode = highlightToAnsi(code, 'rust', {highlight: false});
    expect(plainCode).toBe('fn main() {\n    let x = "hello";\n}');
    const colored = highlightToAnsi(code, 'rust');
    expect(plain(colored)).toBe(plainCode);
    expect(colored.includes('\x1b[38;5;')).toBe(availableLanguages().includes('rust'));
    expect(colored).not.toContain('\x1b[48;');
    expect(highlightToAnsi('# not markdown', 'unrecognised-language')).toBe('# not markdown');
    expect(highlightToAnsi('a\x1b[2Jb\x07', 'text')).toBe('a[2Jb');
    expect(plain(highlightToAnsi('alpha beta gamma', 'text', {width: 6}))).toBe('alpha \nbeta \ngamma');
    if (availableLanguages().includes('diff')) {
      expect(highlightToAnsi('-old\n+new', 'diff', {colorDepth: 24})).toContain('\x1b[38;2;');
    }
    expect(() => highlightToAnsi('12345', 'rust', {maxInputBytes: 4})).toThrow('maxInputBytes');
    expect(() => highlightToAnsi('x', 'rust', {colorDepth: 8} as never)).toThrow();
  });
});

// [spec:mw:req:bun-ink.overflow/test]
// [spec:mw:req:ansi.adapter.wrapping+1/test]
test('terminal layout preserves Unicode, prefixes, tables, spaces and code', () => {
  const source = '# 漢字 👩‍💻 é heading\n\n> - **alpha  beta** [a long link](https://example.com)\n>   continuation\n\n```text\n    indented\n\t漢字👩‍💻\n```\n\n| Name | Description |\n| :--- | ---: |\n| A | long words in cell |\n| B | next row |\n';
  for (const width of [12, 24, 80]) {
    const output = parseToAnsi(source, {width, hyperlinks: true});
    const text = plain(output);
    expect(text.split('\n').every(line => Bun.stringWidth(line) <= width)).toBe(true);
    expect(text).toContain('👩‍💻');
    expect(text).toContain('é');
    expect(text).toContain('alpha');
    expect(text).toContain('beta');
    expect(text).not.toContain('\t');
    expect(text.replace(/\s/g, '')).toContain('indented');
    if (width === 12) expect(text.replace(/\s/g, '')).toContain('Description:longwordsincell');
  }
  expect(plain(parseToAnsi('```ansi\n\tdata\n```'))).not.toContain('\t');
  expect(plain(parseToAnsi('漢👩‍💻', {width: 1})).trim()).toBe('漢\n👩‍💻');
});
