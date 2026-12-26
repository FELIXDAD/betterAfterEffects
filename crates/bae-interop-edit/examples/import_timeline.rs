//! A timeline file as a BAE project, to look at what the import makes of it:
//!
//! ```sh
//! cargo run -p bae-interop-edit --example import_timeline -- edit.prproj out.bae
//! cargo run -p bae-interop-edit --example import_timeline -- edit.prproj out.bae sequences
//! ```
//!
//! Prints the layers and the report. Effects stay placeholders: this crate has
//! none of BAE's definitions.

use std::sync::Arc;

use bae_interop_edit::{Choice, Make, plan, read};
use bae_model::{AuthorId, Op, Project};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("which file?")?;
    let out = args.next();
    let make = match args.next().as_deref() {
        Some("sequences") => Make::Sequences,
        _ => Make::Comps,
    };
    let start = std::time::Instant::now();
    let timeline = read(file.as_ref())?;
    let parsed = start.elapsed();
    let mut project = Project::new();
    let options = bae_interop_ae::ImportOptions {
        at_root: true,
        ..Default::default()
    };
    let effects: bae_interop_ae::Effects = Arc::new(|_| None);
    let made = plan(
        &timeline,
        file.as_ref(),
        &Choice {
            make,
            ..Default::default()
        },
        &project.stage,
        &effects,
        &options,
    )?;
    println!(
        "read in {parsed:?}, planned in {:?}",
        start.elapsed() - parsed
    );
    let author = AuthorId::system();
    let root = bae_model::PrimPath::root();
    let stage = &mut project.stage;
    stage.transact(&author, "import", |tx| {
        for item in made.tree.children {
            tx.apply(Op::RestorePrim {
                path: root.child(&item.name)?,
                tree: item,
                index: None,
            })?;
        }
        Ok::<(), bae_model::ModelError>(())
    })?;
    println!("in the project after {:?}", start.elapsed());
    for comp in &made.report.comps {
        println!("{comp}");
        for layer in stage.children(&comp.child("layers")?) {
            let view = stage.prim(&layer).ok_or("gone")?;
            let of = |a: &str| view.value(a).map(|v| format!("{v:?}")).unwrap_or_default();
            println!(
                "  {}: start {} in {} out {} stretch {} {}",
                layer.name(),
                of("start_time"),
                of("in_point"),
                of("out_point"),
                of("stretch"),
                of("source"),
            );
        }
    }
    for e in &made.report.entries {
        println!("! {} — {}: {}", e.location, e.what, e.detail);
    }
    if let Some(out) = out {
        project.save_as(out)?;
    }
    Ok(())
}
