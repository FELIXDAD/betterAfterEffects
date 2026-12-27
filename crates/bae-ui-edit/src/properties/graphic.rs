//! What Properties shows of a graphic: its layers, and of the one that is selected its text and
//! where it is (PR-PROPERTIES-106 to 113).

use bae_anim::Evaluator;
use bae_edit::Timeline;
use bae_edit::query::Clip;
use bae_model::{PrimPath, Stage, TextDocument, Time, Value as Of};
use bae_motion::graphics::is_graphic;
use bae_ui_panels::table::{Cell, Row, Value};
use serde_json::{Value as Json, json};

use crate::session::EditSession;

const POSITION: &str = "transform:position";
const ANCHOR: &str = "transform:anchor_point";
const SCALE: &str = "transform:scale";
const ROTATION: &str = "transform:rotation";
const OPACITY: &str = "transform:opacity";

/// A layer of a graphic.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layer {
    pub path: PrimPath,
    pub name: String,
    pub enabled: bool,
}

/// The graphic that is selected, as it is at the playhead.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Graphic {
    pub layers: Vec<Layer>,
    /// The one that is selected, among them.
    pub at: usize,
    /// The time of its layers.
    pub time: Time,
    /// Of a text layer.
    pub text: Option<TextDocument>,
    position: [f64; 3],
    anchor: [f64; 3],
    scale: [f64; 3],
    rotation: f64,
    opacity: f64,
}

/// The clip of a graphic that is selected.
pub(super) fn chosen<'t>(
    stage: &Stage,
    session: &EditSession,
    t: &'t Timeline,
) -> Option<&'t Clip> {
    let mut own = session.selected.iter();
    let (Some(one), None) = (own.next(), own.next()) else {
        return None;
    };
    let clip = t.clip(one)?.1;
    is_graphic(stage, clip.source.as_ref()?).then_some(clip)
}

impl Graphic {
    /// `layer`: the one that was selected; else the first.
    pub fn of(
        stage: &Stage,
        eval: &mut Evaluator,
        (clip, now, frame): (&Clip, Time, Time),
        layer: Option<&PrimPath>,
    ) -> Option<Self> {
        let comp = clip.source.as_ref()?;
        let all = stage.children(&bae_motion::query::layers_folder(comp));
        let named = |path: PrimPath| {
            let view = stage.prim(&path)?;
            let on = view.value("enabled").and_then(Of::as_bool);
            let own = view.value("name").and_then(Of::as_str);
            let said = view.value(TEXT).and_then(|v| match v {
                Of::TextDocument(doc) => doc.text.lines().next().map(str::to_owned),
                _ => None,
            });
            let name = own.filter(|n| !n.is_empty()).map(str::to_owned);
            Some(Layer {
                name: name.or(said).unwrap_or_else(|| path.name().to_owned()),
                enabled: on != Some(false),
                path,
            })
        };
        let layers: Vec<Layer> = all.into_iter().filter_map(named).collect();
        let at = layers.iter().position(|l| Some(&l.path) == layer);
        let at = at.unwrap_or(0);
        let own = &layers.get(at)?.path;
        // (Before it begins and after it has ended it is as at its ends.)
        let last = (clip.place.end() - frame).max(clip.place.start());
        let time = clip.shows(now.clamp(clip.place.start(), last), frame);
        let mut value = |attr: &str| eval.evaluate_attribute(stage, own, attr, time).ok();
        let mut three = |attr: &str, usual: f64| match value(attr) {
            Some(Of::Vec3(v)) => v,
            Some(Of::Vec2([x, y])) => [x, y, 0.0],
            _ => [usual; 3],
        };
        let (position, anchor) = (three(POSITION, 0.0), three(ANCHOR, 0.0));
        let scale = three(SCALE, 100.0);
        let mut one =
            |attr: &str, usual: f64| value(attr).and_then(|v| v.as_f64()).unwrap_or(usual);
        let (rotation, opacity) = (one(ROTATION, 0.0), one(OPACITY, 100.0));
        let text = match value(TEXT) {
            Some(Of::TextDocument(doc)) => Some(*doc),
            _ => None,
        };
        Some(Graphic {
            at,
            time,
            text,
            position,
            anchor,
            scale,
            rotation,
            opacity,
            layers,
        })
    }

    pub fn layer(&self) -> &PrimPath {
        &self.layers[self.at].path
    }

    pub fn row(&self, i: usize) -> Row {
        let layer = &self.layers[i];
        Row {
            id: layer.path.to_string(),
            cells: vec![Cell::On(layer.enabled), layer.name.clone().into()],
            selected: i == self.at,
            ..Row::default()
        }
    }

