use super::*;

pub(super) fn components(v: &Value) -> Result<Vec<f64>> {
    match v {
        Value::Color([r, g, b, a]) => Ok(vec![a * 255., r * 255., g * 255., b * 255.]),
        Value::Bool(b) => Ok(vec![f64::from(u8::from(*b))]),
        Value::Vec2(x) => Ok(x.to_vec()),
        Value::Vec3(x) => Ok(x.to_vec()),
        Value::Float(x) => Ok(vec![*x]),
        Value::Int(n) => Ok(vec![*n as f64]),
        // Time Remapping: seconds.
        Value::Time(t) => Ok(vec![t.as_seconds()]),
        Value::FloatList(x) if (1..=4).contains(&x.len()) => Ok(x.clone()),
        _ => Err(format_error("expected a numeric AE property")),
    }
}
/// Point properties AE keeps as spatial (`tdb4` byte 5 bit 3): three
/// doubles per dimension, keys with spatial tangents. Checked against the
/// files AE 26.2.1 writes (tests/aep/t21 has every point of a shape and a
/// text animator; a camera's or light's point of interest is its Anchor
/// Point; effects' points are spatial too, see `point`). A value laid out
/// otherwise is not read: AE falls back to the default (a text animator's
/// Position 3D of 0, -50, 0 came back as 0, 0, 0).
pub(super) fn is_spatial(mn: &str) -> bool {
    matches!(
        mn,
        "ADBE Anchor Point"
            | "ADBE Position"
            | "ADBE Text Anchor Point 3D"
            | "ADBE Text Position 3D"
            | "ADBE Vector Anchor"
            | "ADBE Vector Position"
            | "ADBE Vector Rect Position"
            | "ADBE Vector Ellipse Position"
            | "ADBE Vector Star Position"
            | "ADBE Vector Repeater Anchor"
            | "ADBE Vector Repeater Position"
            | "ADBE Vector Twist Center"
            | "ADBE Vector Wiggler Anchor"
            | "ADBE Vector Wiggler Position"
            | "ADBE Vector Grad Start Pt"
            | "ADBE Vector Grad End Pt"
            | "ADBE MTracker Pt Feature Center"
            | "ADBE MTracker Pt Attach Pt"
    )
}

/// Two stream layouts only Layer Styles' Blending Options use (AE 26.2.1,
/// tests/aep/t27): Global Light's angle and altitude, and its channel and
/// blending switches. They are not effect parameter kinds (those come from
/// `pard`, `super::effects`).
pub(super) const GLOBAL_LIGHT: u8 = 0x80;
pub(super) const BLEND_SWITCH: u8 = 0x81;
/// Blending Options' Fill Opacity: a slider laid out apart from the others.
pub(super) const FILL_OPACITY: u8 = 0x82;
/// The layouts of a paint stroke's properties (AE 26.2.1, tests/aep/t45): a
/// menu, an angle, a point, a pair of numbers, and its start and length. Its
/// numbers are laid out as `FILL_OPACITY`.
pub(super) const PAINT_MENU: u8 = 0x83;
pub(super) const PAINT_ANGLE: u8 = 0x84;
pub(super) const PAINT_POINT: u8 = 0x85;
pub(super) const PAINT_PAIR: u8 = 0x86;
pub(super) const PAINT_SPAN: u8 = 0x87;

/// An effect parameter's (or a layer style property's) kind, slider range
/// and its layer's aspect (`Chunks::numeric_as`).
pub(super) type Look = (u8, Option<(f64, f64)>, f64);

