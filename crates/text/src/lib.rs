//! Texte, curseur et sélection. Aucun lien avec l'interface.
//! Toutes les positions sont des offsets en octets UTF-8.

mod display;
mod history;
pub mod lines;
mod save;
pub mod search;
pub use display::{DisplayLine, MAX_LINE_BYTES};
pub use ropey;
pub use save::Snapshot;

use history::{Edit, History};
use ropey::Rope;
use std::{fs::File, io, ops::Range, path::Path};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub struct Document {
    rope: Rope,
    anchor: usize,
    head: usize,
    /// Colonne visée lors des déplacements verticaux.
    goal_column: Option<usize>,
    /// Texte en cours de composition (accents, IME).
    pub marked: Option<Range<usize>>,
    history: History,
    /// Modifications pas encore lues par `take_changes`.
    changes: Vec<Change>,
}

/// Une modification du texte, en octets et en (ligne, colonne en octets) :
/// ce qu'il faut à un analyseur incrémental comme Tree-sitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
    pub start_point: (usize, usize),
    pub old_end_point: (usize, usize),
    pub new_end_point: (usize, usize),
}

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Left,
    Right,
    /// Début du mot précédent, fin du mot suivant.
    WordLeft,
    WordRight,
    Vertical(isize),
    LineStart,
    LineEnd,
    Start,
    End,
}

impl Document {
    pub fn from_text(text: &str) -> Self {
        Self { rope: Rope::from_str(text), ..Self::default() }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self { rope: Rope::from_reader(File::open(path)?)?, ..Self::default() })
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn head(&self) -> usize {
        self.head
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn selection_reversed(&self) -> bool {
        self.head < self.anchor
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope.byte_slice(range).to_string()
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_byte(line)
    }

    /// Fin de ligne, sans le `\n` ni le `\r\n`.
    pub fn line_end(&self, line: usize) -> usize {
        let start = self.line_start(line);
        let mut end = self.line_start(line + 1);
        if end > start && self.rope.byte(end - 1) == b'\n' {
            end -= 1;
            if end > start && self.rope.byte(end - 1) == b'\r' {
                end -= 1;
            }
        }
        end
    }

    pub fn display_line(&self, line: usize) -> DisplayLine {
        let start = self.line_start(line);
        let mut end = self.line_end(line).min(start + display::MAX_LINE_BYTES);
        // Ne jamais couper au milieu d'un caractère.
        end = self.floor_char(end);
        DisplayLine::new(&self.slice(start..end))
    }

    fn floor_char(&self, offset: usize) -> usize {
        self.rope.char_to_byte(self.rope.byte_to_char(offset.min(self.len())))
    }

    /// Remplace `range` et place le curseur après le texte inséré.
    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let composing = self.marked.take().is_some_and(|marked| marked == range);
        if range.is_empty() && text.is_empty() {
            return;
        }
        let before = (self.anchor, self.head);
        let cursor = range.start + text.len();
        let removed = self.slice(range.clone());
        self.splice(range.clone(), text);
        self.history.record(range, removed, text, before, (cursor, cursor), composing);
        self.select(cursor, cursor);
        self.history.can_merge = true;
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let start_point = self.point(range.start);
        let old_end_point = self.point(range.end);
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        let new_end = range.start + text.len();
        // Personne ne lit les modifications : ne pas les accumuler sans fin.
        if self.changes.len() >= 10_000 {
            self.changes.clear();
        }
        self.changes.push(Change {
            start: range.start,
            old_end: range.end,
            new_end,
            start_point,
            old_end_point,
            new_end_point: self.point(new_end),
        });
    }

    /// (ligne, colonne en octets) d'un offset.
    pub fn point(&self, offset: usize) -> (usize, usize) {
        let line = self.rope.byte_to_line(offset);
        (line, offset - self.rope.line_to_byte(line))
    }

