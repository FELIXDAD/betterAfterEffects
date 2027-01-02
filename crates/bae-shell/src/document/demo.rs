//! A walkthrough opens at different places in one project. Bookmarks here
//! apply only to the supplied examples, never to a user-saved project.
use super::Document;
use crate::ui::Workspace;
use bae_model::{PrimPath, Time};
use serde::Deserialize;
use std::path::Path;
mod author;
#[cfg(feature = "preview-tour")]
mod generate;
pub(crate) mod link;

pub(crate) fn load(doc: &mut Document, dirs: Option<&bae_platform::AppDirs>) -> anyhow::Result<()> {
    #[cfg(feature = "preview-tour")]
    if std::env::var_os("BETTER_SAMPLE").is_some() && std::env::var_os("BETTER_TOUR").is_some() {
        return generate::build(doc);
    }
    if let Some(path)=std::env::current_exe().ok().and_then(|p|p.parent().map(Path::to_owned))
        .and_then(|root| [root.join("演示/911 成片.bpr"),root.join("911 成片.bpr")].into_iter().find(|p|p.is_file())){
        doc.replace(Document::load_template(&path)?);
        return Ok(());
    }
    use std::{fs, io::Write};
    // Open a template copy. Keep the packed file available for deferred
    // pixel reads even when the preview was launched without its repository.
    let bytes = include_bytes!("../../../../docs/trial/demo/演示.bae");
    let cache = dirs
        .ok_or_else(|| anyhow::anyhow!("No preview cache"))?
        .cache
        .join("samples");
    fs::create_dir_all(&cache)?;
    for n in 0..64 {
        let path = cache.join(format!("rimfx-{n}.bae"));
        match fs::File::create_new(&path) {
            Ok(mut output) => output.write_all(bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !fs::symlink_metadata(&path)
                    .is_ok_and(|f| f.is_file() && f.len() == bytes.len() as u64)
                    || !fs::read(&path).is_ok_and(|src| src.as_slice() == bytes)
                {
                    continue;
                }
            }
            Err(e) => return Err(e.into()),
        }
        doc.replace(Document::load_template(&path)?);
        return Ok(());
    }
    anyhow::bail!("Cannot store walkthrough in the preview cache")
}

#[derive(Deserialize)]
pub(super) struct Views {
    logo: PrimPath,
    background: PrimPath,
    intro: PrimPath,
    cube: PrimPath,
    icons: PrimPath,
    clip: PrimPath,
    #[serde(default)]
    start: Option<f64>,
}

pub(super) fn bookmarks(stage: &bae_model::Stage) -> Option<Views> {
    if !bae_platform::is_suite() {
        return None;
    }
    let parent = PrimPath::root().child("sequences").ok()?;
    stage.children(&parent).into_iter().find_map(|p| {
        let marker = stage.prim(&p)?.value("preview:demo")?.as_str()?;
        serde_json::from_str::<Views>(marker).ok()
    })
}

pub(crate) fn show(doc: &Document, work: &mut Workspace, file: Option<&Path>) -> bool {
    if !bae_platform::is_suite() {
        return false;
    }
    let target = match file.and_then(Path::file_name).and_then(|s| s.to_str()) {
        Some("1 标志.bai" | "911 标注.bai") => "draw",
        Some("2 背景.bps" | "911 背景.bps") => "photo",
        Some("3 片头.bae" | "911 包装.bae") => "motion",
        Some("4 三维.bblend" | "911 影棚.bblend") => "blend",
        Some("6 调色.brp" | "911 调色.brp") => "leonardo_color",
        Some("5 成片.bpr" | "演示.bae" | "911 成片.bpr") | None => "edit",
        _ => return false,
    };
    let stage = doc.stage();
    let Some(v) = &doc.walkthrough else {
        return false;
    };
    let t = Some(Time::from_seconds(v.start.unwrap_or(2.16)));
    let mut comps = [&v.icons, &v.cube, &v.intro];
    if target == "blend" {
        comps.swap(1, 2);
    }
    if let Some(craft) = work.crafts().get("motion") {
        for comp in comps {
            craft.show(stage, comp, t);
        }
    }
    for (id, path) in [
        ("draw", &v.logo),
        ("photo", &v.background),
        ("edit", &v.clip),
    ] {
        if let Some(craft) = work.crafts().get(id) {
            craft.show(stage, path, t);
        }
    }
    work.walkthrough(target, v.intro.clone(), v.cube.clone());
    true
}
