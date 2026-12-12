//! ANSI adapter — walks a `Node<Ext>` tree and emits a string of
//! styled text suitable for terminals (16/256/truecolor SGR + OSC 8
//! hyperlinks).
//!
//! Follows the same shape as `adapter/html.rs` / `adapter/typst.rs`:
//! `AnsiAdapter<R>` + `RenderAnsiCustom<Ext>` plug-in + closure-based
//! `AnsiWalker` for custom renderers that need to recurse into their
//! own children. `AnsiSink` for streaming use.
//!
//! Only code that emits bytes is in here. ANSI *parsing* (e.g. for
//! rendering a `` ```ansi `` code block into HTML) lives in the
//! top-level `ansi_to_html` module.

use core::{
    cell::{Cell, RefCell},
    fmt,
};

use crate::ansi_style::{
    CellStyle, Color, ansi256_to_named, color_to_sgr, rgb_to_ansi256, rgb_to_named,
};
use crate::node::{Emission, Node, StreamItem};
use crate::sink::Sink;

#[path = "ansi_block.rs"]
mod block;

mod highlight;
mod layout;
mod theme;
use layout::{strip_sgr, visible_len, write_wrapped};

pub use crate::ansi_style::Color as AnsiColor;
pub use theme::{
    AlertTheme, AnsiTheme, CodeBlockTheme, ColorPair, HeadingTheme, LinkTheme, QuoteTheme,
    SyntaxRole, SyntaxTheme,
};

/// Errors surfaced by the ANSI adapter or its streaming sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiError {
    UnsupportedCustomNode,
    Sink(String),
}

impl fmt::Display for AnsiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedCustomNode => f.write_str("custom node renderer not configured"),
            Self::Sink(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for AnsiError {}

/// Target terminal's color depth. Callers pick based on environment
/// detection; the adapter downgrades truecolor to the nearest 256 or
/// 16 entry as needed so output stays readable on older terminals.
// Every colour the render path emits goes through `downgrade` first, so
// the adapter's own palette-index backgrounds collapse to named entries
// under `Basic16` and a `terminal` transcript's truecolour cells are
// quantised before they are re-encoded.
// [spec:mw:req:ansi.adapter.color-depth+2]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorDepth {
    /// No SGR at all, neither colours nor attributes such as bold, for
    /// output that must carry no styling (`NO_COLOR`, chalk at level 0).
    /// Layout and OSC 8 hyperlinks are unaffected.
    Plain,
    Basic16,
    #[default]
    Ansi256,
    TrueColor,
}

/// What the adapter does with raw HTML, which a terminal cannot render.
// [spec:mw:def:ansi.adapter.surface+2]
// [spec:mw:req:ansi.adapter.raw-html]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RawHtml {
    #[default]
    Omit,
    /// Show the HTML source as plain text, so prose such as `<Foo>`
    /// stays visible.
    Literal,
}

/// Render configuration.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnsiOptions {
    /// Available terminal columns. `None` or zero leaves output unbounded.
    pub width: Option<usize>,
    /// Emit OSC 8 hyperlinks (supported by iTerm2, WezTerm, VTE, Kitty,
    /// GNOME Terminal 3.26+, Windows Terminal). Falls back to
    /// `text (url)` when disabled.
    pub hyperlinks: bool,
    /// Terminal's colour depth. Defaults to 256-colour.
    pub color: ColorDepth,
    /// Raw HTML handling. Defaults to omitting it.
    pub raw_html: RawHtml,
    /// Colours replacing the adapter's defaults.
    pub theme: AnsiTheme,
}

impl AnsiOptions {
    /// The adapter's own defaults, which enable hyperlinks.
    const ADAPTER: Self = Self {
        width: None,
        hyperlinks: true,
        color: ColorDepth::Ansi256,
        raw_html: RawHtml::Omit,
        theme: AnsiTheme::DEFAULT,
    };
}

/// Renderer plug-in for `Node::Custom<Ext>` payloads — the ANSI
/// equivalent of `RenderHtmlCustom<Ext>`.
pub trait RenderAnsiCustom<Ext> {
    fn render_custom(
        &self,
        payload: &Ext,
        children: &[Node<Ext>],
        out: &mut String,
        walker: &AnsiWalker<'_, Ext>,
    ) -> Result<(), AnsiError>;
}

