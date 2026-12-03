//! Mesure la recherche dans un dossier :
//! `cargo run --release -p project --example search -- dossier texte`

use std::{sync::atomic::AtomicBool, time::Instant};
use text::search::{SearchOptions, SearchQuery};

fn main() {
    let mut args = std::env::args().skip(1);
    let root = std::path::PathBuf::from(args.next().expect("dossier"));
    let text = args.next().expect("texte cherché");
    let start = Instant::now();
    let files = project::list_files(&root);
    println!("{} fichiers listés en {:?}", files.len(), start.elapsed());
    let query = SearchQuery::new(&text, SearchOptions::default()).unwrap().unwrap();
    for _ in 0..3 {
        let start = Instant::now();
        let results = project::search::search_files(&root, &files, &query, &AtomicBool::new(false));
        println!(
            "{} résultats dans {} fichiers{} en {:?}",
            results.total,
            results.files.len(),
            if results.truncated { " (limite atteinte)" } else { "" },
            start.elapsed()
        );
    }
}
