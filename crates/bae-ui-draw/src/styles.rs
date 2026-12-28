//! The Graphic Styles panel: looks with a name. A click gives one to what is selected, which
//! follows it from then on; and the dialog of its name.
// Covers in part: `ai:panel/Adobe Style Palette`, `ai:menu/Adobe Style Palette`: no libraries, no merging, texts keep their colors, always a square as the preview, not compared with Illustrator in a window yet

use bae_draw::commands::new_name;
use bae_draw::query;
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::{Invocation, Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::colors::{self, Did, Mark, Swatch, Tile, View};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Values, Window};
use egui::Ui;
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::previews::Previews;
use crate::state::{self, SharedDraw};

pub const STYLES: &str = "ai.graphic_styles";
const OPTIONS: &str = "ai.style_options";
/// What the dialog runs.
pub const RUN: &str = "style.set";

const VIEWS: [(&str, View); 3] = [
    ("view_thumbnails", View::tiles(32.0)),
    ("view_small_list", View::SMALL_LIST),
    ("view_large_list", View::LARGE_LIST),
];

fn name_of(stage: &Stage, style: &PrimPath) -> String {
    let view = stage.prim(style);
    let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
    name.unwrap_or_default().to_owned()
}

/// What has a look in `selection`: groups are what is in them.
fn leaves(stage: &Stage, selection: &[PrimPath]) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut open: Vec<PrimPath> = selection.to_vec();
    while let Some(art) = open.pop() {
        let is = |t: &PrimType| stage.prim(&art).is_some_and(|v| v.is_a(t));
        match is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER) {
            true => open.extend(query::artwork(stage, &art)),
            false => out.push(art),
        }
    }
    out
}

fn style_of(stage: &Stage, art: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(art)?;
    view.value("style")?.as_prim_ref().cloned()
}

pub struct StyleSide {
    state: SharedDraw,
    view: View,
    drawing: Option<PrimPath>,
    /// Of the revision the tiles are of.
    at: Option<(u64, Option<PrimPath>)>,
    all: Vec<(PrimPath, Swatch<'static>)>,
    last: Option<usize>,
    /// What is selected, and what of that has a style.
    selection: Vec<PrimPath>,
    linked: bool,
    /// The styles these have.
    selected: Vec<PrimPath>,
}

impl StyleSide {
    fn new(state: SharedDraw) -> Self {
        StyleSide {
            state,
            view: VIEWS[0].1,
            drawing: None,
            at: None,
            all: Vec::new(),
            last: None,
            selection: Vec::new(),
            linked: false,
            selected: Vec::new(),
        }
    }

    fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        self.drawing = state.drawing(cx.stage);
        self.selection = state.selection(cx.stage);
        let at = (cx.stage.revision(), self.drawing.clone());
        if self.at.as_ref() != Some(&at) {
            let all = self.drawing.as_ref();
            let all = all.map_or(Vec::new(), |d| query::styles(cx.stage, d));
            state.styles.retain(|s| all.contains(s));
            let tile = |path: PrimPath| {
                let name = name_of(cx.stage, &path).into();
                let tile = Swatch {
                    tile: Tile::Picture(None),
                    name,
                    mark: Mark::None,
                    on: false,
                };
                (path, tile)
            };
            self.all = all.into_iter().map(tile).collect();
            self.at = Some(at);
        }
        let leaves = leaves(cx.stage, &self.selection);
        let shown = leaves.iter().filter_map(|a| style_of(cx.stage, a));
        let mut shown: Vec<PrimPath> = shown.collect();
        self.linked = !shown.is_empty();
        shown.sort_unstable();
        shown.dedup();
        // (What is selected on the canvas is chosen here.)
        if self.selected != shown {
            if !shown.is_empty() {
                state.styles.clone_from(&shown);
            }
            self.selected = shown;
        }
        for (path, tile) in &mut self.all {
            tile.on = state.styles.contains(path);
        }
    }

    fn chosen(&self) -> Vec<PrimPath> {
        let all = self.all.iter().filter(|(_, tile)| tile.on);
        all.map(|(path, _)| path.clone()).collect()
    }

