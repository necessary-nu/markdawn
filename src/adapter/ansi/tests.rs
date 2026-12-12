use super::*;
use crate::node::{AlertKind, Node, SourceSpan};

fn render<Ext>(node: Node<Ext>) -> String
where
    (): RenderAnsiCustom<Ext>,
{
    AnsiAdapter::new().render_node(&node).unwrap()
}

fn render_at(node: Node<()>, color: ColorDepth) -> String {
    AnsiAdapter::new()
        .with_options(AnsiOptions {
            width: None,
            hyperlinks: true,
            color,
            ..Default::default()
        })
        .render_node(&node)
        .unwrap()
}

fn code_block(info: &str, literal: &str) -> Node<()> {
    Node::CodeBlock {
        info: Some(info.into()),
        literal: literal.into(),
        source: SourceSpan::default(),
    }
}

fn txt(s: &str) -> Node<()> {
    Node::Text {
        text: s.into(),
        source: SourceSpan::default(),
    }
}

fn parse(source: &str) -> Vec<Node<()>> {
    let mut parser = crate::Parser::<()>::builder().with_all().build();
    let mut sink = crate::VecSink::new();
    parser.push_str(source, &mut sink).unwrap();
    parser.finish(&mut sink).unwrap();
    let mut blocks = indexmap::IndexMap::new();
    for event in sink.into_items() {
        match event {
            StreamItem::Upsert(emission) => {
                blocks.insert(emission.id, emission.node);
            }
            StreamItem::Delete { id } => {
                blocks.shift_remove(&id);
            }
        }
    }
    blocks.into_values().collect()
}

/// Every top-level block of `source`, each passed to `write`.
fn blocks(source: &str, write: impl Fn(&Node<()>, &mut String) -> Result<(), AnsiError>) -> String {
    let mut out = String::new();
    for node in parse(source) {
        write(&node, &mut out).expect("built-in nodes render");
    }
    out
}

fn plain_adapter() -> AnsiAdapter {
    AnsiAdapter::new().with_options(AnsiOptions::default())
}

fn expect(holds: bool, what: &str, output: &str) -> Result<(), String> {
    if holds {
        Ok(())
    } else {
        Err(format!("{what}: {output:?}"))
    }
}

fn expect_eq(actual: &str, expected: &str) -> Result<(), String> {
    expect(
        actual == expected,
        &format!("expected {expected:?}"),
        actual,
    )
}

const STYLED: &str = "# Title `code`\n\n**b** *i* ~~s~~ `c` ==m==[^1] x\n\n> quote\n\n> [!NOTE]\n> alert\n\n---\n\nTerm\n: Def\n\n```rust\nfn main() {}\n```\n\n[^1]: note\n";

// [spec:mw:req:ansi.adapter.reset-discipline+1/test]
#[test]
fn runs_close_with_separate_disable_codes() -> Result<(), String> {
    fn styled_document() -> String {
        let adapter = plain_adapter();
        blocks(STYLED, |node, out| adapter.write_block(node, out))
    }

    fn assert_separate_disable_codes(out: String) -> Result<(), String> {
        expect(!out.contains("\x1b[0m"), "a full reset", &out)?;
        expect(
            out.contains("\x1b[1;36mTitle \x1b[48;5;237mcode\x1b[49m\x1b[22m\x1b[39m"),
            "heading runs",
            &out,
        )?;
        expect(
            out.contains("\x1b[1mb\x1b[22m \x1b[3mi\x1b[23m \x1b[9ms\x1b[29m"),
            "emphasis runs",
            &out,
        )?;
        expect(
            out.contains("\x1b[48;5;237mc\x1b[49m \x1b[30;43mm\x1b[39m\x1b[49m\x1b[2m[1]\x1b[22m"),
            "background runs",
            &out,
        )?;
        for code in ["22", "23", "29", "39", "49"] {
            expect(
                !out.contains(&format!("\x1b[{code};")),
                "a combined disable sequence",
                &out,
            )?;
        }
        Ok(())
    }

    assert_separate_disable_codes(styled_document())
}

