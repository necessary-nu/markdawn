//! Caller-supplied colours for the ANSI adapter's roles.

use crate::ansi_style::Color;

/// Colours and heading styles that replace the adapter's defaults. Every
/// field is optional: an unset one keeps the default, so
/// `AnsiTheme::default()` changes nothing.
// [spec:mw:req:ansi.adapter.theme]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnsiTheme {
    /// Heading levels 1 to 6; deeper headings use level 6.
    pub headings: [HeadingTheme; 6],
    pub inline_code: ColorPair,
    pub code_block: CodeBlockTheme,
    pub syntax: SyntaxTheme,
    pub link: LinkTheme,
    pub blockquote: QuoteTheme,
    pub mark: ColorPair,
    pub alert: AlertTheme,
    pub table_border: Option<Color>,
    pub list_bullet: Option<Color>,
    pub thematic_break: Option<Color>,
}

impl AnsiTheme {
    pub const DEFAULT: Self = Self {
        headings: [HeadingTheme::DEFAULT; 6],
        inline_code: ColorPair::DEFAULT,
        code_block: CodeBlockTheme {
            fg: None,
            bg: None,
            label: None,
        },
        syntax: SyntaxTheme([None; SyntaxRole::ALL.len()]),
        link: LinkTheme {
            fg: None,
            url: None,
        },
        blockquote: QuoteTheme {
            bar: None,
            fg: None,
        },
        mark: ColorPair::DEFAULT,
        alert: AlertTheme {
            note: None,
            tip: None,
            important: None,
            warning: None,
            caution: None,
        },
        table_border: None,
        list_bullet: None,
        thematic_break: None,
    };
}

/// One heading level's colour, attributes and `━` rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeadingTheme {
    pub color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub rule: Option<bool>,
}

