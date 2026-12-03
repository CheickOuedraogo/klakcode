use crate::{
    element::{EditorElement, Layout},
    find::{ToggleCaseSensitive, ToggleRegex, ToggleWholeWord},
    latency::Latency,
    theme,
};
use gpui::{
    App, AsyncWindowContext, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    PromptButton, PromptLevel, ScrollWheelEvent, SharedString, Task, UTF16Selection, WeakEntity, Window, actions, div, point, prelude::*, px,
    size,
};
use std::{io, ops::Range, path::{Path, PathBuf}, time::SystemTime};
use text::{Document, Motion};

actions!(
    editor,
    [
        Backspace, Delete, Newline, Tab, Left, Right, Up, Down, LineStart, LineEnd, DocStart,
        DocEnd, PageUp, PageDown, SelectLeft, SelectRight, SelectUp, SelectDown, SelectLineStart,
        SelectLineEnd, SelectDocStart, SelectDocEnd, SelectPageUp, SelectPageDown, SelectAll, Copy,
        Cut, Paste, Undo, Redo, Save, WordLeft, WordRight, SelectWordLeft, SelectWordRight,
        DeleteWordLeft, DeleteWordRight, Outdent, ToggleComment, MoveLineUp, MoveLineDown, DuplicateLineUp,
        DuplicateLineDown, DeleteLine,
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("shift-backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("enter", Newline, context),
        KeyBinding::new("shift-enter", Newline, context),
        KeyBinding::new("tab", Tab, context),
        KeyBinding::new("shift-tab", Outdent, context),
        KeyBinding::new("secondary-/", ToggleComment, context),
        KeyBinding::new("alt-up", MoveLineUp, context),
        KeyBinding::new("alt-down", MoveLineDown, context),
        KeyBinding::new("alt-shift-up", DuplicateLineUp, context),
        KeyBinding::new("alt-shift-down", DuplicateLineDown, context),
        KeyBinding::new("secondary-shift-k", DeleteLine, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("home", LineStart, context),
        KeyBinding::new("end", LineEnd, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new("shift-home", SelectLineStart, context),
        KeyBinding::new("shift-end", SelectLineEnd, context),
        KeyBinding::new("shift-pageup", SelectPageUp, context),
        KeyBinding::new("shift-pagedown", SelectPageDown, context),
        KeyBinding::new("secondary-home", DocStart, context),
        KeyBinding::new("secondary-end", DocEnd, context),
        KeyBinding::new("secondary-shift-home", SelectDocStart, context),
        KeyBinding::new("secondary-shift-end", SelectDocEnd, context),
        KeyBinding::new("secondary-a", SelectAll, context),
        KeyBinding::new("secondary-c", Copy, context),
        KeyBinding::new("secondary-x", Cut, context),
        KeyBinding::new("secondary-v", Paste, context),
        KeyBinding::new("ctrl-insert", Copy, context),
        KeyBinding::new("shift-insert", Paste, context),
        KeyBinding::new("shift-delete", Cut, context),
        KeyBinding::new("secondary-z", Undo, context),
        KeyBinding::new("secondary-shift-z", Redo, context),
        KeyBinding::new("secondary-y", Redo, context),
        KeyBinding::new("secondary-s", Save, context),
    ]);
    // Par mots : Ctrl sur Linux et Windows, Option sur macOS.
    let word = if cfg!(target_os = "macos") { "alt" } else { "ctrl" };
    cx.bind_keys([
        KeyBinding::new(&format!("{word}-left"), WordLeft, context),
        KeyBinding::new(&format!("{word}-right"), WordRight, context),
        KeyBinding::new(&format!("{word}-shift-left"), SelectWordLeft, context),
        KeyBinding::new(&format!("{word}-shift-right"), SelectWordRight, context),
        KeyBinding::new(&format!("{word}-backspace"), DeleteWordLeft, context),
        KeyBinding::new(&format!("{word}-delete"), DeleteWordRight, context),
    ]);
    crate::commands::register(
        cx,
        [
            (Box::new(Save) as Box<dyn gpui::Action>, "Fichier : Enregistrer"),
            (Box::new(Undo), "Édition : Annuler"),
            (Box::new(Redo), "Édition : Rétablir"),
            (Box::new(Cut), "Édition : Couper"),
            (Box::new(Copy), "Édition : Copier"),
            (Box::new(Paste), "Édition : Coller"),
            (Box::new(SelectAll), "Sélection : Tout sélectionner"),
            (Box::new(ToggleComment), "Édition : Commenter ou décommenter les lignes"),
            (Box::new(MoveLineUp), "Édition : Monter les lignes"),
            (Box::new(MoveLineDown), "Édition : Descendre les lignes"),
            (Box::new(DuplicateLineUp), "Édition : Dupliquer les lignes au-dessus"),
            (Box::new(DuplicateLineDown), "Édition : Dupliquer les lignes en dessous"),
            (Box::new(DeleteLine), "Édition : Supprimer les lignes"),
            (Box::new(Outdent), "Édition : Désindenter"),
            (Box::new(DocStart), "Aller : Début du fichier"),
            (Box::new(DocEnd), "Aller : Fin du fichier"),
        ],
    );
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-left", LineStart, context),
        KeyBinding::new("cmd-right", LineEnd, context),
        KeyBinding::new("cmd-up", DocStart, context),
        KeyBinding::new("cmd-down", DocEnd, context),
    ]);
}