pub(super) fn interpolation(i: Interpolation) -> u8 {
    match i {
        Interpolation::Linear => 1,
        Interpolation::Bezier => 2,
        Interpolation::Hold => 3,
    }
}
impl Chunks {
    pub(super) fn group(name: &str) -> Self {
        let mut out = Self::default();
        out.number(b"tdsb", 1);
        let mut s = Self::default();
        s.text(name);
        out.leaf(b"tdsn", &s.0);
        out
    }
    pub(super) fn match_name(&mut self, mn: &str) {
        let mut b = [0; 40];
        fixed(&mut b, mn);
        self.leaf(b"tdmn", &b);
    }
    pub(super) fn end(mut self) -> Self {
        self.match_name("ADBE Group End");
        self
    }
    pub(super) fn property(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 3],
    ) -> Result<()> {
        self.numeric(mn, a, timing, units, 1, is_spatial(mn))
    }
    /// An effect parameter of AE's kind `kind` (`super::effects`), laid
    /// out as AE lays out one of that kind: points as a fraction of `size`,
    /// a slider's `range` in `tdum`/`tduM`.
    pub(super) fn effect_value(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        kind: u8,
        range: Option<(f64, f64)>,
        size: [f64; 3],
    ) -> Result<()> {
        let spatial = matches!(kind, effects::POINT | effects::POINT_3D);
        let units = if spatial { size } else { [1.; 3] };
        let aspect = size[0] / size[1];
        self.numeric_as(
            mn,
            a,
            timing,
            units,
            1,
            spatial,
            Some((kind, range, aspect)),
        )
    }
    /// A layer style property laid out as one of AE's `kind` (an effect
    /// kind, `GLOBAL_LIGHT`, `BLEND_SWITCH` or `FILL_OPACITY`), a slider's
    /// range in `tdum`/`tduM`; points in pixels, on a layer of `aspect`.
    pub(super) fn style_value(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        (kind, range): (u8, Option<(f64, f64)>),
        aspect: f64,
    ) -> Result<()> {
        let spatial = kind == effects::POINT;
        self.numeric_as(
            mn,
            a,
            timing,
            [1.; 3],
            1,
            spatial,
            Some((kind, range, aspect)),
        )
    }
    /// A paint stroke's property in one of its layouts (`PAINT_MENU` …).
    pub(super) fn stroke_value(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 3],
        look: Look,
    ) -> Result<()> {
        self.numeric_as(mn, a, timing, units, 1, look.0 == PAINT_POINT, Some(look))
    }
    pub(super) fn position(&mut self, a: &AttrSpec, timing: Timing) -> Result<()> {
        self.numeric("ADBE Position", a, timing, [1.; 3], 0x801, true)
    }
    fn numeric(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 3],
        switches: u32,
        spatial: bool,
    ) -> Result<()> {
        self.numeric_as(mn, a, timing, units, switches, spatial, None)
    }
    /// `effect`: an effect parameter's kind, valid range and its layer's
    /// aspect (width / height, kept with a point).
    #[allow(clippy::too_many_arguments)]
    fn numeric_as(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 3],
        switches: u32,
        spatial: bool,
        effect: Option<Look>,
    ) -> Result<()> {
        let Some(v) = a
            .keyframes
            .values()
            .next()
            .map(|k| &k.value)
            .or(a.value.as_ref())
        else {
            // Nothing to write; an expression goes on AE's own value.
            return match a.expression {
                Some(_) => {
                    let mut a = a.clone();
                    a.value = Some(Value::Float(0.));
                    self.numeric_as(mn, &a, timing, units, switches, spatial, effect)
                }
                None => Ok(()),
            };
        };
        let values = components(v)?;
        let dims = values.len();
        let color = matches!(v, Value::Color(_));
        let spatial = color || spatial;
        let animated = !a.keyframes.is_empty();
        let mut prop = Self::group("-_0_/-");
        word(&mut prop.0, 8, switches);
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, dims as u8]);
        info[5] = u8::from(!animated) | if spatial { 14 } else { 0 };
        if spatial {
            info[7] = 3;
            info[8..12].fill(255);
        } else {
            if TRANSFORM.contains(&mn) {
                info[9] = 1;
            } else {
                info[8..10].fill(255);
            }
            info[10..12].fill(255);
        }
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for offset in [24, 32, 40, 48] {
            double(&mut info, offset, 1.);
        }
        info[59] = 8;
        info[60] = 9;
        info[68] = u8::from(animated);
        if color {
            info[5] = 6 + u8::from(!animated);
            info[7] = 0;
            info[8] = 0;
            info[9] = 2;
            info[59] = 1;
            info[60] = 1;
        }
        // Set on a static point or color.
        if spatial && !animated {
            info[79] = 1;
        }
        // An effect parameter (or a layer style property), as AE lays out
        // its kind (AE 26.2.1, t24 and t27).
        match effect.map(|(kind, ..)| kind) {
            Some(effects::CHECKBOX | effects::POPUP) => {
                put(&mut info, 8, [0, 1, 0, 4]);
                (info[59], info[60]) = (4, 4);
            }
            Some(effects::SLIDER) => (info[59], info[60]) = (4, 4),
            Some(effects::FIX_SLIDER | effects::ANGLE | effects::POINT) => {
                (info[59], info[60]) = (4, 6);
            }
            Some(effects::COLOR) => info[7] = 1,
            Some(GLOBAL_LIGHT) => put(&mut info, 8, [0, 2, 0xff, 0xff]),
            Some(FILL_OPACITY) => (info[59], info[60]) = (4, 8),
            Some(PAINT_MENU) => {
                put(&mut info, 8, [0, 2, 0, 0]);
                (info[59], info[60]) = (4, 4);
            }
            Some(PAINT_ANGLE) => put(&mut info, 8, [0, 2, 0xff, 0xff]),
            Some(PAINT_SPAN) => put(&mut info, 8, [0xff, 0xff, 0, 0]),
            Some(BLEND_SWITCH) => {
                put(&mut info, 8, [0xff, 0xff, 0, 4]);
                (info[59], info[60]) = (4, 4);
            }
            _ => {}
        }
        // An effect's point (or a layer style's) has a finer tolerance than a
        // layer's or a shape's, and its layer's aspect (AE 26.2.1, t24, t27).
        if let Some((effects::POINT | effects::POINT_3D, _, aspect)) = effect {
            double(&mut info, 16, f64::from_bits(0x3d9b_7cdf_d9d7_bdbc));
            double(&mut info, 24, aspect);
        }
        if let Some((PAINT_POINT, _, aspect)) = effect {
            double(&mut info, 24, aspect);
        }
        prop.leaf(b"tdb4", &info);
        let unit = |i: usize| units[i.min(2)];
        if !animated {
            let mut data = vec![0; if spatial { 24 * dims } else { 40 * dims }];
            for (i, v) in values.iter().enumerate() {
                double(&mut data, i * 8, *v / unit(i));
            }
            prop.leaf(b"cdat", &data);
        } else {
            let stride = if spatial {
                56 + 24 * dims
            } else {
                8 + 40 * dims
            };
            let mut keys = Vec::with_capacity(a.keyframes.len() * stride);
            for (time, k) in timing.in_layer_order(&a.keyframes) {
                let mut key = vec![0; stride];
                word(&mut key, 0, timing.local(time.as_seconds())?);
                key[4] = interpolation(k.interp_in);
                key[5] = interpolation(k.interp_out);
                let flags = u16::from(k.flags.temporal_continuous) << 3
                    | u16::from(k.flags.temporal_auto_bezier) << 4
                    | u16::from(k.flags.roving) << 5
                    | u16::from(k.label) << 6;
                put(&mut key, 6, flags.to_be_bytes());
                let vals = components(&k.value)?;
                if vals.len() != dims {
                    return Err(format_error(format!("inconsistent key dimensions on {mn}")));
                }
                if spatial {
                    key[7] |= 7;
                    key[11] = u8::from(k.flags.spatial_continuous)
                        | (u8::from(k.flags.spatial_auto_bezier) << 1);
                }
                for (i, v) in vals.into_iter().enumerate() {
                    let at = if spatial { 56 } else { 8 };
                    double(&mut key, at + 8 * i, v / unit(i));
                    if spatial && i < 3 {
                        for (j, tan) in [k.spatial_in, k.spatial_out].into_iter().enumerate() {
                            if let Some(tan) = tan {
                                double(&mut key, at + 8 * ((j + 1) * dims + i), tan[i] / unit(i));
                            }
                        }
                    }
                }
                let n = if spatial { 1 } else { dims };
                for (side, eases) in [&k.ease_in, &k.ease_out].into_iter().enumerate() {
                    for (i, ease) in eases.iter().take(n).enumerate() {
                        let at = if spatial { 24 } else { 8 + 8 * dims };
                        let pos = at + 8 * (2 * side * n + i);
                        // A point's: a fraction of the height.
                        double(&mut key, pos, ease.speed / unit(i + usize::from(spatial)));
                        double(&mut key, pos + n * 8, ease.influence / 100.);
                    }
                }
                keys.extend(key);
            }
            prop.records(stride as u32, 4, &keys);
        }
        prop.expression(a);
        if let Some((kind, range, _)) = effect {
            // A slider's range; nothing for the other kinds. AE says the
            // file's data is missing without: of a plug-in's parameter BAE
            // has no definition of, one that holds its values.
            let slider = matches!(
                kind,
                effects::SLIDER | effects::FIX_SLIDER | effects::FLOAT_SLIDER
            );
            let ranged = slider || matches!(kind, FILL_OPACITY | PAINT_PAIR | PAINT_SPAN);
            let range = range.or_else(|| slider.then(|| range_of(a)));
            if let Some((min, max)) = range.filter(|_| ranged) {
                prop.leaf(b"tdum", &min.to_be_bytes());
                prop.leaf(b"tduM", &max.to_be_bytes());
            }
        } else if !spatial
            && !mn.contains("Rotate")
            && !mn.contains("Rotation")
            // Twist's Angle is a slider.
            && (!mn.contains("Angle") || mn == "ADBE Vector Twist Angle")
        {
            let (min, max) = if mn.ends_with("Size") {
                (-32000f64, 32000f64)
            } else if mn.ends_with("Opacity") || mn.contains("-000") {
                (0., 100.)
            } else {
                (0., 0.)
            };
            prop.leaf(b"tdum", &min.to_be_bytes());
            prop.leaf(b"tduM", &max.to_be_bytes());
        }
        self.match_name(mn);
        self.list(b"tdbs", prop);
        Ok(())
    }
}

