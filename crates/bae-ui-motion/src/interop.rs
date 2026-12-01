//! File ▸ Export ▸ AE Script (.jsx) and Lottie (.json) (`bae-interop-ae`):
//! the project as an After Effects script that rebuilds it in AE, and a
//! comp as a bodymovin animation.

use std::path::{Path, PathBuf};

use bae_interop_ae::ReportItem;
use bae_interop_ae::export::{ExportOptions, export, export_mapped};
use bae_model::{AuthorId, Command, PrimPath, Stage, Time};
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
        report(cx, TITLE, intro, &doc.report.unsupported);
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
    // Text as glyph shapes unless `params.text` is "text": players draw them
    // without the fonts, and players without text support draw them at all.
    let outlined = match params["text"].as_str() {
        Some("text") => None,
        _ => text_as_shapes(cx.stage),
    };
    let stage = outlined.as_ref().unwrap_or(cx.stage);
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

/// A copy of `stage` in which Create Shapes from Text has drawn every
/// unlocked text layer as a shape layer above it (the text layer hidden), as
/// the text is halfway through the layer; `None` without text layers.
fn text_as_shapes(stage: &Stage) -> Option<Stage> {
    let texts: Vec<PrimPath> = query::comps(stage)
        .iter()
        .flat_map(|c| query::comp_layers(stage, c))
        .filter(|l| {
            query::layer_kind(stage, l).as_deref() == Some("text") && !query::is_locked(stage, l)
        })
        .collect();
    if texts.is_empty() {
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
    Some(copy)
}
