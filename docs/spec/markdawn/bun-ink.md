# Bun and Ink

The supported baseline is Bun 1.4.5, Ink 8 and React 19.3. The integration
uses the existing Rust ANSI renderer and wasm32-unknown-unknown bindings.
The package is named `@necessary/markdawn-ink`. Its root exports the Ink
component; `@necessary/markdawn-ink/ansi` exports the rendering API without
loading React or Ink. Standalone executable embedding is separate work.

## Package

> [spec:mw:req:bun-ink.package+1]
> A documented build MUST produce a package containing matched Wasm, JavaScript
> glue and TypeScript declarations. Both exports MUST load under the supported
> Bun version from any working directory, without a browser or network access
> at runtime. They MUST load the Wasm installed with the package, located
> relative to it at runtime: packaged JavaScript MUST NOT embed a path from the
> build machine, and the build MUST fail when it does. Generated bindings MUST
> be built with the wasm-bindgen version selected by Cargo.lock. Generated
> output MUST be excluded from source coverage.

## ANSI API

> [spec:mw:def:bun-ink.ansi-api+3]
> `parseToAnsi(source, options?)` returns an ANSI string. `AnsiParser` accepts
> options at construction and exposes `pushStr`, `finish`, `takeEvents`,
> `renderAnsi`, `setOptions`, `setSource` and `free`. Options are `width`
> (positive integer columns, omitted for unbounded output), `colorDepth`
> (`0`, `16`, `256` or `24`, default `256`; `0` is `ColorDepth::Plain`,
> output without any SGR sequence, as chalk emits at level 0),
> `hyperlinks` (default false), `highlight` (default true),
> `maxInputBytes` (positive integer, default 1048576), `rawHtml`
> (`'omit'` or `'literal'`, default `'omit'`) and `theme`, the roles of
> `[spec:mw:req:ansi.adapter.theme]` with each colour a `'#rrggbb'`
> string: `heading` (`h1`–`h6`, each `{color, bold, italic, rule}`),
> `inlineCode` and `mark` (`{fg, bg}`), `codeBlock` (`{fg, bg, label}`),
> `syntax` (a role name to a colour), `link` (`{fg, url}`), `blockquote`
> (`{bar, fg}`), `alert` (`{note, tip, important, warning, caution}`),
> `tableBorder`, `listBullet` and `thematicBreak`. Every theme field is
> optional; an unknown key or a malformed colour is an invalid option. Null
> options have the same meaning as omission. Invalid options raise a JS Error
> without changing the parser's existing options.
> `highlightToAnsi(code, language, options?)` renders code without Markdown:
> syntax colours for a packaged language, tabs expanded and lines wrapped to
> `width`, with no code-block label or background. It takes the same options;
> an unknown or unselected language, or `highlight: false`, returns the code
> uncoloured, and `maxInputBytes` limits the code.

> [spec:mw:req:bun-ink.streaming]
> Streaming events MUST be `{type: "upsert", id, provisional, ansi}` or
> `{type: "delete", id}`. IDs MUST be stable for replacements and represented
> as strings. A consumer maintains insertion order, replacing an existing ID
> without moving it and removing a deleted ID. `takeEvents` drains the queue.
> `finish` is idempotent and finalizes provisional blocks; pushing after finish
> raises an Error. The final reduced output MUST equal one-shot rendering.
> `setSource` replaces the source, finalizes it, and emits deletions for the old
> blocks before inserting the replacement. `setOptions` replaces render options
> and re-emits retained blocks with unchanged IDs and provisional flags; it MUST
> NOT require new source input to apply a resize. The input limit is fixed at
> construction and `setSource` retains it.

> [spec:mw:req:bun-ink.lifecycle]
> Expected input, option and lifecycle failures MUST surface as JS Errors,
> rather than panics. Input limits MUST apply across chunks and to replacement
> source. The public JS wrapper MUST reject use after disposal. `free` and
> `[Symbol.dispose]` MUST be idempotent and release the owned Wasm parser once.
> Strings passed in are copied before the call returns. Rendering MUST not
> write to stdout or change the terminal cursor.

> [spec:mw:req:bun-ink.fallbacks+1]
> ANSI rendering MUST preserve ordinary Markdown text and styles. Images use
> alt-text placeholders, math uses its source, diagrams remain fenced source,
> and raw HTML is omitted unless `rawHtml` is `'literal'`, which shows it as
> plain text. The Bun surface MUST treat literal control traffic as inert
> input, including literal raw HTML and `highlightToAnsi` code: escape,
> carriage-return and other terminal control characters are removed, except
> newline and tab. A tab is expanded to spaces by layout.
> This also applies inside `ansi` and `terminal` fences on the Bun surface;
> the native ANSI adapter's transcript support remains a separate facility.

## Layout and highlighting

> [spec:mw:req:bun-ink.overflow]
> The Rust renderer MUST own wrapping and measure the available width after
> list and quotation prefixes. Code preserves indentation and wraps at grapheme
> boundaries. Tables that cannot fit their natural column widths MUST render
> as labelled cells in row order, wrapping within the available width.
> Text MUST not be discarded to satisfy the width. A single grapheme or a
> structural prefix wider than the viewport may overflow rather than be split.
> Width changes MUST re-render from retained content, not already-wrapped text.

