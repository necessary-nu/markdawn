# ansi — escape handling, terminal emulation, ANSI adapter

Two independent contracts share one colour model and must not be
conflated:

- **Consuming** (ANSI in): `ansi_to_html` turns a byte stream carrying
  SGR + OSC 8 into an HTML fragment; `terminal` runs the same bytes
  through a real VT100 emulator and snapshots the visible grid.
- **Emitting** (ANSI out): `AnsiAdapter` walks a `Node<Ext>` tree and
  writes styled terminal text; `terminal::render_grid_ansi` re-encodes a
  snapshotted grid back to SGR.

`ansi_style` is the shared vocabulary both directions agree on. All
three modules sit behind the `ansi` feature; `terminal` additionally
behind `terminal`.

## Shared colour and cell-style model

> [spec:mw:def:ansi.style.color]
> A `Color` is one of `Named(u8)` (a 0–15 index covering SGR 30–37 /
> 90–97 and their background twins), `Palette(u8)` (an xterm 256-colour
> index) or `Rgb(u8, u8, u8)` (24-bit truecolour). Palette resolution is
> deferred to render time: `to_css` dispatches `Named` to the fixed
> xterm table, `Palette` to the 256-index arithmetic, and `Rgb` to a
> lowercase `#rrggbb` literal. `Named` is kept distinct from
> `Palette(0..=15)` so the SGR re-encoding direction can recover the
> short 30–37 / 90–97 forms.

> [spec:mw:def:ansi.style.cell-style]
> A `CellStyle` is the whole attribute state of one terminal cell:
> `fg` / `bg` as `Option<Color>` plus the independent booleans `bold`,
> `dim`, `italic`, `underline`, `strike`, `inverse`. It is `Copy` and
> its `Default` is the plain style (no colours, no attributes).
> `is_plain()` is defined as equality with that default, and is the
> single predicate both renderers use to decide whether any styling
> wrapper is needed at all.

> [spec:mw:sem:ansi.style.palette-resolution]
> `named_palette(n)` returns the xterm default for `n` in 0–15 (normals
> on 0–7, brights on 8–15) and the CSS keyword `inherit` for anything
> above 15, so an out-of-range index degrades to the ambient colour
> rather than a wrong one. `ansi256_css(n)` splits the 256-index space
> three ways: 0–15 delegate to `named_palette`; 16–231 form a 6×6×6
> cube whose per-channel level is `idx/36 % 6`, `idx/6 % 6`, `idx % 6`
> over `idx = n - 16`, each level `v` mapped to the byte `0` when `v`
> is 0 and `55 + 40v` otherwise; 232–255 form a 24-step grey ramp with
> all three channels set to `8 + 10 * (n - 232)`.

> [spec:mw:req:ansi.style.css-emission]
> `CellStyle::css` MUST emit declarations in a fixed order — `color`,
> `background`, `font-weight`, `opacity`, `font-style`,
> `text-decoration` — joined by `;` with no trailing semicolon, so two
> equal styles always produce byte-identical strings and run-coalescing
> can compare on the style rather than the text. `inverse` MUST be
> resolved by swapping `fg` and `bg` before emission, not by an extra
> declaration, because CSS has no inverse primitive. `underline` and
> `strike` MUST collapse into a single `text-decoration` declaration
> (`underline line-through` when both are set), since emitting two
> `text-decoration` declarations would leave only the last one live.
> Attributes with no CSS analogue emit nothing; `bold` is `700` and
> `dim` is `opacity: 0.6`.

## Consuming — SGR byte stream to HTML

> [spec:mw:def:ansi.to-html.entry]
> `ansi_to_html(source) -> String` drives a `vte::Parser` over the UTF-8
> bytes of `source` and returns an HTML *fragment* — styled `<span>`
> runs and OSC 8 `<a>` wrappers, with no enclosing element and no
> `<pre>`. It interprets exactly two things: SGR (a CSI whose final byte
> is `m`) and OSC 8. It is a code-block converter, not an emulator: it
> holds no grid, no cursor and no scroll region. Callers wanting the
> *rendered* result of cursor traffic must use `terminal` instead.

