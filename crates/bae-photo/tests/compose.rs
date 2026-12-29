//! Documents as they are seen.

use std::sync::Arc;

use bae_blocks::{Blocks, OpenBlocks, Record};
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, BlockName, CommandRegistry, Op, PrimPath, Stage, Sublayer, SublayerId, Tiles, Value,
};
use bae_photo::compose::{Missing, Plan};
use bae_photo::query::{self, ColorMode, LayerKind};
use bae_photo::tiles::{self, SIDE};
use serde_json::{Value as Json, json};

struct Desk {
    stage: Stage,
    commands: CommandRegistry,
    blocks: Blocks,
    photo: PrimPath,
    _dir: tempfile::TempDir,
}

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Desk {
    /// Gray 128, 300 × 300.
    fn new() -> Self {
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
            _dir: dir,
        };
        let gray = json!({"color": [0.502, 0.502, 0.502]});
        let out = desk.run(
            "photo.create",
            json!({"size": [300, 300], "background": gray}),
        );
        desk.photo = path(&out["path"]);
        desk
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) -> Json {
        let run = self.commands.execute(&mut self.stage, &me(), id, params);
        run.unwrap().output
    }

    fn set(&mut self, path: &PrimPath, attr: &str, value: Value) {
        let set = Op::SetValue {
            path: path.clone(),
            attr: attr.into(),
            value: Some(value),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let done = self
            .stage
            .transact::<_, bae_model::ModelError>(&me(), "set", edit);
        done.unwrap();
    }

    /// A layer with a square of one color, `from` to `to`, in `within`.
    fn layer(&mut self, within: &PrimPath, color: [u8; 4], from: i32, to: i32) -> PrimPath {
        let out = self.run("photo.create_layer", json!({"within": within}));
        let layer = path(&out["path"]);
        let tiles = self.square(&color, from, to);
        self.set(&layer, "pixels", Value::Tiles(tiles.into()));
        layer
    }

    fn square(&self, color: &[u8], from: i32, to: i32) -> Tiles {
        let format = match color.len() {
            1 => tiles::mask_format(8),
            _ => tiles::format(ColorMode::Rgb, 8),
        };
        let side = i32::from(SIDE);
        let mut out = Tiles::new(format);
        let mut new = Vec::new();
        for y in from.div_euclid(side)..=(to - 1).div_euclid(side) {
            for x in from.div_euclid(side)..=(to - 1).div_euclid(side) {
                let is_in = |p: i32| (from..to).contains(&p);
                let pixel = |i: i32| {
                    let there = is_in(x * side + i % side) && is_in(y * side + i / side);
                    let nothing = vec![0; color.len()];
                    if there { color.to_vec() } else { nothing }
                };
                let pixels = (0..side * side).flat_map(pixel).collect();
                let name = self.blocks.put(Record::new(format, pixels).unwrap());
                new.push(([x, y], Content::Block(name)));
            }
        }
        out.put(new);
        out
    }

    fn pixel(&self, at: [i32; 2]) -> [u8; 4] {
        let plan = Plan::of(&self.stage, &self.photo).unwrap();
        let side = i32::from(SIDE);
        let mut blocks = |name: BlockName| self.blocks.read(name).ok();
        let picture = plan.tile(at.map(|v| v.div_euclid(side)), &mut blocks);
        assert!(picture.missing.is_empty());
        let [x, y] = at.map(|v| v.rem_euclid(side) as usize);
        let i = (y * side as usize + x) * 4;
        picture.rgba[i..i + 4].try_into().unwrap()
    }
}

#[test]
fn layers_lie_on_each_other() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let red = desk.layer(&photo, [255, 0, 0, 255], 10, 280);
    assert_eq!(desk.pixel([5, 5]), [128, 128, 128, 255]);
    assert_eq!(desk.pixel([20, 270]), [255, 0, 0, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "opacity": 50}),
    );
    assert_eq!(desk.pixel([20, 20]), [192, 64, 64, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "blend_mode": "multiply", "opacity": 100}),
    );
    assert_eq!(desk.pixel([20, 20]), [128, 0, 0, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "visible": false}),
    );
    assert_eq!(desk.pixel([20, 20]), [128, 128, 128, 255]);
    // Moved, over the edges of tiles; the blocks are where they were.
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "visible": true, "blend_mode": "normal"}),
    );
    desk.set(&red, "position", Value::Vec2([-37.0, 21.0]));
    assert_eq!(desk.pixel([242, 40]), [255, 0, 0, 255]);
    assert_eq!(desk.pixel([243, 40]), [128, 128, 128, 255]);
    assert_eq!(desk.pixel([100, 30]), [128, 128, 128, 255]);
    assert_eq!(desk.pixel([100, 31]), [255, 0, 0, 255]);
}

