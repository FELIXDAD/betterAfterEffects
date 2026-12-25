//! Translate ActionDescriptor keys to the shared native layer-style controls.
use crate::format::{
    Descriptor, LayerRecord, PsdFile, ResourceData, Result, VersionedDescriptor,
    descriptor::Value as D,
    patterns::{PsdPattern, parse_pattern_block},
    resources::ids,
};
use bae_model::ColdSort as _;
use bae_model::{
    Value,
    gradient::GradientColors,
    layer_styles::{Control, Field, GROUPS, PATTERN_TILE, Pattern, STROKE_GRADIENT},
};
use std::collections::BTreeMap;

/// The patterns `file` has besides its layers, read once.
#[derive(Default)]
pub(crate) struct Patterns(std::cell::OnceCell<Vec<PsdPattern>>);

impl Patterns {
    fn of(&self, file: &PsdFile) -> &[PsdPattern] {
        self.0.get_or_init(|| {
            let blocks = file.global_blocks.iter();
            blocks
                .filter(|b| [*b"Patt", *b"Pat2", *b"Pat3"].contains(&b.key))
                .filter_map(|b| parse_pattern_block(&b.data).ok())
                .flatten()
                .collect()
        })
    }
}

pub(crate) fn read(
    layer: &LayerRecord,
    file: &PsdFile,
    patterns: &Patterns,
) -> Result<BTreeMap<u32, Value>> {
    let mut attrs = BTreeMap::new();
    let block = layer.block(b"lmfx").or_else(|| layer.block(b"lfx2"));
    let (all_ranges, _) = layer.blending_ranges.data.as_chunks::<8>();
    let ranges = &all_ranges[..all_ranges.len().min(4)];
    if ranges
        .iter()
        .any(|r| *r != [0, 0, 255, 255, 0, 0, 255, 255])
    {
        attrs.insert(
            9,
            Value::FloatList(
                ranges
                    .iter()
                    .flatten()
                    .map(|v| f64::from(*v) / 255.)
                    .collect(),
            ),
        );
    }
    if attrs.is_empty() && block.is_none() && layer.fill_opacity() == 255 {
        return Ok(attrs);
    }
    let desc = block
        .map(|b| VersionedDescriptor::parse_prefix(b.data.get(4..).unwrap_or_default()))
        .transpose()?
        .map(|(d, _)| d.descriptor);
    for group in GROUPS {
        if group.token == "blendingOptions" {
            attrs.insert(group.enabled, Value::Bool(true));
            for f in group.fields {
                let value = match f.match_name {
                    "ADBE Layer Fill Opacity2" => {
                        Value::Float(f64::from(layer.fill_opacity()) * 100. / 255.)
                    }
                    "ADBE Global Angle2" | "ADBE Global Altitude2" => {
                        let id = if f.match_name == "ADBE Global Angle2" {
                            ids::GLOBAL_ANGLE
                        } else {
                            ids::GLOBAL_ALTITUDE
                        };
                        match file
                            .resource(id)
                            .and_then(|r| r.parsed())
                            .and_then(Result::ok)
                        {
                            Some(
                                ResourceData::GlobalAngle(v) | ResourceData::GlobalAltitude(v),
                            ) => Value::Float(f64::from(v)),
                            _ => f.initial(),
                        }
                    }
                    _ => f.initial(),
                };
                attrs.insert(f.id, value);
            }
            continue;
        }
        let Some(root) = desc.as_ref() else { continue };
        let (key, multi) = match group.token {
            "dropShadow" => ("DrSh", "dropShadowMulti"),
            "innerShadow" => ("IrSh", "innerShadowMulti"),
            "outerGlow" => ("OrGl", "outerGlowMulti"),
            "innerGlow" => ("IrGl", "innerGlowMulti"),
            "bevelEmboss" => ("ebbl", "bevelEmbossMulti"),
            "chromeFX" => ("ChFX", "chromeFXMulti"),
            "solidFill" => ("SoFi", "solidFillMulti"),
            "gradientFill" => ("GrFl", "gradientFillMulti"),
            "frameFX" => ("FrFX", "frameFXMulti"),
            "patternFill" => ("patternFill", "patternFillMulti"),
            _ => continue,
        };
        let effect = match root.get(multi) {
            Some(D::List(list)) => list.iter().filter_map(obj).find(|d| on(d, "enab")),
            _ => root
                .get(key)
                .or_else(|| root.get(group.token))
                .and_then(obj),
        };
        let Some(effect) = effect else { continue };
        attrs.insert(
            group.enabled,
            Value::Bool(on(root, "masterFXSwitch") && on(effect, "enab")),
        );
        for field in group.fields {
            attrs.insert(
                field.id,
                field_value(field, effect).unwrap_or_else(|| field.initial()),
            );
        }
        if group.token == "frameFX"
            && let Some(gradient) = stroke_gradient(effect)
        {
            attrs.insert(STROKE_GRADIENT, Value::FloatList(gradient));
        }
        if group.from_photoshop()
            && let Some(tile) = pattern(effect, patterns.of(file))
        {
            attrs.insert(PATTERN_TILE, tile);
        }
    }
    Ok(attrs)
}
fn on(d: &Descriptor, k: &str) -> bool {
    !matches!(d.get(k), Some(D::Boolean(false)))
}
fn obj(v: &D) -> Option<&Descriptor> {
    match v {
        D::Descriptor(d) | D::GlobalObject(d) => Some(d),
        _ => None,
    }
}
fn num(v: &D) -> Option<f64> {
    match v {
        D::Integer(n) => Some(f64::from(*n)),
        D::Double(n) | D::UnitFloat { value: n, .. } => Some(*n),
        _ => None,
    }
}
fn number(d: &Descriptor, k: &str) -> Option<f64> {
    num(d.get(k)?)
}
fn rgb(d: &Descriptor) -> Option<[f64; 4]> {
    Some([
        number(d, "Rd  ")? / 255.,
        number(d, "Grn ")? / 255.,
        number(d, "Bl  ")? / 255.,
        1.,
    ])
}
fn menu(id: &str) -> &str {
    match id {
        "Nrml" => "Normal",
        "Dslv" => "Dissolve",
        "Drkn" => "Darken",
        "Mltp" => "Multiply",
        "CBrn" => "Color Burn",
        "linearBurn" => "Linear Burn",
        "darkerColor" => "Darker Color",
        "Scrn" => "Screen",
        "CDdg" => "Color Dodge",
        "linearDodge" => "Linear Dodge",
        "lighterColor" => "Lighter Color",
        "Ovrl" => "Overlay",
        "SftL" => "Soft Light",
        "HrdL" => "Hard Light",
        "linearLight" => "Linear Light",
        "vividLight" => "Vivid Light",
        "pinLight" => "Pin Light",
        "hardMix" => "Hard Mix",
        "Dfrn" => "Difference",
        "Xclu" => "Exclusion",
        "blendSubtraction" => "Subtract",
        "blendDivide" => "Divide",
        "H   " => "Hue",
        "Strt" => "Saturation",
        "Clr " => "Color",
        "Lmns" => "Luminosity",
        "SfBL" => "Softer",
        "PrBL" => "Precise",
        "SrcE" => "Edge",
        "SrcC" => "Center",
        "OtrB" => "Outer Bevel",
        "InrB" => "Inner Bevel",
        "Embs" => "Emboss",
        "PlEb" => "Pillow Emboss",
        "strokeEmboss" => "Stroke Emboss",
        "Sfbl" => "Smooth",
        "ChlH" => "Chisel Hard",
        "Slmt" | "ChlS" => "Chisel Soft",
        "In  " => "Up",
        "Out " => "Down",
        "Lnr " => "Linear",
        "Rdl " => "Radial",
        "Angl" => "Angle",
        "Rflc" => "Reflected",
        "Dmnd" => "Diamond",
        "OutF" => "Outside",
        "InsF" => "Inside",
        "CtrF" => "Center",
        _ => id,
    }
}
fn field_value(f: &Field, d: &Descriptor) -> Option<Value> {
    let (_, name) = f.match_name.split_once('/')?;
    let key = match name {
        "mode2" => "Md  ",
        "color" => "Clr ",
        "opacity" => "Opct",
        "useGlobalAngle" => "uglg",
        "localLightingAngle" => "lagl",
        "distance" => "Dstn",
        "chokeMatte" => "Ckmt",
        "blur" => "blur",
        "noise" => "Nose",
        "layerConceals" => "layerConceals",
        "glowTechnique" => "GlwT",
        "innerGlowSource" => "glwS",
        "inputRange" => "Inpr",
        "shadingNoise" => "ShdN",
        "bevelStyle" => "bvlS",
        "bevelTechnique" => "bvlT",
        "strengthRatio" => "srgR",
        "bevelDirection" => "bvlD",
        "softness" => "Sftn",
        "localLightingAltitude" => "Lald",
        "highlightMode" => "hglM",
        "highlightColor" => "hglC",
        "highlightOpacity" => "hglO",
        "shadowMode" => "sdwM",
        "shadowColor" => "sdwC",
        "shadowOpacity" => "sdwO",
        "invert" => "Invr",
        "angle" => "Angl",
        "type" => "Type",
        "reverse" => "Rvrs",
        "align" => "Algn",
        "scale" => "Scl ",
        "offset" => "Ofst",
        "phase" => "phase",
        "size" => "Sz  ",
        "style" => "Styl",
        "gradient" => "Grad",
        "gradientSmoothness" => {
            return Some(Value::Float(
                number(obj(d.get("Grad")?)?, "Intr")? * 100. / 4096.,
            ));
        }
        "AEColorChoice" => return Some(Value::Int(if d.get("Grad").is_some() { 2 } else { 1 })),
        _ => return None,
    };
    let v = d.get(key).or_else(|| d.get(name))?;
    Some(match f.kind {
        Control::Number(..) | Control::Angle(_) => Value::Float(num(v)?),
        Control::Switch(_) => {
            let D::Boolean(b) = v else { return None };
            Value::Bool(*b)
        }
        Control::Color(_) => Value::Color(rgb(obj(v)?)?),
        Control::Menu(_, items) => {
            let D::Enumerated { value, .. } = v else {
                return None;
            };
            let id = std::str::from_utf8(value.as_bytes()).ok()?;
            let label = match (name, id) {
                ("bevelTechnique", "SfBL") => "Smooth",
                ("bevelTechnique", "PrBL") => "Chisel Hard",
                _ => menu(id),
            };
            Value::Int(items.iter().position(|s| *s == label)? as i64 + 1)
        }
        Control::Point => {
            let p = obj(v)?;
            Value::Vec2([number(p, "Hrzn")?, number(p, "Vrtc")?])
        }
        Control::Gradient => Value::FloatList(gradient(obj(v)?)?),
    })
}
/// [`PATTERN_TILE`] of the pattern `d` names, which the file has besides its
/// layers.
fn pattern(d: &Descriptor, patterns: &[PsdPattern]) -> Option<Value> {
    let Some(D::Text(id)) = obj(d.get("Ptrn")?)?.get("Idnt") else {
        return None;
    };
    let id = String::from_utf16_lossy(&id.0);
    let id = id.trim_end_matches('\0');
    let mut patterns = patterns.iter();
    let tile = patterns.find(|p| p.id.trim_end_matches('\0') == id)?;
    let size = [tile.width, tile.height];
    let all = size[0] as usize * size[1] as usize;
    if all == 0 || all > Pattern::MOST_PIXELS {
        return None;
    }
    // A sample as 8 bits.
    let bytes = usize::from(tile.depth / 8).max(1);
    let at = |plane: &[u8], i: usize| -> u8 {
        let Some(v) = plane.get(i * bytes..(i + 1) * bytes) else {
            return 0;
        };
        match *v {
            [v] => v,
            [a, b] => ((u32::from(a) * 256 + u32::from(b)) * 255 / 65535) as u8,
            [a, b, c, d] => (f32::from_be_bytes([a, b, c, d]).clamp(0., 1.) * 255. + 0.5) as u8,
            _ => 0,
        }
    };
    // Gray, a palette's or red, green and blue; no others are seen in files.
    let gray = tile.channels.first()?;
    let color = |i: usize| -> [u8; 3] {
        if let Some(palette) = &tile.palette {
            let v = 3 * usize::from(at(gray, i));
            return [0, 1, 2].map(|k| palette.get(v + k).copied().unwrap_or(0));
        }
        match &tile.channels[..] {
            [r, g, b, ..] => [r, g, b].map(|p| at(p, i)),
            _ => [at(gray, i); 3],
        }
    };
    let mut pixels = Vec::with_capacity(4 * all);
    for i in 0..all {
        pixels.extend(color(i));
        pixels.push(tile.alpha.as_ref().map_or(255, |a| at(a, i)));
    }
    let angle = number(d, "Angl").unwrap_or(0.) as f32;
    let tile = Pattern {
        size,
        angle,
        pixels: &pixels,
    };
    Some(tile.to_value())
}
/// [`STROKE_GRADIENT`] of a stroke that is filled with one.
fn stroke_gradient(d: &Descriptor) -> Option<Vec<f64>> {
    match d.get("PntT")? {
        D::Enumerated { value, .. } if value.as_bytes() == b"GrFl" => {}
        _ => return None,
    }
    // As Gradient Overlay's own, by the same keys.
    let group = bae_model::layer_styles::group("gradientFill")?;
    let value = |name: &str| {
        let is = |f: &&Field| f.match_name.split_once('/').is_some_and(|(_, n)| n == name);
        let field = group.fields.iter().find(is)?;
        Some(field_value(field, d).unwrap_or_else(|| field.initial()))
    };
    let number = |name: &str| {
        let v = value(name)?;
        v.as_f64().or_else(|| v.as_bool().map(f64::from))
    };
    let Value::Vec2([x, y]) = value("offset")? else {
        return None;
    };
    let mut out = Vec::new();
    for name in ["angle", "type", "reverse", "align", "scale"] {
        out.push(number(name)?);
    }
    out.extend([x, y, number("gradientSmoothness")?]);
    out.extend(gradient(obj(d.get("Grad")?)?)?);
    Some(out)
}
fn gradient(d: &Descriptor) -> Option<Vec<f64>> {
    let stops = |key| match d.get(key) {
        Some(D::List(v)) => Some(v.iter().filter_map(obj)),
        _ => None,
    };
    // Each stop with the midpoint of the gap before it.
    let place = |s: &Descriptor| {
        let mid = number(s, "Mdpn").map_or(0.5, |m| m / 100.);
        Some((number(s, "Lctn")? / 4096., mid))
    };
    let mut colors = stops("Clrs")?
        .filter_map(|s| {
            let [r, g, b, _] = rgb(obj(s.get("Clr ")?)?)?;
            Some((place(s)?, [r, g, b]))
        })
        .collect::<Vec<_>>();
    let mut alphas = stops("Trns")
        .into_iter()
        .flatten()
        .filter_map(|s| Some((place(s)?, number(s, "Opct")? / 100.)))
        .collect::<Vec<_>>();
    if colors.is_empty() {
        return None;
    }
    colors.cold_sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    alphas.cold_sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    let colors = GradientColors {
        color_mids: colors.iter().skip(1).map(|s| s.0.1).collect(),
        alpha_mids: alphas.iter().skip(1).map(|s| s.0.1).collect(),
        colors: colors.into_iter().map(|(at, c)| (at.0, c)).collect(),
        alphas: alphas.into_iter().map(|(at, a)| (at.0, a)).collect(),
    };
    Some(colors.to_style())
}
