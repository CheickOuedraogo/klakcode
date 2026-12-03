use crate::{
    editor::{CloseAnswer, Editor},
    commands,
    explorer::{Explorer, ExplorerEvent},
    palette::{Command, Files, Palette, PaletteEvent},
    search_panel::{SearchEvent, SearchPanel},
    theme,
};
use gpui::{
    AnyView, App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, MouseButton, PathPromptOptions,
    ScrollHandle, SharedString, StyleRefinement, Subscription, Window, actions, div, prelude::*, px,
};
use std::path::{Path, PathBuf};

actions!(
    workspace,
    [
        NewTab, OpenFile, OpenFolder, CloseTab, NextTab, PreviousTab, ToggleExplorer,
        FocusExplorer, CommandPalette, QuickOpen, FindInFiles, GoToLine
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("Workspace");
    cx.bind_keys([
        KeyBinding::new("secondary-n", NewTab, context),
        KeyBinding::new("secondary-o", OpenFile, context),
        KeyBinding::new("secondary-k secondary-o", OpenFolder, context),
        KeyBinding::new("secondary-b", ToggleExplorer, context),
        KeyBinding::new("secondary-shift-e", FocusExplorer, context),
        KeyBinding::new("secondary-shift-f", FindInFiles, context),
        KeyBinding::new("secondary-shift-p", CommandPalette, context),
        KeyBinding::new("f1", CommandPalette, context),
        KeyBinding::new("secondary-p", QuickOpen, context),
        KeyBinding::new("ctrl-g", GoToLine, context),
        KeyBinding::new("secondary-w", CloseTab, context),
        KeyBinding::new("ctrl-tab", NextTab, context),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, context),
        KeyBinding::new("ctrl-pagedown", NextTab, context),
        KeyBinding::new("ctrl-pageup", PreviousTab, context),
    ]);
    commands::register(
        cx,
        [
            (Box::new(NewTab) as Box<dyn gpui::Action>, "Fichier : Nouvel onglet"),
            (Box::new(OpenFile), "Fichier : Ouvrir un fichier…"),
            (Box::new(OpenFolder), "Fichier : Ouvrir un dossier…"),
            (Box::new(QuickOpen), "Aller : Fichier…"),
            (Box::new(GoToLine), "Aller : Ligne…"),
            (Box::new(CloseTab), "Affichage : Fermer l'onglet"),
            (Box::new(NextTab), "Affichage : Onglet suivant"),
            (Box::new(PreviousTab), "Affichage : Onglet précédent"),
            (Box::new(ToggleExplorer), "Affichage : Afficher ou masquer la barre latérale"),
            (Box::new(FocusExplorer), "Affichage : Aller dans l'explorateur"),
            (Box::new(FindInFiles), "Rechercher : Rechercher dans le dossier"),
        ],
    );
}