#[test]
fn what_is_clipped_is_only_where_its_base_is() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let base = desk.layer(&photo, [0, 0, 0, 128], 50, 100);
    let blue = desk.layer(&photo, [0, 0, 255, 255], 0, 300);
    desk.run("photo.clip", json!({"layers": [blue], "clip": true}));
    assert_eq!(desk.pixel([20, 20]), [128, 128, 128, 255]);
    // Half of the base is there, and all of it is blue.
    assert_eq!(desk.pixel([60, 60]), [64, 64, 192, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [base], "visible": false}),
    );
    assert_eq!(desk.pixel([60, 60]), [128, 128, 128, 255]);
}

#[test]
fn a_group_blends_as_one_or_passes_through() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let a = desk.layer(&photo, [255, 255, 255, 255], 0, 300);
    desk.run(
        "photo.update_layers",
        json!({"layers": [a], "blend_mode": "difference"}),
    );
    let group = path(&desk.run("photo.group", json!({"layers": [a]}))["path"]);
    // Through it: the difference to the gray below.
    assert_eq!(desk.pixel([9, 9]), [127, 127, 127, 255]);
    desk.run(
        "photo.update_layers",
        json!({"layers": [group], "opacity": 0}),
    );
    assert_eq!(desk.pixel([9, 9]), [128, 128, 128, 255]);
    // By itself it has nothing below, and is white.
    desk.run(
        "photo.update_layers",
        json!({"layers": [group], "opacity": 100, "blend_mode": "normal"}),
    );
    assert_eq!(desk.pixel([9, 9]), [255, 255, 255, 255]);
}

#[test]
fn a_mask_hides_and_shows() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let red = desk.layer(&photo, [255, 0, 0, 255], 0, 300);
    let out = desk.run("photo.create_mask", json!({"layer": red, "hide": true}));
    let mask = path(&out["path"]);
    assert_eq!(desk.pixel([9, 9]), [128, 128, 128, 255]);
    let white = desk.square(&[255], 0, 100);
    desk.set(&mask, "pixels", Value::Tiles(white.into()));
    assert_eq!(desk.pixel([9, 9]), [255, 0, 0, 255]);
    assert_eq!(desk.pixel([200, 9]), [128, 128, 128, 255]);
    desk.run("photo.update_mask", json!({"layers": [red], "density": 50}));
    assert_eq!(desk.pixel([200, 9]), [192, 64, 64, 255]);
    desk.run(
        "photo.update_mask",
        json!({"layers": [red], "enabled": false}),
    );
    assert_eq!(desk.pixel([200, 9]), [255, 0, 0, 255]);
}

/// A tile is made again only when something of it changed, and what is not there yet is said.
#[test]
fn a_tile_knows_what_it_is_made_of() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let red = desk.layer(&photo, [255, 0, 0, 255], 0, 100);
    let stamps = |desk: &Desk| {
        let plan = Plan::of(&desk.stage, &desk.photo).unwrap();
        [[0, 0], [1, 1], [5, 5]].map(|at| plan.stamp(at))
    };
    let before = stamps(&desk);
    assert!(before[0].is_some() && before[2].is_none());
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "name": "Red"}),
    );
    assert_eq!(stamps(&desk), before);
    let blue = desk.square(&[0, 0, 255, 255], 0, 90);
    desk.set(&red, "pixels", Value::Tiles(blue.into()));
    let now = stamps(&desk);
    assert!(
        now[0] != before[0] && now[1] == before[1],
        "{before:?} {now:?}"
    );
    let plan = Plan::of(&desk.stage, &photo).unwrap();
    let mut nothing = |_: BlockName| None::<Arc<Record>>;
    let picture = plan.tile([0, 0], &mut nothing);
    assert_eq!(picture.missing.len(), 2);
    assert!(query::photo_info(&desk.stage, &photo).is_some());
}

/// What is set on a layer counts only where the layer is.
#[test]
fn a_small_layer_changes_only_its_own_tiles() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let small = desk.layer(&photo, [255, 0, 0, 255], 0, 100);
    let clipped = desk.layer(&photo, [0, 0, 255, 255], 0, 300);
    desk.run("photo.clip", json!({"layers": [clipped], "clip": true}));
    let stamps = |desk: &Desk| {
        let plan = Plan::of(&desk.stage, &desk.photo).unwrap();
        [[0, 0], [1, 0], [1, 1]].map(|at| plan.stamp(at).unwrap())
    };
    let changes = |desk: &mut Desk, id: &str, params: Json| {
        let before = stamps(desk);
        desk.run(id, params);
        let now = stamps(desk);
        [0, 1, 2].map(|i| now[i] != before[i])
    };
    let only_there = [true, false, false];
    for (layer, what) in [(&small, "opacity"), (&clipped, "fill_opacity")] {
        let params = json!({"layers": [layer], what: 40});
        let did = changes(&mut desk, "photo.update_layers", params);
        assert_eq!(did, only_there, "{what}");
    }
    let mask = json!({"layer": small, "hide": true});
    assert_eq!(changes(&mut desk, "photo.create_mask", mask), only_there);
    // An empty layer is nowhere, wherever it is.
    let empty = json!({"within": photo});
    let did = changes(&mut desk, "photo.create_layer", empty);
    assert_eq!(did, [false; 3]);
}

