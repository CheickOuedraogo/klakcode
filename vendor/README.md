# Dépendances modifiées

## gpui 0.2.2

Copie du crate publié sur crates.io (Apache-2.0, © Zed Industries, voir
`gpui/LICENSE-APACHE`). Le commit qui ajoute `vendor/gpui` est la copie exacte ;
les modifications suivantes sont visibles dans l'historique git :

- `src/platform/linux/font_index.rs` (nouveau) : index des polices système en cache
  (`$XDG_CACHE_HOME/gpui/font-index`). Sans lui, chaque démarrage analysait toutes les
  polices installées, soit 1,5 s à froid sur un millier de fichiers. L'index est
  refait quand un dossier de polices change.
- `src/platform/linux/text_system.rs` : utilise cet index.
- `src/gpui.rs`, `src/platform/blade/blade_context.rs`, `src/window.rs` :
  `startup_trace`, qui affiche les étapes du démarrage si `KLAK_TRACE` est défini,
  et `font_index_self_test`, appelé par `crates/ui/tests/font_index.rs`.
- `src/text_system.rs` (`layout_line`) : la police d'une passe identique à celle de
  la passe précédente n'est pas recherchée à nouveau. Une ligne colorée compte une
  passe par couleur, presque toujours dans la même police.
