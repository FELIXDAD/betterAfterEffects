//! What of an .ai file a drawing of BAI has: `cargo run -p bae-interop-ai --example ai_drawing --
//! file.ai…`. With `--quiet` it prints no names of what is in them, with `--save=<folder>` it writes
//! a project of each there (without its pictures), with `--again=<folder>` an .ai file of each, and
//! says what of it is not as it is in the drawing. `--do=<file.json>`: before that these commands,
//! `[["art.transform", {"objects": ["@plain"], "move": [10, 0]}]]`; `@plain` is the object with
//! that name. `--each=move`: before that every object is moved, by too little to be seen,
//! `--each=name`: gets another name. `--anew`: written without the file it was opened from.
//! `--shown=<folder>`: a picture of all artwork of each, 1200 pixels its longer side.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use bae_draw::effects::Soft;
use bae_draw::scene::{Along, NoSources, Sources};
use bae_interop_ai::drawn::Drawn;
use bae_interop_ai::export::{Pages, drawn};
use bae_interop_ai::{open_drawing, save_drawing_file};
use bae_model::project::Project;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, TextDocument};
use bae_vector::Picture;
use bae_vector::scene::DrawItem;
use serde_json::Value as Json;

fn main() {
    let (options, files): (Vec<String>, Vec<String>) =
        std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let quiet = options.iter().any(|o| o == "--quiet");
    let anew = options.iter().any(|o| o == "--anew");
    let option = |name: &str| options.iter().find_map(|o| o.strip_prefix(name));
    let (save, again, does) = (option("--save="), option("--again="), option("--do="));
    let each = option("--each=");
    let shown = option("--shown=");
    let does: Vec<(String, Json)> = does.map_or(Vec::new(), |file| {
        let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{file}: {e}"))
    });
    let mut commands = CommandRegistry::new();
    bae_draw::register_commands(&mut commands).unwrap();
    for (n, file) in files.iter().enumerate() {
        let bytes = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        let started = Instant::now();
        let opened = match open_drawing(&bytes) {
            Ok(opened) => opened,
            Err(e) => {
                println!("{n}: {} KB, not opened: {e}", bytes.len() / 1024);
                continue;
            }
        };
        let read = started.elapsed();
        let (boards, layers) = (opened.artboards.len(), opened.layers.len());
        let (pictures, symbols) = (opened.pictures.len(), opened.symbols.len());
        let (cmyk, data) = (opened.cmyk, opened.data.len());
        let own = opened.pictures.clone();
        let mut notes: BTreeMap<String, usize> = BTreeMap::new();
        for note in &opened.notes {
            *notes.entry(format!("{:?}", note.what)).or_default() += 1;
        }
        let mut stage = Stage::new();
        let me = AuthorId::system();
        let started = Instant::now();
        let places: Vec<PrimPath> = (0..pictures)
            .map(|i| PrimPath::new(&format!("/p{i}")).unwrap())
            .collect();
        // (Pictures need files: here there are none.)
        for path in &places {
            let make = |tx: &mut bae_model::Transaction<'_>| {
                tx.apply(bae_model::Op::CreatePrim {
                    path: path.clone(),
                    specifier: bae_model::Specifier::Def,
                    prim_type: Some(bae_model::PrimType::ASSET),
                    index: None,
                })
            };
            stage.transact(&me, "picture", make).unwrap();
        }
        let made = stage.transact(&me, "open", |tx| opened.create(tx, None, None, &places));
        let made = made.unwrap_or_else(|e| panic!("{n}: {e}")).0;
        let took = started.elapsed();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut named: HashMap<String, PrimPath> = HashMap::new();
        let mut objects: Vec<(PrimPath, bool)> = Vec::new();
        let mut open = vec![made.path.clone()];
        while let Some(path) = open.pop() {
            let view = stage.prim(&path).unwrap();
            let kind = view.prim_type().map_or(String::new(), ToString::to_string);
            if !quiet && !view.attr_names().is_empty() {
                let name = view.value("name").and_then(|v| v.as_str());
                println!("  {} {kind} {}", path.as_str(), name.unwrap_or(""));
            }
            if let Some(name) = view.value("name").and_then(|v| v.as_str()) {
                named.insert(name.to_owned(), path.clone());
            }
            let art = matches!(
                kind.as_str(),
                "ArtPath" | "ArtGroup" | "ArtText" | "ArtImage" | "ArtInstance"
            );
            if art {
                let on_layer = path
                    .parent()
                    .and_then(|p| stage.prim(&p)?.prim_type().cloned());
                objects.push((
                    path.clone(),
                    on_layer == Some(bae_model::PrimType::ART_LAYER),
                ));
            }
            *kinds.entry(kind).or_default() += 1;
            open.extend(stage.children(&path));
        }
        println!(
            "{n}: {} KB, data {} KB, read {read:.0?}, made {took:.0?}, cmyk {cmyk}, {boards} artboards, \
             {layers} layers, {pictures} pictures, {symbols} symbols; {kinds:?}; kept as they are {notes:?}",
            bytes.len() / 1024,
            data / 1024,
        );
        for (id, params) in &does {
            let params = with_paths(params, &named);
            let run = commands.execute(&mut stage, &me, id, params);
            run.unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        if let Some(folder) = shown {
            let pictures = own.iter().map(|p| {
                let pixels = p.pixels.as_ref()?.to_vec();
                Picture::new(p.size, pixels, true).map(Arc::new)
            });
            let sources = Shown {
                drawn: Drawn::default(),
                pictures: pictures.collect(),
            };
            let all = Pages::Objects(Vec::new());
            for page in drawn(&stage, &made.path, &sources, &all) {
                let side = page.size[0].max(page.size[1]).max(1.0);
                let scale = (1200.0 / side).min(7.76);
                let size = page.size.map(|v| (v * scale - 1e-6).ceil().max(1.0) as u32);
                let started = Instant::now();
                let pixels = page.pixels(scale, size, Some([255; 3]));
                println!("  shown: {size:?} in {:.0?}", started.elapsed());
                let file = std::path::Path::new(folder).join(format!("{n}.png"));
                let file = std::fs::File::create(file).unwrap();
                let mut encoder = png::Encoder::new(file, size[0], size[1]);
                encoder.set_color(png::ColorType::Rgba);
                let mut writer = encoder.write_header().unwrap();
                writer.write_image_data(&pixels).unwrap();
                writer.finish().unwrap();
            }
        }
        if let Some(each) = each {
            let mut refused = 0;
            for (i, (path, on_layer)) in objects.iter().enumerate() {
                let (id, params) = match each {
                    // (What is in a group goes with it.)
                    "move" if !on_layer => continue,
                    "move" => (
                        "art.transform",
                        serde_json::json!({"objects": [path], "move": [0.004, 0.004]}),
                    ),
                    _ => (
                        "art.update",
                        serde_json::json!({"objects": [path], "name": format!("object {i}")}),
                    ),
                };
                refused += usize::from(commands.execute(&mut stage, &me, id, params).is_err());
            }
            println!("  each: {} objects, {refused} refused", objects.len());
        }
        if let Some(folder) = again {
            let started = Instant::now();
            let from = (!anew).then_some(&bytes[..]);
            let saved = save_drawing_file(&stage, &made.path, &NoSources, from);
            let saved = saved.unwrap_or_else(|e| panic!("{file}: {e}"));
            let mut lost: BTreeMap<String, usize> = BTreeMap::new();
            for one in &saved.lost {
                *lost.entry(format!("{:?}", one.what)).or_default() += 1;
            }
            for one in saved.lost.iter().take(5) {
                println!("  not as it is: {:?} {:?}", one.what, one.object);
            }
            let took = started.elapsed();
            let size = saved.data.len() / 1024;
            println!("  again: {size} KB in {took:.0?}; not as it is: {lost:?}");
            let file = std::path::Path::new(folder).join(format!("{n}.ai"));
            std::fs::write(file, &saved.data).unwrap();
        }
        if let Some(folder) = save {
            let file = std::path::Path::new(folder).join(format!("{n}.bae"));
            Project::from_stage(stage).save_as(&file).unwrap();
        }
    }
}

