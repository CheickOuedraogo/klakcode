//! Annulation. Chaque état du document porte un identifiant unique, ce qui permet
//! de savoir s'il correspond encore au fichier enregistré.

use std::ops::Range;

pub(crate) struct Edit {
    pub start: usize,
    pub removed: String,
    pub inserted: String,
    /// (ancre, tête) avant et après la modification.
    pub before: (usize, usize),
    pub after: (usize, usize),
    id: u64,
}

#[derive(Default)]
pub(crate) struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    last_id: u64,
    saved_id: u64,
    /// Faux dès que le curseur bouge : la frappe suivante est une nouvelle étape.
    pub can_merge: bool,
}

impl History {
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(0, |edit| edit.id)
    }

    pub fn is_dirty(&self) -> bool {
        self.state() != self.saved_id
    }

    pub fn mark_saved(&mut self, state: u64) {
        self.saved_id = state;
    }

    pub fn record(
        &mut self,
        range: Range<usize>,
        removed: String,
        inserted: &str,
        before: (usize, usize),
        after: (usize, usize),
        composing: bool,
    ) {
        self.redo.clear();
        self.last_id += 1;
        let id = self.last_id;
        let saved = !self.is_dirty();
        if let Some(last) = self.undo.last_mut().filter(|_| !saved) {
            let end = last.start + last.inserted.len();
            let typing = self.can_merge
                && range.is_empty()
                && range.start == end
                && !last.inserted.is_empty()
                && !last.inserted.contains('\n')
                && !inserted.contains('\n');
            // La composition (accents, IME) remplace son propre texte provisoire.
            let recompose = composing && range.start >= last.start && range.end == end;
            if typing || recompose {
                last.inserted.truncate(range.start - last.start);
                last.inserted.push_str(inserted);
                last.after = after;
                last.id = id;
                if last.inserted.is_empty() && last.removed.is_empty() {
                    self.undo.pop();
                }
                return;
            }
        }
        let inserted = inserted.to_owned();
        self.undo.push(Edit { start: range.start, removed, inserted, before, after, id });
    }

    /// Corrige la sélection que « Rétablir » remettra pour la dernière
    /// modification, et en fait une étape à part.
    pub fn set_after(&mut self, after: (usize, usize)) {
        if let Some(last) = self.undo.last_mut() {
            last.after = after;
        }
        self.can_merge = false;
    }

    pub fn pop_undo(&mut self) -> Option<Edit> {
        self.can_merge = false;
        self.undo.pop()
    }

    pub fn pop_redo(&mut self) -> Option<Edit> {
        self.can_merge = false;
        self.redo.pop()
    }

    pub fn push_redo(&mut self, edit: Edit) {
        self.redo.push(edit);
    }

    pub fn push_undo(&mut self, edit: Edit) {
        self.undo.push(edit);
    }
}
