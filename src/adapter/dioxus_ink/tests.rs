use std::io;

use dioxus_ink::prelude::*;

use super::{
    InkOptions, InkRenderer, InkTheme, Markdown, RenderInkCustom, render_markdown, render_node,
};
use crate::ext::{CodeBlockRewrite, CodeBlockRewriter};
use crate::node::{Node, SourceSpan};

fn render_plain(source: &str, options: InkOptions, columns: usize) -> String {
    let source = source.to_owned();
    let mut dom = VirtualDom::new_with_props(
        |(source, options): (String, InkOptions)| render_markdown(&source, options),
        (source, options),
    );
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    tree.layout(columns, usize::MAX).plain()
}

fn render_frame(source: &str, options: InkOptions, columns: usize) -> dioxus_ink::Frame {
    let source = source.to_owned();
    let mut dom = VirtualDom::new_with_props(
        |(source, options): (String, InkOptions)| render_markdown(&source, options),
        (source, options),
    );
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    tree.layout(columns, usize::MAX)
}

#[test]
fn headings_and_paragraphs_reflow_as_native_boxes() {
    let md = "# Title\n\n## Subtitle\n\n### Third\n\nA short paragraph that wraps cleanly.";
    let wide = render_plain(md, InkOptions::all(), 40);
    let narrow = render_plain(md, InkOptions::all(), 18);

    assert!(wide.contains("Title"));
    assert!(
        wide.contains("━"),
        "H1 should draw a bold bottom border:\n{wide}"
    );
    assert!(wide.contains("Subtitle"));
    assert!(
        wide.contains("─"),
        "H2 should draw a single bottom border:\n{wide}"
    );
    assert!(wide.contains("Third"));
    assert!(wide.contains("A short paragraph that wraps cleanly."));
    assert!(
        narrow.lines().count() > wide.lines().count(),
        "narrow container should wrap into more lines:\nwide:\n{wide}\nnarrow:\n{narrow}"
    );
}

#[test]
fn inline_formatting_preserves_styles_and_text() {
    let md = "*em* **strong** ~~gone~~ ==mark== `code` $a+b$ ![logo](a.png) line1  \nline2";
    let frame = render_frame(md, InkOptions::all(), 80);
    let plain = frame.plain();

    for expected in [
        "em",
        "strong",
        "gone",
        "mark",
        "code",
        "$a+b$",
        "[img: logo]",
        "line1",
        "line2",
    ] {
        assert!(
            plain.contains(expected),
            "missing {expected:?} in:\n{plain}"
        );
    }

    let first_row = &frame.rows[0];
    let has_italic = first_row.iter().any(|c| c.style.italic && c.symbol == "e");
    let has_bold = first_row.iter().any(|c| c.style.bold && c.symbol == "s");
    let has_strike = first_row
        .iter()
        .any(|c| c.style.strikethrough && c.symbol == "g");
    assert!(has_italic, "expected italic cell for *em*");
    assert!(has_bold, "expected bold cell for **strong**");
    assert!(has_strike, "expected strikethrough cell for ~~gone~~");

    let scripts: Node<()> = Node::Paragraph {
        children: vec![
            Node::Text {
                text: "H".into(),
                source: SourceSpan::default(),
            },
            Node::Subscript {
                children: vec![Node::Text {
                    text: "2".into(),
                    source: SourceSpan::default(),
                }],
                source: SourceSpan::default(),
            },
            Node::Text {
                text: "O x".into(),
                source: SourceSpan::default(),
            },
            Node::Superscript {
                children: vec![Node::Text {
                    text: "2".into(),
                    source: SourceSpan::default(),
                }],
                source: SourceSpan::default(),
            },
        ],
        source: SourceSpan::default(),
    };
    let mut dom = VirtualDom::new_with_props(|node: Node<()>| render_node(&node, &()), scripts);
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    assert_eq!(tree.layout(40, usize::MAX).plain(), "H_{2}O x^{2}");
}

#[test]
fn links_emit_osc8_and_block_unsafe_schemes() {
    let md = "[Docs](https://example.com) and [Bad](javascript:alert(1))";

    let linked = render_frame(
        md,
        InkOptions {
            hyperlinks: true,
            ..InkOptions::all()
        },
        80,
    );
    let rendered_ansi = linked.lines(true).join("\n");
    assert!(
        rendered_ansi.contains("\x1b]8;;https://example.com\x1b\\"),
        "safe link should emit OSC 8:\n{rendered_ansi:?}"
    );
    assert!(
        !rendered_ansi.contains("javascript:"),
        "unsafe scheme must never appear in OSC 8:\n{rendered_ansi:?}"
    );
    assert!(linked.plain().contains("Docs"));
    assert!(linked.plain().contains("Bad"));

    let plain_links = render_plain(
        md,
        InkOptions {
            hyperlinks: false,
            ..InkOptions::all()
        },
        80,
    );
    assert!(plain_links.contains("Docs (https://example.com)"));
    assert!(!plain_links.contains("javascript:"));
}

