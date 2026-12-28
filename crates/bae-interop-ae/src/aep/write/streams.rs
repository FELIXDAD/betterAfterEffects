//! AE property streams with data outside cdat (markers, paths and effect metadata).
use super::super::{
    MASK_FALLOFF, MASK_MODES, MASK_MOTION_BLUR, exr_effects, liquify, lumetri, mesh_warp,
};
use super::*;
use crate::export::{GRAD_COLORS, GRAD_OPACITY_STOPS, GRAD_STOPS};
use bae_model::ColdSort as _;
use bae_model::gradient::GradientColors;
use bae_model::{Keyframe, Time};

/// A stroke's Dashes group, and the ends of its properties' match names in
/// AE's order.
const DASHES: &str = "ADBE Vector Stroke Dashes";
const DASH_ORDER: [&str; 7] = [
    "Dash 1", "Gap 1", "Dash 2", "Gap 2", "Dash 3", "Gap 3", "Offset",
];

/// The id of `t`'s mask at `path` (its place among the masks, as `masks`
/// writes them).
pub(super) fn mask_id(t: &PrimTree, path: &str) -> Option<u32> {
    let name = path.rsplit('/').next()?;
    let at = children(&t.children, "masks")
        .iter()
        .position(|m| m.name == name)?;
    mask_ids(t).get(at).copied()
}

/// The id of each of the layer's masks: AE's where the mask is from an AE
/// project, else its place, or the next one free.
fn mask_ids(t: &PrimTree) -> Vec<u32> {
    let masks = children(&t.children, "masks");
    let mut used = std::collections::HashSet::new();
    let theirs = |m: &PrimTree| match value(m, super::super::MASK_ID) {
        Some(Value::Int(id)) => u32::try_from(*id).ok().filter(|id| *id != 0),
        _ => None,
    };
    let held: Vec<_> = masks
        .iter()
        .map(|m| theirs(m).filter(|id| used.insert(*id)))
        .collect();
    let mut next = 0;
    let own = |held: Option<u32>| {
        held.unwrap_or_else(|| {
            next += 1;
            while !used.insert(next) {
                next += 1;
            }
            next
        })
    };
    held.into_iter().map(own).collect()
}

/// An effect's custom data (`aRbp`) as AE keeps it, from BAE's value:
/// Hue/Saturation's Channel Range is AE's 45 integers; Levels' and Curves'
/// settings are laid out again as AE's (`levels_data`, `curves_data`); a
/// plug-in's data is kept as it was. Mesh Warp's is AE's by now
/// (`mesh_warp::as_ae_keeps`).
pub(super) fn custom_data(param: &str, v: &Value) -> Result<Vec<u8>> {
    let data = match (param, v) {
        ("ADBE HUE SATURATION-0003", Value::FloatList(n)) if n.len() == 45 => Some(
            n.iter()
                .flat_map(|x| (x.round() as i32).to_be_bytes())
                .collect(),
        ),
        ("ADBE Easy Levels2-0002" | "ADBE Easy Levels-0002", Value::FloatList(n)) => levels_data(n),
        ("ADBE CurvesCustom-0001", Value::FloatList(n)) => curves_data(n),
        (_, Value::FloatList(n)) if param.starts_with(lumetri::EFFECT) => {
            lumetri::curve_data(param, n)
        }
        // As BAE 0.2.0 kept a palette.
        ("APC Colorama-0012", Value::Bytes(b)) if b.first() == Some(&b'[') => colorama_data(b),
        (liquify::PARAM, Value::FloatList(n)) => liquify::data(n),
        ("ADBE MESH WARP-0004", Value::Bytes(b)) => mesh_warp::is_aes(b).then(|| b.to_vec()),
        ("Cryptomatte-0001" | "EXtractoR-0013", v) => exr_effects::encode(param, v),
        (_, Value::Bytes(b)) => Some(b.to_vec()),
        _ => None,
    };
    data.ok_or_else(|| format_error(format!("effect data {param}")))
}

/// The data AE writes after a parameter's definition in the effect's
/// parameter list (`parT`): Levels' and Curves' defaults.
pub(super) fn custom_default(param: &str) -> Option<Vec<u8>> {
    match param {
        "ADBE Easy Levels2-0002" | "ADBE Easy Levels-0002" => {
            levels_data(&[0., 1., 1., 0., 1.].repeat(5))
        }
        "ADBE CurvesCustom-0001" => curves_data(&[]),
        _ => None,
    }
}