> [spec:mw:req:ansi.to-html.non-sgr-dropped]
> A CSI dispatch whose final byte is not `m` MUST be discarded
> immediately: no output bytes, no placeholder, and no mutation of the
> running `CellStyle`. Cursor movement, erase-display, scroll-region and
> mode-set sequences therefore vanish without disturbing the styled runs
> around them. The same applies to ESC and DCS dispatches, which have no
> handler at all on this writer.

> [spec:mw:req:ansi.to-html.sgr-params]
> The recognised SGR parameters are exactly: `0` reset-all; `1` bold;
> `2` dim; `3` italic; `4` underline; `7` inverse; `9` strike; `22`
> clearing bold *and* dim together; `23`, `24`, `27`, `29` clearing
> italic, underline, inverse, strike respectively; `30`–`37` foreground
> `Named(code - 30)`; `38` extended foreground; `39` foreground back to
> default (`None`); `40`–`47` background `Named(code - 40)`; `48`
> extended background; `49` background back to default; `90`–`97`
> foreground `Named(code - 90 + 8)`; `100`–`107` background
> `Named(code - 100 + 8)`. Every other parameter — including blink (5),
> conceal (8), double-underline (21), overline (53) and the
> underline-colour selectors (58/59) — MUST be skipped silently, without
> aborting the rest of the sequence and without emitting a marker. There
> is no separate "bright" flag: brightness is folded into the colour
> index, so `SGR 1` after `SGR 31` does not change the hue.

> [spec:mw:sem:ansi.to-html.sgr-accumulation]
> SGR parameters mutate one running `CellStyle` left to right, so within
> a single escape a later parameter overrides an earlier one. `0`
> appearing mid-list resets everything accumulated so far — including
> parameters from the *same* escape — and the parameters after it apply
> to the freshly-defaulted style, which makes `ESC[31;0;1m` bold and
> uncoloured. A parameterless `ESC[m` is treated as `SGR 0`. The style
> survives across printable text, newlines and dropped sequences; only
> an explicit reset, an attribute-clearing code or a colour-default code
> retires part of it, so a run left open at end of input simply ends.

> [spec:mw:req:ansi.to-html.extended-color+1]
> `38` and `48` MUST accept both SGR colour shapes, distinguished by
> whether the parameter carrying the selector also carries
> sub-parameters.
>
> In the semicolon form (`ESC[38;5;9m`, `ESC[38;2;r;g;bm`) the parameter
> holds only `38` or `48`, and the selector and operands MUST be consumed
> from the same parameter iterator the outer loop is walking. Selector
> `5` consumes one further parameter as a 256-palette index; selector `2`
> consumes three further parameters as R, G, B. For an unrecognised
> selector only the selector itself has been consumed, so the remaining
> parameters fall back to the outer loop and are re-read as ordinary SGR
> codes.
>
> In the colon form of ITU-T T.416 (`ESC[38:5:9m`, `ESC[38:2:r:g:bm`,
> `ESC[38:2::r:g:bm`) the selector and operands are sub-parameters of the
> `38` / `48` parameter itself, and MUST be read from there without
> touching the outer iterator — so a colon group is self-contained and
> the parameters after it are unaffected. Selector `2` admits both
> lengths: four operands are read as `2:r:g:b`, and five or more as
> `2:<colour-space>:r:g:b`, the colour-space id being ignored (it is
> conventionally written empty, which the parser reports as `0`).
>
> Both shapes narrow operands to `u8` by truncation, so values above 255
> wrap rather than erroring. If the operands are incomplete — the
> parameter list ends in the semicolon form, or the colon group is too
> short — the colour is left unchanged and the sequence ends quietly.
> The two shapes MUST agree: for any colour, the colon and semicolon
> spellings produce the same `Color`.

