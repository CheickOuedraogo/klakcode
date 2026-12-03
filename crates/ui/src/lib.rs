//! Interface. Avec `app`, seul crate lié à GPUI.

mod editor;
mod element;
mod explorer;
pub mod latency;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub mod prompt;
mod theme;
mod workspace;
#[cfg(test)]
mod tests;

pub use editor::Editor;
pub use workspace::Workspace;

pub fn bind_keys(cx: &mut gpui::App) {
    editor::bind_keys(cx);
    explorer::bind_keys(cx);
    workspace::bind_keys(cx);
}