/// Colorama's Output Cycle from the JSON BAE 0.2.0 kept it as, a list of
/// `[phase, r, g, b, a]` (0 to 1): AE has room for 64 stops, each a phase
/// (65536 a turn) and the colour's bytes (ARGB), then how many there are and
/// which one is selected.
fn colorama_data(json: &[u8]) -> Option<Vec<u8>> {
    const STOPS: usize = 64;
    let mut stops: Vec<[f64; 5]> = bae_model::read_json(json).ok()?;
    stops.truncate(STOPS);
    let mut out = Vec::with_capacity(8 * STOPS + 8);
    for [phase, r, g, b, a] in &stops {
        let phase = (phase * 65536.).round().clamp(0., 65535.) as u32;
        out.extend(phase.to_be_bytes());
        out.extend([a, r, g, b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
    }
    out.resize(8 * STOPS, 0);
    out.extend((stops.len() as u32).to_be_bytes());
    out.extend([0; 4]);
    Some(out)
}

/// Levels' data (`super::super::levels`): AE's header, then per channel
/// (RGB, red, green, blue, alpha) input black, input white, gamma, output
/// black and output white as BAE keeps them (25 numbers).
fn levels_data(n: &[f64]) -> Option<Vec<u8>> {
    if n.len() != 25 {
        return None;
    }
    let mut out = vec![0, 0x0f, 0x10, 0xa7, 0, 0, 0, 1];
    out.extend(n.iter().flat_map(|v| (*v as f32).to_be_bytes()));
    Some(out)
}

/// Curves' data (`super::super::curve_points`) from BAE's (channel, x, y)
/// points (0–1; straight channels left out), or from the levels the
/// pencil drew (channel + 5, level, value): a header (its last byte 1 for
/// points, 0 for the pencil), each channel's curve as 256 levels (RGB, red,
/// green, blue, alpha), then each channel's points as 0–255 (up to 16),
/// their count and the selected one (none).
fn curves_data(n: &[f64]) -> Option<Vec<u8>> {
    let triples = n.as_chunks::<3>();
    if !triples.1.is_empty() {
        return None;
    }
    let pencil = triples.0.iter().any(|t| t[0] >= 5.);
    let straight = || vec![[0., 0.], [1., 1.]];
    let mut points: [Vec<[f64; 2]>; 5] = Default::default();
    let mut tables = [[0u8; 256]; 5];
    let level = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
    if pencil {
        for &[ch, x, y] in triples.0 {
            let ch = (ch as usize).checked_sub(5).filter(|c| *c < 5)?;
            tables[ch][usize::from(level(x))] = level(y);
        }
        points = std::array::from_fn(|_| straight());
    } else {
        for &[ch, x, y] in triples.0 {
            points.get_mut(ch as usize)?.push([x, y]);
        }
        for (ch, p) in points.iter_mut().enumerate() {
            if p.is_empty() {
                *p = straight();
            }
            p.cold_sort_by(|a, b| a[0].total_cmp(&b[0]));
            p.dedup_by(|a, b| a[0] == b[0]);
            if !(2..=16).contains(&p.len()) {
                return None;
            }
            for (i, v) in curve(p).into_iter().enumerate() {
                tables[ch][i] = level(v);
            }
        }
    }
    let mut out = vec![0, 1, 0, u8::from(!pencil)];
    for t in &tables {
        out.extend(t);
    }
    for p in &points {
        let mut record = [0; 72];
        for (i, [x, y]) in p.iter().enumerate() {
            let at = 4 * i;
            put(&mut record, at, u16::from(level(*x)).to_be_bytes());
            put(&mut record, at + 2, u16::from(level(*y)).to_be_bytes());
        }
        word(&mut record, 64, p.len() as u32);
        word(&mut record, 68, u32::MAX);
        out.extend(record);
    }
    Some(out)
}

/// A curve through sorted `points` at 256 levels, as AE computes it (and
/// BAE draws it, `bae_effects`' Curves): a natural cubic spline, flat
/// outside the points. Matches the levels AE keeps exactly.
fn curve(points: &[[f64; 2]]) -> [f64; 256] {
    let n = points.len();
    let mut second = vec![0.; n];
    let mut rhs = vec![0.; n];
    for i in 1..n - 1 {
        let [x, y] = points[i];
        let [x0, y0] = points[i - 1];
        let [x1, y1] = points[i + 1];
        let t = (x - x0) / (x1 - x0);
        let den = t * second[i - 1] + 2.;
        second[i] = (t - 1.) / den;
        rhs[i] =
            (6. * ((y1 - y) / (x1 - x) - (y - y0) / (x - x0)) / (x1 - x0) - t * rhs[i - 1]) / den;
    }
    for i in (0..n - 1).rev() {
        second[i] = second[i] * second[i + 1] + rhs[i];
    }
    let mut i = 0;
    std::array::from_fn(|k| {
        let x = k as f64 / 255.;
        while i + 1 < n && x >= points[i + 1][0] {
            i += 1;
        }
        let [x0, y0] = points[i];
        if i + 1 == n || x <= x0 {
            return y0;
        }
        let [x1, y1] = points[i + 1];
        let dx = x1 - x0;
        let b = (x - x0) / dx;
        let a = 1. - b;
        a * y0
            + b * y1
            + ((a * a * a - a) * second[i] + (b * b * b - b) * second[i + 1]) * dx * dx / 6.
    })
}

/// Whether the property `key` of `t` has Constrain Proportions off.
pub(super) fn unlinked(t: &PrimTree, key: &str) -> bool {
    flag(t, &format!("{key}{}", super::super::UNLINKED), false)
}

impl Chunks {
    /// Turns Constrain Proportions off on the property written from `start`
    /// (its `tdmn`, then its `tdbs` whose `tdsb` comes first): bit 13.
    pub(super) fn unlink(&mut self, start: usize) {
        let at = start + 48 + 12;
        debug_assert_eq!(&self.0[start..start + 4], b"tdmn");
        debug_assert_eq!(&self.0[start + 56..start + 60], b"tdbs");
        debug_assert_eq!(&self.0[at..at + 4], b"tdsb");
        self.0[at + 10] |= 0x20;
    }

    /// A layer or mask parameter: `tag` (`tdpi` a layer's id, `tdli` a
    /// mask's) after a static stream, as AE writes them.
    pub(super) fn reference(&mut self, mn: &str, timing: Timing, tag: &[u8; 4], id: u32) {
        self.reference_at(mn, timing, tag, id, 0);
    }

    /// [`Self::reference`]; `stage`: how much of the layer is read (`tdps`).
    pub(super) fn reference_at(
        &mut self,
        mn: &str,
        timing: Timing,
        tag: &[u8; 4],
        id: u32,
        stage: i32,
    ) {
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 1;
        info[9] = 1;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        info[59] = 4;
        info[60] = 4;
        info[72] = 0x80;
        prop.leaf(b"tdb4", &info);
        prop.leaf(b"cdat", &[0; 40]);
        prop.number(tag, id);
        if tag == b"tdpi" {
            prop.number(b"tdps", stage as u32);
        }
        self.match_name(mn);
        self.list(b"tdbs", prop);
    }

    /// A custom data parameter: a static stream, then its data (`aRbs`).
    /// Keyed, the keys go as a path's (`split_keys`, counting down from 1)
    /// and each key's data after them, in the keys' order.
    pub(super) fn custom(&mut self, mn: &str, a: &AttrSpec, timing: Timing) -> Result<()> {
        let keys = timing.in_layer_order(&a.keyframes);
        let keyed = !keys.is_empty();
        let mut data_list = Self::default();
        if keyed {
            for (_, k) in &keys {
                data_list.leaf(b"aRbp", &custom_data(mn, &k.value)?);
            }
        } else {
            let value = a.value.as_ref().unwrap_or(&Value::Bool(false));
            data_list.leaf(b"aRbp", &custom_data(mn, value)?);
        }
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 6 | u8::from(!keyed);
        info[7] = 1;
        info[9] = 6;
        info[11] = 7;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for at in [24, 32, 40, 48] {
            double(&mut info, at, 1.);
        }
        info[57] = 1;
        info[59] = 8;
        info[68] = u8::from(keyed);
        info[79] = u8::from(!keyed);
        prop.leaf(b"tdb4", &info);
        let prop = if keyed {
            Self::split_keys(prop, timing, &keys, 1.)?
        } else {
            prop.number(b"cdat", 0);
            prop
        };
        self.match_name(mn);
        self.list(b"tdbs", prop);
        self.list(b"aRbs", data_list);
        Ok(())
    }

    pub(super) fn named(t: &PrimTree) -> Self {
        let mut group = Self::group(name(t));
        if !flag(t, "enabled", true) {
            group.0[11] = 0;
        }
        group
    }
    pub(super) fn subgroup(&mut self, mn: &str, g: Self) {
        self.match_name(mn);
        self.list(b"tdgp", g.end());
    }
    // AE keeps the separate value list in the same order as these keys.
    // Markers and source text: keys of 16 bytes (time, then hold).
    pub(super) fn split(timing: Timing, times: &[u32], aspect: Option<f64>) -> Self {
        let mut prop = Self::split_info(timing, !times.is_empty(), aspect);
        if times.is_empty() {
            prop.number(b"cdat", 0);
        } else {
            let mut keys = vec![0; times.len() * 16];
            for (&tick, k) in times.iter().zip(keys.as_chunks_mut::<16>().0) {
                word(k, 0, tick);
                k[4] = 3;
                k[5] = 3;
            }
            prop.records(16, 4, &keys);
        }
        prop
    }
    /// The stream of the source that is shown in place of a layer's own: none is.
    /// `base`: the ticks in a second of the layer's.
    pub(in crate::aep) fn no_source(base: u32) -> Self {
        let timing = Timing {
            base,
            start: 0.,
            stretch: 100.,
            preset: false,
        };
        let mut stream = Self::split(timing, &[], None);
        // As AE 26.2.1 has it (`tdsb`).
        stream.0[11] = 3;
        stream
    }
    /// A path's keys (their values are the `omks` shapes): 64 bytes each,
    /// laid out as one-dimensional keys 8 bytes further on, as AE writes
    /// them. AE never finishes reading 16-byte path keys (#1087).
    fn path_keys(timing: Timing, keys: &[(Time, &Keyframe)], aspect: f64) -> Result<Self> {
        Self::split_keys(
            Self::split_info(timing, true, Some(aspect)),
            timing,
            keys,
            2.,
        )
    }
    /// The 64-byte keys of a property whose values are kept apart (paths,
    /// gradient colors), after its `prop` header.
    /// `top`: what the first key holds in the value's place (2 for paths and
    /// gradient colors, 1 for effect data).
    fn split_keys(
        mut prop: Self,
        timing: Timing,
        keys: &[(Time, &Keyframe)],
        top: f64,
    ) -> Result<Self> {
        let n = keys.len();
        let mut data = vec![0; n * 64];
        for (i, ((time, k), r)) in keys.iter().zip(data.as_chunks_mut::<64>().0).enumerate() {
            word(r, 0, timing.local(time.as_seconds())?);
            r[4] = property::interpolation(k.interp_in);
            r[5] = property::interpolation(k.interp_out);
            let flags = 1
                | u16::from(k.flags.temporal_continuous) << 3
                | u16::from(k.flags.temporal_auto_bezier) << 4
                | u16::from(k.flags.roving) << 5
                | u16::from(k.label) << 6;
            put(r, 6, flags.to_be_bytes());
            // AE counts the keys down from `top` to 0 in the value's place.
            double(
                r,
                16,
                if n > 1 {
                    top * (n - 1 - i) as f64 / (n - 1) as f64
                } else {
                    0.
                },
            );
            for (at, e) in [(24, k.ease_in.first()), (40, k.ease_out.first())] {
                if let Some(e) = e {
                    double(r, at, e.speed);
                    double(r, at + 8, e.influence / 100.);
                }
            }
        }
        prop.records(64, 4, &data);
        Ok(prop)
    }
    fn split_info(timing: Timing, keyed: bool, aspect: Option<f64>) -> Self {
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = u8::from(!keyed);
        info[9] = 1;
        info[11] = 4;
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for offset in [24, 32, 40, 48] {
            double(&mut info, offset, 1.);
        }
        info[57] = 1;
        info[59] = 8;
        info[68] = u8::from(keyed);
        if let Some(ar) = aspect {
            info[5] |= 6;
            info[7] = 1;
            info[9] = 2;
            info[11] = 7;
            info[79] = u8::from(!keyed);
            double(&mut info, 24, ar);
        }
        prop.leaf(b"tdb4", &info);
        prop
    }
    /// Gradient colors (`GCst`): their keys' timing in the `tdbs` (as a
    /// path's), and each key's stops (or the static ones) as AE's XML in
    /// `GCky`; `stops`: how many color and opacity stops the values hold
    /// (`bae_model::gradient`).
    fn gradient_colors(
        &mut self,
        a: &AttrSpec,
        timing: Timing,
        stops: (usize, usize),
    ) -> Result<()> {
        let parse = |list: &[f64]| GradientColors::parse(list, stops.0, stops.1);
        self.gradient(GRAD_COLORS, a, timing, parse)
    }
    /// The gradient of a layer style (its property `mn`), as a shape's.
    pub(super) fn style_gradient(&mut self, mn: &str, a: &AttrSpec, timing: Timing) -> Result<()> {
        self.gradient(mn, a, timing, GradientColors::from_style)
    }
    fn gradient(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        parse: impl Fn(&[f64]) -> GradientColors,
    ) -> Result<()> {
        let parse = |v: &Value| match v {
            Value::FloatList(list) => Ok(parse(list)),
            _ => Err(format_error("expected gradient colors")),
        };
        let mut table = Self::default();
        let keys = timing.in_layer_order(&a.keyframes);
        let tdbs = if keys.is_empty() {
            let Some(value) = a.value.as_ref() else {
                return Ok(());
            };
            table.text(&gradient_xml(&parse(value)?));
            let mut prop = Self::gradient_info(timing, false);
            prop.number(b"cdat", 0);
            prop
        } else {
            for (_, k) in &keys {
                table.text(&gradient_xml(&parse(&k.value)?));
            }
            Self::split_keys(Self::gradient_info(timing, true), timing, &keys, 2.)?
        };
        let mut stream = Self::default();
        stream.list(b"tdbs", tdbs);
        stream.list(b"GCky", table);
        self.match_name(mn);
        self.list(b"GCst", stream);
        Ok(())
    }
    fn gradient_info(timing: Timing, keyed: bool) -> Self {
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 6 | u8::from(!keyed);
        info[8..12].fill(255);
        word(&mut info, 12, timing.base);
        double(&mut info, 16, 0.0001);
        for offset in [24, 32, 40, 48] {
            double(&mut info, offset, 1.);
        }
        info[57] = 1;
        info[59] = 8;
        info[68] = u8::from(keyed);
        info[79] = u8::from(!keyed);
        prop.leaf(b"tdb4", &info);
        prop
    }

    pub(super) fn markers(&mut self, t: &PrimTree, timing: Timing) -> Result<()> {
        let markers = children(&t.children, "markers");
        if markers.is_empty() {
            return Ok(());
        }
        // In layer-time order, as AE keeps them (reversed on a reversed
        // layer).
        let mut markers = markers
            .iter()
            .map(|m| Ok((timing.local(time(m, "time", 0.))?, m)))
            .collect::<Result<Vec<_>>>()?;
        markers.cold_sort_by_key(|&(ticks, _)| ticks as i32);
        let mut keys = Self::default();
        let mut times = vec![];
        for (ticks, m) in markers {
            times.push(ticks);
            let mut r = Self::default();
            let mut hd = [0; 20];
            hd[3] = 4
                // Not an event cue point unless it says so (the reader sets
                // the attribute for event cue points only).
                | u8::from(!flag(m, "ae:eventCuePoint", false))
                | (u8::from(flag(m, "protected_region", false)) << 1);
            let params: Vec<_> = m
                .spec
                .attrs
                .keys()
                .filter_map(|k| {
                    Some((
                        names::decode_segment(k.strip_prefix("ae:param:")?)?,
                        string(m, k)?,
                    ))
                })
                .collect();
            word(&mut hd, 4, params.len() as u32);
            timing.pair(&mut hd, 8, timing.ticks(time(m, "duration", 0.))?);
            hd[16] = label(m, 0.);
            r.leaf(b"NmHd", &hd);
            for k in [
                "comment",
                "chapter",
                "url",
                "frame_target",
                "cue_point_name",
            ] {
                r.text(string(m, k).unwrap_or(""));
            }
            for (k, v) in params {
                r.text(&k.match_name);
                r.text(v);
            }
            keys.list(b"Nmrd", r);
        }
        let mut stream = Self::default();
        stream.list(b"tdbs", Self::split(timing, &times, None));
        stream.list(b"mrky", keys);
        self.match_name("ADBE Marker");
        self.list(b"mrst", stream);
        Ok(())
    }

    /// A path stream, RotoBezier or not (`roto`).
    fn path(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 2],
        roto: Roto,
    ) -> Result<()> {
        self.path_of(mn, a, timing, units, roto, None)
    }
    /// The path of paint stroke `t`: with how it was drawn.
    pub(super) fn stroke_path(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 2],
        t: &PrimTree,
    ) -> Result<()> {
        self.path_of(mn, a, timing, units, Roto::Off, Some(t))
    }
    fn path_of(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 2],
        roto: Roto,
        stroke: Option<&PrimTree>,
    ) -> Result<()> {
        let mut shapes = Self::default();
        let aspect = units[0] / units[1];
        let place = if timing.preset {
            Place::Pixels(preset_origin(mn, units, stroke))
        } else {
            Place::Box(units)
        };
        let keys = timing.in_layer_order(&a.keyframes);
        let mut tdbs = if keys.is_empty() {
            shapes.list(b"shap", shape(a.value.as_ref(), place, roto, stroke)?);
            Self::split(timing, &[], Some(aspect))
        } else {
            for (_, k) in &keys {
                shapes.list(b"shap", shape(Some(&k.value), place, roto, stroke)?);
            }
            Self::path_keys(timing, &keys, aspect)?
        };
        // RotoBezier: the stream's `tdsb` bit 24.
        if roto != Roto::Off {
            debug_assert_eq!(&tdbs.0[..4], b"tdsb");
            tdbs.0[8] |= 1;
        }
        tdbs.expression(a);
        let mut stream = Self::default();
        stream.list(b"tdbs", tdbs);
        stream.list(b"omks", shapes);
        self.match_name(mn);
        self.list(b"om-s", stream);
        Ok(())
    }
    pub(super) fn masks(&mut self, t: &PrimTree, timing: Timing, units: [f64; 2]) -> Result<()> {
        let masks = children(&t.children, "masks");
        if masks.is_empty() {
            return Ok(());
        }
        let mut group = Self::group("-_0_/-");
        for (m, id) in masks.iter().zip(mask_ids(t)) {
            let mut mk = [0; 48];
            mk[0] = flag(m, "inverted", false).into();
            mk[1] = flag(m, "locked", false).into();
            let choice = |attr, opts: &[&str], default| {
                opts.iter()
                    .position(|k| Some(*k) == string(m, attr))
                    .unwrap_or(default) as u8
            };
            mk[2] = choice("ae:maskMotionBlur", MASK_MOTION_BLUR, 0);
            mk[3] = choice("ae:maskFeatherFalloff", MASK_FALLOFF, 0);
            mk[7] = choice("mode", MASK_MODES, 1);
            word(&mut mk, 8, id);
            if let Some(Value::Color(c)) = value(m, "color") {
                for j in 0..3 {
                    mk[45 + j] = (c[j] * 255.).round() as u8;
                }
            }
            group.match_name("ADBE Mask Atom");
            group.leaf(b"mkif", &mk);
            let mut props = Self::named(m);
            for mn in [
                "ADBE Mask Shape",
                "ADBE Mask Feather",
                "ADBE Mask Opacity",
                "ADBE Mask Offset",
            ] {
                if let Some(a) = m.spec.attrs.get(&names::encode_names(&[mn])) {
                    if mn == "ADBE Mask Shape" {
                        let roto = flag(m, "ae:rotoBezier", false);
                        let roto = if roto { Roto::Mask } else { Roto::Off };
                        props.path(mn, a, timing, units, roto)?;
                    } else {
                        props.property(
                            mn,
                            a,
                            timing,
                            if mn == "ADBE Mask Opacity" {
                                [100.; 3]
                            } else {
                                [1.; 3]
                            },
                        )?;
                    }
                }
            }
            group.list(b"tdgp", props.end());
        }
        self.subgroup("ADBE Mask Parade", group);
        Ok(())
    }

    /// The motion trackers of layer `t` (its id: `layer`). `target` finds
    /// what a tracker's motion goes to: a layer's id, and the number of an
    /// effect of it.
    pub(super) fn trackers(
        &mut self,
        t: &PrimTree,
        timing: Timing,
        layer: u32,
        target: &dyn Fn(&str) -> Option<trackers::Target>,
    ) -> Result<()> {
        let trackers = children(&t.children, trackers::FOLDER);
        if trackers.is_empty() {
            return Ok(());
        }
        let mut group = Self::group("-_0_/-");
        for t in trackers {
            let to = reference(t, "target").and_then(target);
            let param = string(t, "target_property").and_then(bae_model::effect::param_id);
            let to = to.map(|(layer, effect)| (layer, effect.zip(param)));
            let (info, to, options) = trackers::settings(t, layer, to);
            group.match_name("ADBE MTracker");
            group.leaf(b"tver", &[0, 3, 0, 0]);
            group.leaf(b"mtif", &info);
            group.leaf(b"mtpr", &to);
            group.number(b"tpds", options.len() as u32);
            group.leaf(b"mtpd", &options);
            let mut points = Self::named(t);
            for p in trackers::points(t) {
                let mut props = Self::named(&p);
                for (mn, _) in trackers::POINT {
                    if let Some(a) = p.spec.attrs.get(&names::encode_names(&[mn])) {
                        props.property(mn, a, timing, [1.; 3])?;
                    }
                }
                points.subgroup("ADBE MTracker Pt", props);
            }
            group.list(b"tdgp", points.end());
        }
        self.subgroup("ADBE MTrackers", group);
        Ok(())
    }

    pub(super) fn vectors(&mut self, t: &PrimTree, timing: Timing, root: bool) -> Result<()> {
        let mut group = Self::group("-_0_/-");
        group.0[10] = 4;
        for item in children(&t.children, "contents") {
            let mn = string(item, "match_name")
                .ok_or_else(|| format_error("missing shape match name"))?;
            let mut props = Self::named(item);
            if !item.children.is_empty() {
                props.vectors(item, timing, false)?;
            }
            props.attributes(item, timing, &[])?;
            group.subgroup(mn, props);
        }
        self.subgroup(
            if root {
                "ADBE Root Vectors Group"
            } else {
                "ADBE Vectors Group"
            },
            group,
        );
        Ok(())
    }

    /// A mesh layer's Material Assignment: its one material, without a
    /// texture (`mtov`), under the name AE gives it.
    pub(super) fn materials(&mut self, t: &PrimTree, timing: Timing) -> Result<()> {
        let mut material = Self::group("Material");
        material.attributes(t, timing, &[mesh::MATERIALS, mesh::MATERIAL])?;
        let mut all = Self::group("-_0_/-");
        all.match_name(mesh::MATERIAL);
        all.leaf(b"mtov", &[255, 255, 255, 255, 0, 0, 0, 0]);
        all.text("Material");
        all.list(b"tdgp", material.end());
        self.subgroup(mesh::MATERIALS, all);
        Ok(())
    }

    pub(super) fn attributes(
        &mut self,
        t: &PrimTree,
        timing: Timing,
        prefix: &[&str],
    ) -> Result<()> {
        let mut groups = std::collections::BTreeSet::new();
        let mut attrs: Vec<_> = t.spec.attrs.iter().collect();
        // A stroke's dashes in the order AE adds them (Dash, Gap, Dash 2 …).
        if prefix == [DASHES] {
            attrs.cold_sort_by_key(|(k, _)| {
                let path = names::decode(k).unwrap_or_default();
                let mn = path.last().map_or("", |s| s.match_name.as_str());
                DASH_ORDER.iter().position(|d| mn.ends_with(d))
            });
        }
        for (k, a) in attrs {
            let Some(path) = names::decode(k) else {
                continue;
            };
            let Some(segment) = path.get(prefix.len()) else {
                continue;
            };
            if !prefix.iter().zip(&path).all(|(s, x)| *s == x.match_name) {
                continue;
            }
            let mn = segment.match_name.as_str();
            // A text path is a mask reference, written by `text_path`.
            if !mn.starts_with("ADBE") || mn == "ADBE Text Path" {
                continue;
            }
            if path.len() > prefix.len() + 1 {
                groups.insert(segment.match_name.clone());
            } else if mn == "ADBE Vector Shape" {
                let roto = flag(t, "ae:rotoBezier", false);
                let roto = if roto { Roto::ShapePath } else { Roto::Off };
                self.path(mn, a, timing, [1., 1.], roto)?;
            } else if mn == GRAD_COLORS {
                let count = |k| number(t, k, 0.) as usize;
                self.gradient_colors(a, timing, (count(GRAD_STOPS), count(GRAD_OPACITY_STOPS)))?;
            } else {
                // One of a menu's items AE's does not have (a shape group's
                // Stencil Luma): AE's own.
                let mut values = a.value.iter().chain(a.keyframes.values().map(|k| &k.value));
                if values.any(|v| matches!(v, Value::Enum(_) | Value::String(_))) {
                    continue;
                }
                let start = self.0.len();
                self.property(mn, a, timing, [1.; 3])?;
                if unlinked(t, k) {
                    self.unlink(start);
                }
            }
        }
        for mn in groups {
            let mut sub = Self::group("-_0_/-");
            let mut next = prefix.to_vec();
            next.push(&mn);
            sub.attributes(t, timing, &next)?;
            self.subgroup(&mn, sub);
        }
        Ok(())
    }
}