#[test]
fn outside_an_artboard_there_is_nothing() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let under = query::layers(&desk.stage, &photo)[0].path.clone();
    let out = desk.run(
        "photo.create_layer",
        json!({"within": photo, "kind": "artboard"}),
    );
    let board = path(&out["path"]);
    desk.set(&board, "board:size", Value::Vec2([200.0, 100.0]));
    desk.set(&board, "position", Value::Vec2([300.0, 0.0]));
    // Its layer is larger than it.
    desk.layer(&board, [255, 0, 0, 255], 0, 900);
    desk.run("photo.layer_from_background", json!({"layer": under}));
    desk.run("photo.delete_layers", json!({"layers": [under]}));
    let plan = Plan::of(&desk.stage, &photo).unwrap();
    let there = [[0, 0], [1, 0], [2, 0], [1, 1]].map(|at| plan.stamp(at).is_some());
    assert_eq!(there, [false, true, false, false]);
}

/// A stroke lies on something else than it was painted on, and that is not there: it is said.
#[test]
fn what_a_stroke_was_painted_on_is_missing_too() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let red = desk.layer(&photo, [255, 0, 0, 255], 0, 256);
    let root = SublayerId::root();
    let now = desk.stage.sublayer(&root).unwrap();
    let (start, bytes) = (now.version(), now.export_snapshot().unwrap());
    let theirs = Sublayer::from_snapshot(root.clone(), &bytes).unwrap();
    let mut other = Stage::from_sublayers(vec![theirs]).unwrap();
    let one = |stage: &Stage| match stage.prim(&red).unwrap().value("pixels") {
        Some(Value::Tiles(tiles)) => (**tiles).clone(),
        _ => panic!("no pixels"),
    };
    let was = one(&desk.stage).blocks().next().unwrap();
    // Two people paint on it at the same time, each half of all of it.
    for (stage, level) in [(&mut desk.stage, 10u8), (&mut other, 200)] {
        let mut record = (*desk.blocks.read(was).unwrap()).clone();
        record.pixels.iter_mut().step_by(4).for_each(|v| *v = level);
        record.was = Some(was);
        record.cover = Some(vec![128; 256 * 256]);
        let name = desk.blocks.put(record);
        let mut tiles = one(stage);
        tiles.put([([0, 0], Content::Block(name))]);
        let set = Op::SetValue {
            path: red.clone(),
            attr: "pixels".into(),
            value: Some(Value::Tiles(tiles.into())),
        };
        let edit = |tx: &mut bae_model::Transaction<'_>| tx.apply(set).map(|_| ());
        let done = stage.transact::<_, bae_model::ModelError>(&me(), "paint", edit);
        done.unwrap();
    }
    let theirs = other.sublayer(&root).unwrap().export_updates(&start);
    desk.stage.import_updates(&root, &theirs.unwrap()).unwrap();
    let plan = Plan::of(&desk.stage, &photo).unwrap();
    let mut all = |name: BlockName| desk.blocks.read(name).ok();
    assert!(plan.tile([0, 0], &mut all).missing.is_empty());
    let mut without = |name: BlockName| (name != was).then(|| desk.blocks.read(name).ok())?;
    let picture = plan.tile([0, 0], &mut without);
    assert_eq!(picture.missing, [was]);
    assert!(picture.unfit.is_empty());
}

/// A text, a shape or a smart object out of a file is seen as the pixels that came with it, with its
/// mode and its opacity. One without any is not, and that is said.
#[test]
fn what_came_with_its_pixels_is_seen() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    desk.layer(&photo, [255, 255, 255, 255], 0, 200);
    let red = desk.layer(&photo, [255, 0, 0, 255], 0, 100);
    desk.set(&red, "blend_mode", Value::Enum("multiply".into()));
    let seen = desk.pixel([9, 9]);
    assert_eq!(seen, [255, 0, 0, 255]);
    let empty = desk.run("photo.create_layer", json!({"within": photo}));
    let empty = path(&empty["path"]);
    for (kind, is) in [
        ("text", LayerKind::Text),
        ("shape", LayerKind::Shape),
        ("smart", LayerKind::Smart),
        ("fill", LayerKind::Fill),
    ] {
        desk.set(&red, "kind", Value::Enum(kind.into()));
        assert_eq!(desk.pixel([9, 9]), seen, "{kind}");
        let plan = Plan::of(&desk.stage, &photo).unwrap();
        assert_eq!(plan.lacks(), [], "{kind}");
        desk.set(&empty, "kind", Value::Enum(kind.into()));
        let plan = Plan::of(&desk.stage, &photo).unwrap();
        let what: Vec<_> = plan.lacks().iter().map(|l| (&l.of, l.what)).collect();
        assert_eq!(what, [(&empty, Missing::Layer(is))]);
        desk.set(&empty, "kind", Value::Enum("pixels".into()));
    }
}

