//! Lottie (bodymovin JSON) from an interchange document (File ▸ Export ▸
//! Lottie): the comp in AE's words ([`crate::export`]), written the way
//! bodymovin writes it from AE.
//!
//! Exported: shape, null, solid, pre-comp, text, image and camera layers;
//! transforms (2D and 3D); keyframes with AE's eases as Bézier handles,
//! holds and spatial tangents; shape groups, paths, rectangles, ellipses,
//! stars, fills, strokes, gradients and the shape operators players draw
//! (trim, repeater, round corners, merge, offset, pucker & bloat, twist,
//! zig zag); masks; parents; track mattes; blend modes; markers;
//! expressions (for players that run them). Text stays text, set in the
//! named font. Everything else is listed in the report.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use bae_model::gradient::GradientColors;
use bae_model::{AttrSpec, Interpolation, Keyframe, PrimTree, PrimType, TextDocument, Time, Value};
use serde_json::{Map, Value as Json, json};

use crate::export::{GRAD_COLORS, GRAD_OPACITY_STOPS, GRAD_STOPS};
use crate::format::{Interchange, ReportItem};
use crate::mapping;
use crate::names::{self, Segment};

/// Stops added in each gap of a gradient whose midpoint is not 50 % (Lottie
/// has no midpoints).
const MIDPOINT_STOPS: usize = 7;

/// The animation and what it left out.
pub struct Lottie {
    pub json: Json,
    /// What Lottie has no place for: this exporter's findings, then those of
    /// the interchange export that concern the exported comps.
    pub report: Vec<ReportItem>,
}

impl Lottie {
    /// The file's text. Every object lists `ty` first, as bodymovin writes
    /// it: streaming players (rlottie) pick the kind of a layer or shape item
    /// from its first key.
    pub fn text(&self) -> String {
        let mut out = String::new();
        write(&self.json, &mut out);
        out
    }
}

fn write(v: &Json, out: &mut String) {
    match v {
        Json::Object(map) => {
            out.push('{');
            let first = map.get_key_value("ty");
            let rest = map.iter().filter(|(k, _)| k.as_str() != "ty");
            for (i, (k, v)) in first.into_iter().chain(rest).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Json::String(k.clone()).to_string());
                out.push(':');
                write(v, out);
            }
            out.push('}');
        }
        Json::Array(list) => {
            out.push('[');
            for (i, v) in list.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(v, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The Lottie animation of the comp at `comp` (`/comps/<name>`; `None`: the
/// first comp no other comp uses), with its pre-comps as assets.
pub fn to_lottie(doc: &Interchange, comp: Option<&str>) -> Option<Lottie> {
    let comps = doc.root("comps")?;
    let main = match comp {
        Some(path) => comps
            .children
            .iter()
            .find(|c| format!("/comps/{}", c.name) == path)?,
        None => top_comp(comps)?,
    };
    let main_info = comp_info(main);
    let mut ex = Exporter {
        doc,
        comps,
        fps: main_info.0,
        assets: Vec::new(),
        asset_ids: HashMap::new(),
        fonts: BTreeMap::new(),
        report: Vec::new(),
    };
    let path = format!("/comps/{}", main.name);
    let (layers, three_d) = ex.comp_layers(main, &path);
    let frames = |t: Time| frames(t, ex.fps);
    let mut out = Map::new();
    out.insert("v".into(), json!("5.12.2"));
    out.insert("fr".into(), json!(ex.fps));
    out.insert("ip".into(), json!(0));
    out.insert("op".into(), json!(frames(main_info.1)));
    out.insert("w".into(), px(main_info.2[0]));
    out.insert("h".into(), px(main_info.2[1]));
    out.insert("nm".into(), json!(display_name(main)));
    out.insert("ddd".into(), json!(i32::from(three_d)));
    out.insert("assets".into(), Json::Array(std::mem::take(&mut ex.assets)));
    if !ex.fonts.is_empty() {
        let list: Vec<Json> = std::mem::take(&mut ex.fonts).into_values().collect();
        out.insert("fonts".into(), json!({ "list": list }));
    }
    out.insert("layers".into(), Json::Array(layers));
    let markers: Vec<Json> = kids(main, "markers")
        .iter()
        .map(|m| {
            let time = |n: &str| setting(m, n).and_then(Value::as_time).unwrap_or(Time::ZERO);
            json!({
                "tm": frames(time("time")),
                "cm": text_setting(m, "comment").unwrap_or_default(),
                "dr": frames(time("duration")),
            })
        })
        .collect();
    if !markers.is_empty() {
        out.insert("markers".into(), Json::Array(markers));
    }
    // The interchange export's findings in the comps written here.
    let mut written: Vec<String> = ex
        .asset_ids
        .keys()
        .filter(|k| k.starts_with("/comps/"))
        .cloned()
        .collect();
    written.push(path);
    let mut report: Vec<ReportItem> = doc
        .report
        .unsupported
        .iter()
        .filter(|u| {
            u.path.as_deref().is_some_and(|p| {
                written.iter().any(|c| {
                    p == c
                        || p.strip_prefix(c.as_str())
                            .is_some_and(|r| r.starts_with('/'))
                })
            })
        })
        .cloned()
        .collect();
    report.splice(0..0, ex.report);
    Some(Lottie {
        json: Json::Object(out),
        report,
    })
}

/// The first comp that no layer of another comp uses.
fn top_comp(comps: &PrimTree) -> Option<&PrimTree> {
    let used: Vec<&str> = comps
        .children
        .iter()
        .flat_map(|c| layers(c).iter())
        .filter_map(|l| prim_ref(l, "source"))
        .collect();
    comps
        .children
        .iter()
        .find(|c| !used.contains(&format!("/comps/{}", c.name).as_str()))
        .or(comps.children.first())
}

/// Frame rate, duration and size of a comp.
fn comp_info(comp: &PrimTree) -> (f64, Time, [f64; 2]) {
    let fps = match setting(comp, "frame_rate") {
        Some(Value::FrameRate(r)) => r.as_f64(),
        _ => 30.0,
    };
    let duration = setting(comp, "duration")
        .and_then(Value::as_time)
        .unwrap_or(Time::ZERO);
    let size = [
        number(comp, "width").unwrap_or(1920.0),
        number(comp, "height").unwrap_or(1080.0),
    ];
    (fps, duration, size)
}

/// A size in whole pixels (players read comp, solid and image sizes as
/// integers).
fn px(v: f64) -> Json {
    json!(v.round() as i64)
}

/// `t` in frames; AE's whole frames stay whole.
fn frames(t: Time, fps: f64) -> f64 {
    let f = t.as_seconds() * fps;
    if (f - f.round()).abs() < 1e-6 {
        f.round()
    } else {
        f
    }
}

fn layers(comp: &PrimTree) -> &[PrimTree] {
    kids(comp, "layers")
}

fn kids<'a>(prim: &'a PrimTree, container: &str) -> &'a [PrimTree] {
    prim.children
        .iter()
        .find(|c| c.name == container)
        .map_or(&[], |c| c.children.as_slice())
}

fn setting<'a>(prim: &'a PrimTree, name: &str) -> Option<&'a Value> {
    prim.spec.attrs.get(name)?.value.as_ref()
}

