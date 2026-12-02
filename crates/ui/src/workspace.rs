use crate::{
    editor::{CloseAnswer, Editor},
    theme,
};
use gpui::{
    App, ClickEvent, Context, Entity, Focusable, KeyBinding, MouseButton, PathPromptOptions,
    ScrollHandle, SharedString, Window, actions, div, prelude::*, px,
};
use std::path::{Path, PathBuf};

actions!(workspace, [NewTab, OpenFile, CloseTab, NextTab, PreviousTab]);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new("secondary-n", NewTab, context),
        KeyBinding::new("secondary-o", OpenFile, context),
        KeyBinding::new("secondary-w", CloseTab, context),
        KeyBinding::new("ctrl-tab", NextTab, context),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, context),
        KeyBinding::new("ctrl-pagedown", NextTab, context),
        KeyBinding::new("ctrl-pageup", PreviousTab, context),
    ]);
}

pub struct Workspace {
    /// Jamais vide.
    tabs: Vec<Entity<Editor>>,
    active: usize,
    tab_scroll: ScrollHandle,
    /// Une confirmation de fermeture est en cours.
    closing: bool,
}

impl Workspace {
    pub fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this =
            Self { tabs: Vec::new(), active: 0, tab_scroll: ScrollHandle::new(), closing: false };
        this.add(None, window, cx);
        for path in paths {
            this.open(path, window, cx);
        }
        this.activate(0, window, cx);
        this
    }

    pub fn active_editor(&self) -> &Entity<Editor> {
        &self.tabs[self.active]
    }

    fn add(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| Editor::new(path, cx));
        // Le point « modifié » et le nom viennent de l'éditeur.
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        self.tabs.push(editor);
        self.activate(self.tabs.len() - 1, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        self.tab_scroll.scroll_to_item(index);
        window.focus(&self.tabs[index].focus_handle(cx));
        cx.notify();
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = real_path(&path);
        let existing = self
            .tabs
            .iter()
            .position(|tab| tab.read(cx).path().is_some_and(|open| real_path(open) == wanted));
        if let Some(index) = existing {
            return self.activate(index, window, cx);
        }
        // Un onglet vierge ne sert plus à rien une fois un fichier ouvert.
        let blank = self.active_editor().read(cx).is_blank().then_some(self.active);
        self.add(Some(path), window, cx);
        if let Some(index) = blank {
            self.remove(index, window, cx);
        }
    }

    fn remove(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            return self.add(None, window, cx);
        }
        let shifted = if index < self.active { self.active - 1 } else { self.active };
        self.activate(shifted.min(self.tabs.len() - 1), window, cx);
    }

    fn cycle(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.activate((self.active + step) % self.tabs.len(), window, cx);
    }

    fn pick_files(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.open(path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let editor = self.tabs[index].clone();
        if !editor.read(cx).is_dirty() {
            return self.remove(index, window, cx);
        }
        self.closing = true;
        self.activate(index, window, cx);
        let answer = editor.update(cx, |editor, cx| editor.confirm_close(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.closing = false;
                let close = match answer {
                    CloseAnswer::Discard => true,
                    // Une frappe pendant l'enregistrement annule la fermeture.
                    CloseAnswer::Saved => !editor.read(cx).is_dirty(),
                    CloseAnswer::Cancel => false,
                };
                if close && let Some(index) = this.tabs.iter().position(|tab| *tab == editor) {
                    this.remove(index, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Vrai si la fenêtre peut se fermer tout de suite ; sinon, demande pour chaque
    /// onglet modifié, puis ferme la fenêtre si rien n'est annulé.
    pub fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return false;
        }
        if !self.tabs.iter().any(|tab| tab.read(cx).is_dirty()) {
            return true;
        }
        self.closing = true;
        cx.spawn_in(window, async move |this, cx| {
            let mut discarded = Vec::new();
            loop {
                // Repart du début : un onglet a pu être modifié entre-temps.
                let next = this.update_in(cx, |this, window, cx| {
                    let index = this.tabs.iter().position(|tab| {
                        tab.read(cx).is_dirty() && !discarded.contains(&tab.entity_id())
                    })?;
                    this.activate(index, window, cx);
                    let editor = this.tabs[index].clone();
                    let answer = editor.update(cx, |editor, cx| editor.confirm_close(window, cx));
                    Some((editor.entity_id(), answer))
                });
                match next {
                    Ok(Some((id, answer))) => match answer.await {
                        CloseAnswer::Discard => discarded.push(id),
                        CloseAnswer::Saved => {}
                        CloseAnswer::Cancel => break,
                    },
                    Ok(None) => {
                        this.update_in(cx, |_, window, _| window.remove_window()).ok();
                        return;
                    }
                    Err(_) => return,
                }
            }
            this.update(cx, |this, _| this.closing = false).ok();
        })
        .detach();
        false
    }

    fn label(&self, index: usize, cx: &App) -> SharedString {
        let name = |tab: &Entity<Editor>| tab.read(cx).path()?.file_name().map(|n| n.to_owned());
        let Some(own) = name(&self.tabs[index]) else { return "Sans titre".into() };
        let twin =
            self.tabs.iter().enumerate().any(|(i, tab)| i != index && name(tab).as_ref() == Some(&own));
        let own = own.to_string_lossy();
        // Deux fichiers de même nom : ajouter leur dossier.
        let folder = self.tabs[index].read(cx).path().and_then(Path::parent).and_then(Path::file_name);
        match folder.filter(|_| twin) {
            Some(folder) => format!("{own} ({})", folder.to_string_lossy()).into(),
            None => own.into_owned().into(),
        }
    }

    fn render_tab(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = index == self.active;
        let dirty = self.tabs[index].read(cx).is_dirty();
        div()
            .id(("tab", index))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h_full()
            .px_3()
            .cursor_pointer()
            .border_b_2()
            .border_color(if active { theme::cursor() } else { theme::status() })
            .when(active, |tab| tab.bg(theme::background()))
            .text_color(if active { theme::text() } else { theme::muted() })
            .child(self.label(index, cx))
            .child(
                div()
                    .id(("close", index))
                    .w(px(18.))
                    .text_center()
                    .rounded_sm()
                    .text_color(if dirty { theme::cursor() } else { theme::muted() })
                    .hover(|button| button.bg(theme::current_line()))
                    .child(if dirty { "●" } else { "×" })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab(index, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate(index, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_tab(index, window, cx)),
            )
    }
}

/// Chemin absolu et sans lien, même si le fichier n'existe pas encore.
fn real_path(path: &Path) -> PathBuf {
    path.canonicalize()
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned())
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = (0..self.tabs.len()).map(|i| self.render_tab(i, cx)).collect();
        div()
            .key_context("Workspace")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::background())
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(None, window, cx)))
            .on_action(cx.listener(Self::pick_files))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.cycle(this.tabs.len() - 1, window, cx)
            }))
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .flex_none()
                    .w_full()
                    .h(px(36.))
                    .bg(theme::status())
                    .text_size(px(13.))
                    .overflow_x_scroll()
                    .track_scroll(&self.tab_scroll)
                    .children(tabs),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.active_editor().clone()))
    }
}
