#[cfg(feature = "highlight")]
use std::collections::{BTreeMap, BTreeSet};

use dioxus_ink::prelude::*;
use unicode_width::UnicodeWidthStr;

use super::{InkRenderer, RenderInkCustom};
use crate::ext::CodeBlockRewrite;
#[cfg(feature = "highlight")]
use crate::highlight::{SyntaxAccent, SyntaxSpan, byte_range, capture_accent, paint_order};
use crate::node::{AlertKind, Node, TableAlignment};

impl<R> InkRenderer<R> {
    /// Render a slice of block-level nodes inside a vertical container with
    /// standard block spacing.
    pub fn render_nodes<Ext>(&self, nodes: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        self.render_block_stack(nodes, 1, 0)
    }

    pub fn render_node<Ext>(&self, node: &Node<Ext>) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        self.render_block(node, 0)
    }

    fn render_block_stack<Ext>(&self, nodes: &[Node<Ext>], gap: usize, list_depth: usize) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let visible: Vec<&Node<Ext>> = nodes
            .iter()
            .filter(|node| self.is_visible_block(node))
            .collect();
        if visible.is_empty() {
            return rsx! {};
        }
        rsx! {
            column { gap: gap,
                for child in visible {
                    {self.render_block(child, list_depth)}
                }
            }
        }
    }

    fn is_visible_block<Ext>(&self, node: &Node<Ext>) -> bool {
        match node {
            Node::Html { html, .. } => self.options.raw_html && !html.trim().is_empty(),
            Node::FootnoteSection { children, .. } => !children.is_empty(),
            _ => true,
        }
    }

    fn render_block<Ext>(&self, node: &Node<Ext>, list_depth: usize) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        match node {
            Node::Document { children, .. } => self.render_block_stack(children, 1, list_depth),
            Node::Paragraph { children, .. } => self.render_paragraph(children),
            Node::Heading {
                level, children, ..
            } => self.render_heading(*level, children),
            Node::BlockQuote { children, .. } => self.render_block_quote(children, list_depth),
            Node::Alert {
                kind,
                title,
                children,
                ..
            } => self.render_alert(*kind, title.as_deref(), children, list_depth),
            Node::List {
                ordered,
                start,
                tight,
                children,
                ..
            } => self.render_list(
                *ordered,
                *start,
                tight.unwrap_or(true),
                children,
                list_depth,
            ),
            Node::Item { children, .. } => {
                self.render_item("•".to_owned(), None, children, true, list_depth)
            }
            Node::TaskItem {
                checked, children, ..
            } => {
                let marker = task_marker(*checked);
                self.render_item(
                    marker.to_owned(),
                    self.theme.task_color(*checked),
                    children,
                    true,
                    list_depth,
                )
            }
            Node::Table {
                alignments,
                header,
                rows,
                ..
            } => self.render_table(alignments, header, rows),
            Node::TableRow { cells, .. } => self.render_bare_table_row(cells),
            Node::TableCell {
                children, header, ..
            } => rsx! {
                text { bold: *header, {self.render_inlines(children)} }
            },
            Node::CodeBlock { info, literal, .. } => {
                self.render_code_block(info.as_deref(), literal)
            }
            Node::MathBlock { math, .. } => self.render_math_block(math),
            Node::ThematicBreak { .. } => self.render_thematic_break(),
            Node::DefinitionList { children, .. } => {
                self.render_definition_list(children, list_depth)
            }
            Node::DefinitionTerm { children, .. } => rsx! {
                text { bold: true, {self.render_inlines(children)} }
            },
            Node::DefinitionDescription { children, .. } => rsx! {
                column { padding_left: 2,
                    {self.render_block_stack(children, 1, list_depth)}
                }
            },
            Node::FootnoteSection { children, .. } => {
                self.render_footnote_section(children, list_depth)
            }
            Node::FootnoteDefinition {
                label,
                number,
                children,
                ..
            } => self.render_footnote_definition(label, *number, children, list_depth),
            Node::Html { html, .. } => self.render_html_block(html),
            Node::Custom {
                payload, children, ..
            } => self.custom.render_custom(payload, children),
            // Inline leaves at block level wrap cleanly in a `text` node so
            // `dioxus-ink` never sees bare text outside `text { ... }`.
            Node::Text { .. }
            | Node::Emphasis { .. }
            | Node::Strong { .. }
            | Node::Strikethrough { .. }
            | Node::Subscript { .. }
            | Node::Superscript { .. }
            | Node::Highlight { .. }
            | Node::Link { .. }
            | Node::Image { .. }
            | Node::CodeSpan { .. }
            | Node::MathInline { .. }
            | Node::SoftBreak { .. }
            | Node::HardBreak { .. }
            | Node::FootnoteRef { .. } => rsx! {
                text { {self.render_inline(node)} }
            },
        }
    }

    fn render_paragraph<Ext>(&self, children: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        #[cfg(feature = "dioxus-ink-graphics")]
        if self.graphics_enabled
            && let [
                Node::Image {
                    destination, alt, ..
                },
            ] = children
            && let Some(card) = self.render_image_card(destination, alt)
        {
            return card;
        }
        let fg = self.theme.text_fg.as_deref();
        #[cfg(feature = "dioxus-ink-graphics")]
        if self.has_inline_graphic(children) {
            return self.render_inline_graphic_flow(
                children,
                super::inline_gfx::InlineStyle {
                    color: fg,
                    ..Default::default()
                },
                "flex-start",
            );
        }
        rsx! {
            text { color: fg, {self.render_inlines(children)} }
        }
    }

    #[cfg(feature = "dioxus-ink-graphics")]
    fn render_image_card(&self, destination: &str, alt: &str) -> Option<Element> {
        let card_bg = self
            .theme
            .code_block_bg
            .as_deref()
            .or(self.theme.surface_bg.as_deref());
        let header_bg = self.theme.code_block_header_bg.as_deref().or(card_bg);
        let border_color = self.theme.code_block_border.as_deref();
        let label_color = self.theme.code_block_label.as_deref();
        let bg_rgb = super::graphics::parse_hex_rgb(card_bg);
        let (img, cols, rows) = super::graphics::render_image_graphic(
            destination,
            bg_rgb,
            self.cell_px,
            self.max_graphic_cols,
            self.max_graphic_rows,
        )?;
        let title = if alt.is_empty() {
            "image".to_owned()
        } else {
            format!("image · {alt}")
        };
        Some(rsx! {
            column { width: "100%",
                row {
                    width: "100%",
                    border_style: "single",
                    border_top: false,
                    border_right: false,
                    border_bottom: false,
                    border_left: true,
                    border_color: border_color,
                    border_background_color: header_bg,
                    background_color: header_bg,
                    padding_x: 1,
                    text { color: label_color, bold: true, "{title}" }
                }
                column {
                    width: "100%",
                    border_style: "single",
                    border_top: false,
                    border_right: false,
                    border_bottom: false,
                    border_left: true,
                    border_color: border_color,
                    border_background_color: card_bg,
                    background_color: card_bg,
                    padding_x: 1,
                    row { width: cols, height: rows, graphic: img, background_color: card_bg }
                }
            }
        })
    }

    fn render_heading<Ext>(&self, level: u8, children: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let color = self.theme.heading_color(level);
        let bg = self.theme.surface_bg.as_deref();
        if level == 1 {
            return rsx! {
                column {
                    border_style: "bold",
                    border_top: false,
                    border_right: false,
                    border_left: false,
                    border_bottom: true,
                    border_color: color,
                    border_background_color: bg,
                    text { bold: true, color: color, {self.render_inlines(children)} }
                }
            };
        }
        if level == 2 {
            return rsx! {
                column {
                    border_style: "single",
                    border_top: false,
                    border_right: false,
                    border_left: false,
                    border_bottom: true,
                    border_color: color,
                    border_background_color: bg,
                    text { bold: true, color: color, {self.render_inlines(children)} }
                }
            };
        }
        rsx! {
            text {
                bold: true,
                italic: level >= 5,
                dim_color: level >= 6,
                color: color,
                {self.render_inlines(children)}
            }
        }
    }

    fn render_block_quote<Ext>(&self, children: &[Node<Ext>], list_depth: usize) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let bar = self.theme.blockquote_bar.as_deref();
        let fg = self.theme.blockquote_fg.as_deref();
        let bg = self.theme.surface_bg.as_deref();
        rsx! {
            row {
                border_style: "single",
                border_top: false,
                border_right: false,
                border_bottom: false,
                border_left: true,
                border_color: bar,
                border_background_color: bg,
                padding_left: 1,
                column { flex_grow: 1, flex_shrink: 1, color: fg,
                    {self.render_block_stack(children, 1, list_depth)}
                }
            }
        }
    }

    fn render_alert<Ext>(
        &self,
        kind: AlertKind,
        custom_title: Option<&str>,
        children: &[Node<Ext>],
        list_depth: usize,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let (icon, default_title) = match kind {
            AlertKind::Note => ("ℹ", "Note"),
            AlertKind::Tip => ("✦", "Tip"),
            AlertKind::Important => ("◆", "Important"),
            AlertKind::Warning => ("▲", "Warning"),
            AlertKind::Caution => ("✖", "Caution"),
        };
        let color = self.theme.alert_color(kind);
        let bg = self.theme.surface_bg.as_deref();
        let title = custom_title.unwrap_or(default_title);
        rsx! {
            row {
                border_style: "bold",
                border_top: false,
                border_right: false,
                border_bottom: false,
                border_left: true,
                border_color: color,
                border_background_color: bg,
                padding_left: 1,
                column { flex_grow: 1, flex_shrink: 1, gap: 1,
                    text { bold: true, color: color, "{icon} {title}" }
                    {self.render_block_stack(children, 1, list_depth)}
                }
            }
        }
    }

    fn render_list<Ext>(
        &self,
        ordered: bool,
        start: Option<u64>,
        tight: bool,
        children: &[Node<Ext>],
        list_depth: usize,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let start_num = start.unwrap_or(1);
        let max_num = start_num.saturating_add(children.len().saturating_sub(1) as u64);
        let num_width = max_num.to_string().len();
        let bullet = match list_depth % 3 {
            0 => "•",
            1 => "◦",
            _ => "▪",
        };
        let bullet_color = self.theme.list_bullet.as_deref();
        let gap = usize::from(!tight);

        rsx! {
            column { gap: gap, padding_left: if list_depth == 0 { 1 } else { 0 },
                for (index, child) in children.iter().enumerate() {
                    {
                        let number = start_num.saturating_add(index as u64);
                        let base_marker = if ordered {
                            format!("{number:>num_width$}.")
                        } else {
                            bullet.to_owned()
                        };
                        match child {
                            Node::Item { children: body, .. } => {
                                self.render_item(base_marker, bullet_color, body, tight, list_depth + 1)
                            }
                            Node::TaskItem { checked, children: body, .. } => {
                                let box_mark = task_marker(*checked);
                                let marker = if ordered {
                                    format!("{base_marker} {box_mark}")
                                } else {
                                    box_mark.to_owned()
                                };
                                self.render_item(marker, self.theme.task_color(*checked), body, tight, list_depth + 1)
                            }
                            other => self.render_block(other, list_depth + 1),
                        }
                    }
                }
            }
        }
    }

    fn render_item<Ext>(
        &self,
        marker: String,
        marker_color: Option<&str>,
        children: &[Node<Ext>],
        tight: bool,
        list_depth: usize,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let gap = usize::from(!tight);
        rsx! {
            row {
                column { flex_shrink: 0, padding_right: 1,
                    text { color: marker_color, "{marker}" }
                }
                column { flex_grow: 1, flex_shrink: 1,
                    {self.render_block_stack(children, gap, list_depth)}
                }
            }
        }
    }

    fn render_table<Ext>(
        &self,
        alignments: &[Option<TableAlignment>],
        header: &[Node<Ext>],
        rows: &[Node<Ext>],
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let col_count = header
            .iter()
            .chain(rows.iter())
            .filter_map(|row| match row {
                Node::TableRow { cells, .. } => Some(cells.len()),
                _ => None,
            })
            .max()
            .unwrap_or(alignments.len());
        if col_count == 0 {
            return rsx! {};
        }

        let mut content_widths = vec![1usize; col_count];
        for row in header.iter().chain(rows.iter()) {
            if let Node::TableRow { cells, .. } = row {
                for (index, cell) in cells.iter().enumerate() {
                    if let Node::TableCell { children, .. } = cell {
                        #[cfg(feature = "dioxus-ink-graphics")]
                        let w = if self.graphics_enabled {
                            self.inlines_graphic_width(children)
                        } else {
                            inlines_plain_width(children)
                        };
                        #[cfg(not(feature = "dioxus-ink-graphics"))]
                        let w = inlines_plain_width(children);
                        content_widths[index] = content_widths[index].max(w);
                    }
                }
            }
        }

        if let Some(max_w) = self.max_width {
            fit_table_widths(&mut content_widths, max_w);
        }

        let border_color = self.theme.table_border.as_deref();
        let bg = self.theme.surface_bg.as_deref();
        rsx! {
            column {
                align_self: "flex-start",
                max_width: "100%",
                border_style: "single",
                border_color: border_color,
                border_background_color: bg,
                for row in header.iter() {
                    {self.render_table_row(row, alignments, &content_widths, !rows.is_empty(), true)}
                }
                for (idx, row) in rows.iter().enumerate() {
                    {self.render_table_row(row, alignments, &content_widths, idx + 1 < rows.len(), false)}
                }
            }
        }
    }

    fn render_table_row<Ext>(
        &self,
        row: &Node<Ext>,
        alignments: &[Option<TableAlignment>],
        content_widths: &[usize],
        draw_bottom: bool,
        is_header: bool,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let Node::TableRow { cells, .. } = row else {
            return rsx! {};
        };
        let border_color = self.theme.table_border.as_deref();
        let bg = self.theme.surface_bg.as_deref();
        rsx! {
            row {
                border_style: "single",
                border_top: false,
                border_left: false,
                border_right: false,
                border_bottom: draw_bottom,
                border_color: border_color,
                border_background_color: bg,
                for (col, &width) in content_widths.iter().enumerate() {
                    {
                        let cell = cells.get(col);
                        let col_align = alignments.get(col).copied().flatten();
                        self.render_table_cell(cell, col, width, col_align, is_header)
                    }
                }
            }
        }
    }

    fn render_table_cell<Ext>(
        &self,
        cell: Option<&Node<Ext>>,
        col: usize,
        content_width: usize,
        column_alignment: Option<TableAlignment>,
        default_header: bool,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let (children, header, alignment) = match cell {
            Some(Node::TableCell {
                children,
                header,
                alignment,
                ..
            }) => (children.as_slice(), *header, alignment.or(column_alignment)),
            _ => (&[][..], default_header, column_alignment),
        };
        let justify = match alignment {
            Some(TableAlignment::Center) => "center",
            Some(TableAlignment::Right) => "flex-end",
            Some(TableAlignment::Left) | None => "flex-start",
        };
        let has_left_border = col > 0;
        // Width includes horizontal padding (2 cells) plus left divider when present.
        let cell_width = content_width + 2 + usize::from(has_left_border);
        let border_color = self.theme.table_border.as_deref();
        let bg = self.theme.surface_bg.as_deref();
        let fg = self.theme.text_fg.as_deref();
        #[cfg(feature = "dioxus-ink-graphics")]
        let body = if self.has_inline_graphic(children) {
            self.render_inline_graphic_flow(
                children,
                super::inline_gfx::InlineStyle {
                    color: fg,
                    bold: header,
                    ..Default::default()
                },
                justify,
            )
        } else {
            rsx! {
                text { bold: header, color: fg, wrap: "wrap", {self.render_inlines(children)} }
            }
        };
        #[cfg(not(feature = "dioxus-ink-graphics"))]
        let body = rsx! {
            text { bold: header, color: fg, wrap: "wrap", {self.render_inlines(children)} }
        };
        rsx! {
            column {
                width: cell_width,
                flex_shrink: 0,
                padding_x: 1,
                align_items: justify,
                justify_content: "flex-start",
                border_style: "single",
                border_top: false,
                border_right: false,
                border_bottom: false,
                border_left: has_left_border,
                border_color: border_color,
                border_background_color: bg,
                {body}
            }
        }
    }

    fn render_bare_table_row<Ext>(&self, cells: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        rsx! {
            row { gap: 2,
                for cell in cells {
                    {self.render_block(cell, 0)}
                }
            }
        }
    }

    fn render_code_block(&self, info: Option<&str>, literal: &str) -> Element {
        let rewrite_owned;
        let (info, literal) = if self.code_block_rewriters.is_empty() {
            (info, literal)
        } else {
            let mut rewrite: Option<CodeBlockRewrite> = None;
            for rewriter in &self.code_block_rewriters {
                if let Some(rw) = rewriter.rewrite(info, literal) {
                    rewrite = Some(rw);
                    break;
                }
            }
            match rewrite {
                Some(rw) => {
                    rewrite_owned = rw;
                    (
                        rewrite_owned.info.as_deref(),
                        rewrite_owned.literal.as_str(),
                    )
                }
                None => (info, literal),
            }
        };

        let lang = info
            .and_then(|s| s.split_whitespace().next())
            .filter(|s| !s.is_empty());
        let trimmed = literal.strip_suffix('\n').unwrap_or(literal);
        let border_color = self.theme.code_block_border.as_deref();
        let label_color = self.theme.code_block_label.as_deref();
        let bg = self.theme.surface_bg.as_deref();
        let body = self.render_code_body(lang, trimmed);

        if let Some(card_bg) = self.theme.code_block_bg.as_deref() {
            let header_bg = self
                .theme
                .code_block_header_bg
                .as_deref()
                .unwrap_or(card_bg);
            return rsx! {
                column { width: "100%",
                    if let Some(lang) = lang {
                        row {
                            width: "100%",
                            border_style: "single",
                            border_top: false,
                            border_right: false,
                            border_bottom: false,
                            border_left: true,
                            border_color: border_color,
                            border_background_color: header_bg,
                            background_color: header_bg,
                            padding_x: 1,
                            text { color: label_color, bold: true, "{lang}" }
                        }
                    }
                    column {
                        width: "100%",
                        border_style: "single",
                        border_top: false,
                        border_right: false,
                        border_bottom: false,
                        border_left: true,
                        border_color: border_color,
                        border_background_color: card_bg,
                        background_color: card_bg,
                        padding_x: 1,
                        {body}
                    }
                }
            };
        }

        rsx! {
            column {
                if let Some(lang) = lang {
                    text { dim_color: true, color: label_color, "{lang}" }
                }
                column {
                    border_style: "round",
                    border_color: border_color,
                    border_background_color: bg,
                    padding_x: 1,
                    {body}
                }
            }
        }
    }

    fn render_code_body(&self, lang: Option<&str>, source: &str) -> Element {
        let base_fg = self.theme.code_block_fg.as_deref();

        #[cfg(feature = "highlight")]
        if let Some(language) = lang {
            let spans = self.syntax_spans(language, source);
            if !spans.is_empty() {
                return render_highlighted_spans(source, &spans, &self.theme);
            }
        }

        #[cfg(not(feature = "highlight"))]
        let _ = lang;

        rsx! {
            text { color: base_fg, "{source}" }
        }
    }

    #[cfg(feature = "highlight")]
    fn syntax_spans(&self, language: &str, source: &str) -> Vec<SyntaxSpan> {
        let mut guard = self.highlighter.borrow_mut();
        let Some(provider) = guard.as_mut() else {
            return Vec::new();
        };
        let result = provider.highlight(language, source);
        let diagnostics = provider.take_diagnostics();
        if !diagnostics.is_empty() {
            self.highlight_diagnostics.borrow_mut().extend(diagnostics);
        }
        let mut spans = match result {
            Ok(spans) => spans,
            Err(error) => {
                self.highlight_diagnostics.borrow_mut().push(error);
                return Vec::new();
            }
        };
        spans.retain(|span| {
            byte_range(source, span).is_some_and(|(start, end)| {
                source.is_char_boundary(start) && source.is_char_boundary(end)
            })
        });
        spans.sort_by(paint_order);
        spans
    }

    fn render_math_block(&self, math: &str) -> Element {
        let trimmed = math.trim_end_matches('\n');
        let math_fg = self.theme.inline_code_fg.as_deref().or(Some("cyan"));
        let border_color = self.theme.code_block_border.as_deref();
        let label_color = self.theme.code_block_label.as_deref();

        #[cfg(feature = "dioxus-ink-graphics")]
        if self.graphics_enabled {
            let card_bg = self
                .theme
                .code_block_bg
                .as_deref()
                .or(self.theme.surface_bg.as_deref());
            let header_bg = self.theme.code_block_header_bg.as_deref().or(card_bg);
            let svg_fg = self
                .theme
                .code_block_fg
                .as_deref()
                .or(self.theme.text_fg.as_deref())
                .filter(|c| c.starts_with('#'))
                .unwrap_or("#f1f2f8");
            let bg_rgb = super::graphics::parse_hex_rgb(card_bg);
            if let Some((img, cols, rows)) = super::graphics::render_math_graphic(
                trimmed,
                svg_fg,
                bg_rgb,
                self.cell_px,
                self.max_graphic_cols,
            ) {
                return rsx! {
                    column { width: "100%",
                        row {
                            width: "100%",
                            border_style: "single",
                            border_top: false,
                            border_right: false,
                            border_bottom: false,
                            border_left: true,
                            border_color: border_color,
                            border_background_color: header_bg,
                            background_color: header_bg,
                            padding_x: 1,
                            text { color: label_color, bold: true, "math" }
                        }
                        column {
                            width: "100%",
                            border_style: "single",
                            border_top: false,
                            border_right: false,
                            border_bottom: false,
                            border_left: true,
                            border_color: border_color,
                            border_background_color: card_bg,
                            background_color: card_bg,
                            padding_x: 1,
                            row { width: cols, height: rows, graphic: img, background_color: card_bg }
                        }
                    }
                };
            }
        }

        if let Some(card_bg) = self.theme.code_block_bg.as_deref() {
            let header_bg = self
                .theme
                .code_block_header_bg
                .as_deref()
                .unwrap_or(card_bg);
            return rsx! {
                column { width: "100%",
                    row {
                        width: "100%",
                        border_style: "single",
                        border_top: false,
                        border_right: false,
                        border_bottom: false,
                        border_left: true,
                        border_color: border_color,
                        border_background_color: header_bg,
                        background_color: header_bg,
                        padding_x: 1,
                        text { color: label_color, bold: true, "math" }
                    }
                    column {
                        width: "100%",
                        border_style: "single",
                        border_top: false,
                        border_right: false,
                        border_bottom: false,
                        border_left: true,
                        border_color: border_color,
                        border_background_color: card_bg,
                        background_color: card_bg,
                        padding_x: 1,
                        text { color: math_fg, "{trimmed}" }
                    }
                }
            };
        }
        rsx! {
            column {
                border_style: "round",
                border_color: border_color,
                border_background_color: self.theme.surface_bg.as_deref(),
                padding_x: 1,
                text { color: math_fg, "{trimmed}" }
            }
        }
    }

    fn render_thematic_break(&self) -> Element {
        rsx! {
            row {
                border_style: "single",
                border_top: true,
                border_right: false,
                border_bottom: false,
                border_left: false,
                border_color: self.theme.thematic_break.as_deref(),
                border_background_color: self.theme.surface_bg.as_deref(),
            }
        }
    }

    fn render_definition_list<Ext>(&self, children: &[Node<Ext>], list_depth: usize) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        rsx! {
            column { gap: 1,
                for child in children {
                    {self.render_block(child, list_depth)}
                }
            }
        }
    }

    fn render_footnote_section<Ext>(&self, children: &[Node<Ext>], list_depth: usize) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        if children.is_empty() {
            return rsx! {};
        }
        rsx! {
            column { gap: 1,
                {self.render_thematic_break()}
                {self.render_block_stack(children, 1, list_depth)}
            }
        }
    }

    fn render_footnote_definition<Ext>(
        &self,
        _label: &str,
        number: u32,
        children: &[Node<Ext>],
        list_depth: usize,
    ) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let marker = format!("[{number}]");
        rsx! {
            row {
                column { flex_shrink: 0, padding_right: 1,
                    text { dim_color: true, "{marker}" }
                }
                column { flex_grow: 1, flex_shrink: 1,
                    {self.render_block_stack(children, 1, list_depth)}
                }
            }
        }
    }

    fn render_html_block(&self, html: &str) -> Element {
        if !self.options.raw_html {
            return rsx! {};
        }
        let trimmed = html.trim_end_matches('\n');
        if trimmed.is_empty() {
            return rsx! {};
        }
        rsx! {
            text { dim_color: true, "{trimmed}" }
        }
    }

    fn render_inlines<Ext>(&self, children: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        rsx! {
            for child in children {
                {self.render_inline(child)}
            }
        }
    }

    fn render_inline<Ext>(&self, node: &Node<Ext>) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        match node {
            Node::Text { text, .. } => rsx! { "{text}" },
            Node::Emphasis { children, .. } => rsx! {
                text { italic: true, {self.render_inlines(children)} }
            },
            Node::Strong { children, .. } => rsx! {
                text { bold: true, {self.render_inlines(children)} }
            },
            Node::Strikethrough { children, .. } => rsx! {
                text { strikethrough: true, {self.render_inlines(children)} }
            },
            Node::Subscript { children, .. } => rsx! {
                text { dim_color: true, "_{{", {self.render_inlines(children)}, "}}" }
            },
            Node::Superscript { children, .. } => rsx! {
                text { dim_color: true, "^{{", {self.render_inlines(children)}, "}}" }
            },
            Node::Highlight { children, .. } => rsx! {
                text {
                    color: self.theme.mark_fg.as_deref(),
                    background_color: self.theme.mark_bg.as_deref(),
                    {self.render_inlines(children)}
                }
            },
            Node::Link {
                destination,
                children,
                ..
            } => self.render_link(destination, children),
            Node::Image { alt, .. } => rsx! {
                text { dim_color: true, "[img: {alt}]" }
            },
            Node::CodeSpan { code, .. } => rsx! {
                text {
                    color: self.theme.inline_code_fg.as_deref(),
                    background_color: self.theme.inline_code_bg.as_deref(),
                    "{code}"
                }
            },
            Node::MathInline { math, .. } => {
                let math_fg = self.theme.inline_code_fg.as_deref().or(Some("cyan"));
                rsx! {
                    text { color: math_fg, "${math}$" }
                }
            }
            Node::SoftBreak { .. } => rsx! { " " },
            Node::HardBreak { .. } => rsx! { newline {} },
            Node::FootnoteRef { number, .. } => rsx! {
                text { dim_color: true, "[{number}]" }
            },
            Node::Html { html, .. } => {
                if self.options.raw_html {
                    rsx! { text { dim_color: true, "{html}" } }
                } else {
                    rsx! {}
                }
            }
            Node::Custom {
                payload, children, ..
            } => self.custom.render_custom(payload, children),
            // Block nodes unexpectedly nested inside inlines degrade to plain text
            // so `dioxus-ink` never panics on box-inside-text nesting.
            other => {
                let fallback = node_plain_text(other);
                rsx! { "{fallback}" }
            }
        }
    }

    fn render_link<Ext>(&self, destination: &str, children: &[Node<Ext>]) -> Element
    where
        R: RenderInkCustom<Ext>,
    {
        let link_fg = self.theme.link_fg.as_deref();
        let safe = crate::url_safety::is_safe_url(destination)
            && !destination.chars().any(char::is_control);
        if !safe {
            return rsx! {
                text { {self.render_inlines(children)} }
            };
        }
        if self.options.hyperlinks {
            let open = format!("\x1b]8;;{destination}\x1b\\");
            let close = "\x1b]8;;\x1b\\";
            return rsx! {
                text { color: link_fg, underline: true,
                    "{open}"
                    {self.render_inlines(children)}
                    "{close}"
                }
            };
        }
        let url_fg = self.theme.link_url.as_deref();
        rsx! {
            text {
                text { color: link_fg, underline: true, {self.render_inlines(children)} }
                " ("
                text { color: url_fg, "{destination}" }
                ")"
            }
        }
    }
}

