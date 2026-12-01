//! File ▸ Export ▸ AE Script (.jsx): the project as an After Effects script
//! (`bae-interop-ae`); run in AE, it rebuilds the project there.

use std::path::{Path, PathBuf};

use bae_ui::files::{ProjectFile, SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};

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

/// Asks where (or takes `params.path`), writes the script, and lists what AE
/// has no place for.
pub(crate) fn export_ae_script(cx: &PanelContext<'_>, params: &serde_json::Value) {
    let project = cx.resources.get::<ProjectFile>().and_then(|p| p.get());
    let path = match params["path"].as_str() {
        Some(p) => PathBuf::from(p),
        None => {
            let stem = project.as_deref().and_then(Path::file_stem).map_or_else(
                || "Untitled".to_owned(),
                |s| s.to_string_lossy().into_owned(),
            );
            let request = SaveRequest {
                title: tr("Export AE Script").to_owned(),
                filters: vec![(tr("AE Script").to_owned(), vec!["jsx".to_owned()])],
                directory: project
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_owned),
                file_name: format!("{stem}.jsx"),
            };
            let Some(path) = SharedFilePicker::save(cx.resources, &request) else {
                return;
            };
            path
        }
    };
    let options = bae_interop_ae::export::ExportOptions {
        output_dir: path.parent().map(Path::to_owned),
        project_dir: project_dir(cx),
    };
    let doc = bae_interop_ae::export::export(cx.stage, &options);
    let script = bae_interop_ae::jsx::to_jsx(&doc);
    if let Err(e) = std::fs::write(&path, script) {
        crate::dialogs::alert(
            cx,
            tr("Export AE Script"),
            tr("Could not write {path}: {error}")
                .replace("{path}", &path.display().to_string())
                .replace("{error}", &e.to_string()),
        );
        return;
    }
    let left_out = &doc.report.unsupported;
    if !left_out.is_empty() {
        let mut message = tr("{n} items have no place in After Effects and were left out:")
            .replace("{n}", &left_out.len().to_string());
        for item in left_out.iter().take(12) {
            message.push_str(&format!(
                "\n- {} {}",
                item.path.as_deref().unwrap_or_default(),
                item.attr.as_deref().unwrap_or_default()
            ));
        }
        if left_out.len() > 12 {
            message.push_str("\n…");
        }
        crate::dialogs::alert(cx, tr("Export AE Script"), message);
    }
}
