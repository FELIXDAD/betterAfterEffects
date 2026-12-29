//! Files made here, opened, worked on and written back.

use bae_blocks::{Blocks, OpenBlocks};
use bae_interop_photo::format::{
    self, BlendMode, ColorMode, GroupSpec, LayerSpec, MaskSpec, PixelData, PsdBuilder, PsdFile,
    Rect, TaggedBlock,
};
use bae_interop_photo::{Doc, What, command, file, stage};
use bae_model::{AuthorId, BlockName, CommandError, CommandRegistry, PrimPath, Stage, Value};
use bae_photo::compose::Plan;
use bae_photo::query::{self, LayerKind};
use serde_json::{Value as Json, json};

const OF: &str = "0123456789abcdef";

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
        command::register_commands(&mut commands, &open).unwrap();
        Desk {
            stage: Stage::new(),
            commands,
            blocks,
            _dir: dir,
        }
    }

    #[track_caller]
    fn run(&mut self, id: &str, params: Json) {
        let done = self.commands.execute(&mut self.stage, &me(), id, params);
        done.unwrap();
    }

    fn open(&mut self, file: &PsdFile) -> (PrimPath, Doc) {
        let (doc, _) = file::read(file, &self.blocks).unwrap();
        let put = |tx: &mut bae_model::Transaction<'_>| stage::put(tx, &doc, "a", Some(OF));
        let made = self.stage.transact::<_, CommandError>(&me(), "Open", put);
        (made.unwrap().0, doc)
    }

    fn see(&self, photo: &PrimPath) -> Doc {
        stage::see(&self.stage, photo, &self.blocks).unwrap()
    }

    fn write(&self, photo: &PrimPath, original: Option<&PsdFile>) -> file::Written {
        let plan = Plan::of(&self.stage, photo).unwrap();
        let merged = |at: [i32; 2]| {
            let mut read = |name: BlockName| self.blocks.read(name).ok();
            plan.tile(at, &mut read).rgba
        };
        file::write(&self.see(photo), original, &self.blocks, &merged).unwrap()
    }

    /// Written, and read again as another program would.
    fn again(&self, photo: &PrimPath, original: &PsdFile) -> (PsdFile, Doc) {
        let file::Written::File(file, _) = self.write(photo, Some(original)) else {
            panic!("it is changed");
        };
        let bytes = file.to_bytes().unwrap();
        let file = PsdFile::from_bytes(&bytes).unwrap();
        file.validate().unwrap();
        let (doc, _) = file::read(&file, &self.blocks).unwrap();
        (file, doc)
    }

    fn at(&self, photo: &PrimPath, name: &str) -> PrimPath {
        let mut all = query::all_layers(&self.stage, photo).into_iter();
        all.find(|l| l.name == name)
            .unwrap_or_else(|| panic!("{name}"))
            .path
    }
}

/// Colors that change slowly.
fn colors(wide: u32, high: u32, seed: u32) -> PixelData {
    let one = |i: u32| {
        let (x, y) = (i % wide, i / wide);
        [x + seed, y * 3, x + y, 255 - (x * y) % 200].map(|v| v as u8)
    };
    PixelData::Rgba8((0..wide * high).flat_map(one).collect())
}

fn layer(name: &str, at: [i32; 2], size: [u32; 2], seed: u32) -> LayerSpec {
    let pixels = colors(size[0], size[1], seed);
    LayerSpec::new(name, at[0], at[1], size[0], size[1], pixels)
}

