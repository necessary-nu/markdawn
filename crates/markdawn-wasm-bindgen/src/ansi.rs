use indexmap::IndexMap;
use markdawn::{self as md, Sink};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;

use super::{js_err, to_js};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawHtml {
    #[default]
    Omit,
    Literal,
}

/// A theme colour, written `#rrggbb`.
#[derive(Clone, Copy)]
struct Rgb(md::AnsiColor);

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let hex = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not a #rrggbb colour")))?;
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap_or_default();
        Ok(Self(md::AnsiColor::Rgb(channel(0), channel(2), channel(4))))
    }
}

fn rgb(color: Option<Rgb>) -> Option<md::AnsiColor> {
    color.map(|Rgb(color)| color)
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Heading {
    color: Option<Rgb>,
    bold: Option<bool>,
    italic: Option<bool>,
    rule: Option<bool>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Headings {
    h1: Option<Heading>,
    h2: Option<Heading>,
    h3: Option<Heading>,
    h4: Option<Heading>,
    h5: Option<Heading>,
    h6: Option<Heading>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Pair {
    fg: Option<Rgb>,
    bg: Option<Rgb>,
}

impl Pair {
    fn color_pair(self) -> md::ColorPair {
        md::ColorPair {
            fg: rgb(self.fg),
            bg: rgb(self.bg),
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CodeBlock {
    fg: Option<Rgb>,
    bg: Option<Rgb>,
    label: Option<Rgb>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Link {
    fg: Option<Rgb>,
    url: Option<Rgb>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Quote {
    bar: Option<Rgb>,
    fg: Option<Rgb>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Alert {
    note: Option<Rgb>,
    tip: Option<Rgb>,
    important: Option<Rgb>,
    warning: Option<Rgb>,
    caution: Option<Rgb>,
}

/// The `theme` option. Every field may be omitted or null.
// [spec:mw:def:bun-ink.ansi-api+3]
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Theme {
    heading: Option<Headings>,
    inline_code: Option<Pair>,
    code_block: Option<CodeBlock>,
    syntax: Option<std::collections::BTreeMap<String, Option<Rgb>>>,
    link: Option<Link>,
    blockquote: Option<Quote>,
    mark: Option<Pair>,
    alert: Option<Alert>,
    table_border: Option<Rgb>,
    list_bullet: Option<Rgb>,
    thematic_break: Option<Rgb>,
}

impl Theme {
    fn ansi_theme(&self) -> Result<md::AnsiTheme, String> {
        let mut theme = md::AnsiTheme::default();
        let headings = self.heading.unwrap_or_default();
        for (slot, heading) in theme.headings.iter_mut().zip([
            headings.h1,
            headings.h2,
            headings.h3,
            headings.h4,
            headings.h5,
            headings.h6,
        ]) {
            let heading = heading.unwrap_or_default();
            *slot = md::HeadingTheme {
                color: rgb(heading.color),
                bold: heading.bold,
                italic: heading.italic,
                rule: heading.rule,
            };
        }
        theme.inline_code = self.inline_code.unwrap_or_default().color_pair();
        let code = self.code_block.unwrap_or_default();
        theme.code_block = md::CodeBlockTheme {
            fg: rgb(code.fg),
            bg: rgb(code.bg),
            label: rgb(code.label),
        };
        for (name, color) in self.syntax.iter().flatten() {
            let role = md::SyntaxRole::from_name(name)
                .ok_or_else(|| format!("theme.syntax has no role {name:?}"))?;
            theme.syntax.set(role, rgb(*color));
        }
        let link = self.link.unwrap_or_default();
        theme.link = md::LinkTheme {
            fg: rgb(link.fg),
            url: rgb(link.url),
        };
        let quote = self.blockquote.unwrap_or_default();
        theme.blockquote = md::QuoteTheme {
            bar: rgb(quote.bar),
            fg: rgb(quote.fg),
        };
        theme.mark = self.mark.unwrap_or_default().color_pair();
        let alert = self.alert.unwrap_or_default();
        theme.alert = md::AlertTheme {
            note: rgb(alert.note),
            tip: rgb(alert.tip),
            important: rgb(alert.important),
            warning: rgb(alert.warning),
            caution: rgb(alert.caution),
        };
        theme.table_border = rgb(self.table_border);
        theme.list_bullet = rgb(self.list_bullet);
        theme.thematic_break = rgb(self.thematic_break);
        Ok(theme)
    }
}

/// `options.theme`, read through JSON: serde-wasm-bindgen looks up only
/// the fields a struct declares, so it cannot reject unknown theme keys.
// [spec:mw:def:bun-ink.ansi-api+3]
fn parse_theme(options: &JsValue) -> Result<md::AnsiTheme, JsValue> {
    if !options.is_object() {
        return Ok(md::AnsiTheme::default());
    }
    let theme = js_sys::Reflect::get(options, &JsValue::from_str("theme"))?;
    if theme.is_null() || theme.is_undefined() {
        return Ok(md::AnsiTheme::default());
    }
    let json = js_sys::JSON::stringify(&theme)?
        .as_string()
        .ok_or_else(|| js_err("theme must be an object"))?;
    let theme: Theme =
        serde_json::from_str(&json).map_err(|error| js_err(format!("theme: {error}")))?;
    theme.ansi_theme().map_err(js_err)
}

#[derive(Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    width: Option<usize>,
    color_depth: u16,
    hyperlinks: bool,
    highlight: bool,
    max_input_bytes: Option<usize>,
    raw_html: RawHtml,
    #[serde(skip)]
    theme: md::AnsiTheme,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: None,
            color_depth: 256,
            hyperlinks: false,
            highlight: true,
            max_input_bytes: None,
            raw_html: RawHtml::Omit,
            theme: md::AnsiTheme::default(),
        }
    }
}

impl Options {
    fn parse(value: JsValue) -> Result<Self, JsValue> {
        if !value.is_null() && !value.is_undefined() {
            if !value.is_object() || js_sys::Array::is_array(&value) {
                return Err(js_err("options must be an object"));
            }
            for key in js_sys::Object::keys(&js_sys::Object::from(value.clone())).iter() {
                let key = key.as_string().unwrap_or_default();
                if !matches!(
                    key.as_str(),
                    "width"
                        | "colorDepth"
                        | "hyperlinks"
                        | "highlight"
                        | "maxInputBytes"
                        | "rawHtml"
                        | "theme"
                ) {
                    return Err(js_err(format!("unknown option: {key}")));
                }
            }
        }
        let mut options: Self = if value.is_null() || value.is_undefined() {
            Self::default()
        } else {
            serde_wasm_bindgen::from_value(value.clone()).map_err(js_err)?
        };
        options.theme = parse_theme(&value)?;
        if options.width == Some(0) || options.max_input_bytes == Some(0) {
            return Err(js_err("width and maxInputBytes must be positive integers"));
        }
        if !matches!(options.color_depth, 0 | 16 | 256 | 24) {
            return Err(js_err("colorDepth must be 0, 16, 256 or 24"));
        }
        Ok(options)
    }

    fn adapter(&self) -> md::AnsiAdapter {
        let adapter = md::AnsiAdapter::new().with_options(md::AnsiOptions {
            width: self.width,
            hyperlinks: self.hyperlinks,
            color: match self.color_depth {
                0 => md::ColorDepth::Plain,
                16 => md::ColorDepth::Basic16,
                24 => md::ColorDepth::TrueColor,
                _ => md::ColorDepth::Ansi256,
            },
            raw_html: match self.raw_html {
                RawHtml::Omit => md::RawHtml::Omit,
                RawHtml::Literal => md::RawHtml::Literal,
            },
            theme: self.theme,
        });
        #[cfg(feature = "dynamic-grammars")]
        if self.highlight {
            return adapter.with_highlighter(crate::grammars::highlighter());
        }
        #[cfg(all(feature = "highlight", not(feature = "dynamic-grammars")))]
        if self.highlight {
            return match md::Highlighter::new() {
                Ok(highlighter) => adapter.with_highlighter(highlighter),
                Err(error) => adapter.with_highlighter_error(error),
            };
        }
        adapter
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Event {
    Upsert {
        id: String,
        provisional: bool,
        ansi: String,
    },
    Delete {
        id: String,
    },
}

struct Block {
    node: md::Node,
    provisional: bool,
    ansi: String,
}

struct Pipeline {
    adapter: md::AnsiAdapter,
    blocks: IndexMap<md::CorrelationId, Block>,
    events: Vec<Event>,
}

impl Pipeline {
    fn new(options: &Options) -> Self {
        Self {
            adapter: options.adapter(),
            blocks: IndexMap::new(),
            events: Vec::new(),
        }
    }

    fn snapshot(&self) -> String {
        self.blocks
            .values()
            .map(|block| block.ansi.as_str())
            .collect()
    }

    fn rerender(&mut self, options: &Options) -> Result<(), md::AnsiError> {
        let adapter = options.adapter();
        let rendered = self
            .blocks
            .values()
            .map(|block| adapter.render_node(&block.node))
            .collect::<Result<Vec<_>, _>>()?;
        self.adapter = adapter;
        for ((id, block), ansi) in self.blocks.iter_mut().zip(rendered) {
            block.ansi = ansi.clone();
            self.events.push(Event::Upsert {
                id: id.to_string(),
                provisional: block.provisional,
                ansi,
            });
        }
        Ok(())
    }
}

fn clean(text: &mut String) {
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
}

// Parsed entities can introduce control characters even when the input contains none.
// [spec:mw:req:bun-ink.fallbacks+1]
fn inert_node(node: &mut md::Node) {
    node.walk_mut(&mut |node| match node {
        md::Node::Text { text, .. } | md::Node::Html { html: text, .. } => clean(text),
        md::Node::CodeSpan { code, .. } => clean(code),
        md::Node::CodeBlock { info, literal, .. } => {
            clean(literal);
            if let Some(info) = info {
                clean(info);
            }
            if matches!(
                info.as_deref().and_then(|s| s.split_whitespace().next()),
                Some("ansi" | "terminal")
            ) {
                *info = None;
            }
        }
        md::Node::MathInline { math, .. } | md::Node::MathBlock { math, .. } => clean(math),
        md::Node::Link {
            destination, title, ..
        } => {
            destination.retain(|c| !c.is_control());
            if let Some(title) = title {
                clean(title);
            }
        }
        md::Node::Image { alt, .. } => clean(alt),
        md::Node::Alert {
            title: Some(title), ..
        } => clean(title),
        md::Node::FootnoteDefinition { label, .. } => clean(label),
        _ => {}
    });
}

impl Sink<md::Node> for Pipeline {
    type Error = md::AnsiError;

    fn emit(&mut self, item: md::StreamItem<md::Node>) -> Result<(), Self::Error> {
        match item {
            md::StreamItem::Upsert(md::Emission {
                id,
                provisional,
                mut node,
            }) => {
                inert_node(&mut node);
                let ansi = self.adapter.render_node(&node)?;
                self.events.push(Event::Upsert {
                    id: id.to_string(),
                    provisional,
                    ansi: ansi.clone(),
                });
                self.blocks.insert(
                    id,
                    Block {
                        node,
                        provisional,
                        ansi,
                    },
                );
            }
            md::StreamItem::Delete { id } => {
                self.blocks.shift_remove(&id);
                self.events.push(Event::Delete { id: id.to_string() });
            }
        }
        Ok(())
    }
}

// [spec:mw:def:bun-ink.ansi-api+3]
#[wasm_bindgen(js_name = AnsiParser)]
pub struct JsAnsiParser {
    parser: md::Parser<()>,
    pipeline: Pipeline,
    options: Options,
    input_bytes: usize,
    max_input_bytes: usize,
    finished: bool,
}

fn parser(limit: usize) -> md::Parser<()> {
    md::Parser::builder()
        .with_all()
        .with_max_input_bytes(limit)
        .build()
}

// [spec:mw:req:bun-ink.streaming]
#[wasm_bindgen(js_class = AnsiParser)]
impl JsAnsiParser {
    #[wasm_bindgen(constructor)]
    pub fn new(options: JsValue) -> Result<Self, JsValue> {
        let options = Options::parse(options)?;
        let max_input_bytes = options.max_input_bytes.unwrap_or(1024 * 1024);
        Ok(Self {
            parser: parser(max_input_bytes),
            pipeline: Pipeline::new(&options),
            options,
            input_bytes: 0,
            max_input_bytes,
            finished: false,
        })
    }

    // [spec:mw:req:bun-ink.lifecycle]
    #[wasm_bindgen(js_name = pushStr)]
    pub fn push_str(&mut self, source: &str) -> Result<(), JsValue> {
        if self.finished {
            return Err(js_err("parser is finished; use setSource or a new parser"));
        }
        let bytes = self
            .input_bytes
            .checked_add(source.len())
            .filter(|&bytes| bytes <= self.max_input_bytes)
            .ok_or_else(|| js_err("maxInputBytes exceeded"))?;
        let mut source = source.to_owned();
        clean(&mut source);
        self.parser
            .push_str(&source, &mut self.pipeline)
            .map_err(js_err)?;
        self.input_bytes = bytes;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), JsValue> {
        if !self.finished {
            self.parser.finish(&mut self.pipeline).map_err(js_err)?;
            self.finished = true;
        }
        Ok(())
    }

    #[wasm_bindgen(js_name = renderAnsi)]
    pub fn render_ansi(&self) -> String {
        self.pipeline.snapshot()
    }

    #[wasm_bindgen(js_name = takeEvents)]
    pub fn take_events(&mut self) -> Result<JsValue, JsValue> {
        to_js(&core::mem::take(&mut self.pipeline.events))
    }

    #[wasm_bindgen(js_name = takeDiagnostics)]
    pub fn take_diagnostics(&self) -> Result<JsValue, JsValue> {
        to_js(
            &self
                .pipeline
                .adapter
                .take_highlight_diagnostics()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
        )
    }

    #[wasm_bindgen(js_name = setOptions)]
    pub fn set_options(&mut self, options: JsValue) -> Result<(), JsValue> {
        let options = Options::parse(options)?;
        if options
            .max_input_bytes
            .is_some_and(|limit| limit != self.max_input_bytes)
        {
            return Err(js_err("maxInputBytes cannot change after construction"));
        }
        self.pipeline.rerender(&options).map_err(js_err)?;
        self.options = options;
        Ok(())
    }

    #[wasm_bindgen(js_name = setSource)]
    pub fn set_source(&mut self, source: &str) -> Result<(), JsValue> {
        if source.len() > self.max_input_bytes {
            return Err(js_err("maxInputBytes exceeded"));
        }
        let mut replacement = Self {
            parser: parser(self.max_input_bytes),
            pipeline: Pipeline::new(&self.options),
            options: self.options.clone(),
            input_bytes: 0,
            max_input_bytes: self.max_input_bytes,
            finished: false,
        };
        replacement.push_str(source)?;
        replacement.finish()?;
        let mut events = core::mem::take(&mut self.pipeline.events);
        events.extend(
            self.pipeline
                .blocks
                .keys()
                .map(|id| Event::Delete { id: id.to_string() }),
        );
        events.append(&mut replacement.pipeline.events);
        replacement.pipeline.events = events;
        *self = replacement;
        Ok(())
    }
}

// [spec:mw:def:bun-ink.ansi-api+3]
#[wasm_bindgen(js_name = parseToAnsi)]
pub fn parse_to_ansi(source: &str, options: JsValue) -> Result<String, JsValue> {
    let mut parser = JsAnsiParser::new(options)?;
    parser.push_str(source)?;
    parser.finish()?;
    Ok(parser.render_ansi())
}

// [spec:mw:def:bun-ink.ansi-api+3]
// [spec:mw:req:bun-ink.fallbacks+1]
#[wasm_bindgen(js_name = highlightToAnsi)]
pub fn highlight_to_ansi(code: &str, language: &str, options: JsValue) -> Result<String, JsValue> {
    let options = Options::parse(options)?;
    if code.len() > options.max_input_bytes.unwrap_or(1024 * 1024) {
        return Err(js_err("maxInputBytes exceeded"));
    }
    let mut code = code.to_owned();
    clean(&mut code);
    Ok(options.adapter().render_code(language, &code))
}