#[test]
fn blockquotes_and_alerts_draw_vertical_accent_bars() {
    let md = "> Quoted line\n>\n> > Nested quote\n\n> [!TIP]\n> Helpful hint.\n\n> [!WARNING] Heads up\n> Care required.";
    let out = render_plain(md, InkOptions::all(), 50);

    assert!(out.contains("│ Quoted line"), "missing quote bar:\n{out}");
    assert!(
        out.contains("│ Nested quote"),
        "missing nested quote:\n{out}"
    );
    assert!(out.contains("Tip"), "missing default alert title:\n{out}");
    assert!(out.contains("Helpful hint."), "missing alert body:\n{out}");
    assert!(
        out.contains("Heads up"),
        "missing custom alert title:\n{out}"
    );
    assert!(
        out.contains("┃"),
        "alerts should use bold vertical bar:\n{out}"
    );
}

#[test]
fn lists_ordered_unordered_nested_and_tasks() {
    let md = "- alpha\n  - nested\n- beta\n\n5. five\n6. six\n\n- [x] done\n- [ ] todo";
    let out = render_plain(md, InkOptions::all(), 50);

    assert!(out.contains("• alpha"), "missing unordered bullet:\n{out}");
    assert!(out.contains("◦ nested"), "missing nested bullet:\n{out}");
    assert!(out.contains("5. five"), "missing ordered start=5:\n{out}");
    assert!(out.contains("6. six"), "missing ordered item 6:\n{out}");
    assert!(out.contains("[x] done"), "missing checked task:\n{out}");
    assert!(out.contains("[ ] todo"), "missing unchecked task:\n{out}");
}

#[test]
fn tables_render_bordered_columns_with_alignment() {
    let md = "| Item | Qty | Note |\n| :--- | :---: | ---: |\n| Apple | 2 | Fresh |\n| Pear | 10 | Sweet |";
    let frame = render_frame(md, InkOptions::all(), 60);
    let out = frame.plain();

    assert!(out.contains("┌"), "table should have outer border:\n{out}");
    assert!(out.contains("Item"));
    assert!(out.contains("Apple"));
    assert!(out.contains("Sweet"));

    let has_bold_header = frame
        .rows
        .iter()
        .flatten()
        .any(|c| c.style.bold && c.symbol == "I");
    assert!(has_bold_header, "expected bold header cells");
}

#[test]
fn code_block_rewriter_and_syntax_highlighting() {
    struct RewriteRust;
    impl CodeBlockRewriter for RewriteRust {
        fn rewrite(&self, info: Option<&str>, literal: &str) -> Option<CodeBlockRewrite> {
            (info == Some("pseudo")).then(|| CodeBlockRewrite {
                info: Some("rust".into()),
                literal: literal.replace("func ", "fn "),
            })
        }
    }

    let md = "```pseudo\nfunc main() {}\n```";
    let rendered = {
        let mut dom = VirtualDom::new_with_props(
            |source: String| {
                InkRenderer::default()
                    .with_options(InkOptions::all())
                    .with_code_block_rewriter(RewriteRust)
                    .render(&source)
            },
            md.to_owned(),
        );
        let mut tree = TerminalTree::default();
        dom.rebuild(&mut tree);
        tree.layout(50, usize::MAX).plain()
    };

    assert!(
        rendered.contains("rust"),
        "rewriter should update language label:\n{rendered}"
    );
    assert!(
        rendered.contains("fn main() {}"),
        "rewriter should transform body:\n{rendered}"
    );
    assert!(
        rendered.contains("╭"),
        "code block should have rounded border:\n{rendered}"
    );

    #[cfg(feature = "highlight")]
    {
        use crate::highlight::{HighlightError, SyntaxHighlighter, SyntaxSpan};

        struct MockHighlighter {
            fail: bool,
        }
        impl SyntaxHighlighter for MockHighlighter {
            fn highlight(
                &mut self,
                _lang: &str,
                source: &str,
            ) -> Result<Vec<SyntaxSpan>, HighlightError> {
                if self.fail {
                    return Err(HighlightError::new("boom"));
                }
                let kw_end = source.find(' ').unwrap_or(0) as u32;
                Ok(vec![SyntaxSpan {
                    start: 0,
                    end: kw_end,
                    capture: "keyword".into(),
                    pattern_index: 0,
                }])
            }
        }

        let mut dom = VirtualDom::new_with_props(
            |source: String| {
                InkRenderer::default()
                    .with_options(InkOptions::all())
                    .with_highlighter(MockHighlighter { fail: false })
                    .render(&source)
            },
            "```rust\nfn demo() {}\n```".to_owned(),
        );
        let mut tree = TerminalTree::default();
        dom.rebuild(&mut tree);
        let frame = tree.layout(50, usize::MAX);
        let has_colored_kw = frame
            .rows
            .iter()
            .flatten()
            .any(|c| c.symbol == "f" && c.style.color.as_deref() == Some("magenta"));
        assert!(
            has_colored_kw,
            "expected magenta keyword span in highlighted code"
        );

        let failing_renderer = InkRenderer::default()
            .with_options(InkOptions::all())
            .with_highlighter(MockHighlighter { fail: true });
        let mut dom = VirtualDom::new_with_props(
            |el: Element| el,
            failing_renderer.render("```rust\nfn demo() {}\n```"),
        );
        let mut tree = TerminalTree::default();
        dom.rebuild(&mut tree);
        assert!(tree.layout(50, usize::MAX).plain().contains("fn demo() {}"));
        let diags = failing_renderer.take_highlight_diagnostics();
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].message(), "boom");
    }
}

