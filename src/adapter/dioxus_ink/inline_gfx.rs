use dioxus_ink::{PixelImage, prelude::*};
use unicode_width::UnicodeWidthStr;

use super::{InkRenderer, RenderInkCustom, graphics};
use crate::node::Node;

#[derive(Clone, Default)]
pub(crate) struct InlineStyle<'a> {
    pub(crate) color: Option<&'a str>,
    pub(crate) bg: Option<&'a str>,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) dim: bool,
    pub(crate) underline: bool,
    pub(crate) strikethrough: bool,
    pub(crate) hyperlink: Option<&'a str>,
}

enum FlowItem<'a> {
    Text {
        text: String,
        style: InlineStyle<'a>,
    },
    Graphic {
        image: PixelImage,
        cols: usize,
        rows: usize,
    },
    Custom(Element),
}

impl<R> InkRenderer<R> {
    fn inline_math_fg(&self) -> &str {
        self.theme
            .text_fg
            .as_deref()
            .or(self.theme.code_block_fg.as_deref())
            .filter(|c| c.starts_with('#'))
            .unwrap_or("#f1f2f8")
    }

    fn inline_bg_rgb(&self) -> Option<[u8; 3]> {
        graphics::parse_hex_rgb(self.theme.surface_bg.as_deref())
    }

    pub(crate) fn has_inline_graphic<Ext>(&self, nodes: &[Node<Ext>]) -> bool {
        if !self.graphics_enabled {
            return false;
        }
        nodes.iter().any(|node| self.node_has_inline_graphic(node))
    }

    fn node_has_inline_graphic<Ext>(&self, node: &Node<Ext>) -> bool {
        match node {
            Node::MathInline { math, .. } => graphics::render_inline_math_graphic(
                math,
                self.inline_math_fg(),
                self.inline_bg_rgb(),
                self.cell_px,
                self.max_graphic_cols,
            )
            .is_some(),
            Node::Image { destination, .. } => graphics::render_inline_image_graphic(
                destination,
                self.inline_bg_rgb(),
                self.cell_px,
                self.max_graphic_cols,
            )
            .is_some(),
            Node::Emphasis { children, .. }
            | Node::Strong { children, .. }
            | Node::Strikethrough { children, .. }
            | Node::Subscript { children, .. }
            | Node::Superscript { children, .. }
            | Node::Highlight { children, .. }
            | Node::Link { children, .. } => {
                children.iter().any(|c| self.node_has_inline_graphic(c))
            }
            _ => false,
        }
    }

    /// Measure inline content width taking rendered inline math/image cell widths into account.
    pub(crate) fn inlines_graphic_width<Ext>(&self, nodes: &[Node<Ext>]) -> usize {
        let mut max_line = 0usize;
        let mut cur_line = 0usize;
        for node in nodes {
            self.measure_inline_width(node, &mut cur_line, &mut max_line);
        }
        max_line.max(cur_line).max(1)
    }