impl<Ext> RenderAnsiCustom<Ext> for () {
    fn render_custom(
        &self,
        _payload: &Ext,
        _children: &[Node<Ext>],
        _out: &mut String,
        _walker: &AnsiWalker<'_, Ext>,
    ) -> Result<(), AnsiError> {
        Err(AnsiError::UnsupportedCustomNode)
    }
}

/// Recursion helper handed to custom renderers. Two closures — one for
/// block-level children, one for inline — let the custom implementer
/// call back into the adapter without holding a `&self` reference to
/// the adapter type (which would make the trait impl self-referential).
pub struct AnsiWalker<'a, Ext> {
    #[allow(clippy::type_complexity)]
    walk_block: &'a dyn Fn(&Node<Ext>, &mut String) -> Result<(), AnsiError>,
    #[allow(clippy::type_complexity)]
    walk_inlines: &'a dyn Fn(&[Node<Ext>], &mut String) -> Result<(), AnsiError>,
}

impl<'a, Ext> AnsiWalker<'a, Ext> {
    pub fn write_block(&self, node: &Node<Ext>, out: &mut String) -> Result<(), AnsiError> {
        (self.walk_block)(node, out)
    }
    pub fn write_inlines(&self, nodes: &[Node<Ext>], out: &mut String) -> Result<(), AnsiError> {
        (self.walk_inlines)(nodes, out)
    }
}

// [spec:mw:def:ansi.adapter.surface+2]
pub struct AnsiAdapter<R = ()> {
    custom: R,
    options: AnsiOptions,
    indent: Cell<usize>,
    /// Attributes the enclosing runs have set at the current write position.
    style: Cell<CellStyle>,
    highlighter: RefCell<highlight::HighlightState>,
}

impl Default for AnsiAdapter<()> {
    fn default() -> Self {
        Self::new()
    }
}

impl AnsiAdapter<()> {
    pub fn new() -> Self {
        Self::with_custom_renderer(())
    }

    pub fn with_custom_renderer<Custom>(custom: Custom) -> AnsiAdapter<Custom> {
        AnsiAdapter {
            custom,
            indent: Cell::new(0),
            style: Cell::default(),
            highlighter: RefCell::default(),
            options: AnsiOptions::ADAPTER,
        }
    }
}

const BOLD: CellStyle = CellStyle {
    fg: None,
    bg: None,
    bold: true,
    dim: false,
    italic: false,
    underline: false,
    strike: false,
    inverse: false,
};
const DIM: CellStyle = CellStyle {
    bold: false,
    dim: true,
    ..BOLD
};
const ITALIC: CellStyle = CellStyle {
    bold: false,
    italic: true,
    ..BOLD
};

/// Quantise `color` down to what `depth` can actually show.
// Truecolour reaches 16 colours in one step rather than by way of the
// 256 cube: routing through the intermediate would quantise twice and
// land further from the requested hue.
// [spec:mw:req:ansi.adapter.color-depth+2]
fn downgrade(color: Color, depth: ColorDepth) -> Option<Color> {
    match depth {
        ColorDepth::Plain => None,
        ColorDepth::TrueColor => Some(color),
        ColorDepth::Ansi256 => Some(match color {
            Color::Rgb(r, g, b) => Color::Palette(rgb_to_ansi256(r, g, b)),
            other => other,
        }),
        ColorDepth::Basic16 => Some(match color {
            Color::Rgb(r, g, b) => Color::Named(rgb_to_named(r, g, b)),
            Color::Palette(n) => Color::Named(ansi256_to_named(n)),
            other => other,
        }),
    }
}

impl<R> AnsiAdapter<R> {
    pub fn with_options(mut self, options: AnsiOptions) -> Self {
        self.options = options;
        self
    }

    fn width(&self) -> Option<usize> {
        self.options
            .width
            .filter(|&width| width > 0)
            .map(|width| width.saturating_sub(self.indent.get()).max(1))
    }

