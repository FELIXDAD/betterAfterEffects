//! What the shell asks of photos ([`bae_ui::Craft`]): what is open and selected, for agents and
//! the others on the project, and what a project keeps of the view.

use bae_model::{PrimPath, Stage, Time};
use bae_photo::query;
use bae_ui::craft::{Craft, Opened, Part, Selection};
use bae_ui::i18n::tr;
use bae_ui::pointers::PointerAt;
use serde_json::{Map, Value};

use crate::state::SharedPhoto;

/// In a project's view.
const KEY: &str = "photo";

pub struct PhotoCraft(pub SharedPhoto);

impl Craft for PhotoCraft {
    fn workspace(&self) -> &str {
        crate::WORKSPACE
    }

    fn selection(&self) -> Selection {
        let state = self.0.lock();
        let (open, layers) = state.now();
        Selection {
            open: open.cloned(),
            time: None,
            parts: layers.iter().cloned().map(Part::Layer).collect(),
        }
    }

    fn open(&self) -> Vec<PrimPath> {
        self.0.lock().known_tabs().to_vec()
    }

    fn pointer(&self) -> Option<PointerAt> {
        let state = self.0.lock();
        let pos = state.pointer?;
        Some(PointerAt::Viewer {
            comp: state.now().0?.clone(),
            pos,
        })
    }

    fn show(&self, stage: &Stage, what: &PrimPath, _: Option<Time>) -> bool {
        let Some(photo) = query::photo_of(stage, what) else {
            return false;
        };
        let mut state = self.0.lock();
        state.show(photo);
        if query::layer(stage, what).is_some() {
            state.select(vec![what.clone()]);
        }
        true
    }

    fn project_opened(&self, project: &Opened<'_>) {
        let kept = project.view.get(KEY).cloned().unwrap_or_default();
        self.0.lock().begin(project.stage, &kept);
    }

    fn save_view(&self, view: &mut Map<String, Value>) {
        let kept = self.0.lock().kept();
        match kept.is_empty() {
            true => _ = view.remove(KEY),
            false => _ = view.insert(KEY.to_owned(), kept.into()),
        }
    }

    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)> {
        let photo = query::photo_of(stage, prim)?;
        let mut at = Some(prim.clone());
        while let Some(path) = at {
            if let Some(layer) = query::layer(stage, &path) {
                let name = match layer.name.is_empty() {
                    true => tr("Layer").to_owned(),
                    false => layer.name,
                };
                return Some((name, tr(called(attr)).to_owned()));
            }
            at = path.parent().filter(|p| *p != photo);
        }
        let info = query::photo_info(stage, &photo)?;
        Some((info.name, tr(called(attr)).to_owned()))
    }
}

/// An attribute as the panels call what it is of.
fn called(attr: &str) -> &'static str {
    match attr {
        "pixels" => "Pixels",
        "transform:opacity" => "Opacity",
        "fill_opacity" => "Fill",
        "blend_mode" => "Blending Mode",
        "name" => "Name",
        "visible" => "Visibility",
        "position" => "Position",
        "clip_to" => "Clipping Mask",
        "density" | "feather" | "enabled" | "linked" | "outside" => "Layer Mask",
        a if a.starts_with("lock") => "Lock",
        a if a.starts_with("transform:") => "Transform",
        a if a.starts_with("text:") => "Text",
        _ => "Options",
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Layer", "图层"),
    ("Pixels", "像素"),
    ("Opacity", "不透明度"),
    ("Fill", "填充"),
    ("Blending Mode", "混合模式"),
    ("Name", "名称"),
    ("Visibility", "可见性"),
    ("Position", "位置"),
    ("Clipping Mask", "剪贴蒙版"),
    ("Layer Mask", "图层蒙版"),
    ("Lock", "锁定"),
    ("Transform", "变换"),
    ("Text", "文字"),
    ("Options", "选项"),
];