/// 600 × 400: a layer over the edge, a group with a masked one and one clipped to it, and a block
/// that nobody knows.
fn example() -> PsdFile {
    let mut builder = PsdBuilder::new(600, 400)
        .color_mode(ColorMode::Rgb)
        .resolution(300.0);
    builder.push_layer(layer("low", [-20, 30], [300, 200], 1));
    let mut group = GroupSpec::new("group");
    group.blend_mode = BlendMode::PassThrough;
    builder.begin_group(group);
    let mut masked = layer("masked", [100, 50], [400, 300], 40);
    masked.opacity = 128;
    masked.fill_opacity = Some(200);
    masked.mask = Some(MaskSpec {
        rect: Rect::from_xywh(120, 60, 100, 90),
        data: (0..9000u32).map(|i| (i % 251) as u8).collect(),
        default_color: 255,
        disabled: false,
    });
    masked.extra_blocks = vec![TaggedBlock::new(*b"zzzz", vec![1, 2, 3, 4])];
    builder.push_layer(masked);
    let mut clipped = layer("clipped", [150, 0], [90, 390], 90);
    clipped.clipping = true;
    clipped.blend_mode = BlendMode::SoftLight;
    clipped.visible = false;
    builder.push_layer(clipped);
    builder.end_group().unwrap();
    let mut file = builder.build().unwrap();
    // Two are linked, under a number of the file's own.
    let links = (0..file.layers().len()).flat_map(|n| [0, if n == 0 || n == 2 { 9 } else { 0 }]);
    file.resources
        .push(format::ImageResource::new(1026, links.collect()));
    // (As files of Photoshop have them.)
    for (n, rec) in file.layers_mut().iter_mut().enumerate() {
        rec.blocks.retain(|b| &b.key != b"lyid");
        rec.blocks.push(TaggedBlock::layer_id(n as u32 + 2));
    }
    PsdFile::from_bytes(&file.to_bytes().unwrap()).unwrap()
}

#[test]
fn a_file_is_a_document_and_nobody_changed_it() {
    let original = example();
    let mut desk = Desk::new();
    let (photo, doc) = desk.open(&original);
    assert_eq!(desk.see(&photo), doc);
    let info = query::photo_info(&desk.stage, &photo).unwrap();
    assert_eq!((info.size, info.resolution), ([600, 400], 300.0));
    let names: Vec<String> = query::all_layers(&desk.stage, &photo)
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, ["group", "clipped", "masked", "low"]);
    let masked = query::layer(&desk.stage, &desk.at(&photo, "masked")).unwrap();
    assert!((masked.opacity * 255.0 - 128.0).abs() < 0.01 && masked.mask.is_some());
    let mut all = query::all_layers(&desk.stage, &photo).into_iter();
    let clipped = all.find(|l| l.name == "clipped").unwrap();
    assert_eq!(clipped.clipped, Some(masked.path));
    assert!(matches!(
        desk.write(&photo, Some(&original)),
        file::Written::AsItWas
    ));
}

/// The pixels are those of the file, each of them.
#[test]
fn pixels_are_as_in_the_file() {
    let original = example();
    let mut desk = Desk::new();
    let (photo, _) = desk.open(&original);
    let low = desk.at(&photo, "low");
    desk.run(
        "photo.update_layers",
        json!({"layers": [desk.at(&photo, "group")], "visible": false}),
    );
    let plan = Plan::of(&desk.stage, &photo).unwrap();
    let mut read = |name: BlockName| desk.blocks.read(name).ok();
    let seen = plan.tile([0, 0], &mut read).rgba;
    let of = original
        .layers()
        .iter()
        .find(|l| l.name() == "low")
        .unwrap();
    let planes: Vec<Vec<u8>> = [0, 1, 2, -1]
        .map(|id| of.decode_channel(id, 8, original.header.version).unwrap())
        .into();
    for (x, y) in [(0, 30), (0, 229), (100, 100), (255, 200)] {
        let from = (y - 30) * 300 + x + 20;
        let is: Vec<u8> = planes.iter().map(|p| p[from]).collect();
        let at = (y * 256 + x) * 4;
        let off = seen[at..at + 4]
            .iter()
            .zip(&is)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(off.unwrap() <= 1, "{x} {y}");
    }
    assert!(query::layer(&desk.stage, &low).is_some());
}

