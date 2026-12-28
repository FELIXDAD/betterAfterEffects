//! What Properties shows of a graphic: its layers, and of the one that is selected its text and
//! where it is (PR-PROPERTIES-106 to 113).

use bae_anim::Evaluator;
use bae_edit::Timeline;
use bae_edit::query::Clip;
use bae_model::{PrimPath, PrimType, Stage, TextDocument, Time, Value as Of};
use bae_motion::graphics::is_graphic;
use bae_ui_panels::table::{Cell, Is, Row, Value};
use serde_json::{Value as Json, json};

use super::place::Placed;
use super::same;
use crate::monitor::handles::Change;
use crate::session::EditSession;

/// A layer of a graphic.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layer {
    pub path: PrimPath,
    pub name: String,
    pub enabled: bool,
}

/// The fill or the stroke of a shape.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    path: PrimPath,
    on: bool,
    color: [f64; 4],
    /// Of a stroke.
    width: f64,
}

/// The first fill and the first stroke in `of`.
fn paints(stage: &Stage, of: &PrimPath, out: &mut [Option<Paint>; 2]) {
    for path in stage.children(of) {
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        let which = [PrimType::FILL, PrimType::STROKE];
        if let Some(i) = which.iter().position(|t| view.is_a(t)) {
            let color = match view.value("color") {
                Some(Of::Color(c)) => *c,
                _ => [1.0; 4],
            };
            let on = view.value("enabled").and_then(Of::as_bool);
            let width = view.value("width").and_then(Of::as_f64);
            out[i].get_or_insert(Paint {
                on: on != Some(false),
                color,
                width: width.unwrap_or(2.0),
                path,
            });
        } else {
            paints(stage, &path, out);
        }
    }
}

/// A layer that is selected.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Own {
    placed: Placed,
    /// Of a text layer.
    pub text: Option<TextDocument>,
    /// Of a shape: its fill and its stroke.
    shape: Option<[Option<Paint>; 2]>,
}

/// The graphic that is selected, as it is at the playhead.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Graphic {
    pub layers: Vec<Layer>,
    /// Those that are selected; there is always one.
    pub chosen: Vec<Own>,
}

/// What a control comes to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Do {
    Values(Vec<Change>),
    Command(&'static str, Json),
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
    /// `chosen`: the layers that were selected; else it is the first.
    pub fn of(
        stage: &Stage,
        eval: &mut Evaluator,
        (clip, now, frame): (&Clip, Time, Time),
        chosen: &[PrimPath],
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
        // (Before it begins and after it has ended it is as at its ends.)
        let last = (clip.place.end() - frame).max(clip.place.start());
        let time = clip.shows(now.clamp(clip.place.start(), last), frame);
        let own = |layer: &Layer| chosen.contains(&layer.path);
        let mut own: Vec<&Layer> = layers.iter().filter(|l| own(l)).collect();
        if own.is_empty() {
            own.push(layers.first()?);
        }
        let own = own.into_iter().map(|l| Own::of(stage, eval, &l.path, time));
        let chosen = own.collect();
        Some(Graphic { layers, chosen })
    }

    pub fn row(&self, i: usize) -> Row {
        let layer = &self.layers[i];
        Row {
            id: layer.path.to_string(),
            cells: vec![Cell::On(layer.enabled), layer.name.clone().into()],
            selected: self.chosen.iter().any(|o| o.placed.path == layer.path),
            ..Row::default()
        }
    }

    /// The text of the first text layer that is selected.
    pub fn text(&self) -> Option<&TextDocument> {
        self.chosen.iter().find_map(|o| o.text.as_ref())
    }

    /// What a control says.
    pub fn now(&self, id: &str) -> Is {
        same(self.chosen.iter().filter_map(|o| o.now(id)))
    }

    /// What it takes for a control to get a value. `uniform`: both sides are scaled together.
    pub fn meant(&self, id: &str, value: &Value, uniform: bool) -> Vec<Do> {
        let changes = |o: &Own| {
            let moved = o.placed.meant(id, value, uniform);
            moved.or_else(|| o.painted(id, value))
        };
        let changes: Vec<Change> = self.chosen.iter().filter_map(changes).collect();
        let mut out = Vec::new();
        if !changes.is_empty() {
            out.push(Do::Values(changes));
        }
        // (They are all of the same time.)
        let texts = self.chosen.iter().filter(|o| o.text.is_some());
        let texts: Vec<&Own> = texts.collect();
        if let Some(first) = texts.first()
            && let Some(style) = first.style(id, value)
        {
            let layers: Vec<_> = texts.iter().map(|o| &o.placed.path).collect();
            let params = json!({"layers": layers, "time": first.placed.time, "style": style});
            out.push(Do::Command("text.set_style", params));
        }
        let bare = self.chosen.iter().filter(|o| o.lacks(id));
        let bare: Vec<&Own> = bare.collect();
        if let Some(first) = bare.first()
            && let Some(mut params) = first.new_paint(id, value)
        {
            let layers: Vec<_> = bare.iter().map(|o| &o.placed.path).collect();
            params["targets"] = json!(layers);
            out.push(Do::Command("shape.add_item", params));
        }
        out
    }
}