#[test]
fn breaks_footnotes_definitions_math_html_and_custom() {
    let md = "Term\n: Description\n\n---\n\n$$\nx^2 + y^2\n$$\n\nText[^1].\n\n[^1]: Footnote body.\n\n<div>raw</div>";
    let omitted = render_plain(md, InkOptions::all(), 50);
    assert!(omitted.contains("Term"));
    assert!(omitted.contains("Description"));
    assert!(omitted.contains("x^2 + y^2"));
    assert!(omitted.contains("[1]"));
    assert!(omitted.contains("Footnote body."));
    assert!(!omitted.contains("<div>raw</div>"));

    let with_html = render_plain(
        md,
        InkOptions {
            raw_html: true,
            ..InkOptions::all()
        },
        50,
    );
    assert!(with_html.contains("<div>raw</div>"));

    struct BadgeRenderer;
    impl RenderInkCustom<&'static str> for BadgeRenderer {
        fn render_custom(
            &self,
            payload: &&'static str,
            _children: &[Node<&'static str>],
        ) -> Element {
            let label = *payload;
            rsx! {
                row { border_style: "round",
                    text { bold: true, color: "green", "[{label}]" }
                }
            }
        }
    }

    let custom_node = Node::Custom {
        payload: "LIVE",
        children: Vec::new(),
        source: SourceSpan::default(),
    };
    let mut dom = VirtualDom::new_with_props(
        |node: Node<&'static str>| render_node(&node, &BadgeRenderer),
        custom_node,
    );
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    let rendered = tree.layout(30, usize::MAX).plain();
    assert!(
        rendered.contains("[LIVE]"),
        "custom node should render:\n{rendered}"
    );
}

#[test]
fn markdown_component_updates_reactively_in_dioxus_ink() -> io::Result<()> {
    #[component]
    fn InteractiveDoc() -> Element {
        let mut page = use_signal(|| 0usize);
        use_input(true, move |key| {
            if key.code == KeyCode::Enter {
                page += 1;
            }
        });
        let source = if page() == 0 {
            "# First Page\n\nPress Enter for **page two**.".to_owned()
        } else {
            "# Second Page\n\n- Updated item".to_owned()
        };
        let mut theme = InkTheme::default();
        theme.headings[0] = Some("green".into());
        rsx! {
            column { border_style: "round", padding_x: 1,
                Markdown { source, options: InkOptions::all(), theme }
            }
        }
    }

    let mut view = Renderer::mount(
        VirtualDom::new(InteractiveDoc),
        io::sink(),
        Options {
            columns: 44,
            rows: 16,
            ..Options::default()
        },
    )?;

    let first = view.frame.plain();
    assert!(first.contains("First Page"), "initial mount:\n{first}");
    assert!(first.contains("page two"), "initial body:\n{first}");

    view.input(Input::Key(Key::press(KeyCode::Enter)))?;
    let second = view.frame.plain();
    assert!(second.contains("Second Page"), "updated mount:\n{second}");
    assert!(second.contains("• Updated item"), "updated list:\n{second}");

    view.unmount()?;
    Ok(())
}