> [spec:mw:req:bun-ink.highlighting]
> ANSI syntax highlighting MUST consume SyntaxHighlighter and the shared
> capture-accent, span-priority and span-bounds policies. Invalid UTF-8 boundaries
> MUST be discarded. Unknown captures retain base colour. Highlight failures
> and unsupported languages MUST preserve plain source. Provider diagnostics
> MUST remain available through the adapter. Every generated colour MUST
> respect ColorDepth. The default Bun build includes Rust, JavaScript,
> TypeScript, TSX, JSON, Python and Bash. Consumers MUST be able to replace
> this selection through build features, including a build without grammars;
> no default selection may silently enable the entire language catalog.

## Modular grammars

> [spec:mw:req:bun-ink.grammar-modules]
> A Bun package MUST contain a grammar-free Markdown core and one separate
> Wasm provider artifact per selected language. The default selection remains
> Rust, JavaScript, TypeScript, TSX, JSON, Python and Bash; an empty selection
> MUST work. Providers MUST carry the same ntreesitter descriptors and queries
> as native plugins. A manifest MUST identify the selected providers and their
> aliases. Rebuilding with fewer languages MUST remove obsolete artifacts.
> Loading providers MUST share one Tree-sitter runtime and dynamic registry;
> each provider MUST NOT embed a separate highlighting engine.

> [spec:mw:req:bun-ink.grammar-loading]
> Bun MUST load a packaged grammar only when highlighting requests it or the
> caller explicitly preloads it. Imports, ordinary Markdown, unsupported
> languages and disabled highlighting MUST NOT load grammar modules. Loading
> MUST resolve package-relative local files without network access, cache
> successful loads by canonical language ID, and make late registrations
> visible to existing parsers. Aliases MUST resolve to the same module.
> Selected declared injection targets MUST be available when their parent is
> highlighted, with cycles bounded. Missing or invalid modules MUST preserve
> plain source and expose a diagnostic. Failed loads MUST permit an explicit
> retry. Published descriptors, their memory and function-table entries MUST
> remain valid for the registry lifetime. Public rendering APIs stay synchronous.

> [spec:mw:req:bun-ink.modularity-acceptance]
> Verification MUST exercise a package installed outside the checkout with
> networking disabled, zero modules loaded at import, demand loading and cache
> reuse, aliases, late registration, missing-module fallback, embedded-language
> highlighting and Ink streaming. The default, single-language and empty
> selections MUST be tested. Artifact inspection MUST prove that grammar code
> is separate from the core and providers do not contain a Tree-sitter runtime.

## Ink component

> [spec:mw:req:bun-ink.component+2]
> `Markdown` MUST accept either a `source` string or an
> `AsyncIterable<string>` as `stream`, plus render options, `color` and
> `dimColor` styling for its text, and an optional `onError` callback. These
> source forms are mutually exclusive. A `source` MUST be rendered during the
> render that receives it, so the first commit already carries its text: Ink
> writes a `<Static>` child once, at that commit. `complete` (default true)
> says whether `source` is the whole document. While it is false, text
> appended to the previous `source` MUST be parsed incrementally rather than
> from the start, the output is provisional, and becoming true finalizes the
> parser. A parser kept between renders MUST be created outside render, so a
> render React repeats or discards never owns one. Stream chunks MUST update
> provisional blocks using the ANSI event protocol and completion MUST
> finalize the parser. The rendered text MUST agree with the standalone ANSI
> API. `color` and `dimColor` apply as on Ink's `<Text>` and MUST persist
> across every styled run. Render options, `theme` included, are compared
> by value: a new but equal `theme` object does not re-render, and a
> changed one re-renders retained content as `setOptions` does, without
> restarting a stream or reparsing a growing source. The component MUST
> batch changes through React rather than write directly to stdout.

> [spec:mw:req:bun-ink.resize]
> Without an explicit width the component MUST follow Ink's stdout columns,
> falling back to 80 when no width is available. Terminal resize and render
> option changes MUST update retained content without restarting a stream.
> Ink MUST receive already-laid-out text without applying a second wrapping
> policy. A supplied width MUST be interpreted as the component's available
> content width, not the terminal's full width.

> [spec:mw:req:bun-ink.cleanup]
> Source or stream replacement and unmount MUST dispose of the owned parser.
> An obsolete stream MUST not update the replacement view or call its error
> handler. Its iterator's return method MUST be called when available, without
> waiting for a pending next call to resolve. Stream errors MUST reach onError
> when supplied, otherwise the component's render error boundary. React effect
> cleanup and remount MUST not leak or reuse a disposed parser.

## Acceptance

> [spec:mw:req:bun-ink.acceptance]
> A documented verification command MUST build and test the delivered package
> with real Wasm and Ink under Bun. It MUST cover independent-directory imports,
> one-shot/streaming equivalence, provisional updates and deletions, Unicode,
> highlighting and fallback, resize, errors, source replacement and cleanup.
> A runnable example MUST demonstrate both complete and streamed Markdown.
> TypeScript declarations MUST be type-checked with consumer examples. CI MUST
> run these checks; a mock of the Wasm or Ink surface is not acceptance evidence.
