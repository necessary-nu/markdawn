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

#[derive(Clone, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    width: Option<usize>,
    color_depth: u16,
    hyperlinks: bool,
    highlight: bool,
    max_input_bytes: Option<usize>,
    raw_html: RawHtml,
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
                ) {
                    return Err(js_err(format!("unknown option: {key}")));
                }
            }
        }
        let options: Self = if value.is_null() || value.is_undefined() {
            Self::default()
        } else {
            serde_wasm_bindgen::from_value(value).map_err(js_err)?
        };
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

// [spec:mw:def:bun-ink.ansi-api+2]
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

// [spec:mw:def:bun-ink.ansi-api+2]
#[wasm_bindgen(js_name = parseToAnsi)]
pub fn parse_to_ansi(source: &str, options: JsValue) -> Result<String, JsValue> {
    let mut parser = JsAnsiParser::new(options)?;
    parser.push_str(source)?;
    parser.finish()?;
    Ok(parser.render_ansi())
}

// [spec:mw:def:bun-ink.ansi-api+2]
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
