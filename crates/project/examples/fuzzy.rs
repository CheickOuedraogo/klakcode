//! Mesure : `cargo run --release -p project --example fuzzy -- <dossier> <requête>…`

use std::{path::PathBuf, time::Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(args.next().expect("dossier"));
    let started = Instant::now();
    let files = project::list_files(&root);
    println!("{} fichiers listés en {:?}", files.len(), started.elapsed());
    for query in args {
        let started = Instant::now();
        let mut prepared = project::Query::new(&query);
        let mut found: Vec<_> = files
            .iter()
            .filter_map(|f| {
                let base = f.rfind('/').map_or(0, |i| i + 1);
                Some((prepared.score(f, Some(base))?.score, f))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        println!("« {query} » : {} trouvés en {:?}, premier : {:?}", found.len(), started.elapsed(), found.first().map(|f| f.1));
    }
}
