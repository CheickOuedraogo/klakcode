//! Liste des fichiers d'un projet pour l'ouverture rapide.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// Au-delà, la liste est tronquée : un dossier personnel ouvert par erreur ne
/// doit pas remplir la mémoire.
pub const MAX_FILES: usize = 200_000;

/// Chemins relatifs à `root`, avec « / » partout, triés. Respecte `.gitignore`
/// (même hors d'un dépôt git), inclut les fichiers cachés, saute `.git`.
pub fn list_files(root: &Path) -> Vec<Arc<str>> {
    let found = Mutex::new(Vec::new());
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| !crate::HIDDEN.contains(&entry.file_name().to_string_lossy().as_ref()))
        .build_parallel()
        .run(|| {
            Box::new(|entry| {
                let Ok(entry) = entry else { return ignore::WalkState::Continue };
                if !entry.file_type().is_some_and(|kind| kind.is_file() || kind.is_symlink()) {
                    return ignore::WalkState::Continue;
                }
                let Ok(relative) = entry.path().strip_prefix(root) else {
                    return ignore::WalkState::Continue;
                };
                let mut found = found.lock().unwrap();
                if found.len() >= MAX_FILES {
                    return ignore::WalkState::Quit;
                }
                found.push(relative.to_string_lossy().replace('\\', "/").into());
                ignore::WalkState::Continue
            })
        });
    let mut found = found.into_inner().unwrap();
    found.sort_unstable();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn respects_gitignore_and_skips_git() {
        let base = std::env::temp_dir().join(format!("klakcode-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for dir in ["src", "target/debug", ".git", ".github"] {
            fs::create_dir_all(base.join(dir)).unwrap();
        }
        for file in [".gitignore", "src/main.rs", "target/debug/app", ".git/HEAD", ".github/ci.yml", "notes.log"] {
            fs::write(base.join(file), "").unwrap();
        }
        fs::write(base.join(".gitignore"), "target\n*.log\n").unwrap();
        let files = list_files(&base);
        fs::remove_dir_all(&base).unwrap();
        let files: Vec<&str> = files.iter().map(|f| &**f).collect();
        assert_eq!(files, [".github/ci.yml", ".gitignore", "src/main.rs"]);
    }
}
