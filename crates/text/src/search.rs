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
    /// Le remplacement comprend `$1`, `${nom}` : seulement en mode expression.
    expand: bool,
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
            .map(|regex| Some(Self { regex, expand: options.regex }))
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

impl SearchQuery {
    /// Texte qui remplace l'occurrence `range` de `text` ; `None` si elle n'y
    /// est plus.
    pub fn replacement_at(&self, text: &str, range: Range<usize>, replacement: &str) -> Option<String> {
        let captures = self.regex.captures_at(text, range.start)?;
        let found = captures.get(0)?;
        if found.range() != range {
            return None;
        }
        Some(self.expand(&captures, replacement))
    }

    /// Remplace toutes les occurrences : la plage touchée (de la première à la
    /// dernière), son nouveau texte et le nombre de remplacements.
    pub fn replace_all(&self, text: &str, replacement: &str) -> Option<(Range<usize>, String, usize)> {
        let mut out = String::new();
        let mut span: Option<Range<usize>> = None;
        let mut count = 0;
        for captures in self.regex.captures_iter(text) {
            let found = captures.get(0).unwrap();
            if found.is_empty() {
                continue;
            }
            match &mut span {
                None => span = Some(found.start()..found.end()),
                Some(span) => {
                    out.push_str(&text[span.end..found.start()]);
                    span.end = found.end();
                }
            }
            out.push_str(&self.expand(&captures, replacement));
            count += 1;
        }
        span.map(|span| (span, out, count))
    }

    fn expand(&self, captures: &regex::Captures, replacement: &str) -> String {
        if !self.expand {
            return replacement.to_owned();
        }
        let mut out = String::new();
        captures.expand(replacement, &mut out);
        out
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
    fn replacements() {
        let literal = SearchQuery::new("a.", SearchOptions::default()).unwrap().unwrap();
        // Littéral : « $1 » reste tel quel.
        assert_eq!(literal.replace_all("xa.ya.z", "$1"), Some((1..6, "$1y$1".into(), 2)));
        assert_eq!(literal.replacement_at("xa.y", 1..3, "!"), Some("!".into()));
        assert_eq!(literal.replacement_at("xa.y", 0..2, "!"), None);

        let regex = SearchQuery::new(r"(\w+)=(\d+)", SearchOptions { regex: true, ..Default::default() })
            .unwrap()
            .unwrap();
        assert_eq!(regex.replace_all("a=1, b=22", "$2:$1"), Some((0..9, "1:a, 22:b".into(), 2)));
        assert_eq!(regex.replacement_at("a=1, b=22", 5..9, "${2}x"), Some("22x".into()));
        assert_eq!(regex.replace_all("rien", "x"), None);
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
