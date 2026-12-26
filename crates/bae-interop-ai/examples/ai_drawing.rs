//! What of an .ai file a drawing of BAI has: `cargo run -p bae-interop-ai --example ai_drawing --
//! file.ai…`. With `--quiet` it prints no names of what is in them, with `--save=<folder>` it writes
//! a project of each there (without its pictures).

use std::collections::BTreeMap;
use std::time::Instant;

use bae_interop_ai::open_drawing;
use bae_model::project::Project;
use bae_model::{AuthorId, PrimPath, Stage};

fn main() {
    let (options, files): (Vec<String>, Vec<String>) =
        std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let quiet = options.iter().any(|o| o == "--quiet");
    let save = options.iter().find_map(|o| o.strip_prefix("--save="));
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
        let mut open = vec![made.path];
        while let Some(path) = open.pop() {
            let view = stage.prim(&path).unwrap();
            let kind = view.prim_type().map_or(String::new(), ToString::to_string);
            if !quiet && !view.attr_names().is_empty() {
                let name = view.value("name").and_then(|v| v.as_str());
                println!("  {} {kind} {}", path.as_str(), name.unwrap_or(""));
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
        if let Some(folder) = save {
            let file = std::path::Path::new(folder).join(format!("{n}.bae"));
            Project::from_stage(stage).save_as(&file).unwrap();
        }
    }
}
