//! What a step is given and cannot keep as it is: a number beyond what After
//! Effects lets an attribute be ([`crate::schema::AttrDef::range`]), one that
//! is kept whole, a speed the path of a position cannot have. The nearest one
//! that can be is written, and the step says so ([`EditNote::Adjusted`]): an
//! agent that asked for a font size of 1556 is told that it got 1296.
//!
//! All edits of commands go through here ([`Transaction::apply_edit_to`]), so
//! a command does not limit an attribute's value by itself. For what it is
//! given and writes nowhere there is [`Transaction::within`].

use crate::event::EditNote;
use crate::op::Op;
use crate::stage::Transaction;
use crate::{Ease, Keyframe, PrimPath, SublayerId, TextDocument, TextStyle, Time, Value, schema};

/// The least and greatest number there may be: infinite where there is no limit.
pub type Limits = [f64; 2];

const INFLUENCE: Limits = [0.1, 100.0];
/// AE keeps it whole, too.
const KERNING: Limits = [-1000.0, 1000.0];

/// The Character panel's numbers, by their names in a [`TextStyle`].
type OfText = (&'static str, Limits, fn(&mut TextStyle) -> Option<&mut f64>);
const OF_TEXT: [OfText; 6] = [
    ("font_size", [0.1, 1296.0], |s| Some(&mut s.font_size)),
    ("leading", [0.0, f64::INFINITY], |s| s.leading.as_mut()),
    ("vertical_scale", [1.0, 10000.0], |s| {
        Some(&mut s.vertical_scale)
    }),
    ("horizontal_scale", [1.0, 10000.0], |s| {
        Some(&mut s.horizontal_scale)
    }),
    ("tsume", [0.0, 100.0], |s| Some(&mut s.tsume)),
    ("stroke_width", [0.0, f64::INFINITY], |s| {
        Some(&mut s.stroke_width)
    }),
];

impl Transaction<'_> {
    /// The number within `limits` nearest to `given`, a parameter called `what`
    /// that is about the prim at `path`. If it is another one, the step says so.
    pub fn within(&mut self, path: &PrimPath, what: &str, given: f64, limits: Limits) -> f64 {
        let used = into(given, limits);
        self.say_adjusted(path, what, given, used, Some(limits));
        used
    }

    /// Says that `used` was written where the step was given `given`.
    pub fn say_adjusted(
        &mut self,
        path: &PrimPath,
        what: &str,
        given: f64,
        used: f64,
        limits: Option<Limits>,
    ) {
        if given == used {
            return;
        }
        // (JSON has no infinite number: `None`.)
        let finite = |i: usize| limits.map(|l| l[i]).filter(|n| n.is_finite());
        let note = EditNote::Adjusted {
            path: path.clone(),
            what: what.to_owned(),
            given,
            used,
            least: finite(0),
            most: finite(1),
        };
        self.note_once(note);
    }

    /// `op` with what it writes into `sublayer` as it can be.
    pub(crate) fn within_limits(&mut self, sublayer: &SublayerId, mut op: Op) -> Op {
        let mut found = Vec::new();
        match &mut op {
            Op::SetValue {
                path,
                attr,
                value: Some(value),
            } => {
                let range = self.range_of(path, attr, value);
                adjust(value, attr, range, &mut found);
            }
            Op::SetKeyframe {
                path,
                attr,
                keyframe,
                ..
            } => {
                let range = self.range_of(path, attr, &keyframe.value);
                adjust_key(keyframe, attr, range, &mut found);
            }
            Op::SetAttr {
                path,
                attr,
                spec: Some(spec),
            } => {
                // Only what is new: the rest was not given by this step.
                let there = self
                    .stage()
                    .sublayer(sublayer)
                    .and_then(|l| l.attr(path, attr))
                    .cloned();
                let there = there.unwrap_or_default();
                if let Some(value) = spec
                    .value
                    .as_mut()
                    .filter(|v| there.value.as_ref() != Some(v))
                {
                    let range = self.range_of(path, attr, value);
                    adjust(value, attr, range, &mut found);
                }
                let mut range = None;
                for (time, key) in &mut spec.keyframes {
                    if there.keyframes.get(time) == Some(key) {
                        continue;
                    }
                    let range = *range.get_or_insert_with(|| self.range_of(path, attr, &key.value));
                    adjust_key(key, attr, range, &mut found);
                }
            }
            _ => {}
        }
        for (what, given, used, limits) in found {
            self.say_adjusted(op.path(), &what, given, used, limits);
        }
        op
    }

    /// The limits of `attr` of the prim at `path`; not asked for a value that has none.
    fn range_of(&self, path: &PrimPath, attr: &str, value: &Value) -> Option<Limits> {
        let is_number = matches!(
            value,
            Value::Float(_) | Value::Int(_) | Value::Vec2(_) | Value::Vec3(_) | Value::Time(_)
        );
        let prim = is_number.then(|| self.stage().prim(path)).flatten()?;
        schema::attr_def(prim.prim_type()?, attr)?.range
    }
}

