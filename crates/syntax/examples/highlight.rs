//! Mesure le coût de la coloration d'un écran : `cargo run --release -p syntax --example highlight -- fichier.rs`

use std::time::Instant;
use syntax::{Grammar, LanguageId};
use text::Document;

fn main() {
    let path = std::env::args().nth(1).expect("chemin du fichier");
    let source = std::fs::read_to_string(&path).unwrap();
    let id = LanguageId::detect(path.as_ref()).expect("langue inconnue");
    let grammar = Grammar::get(id);
    let doc = Document::from_text(&source);
    let rope = doc.rope();
    let start = Instant::now();
    let tree = grammar.parse(rope, None).unwrap();
    println!("analyse complète : {:?}", start.elapsed());

    let all = 0..rope.len_bytes();
    let start = Instant::now();
    let spans = grammar.highlights(&tree, rope, all);
    println!("fichier entier ({} octets, {} couleurs) : {:?}", rope.len_bytes(), spans.len(), start.elapsed());
    // Un écran de 60 lignes, à plusieurs endroits du fichier.
    let lines = rope.len_lines();
    let mut times = Vec::new();
    for round in 0..200 {
        let first = (round * 37) % lines.saturating_sub(60).max(1);
        let windows: Vec<_> = (first..(first + 60).min(lines))
            .map(|line| {
                let start = rope.line_to_byte(line);
                start..rope.line_to_byte(line + 1)
            })
            .collect();
        let start = Instant::now();
        let spans = grammar.highlight_windows(&tree, rope, &windows);
        times.push(start.elapsed().as_micros());
        std::hint::black_box(spans);
    }
    times.sort();
    let mut whole = Vec::new();
    for round in 0..200 {
        let first = (round * 37) % lines.saturating_sub(60).max(1);
        let range = rope.line_to_byte(first)..rope.line_to_byte((first + 60).min(lines));
        let start = Instant::now();
        std::hint::black_box(grammar.highlight_windows(&tree, rope, &[range]));
        whole.push(start.elapsed().as_micros());
    }
    whole.sort();
    println!("même écran, une fenêtre : p50 {} µs, p95 {} µs", whole[100], whole[190]);
    println!("écran de 60 lignes : p50 {} µs, p95 {} µs, max {} µs", times[100], times[190], times[199]);
}
