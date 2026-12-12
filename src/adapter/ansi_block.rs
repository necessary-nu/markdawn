//! Block-level half of the ANSI adapter: one writer per `Node` kind,
//! dispatched from [`AnsiAdapter::write_block`]. Inline rendering, the
//! adapter's types and the column/wrapping helpers live in the parent
//! `ansi` module.

use super::{
    AnsiAdapter, AnsiError, AnsiWalker, BOLD, ColorDepth, DIM, RawHtml, RenderAnsiCustom,
    strip_sgr, visible_len,
};
use crate::ansi_style::{CellStyle, Color};
use crate::node::{AlertKind, Node, TableAlignment};

// [spec:mw:req:bun-ink.overflow]
impl<R> AnsiAdapter<R> {
    // [spec:mw:req:ansi.adapter.block-spacing]
    // [spec:mw:req:ansi.adapter.reset-discipline+1]
    pub(super) fn write_block<Ext>(
        &self,
        node: &Node<Ext>,
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        match node {
            Node::Document { children, .. } => self.write_children(children, out)?,
            Node::Paragraph { children, .. } => self.write_paragraph(children, out)?,
            Node::Heading {
                level, children, ..
            } => self.write_heading(*level, children, out)?,
            Node::BlockQuote { children, .. } => self.write_block_quote(children, out)?,
            Node::List {
                ordered,
                start,
                tight,
                children,
                ..
            } => self.write_list(*ordered, *start, tight.unwrap_or(true), children, out)?,
            // Reachable if callers hand us a bare Item. The List handler
            // normally consumes these.
            Node::Item { children, .. } | Node::TaskItem { children, .. } => {
                self.write_children(children, out)?
            }
            Node::Table {
                alignments,
                header,
                rows,
                ..
            } => self.write_table(alignments, header, rows, out)?,
            Node::TableRow { .. } | Node::TableCell { .. } => {
                // Handled via the parent Table node only.
            }
            Node::CodeBlock { info, literal, .. } => {
                self.write_code_block(info.as_deref(), literal, out)
            }
            Node::MathBlock { math, .. } => {
                self.write_text(math, out);
                out.push_str("\n\n");
            }
            Node::ThematicBreak { .. } => self.write_thematic_break(out),
            Node::Alert {
                kind,
                title,
                children,
                ..
            } => self.write_alert(kind, title.as_deref(), children, out)?,
            Node::DefinitionList { children, .. } => self.write_definition_list(children, out)?,
            Node::DefinitionTerm { .. } | Node::DefinitionDescription { .. } => {
                // Handled by the DefinitionList parent only.
            }
            // [spec:mw:req:ansi.adapter.raw-html]
            Node::Html { html, .. } => {
                if self.options.raw_html == RawHtml::Literal {
                    self.write_text(html.trim_end_matches('\n'), out);
                    out.push_str("\n\n");
                }
            }
            Node::FootnoteSection { children, .. } => self.write_footnote_section(children, out)?,
            Node::FootnoteDefinition {
                label, children, ..
            } => self.write_footnote_definition(label, children, out)?,
            Node::Custom {
                payload, children, ..
            } => self.write_custom(payload, children, out)?,
            // Leaves at block level pass through as inlines (e.g. a bare
            // Text at document root).
            Node::Text { .. }
            | Node::CodeSpan { .. }
            | Node::Emphasis { .. }
            | Node::Strong { .. }
            | Node::Strikethrough { .. }
            | Node::Subscript { .. }
            | Node::Superscript { .. }
            | Node::Highlight { .. }
            | Node::Link { .. }
            | Node::Image { .. }
            | Node::MathInline { .. }
            | Node::SoftBreak { .. }
            | Node::HardBreak { .. }
            | Node::FootnoteRef { .. } => {
                self.write_inline(node, out)?;
            }
        }
        Ok(())
    }

