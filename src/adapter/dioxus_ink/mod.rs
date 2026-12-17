//! Native `dioxus-ink` terminal UI adapter — turns parsed markdown into
//! native `dioxus-ink` RSX trees (`column`, `row`, `text`, `newline`, etc.).
//!
//! Unlike the HTML [`super::dioxus`] adapter, every markdown construct maps to
//! `dioxus-ink` flexbox boxes and styled text nodes so components compose
//! directly inside interactive terminal apps and reflow automatically when the
//! parent box or terminal window resizes.
//!
//! ```ignore
//! use dioxus_ink::prelude::*;
//! use markdawn::dioxus_ink::{InkOptions, Markdown};
//!
//! #[component]
//! fn DocView(source: String) -> Element {
//!     rsx! {
//!         column { border_style: "round", padding_x: 1,
//!             Markdown { source, options: InkOptions::all() }
//!         }
//!     }
//! }
//! ```

#[cfg(feature = "dioxus-ink-graphics")]
mod graphics;
#[cfg(feature = "dioxus-ink-graphics")]
mod inline_gfx;
mod render;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
#[cfg(feature = "highlight")]
use std::cell::RefCell;

use dioxus_ink::prelude::*;

use crate::ext::CodeBlockRewriter;
#[cfg(feature = "highlight")]
use crate::highlight::{HighlightError, SyntaxHighlighter};
use crate::node::{AlertKind, Node};
use crate::parser::Parser;

/// Parser and terminal-rendering options for [`InkRenderer`] and [`Markdown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InkOptions {
    pub gfm: bool,
    pub math: bool,
    pub alerts: bool,
    pub highlights: bool,
    pub definition_lists: bool,
    /// Wrap safe link destinations in OSC 8 hyperlinks. When `false`, safe
    /// destinations are rendered inline as `label (url)`.
    pub hyperlinks: bool,
    /// When `true`, raw HTML is rendered verbatim as dimmed text; when `false`,
    /// raw HTML nodes are omitted.
    pub raw_html: bool,
}

impl Default for InkOptions {
    fn default() -> Self {
        Self {
            gfm: false,
            math: false,
            alerts: false,
            highlights: false,
            definition_lists: false,
            hyperlinks: true,
            raw_html: false,
        }
    }
}

impl InkOptions {
    /// Enable all markdown extensions supported by the terminal renderer.
    pub fn all() -> Self {
        Self {
            gfm: true,
            math: true,
            alerts: true,
            highlights: true,
            definition_lists: true,
            hyperlinks: true,
            raw_html: false,
        }
    }
}

/// Optional color overrides for [`InkRenderer`] and [`Markdown`].
///
/// Color strings use any `dioxus-ink` color name or specifier (named ANSI
/// colors like `"cyan"`, bright names like `"redBright"`, hex `"#61afef"`,
/// `"rgb(r,g,b)"`, or `"ansi256(n)"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InkTheme {
    pub text_fg: Option<Cow<'static, str>>,
    pub surface_bg: Option<Cow<'static, str>>,
    pub headings: [Option<Cow<'static, str>>; 6],
    pub inline_code_fg: Option<Cow<'static, str>>,
    pub inline_code_bg: Option<Cow<'static, str>>,
    pub code_block_fg: Option<Cow<'static, str>>,
    pub code_block_bg: Option<Cow<'static, str>>,
    pub code_block_header_bg: Option<Cow<'static, str>>,
    pub code_block_border: Option<Cow<'static, str>>,
    pub code_block_label: Option<Cow<'static, str>>,
    pub syntax_keyword: Option<Cow<'static, str>>,
    pub syntax_function: Option<Cow<'static, str>>,
    pub syntax_type: Option<Cow<'static, str>>,
    pub syntax_string: Option<Cow<'static, str>>,
    pub syntax_comment: Option<Cow<'static, str>>,
    pub syntax_constant: Option<Cow<'static, str>>,
    pub syntax_attribute: Option<Cow<'static, str>>,
    pub syntax_escape: Option<Cow<'static, str>>,
    pub syntax_label: Option<Cow<'static, str>>,
    pub link_fg: Option<Cow<'static, str>>,
    pub link_url: Option<Cow<'static, str>>,
    pub blockquote_bar: Option<Cow<'static, str>>,
    pub blockquote_fg: Option<Cow<'static, str>>,
    pub mark_fg: Option<Cow<'static, str>>,
    pub mark_bg: Option<Cow<'static, str>>,
    pub alert_note: Option<Cow<'static, str>>,
    pub alert_tip: Option<Cow<'static, str>>,
    pub alert_important: Option<Cow<'static, str>>,
    pub alert_warning: Option<Cow<'static, str>>,
    pub alert_caution: Option<Cow<'static, str>>,
    pub table_border: Option<Cow<'static, str>>,
    pub list_bullet: Option<Cow<'static, str>>,
    pub task_checked: Option<Cow<'static, str>>,
    pub task_unchecked: Option<Cow<'static, str>>,
    pub thematic_break: Option<Cow<'static, str>>,
}

