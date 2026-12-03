//! Interface pilotée au clavier sur la plateforme de test de GPUI.

use crate::{Workspace, workspace::real_path};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{fs, path::PathBuf};

/// Dossier temporaire supprimé à la fin du test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("klakcode-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        for dir in ["src/ui", "docs", ".git"] {
            fs::create_dir_all(path.join(dir)).unwrap();
        }
        for file in ["src/main.rs", "src/ui/mod.rs", "docs/note2.md", "docs/note10.md", "README.md"] {
            fs::write(path.join(file), file).unwrap();
        }
        Self(real_path(&path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn setup(cx: &mut TestAppContext, paths: Vec<PathBuf>) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(crate::bind_keys);
    let (workspace, cx) = cx.add_window_view(|window, cx| Workspace::new(paths, window, cx));
    cx.run_until_parked();
    (workspace, cx)
}

/// Lignes de l'explorateur, indentées, avec « > » devant la sélection.
fn rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.update(cx, |workspace, cx| workspace.explorer_rows(cx))
}

fn tabs(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Option<PathBuf>> {
    workspace.update(cx, |workspace, cx| workspace.tab_paths(cx))
}

#[gpui::test]
fn keyboard_navigation_opens_a_file(cx: &mut TestAppContext) {
    let folder = Folder::new("nav");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    assert_eq!(rows(&workspace, cx), ["docs", "src", "README.md"]);

    cx.simulate_keystrokes("ctrl-shift-e down down right");
    assert_eq!(rows(&workspace, cx), ["docs", "> src", "  ui", "  main.rs", "README.md"]);

    // Droite sur un dossier ouvert : premier enfant. Gauche : retour au parent.
    cx.simulate_keystrokes("right left left");
    assert_eq!(rows(&workspace, cx), ["docs", "> src", "README.md"]);

    cx.simulate_keystrokes("right down down enter");
    assert_eq!(tabs(&workspace, cx), [Some(folder.0.join("src/main.rs"))]);
    // Le focus est passé à l'éditeur : « down » n'agit plus sur l'arbre.
    cx.simulate_keystrokes("down");
    assert_eq!(rows(&workspace, cx), ["docs", "src", "  ui", "  > main.rs", "README.md"]);
}

#[gpui::test]
fn opened_file_is_revealed(cx: &mut TestAppContext) {
    let folder = Folder::new("reveal");
    let file = folder.0.join("src/ui/mod.rs");
    let (workspace, cx) = setup(cx, vec![folder.0.clone(), file.clone()]);
    assert_eq!(tabs(&workspace, cx), [Some(file)]);
    assert_eq!(rows(&workspace, cx), ["docs", "src", "  ui", "    > mod.rs", "  main.rs", "README.md"]);
}

#[gpui::test]
fn natural_order_and_hidden_names(cx: &mut TestAppContext) {
    let folder = Folder::new("order");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-shift-e down enter");
    assert_eq!(rows(&workspace, cx), ["> docs", "  note2.md", "  note10.md", "src", "README.md"]);
}

#[gpui::test]
fn refresh_sees_new_files(cx: &mut TestAppContext) {
    let folder = Folder::new("refresh");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    fs::write(folder.0.join("nouveau.rs"), "").unwrap();
    fs::remove_dir_all(folder.0.join("docs")).unwrap();
    workspace.update(cx, |workspace, cx| workspace.refresh_explorer(cx));
    cx.run_until_parked();
    assert_eq!(rows(&workspace, cx), ["src", "nouveau.rs", "README.md"]);
}

#[gpui::test]
fn escape_and_toggle(cx: &mut TestAppContext) {
    let folder = Folder::new("toggle");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    // Échap rend la main à l'éditeur : la frappe suivante est du texte.
    cx.simulate_keystrokes("ctrl-shift-e escape");
    cx.simulate_input("x");
    let typed = workspace.update(cx, |workspace, cx| workspace.active_editor().read(cx).is_dirty());
    assert!(typed);

    cx.simulate_keystrokes("ctrl-b");
    assert!(!workspace.read_with(cx, |workspace, _| workspace.explorer_visible()));
    cx.simulate_keystrokes("ctrl-shift-e");
    assert!(workspace.read_with(cx, |workspace, _| workspace.explorer_visible()));
}

#[gpui::test]
fn open_folder_replaces_the_root(cx: &mut TestAppContext) {
    let folder = Folder::new("root");
    let file = folder.0.join("src/ui/mod.rs");
    let (workspace, cx) = setup(cx, vec![file]);
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.open_folder(folder.0.join("src"), window, cx)
    });
    cx.run_until_parked();
    // L'onglet actif reste montré dans le nouveau dossier.
    assert_eq!(rows(&workspace, cx), ["ui", "  > mod.rs", "main.rs"]);
}

