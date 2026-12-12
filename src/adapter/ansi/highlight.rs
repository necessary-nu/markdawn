use std::collections::{BTreeMap, BTreeSet};

use super::{AnsiAdapter, ColorDepth};
use crate::ansi_style::Color;
use crate::highlight::{
    HighlightError, SyntaxAccent, SyntaxHighlighter, byte_range, capture_accent, paint_order,
};

#[derive(Default)]
pub(super) struct HighlightState {
    provider: Option<Box<dyn SyntaxHighlighter>>,
    diagnostics: Vec<HighlightError>,
}

// [spec:mw:req:bun-ink.highlighting]
impl<R> AnsiAdapter<R> {
    pub fn with_highlighter(mut self, provider: impl SyntaxHighlighter + 'static) -> Self {
        self.highlighter.get_mut().provider = Some(Box::new(provider));
        self
    }

    pub fn with_highlighter_error(mut self, error: HighlightError) -> Self {
        self.highlighter.get_mut().diagnostics.push(error);
        self
    }

    pub fn take_highlight_diagnostics(&self) -> Vec<HighlightError> {
        std::mem::take(&mut self.highlighter.borrow_mut().diagnostics)
    }

    // Colourless output is not highlighted at all, so it loads no grammar.
    // [spec:mw:req:ansi.adapter.color-depth+2]
    pub(super) fn highlight_code(&self, language: &str, source: &str) -> String {
        let mut state = self.highlighter.borrow_mut();
        let Some(provider) = state
            .provider
            .as_mut()
            .filter(|_| self.options.color != ColorDepth::Plain)
        else {
            return source.to_owned();
        };
        let result = provider.highlight(language, source);
        let diagnostics = provider.take_diagnostics();
        state.diagnostics.extend(diagnostics);
        let mut spans = match result {
            Ok(spans) => spans,
            Err(error) => {
                state.diagnostics.push(error);
                return source.to_owned();
            }
        };
        spans.retain(|span| {
            byte_range(source, span).is_some_and(|(start, end)| {
                source.is_char_boundary(start) && source.is_char_boundary(end)
            })
        });
        spans.sort_by(paint_order);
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
        let mut out = String::new();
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
            let accent = active
                .last()
                .and_then(|&rank| capture_accent(&spans[rank].capture))
                .and_then(|accent| self.sgr_color(accent_color(accent), false));
            if let Some(accent) = accent {
                // A reset after the final newline creates a phantom code-block
                // line. Keep newlines outside each span's color sequence.
                for line in source[*start..end].split_inclusive('\n') {
                    let text = line
                        .strip_suffix("\r\n")
                        .or_else(|| line.strip_suffix('\n'))
                        .unwrap_or(line);
                    if !text.is_empty() {
                        out.push_str("\x1b[");
                        out.push_str(&accent);
                        out.push('m');
                        out.push_str(text);
                        out.push_str("\x1b[39m");
                    }
                    out.push_str(&line[text.len()..]);
                }
            } else {
                out.push_str(&source[*start..end]);
            }
        }
        out
    }
}