// [spec:mw:req:ansi.adapter.reset-discipline+1/test]
#[test]
fn nested_runs_restore_the_enclosing_style() -> Result<(), String> {
    /// Nested runs from Markdown, and a bold run written inside a dim one.
    struct Nested {
        document: String,
        bold_in_dim: String,
    }

    fn nested_runs() -> Nested {
        let adapter = plain_adapter();
        let mut bold_in_dim = String::new();
        adapter.styled(DIM, &mut bold_in_dim, |text| {
            adapter.styled(BOLD, text, |text| text.push('b'));
            text.push('d');
        });
        let source = "# A **b** c\n\n==x `y` **z** w==\n";
        Nested {
            document: blocks(source, |node, out| adapter.write_block(node, out)),
            bold_in_dim,
        }
    }

    fn assert_nested_runs(
        Nested {
            document,
            bold_in_dim,
        }: Nested,
    ) -> Result<(), String> {
        // Strong adds nothing to an already bold heading.
        expect(
            document.contains("\x1b[1;36mA b c\x1b[22m\x1b[39m"),
            "heading",
            &document,
        )?;
        expect(
            document.contains("\x1b[48;5;237my\x1b[49m\x1b[43m"),
            "the highlight's background after a code span",
            &document,
        )?;
        expect(
            document.contains("\x1b[1mz\x1b[22m w"),
            "strong inside a highlight",
            &document,
        )?;
        expect_eq(&bold_in_dim, "\x1b[2m\x1b[1mb\x1b[22m\x1b[2md\x1b[22m")
    }

    assert_nested_runs(nested_runs())
}

// [spec:mw:req:ansi.adapter.reset-discipline+1/test]
#[test]
fn wrapping_and_foreign_escapes_close_only_open_attributes() -> Result<(), String> {
    /// Runs broken by wrapping, and a paragraph whose text leaves red open.
    struct Closed {
        wrapped: String,
        leaked: String,
    }

    fn closed_runs() -> Closed {
        let narrow = AnsiAdapter::new().with_options(AnsiOptions {
            width: Some(8),
            ..AnsiOptions::default()
        });
        let source = "**one two three** `four five six`\n";
        Closed {
            wrapped: blocks(source, |node, out| narrow.write_block(node, out)),
            leaked: blocks("\x1b[31mred\n", |node, out| narrow.write_block(node, out)),
        }
    }

    fn assert_closed_runs(Closed { wrapped, leaked }: Closed) -> Result<(), String> {
        expect(!wrapped.contains("\x1b[0m"), "a full reset", &wrapped)?;
        expect(
            wrapped.contains("\x1b[22m\n\x1b[1m"),
            "bold closed and re-opened at a wrap",
            &wrapped,
        )?;
        expect(
            wrapped.contains("\x1b[49m\n\x1b[48;5;237m"),
            "background closed and re-opened at a wrap",
            &wrapped,
        )?;
        expect_eq(&leaked, "\x1b[31mred\x1b[39m\n\n")
    }

    assert_closed_runs(closed_runs())
}

// [spec:mw:req:ansi.adapter.raw-html/test]
#[test]
fn raw_html_is_omitted_or_shown_literally() -> Result<(), String> {
    struct Html {
        omitted: String,
        literal: String,
    }

    fn raw_html() -> Html {
        let source = "Use <Foo bar=\"1\"> here.\n\n<Baz>\n\nafter\n";
        let omit = plain_adapter();
        let literal = AnsiAdapter::new().with_options(AnsiOptions {
            raw_html: RawHtml::Literal,
            ..AnsiOptions::default()
        });
        Html {
            omitted: blocks(source, |node, out| omit.write_block(node, out)),
            literal: blocks(source, |node, out| literal.write_block(node, out)),
        }
    }

    fn assert_raw_html(Html { omitted, literal }: Html) -> Result<(), String> {
        expect_eq(&omitted, "Use  here.\n\nafter\n\n")?;
        expect_eq(&literal, "Use <Foo bar=\"1\"> here.\n\n<Baz>\n\nafter\n\n")
    }

    assert_raw_html(raw_html())
}