fn task_marker(checked: bool) -> &'static str {
    if checked { "[x]" } else { "[ ]" }
}

#[cfg(feature = "highlight")]
fn accent_color(accent: SyntaxAccent, theme: &super::InkTheme) -> Option<&str> {
    match accent {
        SyntaxAccent::Keyword => theme.syntax_keyword.as_deref(),
        SyntaxAccent::Function => theme.syntax_function.as_deref(),
        SyntaxAccent::Type => theme.syntax_type.as_deref(),
        SyntaxAccent::StringLiteral => theme.syntax_string.as_deref(),
        SyntaxAccent::Comment => theme.syntax_comment.as_deref(),
        SyntaxAccent::Constant => theme.syntax_constant.as_deref(),
        SyntaxAccent::Attribute => theme.syntax_attribute.as_deref(),
        SyntaxAccent::Escape => theme.syntax_escape.as_deref(),
        SyntaxAccent::Label => theme.syntax_label.as_deref(),
    }
}

#[cfg(feature = "highlight")]
fn render_highlighted_spans(
    source: &str,
    spans: &[SyntaxSpan],
    theme: &super::InkTheme,
) -> Element {
    let base_fg = theme.code_block_fg.as_deref();
    let mut boundaries: BTreeMap<usize, Vec<(bool, usize)>> = BTreeMap::new();
    boundaries.entry(0).or_default();
    boundaries.entry(source.len()).or_default();
    for (rank, span) in spans.iter().enumerate() {
        boundaries
            .entry(span.start as usize)
            .or_default()
            .push((true, rank));
        boundaries
            .entry(span.end as usize)
            .or_default()
            .push((false, rank));
    }
    let boundaries: Vec<_> = boundaries.into_iter().collect();
    let mut active = BTreeSet::new();
    let mut segments: Vec<(Option<&str>, bool, String)> = Vec::new();
    for window in boundaries.windows(2) {
        let (start, changes) = &window[0];
        for &(added, rank) in changes {
            if added {
                active.insert(rank);
            } else {
                active.remove(&rank);
            }
        }
        let end = window[1].0;
        if *start == end {
            continue;
        }
        let accent_kind = active
            .last()
            .and_then(|&rank| capture_accent(&spans[rank].capture));
        let color = accent_kind.and_then(|a| accent_color(a, theme));
        let italic = matches!(accent_kind, Some(SyntaxAccent::Comment));
        let slice = &source[*start..end];
        if let Some((prev_color, prev_italic, prev_text)) = segments.last_mut()
            && *prev_color == color
            && *prev_italic == italic
        {
            prev_text.push_str(slice);
        } else {
            segments.push((color, italic, slice.to_owned()));
        }
    }

    rsx! {
        text { color: base_fg,
            for (color, italic, slice) in segments {
                if color.is_some() || italic {
                    text { color: color, italic: italic, "{slice}" }
                } else {
                    "{slice}"
                }
            }
        }
    }
}

