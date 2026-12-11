import {describe, expect, test} from 'bun:test';
import {AnsiParser, parseToAnsi, type AnsiEvent} from './ansi';

const plain = (value: string) => Bun.stripANSI(value);
function reduce(blocks: Map<string, string>, events: AnsiEvent[]) {
  for (const event of events) {
    if (event.type === 'upsert') blocks.set(event.id, event.ansi);
    else blocks.delete(event.id);
  }
  return [...blocks.values()].join('');
}

describe('real Wasm ANSI bindings', () => {
  // [spec:mw:def:bun-ink.ansi-api/test]
  test('renders styles, links and validates all option values', () => {
    expect(parseToAnsi('**bold**')).toContain('\x1b[1m');
    expect(plain(parseToAnsi('[link](https://example.com)'))).toContain('link (https://example.com)');
    expect(parseToAnsi('[link](https://example.com)', {hyperlinks: true})).toContain('\x1b]8;;https://example.com');
    for (const options of [{width: 0}, {width: -1}, {width: 1.5}, {colorDepth: 8}, {maxInputBytes: 0}, {highlight: 'yes'}, {surprise: true}]) {
      expect(() => parseToAnsi('x', options as never)).toThrow();
    }
    expect(parseToAnsi('x', null)).toBe(parseToAnsi('x'));
    expect(parseToAnsi('x', {colorDepth: undefined, highlight: undefined})).toBe(parseToAnsi('x'));
    for (const colorDepth of [16, 256, 24] as const) expect(plain(parseToAnsi('x', {colorDepth}))).toContain('x');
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

  // [spec:mw:req:bun-ink.fallbacks/test]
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
