//! Opérations sur des lignes entières : indenter, commenter, déplacer,
//! dupliquer, supprimer. Chacune est une seule modification (une annulation).

use crate::Document;

/// Une indentation : quatre espaces.
pub const INDENT: &str = "    ";

impl Document {
    /// Lignes touchées par la sélection. Une sélection qui finit au tout début
    /// d'une ligne ne la compte pas.
    pub fn selected_lines(&self) -> (usize, usize) {
        let selection = self.selection();
        let first = self.line_of(selection.start);
        let mut last = self.line_of(selection.end);
        if last > first && selection.end == self.line_start(last) {
            last -= 1;
        }
        (first, last)
    }

    fn line_text(&self, line: usize) -> String {
        self.slice(self.line_start(line)..self.line_end(line))
    }

    /// (ligne, colonne en octets) d'une position.
    fn line_col(&self, offset: usize) -> (usize, usize) {
        let line = self.line_of(offset);
        (line, offset - self.line_start(line))
    }

    fn offset_of(&self, (line, col): (usize, usize)) -> usize {
        let line = line.min(self.line_count() - 1);
        let start = self.line_start(line);
        self.floor_char((start + col).min(self.line_end(line)))
    }

    /// Remplace les lignes `first..=last` par `lines`, puis place l'ancre et la
    /// tête aux (ligne, colonne) données, comptées après la modification.
    fn replace_lines(&mut self, first: usize, last: usize, lines: &[String], anchor: (usize, usize), head: (usize, usize)) {
        let range = self.line_start(first)..self.line_end(last);
        let text = lines.join(self.newline());
        self.replace(range, &text);
        let (anchor, head) = (self.offset_of(anchor), self.offset_of(head));
        self.select(anchor, head);
        self.history.set_after((anchor, head));
    }

    /// Sélection en (ligne, colonne), modifiée par `map`.
    fn mapped_selection(&self, map: impl Fn(usize, usize) -> (usize, usize)) -> ((usize, usize), (usize, usize)) {
        let (anchor, head) = (self.line_col(self.anchor), self.line_col(self.head));
        (map(anchor.0, anchor.1), map(head.0, head.1))
    }

    /// Tab sur plusieurs lignes : une indentation de plus, lignes vides exceptées.
    pub fn indent_lines(&mut self) {
        let (first, last) = self.selected_lines();
        let lines: Vec<String> =
            (first..=last).map(|l| self.line_text(l)).map(|t| if t.trim().is_empty() { t } else { format!("{INDENT}{t}") }).collect();
        let (anchor, head) = self.mapped_selection(|line, col| {
            // Une sélection qui part du début de ligne englobe la nouvelle indentation.
            let shifted = line >= first && line <= last && col > 0 && !lines[line - first].trim().is_empty();
            (line, if shifted { col + INDENT.len() } else { col })
        });
        self.replace_lines(first, last, &lines, anchor, head);
    }

    /// Maj+Tab : une indentation de moins (quatre espaces ou une tabulation).
    pub fn outdent_lines(&mut self) {
        let (first, last) = self.selected_lines();
        let removed: Vec<usize> = (first..=last)
            .map(|l| {
                let text = self.line_text(l);
                let spaces = text.len() - text.trim_start_matches(' ').len();
                if text.starts_with('\t') { 1 } else { spaces.min(INDENT.len()) }
            })
            .collect();
        if removed.iter().all(|&n| n == 0) {
            return;
        }
        let lines: Vec<String> = (first..=last).map(|l| self.line_text(l)[removed[l - first]..].to_owned()).collect();
        let (anchor, head) = self.mapped_selection(|line, col| {
            let gone = if line >= first && line <= last { removed[line - first] } else { 0 };
            (line, col.saturating_sub(gone))
        });
        self.replace_lines(first, last, &lines, anchor, head);
    }

