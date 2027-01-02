//! What the shell asks of drawing ([`bae_ui::Craft`]): what is open and selected, for agents and
//! the others on the project, and what a project keeps of the view.

use bae_draw::query;
use bae_model::{PrimPath, PrimType, Stage, Time};
use bae_ui::craft::{Craft, Opened, Part, Selection};
use bae_ui::pointers::PointerAt;
use serde_json::{Map, Value};

use crate::i18n::tr;
use crate::state::SharedDraw;

/// In a project's view.
const KEY: &str = "draw";

pub struct DrawCraft(SharedDraw);

impl DrawCraft {
    pub fn new(state: SharedDraw) -> Self {
        DrawCraft(state)
    }
}

impl Craft for DrawCraft {
    fn workspace(&self) -> &str {
        crate::WORKSPACE
    }

    fn clear_selection(&self) {
        self.0.lock().select(Vec::new());
    }

    fn selection(&self) -> Selection {
        let state = self.0.lock();
        let (open, objects) = state.now();
        let objects = objects.iter().cloned().map(Part::Object);
        let anchors = state.anchors.iter().map(|(path, outline, point)| {
            let [outline, point] = [*outline, *point].map(|n| n as u32);
            let path = path.clone();
            Part::Anchor {
                path,
                outline,
                point,
            }
        });
        Selection {
            open: open.cloned(),
            time: None,
            parts: objects.chain(anchors).collect(),
        }
    }

    fn open(&self) -> Vec<PrimPath> {
        self.0.lock().tabs().to_vec()
    }

    fn pointer(&self) -> Option<PointerAt> {
        let state = self.0.lock();
        let at = state.pointer?;
        Some(PointerAt::Viewer {
            comp: state.now().0?.clone(),
            pos: [at.x, at.y],
        })
    }

    fn show(&self, stage: &Stage, what: &PrimPath, _: Option<Time>) -> bool {
        let Some(drawing) = query::drawing_of(stage, what) else {
            return false;
        };
        let mut state = self.0.lock();
        state.show(drawing);
        let view = stage.prim(what);
        let is_layer = view.as_ref().is_some_and(|v| v.is_a(&PrimType::ART_LAYER));
        let is_art = view.as_ref().and_then(|v| v.prim_type());
        if view.is_some_and(|v| v.is_a(&PrimType::ARTBOARD)) {
            state.choose_board(what.clone());
            state.ask(crate::canvas::ids::FIT_ARTBOARD);
        } else if is_layer {
            state.choose_layer(what.clone());
        } else if is_art.is_some_and(query::is_artwork) {
            state.select(vec![what.clone()]);
        }
        true
    }

    fn project_opened(&self, project: &Opened<'_>) {
        let kept = project.view.get(KEY).cloned().unwrap_or_default();
        self.0.lock().begin(project.stage, kept);
    }

    fn save_view(&self, view: &mut Map<String, Value>) {
        match self.0.lock().kept() {
            Value::Object(kept) if !kept.is_empty() => _ = view.insert(KEY.to_owned(), kept.into()),
            _ => _ = view.remove(KEY),
        }
    }

    fn name_of(&self, stage: &Stage, prim: &PrimPath, attr: &str) -> Option<(String, String)> {
        query::drawing_of(stage, prim)?;
        let name = crate::layers::name_of(stage, prim);
        Some((name, tr(called(attr)).to_owned()))
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Opacity", "不透明度"),
    ("Transform", "变换"),
    ("Text", "文字"),
    ("Path", "路径"),
    ("Blending Mode", "混合模式"),
    ("Appearance", "外观"),
    ("Artboard", "画板"),
    ("Options", "选项"),
];

/// An attribute as the panels call what it is of.
fn called(attr: &str) -> &'static str {
    let (group, of) = attr.split_once(':').unwrap_or(("", attr));
    match (group.split('_').next().unwrap_or_default(), of) {
        ("transform", "opacity") => "Opacity",
        ("transform", _) => "Transform",
        ("fill", _) => "Fill",
        ("stroke", _) => "Stroke",
        ("text", _) => "Text",
        ("shape", _) | (_, "path") => "Path",
        (_, "blend_mode") => "Blending Mode",
        (_, "name") => "Name",
        (_, "visible") => "Visibility",
        (_, "locked") => "Lock",
        (_, "look") => "Appearance",
        ("artboard" | "", "origin" | "size") => "Artboard",
        _ => "Options",
    }
}

#[cfg(test)]
mod tests {
    use bae_ui::i18n::has_translation;

    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn a_project_opens_as_it_was_saved() {
        let desk = Desk::new(vec![rectangle([0.0, 0.0, 10.0, 10.0], &[])]);
        let craft = DrawCraft::new(desk.state.clone());
        let open = |view: &Map<String, Value>| {
            craft.project_opened(&Opened {
                resources: &bae_app::Resources::new(),
                place: None,
                stage: &desk.stage,
                view,
                from: None,
            });
        };
        open(&Map::new());
        assert_eq!(craft.open(), std::slice::from_ref(&desk.drawing));
        assert_eq!(craft.selection().open, Some(desk.drawing.clone()));
        // An object is shown where it is, and is selected.
        assert!(craft.show(&desk.stage, &desk.objects[0], None));
        let object = Part::Object(desk.objects[0].clone());
        assert_eq!(craft.selection().parts, [object]);
        assert!(!craft.show(&desk.stage, &PrimPath::root(), None));
        // What is seen of it comes back, and what is selected does not.
        let look = bae_ui_panels::view::Look {
            zoom: 4.0,
            middle: [5.0, 6.0],
            turned: 0.0,
        };
        desk.state.lock().looks.insert(desk.drawing.clone(), look);
        let mut view = Map::new();
        craft.save_view(&mut view);
        open(&Map::new());
        assert!(desk.state.lock().looks.is_empty());
        assert!(craft.selection().parts.is_empty());
        open(&view);
        assert_eq!(desk.state.lock().looks.get(&desk.drawing), Some(&look));
        // A tab that was closed stays closed, until something in it is to be seen.
        desk.state.lock().close(desk.drawing.clone());
        craft.save_view(&mut view);
        open(&view);
        assert!(craft.open().is_empty() && craft.selection().open.is_none());
        assert!(craft.show(&desk.stage, &desk.objects[0], None));
        assert_eq!(craft.selection().open, Some(desk.drawing.clone()));
        // Or File > Reopen Closed Document.
        let mut state = desk.state.lock();
        assert!(!state.can_reopen(&desk.stage));
        state.close(desk.drawing.clone());
        assert_eq!(state.drawing(&desk.stage), None);
        assert!(state.can_reopen(&desk.stage));
        state.reopen(&desk.stage);
        assert_eq!(state.drawing(&desk.stage), Some(desk.drawing.clone()));
    }

    #[test]
    fn attributes_have_the_names_of_the_panels() {
        crate::i18n::register();
        for (attr, name) in [
            ("transform:position", "Transform"),
            ("transform:opacity", "Opacity"),
            ("fill:color", "Fill"),
            ("stroke_k3:width", "Stroke"),
            ("path", "Path"),
            ("shape:size", "Path"),
            ("visible", "Visibility"),
            ("live:kind", "Options"),
            ("look", "Appearance"),
            ("size", "Artboard"),
            ("text:source", "Text"),
            ("locked", "Lock"),
            ("name", "Name"),
            ("blend_mode", "Blending Mode"),
        ] {
            assert_eq!(called(attr), name);
            assert!(has_translation(name), "{name}");
        }
    }
}
