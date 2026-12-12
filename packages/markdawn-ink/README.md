# Markdawn for Bun and Ink

Streaming Markdown rendered by Rust/WebAssembly. Supported baseline: Bun 1.4.5,
Ink 8 and React 19.3. The `/ansi` entry needs neither React nor Ink at runtime.

## Build

From the repository root, install Bun dependencies and build the package:

```sh
bun install --cwd packages/markdawn-ink --frozen-lockfile
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.0 --locked
bun run --cwd packages/markdawn-ink build
```

Highlighting needs Clang with a wasm32 backend and `llvm-ar`. On macOS, install
Homebrew LLVM (`brew install llvm`); the build detects it. Elsewhere, put Clang
on PATH, or set `CC_wasm32_unknown_unknown` and `AR_wasm32_unknown_unknown`.
The build uses wasm-pack to select the wasm-bindgen version from Cargo.lock.
It emits matching Wasm/glue, JavaScript and declarations into `wasm/` and `dist/`.
Rust release optimization is enabled; the optional wasm-opt pass is skipped.
Generated output is ignored by git and source coverage.

The core contains no grammars. Each selected language is a separate Wasm file
under `wasm/grammars/`, sharing the core's Tree-sitter runtime and dynamic
registry. The default package contains eight Wasm files: one core plus Rust,
JavaScript, TypeScript, TSX, JSON, Python and Bash. Importing the package loads
the core; a grammar loads on its first highlighted code block and is cached.

Replace the selection with language IDs from the ntreesitter catalog, or omit
all grammars. Selected injection dependencies load with their parent language:

```sh
bun run --cwd packages/markdawn-ink build --languages=rust,json
bun run --cwd packages/markdawn-ink build --languages=html,javascript
bun run --cwd packages/markdawn-ink build --languages=all
bun run --cwd packages/markdawn-ink build --languages=none
bun run --cwd packages/markdawn-ink build --dev
```

`--dev` speeds up core builds; grammar modules always use release optimization.
`wasm/build-info.json` records the selection and binding version;
`wasm/grammars/manifest.json` records provider identities, aliases and injections.
Rebuilding with a smaller selection removes obsolete grammar files.
`--languages=all` explicitly includes every language in the pinned ntreesitter
catalog, with each grammar still a separate module loaded on demand.
Building the full catalog is expensive: compiling Vim's generated parser with
LLVM 22 used about 14 GB of memory locally. Select only the languages you need
to reduce build time, compiler memory and package size.
No language catalog or Wasm download occurs at
runtime. All assets resolve relative to the installed package, independent of
working directory. Bundlers must preserve the adjacent `wasm/` directory.
Standalone `bun build --compile` embedding is not supported by this package.

Releases, built with every catalog grammar, are published to the `@necessary`
registry: with `@necessary:registry=https://pkg.necessary.nu/npm/` in the app's
`.npmrc`, run `bun add @necessary/markdawn-ink`. To create a local
distributable instead, run `bun pm pack` or `npm pack` in this directory (the
prepack step builds the release artifacts) and add the resulting `.tgz` to your
Bun app with `bun add /absolute/path/to/necessary-markdawn-ink-<version>.tgz`.
Install Ink 8 and React 19.3 in that app when using the component; they are
optional peers so ANSI-only consumers need not install them.

## Ink

```tsx
import {render} from 'ink';
import {Markdown} from '@necessary/markdawn-ink';

const app = render(<Markdown source="# Hello\n\n**Markdown** in your terminal." hyperlinks />);

async function* chunks() {
  yield '# Streamed\n\n';
  yield 'Markdown arriving in chunks.';
}
// Use a stable iterable instance across parent rerenders.
const stream = chunks();
app.rerender(<Markdown stream={stream} onError={error => console.error(error)} />);
```

