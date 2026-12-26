//! A project with blocks for an earlier BAE to open, change and save, and whether it still has
//! them all then (`docs/spec/blocks.md` §5):
//!
//! ```text
//! cargo run -p bae-blocks --example old_version -- make a.bae
//! (open a.bae in BAE 0.2.4, change something, save)
//! cargo run -p bae-blocks --example old_version -- check a.bae
//! ```

use std::path::Path;
use std::sync::Arc;

use bae_blocks::{Blocks, Record, needed};
use bae_model::tiles::Content;
use bae_model::{
    AuthorId, ModelError, Op, PrimPath, PrimType, Project, TileFormat, Tiles, Value, WriteJob,
};

const COUNT: u32 = 200;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, file] = &args[..] else {
        return Err("old_version make|check <file>".into());
    };
    let file = Path::new(file);
    let cache = std::env::temp_dir().join(format!("bae-blocks-{}", std::process::id()));
    match what.as_str() {
        "make" => make(file, &cache)?,
        "check" => check(file, &cache)?,
        _ => return Err("old_version make|check <file>".into()),
    }
    Ok(())
}

fn make(file: &Path, cache: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let format = TileFormat {
        side: 256,
        channels: 4,
        bytes: 1,
    };
    let blocks = Blocks::new(cache, None);
    let mut tiles = Tiles::new(format);
    let mut new = Vec::new();
    for n in 0..COUNT {
        let pixels = (0..256 * 256).flat_map(|i: u32| (i.wrapping_mul(n + 1) ^ n).to_le_bytes());
        let record = Record::new(format, pixels.collect()).ok_or("not a record")?;
        new.push((
            [(n % 20) as i32, (n / 20) as i32],
            Content::Block(blocks.put(record)),
        ));
    }
    tiles.put(new);
    let mut project = Project::new();
    let photo = PrimPath::new("/photo")?;
    let layer = photo.child("layer")?;
    let create = |path: &PrimPath, prim_type| Op::CreatePrim {
        path: path.clone(),
        specifier: Default::default(),
        prim_type: Some(prim_type),
        index: None,
    };
    let ops = [
        create(&photo, PrimType::PHOTO),
        create(&layer, PrimType::PHOTO_LAYER),
        Op::SetValue {
            path: layer,
            attr: "pixels".into(),
            value: Some(Value::Tiles(Arc::new(tiles))),
        },
    ];
    let me = AuthorId::new("user:me")?;
    project.stage.transact(&me, "make", |tx| {
        ops.into_iter()
            .try_for_each(|op| tx.apply(op).map(|_| ()))?;
        Ok::<_, ModelError>(())
    })?;
    let (embed, forget) = blocks.for_save(needed(&project.stage), true)?;
    let contents = project.contents().also(embed, forget);
    contents.write(file, WriteJob::default())?;
    blocks.close(false);
    println!("{COUNT} blocks in {}", file.display());
    Ok(())
}

fn check(file: &Path, cache: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let project = Project::open(file)?;
    let blocks = Blocks::new(cache, Some(file));
    let names = needed(&project.stage);
    let there = names.iter().filter(|n| blocks.read(**n).is_ok()).count();
    let prims = project.stage.prims_of(&PrimType::PHOTO_LAYER).len();
    let comps = project.stage.prims_of(&PrimType::COMP).len();
    println!(
        "{there} of {} blocks, {prims} photo layers, {comps} comps",
        names.len()
    );
    match there == COUNT as usize && names.len() == there {
        true => Ok(()),
        false => Err("not all of them".into()),
    }
}