/// Photoshop 27.3 shows a mask with a feather of 12.5 so: of a hole 160 pixels wide in black on
/// white what is there from its middle to the right, and down.
#[test]
fn a_mask_is_as_soft_as_in_photoshop() {
    const RIGHT: [i32; 17] = [
        255, 255, 255, 255, 255, 255, 255, 255, 254, 248, 235, 210, 172, 127, 82, 45, 20,
    ];
    const DOWN: [i32; 15] = [
        255, 255, 255, 255, 255, 255, 254, 245, 219, 172, 112, 56, 20, 4, 0,
    ];
    let mut desk = Desk::new();
    // The hole goes over the edges of tiles. The other way round it is a spot whose edge goes on
    // in tiles where the mask has no pixels.
    for (middle, hides) in [(250, false), (170, true)] {
        let new = json!({"size": [600, 600], "background": "white"});
        desk.photo = path(&desk.run("photo.create", new)["path"]);
        let new = json!({"within": desk.photo});
        let layer = path(&desk.run("photo.create_layer", new)["path"]);
        desk.run("photo.fill", json!({"to": layer, "color": [0, 0, 0]}));
        let mask = json!({"layer": layer, "feather": 12.5, "hide": hides});
        let mask = path(&desk.run("photo.create_mask", mask)["path"]);
        let ink = if hides { 1 } else { 0 };
        let spot = json!({"to": mask, "color": [ink], "points": [[middle, middle]],
            "brush": {"size": 160, "hardness": 100}});
        desk.run("photo.stroke", spot);
        let right = RIGHT
            .iter()
            .enumerate()
            .map(|(n, v)| ([n as i32 * 6, 0], v));
        let down = DOWN.iter().enumerate().map(|(n, v)| ([0, n as i32 * 8], v));
        for ([x, y], theirs) in right.chain(down) {
            let ours = i32::from(desk.pixel([middle + x, middle + y])[0]);
            let theirs = if hides { 255 - theirs } else { *theirs };
            assert!(
                (ours - theirs).abs() <= 2,
                "{hides} {x},{y}: {ours} {theirs}"
            );
        }
    }
}

/// Whatever is not drawn as Photoshop does is said, and nothing else.
#[test]
fn what_is_not_drawn_is_said() {
    let mut desk = Desk::new();
    let photo = desk.photo.clone();
    let red = desk.layer(&photo, [255, 0, 0, 255], 0, 100);
    desk.run("photo.create_mask", json!({"layer": red, "feather": 3}));
    let lacks = |desk: &Desk| -> Vec<Missing> {
        let plan = Plan::of(&desk.stage, &desk.photo).unwrap();
        plan.lacks().iter().map(|l| l.what).collect()
    };
    assert_eq!(lacks(&desk), []);
    for (at, attr, value, what) in [
        (
            &red,
            "knockout",
            Value::Enum("deep".into()),
            Missing::Knockout,
        ),
        (
            &red,
            "blend:channels",
            Value::String("g".into()),
            Missing::Channels,
        ),
        (
            &red,
            "blend:if",
            Value::FloatList(vec![0.0, 0.2, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0]),
            Missing::BlendIf,
        ),
        (
            &red,
            "blend:clipped",
            Value::Bool(false),
            Missing::ClippedAlone,
        ),
        (&photo, "color:depth", Value::Int(32), Missing::Linear),
        (
            &photo,
            "color:mode",
            Value::Enum("cmyk".into()),
            Missing::ColorMode(ColorMode::Cmyk),
        ),
    ] {
        let was = lacks(&desk).len();
        desk.set(at, attr, value);
        let now = lacks(&desk);
        assert!(
            now.len() == was + 1 && now.contains(&what),
            "{attr}: {now:?}"
        );
    }
    // Hidden: there is nothing to be missed.
    desk.run(
        "photo.update_layers",
        json!({"layers": [red], "visible": false}),
    );
    assert_eq!(lacks(&desk).len(), 2);
}
