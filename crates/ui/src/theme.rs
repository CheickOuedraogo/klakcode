use gpui::{App, Pixels, Rgba, SharedString, px, rgb, rgba};
use syntax::Highlight;

pub const FONT_SIZE: Pixels = px(15.);
pub const LINE_HEIGHT: Pixels = px(24.);

pub fn background() -> Rgba {
    rgb(0x16181d)
}
pub fn text() -> Rgba {
    rgb(0xd7dae0)
}
pub fn muted() -> Rgba {
    rgb(0x5c6370)
}
pub fn current_line() -> Rgba {
    rgb(0x1d2026)
}
pub fn selection() -> Rgba {
    rgba(0x4f8cff55)
}
pub fn cursor() -> Rgba {
    rgb(0x7aa8ff)
}
pub fn accent() -> Rgba {
    rgb(0x2f5fb3)
}
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn veil() -> Rgba {
    rgba(0x000000aa)
}
pub fn sidebar_text() -> Rgba {
    rgb(0xa0a6b1)
}
pub fn border() -> Rgba {
    rgb(0x23262d)
}
pub fn error() -> Rgba {
    rgb(0xe06c75)
}
/// Occurrences d'une recherche, et celle qui est sélectionnée.
pub fn find_match() -> Rgba {
    rgba(0xd19a6633)
}
pub fn find_current() -> Rgba {
    rgba(0xd19a6699)
}
pub fn status() -> Rgba {
    rgb(0x111317)
}

/// Première police à chasse fixe réellement installée.
pub fn mono_font(cx: &App) -> SharedString {
    const CANDIDATES: [&str; 8] = [
        "JetBrains Mono",
        "JetBrainsMono Nerd Font",
        "Cascadia Code",
        "Consolas",
        "SF Mono",
        "Menlo",
        "DejaVu Sans Mono",
        "Liberation Mono",
    ];
    let installed = cx.text_system().all_font_names();
    CANDIDATES
        .into_iter()
        .find(|name| installed.iter().any(|font| font == name))
        .unwrap_or("monospace")
        .into()
}

/// Couleurs de la coloration syntaxique, proches de One Dark.
pub fn highlight(kind: Highlight) -> Rgba {
    rgb(match kind {
        Highlight::Comment => 0x7f848e,
        Highlight::String => 0x98c379,
        Highlight::Escape | Highlight::Operator | Highlight::Macro => 0x56b6c2,
        Highlight::Number | Highlight::Constant | Highlight::Attribute => 0xd19a66,
        Highlight::Keyword | Highlight::Label => 0xc678dd,
        Highlight::Function => 0x61afef,
        Highlight::Type => 0xe5c07b,
        Highlight::Property | Highlight::Builtin => 0xe06c75,
        Highlight::Punctuation => 0xa0a6b1,
    })
}
