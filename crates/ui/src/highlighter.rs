//! État de la coloration d'un éditeur : l'arbre suit chaque modification tout
//! de suite, et sa réanalyse se fait en tâche de fond.

use gpui::Context;
use std::sync::atomic::{AtomicU64, Ordering};
use syntax::{Grammar, LanguageId, Tree, edit_tree};
use text::Change;

use crate::editor::Editor;

pub(crate) struct Highlighter {
    /// Distingue les analyses d'un document rechargé de celles d'avant.
    id: u64,
    pub language: LanguageId,
    pub grammar: &'static Grammar,
    /// `None` avant la première analyse, ou fichier trop gros.
    pub tree: Option<Tree>,
    parsing: bool,
    /// Modifications faites pendant l'analyse en cours, à reporter sur son résultat.
    since_parse: Vec<Change>,
}

impl Highlighter {
    pub fn new(language: LanguageId) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { id, language, grammar: Grammar::get(language), tree: None, parsing: false, since_parse: Vec::new() }
    }
}

impl Editor {
    /// Choisit la langue d'après le chemin, et lance l'analyse si elle change.
    /// `reset` : le document a été remplacé, l'ancien arbre ne vaut plus rien.
    pub(crate) fn detect_language(&mut self, reset: bool, cx: &mut Context<Self>) {
        let language = self.path().and_then(LanguageId::detect);
        if !reset && self.highlighter.as_ref().map(|h| h.language) == language {
            return;
        }
        self.doc.take_changes();
        self.highlighter = language.map(Highlighter::new);
        self.reparse(cx);
    }

    /// Après toute modification du texte.
    pub(crate) fn text_changed(&mut self, cx: &mut Context<Self>) {
        let changes = self.doc.take_changes();
        self.find_text_changed(&changes, cx);
        let Some(highlighter) = &mut self.highlighter else { return };
        if let Some(tree) = &mut highlighter.tree {
            for change in &changes {
                edit_tree(tree, change);
            }
        }
        if highlighter.parsing {
            highlighter.since_parse.extend(changes);
        } else {
            self.reparse(cx);
        }
    }

    fn reparse(&mut self, cx: &mut Context<Self>) {
        let Some(highlighter) = &mut self.highlighter else { return };
        highlighter.parsing = true;
        let rope = self.doc.rope().clone();
        let old = highlighter.tree.clone();
        let (grammar, id) = (highlighter.grammar, highlighter.id);
        let parse = cx.background_executor().spawn(async move { grammar.parse(&rope, old.as_ref()) });
        cx.spawn(async move |this, cx| {
            let tree = parse.await;
            this.update(cx, |this, cx| {
                // Langue ou document changés entre-temps : résultat périmé.
                let Some(highlighter) = this.highlighter.as_mut().filter(|h| h.id == id) else {
                    return;
                };
                highlighter.parsing = false;
                let pending = std::mem::take(&mut highlighter.since_parse);
                highlighter.tree = tree.map(|mut tree| {
                    for change in &pending {
                        edit_tree(&mut tree, change);
                    }
                    tree
                });
                if !pending.is_empty() {
                    this.reparse(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
