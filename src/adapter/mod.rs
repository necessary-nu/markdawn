#[cfg(feature = "ansi")]
pub mod ansi;
#[cfg(feature = "dioxus")]
pub mod dioxus;
#[cfg(feature = "dioxus-ink")]
pub mod dioxus_ink;
pub(crate) mod escape;
pub mod html;
#[cfg(feature = "iced")]
pub mod iced;
#[cfg(feature = "typst")]
pub mod typst;
#[cfg(target_os = "ios")]
pub mod uikit;
pub mod vdom;

#[cfg(feature = "ansi")]
pub use self::ansi::{
    AlertTheme, AnsiAdapter, AnsiColor, AnsiError, AnsiOptions, AnsiSink, AnsiTheme, AnsiWalker,
    CodeBlockTheme, ColorDepth, ColorPair, HeadingTheme, LinkTheme, QuoteTheme, RawHtml,
    RenderAnsiCustom, SyntaxRole, SyntaxTheme,
};
// [spec:mw:def:html.adapter.surface]
pub use self::html::{HtmlAdapter, HtmlError, HtmlSink, RenderHtmlCustom};
#[cfg(feature = "iced")]
pub use self::iced::{
    IcedCodeStyle, IcedOptions, RenderIcedCustom, Renderer as IcedRenderer, Url as IcedUrl,
};
#[cfg(feature = "typst")]
pub use self::typst::{RenderTypstCustom, TypstAdapter, TypstError, TypstSink};
#[cfg(target_os = "ios")]
pub use self::uikit::{
    BlockSink, RenderCtx, RenderUIKitCustom, TextRenderer, UIKitError, UIKitStyle,
};
