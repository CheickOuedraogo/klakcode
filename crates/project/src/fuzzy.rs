//! Recherche floue : les lettres de la requête doivent apparaître dans l'ordre,
//! pas forcément à la suite. Majuscules et accents sont ignorés.
//!
//! Le score favorise les lettres consécutives, les débuts de mot et, pour un
//! chemin, le nom du fichier plutôt que ses dossiers.

/// Résultat d'une correspondance : plus le score est haut, mieux c'est.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    /// Octets du candidat où tombent les lettres de la requête.
    pub positions: Vec<usize>,
}

const MATCH: i32 = 16;
const CONSECUTIVE: i32 = 12;
const WORD_START: i32 = 10;
const FIRST_CHAR: i32 = 8;
const BASENAME: i32 = 6;
const GAP: i32 = 1;
const UNSET: i32 = i32::MIN / 2;

/// Requête préparée une fois pour tous les candidats. Garde ses tampons de
/// calcul d'un candidat à l'autre : un `Query` par fil.
pub struct Query {
    chars: Vec<char>,
    candidate: Vec<(usize, char)>,
    folded: Vec<char>,
    bonus: Vec<i32>,
    score: Vec<i32>,
    from: Vec<usize>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self {
            chars: text.chars().filter(|c| !c.is_whitespace()).map(fold).collect(),
            candidate: Vec::new(),
            folded: Vec::new(),
            bonus: Vec::new(),
            score: Vec::new(),
            from: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// `basename` : octet où commence le nom de fichier, pour un chemin.
    pub fn score(&mut self, candidate: &str, basename: Option<usize>) -> Option<Match> {
        if self.chars.is_empty() {
            return Some(Match { score: 0, positions: Vec::new() });
        }
        // Rejet rapide, sans allocation : la plupart des candidats ne
        // contiennent pas la suite.
        let mut wanted = self.chars.iter().peekable();
        for c in candidate.chars() {
            match wanted.peek() {
                Some(&&w) if w == fold(c) => {
                    wanted.next();
                }
                Some(_) => {}
                None => break,
            }
        }
        if wanted.peek().is_some() {
            return None;
        }

        let mut chars = std::mem::take(&mut self.candidate);
        chars.clear();
        chars.extend(candidate.char_indices());
        let (n, m) = (self.chars.len(), chars.len());
        let mut bonus = std::mem::take(&mut self.bonus);
        bonus.clear();
        bonus.extend((0..m).map(|j| {
                let (offset, c) = chars[j];
                let previous = j.checked_sub(1).map(|k| chars[k].1);
                let mut bonus = match previous {
                    None => FIRST_CHAR + WORD_START,
                    Some(p) if is_separator(p) => WORD_START,
                    Some(p) if p.is_lowercase() && c.is_uppercase() => WORD_START,
                    Some(p) if !p.is_ascii_digit() && c.is_ascii_digit() => WORD_START / 2,
                    _ => 0,
                };
                if basename.is_some_and(|start| offset >= start) {
                    bonus += BASENAME;
                }
                bonus
            }));
        let mut folded = std::mem::take(&mut self.folded);
        folded.clear();
        folded.extend(chars.iter().map(|&(_, c)| fold(c)));

        // score[i][j] : meilleur score avec la lettre i de la requête sur le
        // caractère j du candidat ; from[i][j] : position de la lettre i - 1.
        let mut score = std::mem::take(&mut self.score);
        score.clear();
        score.resize(n * m, UNSET);
        let mut from = std::mem::take(&mut self.from);
        from.clear();
        from.resize(n * m, usize::MAX);
        for i in 0..n {
            // Meilleur score de la ligne précédente avant j, pénalité d'écart comprise.
            let mut best: i32 = UNSET;
            let mut best_at = usize::MAX;
            for j in i..m {
                if i > 0 && j > 0 {
                    let previous = score[(i - 1) * m + j - 1];
                    if previous > UNSET && previous >= best {
                        best = previous;
                        best_at = j - 1;
                    } else if best > UNSET {
                        best -= GAP;
                    }
                }
                if folded[j] != self.chars[i] {
                    continue;
                }
                let here = MATCH + bonus[j];
                if i == 0 {
                    // Les caractères sautés avant la première lettre coûtent peu.
                    score[j] = here - (j as i32).min(10);
                    continue;
                }
                let consecutive = score[(i - 1) * m + j - 1];
                let chained = (consecutive > UNSET).then(|| consecutive + here + CONSECUTIVE);
                let jumped = (best > UNSET).then(|| best + here);
                let (value, origin) = match (chained, jumped) {
                    (Some(c), Some(g)) if g > c => (g, best_at),
                    (Some(c), _) => (c, j - 1),
                    (None, Some(g)) => (g, best_at),
                    (None, None) => continue,
                };
                score[i * m + j] = value;
                from[i * m + j] = origin;
            }
        }

        let last = &score[(n - 1) * m..];
        let best = last.iter().enumerate().max_by_key(|&(j, &s)| (s, usize::MAX - j));
        let result = best.filter(|&(_, &total)| total > UNSET).map(|(mut j, &total)| {
            let mut positions = vec![0; n];
            for i in (0..n).rev() {
                positions[i] = chars[j].0;
                j = from[i * m + j];
            }
            // À score égal, le plus court d'abord.
            Match { score: total * 4 - (m as i32).min(200) / 8, positions }
        });
        (self.candidate, self.folded, self.bonus, self.score, self.from) =
            (chars, folded, bonus, score, from);
        result
    }
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\' | '_' | '-' | '.' | ' ' | ':')
}

/// Minuscule sans accent, pour les lettres courantes en français.
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'à' | 'â' | 'ä' | 'á' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ÿ' => 'y',
        'œ' => 'o',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(query: &str, candidates: &[&'a str]) -> Vec<&'a str> {
        let mut query = Query::new(query);
        let mut found: Vec<(i32, &str)> = candidates
            .iter()
            .filter_map(|c| {
                let base = c.rfind('/').map_or(0, |i| i + 1);
                Some((query.score(c, Some(base))?.score, *c))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        found.into_iter().map(|(_, c)| c).collect()
    }

    #[test]
    fn letters_in_order() {
        let mut query = Query::new("edr");
        assert!(query.score("editor.rs", None).is_some());
        assert!(query.score("rde", None).is_none());
        assert!(Query::new("").score("x", None).is_some());
    }

    #[test]
    fn positions_point_at_letters() {
        let found = Query::new("wsp").score("crates/ui/src/workspace.rs", Some(14)).unwrap();
        let candidate = "crates/ui/src/workspace.rs";
        let letters: String = found.positions.iter().map(|&p| &candidate[p..p + 1]).collect();
        assert_eq!(letters, "wsp");
        assert!(found.positions.iter().all(|&p| p >= 14), "{found:?}");
    }

    #[test]
    fn accents_and_case_are_ignored() {
        assert!(Query::new("prefe").score("Préférences", None).is_some());
        assert!(Query::new("ENREG").score("Fichier : Enregistrer", None).is_some());
        // Les positions restent des octets valides malgré les accents.
        let found = Query::new("ef").score("éf", None).unwrap();
        assert_eq!(found.positions, [0, 2]);
    }

    #[test]
    fn ranking() {
        // Nom de fichier plutôt que dossier.
        assert_eq!(
            best("main", &["crates/main_old/x.rs", "crates/app/src/main.rs"])[0],
            "crates/app/src/main.rs"
        );
        // Début de mot et lettres consécutives.
        assert_eq!(best("save", &["Fichier : Enregistrer sous", "Fichier : Save"])[0], "Fichier : Save");
        assert_eq!(best("ft", &["after", "file_tree.rs"])[0], "file_tree.rs");
        // Plus court à égalité.
        assert_eq!(best("lib", &["src/lib.rs", "src/lib.rs.bak"])[0], "src/lib.rs");
    }
}
