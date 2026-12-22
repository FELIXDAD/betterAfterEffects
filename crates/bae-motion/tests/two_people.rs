//! Two people who make layers of the same name at once: each one's undo and
//! redo are of their own, and both see the same project.

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, SublayerId, Value};
use serde_json::{Value as Json, json};

struct Person {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

fn root() -> SublayerId {
    SublayerId::root()
}

impl Person {
    fn new(name: &str) -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        Person {
            stage: Stage::new(),
            reg,
            author: AuthorId::new(&format!("user:{name}")).unwrap(),
        }
    }

    fn run(&mut self, id: &str, p: Json) -> Json {
        let out = self.reg.execute(&mut self.stage, &self.author, id, p);
        out.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn takes(&mut self, other: &Person) {
        let has = self.stage.sublayer(&root()).unwrap().version();
        let layer = other.stage.sublayer(&root()).unwrap();
        let update = layer.export_updates(&has).unwrap();
        self.stage.import_updates(&root(), &update).unwrap();
    }

    fn text(&self) -> String {
        serde_json::to_string_pretty(&self.stage.flatten()).unwrap()
    }

    /// Each layer with whose it is (its `comment`).
    fn layers(&self, comp: &PrimPath) -> Vec<(String, String)> {
        bae_motion::query::comp_layers(&self.stage, comp)
            .iter()
            .map(|p| {
                let v = self.stage.prim(p).unwrap();
                let whose = v
                    .value("comment")
                    .and_then(|v| v.as_str().map(str::to_owned));
                (p.name().to_owned(), whose.unwrap_or_default())
            })
            .collect()
    }
}

fn exchange(a: &mut Person, b: &mut Person) {
    a.takes(b);
    b.takes(a);
}

/// A null and a solid parented to it, called the same whoever makes them.
fn null_and_solid(who: &mut Person, comp: &PrimPath, whose: &str, red: f64) {
    let mut make = |kind: &str| {
        let made = who.run(
            "layer.create",
            json!({"comp": comp, "kind": kind, "name": kind, "color": [red, 0.0, 0.0, 1.0]}),
        );
        let path = made["path"].clone();
        let value = json!({"type": "string", "value": whose});
        who.run(
            "attr.set",
            json!({"path": path, "attr": "comment", "value": value}),
        );
        path
    };
    let (parent, child) = (make("null"), make("solid"));
    who.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent}),
    );
}

/// Two people make layers of the same name at once: each one's undo and redo
/// are of their own layers, and after every exchange both see the same.
#[test]
fn undo_after_the_same_names_at_once_is_of_ones_own() {
    // Whose layers come first is up to their documents' numbers.
    for round in 0..8 {
        let (mut a, mut b) = (Person::new("a"), Person::new("b"));
        let film = json!({"width": 64, "height": 36, "fps": 30, "name": "Film"});
        let comp = a.run("comp.create", film)["path"].clone();
        let comp: PrimPath = serde_json::from_value(comp).unwrap();
        a.run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "name": "first"}),
        );
        exchange(&mut a, &mut b);
        null_and_solid(&mut a, &comp, "a", 1.0);
        null_and_solid(&mut b, &comp, "b", 0.0);
        let whose = |p: &Person| -> Vec<String> {
            let mut l: Vec<_> = p.layers(&comp).into_iter().map(|(_, w)| w).collect();
            l.sort();
            l
        };
        let same = |a: &Person, b: &Person, when: &str| {
            assert_eq!(a.text(), b.text(), "{when}, round {round}");
        };
        exchange(&mut a, &mut b);
        same(&a, &b, "both made");
        for _ in 0..5 {
            a.stage.undo(&a.author.clone()).unwrap();
        }
        assert_eq!(whose(&a), ["", "b", "b"], "round {round}");
        exchange(&mut a, &mut b);
        same(&a, &b, "a's undone");
        for _ in 0..5 {
            a.stage.redo(&a.author.clone()).unwrap();
        }
        assert_eq!(whose(&a), ["", "a", "a", "b", "b"], "round {round}");
        exchange(&mut a, &mut b);
        same(&a, &b, "a's redone");
        for _ in 0..5 {
            b.stage.undo(&b.author.clone()).unwrap();
        }
        assert_eq!(whose(&b), ["", "a", "a"], "round {round}");
        exchange(&mut a, &mut b);
        same(&a, &b, "b's undone");
        for _ in 0..5 {
            a.stage.undo(&a.author.clone()).unwrap();
        }
        assert_eq!(whose(&a), [""], "round {round}");
        exchange(&mut a, &mut b);
        same(&a, &b, "all undone");
    }
}

