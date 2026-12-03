use crate::theme;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, actions, div, prelude::*, px, uniform_list,
};
use project::{DirWatcher, FileTree, Row};
use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};

actions!(
    explorer,
    [SelectNext, SelectPrevious, SelectFirst, SelectLast, PageUp, PageDown, Expand, Collapse, Confirm, Dismiss]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("Explorer");
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("home", SelectFirst, context),
        KeyBinding::new("end", SelectLast, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("right", Expand, context),
        KeyBinding::new("left", Collapse, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("space", Confirm, context),
        KeyBinding::new("escape", Dismiss, context),
    ]);
}

const ROW_HEIGHT: f32 = 24.;
const INDENT: f32 = 14.;

pub(crate) enum ExplorerEvent {
    Open(PathBuf),
    /// Rendre la main à l'éditeur.
    Dismiss,
    OpenFolder,
}

pub(crate) struct Explorer {
    focus_handle: FocusHandle,
    tree: Option<FileTree>,
    selected: Option<PathBuf>,
    /// Fichier de l'onglet actif, tel que donné et une fois résolu.
    active: Option<(PathBuf, PathBuf)>,
    /// Ligne à montrer dès qu'elle existe.
    scroll_to: Option<PathBuf>,
    scroll: UniformListScrollHandle,
    watcher: Option<DirWatcher>,
    /// Dossiers dont la surveillance suit les lignes visibles.
    watched: Vec<PathBuf>,
}

impl EventEmitter<ExplorerEvent> for Explorer {}

