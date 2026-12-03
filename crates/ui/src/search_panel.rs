//! Recherche dans tout le dossier : panneau de la barre latérale, résultats
//! groupés par fichier, mis à jour pendant la frappe.

use crate::{
    find::{ToggleCaseSensitive, ToggleRegex, ToggleWholeWord},
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, KeyBinding, MouseButton,
    ScrollStrategy, SharedString, StyledText, Subscription, Task, UniformListScrollHandle, Window, actions, div,
    prelude::*, px, uniform_list,
};
use project::search::{FileMatches, MAX_RESULTS, search_files};
use std::{
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use text::search::{SearchOptions, SearchQuery};

actions!(project_search, [SelectNext, SelectPrevious, Confirm, Dismiss]);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("ProjectSearch");
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("escape", Dismiss, context),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-alt-c", ToggleCaseSensitive, context),
        KeyBinding::new("cmd-alt-w", ToggleWholeWord, context),
        KeyBinding::new("cmd-alt-r", ToggleRegex, context),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("alt-c", ToggleCaseSensitive, context),
        KeyBinding::new("alt-w", ToggleWholeWord, context),
        KeyBinding::new("alt-r", ToggleRegex, context),
    ]);
}

const ROW_HEIGHT: f32 = 22.;
/// Attente après une frappe avant de chercher : on ne relit pas tout le dossier
/// à chaque lettre.
const DEBOUNCE: Duration = Duration::from_millis(150);

pub(crate) enum SearchEvent {
    /// Ouvrir `path` et sélectionner `range` (octets) sur la ligne `line`.
    Open { path: PathBuf, line: usize, range: Range<usize> },
    Dismiss,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    File(usize),
    Line(usize, usize),
}

enum Status {
    Idle,
    Searching,
    Done,
    Error(SharedString),
}