    fn indented<T>(&self, columns: usize, render: impl FnOnce() -> T) -> T {
        let previous = self.indent.get();
        self.indent.set(previous.saturating_add(columns));
        let result = render();
        self.indent.set(previous);
        result
    }

    fn write_text(&self, text: &str, out: &mut String) {
        let indent = self.indent.get();
        write_wrapped(
            text,
            indent,
            self.width().map(|w| w + indent).unwrap_or(0),
            out,
        );
    }

    /// SGR parameter text for `color` at the configured depth, if that
    /// depth shows colour.
    // [spec:mw:req:ansi.adapter.color-depth+2]
    fn sgr_color(&self, color: Color, bg: bool) -> Option<String> {
        downgrade(color, self.options.color).map(|color| color_to_sgr(color, bg))
    }

    /// One escape setting every attribute of `style`, or nothing for a
    /// plain style.
    fn sgr_open(&self, style: CellStyle) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, code) in [
            (style.bold, "1"),
            (style.dim, "2"),
            (style.italic, "3"),
            (style.underline, "4"),
            (style.inverse, "7"),
            (style.strike, "9"),
        ] {
            if on {
                parts.push(code.into());
            }
        }
        parts.extend(style.fg.and_then(|color| self.sgr_color(color, false)));
        parts.extend(style.bg.and_then(|color| self.sgr_color(color, true)));
        if parts.is_empty() {
            String::new()
        } else {
            format!("\x1b[{}m", parts.join(";"))
        }
    }

    /// Write `content` inside a run that adds `run` to the enclosing style.
    // A run opens only what the enclosing style lacks, and closes each of
    // those attributes with its own disable code, one escape per code: a
    // caller's styling library re-opens its style by replacing exactly
    // those sequences (chalk, behind Ink's `<Text>`, does), and `ESC[0m`
    // or a combined `ESC[22;39m` would defeat it. 22, 39 and 49 clear a
    // whole group, so whatever the enclosing style had set in that group
    // is re-established after them.
    // [spec:mw:req:ansi.adapter.reset-discipline+1]
    // [spec:mw:req:ansi.adapter.color-depth+2]
    fn styled<T>(
        &self,
        run: CellStyle,
        out: &mut String,
        content: impl FnOnce(&mut String) -> T,
    ) -> T {
        if self.options.color == ColorDepth::Plain {
            return content(out);
        }
        let outer = self.style.get();
        let added = CellStyle {
            fg: run.fg.filter(|&color| outer.fg != Some(color)),
            bg: run.bg.filter(|&color| outer.bg != Some(color)),
            bold: run.bold && !outer.bold,
            dim: run.dim && !outer.dim,
            italic: run.italic && !outer.italic,
            underline: run.underline && !outer.underline,
            strike: run.strike && !outer.strike,
            inverse: run.inverse && !outer.inverse,
        };
        out.push_str(&self.sgr_open(added));
        let result = self.assume(run, || content(out));
        let mut restore = CellStyle::default();
        if added.bold || added.dim {
            out.push_str("\x1b[22m");
            restore.bold = outer.bold;
            restore.dim = outer.dim;
        }
        for (on, code) in [
            (added.italic, "\x1b[23m"),
            (added.underline, "\x1b[24m"),
            (added.inverse, "\x1b[27m"),
            (added.strike, "\x1b[29m"),
        ] {
            if on {
                out.push_str(code);
            }
        }
        if added.fg.is_some() {
            out.push_str("\x1b[39m");
            restore.fg = outer.fg;
        }
        if added.bg.is_some() {
            out.push_str("\x1b[49m");
            restore.bg = outer.bg;
        }
        out.push_str(&self.sgr_open(restore));
        result
    }

    /// Run `render` as inside a run of `style` whose escapes the caller
    /// writes, so nested runs restore it when they close.
    fn assume<T>(&self, run: CellStyle, render: impl FnOnce() -> T) -> T {
        let outer = self.style.get();
        self.style.set(CellStyle {
            fg: run.fg.or(outer.fg),
            bg: run.bg.or(outer.bg),
            bold: outer.bold || run.bold,
            dim: outer.dim || run.dim,
            italic: outer.italic || run.italic,
            underline: outer.underline || run.underline,
            strike: outer.strike || run.strike,
            inverse: outer.inverse || run.inverse,
        });
        let result = render();
        self.style.set(outer);
        result
    }

    /// Each line of `body` in its own run of `style`, so the style survives
    /// the prefixes a container writes between lines.
    // [spec:mw:req:ansi.adapter.theme]
    fn tint_lines(&self, style: CellStyle, body: &str) -> String {
        if style == CellStyle::default() {
            return body.to_owned();
        }
        body.split('\n')
            .map(|line| {
                if line.is_empty() {
                    String::new()
                } else {
                    self.run(style, line)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Dim, unless the theme gives the role a colour of its own.
    // [spec:mw:req:ansi.adapter.theme]
    fn dim_or(&self, color: Option<Color>) -> CellStyle {
        match color {
            Some(color) => CellStyle {
                fg: Some(color),
                ..CellStyle::default()
            },
            None => DIM,
        }
    }

    fn run(&self, style: CellStyle, text: &str) -> String {
        let mut out = String::new();
        self.styled(style, &mut out, |out| out.push_str(text));
        out
    }

    pub fn render<Ext>(&self, item: StreamItem<Node<Ext>>) -> Result<StreamItem<String>, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        match item {
            StreamItem::Upsert(emission) => Ok(StreamItem::Upsert(Emission {
                id: emission.id,
                provisional: emission.provisional,
                node: self.render_node(&emission.node)?,
            })),
            StreamItem::Delete { id } => Ok(StreamItem::Delete { id }),
        }
    }

    pub fn render_node<Ext>(&self, node: &Node<Ext>) -> Result<String, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut out = String::new();
        self.write_block(node, &mut out)?;
        Ok(out)
    }

    pub fn render_many<Ext>(&self, nodes: &[Node<Ext>]) -> Result<String, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut out = String::new();
        for n in nodes {
            self.write_block(n, &mut out)?;
        }
        Ok(out)
    }

    /// `source` alone as code in `language`: syntax colours from the
    /// configured highlighter, then the same tab expansion and wrapping
    /// as a fenced block's text, without its label, band or indent. An
    /// unknown language or a missing highlighter leaves the text plain;
    /// highlighting failures are kept as diagnostics.
    // [spec:mw:req:bun-ink.highlighting]
    pub fn render_code(&self, language: &str, source: &str) -> String {
        let mut out = String::new();
        self.write_text(&self.highlight_code(Some(language), source), &mut out);
        out
    }

    fn write_inlines<Ext>(&self, nodes: &[Node<Ext>], out: &mut String) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        for n in nodes {
            self.write_inline(n, out)?;
        }
        Ok(())
    }

    // [spec:mw:req:ansi.adapter.reset-discipline+1]
    // [spec:mw:req:ansi.adapter.theme]
    fn write_inline<Ext>(&self, node: &Node<Ext>, out: &mut String) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        match node {
            Node::Text { text, .. } => out.push_str(text),
            Node::Emphasis { children, .. } => {
                self.styled(ITALIC, out, |out| self.write_inlines(children, out))?
            }
            Node::Strong { children, .. } => {
                self.styled(BOLD, out, |out| self.write_inlines(children, out))?
            }
            Node::Strikethrough { children, .. } => {
                let strike = CellStyle {
                    strike: true,
                    ..CellStyle::default()
                };
                self.styled(strike, out, |out| self.write_inlines(children, out))?
            }
            Node::Subscript { children, .. } => {
                out.push('_');
                out.push('{');
                self.write_inlines(children, out)?;
                out.push('}');
            }
            Node::Superscript { children, .. } => {
                out.push('^');
                out.push('{');
                self.write_inlines(children, out)?;
                out.push('}');
            }
            Node::Highlight { children, .. } => {
                let mark = self.options.theme.mark;
                let marked = CellStyle {
                    fg: Some(mark.fg.unwrap_or(Color::Named(0))),
                    bg: Some(mark.bg.unwrap_or(Color::Named(3))),
                    ..CellStyle::default()
                };
                self.styled(marked, out, |out| self.write_inlines(children, out))?
            }
            // ST-terminated, not BEL-terminated. `destination` is
            // written verbatim in both forms — neither escaped nor
            // validated, so an ESC in it would end the sequence early.
            // [spec:mw:req:ansi.adapter.links]
            Node::Link {
                destination,
                children,
                ..
            } => {
                let link = self.options.theme.link;
                let label = CellStyle {
                    fg: link.fg,
                    ..CellStyle::default()
                };
                if self.options.hyperlinks {
                    out.push_str("\x1b]8;;");
                    out.push_str(destination);
                    out.push_str("\x1b\\");
                    self.styled(label, out, |out| self.write_inlines(children, out))?;
                    out.push_str("\x1b]8;;\x1b\\");
                } else {
                    self.styled(label, out, |out| self.write_inlines(children, out))?;
                    out.push_str(" (");
                    let url = CellStyle {
                        fg: link.url,
                        ..CellStyle::default()
                    };
                    out.push_str(&self.run(url, destination));
                    out.push(')');
                }
            }
            Node::Image { alt, .. } => {
                out.push_str("[img: ");
                out.push_str(alt);
                out.push(']');
            }
            Node::CodeSpan { code, .. } => {
                let theme = self.options.theme.inline_code;
                let span = CellStyle {
                    fg: theme.fg,
                    bg: Some(theme.bg.unwrap_or(Color::Palette(237))),
                    ..CellStyle::default()
                };
                out.push_str(&self.run(span, code));
            }
            Node::MathInline { math, .. } => {
                out.push('$');
                out.push_str(math);
                out.push('$');
            }
            Node::SoftBreak { .. } => out.push(' '),
            Node::HardBreak { .. } => out.push('\n'),
            Node::FootnoteRef { number, .. } => {
                out.push_str(&self.run(DIM, &format!("[{number}]")));
            }
            // [spec:mw:req:ansi.adapter.raw-html]
            Node::Html { html, .. } => {
                if self.options.raw_html == RawHtml::Literal {
                    out.push_str(html);
                }
            }
            Node::Custom {
                payload, children, ..
            } => self.write_custom(payload, children, out)?,
            Node::Paragraph { .. }
            | Node::Heading { .. }
            | Node::BlockQuote { .. }
            | Node::List { .. }
            | Node::Item { .. }
            | Node::TaskItem { .. }
            | Node::Table { .. }
            | Node::TableRow { .. }
            | Node::TableCell { .. }
            | Node::CodeBlock { .. }
            | Node::MathBlock { .. }
            | Node::ThematicBreak { .. }
            | Node::Alert { .. }
            | Node::DefinitionList { .. }
            | Node::DefinitionTerm { .. }
            | Node::DefinitionDescription { .. }
            | Node::FootnoteDefinition { .. }
            | Node::FootnoteSection { .. }
            | Node::Document { .. } => self.write_block(node, out)?,
        }
        Ok(())
    }
}

/// Streaming sink wrapper (symmetrical with `HtmlSink` / `TypstSink`).
// [spec:mw:def:ansi.adapter.surface+2]
pub struct AnsiSink<S, R = ()> {
    inner: S,
    adapter: AnsiAdapter<R>,
}

impl<S> AnsiSink<S, ()> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            adapter: AnsiAdapter::new(),
        }
    }
}

impl<S, R> AnsiSink<S, R> {
    pub fn with_custom_renderer(inner: S, custom: R) -> Self {
        Self {
            inner,
            adapter: AnsiAdapter::<()>::with_custom_renderer(custom),
        }
    }

    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S, R, Ext> Sink<Node<Ext>> for AnsiSink<S, R>
where
    S: Sink<String>,
    S::Error: fmt::Display,
    R: RenderAnsiCustom<Ext>,
{
    type Error = AnsiError;

    fn emit(&mut self, item: StreamItem<Node<Ext>>) -> Result<(), Self::Error> {
        let rendered = self.adapter.render(item)?;
        self.inner
            .emit(rendered)
            .map_err(|e| AnsiError::Sink(e.to_string()))
    }
}

// --- helpers ----------------------------------------------------------

#[cfg(test)]
mod tests;