#[gpui::test]
fn disk_changes_update_the_tree(cx: &mut TestAppContext) {
    let folder = Folder::new("watch");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-shift-e down down right");
    fs::write(folder.0.join("src/lib.rs"), "").unwrap();
    fs::rename(folder.0.join("README.md"), folder.0.join("LISEZMOI.md")).unwrap();
    // Les événements arrivent d'un autre fil, puis l'attente de regroupement.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let expected = ["docs", "> src", "  ui", "  lib.rs", "  main.rs", "LISEZMOI.md"];
    while rows(&workspace, cx) != expected && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.executor().advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    assert_eq!(rows(&workspace, cx), expected);
}

fn palette(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    workspace.update(cx, |workspace, cx| workspace.palette_rows(cx))
}

#[gpui::test]
fn command_palette_runs_a_command(cx: &mut TestAppContext) {
    let folder = Folder::new("commands");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-shift-p");
    let all = palette(&workspace, cx).unwrap();
    assert!(all.iter().any(|row| row.contains("Fichier : Enregistrer [Ctrl+S]")), "{all:#?}");
    assert!(all.iter().any(|row| row.contains("Fichier : Ouvrir un dossier… [Ctrl+K Ctrl+O]")), "{all:#?}");
    // Accents et majuscules ignorés.
    cx.simulate_input("onglet precedent");
    assert_eq!(palette(&workspace, cx).unwrap()[0], "> Affichage : Onglet précédent [Ctrl+Pg.Préc]");

    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(">nouvel ong");
    assert_eq!(palette(&workspace, cx).unwrap(), ["> Fichier : Nouvel onglet [Ctrl+N]"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(palette(&workspace, cx), None);
    assert_eq!(tabs(&workspace, cx).len(), 2);
}

#[gpui::test]
fn escape_returns_to_the_editor(cx: &mut TestAppContext) {
    let folder = Folder::new("escape");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.simulate_input("abc");
    cx.simulate_keystrokes("escape");
    assert_eq!(palette(&workspace, cx), None);
    cx.simulate_input("x");
    let typed = workspace.update(cx, |workspace, cx| workspace.active_editor().read(cx).is_dirty());
    assert!(typed);
}

#[gpui::test]
fn commands_depend_on_focus(cx: &mut TestAppContext) {
    let folder = Folder::new("context");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    // Depuis l'explorateur, pas de commande d'édition.
    cx.simulate_keystrokes("ctrl-shift-e ctrl-shift-p");
    let rows = palette(&workspace, cx).unwrap();
    assert!(!rows.iter().any(|row| row.contains("Enregistrer")), "{rows:#?}");
    assert!(rows.iter().any(|row| row.contains("Nouvel onglet")), "{rows:#?}");
}

#[gpui::test]
fn quick_open_finds_a_file(cx: &mut TestAppContext) {
    let folder = Folder::new("quick");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-p");
    // .git est sauté, les fichiers cachés listés.
    assert_eq!(
        palette(&workspace, cx).unwrap(),
        ["> README.md", "docs/note10.md", "docs/note2.md", "src/main.rs", "src/ui/mod.rs"]
    );
    cx.simulate_input("uimod");
    assert_eq!(palette(&workspace, cx).unwrap(), ["> src/ui/mod.rs"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(tabs(&workspace, cx), [Some(folder.0.join("src/ui/mod.rs"))]);

    // « > » passe aux commandes, l'effacer revient aux fichiers.
    cx.simulate_keystrokes("ctrl-p");
    cx.simulate_input(">");
    assert!(palette(&workspace, cx).unwrap().iter().any(|row| row.contains("Nouvel onglet")));
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("down enter");
    assert_eq!(tabs(&workspace, cx).len(), 2);
}

#[gpui::test]
fn enter_before_results_opens_the_best_match(cx: &mut TestAppContext) {
    let folder = Folder::new("early");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-p");
    // Frappe et Entrée sans laisser la recherche finir entre les deux.
    workspace.update_in(cx, |workspace, window, cx| workspace.type_in_palette("main", window, cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(tabs(&workspace, cx), [Some(folder.0.join("src/main.rs"))]);
}

#[gpui::test]
fn rust_files_are_colored_and_follow_edits(cx: &mut TestAppContext) {
    use syntax::Highlight;
    let folder = Folder::new("colors");
    let file = folder.0.join("src/lib.rs");
    fs::write(&file, "fn main() {}\n").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);
    let colors = workspace.update(cx, |workspace, cx| workspace.active_colors(cx));
    assert!(colors.contains(&("fn".into(), Highlight::Keyword)), "{colors:?}");
    assert!(colors.contains(&("main".into(), Highlight::Function)), "{colors:?}");

    // Un commentaire tapé en tête : tout le reste de la ligne devient commentaire.
    cx.simulate_keystrokes("ctrl-home");
    cx.simulate_input("// ");
    let colors = workspace.update(cx, |workspace, cx| workspace.active_colors(cx));
    assert_eq!(colors, [("// fn main() {}".into(), Highlight::Comment)]);

    cx.simulate_keystrokes("ctrl-z");
    let colors = workspace.update(cx, |workspace, cx| workspace.active_colors(cx));
    assert!(colors.contains(&("fn".into(), Highlight::Keyword)), "{colors:?}");
}

#[gpui::test]
fn plain_text_is_not_colored(cx: &mut TestAppContext) {
    let folder = Folder::new("plain");
    let (workspace, cx) = setup(cx, vec![folder.0.join("README.md")]);
    let colors = workspace.update(cx, |workspace, cx| workspace.active_colors(cx));
    assert!(colors.is_empty());
}

type FindState = (String, Option<(Vec<String>, Option<usize>)>);

fn find(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> FindState {
    workspace.update(cx, |workspace, cx| workspace.find_state(cx))
}

fn found(selected: &str, matches: &[&str], current: Option<usize>) -> FindState {
    (selected.into(), Some((matches.iter().map(|m| m.to_string()).collect(), current)))
}

#[gpui::test]
fn find_moves_between_matches(cx: &mut TestAppContext) {
    let folder = Folder::new("find");
    let file = folder.0.join("notes.txt");
    fs::write(&file, "un deux un\ntrois Un\n").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);

    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("un");
    // Sans casse par défaut ; la première après le curseur est sélectionnée.
    assert_eq!(find(&workspace, cx), found("un", &["un", "un", "Un"], Some(0)));
    cx.simulate_keystrokes("enter");
    assert_eq!(find(&workspace, cx).1.unwrap().1, Some(1));
    cx.simulate_keystrokes("enter enter");
    assert_eq!(find(&workspace, cx), found("un", &["un", "un", "Un"], Some(0)));
    // En arrière depuis la première : retour à la dernière.
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(find(&workspace, cx), found("Un", &["un", "un", "Un"], Some(2)));

    // Respecter la casse : « Un » ne compte plus.
    cx.simulate_keystrokes("alt-c");
    assert_eq!(find(&workspace, cx), found("un", &["un", "un"], Some(0)));

    // Les touches de déplacement restent dans la barre.
    cx.simulate_keystrokes("tab up down pagedown");
    let dirty = workspace.update(cx, |workspace, cx| workspace.active_editor().read(cx).is_dirty());
    assert!(!dirty);

    // Échap ferme la barre et rend le focus au texte, sélection comprise.
    cx.simulate_keystrokes("escape");
    assert_eq!(find(&workspace, cx), ("un".into(), None));
    cx.simulate_input("1");
    let text = workspace.update(cx, |workspace, cx| {
        let editor = workspace.active_editor().read(cx);
        editor.doc.slice(0..editor.doc.len())
    });
    assert_eq!(text, "1 deux un\ntrois Un\n");

    // F3 rouvre la barre sur la recherche précédente, après le curseur.
    cx.simulate_keystrokes("f3");
    assert_eq!(find(&workspace, cx), found("un", &["un"], Some(0)));
}

#[gpui::test]
fn find_starts_from_the_selection_and_follows_edits(cx: &mut TestAppContext) {
    let folder = Folder::new("find-edit");
    let file = folder.0.join("notes.txt");
    fs::write(&file, "alpha beta\nalpha\n").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);

    cx.simulate_keystrokes("shift-right shift-right shift-right shift-right shift-right ctrl-f");
    assert_eq!(find(&workspace, cx), found("alpha", &["alpha", "alpha"], Some(0)));

    // Un ajout avant les occurrences les décale tout de suite…
    workspace.update(cx, |workspace, cx| workspace.edit_active(0..0, "alpha ", cx));
    assert_eq!(find(&workspace, cx).1.unwrap().0, ["alpha", "alpha"]);
    // … et la recherche refaite un peu plus tard voit la nouvelle.
    cx.executor().advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(find(&workspace, cx).1.unwrap().0, ["alpha", "alpha", "alpha"]);
}

#[gpui::test]
fn find_with_whole_words_and_regex(cx: &mut TestAppContext) {
    let folder = Folder::new("find-regex");
    let file = folder.0.join("notes.txt");
    fs::write(&file, "let lettre = 12;\nlet x = 345;\n").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);

    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("let");
    assert_eq!(find(&workspace, cx).1.unwrap().0, ["let", "let", "let"]);
    cx.simulate_keystrokes("alt-w");
    assert_eq!(find(&workspace, cx).1.unwrap().0, ["let", "let"]);

    cx.simulate_keystrokes("alt-w alt-r ctrl-a");
    cx.simulate_input(r"\d+");
    assert_eq!(find(&workspace, cx).1.unwrap().0, ["12", "345"]);
    // Expression invalide : aucune occurrence, pas de plantage.
    cx.simulate_input("(");
    assert_eq!(find(&workspace, cx).1.unwrap().0, Vec::<String>::new());
}

fn search_rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.executor().advance_clock(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    workspace.update(cx, |workspace, cx| workspace.search_rows(cx))
}

#[gpui::test]
fn find_in_files_opens_the_match(cx: &mut TestAppContext) {
    let folder = Folder::new("project-search");
    fs::write(folder.0.join("src/main.rs"), "fn main() {\n    let cible = 1;\n}\n").unwrap();
    fs::write(folder.0.join("docs/note2.md"), "Cible ici, cible là\n").unwrap();
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);

    cx.simulate_keystrokes("ctrl-shift-f");
    cx.simulate_input("cible");
    assert_eq!(
        search_rows(&workspace, cx),
        [
            "3 résultats dans 2 fichiers",
            "docs/note2.md (2)",
            "  > 1: Cible ici, cible là",
            "src/main.rs (1)",
            "  2: let cible = 1;",
        ]
    );

    // Respecter la casse : la majuscule ne compte plus.
    cx.simulate_keystrokes("alt-c");
    assert_eq!(search_rows(&workspace, cx)[0], "2 résultats dans 2 fichiers");

    // Flèches puis Entrée : le fichier s'ouvre, l'occurrence sélectionnée.
    cx.simulate_keystrokes("down down enter");
    assert_eq!(tabs(&workspace, cx), [Some(folder.0.join("src/main.rs"))]);
    let selection = workspace.update(cx, |workspace, cx| workspace.active_selection(cx));
    assert_eq!(selection, (1, "cible".into()));

    // Échap depuis le panneau rend la main à l'éditeur.
    cx.simulate_keystrokes("ctrl-shift-f escape");
    cx.simulate_input("x");
    let dirty = workspace.update(cx, |workspace, cx| workspace.active_editor().read(cx).is_dirty());
    assert!(dirty);
}

#[gpui::test]
fn find_in_files_reports_errors_and_empty_results(cx: &mut TestAppContext) {
    let folder = Folder::new("project-search-empty");
    let (workspace, cx) = setup(cx, vec![folder.0.clone()]);
    cx.simulate_keystrokes("ctrl-shift-f");
    cx.simulate_input("introuvable");
    assert_eq!(search_rows(&workspace, cx), ["Aucun résultat"]);
    cx.simulate_keystrokes("alt-r ctrl-a");
    cx.simulate_input("(");
    let rows = search_rows(&workspace, cx);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains("unclosed"), "{rows:?}");
}

#[gpui::test]
fn word_keys_move_select_and_delete(cx: &mut TestAppContext) {
    let (workspace, cx) = setup(cx, Vec::new());
    cx.simulate_input("let valeur = calcul(1);");
    let text = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.update(cx, |workspace, cx| {
            let editor = workspace.active_editor().read(cx);
            editor.doc.slice(0..editor.doc.len())
        })
    };
    // Ctrl+Retour efface « ; » puis « (1) » mot par mot.
    cx.simulate_keystrokes("ctrl-backspace");
    assert_eq!(text(&workspace, cx), "let valeur = calcul(1");
    cx.simulate_keystrokes("ctrl-backspace ctrl-backspace");
    assert_eq!(text(&workspace, cx), "let valeur = calcul");
    // Ctrl+Maj+← sélectionne le mot précédent ; la frappe le remplace.
    cx.simulate_keystrokes("ctrl-shift-left");
    cx.simulate_input("somme");
    assert_eq!(text(&workspace, cx), "let valeur = somme");
    // Ctrl+← ← puis Ctrl+Suppr : le mot sous le curseur, depuis son début.
    cx.simulate_keystrokes("ctrl-left ctrl-left ctrl-left ctrl-delete");
    assert_eq!(text(&workspace, cx), "let  = somme");
}

