use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

fn escape_end(bytes: &[u8], start: usize) -> usize {
    let mut end = (start + 2).min(bytes.len());
    match bytes.get(start + 1) {
        Some(b'[') => {
            while end < bytes.len() {
                let byte = bytes[end];
                end += 1;
                if (0x40..=0x7e).contains(&byte) {
                    break;
                }
            }
        }
        Some(b']') => {
            while end < bytes.len() {
                if bytes[end] == 7 {
                    end += 1;
                    break;
                }
                if bytes[end] == 27 && bytes.get(end + 1) == Some(&b'\\') {
                    end += 2;
                    break;
                }
                end += 1;
            }
        }
        _ => {
            if bytes.get(start + 1).is_some_and(|byte| !byte.is_ascii()) {
                end = start + 1;
            }
        }
    }
    end
}

// Measure graphemes after removing escapes: a style change inside a combining
// sequence must not create a new wrapping boundary.
fn plain_and_offsets(input: &str) -> (String, Vec<(usize, usize)>) {
    let mut plain = String::new();
    let mut offsets = vec![(0, 0)];
    let mut index = 0;
    while index < input.len() {
        if input.as_bytes()[index] == 27 {
            index = escape_end(input.as_bytes(), index);
        } else {
            let ch = input[index..].chars().next().unwrap();
            plain.push(ch);
            index += ch.len_utf8();
            offsets.push((plain.len(), index));
        }
    }
    (plain, offsets)
}

/// `input` without its SGR sequences; every other escape stays.
// [spec:mw:req:ansi.adapter.color-depth+2]
pub(super) fn strip_sgr(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut index = 0;
    while let Some(offset) = input[index..].find('\x1b') {
        let start = index + offset;
        let end = escape_end(input.as_bytes(), start);
        out.push_str(&input[index..start]);
        let escape = &input[start..end];
        if !(escape.starts_with("\x1b[") && escape.ends_with('m')) {
            out.push_str(escape);
        }
        index = end;
    }
    out.push_str(&input[index..]);
    out
}

// [spec:mw:req:ansi.adapter.wrapping+1]
pub(super) fn visible_len(input: &str) -> usize {
    let (plain, _) = plain_and_offsets(input);
    let mut column = 0;
    let mut maximum = 0;
    for grapheme in plain.graphemes(true) {
        match grapheme {
            "\n" | "\r\n" => {
                maximum = maximum.max(column);
                column = 0;
            }
            "\t" => column += 4 - column % 4,
            _ => column += grapheme.width(),
        }
    }
    maximum.max(column)
}

#[derive(Default)]
struct Styles {
    sgr: std::collections::BTreeMap<u16, String>,
    link: String,
}

