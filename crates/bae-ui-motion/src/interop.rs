//! File ▸ Export ▸ AE Script (.jsx) and Lottie (.json) (`bae-interop-ae`):
//! the project as an After Effects script that rebuilds it in AE, and a
//! comp as a bodymovin animation.

use std::path::{Path, PathBuf};

use bae_interop_ae::ReportItem;
use bae_interop_ae::export::{ExportOptions, export, export_mapped};
use bae_model::{AuthorId, Command, PrimPath, Stage, Time};
use bae_motion::expressions::{BakeExpression, BakeExpressionParams, BakeItem, BakedKey};
use bae_motion::query;
use bae_motion::text_outlines::{CreateShapesFromText, OutlinesParams};
use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};

use crate::session::SharedSession;

/// The project's folder: relative footage paths start there (`.bae` folder,
/// or the folder of a `.baez`).
fn project_dir(cx: &PanelContext<'_>) -> Option<PathBuf> {
    let loc = cx.resources.get::<ProjectFile>()?.get()?;
    let packaged = loc
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("baez"));
    if packaged {
        loc.parent().map(Path::to_owned)
    } else {
        Some(loc)
    }
}

/// `params.path`, or where the user saves: `title`, a `kind` file named
/// `stem.ext` next to the project.
fn target(
    cx: &PanelContext<'_>,
    params: &serde_json::Value,
    title: &str,
    kind: &str,
    stem: Option<String>,
    ext: &str,
) -> Option<PathBuf> {
    if let Some(p) = params["path"].as_str() {
        return Some(PathBuf::from(p));
    }
    let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
    let stem = stem
        .or_else(|| {
            project
                .as_deref()
                .and_then(Path::file_stem)
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Untitled".to_owned());
    let request = SaveRequest {
        title: tr(title).to_owned(),
        filters: vec![(tr(kind).to_owned(), vec![ext.to_owned()])],
        directory: project
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned),
        file_name: format!("{stem}.{ext}"),
    };
    SharedFilePicker::save(cx.resources, &request)
}

fn options(cx: &PanelContext<'_>, path: &Path) -> ExportOptions {
    ExportOptions {
        output_dir: path.parent().map(Path::to_owned),
        project_dir: project_dir(cx),
    }
}

/// Writes `text`; an alert when it cannot.
fn write(cx: &PanelContext<'_>, title: &str, path: &Path, text: &str) -> bool {
    match std::fs::write(path, text) {
        Ok(()) => true,
        Err(e) => {
            crate::dialogs::alert(
                cx,
                tr(title),
                tr("Could not write {path}: {error}")
                    .replace("{path}", &path.display().to_string())
                    .replace("{error}", &e.to_string()),
            );
            false
        }
    }
}

/// An alert listing what was left out (the first 12).
fn report(cx: &PanelContext<'_>, title: &str, intro: &str, left_out: &[ReportItem]) {
    if left_out.is_empty() {
        return;
    }
    let mut message = tr(intro).replace("{n}", &left_out.len().to_string());
    for item in left_out.iter().take(12) {
        let what = item
            .attr
            .as_deref()
            .or(item.message.as_deref())
            .unwrap_or_default();
        message.push_str(&format!(
            "\n- {} {what}",
            item.path.as_deref().unwrap_or_default()
        ));
    }
    if left_out.len() > 12 {
        message.push_str("\n…");
    }
    crate::dialogs::alert(cx, tr(title), message);
}

/// File ▸ Export ▸ AE Script (.jsx)...: the whole project.
pub(crate) fn export_ae_script(cx: &PanelContext<'_>, params: &serde_json::Value) {
    const TITLE: &str = "Export AE Script";
    let Some(path) = target(cx, params, TITLE, "AE Script", None, "jsx") else {
        return;
    };
    let doc = export(cx.stage, &options(cx, &path));
    if write(cx, TITLE, &path, &bae_interop_ae::jsx::to_jsx(&doc)) {
        let intro = "{n} items have no place in After Effects and were left out:";
        let mut left_out = doc.report.unsupported.clone();
        for path in bae_interop_ae::jsx::left_out(&doc) {
            let why = "Paint strokes: AE scripts cannot draw them; save as an AE project instead";
            left_out.push(bae_interop_ae::format::ReportItem {
                path: Some(path),
                message: Some(tr(why).to_owned()),
                ..Default::default()
            });
        }
        report(cx, TITLE, intro, &left_out);
    }
}

/// File ▸ Export ▸ Lottie (.json)...: the active comp (`params.comp`: a comp
/// path), its pre-comps included.
pub(crate) fn export_lottie(
    cx: &PanelContext<'_>,
    session: &SharedSession,
    params: &serde_json::Value,
) {
    const TITLE: &str = "Export Lottie";
    let comp = params["comp"].as_str().map(str::to_owned).or_else(|| {
        let s = session.lock();
        s.active_comp.as_ref().map(|p| p.as_str().to_owned())
    });
    let name = comp.as_deref().and_then(|c| {
        let path = bae_model::PrimPath::new(c).ok()?;
        Some(bae_motion::query::comp_info(cx.stage, &path)?.name)
    });
    let Some(path) = target(cx, params, TITLE, "Lottie", name, "json") else {
        return;
    };
    // A copy of the project as players draw it: text as glyph shapes
    // (`params.text`: "text" keeps live text only) and expressions baked into
    // keyframes (`params.expressions`: "keep" keeps them for players that run
    // them).
    let comps = match comp.as_deref().and_then(|c| PrimPath::new(c).ok()) {
        Some(main) => with_precomps(cx.stage, main),
        None => query::comps(cx.stage),
    };
    let prepared = lottie_stage(
        cx.stage,
        &comps,
        params["text"].as_str() != Some("text"),
        params["expressions"].as_str() != Some("keep"),
    );
    let stage = prepared.as_ref().unwrap_or(cx.stage);
    let (doc, paths) = export_mapped(stage, &options(cx, &path));
    let file_comp = comp.and_then(|c| paths.into_iter().find(|(bae, _)| *bae == c).map(|p| p.1));
    let Some(lottie) = bae_interop_ae::lottie::to_lottie(&doc, file_comp.as_deref()) else {
        crate::dialogs::alert(
            cx,
            tr(TITLE),
            tr("The project has no composition.").to_owned(),
        );
        return;
    };
    if write(cx, TITLE, &path, &lottie.text()) {
        let intro = "{n} items have no place in Lottie and were left out:";
        report(cx, TITLE, intro, &lottie.report);
    }
}

/// `comp` and the comps its layers use, all the way down.
fn with_precomps(stage: &Stage, comp: PrimPath) -> Vec<PrimPath> {
    let mut out = vec![comp];
    let mut i = 0;
    while let Some(c) = out.get(i).cloned() {
        for child in query::child_comps(stage, &c) {
            if !out.contains(&child) {
                out.push(child);
            }
        }
        i += 1;
    }
    out
}

/// A copy of `stage` for Lottie, `None` when it would be the same:
/// * `text`: Create Shapes from Text draws every unlocked text layer of
///   `comps` as a shape layer above it (the text layer hidden), as the text
///   is halfway through the layer;
/// * `bake`: Convert Expression to Keyframes turns every enabled expression
///   in `comps` into a keyframe per frame over its layer.
fn lottie_stage(stage: &Stage, comps: &[PrimPath], text: bool, bake: bool) -> Option<Stage> {
    let layers = |stage: &Stage| -> Vec<PrimPath> {
        comps
            .iter()
            .flat_map(|c| query::comp_layers(stage, c))
            .filter(|l| !query::is_locked(stage, l))
            .collect()
    };
    let texts: Vec<PrimPath> = layers(stage)
        .into_iter()
        .filter(|l| text && query::layer_kind(stage, l).as_deref() == Some("text"))
        .collect();
    let mut expressions = Vec::new();
    if bake {
        for layer in layers(stage) {
            expression_props(stage, &layer, &mut expressions);
        }
    }
    if texts.is_empty() && expressions.is_empty() {
        return None;
    }
    let mut copy = (stage.snapshot_reader())().ok()?;
    for layer in texts {
        let timing = query::layer_timing(&copy, &layer);
        let span = timing.out_point.saturating_sub(timing.in_point);
        let span = span.min(Time::from_seconds(3600.0));
        let time = timing
            .in_point
            .saturating_add(Time::from_flicks(span.flicks() / 2));
        let params = OutlinesParams {
            layers: vec![layer],
            time: Some(time),
            chars: None,
            label: None,
        };
        let outlined = copy.transact(&AuthorId::system(), CreateShapesFromText::TITLE, |tx| {
            CreateShapesFromText.run(tx, params)
        });
        if let Err(e) = outlined {
            tracing::warn!("lottie: text as shapes: {e}");
        }
    }
    if bake {
        // Again on the copy: the outlines carry the text layers' expressions.
        let mut props = Vec::new();
        for layer in layers(&copy) {
            expression_props(&copy, &layer, &mut props);
        }
        let items = baked(&copy, props);
        if !items.is_empty() {
            let baked = copy.transact(&AuthorId::system(), BakeExpression::TITLE, |tx| {
                BakeExpression.run(tx, BakeExpressionParams { items })
            });
            if let Err(e) = baked {
                tracing::warn!("lottie: baking expressions: {e}");
            }
        }
    }
    Some(copy)
}

/// The properties with an enabled expression on `prim` and below.
fn expression_props(stage: &Stage, prim: &PrimPath, out: &mut Vec<(PrimPath, String)>) {
    let Some(view) = stage.prim(prim) else {
        return;
    };
    for attr in view.attr_names() {
        let on = view
            .attr(attr)
            .and_then(|s| s.expression.as_ref())
            .is_some_and(|e| e.enabled);
        if on {
            out.push((prim.clone(), attr.to_owned()));
        }
    }
    for child in view.children() {
        expression_props(stage, &child, out);
    }
}

/// Each property's value on every frame of its layer (as Convert Expression
/// to Keyframes samples it).
fn baked(stage: &Stage, props: Vec<(PrimPath, String)>) -> Vec<BakeItem> {
    let mut eval = bae_anim::Evaluator::new();
    let mut items = Vec::new();
    for (path, attr) in props {
        let Some(layer) = query::owning_layer(stage, &path) else {
            continue;
        };
        let Some(info) =
            query::owning_comp(stage, &layer).and_then(|c| query::comp_info(stage, &c))
        else {
            continue;
        };
        let frame = info.frame_rate.frame_duration();
        let timing = query::layer_timing(stage, &layer);
        let end = timing.out_point.max(timing.in_point).min(info.duration);
        let mut t = timing.in_point.min(timing.out_point).max(Time::ZERO);
        let mut keys = Vec::new();
        while t < end {
            if let Some(value) = crate::common::current_value(&mut eval, stage, &path, &attr, t) {
                let time = query::to_key_time(stage, &path, t);
                keys.push(BakedKey { time, value });
            }
            t += frame;
        }
        if !keys.is_empty() {
            items.push(BakeItem { path, attr, keys });
        }
    }
    items
}