impl Default for InkTheme {
    fn default() -> Self {
        Self {
            text_fg: None,
            surface_bg: None,
            headings: [
                Some(Cow::Borrowed("cyan")),
                Some(Cow::Borrowed("magenta")),
                None,
                None,
                None,
                None,
            ],
            inline_code_fg: Some(Cow::Borrowed("yellow")),
            inline_code_bg: None,
            code_block_fg: None,
            code_block_bg: None,
            code_block_header_bg: None,
            code_block_border: Some(Cow::Borrowed("gray")),
            code_block_label: Some(Cow::Borrowed("gray")),
            syntax_keyword: Some(Cow::Borrowed("magenta")),
            syntax_function: Some(Cow::Borrowed("blue")),
            syntax_type: Some(Cow::Borrowed("yellow")),
            syntax_string: Some(Cow::Borrowed("green")),
            syntax_comment: Some(Cow::Borrowed("gray")),
            syntax_constant: Some(Cow::Borrowed("cyan")),
            syntax_attribute: Some(Cow::Borrowed("yellow")),
            syntax_escape: Some(Cow::Borrowed("cyan")),
            syntax_label: Some(Cow::Borrowed("red")),
            link_fg: Some(Cow::Borrowed("cyan")),
            link_url: Some(Cow::Borrowed("gray")),
            blockquote_bar: Some(Cow::Borrowed("gray")),
            blockquote_fg: None,
            mark_fg: Some(Cow::Borrowed("black")),
            mark_bg: Some(Cow::Borrowed("yellow")),
            alert_note: Some(Cow::Borrowed("blue")),
            alert_tip: Some(Cow::Borrowed("green")),
            alert_important: Some(Cow::Borrowed("magenta")),
            alert_warning: Some(Cow::Borrowed("yellow")),
            alert_caution: Some(Cow::Borrowed("red")),
            table_border: Some(Cow::Borrowed("gray")),
            list_bullet: Some(Cow::Borrowed("cyan")),
            task_checked: Some(Cow::Borrowed("green")),
            task_unchecked: Some(Cow::Borrowed("gray")),
            thematic_break: Some(Cow::Borrowed("gray")),
        }
    }
}

impl InkTheme {
    pub(crate) fn heading_color(&self, level: u8) -> Option<&str> {
        let index = usize::from(level.clamp(1, 6)) - 1;
        self.headings[index].as_deref()
    }

    pub(crate) fn task_color(&self, checked: bool) -> Option<&str> {
        if checked {
            self.task_checked.as_deref()
        } else {
            self.task_unchecked.as_deref()
        }
    }

    pub(crate) fn alert_color(&self, kind: AlertKind) -> Option<&str> {
        match kind {
            AlertKind::Note => self.alert_note.as_deref(),
            AlertKind::Tip => self.alert_tip.as_deref(),
            AlertKind::Important => self.alert_important.as_deref(),
            AlertKind::Warning => self.alert_warning.as_deref(),
            AlertKind::Caution => self.alert_caution.as_deref(),
        }
    }
}

/// Plug-in for rendering `Node::Custom` payloads as `dioxus-ink` elements.
pub trait RenderInkCustom<Ext> {
    fn render_custom(&self, payload: &Ext, children: &[Node<Ext>]) -> Element;
}

impl<Ext> RenderInkCustom<Ext> for () {
    fn render_custom(&self, _payload: &Ext, _children: &[Node<Ext>]) -> Element {
        rsx! {}
    }
}

/// Stateful renderer that converts markdown source or `Node<Ext>` trees into
/// native `dioxus-ink` RSX elements.
pub struct InkRenderer<R = ()> {
    pub(crate) options: InkOptions,
    pub(crate) theme: InkTheme,
    pub(crate) custom: R,
    pub(crate) code_block_rewriters: Vec<Box<dyn CodeBlockRewriter>>,
    pub(crate) graphics_enabled: bool,
    pub(crate) cell_px: (u16, u16),
    pub(crate) max_graphic_cols: usize,
    pub(crate) max_graphic_rows: usize,
    pub(crate) max_width: Option<usize>,
    #[cfg(feature = "highlight")]
    pub(crate) highlighter: RefCell<Option<Box<dyn SyntaxHighlighter>>>,
    #[cfg(feature = "highlight")]
    pub(crate) highlight_diagnostics: RefCell<Vec<HighlightError>>,
}

impl Default for InkRenderer<()> {
    fn default() -> Self {
        Self::new(())
    }
}