/// 0 to 100, or as far as the values of `a` go.
fn range_of(a: &AttrSpec) -> (f64, f64) {
    let keys = a.keyframes.values().map(|k| &k.value);
    a.value
        .iter()
        .chain(keys)
        .filter_map(Value::as_f64)
        .fold((0.0, 100.0), |(lo, hi), v| (v.min(lo), v.max(hi)))
}

impl Chunks {
    // Orientation keeps a separate otky value table. The copy in the key
    // record uses little endian, unlike the outer stream.
    pub(super) fn orientation(&mut self, a: &AttrSpec, timing: Timing) -> Result<()> {
        let mut table = Self::default();
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 6 + u8::from(a.keyframes.is_empty());
        info[9] = 6;
        info[11] = 7;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        info[57] = 1;
        info[59] = 24;
        info[68] = u8::from(!a.keyframes.is_empty());
        // Set on a static point (see `numeric`).
        info[79] = u8::from(a.keyframes.is_empty());
        prop.leaf(b"tdb4", &info);
        let mut store = |v: Option<&Value>| -> Result<[f64; 3]> {
            let Some(Value::Vec3(values)) = v else {
                return Err(format_error("invalid orientation"));
            };
            let mut angles = [0; 24];
            for (i, &angle) in values.iter().enumerate() {
                double(&mut angles, 8 * i, angle);
            }
            table.leaf(b"otda", &angles);
            Ok(*values)
        };
        if a.keyframes.is_empty() {
            store(a.value.as_ref())?;
            prop.leaf(b"cdat", &[0; 24]);
        } else {
            let mut keys: Vec<u8> = Vec::new();
            let mut before = None;
            for (time, k) in timing.in_layer_order(&a.keyframes) {
                let mut key = [0; 80];
                let at = timing.local(time.as_seconds())?;
                word(&mut key, 0, at);
                // The seconds from the one before are in that one.
                if let Some(before) = before.replace(at) {
                    let ticks = at.wrapping_sub(before) as i32;
                    let seconds = f64::from(ticks) / f64::from(timing.base);
                    let end = keys.len();
                    double(&mut keys[end - 80..], 16, seconds);
                }
                key[4] = interpolation(k.interp_in);
                key[5] = interpolation(k.interp_out);
                put(
                    &mut key,
                    6,
                    (1u16
                        | (u16::from(k.label) << 6)
                        | (u16::from(k.flags.temporal_continuous) << 3)
                        | (u16::from(k.flags.temporal_auto_bezier) << 4))
                        .to_be_bytes(),
                );
                for (at, e) in [(24, k.ease_in.first()), (40, k.ease_out.first())] {
                    if let Some(e) = e {
                        double(&mut key, at, e.speed);
                        double(&mut key, at + 8, e.influence / 100.);
                    }
                }
                for (i, x) in store(Some(&k.value))?.iter().enumerate() {
                    put(&mut key, 56 + i * 8, x.to_le_bytes());
                }
                keys.extend(key);
            }
            prop.records(80, 4, &keys);
        }
        prop.expression(a);
        let mut body = Self::default();
        body.list(b"tdbs", prop);
        body.list(b"otky", table);
        self.match_name("ADBE Orientation");
        self.list(b"otst", body);
        Ok(())
    }
}
