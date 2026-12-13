use dioxus_ink::prelude::*;
use markdawn::dioxus_ink::{InkOptions, Markdown};

const SAMPLE: &str = r#"# Markdawn in dioxus-ink

Native Flexbox terminal markdown rendered directly as **Dioxus RSX** (`column`, `row`, `text`).

> [!TIP]
> Resize your terminal window — headings, quotes, lists, and code blocks reflow automatically.

## Features

- **Bold**, *italic*, ~~strikethrough~~, ==highlights==, and `inline code`
- [OSC 8 hyperlinks](https://github.com/necessary-nu/markdawn) (press `h` to toggle)
- [x] Native `dioxus-ink` RSX components
- [x] Reactive signals & keyboard shortcuts

| Element | Dioxus Tag | Reflows |
| :--- | :---: | ---: |
| Quote | `row` + `border_left` | Yes |
| Table | `column` + `row` | Yes |
| Rule | `row` + `border_top` | Yes |

```rust
fn main() {
    println!("Hello from dioxus-ink!");
}
```
"#;

#[component]
fn Demo() -> Element {
    let app = use_app();
    let mut hyperlinks = use_signal(|| true);
    let (columns, rows) = use_window_size();

    use_input(true, move |key| {
        if key.is_release() {
            return;
        }
        match key.code {
            KeyCode::Char('q') => app.exit(Ok(0)),
            KeyCode::Char('h') => hyperlinks.toggle(),
            _ => {}
        }
    });

    let options = InkOptions {
        hyperlinks: hyperlinks(),
        ..InkOptions::all()
    };

    rsx! {
        column { gap: 1,
            row { border_style: "round", padding_x: 1,
                text { bold: true, color: "green", "markdawn + dioxus-ink" }
                spacer {}
                text { dim_color: true, "links: {hyperlinks} · {columns}x{rows} · h toggle · q quit" }
            }
            Markdown { source: SAMPLE.to_owned(), options }
        }
    }
}

fn main() -> std::io::Result<()> {
    run(Demo)?;
    Ok(())
}