    fn measure_inline_width<Ext>(
        &self,
        node: &Node<Ext>,
        cur_line: &mut usize,
        max_line: &mut usize,
    ) {
        match node {
            Node::MathInline { math, .. } => {
                if let Some((_, cols, _)) = graphics::render_inline_math_graphic(
                    math,
                    self.inline_math_fg(),
                    self.inline_bg_rgb(),
                    self.cell_px,
                    self.max_graphic_cols,
                ) {
                    *cur_line += cols;
                } else {
                    *cur_line += math.width() + 2;
                }
            }
            Node::Image {
                destination, alt, ..
            } => {
                if let Some((_, cols, _)) = graphics::render_inline_image_graphic(
                    destination,
                    self.inline_bg_rgb(),
                    self.cell_px,
                    self.max_graphic_cols,
                ) {
                    *cur_line += cols;
                } else {
                    *cur_line += alt.width() + 7;
                }
            }
            Node::Text { text, .. } => add_multiline_width(text, cur_line, max_line),
            Node::CodeSpan { code, .. } => add_multiline_width(code, cur_line, max_line),
            Node::SoftBreak { .. } => *cur_line += 1,
            Node::HardBreak { .. } => {
                *max_line = (*max_line).max(*cur_line);
                *cur_line = 0;
            }
            Node::FootnoteRef { number, .. } => *cur_line += format!("[{number}]").width(),
            Node::Subscript { children, .. } | Node::Superscript { children, .. } => {
                *cur_line += 2;
                for c in children {
                    self.measure_inline_width(c, cur_line, max_line);
                }
                *cur_line += 1;
            }
            Node::Emphasis { children, .. }
            | Node::Strong { children, .. }
            | Node::Strikethrough { children, .. }
            | Node::Highlight { children, .. }
            | Node::Link { children, .. }
            | Node::Custom { children, .. } => {
                for c in children {
                    self.measure_inline_width(c, cur_line, max_line);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn render_inline_graphic_flow<Ext>(
        &self,
        children: &[Node<Ext>],
        base: InlineStyle<'_>,
        justify: &str,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let mut lines: Vec<Vec<FlowItem<'_>>> = vec![Vec::new()];
        for child in children {
            self.collect_flow_items(child, &base, &mut lines);
        }
        let surface_bg = self.theme.surface_bg.as_deref();

        if lines.len() == 1 {
            let items = lines.pop().unwrap_or_default();
            return render_flow_row(items, surface_bg, justify);
        }

        rsx! {
            column { width: "100%",
                for items in lines {
                    {render_flow_row(items, surface_bg, justify)}
                }
            }
        }
    }

    fn collect_flow_items<'a, Ext>(
        &'a self,
        node: &'a Node<Ext>,
        style: &InlineStyle<'a>,
        lines: &mut Vec<Vec<FlowItem<'a>>>,
    ) where
        R: RenderInkCustom<Ext>,
    {
        match node {
            Node::Text { text, .. } => push_word_tokens(text, style, lines),
            Node::Emphasis { children, .. } => {
                let mut next = style.clone();
                next.italic = true;
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
            }
            Node::Strong { children, .. } => {
                let mut next = style.clone();
                next.bold = true;
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
            }
            Node::Strikethrough { children, .. } => {
                let mut next = style.clone();
                next.strikethrough = true;
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
            }
            Node::Subscript { children, .. } => {
                let mut next = style.clone();
                next.dim = true;
                push_raw_text("_{", &next, lines);
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
                push_raw_text("}", &next, lines);
            }
            Node::Superscript { children, .. } => {
                let mut next = style.clone();
                next.dim = true;
                push_raw_text("^{", &next, lines);
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
                push_raw_text("}", &next, lines);
            }
            Node::Highlight { children, .. } => {
                let mut next = style.clone();
                next.color = self.theme.mark_fg.as_deref().or(next.color);
                next.bg = self.theme.mark_bg.as_deref().or(next.bg);
                for c in children {
                    self.collect_flow_items(c, &next, lines);
                }
            }
            Node::CodeSpan { code, .. } => {
                let mut next = style.clone();
                next.color = self.theme.inline_code_fg.as_deref().or(next.color);
                next.bg = self.theme.inline_code_bg.as_deref().or(next.bg);
                push_raw_text(code, &next, lines);
            }
            Node::Link {
                destination,
                children,
                ..
            } => {
                let safe = crate::url_safety::is_safe_url(destination)
                    && !destination.chars().any(char::is_control);
                if !safe {
                    for c in children {
                        self.collect_flow_items(c, style, lines);
                    }
                    return;
                }
                let mut link_style = style.clone();
                link_style.color = self.theme.link_fg.as_deref().or(link_style.color);
                link_style.underline = true;
                if self.options.hyperlinks {
                    link_style.hyperlink = Some(destination.as_str());
                    for c in children {
                        self.collect_flow_items(c, &link_style, lines);
                    }
                } else {
                    for c in children {
                        self.collect_flow_items(c, &link_style, lines);
                    }
                    push_raw_text(" (", style, lines);
                    let mut url_style = style.clone();
                    url_style.color = self.theme.link_url.as_deref().or(url_style.color);
                    push_raw_text(destination, &url_style, lines);
                    push_raw_text(")", style, lines);
                }
            }
            Node::MathInline { math, .. } => {
                if let Some((image, cols, rows)) = graphics::render_inline_math_graphic(
                    math,
                    self.inline_math_fg(),
                    self.inline_bg_rgb(),
                    self.cell_px,
                    self.max_graphic_cols,
                ) {
                    if let Some(line) = lines.last_mut() {
                        line.push(FlowItem::Graphic { image, cols, rows });
                    }
                } else {
                    let mut next = style.clone();
                    next.color = self.theme.inline_code_fg.as_deref().or(Some("cyan"));
                    push_raw_text(&format!("${math}$"), &next, lines);
                }
            }
            Node::Image {
                destination, alt, ..
            } => {
                if let Some((image, cols, rows)) = graphics::render_inline_image_graphic(
                    destination,
                    self.inline_bg_rgb(),
                    self.cell_px,
                    self.max_graphic_cols,
                ) {
                    if let Some(line) = lines.last_mut() {
                        line.push(FlowItem::Graphic { image, cols, rows });
                    }
                } else {
                    let mut next = style.clone();
                    next.dim = true;
                    push_raw_text(&format!("[img: {alt}]"), &next, lines);
                }
            }
            Node::SoftBreak { .. } => push_raw_text(" ", style, lines),
            Node::HardBreak { .. } => lines.push(Vec::new()),
            Node::FootnoteRef { number, .. } => {
                let mut next = style.clone();
                next.dim = true;
                push_raw_text(&format!("[{number}]"), &next, lines);
            }
            Node::Html { html, .. } => {
                if self.options.raw_html {
                    let mut next = style.clone();
                    next.dim = true;
                    push_word_tokens(html, &next, lines);
                }
            }
            Node::Custom {
                payload, children, ..
            } => {
                if let Some(line) = lines.last_mut() {
                    line.push(FlowItem::Custom(
                        self.custom.render_custom(payload, children),
                    ));
                }
            }
            _ => {}
        }
    }
}

fn render_flow_row(items: Vec<FlowItem<'_>>, surface_bg: Option<&str>, justify: &str) -> Element {
    rsx! {
        row { flex_wrap: "wrap", align_items: "center", justify_content: justify,
            for item in items {
                match item {
                    FlowItem::Text { text, style } => {
                        let content = if let Some(url) = style.hyperlink {
                            format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
                        } else {
                            text
                        };
                        rsx! {
                            text {
                                color: style.color,
                                background_color: style.bg,
                                bold: style.bold,
                                italic: style.italic,
                                dim_color: style.dim,
                                underline: style.underline,
                                strikethrough: style.strikethrough,
                                "{content}"
                            }
                        }
                    }
                    FlowItem::Graphic { image, cols, rows } => rsx! {
                        row {
                            width: cols,
                            height: rows,
                            flex_shrink: 0,
                            graphic: image,
                            background_color: surface_bg,
                        }
                    },
                    FlowItem::Custom(el) => el,
                }
            }
        }
    }
}

fn push_raw_text<'a>(s: &str, style: &InlineStyle<'a>, lines: &mut Vec<Vec<FlowItem<'a>>>) {
    if s.is_empty() {
        return;
    }
    if let Some(line) = lines.last_mut() {
        line.push(FlowItem::Text {
            text: s.to_owned(),
            style: style.clone(),
        });
    }
}

/// Keep leading whitespace as its own token so it stays attached to any
/// preceding inline graphic rather than indenting a wrapped continuation line.
fn push_word_tokens<'a>(s: &str, style: &InlineStyle<'a>, lines: &mut Vec<Vec<FlowItem<'a>>>) {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let lead_start = i;
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i > lead_start {
        push_raw_text(&s[lead_start..i], style, lines);
    }

    while i < len {
        let start = i;
        while i < len && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        push_raw_text(&s[start..i], style, lines);
    }
}

fn add_multiline_width(text: &str, cur_line: &mut usize, max_line: &mut usize) {
    let mut parts = text.split('\n');
    if let Some(first) = parts.next() {
        *cur_line += first.width();
    }
    for part in parts {
        *max_line = (*max_line).max(*cur_line);
        *cur_line = part.width();
    }
}
