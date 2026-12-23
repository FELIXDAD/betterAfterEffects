//! Real Illustrator files, read and imported: nothing crashes, hangs or gets
//! lost. `BAE_AI_CORPUS` is a text file with one path per line,
//! `BAE_AI_PART=2/4` takes the second of four parts. What is printed has the
//! line's number, never a name.
//!
//! `BAE_AI_CORPUS=list.txt cargo test --release -p bae-interop-ai --test corpus -- --ignored --nocapture`

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bae_interop_ai::{AiItem, ImportOptions, plan_import, read_document};
use bae_model::{AuthorId, CommandRegistry, LayerKind, Stage, Time};
use bae_vector::shape_layer_scene;

const LIMIT: Duration = Duration::from_secs(60);

/// Paths and vertices of `items`.
fn count(items: &[AiItem]) -> (usize, usize) {
    let mut sum = (0, 0);
    for item in items {
        let (paths, vertices) = match item {
            AiItem::Group(g) => count(&g.items),
            AiItem::Path(p) => (1, p.subpaths.iter().map(|s| s.vertices.len()).sum()),
            _ => (0, 0),
        };
        sum = (sum.0 + paths, sum.1 + vertices);
    }
    sum
}

/// What became of one file.
fn import(file: &Path) -> Result<String, String> {
    let short = |e: bae_interop_ai::Error| {
        let text = e.to_string().replace(&*file.to_string_lossy(), "…");
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        text.replace(&*name, "…")
    };
    let start = Instant::now();
    let took = |from: Instant| from.elapsed().as_millis();
    let doc = read_document(file).map_err(|e| format!("not read: {}", short(e)))?;
    let read = took(start);
    let (mut paths, mut vertices) = (0, 0);
    for layer in doc.artboards.iter().flat_map(|a| &a.layers) {
        let (p, v) = count(&layer.items);
        (paths, vertices) = (paths + p, vertices + v);
    }
    let now = Instant::now();
    let mut stage = Stage::new();
    let plan = match plan_import(&doc, &stage, &ImportOptions::default()) {
        Ok(plan) => plan,
        Err(e) => return Err(format!("!! not planned: {}", short(e))),
    };
    let registry = CommandRegistry::with_builtins();
    (plan.batch)
        .execute(&registry, &mut stage, &AuthorId::system())
        .map_err(|e| format!("!! not made: {}", short(e)))?;
    let made = took(now);
    // The first frame of each comp.
    let now = Instant::now();
    let (mut layers, mut empty, mut warnings) = (0, 0, Vec::new());
    for comp in &plan.report.comps {
        let at = bae_anim::evaluate_comp(&stage, comp, Time::ZERO)
            .map_err(|e| format!("!! not evaluated: {e}"))?;
        for layer in at.layers.iter().filter(|l| l.kind == LayerKind::Shape) {
            layers += 1;
            empty += usize::from(shape_layer_scene(layer, &mut warnings).is_empty());
        }
    }
    let shown = took(now);
    // A number that is none would come out of the file as nothing.
    let sublayers = stage
        .layer_stack()
        .iter()
        .filter_map(|id| stage.sublayer(id));
    let odd = sublayers
        .flat_map(|l| l.paths().filter_map(|p| l.spec(p)))
        .flat_map(|spec| spec.attrs.values())
        .filter(|a| {
            let text = format!("{a:?}");
            text.contains("NaN") || text.contains("inf")
        })
        .count();
    Ok(format!(
        "{} boards {layers} shapes ({empty} empty) {} texts {paths} paths {vertices} points, read {read} made {made} shown {shown} ms, {} notes{}",
        doc.artboards.len(),
        plan.report.text_layers,
        plan.report.warnings.len() + warnings.len(),
        if odd > 0 {
            format!(" !! {odd} odd numbers")
        } else {
            String::new()
        },
    ))
}

#[test]
#[ignore = "needs a list of files: BAE_AI_CORPUS"]
fn real_files_are_read_and_imported() {
    let list = std::env::var("BAE_AI_CORPUS").expect("BAE_AI_CORPUS");
    let list = std::fs::read_to_string(list).unwrap();
    let part = std::env::var("BAE_AI_PART").unwrap_or_else(|_| "1/1".into());
    let (k, n) = part.split_once('/').unwrap();
    let (k, n): (usize, usize) = (k.parse().unwrap(), n.parse().unwrap());
    let files = list
        .trim_start_matches('\u{feff}')
        .lines()
        .map(PathBuf::from);
    let (mut good, mut not_read, mut bad, mut slowest) = (0, 0, 0, (Duration::ZERO, 0));
    for (line, file) in files.enumerate().filter(|(i, _)| i % n == k - 1) {
        let size = std::fs::metadata(&file).map_or(0, |m| m.len());
        let (done, wait) = mpsc::channel();
        let start = Instant::now();
        // A thread of its own: one that hangs is left behind.
        let work = move || {
            let made = catch_unwind(AssertUnwindSafe(|| import(&file)));
            let _ = done.send(made.unwrap_or_else(|_| Err("!! panicked".into())));
        };
        let thread = std::thread::Builder::new().stack_size(8 << 20);
        thread.spawn(work).unwrap();
        let made = wait.recv_timeout(LIMIT);
        let made = made.unwrap_or_else(|_| Err("!! still busy after a minute".into()));
        let took = start.elapsed();
        slowest = slowest.max((took, line + 1));
        match &made {
            Ok(text) if !text.contains("!!") => good += 1,
            Err(text) if !text.contains("!!") => not_read += 1,
            _ => bad += 1,
        }
        let text = made.unwrap_or_else(|e| e);
        println!("{} {} KB: {text}", line + 1, size / 1024);
    }
    println!(
        "part {part}: {good} good, {not_read} not read, {bad} bad, slowest {} ms (line {})",
        slowest.0.as_millis(),
        slowest.1
    );
    assert_eq!(bad, 0);
}
