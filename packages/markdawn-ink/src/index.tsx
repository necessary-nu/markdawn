import {useLayoutEffect, useMemo, useRef, useState} from 'react';
import {Box, Text, useStdout} from 'ink';
import {AnsiParser, type AnsiOptions} from './ansi';

export type MarkdownProps = AnsiOptions & {
  onError?: (error: Error) => void;
} & ({source: string; stream?: never} | {source?: never; stream: AsyncIterable<string>});

type View = {ansi: string; error?: Error};
type Session = {
  parser: AnsiParser;
  blocks: Map<string, string>;
  options: AnsiOptions;
  active: boolean;
  iterator?: AsyncIterator<string>;
};

function errorFrom(value: unknown): Error {
  return value instanceof Error ? value : new Error(String(value));
}

function reconcile(session: Session): string {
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

// [spec:mw:req:bun-ink.component]
// [spec:mw:req:bun-ink.cleanup]
// [spec:mw:req:bun-ink.resize]
export function Markdown({source, stream, width, colorDepth, hyperlinks, highlight, maxInputBytes, onError}: MarkdownProps) {
  const columns = useColumns();
  const options = useMemo(() => ({width: width ?? columns, colorDepth, hyperlinks, highlight, maxInputBytes}),
    [width, columns, colorDepth, hyperlinks, highlight, maxInputBytes]);
  const latest = useRef({options, onError});
  latest.current = {options, onError};
  const current = useRef<Session | null>(null);
  const [view, setView] = useState<View>({ansi: ''});

  function report(error: unknown): void {
    const value = errorFrom(error);
    if (latest.current.onError) {
      try { latest.current.onError(value); }
      catch (callbackError) { setView(previous => ({...previous, error: errorFrom(callbackError)})); }
    } else {
      setView(previous => ({...previous, error: value}));
    }
  }

  useLayoutEffect(() => {
    setView({ansi: ''});
    let session: Session | undefined;
    try {
      if ((source === undefined) === (stream === undefined)) throw new TypeError('Provide exactly one of source or stream');
      session = {parser: new AnsiParser(latest.current.options), blocks: new Map(), options: latest.current.options, active: true};
      current.current = session;
      if (source !== undefined) {
        session.parser.setSource(source);
        setView({ansi: reconcile(session)});
      } else {
        session.iterator = stream![Symbol.asyncIterator]();
        const owner = session;
        void (async () => {
          try {
            while (owner.active) {
              const result = await owner.iterator!.next();
              if (!owner.active) return;
              if (result.done) owner.parser.finish();
              else owner.parser.pushStr(result.value);
              setView({ansi: reconcile(owner)});
              if (result.done) return;
            }
          } catch (error) {
            if (owner.active) report(error);
          }
        })();
      }
    } catch (error) {
      report(error);
      if (session) close(session);
    }
    return () => {
      if (session) close(session);
      if (current.current === session) current.current = null;
    };
  }, [source, stream]);

  useLayoutEffect(() => {
    const session = current.current;
    if (!session?.active || session.options === options) return;
    try {
      session.parser.setOptions(options);
      session.options = options;
      setView({ansi: reconcile(session)});
    } catch (error) { report(error); }
  }, [options]);

  if (view.error) throw view.error;
  // Include unavoidable wide graphemes/prefixes in Yoga's width so Ink's
  // truncation never cuts Rust's already-laid-out lines.
  const layoutWidth = view.ansi.split('\n').reduce((width, line) => Math.max(width, Bun.stringWidth(line)), 1);
  return <Box width={layoutWidth} flexShrink={0}><Text wrap="truncate-end">{view.ansi}</Text></Box>;
}