/// A film with one layer, open at two people's.
fn film() -> (Person, Person, Json, Json) {
    let (mut a, mut b) = (Person::new("a"), Person::new("b"));
    let film = json!({"width": 64, "height": 36, "fps": 30, "name": "Film"});
    let comp = a.run("comp.create", film)["path"].clone();
    let layer = json!({"comp": comp, "kind": "shape", "name": "L"});
    let layer = a.run("layer.create", layer)["path"].clone();
    exchange(&mut a, &mut b);
    (a, b, comp, layer)
}

/// Commands that put something into a folder made for the first of its kind.
fn firsts(comp: &Json, layer: &Json) -> Vec<(&'static str, Json, &'static str)> {
    let rect = [0.0, 0.0, 9.0, 9.0];
    vec![
        (
            "layer.create",
            json!({"comp": comp, "kind": "solid"}),
            bae_motion::query::SOLIDS_FOLDER,
        ),
        (
            "mask.create",
            json!({"layer": layer, "kind": "rect", "rect": rect}),
            "/comps/Film/layers/L/masks",
        ),
        (
            "marker.add",
            json!({"owner": layer, "time": 0}),
            "/comps/Film/layers/L/markers",
        ),
        (
            "marker.add",
            json!({"owner": comp, "time": 0}),
            "/comps/Film/markers",
        ),
    ]
}

/// Two people each put the first of something into the same place at once:
/// both things are there for both, and undo takes only one's own away.
#[test]
fn the_first_of_something_at_once_is_in_one_folder() {
    let (_, _, comp, layer) = film();
    for (id, params, folder) in firsts(&comp, &layer) {
        let folder = PrimPath::new(folder).unwrap();
        // Whose folder it becomes is up to their documents' numbers.
        for round in 0..6 {
            let (mut a, mut b, ..) = film();
            a.run(id, params.clone());
            b.run(id, params.clone());
            for _ in 0..3 {
                exchange(&mut a, &mut b);
            }
            let what = format!("{id} in {folder}, round {round}");
            assert_eq!(a.stage.children(&folder).len(), 2, "{what}");
            assert_eq!(a.text(), b.text(), "{what}");
            let beside = a.stage.children(&folder.parent().unwrap());
            let like_it = |p: &&PrimPath| p.name().starts_with(folder.name());
            assert_eq!(beside.iter().filter(like_it).count(), 1, "{what}");
            a.stage.undo(&a.author.clone()).unwrap();
            for _ in 0..3 {
                exchange(&mut a, &mut b);
            }
            assert_eq!(a.stage.children(&folder).len(), 1, "{what}, undone");
            assert_eq!(a.text(), b.text(), "{what}, undone");
            a.stage.redo(&a.author.clone()).unwrap();
            for _ in 0..3 {
                exchange(&mut a, &mut b);
            }
            assert_eq!(a.stage.children(&folder).len(), 2, "{what}, redone");
            assert_eq!(a.text(), b.text(), "{what}, redone");
        }
    }
}