/// Markdown and the plain text it lays out to.
const SPACING: [(&str, &str); 9] = [
    (
        "- a\n- b\n\n| x |\n|---|\n| 1 |\n",
        "  • a\n  • b\n\n┌───┐\n│ x │\n├───┤\n│ 1 │\n└───┘\n\n",
    ),
    ("- a\n\n- b\n\nafter", "  • a\n\n  • b\n\nafter\n\n"),
    (
        "1. a\n   - b\n   - c\n2. d\n\nafter",
        "  1. a\n       • b\n       • c\n  2. d\n\nafter\n\n",
    ),
    ("- a\n\n  more\n- b\n", "  • a\n\n    more\n\n  • b\n\n"),
    (
        "- [ ] todo\n- [x] done\n-\n",
        "  • [ ] todo\n  • [x] done\n  •\n\n",
    ),
    ("> q1\n>\n> q2\n\nafter", "│ q1\n│\n│ q2\n\nafter\n\n"),
    ("> [!NOTE]\n> body\n\nafter", "Note\n│ body\n\nafter\n\n"),
    (
        "Term\n: Def\n\nTerm 2\n: Def 2\n\nafter",
        "Term\n  Def\n\nTerm 2\n  Def 2\n\nafter\n\n",
    ),
    (
        "- a\n  ```\n  code\n  ```\n- b\n",
        "  • a\n      code\n  • b\n\n",
    ),
];

// [spec:mw:req:ansi.adapter.block-spacing/test]
#[test]
fn blocks_end_in_one_blank_line() -> Result<(), String> {
    fn laid_out_spacing() -> Vec<String> {
        let adapter = plain_adapter();
        SPACING
            .iter()
            .map(|(source, _)| {
                let laid_out = blocks(source, |node, out| adapter.write_block(node, out));
                strip_ansi_escapes::strip_str(laid_out)
            })
            .collect()
    }

    fn assert_spacing(laid_out: Vec<String>) -> Result<(), String> {
        expect(laid_out.len() == SPACING.len(), "every case laid out", "")?;
        for ((_, expected), actual) in SPACING.iter().zip(&laid_out) {
            expect_eq(actual, expected)?;
        }
        Ok(())
    }

    assert_spacing(laid_out_spacing())
}

#[test]
fn heading_gets_bold_color() {
    let node: Node<()> = Node::Heading {
        level: 1,
        children: vec![txt("Hello")],
        source: SourceSpan::default(),
    };
    let out = render(node);
    assert!(out.contains("\x1b[1;36m"));
    assert!(out.contains("Hello"));
    assert!(out.contains("━"));
}

// [spec:mw:req:ansi.adapter.reset-discipline+1/test]
#[test]
fn emphasis_and_strong_wrap_content() {
    let para: Node<()> = Node::Paragraph {
        children: vec![
            Node::Emphasis {
                children: vec![txt("italic")],
                source: SourceSpan::default(),
            },
            txt(" "),
            Node::Strong {
                children: vec![txt("bold")],
                source: SourceSpan::default(),
            },
        ],
        source: SourceSpan::default(),
    };
    let out = render(para);
    assert!(out.contains("\x1b[3mitalic\x1b[23m"));
    assert!(out.contains("\x1b[1mbold\x1b[22m"));
}

// [spec:mw:req:ansi.adapter.links/test]
#[test]
fn link_emits_osc8_by_default() {
    let link: Node<()> = Node::Link {
        destination: "https://silo.dev".into(),
        title: None,
        children: vec![txt("site")],
        source: SourceSpan::default(),
    };
    let out = render(link);
    assert!(out.contains("\x1b]8;;https://silo.dev\x1b\\"));
    assert!(out.contains("site"));
    assert!(out.contains("\x1b]8;;\x1b\\"));
}