> [spec:mw:req:ansi.to-html.span-discipline]
> At most one `<span>` may be open at any point, and spans MUST NOT
> nest. A style change closes the open span before opening its
> replacement, so the `</span>` for a run is always emitted before the
> `<span>` of the next one and no interleaving is possible. A plain
> style opens nothing, so no empty `<span style="">` is ever produced
> and unstyled text stays bare. Opening is lazy — a style change alone
> does not emit a tag; the span materialises when the first printable
> character arrives — so a run of escapes with no text between them
> collapses to nothing. `finish` closes the open span before returning.

> [spec:mw:req:ansi.to-html.osc8+1]
> An OSC dispatch is acted on only when its first parameter is exactly
> `8`; every other OSC is dropped. The URL is the *third* parameter
> (index 2), matching the `ESC ] 8 ; params ; URL ST` shape; an absent
> or empty URL is the closing form and only closes the anchor. Opening
> and closing MUST both close any open `<span>` *before* touching the
> `<a>`, so spans always nest strictly inside anchors and never straddle
> the anchor boundary; `finish` likewise closes span before link.
>
> The URL MUST be checked against the scheme allow-list
> (`[spec:adv:req:markdown.url-allowlist]`) before it is emitted. A URL
> that fails yields an empty `href`; the `<a>` is still written, because
> suppressing it would leave the run with no closing tag and break the
> nesting invariant above. An accepted URL is escaped for `&`, `<` and
> `"` — `>` is deliberately not escaped, being inert inside a quoted
> attribute — and is otherwise passed through verbatim: no percent-
> encoding or normalisation is applied at this layer.

> [spec:mw:req:ansi.to-html.text-and-controls]
> Printable characters MUST be HTML-escaped for `&`, `<`, `>` and `"`
> only; `'` and everything else are emitted literally. Of the C0
> controls only `\n`, `\t` and `\r` survive, emitted as themselves;
> every other executed control byte is dropped. A newline MUST close the
> open span before it is written, so line breaks always sit outside
> styled runs and the fragment stays well-formed when a consumer splits
> it on `\n`. The running style is *not* reset by that close, so the
> next printable character reopens an equivalent span and colour carries
> across lines the way a terminal would show it.

## Consuming — annotated source pane

> [spec:mw:sem:ansi.annotated.labels]
> `ansi_to_annotated_source(source)` returns a fragment in which every
> escape is rendered as *visible text* wrapped in
> `<span class="ansi-esc">…</span>`, so a reader can inspect the
> sequences without a browser or terminal interpreting them. The label
> forms are: CSI → `ESC[` then parameters joined by `;` with
> sub-parameters joined by `:`, then the final byte; ESC → `ESC ` then
> the intermediates then the final byte; OSC → `OSC ` then parameters
> joined by `;` then ` ST`, with any byte that is neither ASCII-graphic
> nor space rendered as `^XX`; a C0 control other than `\n`, `\t`, `\r`
> → `^XX` in its own labelled span. Printable characters pass through
> with the same four-entity escaping as the rendering path, and `\n`,
> `\t`, `\r` are emitted literally so the source keeps its layout.

## Consuming — terminal grid emulation

> [spec:mw:def:ansi.term.grid]
> A `Cell` is one rendered grid position: `ch`, the string the terminal
> would draw there, plus the `CellStyle` it would draw it with. `ch` is
> a `String` rather than a `char` because a cell may hold a grapheme
> cluster, and because a wide character claims two consecutive cells
> with the second holding the empty string. A cell `is_blank` when its
> style is plain and its content is empty or a single space — the
> predicate both renderers use to trim trailing run-out. A `TermGrid` is
> an owned snapshot: `rows` × `cols` of `Cell`, the `(row, col)` cursor,
> an optional `title`, and the `alternate_screen` flag. `title` is
> always `None` on the current `vt100` 0.16, which exposes no OSC 0/2
> title accessor.