impl HeadingTheme {
    pub const DEFAULT: Self = Self {
        color: None,
        bold: None,
        italic: None,
        rule: None,
    };
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ColorPair {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
}

impl ColorPair {
    pub const DEFAULT: Self = Self { fg: None, bg: None };
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CodeBlockTheme {
    /// Code text no syntax colour covers.
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    /// The language label line above the code.
    pub label: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkTheme {
    pub fg: Option<Color>,
    /// The destination in the `label (url)` form used without hyperlinks.
    pub url: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuoteTheme {
    pub bar: Option<Color>,
    pub fg: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AlertTheme {
    pub note: Option<Color>,
    pub tip: Option<Color>,
    pub important: Option<Color>,
    pub warning: Option<Color>,
    pub caution: Option<Color>,
}

/// A class of highlighted syntax a theme may colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyntaxRole {
    Keyword,
    String,
    Number,
    Comment,
    Function,
    Type,
    Variable,
    Constant,
    Builtin,
    Operator,
    Punctuation,
    Attribute,
    Property,
    Tag,
    Meta,
    Escape,
    Label,
}

impl SyntaxRole {
    pub const ALL: [Self; 17] = [
        Self::Keyword,
        Self::String,
        Self::Number,
        Self::Comment,
        Self::Function,
        Self::Type,
        Self::Variable,
        Self::Constant,
        Self::Builtin,
        Self::Operator,
        Self::Punctuation,
        Self::Attribute,
        Self::Property,
        Self::Tag,
        Self::Meta,
        Self::Escape,
        Self::Label,
    ];

    /// The role's lowercase name, as the Bun API spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::String => "string",
            Self::Number => "number",
            Self::Comment => "comment",
            Self::Function => "function",
            Self::Type => "type",
            Self::Variable => "variable",
            Self::Constant => "constant",
            Self::Builtin => "builtin",
            Self::Operator => "operator",
            Self::Punctuation => "punctuation",
            Self::Attribute => "attribute",
            Self::Property => "property",
            Self::Tag => "tag",
            Self::Meta => "meta",
            Self::Escape => "escape",
            Self::Label => "label",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.name() == name)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyntaxTheme([Option<Color>; SyntaxRole::ALL.len()]);

impl SyntaxTheme {
    pub fn color(&self, role: SyntaxRole) -> Option<Color> {
        self.0[role as usize]
    }

    pub fn set(&mut self, role: SyntaxRole, color: Option<Color>) {
        self.0[role as usize] = color;
    }

    pub fn with(mut self, role: SyntaxRole, color: Color) -> Self {
        self.set(role, Some(color));
        self
    }

    /// The colour of the first role `capture` resolves to that this theme
    /// sets, trying `capture` and then each shorter dotted prefix.
    // [spec:mw:req:ansi.adapter.theme]
    pub(super) fn capture_color(&self, capture: &str) -> Option<Color> {
        let mut name = capture;
        loop {
            let roles = capture_roles(name);
            if !roles.is_empty() {
                return roles.iter().find_map(|&role| self.color(role));
            }
            let dot = name.rfind('.')?;
            name = &name[..dot];
        }
    }
}

/// The roles a whole capture name belongs to, most specific first.
fn capture_roles(capture: &str) -> &'static [SyntaxRole] {
    use SyntaxRole::*;
    match capture {
        "keyword" | "include" | "storageclass" | "conditional" | "repeat" => &[Keyword],
        "function" | "function.macro" | "method" | "definition.function" | "constructor" => {
            &[Function]
        }
        "function.builtin" => &[Builtin, Function],
        "type" | "namespace" | "module" | "class" | "definition.type" => &[Type],
        "type.builtin" => &[Builtin, Type],
        "string" | "string.special" | "character" => &[String],
        "comment" => &[Comment],
        "number" | "float" => &[Number, Constant],
        "constant" | "boolean" => &[Constant],
        "constant.builtin" => &[Builtin, Constant],
        "variable" | "variable.parameter" | "parameter" => &[Variable],
        "variable.builtin" => &[Builtin, Variable],
        "operator" => &[Operator],
        "punctuation" => &[Punctuation],
        "attribute" | "tag.attribute" => &[Attribute],
        "property" => &[Property, Attribute],
        "tag" => &[Tag, Attribute],
        "meta" | "preproc" => &[Meta],
        "escape" | "string.escape" => &[Escape],
        "label" => &[Label],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // [spec:mw:req:ansi.adapter.theme/test]
    #[test]
    fn captures_take_their_most_specific_themed_role() -> Result<(), String> {
        struct Resolved(Vec<(&'static str, Option<Color>)>);

        fn resolved() -> Resolved {
            let theme = SyntaxTheme::default()
                .with(SyntaxRole::Builtin, Color::Named(1))
                .with(SyntaxRole::Function, Color::Named(2))
                .with(SyntaxRole::Constant, Color::Named(3))
                .with(SyntaxRole::Attribute, Color::Named(4))
                .with(SyntaxRole::Operator, Color::Named(5))
                .with(SyntaxRole::Punctuation, Color::Named(6));
            let captures = [
                "function.builtin",
                "function.method.call",
                "number",
                "constant.builtin.boolean",
                "tag",
                "property",
                "operator",
                "punctuation.bracket",
                "keyword",
                "variable.member",
                "unknown.capture",
            ];
            Resolved(
                captures
                    .into_iter()
                    .map(|capture| (capture, theme.capture_color(capture)))
                    .collect(),
            )
        }

        fn assert_resolved(Resolved(colors): Resolved) -> Result<(), String> {
            let expected = [
                Some(Color::Named(1)),
                Some(Color::Named(2)),
                Some(Color::Named(3)),
                Some(Color::Named(1)),
                Some(Color::Named(4)),
                Some(Color::Named(4)),
                Some(Color::Named(5)),
                Some(Color::Named(6)),
                None,
                None,
                None,
            ];
            for ((capture, color), expected) in colors.into_iter().zip(expected) {
                if color != expected {
                    return Err(format!("{capture}: {color:?}, expected {expected:?}"));
                }
            }
            Ok(())
        }

        assert_resolved(resolved())
    }
}