impl Styles {
    fn observe(&mut self, raw: &str) {
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != 27 {
                i += 1;
                continue;
            }
            let end = escape_end(bytes, i);
            let escape = &raw[i..end];
            if escape.starts_with("\x1b[") && escape.ends_with('m') {
                let parameters = &escape[2..escape.len() - 1];
                let parameters: Vec<_> = parameters.split(';').collect();
                let mut p = 0;
                while p < parameters.len() {
                    let code = parameters[p]
                        .split(':')
                        .next()
                        .unwrap_or("")
                        .parse::<u16>()
                        .unwrap_or(0);
                    let mut end = p + 1;
                    if matches!(code, 38 | 48 | 58) && !parameters[p].contains(':') {
                        end = (p + match parameters.get(p + 1) {
                            Some(&"2") => 5,
                            Some(&"5") => 3,
                            _ => 1,
                        })
                        .min(parameters.len());
                    }
                    let key = match code {
                        30..=38 | 90..=97 => 30,
                        40..=48 | 100..=107 => 40,
                        10..=19 => 10,
                        21 => 4,
                        _ => code,
                    };
                    let reset: &[u16] = match code {
                        22 => &[1, 2],
                        23 => &[3, 20],
                        24 => &[4],
                        25 => &[5, 6],
                        27 => &[7],
                        28 => &[8],
                        29 => &[9],
                        39 => &[30],
                        49 => &[40],
                        54 => &[51, 52],
                        55 => &[53],
                        59 => &[58],
                        _ => &[],
                    };
                    if code == 0 {
                        self.sgr.clear();
                    } else if !reset.is_empty() {
                        for code in reset {
                            self.sgr.remove(code);
                        }
                    } else {
                        self.sgr.insert(key, parameters[p..end].join(";"));
                    }
                    p = end;
                }
            } else if let Some(link) = escape.strip_prefix("\x1b]8;") {
                if link == ";\x1b\\" || link == ";\x07" {
                    self.link.clear();
                } else {
                    self.link = escape.to_owned();
                }
            }
            i = end;
        }
    }

    /// Disable every open attribute, one escape per disable code, so a
    // caller re-opening its own style on those codes keeps it; an
    // attribute with no disable code falls back to a full reset.
    // [spec:mw:req:ansi.adapter.reset-discipline+1]
    fn close(&self, out: &mut String) {
        let mut codes: Vec<&str> = Vec::new();
        for &key in self.sgr.keys() {
            let code = match key {
                1 | 2 => "22",
                3 | 20 => "23",
                4 => "24",
                5 | 6 => "25",
                7 => "27",
                8 => "28",
                9 => "29",
                10 => "10",
                30 => "39",
                40 => "49",
                51 | 52 => "54",
                53 => "55",
                58 => "59",
                _ => {
                    out.push_str("\x1b[0m");
                    return;
                }
            };
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
        for code in codes {
            out.push_str("\x1b[");
            out.push_str(code);
            out.push('m');
        }
    }

    fn newline(&self, out: &mut String) {
        if !self.link.is_empty() {
            out.push_str("\x1b]8;;\x1b\\");
        }
        self.close(out);
        out.push('\n');
        if !self.sgr.is_empty() {
            out.push_str("\x1b[");
            out.push_str(
                &self
                    .sgr
                    .values()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(";"),
            );
            out.push('m');
        }
        out.push_str(&self.link);
    }
}

