//! What is done with a selection, and layers and the canvas moved.

use bae_blocks::{Blocks, OpenBlocks};
use bae_model::{AuthorId, BlockName, CommandRegistry, PrimPath, Stage, Value};
use bae_photo::compose::Plan;
use bae_photo::query;
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    photo: PrimPath,
    layer: PrimPath,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Desk {
    /// 600 × 400.
    fn new(mut new: Json) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let open = OpenBlocks::default();
        open.set(Some(blocks.clone()));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        let mut desk = Desk {
            stage: Stage::new(),
            commands,
            blocks,
            photo: PrimPath::root(),
            layer: PrimPath::root(),
            _dir: dir,
        };
        new["size"] = json!([600, 400]);
        let out = desk.run("photo.create", new);
        (desk.photo, desk.layer) = (path(&out["path"]), path(&out["layer"]));
        desk
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let run = self.commands.execute(&mut self.stage, &me(), id, params);
        run.map(|out| out.output).map_err(|e| e.to_string())
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        self.try_run(id, params).unwrap()
    }

    /// Straight RGBA of a pixel of the document.
    fn at(&self, [x, y]: [i32; 2]) -> [u8; 4] {
        let plan = Plan::of(&self.stage, &self.photo).unwrap();
        let mut read = |name: BlockName| self.blocks.read(name).ok();
        let picture = plan.tile([x.div_euclid(256), y.div_euclid(256)], &mut read);
        let at = (y.rem_euclid(256) * 256 + x.rem_euclid(256)) as usize * 4;
        picture.rgba[at..at + 4].try_into().unwrap()
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        self.stage.prim(path)?.value(attr).cloned()
    }
}

const CLEAR: [u8; 4] = [0; 4];
const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

#[test]
fn a_fill_is_where_it_is_selected() {
    let mut desk = Desk::new(json!({"background": "transparent"}));
    let to = desk.layer.clone();
    let red =
        json!({"to": to, "color": [1, 0, 0], "selection": [{"rectangle": [100, 50, 400, 300]}]});
    assert_eq!(desk.run("photo.fill", red)["tiles"], 4);
    let seen = [[100, 50], [399, 299], [99, 50], [400, 299]].map(|at| desk.at(at));
    assert_eq!(seen, [RED, RED, CLEAR, CLEAR]);
    // Half of black on it, only where there is something.
    let half = json!({"to": to, "opacity": 50, "keep_transparency": true});
    desk.run("photo.fill", half);
    assert_eq!(
        [desk.at([200, 100]), desk.at([10, 10])],
        [[128, 0, 0, 255], CLEAR]
    );
    assert!(desk.stage.undo(&me()).is_some());
    assert_eq!(desk.at([200, 100]), RED);
    // A hole in it.
    let hole = json!({"layers": [to], "selection": [
        {"ellipse": [150, 100, 350, 200]}, {"rectangle": [150, 100, 250, 200], "how": "subtract"}]});
    desk.run("photo.clear", hole);
    assert_eq!([desk.at([200, 150]), desk.at([300, 150])], [RED, CLEAR]);
    // All of it: nothing of it is kept.
    desk.run("photo.clear", json!({"layers": [to]}));
    assert_eq!(desk.at([200, 150]), CLEAR);
    let plan = Plan::of(&desk.stage, &desk.photo).unwrap();
    assert_eq!(plan.stamp([0, 0]), None);
    let outside = json!({"to": to, "selection": [{"rectangle": [700, 0, 800, 100]}]});
    assert!(
        desk.try_run("photo.fill", outside)
            .unwrap_err()
            .contains("selected")
    );
}

/// A tile of one color is one block, however many there are.
#[test]
fn a_whole_canvas_of_one_color_is_kept_once() {
    let mut desk = Desk::new(json!({"background": "transparent"}));
    let to = desk.layer.clone();
    desk.run("photo.fill", json!({"to": to, "color": [1, 0, 0]}));
    let Some(Value::Tiles(tiles)) = desk.value(&to, "pixels") else {
        panic!("no pixels");
    };
    let mut names: Vec<_> = tiles.blocks().collect();
    names.sort_unstable();
    names.dedup();
    // (One whole one, one for each edge and the corner.)
    assert!(names.len() <= 4, "{}", names.len());
    assert_eq!(desk.at([599, 399]), RED);
}

