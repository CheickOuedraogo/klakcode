//! Interface. Avec `app`, seul crate lié à GPUI.

mod editor;
mod element;
pub mod latency;
mod theme;

pub use editor::{Editor, bind_keys};
