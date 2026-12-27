//! Strokes on layers and masks.

use bae_blocks::{Blocks, OpenBlocks};
use bae_model::{
    AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Sublayer, SublayerId, Value,
};
use bae_photo::compose::Plan;
use bae_photo::query;
use bae_photo::tiles::SIDE;
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    photo: PrimPath,
    me: AuthorId,
    _dir: std::sync::Arc<tempfile::TempDir>,
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Desk {
    fn new(params: Json) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let blocks = Blocks::new(dir.path(), None);
        let mut desk = Desk {
            stage: Stage::new(),
            commands: commands(&blocks),
            blocks,
            photo: PrimPath::root(),
            me: AuthorId::new("user:me").unwrap(),
            _dir: dir.into(),
        };
        let out = desk.run("photo.create", params);
        desk.photo = path(&out["path"]);
        desk
    }

    /// Somebody else, who has the project open.
    fn other(&self) -> Self {
        let root = SublayerId::root();
        let bytes = self.stage.sublayer(&root).unwrap().export_snapshot();
        let layer = Sublayer::from_snapshot(root, &bytes.unwrap()).unwrap();
        Desk {
            stage: Stage::from_sublayers(vec![layer]).unwrap(),
            commands: commands(&self.blocks),
            blocks: self.blocks.clone(),
            photo: self.photo.clone(),
            me: AuthorId::new("user:other").unwrap(),
            _dir: self._dir.clone(),
        }
    }

    fn takes(&mut self, other: &Desk) {
        let root = SublayerId::root();
        let has = self.stage.sublayer(&root).unwrap().version();
        let new = other.stage.sublayer(&root).unwrap().export_updates(&has);
        self.stage.import_updates(&root, &new.unwrap()).unwrap();
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        let run = self.commands.execute(&mut self.stage, &self.me, id, params);
        run.map(|r| r.output).map_err(|e| e.to_string())
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        self.try_run(id, params).unwrap()
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        let set = Op::SetValue {
            path: path.clone(),
            attr: attr.into(),
            value: Some(value),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let me = self.me.clone();
        let done = self
            .stage
            .transact::<_, bae_model::ModelError>(&me, "set", edit);
        done.unwrap();
    }

    fn layer(&mut self) -> PrimPath {
        let out = self.run("photo.create_layer", json!({"within": self.photo}));
        path(&out["path"])
    }

    /// The document as it is seen.
    fn pixel(&self, at: [i32; 2]) -> [u8; 4] {
        let plan = Plan::of(&self.stage, &self.photo).unwrap();
        let side = i32::from(SIDE);
        let mut blocks = |name: BlockName| self.blocks.read(name).ok();
        let picture = plan.tile(at.map(|v| v.div_euclid(side)), &mut blocks);
        assert!(picture.missing.is_empty() && picture.unfit.is_empty());
        let [x, y] = at.map(|v| v.rem_euclid(side) as usize);
        let i = (y * side as usize + x) * 4;
        picture.rgba[i..i + 4].try_into().unwrap()
    }
}

fn commands(blocks: &Blocks) -> CommandRegistry {
    let open = OpenBlocks::default();
    open.set(Some(blocks.clone()));
    let mut commands = CommandRegistry::new();
    bae_photo::register_commands(&mut commands, &open).unwrap();
    commands
}

/// A line of a hard brush of 40 pixels.
fn line(to: &PrimPath, from: [f64; 2], end: [f64; 2], color: Json) -> Json {
    json!({
        "to": to, "points": [from, end], "color": color,
        "brush": {"size": 40, "hardness": 100},
    })
}

#[test]
fn a_stroke_is_on_the_layer_and_goes_with_one_undo() {
    let mut desk = Desk::new(json!({"size": [600, 400]}));
    let layer = desk.layer();
    let red = json!([1, 0, 0]);
    let out = desk.run(
        "photo.stroke",
        line(&layer, [100.0, 100.0], [400.0, 100.0], red),
    );
    // (Over the edge of a tile, and not one more.)
    assert_eq!(out["tiles"], 2);
    assert_eq!(desk.pixel([250, 100]), [255, 0, 0, 255]);
    assert_eq!(desk.pixel([300, 115]), [255, 0, 0, 255]);
    assert_eq!(desk.pixel([300, 125]), [255, 255, 255, 255]);
    let me = desk.me.clone();
    desk.stage.undo(&me).unwrap();
    assert_eq!(desk.pixel([250, 100]), [255, 255, 255, 255]);
    desk.stage.redo(&me).unwrap();
    assert_eq!(desk.pixel([250, 100]), [255, 0, 0, 255]);
}

