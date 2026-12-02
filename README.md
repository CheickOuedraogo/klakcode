# KlakCode

IDE natif en Rust (GPUI), en développement. Édition, annulation et enregistrement
de fichiers en onglets ; l'explorateur, la palette et la recherche restent à faire.

```sh
cargo run --release -- chemin/du/fichier
cargo run --release -- --bench [fichier]   # latence, démarrage, mémoire
cargo test -p text
```

- `crates/text` : texte, curseur, sélection (sans interface)
- `crates/ui` : éditeur et rendu GPUI
- `crates/app` : fenêtre et démarrage

`Cargo.lock` part du verrou publié avec GPUI 0.2.2. Un `cargo update` complet casse la
compilation (`xattr` 0.2.3 ne compile plus avec les `libc` récents).

Licence : Apache-2.0