impl<R> InkRenderer<R> {
    pub fn new(custom: R) -> Self {
        Self {
            options: InkOptions::default(),
            theme: InkTheme::default(),
            custom,
            code_block_rewriters: Vec::new(),
            graphics_enabled: false,
            cell_px: (10, 20),
            max_graphic_cols: 84,
            max_graphic_rows: 14,
            max_width: None,
            #[cfg(feature = "highlight")]
            highlighter: RefCell::new(None),
            #[cfg(feature = "highlight")]
            highlight_diagnostics: RefCell::new(Vec::new()),
        }
    }

    pub fn with_options(mut self, options: InkOptions) -> Self {
        self.options = options;
        self
    }

    pub fn with_theme(mut self, theme: InkTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Enable inline raster graphics (Sixel / Kitty) for MathML display blocks and images.
    pub fn with_graphics(mut self, enabled: bool, cell_px: (u16, u16)) -> Self {
        self.graphics_enabled = enabled;
        self.cell_px = cell_px;
        self
    }

    /// Constrain block layouts such as GFM tables to `max_width` terminal cells
    /// so wide columns wrap cleanly instead of clipping at the viewport edge.
    pub fn with_max_width(mut self, max_width: usize) -> Self {
        self.max_width = (max_width > 0).then_some(max_width);
        self
    }

    /// Override maximum terminal cell dimensions `(max_cols, max_rows)` for rendered graphics.
    pub fn with_graphic_bounds(mut self, max_cols: usize, max_rows: usize) -> Self {
        self.max_graphic_cols = max_cols.max(8);
        self.max_graphic_rows = max_rows.max(2);
        self
    }

    /// Register a code-block rewriter tried before syntax highlighting or
    /// plain code rendering.
    pub fn with_code_block_rewriter<W>(mut self, rewriter: W) -> Self
    where
        W: CodeBlockRewriter + 'static,
    {
        self.code_block_rewriters.push(Box::new(rewriter));
        self
    }

    /// Install a syntax highlighter for fenced code blocks.
    #[cfg(feature = "highlight")]
    pub fn with_highlighter<H>(self, highlighter: H) -> Self
    where
        H: SyntaxHighlighter + 'static,
    {
        *self.highlighter.borrow_mut() = Some(Box::new(highlighter));
        self
    }

    /// Drain non-fatal diagnostics recorded by the syntax highlighter.
    #[cfg(feature = "highlight")]
    pub fn take_highlight_diagnostics(&self) -> Vec<HighlightError> {
        std::mem::take(&mut *self.highlight_diagnostics.borrow_mut())
    }
}

impl<R> InkRenderer<R>
where
    R: RenderInkCustom<()>,
{
    /// Parse `source` and render the document as a native `dioxus-ink` tree.
    pub fn render(&self, source: &str) -> Element {
        let mut builder = Parser::<()>::builder();
        if self.options.gfm {
            builder = builder.with_gfm();
        }
        if self.options.math {
            builder = builder.with_math();
        }
        if self.options.alerts {
            builder = builder.with_alerts();
        }
        if self.options.highlights {
            builder = builder.with_highlights();
        }
        if self.options.definition_lists {
            builder = builder.with_definition_lists();
        }
        let mut parser = builder.build();
        let blocks = match parser.parse_full_at(source, 0) {
            Ok(blocks) => blocks,
            Err(_) => return rsx! {},
        };
        let nodes: Vec<Node<()>> = blocks.into_iter().map(|block| block.node).collect();
        self.render_nodes(&nodes)
    }
}

/// Drop-in `dioxus-ink` component for rendering markdown inside terminal RSX.
#[component]
pub fn Markdown(
    source: String,
    #[props(default)] options: InkOptions,
    #[props(default)] theme: InkTheme,
) -> Element {
    let proto = use_graphics_protocol();
    let cell_px = use_cell_size();
    InkRenderer::default()
        .with_options(options)
        .with_theme(theme)
        .with_graphics(proto != GraphicsProtocol::None, cell_px)
        .render(&source)
}

/// Alias for [`Markdown`] when importing alongside the HTML `dioxus` adapter.
pub use Markdown as InkMarkdown;

/// One-shot convenience wrapper around [`InkRenderer::default`]. For syntax
/// highlighting, custom themes, or extension nodes, build an [`InkRenderer`].
pub fn render_markdown(source: &str, options: InkOptions) -> Element {
    InkRenderer::default().with_options(options).render(source)
}

/// Render a single pre-parsed `Node` with a custom-extension renderer.
pub fn render_node<Ext, R>(node: &Node<Ext>, custom: &R) -> Element
where
    R: RenderInkCustom<Ext>,
{
    struct Borrow<'a, R>(&'a R);
    impl<R, Ext> RenderInkCustom<Ext> for Borrow<'_, R>
    where
        R: RenderInkCustom<Ext>,
    {
        fn render_custom(&self, payload: &Ext, children: &[Node<Ext>]) -> Element {
            self.0.render_custom(payload, children)
        }
    }
    InkRenderer::new(Borrow(custom)).render_node(node)
}