// [spec:mw:req:ansi.adapter.code-block+3/test]
#[test]
fn ansi_code_block_passes_through_verbatim() {
    let block: Node<()> = Node::CodeBlock {
        info: Some("ansi".into()),
        literal: "\x1b[31mred\x1b[0m\n".into(),
        source: SourceSpan::default(),
    };
    let out = render(block);
    assert!(out.contains("\x1b[31mred\x1b[0m"));
}

// [spec:mw:req:ansi.adapter.code-block+3/test]
#[test]
fn non_ansi_code_block_indents_with_bg() {
    let block: Node<()> = Node::CodeBlock {
        info: Some("rust".into()),
        literal: "fn main() {}\n".into(),
        source: SourceSpan::default(),
    };
    let out = render(block);
    assert!(out.contains("\x1b[2mrust\x1b[22m"));
    assert!(out.contains("\x1b[48;5;236m  fn main() {}\x1b[49m\n"));
    assert!(out.contains("fn main"));
}

#[test]
fn alert_title_and_bar() {
    let alert: Node<()> = Node::Alert {
        kind: AlertKind::Warning,
        title: Some("Watch out".into()),
        children: vec![Node::Paragraph {
            children: vec![txt("careful")],
            source: SourceSpan::default(),
        }],
        source: SourceSpan::default(),
    };
    let out = render(alert);
    assert!(out.contains("\x1b[1;31mWatch out\x1b[22m\x1b[39m"));
    assert!(out.contains("│"));
    assert!(out.contains("careful"));
}

#[test]
fn ordered_list_uses_numeric_prefix_with_start() {
    let list: Node<()> = Node::List {
        ordered: true,
        start: Some(3),
        tight: Some(true),
        children: vec![
            Node::Item {
                children: vec![Node::Paragraph {
                    children: vec![txt("three")],
                    source: SourceSpan::default(),
                }],
                source: SourceSpan::default(),
            },
            Node::Item {
                children: vec![Node::Paragraph {
                    children: vec![txt("four")],
                    source: SourceSpan::default(),
                }],
                source: SourceSpan::default(),
            },
        ],
        source: SourceSpan::default(),
    };
    let out = render(list);
    assert!(out.contains("3. three"));
    assert!(out.contains("4. four"));
}

// [spec:mw:req:ansi.adapter.wrapping+1/test]
// [spec:mw:def:ansi.adapter.surface+2/test]
#[test]
fn wrap_respects_width_option() {
    let para: Node<()> = Node::Paragraph {
        children: vec![txt("one two three four five six seven eight nine ten")],
        source: SourceSpan::default(),
    };
    let out = AnsiAdapter::new()
        .with_options(AnsiOptions {
            width: Some(14),
            hyperlinks: true,
            color: ColorDepth::Ansi256,
            ..Default::default()
        })
        .render_node(&para)
        .unwrap();
    // Should not be a single long line.
    let first_line = out.lines().next().unwrap();
    assert!(first_line.chars().count() <= 14, "got `{first_line}`");
}

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[test]
fn downgrade_maps_each_depth() {
    for (depth, expected) in [
        (ColorDepth::TrueColor, Some(Color::Rgb(255, 100, 50))),
        (ColorDepth::Ansi256, Some(Color::Palette(203))),
        (ColorDepth::Basic16, Some(Color::Named(9))),
        (ColorDepth::Plain, None),
    ] {
        assert_eq!(downgrade(Color::Rgb(255, 100, 50), depth), expected);
    }
    // A palette index survives 256 but not 16.
    assert_eq!(
        downgrade(Color::Palette(236), ColorDepth::Ansi256),
        Some(Color::Palette(236))
    );
    assert_eq!(
        downgrade(Color::Palette(236), ColorDepth::Basic16),
        Some(Color::Named(0))
    );
    // Named entries are already 16-colour and never move.
    for depth in [
        ColorDepth::TrueColor,
        ColorDepth::Ansi256,
        ColorDepth::Basic16,
    ] {
        assert_eq!(downgrade(Color::Named(6), depth), Some(Color::Named(6)));
        assert_eq!(downgrade(Color::Named(15), depth), Some(Color::Named(15)));
    }
    assert_eq!(downgrade(Color::Named(6), ColorDepth::Plain), None);
}

