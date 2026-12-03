//! Recherche dans tous les fichiers d'un projet, sur tous les cœurs.

use std::{
    ops::Range,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use text::search::SearchQuery;

/// Au-delà, la recherche s'arrête : de quoi naviguer sans remplir la mémoire.
pub const MAX_RESULTS: usize = 20_000;
/// Fichiers plus gros sautés : journaux, données, binaires mal reconnus.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// Longueur affichée d'une ligne trouvée.
const MAX_SHOWN: usize = 240;
/// Contexte gardé avant la première occurrence d'une ligne tronquée.
const BEFORE: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMatch {
    /// Ligne, à partir de 0.
    pub line: usize,
    /// Première occurrence, en octets dans la ligne entière : la sélection à
    /// l'ouverture.
    pub first: Range<usize>,
    /// Ligne raccourcie pour l'affichage, et ses occurrences.
    pub shown: String,
    pub shown_ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatches {
    /// Relatif à la racine, avec « / ».
    pub path: Arc<str>,
    pub lines: Vec<LineMatch>,
    /// Nombre d'occurrences (plusieurs par ligne possibles).
    pub count: usize,
}

#[derive(Debug, Default)]
pub struct SearchResults {
    /// Dans l'ordre de `files`.
    pub files: Vec<FileMatches>,
    pub total: usize,
    /// `MAX_RESULTS` atteint : il en reste.
    pub truncated: bool,
}

/// Cherche `query` dans `files` (relatifs à `root`). S'arrête tôt si `cancel`
/// passe à vrai : le résultat est alors incomplet.
pub fn search_files(root: &Path, files: &[Arc<str>], query: &SearchQuery, cancel: &AtomicBool) -> SearchResults {
    let next = AtomicUsize::new(0);
    let total = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(files.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= files.len() || cancel.load(Ordering::Relaxed) || total.load(Ordering::Relaxed) >= MAX_RESULTS {
                        break;
                    }
                    let Some(text) = read_text(&root.join(&*files[index])) else { continue };
                    let matches = query.find_all(&text);
                    if matches.is_empty() {
                        continue;
                    }
                    total.fetch_add(matches.len(), Ordering::Relaxed);
                    local.push((index, file_matches(files[index].clone(), &text, &matches)));
                }
                found.lock().unwrap().extend(local);
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_unstable_by_key(|(index, _)| *index);
    let mut results = SearchResults::default();
    for (_, file) in found {
        if results.total >= MAX_RESULTS {
            results.truncated = true;
            break;
        }
        results.total += file.count;
        results.files.push(file);
    }
    results.truncated |= results.total >= MAX_RESULTS;
    results
}

/// Contenu d'un fichier texte ; `None` pour un binaire, un fichier trop gros
/// ou illisible.
fn read_text(path: &Path) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    // Un octet nul au début : fichier binaire, comme le jugent git et ripgrep.
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(error) => Some(String::from_utf8_lossy(error.as_bytes()).into_owned()),
    }
}

/// Regroupe les occurrences (triées) par ligne.
fn file_matches(path: Arc<str>, text: &str, matches: &[Range<usize>]) -> FileMatches {
    let mut lines: Vec<LineMatch> = Vec::new();
    let mut line = 0;
    let mut line_start = 0;
    let mut current: Option<(usize, usize, Vec<Range<usize>>)> = None;
    let flush = |current: &mut Option<(usize, usize, Vec<Range<usize>>)>, lines: &mut Vec<LineMatch>| {
        if let Some((line, start, ranges)) = current.take() {
            lines.push(line_match(line, &text[start..line_end(text, start)], ranges));
        }
    };
    for found in matches {
        // Avancer jusqu'à la ligne de l'occurrence.
        while let Some(newline) = text[line_start..found.start].find('\n') {
            line_start += newline + 1;
            line += 1;
        }
        if current.as_ref().is_some_and(|(l, _, _)| *l != line) {
            flush(&mut current, &mut lines);
        }
        let end = line_end(text, line_start);
        // Une occurrence sur plusieurs lignes est coupée à la fin de la première.
        let range = found.start - line_start..found.end.min(end).max(found.start) - line_start;
        current.get_or_insert_with(|| (line, line_start, Vec::new())).2.push(range);
    }
    flush(&mut current, &mut lines);
    FileMatches { path, lines, count: matches.len() }
}

fn line_end(text: &str, start: usize) -> usize {
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    if end > start && text.as_bytes()[end - 1] == b'\r' { end - 1 } else { end }
}

fn line_match(line: usize, text: &str, ranges: Vec<Range<usize>>) -> LineMatch {
    let first = ranges[0].clone();
    // Sans l'indentation, et avec un peu de contexte avant la première occurrence.
    let indent = text.len() - text.trim_start().len();
    let mut start = indent.min(first.start).max(first.start.saturating_sub(BEFORE));
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = text.len().min(start + MAX_SHOWN);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let shown_ranges = ranges
        .iter()
        .filter(|range| range.start < end)
        .map(|range| range.start.max(start) - start..range.end.min(end) - start)
        .filter(|range| !range.is_empty())
        .collect();
    LineMatch { line, first, shown: text[start..end].to_owned(), shown_ranges }
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::search::SearchOptions;

    #[test]
    fn groups_matches_by_line() {
        let text = "fn un() {}\n    un + un\r\nrien\nun";
        let query = SearchQuery::new("un", SearchOptions::default()).unwrap().unwrap();
        let file = file_matches("a.rs".into(), text, &query.find_all(text));
        assert_eq!(file.count, 4);
        let lines: Vec<_> = file.lines.iter().map(|l| (l.line, l.shown.as_str(), l.shown_ranges.clone())).collect();
        assert_eq!(lines, [(0, "fn un() {}", vec![3..5]), (1, "un + un", vec![0..2, 5..7]), (3, "un", vec![0..2])]);
        // La sélection à l'ouverture compte l'indentation.
        assert_eq!(file.lines[1].first, 4..6);
    }

    #[test]
    fn long_lines_keep_the_match_visible() {
        let text = format!("{}cible{}", "x".repeat(1000), "é".repeat(500));
        let query = SearchQuery::new("cible", SearchOptions::default()).unwrap().unwrap();
        let file = file_matches("a".into(), &text, &query.find_all(&text));
        let line = &file.lines[0];
        assert_eq!(&line.shown[line.shown_ranges[0].clone()], "cible");
        assert!(line.shown.len() <= MAX_SHOWN);
        assert_eq!(line.first, 1000..1005);
    }

    #[test]
    fn searches_a_folder_and_skips_binaries() {
        let root = std::env::temp_dir().join(format!("klakcode-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "let cible = 1;\n").unwrap();
        std::fs::write(root.join("b.txt"), "rien\nCIBLE\n").unwrap();
        std::fs::write(root.join("image.bin"), b"cible\0\x01").unwrap();
        let files = crate::list_files(&root);
        let query = SearchQuery::new("cible", SearchOptions::default()).unwrap().unwrap();
        let results = search_files(&root, &files, &query, &AtomicBool::new(false));
        let found: Vec<_> = results.files.iter().map(|f| (f.path.as_ref(), f.lines[0].line)).collect();
        assert_eq!(found, [("b.txt", 1), ("src/a.rs", 0)]);
        assert_eq!(results.total, 2);
        assert!(!results.truncated);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