> [spec:mw:def:ansi.term.emulator]
> `TermEmulator` wraps a `vt100::Parser` over a fixed `rows` × `cols`
> grid with `scrollback` retained rows; `new()` is 24 × `DEFAULT_COLS`
> (80) with no scrollback. It is stateful and whole-buffer: `feed` /
> `feed_str` may be called any number of times, then `snapshot` takes an
> owned `TermGrid` of the *visible* screen. Because a real emulator is
> underneath, cursor movement, erase operations, scroll regions,
> line wrapping at `cols` and alternate-screen swaps all take effect on
> the grid instead of being dropped — the snapshot is what a human would
> see, not the literal byte stream. There is no streaming equivalent.

> [spec:mw:req:ansi.term.style-mapping+1]
> Snapshotting MUST carry `fg`, `bg`, `bold`, `dim`, `italic`,
> `underline` and `inverse` across from the emulator cell. Bold and dim
> are one exclusive intensity slot inside `vt100`, so unlike the
> byte-stream path — where they are independent booleans — a snapshotted
> cell is never both at once: the later of SGR 1 / SGR 2 wins and SGR 22
> clears whichever is live. `strike` MUST be left `false`
> unconditionally: `vt100` 0.16 carries no mode bit for SGR 9 and exposes
> no accessor, so the attribute is discarded inside the emulator before a
> snapshot can observe it, and a struck source run is snapshotted as
> plain in that one respect. Colour maps as `Default` → `None`, `Idx(n)` with
> `n < 16` → `Named(n)`, any other `Idx(n)` → `Palette(n)`, and
> `Rgb(r, g, b)` → `Rgb(r, g, b)`; the `n < 16` split is what lets the
> re-encoding direction recover short SGR forms. A cell with no contents
> yields an empty `ch`, and a position the emulator does not report
> yields the default `Cell`.

> [spec:mw:req:ansi.term.auto-size]
> `ansi_snapshot_grid` MUST clamp `cols` to at least 1, defaulting to
> `DEFAULT_COLS` (80) — the width is load-bearing because the emulator
> wraps on it. When `rows` is supplied the grid is clamped to at most
> `MAX_AUTO_ROWS` (200), at least 1, and returned at exactly that
> height with no trimming, so the caller's geometry is honoured
> verbatim. When `rows` is omitted the content is emulated at
> `MAX_AUTO_ROWS` and then trimmed to
> `max(final cursor row, last non-blank row) + 1` rows, so a transcript
> that painted three lines embeds as three rows rather than 200, while a
> program that parked the cursor below its output keeps that trailing
> space. The cursor row participates in the maximum precisely so the
> trim never cuts above where the next write would land.

## Emitting — grid to HTML and back to ANSI

> [spec:mw:req:ansi.term.html-runs]
> `render_grid_html` MUST trim each row at its last non-blank cell, so
> the 80-column padding of a snapshot does not become 80 columns of
> markup. Adjacent cells with *equal* styles MUST coalesce into one
> `<span>`: a span is closed when the style changes and reopened only if
> the new style is non-plain, so a plain run is emitted bare and a
> styled run is never split cell-by-cell. Cell content is escaped for
> the same four entities as the byte-stream path, and an empty `ch`
> renders as a single space so a wide character's trailing half does not
> shorten the line. Rows are joined by `\n` with no newline after the
> last row, leaving the enclosing `<pre>` to the caller.