/// Which of the two paints of a shape a control is of.
fn paint_of(id: &str) -> Option<usize> {
    match id {
        "fill" | "fill_color" => Some(0),
        "stroke" | "stroke_color" | "stroke_width" => Some(1),
        _ => None,
    }
}

impl Own {
    fn of(stage: &Stage, eval: &mut Evaluator, path: &PrimPath, time: Time) -> Self {
        let text = match eval.evaluate_attribute(stage, path, TEXT, time) {
            Ok(Of::TextDocument(doc)) => Some(*doc),
            _ => None,
        };
        let view = stage.prim(path);
        let kind = view.as_ref().and_then(|v| v.value("kind")?.as_str());
        let shape = (kind == Some("shape")).then(|| {
            let mut out = [None, None];
            paints(stage, path, &mut out);
            out
        });
        Own {
            placed: Placed::layer(stage, eval, path, time),
            text,
            shape,
        }
    }

    /// What a control says. `None`: it is none of a graphic's, or not made yet.
    pub fn now(&self, id: &str) -> Option<Value> {
        if let Some(own) = self.placed.now(id) {
            return Some(own);
        }
        if let Some([fill, stroke]) = &self.shape {
            let on = |p: &Option<Paint>| Value::On(p.as_ref().is_some_and(|p| p.on));
            let color = |p: &Option<Paint>, usual: [f64; 4]| {
                Value::Color(p.as_ref().map_or(usual, |p| p.color))
            };
            return Some(match id {
                "fill" => on(fill),
                "fill_color" => color(fill, [0.8, 0.8, 0.8, 1.0]),
                "stroke" => on(stroke),
                "stroke_color" => color(stroke, [0.0, 0.0, 0.0, 1.0]),
                "stroke_width" => Value::Number(stroke.as_ref().map_or(4.0, |s| s.width)),
                _ => return None,
            });
        }
        let doc = self.text.as_ref()?;
        let style = &doc.style;
        let number = |v: f64| Some(Value::Number(v));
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

    /// What `text.set_style` is told.
    fn style(&self, id: &str, value: &Value) -> Option<Json> {
        self.text.as_ref()?;
        let own = value.json();
        Some(match id {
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
        })
    }

    /// It is a shape that has no paint a control is of.
    fn lacks(&self, id: &str) -> bool {
        let own = self.shape.as_ref().zip(paint_of(id));
        own.is_some_and(|(paints, i)| paints[i].is_none())
    }

    /// What another value of a shape's fill or stroke is.
    fn painted(&self, id: &str, value: &Value) -> Option<Change> {
        let paint = self.shape.as_ref()?[paint_of(id)?].as_ref()?;
        let (attr, new) = match value {
            Value::On(on) => ("enabled", Of::Bool(*on)),
            Value::Color(color) => ("color", Of::Color(*color)),
            value => ("width", Of::Float(value.number()?)),
        };
        Some((paint.path.clone(), attr, self.placed.time, new))
    }

    /// `shape.add_item` for a paint there is none of yet, but for the layers: it comes with what
    /// its controls say it is. `None`: there needs to be none.
    fn new_paint(&self, id: &str, value: &Value) -> Option<Json> {
        if *value == Value::On(false) {
            return None;
        }
        let which = ["fill", "stroke"][paint_of(id)?];
        let said = |id: &str| self.now(id).map(|v| v.json());
        let mut params = json!({ "item": which });
        params["color"] = match value {
            Value::Color(color) => json!(color),
            _ => json!(said(&format!("{which}_color"))),
        };
        if which == "stroke" {
            params["width"] = match value {
                Value::Number(wide) => json!(wide),
                _ => json!(said("stroke_width")),
            };
        }
        Some(params)
    }
}

const TEXT: &str = bae_motion::text::SOURCE;