Pass exactly one of `source` or `stream`. A `source` renders during the render
that receives it, so it works inside `<Static>`, which writes each child once.
For text that grows through React state, pass `complete={false}` until it is
whole: each render then parses only what was appended to the previous `source`,
and switching `complete` to true finalizes it.

```tsx
<Markdown source={text} complete={!streaming} dimColor />
```

`color` and `dimColor` style the whole document as on Ink's `<Text>`. Markdawn
closes each styled run with its specific reset (`22`, `23`, `39`, `49`, ...),
never a full `ESC[0m`, so the base style persists across bold, code and headings.
`width` defaults to Ink's stdout columns
(or 80 without a reported width). Supply your container's available content
width when embedding in a narrower layout. Resize and color/highlight changes
rerender retained content without restarting the iterator. Replacing the source
or unmounting releases the Wasm parser and calls the iterator's `return`, without
waiting for a pending `next`. Stream errors reach `onError`, or a React error
boundary when no callback is supplied.

Rust owns wrapping; Ink displays those lines. Wide emoji and combining sequences
stay whole. A structural prefix or single grapheme wider than the supplied width
can overflow. Code preserves indentation; wide tables become labeled cells.
Ink's output buffer omits trailing blank cells on each row.

## ANSI API

```ts
import {AnsiParser, parseToAnsi} from '@necessary/markdawn-ink/ansi';

const ansi = parseToAnsi('[website](https://example.com)', {hyperlinks: true});
using parser = new AnsiParser({width: 60});
parser.pushStr('Some **Markdown');
parser.pushStr('**.');
parser.finish();
const result = parser.renderAnsi();
```

Both APIs accept `width`, `colorDepth` (`0`, `16`, `256` or `24`, default
`256`), `hyperlinks` (default false), `highlight` (default true),
`maxInputBytes` (default 1 MiB) and `rawHtml` (`'omit'`, the default, or
`'literal'` to show raw HTML such as `<Foo>` as text). Explicit `undefined`
values use defaults. `colorDepth: 0` emits no SGR sequence at all, neither
colour nor bold or italic, to match chalk at level 0 when `NO_COLOR` is set or
output is not a terminal; layout, table drawing and OSC 8 hyperlinks are
unchanged, and code is left unhighlighted, so no grammar is loaded. OSC 8 hyperlinks make
labels clickable in supporting terminals; otherwise leave hyperlinks disabled
to display `label (url)`. `maxInputBytes` is fixed for each parser/component source.

`theme` replaces the default colours, for example to suit a light terminal.
Every field is optional and an unset one keeps its default; colours are
`'#rrggbb'` and are reduced to `colorDepth` like any other, so `colorDepth: 0`
still emits none. An unknown key or a malformed colour throws.

```ts
const light: AnsiTheme = {
  heading: {h1: {color: '#005f87', rule: true}, h2: {color: '#875f00', italic: true}},
  inlineCode: {fg: '#24292f', bg: '#eaeef2'},
  codeBlock: {fg: '#24292f', bg: '#f6f8fa', label: '#57606a'},
  syntax: {keyword: '#cf222e', string: '#0a3069', number: '#0550ae', comment: '#6e7781', function: '#8250df'},
  link: {fg: '#0969da', url: '#57606a'},
  blockquote: {bar: '#d0d7de', fg: '#57606a'},
  mark: {fg: '#24292f', bg: '#fff8c5'},
  alert: {note: '#0969da', warning: '#9a6700'},
  tableBorder: '#d0d7de', listBullet: '#57606a', thematicBreak: '#d0d7de',
};
parseToAnsi(source, {theme: light});
```

`heading` takes `h1` to `h6`, each with `color`, `bold`, `italic` and `rule`
(a `━` line underneath; only `h1` has one by default). `syntax` takes the roles
`keyword`, `string`, `number`, `comment`, `function`, `type`, `variable`,
`constant`, `builtin`, `operator`, `punctuation`, `attribute`, `property`, `tag`,
`meta`, `escape` and `label`. A capture takes its most specific role the theme
colours (`function.builtin` is `builtin` before `function`, `number` before
`constant`), then its default colour; code no role or default colours takes
`codeBlock.fg`. `<Markdown theme={…}>` compares the theme by value, so an
inline object does not re-render, while a changed theme restyles the retained
blocks without reparsing.