    fn write_children<Ext>(&self, children: &[Node<Ext>], out: &mut String) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        for child in children {
            self.write_block(child, out)?;
        }
        Ok(())
    }

    /// Render `children` to their own buffer so the block can be measured
    /// or line-prefixed before it reaches `out`.
    fn block_buffer<Ext>(&self, children: &[Node<Ext>]) -> Result<String, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut buf = String::new();
        for child in children {
            self.write_block(child, &mut buf)?;
        }
        Ok(buf)
    }

    fn write_paragraph<Ext>(
        &self,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut buf = String::new();
        self.write_inlines(children, &mut buf)?;
        self.write_text(&buf, out);
        out.push_str("\n\n");
        Ok(())
    }

    // [spec:mw:req:ansi.adapter.theme]
    fn write_heading<Ext>(
        &self,
        level: u8,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let theme = self.options.theme.headings[usize::from(level.clamp(1, 6)) - 1];
        let style = CellStyle {
            fg: theme.color.or(match level {
                1 => Some(Color::Named(6)),
                2 => Some(Color::Named(5)),
                _ => None,
            }),
            bold: theme.bold.unwrap_or(true),
            italic: theme.italic.unwrap_or(false),
            ..CellStyle::default()
        };
        let mut text = String::new();
        self.styled(style, &mut text, |text| self.write_inlines(children, text))?;
        self.write_text(&text, out);
        out.push('\n');
        if theme.rule.unwrap_or(level == 1) {
            let width = self.width().unwrap_or_else(|| visible_len(&text).max(1));
            let bar_width = visible_len(&text).min(width);
            out.push_str(&self.run(style, &"━".repeat(bar_width)));
            out.push('\n');
        }
        out.push('\n');
        Ok(())
    }

    /// Write a container's rendered `body` with `first` before its first
    /// line, `rest` before each later line and `blank` for an empty line,
    /// then the container's blank separator line.
    // The body's own trailing blank lines are dropped, so a container ends
    // in exactly one blank line whatever its last child was.
    // [spec:mw:req:ansi.adapter.block-spacing]
    fn write_prefixed(&self, body: &str, first: &str, rest: &str, blank: &str, out: &mut String) {
        let body = body.trim_end_matches('\n');
        for (index, line) in body.split('\n').enumerate() {
            if index == 0 {
                out.push_str(if line.is_empty() {
                    first.trim_end()
                } else {
                    first
                });
            } else if line.is_empty() {
                out.push_str(blank);
            } else {
                out.push_str(rest);
            }
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }

    // [spec:mw:req:ansi.adapter.theme]
    fn write_block_quote<Ext>(
        &self,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let quote = self.options.theme.blockquote;
        let text = CellStyle {
            fg: quote.fg,
            ..CellStyle::default()
        };
        let buf = self.indented(2, || self.assume(text, || self.block_buffer(children)))?;
        let buf = self.tint_lines(text, &buf);
        let bar = self.run(self.dim_or(quote.bar), "│");
        self.write_prefixed(&buf, &format!("{bar} "), &format!("{bar} "), &bar, out);
        Ok(())
    }

    // [spec:mw:req:ansi.adapter.block-spacing]
    // [spec:mw:req:ansi.adapter.theme]
    fn write_list<Ext>(
        &self,
        ordered: bool,
        start: Option<u64>,
        tight: bool,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let bullet = CellStyle {
            fg: self.options.theme.list_bullet,
            ..CellStyle::default()
        };
        let mut count = start.unwrap_or(1);
        for child in children {
            let mut prefix = if ordered {
                let p = format!("  {} ", self.run(bullet, &format!("{count}.")));
                count += 1;
                p
            } else {
                format!("  {} ", self.run(bullet, "•"))
            };
            if let Node::TaskItem { checked, .. } = child {
                prefix.push_str(if *checked { "[x] " } else { "[ ] " });
            }
            let columns = visible_len(&prefix);
            let body = self.indented(columns, || self.list_item_body(child, tight))?;
            let mut item = String::new();
            self.write_prefixed(&body, &prefix, &" ".repeat(columns), "", &mut item);
            if tight {
                item.pop();
            }
            out.push_str(&item);
        }
        if tight {
            out.push('\n');
        }
        Ok(())
    }

    /// An item's blocks rendered without its marker; a non-item child is
    /// rendered as the block it is. A tight list's paragraphs take no
    /// blank line after them, as in HTML, where they lose their `<p>`.
    fn list_item_body<Ext>(&self, child: &Node<Ext>, tight: bool) -> Result<String, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut body = String::new();
        match child {
            Node::Item { children, .. } | Node::TaskItem { children, .. } => {
                for block in children {
                    match block {
                        Node::Paragraph { children, .. } if tight => {
                            let mut text = String::new();
                            self.write_inlines(children, &mut text)?;
                            self.write_text(&text, &mut body);
                            body.push('\n');
                        }
                        other => self.write_block(other, &mut body)?,
                    }
                }
            }
            other => self.write_block(other, &mut body)?,
        }
        Ok(body)
    }

    // Three-way dispatch on the first word of the info string. All three
    // forms guarantee a trailing newline plus a blank separator line.
    // [spec:mw:req:ansi.adapter.code-block+3]
    fn write_code_block(&self, info: Option<&str>, literal: &str, out: &mut String) {
        let lang = info
            .and_then(|s| s.split_whitespace().next())
            .filter(|s| !s.is_empty());
        if matches!(lang, Some("ansi")) {
            self.write_styled_literal(literal, out);
        } else if matches!(lang, Some("terminal")) {
            self.write_terminal_transcript(literal, out);
        } else {
            self.write_fenced_literal(lang, literal, out);
        }
    }

    /// Run the literal through the VT100 emulator and re-emit the final
    /// visible screen as styled ANSI. Drops the literal cursor-traffic
    /// bytes entirely.
    fn write_terminal_transcript(&self, literal: &str, out: &mut String) {
        #[cfg(feature = "terminal")]
        {
            let mut grid = crate::terminal::ansi_snapshot_grid(literal, None, None);
            // The transcript's own colours are the only truecolour the
            // adapter ever re-encodes, so this is where a depth downgrade
            // actually bites.
            // [spec:mw:req:ansi.adapter.color-depth+2]
            for row in &mut grid.cells {
                for cell in row.iter_mut() {
                    if self.options.color == ColorDepth::Plain {
                        cell.style = CellStyle::default();
                    }
                    cell.style.fg = cell
                        .style
                        .fg
                        .and_then(|c| super::downgrade(c, self.options.color));
                    cell.style.bg = cell
                        .style
                        .bg
                        .and_then(|c| super::downgrade(c, self.options.color));
                }
            }
            out.push_str(&crate::terminal::render_grid_ansi(&grid));
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        #[cfg(not(feature = "terminal"))]
        {
            if self.options.color == ColorDepth::Plain {
                out.push_str(&strip_sgr(literal));
            } else {
                out.push_str(literal);
            }
            if !literal.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
    }

    /// Content that is already styled — emit verbatim and guarantee a
    /// reset plus the blank separator line follow. Colourless output keeps
    /// the text and every other escape, without the SGR.
    // [spec:mw:req:ansi.adapter.code-block+3]
    // [spec:mw:req:ansi.adapter.color-depth+2]
    fn write_styled_literal(&self, literal: &str, out: &mut String) {
        if self.options.color == ColorDepth::Plain {
            out.push_str(&strip_sgr(literal));
        } else {
            out.push_str(literal);
            if !literal.ends_with("\x1b[0m") {
                out.push_str("\x1b[0m");
            }
        }
        if !literal.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }

    /// A plain fenced block: dim language tag, then every line on a banded
    /// background.
    // [spec:mw:req:ansi.adapter.theme]
    fn write_fenced_literal(&self, lang: Option<&str>, literal: &str, out: &mut String) {
        let theme = self.options.theme.code_block;
        if let Some(lang) = lang {
            self.write_text(&self.run(self.dim_or(theme.label), lang), out);
            out.push('\n');
        }
        let band = CellStyle {
            bg: Some(theme.bg.unwrap_or(Color::Palette(236))),
            ..CellStyle::default()
        };
        let mut wrapped = String::new();
        let highlighted = self.highlight_code(lang, literal);
        self.indented(2, || self.write_text(&highlighted, &mut wrapped));
        for line in wrapped.split_terminator('\n') {
            self.styled(band, out, |out| {
                out.push_str("  ");
                out.push_str(line);
            });
            out.push('\n');
        }
        out.push('\n');
    }

    // [spec:mw:req:ansi.adapter.theme]
    fn write_thematic_break(&self, out: &mut String) {
        let width = self.width().unwrap_or(60);
        let rule = self.dim_or(self.options.theme.thematic_break);
        out.push_str(&self.run(rule, &"─".repeat(width)));
        out.push_str("\n\n");
    }

    // [spec:mw:req:ansi.adapter.theme]
    fn write_alert<Ext>(
        &self,
        kind: &AlertKind,
        title: Option<&str>,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let theme = self.options.theme.alert;
        let (accent, default_title) = match kind {
            AlertKind::Note => (theme.note.unwrap_or(Color::Named(4)), "Note"),
            AlertKind::Tip => (theme.tip.unwrap_or(Color::Named(2)), "Tip"),
            AlertKind::Important => (theme.important.unwrap_or(Color::Named(3)), "Important"),
            AlertKind::Warning => (theme.warning.unwrap_or(Color::Named(1)), "Warning"),
            AlertKind::Caution => (theme.caution.unwrap_or(Color::Named(9)), "Caution"),
        };
        let style = CellStyle {
            fg: Some(accent),
            ..BOLD
        };
        self.write_text(&self.run(style, title.unwrap_or(default_title)), out);
        out.push('\n');
        let body = self.indented(2, || self.block_buffer(children))?;
        let bar = CellStyle {
            fg: Some(accent),
            ..CellStyle::default()
        };
        let bar = self.run(bar, "│");
        self.write_prefixed(&body, &format!("{bar} "), &format!("{bar} "), &bar, out);
        Ok(())
    }

    fn write_definition_list<Ext>(
        &self,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        for chunk in children.chunks(2) {
            if let [
                Node::DefinitionTerm { children: term, .. },
                Node::DefinitionDescription { children: desc, .. },
            ] = chunk
            {
                let mut title = String::new();
                self.styled(BOLD, &mut title, |title| self.write_inlines(term, title))?;
                self.write_text(&title, out);
                out.push('\n');
                self.write_definition_body(desc, out)?;
            }
        }
        Ok(())
    }

    fn write_definition_body<Ext>(
        &self,
        desc: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut body = String::new();
        for d in desc {
            self.indented(2, || self.write_block(d, &mut body))?;
        }
        self.write_prefixed(&body, "  ", "  ", "", out);
        Ok(())
    }

    fn write_footnote_section<Ext>(
        &self,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        if children.is_empty() {
            return Ok(());
        }
        self.write_text(&self.run(DIM, "---"), out);
        out.push('\n');
        self.write_children(children, out)
    }

    fn write_footnote_definition<Ext>(
        &self,
        label: &str,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let prefix = format!("{} ", self.run(DIM, &format!("[^{label}]")));
        let columns = visible_len(&prefix);
        let body = self.indented(columns, || self.block_buffer(children))?;
        self.write_prefixed(&body, &prefix, &" ".repeat(columns), "", out);
        Ok(())
    }

    /// Hand a custom payload to the configured renderer, giving it closures
    /// to recurse back into block and inline rendering.
    pub(super) fn write_custom<Ext>(
        &self,
        payload: &Ext,
        children: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let walk_block = |node: &Node<Ext>, o: &mut String| self.write_block(node, o);
        let walk_inlines = |nodes: &[Node<Ext>], o: &mut String| self.write_inlines(nodes, o);
        let walker = AnsiWalker {
            walk_block: &walk_block,
            walk_inlines: &walk_inlines,
        };
        self.custom.render_custom(payload, children, out, &walker)
    }

    // [spec:mw:req:ansi.adapter.theme]
    fn write_table<Ext>(
        &self,
        alignments: &[Option<TableAlignment>],
        header: &[Node<Ext>],
        rows: &[Node<Ext>],
        out: &mut String,
    ) -> Result<(), AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let cells = self.table_cell_text(header, rows)?;
        if cells.is_empty() {
            return Ok(());
        }
        let columns = cells.iter().map(|c| c.len()).max().unwrap_or(1);
        let mut widths = vec![0usize; columns];
        for row in &cells {
            for (i, text) in row.iter().enumerate() {
                widths[i] = widths[i].max(visible_len(text));
            }
        }

        let natural_width = widths.iter().sum::<usize>() + 3 * columns + 1;
        if self.width().is_some_and(|width| natural_width > width)
            || cells.iter().flatten().any(|text| text.contains('\n'))
        {
            let labels = if header.is_empty() {
                None
            } else {
                cells.first()
            };
            let data = if labels.is_some() && cells.len() > 1 {
                &cells[1..]
            } else {
                &cells[..]
            };
            for row in data {
                for (column, cell) in row.iter().enumerate() {
                    let label = labels
                        .and_then(|labels| labels.get(column))
                        .cloned()
                        .unwrap_or_else(|| format!("Column {}", column + 1));
                    self.write_text(&format!("{label}: {cell}"), out);
                    out.push('\n');
                }
                out.push('\n');
            }
            return Ok(());
        }

        let border = CellStyle {
            fg: self.options.theme.table_border,
            ..CellStyle::default()
        };
        let edge = self.run(border, "│");
        let draw_border = |out: &mut String, left: char, mid: char, right: char, fill: char| {
            let mut line = String::from(left);
            for (i, w) in widths.iter().enumerate() {
                for _ in 0..w + 2 {
                    line.push(fill);
                }
                if i + 1 < widths.len() {
                    line.push(mid);
                }
            }
            line.push(right);
            out.push_str(&self.run(border, &line));
            out.push('\n');
        };
        let draw_row = |out: &mut String, line: &[String]| {
            out.push_str(&edge);
            for (i, w) in widths.iter().enumerate() {
                out.push(' ');
                let cell = line.get(i).map(|s| s.as_str()).unwrap_or("");
                let pad = w.saturating_sub(visible_len(cell));
                let left = match alignments.get(i).copied().flatten() {
                    Some(TableAlignment::Right) => pad,
                    Some(TableAlignment::Center) => pad / 2,
                    _ => 0,
                };
                out.push_str(&" ".repeat(left));
                out.push_str(cell);
                out.push_str(&" ".repeat(pad - left));
                out.push(' ');
                out.push_str(&edge);
            }
            out.push('\n');
        };

        draw_border(out, '┌', '┬', '┐', '─');
        if !header.is_empty() {
            draw_row(out, &cells[0]);
            draw_border(out, '├', '┼', '┤', '─');
            for line in &cells[1..] {
                draw_row(out, line);
            }
        } else {
            for line in &cells {
                draw_row(out, line);
            }
        }
        draw_border(out, '└', '┴', '┘', '─');
        out.push('\n');
        Ok(())
    }

    /// Header rows followed by body rows, each row rendered to one string
    /// of styled cell text.
    fn table_cell_text<Ext>(
        &self,
        header: &[Node<Ext>],
        rows: &[Node<Ext>],
    ) -> Result<Vec<Vec<String>>, AnsiError>
    where
        R: RenderAnsiCustom<Ext>,
    {
        let mut cells: Vec<Vec<String>> = Vec::new();
        for row in header.iter().chain(rows.iter()) {
            if let Node::TableRow {
                cells: row_cells, ..
            } = row
            {
                let mut line = Vec::with_capacity(row_cells.len());
                for cell in row_cells {
                    if let Node::TableCell { children, .. } = cell {
                        let mut text = String::new();
                        self.write_inlines(children, &mut text)?;
                        line.push(text);
                    }
                }
                cells.push(line);
            }
        }
        Ok(cells)
    }
}
