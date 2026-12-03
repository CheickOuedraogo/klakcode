# KlakCode

IDE natif en Rust (GPUI), en développement. Édition, annulation et enregistrement
de fichiers en onglets, explorateur de fichiers, palette de commandes, ouverture
rapide, coloration syntaxique (Rust, TypeScript, TSX, JavaScript), recherche dans
le fichier (avec remplacement) et dans tout le dossier.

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
| Ctrl+B | Afficher ou masquer la barre latérale |
| Ctrl+Maj+E | Aller dans l'explorateur (Échap pour revenir à l'éditeur) |
| Ctrl+K puis Ctrl+O | Ouvrir un dossier |
| Ctrl+F | Rechercher dans le fichier (Entrée / Maj+Entrée ou F3 / Maj+F3 : suivante / précédente) |
| Ctrl+H | Remplacer dans le fichier (Tab passe d'un champ à l'autre, Entrée remplace, Ctrl+Alt+Entrée remplace tout) |
| Ctrl+Maj+F | Rechercher dans le dossier (↑ ↓ puis Entrée pour ouvrir un résultat) |
| Alt+C · Alt+W · Alt+R | Respecter la casse · mot entier · expression régulière |
| Ctrl+← / → · Ctrl+Retour / Suppr | Mot précédent / suivant · effacer un mot (Option sur macOS) |
| Double clic · triple clic | Sélectionner le mot · la ligne |
| Tab · Maj+Tab | Indenter · désindenter (sur plusieurs lignes sélectionnées) |
| Ctrl+/ | Commenter ou décommenter les lignes |
| Alt+↑ / ↓ · Alt+Maj+↑ / ↓ | Déplacer · dupliquer les lignes |
| Ctrl+Maj+K | Supprimer les lignes |
| Ctrl+G | Aller à la ligne (`:ligne` ou `:ligne:colonne` dans la palette) |
| Ctrl+O · Ctrl+N · Ctrl+W | Ouvrir un fichier · nouvel onglet · fermer l'onglet |

Sur macOS, Cmd remplace Ctrl, et Cmd+Alt+F ouvre le remplacement ; Cmd+G et Cmd+Maj+G passent d'une occurrence à
l'autre, et les options de recherche sont sur Cmd+Alt+C, W et R.

- `crates/text` : texte, curseur, sélection, recherche (sans interface)
- `crates/project` : arbre des fichiers, surveillance du disque, liste des fichiers,
  recherche floue et recherche dans les fichiers (sans interface)
- `crates/syntax` : coloration avec Tree-sitter, analyse incrémentale (sans interface)
- `crates/ui` : éditeur, explorateur et rendu GPUI
- `crates/app` : fenêtre et démarrage

`Cargo.lock` part du verrou publié avec GPUI 0.2.2. Un `cargo update` complet casse la
compilation (`xattr` 0.2.3 ne compile plus avec les `libc` récents).

Licence : Apache-2.0