#[test]
fn theme_surface_bg_text_fg_and_task_colors() {
    let md = "Body prose.\n\n- [x] Done\n- [ ] Todo\n\n| A |\n| - |\n| B |\n\n```rust\nlet x = 1;\n```\n\n> [!NOTE]\n> Boxed alert.";
    let theme = InkTheme {
        text_fg: Some("#c9cce8".into()),
        surface_bg: Some("#14162c".into()),
        task_checked: Some("#8fd8b1".into()),
        task_unchecked: Some("#696d8a".into()),
        table_border: Some("#30335c".into()),
        code_block_border: Some("#30335c".into()),
        ..InkTheme::default()
    };

    let mut dom = VirtualDom::new_with_props(
        |(source, theme): (String, InkTheme)| {
            InkRenderer::default()
                .with_options(InkOptions::all())
                .with_theme(theme)
                .render(&source)
        },
        (md.to_owned(), theme),
    );
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    let frame = tree.layout(50, usize::MAX);

    let cells: Vec<_> = frame.rows.iter().flatten().collect();
    assert!(
        cells
            .iter()
            .any(|c| c.symbol == "┌" && c.style.background.as_deref() == Some("#14162c")),
        "table border should carry surface_bg"
    );
    assert!(
        cells
            .iter()
            .any(|c| c.symbol == "╭" && c.style.background.as_deref() == Some("#14162c")),
        "code block border should carry surface_bg"
    );
    assert!(
        cells
            .iter()
            .any(|c| c.symbol == "┃" && c.style.background.as_deref() == Some("#14162c")),
        "alert bar should carry surface_bg"
    );
    assert!(
        cells
            .iter()
            .any(|c| c.symbol == "B" && c.style.color.as_deref() == Some("#c9cce8")),
        "body/table text should carry text_fg"
    );
    assert!(
        cells
            .iter()
            .any(|c| c.symbol == "x" && c.style.color.as_deref() == Some("#8fd8b1")),
        "checked task should use task_checked"
    );
}

#[cfg(feature = "dioxus-ink-graphics")]
#[test]
fn mathml_and_images_emit_sixel_and_kitty() -> io::Result<()> {
    let md = "\
$$
\\int_{-\\infty}^{\\infty} e^{-x^2}\\,dx = \\sqrt{\\pi}
$$

![badge](data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%2280%22%20height%3D%2240%22%3E%3Crect%20width%3D%2280%22%20height%3D%2240%22%20rx%3D%226%22%20fill%3D%22%23f2a7b8%22%2F%3E%3C%2Fsvg%3E)
";
    let theme = InkTheme {
        code_block_fg: Some("#d6d9ef".into()),
        code_block_bg: Some("#1c1e3d".into()),
        code_block_header_bg: Some("#0d0f20".into()),
        ..InkTheme::default()
    };

    fn view((source, theme): (String, InkTheme)) -> Element {
        InkRenderer::default()
            .with_options(InkOptions::all())
            .with_theme(theme)
            .with_graphics(true, (10, 20))
            .render(&source)
    }

    let mut sixel_out = Vec::new();
    let sixel_host = Renderer::mount(
        VirtualDom::new_with_props(view, (md.to_owned(), theme.clone())),
        &mut sixel_out,
        Options {
            columns: 80,
            rows: 20,
            interactive: true,
            stdout_is_tty: true,
            graphics: GraphicsProtocol::Sixel,
            ..Options::default()
        },
    )?;
    assert_eq!(sixel_host.frame.graphics.len(), 2);
    sixel_host.unmount()?;
    let sixel = String::from_utf8(sixel_out).unwrap();
    assert!(sixel.contains("\x1bP0;1;0q\"1;1;"));

    let mut kitty_out = Vec::new();
    let kitty_host = Renderer::mount(
        VirtualDom::new_with_props(view, (md.to_owned(), theme)),
        &mut kitty_out,
        Options {
            columns: 80,
            rows: 20,
            interactive: true,
            stdout_is_tty: true,
            graphics: GraphicsProtocol::Kitty,
            ..Options::default()
        },
    )?;
    assert_eq!(kitty_host.frame.graphics.len(), 2);
    kitty_host.unmount()?;
    let kitty = String::from_utf8(kitty_out).unwrap();
    assert!(kitty.contains("\x1b_Ga=T,f=32,"));
    Ok(())
}