/// Whether a path is RotoBezier, and how AE (26.2.1) writes one: a mask's
/// with a tension of 1 for each vertex, a shape path's (switched on with
/// Layer › Mask and Shape Path › RotoBezier) with none. Either way the
/// tangents in the file are AE's to work out from the vertices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Roto {
    Off,
    Mask,
    ShapePath,
}

/// How the points of a path are written.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// In a project: their places in the box around them (0 to 1), and the box
    /// as a share of this size.
    Box([f64; 2]),
    /// In a preset: pixels from this place, and so is the box. AE 26.2.1 does
    /// not take the other ("cannot change the value, a relative shape") and
    /// leaves out what comes after it.
    Pixels([f64; 2]),
}

/// Where a preset's points of the path `mn` are counted from, on a layer of
/// `size`: a shape's from its own origin, a mask's from the middle of the
/// layer, a paint `stroke`'s from there too, with where it is moved to.
fn preset_origin(mn: &str, size: [f64; 2], stroke: Option<&PrimTree>) -> [f64; 2] {
    if mn == "ADBE Vector Shape" {
        return [0.; 2];
    }
    let moved = |name: &str| {
        let key = names::encode_names(&["ADBE Paint Transform", name]);
        let spec = stroke.and_then(|t| t.spec.attrs.get(&key))?;
        let first = spec.keyframes.values().next().map(|k| &k.value);
        match first.or(spec.value.as_ref())? {
            Value::Vec2([x, y]) | Value::Vec3([x, y, _]) => Some([*x, *y]),
            _ => None,
        }
    };
    let [anchor, position] =
        ["ADBE Paint Anchor Point", "ADBE Paint Position"].map(|p| moved(p).unwrap_or_default());
    [0, 1].map(|i| size[i] / 2. + anchor[i] - position[i])
}