pub(crate) struct SearchPanel {
    focus_handle: FocusHandle,
    input: Entity<TextInput>,
    options: SearchOptions,
    root: Option<PathBuf>,
    files: Vec<FileMatches>,
    total: usize,
    truncated: bool,
    rows: Vec<Row>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    status: Status,
    /// Arrête la recherche en cours quand une nouvelle commence.
    cancel: Arc<AtomicBool>,
    task: Task<()>,
    _subscription: Subscription,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SearchPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("Rechercher dans le dossier", cx));
        let subscription = cx.subscribe(&input, |this, _, _: &InputEvent, cx| this.schedule(cx));
        Self {
            focus_handle: cx.focus_handle(),
            input,
            options: SearchOptions::default(),
            root: None,
            files: Vec::new(),
            total: 0,
            truncated: false,
            rows: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            status: Status::Idle,
            cancel: Arc::new(AtomicBool::new(false)),
            task: Task::ready(()),
            _subscription: subscription,
        }
    }

    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.root != root {
            self.root = root;
            self.run(cx);
        }
    }

    /// Met le focus dans le champ, avec `seed` comme texte s'il y en a un.
    pub fn focus_input(&mut self, seed: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            if let Some(seed) = seed {
                input.set_text(&seed, cx);
            }
            input.select_all(cx);
        });
        window.focus(&self.input.focus_handle(cx));
    }

    fn toggle(&mut self, flip: fn(&mut SearchOptions), cx: &mut Context<Self>) {
        flip(&mut self.options);
        self.run(cx);
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.status = Status::Searching;
        self.task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            this.update(cx, |this, cx| this.run(cx)).ok();
        });
        cx.notify();
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let text = self.input.read(cx).text();
        let query = match SearchQuery::new(&text, self.options) {
            Ok(Some(query)) => query,
            Ok(None) => return self.show(Status::Idle, Default::default(), cx),
            Err(error) => return self.show(Status::Error(error.into()), Default::default(), cx),
        };
        let Some(root) = self.root.clone() else {
            return self.show(Status::Error("Aucun dossier ouvert".into()), Default::default(), cx);
        };
        self.status = Status::Searching;
        cx.notify();
        let search = cx.background_executor().spawn(async move {
            let files = project::list_files(&root);
            search_files(&root, &files, &query, &cancel)
        });
        self.task = cx.spawn(async move |this, cx| {
            let results = search.await;
            this.update(cx, |this, cx| this.show(Status::Done, results, cx)).ok();
        });
    }

    fn show(&mut self, status: Status, results: project::search::SearchResults, cx: &mut Context<Self>) {
        self.status = status;
        self.files = results.files;
        self.total = results.total;
        self.truncated = results.truncated;
        self.rows = self
            .files
            .iter()
            .enumerate()
            .flat_map(|(f, file)| std::iter::once(Row::File(f)).chain((0..file.lines.len()).map(move |l| Row::Line(f, l))))
            .collect();
        // La première ligne trouvée est prête pour Entrée.
        self.selected = (self.rows.len() > 1).then_some(1);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let index = match self.selected {
            Some(index) => index.saturating_add_signed(step).min(last),
            None => 0,
        };
        self.selected = Some(index);
        self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        cx.notify();
    }

    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(root) = &self.root else { return };
        let (file, line) = match self.rows.get(index) {
            Some(Row::File(f)) => (*f, 0),
            Some(Row::Line(f, l)) => (*f, *l),
            None => return,
        };
        let file = &self.files[file];
        let Some(found) = file.lines.get(line) else { return };
        self.selected = Some(index);
        cx.emit(SearchEvent::Open { path: root.join(&*file.path), line: found.line, range: found.first.clone() });
        cx.notify();
    }

    fn summary(&self) -> Option<SharedString> {
        match &self.status {
            Status::Idle => None,
            Status::Searching => Some("Recherche…".into()),
            Status::Error(error) => Some(error.clone()),
            Status::Done if self.total == 0 => Some("Aucun résultat".into()),
            Status::Done => {
                let files = self.files.len();
                let plural = |n: usize, word: &str| if n > 1 { format!("{n} {word}s") } else { format!("{n} {word}") };
                let mut text = format!("{} dans {}", plural(self.total, "résultat"), plural(files, "fichier"));
                if self.truncated {
                    text = format!("Plus de {MAX_RESULTS} résultats : précisez la recherche ({text})");
                }
                Some(text.into())
            }
        }
    }

    fn render_rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let focused = self.focus_handle.contains_focused(window, cx);
        range
            .filter_map(|index| {
                let row = *self.rows.get(index)?;
                let selected = self.selected == Some(index);
                let content = match row {
                    Row::File(f) => {
                        let file = &self.files[f];
                        let base = file.path.rfind('/').map_or(0, |i| i + 1);
                        div()
                            .flex()
                            .gap_2()
                            .min_w_0()
                            .child(div().flex_none().text_color(theme::text()).child(SharedString::from(file.path[base..].to_owned())))
                            .when(base > 0, |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.))
                                        .text_color(theme::muted())
                                        .child(SharedString::from(file.path[..base - 1].to_owned())),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                div()
                                    .flex_none()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(theme::current_line())
                                    .text_size(px(11.))
                                    .text_color(theme::sidebar_text())
                                    .child(file.count.to_string()),
                            )
                            .into_any_element()
                    }
                    Row::Line(f, l) => {
                        let found = &self.files[f].lines[l];
                        let style = HighlightStyle { background_color: Some(theme::find_current().into()), ..Default::default() };
                        let highlights: Vec<_> = found.shown_ranges.iter().map(|range| (range.clone(), style)).collect();
                        div()
                            .pl(px(14.))
                            .min_w_0()
                            .truncate()
                            .text_color(theme::sidebar_text())
                            .child(StyledText::new(SharedString::from(found.shown.clone())).with_highlights(highlights))
                            .into_any_element()
                    }
                };
                Some(
                    div()
                        .id(index)
                        .flex()
                        .items_center()
                        .h(px(ROW_HEIGHT))
                        .px_2()
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .when(selected && focused, |row| row.bg(theme::selection()))
                        .when(selected && !focused, |row| row.bg(theme::current_line()))
                        .when(!selected, |row| row.hover(|row| row.bg(theme::current_line())))
                        .child(content)
                        .on_click(cx.listener(move |this, _, _, cx| this.confirm(index, cx)))
                        .into_any_element(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
impl SearchPanel {
    /// « chemin (n) » pour un fichier, « ligne: texte » en retrait pour une
    /// ligne, « > » devant la sélection ; le résumé en premier.
    pub(crate) fn debug_rows(&self) -> Vec<String> {
        let mut rows = vec![self.summary().map_or(String::new(), |s| s.to_string())];
        rows.extend(self.rows.iter().enumerate().map(|(index, row)| {
            let mark = if self.selected == Some(index) { "> " } else { "" };
            match *row {
                Row::File(f) => format!("{mark}{} ({})", self.files[f].path, self.files[f].count),
                Row::Line(f, l) => {
                    let found = &self.files[f].lines[l];
                    format!("  {mark}{}: {}", found.line + 1, found.shown)
                }
            }
        }));
        rows
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let options = self.options;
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
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(flip, cx)))
        };
        let problem = matches!(self.status, Status::Error(_));
        div()
            .key_context("ProjectSearch")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::status())
            .text_size(px(13.))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, _, cx| {
                if let Some(index) = this.selected {
                    this.confirm(index, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SearchEvent::Dismiss)))
            .on_action(cx.listener(|this, _: &ToggleCaseSensitive, _, cx| this.toggle(|o| o.case_sensitive ^= true, cx)))
            .on_action(cx.listener(|this, _: &ToggleWholeWord, _, cx| this.toggle(|o| o.whole_word ^= true, cx)))
            .on_action(cx.listener(|this, _: &ToggleRegex, _, cx| this.toggle(|o| o.regex ^= true, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, _| window.focus(&this.focus_handle)))
            .child(
                div()
                    .flex_none()
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(theme::muted())
                    .child("RECHERCHE"),
            )
            .child(
                div()
                    .flex_none()
                    .px_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(theme::background())
                            .border_1()
                            .border_color(if problem { theme::error() } else { theme::cursor() })
                            .child(self.input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .text_size(px(12.))
                            .child(toggle("search-case", "Aa", options.case_sensitive, |o| o.case_sensitive ^= true))
                            .child(toggle("search-word", "Mot", options.whole_word, |o| o.whole_word ^= true))
                            .child(toggle("search-regex", ".*", options.regex, |o| o.regex ^= true)),
                    )
                    .when_some(self.summary(), |panel, summary| {
                        panel.child(
                            div()
                                .text_size(px(12.))
                                .text_color(if problem { theme::error() } else { theme::muted() })
                                .child(summary),
                        )
                    }),
            )
            .child(
                div().flex_1().min_h_0().mt_1().child(
                    uniform_list("search-rows", self.rows.len(), cx.processor(Self::render_rows))
                        .track_scroll(self.scroll.clone())
                        .size_full(),
                ),
            )
    }
}