/// Photoshop writes a mask as far as somebody painted on it: beside that it is what it is outside,
/// also in the same tile.
#[test]
fn a_mask_is_what_it_is_outside_beside_what_was_painted() {
    for outside in [255u8, 0] {
        let mut builder = PsdBuilder::new(600, 400).color_mode(ColorMode::Rgb);
        let black = PixelData::Rgba8([0, 0, 0, 255].repeat(600 * 400));
        let mut layer = LayerSpec::new("masked", 0, 0, 600, 400, black);
        layer.mask = Some(MaskSpec {
            rect: Rect::from_xywh(120, 60, 100, 90),
            data: vec![255 - outside; 9000],
            default_color: outside,
            disabled: false,
        });
        builder.push_layer(layer);
        let file = builder.build().unwrap();
        let mut desk = Desk::new();
        let (photo, _) = desk.open(&PsdFile::from_bytes(&file.to_bytes().unwrap()).unwrap());
        let plan = Plan::of(&desk.stage, &photo).unwrap();
        let mut read = |name: BlockName| desk.blocks.read(name).ok();
        for (at, painted) in [
            ([120, 60], true),
            ([219, 149], true),
            ([119, 60], false),
            ([220, 100], false),
            ([160, 150], false),
            ([375, 315], false),
            ([500, 50], false),
        ] {
            let there = plan.tile_from(at, &mut read).rgba[3];
            let mask = if painted { 255 - outside } else { outside };
            assert_eq!(there, mask, "{at:?}, outside {outside}");
        }
    }
}

#[test]
fn what_is_changed_is_written_and_the_rest_is_copied() {
    let original = example();
    let mut desk = Desk::new();
    let (photo, _) = desk.open(&original);
    let [low, masked, clipped] = ["low", "masked", "clipped"].map(|name| desk.at(&photo, name));
    let looks =
        json!({"layers": [masked], "opacity": 40, "blend_mode": "multiply", "name": "图层"});
    desk.run("photo.update_layers", looks);
    desk.run("photo.move", json!({"layers": [clipped], "by": [7, -3]}));
    let paint = json!({"to": low, "points": [[50, 100], [200, 100]], "color": [1, 0, 0],
        "brush": {"size": 30}});
    desk.run("photo.stroke", paint);
    let (file, doc) = desk.again(&photo, &original);
    let rec = |file: &PsdFile, name: &str| {
        let found = file.layers().iter().find(|l| l.name() == name);
        found.unwrap_or_else(|| panic!("{name}")).clone()
    };
    // Only its looks: channels, mask and the block nobody knows are the same bytes.
    let (was, now) = (rec(&original, "masked"), rec(&file, "图层"));
    assert_eq!(
        (&was.channels, &was.mask, was.rect),
        (&now.channels, &now.mask, now.rect)
    );
    assert_eq!(now.block(b"zzzz").unwrap().data, [1, 2, 3, 4]);
    assert_eq!((now.opacity, now.blend_mode), (102, BlendMode::Multiply));
    // Only moved: the same bytes elsewhere.
    let (was, now) = (rec(&original, "clipped"), rec(&file, "clipped"));
    assert_eq!(was.channels, now.channels);
    assert_eq!((now.rect.left, now.rect.top), (157, -3));
    // Painted on: the ink is there, and what was beside it.
    let (was, now) = (rec(&original, "low"), rec(&file, "low"));
    let pixel = |rec: &format::LayerRecord, id: i16, at: [i32; 2]| {
        let plane = rec.decode_channel(id, 8, original.header.version).unwrap();
        let wide = rec.rect.width() as i32;
        plane[((at[1] - rec.rect.top) * wide + at[0] - rec.rect.left) as usize]
    };
    assert_eq!(
        [0, 1, 2, -1].map(|id| pixel(&now, id, [120, 100])),
        [255, 0, 0, 255]
    );
    for id in [0, 1, 2, -1] {
        assert_eq!(pixel(&now, id, [120, 180]), pixel(&was, id, [120, 180]));
    }
    // And the document that comes of it is the one it was.
    let mut seen = desk.see(&photo);
    let found = |doc: &Doc| {
        let names = doc
            .layers
            .iter()
            .map(|l| (l.name.clone(), l.looks.clone(), l.layers.len()));
        names.collect::<Vec<_>>()
    };
    assert_eq!(found(&doc), found(&seen));
    seen.layers.truncate(1);
    assert_eq!(doc.layers[0], seen.layers[0]);
    // What it looks like is in it, for others.
    let all = file.composite_rgba8().unwrap();
    assert_eq!((all.width, all.height), (600, 400));
}