/// Letters by the fonts of this computer, pictures as they are in the file.
struct Shown {
    drawn: Drawn,
    pictures: Vec<Option<Arc<Picture>>>,
}

impl Sources for Shown {
    fn text(
        &self,
        _: &PrimPath,
        text: &TextDocument,
        along: Option<&Along>,
    ) -> Option<Vec<DrawItem>> {
        Some(self.drawn.text(text, along))
    }

    fn picture(&self, _: &Stage, asset: &PrimPath) -> Option<Arc<Picture>> {
        let number = asset.name().strip_prefix('p')?.parse::<usize>().ok()?;
        self.pictures.get(number)?.clone()
    }

    fn ink(&self, _: &PrimPath, _: [f64; 4]) -> Option<[f64; 3]> {
        None
    }

    fn soft(&self, items: &[DrawItem], soft: &Soft, resolution: f64) -> Option<DrawItem> {
        self.drawn.soft(items, soft, resolution)
    }
}

/// `params` with the paths of what has the names that are in it.
fn with_paths(params: &Json, named: &HashMap<String, PrimPath>) -> Json {
    match params {
        Json::String(text) => match text.strip_prefix('@') {
            Some(name) => {
                let path = named.get(name).unwrap_or_else(|| panic!("no {name}"));
                Json::String(path.as_str().to_owned())
            }
            None => params.clone(),
        },
        Json::Array(all) => all.iter().map(|one| with_paths(one, named)).collect(),
        Json::Object(all) => {
            let each = all.iter().map(|(k, v)| (k.clone(), with_paths(v, named)));
            Json::Object(each.collect())
        }
        _ => params.clone(),
    }
}