> [spec:mw:sem:ansi.term.ansi-encoding]
> `render_grid_ansi` re-encodes a grid as SGR text using
> reset-then-set rather than differential updates: on every style change
> it writes `ESC[0m` first — including a change *into* a plain style —
> and then the new style's SGR only if that style is non-plain, and it
> writes a final `ESC[0m` at end of row when the row ended non-plain.
> Each run is therefore self-contained and no attribute can leak past
> its cell range. Rows are trimmed at the last non-blank cell, an empty
> `ch` becomes a space, and rows are joined by `\n` with none after the
> last. `style_to_sgr` orders parameters bold `1`, dim `2`, italic `3`,
> underline `4`, inverse `7`, strike `9`, then foreground, then
> background, joined by `;` inside one `ESC[…m`, and yields the empty
> string for a plain style. `color_to_sgr` encodes `Named(n)` with
> `n < 8` as `30 + n` / `40 + n`, `Named(n)` with `n >= 8` as
> `90 + (n - 8)` / `100 + (n - 8)`, `Palette(n)` as `38;5;n` / `48;5;n`,
> and `Rgb(r, g, b)` as `38;2;r;g;b` / `48;2;r;g;b`.

## Emitting — node tree to ANSI

> [spec:mw:def:ansi.adapter.surface+2]
> `AnsiAdapter<R>` renders a `Node<Ext>` tree to styled terminal text.
> It is stateless across renders — all configuration lives on the `Copy`
> `AnsiOptions` (`width`, `hyperlinks`, `color`, `raw_html`, `theme`)
> installed by `with_options` — so one adapter may be reused for any
> number of `render`, `render_node`, `render_many` and `render_code` calls.
> `render_code(language, source)` renders code alone: the highlighter's
> colours over the theme's code colour, with the tab expansion and
> wrapping of a fenced block's text but no label, band or indent. `render` maps a
> `StreamItem<Node<Ext>>` to a `StreamItem<String>`, passing `Delete`
> through untouched and preserving the emission's `id` and `provisional`
> flag. `Node::Custom` payloads are delegated to the `R: RenderAnsiCustom<Ext>`
> plug-in, which receives an `AnsiWalker` holding block and inline
> recursion as two closures so the custom renderer can recurse without
> holding a `&self` reference to the adapter. The default plug-in `()`
> rejects every payload with `AnsiError::UnsupportedCustomNode`;
> `AnsiError::Sink` carries a stringified downstream error from
> `AnsiSink`, the streaming wrapper symmetrical with `HtmlSink`.

> [spec:mw:req:ansi.adapter.color-depth+2]
> `ColorDepth` is `Plain` / `Basic16` / `Ansi256` / `TrueColor` and
> defaults to `Ansi256`. Every colour the adapter emits MUST pass through
> the quantiser for the configured depth before it is encoded as SGR, so
> no emitted sequence names a colour the target cannot show.
>
> `Plain` is for output that must carry no styling, as with `NO_COLOR` or
> chalk at level 0: the adapter MUST then emit no SGR sequence at all,
> neither colour nor attribute, so its output equals the other depths'
> with every SGR sequence removed. Text, wrapping, prefixes, table
> drawing and OSC 8 hyperlinks are unchanged. Code is not highlighted, so
> no grammar is consulted. A snapshotted `terminal` transcript is
> re-emitted unstyled, and an `ansi` block, or a `terminal` block passed
> through verbatim, loses its SGR sequences and appended reset while every
> other byte stays.
>
> The quantisation is: at `TrueColor` every colour passes through
> untouched. At `Ansi256` an `Rgb` becomes the nearest `Palette` entry
> and everything else passes through. At `Basic16` an `Rgb` becomes the
> nearest `Named` entry and a `Palette` becomes the nearest `Named`
> entry; `Named` is already 16-colour and never moves. Truecolour
> reaching `Basic16` MUST be quantised against the named entries
> directly rather than by way of the 256 cube, since quantising twice
> lands further from the requested hue.
>
> Nearest is least squared Euclidean distance over the RGB channels,
> against the same palette tables `ansi_style` resolves CSS with — there
> is no second colour table. `rgb_to_ansi256` searches indices 16–255:
> the 216-entry 6×6×6 cube and the 24-step grey ramp, but *not* the 16
> base entries, whose rendered values a terminal is free to retheme.
> `rgb_to_named` searches the 16 named entries, skipping any index the
> table leaves to the ambient colour. `ansi256_to_named` passes indices
> below 16 through unchanged and quantises the rest through their RGB
> triple. Ties resolve to the lowest index.
>
> Two emissions are load-bearing. The adapter's own palette is already
> 16-safe apart from the code-block band (`Palette(236)`) and the code
> span background (`Palette(237)`), which collapse to `Named(0)` at
> `Basic16`; every other adapter colour is a `Named` entry and so is
> byte-identical at all three depths. The colours that genuinely span
> the range are the *content's*: a `terminal` fenced block is
> snapshotted, and its cells' `fg` and `bg` MUST be quantised before
> `render_grid_ansi` re-encodes them, which is where a truecolour
> transcript is actually reduced.
>
> An `ansi` fenced block is exempt: `[spec:mw:req:ansi.adapter.code-block]`
> requires it verbatim, so its bytes reach the terminal at whatever depth
> the author wrote them, unless the depth is `Plain`.

