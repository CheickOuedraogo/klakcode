//! Texte, curseur et sélection. Aucun lien avec l'interface.
//! Toutes les positions sont des offsets en octets UTF-8.

mod display;
pub use display::DisplayLine;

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
}

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Left,
    Right,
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
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        self.marked = None;
        self.select(range.start + text.len(), range.start + text.len());
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        self.anchor = self.floor_char(anchor);
        self.head = self.floor_char(head);
        self.goal_column = None;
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
}