/// Both have closed the project before they saw the other's: whoever opens it
/// next puts the two folders into one. Two people may do that at once.
#[test]
fn folders_left_by_people_who_are_gone_are_joined() {
    let (_, _, comp, layer) = film();
    for (id, params, folder) in firsts(&comp, &layer) {
        let folder = PrimPath::new(folder).unwrap();
        for round in 0..6 {
            let (mut a, mut b, ..) = film();
            a.run(id, params.clone());
            b.run(id, params.clone());
            let what = format!("{id} in {folder}, round {round}");
            let mut later = [Person::new("c"), Person::new("d")];
            for who in &mut later {
                who.takes(&a);
                who.takes(&b);
                assert!(who.stage.has_twins(), "{what}");
                assert_eq!(who.stage.children(&folder).len(), 1, "{what}");
                assert!(who.stage.join_left_twins().is_some(), "{what}");
                assert_eq!(who.stage.children(&folder).len(), 2, "{what}");
                assert!(!who.stage.has_twins(), "{what}");
                assert!(who.stage.join_left_twins().is_none(), "{what}");
            }
            let [c, d] = &mut later;
            exchange(c, d);
            exchange(c, d);
            assert_eq!(c.text(), d.text(), "{what}");
            assert_eq!(c.stage.children(&folder).len(), 2, "{what}");
            let beside = c.stage.children(&folder.parent().unwrap());
            let like_it = |p: &&PrimPath| p.name().starts_with(folder.name());
            assert_eq!(beside.iter().filter(like_it).count(), 1, "{what}");
            // One of the two is back.
            for _ in 0..3 {
                exchange(&mut a, c);
            }
            assert_eq!(a.text(), c.text(), "{what}, back");
            assert_eq!(a.stage.children(&folder).len(), 2, "{what}, back");
        }
    }
}

/// Undoing the step that made a folder leaves what somebody else has put in.
#[test]
fn undoing_the_first_of_something_leaves_the_others() {
    let (mut a, mut b, comp, layer) = film();
    for (id, params, folder) in firsts(&comp, &layer) {
        let folder = PrimPath::new(folder).unwrap();
        a.run(id, params.clone());
        exchange(&mut a, &mut b);
        b.run(id, params);
        exchange(&mut a, &mut b);
        a.stage.undo(&a.author.clone()).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(b.stage.children(&folder).len(), 1, "{id} in {folder}");
        assert_eq!(a.text(), b.text(), "{id} in {folder}");
    }
}

/// Neither does it take away what somebody else puts in meanwhile, which has
/// not arrived yet.
#[test]
fn undoing_the_first_of_something_leaves_what_is_on_its_way() {
    let (_, _, comp, layer) = film();
    for (id, params, folder) in firsts(&comp, &layer) {
        let folder = PrimPath::new(folder).unwrap();
        let (mut a, mut b, ..) = film();
        a.stage.set_names_apart(true);
        b.stage.set_names_apart(true);
        a.run(id, params.clone());
        exchange(&mut a, &mut b);
        b.run(id, params);
        a.stage.undo(&a.author.clone()).unwrap();
        assert!(a.stage.children(&folder).is_empty(), "{id} in {folder}");
        exchange(&mut a, &mut b);
        assert_eq!(b.stage.children(&folder).len(), 1, "{id} in {folder}");
        assert_eq!(a.text(), b.text(), "{id} in {folder}");
        a.stage.redo(&a.author.clone()).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(b.stage.children(&folder).len(), 2, "{id} in {folder}");
        assert_eq!(a.text(), b.text(), "{id} in {folder}");
    }
}

/// Layers made at once under one name keep to their own: what a layer refers
/// to by path (its solid, its parent, its matte) is what its maker chose. The
/// names people see are the same as ever.
#[test]
fn what_is_made_at_once_refers_to_its_own() {
    for round in 0..6 {
        let (mut a, mut b, comp, _) = film();
        let comp = PrimPath::new(comp.as_str().unwrap()).unwrap();
        for (who, whose, red) in [(&mut a, "a", 1.0), (&mut b, "b", 0.0)] {
            who.stage.set_names_apart(true);
            null_and_solid(who, &comp, whose, red);
        }
        for _ in 0..3 {
            exchange(&mut a, &mut b);
        }
        assert_eq!(a.text(), b.text(), "round {round}");
        let layers = a.layers(&comp);
        assert_eq!(layers.len(), 5, "{layers:?}");
        for (whose, red) in [("a", 1.0), ("b", 0.0)] {
            let own = |path: &PrimPath| {
                let v = a.stage.prim(path).unwrap();
                v.value("comment")
                    .and_then(|v| v.as_str().map(str::to_owned))
            };
            let solids: Vec<_> = bae_motion::query::comp_layers(&a.stage, &comp)
                .into_iter()
                .filter(|l| own(l).as_deref() == Some(whose))
                .filter(|l| bae_motion::query::display_name_of(&a.stage, l) == "solid")
                .collect();
            let [solid] = &solids[..] else {
                panic!("{solids:?}");
            };
            let v = a.stage.prim(solid).unwrap();
            let to = |attr: &str| v.value(attr).and_then(Value::as_prim_ref).cloned();
            assert_eq!(
                own(&to("parent").unwrap()).as_deref(),
                Some(whose),
                "round {round}"
            );
            let color = a.stage.prim(&to("source").unwrap()).unwrap();
            let color = color.value("solid_color").cloned();
            assert_eq!(
                color,
                Some(Value::Color([red, 0.0, 0.0, 1.0])),
                "round {round}"
            );
        }
    }
}

