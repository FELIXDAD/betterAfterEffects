//! The Properties panel of a caption, what it says and how it looks, and of a graphic
//! ([`graphic`]). (Of other clips the panel is only to be seen so far; what they have is in
//! Effect Controls.) Where things are was measured
//! (`docs/reference/pr/interaction/properties.md`, PR-PROPERTIES-115 to 117).

mod graphic;

use std::cell::RefCell;
use std::sync::Arc;

use bae_anim::Evaluator;
use bae_edit::captions::Look;
use bae_model::{PrimPath, Time};
use bae_ui::theme::color as colors;
use bae_ui::{PanelContext, tr, widgets};
use bae_ui_panels::fonts;
use bae_ui_panels::table::{Is, Listed, Part, Row, Side, Step, Value};
use egui::{Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

use graphic::Graphic;

use crate::captions::{self, CAPTION};
use crate::session::SharedEdit;
use crate::still;

pub(crate) const PANEL: &str = "pr.properties";
/// The ninths of a frame, from its upper left corner on.
const AREAS: [[&str; 3]; 3] = [
    ["top_left", "top", "top_right"],
    ["left", "center", "right"],
    ["bottom_left", "bottom", "bottom_right"],
];
/// From one of them to the next, and how large one is (PR-PROPERTIES-116).
const STEP: f32 = 14.0;
const CELL: f32 = 10.0;
const COLUMNS: [&str; 3] = ["left", "center", "right"];
const LINES: [&str; 3] = ["top", "middle", "bottom"];

/// How the captions look that are selected.
#[derive(Debug, Default)]
struct Shown {
    revision: u64,
    clips: Vec<PrimPath>,
    looks: Vec<Look>,
}

pub(crate) struct Properties {
    session: SharedEdit,
    shown: RefCell<Arc<Shown>>,
    /// What is dragged and not in the project yet.
    going: Option<(&'static str, Value)>,
    /// The text while it is written, and whose it is.
    says: Option<(PrimPath, String)>,
    /// The fonts that were chosen last.
    recent: Vec<String>,
    /// The graphic that is selected, and what it was read for: a version of the project, its
    /// clip, the playhead and the layer.
    graphic: RefCell<(Option<Read>, Option<Arc<Graphic>>)>,
    eval: RefCell<Evaluator>,
    /// The layer of a graphic that is selected.
    layer: Option<PrimPath>,
    /// Both sides of it are scaled together.
    uniform: bool,
}

type Read = (u64, PrimPath, Time, Option<PrimPath>);

/// Where in the frame it is: its column and its line.
fn place(area: &str) -> (usize, usize) {
    let all = AREAS.iter().enumerate();
    let mut found = all.filter_map(|(y, line)| Some((line.iter().position(|a| *a == area)?, y)));
    found.next().unwrap_or((1, 2))
}

/// What a control says of a look. `None`: it is none of the captions'.
fn now(look: &Look, id: &str) -> Option<Value> {
    let style = &look.text.style;
    let number = |v: f64| Some(Value::Number(v));
    let word = |v: &str| Some(Value::Text(v.to_owned()));
    let shadow = look.shadow;
    let of = |v: fn(&bae_edit::captions::Shadow) -> f64| shadow.as_ref().map(v);
    match id {
        "size" => number(style.font_size),
        "tracking" => number(style.tracking),
        "leading" => number(style.leading.unwrap_or(0.0)),
        "bold" => Some(Value::On(style.faux_bold)),
        "italic" => Some(Value::On(style.faux_italic)),
        "align" => word(COLUMNS[place(&look.area).0]),
        "vertical" => word(LINES[place(&look.area).1]),
        "fill" => Some(Value::On(true)),
        "fill_color" => Some(Value::Color(style.fill_color)),
        "stroke" => Some(Value::On(style.stroke_color.is_some())),
        "stroke_color" => {
            let color = style.stroke_color.or(style.stroke_off_color);
            Some(Value::Color(color.unwrap_or([0.0, 0.0, 0.0, 1.0])))
        }
        "stroke_width" => number(style.stroke_width),
        "shadow" => Some(Value::On(shadow.is_some())),
        "shadow_color" => Some(Value::Color(
            shadow.map_or([0.0, 0.0, 0.0, 1.0], |s| s.color),
        )),
        "shadow_opacity" => number(of(|s| s.opacity).unwrap_or(100.0)),
        "shadow_angle" => number(of(|s| s.angle).unwrap_or(135.0)),
        "shadow_distance" => number(of(|s| s.distance).unwrap_or(3.0)),
        "shadow_blur" => number(of(|s| s.blur).unwrap_or(12.0)),
        "offset_x" => number(look.offset[0]),
        "offset_y" => number(look.offset[1]),
        _ => None,
    }
}

/// What `caption.style` is told when a control of a caption that looks so gets a value.
fn meant(look: &Look, id: &str, value: &Value) -> Option<Json> {
    let on = matches!(value, Value::On(true));
    let (column, line) = place(&look.area);
    let of = |all: [&str; 3]| all.iter().position(|a| Some(*a) == value.text());
    let [x, y] = look.offset;
    let wide = look.text.style.stroke_width;
    Some(match id {
        "size" | "tracking" | "leading" | "bold" | "italic" | "shadow" | "shadow_color"
        | "shadow_opacity" | "shadow_angle" | "shadow_distance" | "shadow_blur" => {
            json!({ (id): value.json() })
        }
        "align" => json!({"area": AREAS[line][of(COLUMNS)?]}),
        "vertical" => json!({"area": AREAS[of(LINES)?][column]}),
        "fill_color" => json!({"color": value.json()}),
        // (Turned on for the first time it is as wide as one is at first.)
        "stroke" => json!({"stroke": match on {
            true if wide > 0.0 => wide,
            true => 4.0,
            false => 0.0,
        }}),
        "stroke_width" => json!({"stroke": value.json()}),
        "stroke_color" => json!({"stroke_color": value.json()}),
        "offset_x" => json!({"offset": [value.number()?, y]}),
        "offset_y" => json!({"offset": [x, value.number()?]}),
        _ => return None,
    })
}

/// All of a look, for a whole track.
fn whole(look: &Look) -> Json {
    let style = &look.text.style;
    let ink = style.stroke_color.or(style.stroke_off_color);
    let width = match style.stroke_color {
        Some(_) => style.stroke_width,
        None => 0.0,
    };
    let mut all = json!({
        "font": style.font, "size": style.font_size, "color": style.fill_color,
        "stroke": width, "stroke_color": ink, "tracking": style.tracking,
        "leading": style.leading.unwrap_or(0.0), "bold": style.faux_bold,
        "italic": style.faux_italic, "area": look.area, "offset": look.offset,
        "shadow": look.shadow.is_some(), "reset": true, "all": true,
    });
    if let Some(s) = look.shadow {
        let own = json!({
            "shadow_color": s.color, "shadow_opacity": s.opacity, "shadow_angle": s.angle,
            "shadow_distance": s.distance, "shadow_blur": s.blur,
        });
        if let (Some(all), Json::Object(own)) = (all.as_object_mut(), own) {
            all.extend(own);
        }
    }
    all
}

impl Properties {
    pub fn new(session: SharedEdit) -> Self {
        Properties {
            session,
            shown: RefCell::default(),
            going: None,
            says: None,
            recent: Vec::new(),
            graphic: RefCell::default(),
            eval: RefCell::new(Evaluator::new()),
            layer: None,
            uniform: true,
        }
    }

    fn graphic(&self, cx: &PanelContext<'_>) -> Option<Arc<Graphic>> {
        let session = self.session.lock();
        let t = session.timeline()?;
        let clip = graphic::chosen(cx.stage, &session, t)?;
        let now = session.playhead();
        let of = (
            cx.stage.revision(),
            clip.path.clone(),
            now,
            self.layer.clone(),
        );
        let mut known = self.graphic.borrow_mut();
        if known.0.as_ref() != Some(&of) {
            let frame = t.sequence.frame_rate.frame_duration();
            let mut eval = self.eval.borrow_mut();
            let own = Graphic::of(cx.stage, &mut eval, (clip, now, frame), self.layer.as_ref());
            *known = (Some(of), own.map(Arc::new));
        }
        known.1.clone()
    }

    /// The captions that are selected and how they look, worked out once for a version of the
    /// project.
    fn shown(&self, cx: &PanelContext<'_>) -> Arc<Shown> {
        let session = self.session.lock();
        let revision = cx.stage.revision();
        let own = session.timeline().map(|t| {
            let own = captions::chosen(&session, t);
            let own: Vec<PrimPath> = own.iter().map(|c| c.path.clone()).collect();
            (own, &t.sequence)
        });
        let (clips, sequence) = match own {
            Some((clips, sequence)) if !clips.is_empty() => (clips, sequence),
            _ => return Arc::default(),
        };
        let mut known = self.shown.borrow_mut();
        if known.revision != revision || known.clips != clips {
            let looks = clips.iter().map(|c| Look::of(cx.stage, c, sequence));
            *known = Arc::new(Shown {
                revision,
                looks: looks.collect(),
                clips,
            });
        }
        known.clone()
    }

    fn change(&self, cx: &mut PanelContext<'_>, mut what: Json) {
        what["of"] = json!(self.shown(cx).clips);
        cx.invoke_with("caption.style", what);
    }

    /// Which caption it is, and its text to be written over.
    fn caption(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, shown: &Shown) {
        let Some(first) = shown.clips.first() else {
            return;
        };
        let line = {
            let session = self.session.lock();
            let t = session.timeline();
            t.and_then(|t| {
                let (track, _) = t.clip(first)?;
                let track = &t.tracks[track];
                let name = match track.info.name.is_empty() {
                    true => tr("Subtitle"),
                    false => &track.info.name,
                };
                let at = track.clips().iter().position(|c| c.path == *first)? + 1;
                let said = track.clips()[at - 1].caption.clone();
                let head = format!("C{}: {name}", track.info.number);
                Some((head, format!("{at}/{}", track.clips().len()), said))
            })
        };
        let Some((head, count, said)) = line else {
            return;
        };
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(head);
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(right, |ui| ui.weak(count));
        });
        let said = said.as_deref().unwrap_or_default();
        let own = self.says.take().filter(|(of, _)| of == first);
        let mut text = own.map_or_else(|| said.to_owned(), |(_, text)| text);
        let alone = shown.clips.len() == 1;
        let field = egui::TextEdit::multiline(&mut text)
            .desired_rows(2)
            .desired_width(f32::INFINITY);
        let area = egui::ScrollArea::vertical().max_height(56.0);
        let r = area.show(ui, |ui| ui.add_enabled(alone, field)).inner;
        if r.has_focus() {
            self.says = Some((first.clone(), text));
        } else if r.lost_focus() && text != said {
            let new = json!({"captions": [{"clip": first, "text": text}]});
            cx.invoke_with("caption.write", new);
        }
    }

    /// The family and the face of its font.
    fn font(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, shown: &Shown) {
        let graphic = self.graphic(cx);
        let layer = graphic.as_ref().and_then(|g| g.text.as_ref());
        let caption = shown.looks.first().map(|l| &l.text);
        let Some(font) = caption.or(layer).map(|t| t.style.font.clone()) else {
            return;
        };
        let catalog = fonts::catalog();
        let known = catalog.as_ref().and_then(|c| {
            let (at, face) = c.lookup(&font)?;
            Some((&c.families[at], face))
        });
        let missing = fonts::missing_label(catalog.is_some(), known.is_none(), &font);
        let name = known.map_or(font.as_str(), |(f, _)| f.name.as_str());
        let label = match known {
            Some((family, _)) => family.shown(false).to_owned(),
            None => missing.unwrap_or_else(|| font.clone()),
        };
        let wide = ui.available_width().min(300.0);
        let field = widgets::dropdown_field(ui, wide, &label, tr("Font"));
        let recent = || (20.0, self.recent.clone());
        let picked = fonts::family_menu(&field, ui.id().with("fonts"), name, false, recent);
        let faces = known.map(|(f, _)| f.faces()).unwrap_or_default();
        let face = known.and_then(|(_, face)| face);
        let style = face.map_or(String::new(), |face| fonts::shown_style(face, &font));
        let wide = wide.min(244.0);
        let field = widgets::dropdown_field(ui, wide, &style, tr("Font Style"));
        let face = fonts::style_menu(&field, ui.id().with("faces"), faces, &style);
        if let Some((family, face)) = picked {
            self.recent.retain(|f| *f != family);
            self.recent.insert(0, family);
            self.recent.truncate(10);
            self.set_font(cx, face);
        } else if let Some(face) = face {
            self.set_font(cx, face);
        }
    }

    fn has_text(&self, cx: &PanelContext<'_>) -> bool {
        let graphic = self.graphic(cx);
        !self.shown(cx).looks.is_empty() || graphic.is_some_and(|g| g.text.is_some())
    }

    fn set_font(&self, cx: &mut PanelContext<'_>, face: String) {
        match self.graphic(cx) {
            Some(graphic) => {
                if let Some((id, params)) = graphic.meant("font", &Value::Text(face), true) {
                    cx.invoke_with(id, params);
                }
            }
            None => self.change(cx, json!({ "font": face })),
        }
    }

    /// Which ninth of the frame it is in.
    fn area(&self, ui: &mut Ui, cx: &mut PanelContext<'_>, shown: &Shown) {
        let own = shown.looks.first().map(|l| l.area.as_str());
        let same = shown.looks.iter().all(|l| Some(l.area.as_str()) == own);
        let size = 2.0 * STEP + CELL;
        let (all, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        let mut to = None;
        for (y, line) in AREAS.iter().enumerate() {
            for (x, area) in line.iter().enumerate() {
                let at = pos2(x as f32 * STEP, y as f32 * STEP);
                let cell = Rect::from_min_size(all.min + at.to_vec2(), vec2(CELL, CELL));
                let r = ui.interact(cell.expand(2.0), ui.id().with(area), Sense::click());
                let on = same && own == Some(*area);
                let ink = if r.hovered() || on {
                    colors::TEXT_STRONG
                } else {
                    colors::ICON_DIM
                };
                match on {
                    true => _ = ui.painter().rect_filled(cell, 1.0, ink),
                    false => {
                        let line = Stroke::new(1.0, ink);
                        ui.painter()
                            .rect_stroke(cell, 1.0, line, StrokeKind::Inside);
                    }
                }
                let name = NAMES[y][x];
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, tr(name))
                });
                if r.on_hover_text(tr(name)).clicked() {
                    to = Some(*area);
                }
            }
        }
        if let Some(area) = to {
            self.change(cx, json!({ "area": area }));
        }
    }
}