    /// Modifications depuis le dernier appel, dans l'ordre.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Le texte lui-même, à copier (en temps constant) pour une tâche de fond.
    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.history.pop_undo() else { return false };
        self.marked = None;
        let Edit { start, removed, inserted, before, .. } = &edit;
        self.splice(*start..*start + inserted.len(), removed);
        self.select(before.0, before.1);
        self.history.push_redo(edit);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.history.pop_redo() else { return false };
        self.marked = None;
        let Edit { start, removed, inserted, after, .. } = &edit;
        self.splice(*start..*start + removed.len(), inserted);
        self.select(after.0, after.1);
        self.history.push_undo(edit);
        true
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot { rope: self.rope.clone(), state: self.history.state() }
    }

    pub fn mark_saved(&mut self, snapshot: &Snapshot) {
        self.history.mark_saved(snapshot.state());
    }

    /// Fin de ligne du document, d'après sa première ligne.
    pub fn newline(&self) -> &'static str {
        let next = if self.line_count() > 1 { self.line_start(1) } else { 0 };
        if next >= 2 && self.rope.byte(next - 2) == b'\r' { "\r\n" } else { "\n" }
    }

    /// Adapte les fins de ligne d'un texte collé à celles du document.
    pub fn normalize(&self, text: &str) -> String {
        text.replace("\r\n", "\n").replace('\n', self.newline())
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        self.anchor = self.floor_char(anchor);
        self.head = self.floor_char(head);
        self.goal_column = None;
        self.history.can_merge = false;
    }

    /// Place le curseur sur la frontière de graphème la plus proche à gauche.
    pub fn place_cursor(&mut self, offset: usize, extend: bool) {
        let head = self.snap(offset);
        self.select(if extend { self.anchor } else { head }, head);
    }

    pub fn move_cursor(&mut self, motion: Motion, extend: bool) {
        let selection = self.selection();
        let collapse = !extend && !selection.is_empty();
        let mut goal = None;
        let head = match motion {
            Motion::Left if collapse => selection.start,
            Motion::Right if collapse => selection.end,
            Motion::Left => self.previous_boundary(self.head),
            Motion::Right => self.next_boundary(self.head),
            Motion::WordLeft => self.word_left(self.head),
            Motion::WordRight => self.word_right(self.head),
            Motion::LineStart => self.line_start(self.line_of(self.head)),
            Motion::LineEnd => self.line_end(self.line_of(self.head)),
            Motion::Start => 0,
            Motion::End => self.len(),
            Motion::Vertical(delta) => {
                let line = self.line_of(self.head);
                let column = self.goal_column.unwrap_or_else(|| {
                    self.slice(self.line_start(line)..self.head).graphemes(true).count()
                });
                goal = Some(column);
                let target = line.saturating_add_signed(delta).min(self.line_count() - 1);
                let start = self.line_start(target);
                let text = self.slice(start..self.line_end(target));
                let within = text.grapheme_indices(true).nth(column).map_or(text.len(), |(i, _)| i);
                start + within
            }
        };
        self.select(if extend { self.anchor } else { head }, head);
        self.goal_column = goal;
    }

    pub fn previous_boundary(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let start = self.line_start(line);
        if offset == start {
            return if line == 0 { 0 } else { self.line_end(line - 1) };
        }
        let text = self.slice(start..offset.min(self.line_end(line)));
        text.grapheme_indices(true).next_back().map_or(start, |(i, _)| start + i)
    }

    pub fn next_boundary(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let end = self.line_end(line);
        if offset >= end {
            return self.line_start(line + 1);
        }
        let text = self.slice(offset..end);
        offset + text.graphemes(true).next().map_or(0, str::len)
    }

    /// Début du mot (ou de la suite de ponctuation) avant `offset`, espaces
    /// sautées ; en début de ligne, fin de la ligne précédente.
    pub fn word_left(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let start = self.line_start(line);
        if offset <= start {
            return self.previous_boundary(offset);
        }
        let text = self.slice(start..offset.min(self.line_end(line)));
        let mut graphemes = text.grapheme_indices(true).rev().skip_while(|(_, g)| class(g) == Class::Space).peekable();
        let Some(&(_, first)) = graphemes.peek() else { return start };
        let kind = class(first);
        graphemes.take_while(|(_, g)| class(g) == kind).last().map_or(start, |(i, _)| start + i)
    }

    /// Fin du mot (ou de la suite de ponctuation) après `offset`, espaces
    /// sautées ; en fin de ligne, début de la suivante.
    pub fn word_right(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        let end = self.line_end(line);
        if offset >= end {
            return self.next_boundary(offset);
        }
        let text = self.slice(offset..end);
        let mut graphemes = text.grapheme_indices(true).skip_while(|(_, g)| class(g) == Class::Space).peekable();
        let Some(&(_, first)) = graphemes.peek() else { return end };
        let kind = class(first);
        graphemes.take_while(|(_, g)| class(g) == kind).last().map_or(end, |(i, g)| offset + i + g.len())
    }

    /// Mot, suite de ponctuation ou d'espaces sous `offset` : la sélection d'un
    /// double clic.
    pub fn word_range(&self, offset: usize) -> Range<usize> {
        let line = self.line_of(offset);
        let (start, end) = (self.line_start(line), self.line_end(line));
        let text = self.slice(start..end);
        let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
        let relative = offset.min(end) - start;
        // Le graphème sous le curseur, ou celui juste avant en fin de ligne.
        let Some(at) = graphemes.iter().rposition(|(i, _)| *i <= relative) else { return offset..offset };
        let kind = class(graphemes[at].1);
        let first = graphemes[..at].iter().rposition(|(_, g)| class(g) != kind).map_or(0, |i| i + 1);
        let last = graphemes[at..].iter().position(|(_, g)| class(g) != kind).map_or(graphemes.len(), |i| at + i);
        let byte = |index: usize| graphemes.get(index).map_or(text.len(), |(i, _)| *i);
        start + byte(first)..start + byte(last)
    }

    fn snap(&self, offset: usize) -> usize {
        let offset = self.floor_char(offset);
        let line = self.line_of(offset);
        let (start, end) = (self.line_start(line), self.line_end(line));
        if offset >= end {
            return end;
        }
        let text = self.slice(start..end);
        text.grapheme_indices(true)
            .map(|(i, _)| start + i)
            .take_while(|i| *i <= offset)
            .last()
            .unwrap_or(start)
    }

    pub fn to_utf16(&self, offset: usize) -> usize {
        self.rope.char_to_utf16_cu(self.rope.byte_to_char(offset))
    }

    pub fn from_utf16(&self, offset: usize) -> usize {
        let offset = offset.min(self.rope.len_utf16_cu());
        self.rope.char_to_byte(self.rope.utf16_cu_to_char(offset))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punctuation,
}

