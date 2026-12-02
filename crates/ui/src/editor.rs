use crate::{
    element::{EditorElement, Layout},
    latency::Latency,
    theme,
};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollWheelEvent, SharedString, UTF16Selection, Window, actions, div, point, prelude::*, px,
    size,
};
use std::{ops::Range, path::PathBuf};
use text::{Document, Motion};

actions!(
    editor,
    [
        Backspace, Delete, Newline, Tab, Left, Right, Up, Down, LineStart, LineEnd, DocStart,
        DocEnd, PageUp, PageDown, SelectLeft, SelectRight, SelectUp, SelectDown, SelectLineStart,
        SelectLineEnd, SelectDocStart, SelectDocEnd, SelectPageUp, SelectPageDown, SelectAll, Copy,
        Cut, Paste,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some("Editor");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("shift-backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("enter", Newline, context),
        KeyBinding::new("shift-enter", Newline, context),
        KeyBinding::new("tab", Tab, context),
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
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-left", LineStart, context),
        KeyBinding::new("cmd-right", LineEnd, context),
        KeyBinding::new("cmd-up", DocStart, context),
        KeyBinding::new("cmd-down", DocEnd, context),
    ]);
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
    message: Option<SharedString>,
    /// Faux pendant un chargement ou après un échec d'ouverture.
    editable: bool,
    selecting: bool,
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
            message: None,
            editable: true,
            selecting: false,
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
        let open = cx.background_executor().spawn(async move { Document::open(&path) });
        cx.spawn(async move |this, cx| {
            let result = open.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(doc) => {
                        this.doc = doc;
                        this.message = None;
                        this.editable = true;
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

    pub fn is_ready(&self) -> bool {
        self.editable
    }

    pub fn scroll_by(&mut self, lines: f64, cx: &mut Context<Self>) {
        self.scroll_line = (self.scroll_line + lines).clamp(0., (self.doc.line_count() - 1) as f64);
        cx.notify();
    }

    fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if !self.editable {
            return;
        }
        self.latency.input();
        self.doc.replace(range, text);
        self.reveal_cursor = true;
        cx.notify();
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
            self.insert(&text, cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        if let Some(offset) = self.offset_at(event.position) {
            self.selecting = true;
            self.doc.place_cursor(offset, event.modifiers.shift);
            cx.notify();
        }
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
            format!("{} lignes · {}:{}", self.doc.line_count(), line + 1, column).into()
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
            .on_action(cx.listener(|this, _: &Newline, _, cx| this.insert("\n", cx)))
            .on_action(cx.listener(|this, _: &Tab, _, cx| this.insert("    ", cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste));
        motions!(root,
            Left => |_: &Self| Motion::Left, false;
            Right => |_: &Self| Motion::Right, false;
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
                .flex_1()
                .min_h_0()
                .w_full()
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
                .on_mouse_move(cx.listener(Self::mouse_move))
                .on_scroll_wheel(cx.listener(Self::wheel))
                .child(EditorElement { editor: cx.entity() }),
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
                .child(self.title.clone())
                .child(status),
        )
    }
}