> [spec:mw:req:ansi.adapter.reset-discipline+1]
> Every styled run the adapter opens MUST be closed explicitly, with the
> specific disable code of each attribute it set — `ESC[22m` for bold or
> dim, `ESC[23m` italic, `ESC[24m` underline, `ESC[27m` inverse, `ESC[29m`
> strikethrough, `ESC[39m` foreground, `ESC[49m` background — and never
> with `ESC[0m`. Each disable code MUST be its own escape sequence rather
> than a combined `ESC[22;39m`, because a caller's styling library
> re-opens an enclosing style by replacing exactly those sequences, as
> chalk does behind Ink's `<Text>`. A run opens only what the enclosing
> runs have not already set, and after a code that clears a whole group
> (22 clears bold and dim; 39 and 49 clear any colour) it MUST re-establish
> what the enclosing runs had set in that group, so nested runs — a code
> span inside a highlight, strong text inside a dim run — leave their
> surroundings styled as before. Wrapped lines close each open attribute
> the same way before the line break and re-open it after; styling that
> foreign escapes in content leave open is closed the same way at the end
> of the block. An attribute with no disable code may fall back to
> `ESC[0m`. `ansi` fences and `terminal` transcripts, which reproduce
> foreign styling verbatim, keep their own `ESC[0m` handling.

> [spec:mw:req:ansi.adapter.code-block+3]
> A fenced block dispatches on the first whitespace-delimited word of
> its info string, ignoring any further words. `ansi` means the literal
> is already styled and MUST be emitted verbatim, with a single
> `ESC[0m` appended when it does not already end in one so the style
> cannot leak into following blocks. `terminal` means the literal is a
> transcript: under the `terminal` feature it is run through the
> emulator and re-emitted from the final visible screen, discarding the
> cursor traffic entirely; without that feature it falls back to
> verbatim passthrough. At `ColorDepth::Plain` verbatim output keeps
> every byte except its SGR sequences and appends no reset. Any other info string (or none) is treated as
> source code: a language label line when a language is present, then
> each line prefixed with the code-block background (`ESC[48;5;236m`
> unless the theme sets one) and two spaces and terminated with
> `ESC[49m` before its newline, so the background band stops at the
> text rather than running to the terminal edge. All three
> forms guarantee a trailing newline and then a blank separator line.