`takeEvents()` drains `{type: 'upsert', id, provisional, ansi}` and
`{type: 'delete', id}` events. IDs are strings. Reconcile them in an insertion-ordered
Map: replace existing values without moving their IDs, and remove deletions.
`setOptions()` replaces render options and re-emits retained blocks.
`setSource()` replaces and finalizes source, emitting deletions first.
`takeDiagnostics()` drains highlighting diagnostics. `finish()` and `free()` are
idempotent; all other methods reject use after disposal. The API never writes to
stdout. Strings and retained parsed content live in Wasm memory until disposal.
Rendering is synchronous; batching very small stream chunks reduces repeated
parsing and React updates. The Wasm module and compiled grammar registry are
shared for the life of the process; disposal releases parser-owned allocations.

To highlight code without Markdown (no fence label or background band):

```ts
import {highlightToAnsi} from '@necessary/markdawn-ink/ansi';

highlightToAnsi('-old\n+new', 'diff', {width: 80});
```

It takes the same options and returns the code uncoloured for a language the
build did not select. Add `diff` to `--languages` to include that grammar.

Grammar loading is synchronous and automatic. To preload a language before a
latency-sensitive render, or inspect what has loaded:

```ts
import {availableLanguages, loadedLanguages, loadLanguage} from '@necessary/markdawn-ink/ansi';

availableLanguages(); // IDs included in this package build
loadedLanguages();    // IDs loaded in this process
loadLanguage('rs');   // true; aliases share the canonical language's cache
```

`loadLanguage` returns false for an unselected or unknown language and throws
for a broken module. Rendering instead preserves plain source and records a
diagnostic in `AnsiParser.takeDiagnostics()`. Failed automatic loads are cached;
after repairing a missing or corrupt asset, `loadLanguage` explicitly retries.
Use `setOptions` to rerender an existing parser's retained blocks after loading.
Successful modules and their registry storage remain loaded for the process
lifetime. Unselected optional embedded languages retain plain text and produce
diagnostics; include their providers to highlight them.

Images use alt text, math and diagrams retain their source, and raw HTML is
omitted unless `rawHtml: 'literal'`. Literal terminal controls are removed
except newline and tab (expanded at four-column stops), including within `ansi`
and `terminal` fences. Unknown or unselected languages preserve plain code. Terminal output does not provide the
browser renderer's images, interactive widgets, or graphical diagrams.

## Verify and try it

```sh
bun run --cwd packages/markdawn-ink verify
bun run --cwd packages/markdawn-ink verify --languages=all
bun run --cwd packages/markdawn-ink example
```

Verification builds release artifacts, checks TypeScript (including a consumer
of the packed declarations), and runs the real Wasm/Ink tests. The tarball is
unpacked into a temporary consumer outside the checkout; its ANSI entry is
loaded without React/Ink installed, then its root entry renders through Ink.
Network fetches are blocked in those consumers; Ink's embedded data-URL Wasm
remains allowed. No Wasm or Ink implementation is mocked.

The example displays complete and streamed documents; Ctrl-C exits. CI runs the
same verification command for the default grammars, `--languages=none`,
`--languages=rust`, and `--languages=html,javascript` for embedded-language
highlighting, plus `--languages=all` for the full catalog. Every selected language
is exercised with an upstream source fixture, both in isolation and with all
selected grammars registered together. The checks cover demand loading, aliases,
cache reuse, late
registration and recovery from missing or corrupt module files.
Use `verify --dev` for faster local iteration. Unit and
integration checks can be rerun after a build with `bun test` in this directory.