// Styling the input leaves open at its end is closed there, so content
// that carries its own escapes cannot style the blocks after it.
// [spec:mw:req:ansi.adapter.wrapping+1]
// [spec:mw:req:ansi.adapter.reset-discipline+1]
pub(super) fn write_wrapped(input: &str, initial_col: usize, width: usize, out: &mut String) {
    let limit = if width == 0 { usize::MAX } else { width };
    let (plain, offsets) = plain_and_offsets(input);
    let graphemes: Vec<_> = plain.grapheme_indices(true).collect();
    let mut column = initial_col;
    let mut raw_start = 0;
    let mut styles = Styles::default();
    for (i, &(start, grapheme)) in graphemes.iter().enumerate() {
        let end = start + grapheme.len();
        let raw_end = offsets[offsets.binary_search_by_key(&end, |&(p, _)| p).unwrap()].1;
        let raw = &input[raw_start..raw_end];
        raw_start = raw_end;
        if grapheme == "\n" || grapheme == "\r\n" {
            let escapes = &raw[..raw.len() - grapheme.len()];
            out.push_str(escapes);
            styles.observe(escapes);
            styles.newline(out);
            column = initial_col;
            continue;
        }
        if grapheme == "\t" {
            let escapes = &raw[..raw.len() - 1];
            out.push_str(escapes);
            styles.observe(escapes);
            let spaces = 4 - column % 4;
            for _ in 0..spaces {
                if column >= limit {
                    styles.newline(out);
                    column = initial_col;
                }
                out.push(' ');
                column += 1;
            }
            continue;
        }
        let columns = grapheme.width();
        let starts_word = !grapheme.chars().all(char::is_whitespace)
            && i > 0
            && graphemes[i - 1].1.chars().all(char::is_whitespace);
        let word_width = if starts_word {
            graphemes[i..]
                .iter()
                .take_while(|(_, g)| !g.chars().all(char::is_whitespace))
                .map(|(_, g)| g.width())
                .sum::<usize>()
        } else {
            0
        };
        if column > initial_col
            && (column.saturating_add(columns) > limit
                || (word_width <= limit.saturating_sub(initial_col)
                    && column.saturating_add(word_width) > limit))
        {
            styles.newline(out);
            column = initial_col;
        }
        out.push_str(raw);
        styles.observe(raw);
        column += columns;
    }
    let tail = &input[raw_start..];
    out.push_str(tail);
    styles.observe(tail);
    styles.close(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(source: &str, width: usize) -> String {
        let mut parser = crate::Parser::<()>::builder().with_all().build();
        let mut sink = crate::VecSink::new();
        parser.push_str(source, &mut sink).unwrap();
        parser.finish(&mut sink).unwrap();
        let mut blocks = indexmap::IndexMap::new();
        for event in sink.into_items() {
            match event {
                crate::StreamItem::Upsert(emission) => {
                    blocks.insert(emission.id, emission.node);
                }
                crate::StreamItem::Delete { id } => {
                    blocks.shift_remove(&id);
                }
            }
        }
        crate::AnsiAdapter::new()
            .with_options(crate::AnsiOptions {
                width: Some(width),
                hyperlinks: true,
                ..Default::default()
            })
            .render_many(&blocks.into_values().collect::<Vec<_>>())
            .unwrap()
    }

    // [spec:mw:req:bun-ink.overflow/test]
    #[test]
    fn nested_blocks_preserve_text_within_width() {
        let source = "# 漢字 👩‍💻 heading\n\n> - **alpha  beta** [a long link](https://example.com)\n\n```text\n    indented\n\t漢字👩‍💻\n```\n\n| Name | Description |\n| --- | ---: |\n| A | long words in cell |\n| B | next row |\n";
        for width in [12, 24, 80] {
            let rendered = render(source, width);
            let plain = strip_ansi_escapes::strip_str(&rendered);
            assert!(
                plain.lines().all(|line| line.width() <= width),
                "{width}: {plain}"
            );
            assert!(plain.contains("👩‍💻"));
            assert!(!plain.contains('\t'));
            let compact: String = plain.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(compact.contains("indented"));
            if width == 12 {
                assert!(compact.contains("Description:longwordsincell"));
            }
        }
        assert!(render("> **bold text continues**", 10).contains("│\x1b[22m \x1b[1m"));
        let table = strip_ansi_escapes::strip_str(render(
            "| A | B |\n| :---: | ---: |\n| long | x |\n",
            80,
        ));
        assert!(table.contains("│  A   │ B │"), "{table}");
        assert_eq!(
            strip_ansi_escapes::strip_str(render("漢👩‍💻", 1)).trim(),
            "漢\n👩‍💻"
        );
    }

    // [spec:mw:req:ansi.adapter.wrapping+1/test]
    #[test]
    fn unicode_escapes_spaces_and_tabs_are_preserved() {
        let source = "\x1b[1m  漢字 e\x1b[31m\u{301} 👩‍💻\x1b[0m\tX\n\x1b]8;;https://example.com\x07long-link\x1b]8;;\x1b\\";
        let mut output = String::new();
        write_wrapped(source, 0, 6, &mut output);
        assert!(output.lines().all(|line| visible_len(line) <= 6));
        assert!(output.contains("e\x1b[31m\u{301}"));
        assert!(output.contains("👩‍💻"));
        assert!(!output.contains('\t'));
        let stripped = strip_ansi_escapes::strip_str(&output);
        assert_eq!(stripped.replace(['\n', ' '], ""), "漢字é👩‍💻Xlong-link");
        assert!(stripped.starts_with("  漢字"));
        assert_eq!(visible_len("\x1b[1;2~漢\x1b]8;;x\x1b\\é👩‍💻"), 5);
        let mut unbounded = String::new();
        write_wrapped("a  b\tZ\n\nend", 0, 0, &mut unbounded);
        assert_eq!(unbounded, "a  b    Z\n\nend");
        let mut narrow = String::new();
        write_wrapped("漢👩‍💻", 0, 1, &mut narrow);
        assert_eq!(narrow, "漢\n👩‍💻");
        let repeated = "\x1b[1mb\x1b[22m ".repeat(1000);
        let mut bounded = String::new();
        write_wrapped(&repeated, 0, 12, &mut bounded);
        assert!(bounded.len() < repeated.len() * 3);
    }
}
