//! Two people who make layers of the same name at once: each one's undo and
//! redo are of their own, and both see the same project.

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, SublayerId};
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
fn null_and_solid(who: &mut Person, comp: &PrimPath, whose: &str) {
    let mut make = |kind: &str| {
        let made = who.run(
            "layer.create",
            json!({"comp": comp, "kind": kind, "name": kind}),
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
        null_and_solid(&mut a, &comp, "a");
        null_and_solid(&mut b, &comp, "b");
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
