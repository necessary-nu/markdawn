import React, {Component, StrictMode, type ReactNode} from 'react';
import {afterEach, expect, mock, spyOn, test} from 'bun:test';
// Ink's own instance: Ink styles <Text> through it, and leaves text
// unstyled at the level it detects for a test's non-TTY stdout.
import chalk from 'chalk';
import {Static, Text} from 'ink';
import {cleanup, render} from 'ink-testing-library';
import {Markdown} from './index';
import {AnsiParser, availableLanguages, parseToAnsi, type AnsiOptions, type AnsiTheme} from './ansi';

afterEach(() => {cleanup(); mock.restore();});
// Ink omits blank cells at the right edge of each output row.
const frame = (value: string | undefined) => Bun.stripANSI(value ?? '').replace(/ +$/gm, '').trimEnd();
const expected = (source: string, options: AnsiOptions = {}) => frame(parseToAnsi(source, {width: 100, ...options}));
async function until(check: () => void) {
  let error: unknown;
  for (let i = 0; i < 100; i++) {
    try { check(); return; } catch (value) { error = value; }
    await Bun.sleep(5);
  }
  throw error;
}
// Each non-space character of `value` with its attributes; Ink pads lines with plain spaces.
const visible = (value: string) => styledChars(value).filter(({char}) => char.trim());
// The attributes in force for each visible character of `value`.
function styledChars(value: string) {
  const chars: {char: string; bold: boolean; dim: boolean; fg?: string; bg?: string}[] = [];
  let state = {bold: false, dim: false, fg: undefined as string | undefined, bg: undefined as string | undefined};
  for (const token of value.split(/(\x1b\[[\d;]*m|\x1b\]8;[^\x1b]*\x1b\\)/)) {
    const sgr = /^\x1b\[([\d;]*)m$/.exec(token);
    if (sgr) {
      const codes = (sgr[1] || '0').split(';').map(Number);
      for (let i = 0; i < codes.length; i++) {
        const code = codes[i]!;
        if (code === 0) state = {bold: false, dim: false, fg: undefined, bg: undefined};
        else if (code === 1) state.bold = true;
        else if (code === 2) state.dim = true;
        else if (code === 22) state.bold = state.dim = false;
        else if (code === 39) state.fg = undefined;
        else if (code === 49) state.bg = undefined;
        else if (code === 38 || code === 48) {
          const length = codes[i + 1] === 5 ? 2 : 4;
          const color = codes.slice(i, i + 1 + length).join(';');
          if (code === 38) state.fg = color; else state.bg = color;
          i += length;
        } else if ((code >= 30 && code <= 37) || (code >= 90 && code <= 97)) state.fg = String(code);
        else if ((code >= 40 && code <= 47) || (code >= 100 && code <= 107)) state.bg = String(code);
      }
    } else if (!token.startsWith('\x1b')) {
      for (const char of token) chars.push({char, ...state});
    }
  }
  return chars;
}
function channel() {
  let resolve: ((value: IteratorResult<string>) => void) | undefined;
  let reject: ((error: Error) => void) | undefined;
  let starts = 0;
  let returns = 0;
  const stream: AsyncIterable<string> = {
    [Symbol.asyncIterator]() {
      starts++;
      return {
        next() { return new Promise<IteratorResult<string>>((yes, no) => {resolve = yes; reject = no;}); },
        return() { returns++; return new Promise<IteratorResult<string>>(() => {}); },
      };
    },
  };
  return {stream, push(value: string) {resolve!({done: false, value});}, finish() {resolve!({done: true, value: undefined});}, fail() {reject!(new Error('stream failed'));}, get starts() {return starts;}, get returns() {return returns;}};
}

// [spec:mw:req:bun-ink.component+2/test]
// [spec:mw:req:bun-ink.resize/test]
test('complete documents and narrow Unicode match the ANSI renderer', async () => {
  const source = '# Title\n\n> - **wide 漢字** and 👩‍💻\n\n```rust\nfn main() {}\n```\n';
  const ui = render(<Markdown source={source} width={16} hyperlinks />);
  await until(() => expect(frame(ui.lastFrame())).toBe(expected(source, {width: 16, hyperlinks: true})));
  ui.rerender(<Markdown source="漢👩‍💻" width={1} />);
  await until(() => expect(frame(ui.lastFrame())).toBe('漢\n👩‍💻'));
});

// [spec:mw:req:bun-ink.component+2/test]
// [spec:mw:req:bun-ink.resize/test]
test('stream updates, completion and resize retain a single iterator', async () => {
  const input = channel();
  const finishes = spyOn(AnsiParser.prototype, 'finish');
  const ui = render(<Markdown stream={input.stream} />);
  await until(() => expect(input.starts).toBe(1));
  input.push('alpha beta gamma delta epsilon');
  await until(() => expect(frame(ui.lastFrame())).toBe(expected('alpha beta gamma delta epsilon')));
  Object.defineProperty(ui.stdout, 'columns', {value: 12, configurable: true});
  ui.stdout.emit('resize');
  await until(() => expect(frame(ui.lastFrame())).toBe(expected('alpha beta gamma delta epsilon', {width: 12})));
  ui.rerender(<Markdown stream={input.stream} width={8} colorDepth={16} hyperlinks />);
  await until(() => expect(frame(ui.lastFrame())).toBe(expected('alpha beta gamma delta epsilon', {width: 8, colorDepth: 16, hyperlinks: true})));
  input.push('\n\nlast paragraph');
  await until(() => expect(frame(ui.lastFrame())).toBe(expected('alpha beta gamma delta epsilon\n\nlast paragraph', {width: 8})));
  input.finish();
  await until(() => expect(finishes).toHaveBeenCalledTimes(1));
  expect(input.starts).toBe(1);
});

// [spec:mw:req:bun-ink.resize/test]
test('missing terminal width falls back to eighty columns', async () => {
  const source = 'word '.repeat(30);
  const ui = render(<Markdown source={source} />);
  Object.defineProperty(ui.stdout, 'columns', {value: undefined, configurable: true});
  ui.stdout.emit('resize');
  await until(() => expect(frame(ui.lastFrame())).toBe(expected(source, {width: 80})));
});

// [spec:mw:req:bun-ink.cleanup/test]
test('replacement closes pending iterators and ignores late errors', async () => {
  const input = channel();
  const errors: Error[] = [];
  const released = spyOn(AnsiParser.prototype, 'free');
  try {
    const ui = render(<Markdown stream={input.stream} onError={error => errors.push(error)} />);
    await until(() => expect(input.starts).toBe(1));
    ui.rerender(<Markdown source="replacement" onError={error => errors.push(error)} />);
    await until(() => expect(frame(ui.lastFrame())).toBe('replacement'));
    expect(input.returns).toBe(1);
    expect(released).toHaveBeenCalledTimes(1);
    input.fail();
    await Bun.sleep(20);
    expect(errors).toEqual([]);
    expect(frame(ui.lastFrame())).toBe('replacement');
    ui.rerender(<Markdown source="growing" complete={false} />);
    await until(() => expect(frame(ui.lastFrame())).toBe('growing'));
    const retained = released.mock.calls.length;
    ui.unmount();
    await until(() => expect(released).toHaveBeenCalledTimes(retained + 1));
  } finally { released.mockRestore(); }
});

class Boundary extends Component<{children: ReactNode}, {error?: Error}> {
  state: {error?: Error} = {};
  static getDerivedStateFromError(error: Error) { return {error}; }
  render() { return this.state.error ? <Text>caught: {this.state.error.message}</Text> : this.props.children; }
}

// [spec:mw:req:bun-ink.cleanup/test]
test('errors reach callbacks or a React error boundary', async () => {
  const input = channel();
  const errors: Error[] = [];
  const ui = render(<Markdown stream={input.stream} onError={error => errors.push(error)} />);
  await until(() => expect(input.starts).toBe(1));
  input.fail();
  await until(() => expect(errors[0]?.message).toBe('stream failed'));
  ui.rerender(<Markdown source="oversize" maxInputBytes={2} onError={error => errors.push(error)} />);
  await until(() => expect(errors.at(-1)?.message).toContain('maxInputBytes'));
  const throwing = channel();
  const caught = render(<Boundary><Markdown stream={throwing.stream} /></Boundary>);
  await until(() => expect(throwing.starts).toBe(1));
  throwing.fail();
  await until(() => expect(frame(caught.lastFrame())).toBe('caught: stream failed'));
  const oversize = render(<Boundary><Markdown source="oversize" maxInputBytes={2} /></Boundary>);
  await until(() => expect(frame(oversize.lastFrame())).toBe('caught: maxInputBytes exceeded'));
});

// [spec:mw:req:bun-ink.cleanup/test]
test('strict effect remount disposes each parser', async () => {
  const fed = spyOn(AnsiParser.prototype, 'pushStr');
  const released = spyOn(AnsiParser.prototype, 'free');
  try {
    const ui = render(<StrictMode><Markdown source="strict" complete={false} /></StrictMode>);
    await until(() => expect(frame(ui.lastFrame())).toBe('strict'));
    ui.rerender(<StrictMode><Markdown source="strict mode" complete={false} /></StrictMode>);
    await until(() => expect(frame(ui.lastFrame())).toBe('strict mode'));
    ui.rerender(<StrictMode><Markdown source="strict mode" /></StrictMode>);
    ui.unmount();
    await until(() => expect(new Set(released.mock.contexts)).toEqual(new Set(fed.mock.contexts)));
    expect(released.mock.contexts.length).toBe(new Set(released.mock.contexts).size);
    // No parser receives input after it was released.
    const calls = [
      ...fed.mock.contexts.map((parser, i) => ({order: fed.mock.invocationCallOrder[i]!, parser, free: false})),
      ...released.mock.contexts.map((parser, i) => ({order: released.mock.invocationCallOrder[i]!, parser, free: true})),
    ].sort((a, b) => a.order - b.order);
    const freed = new Set<unknown>();
    for (const call of calls) {
      if (call.free) freed.add(call.parser);
      else expect(freed.has(call.parser)).toBe(false);
    }
  } finally { released.mockRestore(); }
});

// [spec:mw:req:bun-ink.component+2/test]
test('a source renders on the first commit, so Static writes it', async () => {
  const items = ['# Title\n\nSome **bold** text.', '- a\n- b'];
  const ui = render(<Static items={items}>{(item, index) => <Markdown key={index} source={item} width={40} />}</Static>);
  await until(() => expect(frame(ui.lastFrame())).toBe(frame(items.map(item => parseToAnsi(item, {width: 40})).join('\n'))));
  expect(frame(ui.frames[0])).toBe(frame(ui.lastFrame()));
});

// [spec:mw:req:bun-ink.component+2/test]
test('growing source text is parsed incrementally until complete', async () => {
  const parts = ['# Head', 'ing\n\nSome **bo', 'ld** text\n\n- a\n', '- b\n\n```rust\nfn main() {}\n```\n'];
  const prefixes = parts.map((_, index) => parts.slice(0, index + 1).join(''));
  const unfinished = prefixes.map(prefix => {
    using parser = new AnsiParser({width: 40});
    parser.pushStr(prefix);
    return frame(parser.renderAnsi());
  });
  const pushed = spyOn(AnsiParser.prototype, 'pushStr');
  const finished = spyOn(AnsiParser.prototype, 'finish');
  const replaced = spyOn(AnsiParser.prototype, 'setSource');
  let source = '';
  const ui = render(<Markdown source={source} complete={false} width={40} />);
  for (const [index, part] of parts.entries()) {
    source += part;
    ui.rerender(<Markdown source={source} complete={false} width={40} />);
    await until(() => expect(frame(ui.lastFrame())).toBe(unfinished[index]!));
  }
  expect(pushed.mock.calls.slice(-3).map(call => call[0])).toEqual(parts.slice(1));
  ui.rerender(<Markdown source={source} width={40} />);
  await until(() => expect(frame(ui.lastFrame())).toBe(expected(source, {width: 40})));
  expect(ui.lastFrame()).toBe(render(<Markdown source={source} width={40} />).lastFrame());
  expect(finished).toHaveBeenCalledTimes(1);
  expect(replaced).not.toHaveBeenCalled();
  ui.rerender(<Markdown source={source} complete={false} width={20} />);
  await until(() => expect(frame(ui.lastFrame())).toBe(frame(parseToAnsi(source, {width: 20}))));
  ui.rerender(<Markdown source="edited" complete={false} width={20} />);
  await until(() => expect(frame(ui.lastFrame())).toBe('edited'));
});

// [spec:mw:req:bun-ink.component+2/test]
// [spec:mw:req:ansi.adapter.reset-discipline+1/test]
test('dimColor and color apply across every styled run', async () => {
  const level = chalk.level;
  chalk.level = 3;
  try {
    const source = '# Title\n\nSome **bold**, *italic*, `code` and [link](https://example.com).\n\n> quote\n\n```rust\nfn main() {}\n```';
    const dimmed = render(<Markdown source={source} width={60} dimColor />);
    const dimChars = styledChars(dimmed.lastFrame()!).filter(({char}) => char.trim());
    expect(dimChars.length).toBeGreaterThan(40);
    expect(dimChars.filter(({dim}) => !dim)).toEqual([]);
    const colored = render(<Markdown source="Some **bold** and `code` text." width={60} color="green" />);
    const coloredChars = styledChars(colored.lastFrame()!).filter(({char}) => char.trim());
    expect(coloredChars.filter(({fg}) => fg !== '32')).toEqual([]);
    expect(coloredChars.find(({char}) => char === 'c')?.bg).toBeDefined();
  } finally { chalk.level = level; }
});

// [spec:mw:req:bun-ink.component+2/test]
// [spec:mw:def:bun-ink.ansi-api+3/test]
test('colorDepth 0 renders every source form without SGR', async () => {
  const level = chalk.level;
  chalk.level = 0;
  try {
    const source = '# Title\n\nSome **bold**, *it* and `code`.\n\n| a |\n|---|\n| **b** |\n\n```rust\nfn main() {}\n```\n';
    const bare = (value: string | undefined) => expect(value).not.toMatch(/\x1b\[[\d;:]*m/);
    const complete = render(<Markdown source={source} width={30} colorDepth={0} dimColor />);
    bare(complete.lastFrame());
    expect(frame(complete.lastFrame())).toBe(expected(source, {width: 30}));
    let growing = '';
    const ui = render(<Markdown source={growing} complete={false} width={30} colorDepth={0} />);
    for (const part of source.match(/[\s\S]{1,9}/g)!) {
      growing += part;
      ui.rerender(<Markdown source={growing} complete={false} width={30} colorDepth={0} />);
      bare(ui.lastFrame());
    }
    ui.rerender(<Markdown source={growing} width={30} colorDepth={0} />);
    await until(() => expect(frame(ui.lastFrame())).toBe(expected(source, {width: 30})));
    bare(ui.lastFrame());
    const input = channel();
    const streamed = render(<Markdown stream={input.stream} width={30} colorDepth={0} />);
    await until(() => expect(input.starts).toBe(1));
    input.push(source);
    await until(() => expect(frame(streamed.lastFrame())).toBe(expected(source, {width: 30})));
    input.finish();
    bare(streamed.lastFrame());
    bare(streamed.frames.join(''));
  } finally { chalk.level = level; }
});

// [spec:mw:req:bun-ink.component+2/test]
// [spec:mw:def:bun-ink.ansi-api+3/test]
test('two themes differ only where their roles do, and a mounted theme change re-renders', async () => {
  const level = chalk.level;
  chalk.level = 3;
  try {
    const fixture = '# Title\n\nText `span` ==mark== [link](https://x.dev)\n\n> quoted\n\n- item\n\n| a |\n|---|\n| b |\n\n```rust\nfn main() {}\n```\n';
    const shared: AnsiTheme = {heading: {h1: {color: '#112233'}}, codeBlock: {bg: '#202020', label: '#303030'}, listBullet: '#404040'};
    const dark: AnsiTheme = {...shared, inlineCode: {bg: '#1e1e1e'}, mark: {fg: '#000000', bg: '#ffd700'}, link: {fg: '#61afef'},
      blockquote: {fg: '#abb2bf'}, tableBorder: '#5c6370', syntax: {keyword: '#c678dd'}};
    const light: AnsiTheme = {...shared, inlineCode: {bg: '#eeeeee'}, mark: {fg: '#000000', bg: '#fff59d'}, link: {fg: '#0451a5'},
      blockquote: {fg: '#444444'}, tableBorder: '#999999', syntax: {keyword: '#af00db'}};
    const render24 = (theme: AnsiTheme) => parseToAnsi(fixture, {width: 40, colorDepth: 24, theme});
    const darkChars = styledChars(render24(dark));
    const lightChars = styledChars(render24(light));
    expect(lightChars.map(({char}) => char).join('')).toBe(darkChars.map(({char}) => char).join(''));
    const changed = lightChars.filter((cell, index) => {
      const other = darkChars[index]!;
      return cell.fg !== other.fg || cell.bg !== other.bg || cell.bold !== other.bold || cell.dim !== other.dim;
    }).map(({char}) => char).join('');
    const keyword = availableLanguages().includes('rust') ? 'fn' : '';
    expect(changed).toBe(`spanmarklinkquoted┌───┐││├───┤││└───┘${keyword}`);
    expect(render24(dark)).not.toBe(parseToAnsi(fixture, {width: 40, colorDepth: 24}));

    const unfinished = (theme: AnsiTheme) => {
      using parser = new AnsiParser({width: 40, colorDepth: 24, theme});
      parser.pushStr(fixture);
      return visible(parser.renderAnsi());
    };
    const [darkView, lightView] = [unfinished(dark), unfinished(light)];
    const reparsed = spyOn(AnsiParser.prototype, 'pushStr');
    const restyled = spyOn(AnsiParser.prototype, 'setOptions');
    const ui = render(<Markdown source={fixture} complete={false} width={40} colorDepth={24} theme={dark} />);
    await until(() => expect(visible(ui.lastFrame()!)).toEqual(darkView));
    const pushes = reparsed.mock.calls.length;
    ui.rerender(<Markdown source={fixture} complete={false} width={40} colorDepth={24} theme={{...dark}} />);
    expect(restyled).not.toHaveBeenCalled();
    ui.rerender(<Markdown source={fixture} complete={false} width={40} colorDepth={24} theme={light} />);
    await until(() => expect(visible(ui.lastFrame()!)).toEqual(lightView));
    expect(restyled).toHaveBeenCalledTimes(1);
    expect(reparsed).toHaveBeenCalledTimes(pushes);
  } finally { chalk.level = level; }
});

// [spec:mw:req:bun-ink.component+2/test]
test('raw HTML option reaches the component', async () => {
  const ui = render(<Markdown source="Use the <Foo> component." rawHtml="literal" />);
  expect(frame(ui.lastFrame())).toBe('Use the <Foo> component.');
  ui.rerender(<Markdown source="Use the <Foo> component." />);
  await until(() => expect(frame(ui.lastFrame())).toBe('Use the  component.'));
});

// [spec:mw:req:bun-ink.component+2/test]
test('terminal hyperlinks survive Ink rendering', async () => {
  const ui = render(<Markdown source="[link](https://example.com)" hyperlinks />);
  await until(() => expect(frame(ui.lastFrame())).toBe('link'));
  expect(ui.lastFrame()).toContain('\x1b]8;;https://example.com');
});
