//! Interface. Avec `app`, seul crate lié à GPUI.

mod commands;
mod editor;
mod element;
mod explorer;
mod find;
mod highlighter;
pub mod latency;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub mod prompt;
mod palette;
mod search_panel;
mod text_input;
mod theme;
mod workspace;
#[cfg(test)]
mod tests;

pub use commands::register as register_commands;
pub use editor::Editor;
pub use workspace::Workspace;

pub fn bind_keys(cx: &mut gpui::App) {
    editor::bind_keys(cx);
    explorer::bind_keys(cx);
    find::bind_keys(cx);
    palette::bind_keys(cx);
    search_panel::bind_keys(cx);
    text_input::bind_keys(cx);
    workspace::bind_keys(cx);
}