/// Markdown reaching every styled construct the adapter draws, plus
/// already-styled `ansi` and `terminal` blocks.
const TRANSCRIBED: &str = "# Title\n\n*it* **bold ~~gone~~** ==mark== `code` \
    [link](https://x.dev)[^1] and a line long enough to wrap\n\n\
    > [!NOTE]\n> body\n\n- [x] item\n\n| a |\n|---|\n| **b** |\n\n\
    Term\n: Def\n\n---\n\n```rust\nfn main() {}\n```\n\n\
    ```ansi\n\x1b[31mred\x1b[0m \x1b[2K\x1b]8;;https://y.dev\x1b\\y\x1b]8;;\x1b\\\n```\n\n\
    ```terminal\n\x1b[1;32mok\x1b[0m\n```\n\n[^1]: note\n";

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[test]
fn plain_output_is_styled_output_without_sgr() -> Result<(), String> {
    struct Renders {
        plain: String,
        styled: String,
        stripped: String,
    }

    fn renders() -> Renders {
        let at = |color| {
            AnsiAdapter::new().with_options(AnsiOptions {
                width: Some(24),
                hyperlinks: true,
                color,
                ..AnsiOptions::default()
            })
        };
        let plain = at(ColorDepth::Plain);
        let styled = at(ColorDepth::TrueColor);
        let styled = blocks(TRANSCRIBED, |node, out| styled.write_block(node, out));
        Renders {
            plain: blocks(TRANSCRIBED, |node, out| plain.write_block(node, out)),
            stripped: layout::strip_sgr(&styled),
            styled,
        }
    }

    fn assert_renders(
        Renders {
            plain,
            styled,
            stripped,
        }: Renders,
    ) -> Result<(), String> {
        expect(
            !plain.replace("\x1b[2K", "").contains("\x1b["),
            "only the transcript's erase survives as a control sequence",
            &plain,
        )?;
        expect(
            styled.contains("\x1b[1m"),
            "the styled render has SGR",
            &styled,
        )?;
        expect_eq(&plain, &stripped)?;
        expect_eq(
            &strip_ansi_escapes::strip_str(&plain),
            &strip_ansi_escapes::strip_str(&styled),
        )?;
        expect(
            plain.contains("\x1b]8;;https://x.dev\x1b\\")
                && plain.contains("\x1b]8;;https://y.dev\x1b\\"),
            "OSC 8 hyperlinks are kept",
            &plain,
        )
    }

    assert_renders(renders())
}

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[test]
fn basic16_reduces_the_code_block_band() {
    let block = code_block("rust", "fn main() {}\n");
    for depth in [ColorDepth::TrueColor, ColorDepth::Ansi256] {
        assert!(render_at(block.clone(), depth).contains("\x1b[48;5;236m"));
    }
    let reduced = render_at(block, ColorDepth::Basic16);
    assert!(
        reduced.contains("\x1b[40m") && !reduced.contains("48;5;"),
        "expected a named background at Basic16; got {reduced:?}"
    );
}

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[test]
fn basic16_reduces_the_code_span_background() {
    let span: Node<()> = Node::CodeSpan {
        code: "x".into(),
        source: SourceSpan::default(),
    };
    assert!(render_at(span.clone(), ColorDepth::Ansi256).contains("\x1b[48;5;237m"));
    assert!(render_at(span, ColorDepth::Basic16).contains("\x1b[40m"));
}

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[test]
fn named_runs_are_identical_at_every_depth() {
    let heading: Node<()> = Node::Heading {
        level: 1,
        children: vec![txt("Hello")],
        source: SourceSpan::default(),
    };
    let alert: Node<()> = Node::Alert {
        kind: AlertKind::Caution,
        title: None,
        children: vec![],
        source: SourceSpan::default(),
    };
    for node in [heading, alert] {
        let truecolor = render_at(node.clone(), ColorDepth::TrueColor);
        for depth in [ColorDepth::Ansi256, ColorDepth::Basic16] {
            assert_eq!(render_at(node.clone(), depth), truecolor);
        }
    }
}

