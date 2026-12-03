# KlakCode

IDE natif en Rust (GPUI), en développement. Édition, annulation et enregistrement
de fichiers en onglets, explorateur de fichiers, palette de commandes, ouverture
rapide et coloration syntaxique (Rust, TypeScript, TSX, JavaScript) ; la recherche
reste à faire.

```sh
cargo run --release -- [dossier] [fichiers…]
cargo run --release -- --bench [fichier]   # latence, démarrage, mémoire
cargo test -p text -p project -p syntax -p ui
```

Sans dossier en argument, l'explorateur s'ouvre sur le dossier courant, sauf le
dossier personnel.

| Raccourci | Action |
|---|---|
| Ctrl+Maj+P ou F1 | Palette de commandes |
| Ctrl+P | Ouvrir un fichier du dossier par son nom (taper `>` passe aux commandes) |
| Ctrl+B | Afficher ou masquer l'explorateur |
| Ctrl+Maj+E | Aller dans l'explorateur (Échap pour revenir à l'éditeur) |
| Ctrl+K puis Ctrl+O | Ouvrir un dossier |
| Ctrl+O · Ctrl+N · Ctrl+W | Ouvrir un fichier · nouvel onglet · fermer l'onglet |

Sur macOS, Cmd remplace Ctrl.

- `crates/text` : texte, curseur, sélection (sans interface)
- `crates/project` : arbre des fichiers, surveillance du disque, liste des fichiers
  et recherche floue (sans interface)
- `crates/syntax` : coloration avec Tree-sitter, analyse incrémentale (sans interface)
- `crates/ui` : éditeur, explorateur et rendu GPUI
- `crates/app` : fenêtre et démarrage

`Cargo.lock` part du verrou publié avec GPUI 0.2.2. Un `cargo update` complet casse la
compilation (`xattr` 0.2.3 ne compile plus avec les `libc` récents).

Licence : Apache-2.0