pub(crate) enum CloseAnswer {
    Saved,
    Discard,
    Cancel,
}

pub struct Editor {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) doc: Document,
    /// Première ligne visible. En lignes et en f64 : des pixels f32 perdraient
    /// en précision sur les très gros fichiers.
    pub(crate) scroll_line: f64,
    pub(crate) scroll_x: Pixels,
    pub(crate) reveal_cursor: bool,
    pub(crate) layout: Option<Layout>,
    pub latency: Latency,
    font: SharedString,
    title: SharedString,
    path: Option<PathBuf>,
    /// Date du fichier à l'ouverture ou au dernier enregistrement.
    modified: Option<SystemTime>,
    saving: bool,
    message: Option<SharedString>,
    /// Faux pendant un chargement ou après un échec d'ouverture.
    editable: bool,
    selecting: bool,
    pub(crate) highlighter: Option<crate::highlighter::Highlighter>,
    pub(crate) find: Option<crate::find::FindState>,
    /// Ligne et plage à sélectionner dès la fin du chargement.
    pending_select: Option<(usize, Range<usize>)>,
}

impl Editor {
    pub fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            doc: Document::default(),
            scroll_line: 0.,
            scroll_x: px(0.),
            reveal_cursor: false,
            layout: None,
            latency: Latency::default(),
            font: theme::mono_font(cx),
            title: "Sans titre".into(),
            path: None,
            modified: None,
            saving: false,
            message: None,
            editable: true,
            selecting: false,
            highlighter: None,
            find: None,
            pending_select: None,
        };
        if let Some(path) = path {
            this.load(path, cx);
        }
        this
    }

    fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.title = path.display().to_string().into();
        self.message = Some("Chargement…".into());
        self.editable = false;
        self.path = Some(path.clone());
        let open = cx.background_executor().spawn(async move {
            let modified = modified(&path);
            match Document::open(&path) {
                // Chemin inexistant : le fichier sera créé à l'enregistrement.
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((Document::default(), None)),
                result => result.map(|doc| (doc, modified)),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = open.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok((doc, modified)) => {
                        this.doc = doc;
                        this.detect_language(true, cx);
                        this.search(false, cx);
                        this.modified = modified;
                        this.message = None;
                        this.editable = true;
                        if let Some((line, range)) = this.pending_select.take() {
                            this.select_in_line(line, range, cx);
                        }
                    }
                    Err(error) => {
                        this.message = Some(format!("Ouverture impossible : {error}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Sélectionne `range` (octets dans la ligne) sur la ligne `line`, et la
    /// montre ; après le chargement si le fichier n'est pas encore lu.
    pub(crate) fn select_in_line(&mut self, line: usize, range: Range<usize>, cx: &mut Context<Self>) {
        if !self.editable {
            self.pending_select = Some((line, range));
            return;
        }
        let line = line.min(self.doc.line_count() - 1);
        let start = self.doc.line_start(line);
        let end = self.doc.line_end(line);
        let clamp = |offset: usize| (start + offset).min(end);
        self.doc.select(clamp(range.start), clamp(range.end));
        self.reveal_cursor = true;
        cx.notify();
    }

    /// Place le curseur ligne `line`, colonne `column` (en caractères).
    pub(crate) fn go_to(&mut self, line: usize, column: usize, cx: &mut Context<Self>) {
        let line = line.min(self.doc.line_count() - 1);
        let text = self.doc.slice(self.doc.line_start(line)..self.doc.line_end(line));
        let byte = text.char_indices().nth(column).map_or(text.len(), |(i, _)| i);
        self.select_in_line(line, byte..byte, cx);
    }

    pub fn is_ready(&self) -> bool {
        self.editable
    }

    pub fn scroll_by(&mut self, lines: f64, cx: &mut Context<Self>) {
        self.scroll_line = (self.scroll_line + lines).clamp(0., (self.doc.line_count() - 1) as f64);
        cx.notify();
    }

    pub(crate) fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        self.latency.input();
        self.message = None;
        self.doc.replace(range, text);
        self.text_changed(cx);
        self.reveal_cursor = true;
        cx.notify();
    }

    /// Une opération sur le document qui fixe elle-même la sélection.
    fn edit_with(&mut self, change: impl FnOnce(&mut Document), cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        self.latency.input();
        self.message = None;
        change(&mut self.doc);
        self.text_changed(cx);
        self.reveal_cursor = true;
        cx.notify();
    }

    fn tab(&mut self, cx: &mut Context<Self>) {
        let (first, last) = self.doc.selected_lines();
        if first != last {
            self.edit_with(Document::indent_lines, cx);
        } else {
            self.insert(text::lines::INDENT, cx);
        }
    }

    fn toggle_comment(&mut self, cx: &mut Context<Self>) {
        let Some(prefix) = self.highlighter.as_ref().map(|h| h.language.line_comment()) else { return };
        self.edit_with(|doc| doc.toggle_comment(prefix), cx);
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit(self.doc.selection(), text, cx);
    }

    fn go(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        self.doc.move_cursor(motion, extend);
        self.reveal_cursor = true;
        cx.notify();
    }

    fn page(&self) -> isize {
        let rows = self.layout.as_ref().map_or(1., |l| l.bounds.size.height / theme::LINE_HEIGHT);
        (rows as isize - 1).max(1)
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if self.doc.undo() {
            self.text_changed(cx);
            self.reveal_cursor = true;
            cx.notify();
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if self.doc.redo() {
            self.text_changed(cx);
            self.reveal_cursor = true;
            cx.notify();
        }
    }

    /// Renvoie vrai si le fichier a bien été écrit.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if self.saving || !self.editable {
            return Task::ready(false);
        }
        self.saving = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = Self::write_file(&this, cx).await;
            let saved = matches!(result, Ok(true));
            this.update(cx, |this, cx| {
                this.saving = false;
                this.message = match result {
                    Ok(_) => None,
                    Err(error) => Some(format!("Échec de l'enregistrement : {error}").into()),
                };
                cx.notify();
            })
            .ok();
            saved
        })
    }

    async fn write_file(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) -> Result<bool, String> {
        fn text(error: impl std::fmt::Display) -> String {
            error.to_string()
        }
        let (path, expected) =
            this.read_with(cx, |this, _| (this.path.clone(), this.modified)).map_err(text)?;
        let path = match path {
            Some(path) => {
                let check = path.clone();
                let actual =
                    cx.background_executor().spawn(async move { modified(&check) }).await;
                if actual != expected {
                    let answer = cx.update(|window, cx| {
                        window.prompt(
                            PromptLevel::Warning,
                            "Le fichier a changé sur le disque",
                            Some("L'enregistrer remplacera ces changements."),
                            &[
                                PromptButton::Cancel("Annuler".into()),
                                PromptButton::Other("Remplacer".into()),
                            ],
                            cx,
                        )
                    });
                    if answer.map_err(text)?.await != Ok(1) {
                        return Ok(false);
                    }
                }
                path
            }
            None => {
                let dir = std::env::current_dir().map_err(text)?;
                let answer = cx.update(|_, cx| cx.prompt_for_new_path(&dir, None)).map_err(text)?;
                match answer.await.map_err(text)?.map_err(text)? {
                    Some(path) => path,
                    None => return Ok(false),
                }
            }
        };

        let snapshot = this.read_with(cx, |this, _| this.doc.snapshot()).map_err(text)?;
        let target = path.clone();
        let (snapshot, result) = cx
            .background_executor()
            .spawn(async move {
                let result = snapshot.write(&target).map(|()| modified(&target));
                (snapshot, result)
            })
            .await;
        let modified = result.map_err(text)?;
        this.update(cx, |this, cx| {
            this.doc.mark_saved(&snapshot);
            this.modified = modified;
            this.title = path.display().to_string().into();
            this.path = Some(path);
            // « Enregistrer sous » a pu changer l'extension.
            this.detect_language(false, cx);
        })
        .map_err(text)?;
        Ok(true)
    }

    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.doc.is_dirty()
    }

    /// Document sans nom, jamais modifié.
    pub(crate) fn is_blank(&self) -> bool {
        self.path.is_none() && self.doc.is_empty() && !self.doc.is_dirty() && !self.saving
    }

    /// Demande quoi faire des modifications.
    pub(crate) fn confirm_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<CloseAnswer> {
        let answer = window.prompt(
            PromptLevel::Warning,
            "Enregistrer les modifications ?",
            Some(&self.title),
            &[
                PromptButton::Ok("Enregistrer".into()),
                PromptButton::Other("Ne pas enregistrer".into()),
                PromptButton::Cancel("Annuler".into()),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| match answer.await {
            Ok(0) => match this.update_in(cx, |this, window, cx| this.save(window, cx)) {
                Ok(task) => {
                    if task.await { CloseAnswer::Saved } else { CloseAnswer::Cancel }
                }
                Err(_) => CloseAnswer::Cancel,
            },
            Ok(1) => CloseAnswer::Discard,
            _ => CloseAnswer::Cancel,
        })
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.doc.selection();
        if range.is_empty() {
            range.start = self.doc.previous_boundary(range.start);
        }
        self.edit(range, "", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.doc.selection();
        if range.is_empty() {
            range.end = self.doc.next_boundary(range.end);
        }
        self.edit(range, "", cx);
    }

    fn delete_word(&mut self, forward: bool, cx: &mut Context<Self>) {
        let mut range = self.doc.selection();
        if range.is_empty() {
            if forward {
                range.end = self.doc.word_right(range.end);
            } else {
                range.start = self.doc.word_left(range.start);
            }
        }
        self.edit(range, "", cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.doc.select(0, self.doc.len());
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selection = self.doc.selection();
        if !selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.doc.slice(selection)));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.doc.selection().is_empty() {
            self.copy(&Copy, window, cx);
            self.insert("", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&self.doc.normalize(&text), cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        let Some(offset) = self.offset_at(event.position) else { return };
        match event.click_count {
            // Double clic : le mot ; triple : la ligne, saut de ligne compris.
            2 => {
                let word = self.doc.word_range(offset);
                self.doc.select(word.start, word.end);
            }
            3.. => {
                let line = self.doc.line_of(offset);
                let end = if line + 1 < self.doc.line_count() { self.doc.line_start(line + 1) } else { self.doc.len() };
                self.doc.select(self.doc.line_start(line), end);
            }
            _ => {
                self.selecting = true;
                self.doc.place_cursor(offset, event.modifiers.shift);
            }
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && let Some(offset) = self.offset_at(event.position) {
            self.doc.place_cursor(offset, true);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(theme::LINE_HEIGHT);
        self.scroll_x = (self.scroll_x - delta.x).max(px(0.));
        self.scroll_by(-f64::from(delta.y / theme::LINE_HEIGHT), cx);
    }

    fn offset_at(&self, position: Point<Pixels>) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        let row = layout.rows.iter().rev().find(|r| r.y <= position.y).or(layout.rows.first())?;
        let display = row.shaped.closest_index_for_x(position.x - layout.text_x);
        // Le document a pu changer depuis le dernier dessin.
        Some((row.start + row.display.to_source(display)).min(self.doc.len()))
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.doc.from_utf16(range.start)..self.doc.from_utf16(range.end);
        adjusted.replace(self.doc.to_utf16(range.start)..self.doc.to_utf16(range.end));
        Some(self.doc.slice(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.doc.selection();
        Some(UTF16Selection {
            range: self.doc.to_utf16(range.start)..self.doc.to_utf16(range.end),
            reversed: self.doc.selection_reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let range = self.doc.marked.clone()?;
        Some(self.doc.to_utf16(range.start)..self.doc.to_utf16(range.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.doc.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.input_range(range);
        self.edit(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editable {
            return;
        }
        let range = self.input_range(range);
        let start = range.start;
        self.edit(range, text, cx);
        if !text.is_empty() {
            self.doc.marked = Some(start..start + text.len());
        }
        // La sélection reçue est relative au texte inséré, en UTF-16.
        if let Some(selected) = selected {
            let base = self.doc.to_utf16(start);
            let anchor = self.doc.from_utf16(base + selected.start);
            let head = self.doc.from_utf16(base + selected.end);
            self.doc.select(anchor, head);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let offset = self.doc.from_utf16(range.start);
        let row = layout.rows.iter().rev().find(|r| r.start <= offset)?;
        let x = row.shaped.x_for_index(row.display.to_display(offset - row.start));
        Some(Bounds::new(point(layout.text_x + x, row.y), size(px(1.), theme::LINE_HEIGHT)))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.doc.to_utf16(self.offset_at(point)?))
    }
}

impl Editor {
    fn input_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.doc.from_utf16(r.start)..self.doc.from_utf16(r.end))
            .or_else(|| self.doc.marked.clone())
            .unwrap_or_else(|| self.doc.selection())
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.latency.render_start();
        let line = self.doc.line_of(self.doc.head());
        let status = self.message.clone().unwrap_or_else(|| {
            let text = self.doc.slice(self.doc.line_start(line)..self.doc.head());
            let column = text.chars().count() + 1;
            let language = self.highlighter.as_ref().map_or("Texte", |h| h.language.name());
            format!("{language} · {} lignes · {}:{}", self.doc.line_count(), line + 1, column).into()
        });

        macro_rules! motions {
            ($root:expr, $($action:ident => $motion:expr, $extend:literal;)*) => {
                $root$(.on_action(cx.listener(|this, _: &$action, _, cx| {
                    let motion = $motion(&*this);
                    this.go(motion, $extend, cx)
                })))*
            };
        }
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .key_context("Editor")
            .track_focus(&self.focus_handle)
            .bg(theme::background())
            .text_color(theme::text())
            .font_family(self.font.clone())
            .text_size(theme::FONT_SIZE)
            .line_height(theme::LINE_HEIGHT)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(|this, _: &Newline, _, cx| this.edit_with(Document::newline_and_indent, cx)))
            .on_action(cx.listener(|this, _: &Tab, _, cx| this.tab(cx)))
            .on_action(cx.listener(|this, _: &Outdent, _, cx| this.edit_with(Document::outdent_lines, cx)))
            .on_action(cx.listener(|this, _: &ToggleComment, _, cx| this.toggle_comment(cx)))
            .on_action(cx.listener(|this, _: &MoveLineUp, _, cx| this.edit_with(|d| d.move_lines(false), cx)))
            .on_action(cx.listener(|this, _: &MoveLineDown, _, cx| this.edit_with(|d| d.move_lines(true), cx)))
            .on_action(cx.listener(|this, _: &DuplicateLineUp, _, cx| this.edit_with(|d| d.duplicate_lines(false), cx)))
            .on_action(cx.listener(|this, _: &DuplicateLineDown, _, cx| {
                this.edit_with(|d| d.duplicate_lines(true), cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteLine, _, cx| this.edit_with(Document::delete_lines, cx)))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, _, cx| this.delete_word(false, cx)))
            .on_action(cx.listener(|this, _: &DeleteWordRight, _, cx| this.delete_word(true, cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx).detach()))
            .on_action(cx.listener(Self::open_find))
            .on_action(cx.listener(Self::close_find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::open_replace))
            .on_action(cx.listener(Self::replace_next))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::switch_field))
            .on_action(cx.listener(|this, _: &ToggleCaseSensitive, _, cx| {
                this.toggle_find_option(|o| o.case_sensitive ^= true, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleWholeWord, _, cx| {
                this.toggle_find_option(|o| o.whole_word ^= true, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleRegex, _, cx| this.toggle_find_option(|o| o.regex ^= true, cx)));
        motions!(root,
            Left => |_: &Self| Motion::Left, false;
            Right => |_: &Self| Motion::Right, false;
            WordLeft => |_: &Self| Motion::WordLeft, false;
            WordRight => |_: &Self| Motion::WordRight, false;
            SelectWordLeft => |_: &Self| Motion::WordLeft, true;
            SelectWordRight => |_: &Self| Motion::WordRight, true;
            Up => |_: &Self| Motion::Vertical(-1), false;
            Down => |_: &Self| Motion::Vertical(1), false;
            LineStart => |_: &Self| Motion::LineStart, false;
            LineEnd => |_: &Self| Motion::LineEnd, false;
            DocStart => |_: &Self| Motion::Start, false;
            DocEnd => |_: &Self| Motion::End, false;
            PageUp => |this: &Self| Motion::Vertical(-this.page()), false;
            PageDown => |this: &Self| Motion::Vertical(this.page()), false;
            SelectLeft => |_: &Self| Motion::Left, true;
            SelectRight => |_: &Self| Motion::Right, true;
            SelectUp => |_: &Self| Motion::Vertical(-1), true;
            SelectDown => |_: &Self| Motion::Vertical(1), true;
            SelectLineStart => |_: &Self| Motion::LineStart, true;
            SelectLineEnd => |_: &Self| Motion::LineEnd, true;
            SelectDocStart => |_: &Self| Motion::Start, true;
            SelectDocEnd => |_: &Self| Motion::End, true;
            SelectPageUp => |this: &Self| Motion::Vertical(-this.page()), true;
            SelectPageDown => |this: &Self| Motion::Vertical(this.page()), true;
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    div()
                        .size_full()
                        .cursor(CursorStyle::IBeam)
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                        .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
                        .on_mouse_move(cx.listener(Self::mouse_move))
                        .on_scroll_wheel(cx.listener(Self::wheel))
                        .child(EditorElement { editor: cx.entity() }),
                )
                .children(self.render_find_bar(cx)),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .px_3()
                .py_1()
                .bg(theme::status())
                .text_color(theme::muted())
                .text_size(px(12.))
                .line_height(px(18.))
                .gap_3()
                .child(div().min_w_0().truncate().child(if self.doc.is_dirty() {
                    SharedString::from(format!("● {}", self.title))
                } else {
                    self.title.clone()
                }))
                .child(div().flex_none().child(status)),
        )
    }
}