fn text_setting(prim: &PrimTree, name: &str) -> Option<String> {
    setting(prim, name)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn prim_ref<'a>(prim: &'a PrimTree, name: &str) -> Option<&'a str> {
    setting(prim, name)
        .and_then(Value::as_prim_ref)
        .map(|p| p.as_str())
}

fn number(prim: &PrimTree, name: &str) -> Option<f64> {
    setting(prim, name).and_then(Value::as_f64)
}

fn flag(prim: &PrimTree, name: &str) -> bool {
    setting(prim, name).and_then(Value::as_bool) == Some(true)
}

fn display_name(prim: &PrimTree) -> String {
    text_setting(prim, "name").unwrap_or_else(|| prim.name.replace('_', " "))
}

/// The property at an AE matchName path. One the document leaves out (BAE
/// keeps only what was set) has BAE's default, in AE's words.
fn prop<'a>(prim: &'a PrimTree, path: &[&str]) -> Option<Cow<'a, AttrSpec>> {
    let default = || {
        let ty = prim.spec.prim_type.as_ref()?;
        let segments: Vec<Segment> = path.iter().map(|m| Segment::new(*m)).collect();
        let m = mapping::property(ty.as_str(), &segments)?;
        let v = bae_model::schema::attr_def(ty, m.attr)?
            .default
            .to_value()?;
        Some(m.conv.export(&v).unwrap_or(v))
    };
    match prim.spec.attrs.get(&names::encode_names(path)) {
        // Only an expression: the value under it is the default.
        Some(spec) if spec.value.is_none() && spec.keyframes.is_empty() => {
            let mut spec = spec.clone();
            spec.value = default();
            Some(Cow::Owned(spec))
        }
        Some(spec) => Some(Cow::Borrowed(spec)),
        None => Some(Cow::Owned(AttrSpec::with_value(default()?))),
    }
}

/// A static numeric property as an integer (AE menus: 1-based).
fn static_int(item: &PrimTree, match_name: &str) -> Option<i64> {
    let p = prop(item, &[match_name])?;
    p.value.as_ref()?.as_f64().map(|f| f.round() as i64)
}

/// Lottie blend mode numbers of AE's modes.
const BLEND: &[(&str, i32)] = &[
    ("normal", 0),
    ("multiply", 1),
    ("screen", 2),
    ("overlay", 3),
    ("darken", 4),
    ("lighten", 5),
    ("color_dodge", 6),
    ("color_burn", 7),
    ("hard_light", 8),
    ("soft_light", 9),
    ("difference", 10),
    ("exclusion", 11),
    ("hue", 12),
    ("saturation", 13),
    ("color", 14),
    ("luminosity", 15),
    ("add", 16),
    ("linear_dodge", 16),
    ("hard_mix", 17),
];

const TRANSFORM: &str = "ADBE Transform Group";

/// How a property's values look in Lottie.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// A number, a path, anything as it is.
    Plain,
    /// `n` numbers.
    Vector(usize),
    /// `n` numbers with spatial tangents (position).
    Spatial(usize),
    /// An orientation: its eases count whole turns from key to key.
    Turn,
    /// RGBA 0–1.
    Color,
}

impl Kind {
    fn dims(self) -> usize {
        match self {
            Kind::Vector(n) | Kind::Spatial(n) => n,
            Kind::Turn => 3,
            Kind::Color => 4,
            Kind::Plain => 1,
        }
    }
}

/// Where a property's key times start: Lottie counts a layer's keys from
/// its start time.
#[derive(Clone, Copy)]
struct Clock {
    fps: f64,
    start: Time,
}

impl Clock {
    fn key(&self, t: Time) -> f64 {
        frames(t.saturating_sub(self.start), self.fps)
    }
}

struct Exporter<'a> {
    doc: &'a Interchange,
    comps: &'a PrimTree,
    /// The main comp's rate: Lottie counts every comp in it.
    fps: f64,
    assets: Vec<Json>,
    /// `/comps/...` or `/assets/...` → Lottie asset id.
    asset_ids: HashMap<String, String>,
    fonts: BTreeMap<String, Json>,
    report: Vec<ReportItem>,
}

impl<'a> Exporter<'a> {
    fn left_out(&mut self, path: &str, what: &str) {
        self.report.push(ReportItem {
            code: "lottie_unsupported".into(),
            path: Some(path.into()),
            message: Some(what.into()),
            ..ReportItem::default()
        });
    }

    /// A comp's layers, top first (as AE and bodymovin), and whether any is 3D.
    fn comp_layers(&mut self, comp: &PrimTree, path: &str) -> (Vec<Json>, bool) {
        let list = layers(comp);
        let index: HashMap<String, usize> = list
            .iter()
            .enumerate()
            .map(|(i, l)| (format!("{path}/layers/{}", l.name), i + 1))
            .collect();
        let mattes: Vec<&str> = list
            .iter()
            .filter(|l| text_setting(l, "track_matte").is_some_and(|m| m != "none"))
            .filter_map(|l| prim_ref(l, "track_matte_layer"))
            .collect();
        let (_, duration, size) = comp_info(comp);
        let mut out = Vec::new();
        for (i, layer) in list.iter().enumerate() {
            let lpath = format!("{path}/layers/{}", layer.name);
            if let Some(mut l) = self.layer(layer, &lpath, i + 1, &index, size, duration) {
                if mattes.contains(&lpath.as_str()) {
                    l.insert("td".into(), json!(1));
                }
                out.push(Json::Object(l));
            }
        }
        (out, list.iter().any(|l| flag(l, "three_d")))
    }

