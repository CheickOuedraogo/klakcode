//! Recherche de texte : littérale ou par expression régulière, avec ou sans
//! casse, mot entier ou non.

use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// Au-delà, la recherche s'arrête : l'affichage dit « N+ ».
pub const MAX_MATCHES: usize = 200_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Clone, Debug)]
pub struct SearchQuery {
    regex: Regex,
}

impl SearchQuery {
    /// `Ok(None)` pour un texte vide ; `Err` : expression invalide, avec la raison.
    pub fn new(text: &str, options: SearchOptions) -> Result<Option<Self>, String> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut pattern = if options.regex { text.to_owned() } else { regex::escape(text) };
        if options.whole_word {
            pattern = format!(r"\b(?:{pattern})\b");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .multi_line(true)
            // Une expression démesurée ne doit pas avaler la mémoire.
            .size_limit(1 << 24)
            .build()
            .map(|regex| Some(Self { regex }))
            .map_err(|error| match error {
                regex::Error::Syntax(text) => text.lines().last().unwrap_or("").trim_start_matches("error: ").to_owned(),
                other => other.to_string(),
            })
    }

    /// Plages trouvées dans `text`, dans l'ordre, sans les correspondances vides
    /// (`a*` en trouve partout), au plus `MAX_MATCHES`.
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.regex.find_iter(text).filter(|m| !m.is_empty()).map(|m| m.range()).take(MAX_MATCHES).collect()
    }
}

/// Reporte une modification du texte sur des plages triées : celles qu'elle
/// touche disparaissent, celles d'après se décalent.
pub fn shift_ranges(ranges: &mut Vec<Range<usize>>, change: &crate::Change) {
    let delta = change.new_end as isize - change.old_end as isize;
    ranges.retain_mut(|range| {
        if range.end <= change.start {
            true
        } else if range.start >= change.old_end {
            range.start = range.start.saturating_add_signed(delta);
            range.end = range.end.saturating_add_signed(delta);
            true
        } else {
            false
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;

    fn find<'a>(text: &'a str, query: &str, options: SearchOptions) -> Vec<&'a str> {
        let query = SearchQuery::new(query, options).unwrap().unwrap();
        query.find_all(text).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn literal_search_ignores_case_by_default() {
        let options = SearchOptions::default();
        assert_eq!(find("Été, été, ÉTÉ.", "été", options), ["Été", "été", "ÉTÉ"]);
        assert_eq!(find("a.b axb", "a.b", options), ["a.b"]);
        let sensitive = SearchOptions { case_sensitive: true, ..options };
        assert_eq!(find("Été, été, ÉTÉ.", "été", sensitive), ["été"]);
    }

    #[test]
    fn whole_words_and_regex() {
        let word = SearchOptions { whole_word: true, ..Default::default() };
        assert_eq!(find("let lettre = let_;\nlet", "let", word), ["let", "let"]);
        let regex = SearchOptions { regex: true, ..Default::default() };
        assert_eq!(find("x1 y22 z", r"\d+", regex), ["1", "22"]);
        assert_eq!(find("ab\ncd\n", "^c", regex), ["c"]);
        // Correspondances vides ignorées.
        assert_eq!(find("aab", "a*", regex), ["aa"]);
        assert!(SearchQuery::new("(", regex).is_err());
        assert!(SearchQuery::new("", regex).unwrap().is_none());
    }

    #[test]
    fn ranges_follow_edits() {
        let mut doc = Document::from_text("un deux un trois un");
        let mut ranges = vec![0..2, 8..10, 17..19];
        // Insertion avant la deuxième : elle se décale.
        doc.replace(3..3, "++");
        // Modification à l'intérieur de la troisième : elle disparaît.
        doc.replace(19..20, "U");
        for change in doc.take_changes() {
            shift_ranges(&mut ranges, &change);
        }
        assert_eq!(ranges, [0..2, 10..12]);
        let text = doc.slice(0..doc.len());
        assert_eq!(&text[10..12], "un");
    }
}
