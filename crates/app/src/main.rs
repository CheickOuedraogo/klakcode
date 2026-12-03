#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;

use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds,
    WindowOptions, actions, px, size,
};
use std::{path::PathBuf, time::Instant};
use ui::Workspace;

actions!(app, [Quit]);

fn main() {
    let started = Instant::now();
    gpui::startup_trace("main");
    let mut bench = false;
    let mut paths = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--bench" {
            bench = true;
        } else {
            paths.push(PathBuf::from(arg));
        }
    }

    Application::new().run(move |cx: &mut App| {
        ui::bind_keys(cx);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        ui::prompt::install(cx);
        cx.bind_keys([KeyBinding::new("secondary-q", Quit, None)]);
        ui::register_commands(cx, [(Box::new(Quit) as Box<dyn gpui::Action>, "Fichier : Quitter")]);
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
            let workspace = cx.new(|cx| Workspace::new(paths, window, cx));
            let closing = workspace.clone();
            window.on_window_should_close(cx, move |window, cx| {
                closing.update(cx, |workspace, cx| workspace.request_close(window, cx))
            });
            workspace
        });
        match opened {
            Ok(window) => {
                cx.activate(true);
                // Différé : l'action arrive pendant une mise à jour de la fenêtre.
                cx.on_action(move |_: &Quit, cx| {
                    cx.defer(move |cx| {
                        window
                            .update(cx, |workspace, window, cx| {
                                if workspace.request_close(window, cx) {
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
