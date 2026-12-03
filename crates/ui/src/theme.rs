use gpui::{App, Pixels, Rgba, SharedString, px, rgb, rgba};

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