// [spec:mw:req:ansi.adapter.color-depth+2/test]
#[cfg(feature = "terminal")]
#[test]
fn terminal_transcript_colors_follow_the_depth() {
    let block = code_block("terminal", "\x1b[38;2;255;100;50mhot\x1b[0m");
    let truecolor = render_at(block.clone(), ColorDepth::TrueColor);
    assert!(truecolor.contains("\x1b[38;2;255;100;50m"), "{truecolor:?}");

    let palette = render_at(block.clone(), ColorDepth::Ansi256);
    assert!(palette.contains("\x1b[38;5;203m"), "{palette:?}");
    assert!(!palette.contains("38;2;"));

    let basic = render_at(block, ColorDepth::Basic16);
    assert!(basic.contains("\x1b[91m"), "{basic:?}");
    assert!(!basic.contains("38;5;") && !basic.contains("38;2;"));
}

/// Markdown reaching every themed role but syntax.
const THEMED: &str = "# One\n\n## Two\n\n### Three\n\n\
    Text `span` ==mark== [link](https://x.dev)\n\n> quoted\n\n- item\n\n1. first\n\n\
    | a |\n|---|\n| b |\n\n---\n\n> [!WARNING]\n> careful\n\n```rust\nfn main() {}\n```\n";

const ONE: AnsiColor = AnsiColor::Rgb(1, 2, 3);
const TWO: AnsiColor = AnsiColor::Rgb(4, 5, 6);

