//! Surveille les dossiers affichés, un par un et sans descendre : un arbre ouvert
//! sur un gros projet ne coûte qu'une surveillance par dossier visible.

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub struct DirWatcher {
    /// Absent si le système refuse de surveiller : l'arbre reste juste figé.
    inner: Option<RecommendedWatcher>,
    watched: HashSet<PathBuf>,
}

impl DirWatcher {
    /// `changed` reçoit le dossier dont le contenu a changé, depuis un autre fil.
    pub fn new(changed: impl Fn(PathBuf) + Send + 'static) -> Self {
        let inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else { return };
            if !changes_listing(&event.kind) {
                return;
            }
            for path in event.paths {
                // Le dossier parent liste l'entrée ; l'entrée elle-même peut être
                // un dossier surveillé qui vient de disparaître.
                if let Some(parent) = path.parent() {
                    changed(parent.to_owned());
                }
                changed(path);
            }
        })
        .ok();
        Self { inner, watched: HashSet::new() }
    }

    /// Surveille exactement ces dossiers.
    pub fn set(&mut self, dirs: &[PathBuf]) {
        let Some(inner) = &mut self.inner else { return };
        let wanted: HashSet<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        self.watched.retain(|dir| {
            let keep = wanted.contains(dir.as_path());
            if !keep {
                let _ = inner.unwatch(dir);
            }
            keep
        });
        for dir in wanted {
            if !self.watched.contains(dir) && inner.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.watched.insert(dir.to_owned());
            }
        }
    }
}

/// Création, suppression ou renommage ; pas une écriture dans un fichier.
fn changes_listing(kind: &EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Any | EventKind::Other => true,
        EventKind::Modify(ModifyKind::Name(_) | ModifyKind::Any) => true,
        EventKind::Modify(_) | EventKind::Access(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc, time::Duration};

    #[test]
    fn reports_created_and_removed_entries() {
        let base = std::env::temp_dir().join(format!("klakcode-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("sub")).unwrap();
        let base = base.canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watcher = DirWatcher::new(move |dir| tx.send(dir).unwrap());
        watcher.set(&[base.clone()]);

        let wait_for = |dir: &Path| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
                if rx.recv_timeout(left).is_ok_and(|got| got == dir) {
                    return true;
                }
            }
            false
        };
        fs::write(base.join("a.txt"), "x").unwrap();
        assert!(wait_for(&base), "création non vue");
        fs::rename(base.join("a.txt"), base.join("b.txt")).unwrap();
        assert!(wait_for(&base), "renommage non vu");

        // Plus surveillé : plus rien. Sous macOS, FSEvents livre en retard des
        // événements antérieurs : on ne vérifie que sous Linux.
        if !cfg!(target_os = "linux") {
            drop(watcher);
            fs::remove_dir_all(&base).unwrap();
            return;
        }
        watcher.set(&[]);
        while rx.try_recv().is_ok() {}
        fs::write(base.join("c.txt"), "x").unwrap();
        let late = rx.recv_timeout(Duration::from_millis(300));
        fs::remove_dir_all(&base).unwrap();
        assert!(late.is_err(), "événement après l'arrêt : {late:?}");
    }
}
