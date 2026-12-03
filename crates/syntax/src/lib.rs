//! Coloration syntaxique avec Tree-sitter. Sans interface.
//!
//! L'arbre est mis à jour à chaque modification (`edit`, immédiat), puis
//! réanalysé hors du fil principal (`parse`, incrémental) : la frappe n'attend
//! jamais l'analyse. Seule la partie visible est colorée.

use std::{ops::Range, path::Path, sync::OnceLock};
use text::{Change, ropey::Rope};
pub use tree_sitter::Tree;
use tree_sitter::{InputEdit, Language, Node, Parser, Point, Query, QueryCursor, StreamingIterator};

/// Au-delà, pas de coloration : l'analyse d'un énorme fichier coûterait trop.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LanguageId {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
}

impl LanguageId {
    pub fn detect(path: &Path) -> Option<Self> {
        Some(match path.extension()?.to_str()? {
            "rs" => Self::Rust,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Self::JavaScript,
            _ => return None,
        })
    }

    /// Préfixe d'un commentaire de ligne.
    pub fn line_comment(self) -> &'static str {
        "//"
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TSX",
            Self::JavaScript => "JavaScript",
        }
    }
}

/// Catégories que le thème colore.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Highlight {
    Comment,
    String,
    Escape,
    Number,
    Constant,
    Keyword,
    Function,
    Macro,
    Type,
    Property,
    Builtin,
    Attribute,
    Operator,
    Punctuation,
    Label,
}

impl Highlight {
    /// D'après les noms de capture des requêtes Tree-sitter.
    fn from_capture(name: &str) -> Option<Self> {
        let first = name.split('.').next()?;
        Some(match (first, name) {
            (_, "function.macro") => Self::Macro,
            (_, "variable.builtin" | "type.builtin" | "function.builtin") => Self::Builtin,
            (_, "constant.builtin") => Self::Constant,
            (_, "string.special" | "escape") => Self::Escape,
            ("comment", _) => Self::Comment,
            ("string", _) => Self::String,
            ("number", _) => Self::Number,
            ("constant", _) => Self::Constant,
            ("keyword", _) => Self::Keyword,
            ("function", _) => Self::Function,
            ("type" | "constructor", _) => Self::Type,
            ("property", _) => Self::Property,
            ("attribute", _) => Self::Attribute,
            ("operator", _) => Self::Operator,
            ("punctuation", _) => Self::Punctuation,
            ("label", _) => Self::Label,
            _ => return None,
        })
    }
}

pub struct Grammar {
    language: Language,
    query: Query,
    /// Catégorie de chaque capture de la requête.
    kinds: Vec<Option<Highlight>>,
}

