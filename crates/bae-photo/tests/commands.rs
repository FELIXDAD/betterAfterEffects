//! The commands of photo documents, against what Photoshop does (`docs/reference/ps`).

use bae_blocks::{Blocks, OpenBlocks};
use bae_model::tiles::Content;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_photo::query::{self, ColorMode, LayerKind};
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        Desk {
            stage: Stage::new(),
            commands,
            blocks,
            _dir: dir,
        }
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let run = self.commands.execute(&mut self.stage, &me(), id, params);
        run.map(|out| out.output).map_err(|e| e.to_string())
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        self.try_run(id, params).unwrap()
    }

    /// A document with these layers, the topmost first, and what they are called.
    fn document(&mut self, names: &[&str]) -> PrimPath {
        let new = json!({"size": [96, 64], "background": "transparent"});
        let out = self.run("photo.create", new);
        let photo = path(&out["path"]);
        for name in names.iter().rev() {
            self.run("photo.create_layer", json!({"within": photo, "name": name}));
        }
        self.run("photo.delete_layers", json!({"layers": [out["layer"]]}));
        photo
    }

    fn at(&self, photo: &PrimPath, name: &str) -> PrimPath {
        let all = query::all_layers(&self.stage, photo);
        let mut all = all.into_iter().filter(|l| l.name == name);
        all.next().unwrap_or_else(|| panic!("{name}")).path
    }

    /// The names from the top down, `*` of clipped ones; of groups what is in them.
    fn seen(&self, within: &PrimPath) -> String {
        let one = |l: query::Layer| {
            let clipped = if l.clipped.is_some() { "*" } else { "" };
            match l.kind.is_group() {
                true => format!("{}{clipped}({})", l.name, self.seen(&l.path)),
                false => format!("{}{clipped}", l.name),
            }
        };
        let layers = query::layers(&self.stage, within);
        layers.into_iter().map(one).collect::<Vec<_>>().join(" ")
    }
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

#[test]
fn a_new_document_has_a_background_of_one_color() {
    let mut desk = Desk::new();
    let out = desk.run(
        "photo.create",
        json!({"size": [1000, 300], "resolution": 300}),
    );
    let photo = path(&out["path"]);
    let info = query::photo_info(&desk.stage, &photo).unwrap();
    assert_eq!((info.name.as_str(), info.size), ("Untitled-1", [1000, 300]));
    assert_eq!((info.mode, info.depth), (ColorMode::Rgb, 8));
    assert_eq!(info.resolution, 300.0);
    let [layer] = &query::layers(&desk.stage, &photo)[..] else {
        panic!("one layer");
    };
    assert!(layer.background && layer.kind == LayerKind::Pixels);
    let view = desk.stage.prim(&layer.path).unwrap();
    let Some(Value::Tiles(tiles)) = view.value("pixels") else {
        panic!("no pixels");
    };
    // Four across, two down, all of them one block.
    assert_eq!(tiles.len(), 8);
    let Content::Block(name) = tiles.at([3, 1])[0].content else {
        panic!("no block");
    };
    assert!(tiles.blocks().all(|b| b == name));
    assert!(
        desk.blocks
            .get(name)
            .unwrap()
            .pixels
            .iter()
            .all(|v| *v == 255)
    );
    // One step.
    desk.stage.undo(&me()).unwrap();
    assert!(query::photos(&desk.stage).is_empty());

    let lab = json!({"color_mode": "lab", "depth": 16, "background": "black"});
    let out = desk.run("photo.create", lab);
    let view = desk.stage.prim(&path(&out["layer"])).unwrap();
    let Some(Value::Tiles(tiles)) = view.value("pixels") else {
        panic!("no pixels");
    };
    let block = desk.blocks.get(tiles.blocks().next().unwrap()).unwrap();
    assert_eq!(block.pixels[..8], [0, 0, 0, 128, 0, 128, 255, 255]);
    let failed = desk.try_run("photo.create", json!({"color_mode": "lab", "depth": 32}));
    assert!(failed.is_err());
    let failed = desk.try_run("photo.create", json!({"size": [300_001, 1]}));
    assert!(failed.is_err());
}