/// What the ninths are called.
const NAMES: [[&str; 3]; 3] = [
    ["Top Left", "Top Center", "Top Right"],
    ["Middle Left", "Middle Center", "Middle Right"],
    ["Bottom Left", "Bottom Center", "Bottom Right"],
];

impl Side for Properties {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        if let Some((id, value)) = &self.going
            && *id == control.id
        {
            return Is::Now(value.clone());
        }
        let shown = self.shown(cx);
        let Some(first) = shown.looks.first() else {
            let Some(graphic) = self.graphic(cx) else {
                return Is::NotDone;
            };
            return match control.id {
                "layers" => Is::Now(Value::On(false)),
                "uniform" => Is::Now(Value::On(self.uniform)),
                id => graphic.now(id).map_or(Is::NotDone, Is::Now),
            };
        };
        match control.id {
            "caption" | "to_track" => return Is::Now(Value::On(true)),
            "edit_caption" => return Is::Now(Value::On(false)),
            _ => {}
        }
        let Some(value) = now(first, control.id) else {
            return Is::NotDone;
        };
        let mut rest = shown.looks.iter().skip(1);
        match rest.all(|look| now(look, control.id).as_ref() == Some(&value)) {
            // (There is no text without its fill.)
            _ if control.id == "fill" => Is::Idle(Some(value)),
            true => Is::Now(value),
            false => Is::Mixed,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Value, step: Step) {
        self.going = None;
        match step {
            Step::Going => self.going = Some((control.id, value)),
            Step::Back => {}
            Step::Done if control.id == "edit_caption" => {
                let first = self.shown(cx).clips.first().cloned();
                cx.invoke_with(CAPTION, json!({"what": "write", "clip": first}));
            }
            Step::Done if control.id == "uniform" => self.uniform = value == Value::On(true),
            Step::Done if let Some(graphic) = self.graphic(cx) => {
                if let Some((id, params)) = graphic.meant(control.id, &value, self.uniform) {
                    cx.invoke_with(id, params);
                }
            }
            Step::Done => {
                let shown = self.shown(cx);
                let first = shown.looks.first();
                if let Some(what) = first.and_then(|look| meant(look, control.id, &value)) {
                    self.change(cx, what);
                }
            }
        }
    }

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        let shown = self.shown(cx);
        if let ("to_track", Some(look)) = (control.id, shown.looks.first()) {
            let track = shown.clips.first().and_then(PrimPath::parent);
            let mut all = whole(look);
            all["of"] = json!([track]);
            cx.invoke_with("caption.style", all);
        }
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        let shown = self.shown(cx);
        match part.id {
            "caption" => self.caption(ui, cx, &shown),
            "font" if self.has_text(cx) => self.font(ui, cx, &shown),
            "area" => self.area(ui, cx, &shown),
            _ => {
                let habits = self.session.lock().habits;
                return still::own(ui, habits, part);
            }
        }
        true
    }

    fn rows(&self, cx: &PanelContext<'_>, part: &Part) -> usize {
        match self.graphic(cx) {
            Some(graphic) if part.id == "layers" => graphic.layers.len(),
            _ => still::rows(part).len(),
        }
    }

    fn row(&self, cx: &PanelContext<'_>, part: &Part, i: usize) -> Row {
        match self.graphic(cx) {
            Some(graphic) if part.id == "layers" => graphic.row(i),
            _ => still::rows(part).swap_remove(i),
        }
    }

    fn listed(&mut self, cx: &mut PanelContext<'_>, _: &Part, did: Listed) {
        match did {
            Listed::Select(own) => {
                self.layer = own.last().and_then(|p| PrimPath::new(p).ok());
            }
            Listed::Switch { row, on, .. } => {
                let value = bae_model::Value::Bool(on);
                let params = json!({"path": row, "attr": "enabled", "value": value});
                cx.invoke_with("attr.set", params);
            }
            _ => {}
        }
    }
}
