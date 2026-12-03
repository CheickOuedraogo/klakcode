//! Champ de saisie d'une ligne, sur le même `Document` que l'éditeur : accents
//! composés et IME compris.

use crate::{
    editor::{
        Backspace, Copy, Cut, Delete, DeleteWordLeft, DeleteWordRight, Left, LineEnd, LineStart, Paste,
        Redo, Right, SelectAll, SelectLeft, SelectLineEnd, SelectLineStart, SelectRight, SelectWordLeft,
        SelectWordRight, Undo, WordLeft, WordRight,
    },
    theme,
};
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels, Point, ShapedLine, SharedString,
    TextRun, UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::ops::Range;
use text::{Document, Motion};

pub(crate) fn bind_keys(cx: &mut App) {
    let context = Some("TextInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("shift-backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("home", LineStart, context),
        KeyBinding::new("end", LineEnd, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("shift-home", SelectLineStart, context),
        KeyBinding::new("shift-end", SelectLineEnd, context),
        KeyBinding::new("secondary-a", SelectAll, context),
        KeyBinding::new("secondary-c", Copy, context),
        KeyBinding::new("secondary-x", Cut, context),
        KeyBinding::new("secondary-v", Paste, context),
        KeyBinding::new("ctrl-insert", Copy, context),
        KeyBinding::new("shift-insert", Paste, context),
        KeyBinding::new("shift-delete", Cut, context),
        KeyBinding::new("secondary-z", Undo, context),
        KeyBinding::new("secondary-shift-z", Redo, context),
    ]);
    let word = if cfg!(target_os = "macos") { "alt" } else { "ctrl" };
    cx.bind_keys([
        KeyBinding::new(&format!("{word}-left"), WordLeft, context),
        KeyBinding::new(&format!("{word}-right"), WordRight, context),
        KeyBinding::new(&format!("{word}-shift-left"), SelectWordLeft, context),
        KeyBinding::new(&format!("{word}-shift-right"), SelectWordRight, context),
        KeyBinding::new(&format!("{word}-backspace"), DeleteWordLeft, context),
        KeyBinding::new(&format!("{word}-delete"), DeleteWordRight, context),
    ]);
}

pub(crate) enum InputEvent {
    Changed,
}

pub(crate) struct TextInput {
    focus_handle: FocusHandle,
    doc: Document,
    placeholder: SharedString,
    /// Dernière ligne dessinée, pour l'IME.
    layout: Option<(ShapedLine, Bounds<Pixels>, Pixels)>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            doc: Document::default(),
            placeholder: placeholder.into(),
            layout: None,
        }
    }

    pub fn text(&self) -> String {
        self.doc.slice(0..self.doc.len())
    }

    /// Remplace tout le texte, curseur à la fin.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.doc = Document::from_text(text);
        self.doc.move_cursor(Motion::End, false);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.doc.select(0, self.doc.len());
        cx.notify();
    }

    fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        // Une seule ligne : un retour à la ligne collé devient une espace.
        let text = text.replace(['\r', '\n'], " ");
        if range.is_empty() && text.is_empty() {
            return;
        }
        self.doc.replace(range, &text);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn go(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        self.doc.move_cursor(motion, extend);
        cx.notify();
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

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let selection = self.doc.selection();
        if !selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.doc.slice(selection)));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.doc.selection().is_empty() {
            self.copy(&Copy, window, cx);
            self.edit(self.doc.selection(), "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.edit(self.doc.selection(), &text, cx);
        }
    }

    fn input_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|r| self.doc.from_utf16(r.start)..self.doc.from_utf16(r.end))
            .or_else(|| self.doc.marked.clone())
            .unwrap_or_else(|| self.doc.selection())
    }
}

