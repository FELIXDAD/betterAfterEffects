//! Duplicate, Copy and Paste of project items, as measured in AE 26.2.1
//! (`docs/reference/ae/interaction/project-panel-keys-1224.md`).

use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_motion::items::{copy_items, items};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Project {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

fn path(out: &Json) -> PrimPath {
    PrimPath::new(out.as_str().unwrap()).unwrap()
}

impl Project {
    /// AE's: folders F (Comp 1, in which Sub is a layer, and Sub) and G; Main and Shot 09.
    fn new() -> (Project, [PrimPath; 6]) {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = AuthorId::new("user:test").unwrap();
        let mut p = Project {
            stage: Stage::new(),
            reg,
            author,
        };
        let f = path(&p.run("folder.create", json!({"name": "F"}))["path"]);
        let g = path(&p.run("folder.create", json!({"name": "G"}))["path"]);
        let root = PrimPath::root();
        let main = p.comp("Main", &root);
        let shot = p.comp("Shot 09", &root);
        let (one, sub) = (p.comp("Comp 1", &f), p.comp("Sub", &f));
        let layer = json!({"comp": one, "kind": "pre_comp", "source": sub});
        p.run("layer.create", layer);
        (p, [f, g, main, shot, one, sub])
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        let done = self.reg.execute(&mut self.stage, &self.author, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn comp(&mut self, name: &str, folder: &PrimPath) -> PrimPath {
        let params = json!({"name": name, "parent": folder});
        path(&self.run("comp.create", params)["path"])
    }

    /// "F/Comp 1": the names from the top.
    fn name(&self, item: &PrimPath) -> String {
        let up: Vec<PrimPath> = item.ancestors().filter(|a| !a.is_root()).collect();
        let mut names: Vec<String> = up
            .iter()
            .map(|p| query::display_name_of(&self.stage, p))
            .collect();
        if up.first() != Some(item) {
            names.insert(0, query::display_name_of(&self.stage, item));
        }
        names.reverse();
        names.join("/")
    }

    fn names(&self, out: &Json) -> Vec<String> {
        let items = out["items"].as_array().unwrap();
        items.iter().map(|i| self.name(&path(i))).collect()
    }

    fn duplicate(&mut self, items: &[&PrimPath]) -> Vec<String> {
        let out = self.run("item.duplicate", json!({ "items": items }));
        self.names(&out)
    }

    fn paste(&mut self, copied: &[&PrimPath], folder: Option<&PrimPath>) -> Vec<String> {
        let copied: Vec<PrimPath> = copied.iter().map(|p| (*p).clone()).collect();
        let items = copy_items(&self.stage, &copied);
        let out = self.run("item.paste", json!({"items": items, "folder": folder}));
        self.names(&out)
    }

    /// The source of the first layer of `comp`.
    fn source(&self, comp: &PrimPath) -> PrimPath {
        let layer = &query::comp_layers(&self.stage, comp)[0];
        let source = self.stage.prim(layer).unwrap();
        let source = query::static_value(&source, "source");
        source.and_then(|v| v.as_prim_ref().cloned()).unwrap()
    }
}

#[test]
fn copies_take_the_next_number_free_in_the_project() {
    let (mut p, [f, _, main, shot, one, _]) = Project::new();
    assert_eq!(p.duplicate(&[&main]), ["Main 2"]);
    assert_eq!(p.duplicate(&[&main]), ["Main 3"]);
    assert_eq!(p.duplicate(&[&shot]), ["Shot 10"]);
    assert_eq!(p.duplicate(&[&one]), ["F/Comp 2"]);
    // Taken anywhere in the project, it is taken.
    let root = PrimPath::root();
    let inner = p.comp("Main", &f);
    assert_eq!(p.duplicate(&[&inner]), ["F/Main 4"]);
    for (name, copy) in [("Shot 009", "Shot 010"), ("Take_3", "Take_4"), ("A1", "A2")] {
        let comp = p.comp(name, &root);
        assert_eq!(p.duplicate(&[&comp]), [copy]);
    }
}

#[test]
fn a_copy_is_beside_its_item_and_one_step() {
    let (mut p, [_, g, main, _, one, _]) = Project::new();
    let before = items(&p.stage);
    let label = json!({"layers": [main], "attr": "label", "value": Value::Int(3)});
    p.run("layer.set_attr", label);
    assert_eq!(
        p.duplicate(&[&main, &one, &g]),
        ["Main 2", "F/Comp 2", "G 2"]
    );
    let now = items(&p.stage);
    let at = |name: &str| now.iter().position(|i| p.name(i) == name).unwrap();
    assert_eq!(at("Main 2"), at("Main") + 1);
    assert_eq!(at("F/Comp 2"), at("F/Comp 1") + 1);
    let copy = p.stage.prim(&now[at("Main 2")]).unwrap();
    assert_eq!(query::static_value(&copy, "label"), Some(Value::Int(3)));
    p.stage.undo(&p.author.clone()).unwrap();
    assert_eq!(items(&p.stage), before);
}

#[test]
fn a_folder_goes_with_its_items_which_use_what_they_used() {
    let (mut p, [f, _, _, _, one, sub]) = Project::new();
    // (What is in it is selected, too: it is copied once.)
    assert_eq!(p.duplicate(&[&f, &one]), ["F 2"]);
    let copies: Vec<PrimPath> = items(&p.stage)
        .into_iter()
        .filter(|i| p.name(i).starts_with("F 2/"))
        .collect();
    let names: Vec<String> = copies.iter().map(|c| p.name(c)).collect();
    assert_eq!(names, ["F 2/Comp 1", "F 2/Sub"]);
    assert_eq!(p.source(&copies[0]), sub);
}

#[test]
fn items_are_pasted_into_the_folder_or_at_the_top() {
    let (mut p, [f, g, main, shot, one, _]) = Project::new();
    assert_eq!(p.paste(&[&one], None), ["Comp 2"]);
    assert_eq!(p.paste(&[&main], Some(&g)), ["G/Main 2"]);
    assert_eq!(p.paste(&[&main, &one], None), ["Main 3", "Comp 3"]);
    // Cut: the name counts on, too.
    let cut = copy_items(&p.stage, std::slice::from_ref(&shot));
    p.run("item.delete", json!({ "paths": [shot] }));
    let out = p.run("item.paste", json!({"items": cut, "folder": g}));
    assert_eq!(p.names(&out), ["G/Shot 10"]);
    // What was cut with a comp that uses it is there again for it.
    let cut = copy_items(&p.stage, std::slice::from_ref(&f));
    p.run("item.delete", json!({ "paths": [f] }));
    let out = p.run("item.paste", json!({ "items": cut }));
    let folder = path(&out["items"][0]);
    let [one, sub]: [PrimPath; 2] = p.stage.children(&folder).try_into().unwrap();
    assert_eq!(p.source(&one), sub);
}

/// A folder made with items has them in it, at once: one step to undo.
#[test]
fn a_new_folder_takes_items_in() {
    let (mut p, [f, _, main, _, one, _]) = Project::new();
    let made = json!({"name": "Bin", "items": [main, f, one]});
    let bin = path(&p.run("folder.create", made)["path"]);
    let inside = |p: &Project, of: &PrimPath| -> Vec<String> {
        let all = p.stage.children(of).into_iter();
        all.filter(|c| !query::display_name_of(&p.stage, c).is_empty())
            .map(|c| query::display_name_of(&p.stage, &c))
            .collect()
    };
    assert_eq!(inside(&p, &bin), ["Main", "F"]);
    let folder = bin.child(f.name()).unwrap();
    assert_eq!(inside(&p, &folder), ["Comp 1", "Sub"]);
    assert!(p.stage.undo(&p.author).is_some());
    assert!(p.stage.prim(&bin).is_none() && p.stage.prim(&main).is_some());
}