/// What was given, what it was called, and what is written.
type Found = (String, f64, f64, Option<Limits>);

fn into(given: f64, [least, most]: Limits) -> f64 {
    match given.is_nan() {
        true => 0.0_f64.clamp(least, most),
        false => given.clamp(least, most),
    }
}

/// Brings `number` into `limits`.
fn bring(number: &mut f64, what: &str, limits: Limits, found: &mut Vec<Found>) {
    let given = *number;
    *number = into(given, limits);
    if *number != given {
        found.push((what.to_owned(), given, *number, Some(limits)));
    }
}

fn adjust(value: &mut Value, attr: &str, range: Option<Limits>, found: &mut Vec<Found>) {
    if let Value::TextDocument(doc) = value {
        return adjust_text(doc, found);
    }
    let Some(range) = range else {
        return;
    };
    let mut bring = |number: &mut f64| bring(number, attr, range, found);
    match value {
        Value::Float(v) => bring(v),
        Value::Vec2(v) => v.iter_mut().for_each(bring),
        Value::Vec3(v) => v.iter_mut().for_each(bring),
        Value::Int(v) => {
            let mut number = *v as f64;
            bring(&mut number);
            if number != *v as f64 {
                *v = number as i64;
            }
        }
        Value::Time(t) => {
            let mut seconds = t.as_seconds();
            let given = seconds;
            bring(&mut seconds);
            if seconds != given {
                *t = Time::from_seconds(seconds);
            }
        }
        _ => {}
    }
}

fn adjust_text(doc: &mut TextDocument, found: &mut Vec<Found>) {
    let mut kerning = |kerning: &mut f64, what: &str| {
        bring(kerning, what, KERNING, found);
        let given = std::mem::replace(kerning, kerning.round());
        if given != *kerning {
            found.push((what.to_owned(), given, *kerning, None));
        }
    };
    kerning(&mut doc.first_kerning, "first_kerning");
    kerning(&mut doc.style.kerning, "kerning");
    for run in &mut doc.runs {
        kerning(&mut run.style.kerning, "kerning");
    }
    let styles = std::iter::once(&mut doc.style);
    for style in styles.chain(doc.runs.iter_mut().map(|run| &mut run.style)) {
        for (name, limits, number) in OF_TEXT {
            if let Some(number) = number(style) {
                bring(number, name, limits, found);
            }
        }
    }
}

fn adjust_key(key: &mut Keyframe, attr: &str, range: Option<Limits>, found: &mut Vec<Found>) {
    adjust(&mut key.value, attr, range, found);
    let mut label = f64::from(key.label);
    bring(&mut label, "label", [0.0, 16.0], found);
    key.label = label as u8;
    let on_a_path = is_on_a_path(attr, key);
    for ease in key.ease_in.iter_mut().chain(&mut key.ease_out) {
        let Ease { speed, influence } = ease;
        // (0: the side has no ease of its own.)
        if *influence != 0.0 {
            bring(influence, "influence", INFLUENCE, found);
        }
        // How fast it goes along its path: AE takes less than nothing for
        // nothing there, and says nothing.
        let limits = match on_a_path {
            true => [0.0, f64::INFINITY],
            false => [f64::NEG_INFINITY, f64::INFINITY],
        };
        bring(speed, "speed", limits, found);
    }
}

/// Whether `attr` moves along a path, with one speed for it (`bae_anim::schema::curve_kind`):
/// the layer's places, and what has tangents to its keyframes.
fn is_on_a_path(attr: &str, key: &Keyframe) -> bool {
    let place = [
        "transform:position",
        "transform:anchor_point",
        "transform:point_of_interest",
    ];
    place.contains(&attr) || key.spatial_in.is_some() || key.spatial_out.is_some()
}

