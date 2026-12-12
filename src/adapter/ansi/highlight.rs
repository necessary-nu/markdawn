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

    /// The spans `language` gives `source`, ordered for painting; none
    /// without a provider, and none, with a diagnostic, when it fails.
    fn syntax_spans(&self, language: &str, source: &str) -> Vec<crate::SyntaxSpan> {
        let mut state = self.highlighter.borrow_mut();
        let Some(provider) = state.provider.as_mut() else {
            return Vec::new();
        };
        let result = provider.highlight(language, source);
        let diagnostics = provider.take_diagnostics();
        state.diagnostics.extend(diagnostics);
        let mut spans = match result {
            Ok(spans) => spans,
            Err(error) => {
                state.diagnostics.push(error);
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

    /// The theme's colour for `capture`, else its default accent.
    // [spec:mw:req:ansi.adapter.theme]
    fn capture_color(&self, capture: &str) -> Option<Color> {
        self.options
            .theme
            .syntax
            .capture_color(capture)
            .or_else(|| capture_accent(capture).map(accent_color))
    }

    // Colourless output is not highlighted at all, so it loads no grammar.
    // Text no capture colours takes the theme's code colour.
    // [spec:mw:req:ansi.adapter.color-depth+2]
    // [spec:mw:req:ansi.adapter.theme]
    pub(super) fn highlight_code(&self, language: Option<&str>, source: &str) -> String {
        if self.options.color == ColorDepth::Plain {
            return source.to_owned();
        }
        let base = self.options.theme.code_block.fg;
        let spans = match language {
            Some(language) => self.syntax_spans(language, source),
            None => Vec::new(),
        };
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
                .and_then(|&rank| self.capture_color(&spans[rank].capture))
                .or(base)
                .and_then(|color| self.sgr_color(color, false));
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
    use crate::{AnsiOptions, AnsiTheme, ColorDepth, SyntaxRole, SyntaxSpan};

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
        let output = adapter.highlight_code(Some("test"), "fn xxé");
        assert_eq!(strip_ansi_escapes::strip_str(&output), "fn xxé");
        assert!(output.starts_with("\x1b[38;2;97;175;239mfn\x1b[39m"));
        assert!(output.contains("\x1b[39mxx"));
        assert!(output.ends_with("\x1b[38;2;152;195;121mé\x1b[39m"));
        assert_eq!(
            adapter.take_highlight_diagnostics()[0].message(),
            "partial injection"
        );
        assert!(adapter.take_highlight_diagnostics().is_empty());
        assert_eq!(adapter.highlight_code(Some("fail"), "source"), "source");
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
            let output = adapter.highlight_code(Some("test"), "fn xxé");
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

    // [spec:mw:req:ansi.adapter.theme/test]
    #[test]
    fn syntax_theme_overrides_accents_and_colours_the_rest() -> Result<(), String> {
        struct Painted {
            default: String,
            themed: String,
        }

        fn painted() -> Painted {
            let paint = |theme: AnsiTheme| {
                AnsiAdapter::new()
                    .with_highlighter(Provider)
                    .with_options(AnsiOptions {
                        color: ColorDepth::TrueColor,
                        theme,
                        ..Default::default()
                    })
                    .highlight_code(Some("test"), "fn xxé")
            };
            let mut theme = AnsiTheme::default();
            theme
                .syntax
                .set(SyntaxRole::Function, Some(Color::Rgb(1, 2, 3)));
            theme.code_block.fg = Some(Color::Rgb(7, 8, 9));
            Painted {
                default: paint(AnsiTheme::default()),
                themed: paint(theme),
            }
        }

        fn assert_painted(Painted { default, themed }: Painted) -> Result<(), String> {
            let mut problems = Vec::new();
            if !default.starts_with("\x1b[38;2;97;175;239mfn\x1b[39m") {
                problems.push(format!("default function accent: {default:?}"));
            }
            if !themed.starts_with("\x1b[38;2;1;2;3mfn\x1b[39m") {
                problems.push(format!("themed function role: {themed:?}"));
            }
            if !themed.contains("\x1b[38;2;152;195;121m") {
                problems.push(format!("unthemed string keeps its accent: {themed:?}"));
            }
            if !themed.contains("\x1b[38;2;7;8;9mxx\x1b[39m") {
                problems.push(format!("uncaptured code takes the code colour: {themed:?}"));
            }
            if strip_ansi_escapes::strip_str(&themed) != "fn xxé" {
                problems.push(format!("text kept: {themed:?}"));
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("\n"))
            }
        }

        assert_painted(painted())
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