/// One path value; a RotoBezier mask path also gets its vertices' tensions
/// (AE writes 1 for each, then works the tangents out from them), a paint
/// `stroke`'s how it was drawn, a mask its variable-width feather. A path
/// without vertices (a shape group's or a mask's nobody has drawn yet) is an
/// empty list in a box of 0 to 1.
fn shape(v: Option<&Value>, place: Place, roto: Roto, stroke: Option<&PrimTree>) -> Result<Chunks> {
    let empty = bae_model::BezierPath::default();
    let p = match v {
        Some(Value::Bezier(p)) => &**p,
        None => &empty,
        _ => return Err(format_error("expected Bezier path")),
    };
    let n = p.vertices.len();
    let mut points = Vec::with_capacity(n * 3);
    let add = |x: [f64; 2], d: Option<&[f64; 2]>| d.map_or(x, |d| [x[0] + d[0], x[1] + d[1]]);
    for (i, &v) in p.vertices.iter().enumerate() {
        let j = (i + 1) % n;
        points.extend([
            v,
            add(v, p.out_tangents.get(i)),
            add(p.vertices[j], p.in_tangents.get(j)),
        ]);
    }
    let mut header = [0; 24];
    let open = if p.closed { 0 } else { 8 };
    let boxed = u8::from(matches!(place, Place::Box(_)));
    put(&mut header, 0, [0xb3, 0xde, 2, open | boxed]);
    header[20] = 1;
    if n == 0 {
        put(&mut header, 12, 1f32.to_be_bytes());
        put(&mut header, 16, 1f32.to_be_bytes());
    }
    for i in (0..2).take_while(|_| n > 0) {
        let lo = points.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min);
        let hi = points
            .iter()
            .map(|p| p[i])
            .fold(f64::NEG_INFINITY, f64::max);
        let edge = |at: f64| match place {
            Place::Box(size) => at / size[i],
            Place::Pixels(from) => at - from[i],
        };
        put(&mut header, 4 + 4 * i, (edge(lo) as f32).to_be_bytes());
        put(&mut header, 12 + 4 * i, (edge(hi) as f32).to_be_bytes());
        for pt in &mut points {
            pt[i] = match place {
                Place::Pixels(_) => edge(pt[i]),
                Place::Box(_) if hi == lo => 0.,
                Place::Box(_) => (pt[i] - lo) / (hi - lo),
            };
        }
    }
    let mut data = Vec::new();
    for v in points.into_iter().flatten() {
        data.extend((v as f32).to_be_bytes());
    }
    let mut shape = Chunks::default();
    shape.leaf(b"shph", &header);
    shape.records(8, 4, &data);
    if let Some(t) = stroke {
        shape.list(b"pnts", super::paint::drawing(t, p));
    }
    let tensions: Vec<u8> = if roto == Roto::Mask {
        (0..n).flat_map(|_| 1f32.to_be_bytes()).collect()
    } else {
        vec![]
    };
    shape.leaf(b"omtn", &tensions);
    if !p.feather.is_empty() {
        shape.leaf(b"fth5", &feather_points(&p.feather));
    }
    Ok(shape)
}