/// Lettres (accents compris), chiffres et `_` forment les mots.
fn class(grapheme: &str) -> Class {
    let first = grapheme.chars().next().unwrap_or(' ');
    if first.is_whitespace() {
        Class::Space
    } else if first.is_alphanumeric() || first == '_' {
        Class::Word
    } else {
        Class::Punctuation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_selection() {
        let mut doc = Document::from_text("bonjour");
        doc.select(0, 3);
        doc.replace(doc.selection(), "é");
        assert_eq!(doc.slice(0..doc.len()), "éjour");
        assert_eq!(doc.selection(), 2..2);
    }

    #[test]
    fn moves_over_whole_graphemes() {
        // e + accent combinant, puis emoji famille (plusieurs codepoints).
        let text = "e\u{301}👨‍👩‍👧x";
        let mut doc = Document::from_text(text);
        doc.move_cursor(Motion::Right, false);
        assert_eq!(doc.head(), 3);
        doc.move_cursor(Motion::Right, false);
        assert_eq!(doc.head(), text.len() - 1);
        doc.move_cursor(Motion::Left, false);
        assert_eq!(doc.head(), 3);
        doc.place_cursor(5, false);
        assert_eq!(doc.head(), 3);
    }

    #[test]
    fn crlf_is_a_single_step() {
        let mut doc = Document::from_text("a\r\nb");
        doc.place_cursor(1, false);
        doc.move_cursor(Motion::Right, false);
        assert_eq!(doc.head(), 3);
        doc.move_cursor(Motion::Left, false);
        assert_eq!(doc.head(), 1);
        assert_eq!(doc.display_line(0).text, "a");
    }

    #[test]
    fn vertical_motion_keeps_goal_column() {
        let mut doc = Document::from_text("abcdef\nab\nabcdef");
        doc.place_cursor(5, false);
        doc.move_cursor(Motion::Vertical(1), false);
        assert_eq!(doc.head(), 9);
        doc.move_cursor(Motion::Vertical(1), false);
        assert_eq!(doc.head(), 15);
        doc.move_cursor(Motion::Vertical(50), false);
        assert_eq!(doc.line_of(doc.head()), 2);
    }

    #[test]
    fn document_edges_are_safe() {
        let mut doc = Document::from_text("");
        for motion in [
            Motion::Left,
            Motion::Right,
            Motion::Vertical(-1),
            Motion::Vertical(1),
            Motion::LineEnd,
            Motion::End,
        ] {
            doc.move_cursor(motion, false);
            assert_eq!(doc.head(), 0);
        }
        let doc = Document::from_text("a\n");
        assert_eq!(doc.line_count(), 2);
        assert_eq!(doc.line_end(1), 2);
        assert_eq!(doc.next_boundary(2), 2);
    }

    #[test]
    fn utf16_round_trip() {
        let doc = Document::from_text("a😀é");
        for offset in [0, 1, 5, 7] {
            assert_eq!(doc.from_utf16(doc.to_utf16(offset)), offset);
        }
        assert_eq!(doc.to_utf16(5), 3);
        assert_eq!(doc.from_utf16(999), 7);
    }

    #[test]
    fn long_line_is_cut_on_a_char() {
        let doc = Document::from_text(&format!("a{}", "é".repeat(display::MAX_LINE_BYTES)));
        assert!(doc.display_line(0).text.len() <= display::MAX_LINE_BYTES);
    }

    fn text(doc: &Document) -> String {
        doc.slice(0..doc.len())
    }

    #[test]
    fn undo_groups_typing_until_cursor_moves() {
        let mut doc = Document::from_text("x");
        doc.place_cursor(1, false);
        for c in ["a", "b"] {
            doc.replace(doc.selection(), c);
        }
        doc.move_cursor(Motion::Start, false);
        doc.replace(doc.selection(), "c");
        assert_eq!(text(&doc), "cxab");
        assert!(doc.undo());
        assert_eq!(text(&doc), "xab");
        assert!(doc.undo());
        assert_eq!(text(&doc), "x");
        assert_eq!(doc.head(), 1);
        assert!(!doc.undo());
        assert!(doc.redo() && doc.redo() && !doc.redo());
        assert_eq!(text(&doc), "cxab");
    }

    #[test]
    fn undo_restores_replaced_selection() {
        let mut doc = Document::from_text("bonjour");
        doc.select(0, 3);
        doc.replace(0..3, "é");
        doc.undo();
        assert_eq!(text(&doc), "bonjour");
        assert_eq!(doc.selection(), 0..3);
    }

    #[test]
    fn composition_is_one_undo_step() {
        let mut doc = Document::from_text("a");
        doc.replace(1..1, "^");
        doc.marked = Some(1..2);
        doc.select(2, 2);
        doc.replace(1..2, "ê");
        assert_eq!(text(&doc), "aê");
        doc.undo();
        assert_eq!(text(&doc), "a");
        assert!(!doc.undo());
        assert!(!doc.is_dirty());
    }

    #[test]
    fn dirty_follows_the_saved_state() {
        let mut doc = Document::from_text("");
        assert!(!doc.is_dirty());
        doc.replace(0..0, "a");
        assert!(doc.is_dirty());
        let snapshot = doc.snapshot();
        // Frappe pendant l'enregistrement : le document reste modifié.
        doc.replace(1..1, "b");
        doc.mark_saved(&snapshot);
        assert!(doc.is_dirty());
        let snapshot = doc.snapshot();
        doc.mark_saved(&snapshot);
        assert!(!doc.is_dirty());
        // Ne doit pas fusionner avec l'état enregistré.
        doc.replace(2..2, "c");
        assert!(doc.is_dirty());
        doc.undo();
        assert!(!doc.is_dirty());
        assert_eq!(text(&doc), "ab");
    }

    #[test]
    fn crlf_documents_keep_their_line_endings() {
        let doc = Document::from_text("a\r\nb");
        assert_eq!(doc.newline(), "\r\n");
        assert_eq!(doc.normalize("x\ny\r\nz"), "x\r\ny\r\nz");
        assert_eq!(Document::from_text("a\nb").newline(), "\n");
        assert_eq!(Document::from_text("").newline(), "\n");
    }

    #[test]
    fn save_replaces_the_file_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("klakcode-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("été.txt");
        std::fs::write(&path, "ancien").unwrap();
        Document::from_text("nouveau\r\né").snapshot().write(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "nouveau\r\né");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn save_keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("klakcode-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, link) = (dir.join("a.sh"), dir.join("lien"));
        std::fs::write(&path, "a").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&path, &link).unwrap();
        Document::from_text("b").snapshot().write(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "b");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn word_motions() {
        let mut doc = Document::from_text("  let été_2 = a.b();\nfin");
        let mut stops = Vec::new();
        for _ in 0..9 {
            doc.move_cursor(Motion::WordRight, false);
            stops.push(doc.head());
        }
        // let | été_2 | = | a | . | b | (); | fin de ligne → ligne suivante | fin
        let text = doc.slice(0..doc.len());
        let words: Vec<&str> = stops.windows(2).map(|w| text[w[0]..w[1]].trim_start()).collect();
        assert_eq!(&text[..stops[0]], "  let");
        assert_eq!(words, ["été_2", "=", "a", ".", "b", "();", "", "fin"]);

        let mut back = Vec::new();
        for _ in 0..9 {
            doc.move_cursor(Motion::WordLeft, false);
            back.push(doc.head());
        }
        let starts: Vec<String> = back.iter().map(|&i| text[i..].chars().take(3).collect()).collect();
        assert_eq!(starts, ["fin", "\nfi", "();", "b()", ".b(", "a.b", "= a", "été", "let"]);
    }

    #[test]
    fn word_under_the_cursor() {
        let doc = Document::from_text("foo_bar  += été\n");
        let word = |offset| doc.slice(doc.word_range(offset));
        assert_eq!(word(0), "foo_bar");
        assert_eq!(word(4), "foo_bar");
        assert_eq!(word(8), "  ");
        assert_eq!(word(9), "+=");
        assert_eq!(word(13), "été");
        // En fin de ligne : le dernier mot.
        assert_eq!(word(17), "été");
    }

    #[test]
    fn changes_carry_points_for_undo_too() {
        let mut doc = Document::from_text("ab\ncd");
        doc.replace(4..5, "x\ny");
        doc.undo();
        let changes = doc.take_changes();
        assert_eq!(
            changes,
            [
                Change {
                    start: 4,
                    old_end: 5,
                    new_end: 7,
                    start_point: (1, 1),
                    old_end_point: (1, 2),
                    new_end_point: (2, 1),
                },
                Change {
                    start: 4,
                    old_end: 7,
                    new_end: 5,
                    start_point: (1, 1),
                    old_end_point: (2, 1),
                    new_end_point: (1, 2),
                },
            ]
        );
        assert!(doc.take_changes().is_empty());
    }
}