fn active_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.update(cx, |workspace, cx| {
        let editor = workspace.active_editor().read(cx);
        editor.doc.slice(0..editor.doc.len())
    })
}

#[gpui::test]
fn replace_one_by_one_then_all(cx: &mut TestAppContext) {
    let (workspace, cx) = setup(cx, Vec::new());
    cx.simulate_input("chat, chat, chat, chat");
    cx.simulate_keystrokes("ctrl-home ctrl-h");
    cx.simulate_input("chat");
    // Tab passe au champ « Remplacer » ; Entrée remplace et va à la suivante.
    cx.simulate_keystrokes("tab");
    cx.simulate_input("chien");
    cx.simulate_keystrokes("enter");
    assert_eq!(active_text(&workspace, cx), "chien, chat, chat, chat");
    assert_eq!(find(&workspace, cx).0, "chat");
    cx.simulate_keystrokes("enter");
    assert_eq!(active_text(&workspace, cx), "chien, chien, chat, chat");

    // Tout remplacer : une seule annulation le défait.
    cx.simulate_keystrokes("ctrl-alt-enter");
    assert_eq!(active_text(&workspace, cx), "chien, chien, chien, chien");
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(active_text(&workspace, cx), "chien, chien, chat, chat");
}

#[gpui::test]
fn replace_with_regex_groups(cx: &mut TestAppContext) {
    let (workspace, cx) = setup(cx, Vec::new());
    cx.simulate_input("a=1; b=22;");
    cx.simulate_keystrokes("ctrl-h alt-r");
    cx.simulate_input(r"(\w)=(\d+)");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("$2:$1");
    cx.simulate_keystrokes("ctrl-alt-enter");
    assert_eq!(active_text(&workspace, cx), "1:a; 22:b;");
}

