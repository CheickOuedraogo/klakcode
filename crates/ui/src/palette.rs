//! Palette : commandes quand le texte commence par « > », numéro de ligne après
//! « : », fichiers sinon.

use crate::{
    text_input::{InputEvent, TextInput},
    theme,
};
use gpui::{
    Action, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    HighlightStyle, KeyBinding, MouseButton, ScrollStrategy, SharedString, StyledText,
    Subscription, Task, UniformListScrollHandle, Window, actions, div, prelude::*, px,
    uniform_list,
};
use project::Query;
use std::{ops::Range, path::PathBuf, sync::Arc};

actions!(palette, [SelectNext, SelectPrevious, PageDown, PageUp, Confirm, Dismiss]);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("Palette");
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("escape", Dismiss, context),
    ]);
}

const ROW_HEIGHT: f32 = 28.;
const VISIBLE_ROWS: usize = 12;

pub(crate) struct Command {
    pub label: SharedString,
    pub binding: Option<SharedString>,
    pub action: Box<dyn Action>,
}

pub(crate) type Files = Arc<Vec<Arc<str>>>;

pub(crate) enum PaletteEvent {
    Run(Box<dyn Action>),
    Open(PathBuf),
    /// Ligne et colonne (en caractères), à partir de 0.
    GoToLine(usize, usize),
    Dismiss,
    /// Liste des fichiers relue, à garder pour la prochaine ouverture.
    Listed(PathBuf, Files),
}

struct Hit {
    index: usize,
    positions: Vec<usize>,
}