/// Half of the opacity is half, however often the stroke crosses itself; the next one is on it.
#[test]
fn a_stroke_covers_as_a_whole() {
    let mut desk = Desk::new(json!({"size": [300, 300]}));
    let layer = desk.layer();
    let stroke = |points: Json| {
        json!({"to": layer, "points": points, "color": [0, 0, 0], "opacity": 50,
               "brush": {"size": 40, "hardness": 100}})
    };
    let to_and_fro = json!([[50, 50], [250, 50], [50, 50], [250, 50]]);
    desk.run("photo.stroke", stroke(to_and_fro.clone()));
    assert_eq!(desk.pixel([150, 50]), [127, 127, 127, 255]);
    desk.run("photo.stroke", stroke(to_and_fro));
    assert_eq!(desk.pixel([150, 50]), [63, 63, 63, 255]);
}

#[test]
fn the_eraser_takes_away_and_paints_where_nothing_can_be_transparent() {
    let mut desk = Desk::new(json!({"size": [300, 300]}));
    let background = query::layers(&desk.stage, &desk.photo)[0].path.clone();
    let layer = desk.layer();
    let blue = json!([0, 0, 1]);
    desk.run(
        "photo.stroke",
        line(&layer, [50.0, 50.0], [250.0, 50.0], blue.clone()),
    );
    let mut erase = line(&layer, [100.0, 50.0], [100.0, 50.0], json!([0, 1, 0]));
    erase["erase"] = json!(true);
    desk.run("photo.stroke", erase.clone());
    assert_eq!(desk.pixel([100, 50]), [255, 255, 255, 255]);
    assert_eq!(desk.pixel([200, 50]), [0, 0, 255, 255]);
    // The Background gets the color; and so does a layer whose transparency is locked, but only
    // where something is.
    erase["to"] = json!(background);
    desk.run("photo.stroke", erase);
    assert_eq!(desk.pixel([100, 50]), [0, 255, 0, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [layer], "lock_transparency": true}),
    );
    let across = line(&layer, [200.0, 0.0], [200.0, 299.0], json!([1, 0, 0]));
    desk.run("photo.stroke", across);
    assert_eq!(desk.pixel([200, 50]), [255, 0, 0, 255]);
    assert_eq!(desk.pixel([200, 200]), [255, 255, 255, 255]);
}

#[test]
fn nothing_is_painted_where_it_is_locked_or_cannot_be() {
    let mut desk = Desk::new(json!({"size": [300, 300]}));
    let layer = desk.layer();
    let black = json!([0, 0, 0]);
    let stroke = |to: &PrimPath| line(to, [50.0, 50.0], [60.0, 50.0], black.clone());
    let photo = desk.photo.clone();
    assert!(desk.try_run("photo.stroke", stroke(&photo)).is_err());
    let group = desk.run("photo.group", json!({"layers": [layer]}));
    let group = path(&group["path"]);
    assert!(desk.try_run("photo.stroke", stroke(&group)).is_err());
    let layer = query::layers(&desk.stage, &group)[0].path.clone();
    for lock in ["lock_pixels", "locked"] {
        let mut set = json!({"layers": [layer]});
        set[lock] = json!(true);
        desk.run("photo.update_layers", set.clone());
        let e = desk.try_run("photo.stroke", stroke(&layer)).unwrap_err();
        assert!(e.contains("locked"), "{e}");
        set[lock] = json!(false);
        desk.run("photo.update_layers", set);
    }
    desk.run("photo.stroke", stroke(&layer));
    let mut wrong = stroke(&layer);
    wrong["color"] = json!([0, 0]);
    assert!(desk.try_run("photo.stroke", wrong).is_err());
}

/// Gray on a mask, on a layer that lies elsewhere; and the inks of a CMYK document.
#[test]
fn masks_and_inks_are_painted() {
    let mut desk = Desk::new(json!({"size": [600, 300]}));
    let layer = desk.layer();
    let red = json!([1, 0, 0]);
    desk.run(
        "photo.stroke",
        line(&layer, [20.0, 50.0], [500.0, 50.0], red),
    );
    let mask = desk.run("photo.create_mask", json!({"layer": layer}));
    let mask = path(&mask["path"]);
    desk.set(&mask, "position", Value::Vec2([30.0, -7.0]));
    desk.run(
        "photo.stroke",
        line(&mask, [300.0, 50.0], [310.0, 50.0], json!([0])),
    );
    assert_eq!(desk.pixel([305, 50]), [255, 255, 255, 255]);
    assert_eq!(desk.pixel([200, 50]), [255, 0, 0, 255]);
    // Two paint first on another tile of it.
    let mut other = desk.other();
    for (desk, x) in [(&mut desk, 520.0), (&mut other, 590.0)] {
        desk.run(
            "photo.stroke",
            line(&layer, [520.0, 200.0], [590.0, 200.0], json!([1, 0, 0])),
        );
        desk.run(
            "photo.stroke",
            line(&mask, [x, 200.0], [x, 200.0], json!([0])),
        );
    }
    desk.takes(&other);
    let seen = [520, 555, 590].map(|x| desk.pixel([x, 200]));
    assert_eq!(seen, [[255; 4], [255, 0, 0, 255], [255; 4]]);
    let mut inks = Desk::new(json!({"size": [300, 300], "color_mode": "cmyk", "depth": 16}));
    let layer = inks.layer();
    // Cyan. (1 is no ink.)
    let cyan = json!([0, 1, 1, 1]);
    inks.run(
        "photo.stroke",
        line(&layer, [20.0, 50.0], [100.0, 50.0], cyan),
    );
    assert_eq!(inks.pixel([60, 50]), [0, 255, 255, 255]);
}

