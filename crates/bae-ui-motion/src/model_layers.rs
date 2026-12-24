//! 3D model layers: the animation of the file they play (AE's Animation
//! Options), and what an import leaves out of a model.

use bae_model::{PrimPath, PrimView, Stage, Value, asset};
use bae_motion::query;
use bae_render::model;
use bae_ui::tr;

/// The layer plays this animation of its file, by name; empty: none.
pub(crate) const CLIP: &str = "model:clip";
/// The menu line of a 3D model in the Project panel.
pub(crate) const FIND_PICTURES: &str = "Find Missing Pictures...";

pub(crate) const ZH: &[(&str, &str)] = &[
    (
        model::abc::OLD,
        "这是旧格式（HDF5）的 Alembic，BAE 读不了。请在导出它的软件里重新导出，格式选 Ogawa。",
    ),
    (FIND_PICTURES, "查找缺失的贴图..."),
    ("Animation Options", "动画选项"),
    ("Animation Name", "名称"),
    ("At the End", "播完后"),
    ("{n} camera(s)", "{n} 台摄像机"),
    ("{n} light(s)", "{n} 盏灯"),
    (
        "{n} curve(s) or NURBS surface(s)",
        "{n} 条曲线或 NURBS 曲面",
    ),
    ("Not imported: {parts}.", "没有导入：{parts}。"),
    (
        "Pictures not found: {names}.",
        "找不到贴图：{names}（在项目面板右键这个素材，选“查找缺失的贴图”）。",
    ),
];

/// Whether `item` is a 3D model.
pub(crate) fn is_model(item: &PrimView<'_>) -> bool {
    query::static_value(item, "kind")
        .as_ref()
        .and_then(Value::as_str)
        == Some("model")
}

/// Where the user had the pictures of the model `item` looked for.
pub(crate) fn pictures(item: &PrimView<'_>) -> Option<std::path::PathBuf> {
    let folder = item.value("model:pictures").and_then(Value::as_str)?;
    (!folder.is_empty()).then(|| folder.into())
}

/// The names of the animations layer `layer` can play; `None` when it is not
/// a model with animations.
pub(crate) fn clips(stage: &Stage, layer: &PrimPath) -> Option<Vec<String>> {
    let view = stage.prim(layer)?;
    let source = view.value("source")?.as_prim_ref()?.clone();
    let item = stage.prim(&source)?;
    if !is_model(&item) {
        return None;
    }
    let mut names: Vec<String> = match item.value(asset::MODEL_CLIPS) {
        Some(_) => (asset::model_clips(&item).into_iter())
            .map(|(name, _)| name)
            .collect(),
        // Imported before BAE wrote them down.
        None => {
            let file = crate::import::footage_file(stage, &source)?;
            match model::get_file(&model::ModelFile::of(&item, file), false) {
                model::State::Ready(m) => m.clips().into_iter().map(|(name, _)| name).collect(),
                _ => Vec::new(),
            }
        }
    };
    // One the file does not have any more stays to be seen.
    if let Some(now) = playing(stage, layer)
        && !names.contains(&now)
    {
        names.push(now);
    }
    (!names.is_empty()).then_some(names)
}

/// The name of the animation `layer` plays.
pub(crate) fn playing(stage: &Stage, layer: &PrimPath) -> Option<String> {
    let view = stage.prim(layer)?;
    let clip = view.value(CLIP).and_then(Value::as_str)?;
    let source = view.value("source")?.as_prim_ref()?;
    let clips = asset::model_clips(&stage.prim(source)?);
    // (AE has the number of it.)
    let name = asset::model_clip(&clips, clip).map(|i| clips[i].0.clone());
    name.or_else(|| (!clip.is_empty()).then(|| clip.to_owned()))
}

/// What of a 3D model file is not in the project, in a sentence.
pub(crate) fn notice(name: &str, left: &model::LeftOut) -> Option<String> {
    let mut parts = Vec::new();
    for (count, what) in [
        (left.cameras, "{n} camera(s)"),
        (left.lights, "{n} light(s)"),
        (left.curves, "{n} curve(s) or NURBS surface(s)"),
        (left.points, "{n} point cloud(s)"),
    ] {
        if count > 0 {
            parts.push(tr(what).replace("{n}", &count.to_string()));
        }
    }
    let mut out = String::new();
    if !parts.is_empty() {
        out = tr("Not imported: {parts}.").replace("{parts}", &parts.join(", "));
    }
    if !left.pictures.is_empty() {
        let missing = tr("Pictures not found: {names}.");
        out += &missing.replace("{names}", &left.pictures.join(", "));
    }
    (!out.is_empty()).then(|| format!("{name} — {out}"))
}
