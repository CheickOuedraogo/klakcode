//! `--bench` : frappe et défilement simulés, puis rapport sur stdout.
//! Les touches partent de l'app : le trajet clavier → compositeur n'est pas mesuré.

use gpui::{App, Keystroke, WindowHandle};
use std::time::{Duration, Instant};
use ui::{Workspace, latency::summary};

const KEYS: usize = 300;
const SCROLLS: usize = 300;

fn memory_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

pub fn run(window: WindowHandle<Workspace>, started: Instant, cx: &mut App) {
    window
        .update(cx, |_, window, _| {
            // Appelé au signal d'image qui suit le premier dessin.
            window.on_next_frame(move |_, _| {
                println!("Démarrage → première image : {} ms", started.elapsed().as_millis());
            });
        })
        .ok();
    let Ok(editor) = window.read_with(cx, |workspace, _| workspace.active_editor().clone()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let pause = |cx: &gpui::AsyncApp, ms| {
            cx.background_executor().timer(Duration::from_millis(ms))
        };
        while !editor.read_with(cx, |editor, _| editor.is_ready()).unwrap_or(true) {
            pause(cx, 5).await;
        }
        println!("Démarrage → document prêt : {} ms", started.elapsed().as_millis());
        pause(cx, 1500).await;
        println!("Mémoire au repos : {:?} Mo", memory_mb());

        editor.update(cx, |editor, _| editor.latency.reset()).ok();
        let any = gpui::AnyWindowHandle::from(window);
        for i in 0..KEYS {
            let key = if i % 40 == 39 { "enter" } else { "a" };
            any.update(cx, |_, window, cx| {
                window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            })
            .ok();
            // Intervalle sans rapport avec 16,7 ms pour varier la phase.
            pause(cx, 37).await;
        }
        editor
            .update(cx, |editor, _| {
                println!("Frappe → dessin terminé : {}", summary(&editor.latency.to_paint));
                println!("Frappe → image suivante : {}", summary(&editor.latency.to_next_frame));
                println!("CPU par image (frappe)  : {}", summary(&editor.latency.draw));
                editor.latency.reset();
            })
            .ok();

        for _ in 0..SCROLLS {
            editor.update(cx, |editor, cx| editor.scroll_by(7.3, cx)).ok();
            pause(cx, 16).await;
        }
        editor
            .update(cx, |editor, _| {
                println!("CPU par image (défil.)  : {}", summary(&editor.latency.draw));
            })
            .ok();
        println!("Mémoire finale : {:?} Mo", memory_mb());
        cx.update(|cx| cx.quit()).ok();
    })
    .detach();
}