#[cfg(feature = "dioxus-ink-graphics")]
#[test]
fn inline_math_and_images_flow_in_prose_tables() -> io::Result<()> {
    let md = "\
Complexity is $O(n \\log n)$ with budget $\\sum_{i=1}^n w_i \\le C$ and icon ![dot](data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%2224%22%20height%3D%2216%22%3E%3Crect%20width%3D%2224%22%20height%3D%2216%22%20rx%3D%224%22%20fill%3D%22%238fd8b1%22%2F%3E%3C%2Fsvg%3E) inline.

| Stage | Cost |
| :--- | ---: |
| Parse | $O(k)$ |
| Flush | $O(1)$ |
";
    let theme = InkTheme {
        text_fg: Some("#d6d9ef".into()),
        surface_bg: Some("#14162c".into()),
        ..InkTheme::default()
    };

    fn view((source, theme): (String, InkTheme)) -> Element {
        InkRenderer::default()
            .with_options(InkOptions::all())
            .with_theme(theme)
            .with_graphics(true, (10, 20))
            .render(&source)
    }

    let mut sixel_out = Vec::new();
    let sixel_host = Renderer::mount(
        VirtualDom::new_with_props(view, (md.to_owned(), theme.clone())),
        &mut sixel_out,
        Options {
            columns: 80,
            rows: 16,
            interactive: true,
            stdout_is_tty: true,
            graphics: GraphicsProtocol::Sixel,
            ..Options::default()
        },
    )?;
    assert_eq!(sixel_host.frame.graphics.len(), 5);
    assert!(sixel_host.frame.graphics.iter().all(|g| g.rows == 1));
    let plain = sixel_host.frame.plain();
    assert!(plain.contains("Complexity is"));
    assert!(plain.contains("inline."));
    assert!(plain.contains("Parse"));
    assert!(plain.contains("Flush"));
    sixel_host.unmount()?;
    let sixel = String::from_utf8(sixel_out).unwrap();
    assert!(sixel.matches("\x1bP0;1;0q\"1;1;").count() >= 5);

    let mut kitty_out = Vec::new();
    let kitty_host = Renderer::mount(
        VirtualDom::new_with_props(view, (md.to_owned(), theme)),
        &mut kitty_out,
        Options {
            columns: 80,
            rows: 16,
            interactive: true,
            stdout_is_tty: true,
            graphics: GraphicsProtocol::Kitty,
            ..Options::default()
        },
    )?;
    assert_eq!(kitty_host.frame.graphics.len(), 5);
    kitty_host.unmount()?;
    let kitty = String::from_utf8(kitty_out).unwrap();
    assert!(kitty.matches("\x1b_Ga=T,f=32,").count() >= 5);
    Ok(())
}

#[test]
fn wide_table_wraps_inside_max_width() {
    let md = concat!(
        "| Node | Kind | Pass | What |\n",
        "|---|---|---|---|\n",
        "| `ttl-wiring-untested` | test | P1 | The 1s interval + notify wiring is the layer that panicked; only the pure `expire_stale_status` logic is tested. A smoke test driving `start_live_session` against a fake would cover the real seam. |\n",
        "| `notify-load-bearing` | fix | P2 | TTL expiry now depends on every worker status write being followed by `notify_one`; a missed notify means a stale notice that never visually clears. |\n",
    );

    fn view(source: String) -> Element {
        InkRenderer::default()
            .with_options(InkOptions::all())
            .with_max_width(88)
            .render(&source)
    }

    let mut dom = VirtualDom::new_with_props(view, md.to_owned());
    let mut tree = TerminalTree::default();
    dom.rebuild(&mut tree);
    let frame = tree.layout(90, usize::MAX);
    let plain = frame.plain();
    assert!(
        plain.contains("┌") && plain.contains("┐"),
        "missing top corners:\n{plain}"
    );
    assert!(
        plain.contains("└") && plain.contains("┘"),
        "missing bottom corners:\n{plain}"
    );
    assert!(
        plain.contains("the real seam."),
        "wide cell clipped:\n{plain}"
    );
    assert!(
        plain.contains("never visually") && plain.contains("clears."),
        "second wide cell clipped:\n{plain}"
    );
    assert!(
        plain.contains("ttl-wiring-untested"),
        "short col damaged:\n{plain}"
    );
    assert!(plain.contains("P1"), "narrow col missing:\n{plain}");
    for line in plain.lines().filter(|l| !l.trim().is_empty()) {
        assert!(
            line.ends_with('│') || line.ends_with('┐') || line.ends_with('┘'),
            "every table row must close its right border cleanly:\n{plain}"
        );
    }
}
