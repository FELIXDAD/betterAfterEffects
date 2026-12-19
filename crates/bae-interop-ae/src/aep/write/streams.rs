//! AE property streams with data outside cdat (markers, paths and effect metadata).
use super::super::{MASK_FALLOFF, MASK_MODES, MASK_MOTION_BLUR};
use super::*;
use crate::export::{GRAD_COLORS, GRAD_OPACITY_STOPS, GRAD_STOPS};
use bae_model::gradient::GradientColors;
use bae_model::{Keyframe, Time};

/// The id of `t`'s mask at `path` (its place among the masks, as `masks`
/// writes them).
fn mask_id(t: &PrimTree, path: &str) -> Option<u32> {
    let name = path.rsplit('/').next()?;
    children(&t.children, "masks")
        .iter()
        .position(|m| m.name == name)
        .map(|i| i as u32 + 1)
}

/// An effect's custom data (`aRbp`) as AE keeps it, from BAE's value:
/// Hue/Saturation's Channel Range is AE's 45 integers; a plug-in's data is
/// kept as it was. Levels, Curves, Mesh Warp, Cryptomatte and EXtractoR
/// become BAE's own parameters when read; writing them back is not done.
pub(super) fn custom_data(param: &str, v: &Value) -> Result<Vec<u8>> {
    match (param, v) {
        ("ADBE HUE SATURATION-0003", Value::FloatList(n)) if n.len() == 45 => Ok(n
            .iter()
            .flat_map(|x| (x.round() as i32).to_be_bytes())
            .collect()),
        (
            "ADBE MESH WARP-0004"
            | "ADBE CurvesCustom-0001"
            | "ADBE Easy Levels2-0002"
            | "Cryptomatte-0001"
            | "EXtractoR-0013",
            _,
        ) => Err(format_error(format!("effect data {param}"))),
        (_, Value::Bytes(b)) => Ok(b.clone()),
        _ => Err(format_error(format!("effect data {param}"))),
    }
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
    fn reference(&mut self, mn: &str, timing: Timing, tag: &[u8; 4], id: u32) {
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
            prop.number(b"tdps", 0);
        }
        self.match_name(mn);
        self.list(b"tdbs", prop);
    }

    /// A custom data parameter: a static stream, then its data (`aRbs`).
    fn custom(&mut self, mn: &str, a: &AttrSpec, timing: Timing) -> Result<()> {
        if !a.keyframes.is_empty() {
            return Err(format_error(format!("keyed effect data {mn}")));
        }
        let data = custom_data(mn, a.value.as_ref().unwrap_or(&Value::Bool(false)))?;
        let mut prop = Self::group("-_0_/-");
        let mut info = [0; 124];
        put(&mut info, 0, [0xdb, 0x99, 0, 1]);
        info[5] = 7;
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
        info[79] = 1;
        prop.leaf(b"tdb4", &info);
        prop.number(b"cdat", 0);
        self.match_name(mn);
        self.list(b"tdbs", prop);
        let mut data_list = Self::default();
        data_list.leaf(b"aRbp", &data);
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
    /// A path's keys (their values are the `omks` shapes): 64 bytes each,
    /// laid out as one-dimensional keys 8 bytes further on, as AE writes
    /// them. AE never finishes reading 16-byte path keys (#1087).
    fn path_keys(timing: Timing, keys: &[(Time, &Keyframe)], aspect: f64) -> Result<Self> {
        Self::split_keys(Self::split_info(timing, true, Some(aspect)), timing, keys)
    }
    /// The 64-byte keys of a property whose values are kept apart (paths,
    /// gradient colors), after its `prop` header.
    fn split_keys(mut prop: Self, timing: Timing, keys: &[(Time, &Keyframe)]) -> Result<Self> {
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
            // AE counts the keys down from 2 to 0 in the value's place.
            double(
                r,
                16,
                if n > 1 {
                    2. * (n - 1 - i) as f64 / (n - 1) as f64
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
        let parse = |v: &Value| match v {
            Value::FloatList(list) => Ok(GradientColors::parse(list, stops.0, stops.1)),
            _ => Err(format_error("expected gradient colors")),
        };
        let mut table = Self::default();
        let keys = timing.in_layer_order(&a.keyframes);
        let tdbs = if keys.is_empty() {
            let value = a
                .value
                .as_ref()
                .ok_or_else(|| format_error("missing gradient colors"))?;
            table.text(&gradient_xml(&parse(value)?));
            let mut prop = Self::gradient_info(timing, false);
            prop.number(b"cdat", 0);
            prop
        } else {
            for (_, k) in &keys {
                table.text(&gradient_xml(&parse(&k.value)?));
            }
            Self::split_keys(Self::gradient_info(timing, true), timing, &keys)?
        };
        let mut stream = Self::default();
        stream.list(b"tdbs", tdbs);
        stream.list(b"GCky", table);
        self.match_name(GRAD_COLORS);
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
        markers.sort_by_key(|&(ticks, _)| ticks as i32);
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
            hd[16] = number(m, "label", 0.) as u8;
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

    /// A path stream; `roto` for a RotoBezier mask path.
    fn path(
        &mut self,
        mn: &str,
        a: &AttrSpec,
        timing: Timing,
        units: [f64; 2],
        roto: bool,
    ) -> Result<()> {
        let mut shapes = Self::default();
        let aspect = units[0] / units[1];
        let keys = timing.in_layer_order(&a.keyframes);
        let mut tdbs = if keys.is_empty() {
            shapes.list(b"shap", shape(a.value.as_ref(), units, roto)?);
            Self::split(timing, &[], Some(aspect))
        } else {
            for (_, k) in &keys {
                shapes.list(b"shap", shape(Some(&k.value), units, roto)?);
            }
            Self::path_keys(timing, &keys, aspect)?
        };
        // RotoBezier: the stream's `tdsb` bit 24.
        if roto {
            debug_assert_eq!(&tdbs.0[..4], b"tdsb");
            tdbs.0[8] |= 1;
        }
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
        for (i, m) in masks.iter().enumerate() {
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
            word(&mut mk, 8, i as u32 + 1);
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
                        props.path(mn, a, timing, units, flag(m, "ae:rotoBezier", false))?;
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

    pub(super) fn attributes(
        &mut self,
        t: &PrimTree,
        timing: Timing,
        prefix: &[&str],
    ) -> Result<()> {
        let mut groups = std::collections::BTreeSet::new();
        for (k, a) in &t.spec.attrs {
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
            if !mn.starts_with("ADBE ") || mn == "ADBE Text Path" {
                continue;
            }
            if path.len() > prefix.len() + 1 {
                groups.insert(segment.match_name.clone());
            } else if mn == "ADBE Vector Shape" {
                self.path(mn, a, timing, [1., 1.], false)?;
            } else if mn == GRAD_COLORS {
                let count = |k| number(t, k, 0.) as usize;
                self.gradient_colors(a, timing, (count(GRAD_STOPS), count(GRAD_OPACITY_STOPS)))?;
            } else {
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

    /// The layer's effects; `size`: what point parameters are a fraction
    /// of (the source's size, or the comp's for text and shape layers);
    /// `layer_id`: a layer's id by its path (for layer parameters).
    pub(super) fn effects(
        &mut self,
        t: &PrimTree,
        timing: Timing,
        layer: u32,
        size: [f64; 3],
        layer_id: &dyn Fn(&str) -> Option<u32>,
    ) -> Result<()> {
        let effects = children(&t.children, "effects");
        if effects.is_empty() {
            return Ok(());
        }
        let mut parade = Self::group("-_0_/-");
        for effect in effects {
            let mn = string(effect, "match_name")
                .ok_or_else(|| format_error("missing effect match name"))?;
            let mut stream = Self::default();
            let mut display = Self::default();
            display.text(mn);
            stream.leaf(b"fnam", &display.0);
            let mut table = Self::default();
            let mut props = Self::named(effect);
            // A pseudo effect's own definition (kept from its project): each
            // of its parameters, at its default when BAE holds no value.
            let definition: Option<bae_model::EffectDef> =
                string(effect, "definition").and_then(|j| serde_json::from_str(j).ok());
            let mut owned: Vec<(String, AttrSpec)> = effect
                .spec
                .attrs
                .iter()
                .filter_map(|(k, a)| Some((k.strip_prefix("param:")?.to_owned(), a.clone())))
                .collect();
            if let Some(d) = &definition {
                for p in &d.params {
                    let id = format!("{:04}", p.id);
                    if !owned.iter().any(|(k, _)| *k == id)
                        && let Some(v) = p.default.clone().or(match p.kind {
                            bae_model::effect::ParamKind::Popup { .. } => Some(Value::Int(1)),
                            bae_model::effect::ParamKind::Checkbox => Some(Value::Bool(false)),
                            bae_model::effect::ParamKind::Slider { .. }
                            | bae_model::effect::ParamKind::Angle => Some(Value::Float(0.)),
                            _ => None,
                        })
                    {
                        owned.push((id, AttrSpec::with_value(v)));
                    }
                }
                owned.sort_by(|a, b| a.0.cmp(&b.0));
            }
            let params: Vec<(&str, &AttrSpec)> =
                owned.iter().map(|(k, a)| (k.as_str(), a)).collect();
            table.number(b"parn", params.len() as u32 + 2);
            let source = format!("{mn}-0000");
            table.match_name(&source);
            let mut input = [0; 148];
            input[51] = 2;
            word(&mut input, 128, u32::MAX);
            table.leaf(b"pard", &input);
            let mut src = Self::group("");
            src.0[11] = 3;
            let mut info = [0; 124];
            put(&mut info, 0, [0xdb, 0x99, 0, 1]);
            info[5] = 1;
            info[9] = 1;
            word(&mut info, 12, timing.base);
            double(&mut info, 16, 0.0001);
            for at in [24, 32, 40, 48] {
                double(&mut info, at, 1.);
            }
            src.leaf(b"tdb4", &info);
            src.leaf(b"cdat", &[0; 40]);
            src.number(b"tdpi", layer);
            src.number(b"tdps", 0);
            props.match_name(&source);
            props.list(b"tdbs", src);
            for (id, a) in params {
                let param = format!("{mn}-{id}");
                if param.len() >= 40 {
                    return Err(format_error("effect match name too long"));
                }
                table.match_name(&param);
                let mut def = [0; 148];
                let v = a
                    .value
                    .as_ref()
                    .or_else(|| a.keyframes.values().next().map(|k| &k.value));
                def[15] = match v {
                    Some(Value::Bool(_)) => 4,
                    Some(_) if mn == "ADBE Checkbox Control" => 4,
                    Some(_) if mn == "ADBE Angle Control" => 3,
                    Some(Value::Color(_)) => 5,
                    Some(Value::Vec2(_)) => 6,
                    Some(Value::Vec3(_)) => 18,
                    Some(Value::Float(_) | Value::Int(_)) => 10,
                    // A mask of the layer, or a layer.
                    Some(Value::PrimRef(p)) if p.as_str().contains("/masks/") => 12,
                    Some(Value::PrimRef(_)) => 0,
                    Some(Value::FloatList(_) | Value::Bytes(_)) => 11,
                    _ => return Err(format_error(format!("unsupported effect property {param}"))),
                };
                fixed(&mut def[16..48], id);
                put(&mut def, 104, (-1000000f32).to_be_bytes());
                put(&mut def, 108, 1000000f32.to_be_bytes());
                put(&mut def, 116, 100f32.to_be_bytes());
                def[125] = 2;
                // A pseudo effect's popup (its definition comes with it):
                // its items, how many, the default (`super::super::pard`).
                let popup = definition.as_ref().and_then(|d| {
                    let id: u32 = id.parse().ok()?;
                    let p = d.params.iter().find(|p| p.id == id)?;
                    match &p.kind {
                        bae_model::effect::ParamKind::Popup { options } => {
                            let default = match &p.default {
                                Some(Value::Int(n)) => *n as u16,
                                _ => 1,
                            };
                            Some((options.clone(), default, p.name.clone()))
                        }
                        _ => None,
                    }
                });
                if let Some((options, default, name)) = &popup {
                    def[15] = 7;
                    def[16..48].fill(0);
                    fixed(&mut def[16..48], name);
                    def[104..124].fill(0);
                    put(&mut def, 60, (options.len() as u16).to_be_bytes());
                    put(&mut def, 62, default.max(&1).to_be_bytes());
                }
                table.leaf(b"pard", &def);
                // Checkboxes carry a separate caption, even when it is empty.
                if def[15] == 4 {
                    table.leaf(b"pdnm", b"Utf8\0\0\0\0");
                }
                if let Some((options, _, _)) = &popup {
                    let mut items = Self::default();
                    items.text(&options.join("|"));
                    table.leaf(b"pdnm", &items.0);
                }
                match def[15] {
                    6 | 18 => props.point(&param, a, timing, size)?,
                    0 => {
                        let id = match v {
                            Some(Value::PrimRef(p)) => layer_id(p.as_str()),
                            _ => None,
                        };
                        props.reference(&param, timing, b"tdpi", id.unwrap_or(0));
                    }
                    12 => {
                        let id = match v {
                            Some(Value::PrimRef(p)) => mask_id(t, p.as_str()),
                            _ => None,
                        };
                        props.reference(&param, timing, b"tdli", id.unwrap_or(0));
                    }
                    11 => props.custom(&param, a, timing)?,
                    _ => props.property(&param, a, timing, [1.; 3])?,
                }
            }
            let builtin = "ADBE Effect Built In Params";
            table.match_name(builtin);
            let mut end = [0; 148];
            end[15] = 9;
            table.leaf(b"pard", &end);
            // Compositing Options: Effect Opacity, the GPU switch.
            let mut compositing = Self::group("Compositing Options");
            compositing.attributes(effect, timing, &[builtin])?;
            props.subgroup(builtin, compositing);
            stream.list(b"parT", table);
            stream.list(b"tdgp", props.end());
            stream.leaf(b"pgui", &[0; 16]);
            parade.match_name(mn);
            parade.list(b"sspc", stream);
        }
        self.subgroup("ADBE Effect Parade", parade);
        Ok(())
    }
}

/// One path value; a RotoBezier path also gets its vertices' tensions
/// (AE writes 1 for each, then works the tangents out from them).
fn shape(v: Option<&Value>, units: [f64; 2], roto: bool) -> Result<Chunks> {
    let Some(Value::Bezier(p)) = v else {
        return Err(format_error("expected Bezier path"));
    };
    let n = p.vertices.len();
    if n == 0 || !p.feather.is_empty() {
        return Err(format_error("empty path or variable feather"));
    }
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
    put(
        &mut header,
        0,
        [0xb3, 0xde, 2, if p.closed { 1 } else { 9 }],
    );
    header[20] = 1;
    for i in 0..2 {
        let lo = points.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min);
        let hi = points
            .iter()
            .map(|p| p[i])
            .fold(f64::NEG_INFINITY, f64::max);
        put(
            &mut header,
            4 + 4 * i,
            ((lo / units[i]) as f32).to_be_bytes(),
        );
        put(
            &mut header,
            12 + 4 * i,
            ((hi / units[i]) as f32).to_be_bytes(),
        );
        for pt in &mut points {
            pt[i] = if hi == lo {
                0.
            } else {
                (pt[i] - lo) / (hi - lo)
            };
        }
    }
    let mut data = Vec::new();
    for v in points.into_iter().flatten() {
        data.extend((v as f32).to_be_bytes());
    }
    let mut shape = Chunks::default();
    shape.leaf(b"shph", &header);
    shape.grouped_records(8, 4, 3, &data);
    let tensions: Vec<u8> = if roto {
        (0..n).flat_map(|_| 1f32.to_be_bytes()).collect()
    } else {
        vec![]
    };
    shape.leaf(b"omtn", &tensions);
    Ok(shape)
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