/// PS-CLIP-001 to 009.
#[test]
fn clipping_is_as_in_photoshop() {
    // B* A* Base Floor
    let make = || {
        let mut desk = Desk::new();
        let photo = desk.document(&["B", "A", "Base", "Floor"]);
        for name in ["A", "B"] {
            let layer = desk.at(&photo, name);
            desk.run("photo.clip", json!({"layers": [layer], "clip": true}));
        }
        assert_eq!(desk.seen(&photo), "B* A* Base Floor");
        (desk, photo)
    };
    // 002: the base is hidden.
    let (mut desk, photo) = make();
    let base = desk.at(&photo, "Base");
    desk.run(
        "photo.update_layers",
        json!({"layers": [base], "visible": false}),
    );
    assert_eq!(desk.seen(&photo), "B* A* Base Floor");
    // 003: it is deleted; and comes back.
    desk.run("photo.delete_layers", json!({"layers": [base]}));
    assert_eq!(desk.seen(&photo), "B A Floor");
    desk.stage.undo(&me()).unwrap();
    assert_eq!(desk.seen(&photo), "B* A* Base Floor");
    // 004 and 007: it goes below Floor, or to the top.
    for (to, then) in [
        (json!("back"), "B A Floor Base"),
        (json!("front"), "Base B A Floor"),
        (json!("backward"), "B A Floor Base"),
        (json!("forward"), "B Base A Floor"),
    ] {
        let (mut desk, photo) = make();
        let base = desk.at(&photo, "Base");
        desk.run("photo.reorder", json!({"layers": [base], "to": to}));
        assert_eq!(desk.seen(&photo), then, "{to}");
        desk.stage.undo(&me()).unwrap();
        assert_eq!(desk.seen(&photo), "B* A* Base Floor", "{to}");
    }
    // 005 and 006: a new layer above the base, or above one of the group, is on top of it.
    for above in ["Base", "A", "B"] {
        let (mut desk, photo) = make();
        let above = desk.at(&photo, above);
        desk.run(
            "photo.create_layer",
            json!({"within": photo, "name": "New", "above": above}),
        );
        assert_eq!(desk.seen(&photo), "New* B* A* Base Floor");
    }
    // 008 and 009: one that is moved between them.
    for (above, then) in [
        ("Base", "B* A* New* Base Floor"),
        ("A", "B* New* A* Base Floor"),
        ("B", "New B* A* Base Floor"),
    ] {
        let (mut desk, photo) = make();
        desk.run(
            "photo.create_layer",
            json!({"within": photo, "name": "New"}),
        );
        let (new, above) = (desk.at(&photo, "New"), desk.at(&photo, above));
        desk.run(
            "photo.reorder",
            json!({"layers": [new], "to": {"above": above}}),
        );
        assert_eq!(desk.seen(&photo), then);
    }
}

#[test]
fn what_leaves_a_clipping_group_is_free_and_stays_so() {
    let mut desk = Desk::new();
    let photo = desk.document(&["C", "B", "A", "Base", "Floor"]);
    let of = |desk: &Desk, names: &[&str]| -> Vec<PrimPath> {
        names.iter().map(|n| desk.at(&photo, n)).collect()
    };
    let three = of(&desk, &["C", "A", "B"]);
    desk.run("photo.clip", json!({"layers": three, "clip": true}));
    assert_eq!(desk.seen(&photo), "C* B* A* Base Floor");
    // A goes above the group, and back: it is between again.
    let a = of(&desk, &["A"]);
    desk.run("photo.reorder", json!({"layers": a, "to": "front"}));
    assert_eq!(desk.seen(&photo), "A C* B* Base Floor");
    let base = desk.at(&photo, "Base");
    desk.run("photo.reorder", json!({"layers": a, "to": {"above": base}}));
    assert_eq!(desk.seen(&photo), "C* B* A* Base Floor");
    // The whole group goes together.
    let group = of(&desk, &["A", "B", "C", "Base"]);
    desk.run("photo.reorder", json!({"layers": group, "to": "back"}));
    assert_eq!(desk.seen(&photo), "Floor C* B* A* Base");
    // Released from the middle on.
    let b = of(&desk, &["B"]);
    desk.run("photo.clip", json!({"layers": b, "clip": false}));
    assert_eq!(desk.seen(&photo), "Floor C B A* Base");
    // One that others are clipped to is clipped itself: they follow.
    let c = of(&desk, &["C"]);
    desk.run("photo.clip", json!({"layers": c, "clip": true}));
    assert_eq!(desk.seen(&photo), "Floor C* B A* Base");
    desk.run("photo.clip", json!({"layers": b, "clip": true}));
    assert_eq!(desk.seen(&photo), "Floor C* B* A* Base");
    let base = of(&desk, &["Base"]);
    assert!(
        desk.try_run("photo.clip", json!({"layers": base, "clip": true}))
            .is_err()
    );
}