/// Two paint on the same tile at the same time: both strokes are there, and each takes back its
/// own. Whoever paints on that paints on both.
#[test]
fn two_paint_at_the_same_time() {
    let mut mine = Desk::new(json!({"size": [250, 250]}));
    let layer = mine.layer();
    let gray = json!([0.5, 0.5, 0.5]);
    mine.run(
        "photo.stroke",
        line(&layer, [20.0, 20.0], [230.0, 20.0], gray),
    );
    let mut theirs = mine.other();
    mine.run(
        "photo.stroke",
        line(&layer, [20.0, 100.0], [230.0, 100.0], json!([1, 0, 0])),
    );
    theirs.run(
        "photo.stroke",
        line(&layer, [100.0, 20.0], [100.0, 230.0], json!([0, 0, 1])),
    );
    mine.takes(&theirs);
    theirs.takes(&mine);
    for desk in [&mine, &theirs] {
        assert_eq!(desk.pixel([60, 100]), [255, 0, 0, 255]);
        assert_eq!(desk.pixel([100, 200]), [0, 0, 255, 255]);
        assert_eq!(desk.pixel([200, 20]), [128, 128, 128, 255]);
        assert_eq!(desk.pixel([100, 100]), theirs.pixel([100, 100]));
    }
    let green = json!([0, 1, 0]);
    mine.run(
        "photo.stroke",
        line(&layer, [20.0, 160.0], [230.0, 160.0], green),
    );
    assert_eq!(mine.pixel([100, 160]), [0, 255, 0, 255]);
    assert_eq!(mine.pixel([60, 100]), [255, 0, 0, 255]);
    assert_eq!(mine.pixel([100, 200]), [0, 0, 255, 255]);
    let me = mine.me.clone();
    mine.stage.undo(&me).unwrap();
    mine.stage.undo(&me).unwrap();
    assert_eq!(mine.pixel([60, 100]), [255, 255, 255, 255]);
    assert_eq!(mine.pixel([100, 200]), [0, 0, 255, 255]);
}

/// What somebody else made of the ink is put there as it is.
#[test]
fn pixels_that_are_made_already_are_put_there() {
    let mut desk = Desk::new(json!({"size": [300, 300]}));
    let layer = desk.layer();
    let red = json!([1, 0, 0]);
    desk.run(
        "photo.stroke",
        line(&layer, [50.0, 50.0], [200.0, 50.0], red),
    );
    let view = desk.stage.prim(&layer).unwrap();
    let Some(Value::Tiles(tiles)) = view.value("pixels") else {
        panic!("no pixels");
    };
    let name = tiles.blocks().next().unwrap().to_string();
    let second = desk.layer();
    let put = |block: &str| json!({"to": second, "tiles": [{"at": [0, 0], "block": block}]});
    desk.run("photo.put_pixels", put(&name));
    desk.run("photo.delete_layers", json!({"layers": [layer]}));
    assert_eq!(desk.pixel([100, 50]), [255, 0, 0, 255]);
    assert!(
        desk.try_run("photo.put_pixels", put(&"0".repeat(32)))
            .is_err()
    );
    assert!(desk.try_run("photo.put_pixels", put("nonsense")).is_err());
    let nothing = json!({"to": second, "tiles": [{"at": [0, 0]}]});
    desk.run("photo.put_pixels", nothing);
    assert_eq!(desk.pixel([100, 50]), [255, 255, 255, 255]);
}

/// A stroke leaves nothing where it is not selected, and as much as is selected at a soft edge.
#[test]
fn a_stroke_stays_in_the_selection() {
    let mut desk = Desk::new(json!({"size": [300, 300], "background": "transparent"}));
    let to = desk.layer();
    let across = |selection: Json| {
        json!({"to": to, "points": [[20, 100], [280, 100]], "color": [1, 0, 0],
            "brush": {"size": 40, "hardness": 100}, "selection": selection})
    };
    desk.run(
        "photo.stroke",
        across(json!([{"rectangle": [100, 0, 200, 105]}])),
    );
    let red = [255, 0, 0, 255];
    let seen = [[150, 100], [99, 100], [200, 100], [150, 105]].map(|at| desk.pixel(at));
    assert_eq!(seen, [red, [0; 4], [0; 4], [0; 4]]);
    let soft = across(json!([{"rectangle": [100, 0, 400, 300], "feather": 8}]));
    desk.run("photo.stroke", soft);
    assert_eq!(desk.pixel([240, 100]), red);
}