    /// Commente les lignes avec `prefix` (`//`), ou les décommente si toutes
    /// le sont déjà. Le préfixe va à l'indentation la plus faible.
    pub fn toggle_comment(&mut self, prefix: &str) {
        let (first, last) = self.selected_lines();
        let texts: Vec<String> = (first..=last).map(|l| self.line_text(l)).collect();
        let filled = || texts.iter().filter(|t| !t.trim().is_empty());
        let indent_of = |t: &str| t.len() - t.trim_start().len();
        let commented = filled().count() > 0 && filled().all(|t| t.trim_start().starts_with(prefix));
        // (position, octets ajoutés ou retirés) par ligne.
        let mut edits = Vec::new();
        let lines: Vec<String> = if commented {
            texts
                .iter()
                .map(|t| {
                    if t.trim().is_empty() {
                        edits.push((0, 0));
                        return t.clone();
                    }
                    let at = indent_of(t);
                    let mut len = prefix.len();
                    if t[at + len..].starts_with(' ') {
                        len += 1;
                    }
                    edits.push((at, len));
                    format!("{}{}", &t[..at], &t[at + len..])
                })
                .collect()
        } else {
            let at = filled().map(|t| indent_of(t)).min().unwrap_or(0);
            texts
                .iter()
                .map(|t| {
                    if t.trim().is_empty() {
                        edits.push((0, 0));
                        return t.clone();
                    }
                    edits.push((at, prefix.len() + 1));
                    format!("{}{prefix} {}", &t[..at], &t[at..])
                })
                .collect()
        };
        let (anchor, head) = self.mapped_selection(|line, col| {
            if line < first || line > last {
                return (line, col);
            }
            let (at, len) = edits[line - first];
            let col = match (commented, col) {
                (_, c) if c < at || len == 0 => c,
                (true, c) => at.max(c.saturating_sub(len)),
                (false, c) => c + len,
            };
            (line, col)
        });
        self.replace_lines(first, last, &lines, anchor, head);
    }

    /// Alt+↑ / Alt+↓ : déplace les lignes sélectionnées d'un cran.
    pub fn move_lines(&mut self, down: bool) {
        let (first, last) = self.selected_lines();
        if (!down && first == 0) || (down && last + 1 >= self.line_count()) {
            return;
        }
        let (from, to) = if down { (first, last + 1) } else { (first - 1, last) };
        let mut lines: Vec<String> = (from..=to).map(|l| self.line_text(l)).collect();
        if down {
            lines.rotate_right(1);
        } else {
            lines.rotate_left(1);
        }
        let (anchor, head) = self.mapped_selection(|line, col| (if down { line + 1 } else { line - 1 }, col));
        self.replace_lines(from, to, &lines, anchor, head);
    }

    /// Alt+Maj+↑ / ↓ : copie les lignes au-dessus ou en dessous ; la sélection
    /// suit la copie du dessous quand on descend.
    pub fn duplicate_lines(&mut self, down: bool) {
        let (first, last) = self.selected_lines();
        let block: Vec<String> = (first..=last).map(|l| self.line_text(l)).collect();
        let lines: Vec<String> = block.iter().chain(&block).cloned().collect();
        let shift = if down { block.len() } else { 0 };
        let (anchor, head) = self.mapped_selection(|line, col| (line + shift, col));
        self.replace_lines(first, last, &lines, anchor, head);
    }

    /// Ctrl+Maj+K : supprime les lignes sélectionnées, saut de ligne compris.
    pub fn delete_lines(&mut self) {
        let (first, last) = self.selected_lines();
        let column = self.line_col(self.head).1;
        let range = if last + 1 < self.line_count() {
            self.line_start(first)..self.line_start(last + 1)
        } else if first > 0 {
            self.line_end(first - 1)..self.len()
        } else {
            0..self.len()
        };
        self.replace(range, "");
        let line = first.min(self.line_count() - 1);
        let cursor = self.offset_of((line, column));
        self.select(cursor, cursor);
        self.history.set_after((cursor, cursor));
    }

