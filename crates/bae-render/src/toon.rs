//! Layer-local cel materials. Keep the keys in the project, never on a shared
//! mesh: two instances can have different palettes, lighting and timing.
use serde_json::{Value as Json, json};
use std::hash::{Hash, Hasher};

pub const ATTR: &str = "material:toon";

#[derive(Debug)]
pub struct Palette {
    pub key: u64,
    values: Json,
}

pub fn rgb(s: &str) -> Option<[u8; 3]> {
    let code = s.strip_prefix('#')?;
    if code.len() != 6 || !code.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(code, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn mix(a: &Json, b: &Json, t: f64) -> Json {
    if let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) {
        return json!(x + (y - x) * t);
    }
    if let (Some(x), Some(y)) = (a.as_str().and_then(rgb), b.as_str().and_then(rgb)) {
        let [r, g, b] =
            [0, 1, 2].map(|i| (f64::from(x[i]) * (1. - t) + f64::from(y[i]) * t).round() as u8);
        return Json::String(format!("#{r:02X}{g:02X}{b:02X}"));
    }
    if let (Some(x), Some(y)) = (a.as_array(), b.as_array())
        && x.len() == y.len()
    {
        return Json::Array(x.iter().zip(y).map(|(x, y)| mix(x, y, t)).collect());
    }
    a.clone()
}

fn merge(into: &mut Json, value: &Json) {
    if let Some(fields) = value.as_object() {
        if !into.is_object() {
            *into = json!({});
        }
        for (k, v) in fields {
            if k != "keys" && k != "frame" {
                merge(&mut into[k], v);
            }
        }
    } else {
        *into = value.clone();
    }
}

/// A missing property at a key must not interrupt another property's ramp.
fn animate(value: &Json, out: &mut Json, frame: f64) {
    merge(out, value);
    let Some(keys) = value.get("keys").and_then(Json::as_array) else {
        return;
    };
    let mut tracks = std::collections::BTreeMap::<(&str, Option<&str>), Vec<(f64, &Json)>>::new();
    for key in keys {
        let Some(t) = key["frame"].as_f64() else {
            continue;
        };
        let Some(fields) = key.as_object() else {
            continue;
        };
        for (k, v) in fields {
            if k == "frame" || k == "keys" {
                continue;
            }
            if let Some(inner) = v.as_object() {
                for (field, val) in inner {
                    tracks.entry((k, Some(field))).or_default().push((t, val));
                }
            } else {
                tracks.entry((k, None)).or_default().push((t, v));
            }
        }
    }
    for ((field, sub), mut track) in tracks {
        track.sort_by(|x, y| x.0.total_cmp(&y.0));
        let j = track.partition_point(|(t, _)| *t <= frame + 1.0e-7);
        let (t, a) = track[j.saturating_sub(1)];
        let value = if j != 0 && j < track.len() {
            let (end, b) = track[j];
            mix(a, b, ((frame - t) / (end - t)).clamp(0., 1.))
        } else {
            a.clone()
        };
        if let Some(k) = sub {
            if !out[field].is_object() {
                out[field] = json!({});
            }
            out[field][k] = value;
        } else {
            out[field] = value;
        }
    }
}

pub fn paint_attr(name: &str) -> Option<&'static str> {
    match name {
        "01  车漆" | "Body" | "车漆" | "车身" => Some("model:body_color"),
        "02  顶漆" | "顶漆" => Some("model:roof_color"),
        _ => None,
    }
}

/// Derive the lighting steps from a single sRGB base. The ratios preserve
/// the art-directed reference orange, including neutral and very dark paints.
pub fn paint_bands(c: [f64; 4]) -> Json {
    let code = |rgb: [f64; 3]| {
        let [r, g, b] = rgb.map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        format!("#{r:02X}{g:02X}{b:02X}")
    };
    let mid = [c[0], c[1], c[2]];
    let low = std::array::from_fn(|i| mid[i] * [217. / 255., 96. / 138., 28. / 61.][i]);
    let high = std::array::from_fn(|i| mid[i] + (1. - mid[i]) * [0.38, 45. / 117., 71. / 194.][i]);
    json!([code(low), code(mid), code(high)])
}

/// Sample once per timeline frame, independently of the size of the model.
impl Palette {
    pub fn parse(src: &str, frame: f64) -> Option<Self> {
        Self::sample(src, frame, None)
    }

    pub fn sample(src: &str, frame: f64, asset: Option<&bae_model::PrimView<'_>>) -> Option<Self> {
        let settings: Json = serde_json::from_str(src).ok()?;
        let root = settings.as_object()?;
        let mut values = json!({});
        for (name, entry) in root {
            if entry.is_object() {
                let mut sample = json!({});
                animate(entry, &mut sample, frame);
                values[name] = sample;
            }
        }
        if let Some(asset) = asset {
            for id in ["model:body_color", "model:roof_color"] {
                if let Some(bae_model::Value::Color(c)) = asset.value(id) {
                    values["$paint"][id] = json!(c);
                }
            }
        }
        if values.as_object()?.is_empty() {
            return None;
        }
        let mut h = rustc_hash::FxHasher::default();
        values.to_string().hash(&mut h);
        Some(Self {
            key: h.finish(),
            values,
        })
    }