#[test]
fn layers_that_are_new_gone_and_elsewhere() {
    let original = example();
    let mut desk = Desk::new();
    let (photo, _) = desk.open(&original);
    let (group, low) = (desk.at(&photo, "group"), desk.at(&photo, "low"));
    desk.run(
        "photo.delete_layers",
        json!({"layers": [desk.at(&photo, "clipped")]}),
    );
    let new = json!({"within": group, "name": "new", "above": desk.at(&photo, "masked")});
    desk.run("photo.create_layer", new);
    let to = desk.at(&photo, "new");
    let fill =
        json!({"to": to, "color": [0, 1, 0], "selection": [{"rectangle": [300, 200, 310, 220]}]});
    desk.run("photo.fill", fill);
    desk.run("photo.create_mask", json!({"layer": to, "hide": true}));
    let dot = json!({"to": format!("{to}/mask"), "points": [[305, 210]], "color": [1], "brush": {"size": 8}});
    desk.run("photo.stroke", dot);
    desk.run("photo.group", json!({"layers": [low], "name": "二"}));
    let (file, doc) = desk.again(&photo, &original);
    assert_eq!(doc.layers.len(), 2);
    let names = |doc: &Doc| -> Vec<(String, Vec<String>)> {
        let inner =
            |l: &bae_interop_photo::Layer| l.layers.iter().map(|l| l.name.clone()).collect();
        doc.layers
            .iter()
            .map(|l| (l.name.clone(), inner(l)))
            .collect()
    };
    assert_eq!(names(&doc), names(&desk.see(&photo)));
    let made = &doc.layers[0].layers[0];
    assert_eq!((made.name.as_str(), made.kind), ("new", LayerKind::Pixels));
    let mask = made.mask.as_ref().unwrap();
    assert!(!mask.outside && !mask.pixels.tiles.is_empty());
    let rec = file.layers().iter().find(|l| l.name() == "new").unwrap();
    assert_eq!(
        (rec.rect.left, rec.rect.top, rec.rect.right, rec.rect.bottom),
        (300, 200, 310, 220)
    );
    let mut ids: Vec<u32> = file.layers().iter().filter_map(|l| l.layer_id()).collect();
    ids.sort_unstable();
    let count = ids.len();
    ids.dedup();
    assert_eq!((ids.len(), count), (file.layers().len(), count));
}

/// Documents that were never a file, in every color mode and depth.
#[test]
fn a_new_document_becomes_a_file() {
    for (mode, depth) in [
        ("rgb", 8),
        ("rgb", 16),
        ("rgb", 32),
        ("cmyk", 8),
        ("cmyk", 16),
        ("lab", 8),
        ("gray", 16),
    ] {
        let mut desk = Desk::new();
        let new = json!({"size": [300, 280], "color_mode": mode, "depth": depth});
        let made = desk
            .commands
            .execute(&mut desk.stage, &me(), "photo.create", new)
            .unwrap();
        let photo = PrimPath::new(made.output["path"].as_str().unwrap()).unwrap();
        desk.run(
            "photo.create_layer",
            json!({"within": photo, "name": "ink"}),
        );
        let to = desk.at(&photo, "ink");
        let dot = json!({"to": to, "points": [[150, 150], [250, 200]], "brush": {"size": 40, "hardness": 50}});
        desk.run("photo.stroke", dot);
        let file::Written::File(file, notes) = desk.write(&photo, None) else {
            panic!("there is no file it was");
        };
        assert_eq!(notes, []);
        let file = PsdFile::from_bytes(&file.to_bytes().unwrap()).unwrap();
        file.validate().unwrap();
        let (doc, notes) = file::read(&file, &desk.blocks).unwrap();
        assert_eq!(notes, []);
        let seen = desk.see(&photo);
        assert_eq!(
            (doc.size, doc.mode, doc.depth),
            (seen.size, seen.mode, seen.depth),
            "{mode} {depth}"
        );
        assert!(doc.layers[1].looks.background, "{mode} {depth}");
        // (Tiles at the edge are cut off there.)
        let first = |doc: &Doc| doc.layers[1].pixels.as_ref().unwrap().tiles[&[0, 0]];
        assert_eq!(first(&doc), first(&seen), "{mode} {depth}");
        // (Tiles begin where the pixels do: they are others, and look the same.)
        let mut other = Desk::new();
        let (again, _) = other.open(&file);
        let picture = |desk: &Desk, photo: &PrimPath| {
            let plan = Plan::of(&desk.stage, photo).unwrap();
            let mut read = |name: BlockName| desk.blocks.read(name).ok();
            plan.tile([0, 0], &mut read).rgba
        };
        assert_eq!(
            picture(&desk, &photo),
            picture(&other, &again),
            "{mode} {depth}"
        );
    }
}