/// Both people's agents propose something for the first time at once: each
/// makes the way to it in the one layer their proposals are in, and both change
/// one layer. All of it is where it belongs, for both, and one agent's step is
/// taken back without the other's.
#[test]
fn first_proposals_at_once_are_all_there() {
    let proposal = SublayerId::new("agent/claude").unwrap();
    let agent = AuthorId::new("agent:claude").unwrap();
    // Whose way it becomes is up to their documents' numbers.
    for round in 0..8 {
        let (mut a, mut b, comp, layer) = film();
        for who in [&mut a, &mut b] {
            who.stage.create_sublayer(proposal.clone(), 0).unwrap();
            who.stage.set_names_apart(true);
        }
        let propose = |who: &mut Person, id: &str, p: Json| {
            who.stage.set_edit_target(&proposal).unwrap();
            who.reg.execute(&mut who.stage, &agent, id, p).unwrap();
            who.stage.set_edit_target(&root()).unwrap();
        };
        let float = |attr: &str, value: f64| json!({"path": layer, "attr": attr, "value": {"type": "float", "value": value}});
        let share = |a: &mut Person, b: &mut Person| {
            let take = |to: &mut Person, from: &Person| {
                let has = to.stage.sublayer(&proposal).unwrap().version();
                let from = from.stage.sublayer(&proposal).unwrap();
                let update = from.export_updates(&has).unwrap();
                to.stage.import_updates(&proposal, &update).unwrap();
            };
            for _ in 0..3 {
                exchange(a, b);
                take(a, b);
                take(b, a);
            }
            assert_eq!(a.text(), b.text(), "round {round}");
        };
        let new = |name: &str| json!({"comp": comp, "kind": "solid", "name": name});
        propose(&mut a, "attr.set", float("transform:opacity", 40.0));
        propose(&mut a, "layer.create", new("from a"));
        propose(&mut b, "attr.set", float("transform:rotation", 9.0));
        propose(&mut b, "attr.set", float("transform:opacity", 60.0));
        propose(&mut b, "layer.create", new("from b"));
        share(&mut a, &mut b);
        let comp: PrimPath = serde_json::from_value(comp).unwrap();
        let layer: PrimPath = serde_json::from_value(layer.clone()).unwrap();
        let names = |who: &Person| {
            let layers = bae_motion::query::comp_layers(&who.stage, &comp);
            let mut names: Vec<_> = (layers.iter())
                .map(|l| bae_motion::query::display_name_of(&who.stage, l))
                .filter(|name| name.starts_with("from"))
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&a), ["from a", "from b"], "round {round}");
        let view = a.stage.prim(&layer).unwrap();
        let value = |attr: &str| view.value(attr).and_then(Value::as_f64);
        assert_eq!(value("transform:rotation"), Some(9.0), "round {round}");
        let opacity = value("transform:opacity").unwrap();
        assert!([40.0, 60.0].contains(&opacity), "round {round}: {opacity}");
        let solids = PrimPath::new(bae_motion::query::SOLIDS_FOLDER).unwrap();
        assert!(a.stage.children(&solids).len() >= 2, "round {round}");
        assert_eq!(
            a.stage.children(&PrimPath::root()).len(),
            2,
            "round {round}"
        );

        a.stage.undo(&agent).unwrap();
        share(&mut a, &mut b);
        assert_eq!(names(&b), ["from b"], "round {round}, undone");
    }
}
