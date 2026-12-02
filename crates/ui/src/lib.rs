//! Interface. Avec `app`, seul crate lié à GPUI.

mod editor;
mod element;
pub mod latency;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub mod prompt;
mod theme;

pub use editor::{Editor, bind_keys};