/// A role's name, the theme edit that colours it, and the text it alone
/// restyles, in reading order.
type ThemeCase = (&'static str, fn(&mut AnsiTheme), String);

fn theme_cases() -> Vec<ThemeCase> {
    vec![
        (
            "heading colour",
            |t| t.headings[0].color = Some(ONE),
            "One━━━".into(),
        ),
        (
            "heading attributes",
            |t| {
                t.headings[2].bold = Some(false);
                t.headings[2].italic = Some(true);
            },
            "Three".into(),
        ),
        (
            "inline code",
            |t| {
                t.inline_code = ColorPair {
                    fg: Some(ONE),
                    bg: Some(TWO),
                }
            },
            "span".into(),
        ),
        (
            "mark",
            |t| {
                t.mark = ColorPair {
                    fg: Some(ONE),
                    bg: Some(TWO),
                }
            },
            "mark".into(),
        ),
        (
            "link",
            |t| {
                t.link = LinkTheme {
                    fg: Some(ONE),
                    url: Some(TWO),
                }
            },
            "linkhttps://x.dev".into(),
        ),
        (
            "block quote",
            |t| {
                t.blockquote = QuoteTheme {
                    bar: Some(ONE),
                    fg: Some(TWO),
                }
            },
            "│quoted".into(),
        ),
        ("list bullet", |t| t.list_bullet = Some(ONE), "•1.".into()),
        (
            "table border",
            |t| t.table_border = Some(ONE),
            "┌───┐││├───┤││└───┘".into(),
        ),
        (
            "thematic break",
            |t| t.thematic_break = Some(ONE),
            "─".repeat(40),
        ),
        ("alert", |t| t.alert.warning = Some(ONE), "Warning│".into()),
        (
            "code label",
            |t| t.code_block.label = Some(ONE),
            "rust".into(),
        ),
        (
            "code text",
            |t| t.code_block.fg = Some(ONE),
            "fn main() {}".into(),
        ),
        (
            "code band",
            |t| t.code_block.bg = Some(ONE),
            "  fn main() {}".into(),
        ),
    ]
}

fn themed_adapter(theme: AnsiTheme, color: ColorDepth) -> AnsiAdapter {
    AnsiAdapter::new().with_options(AnsiOptions {
        width: Some(40),
        hyperlinks: false,
        color,
        raw_html: RawHtml::Omit,
        theme,
    })
}

// [spec:mw:req:ansi.adapter.theme/test]
#[cfg(feature = "terminal")]
#[test]
fn each_theme_role_restyles_only_its_own_text() -> Result<(), String> {
    /// One role's render compared with the default theme's, cell by cell.
    struct Restyled {
        role: &'static str,
        same_text: bool,
        changed: String,
        expected: String,
    }

    fn restyled() -> Vec<Restyled> {
        let grid = |theme| {
            let adapter = themed_adapter(theme, ColorDepth::TrueColor);
            let out = blocks(THEMED, |node, out| adapter.write_block(node, out));
            crate::terminal::ansi_snapshot_grid(&out.replace('\n', "\r\n"), Some(60), None).cells
        };
        let base = grid(AnsiTheme::default());
        theme_cases()
            .into_iter()
            .map(|(role, edit, expected)| {
                let mut theme = AnsiTheme::default();
                edit(&mut theme);
                let cells = grid(theme);
                let text = |cells: &Vec<Vec<crate::terminal::Cell>>| {
                    cells
                        .iter()
                        .flatten()
                        .map(|cell| cell.ch.clone())
                        .collect::<String>()
                };
                let changed = base
                    .iter()
                    .flatten()
                    .zip(cells.iter().flatten())
                    .filter(|(before, after)| before.style != after.style)
                    .map(|(_, after)| after.ch.clone())
                    .collect();
                Restyled {
                    role,
                    same_text: text(&base) == text(&cells),
                    changed,
                    expected,
                }
            })
            .collect()
    }

    fn assert_restyled(cases: Vec<Restyled>) -> Result<(), String> {
        for Restyled {
            role,
            same_text,
            changed,
            expected,
        } in cases
        {
            expect(same_text, &format!("{role} keeps the text"), &changed)?;
            expect(
                changed == expected,
                &format!("{role} restyles {expected:?}"),
                &changed,
            )?;
        }
        Ok(())
    }

    assert_restyled(restyled())
}

// [spec:mw:req:ansi.adapter.theme/test]
#[test]
fn heading_rules_and_plain_output_follow_the_theme() -> Result<(), String> {
    /// Renders whose differences are layout or the lack of any styling.
    struct Ruled {
        default: String,
        rules_moved: String,
        plain_default: String,
        plain_themed: String,
    }

    fn ruled() -> Ruled {
        let render = |source, theme, color| {
            let adapter = themed_adapter(theme, color);
            blocks(source, |node, out| adapter.write_block(node, out))
        };
        let headings = "# One\n\n## Two\n";
        let mut moved = AnsiTheme::default();
        moved.headings[0].rule = Some(false);
        moved.headings[1].rule = Some(true);
        let mut full = AnsiTheme::default();
        for (_, edit, _) in theme_cases() {
            edit(&mut full);
        }
        let colored =
            |theme| strip_ansi_escapes::strip_str(render(headings, theme, ColorDepth::Ansi256));
        Ruled {
            default: colored(AnsiTheme::default()),
            rules_moved: colored(moved),
            plain_default: render(THEMED, AnsiTheme::default(), ColorDepth::Plain),
            plain_themed: render(THEMED, full, ColorDepth::Plain),
        }
    }

    fn assert_ruled(
        Ruled {
            default,
            rules_moved,
            plain_default,
            plain_themed,
        }: Ruled,
    ) -> Result<(), String> {
        expect_eq(&default, "One\n━━━\n\nTwo\n\n")?;
        expect_eq(&rules_moved, "One\n\nTwo\n━━━\n\n")?;
        expect(
            !plain_themed.contains('\x1b'),
            "Plain emits no SGR",
            &plain_themed,
        )?;
        expect_eq(&plain_themed, &plain_default)
    }

    assert_ruled(ruled())
}