#[test]
fn groups_are_made_and_undone_and_what_shows_a_layer_follows_it() {
    let mut desk = Desk::new();
    let photo = desk.document(&["E", "D", "C", "B", "A"]);
    let layers = [desk.at(&photo, "D"), desk.at(&photo, "B")];
    let b = layers[1].clone();
    // A smart object that shows B.
    let shows = desk.at(&photo, "E");
    let set = bae_model::Op::SetValue {
        path: shows.clone(),
        attr: "source".into(),
        value: Some(Value::PrimRef(b)),
    };
    let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
    desk.stage
        .transact::<_, bae_model::ModelError>(&me(), "show", edit)
        .unwrap();
    let out = desk.run("photo.group", json!({"layers": layers}));
    assert_eq!(desk.seen(&photo), "E Group 1(D B) C A");
    let group = path(&out["path"]);
    assert_eq!(
        query::layer(&desk.stage, &group).unwrap().blend,
        "pass_through"
    );
    let source = |desk: &Desk| {
        let view = desk.stage.prim(&shows).unwrap();
        view.value("source").and_then(Value::as_prim_ref).cloned()
    };
    assert_eq!(source(&desk), Some(desk.at(&photo, "B")));
    // In and out of it.
    let a = desk.at(&photo, "A");
    desk.run(
        "photo.reorder",
        json!({"layers": [a], "to": {"into": group}}),
    );
    assert_eq!(desk.seen(&photo), "E Group 1(A D B) C");
    assert!(
        desk.try_run(
            "photo.reorder",
            json!({"layers": [group], "to": {"into": group}})
        )
        .is_err()
    );
    desk.run("photo.ungroup", json!({"groups": [group]}));
    assert_eq!(desk.seen(&photo), "E A D B C");
    assert_eq!(source(&desk), Some(desk.at(&photo, "B")));
    desk.stage.undo(&me()).unwrap();
    assert_eq!(desk.seen(&photo), "E Group 1(A D B) C");
    // Layers of what was ungrouped are arranged like the others.
    desk.stage.redo(&me()).unwrap();
    let d = desk.at(&photo, "D");
    desk.run("photo.reorder", json!({"layers": [d], "to": "backward"}));
    assert_eq!(desk.seen(&photo), "E A B D C");
}

