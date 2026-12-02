#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;

use gpui::{
    App, AppContext, Application, Bounds, Focusable, KeyBinding, TitlebarOptions, WindowBounds,
    WindowOptions, actions, px, size,
};
use std::{path::PathBuf, time::Instant};
use ui::Editor;

actions!(app, [Quit]);

fn main() {
    let started = Instant::now();
    let mut bench = false;
    let mut path = None;
    for arg in std::env::args_os().skip(1) {
        if arg == "--bench" {
            bench = true;
        } else {
            path = Some(PathBuf::from(arg));
        }
    }

    Application::new().run(move |cx: &mut App| {
        ui::bind_keys(cx);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        ui::prompt::install(cx);
        cx.bind_keys([KeyBinding::new("secondary-q", Quit, None)]);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1100.), px(720.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("KlakCode".into()),
                ..Default::default()
            }),
            app_id: Some("klakcode".into()),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let editor = cx.new(|cx| Editor::new(path, cx));
            window.focus(&editor.focus_handle(cx));
            let closing = editor.clone();
            window.on_window_should_close(cx, move |window, cx| {
                closing.update(cx, |editor, cx| editor.request_close(window, cx))
            });
            editor
        });
        match opened {
            Ok(window) => {
                cx.activate(true);
                // Différé : l'action arrive pendant une mise à jour de la fenêtre.
                cx.on_action(move |_: &Quit, cx| {
                    cx.defer(move |cx| {
                        window
                            .update(cx, |editor, window, cx| {
                                if editor.request_close(window, cx) {
                                    window.remove_window();
                                }
                            })
                            .ok();
                    })
                });
                if bench {
                    bench::run(window, started, cx);
                }
            }
            Err(error) => {
                eprintln!("Impossible d'ouvrir la fenêtre : {error:#}");
                cx.quit();
            }
        }
    });
}