impl Focusable for Explorer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Explorer {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            tree: None,
            selected: None,
            active: None,
            scroll_to: None,
            scroll: UniformListScrollHandle::new(),
            watcher: None,
            watched: Vec::new(),
        }
    }

    /// Relit les dossiers modifiés sur le disque, regroupés : une compilation ou
    /// un `git checkout` produit des milliers d'événements.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::unbounded();
        self.watcher = Some(DirWatcher::new(move |dir| {
            let _ = tx.send_blocking(dir);
        }));
        self.watched.clear();
        cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                cx.background_executor().timer(Duration::from_millis(80)).await;
                let mut changed = HashSet::from([first]);
                while let Ok(dir) = rx.try_recv() {
                    changed.insert(dir);
                }
                let alive = this.update(cx, |this, cx| {
                    let Some(tree) = &this.tree else { return };
                    let dirs = tree.visible_dirs().into_iter().filter(|dir| changed.contains(dir)).collect();
                    this.read(dirs, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Après tout changement de l'arbre.
    fn sync_watch(&mut self) {
        let (Some(tree), Some(watcher)) = (&self.tree, &mut self.watcher) else { return };
        let dirs = tree.visible_dirs();
        if dirs != self.watched {
            watcher.set(&dirs);
            self.watched = dirs;
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.tree.as_ref().map(FileTree::root)
    }

    pub fn set_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let root = crate::workspace::real_path(&root);
        self.tree = Some(FileTree::new(root.clone()));
        self.selected = None;
        self.watch(cx);
        self.scroll = UniformListScrollHandle::new();
        let mut dirs = vec![root];
        // L'onglet actif est peut-être dans le nouveau dossier.
        if let Some((_, real)) = &self.active
            && let Some(tree) = &mut self.tree
        {
            dirs = tree.reveal(&real.clone());
            self.selected = Some(real.clone());
            self.scroll_to = Some(real.clone());
        }
        self.read(dirs, cx);
        cx.notify();
    }

    /// Relit les dossiers ouverts.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(tree) = &self.tree {
            let dirs = tree.visible_dirs();
            self.read(dirs, cx);
        }
    }

    /// Montre le fichier de l'onglet actif.
    pub fn reveal(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        if self.active.as_ref().map(|(given, _)| given.as_path()) == path {
            return;
        }
        self.active = path.map(|path| (path.to_owned(), crate::workspace::real_path(path)));
        let Some((_, real)) = self.active.clone() else { return cx.notify() };
        if let Some(tree) = &mut self.tree {
            let dirs = tree.reveal(&real);
            if real.starts_with(tree.root()) {
                self.selected = Some(real.clone());
                self.scroll_to = Some(real);
            }
            self.read(dirs, cx);
        }
        cx.notify();
    }

    fn read(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(root) = self.root().map(Path::to_owned) else { return };
        if dirs.is_empty() {
            return self.scroll_if_ready();
        }
        let task = cx.background_executor().spawn(async move {
            dirs.into_iter()
                .map(|dir| {
                    // Illisible : affiché vide.
                    let entries = project::read_dir(&dir).unwrap_or_default();
                    (dir, entries)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = task.await;
            this.update(cx, |this, cx| {
                // Le dossier a changé entre-temps.
                let Some(tree) = this.tree.as_mut().filter(|tree| tree.root() == root) else {
                    return;
                };
                for (dir, entries) in read {
                    tree.set_children(&dir, entries);
                }
                this.sync_watch();
                this.scroll_if_ready();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn scroll_if_ready(&mut self) {
        let Some(tree) = &self.tree else { return };
        if let Some(index) = self.scroll_to.as_deref().and_then(|path| tree.position(path)) {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            self.scroll_to = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn debug_rows(&self) -> Vec<String> {
        let selected = self.selected_index();
        self.rows()
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let mark = if selected == Some(index) { "> " } else { "" };
                format!("{}{mark}{}", "  ".repeat(row.depth), row.name)
            })
            .collect()
    }

    fn rows(&self) -> &[Row] {
        self.tree.as_ref().map_or(&[], FileTree::rows)
    }

    fn selected_index(&self) -> Option<usize> {
        let tree = self.tree.as_ref()?;
        tree.position(self.selected.as_deref()?)
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows().get(index) else { return };
        self.selected = Some(row.path.to_path_buf());
        self.scroll.scroll_to_item(index, ScrollStrategy::Top);
        cx.notify();
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.rows().len();
        if count == 0 {
            return;
        }
        let index = match self.selected_index() {
            Some(index) => index.saturating_add_signed(step).min(count - 1),
            None => 0,
        };
        self.select(index, cx);
    }

    fn page(&self) -> isize {
        let state = self.scroll.0.borrow();
        let height = state.base_handle.bounds().size.height;
        ((f32::from(height) / ROW_HEIGHT) as isize - 1).max(1)
    }

    fn toggle(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        if tree.is_expanded(path) {
            tree.collapse(path);
            self.sync_watch();
        } else {
            tree.expand(path);
            self.read(vec![path.to_owned()], cx);
        }
        cx.notify();
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else { return self.move_by(0, cx) };
        let row = self.rows()[index].clone();
        if !row.is_dir {
            return;
        }
        if row.expanded {
            // Déjà ouvert : descendre sur le premier enfant.
            if self.rows().get(index + 1).is_some_and(|next| next.depth > row.depth) {
                self.select(index + 1, cx);
            }
        } else {
            self.toggle(&row.path, cx);
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else { return self.move_by(0, cx) };
        let row = self.rows()[index].clone();
        if row.is_dir && row.expanded {
            return self.toggle(&row.path, cx);
        }
        // Remonter au dossier parent.
        if let Some(parent) = self.rows()[..index].iter().rposition(|r| r.depth < row.depth) {
            self.select(parent, cx);
        }
    }

    fn confirm(&mut self, _: &Confirm, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else { return self.move_by(0, cx) };
        let row = self.rows()[index].clone();
        if row.is_dir {
            self.toggle(&row.path, cx);
        } else {
            cx.emit(ExplorerEvent::Open(row.path.to_path_buf()));
        }
    }

    fn click(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows().get(index).cloned() else { return };
        self.selected = Some(row.path.to_path_buf());
        if row.is_dir {
            window.focus(&self.focus_handle);
            self.toggle(&row.path, cx);
        } else {
            cx.emit(ExplorerEvent::Open(row.path.to_path_buf()));
        }
        cx.notify();
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        let focused = self.focus_handle.is_focused(window);
        let selected = self.selected_index();
        let active = self.active.as_ref().map(|(_, real)| real.as_path());
        let rows = self.rows();
        range
            .filter_map(|index| {
                let row = rows.get(index)?;
                let is_selected = selected == Some(index);
                let is_active = active == Some(&*row.path);
                let chevron = match (row.is_dir, row.expanded) {
                    (true, true) => "▾",
                    (true, false) => "▸",
                    (false, _) => "",
                };
                Some(
                    div()
                        .id(index)
                        .flex()
                        .items_center()
                        .h(px(ROW_HEIGHT))
                        .pl(px(8. + INDENT * row.depth as f32))
                        .pr_2()
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .text_color(if is_active { theme::text() } else { theme::sidebar_text() })
                        .when(is_selected && focused, |div| {
                            div.bg(theme::selection()).border_1().border_color(theme::cursor())
                        })
                        .when(is_selected && !focused, |div| div.bg(theme::current_line()))
                        .when(!is_selected, |div| div.hover(|div| div.bg(theme::current_line())))
                        .child(
                            div().w(px(INDENT)).flex_none().text_color(theme::muted()).child(chevron),
                        )
                        .child(SharedString::from(row.name.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.click(index, window, cx)
                        })),
                )
            })
            .collect()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .text_color(theme::muted())
            .child("Aucun dossier ouvert.")
            .child(
                div()
                    .id("open-folder")
                    .px_3()
                    .py_1()
                    .rounded_sm()
                    .text_center()
                    .cursor_pointer()
                    .bg(theme::accent())
                    .text_color(theme::text())
                    .child("Ouvrir un dossier")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::OpenFolder))),
            )
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title: SharedString = match self.root() {
            Some(root) => root
                .file_name()
                .map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned())
                .to_uppercase()
                .into(),
            None => "EXPLORATEUR".into(),
        };
        let body = match &self.tree {
            Some(_) => uniform_list("explorer-rows", self.rows().len(), cx.processor(Self::render_rows))
                .track_scroll(self.scroll.clone())
                .size_full()
                .into_any_element(),
            None => self.render_empty(cx).into_any_element(),
        };
        div()
            .key_context("Explorer")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::status())
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectFirst, _, cx| this.move_by(isize::MIN, cx)))
            .on_action(cx.listener(|this, _: &SelectLast, _, cx| this.move_by(isize::MAX, cx)))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.move_by(-this.page(), cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.move_by(this.page(), cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(ExplorerEvent::Dismiss)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| window.focus(&this.focus_handle)),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(theme::muted())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(title),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}