pub(crate) struct Palette {
    input: Entity<TextInput>,
    commands: Vec<Command>,
    root: Option<PathBuf>,
    /// `None` tant que la liste n'est pas lue.
    files: Option<Files>,
    hits: Vec<Hit>,
    /// Mode des résultats affichés : commandes ou fichiers.
    showing_commands: bool,
    selected: usize,
    scroll: UniformListScrollHandle,
    search: Task<()>,
    /// Une recherche de fichiers tourne.
    searching: bool,
    /// Entrée tapée avant la fin de la recherche : appliquée au résultat.
    confirm_when_ready: bool,
    /// Lignes de l'éditeur actif, pour « : ».
    lines: usize,
    /// Mode « : » : la ligne visée, si le texte est un numéro valable.
    go_to: Option<Option<(usize, usize)>>,
    _subscription: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Palette {
    pub fn new(
        text: &str,
        commands: Vec<Command>,
        root: Option<PathBuf>,
        cached: Option<Files>,
        lines: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new("Rechercher un fichier, ou > pour les commandes", cx));
        let subscription = cx.subscribe(&input, |this, _, _: &InputEvent, cx| this.update_hits(cx));
        let mut this = Self {
            input,
            commands,
            root,
            files: cached,
            hits: Vec::new(),
            showing_commands: false,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            search: Task::ready(()),
            searching: false,
            confirm_when_ready: false,
            lines,
            go_to: None,
            _subscription: subscription,
        };
        this.list_files(cx);
        this.set_text(text, cx);
        this
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.set_text(text, cx));
        self.update_hits(cx);
    }

    /// Relit les fichiers à chaque ouverture : l'ancienne liste sert en attendant.
    fn list_files(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let listing = cx.background_executor().spawn({
            let root = root.clone();
            async move { Arc::new(project::list_files(&root)) }
        });
        cx.spawn(async move |this, cx| {
            let files = listing.await;
            this.update(cx, |this, cx| {
                this.files = Some(files.clone());
                cx.emit(PaletteEvent::Listed(root, files));
                if !this.showing_commands {
                    this.update_hits(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn query(&self, cx: &App) -> (bool, String) {
        let text = self.input.read(cx).text();
        match text.strip_prefix('>') {
            Some(rest) => (true, rest.to_owned()),
            None => (false, text),
        }
    }

    fn update_hits(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text();
        if let Some(target) = text.strip_prefix(':') {
            // « 12 » ou « 12:5 » ; les numéros comptent à partir de 1.
            let mut parts = target.trim().splitn(2, ':').map(|part| part.trim().parse::<usize>().ok());
            let line = parts.next().flatten().filter(|&l| l >= 1 && l <= self.lines);
            let column = parts.next().map_or(Some(1), |c| c.filter(|&c| c >= 1));
            self.go_to = Some(line.zip(column).map(|(l, c)| (l - 1, c - 1)));
            self.search = Task::ready(());
            self.searching = false;
            return self.show(false, Vec::new(), cx);
        }
        self.go_to = None;
        let (commands, query) = self.query(cx);
        if commands {
            let mut query = Query::new(&query);
            let mut hits: Vec<(i32, Hit)> = self
                .commands
                .iter()
                .enumerate()
                .filter_map(|(index, command)| {
                    let found = query.score(&command.label, None)?;
                    Some((found.score, Hit { index, positions: found.positions }))
                })
                .collect();
            let commands = &self.commands;
            hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| commands[a.1.index].label.cmp(&commands[b.1.index].label)));
            self.search = Task::ready(());
            self.searching = false;
            self.show(true, hits.into_iter().map(|(_, hit)| hit).collect(), cx);
            return;
        }
        let Some(files) = self.files.clone() else {
            return self.show(false, Vec::new(), cx);
        };
        // Retour aux fichiers : plus de commande à lancer par Entrée en attendant.
        if self.showing_commands {
            self.show(false, Vec::new(), cx);
        }
        let executor = cx.background_executor().clone();
        let threads = executor.num_cpus().max(1);
        // Recherche répartie sur tous les cœurs ; une frappe annule la précédente.
        let task = executor.clone().spawn(async move {
            let chunk = files.len().div_ceil(threads).max(1);
            let parts: Vec<_> = (0..files.len())
                .step_by(chunk)
                .map(|start| {
                    let files = files.clone();
                    let query = query.clone();
                    executor.spawn(async move { search(&files, start..(start + chunk).min(files.len()), &query) })
                })
                .collect();
            let mut hits = Vec::new();
            for part in parts {
                hits.extend(part.await);
            }
            hits.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| files[a.1.index].cmp(&files[b.1.index])));
            hits.into_iter().map(|(_, hit)| hit).collect::<Vec<_>>()
        });
        self.searching = true;
        self.search = cx.spawn(async move |this, cx| {
            let hits = task.await;
            this.update(cx, |this, cx| {
                this.searching = false;
                this.show(false, hits, cx);
                if std::mem::take(&mut this.confirm_when_ready) {
                    this.confirm(0, cx);
                }
            })
            .ok();
        });
    }

    fn show(&mut self, commands: bool, hits: Vec<Hit>, cx: &mut Context<Self>) {
        self.showing_commands = commands;
        self.hits = hits;
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        let last = self.hits.len() - 1;
        // Les flèches bouclent ; les pages s'arrêtent aux bords.
        self.selected = match step {
            1 if self.selected == last => 0,
            -1 if self.selected == 0 => last,
            _ => self.selected.saturating_add_signed(step).min(last),
        };
        self.scroll.scroll_to_item(self.selected, ScrollStrategy::Top);
        cx.notify();
    }

    fn confirm_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(go_to) = self.go_to {
            if let Some((line, column)) = go_to {
                cx.emit(PaletteEvent::GoToLine(line, column));
            }
        } else if self.searching {
            self.confirm_when_ready = true;
        } else {
            self.confirm(self.selected, cx);
        }
    }

    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(index) else { return };
        if self.showing_commands {
            cx.emit(PaletteEvent::Run(self.commands[hit.index].action.boxed_clone()));
        } else if let (Some(root), Some(files)) = (&self.root, &self.files) {
            cx.emit(PaletteEvent::Open(root.join(&*files[hit.index])));
        }
    }

    fn render_rows(&mut self, range: Range<usize>, _: &mut Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        range
            .filter_map(|index| {
                let hit = self.hits.get(index)?;
                let (main, detail, right) = if self.showing_commands {
                    let command = &self.commands[hit.index];
                    (highlighted(command.label.clone(), &hit.positions, 0), None, command.binding.clone())
                } else {
                    let path = self.files.as_ref()?[hit.index].clone();
                    let base = path.rfind('/').map_or(0, |i| i + 1);
                    let name = highlighted(path[base..].to_owned().into(), &hit.positions, base);
                    let dir = (base > 0).then(|| highlighted(path[..base - 1].to_owned().into(), &hit.positions, 0));
                    (name, dir, None)
                };
                let selected = index == self.selected;
                Some(
                    div()
                        .id(index)
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(ROW_HEIGHT))
                        .px_3()
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .when(selected, |row| row.bg(theme::selection()))
                        .when(!selected, |row| row.hover(|row| row.bg(theme::current_line())))
                        .child(div().flex_none().text_color(theme::text()).child(main))
                        .when_some(detail, |row, dir| {
                            row.child(div().min_w_0().truncate().text_size(px(12.)).text_color(theme::muted()).child(dir))
                        })
                        .child(div().flex_1())
                        .when_some(right, |row, binding| {
                            row.child(div().flex_none().text_size(px(12.)).text_color(theme::muted()).child(binding))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.confirm(index, cx)))
                        .into_any_element(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
impl Palette {
    /// Lignes affichées : nom de commande ou chemin, « > » devant la sélection.
    pub(crate) fn debug_rows(&self) -> Vec<String> {
        if let Some(go_to) = self.go_to {
            return vec![go_to.map_or("?".into(), |(line, column)| format!(":{}:{}", line + 1, column + 1))];
        }
        self.hits
            .iter()
            .enumerate()
            .map(|(index, hit)| {
                let mark = if index == self.selected { "> " } else { "" };
                let text = if self.showing_commands {
                    let command = &self.commands[hit.index];
                    match &command.binding {
                        Some(binding) => format!("{} [{binding}]", command.label),
                        None => command.label.to_string(),
                    }
                } else {
                    self.files.as_ref().map_or(String::new(), |files| files[hit.index].to_string())
                };
                format!("{mark}{text}")
            })
            .collect()
    }
}

fn search(files: &[Arc<str>], range: Range<usize>, query: &str) -> Vec<(i32, Hit)> {
    let mut query = Query::new(query);
    range
        .filter_map(|index| {
            let path = &files[index];
            let base = path.rfind('/').map_or(0, |i| i + 1);
            let found = query.score(path, Some(base))?;
            Some((found.score, Hit { index, positions: found.positions }))
        })
        .collect()
}

/// Lettres trouvées en gras et en couleur ; `offset` : début de `text` dans le
/// candidat d'origine.
fn highlighted(text: SharedString, positions: &[usize], offset: usize) -> StyledText {
    let style = HighlightStyle {
        color: Some(theme::cursor().into()),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let ranges: Vec<_> = positions
        .iter()
        .filter_map(|&p| p.checked_sub(offset))
        .filter_map(|p| Some(p..p + text.get(p..)?.chars().next()?.len_utf8()))
        .map(|range| (range, style))
        .collect();
    StyledText::new(text).with_highlights(ranges)
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.hits.len();
        let go_to = self.go_to.map(|target| -> SharedString {
            match target {
                Some((line, _)) => format!("Entrée : aller à la ligne {}", line + 1).into(),
                None => format!("Tapez un numéro de ligne entre 1 et {}, et éventuellement :colonne", self.lines).into(),
            }
        });
        let empty: Option<SharedString> = match (self.showing_commands, &self.root, &self.files) {
            _ if go_to.is_some() => go_to,
            _ if rows > 0 => None,
            (true, _, _) => Some("Aucune commande".into()),
            (false, None, _) => Some("Aucun dossier ouvert : tapez > pour les commandes, : pour une ligne".into()),
            (false, Some(_), None) => Some("Lecture des fichiers…".into()),
            (false, Some(_), Some(_)) => Some("Aucun fichier".into()),
        };
        let page = VISIBLE_ROWS as isize - 1;
        // Fond transparent : un clic hors de la palette la ferme.
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismiss)))
            .child(
                div()
                    .key_context("Palette")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, cx)))
                    .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_by(-1, cx)))
                    .on_action(cx.listener(move |this, _: &PageDown, _, cx| this.move_by(page, cx)))
                    .on_action(cx.listener(move |this, _: &PageUp, _, cx| this.move_by(-page, cx)))
                    .on_action(cx.listener(|this, _: &Confirm, _, cx| this.confirm_selected(cx)))
                    .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(PaletteEvent::Dismiss)))
                    .mt(px(48.))
                    .w(px(620.))
                    .max_w_full()
                    .h_auto()
                    .flex()
                    .flex_col()
                    .bg(theme::status())
                    .border_1()
                    .border_color(theme::border())
                    .rounded_md()
                    .shadow_lg()
                    .text_size(px(13.))
                    .overflow_hidden()
                    .child(
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(theme::border())
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_sm()
                                    .bg(theme::background())
                                    .border_1()
                                    .border_color(theme::cursor())
                                    .child(self.input.clone()),
                            ),
                    )
                    .when_some(empty, |palette, message| {
                        palette.child(div().px_3().py_2().text_color(theme::muted()).child(message))
                    })
                    .when(rows > 0, |palette| {
                        palette.child(
                            uniform_list("palette-rows", rows, cx.processor(Self::render_rows))
                                .track_scroll(self.scroll.clone())
                                .h(px(ROW_HEIGHT * rows.min(VISIBLE_ROWS) as f32)),
                        )
                    }),
            )
    }
}