fn accent_color(accent: SyntaxAccent) -> Color {
    match accent {
        SyntaxAccent::Keyword => Color::Rgb(198, 120, 221),
        SyntaxAccent::Function => Color::Rgb(97, 175, 239),
        SyntaxAccent::Type => Color::Rgb(229, 192, 123),
        SyntaxAccent::StringLiteral => Color::Rgb(152, 195, 121),
        SyntaxAccent::Comment => Color::Rgb(128, 138, 158),
        SyntaxAccent::Constant => Color::Rgb(209, 154, 102),
        SyntaxAccent::Attribute => Color::Rgb(224, 108, 117),
        SyntaxAccent::Escape => Color::Rgb(86, 182, 194),
        SyntaxAccent::Label => Color::Rgb(229, 192, 123),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnsiOptions, ColorDepth, SyntaxSpan};

    struct Provider;
    impl SyntaxHighlighter for Provider {
        fn highlight(
            &mut self,
            language: &str,
            _: &str,
        ) -> Result<Vec<SyntaxSpan>, HighlightError> {
            if language == "fail" {
                return Err(HighlightError::new("provider failed"));
            }
            Ok(vec![
                span(0, 7, "string", 0),
                span(0, 2, "keyword.control", 0),
                span(0, 2, "function", 1),
                span(3, 5, "unknown", 0),
                span(6, 7, "keyword", 10),
                span(0, 100, "keyword", 10),
                span(4, 3, "keyword", 10),
            ])
        }
        fn take_diagnostics(&mut self) -> Vec<HighlightError> {
            vec![HighlightError::new("partial injection")]
        }
    }
    fn span(start: u32, end: u32, capture: &str, pattern_index: u32) -> SyntaxSpan {
        SyntaxSpan {
            start,
            end,
            capture: capture.into(),
            pattern_index,
        }
    }

    // [spec:mw:req:bun-ink.highlighting/test]
    #[test]
    fn shared_precedence_bounds_fallback_and_diagnostics() {
        let adapter = AnsiAdapter::new()
            .with_highlighter(Provider)
            .with_options(AnsiOptions {
                color: ColorDepth::TrueColor,
                ..Default::default()
            });
        let output = adapter.highlight_code("test", "fn xxé");
        assert_eq!(strip_ansi_escapes::strip_str(&output), "fn xxé");
        assert!(output.starts_with("\x1b[38;2;97;175;239mfn\x1b[39m"));
        assert!(output.contains("\x1b[39mxx"));
        assert!(output.ends_with("\x1b[38;2;152;195;121mé\x1b[39m"));
        assert_eq!(
            adapter.take_highlight_diagnostics()[0].message(),
            "partial injection"
        );
        assert!(adapter.take_highlight_diagnostics().is_empty());
        assert_eq!(adapter.highlight_code("fail", "source"), "source");
        assert_eq!(adapter.take_highlight_diagnostics().len(), 2);
    }

    // [spec:mw:req:bun-ink.highlighting/test]
    #[test]
    fn highlighting_respects_every_color_depth() {
        for depth in [
            ColorDepth::Plain,
            ColorDepth::Basic16,
            ColorDepth::Ansi256,
            ColorDepth::TrueColor,
        ] {
            let adapter = AnsiAdapter::new()
                .with_highlighter(Provider)
                .with_options(AnsiOptions {
                    color: depth,
                    ..Default::default()
                });
            let output = adapter.highlight_code("test", "fn xxé");
            assert_eq!(strip_ansi_escapes::strip_str(&output), "fn xxé");
            match depth {
                ColorDepth::Plain => {
                    assert_eq!(output, "fn xxé");
                    assert!(adapter.take_highlight_diagnostics().is_empty());
                }
                ColorDepth::Basic16 => assert!(!output.contains("38;")),
                ColorDepth::Ansi256 => {
                    assert!(output.contains("38;5;"));
                    assert!(!output.contains("38;2;"));
                }
                ColorDepth::TrueColor => assert!(output.contains("38;2;")),
            }
        }
    }

    // [spec:mw:req:bun-ink.highlighting/test]
    #[test]
    fn highlighted_trailing_newlines_preserve_line_count() {
        let highlighted = AnsiAdapter::new().with_highlighter(Provider);
        let plain = AnsiAdapter::new();
        for source in ["fn xx\n\n", "fn x\r\n\n"] {
            let block: crate::Node<()> = crate::Node::CodeBlock {
                info: Some("test".into()),
                literal: source.into(),
                source: Default::default(),
            };
            let actual = highlighted.render_node(&block).unwrap();
            let expected = plain.render_node(&block).unwrap();
            assert_ne!(actual, expected);
            assert_eq!(
                strip_ansi_escapes::strip_str(actual),
                strip_ansi_escapes::strip_str(expected)
            );
        }
    }
}