pub struct Workspace {
    /// Jamais vide.
    tabs: Vec<Entity<Editor>>,
    active: usize,
    tab_scroll: ScrollHandle,
    /// Une confirmation de fermeture est en cours.
    closing: bool,
    explorer: Entity<Explorer>,
    search: Entity<SearchPanel>,
    /// Barre latérale visible ; elle montre la recherche ou l'explorateur.
    show_explorer: bool,
    show_search: bool,
    palette: Option<(Entity<Palette>, Option<FocusHandle>, Subscription)>,
    /// Fichiers du dossier, gardés d'une ouverture de la palette à l'autre.
    files: Option<(PathBuf, Files)>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// Un dossier parmi `paths` devient la racine de l'explorateur ; sinon le
    /// dossier courant, sauf s'il s'agit du dossier personnel.
    pub fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let explorer = cx.new(Explorer::new);
        let search = cx.new(SearchPanel::new);
        let subscriptions = vec![
            cx.subscribe_in(&explorer, window, Self::on_explorer_event),
            cx.subscribe_in(&search, window, Self::on_search_event),
            // Revenir dans la fenêtre : des fichiers ont pu changer ailleurs.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.explorer.update(cx, |explorer, cx| explorer.refresh(cx));
                }
            }),
        ];
        let mut this = Self {
            tabs: Vec::new(),
            active: 0,
            tab_scroll: ScrollHandle::new(),
            closing: false,
            explorer,
            search,
            show_explorer: true,
            show_search: false,
            palette: None,
            files: None,
            _subscriptions: subscriptions,
        };
        let (dirs, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| path.is_dir());
        let root = dirs.into_iter().next().or_else(|| {
            let current = std::env::current_dir().ok()?;
            (Some(&current) != std::env::home_dir().as_ref() && current.parent().is_some())
                .then_some(current)
        });
        if let Some(root) = root {
            this.explorer.update(cx, |explorer, cx| explorer.set_root(root.clone(), cx));
            this.search.update(cx, |search, cx| search.set_root(Some(root), cx));
        }
        this.add(None, window, cx);
        for path in files {
            this.open(path, window, cx);
        }
        this.activate(0, window, cx);
        this
    }

    fn on_explorer_event(
        &mut self,
        _: &Entity<Explorer>,
        event: &ExplorerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ExplorerEvent::Open(path) => self.open(path.clone(), window, cx),
            ExplorerEvent::Dismiss => self.activate(self.active, window, cx),
            ExplorerEvent::OpenFolder => self.pick_folder(&OpenFolder, window, cx),
        }
    }

    fn pick_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = answer.await else { return };
            let Some(root) = paths.pop() else { return };
            this.update_in(cx, |this, window, cx| this.open_folder(root, window, cx)).ok();
        })
        .detach();
    }

    pub(crate) fn open_folder(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.show_explorer = true;
        self.show_search = false;
        self.explorer.update(cx, |explorer, cx| explorer.set_root(root.clone(), cx));
        self.search.update(cx, |search, cx| search.set_root(Some(root), cx));
        window.focus(&self.explorer.focus_handle(cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn explorer_rows(&self, cx: &App) -> Vec<String> {
        self.explorer.read(cx).debug_rows()
    }

    #[cfg(test)]
    pub(crate) fn tab_paths(&self, cx: &App) -> Vec<Option<PathBuf>> {
        self.tabs.iter().map(|tab| tab.read(cx).path().map(Path::to_owned)).collect()
    }

    #[cfg(test)]
    pub(crate) fn refresh_explorer(&self, cx: &mut App) {
        self.explorer.update(cx, |explorer, cx| explorer.refresh(cx));
    }

    #[cfg(test)]
    pub(crate) fn type_in_palette(&mut self, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((palette, _, _)) = &self.palette {
            palette.update(cx, |palette, cx| palette.set_text(text, cx));
        }
    }

    /// Texte coloré de l'onglet actif, morceau par morceau.
    #[cfg(test)]
    pub(crate) fn active_colors(&self, cx: &App) -> Vec<(String, syntax::Highlight)> {
        let editor = self.active_editor().read(cx);
        let Some(h) = &editor.highlighter else { return Vec::new() };
        let Some(tree) = &h.tree else { return Vec::new() };
        let rope = editor.doc.rope();
        h.grammar
            .highlights(tree, rope, 0..rope.len_bytes())
            .into_iter()
            .map(|(range, kind)| (rope.byte_slice(range).to_string(), kind))
            .collect()
    }

    /// Texte sélectionné de l'onglet actif, et, si la barre de recherche est
    /// ouverte : texte des occurrences, indice de la courante, erreur éventuelle.
    #[cfg(test)]
    pub(crate) fn find_state(&self, cx: &App) -> (String, Option<(Vec<String>, Option<usize>)>) {
        let editor = self.active_editor().read(cx);
        let selected = editor.doc.slice(editor.doc.selection());
        let find = editor.find.as_ref().filter(|f| f.visible).map(|f| {
            (f.matches.iter().map(|m| editor.doc.slice(m.clone())).collect(), f.current)
        });
        (selected, find)
    }

    /// Modifie le texte de l'onglet actif comme une frappe, sans y mettre le focus.
    #[cfg(test)]
    pub(crate) fn edit_active(&self, range: std::ops::Range<usize>, text: &str, cx: &mut App) {
        self.active_editor().update(cx, |editor, cx| {
            editor.doc.replace(range, text);
            editor.text_changed(cx);
        });
    }

    #[cfg(test)]
    pub(crate) fn search_rows(&self, cx: &App) -> Vec<String> {
        self.search.read(cx).debug_rows()
    }

    #[cfg(test)]
    pub(crate) fn active_selection(&self, cx: &App) -> (usize, String) {
        let editor = self.active_editor().read(cx);
        let selection = editor.doc.selection();
        (editor.doc.line_of(selection.start), editor.doc.slice(selection))
    }

    /// `None` si la palette est fermée.
    #[cfg(test)]
    pub(crate) fn palette_rows(&self, cx: &App) -> Option<Vec<String>> {
        Some(self.palette.as_ref()?.0.read(cx).debug_rows())
    }

    #[cfg(test)]
    pub(crate) fn explorer_visible(&self) -> bool {
        self.show_explorer
    }

    /// Ouvre la palette, ou change son texte si elle l'est déjà.
    fn open_palette(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((palette, _, _)) = &self.palette {
            palette.update(cx, |palette, cx| palette.set_text(text, cx));
            return;
        }
        // Commandes utilisables là où était le focus, avec leur raccourci.
        let commands = window
            .available_actions(cx)
            .into_iter()
            .filter_map(|action| {
                let label = commands::label(&*action, cx)?;
                let binding = window
                    .highest_precedence_binding_for_action(&*action)
                    .map(|binding| commands::format_binding(&binding));
                Some(Command { label, binding, action })
            })
            .collect();
        let previous = window.focused(cx);
        let root = self.explorer.read(cx).root().map(Path::to_owned);
        let cached = self.files.clone().filter(|(dir, _)| Some(dir) == root.as_ref()).map(|(_, files)| files);
        let lines = self.active_editor().read(cx).doc.line_count();
        let palette = cx.new(|cx| Palette::new(text, commands, root, cached, lines, cx));
        let subscription = cx.subscribe_in(&palette, window, Self::on_palette_event);
        window.focus(&palette.focus_handle(cx));
        self.palette = Some((palette, previous, subscription));
        cx.notify();
    }

    fn on_palette_event(
        &mut self,
        _: &Entity<Palette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let PaletteEvent::Listed(root, files) = event {
            self.files = Some((root.clone(), files.clone()));
            return;
        }
        let Some((_, previous, _)) = self.palette.take() else { return };
        match previous {
            Some(previous) => window.focus(&previous),
            None => self.activate(self.active, window, cx),
        }
        match event {
            // Différé, vers l'élément qui vient de retrouver le focus : la commande
            // peut viser l'espace de travail, déjà en cours de mise à jour ici.
            PaletteEvent::Run(action) => window.dispatch_action(action.boxed_clone(), cx),
            PaletteEvent::Open(path) => self.open(path.clone(), window, cx),
            &PaletteEvent::GoToLine(line, column) => {
                self.active_editor().update(cx, |editor, cx| editor.go_to(line, column, cx));
            }
            PaletteEvent::Dismiss | PaletteEvent::Listed(..) => {}
        }
        cx.notify();
    }

    fn toggle_explorer(&mut self, _: &ToggleExplorer, window: &mut Window, cx: &mut Context<Self>) {
        self.show_explorer = !self.show_explorer;
        let sidebar_focused = self.explorer.focus_handle(cx).contains_focused(window, cx)
            || self.search.focus_handle(cx).contains_focused(window, cx);
        if !self.show_explorer && sidebar_focused {
            self.activate(self.active, window, cx);
        }
        cx.notify();
    }

    fn focus_explorer(&mut self, _: &FocusExplorer, window: &mut Window, cx: &mut Context<Self>) {
        self.show_explorer = true;
        self.show_search = false;
        window.focus(&self.explorer.focus_handle(cx));
        cx.notify();
    }

    /// Ctrl+Maj+F : la recherche prend la barre latérale, avec la sélection de
    /// l'éditeur comme texte cherché.
    fn find_in_files(&mut self, _: &FindInFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.show_explorer = true;
        self.show_search = true;
        let editor = self.active_editor().read(cx);
        let selection = editor.doc.selection();
        let seed = (!selection.is_empty() && selection.len() <= 500)
            .then(|| editor.doc.slice(selection))
            .filter(|text| !text.contains('\n'));
        self.search.update(cx, |search, cx| search.focus_input(seed, window, cx));
        cx.notify();
    }

    fn on_search_event(
        &mut self,
        _: &Entity<SearchPanel>,
        event: &SearchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchEvent::Open { path, line, range } => {
                self.open(path.clone(), window, cx);
                let (line, range) = (*line, range.clone());
                self.active_editor().update(cx, |editor, cx| editor.select_in_line(line, range, cx));
            }
            SearchEvent::Dismiss => self.activate(self.active, window, cx),
        }
    }

    /// L'explorateur suit l'onglet actif, y compris après « Enregistrer sous ».
    fn sync_explorer(&self, cx: &mut Context<Self>) {
        let path = self.active_editor().read(cx).path().map(Path::to_owned);
        self.explorer.update(cx, |explorer, cx| explorer.reveal(path.as_deref(), cx));
    }

    pub fn active_editor(&self) -> &Entity<Editor> {
        &self.tabs[self.active]
    }

    fn add(&mut self, path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| Editor::new(path, cx));
        // Le point « modifié » et le nom viennent de l'éditeur.
        cx.observe(&editor, |this, _, cx| {
            this.sync_explorer(cx);
            cx.notify()
        })
        .detach();
        self.tabs.push(editor);
        self.activate(self.tabs.len() - 1, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = index;
        self.tab_scroll.scroll_to_item(index);
        window.focus(&self.tabs[index].focus_handle(cx));
        self.sync_explorer(cx);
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
pub(crate) fn real_path(path: &Path) -> PathBuf {
    path.canonicalize()
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned())
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: Vec<_> = (0..self.tabs.len()).map(|i| self.render_tab(i, cx)).collect();
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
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
            .child(div().flex_1().min_h_0().w_full().child(self.active_editor().clone()));
        div()
            .key_context("Workspace")
            .relative()
            .size_full()
            .flex()
            .bg(theme::background())
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.add(None, window, cx)))
            .on_action(cx.listener(Self::pick_files))
            .on_action(cx.listener(Self::pick_folder))
            .on_action(cx.listener(Self::toggle_explorer))
            .on_action(cx.listener(Self::focus_explorer))
            .on_action(cx.listener(Self::find_in_files))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.open_palette(">", window, cx)
            }))
            .on_action(cx.listener(|this, _: &QuickOpen, window, cx| this.open_palette("", window, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, window, cx| this.open_palette(":", window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.active, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.cycle(this.tabs.len() - 1, window, cx)
            }))
            .when(self.show_explorer, |root| {
                root.child(
                    div()
                        .flex_none()
                        .w(px(240.))
                        .h_full()
                        .border_r_1()
                        .border_color(theme::border())
                        // En cache : une frappe dans l'éditeur ne le redessine pas.
                        .child(
                            if self.show_search {
                                AnyView::from(self.search.clone())
                            } else {
                                AnyView::from(self.explorer.clone())
                            }
                            .cached(StyleRefinement::default().size_full()),
                        ),
                )
            })
            .child(main)
            .when_some(self.palette.as_ref(), |root, (palette, _, _)| root.child(palette.clone()))
    }
}