    fn layer(
        &mut self,
        layer: &PrimTree,
        path: &str,
        ind: usize,
        index: &HashMap<String, usize>,
        comp_size: [f64; 2],
        comp_end: Time,
    ) -> Option<Map<String, Json>> {
        let kind = text_setting(layer, "kind").unwrap_or_default();
        let source = prim_ref(layer, "source").map(str::to_owned);
        if flag(layer, "guide") {
            // Guide layers do not render (AE skips them in renders too).
            return None;
        }
        let ty = match kind.as_str() {
            "pre_comp" => 0,
            "solid" => 1,
            "footage" if source.as_deref().is_some_and(|s| self.is_image(s)) => 2,
            "null" => 3,
            "shape" => 4,
            "text" => 5,
            "camera" => 13,
            _ => {
                self.left_out(path, &format!("{kind} layer"));
                return None;
            }
        };
        let fps = self.fps;
        let time = |name: &str| setting(layer, name).and_then(Value::as_time);
        let start = time("start_time").unwrap_or(Time::ZERO);
        let clock = Clock { fps, start };
        let three_d = flag(layer, "three_d");
        let mut l = Map::new();
        l.insert("ddd".into(), json!(i32::from(three_d)));
        l.insert("ind".into(), json!(ind));
        l.insert("ty".into(), json!(ty));
        l.insert("nm".into(), json!(display_name(layer)));
        if let Some(i) = prim_ref(layer, "parent").and_then(|p| index.get(p)) {
            l.insert("parent".into(), json!(i));
        }
        let stretch = number(layer, "stretch").unwrap_or(100.0);
        if stretch != 100.0 {
            l.insert("sr".into(), json!(stretch / 100.0));
        }
        let ks = self.transform(layer, path, clock, three_d);
        l.insert("ks".into(), ks);
        let along_path = text_setting(layer, "auto_orient").as_deref() == Some("along_path");
        l.insert("ao".into(), json!(i32::from(along_path)));
        l.insert(
            "ip".into(),
            json!(frames(time("in_point").unwrap_or(start), fps)),
        );
        let out_point = time("out_point").unwrap_or(comp_end);
        l.insert("op".into(), json!(frames(out_point, fps)));
        l.insert("st".into(), json!(frames(start, fps)));
        let mode = text_setting(layer, "blend_mode").unwrap_or_else(|| "normal".into());
        let bm = BLEND.iter().find(|(m, _)| *m == mode).map(|(_, n)| *n);
        if bm.is_none() {
            self.left_out(path, &format!("blend mode {mode} (Normal used)"));
        }
        l.insert("bm".into(), json!(bm.unwrap_or(0)));
        if setting(layer, "enabled").and_then(Value::as_bool) == Some(false) {
            l.insert("hd".into(), json!(true));
        }
        let matte = text_setting(layer, "track_matte").unwrap_or_default();
        let tt = match matte.as_str() {
            "alpha" => Some(1),
            "alpha_inverted" => Some(2),
            "luma" => Some(3),
            "luma_inverted" => Some(4),
            _ => None,
        };
        // Only with its matte layer: a type without one does nothing (AE
        // 2023+), while Lottie would matte with the layer above.
        if let Some(tt) = tt
            && let Some(i) = prim_ref(layer, "track_matte_layer").and_then(|p| index.get(p))
        {
            l.insert("tt".into(), json!(tt));
            l.insert("tp".into(), json!(i));
        }
        let masks = self.masks(layer, path, clock);
        if !masks.is_empty() {
            l.insert("hasMask".into(), json!(true));
            l.insert("masksProperties".into(), Json::Array(masks));
        }
        if flag(layer, "adjustment_layer") {
            self.left_out(path, "adjustment layer (drawn as a normal layer)");
        }
        for fx in kids(layer, "effects") {
            let name = text_setting(fx, "match_name").unwrap_or_else(|| display_name(fx));
            self.left_out(
                &format!("{path}/effects/{}", fx.name),
                &format!("effect {name}"),
            );
        }
        match ty {
            0 => {
                let src = source.unwrap_or_default();
                let id = self.precomp(&src);
                l.insert("refId".into(), json!(id));
                let size = self.comp(&src).map_or(comp_size, |c| comp_info(c).2);
                l.insert("w".into(), px(size[0]));
                l.insert("h".into(), px(size[1]));
                if flag(layer, "time_remap_enabled")
                    && let Some(tm) = prop(layer, &["ADBE Time Remapping"])
                {
                    let tm = self.animated(&tm, clock, Kind::Plain, path);
                    l.insert("tm".into(), tm);
                }
            }
            1 => {
                let asset = source.as_deref().and_then(|s| self.asset(s));
                let color = asset
                    .and_then(|a| match setting(a, "solid_color") {
                        Some(Value::Color(c)) => Some(*c),
                        _ => None,
                    })
                    .unwrap_or([0.5, 0.5, 0.5, 1.0]);
                let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    byte(color[0]),
                    byte(color[1]),
                    byte(color[2])
                );
                l.insert("sc".into(), json!(hex));
                let size =
                    |n: &str, i: usize| asset.and_then(|a| number(a, n)).unwrap_or(comp_size[i]);
                l.insert("sw".into(), px(size("width", 0)));
                l.insert("sh".into(), px(size("height", 1)));
            }
            2 => {
                let id = self.image(source.as_deref().unwrap_or_default());
                l.insert("refId".into(), json!(id));
            }
            4 => {
                let shapes =
                    self.shapes(kids(layer, "contents"), &format!("{path}/contents"), clock);
                l.insert("shapes".into(), Json::Array(shapes));
            }
            5 => {
                let t = self.text(layer, path, clock);
                l.insert("t".into(), t);
            }
            13 => {
                let zoom = prop(layer, &["ADBE Camera Options Group", "ADBE Camera Zoom"]);
                let pe = match zoom {
                    Some(z) => self.animated(&z, clock, Kind::Plain, path),
                    None => json!({"a": 0, "k": 1777.8}),
                };
                l.insert("pe".into(), pe);
            }
            _ => {}
        }
        Some(l)
    }

    fn comp(&self, path: &str) -> Option<&'a PrimTree> {
        let name = path.strip_prefix("/comps/")?;
        self.comps.children.iter().find(|c| c.name == name)
    }

    fn asset(&self, path: &str) -> Option<&'a PrimTree> {
        let name = path.strip_prefix("/assets/")?;
        self.doc
            .root("assets")?
            .children
            .iter()
            .find(|c| c.name == name)
    }

    fn asset_file(&self, path: &str) -> Option<String> {
        let a = self.asset(path)?;
        text_setting(a, "file:relative").or_else(|| text_setting(a, "file:original"))
    }

    fn is_image(&self, path: &str) -> bool {
        self.asset_file(path).is_some_and(|f| {
            let f = f.to_ascii_lowercase();
            [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"]
                .iter()
                .any(|e| f.ends_with(e))
        })
    }

    /// A pre-comp as a Lottie asset (once).
    fn precomp(&mut self, path: &str) -> String {
        if let Some(id) = self.asset_ids.get(path) {
            return id.clone();
        }
        let id = format!("comp_{}", self.asset_ids.len());
        self.asset_ids.insert(path.to_owned(), id.clone());
        if let Some(comp) = self.comp(path) {
            let (layers, _) = self.comp_layers(comp, path);
            self.assets
                .push(json!({"id": id, "nm": display_name(comp), "layers": layers}));
        }
        id
    }

    /// An image file as a Lottie asset, referenced by path (not embedded).
    fn image(&mut self, path: &str) -> String {
        if let Some(id) = self.asset_ids.get(path) {
            return id.clone();
        }
        let id = format!("image_{}", self.asset_ids.len());
        self.asset_ids.insert(path.to_owned(), id.clone());
        let file = self.asset_file(path).unwrap_or_default();
        let (dir, name) = match file.rfind('/') {
            Some(i) => (file[..=i].to_owned(), file[i + 1..].to_owned()),
            None => (String::new(), file),
        };
        let size = |n: &str| self.asset(path).and_then(|a| number(a, n)).unwrap_or(0.0);
        let asset = json!({"id": id, "w": px(size("width")), "h": px(size("height")), "u": dir, "p": name, "e": 0});
        self.assets.push(asset);
        id
    }

    /// The layer transform (`ks`); 3 values per point, as bodymovin writes.
    fn transform(&mut self, layer: &PrimTree, path: &str, clock: Clock, three_d: bool) -> Json {
        let mut ks = Map::new();
        let get = |name: &str| prop(layer, &[TRANSFORM, name]);
        for (key, name, kind) in [
            ("a", "ADBE Anchor Point", Kind::Vector(3)),
            ("s", "ADBE Scale", Kind::Vector(3)),
            ("o", "ADBE Opacity", Kind::Plain),
        ] {
            if let Some(p) = get(name) {
                let v = self.animated(&p, clock, kind, path);
                ks.insert(key.into(), v);
            }
        }
        if flag(layer, "transform:separate_dimensions") {
            let mut p = Map::new();
            p.insert("s".into(), json!(true));
            for (key, name) in [
                ("x", "ADBE Position_0"),
                ("y", "ADBE Position_1"),
                ("z", "ADBE Position_2"),
            ] {
                if (key != "z" || three_d)
                    && let Some(v) = get(name)
                {
                    let v = self.animated(&v, clock, Kind::Plain, path);
                    p.insert(key.into(), v);
                }
            }
            ks.insert("p".into(), Json::Object(p));
        } else if let Some(p) = get("ADBE Position") {
            let v = self.animated(&p, clock, Kind::Spatial(3), path);
            ks.insert("p".into(), v);
        }
        if three_d {
            for (key, name) in [
                ("rx", "ADBE Rotate X"),
                ("ry", "ADBE Rotate Y"),
                ("rz", "ADBE Rotate Z"),
            ] {
                if let Some(p) = get(name) {
                    let v = self.animated(&p, clock, Kind::Plain, path);
                    ks.insert(key.into(), v);
                }
            }
            if let Some(p) = get("ADBE Orientation") {
                let v = self.animated(&p, clock, Kind::Turn, path);
                ks.insert("or".into(), v);
            }
        } else if let Some(p) = get("ADBE Rotate Z") {
            let v = self.animated(&p, clock, Kind::Plain, path);
            ks.insert("r".into(), v);
        }
        Json::Object(ks)
    }

    fn masks(&mut self, layer: &PrimTree, path: &str, clock: Clock) -> Vec<Json> {
        let mut out = Vec::new();
        for mask in kids(layer, "masks") {
            let mpath = format!("{path}/masks/{}", mask.name);
            let mode = match text_setting(mask, "mode").as_deref() {
                Some("none") => "n",
                Some("subtract") => "s",
                Some("intersect") => "i",
                Some("lighten") => "l",
                Some("darken") => "d",
                Some("difference") => "f",
                _ => "a",
            };
            let mut m = Map::new();
            m.insert("inv".into(), json!(flag(mask, "inverted")));
            m.insert("mode".into(), json!(mode));
            m.insert("nm".into(), json!(display_name(mask)));
            for (key, name) in [
                ("pt", "ADBE Mask Shape"),
                ("o", "ADBE Mask Opacity"),
                ("x", "ADBE Mask Offset"),
            ] {
                if let Some(p) = prop(mask, &[name]) {
                    let v = self.animated(&p, clock, Kind::Plain, &mpath);
                    m.insert(key.into(), v);
                }
            }
            let feathered = prop(mask, &["ADBE Mask Feather"]).is_some_and(|f| {
                !f.keyframes.is_empty()
                    || f.value
                        .as_ref()
                        .is_some_and(|v| numbers(v).iter().any(|x| *x != 0.0))
            });
            if feathered {
                self.left_out(&mpath, "mask feather");
            }
            out.push(Json::Object(m));
        }
        out
    }

    /// Shape contents (AE order) as Lottie shape items.
    fn shapes(&mut self, items: &[PrimTree], path: &str, clock: Clock) -> Vec<Json> {
        let mut out = Vec::new();
        for item in items {
            let ipath = format!("{path}/{}", item.name);
            let mut s = Map::new();
            s.insert("nm".into(), json!(display_name(item)));
            if setting(item, "enabled").and_then(Value::as_bool) == Some(false) {
                s.insert("hd".into(), json!(true));
            }
            let mn = text_setting(item, "match_name").unwrap_or_default();
            let int = |m: &str, default: i64| json!(static_int(item, m).unwrap_or(default));
            let fields: &[(&str, &str, Kind)] = match mn.as_str() {
                "ADBE Vector Group" => {
                    s.insert("ty".into(), json!("gr"));
                    let inner = format!("{ipath}/contents");
                    let mut it = self.shapes(kids(item, "contents"), &inner, clock);
                    s.insert("np".into(), json!(it.len()));
                    it.push(self.group_transform(item, &ipath, clock));
                    s.insert("it".into(), Json::Array(it));
                    out.push(Json::Object(s));
                    continue;
                }
                "ADBE Vector Shape - Group" => {
                    s.insert("ty".into(), json!("sh"));
                    &[("ks", "ADBE Vector Shape", Kind::Plain)]
                }
                "ADBE Vector Shape - Rect" => {
                    s.insert("ty".into(), json!("rc"));
                    &[
                        ("p", "ADBE Vector Rect Position", Kind::Vector(2)),
                        ("s", "ADBE Vector Rect Size", Kind::Vector(2)),
                        ("r", "ADBE Vector Rect Roundness", Kind::Plain),
                    ]
                }
                "ADBE Vector Shape - Ellipse" => {
                    s.insert("ty".into(), json!("el"));
                    &[
                        ("p", "ADBE Vector Ellipse Position", Kind::Vector(2)),
                        ("s", "ADBE Vector Ellipse Size", Kind::Vector(2)),
                    ]
                }
                "ADBE Vector Shape - Star" => {
                    s.insert("ty".into(), json!("sr"));
                    s.insert("sy".into(), int("ADBE Vector Star Type", 1));
                    &[
                        ("pt", "ADBE Vector Star Points", Kind::Plain),
                        ("p", "ADBE Vector Star Position", Kind::Vector(2)),
                        ("r", "ADBE Vector Star Rotation", Kind::Plain),
                        ("ir", "ADBE Vector Star Inner Radius", Kind::Plain),
                        ("is", "ADBE Vector Star Inner Roundess", Kind::Plain),
                        ("or", "ADBE Vector Star Outer Radius", Kind::Plain),
                        ("os", "ADBE Vector Star Outer Roundess", Kind::Plain),
                    ]
                }
                "ADBE Vector Graphic - Fill" => {
                    s.insert("ty".into(), json!("fl"));
                    s.insert("r".into(), int("ADBE Vector Fill Rule", 1));
                    &[
                        ("c", "ADBE Vector Fill Color", Kind::Color),
                        ("o", "ADBE Vector Fill Opacity", Kind::Plain),
                    ]
                }
                "ADBE Vector Graphic - Stroke" | "ADBE Vector Graphic - G-Stroke" => {
                    let gradient = mn.ends_with("G-Stroke");
                    s.insert("ty".into(), json!(if gradient { "gs" } else { "st" }));
                    s.insert("lc".into(), int("ADBE Vector Stroke Line Cap", 1));
                    s.insert("lj".into(), int("ADBE Vector Stroke Line Join", 1));
                    if let Some(ml) = static_int(item, "ADBE Vector Stroke Miter Limit") {
                        s.insert("ml".into(), json!(ml));
                    }
                    if gradient {
                        self.gradient(item, &ipath, clock, &mut s);
                    }
                    let mut dashes = Vec::new();
                    for (kind, name, mn) in [
                        ("d", "dash", "ADBE Vector Stroke Dash 1"),
                        ("g", "gap", "ADBE Vector Stroke Gap 1"),
                        ("d", "dash2", "ADBE Vector Stroke Dash 2"),
                        ("g", "gap2", "ADBE Vector Stroke Gap 2"),
                        ("d", "dash3", "ADBE Vector Stroke Dash 3"),
                        ("g", "gap3", "ADBE Vector Stroke Gap 3"),
                        ("o", "offset", "ADBE Vector Stroke Offset"),
                    ] {
                        // An offset alone does nothing.
                        if (kind != "o" || !dashes.is_empty())
                            && let Some(p) = prop(item, &["ADBE Vector Stroke Dashes", mn])
                        {
                            let v = self.animated(&p, clock, Kind::Plain, &ipath);
                            dashes.push(json!({"n": kind, "nm": name, "v": v}));
                        }
                    }
                    if !dashes.is_empty() {
                        s.insert("d".into(), Json::Array(dashes));
                    }
                    let set = |group: &str, mn: &str| {
                        prop(item, &[group, mn]).is_some_and(|p| {
                            crate::import::is_authored(&p)
                                || p.value.as_ref().and_then(Value::as_f64) != Some(0.0)
                        })
                    };
                    // Lottie has no place for these.
                    if [
                        "ADBE Vector Taper Start Length",
                        "ADBE Vector Taper End Length",
                        "ADBE Vector Taper StartWidthPx",
                        "ADBE Vector Taper EndWidthPx",
                    ]
                    .iter()
                    .any(|mn| set("ADBE Vector Stroke Taper", mn))
                    {
                        self.left_out(&ipath, "stroke taper");
                    }
                    if set("ADBE Vector Stroke Wave", "ADBE Vector Taper Wave Amount") {
                        self.left_out(&ipath, "stroke wave");
                    }
                    if gradient {
                        &[
                            ("o", "ADBE Vector Stroke Opacity", Kind::Plain),
                            ("w", "ADBE Vector Stroke Width", Kind::Plain),
                        ]
                    } else {
                        &[
                            ("c", "ADBE Vector Stroke Color", Kind::Color),
                            ("o", "ADBE Vector Stroke Opacity", Kind::Plain),
                            ("w", "ADBE Vector Stroke Width", Kind::Plain),
                        ]
                    }
                }
                "ADBE Vector Graphic - G-Fill" => {
                    s.insert("ty".into(), json!("gf"));
                    s.insert("r".into(), int("ADBE Vector Fill Rule", 1));
                    self.gradient(item, &ipath, clock, &mut s);
                    &[("o", "ADBE Vector Fill Opacity", Kind::Plain)]
                }
                "ADBE Vector Filter - Trim" => {
                    s.insert("ty".into(), json!("tm"));
                    s.insert("m".into(), int("ADBE Vector Trim Type", 1));
                    &[
                        ("s", "ADBE Vector Trim Start", Kind::Plain),
                        ("e", "ADBE Vector Trim End", Kind::Plain),
                        ("o", "ADBE Vector Trim Offset", Kind::Plain),
                    ]
                }
                "ADBE Vector Filter - RC" => {
                    s.insert("ty".into(), json!("rd"));
                    &[("r", "ADBE Vector RoundCorner Radius", Kind::Plain)]
                }
                "ADBE Vector Filter - Merge" => {
                    s.insert("ty".into(), json!("mm"));
                    s.insert("mm".into(), int("ADBE Vector Merge Type", 1));
                    &[]
                }
                "ADBE Vector Filter - Offset" => {
                    s.insert("ty".into(), json!("op"));
                    s.insert("lj".into(), int("ADBE Vector Offset Line Join", 1));
                    &[
                        ("a", "ADBE Vector Offset Amount", Kind::Plain),
                        ("ml", "ADBE Vector Offset Miter Limit", Kind::Plain),
                    ]
                }
                "ADBE Vector Filter - PB" => {
                    s.insert("ty".into(), json!("pb"));
                    &[("a", "ADBE Vector PuckerBloat Amount", Kind::Plain)]
                }
                "ADBE Vector Filter - Twist" => {
                    s.insert("ty".into(), json!("tw"));
                    &[
                        ("a", "ADBE Vector Twist Angle", Kind::Plain),
                        ("c", "ADBE Vector Twist Center", Kind::Vector(2)),
                    ]
                }
                "ADBE Vector Filter - Zigzag" => {
                    s.insert("ty".into(), json!("zz"));
                    &[
                        ("s", "ADBE Vector Zigzag Size", Kind::Plain),
                        ("r", "ADBE Vector Zigzag Detail", Kind::Plain),
                        ("pt", "ADBE Vector Zigzag Points", Kind::Plain),
                    ]
                }
                "ADBE Vector Filter - Repeater" => {
                    s.insert("ty".into(), json!("rp"));
                    s.insert("m".into(), int("ADBE Vector Repeater Order", 1));
                    let mut tr = Map::new();
                    tr.insert("ty".into(), json!("tr"));
                    let group = "ADBE Vector Repeater Transform";
                    for (key, name, kind) in [
                        ("a", "ADBE Vector Repeater Anchor", Kind::Vector(2)),
                        ("p", "ADBE Vector Repeater Position", Kind::Vector(2)),
                        ("s", "ADBE Vector Repeater Scale", Kind::Vector(2)),
                        ("r", "ADBE Vector Repeater Rotation", Kind::Plain),
                        ("so", "ADBE Vector Repeater Opacity 1", Kind::Plain),
                        ("eo", "ADBE Vector Repeater Opacity 2", Kind::Plain),
                    ] {
                        if let Some(p) = prop(item, &[group, name]) {
                            let v = self.animated(&p, clock, kind, &ipath);
                            tr.insert(key.into(), v);
                        }
                    }
                    s.insert("tr".into(), Json::Object(tr));
                    &[
                        ("c", "ADBE Vector Repeater Copies", Kind::Plain),
                        ("o", "ADBE Vector Repeater Offset", Kind::Plain),
                    ]
                }
                other => {
                    let what = if other.is_empty() {
                        item.spec
                            .prim_type
                            .as_ref()
                            .map_or("item", PrimType::as_str)
                            .to_owned()
                    } else {
                        other.to_owned()
                    };
                    self.left_out(&ipath, &format!("shape item {what}"));
                    continue;
                }
            };
            if mn.starts_with("ADBE Vector Shape - ") {
                s.insert("d".into(), int("ADBE Vector Shape Direction", 1));
            }
            for (key, name, kind) in fields {
                if let Some(p) = prop(item, &[name]) {
                    let v = self.animated(&p, clock, *kind, &ipath);
                    s.insert((*key).into(), v);
                }
            }
            out.push(Json::Object(s));
        }
        out
    }

    /// Gradient fields of a gradient fill or stroke.
    fn gradient(&mut self, item: &PrimTree, path: &str, clock: Clock, s: &mut Map<String, Json>) {
        s.insert(
            "t".into(),
            json!(static_int(item, "ADBE Vector Grad Type").unwrap_or(1)),
        );
        for (key, name, kind) in [
            ("s", "ADBE Vector Grad Start Pt", Kind::Vector(2)),
            ("e", "ADBE Vector Grad End Pt", Kind::Vector(2)),
            ("h", "ADBE Vector Grad HiLite Length", Kind::Plain),
            ("a", "ADBE Vector Grad HiLite Angle", Kind::Plain),
        ] {
            if let Some(p) = prop(item, &[name]) {
                let v = self.animated(&p, clock, kind, path);
                s.insert(key.into(), v);
            }
        }
        let setting = |name: &str| {
            item.spec
                .attrs
                .get(name)
                .and_then(|a| a.value.as_ref())
                .and_then(Value::as_f64)
                .map(|n| n.max(0.0) as usize)
        };
        let mut stops = setting(GRAD_STOPS).unwrap_or(2);
        let opacity = setting(GRAD_OPACITY_STOPS).unwrap_or(0);
        let colors = match prop(item, &[GRAD_COLORS]) {
            // Lottie has no midpoints: gaps whose midpoint is not 50 % get
            // stops on AE's curve.
            Some(p) if opacity > 0 => {
                let mut p = p.into_owned();
                let parse = |v: &Value| match v {
                    Value::FloatList(l) => Some(GradientColors::parse(l, stops, opacity)),
                    _ => None,
                };
                let values = || p.value.iter().chain(p.keyframes.values().map(|k| &k.value));
                // As many stops in every key.
                let curved = values().filter_map(parse).any(|g| g.has_midpoints());
                let extra = if curved { MIDPOINT_STOPS } else { 0 };
                let mut baked = stops;
                let mut bake = |v: &mut Value| {
                    if let Some(g) = parse(v) {
                        let (flat, n) = g.baked(extra);
                        (*v, baked) = (Value::FloatList(flat), n);
                    }
                };
                if let Some(v) = &mut p.value {
                    bake(v);
                }
                for k in p.keyframes.values_mut() {
                    bake(&mut k.value);
                }
                stops = baked;
                self.animated(&p, clock, Kind::Plain, path)
            }
            Some(p) => self.animated(&p, clock, Kind::Plain, path),
            None => {
                self.left_out(path, "gradient colors (black to white used)");
                json!({"a": 0, "k": [0, 0, 0, 0, 1, 1, 1, 1]})
            }
        };
        s.insert("g".into(), json!({"p": stops, "k": colors}));
    }

    fn group_transform(&mut self, group: &PrimTree, path: &str, clock: Clock) -> Json {
        let mut tr = Map::new();
        tr.insert("ty".into(), json!("tr"));
        tr.insert("nm".into(), json!("Transform"));
        let t = "ADBE Vector Transform Group";
        for (key, name, kind) in [
            ("a", "ADBE Vector Anchor", Kind::Vector(2)),
            ("p", "ADBE Vector Position", Kind::Spatial(2)),
            ("s", "ADBE Vector Scale", Kind::Vector(2)),
            ("r", "ADBE Vector Rotation", Kind::Plain),
            ("o", "ADBE Vector Group Opacity", Kind::Plain),
            ("sk", "ADBE Vector Skew", Kind::Plain),
            ("sa", "ADBE Vector Skew Axis", Kind::Plain),
        ] {
            let v = match prop(group, &[t, name]) {
                Some(p) => self.animated(&p, clock, kind, path),
                // Players expect every field of a group transform.
                None => match key {
                    "s" => json!({"a": 0, "k": [100, 100]}),
                    "o" => json!({"a": 0, "k": 100}),
                    "a" | "p" => json!({"a": 0, "k": [0, 0]}),
                    _ => json!({"a": 0, "k": 0}),
                },
            };
            tr.insert(key.into(), v);
        }
        Json::Object(tr)
    }

    /// A text layer: Source Text (each keyframe a document), no animators.
    fn text(&mut self, layer: &PrimTree, path: &str, clock: Clock) -> Json {
        let mut keys = Vec::new();
        if let Some(src) = prop(layer, &["ADBE Text Properties", "ADBE Text Document"]) {
            if src.keyframes.is_empty() {
                if let Some(Value::TextDocument(d)) = &src.value {
                    keys.push(json!({"s": self.text_doc(d, path), "t": 0}));
                }
            } else {
                for (t, k) in &src.keyframes {
                    if let Value::TextDocument(d) = &k.value {
                        keys.push(json!({"s": self.text_doc(d, path), "t": clock.key(*t)}));
                    }
                }
            }
        }
        if !kids(layer, "animators").is_empty() {
            self.left_out(path, "text animators");
        }
        let on_path = prop(
            layer,
            &[
                "ADBE Text Properties",
                "ADBE Text Path Options",
                "ADBE Text Path",
            ],
        )
        .and_then(|p| p.value.as_ref().and_then(Value::as_f64))
        .is_some_and(|m| m > 0.0);
        if on_path {
            self.left_out(path, "text on a path");
        }
        json!({
            "d": {"k": keys},
            "p": {},
            "m": {"g": 1, "a": {"a": 0, "k": [0, 0]}},
            "a": [],
        })
    }

    fn text_doc(&mut self, d: &TextDocument, path: &str) -> Json {
        let st = &d.style;
        if d.runs.len() > 1 {
            self.left_out(path, "several text styles in one layer (the first is used)");
        }
        let font = st.font.clone();
        self.fonts.entry(font.clone()).or_insert_with(|| {
            let (family, style) = match font.split_once('-') {
                Some((f, s)) => (f.to_owned(), s.to_owned()),
                None => (font.clone(), "Regular".to_owned()),
            };
            json!({"fName": font, "fFamily": family, "fStyle": style, "fOrigin": "n", "fPath": "", "fWeight": "", "ascent": 75})
        });
        let justify = match d.paragraph.justification.as_str() {
            "right" => 1,
            "center" => 2,
            "justify_last_left" => 3,
            "justify_last_right" => 4,
            "justify_last_center" => 5,
            "justify_all" => 6,
            _ => 0,
        };
        let rgb = |c: [f64; 4]| json!([c[0], c[1], c[2]]);
        let mut doc = json!({
            "s": st.font_size,
            "f": font,
            "t": d.text.replace('\n', "\r"),
            "j": justify,
            "tr": st.tracking,
            "lh": st.leading.unwrap_or(st.font_size * 1.2),
            "ls": st.baseline_shift,
            "fc": rgb(st.fill_color),
        });
        if let Some(sc) = st.stroke_color {
            doc["sc"] = rgb(sc);
            doc["sw"] = json!(st.stroke_width);
            doc["of"] = json!(st.stroke_over_fill);
        }
        if st.all_caps || st.small_caps {
            doc["ca"] = json!(if st.all_caps { 1 } else { 2 });
        }
        if let Some(size) = d.box_size {
            doc["sz"] = json!(size);
            doc["ps"] = json!(d.box_position.unwrap_or([0.0, 0.0]));
        }
        doc
    }

    /// A property: `{"a": 0, "k": value}`, or keyframes with Lottie's ease handles.
    fn animated(&mut self, spec: &AttrSpec, clock: Clock, kind: Kind, path: &str) -> Json {
        let mut out = Map::new();
        if spec.keyframes.is_empty() {
            out.insert("a".into(), json!(0));
            let v = spec.value.as_ref().map_or(Json::Null, |v| value(v, kind));
            out.insert("k".into(), v);
        } else {
            out.insert("a".into(), json!(1));
            out.insert(
                "k".into(),
                Json::Array(keyframes(&spec.keyframes, clock, kind)),
            );
        }
        if let Some(e) = &spec.expression
            && e.enabled
        {
            out.insert("x".into(), json!(e.source));
            self.left_out(
                path,
                "expression (only players that run expressions show it)",
            );
        }
        Json::Object(out)
    }
}

