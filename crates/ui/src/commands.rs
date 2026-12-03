//! Noms des commandes montrées dans la palette, et affichage des raccourcis.

use gpui::{Action, App, Global, KeyBinding, SharedString};
use std::collections::HashMap;

#[derive(Default)]
struct Labels(HashMap<&'static str, SharedString>);

impl Global for Labels {}

/// Donne un nom à une action : elle apparaît alors dans la palette, là où elle
/// est utilisable. Une action sans nom n'y figure pas.
pub fn register(cx: &mut App, commands: impl IntoIterator<Item = (Box<dyn Action>, &'static str)>) {
    let labels = &mut cx.default_global::<Labels>().0;
    for (action, label) in commands {
        labels.insert(action.name(), label.into());
    }
}

pub(crate) fn label(action: &dyn Action, cx: &App) -> Option<SharedString> {
    cx.try_global::<Labels>()?.0.get(action.name()).cloned()
}

/// « Ctrl+Maj+P », ou « ⌘⇧P » sur macOS ; « Ctrl+K Ctrl+O » pour une suite.
pub(crate) fn format_binding(binding: &KeyBinding) -> SharedString {
    let strokes: Vec<String> = binding
        .keystrokes()
        .iter()
        .map(|stroke| {
            let modifiers = stroke.modifiers();
            let key = key_name(stroke.key());
            if cfg!(target_os = "macos") {
                let mut text = String::new();
                for (on, sign) in [
                    (modifiers.control, "⌃"),
                    (modifiers.alt, "⌥"),
                    (modifiers.shift, "⇧"),
                    (modifiers.platform, "⌘"),
                ] {
                    if on {
                        text.push_str(sign);
                    }
                }
                text + &key
            } else {
                let mut parts = Vec::new();
                for (on, name) in [
                    (modifiers.control, "Ctrl"),
                    (modifiers.alt, "Alt"),
                    (modifiers.shift, "Maj"),
                    (modifiers.platform, "Super"),
                ] {
                    if on {
                        parts.push(name.to_string());
                    }
                }
                parts.push(key);
                parts.join("+")
            }
        })
        .collect();
    strokes.join(" ").into()
}

fn key_name(key: &str) -> String {
    let name = match key {
        "pageup" => "Pg.Préc",
        "pagedown" => "Pg.Suiv",
        "home" => "Début",
        "end" => "Fin",
        "escape" => "Échap",
        "enter" => "Entrée",
        "space" => "Espace",
        "backspace" => "Retour",
        "delete" => "Suppr",
        "insert" => "Inser",
        "tab" => "Tab",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        other => return other.to_uppercase(),
    };
    name.to_string()
}