#[test]
fn a_background_is_never_transparent() {
    let mut desk = Desk::new(json!({"background": "black"}));
    let to = desk.layer.clone();
    let some = json!([{"rectangle": [0, 0, 100, 100]}]);
    desk.run("photo.clear", json!({"layers": [to], "selection": some}));
    assert_eq!(
        [desk.at([50, 50]), desk.at([150, 50])],
        [WHITE, [0, 0, 0, 255]]
    );
    let clear = json!({"layers": [to], "selection": some, "color": [1, 0, 0]});
    desk.run("photo.clear", clear);
    assert_eq!(desk.at([50, 50]), RED);
    // The canvas grows: it does, too, and what is there stays where it is seen.
    let grow = json!({"photo": desk.photo, "size": [800, 400], "color": [0, 0, 1]});
    desk.run("photo.set_canvas", grow);
    let info = query::photo_info(&desk.stage, &desk.photo).unwrap();
    assert_eq!((info.size, info.origin), ([800, 400], [-100, 0]));
    let blue = [0, 0, 255, 255];
    assert_eq!(
        [desk.at([-100, 0]), desk.at([50, 50]), desk.at([699, 399])],
        [blue, RED, blue]
    );
    // Cropped and made as it was: what was outside is not there again.
    let crop = json!({"photo": desk.photo, "size": [100, 100], "corner": [300, 200]});
    desk.run("photo.set_canvas", crop);
    let back = json!({"photo": desk.photo, "size": [800, 400], "corner": [-300, -200]});
    desk.run("photo.set_canvas", back);
    assert_eq!(desk.at([50, 50]), WHITE);
    assert_eq!(desk.at([250, 250]), [0, 0, 0, 255]);
    let none = json!({"photo": desk.photo, "size": [0, 400]});
    assert!(desk.try_run("photo.set_canvas", none).is_err());
}

#[test]
fn layers_move_with_what_belongs_to_them() {
    let mut desk = Desk::new(json!({}));
    let photo = desk.photo.clone();
    let new = |kind: &str, within: &PrimPath| json!({"within": within, "kind": kind});
    let group = path(&desk.run("photo.create_layer", new("group", &photo))["path"]);
    let inner = path(&desk.run("photo.create_layer", new("pixels", &group))["path"]);
    let linked = path(&desk.run("photo.create_layer", new("pixels", &photo))["path"]);
    let other = path(&desk.run("photo.create_layer", new("pixels", &photo))["path"]);
    let red =
        json!({"to": inner, "color": [1, 0, 0], "selection": [{"rectangle": [0, 0, 50, 50]}]});
    desk.run("photo.fill", red);
    let mask = path(&desk.run("photo.create_mask", json!({"layer": inner}))["path"]);
    let link = json!({"layers": [group, linked], "link": "a"});
    desk.run("photo.update_layers", link);
    desk.run("photo.move", json!({"layers": [group], "by": [30, -5]}));
    let to = Some(Value::Vec2([30.0, -5.0]));
    for moved in [&inner, &linked, &mask] {
        assert_eq!(desk.value(moved, "position"), to, "{moved}");
    }
    assert_ne!(desk.value(&other, "position"), to);
    assert_eq!([desk.at([29, 10]), desk.at([79, 10])], [WHITE, RED]);
    let background = json!({"layers": [desk.layer], "by": [1, 1]});
    assert!(desk.try_run("photo.move", background).is_err());
    desk.run(
        "photo.update_layers",
        json!({"layers": [inner], "lock_position": true}),
    );
    let held = json!({"layers": [group], "by": [1, 1]});
    assert!(desk.try_run("photo.move", held).is_err());
    assert_eq!(desk.value(&linked, "position"), to);
}

#[test]
fn a_selection_is_kept_and_comes_back() {
    let mut desk = Desk::new(json!({"background": "transparent", "depth": 16}));
    let photo = desk.photo.clone();
    let circle = json!([{"ellipse": [100, 100, 300, 300]}]);
    let save = json!({"photo": photo, "selection": circle});
    let first = path(&desk.run("photo.save_selection", save.clone())["path"]);
    let second = path(&desk.run("photo.save_selection", save)["path"]);
    let name = |desk: &Desk, path| desk.value(path, "name");
    assert_eq!(name(&desk, &first), Some(Value::String("Alpha 1".into())));
    assert_eq!(name(&desk, &second), Some(Value::String("Alpha 2".into())));
    let other = json!({"photo": photo, "channel": first, "selection": [{"all": null}]});
    assert_eq!(
        path(&desk.run("photo.save_selection", other)["path"]),
        first
    );
    let Some(Value::Tiles(tiles)) = desk.value(&second, "pixels") else {
        panic!("no pixels");
    };
    assert_eq!(tiles.format().bytes, 2);
    let layer = json!({"photo": photo, "channel": desk.layer, "selection": circle});
    assert!(desk.try_run("photo.save_selection", layer).is_err());
}
