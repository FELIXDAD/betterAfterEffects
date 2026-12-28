//! Where a clip or a layer of a graphic is in the picture, how large it is and how much of it is
//! seen: the same rows for both.

use bae_anim::Evaluator;
use bae_model::{PrimPath, Stage, Time, Value as Of};
use bae_ui_panels::table::Value;

use crate::monitor::handles::Change;

const POSITION: &str = "transform:position";
const ANCHOR: &str = "transform:anchor_point";
const SCALE: &str = "transform:scale";
const ROTATION: &str = "transform:rotation";
const OPACITY: &str = "transform:opacity";

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placed {
    pub path: PrimPath,
    /// The time its values are of.
    pub time: Time,
    /// It has no third dimension: a clip.
    flat: bool,
    position: [f64; 3],
    anchor: [f64; 3],
    scale: [f64; 3],
    rotation: f64,
    opacity: f64,
}

impl Placed {
    pub fn layer(stage: &Stage, eval: &mut Evaluator, path: &PrimPath, time: Time) -> Self {
        Self::of(stage, eval, (path, time), None)
    }

    /// `middles`: of the sequence and of what the clip shows; there it is, and turns, when nobody
    /// said anything else.
    pub fn clip(
        stage: &Stage,
        eval: &mut Evaluator,
        of: (&PrimPath, Time),
        middles: [[f64; 2]; 2],
    ) -> Self {
        Self::of(stage, eval, of, Some(middles))
    }

    fn of(
        stage: &Stage,
        eval: &mut Evaluator,
        (path, time): (&PrimPath, Time),
        middles: Option<[[f64; 2]; 2]>,
    ) -> Self {
        let mut value = |attr: &str| eval.evaluate_attribute(stage, path, attr, time).ok();
        let mut three = |attr: &str, usual: [f64; 2]| match value(attr) {
            Some(Of::Vec3(v)) => v,
            Some(Of::Vec2([x, y])) => [x, y, 0.0],
            _ => [usual[0], usual[1], 0.0],
        };
        let [middle, own] = middles.unwrap_or_default();
        let (position, anchor) = (three(POSITION, middle), three(ANCHOR, own));
        let scale = three(SCALE, [100.0; 2]);
        let mut one =
            |attr: &str, usual: f64| value(attr).and_then(|v| v.as_f64()).unwrap_or(usual);
        let (rotation, opacity) = (one(ROTATION, 0.0), one(OPACITY, 100.0));
        Placed {
            path: path.clone(),
            time,
            flat: middles.is_some(),
            position,
            anchor,
            scale,
            rotation,
            opacity,
        }
    }

    /// What a control says. `None`: it is none of these.
    pub fn now(&self, id: &str) -> Option<Value> {
        Some(Value::Number(match id {
            "x" => self.position[0],
            "y" => self.position[1],
            "anchor_x" => self.anchor[0],
            "anchor_y" => self.anchor[1],
            "scale" => self.scale[1],
            "scale_width" => self.scale[0],
            "rotation" => self.rotation,
            "opacity" => self.opacity,
            _ => return None,
        }))
    }

    /// What is another value when a control gets one. `uniform`: both sides are scaled together.
    pub fn meant(&self, id: &str, value: &Value, uniform: bool) -> Option<Change> {
        let to = value.number()?;
        let with = |mut all: [f64; 3], i: usize| {
            all[i] = to;
            all
        };
        let (attr, all) = match id {
            "x" => (POSITION, with(self.position, 0)),
            "y" => (POSITION, with(self.position, 1)),
            "anchor_x" => (ANCHOR, with(self.anchor, 0)),
            "anchor_y" => (ANCHOR, with(self.anchor, 1)),
            "scale" if uniform => {
                // (As much larger as it gets, the other side gets.)
                let [x, y, z] = self.scale;
                let x = if y == 0.0 { to } else { x * to / y };
                (SCALE, [x, to, z])
            }
            "scale" => (SCALE, with(self.scale, 1)),
            "scale_width" => (SCALE, with(self.scale, 0)),
            "rotation" => return Some(self.change(ROTATION, Of::Float(to))),
            "opacity" => return Some(self.change(OPACITY, Of::Float(to))),
            _ => return None,
        };
        let value = match self.flat {
            true => Of::Vec2([all[0], all[1]]),
            false => Of::Vec3(all),
        };
        Some(self.change(attr, value))
    }

    fn change(&self, attr: &'static str, value: Of) -> Change {
        (self.path.clone(), attr, self.time, value)
    }
}