impl EntityInputHandler for TextInput {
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
        // Tab tapée sans raccourci : pas une tabulation dans un champ d'une ligne.
        if text == "\t" {
            return;
        }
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
        let range = self.input_range(range);
        let start = range.start;
        self.edit(range, text, cx);
        if !text.is_empty() {
            self.doc.marked = Some(start..start + text.len());
        }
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
        let (line, bounds, shift) = self.layout.as_ref()?;
        let x = line.x_for_index(self.doc.from_utf16(range.start));
        Some(Bounds::new(point(bounds.left() + x - *shift, bounds.top()), size(px(1.), bounds.size.height)))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, bounds, shift) = self.layout.as_ref()?;
        let index = line.closest_index_for_x(point.x - bounds.left() + *shift);
        Some(self.doc.to_utf16(index))
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focused = self.focus_handle.is_focused(window);
        let text = self.text();
        let selection = self.doc.selection();
        let head = self.doc.head();
        let marked = self.doc.marked.clone();
        let placeholder = self.placeholder.clone();
        div()
            .key_context("TextInput")
            .track_focus(&self.focus_handle)
            .w_full()
            .h(px(22.))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(|this, _: &Left, _, cx| this.go(Motion::Left, false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.go(Motion::Right, false, cx)))
            .on_action(cx.listener(|this, _: &LineStart, _, cx| this.go(Motion::LineStart, false, cx)))
            .on_action(cx.listener(|this, _: &LineEnd, _, cx| this.go(Motion::LineEnd, false, cx)))
            .on_action(cx.listener(|this, _: &WordLeft, _, cx| this.go(Motion::WordLeft, false, cx)))
            .on_action(cx.listener(|this, _: &WordRight, _, cx| this.go(Motion::WordRight, false, cx)))
            .on_action(cx.listener(|this, _: &SelectWordLeft, _, cx| this.go(Motion::WordLeft, true, cx)))
            .on_action(cx.listener(|this, _: &SelectWordRight, _, cx| this.go(Motion::WordRight, true, cx)))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, _, cx| {
                let mut range = this.doc.selection();
                if range.is_empty() {
                    range.start = this.doc.word_left(range.start);
                }
                this.edit(range, "", cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWordRight, _, cx| {
                let mut range = this.doc.selection();
                if range.is_empty() {
                    range.end = this.doc.word_right(range.end);
                }
                this.edit(range, "", cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.go(Motion::Left, true, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.go(Motion::Right, true, cx)))
            .on_action(cx.listener(|this, _: &SelectLineStart, _, cx| this.go(Motion::LineStart, true, cx)))
            .on_action(cx.listener(|this, _: &SelectLineEnd, _, cx| this.go(Motion::LineEnd, true, cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                if this.doc.undo() {
                    cx.emit(InputEvent::Changed);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                if this.doc.redo() {
                    cx.emit(InputEvent::Changed);
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |_, window, _| {
                        let style = window.text_style();
                        let font_size = style.font_size.to_pixels(window.rem_size());
                        let empty = text.is_empty();
                        let (shown, color) = if empty {
                            (placeholder.clone(), theme::muted())
                        } else {
                            (SharedString::from(text.clone()), theme::text())
                        };
                        let mut runs = vec![TextRun {
                            len: shown.len(),
                            font: style.font(),
                            color: color.into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }];
                        // Composition en cours : soulignée.
                        if let Some(marked) = marked.clone().filter(|m| !empty && !m.is_empty()) {
                            let base = runs[0].clone();
                            let underline = Some(gpui::UnderlineStyle {
                                thickness: px(1.),
                                color: Some(theme::text().into()),
                                wavy: false,
                            });
                            runs = [
                                (0..marked.start, None),
                                (marked.clone(), underline),
                                (marked.end..shown.len(), None),
                            ]
                            .into_iter()
                            .filter(|(range, _)| !range.is_empty())
                            .map(|(range, underline)| TextRun { len: range.len(), underline, ..base.clone() })
                            .collect();
                        }
                        let line = window.text_system().shape_line(shown, font_size, &runs, None);
                        (line, empty)
                    },
                    move |bounds, (line, empty), window, cx| {
                        let index = |offset: usize| if empty { 0 } else { offset };
                        let cursor_x = line.x_for_index(index(head));
                        // Le curseur reste visible si le texte déborde.
                        let shift = (cursor_x - bounds.size.width + px(2.)).max(px(0.));
                        let origin = point(bounds.left() - shift, bounds.top());
                        if !empty && !selection.is_empty() {
                            let start = line.x_for_index(selection.start);
                            let end = line.x_for_index(selection.end);
                            window.paint_quad(fill(
                                Bounds::new(point(origin.x + start, bounds.top()), size(end - start, bounds.size.height)),
                                theme::selection(),
                            ));
                        }
                        line.paint(origin, bounds.size.height, window, cx).ok();
                        if focused {
                            window.paint_quad(fill(
                                Bounds::new(point(origin.x + cursor_x, bounds.top() + px(3.)), size(px(2.), bounds.size.height - px(6.))),
                                theme::cursor(),
                            ));
                        }
                        let focus = entity.read(cx).focus_handle.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                        entity.update(cx, |input, _| input.layout = Some((line, bounds, shift)));
                    },
                )
                .size_full(),
            )
    }
}