/// A value as Lottie writes it.
fn value(v: &Value, kind: Kind) -> Json {
    let fit = |a: &[f64]| -> Json {
        let n = kind.dims();
        let mut out: Vec<f64> = a.iter().copied().take(n).collect();
        out.resize(n, 0.0);
        json!(out)
    };
    match v {
        Value::Float(f) if kind.dims() > 1 => fit(&[*f]),
        Value::Float(f) => json!(f),
        Value::Int(i) => json!(i),
        Value::Bool(b) => json!(i32::from(*b)),
        Value::Vec2(a) => fit(a),
        Value::Vec3(a) => fit(a),
        Value::Color(c) => fit(c),
        Value::FloatList(l) => json!(l),
        Value::Time(t) => json!(t.as_seconds()),
        Value::Bezier(b) => {
            let pts = |list: &[[f64; 2]]| json!(list);
            json!({
                "c": b.closed,
                "v": pts(&b.vertices),
                "i": pts(&b.in_tangents),
                "o": pts(&b.out_tangents),
            })
        }
        other => serde_json::to_value(other).unwrap(),
    }
}

/// The numbers of a value (for ease slopes).
fn numbers(v: &Value) -> Vec<f64> {
    match v {
        Value::Float(f) => vec![*f],
        Value::Int(i) => vec![*i as f64],
        Value::Vec2(a) => a.to_vec(),
        Value::Vec3(a) => a.to_vec(),
        Value::Color(c) => c.to_vec(),
        Value::FloatList(l) => l.clone(),
        _ => Vec::new(),
    }
}