    fn did(&mut self, cx: &mut PanelContext<'_>, did: Did) {
        match did {
            Did::Clicked { at, twice, with } => {
                let Some((path, _)) = self.all.get(at).cloned() else {
                    return;
                };
                if twice {
                    self.options(cx, Some(path));
                    return;
                }
                let mut state = self.state.lock();
                let chosen = &mut state.styles;
                if let (true, Some(last)) = (with.shift, self.last) {
                    let range = last.min(at)..=last.max(at);
                    let all = self.all.get(range).unwrap_or_default();
                    *chosen = all.iter().map(|(p, _)| p.clone()).collect();
                    return;
                }
                self.last = Some(at);
                if with.command {
                    match chosen.iter().position(|p| *p == path) {
                        Some(i) => _ = chosen.remove(i),
                        None => chosen.push(path),
                    }
                    return;
                }
                *chosen = vec![path.clone()];
                drop(state);
                if !self.selection.is_empty() {
                    let params = json!({"objects": self.selection, "style": path});
                    cx.invoke_with("art.apply_style", params);
                }
            }
            Did::Moved { from, to } => {
                let Some((path, tile)) = self.all.get(from) else {
                    return;
                };
                let all = match tile.on {
                    true => self.chosen(),
                    false => vec![path.clone()],
                };
                let mut next = self.all.get(to..).unwrap_or_default().iter();
                let next = next.find(|(p, _)| !all.contains(p)).map(|(p, _)| p);
                cx.invoke_with("style.move", json!({"styles": all, "before": next}));
            }
            Did::Menu { .. } | Did::Folded { .. } => {}
        }
    }

    /// The dialog for the name of `style`, or of a new one.
    fn options(&self, cx: &mut PanelContext<'_>, style: Option<PrimPath>) {
        self.state.lock().asked_style = style;
        cx.invoke(OPTIONS);
    }
}

