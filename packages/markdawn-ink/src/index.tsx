import {useLayoutEffect, useMemo, useRef, useState} from 'react';
import {Box, Text, useStdout, type TextProps} from 'ink';
import {AnsiParser, parseToAnsi, type AnsiOptions, type AnsiTheme} from './ansi';

export type MarkdownProps = AnsiOptions & Pick<TextProps, 'color' | 'dimColor'> & {
  onError?: (error: Error) => void;
} & (
  | {
    source: string;
    /** False while `source` is still growing: appended text is then parsed incrementally. Default true. */
    complete?: boolean;
    stream?: never;
  }
  | {source?: never; complete?: never; stream: AsyncIterable<string>}
);

type View = {ansi: string; error?: Error};
type Session = {
  parser: AnsiParser;
  blocks: Map<string, string>;
  options: AnsiOptions;
  active: boolean;
  iterator?: AsyncIterator<string>;
};
// A parser kept between renders while a `source` grows.
type Retained = {
  parser: AnsiParser;
  blocks: Map<string, string>;
  options: AnsiOptions;
  source: string;
  complete: boolean;
};

function errorFrom(value: unknown): Error {
  return value instanceof Error ? value : new Error(String(value));
}

function reconcile(session: {parser: AnsiParser; blocks: Map<string, string>}): string {
  for (const event of session.parser.takeEvents()) {
    if (event.type === 'upsert') session.blocks.set(event.id, event.ansi);
    else session.blocks.delete(event.id);
  }
  return [...session.blocks.values()].join('');
}

// A generator may be suspended in next(); waiting for return() would retain
// the Wasm parser indefinitely. Late resolutions are guarded by active.
// [spec:mw:req:bun-ink.cleanup]
function close(session: Session): void {
  if (!session.active) return;
  session.active = false;
  session.parser.free();
  try { void Promise.resolve(session.iterator?.return?.()).catch(() => {}); }
  catch { /* Cleanup cannot report errors from an obsolete source. */ }
}

function retain(source: string, complete: boolean, options: AnsiOptions): Retained {
  const retained = {parser: new AnsiParser(options), blocks: new Map(), options, source, complete};
  try {
    retained.parser.pushStr(source);
    if (complete) retained.parser.finish();
    reconcile(retained);
    return retained;
  } catch (error) {
    retained.parser.free();
    throw error;
  }
}

// Moves `retained` to `source` in place; when the parser is unfinished and
// `source` extends its text, only the extension is parsed. False when the
// input limit differs, or unfinished text does not extend the parser's.
function advance(retained: Retained, source: string, complete: boolean, options: AnsiOptions): boolean {
  if (retained.options.maxInputBytes !== options.maxInputBytes) return false;
  if (retained.source !== source || retained.complete !== complete) {
    if (!retained.complete && source.startsWith(retained.source)) {
      retained.parser.pushStr(source.slice(retained.source.length));
      if (complete) retained.parser.finish();
    } else if (complete) {
      retained.parser.setSource(source);
    } else {
      return false;
    }
    retained.source = source;
    retained.complete = complete;
  }
  if (retained.options !== options) {
    retained.parser.setOptions(options);
    retained.options = options;
  }
  return true;
}

// Rendering a source happens during render, not in an effect: Ink writes a
// <Static> child once, at its first commit, before any effect has run.
// A parser is only retained by a commit-phase effect, so a render React
// discards or repeats never leaks one; without it, complete text is parsed
// in one shot and unfinished text through a parser released at once.
// [spec:mw:req:bun-ink.component+2]
function renderSource(current: {current: Retained | null}, source: string, complete: boolean, options: AnsiOptions): View {
  try {
    const retained = current.current;
    if (retained && advance(retained, source, complete, options)) return {ansi: reconcile(retained)};
    if (complete) return {ansi: parseToAnsi(source, options)};
    const temporary = retain(source, complete, options);
    try { return {ansi: [...temporary.blocks.values()].join('')}; }
    finally { temporary.parser.free(); }
  } catch (error) {
    return {ansi: '', error: errorFrom(error)};
  }
}

function release(current: {current: Retained | null}): void {
  current.current?.parser.free();
  current.current = null;
}

// [spec:mw:req:bun-ink.resize]
function useColumns(): number {
  const {stdout} = useStdout();
  const read = () => {
    const value = (stdout as typeof stdout & {columns?: number}).columns;
    return typeof value === 'number' && Number.isInteger(value) && value > 0 ? value : 80;
  };
  const [columns, setColumns] = useState(read);
  useLayoutEffect(() => {
    const resize = () => setColumns(read());
    resize();
    stdout.on('resize', resize);
    return () => { stdout.off('resize', resize); };
  }, [stdout]);
  return columns;
}

