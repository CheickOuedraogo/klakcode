//! Arbre des fichiers d'un dossier, chargé à la demande. Sans interface :
//! l'explorateur lit les dossiers en tâche de fond et donne le résultat ici.

mod files;
mod fuzzy;
pub mod search;
mod watch;

pub use files::{MAX_FILES, list_files};
pub use fuzzy::{Match, Query};
pub use watch::DirWatcher;

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Noms masqués, comme `files.exclude` par défaut dans VS Code.
const HIDDEN: [&str; 6] = [".git", ".svn", ".hg", "CVS", ".DS_Store", "Thumbs.db"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// Une ligne visible de l'arbre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: Arc<Path>,
    pub name: Arc<str>,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

pub struct FileTree {
    root: PathBuf,
    /// Contenu des dossiers déjà lus, triés.
    children: HashMap<PathBuf, Vec<Entry>>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
}

impl FileTree {
    /// La racine est ouverte d'office ; son contenu reste à lire.
    pub fn new(root: PathBuf) -> Self {
        let mut expanded = HashSet::new();
        expanded.insert(root.clone());
        Self { root, children: HashMap::new(), expanded, rows: Vec::new() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|row| &*row.path == path)
    }

    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Ouvre le dossier. Il faut ensuite le lire, même s'il l'a déjà été :
    /// l'ancien contenu s'affiche en attendant.
    pub fn expand(&mut self, dir: &Path) {
        if self.expanded.insert(dir.to_owned()) {
            self.rebuild();
        }
    }

    /// La racine ne se ferme pas.
    pub fn collapse(&mut self, dir: &Path) {
        if dir != self.root && self.expanded.remove(dir) {
            self.rebuild();
        }
    }

    /// Ouvre tous les dossiers entre la racine et `path`, et renvoie ceux à lire.
    /// Rien si `path` est hors de la racine.
    pub fn reveal(&mut self, path: &Path) -> Vec<PathBuf> {
        let Ok(relative) = path.strip_prefix(&self.root) else { return Vec::new() };
        let mut dir = self.root.clone();
        let mut to_read = Vec::new();
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            // Le dernier élément est le fichier lui-même.
            if components.peek().is_none() {
                break;
            }
            dir.push(component);
            self.expanded.insert(dir.clone());
            if !self.children.contains_key(&dir) {
                to_read.push(dir.clone());
            }
        }
        if !self.children.contains_key(&self.root) {
            to_read.insert(0, self.root.clone());
        }
        self.rebuild();
        to_read
    }

    /// Dossiers ouverts et visibles, à relire pour rafraîchir l'arbre.
    pub fn visible_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.root.clone()];
        dirs.extend(
            self.rows.iter().filter(|row| row.expanded).map(|row| row.path.to_path_buf()),
        );
        dirs
    }

    /// Donne le contenu lu d'un dossier.
    pub fn set_children(&mut self, dir: &Path, entries: Vec<Entry>) {
        if self.children.get(dir) == Some(&entries) {
            return;
        }
        // Un sous-dossier disparu oublie ce qu'on savait de lui.
        if let Some(old) = self.children.get(dir) {
            let gone: Vec<PathBuf> = old
                .iter()
                .filter(|entry| entry.is_dir && !entries.contains(entry))
                .map(|entry| dir.join(&entry.name))
                .collect();
            for gone in gone {
                self.forget(&gone);
            }
        }
        self.children.insert(dir.to_owned(), entries);
        self.rebuild();
    }

    fn forget(&mut self, dir: &Path) {
        self.children.retain(|path, _| !path.starts_with(dir));
        self.expanded.retain(|path| !path.starts_with(dir));
    }

    fn rebuild(&mut self) {
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        self.push_rows(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn push_rows(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        let Some(entries) = self.children.get(dir) else { return };
        for entry in entries {
            let path = dir.join(&entry.name);
            let expanded = entry.is_dir && self.expanded.contains(&path);
            rows.push(Row {
                path: path.as_path().into(),
                name: entry.name.as_str().into(),
                depth,
                is_dir: entry.is_dir,
                expanded,
            });
            if expanded {
                self.push_rows(&path, depth + 1, rows);
            }
        }
    }
}

/// Lit un dossier : dossiers d'abord, puis tri naturel sans casse.
/// Un lien symbolique compte pour ce qu'il désigne.
pub fn read_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                return None;
            }
            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
                Ok(kind) => kind.is_dir(),
                Err(_) => false,
            };
            Some(Entry { name, is_dir })
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| compare_names(&a.name, &b.name)));
    Ok(entries)
}