/// A mask's variable-width feather points, 32 bytes each ([`crate::aep`]
/// reads them back). An inner point's radius is negative.
fn feather_points(points: &[bae_model::FeatherPoint]) -> Vec<u8> {
    let mut data = Vec::with_capacity(points.len() * 32);
    for f in points {
        let radius = if f.inner || f.radius < 0.0 {
            // What AE keeps for an inner point of radius 0.
            -f.radius.abs().max(1e-8)
        } else {
            f.radius
        };
        data.extend(f.segment.to_le_bytes());
        data.extend((if f.hold { 2u32 } else { 0 }).to_le_bytes());
        data.extend(f.t.to_be_bytes());
        data.extend(radius.to_be_bytes());
        data.extend((f.corner_angle as f32).to_be_bytes());
        data.extend((f.tension as f32).to_be_bytes());
    }
    data
}

/// One gradient as AE's XML: each stop with its midpoint (the gap after
/// it; 50 % on the last), color stops `[position, midpoint, r, g, b, 1]`,
/// opacity stops `[position, midpoint, alpha]`.
fn gradient_xml(g: &GradientColors) -> String {
    fn floats(values: &[f64]) -> String {
        let mut out = String::from("<array>\n<array.type><float/></array.type>\n");
        for v in values {
            out.push_str(&format!("<float>{}</float>\n", *v as f32));
        }
        out.push_str("</array>\n");
        out
    }
    fn list(name: &str, key: &str, stops: &[Vec<f64>]) -> String {
        let mut out = format!(
            "<prop.pair>\n<key>{name}</key>\n<prop.list>\n<prop.pair>\n<key>Stops List</key>\n<prop.list>\n"
        );
        for (i, stop) in stops.iter().enumerate() {
            out.push_str(&format!(
                "<prop.pair>\n<key>Stop-{i}</key>\n<prop.list>\n<prop.pair>\n<key>{key}</key>\n{}</prop.pair>\n</prop.list>\n</prop.pair>\n",
                floats(stop)
            ));
        }
        out.push_str(&format!(
            "</prop.list>\n</prop.pair>\n<prop.pair>\n<key>Stops Size</key>\n<int type='unsigned' size='32'>{}</int>\n</prop.pair>\n</prop.list>\n</prop.pair>\n",
            stops.len()
        ));
        out
    }
    let mid = |mids: &[f64], i: usize| mids.get(i).copied().unwrap_or(0.5);
    let alphas: Vec<Vec<f64>> = g
        .alphas
        .iter()
        .enumerate()
        .map(|(i, (p, a))| vec![*p, mid(&g.alpha_mids, i), *a])
        .collect();
    let colors: Vec<Vec<f64>> = g
        .colors
        .iter()
        .enumerate()
        .map(|(i, (p, c))| vec![*p, mid(&g.color_mids, i), c[0], c[1], c[2], 1.])
        .collect();
    format!(
        "<?xml version='1.0'?>\n<prop.map version='4'>\n<prop.list>\n<prop.pair>\n<key>Gradient Color Data</key>\n<prop.list>\n{}{}</prop.list>\n</prop.pair>\n<prop.pair>\n<key>Gradient Colors</key>\n<string>1.0</string>\n</prop.pair>\n</prop.list>\n</prop.map>\n",
        list("Alpha Stops", "Stops Alpha", &alphas),
        list("Color Stops", "Stops Color", &colors)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_data_reads_back_as_its_numbers() {
        let n: Vec<f64> = (0..25).map(|i| f64::from(i) / 32.).collect();
        let data = levels_data(&n).unwrap();
        assert_eq!(data.len(), 108);
        let read = super::super::super::levels(&data).unwrap();
        assert_eq!(read.concat(), n);
        assert_eq!(levels_data(&n[..20]), None);
    }

    /// A palette BAE 0.2.0 kept as JSON is written as AE's data; AE's own as it
    /// is.
    #[test]
    fn a_palette_kept_as_json_is_written_as_ae_keeps_it() {
        let json = b"[[0.25,0.2,0.0,0.4,1.0],[0.5,1.0,1.0,0.0,0.5]]".to_vec();
        let data = custom_data("APC Colorama-0012", &Value::Bytes(json.into())).unwrap();
        assert_eq!(data.len(), 520);
        assert_eq!(data[..8], [0, 0, 0x40, 0, 0xff, 0x33, 0, 0x66]);
        assert_eq!(data[8..16], [0, 0, 0x80, 0, 0x80, 0xff, 0xff, 0]);
        assert_eq!(data[16..512], [0; 496]);
        assert_eq!(data[512..], [0, 0, 0, 2, 0, 0, 0, 0]);
        let own = Value::Bytes(data.clone().into());
        assert_eq!(custom_data("APC Colorama-0012", &own).unwrap(), data);
    }

    #[test]
    fn curves_data_reads_back_as_its_points() {
        let level = |v: u8| f64::from(v) / 255.;
        // RGB with four points (given out of order), blue with three; the
        // other channels straight.
        let n: Vec<f64> = [
            (0, 255, 255),
            (0, 0, 0),
            (0, 62, 18),
            (0, 193, 238),
            (3, 0, 40),
            (3, 128, 100),
            (3, 255, 200),
        ]
        .iter()
        .flat_map(|&(ch, x, y)| [f64::from(ch), level(x), level(y)])
        .collect();
        let data = curves_data(&n).unwrap();
        assert_eq!(data.len(), 1644);
        assert_eq!(data[..4], [0, 1, 0, 1]);
        let mut sorted = n.as_chunks::<3>().0.to_vec();
        sorted.sort_by(|a, b| (a[0], a[1]).partial_cmp(&(b[0], b[1])).unwrap());
        assert_eq!(
            super::super::super::curve_points(&data),
            Some(sorted.concat())
        );
        // A curve's levels go through its points; a straight one is the
        // identity.
        let rgb = &data[4..260];
        assert_eq!((rgb[0], rgb[62], rgb[193], rgb[255]), (0, 18, 238, 255));
        let red = &data[260..516];
        assert!(red.iter().enumerate().all(|(i, &v)| usize::from(v) == i));
        // No point selected; nothing past each channel's count.
        let record = &data[4 + 1280..4 + 1280 + 72];
        assert_eq!(record[64..], [0, 0, 0, 4, 0xff, 0xff, 0xff, 0xff]);
        assert!(record[16..64].iter().all(|&b| b == 0));
    }

    #[test]
    fn curves_drawn_with_the_pencil_read_back_as_drawn() {
        let n: Vec<f64> = (0..5)
            .flat_map(|ch| {
                (0..256).flat_map(move |i| {
                    let v = (i * (ch + 1)) % 256;
                    [f64::from(ch + 5), f64::from(i) / 255., f64::from(v) / 255.]
                })
            })
            .collect();
        let data = curves_data(&n).unwrap();
        assert_eq!(data[..4], [0, 1, 0, 0]);
        assert_eq!(super::super::super::curve_points(&data), Some(n));
    }

    #[test]
    fn curves_aes_editor_cannot_hold_are_not_written() {
        let point = |ch: f64, x: f64| [ch, x, x];
        let many: Vec<f64> = (0..17)
            .flat_map(|i| point(0., f64::from(i) / 16.))
            .collect();
        assert_eq!(curves_data(&many), None);
        assert_eq!(curves_data(&point(0., 0.5)), None);
        assert_eq!(curves_data(&[0., 0.5]), None);
        // A pencil level of a sixth channel.
        assert_eq!(curves_data(&point(10., 0.5)), None);
        assert!(custom_data("ADBE MESH WARP-0004", &Value::Bytes(vec![1].into())).is_err());
    }

    #[test]
    fn levels_and_curves_defaults_are_straight() {
        let levels = custom_default("ADBE Easy Levels2-0002").unwrap();
        let read = super::super::super::levels(&levels).unwrap();
        assert!(read.iter().all(|c| *c == [0., 1., 1., 0., 1.]));
        let curves = custom_default("ADBE CurvesCustom-0001").unwrap();
        assert_eq!(super::super::super::curve_points(&curves), Some(vec![]));
        assert_eq!(custom_default("ADBE HUE SATURATION-0003"), None);
    }
}
