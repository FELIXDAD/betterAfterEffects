use super::*;

fn folder(id: &str) -> Folder {
    Folder {
        id: id.into(),
        title: id.to_uppercase(),
        ..Folder::default()
    }
}

fn effect(name: &str) -> Entry {
    Entry::new(What::Effect(name.into()), name, name.to_lowercase())
}

/// blur { box, gauss { fine } }, mine {} (stays), top
fn tree() -> Arc<Tree> {
    let mut tree = Tree::default();
    tree.folder(folder("blur"), |t| {
        t.entry(effect("box"));
        t.folder(folder("gauss"), |t| t.entry(effect("fine")));
    });
    tree.folder(
        Folder {
            stays: true,
            ..folder("mine")
        },
        |_| {},
    );
    tree.entry(effect("top"));
    Arc::new(tree)
}

fn names(catalog: &Catalog) -> Vec<String> {
    let shown = catalog.shown.as_ref().unwrap();
    let name = |at: &usize| match &shown.tree.rows[*at].kind {
        Kind::Folder(f) => f.title.clone(),
        Kind::Entry(e) => e.name.clone(),
    };
    shown.rows.iter().map(name).collect()
}

/// Closed folders hide what is in them, a search opens the ones with something found.
#[test]
fn folders_open_and_a_search_finds_what_is_in_them() {
    let mut catalog = Catalog::default();
    let tree = tree();
    catalog.list(tree.clone());
    assert_eq!(names(&catalog), ["BLUR", "MINE", "top"]);
    catalog.set_open("blur", true);
    assert_eq!(names(&catalog), ["BLUR", "box", "GAUSS", "MINE", "top"]);
    // Open inside a closed one: not shown, and there again when that opens.
    catalog.set_open("gauss", true);
    catalog.set_open("blur", false);
    assert_eq!(names(&catalog), ["BLUR", "MINE", "top"]);
    catalog.set_open("blur", true);
    assert_eq!(
        names(&catalog),
        ["BLUR", "box", "GAUSS", "fine", "MINE", "top"]
    );
    catalog.set_open("blur", false);
    catalog.search = " Fine ".into();
    catalog.list(tree.clone());
    assert_eq!(names(&catalog), ["BLUR", "GAUSS", "fine", "MINE"]);
    catalog.search.clear();
    catalog.list(tree);
    assert_eq!(names(&catalog), ["BLUR", "MINE", "top"]);
}

/// Up / Down move through the entries as shown (search results too), past those that
/// cannot be used; Left / Right close and open the selection's folder.
#[test]
fn arrow_keys_move_the_selection() {
    let mut tree = Tree::default();
    tree.entry(effect("first"));
    tree.folder(folder("blur"), |t| {
        t.entry(effect("a"));
        t.entry(Entry {
            why_not: Some("no"),
            ..effect("missing")
        });
        t.entry(effect("b"));
    });
    let tree = Arc::new(tree);
    let mut catalog = Catalog::default();
    catalog.open.insert("blur".into());
    catalog.list(tree.clone());
    let look = Look::default();
    let mut press = |step: i32, fold: i32| {
        catalog.keys = Keys { step, fold };
        catalog.navigate(&look);
        let picked = catalog.picked.as_ref().and_then(|p| tree.at(p));
        let name = picked.map(|at| match &tree.rows[at].kind {
            Kind::Folder(f) => f.id.clone(),
            Kind::Entry(e) => e.name.clone(),
        });
        (name.unwrap_or_default(), catalog.open.contains("blur"))
    };
    assert_eq!(press(1, 0), ("first".into(), true));
    assert_eq!(press(1, 0), ("a".into(), true));
    assert_eq!(press(5, 0), ("b".into(), true));
    assert_eq!(press(-1, 0), ("a".into(), true));
    assert_eq!(press(0, -1), ("a".into(), false));
    // The selection is out of sight: the keys begin anew.
    assert_eq!(press(1, 0), ("first".into(), false));
}

/// One entry in two folders is selected in the one it was clicked in.
#[test]
fn an_entry_in_two_folders_is_selected_once() {
    let mut tree = Tree::default();
    for id in ["all", "mine"] {
        tree.folder(folder(id), |t| t.entry(effect("glow")));
    }
    let picked = tree.name(3);
    assert_eq!(tree.at(&picked), Some(3));
    assert!(!tree.is(1, &picked));
}