    pub fn at(&self, name: &str, index: usize) -> Json {
        let mut out = json!({});
        for id in ["*", &format!("#{index}"), name] {
            if !id.is_empty() && self.values[id].is_object() {
                merge(&mut out, &self.values[id]);
            }
        }
        let attr = out["paint"].as_str().or_else(|| paint_attr(name));
        if let Some(id) = attr
            && let Some(base) = self.values["$paint"][id].as_array()
            && let [r, g, b, _] = base.as_slice()
        {
            let rgba = [r, g, b].map(|v| v.as_f64().unwrap_or_default());
            if out["enabled"]!=false && out.as_object().is_some_and(|o|!o.is_empty()) {
                out["bands"]=paint_bands([rgba[0],rgba[1],rgba[2],1.]);
            }
        }
        out
    }

    pub fn named(&self, name: &str) -> Json {
        let mut out = json!({});
        for id in ["*", name] {
            if self.values[id].is_object() {
                merge(&mut out, &self.values[id]);
            }
        }
        out
    }
}

// Storage layout shared with gpu/toon.wgsl and gpu/ink.wgsl.
pub(crate) type Record = [[f32; 4]; 18];

pub(crate) fn record(j: &Json, linear: bool, scale: f32, focal: f32) -> Record {
    let mut a = [[0.; 4]; 18];
    if j.as_object().is_none_or(|o| o.is_empty()) || j["enabled"].as_bool() == Some(false) {
        return a;
    }
    let n = |v: &Json, d: f32| v.as_f64().map_or(d, |x| x as f32).clamp(0., 1.);
    let color = |v: &Json, d: u8, w: f32| {
        let [r, g, b] = v.as_str().and_then(rgb).unwrap_or([d; 3]).map(|c| {
            let x = f32::from(c) / 255.;
            if !linear {
                x
            } else if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        });
        [r, g, b, w]
    };
    let count = j["bands"].as_array().map_or(3, Vec::len).clamp(2, 4);
    for i in 0..4 {
        a[i] = color(&j["bands"][i], [64, 128, 192, 240][i], 1.);
    }
    for i in 0..count - 1 {
        a[4][i] = n(&j["cuts"][i], (i + 1) as f32 / count as f32);
        if i > 0 {
            a[4][i] = a[4][i].max(a[4][i - 1]);
        }
        a[5][i] = n(&j["softness"][i], 0.) * 0.5;
    }
    a[4][3] = count as f32;
    for (i, key) in ["highlight", "rim", "shadow"].into_iter().enumerate() {
        a[i + 6] = color(
            &j[key]["color"],
            if i == 2 { 0 } else { 255 },
            n(&j[key]["opacity"], if i == 2 { 0.6 } else { 0. }),
        );
    }
    a[9] = [
        n(&j["highlight"]["threshold"], 0.98),
        n(&j["rim"]["width"], 0.12),
        f32::from(j["shadow"]["only"].as_bool().unwrap_or(false)),
        focal,
    ];
    for (i, k) in ["outline", "crease", "seam"].into_iter().enumerate() {
        let line = &j[k];
        let width = (line["width"].as_f64().unwrap_or(0.) as f32).clamp(0., 32.) * scale;
        let sign = if line["perspective"] == true && focal > 0. {
            -1.
        } else {
            1.
        };
        a[i + 10] = color(&line["color"], 16, sign * width);
    }
    a[13][0] = (j["creaseAngle"]
        .as_f64()
        .unwrap_or(45.)
        .clamp(0., 180.)
        .to_radians()
        .cos()) as f32;
    let vector = |v:&Json| -> Option<[f32;4]> {
        let [x,y,z,w] = v.as_array()?.as_slice() else { return None };
        let row=[x.as_f64()?,y.as_f64()?,z.as_f64()?,w.as_f64()?].map(|x|x as f32);
        row.iter().all(|v|v.is_finite()).then_some(row)
    };
    if let Some(plane)=vector(&j["cutPlane"]["normalOffset"]){
        a[13][1]=f32::from(j["cutPlane"]["mirrorZ"]==true);
        a[15]=plane;
        a[16]=if j["cutPlane"]["color"].is_string(){ color(&j["cutPlane"]["color"],0,1.) } else { a[0] };
    }
    if let (Some(pivots),Some(degrees))=(vector(&j["spin"]["pivots"]),j["spin"]["angle"].as_f64()){
        let (s,c)=degrees.to_radians().sin_cos();
        a[13][2]=s as f32;
        a[13][3]=c as f32;
        a[17]=pivots;
    }
    a
}