#[test]
fn what_is_not_known_is_said() {
    let mut original = example();
    let rec = &mut original.layers_mut()[0];
    rec.blocks.push(TaggedBlock::new(*b"TySh", vec![0; 8]));
    rec.blocks.push(TaggedBlock::new(*b"lfx2", vec![0; 8]));
    let mut desk = Desk::new();
    let (_, notes) = file::read(&original, &desk.blocks).unwrap();
    let what: Vec<What> = notes.into_iter().map(|n| n.what).collect();
    assert_eq!(
        what,
        [What::AsItWas("TySh".into()), What::Hidden("lfx2".into())]
    );
    let (photo, _) = desk.open(&original);
    let text = desk.at(&photo, "low");
    assert_eq!(
        query::layer(&desk.stage, &text).unwrap().kind,
        LayerKind::Text
    );
    let of = desk.stage.prim(&text).unwrap().value("psd:of").cloned();
    assert_eq!(of, Some(Value::String(format!("{OF}:2"))));
    assert!(matches!(
        desk.write(&photo, Some(&original)),
        file::Written::AsItWas
    ));
}

/// From the disk and to it, as the program does.
#[test]
fn a_file_on_the_disk_is_opened_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("海报.psd"), dir.path().join("copy.psd"));
    let bytes = example().to_bytes().unwrap();
    std::fs::write(&from, &bytes).unwrap();
    let mut desk = Desk::new();
    let open = json!({"file": from.to_str().unwrap()});
    let done = desk
        .commands
        .execute(&mut desk.stage, &me(), "photo.open", open);
    let photo = PrimPath::new(done.unwrap().output["path"].as_str().unwrap()).unwrap();
    assert_eq!(query::photo_info(&desk.stage, &photo).unwrap().name, "海报");
    // The file may go: a copy of it is with the project.
    std::fs::remove_file(&from).unwrap();
    let save = |desk: &Desk| command::save_file(&desk.stage, &photo, &desk.blocks, &to).unwrap();
    assert_eq!(save(&desk), []);
    assert!(std::fs::read(&to).unwrap() == bytes, "nobody changed it");
    let small = json!({"photo": photo, "size": [300, 200], "corner": [100, 50]});
    desk.run("photo.set_canvas", small);
    assert_eq!(save(&desk), []);
    let file = PsdFile::from_bytes(&std::fs::read(&to).unwrap()).unwrap();
    assert_eq!((file.header.width, file.header.height), (300, 200));
    // What was at the new corner is at the file's; also in the picture for others.
    let low = file.layers().iter().find(|l| l.name() == "low").unwrap();
    assert_eq!((low.rect.left, low.rect.top), (-120, -20));
    let plan = Plan::of(&desk.stage, &photo).unwrap();
    let mut read = |name: BlockName| desk.blocks.read(name).ok();
    let seen = plan.tile_from([100, 50], &mut read).rgba;
    let all = file.composite_rgba8().unwrap();
    for at in [[0usize, 0], [150, 100], [255, 199]] {
        let ours = &seen[(at[1] * 256 + at[0]) * 4..][..4];
        let theirs = &all.data[(at[1] * 300 + at[0]) * 4..][..4];
        assert_eq!(ours[3], theirs[3], "{at:?}");
        if ours[3] == 255 {
            assert_eq!(ours, theirs, "{at:?}");
        }
    }
    assert!(desk.stage.undo(&me()).is_some() && desk.stage.undo(&me()).is_some());
    assert!(query::photos(&desk.stage).is_empty());
}
