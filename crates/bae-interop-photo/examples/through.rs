//! A .psd opened and saved again as BPS does it, for trying in the real Photoshop.
//!
//! `cargo run -p bae-interop-photo --example through -- <in.psd> <out.psd>`: a layer with a stroke
//! is put on top and the lowest layer of pixels is made half as strong; so the picture of all is
//! put together anew. With `-- <in.psd> <out.psd> only-new` all but the new layer stays as it is.
//! Without a second file it only says what is in the first: a line for each
//! layer, `depth|kind|name|mode|opacity|fill|seen|clipped|mask`.

use std::path::Path;

use bae_blocks::{Blocks, OpenBlocks};
use bae_interop_photo::{Layer, command, stage};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage};
use bae_photo::query::{self, LayerKind};
use serde_json::{Value as Json, json};

fn main() {
    let mut args = std::env::args().skip(1);
    let from = args.next().expect("a .psd");
    let to = args.next();
    let only_new = args.next().is_some();
    let dir = tempfile::tempdir().expect("a folder");
    let blocks = Blocks::new(dir.path(), None);
    let open = OpenBlocks::default();
    open.set(Some(blocks.clone()));
    let mut commands = CommandRegistry::new();
    bae_photo::register_commands(&mut commands, &open).expect("their names differ");
    command::register_commands(&mut commands, &open).expect("their names differ");
    let mut stage = Stage::new();
    let me = AuthorId::new("user:through").expect("a name");
    let run = |stage: &mut Stage, id: &str, params: Json| -> Json {
        let done = commands.execute(stage, &me, id, params);
        done.unwrap_or_else(|e| panic!("{id}: {e}")).output
    };
    let opened = run(&mut stage, "photo.open", json!({"file": from}));
    println!("kept: {}", opened["kept"]);
    let photo = PrimPath::new(opened["path"].as_str().expect("a path")).expect("a path");
    if let Some(to) = to {
        let info = query::photo_info(&stage, &photo).expect("the document");
        let lowest = |l: &query::Layer| l.kind == LayerKind::Pixels && !l.background;
        let lowest = query::layers(&stage, &photo).into_iter().rfind(lowest);
        if let Some(layer) = lowest.filter(|_| !only_new) {
            let half = json!({"layers": [layer.path], "opacity": 50});
            run(&mut stage, "photo.update_layers", half);
        }
        let new = json!({"within": photo, "name": "BPS 新图层"});
        let new = run(&mut stage, "photo.create_layer", new);
        let [wide, high] = info.size.map(f64::from);
        let ink = bae_photo::paint::ink(info.mode, [0.9, 0.2, 0.1]);
        let stroke = json!({"to": new["path"], "color": ink,
            "points": [[wide * 0.1, high * 0.9], [wide * 0.4, high * 0.8]],
            "brush": {"size": wide / 20.0, "hardness": 60}});
        run(&mut stage, "photo.stroke", stroke);
        let lost = command::save_file(&stage, &photo, &blocks, Path::new(&to));
        println!("not written: {:?}", lost.expect("it is saved"));
    }
    let doc = stage::see(&stage, &photo, &blocks).expect("all of it is here");
    let [wide, high] = doc.size;
    println!("size: {wide}x{high} {:?} {}", doc.mode, doc.depth);
    say(&doc.layers, 0);
}

fn percent(v: u8) -> u32 {
    (f64::from(v) * 100.0 / 255.0).round() as u32
}

fn say(layers: &[Layer], depth: usize) {
    for layer in layers {
        let looks = &layer.looks;
        let mask = layer.mask.as_ref().map_or("-".to_owned(), |m| {
            format!(
                "{},{},{},{}",
                m.enabled,
                m.linked,
                percent(m.density),
                m.feather
            )
        });
        println!(
            "{depth}|{:?}|{}|{}|{}|{}|{}|{}|{mask}",
            layer.kind,
            layer.name,
            looks.blend,
            percent(looks.opacity),
            percent(looks.fill),
            looks.visible,
            looks.clipped,
        );
        say(&layer.layers, depth + 1);
    }
}