impl EditNote {
    /// [`EditNote::Adjusted`] in words, for who gave the value.
    pub fn adjusted(&self) -> Option<String> {
        let EditNote::Adjusted {
            path,
            what,
            given,
            used,
            least,
            most,
        } = self
        else {
            return None;
        };
        let why = match (least, most) {
            (_, Some(most)) if given > most => format!("is above the limit of {most}"),
            (Some(least), _) if given < least => format!("is below the limit of {least}"),
            _ => "is not a whole number".to_owned(),
        };
        Some(format!("{what} {given} {why}: {used} was used ({path})"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value as Json, json};

    use super::*;
    use crate::{AuthorId, CommandRegistry, Stage};

    const LAYER: &str = "/comp/layer";

    fn stage() -> Stage {
        let mut stage = Stage::new();
        for (path, kind) in [("/comp", "Comp"), (LAYER, "Layer")] {
            run(
                &mut stage,
                "prim.create",
                json!({"path": path, "prim_type": kind}),
            );
        }
        stage
    }

    /// What the step says.
    fn run(stage: &mut Stage, command: &str, params: Json) -> Vec<String> {
        let who = AuthorId::new("agent:a").unwrap();
        let out = CommandRegistry::with_builtins().execute(stage, &who, command, params);
        let notes = out.unwrap().event.notes;
        notes.iter().map(|n| n.adjusted().unwrap()).collect()
    }

    fn attr(stage: &Stage, attr: &str) -> Json {
        let layer = PrimPath::new(LAYER).unwrap();
        json!(stage.prim(&layer).unwrap().attr(attr).unwrap())
    }

    #[test]
    fn a_number_beyond_the_limits_is_said() {
        let mut stage = stage();
        let mut set = |value: f64| {
            let value = json!({"type": "float", "value": value});
            let params = json!({"path": LAYER, "attr": "transform:opacity", "value": value});
            let said = run(&mut stage, "attr.set", params);
            (
                said,
                attr(&stage, "transform:opacity")["value"]["value"].clone(),
            )
        };
        assert_eq!(set(50.0), (vec![], json!(50.0)));
        let above = "transform:opacity 150 is above the limit of 100: 100 was used (/comp/layer)";
        assert_eq!(set(150.0), (vec![above.to_owned()], json!(100.0)));
        let below = "transform:opacity -1 is below the limit of 0: 0 was used (/comp/layer)";
        assert_eq!(set(-1.0), (vec![below.to_owned()], json!(0.0)));
    }

    #[test]
    fn a_keyframe_is_as_it_can_be() {
        let mut stage = stage();
        let mut key = |attr_name: &str, value: Json, time: i64, speed: f64, influence: f64| {
            let ease = json!([{"speed": speed, "influence": influence}]);
            let key = json!({"value": value, "interp_in": "bezier", "interp_out": "bezier",
                "ease_in": ease, "ease_out": ease});
            let params = json!({"path": LAYER, "attr": attr_name, "time": time, "keyframe": key});
            let said = run(&mut stage, "key.set", params);
            let ease = attr(&stage, attr_name)["keyframes"][time.to_string()]["ease_in"][0].clone();
            (said, ease)
        };
        let place = || json!({"type": "vec3", "value": [1.0, 2.0, 0.0]});
        let number = || json!({"type": "float", "value": 30.0});
        // (Once, though both sides of the keyframe have it.)
        let slow = "speed -300 is below the limit of 0: 0 was used (/comp/layer)".to_owned();
        assert_eq!(
            key("transform:position", place(), 0, -300.0, 50.0),
            (vec![slow], json!({"speed": 0.0, "influence": 50.0}))
        );
        // A rotation goes backwards.
        assert_eq!(
            key("transform:rotation", number(), 0, -300.0, 50.0),
            (vec![], json!({"speed": -300.0, "influence": 50.0}))
        );
        let far = "influence 150 is above the limit of 100: 100 was used (/comp/layer)".to_owned();
        assert_eq!(
            key("transform:rotation", number(), 9, 0.0, 150.0),
            (vec![far], json!({"speed": 0.0, "influence": 100.0}))
        );
        // What was there is not said again.
        assert_eq!(
            key("transform:rotation", number(), 18, 1.0, 20.0).0,
            Vec::<String>::new()
        );
    }

    #[test]
    fn text_is_as_the_character_panel_has_it() {
        let mut stage = stage();
        let mut doc = TextDocument::new("a", "Arial", 1556.0);
        doc.style.kerning = 20.4;
        let value = json!(Value::TextDocument(Box::new(doc)));
        let params = json!({"path": LAYER, "attr": "text:source", "value": value});
        assert_eq!(
            run(&mut stage, "attr.set", params),
            [
                "kerning 20.4 is not a whole number: 20 was used (/comp/layer)",
                "font_size 1556 is above the limit of 1296: 1296 was used (/comp/layer)",
            ]
        );
        let doc = &attr(&stage, "text:source")["value"]["value"];
        assert_eq!(
            (&doc["font_size"], &doc["kerning"]),
            (&json!(1296.0), &json!(20.0))
        );
    }
}