fn inlines_plain_width<Ext>(nodes: &[Node<Ext>]) -> usize {
    let mut text = String::new();
    for node in nodes {
        collect_plain_text(node, &mut text);
    }
    text.lines()
        .map(UnicodeWidthStr::width)
        .max()
        .unwrap_or(0)
        .max(1)
}

fn node_plain_text<Ext>(node: &Node<Ext>) -> String {
    let mut out = String::new();
    collect_plain_text(node, &mut out);
    out
}

fn collect_plain_text<Ext>(node: &Node<Ext>, out: &mut String) {
    match node {
        Node::Text { text, .. } => out.push_str(text),
        Node::CodeSpan { code, .. } => out.push_str(code),
        Node::CodeBlock { literal, .. } => out.push_str(literal),
        Node::MathInline { math, .. } => {
            out.push('$');
            out.push_str(math);
            out.push('$');
        }
        Node::MathBlock { math, .. } => out.push_str(math),
        Node::Image { alt, .. } => {
            out.push_str("[img: ");
            out.push_str(alt);
            out.push(']');
        }
        Node::SoftBreak { .. } => out.push(' '),
        Node::HardBreak { .. } => out.push('\n'),
        Node::FootnoteRef { number, .. } => out.push_str(&format!("[{number}]")),
        Node::Subscript { children, .. } => {
            out.push_str("_{");
            for child in children {
                collect_plain_text(child, out);
            }
            out.push('}');
        }
        Node::Superscript { children, .. } => {
            out.push_str("^{");
            for child in children {
                collect_plain_text(child, out);
            }
            out.push('}');
        }
        Node::Document { children, .. }
        | Node::Paragraph { children, .. }
        | Node::Heading { children, .. }
        | Node::BlockQuote { children, .. }
        | Node::Alert { children, .. }
        | Node::List { children, .. }
        | Node::Item { children, .. }
        | Node::TaskItem { children, .. }
        | Node::TableCell { children, .. }
        | Node::Emphasis { children, .. }
        | Node::Strong { children, .. }
        | Node::Strikethrough { children, .. }
        | Node::Highlight { children, .. }
        | Node::Link { children, .. }
        | Node::FootnoteSection { children, .. }
        | Node::FootnoteDefinition { children, .. }
        | Node::DefinitionList { children, .. }
        | Node::DefinitionTerm { children, .. }
        | Node::DefinitionDescription { children, .. }
        | Node::Custom { children, .. } => {
            for child in children {
                collect_plain_text(child, out);
            }
        }
        Node::Table { header, rows, .. } => {
            for row in header.iter().chain(rows.iter()) {
                collect_plain_text(row, out);
            }
        }
        Node::TableRow { cells, .. } => {
            for cell in cells {
                collect_plain_text(cell, out);
            }
        }
        Node::ThematicBreak { .. } | Node::Html { .. } => {}
    }
}

fn fit_table_widths(content_widths: &mut [usize], max_table_width: usize) {
    let col_count = content_widths.len();
    if col_count == 0 {
        return;
    }
    let chrome = 3 * col_count + 1;
    let budget = max_table_width.saturating_sub(chrome).max(col_count);
    let mut total: usize = content_widths.iter().sum();
    while total > budget {
        let Some((widest_idx, &widest)) = content_widths.iter().enumerate().max_by_key(|&(_, w)| w)
        else {
            break;
        };
        if widest <= 1 {
            break;
        }
        content_widths[widest_idx] -= 1;
        total -= 1;
    }
}