impl Side for StyleSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        let can = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            return Is::Now(Shown::On(self.view == *view));
        }
        let chosen = || self.all.iter().filter(|(_, t)| t.on).count();
        match control.id {
            "new" => can(self.drawing.is_some()),
            "duplicate" | "delete" => can(chosen() > 0),
            "options" => can(chosen() == 1),
            "break" => can(self.linked),
            "select_unused" | "sort_name" => can(!self.all.is_empty()),
            "square" => Is::Now(Shown::On(true)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        if let Some((_, view)) = VIEWS.iter().find(|(id, _)| *id == control.id) {
            self.view = *view;
            return;
        }
        let Some(drawing) = self.drawing.clone() else {
            return;
        };
        let chosen = self.chosen();
        match control.id {
            // (The button makes one at once, the line of the menu asks for a name: as there.)
            "new" if matches!(control.kind, table::Kind::Button) => {
                let mut params = json!({"drawing": drawing, "name": tr("Graphic Style")});
                if let Some(first) = leaves(cx.stage, &self.selection).first() {
                    params["from"] = json!(first);
                }
                cx.invoke_with("style.create", params);
            }
            "new" => self.options(cx, None),
            "options" => self.options(cx, chosen.into_iter().next()),
            "duplicate" => cx.invoke_with("style.duplicate", json!({"styles": chosen})),
            "delete" => cx.invoke_with("style.delete", json!({"styles": chosen})),
            "break" => cx.invoke_with("art.break_style", json!({"objects": self.selection})),
            "select_unused" => {
                let mut used: Vec<PrimPath> = Vec::new();
                let mut open = cx.stage.children(&drawing);
                while let Some(path) = open.pop() {
                    open.extend(cx.stage.children(&path));
                    used.extend(style_of(cx.stage, &path));
                }
                let all = self.all.iter().map(|(p, _)| p.clone());
                self.state.lock().styles = all.filter(|s| !used.contains(s)).collect();
            }
            "sort_name" => {
                let mut all: Vec<_> = self.all.iter().collect();
                all.sort_by_key(|(_, tile)| tile.name.to_lowercase());
                let all: Vec<&PrimPath> = all.into_iter().map(|(p, _)| p).collect();
                if !all.iter().copied().eq(self.all.iter().map(|(p, _)| p)) {
                    cx.invoke_with("style.move", json!({"styles": all}));
                }
            }
            _ => {}
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        if part.id != "list" {
            return false;
        }
        if let (Some(previews), Some(drawing)) = (cx.resources.get::<Previews>(), &self.drawing) {
            let previews = previews.clone();
            for (path, tile) in &mut self.all {
                let picture = previews.get(cx, path);
                tile.tile = Tile::Picture(picture.map(|p| (p.id(), p.size_vec2())));
            }
            previews.make(ui, cx, drawing, View::LARGE.size);
        }
        let id = ui.id().with("styles");
        let all: Vec<Swatch<'_>> = self.all.iter().map(|(_, s)| s.clone()).collect();
        if let Some(did) = colors::swatches(ui, id, self.view, &all) {
            self.did(cx, did);
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct StylePanel {
    window: &'static Window,
    side: StyleSide,
}

impl StylePanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        StylePanel {
            window,
            side: StyleSide::new(state::of(spawn.resources)),
        }
    }
}

impl Panel for StylePanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

// ---------------------------------------------------------------- the dialog

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != OPTIONS {
        return;
    }
    let style = state::of(cx.resources).lock().asked_style.clone();
    let style = style.filter(|s| cx.stage.has_prim(s));
    let name = match style {
        Some(style) => name_of(cx.stage, &style),
        None => tr("Graphic Style").to_owned(),
    };
    values.insert("name", Shown::Text(name));
}

pub fn runs(cx: &PanelContext<'_>, values: &Map<String, Json>) -> Option<Invocation> {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let name = values.get("name").and_then(Json::as_str).unwrap_or("");
    if let Some(style) = state.asked_style.clone().filter(|s| cx.stage.has_prim(s)) {
        let params = json!({"style": style, "name": name});
        return Some(Invocation::with_params("style.update", params));
    }
    let drawing = state.drawing(cx.stage)?;
    let selection = state.selection(cx.stage);
    let from = leaves(cx.stage, &selection).into_iter().next();
    let params = json!({
        "drawing": drawing,
        "name": name,
        "from": from,
        "prim": new_name("style"),
    });
    Some(Invocation::with_params("style.create", params))
}

pub const ZH: &[(&str, &str)] = &[
    ("Graphic Style", "图形样式"),
    // What a step to undo is called.
    ("New Graphic Style", "新建图形样式"),
    ("Redefine Graphic Style", "重新定义图形样式"),
    ("Apply Graphic Style", "应用图形样式"),
    ("Break Link to Graphic Style", "断开图形样式链接"),
    ("Duplicate Graphic Style", "复制图形样式"),
    ("Move Graphic Styles", "移动图形样式"),
    ("Delete Graphic Style", "删除图形样式"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_model::Value;
    use egui::Modifiers;

    fn names(side: &StyleSide) -> Vec<String> {
        side.all.iter().map(|(_, s)| s.name.to_string()).collect()
    }

    fn press(desk: &mut Desk, side: &mut StyleSide, id: &str, button: bool) {
        let window = crate::windows::tables().get(STYLES).unwrap();
        let mut there = false;
        window.each(&mut |part| {
            let is_button = matches!(part.kind, table::Kind::Button);
            if part.id != id || there || is_button != button {
                return;
            }
            there = true;
            desk.go(|cx| {
                side.look(cx);
                assert!(matches!(side.is(cx, part), Is::Now(_)), "{id}");
                side.press(cx, part);
            });
        });
        assert!(there, "{id}");
        desk.go(|cx| side.look(cx));
    }

    #[test]
    fn styles_are_made_given_and_left() {
        let blue = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([0.0, 0.0, 1.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![
            rectangle([0.0, 0.0, 40.0, 20.0], &blue),
            rectangle([100.0, 0.0, 10.0, 10.0], &[]),
        ]);
        let objects = desk.objects.clone();
        let mut side = StyleSide::new(desk.state.clone());
        desk.state.lock().select(objects[..1].to_vec());
        press(&mut desk, &mut side, "new", true);
        assert_eq!(names(&side), [tr("Graphic Style")]);
        let style = side.all[0].0.clone();
        assert_eq!(style_of(&desk.stage, &objects[0]), Some(style.clone()));
        assert!(side.all[0].1.on, "it is what is selected");

        // Given to the other one.
        desk.state.lock().select(objects[1..].to_vec());
        desk.go(|cx| {
            side.look(cx);
            let click = Did::Clicked {
                at: 0,
                twice: false,
                with: Modifiers::NONE,
            };
            side.did(cx, click);
        });
        let color = |desk: &Desk, art: &PrimPath| {
            desk.stage.prim(art).unwrap().value("fill:color").cloned()
        };
        assert_eq!(color(&desk, &objects[1]), color(&desk, &objects[0]));
        assert_eq!(style_of(&desk.stage, &objects[1]), Some(style.clone()));
        press(&mut desk, &mut side, "break", true);
        assert_eq!(style_of(&desk.stage, &objects[1]), None);

        // Another name by the dialog; a copy, and what nothing has goes.
        desk.state.lock().asked_style = Some(style.clone());
        let asked = json!({"name": "Card"});
        let does = desk.go(|cx| runs(cx, asked.as_object().unwrap()).unwrap());
        desk.go(|cx| cx.invoke_with(&does.id, does.params));
        desk.go(|cx| side.look(cx));
        desk.state.lock().styles = vec![style];
        press(&mut desk, &mut side, "duplicate", false);
        assert_eq!(names(&side), ["Card", "Card 1"]);
        press(&mut desk, &mut side, "select_unused", false);
        press(&mut desk, &mut side, "delete", true);
        assert_eq!(names(&side), ["Card"]);
        assert!(style_of(&desk.stage, &objects[0]).is_some());
    }
}