#[gpui::test]
fn line_editing_keys(cx: &mut TestAppContext) {
    let folder = Folder::new("lines");
    let file = folder.0.join("src/lib.rs");
    fs::write(&file, "").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);
    // Entrée garde l'indentation, et en ajoute une après « { ».
    cx.simulate_input("fn f() {");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("a();");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("b();");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    a();\n    b();");

    // Ctrl+/ commente, Alt+↑ monte la ligne, Alt+Maj+↓ la duplique.
    cx.simulate_keystrokes("ctrl-/");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    a();\n    // b();");
    cx.simulate_keystrokes("alt-up");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    // b();\n    a();");
    cx.simulate_keystrokes("alt-shift-down");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    // b();\n    // b();\n    a();");
    // Ctrl+Maj+K supprime ; Maj+Tab désindente.
    cx.simulate_keystrokes("ctrl-shift-k shift-tab");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    // b();\na();");
    // Une annulation par opération.
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(active_text(&workspace, cx), "fn f() {\n    // b();\n    // b();\n    a();");

    // Tab sur plusieurs lignes : elles sont indentées, rien n'est remplacé.
    cx.simulate_keystrokes("ctrl-a tab");
    assert_eq!(active_text(&workspace, cx), "    fn f() {\n        // b();\n        // b();\n        a();");
}

#[gpui::test]
fn go_to_line_from_the_palette(cx: &mut TestAppContext) {
    let folder = Folder::new("goto");
    let file = folder.0.join("notes.txt");
    fs::write(&file, "un\ndeux\ntrois\n").unwrap();
    let (workspace, cx) = setup(cx, vec![file]);
    cx.simulate_keystrokes("ctrl-g");
    cx.simulate_input("9");
    assert_eq!(palette(&workspace, cx).unwrap(), ["?"]);
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("3:2");
    assert_eq!(palette(&workspace, cx).unwrap(), [":3:2"]);
    cx.simulate_keystrokes("enter");
    assert_eq!(palette(&workspace, cx), None);
    cx.simulate_input("X");
    assert_eq!(active_text(&workspace, cx), "un\ndeux\ntXrois\n");
}