// [spec:mw:req:bun-ink.component+2]
// [spec:mw:req:bun-ink.cleanup]
// [spec:mw:req:bun-ink.resize]
export function Markdown({
  source, stream, complete = true, width, colorDepth, hyperlinks, highlight, maxInputBytes, rawHtml, theme, onError, color, dimColor,
}: MarkdownProps) {
  const columns = useColumns();
  // A theme written inline is a new object each render; only a different
  // value may re-render retained blocks.
  const themeKey = theme == null ? '' : JSON.stringify(theme);
  const options = useMemo(() => ({width: width ?? columns, colorDepth, hyperlinks, highlight, maxInputBytes, rawHtml,
    theme: themeKey ? JSON.parse(themeKey) as AnsiTheme : undefined}),
  [width, columns, colorDepth, hyperlinks, highlight, maxInputBytes, rawHtml, themeKey]);
  const latest = useRef({options, onError});
  latest.current = {options, onError};
  const current = useRef<Session | null>(null);
  const retained = useRef<Retained | null>(null);
  const [streamView, setStreamView] = useState<View>({ansi: ''});
  const exclusive = (source === undefined) !== (stream === undefined);
  const sourceView = useMemo(() => exclusive && source !== undefined ? renderSource(retained, source, complete, options) : undefined,
    [exclusive, source, complete, options]);

  function report(error: unknown): void {
    const value = errorFrom(error);
    if (latest.current.onError) {
      try { latest.current.onError(value); }
      catch (callbackError) { setStreamView(previous => ({...previous, error: errorFrom(callbackError)})); }
    } else {
      setStreamView(previous => ({...previous, error: value}));
    }
  }

  useLayoutEffect(() => () => release(retained), []);

  // Keep a parser only while text is still arriving; complete text has
  // nothing left to parse incrementally.
  useLayoutEffect(() => {
    if (source === undefined || complete || !exclusive) return;
    const kept = retained.current;
    if (kept && kept.source === source && kept.complete === complete && kept.options === options) return;
    release(retained);
    try { retained.current = retain(source, complete, options); }
    catch { /* The render already surfaced this error. */ }
  }, [exclusive, source, complete, options]);

  useLayoutEffect(() => {
    if (sourceView?.error && latest.current.onError) report(sourceView.error);
  }, [sourceView]);

  useLayoutEffect(() => {
    setStreamView(previous => previous.ansi === '' && !previous.error ? previous : {ansi: ''});
    let session: Session | undefined;
    try {
      if (!exclusive) throw new TypeError('Provide exactly one of source or stream');
      if (stream === undefined) return;
      session = {parser: new AnsiParser(latest.current.options), blocks: new Map(), options: latest.current.options, active: true};
      current.current = session;
      session.iterator = stream[Symbol.asyncIterator]();
      const owner = session;
      void (async () => {
        try {
          while (owner.active) {
            const result = await owner.iterator!.next();
            if (!owner.active) return;
            if (result.done) owner.parser.finish();
            else owner.parser.pushStr(result.value);
            setStreamView({ansi: reconcile(owner)});
            if (result.done) return;
          }
        } catch (error) {
          if (owner.active) report(error);
        }
      })();
    } catch (error) {
      report(error);
      if (session) close(session);
    }
    return () => {
      if (session) close(session);
      if (current.current === session) current.current = null;
    };
  }, [stream, exclusive]);

  useLayoutEffect(() => {
    const session = current.current;
    if (!session?.active || session.options === options) return;
    try {
      session.parser.setOptions(options);
      session.options = options;
      setStreamView({ansi: reconcile(session)});
    } catch (error) { report(error); }
  }, [options]);

  if (streamView.error) throw streamView.error;
  if (sourceView?.error && !onError) throw sourceView.error;
  const ansi = sourceView?.ansi ?? streamView.ansi;
  // Include unavoidable wide graphemes/prefixes in Yoga's width so Ink's
  // truncation never cuts Rust's already-laid-out lines.
  const layoutWidth = ansi.split('\n').reduce((width, line) => Math.max(width, Bun.stringWidth(line)), 1);
  return (
    <Box width={layoutWidth} flexShrink={0}>
      <Text wrap="truncate-end" color={color} dimColor={dimColor}>{ansi}</Text>
    </Box>
  );
}
