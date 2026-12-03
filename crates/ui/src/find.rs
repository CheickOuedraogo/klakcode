//! Recherche et remplacement dans le fichier : barre en haut à droite de
//! l'éditeur, occurrences surlignées, Entrée et F3 pour passer de l'une à l'autre.

use crate::{
    editor::Editor,
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    App, Context, Entity, Focusable, KeyBinding, MouseButton, NoAction, SharedString, Subscription, Task, Window, actions,
    div, prelude::*, px,
};
use std::{ops::Range, time::Duration};
use text::{
    Change,
    search::{MAX_MATCHES, SearchOptions, SearchQuery, shift_ranges},
};

actions!(
    find,
    [
        Find, FindNext, FindPrevious, CloseFind, ToggleCaseSensitive, ToggleWholeWord, ToggleRegex, Replace,
        ReplaceNext, ReplaceAll, SwitchField
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let editor = Some("Editor");
    let bar = Some("FindBar");
    cx.bind_keys([
        KeyBinding::new("secondary-f", Find, editor),
        KeyBinding::new("f3", FindNext, editor),
        KeyBinding::new("shift-f3", FindPrevious, editor),
        KeyBinding::new("escape", CloseFind, editor),
        KeyBinding::new("enter", FindNext, bar),
        KeyBinding::new("shift-enter", FindPrevious, bar),
        KeyBinding::new("enter", ReplaceNext, Some("ReplaceField")),
        KeyBinding::new("secondary-alt-enter", ReplaceAll, bar),
        KeyBinding::new("tab", SwitchField, bar),
        KeyBinding::new("shift-tab", SwitchField, bar),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-alt-f", Replace, editor),
        KeyBinding::new("cmd-g", FindNext, editor),
        KeyBinding::new("cmd-shift-g", FindPrevious, editor),
        KeyBinding::new("cmd-alt-c", ToggleCaseSensitive, editor),
        KeyBinding::new("cmd-alt-w", ToggleWholeWord, editor),
        KeyBinding::new("cmd-alt-r", ToggleRegex, editor),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-h", Replace, editor),
        KeyBinding::new("alt-c", ToggleCaseSensitive, editor),
        KeyBinding::new("alt-w", ToggleWholeWord, editor),
        KeyBinding::new("alt-r", ToggleRegex, editor),
    ]);
    // Dans la barre, ces touches ne doivent pas atteindre le texte de l'éditeur.
    cx.bind_keys(
        [
            "up", "down", "pageup", "pagedown", "shift-up", "shift-down", "shift-pageup", "shift-pagedown",
            "secondary-home", "secondary-end", "secondary-shift-home", "secondary-shift-end", "alt-up", "alt-down",
            "alt-shift-up", "alt-shift-down", "secondary-shift-k", "secondary-/",
        ]
        .map(|key| KeyBinding::new(key, NoAction, bar)),
    );
    crate::commands::register(
        cx,
        [
            (Box::new(Find) as Box<dyn gpui::Action>, "Rechercher : Rechercher dans le fichier"),
            (Box::new(FindNext), "Rechercher : Occurrence suivante"),
            (Box::new(FindPrevious), "Rechercher : Occurrence précédente"),
            (Box::new(Replace), "Rechercher : Remplacer dans le fichier"),
            (Box::new(ReplaceAll), "Rechercher : Tout remplacer"),
            (Box::new(ToggleCaseSensitive), "Rechercher : Respecter la casse (oui/non)"),
            (Box::new(ToggleWholeWord), "Rechercher : Mot entier (oui/non)"),
            (Box::new(ToggleRegex), "Rechercher : Expression régulière (oui/non)"),
        ],
    );
}

pub(crate) struct FindState {
    input: Entity<TextInput>,
    replace_input: Entity<TextInput>,
    pub visible: bool,
    /// La ligne « Remplacer » est ouverte.
    pub replacing: bool,
    /// Après « Tout remplacer » : combien, jusqu'à la prochaine recherche.
    replaced: Option<usize>,
    pub options: SearchOptions,
    /// Triées ; suivent les modifications du texte en attendant la prochaine recherche.
    pub matches: Vec<Range<usize>>,
    pub current: Option<usize>,
    error: Option<SharedString>,
    /// Une recherche tourne.
    pending: bool,
    /// Début de la recherche pendant la frappe : la première occurrence après lui est choisie.
    origin: usize,
    generation: u64,
    task: Task<()>,
    _subscription: Subscription,
}

impl FindState {
    pub fn query(&self, cx: &App) -> String {
        self.input.read(cx).text()
    }
}

impl Editor {
    /// Ctrl+F : ouvre la barre, avec la sélection comme texte cherché.
    pub(crate) fn open_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.show_find(false, window, cx);
    }

    /// Ctrl+H : pareil, avec la ligne « Remplacer ».
    pub(crate) fn open_replace(&mut self, _: &Replace, window: &mut Window, cx: &mut Context<Self>) {
        self.show_find(true, window, cx);
    }

    fn show_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.doc.selection();
        let seed = (!selection.is_empty() && selection.len() <= 500)
            .then(|| self.doc.slice(selection.clone()))
            .filter(|text| !text.contains('\n'));
        let find = self.find.get_or_insert_with(|| {
            let input = cx.new(|cx| TextInput::new("Rechercher", cx));
            let subscription = cx.subscribe(&input, |this, _, _: &InputEvent, cx| this.search(true, cx));
            FindState {
                input,
                replace_input: cx.new(|cx| TextInput::new("Remplacer", cx)),
                visible: false,
                replacing: false,
                replaced: None,
                options: SearchOptions::default(),
                matches: Vec::new(),
                current: None,
                error: None,
                pending: false,
                origin: 0,
                generation: 0,
                task: Task::ready(()),
                _subscription: subscription,
            }
        });
        find.visible = true;
        find.replacing = replacing;
        find.origin = selection.start;
        let input = find.input.clone();
        // Pour remplacer un texte déjà cherché, on va droit au champ « Remplacer ».
        let target = if replacing && (seed.is_some() || !find.query(cx).is_empty()) {
            find.replace_input.clone()
        } else {
            input.clone()
        };
        match seed {
            // Le texte change : la recherche part toute seule.
            Some(seed) => input.update(cx, |input, cx| input.set_text(&seed, cx)),
            None => self.search(false, cx),
        }
        target.update(cx, |input, cx| input.select_all(cx));
        window.focus(&target.read(cx).focus_handle(cx));
        cx.notify();
    }

    /// Tab : passe d'un champ de la barre à l'autre.
    pub(crate) fn switch_field(&mut self, _: &SwitchField, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_ref().filter(|f| f.visible && f.replacing) else { return };
        let target = if find.input.focus_handle(cx).is_focused(window) {
            find.replace_input.clone()
        } else {
            find.input.clone()
        };
        window.focus(&target.focus_handle(cx));
    }

    fn query(&self, cx: &App) -> Option<SearchQuery> {
        let find = self.find.as_ref()?;
        SearchQuery::new(&find.query(cx), find.options).ok().flatten()
    }

    /// Remplace l'occurrence sélectionnée et passe à la suivante ; sans
    /// occurrence sélectionnée, va seulement à la suivante.
    pub(crate) fn replace_next(&mut self, _: &ReplaceNext, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(query), Some(find)) = (self.query(cx), self.find.as_ref()) else { return };
        let selection = self.doc.selection();
        let replacement = find.replace_input.read(cx).text();
        let selected = find.current.is_some_and(|i| find.matches.get(i) == Some(&selection));
        let new = selected
            .then(|| query.replacement_at(&self.doc.rope().to_string(), selection.clone(), &replacement))
            .flatten();
        let Some(new) = new else { return self.find_step(true, window, cx) };
        self.edit(selection.clone(), &new, cx);
        // Les occurrences ont suivi la modification : la suivante est déjà connue.
        let after = selection.start + new.len();
        let Some(find) = &self.find else { return };
        if let Some(index) = find.matches.iter().position(|m| m.start >= after).or((!find.matches.is_empty()).then_some(0)) {
            self.select_match(index, cx);
        }
    }

    /// Tout remplacer, en une seule modification (une seule annulation).
    pub(crate) fn replace_all(&mut self, _: &ReplaceAll, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(query), Some(find)) = (self.query(cx), self.find.as_ref()) else { return };
        let replacement = find.replace_input.read(cx).text();
        let Some((span, new, count)) = query.replace_all(&self.doc.rope().to_string(), &replacement) else { return };
        self.edit(span, &new, cx);
        if let Some(find) = &mut self.find {
            find.replaced = Some(count);
        }
        cx.notify();
    }

    pub(crate) fn close_find(&mut self, _: &CloseFind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| find.visible) else {
            cx.propagate();
            return;
        };
        find.visible = false;
        find.matches.clear();
        find.current = None;
        find.generation += 1;
        find.task = Task::ready(());
        window.focus(&self.focus_handle);
        cx.notify();
    }

    pub(crate) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.find_step(true, window, cx);
    }

    pub(crate) fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        self.find_step(false, window, cx);
    }

    fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let has_query = self.find.as_ref().is_some_and(|find| !find.query(cx).is_empty());
        if !has_query {
            return self.open_find(&Find, window, cx);
        }
        let selection = self.doc.selection();
        let find = self.find.as_mut().unwrap();
        if !find.visible {
            // Barre fermée : on la rouvre et on cherche après le curseur.
            find.visible = true;
            find.origin = if forward { selection.end } else { selection.start };
            self.search(true, cx);
            return;
        }
        if find.matches.is_empty() {
            return;
        }
        let last = find.matches.len() - 1;
        let index = match find.current.filter(|&i| find.matches.get(i) == Some(&selection)) {
            Some(i) if forward => if i == last { 0 } else { i + 1 },
            Some(i) => if i == 0 { last } else { i - 1 },
            // Plus d'occurrence sélectionnée : on repart du curseur.
            None if forward => find.matches.iter().position(|m| m.start >= selection.end).unwrap_or(0),
            None => find.matches.iter().rposition(|m| m.end <= selection.start).unwrap_or(last),
        };
        self.select_match(index, cx);
    }

    fn select_match(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let Some(range) = find.matches.get(index).cloned() else { return };
        find.current = Some(index);
        find.origin = range.start;
        let end = range.end.min(self.doc.len());
        self.doc.select(range.start.min(end), end);
        self.reveal_cursor = true;
        cx.notify();
    }

    pub(crate) fn toggle_find_option(&mut self, toggle: fn(&mut SearchOptions), cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        toggle(&mut find.options);
        let origin = self.doc.selection().start;
        find.origin = origin;
        self.search(true, cx);
    }

    /// Relance la recherche sur tout le texte, en tâche de fond. `select` : la
    /// première occurrence à partir de `origin` devient la sélection.
    pub(crate) fn search(&mut self, select: bool, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|f| f.visible) else { return };
        find.generation += 1;
        let generation = find.generation;
        let text = find.input.read(cx).text();
        let query = match SearchQuery::new(&text, find.options) {
            Ok(Some(query)) => query,
            Ok(None) => {
                find.error = None;
                find.matches.clear();
                find.current = None;
                find.pending = false;
                find.task = Task::ready(());
                cx.notify();
                return;
            }
            Err(error) => {
                find.error = Some(error.into());
                find.matches.clear();
                find.current = None;
                find.pending = false;
                find.task = Task::ready(());
                cx.notify();
                return;
            }
        };
        find.error = None;
        find.pending = true;
        if select {
            find.replaced = None;
        }
        let rope = self.doc.rope().clone();
        let search = cx.background_executor().spawn(async move { query.find_all(&rope.to_string()) });
        find.task = cx.spawn(async move |this, cx| {
            let matches = search.await;
            this.update(cx, |this, cx| {
                let selection = this.doc.selection();
                let Some(find) = this.find.as_mut().filter(|f| f.generation == generation && f.visible) else {
                    return;
                };
                find.pending = false;
                find.matches = matches;
                find.current = find.matches.iter().position(|m| *m == selection);
                if select && !find.matches.is_empty() {
                    let origin = find.origin;
                    let index = find.matches.iter().position(|m| m.start >= origin).unwrap_or(0);
                    this.select_match(index, cx);
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// Le texte a changé : les occurrences suivent, puis la recherche est refaite
    /// quand la frappe se calme.
    pub(crate) fn find_text_changed(&mut self, changes: &[Change], cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|f| f.visible) else { return };
        for change in changes {
            shift_ranges(&mut find.matches, change);
        }
        let selection = self.doc.selection();
        find.current = find.matches.iter().position(|m| *m == selection);
        find.generation += 1;
        let generation = find.generation;
        find.task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            this.update(cx, |this, cx| {
                if this.find.as_ref().is_some_and(|f| f.generation == generation) {
                    this.search(false, cx);
                }
            })
            .ok();
        });
    }

    pub(crate) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let find = self.find.as_ref().filter(|f| f.visible)?;
        let has_query = !find.query(cx).is_empty();
        let (status, problem) = match (&find.error, find.current, find.matches.len()) {
            (Some(error), _, _) => (error.clone(), true),
            (None, _, 0) if find.replaced.is_some() => {
                let count = find.replaced.unwrap_or(0);
                let plural = if count > 1 { "s" } else { "" };
                (format!("{count} remplacement{plural}").into(), false)
            }
            _ if !has_query => (SharedString::default(), false),
            (None, _, 0) if find.pending => ("…".into(), false),
            (None, _, 0) => ("Aucun résultat".into(), true),
            (None, current, total) => {
                let total = if total >= MAX_MATCHES { format!("{total}+") } else { total.to_string() };
                match current {
                    Some(index) => (format!("{} sur {total}", index + 1).into(), false),
                    None => (format!("? sur {total}").into(), false),
                }
            }
        };
        let options = find.options;
        let toggle = |id: &'static str, label: &'static str, on: bool, flip: fn(&mut SearchOptions)| {
            div()
                .id(id)
                .flex_none()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(if on { theme::text() } else { theme::muted() })
                .when(on, |button| button.bg(theme::accent()))
                .when(!on, |button| button.hover(|button| button.bg(theme::current_line())))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_find_option(flip, cx)))
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(theme::sidebar_text())
                .hover(|button| button.bg(theme::current_line()))
                .child(label)
        };
        let field = |input: &Entity<TextInput>, border| {
            div()
                .w(px(240.))
                .px_1()
                .rounded_sm()
                .bg(theme::background())
                .border_1()
                .border_color(border)
                .text_size(px(13.))
                .child(input.clone())
        };
        let replacing = find.replacing;
        let search_row = div()
                .flex()
                .items_center()
                .gap_1()
                .child(field(&find.input, if problem { theme::error() } else { theme::cursor() }))
                .child(toggle("find-case", "Aa", options.case_sensitive, |o| o.case_sensitive ^= true))
                .child(toggle("find-word", "Mot", options.whole_word, |o| o.whole_word ^= true))
                .child(toggle("find-regex", ".*", options.regex, |o| o.regex ^= true))
                .child(
                    div()
                        .min_w(px(90.))
                        .max_w(px(220.))
                        .px_1()
                        .truncate()
                        .text_color(if problem { theme::error() } else { theme::muted() })
                        .child(status),
                )
                .child(button("find-previous", "↑").on_click(cx.listener(|this, _, window, cx| {
                    this.find_step(false, window, cx)
                })))
                .child(button("find-next", "↓").on_click(cx.listener(|this, _, window, cx| {
                    this.find_step(true, window, cx)
                })))
                .child(button("find-close", "✕").on_click(cx.listener(|this, _, window, cx| {
                    this.close_find(&CloseFind, window, cx)
                })));
        let replace_row = replacing.then(|| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().key_context("ReplaceField").child(field(&find.replace_input, theme::border())))
                .child(button("replace-next", "Remplacer").on_click(cx.listener(|this, _, window, cx| {
                    this.replace_next(&ReplaceNext, window, cx)
                })))
                .child(button("replace-all", "Tout").on_click(cx.listener(|this, _, window, cx| {
                    this.replace_all(&ReplaceAll, window, cx)
                })))
        });
        Some(
            div()
                .key_context("FindBar")
                .absolute()
                .top(px(4.))
                .right(px(16.))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .flex()
                .items_start()
                .gap_1()
                .p_1()
                .bg(theme::status())
                .border_1()
                .border_color(theme::border())
                .rounded_md()
                .shadow_lg()
                .text_size(px(12.))
                .line_height(px(20.))
                .child(button("find-toggle-replace", if replacing { "▾" } else { "▸" }).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(find) = &mut this.find {
                            find.replacing ^= true;
                            cx.notify();
                        }
                    },
                )))
                .child(div().flex().flex_col().gap_1().child(search_row).children(replace_row)),
        )
    }
}

/// Occurrences visibles entre `start` et `end`, et laquelle est la courante.
pub(crate) fn visible_matches<'a>(
    find: Option<&'a FindState>,
    start: usize,
    end: usize,
) -> impl Iterator<Item = (&'a Range<usize>, bool)> + 'a {
    let (matches, current): (&[Range<usize>], _) = match find.filter(|f| f.visible) {
        Some(find) => (&find.matches, find.current),
        None => (&[], None),
    };
    let first = matches.partition_point(|m| m.end < start);
    matches[first..]
        .iter()
        .take_while(move |m| m.start <= end)
        .enumerate()
        .map(move |(i, m)| (m, Some(first + i) == current))
}