impl Grammar {
    /// Compilée une fois, à la première utilisation.
    pub fn get(id: LanguageId) -> &'static Grammar {
        static GRAMMARS: [OnceLock<Grammar>; 4] = [const { OnceLock::new() }; 4];
        GRAMMARS[id as usize].get_or_init(|| {
            let (language, query): (Language, String) = match id {
                LanguageId::Rust => (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into()),
                // Les requêtes TypeScript complètent celles de JavaScript.
                LanguageId::TypeScript => (
                    tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                    [tree_sitter_typescript::HIGHLIGHTS_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY].join("\n"),
                ),
                LanguageId::Tsx => (
                    tree_sitter_typescript::LANGUAGE_TSX.into(),
                    [
                        tree_sitter_typescript::HIGHLIGHTS_QUERY,
                        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                        tree_sitter_javascript::HIGHLIGHT_QUERY,
                    ]
                    .join("\n"),
                ),
                LanguageId::JavaScript => (
                    tree_sitter_javascript::LANGUAGE.into(),
                    [tree_sitter_javascript::JSX_HIGHLIGHT_QUERY, tree_sitter_javascript::HIGHLIGHT_QUERY].join("\n"),
                ),
            };
            let query = Query::new(&language, &query).expect("requête de coloration invalide");
            let kinds = query.capture_names().iter().map(|name| Highlight::from_capture(name)).collect();
            Grammar { language, query, kinds }
        })
    }

    /// Analyse complète, ou incrémentale si `old` est l'arbre précédent déjà
    /// mis à jour par `edit_tree`. À lancer hors du fil principal.
    pub fn parse(&self, rope: &Rope, old: Option<&Tree>) -> Option<Tree> {
        if rope.len_bytes() > MAX_BYTES {
            return None;
        }
        let mut parser = Parser::new();
        parser.set_language(&self.language).ok()?;
        let len = rope.len_bytes();
        parser.parse_with_options(
            &mut |offset: usize, _: Point| -> &[u8] {
                if offset >= len {
                    return &[];
                }
                let (chunk, start, _, _) = rope.chunk_at_byte(offset);
                &chunk.as_bytes()[offset - start..]
            },
            old,
            None,
        )
    }

    /// Couleurs de `range`, triées et sans chevauchement.
    pub fn highlights(&self, tree: &Tree, rope: &Rope, range: Range<usize>) -> Vec<(Range<usize>, Highlight)> {
        self.highlight_windows(tree, rope, &[range]).pop().unwrap_or_default()
    }

    /// Couleurs de chaque fenêtre (en général : la partie affichée de chaque
    /// ligne visible), triées. Les fenêtres doivent être triées.
    pub fn highlight_windows(
        &self,
        tree: &Tree,
        rope: &Rope,
        windows: &[Range<usize>],
    ) -> Vec<Vec<(Range<usize>, Highlight)>> {
        let len = rope.len_bytes();
        let windows: Vec<Range<usize>> = windows.iter().map(|w| w.start.min(len)..w.end.min(len)).collect();
        let (Some(first), Some(last)) = (windows.first(), windows.last()) else { return Vec::new() };
        // Une seule requête sur l'ensemble, sauf si une ligne immense (fichier
        // minifié) le rend trop grand : alors une requête par fenêtre.
        let captures = if last.end - first.start <= 256 * 1024 {
            vec![self.captures(tree, rope, first.start..last.end)]
        } else {
            windows.iter().map(|w| self.captures(tree, rope, w.clone())).collect()
        };
        windows
            .iter()
            .enumerate()
            .map(|(index, window)| {
                let found = if captures.len() == 1 { &captures[0] } else { &captures[index] };
                paint(found, window.clone())
            })
            .collect()
    }

    /// (début, fin, motif, catégorie) des nœuds touchant `range`, du plus large
    /// au plus étroit ; pour un même nœud, le premier motif en dernier.
    fn captures(&self, tree: &Tree, rope: &Rope, range: Range<usize>) -> Vec<(usize, usize, usize, Highlight)> {
        if range.is_empty() {
            return Vec::new();
        }
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(range);
        let len = rope.len_bytes();
        // Texte des nœuds, pour les prédicats comme #match?.
        let text = |node: Node| {
            let range = node.byte_range();
            rope.byte_slice(range.start.min(len)..range.end.min(len)).chunks().map(str::as_bytes)
        };
        let mut found = Vec::new();
        // `matches` plutôt que `captures` : ce dernier met les résultats en
        // attente pour les rendre dans l'ordre, ce qui coûte cher ; on trie ensuite.
        let mut matches = cursor.matches(&self.query, tree.root_node(), text);
        while let Some(matched) = matches.next() {
            for capture in matched.captures() {
                let Some(kind) = self.kinds[capture.index as usize] else { continue };
                let node = capture.node.byte_range();
                found.push((node.start, node.end, matched.pattern_index, kind));
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
        found
    }
}

/// Peint les captures sur `window` : l'intérieur l'emporte sur l'extérieur, et
/// pour un même nœud le premier motif de la requête.
fn paint(found: &[(usize, usize, usize, Highlight)], window: Range<usize>) -> Vec<(Range<usize>, Highlight)> {
    if window.is_empty() {
        return Vec::new();
    }
    let mut paint: Vec<Option<Highlight>> = vec![None; window.len()];
    for &(start, end, _, kind) in found {
        if end <= window.start || start >= window.end {
            continue;
        }
        let start = start.max(window.start) - window.start;
        let end = end.min(window.end) - window.start;
        paint[start..end].fill(Some(kind));
    }
    let mut spans = Vec::new();
    let mut index = 0;
    while index < paint.len() {
        let kind = paint[index];
        let start = index;
        while index < paint.len() && paint[index] == kind {
            index += 1;
        }
        if let Some(kind) = kind {
            spans.push((window.start + start..window.start + index, kind));
        }
    }
    spans
}

/// Reporte une modification du texte sur l'arbre, sans réanalyser.
pub fn edit_tree(tree: &mut Tree, change: &Change) {
    let point = |(row, column): (usize, usize)| Point { row, column };
    tree.edit(&InputEdit {
        start_byte: change.start,
        old_end_byte: change.old_end,
        new_end_byte: change.new_end,
        start_position: point(change.start_point),
        old_end_position: point(change.old_end_point),
        new_end_position: point(change.new_end_point),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use text::Document;

    fn colors(id: LanguageId, source: &str) -> Vec<(String, Highlight)> {
        let grammar = Grammar::get(id);
        let rope = Rope::from_str(source);
        let tree = grammar.parse(&rope, None).unwrap();
        grammar
            .highlights(&tree, &rope, 0..source.len())
            .into_iter()
            .map(|(range, kind)| (source[range].to_owned(), kind))
            .collect()
    }

    fn kind_of(found: &[(String, Highlight)], text: &str) -> Option<Highlight> {
        found.iter().find(|(t, _)| t == text).map(|(_, k)| *k)
    }

    #[test]
    fn detects_languages() {
        assert_eq!(LanguageId::detect(Path::new("a/main.rs")), Some(LanguageId::Rust));
        assert_eq!(LanguageId::detect(Path::new("App.tsx")), Some(LanguageId::Tsx));
        assert_eq!(LanguageId::detect(Path::new("x.mjs")), Some(LanguageId::JavaScript));
        assert_eq!(LanguageId::detect(Path::new("README.md")), None);
    }

    #[test]
    fn colors_rust() {
        let found = colors(
            LanguageId::Rust,
            "// note\nfn main() { let s = \"hé\\n\"; println!(\"{}\", 42); }\nstruct Point;\n",
        );
        assert_eq!(kind_of(&found, "// note"), Some(Highlight::Comment), "{found:?}");
        assert_eq!(kind_of(&found, "fn"), Some(Highlight::Keyword));
        assert_eq!(kind_of(&found, "main"), Some(Highlight::Function));
        assert_eq!(kind_of(&found, "\\n"), Some(Highlight::Escape));
        assert_eq!(kind_of(&found, "println!"), Some(Highlight::Macro));
        assert_eq!(kind_of(&found, "42"), Some(Highlight::Constant));
        assert_eq!(kind_of(&found, "Point"), Some(Highlight::Type));
    }

    #[test]
    fn colors_typescript() {
        let found = colors(
            LanguageId::TypeScript,
            "interface A { x: number }\nconst f = (a: A): string => `v${a.x}`; // fin\n",
        );
        assert_eq!(kind_of(&found, "interface"), Some(Highlight::Keyword), "{found:?}");
        assert_eq!(kind_of(&found, "const"), Some(Highlight::Keyword));
        assert_eq!(kind_of(&found, "number"), Some(Highlight::Builtin));
        assert_eq!(kind_of(&found, "A"), Some(Highlight::Type));
        assert_eq!(kind_of(&found, "// fin"), Some(Highlight::Comment));
        let tsx = colors(LanguageId::Tsx, "const v = <div className=\"a\">x</div>;\n");
        assert!(tsx.iter().any(|(t, _)| t == "\"a\""), "{tsx:?}");
    }

    #[test]
    fn incremental_parse_matches_a_full_parse() {
        let grammar = Grammar::get(LanguageId::Rust);
        let mut doc = Document::from_text("fn a() {}\nfn b() {}\n");
        let mut tree = grammar.parse(doc.rope(), None).unwrap();
        doc.replace(10..10, "/* c */ ");
        doc.replace(0..2, "pub fn");
        doc.undo();
        for change in doc.take_changes() {
            edit_tree(&mut tree, &change);
        }
        let incremental = grammar.parse(doc.rope(), Some(&tree)).unwrap();
        let full = grammar.parse(doc.rope(), None).unwrap();
        assert_eq!(incremental.root_node().to_sexp(), full.root_node().to_sexp());
        let len = doc.len();
        assert_eq!(
            grammar.highlights(&incremental, doc.rope(), 0..len),
            grammar.highlights(&full, doc.rope(), 0..len)
        );
    }

    #[test]
    fn windows_match_a_single_range() {
        let source = "fn a() { 1 }\n// x\nfn b() { \"s\" }\n";
        let grammar = Grammar::get(LanguageId::Rust);
        let rope = Rope::from_str(source);
        let tree = grammar.parse(&rope, None).unwrap();
        let windows = [0..12, 13..17, 18..32];
        let split = grammar.highlight_windows(&tree, &rope, &windows);
        let whole = grammar.highlights(&tree, &rope, 0..source.len());
        let joined: Vec<_> = split.into_iter().flatten().collect();
        assert_eq!(joined, whole);
    }

    #[test]
    fn partial_range_is_clipped() {
        let source = "/* long comment */ fn x() {}";
        let grammar = Grammar::get(LanguageId::Rust);
        let rope = Rope::from_str(source);
        let tree = grammar.parse(&rope, None).unwrap();
        assert_eq!(grammar.highlights(&tree, &rope, 3..7), [(3..7, Highlight::Comment)]);
    }
}