    /// What a control says. `None`: it is none of a graphic's, or not made yet.
    pub fn now(&self, id: &str) -> Option<Value> {
        let number = |v: f64| Some(Value::Number(v));
        match id {
            "x" => return number(self.position[0]),
            "y" => return number(self.position[1]),
            "anchor_x" => return number(self.anchor[0]),
            "anchor_y" => return number(self.anchor[1]),
            "scale" => return number(self.scale[1]),
            "scale_width" => return number(self.scale[0]),
            "rotation" => return number(self.rotation),
            "opacity" => return number(self.opacity),
            _ => {}
        }
        let doc = self.text.as_ref()?;
        let style = &doc.style;
        match id {
            "size" => number(style.font_size),
            "tracking" => number(style.tracking),
            "leading" => number(style.leading.unwrap_or(0.0)),
            "baseline" => number(style.baseline_shift),
            "tsume" => number(style.tsume),
            "bold" => Some(Value::On(style.faux_bold)),
            "italic" => Some(Value::On(style.faux_italic)),
            "caps" => Some(Value::On(style.all_caps)),
            "small_caps" => Some(Value::On(style.small_caps)),
            "align" => {
                let own = doc.paragraph.justification.as_str();
                let own = match own.starts_with("justify") {
                    true => "justify",
                    false => own,
                };
                Some(Value::Text(own.to_owned()))
            }
            "fill" => Some(Value::On(style.fill_color[3] > 0.0)),
            "fill_color" => Some(Value::Color(style.fill_color)),
            "stroke" => Some(Value::On(style.stroke_color.is_some())),
            "stroke_color" => {
                let color = style.stroke_color.or(style.stroke_off_color);
                Some(Value::Color(color.unwrap_or([0.0, 0.0, 0.0, 1.0])))
            }
            "stroke_width" => number(match style.stroke_width > 0.0 {
                true => style.stroke_width,
                false => 4.0,
            }),
            _ => None,
        }
    }

    /// The command for a control that gets a value. `uniform`: both sides are scaled together.
    pub fn meant(&self, id: &str, value: &Value, uniform: bool) -> Option<(&'static str, Json)> {
        let layer = self.layer();
        let place = |attr: &str, value: Of| {
            let params = json!({"path": layer, "attr": attr, "time": self.time, "value": value});
            Some(("attr.set_at", params))
        };
        let with = |mut all: [f64; 3], i: usize| {
            all[i] = value.number()?;
            Some(Of::Vec3(all))
        };
        match id {
            "x" => return place(POSITION, with(self.position, 0)?),
            "y" => return place(POSITION, with(self.position, 1)?),
            "anchor_x" => return place(ANCHOR, with(self.anchor, 0)?),
            "anchor_y" => return place(ANCHOR, with(self.anchor, 1)?),
            "scale" if uniform => {
                // (As much larger as it gets, the other side gets.)
                let [x, y, z] = self.scale;
                let to = value.number()?;
                let x = if y == 0.0 { to } else { x * to / y };
                return place(SCALE, Of::Vec3([x, to, z]));
            }
            "scale" => return place(SCALE, with(self.scale, 1)?),
            "scale_width" => return place(SCALE, with(self.scale, 0)?),
            "rotation" => return place(ROTATION, Of::Float(value.number()?)),
            "opacity" => return place(OPACITY, Of::Float(value.number()?)),
            _ => {}
        }
        self.text.as_ref()?;
        let own = value.json();
        let style = match id {
            "size" => json!({"font_size": own}),
            "tracking" => json!({"tracking": own}),
            "leading" => match value.number()? > 0.0 {
                true => json!({"leading": own, "auto_leading": false}),
                false => json!({"auto_leading": true}),
            },
            "baseline" => json!({"baseline_shift": own}),
            "tsume" => json!({"tsume": own}),
            "bold" => json!({"faux_bold": own}),
            "italic" => json!({"faux_italic": own}),
            "caps" => json!({"all_caps": own}),
            "small_caps" => json!({"small_caps": own}),
            "font" => json!({"font": own}),
            "align" => json!({"justification": match value.text()? {
                "justify" => "justify_last_left",
                side => side,
            }}),
            "fill" => json!({"fill": own}),
            "fill_color" => json!({"fill_color": own}),
            "stroke" => match self.now("stroke_width")? {
                Value::Number(wide) => json!({"stroke": own, "stroke_width": wide}),
                _ => return None,
            },
            "stroke_width" => json!({"stroke_width": own}),
            "stroke_color" => json!({"stroke_color": own}),
            _ => return None,
        };
        let params = json!({"layers": [layer], "time": self.time, "style": style});
        Some(("text.set_style", params))
    }
}

const TEXT: &str = bae_motion::text::SOURCE;