#[test]
fn the_background_stays_below_until_it_is_a_layer() {
    let mut desk = Desk::new();
    let out = desk.run("photo.create", json!({"size": [64, 64]}));
    let (photo, ground) = (path(&out["path"]), out["layer"].clone());
    desk.run("photo.create_layer", json!({"within": photo}));
    let top = desk.at(&photo, "Layer 1");
    desk.run("photo.reorder", json!({"layers": [top], "to": "back"}));
    desk.run("photo.reorder", json!({"layers": [top], "to": "backward"}));
    assert_eq!(desk.seen(&photo), "Layer 1 Background");
    for (id, params) in [
        ("photo.reorder", json!({"layers": [ground], "to": "front"})),
        (
            "photo.reorder",
            json!({"layers": [top], "to": {"below": ground}}),
        ),
        (
            "photo.update_layers",
            json!({"layers": [ground], "opacity": 50}),
        ),
        (
            "photo.update_layers",
            json!({"layers": [ground], "locked": true}),
        ),
        ("photo.clip", json!({"layers": [ground], "clip": true})),
    ] {
        assert!(desk.try_run(id, params.clone()).is_err(), "{id} {params}");
    }
    // A mask makes it one; so does being grouped, or being told to.
    desk.run("photo.create_mask", json!({"layer": ground}));
    assert_eq!(desk.seen(&photo), "Layer 1 Layer 0");
    desk.stage.undo(&me()).unwrap();
    assert_eq!(desk.seen(&photo), "Layer 1 Background");
    desk.run(
        "photo.group",
        json!({"layers": [ground, top], "name": "All"}),
    );
    assert_eq!(desk.seen(&photo), "All(Layer 1 Layer 0)");
    desk.stage.undo(&me()).unwrap();
    desk.run(
        "photo.layer_from_background",
        json!({"layer": ground, "name": "Sky"}),
    );
    desk.run("photo.reorder", json!({"layers": [ground], "to": "front"}));
    assert_eq!(desk.seen(&photo), "Sky Layer 1");
    // The last one stays.
    let all = [ground, json!(top)];
    assert!(
        desk.try_run("photo.delete_layers", json!({"layers": all}))
            .is_err()
    );
}

#[test]
fn what_is_locked_stays_as_it_is() {
    let mut desk = Desk::new();
    let photo = desk.document(&["B", "A"]);
    let b = desk.at(&photo, "B");
    let group = desk.run("photo.group", json!({"layers": [b]}));
    let group = path(&group["path"]);
    let b = desk.at(&photo, "B");
    desk.run(
        "photo.update_layers",
        json!({"layers": [group], "locked": true}),
    );
    for (id, params) in [
        ("photo.update_layers", json!({"layers": [b], "opacity": 50})),
        ("photo.reorder", json!({"layers": [b], "to": "front"})),
        ("photo.delete_layers", json!({"layers": [b]})),
        ("photo.create_layer", json!({"within": group})),
        ("photo.create_mask", json!({"layer": b})),
    ] {
        assert!(desk.try_run(id, params.clone()).is_err(), "{id} {params}");
    }
    // It can be hidden, named and unlocked.
    desk.run(
        "photo.update_layers",
        json!({"layers": [group], "visible": false, "name": "Old", "locked": false, "opacity": 40}),
    );
    let layer = query::layer(&desk.stage, &group).unwrap();
    assert_eq!((layer.visible, layer.opacity), (false, 0.4));
    desk.run(
        "photo.update_layers",
        json!({"layers": [b], "blend_mode": "multiply"}),
    );
    let pass = json!({"layers": [b], "blend_mode": "pass_through"});
    assert!(desk.try_run("photo.update_layers", pass).is_err());
}

#[test]
fn masks_are_made_changed_and_taken_away() {
    let mut desk = Desk::new();
    let photo = desk.document(&["A"]);
    let a = desk.at(&photo, "A");
    let out = desk.run(
        "photo.create_mask",
        json!({"layer": a, "hide": true, "feather": 4}),
    );
    let mask = path(&out["path"]);
    assert_eq!(
        query::layer(&desk.stage, &a).unwrap().mask,
        Some(mask.clone())
    );
    let value = |desk: &Desk, attr: &str| {
        let view = desk.stage.prim(&mask).unwrap();
        view.value(attr).cloned()
    };
    assert_eq!(value(&desk, "outside"), Some(Value::Bool(false)));
    assert_eq!(value(&desk, "feather"), Some(Value::Float(4.0)));
    assert!(
        desk.try_run("photo.create_mask", json!({"layer": a}))
            .is_err()
    );
    desk.run(
        "photo.update_mask",
        json!({"layers": [a], "enabled": false, "density": 30}),
    );
    assert_eq!(value(&desk, "enabled"), Some(Value::Bool(false)));
    assert!(
        desk.try_run("photo.update_mask", json!({"layers": [a], "density": 101}))
            .is_err()
    );
    desk.run("photo.delete_mask", json!({"layers": [a]}));
    assert_eq!(query::layer(&desk.stage, &a).unwrap().mask, None);
}
