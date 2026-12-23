//! Typed parameter access with the definition's defaults as fallback.

use bae_model::{EffectDef, EffectParamDef, ParamKind, Value, effect::PointDefaultSpace};
use bae_render::EffectParams;

/// Up to here a number goes as it is. A larger one is looked at.
const USUAL: f64 = 1e4;
/// Past every number an effect makes sense of; angles have no range of their own.
const MOST: f64 = 1e8;

/// Parameter values of one evaluation, falling back to the defaults of `def`
/// (an instance may omit parameters that were never changed).
#[derive(Clone, Copy)]
pub(crate) struct Params<'a> {
    pub def: &'a EffectDef,
    pub p: &'a EffectParams<'a>,
    sampled: &'a [(u32, Value)],
}

impl<'a> Params<'a> {
    pub fn new(def: &'a EffectDef, p: &'a EffectParams<'a>) -> Self {
        Self {
            def,
            p,
            sampled: &[],
        }
    }

    pub fn at_time(self, time: bae_model::Time) -> Self {
        let history = self.p.parameter_samples;
        let sampled = history
            .binary_search_by_key(&time, |sample| sample.time)
            .map(|i| history[i].values.as_slice())
            .unwrap_or(&[]);
        Self { sampled, ..self }
    }

    /// The instance's own value of `id`, without the definition's default
    /// (to tell data an instance holds from none).
    pub fn raw(&self, id: u32) -> Option<&'a Value> {
        self.sampled
            .iter()
            .find(|(param, _)| *param == id)
            .map(|(_, value)| value)
            .or_else(|| self.p.value(id))
    }

    pub fn value(&self, id: u32) -> Option<&'a Value> {
        self.sampled
            .iter()
            .find(|(param, _)| *param == id)
            .map(|(_, value)| value)
            .or_else(|| self.p.value(id))
            .or_else(|| self.def.param(id).and_then(|d| d.default.as_ref()))
    }

    /// Authored points are layer pixels. Relative defaults use the rendered layer rectangle.
    pub fn render_point(
        self,
        param: &EffectParamDef,
        origin: [f64; 2],
        size: [f64; 2],
    ) -> Option<[f64; 2]> {
        let authored = match self.sampled.iter().find(|(id, _)| *id == param.id) {
            Some((_, Value::Vec2(xy))) => Some(*xy),
            Some((_, Value::Vec3([x, y, _]))) => Some([*x, *y]),
            _ => self.p.point(param.id),
        };
        let space = param.flags.point_default_space();
        if let Some(xy) = authored {
            return Some(xy.map(|v| v * self.p.scale));
        }
        let Value::Vec2(xy) = param.default.as_ref()? else {
            return None;
        };
        if space == PointDefaultSpace::Pixels {
            return Some(xy.map(|v| v * self.p.scale));
        }
        let [x, y] = space.layer_pixels(*xy, size);
        Some([origin[0] + x, origin[1] + y])
    }

    /// Slider / angle value: always a number, and no larger than the parameter
    /// allows or [`MOST`], whatever a project holds. Loops in shaders whose
    /// length comes from a parameter end because of this.
    pub fn f(&self, id: u32) -> f64 {
        let v = match self.value(id) {
            Some(Value::Float(v)) => *v,
            Some(Value::Int(v)) => *v as f64,
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            _ => 0.0,
        };
        // (Not so for NaN either.)
        if v.abs() <= USUAL {
            v
        } else {
            self.within_reason(id, v)
        }
    }

    #[cold]
    fn within_reason(&self, id: u32, v: f64) -> f64 {
        let param = self.def.param(id);
        let v = match param.and_then(|p| p.default.as_ref()).map(Value::as_f64) {
            _ if v.is_finite() => v,
            Some(Some(default)) if default.is_finite() => default,
            _ => 0.0,
        };
        let v = match param.map(|p| &p.kind) {
            Some(ParamKind::Slider {
                valid_min,
                valid_max,
                ..
            }) if valid_min <= valid_max => v.clamp(*valid_min, *valid_max),
            _ => v,
        };
        v.clamp(-MOST, MOST)
    }

    /// Checkbox value.
    pub fn b(&self, id: u32) -> bool {
        match self.value(id) {
            Some(Value::Bool(b)) => *b,
            Some(Value::Int(i)) => *i != 0,
            Some(Value::Float(f)) => *f != 0.0,
            _ => false,
        }
    }

    /// Popup value (1-based).
    pub fn popup(&self, id: u32) -> i64 {
        match self.value(id) {
            Some(Value::Int(i)) => *i,
            Some(Value::Float(f)) => f.round() as i64,
            _ => 1,
        }
    }
}