    /// Entrée : nouvelle ligne avec l'indentation de la ligne courante, une de
    /// plus après `{`, `(` ou `[` ; entre deux accolades, la fermante descend.
    pub fn newline_and_indent(&mut self) {
        let selection = self.selection();
        let line = self.line_of(selection.start);
        let start = self.line_start(line);
        let before = self.slice(start..selection.start);
        let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let opener = before.trim_end().chars().last();
        let after = self.slice(selection.end..self.line_end(self.line_of(selection.end)));
        let closer = after.trim_start().chars().next();
        let newline = self.newline();
        let pair = matches!((opener, closer), (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']')));
        if matches!(opener, Some('{' | '(' | '[')) {
            let inner = format!("{indent}{INDENT}");
            let text = if pair { format!("{newline}{inner}{newline}{indent}") } else { format!("{newline}{inner}") };
            self.replace(selection.clone(), &text);
            let cursor = selection.start + newline.len() + inner.len();
            self.select(cursor, cursor);
            self.history.set_after((cursor, cursor));
        } else {
            self.replace(selection, &format!("{newline}{indent}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Document;

    /// Texte, avec « | » pour la tête et « ^ » pour l'ancre si elle diffère.
    fn show(doc: &Document) -> String {
        let mut text = doc.slice(0..doc.len());
        let (anchor, head) = (doc.anchor, doc.head);
        if anchor != head {
            let (first, second, a, b) = if anchor > head { (anchor, head, '^', '|') } else { (head, anchor, '|', '^') };
            text.insert(first, a);
            text.insert(second, b);
        } else {
            text.insert(head, '|');
        }
        text
    }

    fn doc(text: &str, anchor: usize, head: usize) -> Document {
        let mut doc = Document::from_text(text);
        doc.select(anchor, head);
        doc
    }

    #[test]
    fn indent_and_outdent_keep_the_selection() {
        let mut d = doc("a\n\n  b\nc", 0, 5);
        d.indent_lines();
        assert_eq!(show(&d), "^    a\n\n      |b\nc");
        d.outdent_lines();
        assert_eq!(show(&d), "^a\n\n  |b\nc");
        d.outdent_lines();
        assert_eq!(show(&d), "^a\n\n|b\nc");
        assert!(d.undo());
        assert_eq!(d.slice(0..d.len()), "a\n\n  b\nc");
    }

    #[test]
    fn comments_toggle_at_the_smallest_indent() {
        let mut d = doc("    x\n  y\n\nz", 2, 8);
        d.toggle_comment("//");
        assert_eq!(show(&d), "  // ^  x\n  // |y\n\nz");
        d.toggle_comment("//");
        assert_eq!(show(&d), "  ^  x\n  |y\n\nz");
    }

    #[test]
    fn move_duplicate_and_delete() {
        let mut d = doc("un\ndeux\ntrois", 4, 4);
        d.move_lines(false);
        assert_eq!(show(&d), "d|eux\nun\ntrois");
        d.move_lines(false);
        assert_eq!(show(&d), "d|eux\nun\ntrois");
        d.move_lines(true);
        d.move_lines(true);
        assert_eq!(show(&d), "un\ntrois\nd|eux");
        d.duplicate_lines(true);
        assert_eq!(show(&d), "un\ntrois\ndeux\nd|eux");
        d.delete_lines();
        assert_eq!(show(&d), "un\ntrois\nd|eux");
        assert!(d.undo());
        assert_eq!(show(&d), "un\ntrois\ndeux\nd|eux");
        assert!(d.redo());
        assert_eq!(show(&d), "un\ntrois\nd|eux");
    }

    #[test]
    fn newline_keeps_and_adds_indentation() {
        let mut d = doc("    fn f() {}", 12, 12);
        d.newline_and_indent();
        assert_eq!(show(&d), "    fn f() {\n        |\n    }");
        let mut d = doc("    let x = 1;", 14, 14);
        d.newline_and_indent();
        assert_eq!(show(&d), "    let x = 1;\n    |");
    }
}