/// AE keyframes as Lottie keyframes: `s` the value (always in an array),
/// `h` a hold, `o` / `i` the segment's ease handles, `to` / `ti` spatial
/// tangents.
fn keyframes(keys: &BTreeMap<Time, Keyframe>, clock: Clock, kind: Kind) -> Vec<Json> {
    let list: Vec<(&Time, &Keyframe)> = keys.iter().collect();
    let mut out = Vec::new();
    for (i, (t, k)) in list.iter().enumerate() {
        let mut key = Map::new();
        key.insert("t".into(), json!(clock.key(**t)));
        let s = value(&k.value, kind);
        key.insert("s".into(), if s.is_array() { s } else { json!([s]) });
        if let Some((t1, next)) = list.get(i + 1) {
            if k.interp_out == Interpolation::Hold {
                key.insert("h".into(), json!(1));
            } else {
                let (o, inn) = handles(k, next, (**t1 - **t).as_seconds(), kind);
                key.insert("o".into(), o);
                key.insert("i".into(), inn);
            }
            if let Kind::Spatial(n) = kind {
                let to = k.spatial_out.unwrap_or_default();
                let ti = next.spatial_in.unwrap_or_default();
                key.insert("to".into(), json!(&to[..n]));
                key.insert("ti".into(), json!(&ti[..n]));
            }
        }
        out.push(Json::Object(key));
    }
    out
}