> [spec:mw:req:ansi.adapter.theme]
> `AnsiOptions::theme` is an `AnsiTheme` whose every field is optional:
> an unset field keeps the adapter's default, so the default theme
> changes nothing. Its roles, with their defaults, are: for each heading
> level 1–6 a colour, bold, italic and a `━` rule under the heading
> (level 1 `Named(6)` with a rule, level 2 `Named(5)`, the rest
> uncoloured; all bold, none italic); inline code `fg` and `bg` (`bg`
> `Palette(237)`); code block `fg`, `bg` (`Palette(236)`) and language
> `label` (dim); link text `fg` and, in the `label (url)` form, `url`
> (both uncoloured); block quote `bar` (dim) and text `fg`; mark `fg` and
> `bg` (`Named(0)` on `Named(3)`); an alert colour per kind (note
> `Named(4)`, tip `Named(2)`, important `Named(3)`, warning `Named(1)`,
> caution `Named(9)`); and the table border, list bullet and thematic
> break colours (uncoloured, uncoloured, dim). A colour that replaces a
> dim default is drawn in that colour without dim.
>
> Syntax colours are set per `SyntaxRole`: keyword, string, number,
> comment, function, type, variable, constant, builtin, operator,
> punctuation, attribute, property, tag, meta, escape and label. A capture
> name resolves through its dotted prefixes, as the shared capture-accent
> policy does, to roles in order of specificity: `function.builtin`,
> `type.builtin`, `constant.builtin` and `variable.builtin` are builtin
> before function, type, constant or variable; `number` and `float` are
> number before constant; `property` and `tag` come before attribute. The
> first of those roles the theme colours wins. Otherwise the capture keeps
> its default colour from the capture-accent policy, and a capture with
> neither, like code no capture covers, takes the code block `fg`.
>
> Theme colours are quantised to the colour depth like any other, so
> `ColorDepth::Plain` still emits no SGR, and they are opened and closed
> under `[spec:mw:req:ansi.adapter.reset-discipline]`, block quote text
> included: its colour is re-opened after the bar on every line.

> [spec:mw:req:ansi.adapter.raw-html]
> Raw HTML, block or inline, MUST be omitted under `RawHtml::Omit`, the
> default. Under `RawHtml::Literal` it MUST be shown as its source text,
> unstyled and unescaped: inline HTML in place among its surrounding
> inlines, and an HTML block as a block of its own lines, wrapped like a
> paragraph's text, so prose such as `<Foo>` stays visible.

> [spec:mw:req:ansi.adapter.block-spacing]
> Every block MUST end with exactly one blank line. Containers (lists,
> list items, block quotes, alerts, definition descriptions, footnote
> definitions) drop the trailing blank lines of their content before
> adding their own, so nesting never stacks blank lines. A block quote's
> or alert's bar MUST mark blank lines inside it and MUST NOT continue
> past its last line of content. Items of a tight list MUST sit on
> consecutive lines, their paragraphs taking no blank line after them, as
> their HTML loses its `<p>`; a loose list separates items with a blank
> line. A list whose tightness is unknown is tight. A task item shows
> `[ ]` or `[x]` after its marker.

> [spec:mw:req:ansi.adapter.links]
> With `hyperlinks` enabled a link MUST be emitted as
> `ESC]8;;<destination>ESC\`, the link text, then the closing
> `ESC]8;;ESC\` — ST-terminated, not BEL-terminated. With `hyperlinks`
> disabled the text is emitted plain and followed by ` (<destination>)`
> so the URL stays readable on a terminal that would otherwise show the
> raw escape. The destination is written verbatim in both forms: it is
> neither escaped nor validated here, so a destination containing `ESC`
> or `ST` would terminate the sequence early.

> [spec:mw:req:ansi.adapter.wrapping+1]
> Column arithmetic MUST use Unicode terminal display width, treating wide
> characters and emoji sequences as their displayed columns, combining marks
> as zero additional columns, and complete ANSI CSI/OSC sequences as zero width.
> Wrapping MUST preserve text and styles, existing newlines and space runs,
> and MUST NOT split an escape sequence or grapheme cluster. Tabs expand to
> spaces at four-column stops. Width zero or no width means unbounded output.
> Overlong words may wrap at grapheme boundaries. A grapheme wider than the
> available width MUST remain whole even when it overflows that width.
