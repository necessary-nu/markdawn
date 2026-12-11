import React, {Component, StrictMode, type ReactNode} from 'react';
import {afterEach, expect, mock, spyOn, test} from 'bun:test';
import {Text} from 'ink';
import {cleanup, render} from 'ink-testing-library';
import {Markdown} from './index';
import {AnsiParser, parseToAnsi, type AnsiOptions} from './ansi';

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

// [spec:mw:req:bun-ink.component/test]
// [spec:mw:req:bun-ink.resize/test]
test('complete documents and narrow Unicode match the ANSI renderer', async () => {
  const source = '# Title\n\n> - **wide 漢字** and 👩‍💻\n\n```rust\nfn main() {}\n```\n';
  const ui = render(<Markdown source={source} width={16} hyperlinks />);
  await until(() => expect(frame(ui.lastFrame())).toBe(expected(source, {width: 16, hyperlinks: true})));
  ui.rerender(<Markdown source="漢👩‍💻" width={1} />);
  await until(() => expect(frame(ui.lastFrame())).toBe('漢\n👩‍💻'));
});

// [spec:mw:req:bun-ink.component/test]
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
    ui.unmount();
    await until(() => expect(released).toHaveBeenCalledTimes(2));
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
});

// [spec:mw:req:bun-ink.cleanup/test]
test('strict effect remount disposes each parser', async () => {
  const created = spyOn(AnsiParser.prototype, 'setSource');
  const released = spyOn(AnsiParser.prototype, 'free');
  try {
    const ui = render(<StrictMode><Markdown source="strict mode" /></StrictMode>);
    await until(() => expect(frame(ui.lastFrame())).toBe('strict mode'));
    ui.unmount();
    await until(() => expect(released.mock.calls.length).toBeGreaterThanOrEqual(1));
    expect(new Set(released.mock.contexts)).toEqual(new Set(created.mock.contexts));
    expect(released.mock.contexts.length).toBe(new Set(released.mock.contexts).size);
  } finally { released.mockRestore(); }
});

// [spec:mw:req:bun-ink.component/test]
test('terminal hyperlinks survive Ink rendering', async () => {
  const ui = render(<Markdown source="[link](https://example.com)" hyperlinks />);
  await until(() => expect(frame(ui.lastFrame())).toBe('link'));
  expect(ui.lastFrame()).toContain('\x1b]8;;https://example.com');
});
