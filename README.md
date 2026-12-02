# KlakCode

IDE natif en Rust. Prototype, étape 1.

Fenêtre, saisie et défilement avec GPUI. L'enregistrement, l'annulation et les
onglets arrivent à l'étape 2 : le prototype ne modifie jamais vos fichiers.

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
