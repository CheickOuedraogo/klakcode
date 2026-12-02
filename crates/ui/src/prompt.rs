//! Boîte de dialogue pour Linux ; macOS et Windows ont la leur.

use crate::theme;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, PromptButton,
    PromptResponse, SharedString, Window, div, prelude::*, px,
};

pub fn install(cx: &mut App) {
    cx.set_prompt_builder(|_, message, detail, buttons, handle, window, cx| {
        let view = cx.new(|cx| Prompt {
            message: message.to_owned().into(),
            detail: detail.map(|detail| detail.to_owned().into()),
            buttons: buttons.to_vec(),
            selected: 0,
            focus: cx.focus_handle(),
        });
        handle.with_view(view, window, cx)
    });
}

struct Prompt {
    message: SharedString,
    detail: Option<SharedString>,
    buttons: Vec<PromptButton>,
    selected: usize,
    focus: FocusHandle,
}

impl Prompt {
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.buttons.len();
        let step = match event.keystroke.key.as_str() {
            "enter" => return cx.emit(PromptResponse(self.selected)),
            "escape" => {
                let cancel =
                    self.buttons.iter().position(|b| matches!(b, PromptButton::Cancel(_)));
                if let Some(cancel) = cancel {
                    cx.emit(PromptResponse(cancel));
                }
                return;
            }
            "tab" if event.keystroke.modifiers.shift => count - 1,
            "left" | "up" => count - 1,
            "tab" | "right" | "down" => 1,
            _ => return,
        };
        self.selected = (self.selected + step) % count;
        cx.notify();
    }
}

impl EventEmitter<PromptResponse> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let buttons = self.buttons.iter().enumerate().map(|(ix, button)| {
            div()
                .id(ix)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(if ix == self.selected { theme::accent() } else { theme::current_line() })
                .cursor_pointer()
                .child(button.label().clone())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(ix))))
        });
        let panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(440.))
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(theme::muted())
            .bg(theme::status())
            .child(self.message.clone())
            .children(self.detail.clone().map(|detail| {
                div().w_full().text_color(theme::muted()).child(detail)
            }))
            .child(div().flex().flex_wrap().justify_end().gap_2().children(buttons));
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .text_color(theme::text())
            .text_size(px(14.))
            .occlude()
            .child(panel)
    }
}