/// The out handle of `a` and the in handle of `b`, from AE's temporal eases
/// (bodymovin's rule): x = influence, y = speed × influence × duration / change.
fn handles(a: &Keyframe, b: &Keyframe, seconds: f64, kind: Kind) -> (Json, Json) {
    let va = numbers(&a.value);
    let vb = numbers(&b.value);
    // One ease per dimension (scale, size …), or one for the whole value
    // (spatial properties, colors): then the change is the distance.
    let per_dim = matches!(kind, Kind::Vector(_)) && a.ease_out.len() > 1;
    let n = if per_dim {
        va.len().min(vb.len()).max(1)
    } else {
        1
    };
    let change = |d: usize| -> f64 {
        if per_dim || va.len() <= 1 {
            vb.get(d).copied().unwrap_or(0.0) - va.get(d).copied().unwrap_or(0.0)
        } else {
            va.iter()
                .zip(&vb)
                .map(|(x, y)| (y - x) * (y - x))
                .sum::<f64>()
                .sqrt()
        }
    };
    let (mut ox, mut oy, mut ix, mut iy) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for d in 0..n {
        let dv = change(d);
        let slope = |speed: f64, influence: f64| {
            // (Of the segment, as a path's.)
            if matches!(kind, Kind::Turn) || matches!(a.value, Value::Bezier(_)) {
                speed * influence
            } else if dv.abs() > 1e-9 {
                speed * influence * seconds / dv
            } else {
                influence
            }
        };
        let out_ease = a.ease_out.get(d).or(a.ease_out.first());
        let (x, y) = match (a.interp_out, out_ease) {
            (Interpolation::Bezier, Some(e)) => {
                let x = (e.influence / 100.0).clamp(0.0, 1.0);
                (x, slope(e.speed, x))
            }
            _ => (1.0 / 6.0, 1.0 / 6.0),
        };
        ox.push(x);
        oy.push(y);
        let in_ease = b.ease_in.get(d).or(b.ease_in.first());
        let (x, y) = match (b.interp_in, in_ease) {
            (Interpolation::Bezier, Some(e)) => {
                let x = (e.influence / 100.0).clamp(0.0, 1.0);
                (1.0 - x, 1.0 - slope(e.speed, x))
            }
            _ => (5.0 / 6.0, 5.0 / 6.0),
        };
        ix.push(x);
        iy.push(y);
    }
    (json!({"x": ox, "y": oy}), json!({"x": ix, "y": iy}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::Ease;

    fn key(v: f64, speed: f64, influence: f64) -> Keyframe {
        Keyframe {
            interp_in: Interpolation::Bezier,
            interp_out: Interpolation::Bezier,
            ease_in: vec![Ease { speed, influence }],
            ease_out: vec![Ease { speed, influence }],
            ..Keyframe::linear(Value::Float(v))
        }
    }

    #[test]
    fn eases_become_bezier_handles() {
        // Easy Ease (speed 0, influence 33.3 %): AE's classic curve.
        let (o, i) = handles(
            &key(0.0, 0.0, 33.333),
            &key(100.0, 0.0, 33.333),
            1.0,
            Kind::Plain,
        );
        assert!((o["x"][0].as_f64().unwrap() - 0.333).abs() < 1e-3);
        assert_eq!(o["y"][0].as_f64().unwrap(), 0.0);
        assert!((i["x"][0].as_f64().unwrap() - 0.667).abs() < 1e-3);
        assert_eq!(i["y"][0].as_f64().unwrap(), 1.0);
        // A key leaving at the average speed: the handle lies on the diagonal.
        let (o, _) = handles(
            &key(0.0, 100.0, 50.0),
            &key(100.0, 100.0, 50.0),
            1.0,
            Kind::Plain,
        );
        assert_eq!(o["x"][0], o["y"][0]);
        // Linear keys: handles on the diagonal.
        let lin = Keyframe::linear(Value::Float(0.0));
        let (o, i) = handles(&lin, &Keyframe::linear(Value::Float(1.0)), 1.0, Kind::Plain);
        assert_eq!(o["x"], o["y"]);
        assert_eq!(i["x"], i["y"]);
    }

    /// The AE fixture: layers, shapes, masks, mattes and pre-comps in
    /// bodymovin's shape.
    #[test]
    fn the_ae_fixture_as_lottie() {
        let doc = Interchange::from_slice(include_bytes!(
            "../../../bridges/ae/examples/ae26-fixture.bae-interchange.json"
        ))
        .unwrap();
        let lottie = to_lottie(&doc, Some("/comps/Main_Comp")).unwrap();
        let j = &lottie.json;
        assert_eq!(j["w"], 1920);
        assert!((j["fr"].as_f64().unwrap() - 29.97).abs() < 1e-9);
        let layers = j["layers"].as_array().unwrap();
        let by_name = |n: &str| layers.iter().find(|l| l["nm"] == n).unwrap();
        // Camera kept, light left out.
        assert_eq!(by_name("Camera 1")["ty"], 13);
        assert!(layers.iter().all(|l| l["nm"] != "Light 1"));
        assert!(
            lottie
                .report
                .iter()
                .any(|r| r.message.as_deref() == Some("light layer"))
        );
        // Parent by index; shape contents with a group transform last.
        let controller = by_name("Controller")["ind"].clone();
        let shape = by_name("Box");
        assert_eq!(shape["parent"], controller);
        let group = &shape["shapes"][0];
        assert_eq!(group["ty"], "gr");
        let it = group["it"].as_array().unwrap();
        assert_eq!(it.last().unwrap()["ty"], "tr");
        assert_eq!(it[0]["ty"], "rc");
        assert_eq!(it[0]["s"]["k"], json!([200.0, 120.0]));
        assert_eq!(it[1]["ty"], "fl");
        assert_eq!(it[2]["ty"], "gf");
        let trim = shape["shapes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["ty"] == "tm")
            .unwrap();
        assert_eq!(trim["e"]["a"], 1);
        let first = &trim["e"]["k"][0];
        assert!(first["s"].is_array() && first["o"]["x"].is_array());
        // Track matte: the solid uses the pre-comp layer, flagged as matte.
        let solid = by_name("Red Solid 1");
        assert_eq!(solid["ty"], 1);
        assert_eq!(solid["tt"], 1);
        let matte = by_name("Pre comp");
        assert_eq!(solid["tp"], matte["ind"]);
        assert_eq!(matte["td"], 1);
        assert_eq!(solid["masksProperties"].as_array().unwrap().len(), 2);
        // Pre-comp as an asset, stretched; its text layer kept as text.
        assert_eq!(matte["sr"], 0.5);
        let asset = j["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == matte["refId"])
            .unwrap();
        let text = &asset["layers"][0];
        assert_eq!(text["ty"], 5);
        assert!(text["t"]["d"]["k"][0]["s"]["t"].is_string());
        assert!(j["fonts"]["list"].as_array().is_some_and(|l| !l.is_empty()));
        // Effects are listed.
        assert!(lottie.report.iter().any(|r| {
            r.message
                .as_deref()
                .is_some_and(|m| m.starts_with("effect "))
        }));
        assert_eq!(j["markers"].as_array().unwrap().len(), 2);
    }
}