/// Ordre naturel : « fichier2 » avant « fichier10 », majuscules ignorées.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let n = take_number(&mut x);
                let m = take_number(&mut y);
                // Sans les zéros de tête, le plus long est le plus grand.
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let order = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

fn take_number(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut number = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        number.push(c);
    }
    number
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Entry {
        Entry { name: name.into(), is_dir: false }
    }

    fn dir(name: &str) -> Entry {
        Entry { name: name.into(), is_dir: true }
    }

    fn names(tree: &FileTree) -> Vec<String> {
        tree.rows().iter().map(|row| format!("{}{}", "  ".repeat(row.depth), row.name)).collect()
    }

    #[test]
    fn natural_order() {
        let mut names = vec!["b10", "B2", "a", "b1", "_x", "b02", "Z"];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(names, ["_x", "a", "b1", "B2", "b02", "b10", "Z"]);
    }

    #[test]
    fn expands_and_collapses() {
        let root = PathBuf::from("/p");
        let mut tree = FileTree::new(root.clone());
        tree.set_children(&root, vec![dir("src"), file("README.md")]);
        assert_eq!(names(&tree), ["src", "README.md"]);

        let src = root.join("src");
        tree.expand(&src);
        // Pas encore lu : rien sous le dossier.
        assert_eq!(names(&tree), ["src", "README.md"]);
        tree.set_children(&src, vec![file("main.rs")]);
        assert_eq!(names(&tree), ["src", "  main.rs", "README.md"]);
        assert_eq!(tree.visible_dirs(), [root.clone(), src.clone()]);

        tree.collapse(&src);
        assert_eq!(names(&tree), ["src", "README.md"]);
        tree.collapse(&root);
        assert_eq!(names(&tree), ["src", "README.md"]);
    }

    #[test]
    fn reveal_opens_ancestors() {
        let root = PathBuf::from("/p");
        let mut tree = FileTree::new(root.clone());
        let to_read = tree.reveal(&root.join("a/b/f.rs"));
        assert_eq!(to_read, [root.clone(), root.join("a"), root.join("a/b")]);
        tree.set_children(&root, vec![dir("a")]);
        tree.set_children(&root.join("a"), vec![dir("b")]);
        tree.set_children(&root.join("a/b"), vec![file("f.rs")]);
        assert_eq!(names(&tree), ["a", "  b", "    f.rs"]);
        assert_eq!(tree.position(&root.join("a/b/f.rs")), Some(2));
        assert!(tree.reveal(Path::new("/ailleurs/f.rs")).is_empty());
    }

    #[test]
    fn removed_folder_is_forgotten() {
        let root = PathBuf::from("/p");
        let mut tree = FileTree::new(root.clone());
        tree.set_children(&root, vec![dir("a")]);
        tree.expand(&root.join("a"));
        tree.set_children(&root.join("a"), vec![file("x")]);
        tree.set_children(&root, vec![]);
        // Recréé, il revient fermé.
        tree.set_children(&root, vec![dir("a")]);
        assert_eq!(names(&tree), ["a"]);
        assert!(!tree.is_expanded(&root.join("a")));
    }

    #[test]
    fn reads_a_real_folder() {
        let base = std::env::temp_dir().join(format!("klakcode-tree-{}", std::process::id()));
        fs::create_dir_all(base.join("zeta")).unwrap();
        fs::create_dir_all(base.join(".git")).unwrap();
        fs::write(base.join("a10.txt"), "").unwrap();
        fs::write(base.join("a9.txt"), "").unwrap();
        let entries = read_dir(&base);
        fs::remove_dir_all(&base).unwrap();
        assert_eq!(entries.unwrap(), [dir("zeta"), file("a9.txt"), file("a10.txt")]);
    }
}
