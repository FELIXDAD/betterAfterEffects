//! AE 26 expression compatibility (`docs/spec/ae/expressions-compat.md`).
//!
//! `tests/expr_compat/cases.tsv` lists the cases. `run_ae.sh` evaluates them in
//! After Effects with both expression engines (`ae-javascript.tsv`,
//! `ae-extendscript.tsv`). This test builds the same scene, evaluates every case
//! in BAE and compares with AE's JavaScript engine, the one BAE implements.
//! Differences that are accepted are listed in [`ACCEPTED`] with the reason.
//! `BAE_UPDATE_DOCS=1` rewrites the table in the docs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use bae_anim::evaluate_comp;
use bae_model::{
    AttrSpec, AuthorId, BezierPath, Expression, Keyframe, Op, PrimPath, PrimType, Stage,
    TextDocument, Time, Transaction, Value,
};

/// Cases whose BAE result may differ from AE's, and why (the reason goes into
/// the Chinese table).
const ACCEPTED: &[(&str, &str)] = &[
    ("layer.sampleImage", SAMPLE_IMAGE),
    ("layer.sampleImage.edge", SAMPLE_IMAGE),
    ("error.nullRead", ENGINE_WORDING),
    ("error.undefinedRead", ENGINE_WORDING),
    ("error.undefinedCall", ENGINE_WORDING),
    ("error.numberCall", ENGINE_WORDING),
    ("error.range", ENGINE_WORDING),
    ("error.constAssign", ENGINE_WORDING),
    ("!raw.syntax", ENGINE_WORDING),
    ("err.points.notPath", ENGINE_WORDING),
    ("err.random.args", RANDOM),
    ("color.hexToRgb.empty", HEX_EMPTY),
    ("marker.key.value", MARKER_KEY),
    ("marker.key.keys", MARKER_KEY),
    ("marker.key.value.keys", MARKER_KEY),
];
const HEX_EMPTY: &str = "AE 对空字符串返回不固定的值（读到未初始化的内存），BAE 得黑色。";
const MARKER_KEY: &str =
    "AE 的标记是内部对象（Object.keys 只有 className），BAE 是普通对象；文档列出的属性一致。";
/// Differences still to fix (the note goes into the table as "待修").
const PENDING: &[(&str, &str)] = &[];
const RANDOM: &str =
    "随机数的种子是 AE 没有公开的哈希，具体数值不同；生成器、取值范围和分布与 AE 一致。";

const SAMPLE_IMAGE: &str = "AE 在脚本取值时不渲染，sampleImage 一律得 0；BAE 取的是图层真实像素。";
const ENGINE_WORDING: &str =
    "JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。";

/// AE's layers, property groups and properties are callable functions (`typeof`
/// is "function"); BAE's are objects, called the same way where AE allows it.
const FUNCTION_OBJECTS: &str =
    "AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。";
/// Parameter names of the one non-control effect in the scene, as the app's
/// effect definitions answer them.
struct BlurParams;

impl bae_anim::EffectParams for BlurParams {
    fn id(&self, match_name: &str, name: &str) -> Option<u32> {
        let names = ["Blurriness", "Blur Dimensions", "Repeat Edge Pixels"];
        (match_name == "ADBE Gaussian Blur 2")
            .then(|| names.iter().position(|n| *n == name))
            .flatten()
            .map(|i| i as u32 + 1)
    }
    fn name(&self, match_name: &str, id: u32) -> Option<String> {
        let names = ["Blurriness", "Blur Dimensions", "Repeat Edge Pixels"];
        (match_name == "ADBE Gaussian Blur 2")
            .then(|| names.get(id as usize - 1).map(|n| (*n).to_owned()))
            .flatten()
    }
    fn count(&self, match_name: &str) -> Option<usize> {
        (match_name == "ADBE Gaussian Blur 2").then_some(3)
    }
    fn id_at(&self, match_name: &str, index: usize) -> Option<u32> {
        (match_name == "ADBE Gaussian Blur 2" && (1..=3).contains(&index)).then_some(index as u32)
    }
    fn position(&self, match_name: &str, id: u32) -> Option<usize> {
        (match_name == "ADBE Gaussian Blur 2" && (1..=3).contains(&id)).then_some(id as usize)
    }
}

/// What `run_ae.sh` records for a case that crashes After Effects.
const AE_CRASH: &str = "AE CRASH";

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn secs(s: f64) -> Time {
    Time::from_seconds(s)
}

struct B<'a, 'b>(&'a mut Transaction<'b>);

impl B<'_, '_> {
    fn prim(&mut self, path: &str, t: PrimType) -> &mut Self {
        self.0
            .apply(Op::CreatePrim {
                path: p(path),
                specifier: Default::default(),
                prim_type: Some(t),
                index: None,
            })
            .unwrap();
        self
    }
    fn spec(&mut self, path: &str, attr: &str, spec: AttrSpec) -> &mut Self {
        self.0
            .apply(Op::SetAttr {
                path: p(path),
                attr: attr.into(),
                spec: Some(spec),
            })
            .unwrap();
        self
    }
    fn set(&mut self, path: &str, attr: &str, v: impl Into<Value>) -> &mut Self {
        self.spec(path, attr, AttrSpec::with_value(v.into()))
    }
    fn keys(&mut self, path: &str, attr: &str, keys: &[(f64, Value)]) -> &mut Self {
        let mut spec = AttrSpec::default();
        for (t, v) in keys {
            let mut key = Keyframe::linear(v.clone());
            if matches!(v, Value::Vec2(_) | Value::Vec3(_)) {
                key.spatial_in = Some([0.0; 3]);
                key.spatial_out = Some([0.0; 3]);
            }
            spec.keyframes.insert(secs(*t), key);
        }
        self.spec(path, attr, spec)
    }
    fn layer(&mut self, comp: &str, name: &str, kind: &str) -> String {
        let path = format!("{comp}/layers/{}", name.replace(' ', "_").to_lowercase());
        self.prim(&path, PrimType::LAYER)
            .set(&path, "kind", Value::Enum(kind.into()))
            .set(&path, "name", name);
        path
    }
    fn comp(&mut self, path: &str, name: &str, size: [i64; 2], secs_long: f64, fps: u32) {
        self.prim(path, PrimType::COMP)
            .set(path, "name", name)
            .set(path, "width", size[0])
            .set(path, "height", size[1])
            .set(path, "duration", Value::Time(secs(secs_long)))
            .set(
                path,
                "frame_rate",
                Value::FrameRate(bae_model::FrameRate::new(fps, 1)),
            )
            .set(path, "shutter_phase", 0.0)
            .prim(&format!("{path}/layers"), PrimType::FOLDER);
    }
    fn solid(&mut self, comp: &str, name: &str, size: [i64; 2], color: [f64; 4]) -> String {
        let asset = format!("/assets/{}", name.to_lowercase());
        self.prim(&asset, PrimType::ASSET)
            .set(&asset, "name", name)
            .set(&asset, "kind", Value::Enum("solid".into()))
            .set(&asset, "width", size[0])
            .set(&asset, "height", size[1])
            .set(&asset, "solid_color", Value::Color(color));
        let l = self.layer(comp, name, "solid");
        // AE centres a new layer's anchor and puts it in the middle of the comp.
        self.set(&l, "source", Value::AssetRef(p(&asset)))
            .set(
                &l,
                "transform:anchor_point",
                Value::Vec2([size[0] as f64 / 2.0, size[1] as f64 / 2.0]),
            )
            .set(&l, "transform:position", Value::Vec2([960.0, 540.0]));
        l
    }
    fn effect(&mut self, layer: &str, key: &str, match_name: &str, name: &str, v: Value) {
        let fx = format!("{layer}/effects/{key}");
        self.prim(&fx, PrimType::EFFECT)
            .set(&fx, "match_name", match_name)
            .set(&fx, "name", name)
            .set(&fx, "param:0001", v);
    }
    fn marker(&mut self, owner: &str, key: &str, t: f64, comment: &str, duration: f64) {
        let m = format!("{owner}/markers/{key}");
        self.prim(&m, PrimType::MARKER)
            .set(&m, "time", Value::Time(secs(t)))
            .set(&m, "comment", comment);
        if duration > 0.0 {
            self.set(&m, "duration", Value::Time(secs(duration)));
        }
    }
}

const MAIN: &str = "/comps/main";
const PROBE: &str = "/comps/main/layers/probe";

fn probe_doc() -> Value {
    Value::TextDocument(Box::new(TextDocument::new("x", "ArialMT", 50.0)))
}

/// The scene of `ae_scene.jsx`; layers top first.
fn scene() -> Stage {
    let mut stage = Stage::new();
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "scene", |tx| {
            let b = &mut B(tx);
            b.prim("/project", PrimType::PROJECT)
                .set("/project", "bit_depth", Value::Enum("8".into()))
                .prim("/assets", PrimType::FOLDER)
                .prim("/comps", PrimType::FOLDER);
            b.comp("/comps/other", "Other", [640, 360], 5.0, 24);
            b.comp(MAIN, "Main", [1920, 1080], 10.0, 30);
            // AE keeps the background colour in 8 bits.
            b.set(
                MAIN,
                "bg_color",
                Value::Color([26.0 / 255.0, 51.0 / 255.0, 77.0 / 255.0, 1.0]),
            )
            .prim(&format!("{MAIN}/markers"), PrimType::FOLDER);
            b.marker(MAIN, "c1", 1.0, "c1", 0.0);

            let probe = b.layer(MAIN, "Probe", "text");
            assert_eq!(probe, PROBE);
            b.set(&probe, "text:source", probe_doc());

            let txt = b.layer(MAIN, "Txt", "text");
            let mut doc = TextDocument::new("Hello World", "ArialMT", 50.0);
            // As the Character panel had it: "default", upright in a column.
            doc.style.baseline_direction = bae_model::BaselineDirection::UprightRoman;
            doc.style.fill_color = [1.0, 0.0, 0.0, 1.0];
            doc.style.stroke_width = 1.0;
            b.set(&txt, "text:source", Value::TextDocument(Box::new(doc)));

            let child = b.solid(MAIN, "Child", [100, 100], [0.0, 0.0, 1.0, 1.0]);
            let parent = b.layer(MAIN, "Parent", "null");
            // A null's own solid keeps the name it was made with (AE).
            b.prim("/assets/null_1", PrimType::ASSET)
                .set("/assets/null_1", "name", "Null 1")
                .set("/assets/null_1", "kind", Value::Enum("solid".into()))
                .set("/assets/null_1", "width", 100)
                .set("/assets/null_1", "height", 100)
                .set(
                    "/assets/null_1",
                    "solid_color",
                    Value::Color([1.0, 1.0, 1.0, 1.0]),
                )
                .set(&parent, "source", Value::AssetRef(p("/assets/null_1")));
            b.set(&child, "parent", Value::PrimRef(p(&parent)))
                .set(&child, "transform:position", Value::Vec2([100.0, 0.0]))
                .set(&parent, "transform:anchor_point", Value::Vec2([0.0, 0.0]))
                .set(&parent, "transform:position", Value::Vec2([960.0, 540.0]))
                .set(&parent, "transform:rotation", 30.0)
                .set(&parent, "transform:scale", Value::Vec2([50.0, 50.0]));

            let anim = b.solid(MAIN, "Anim", [200, 100], [1.0, 0.0, 0.0, 1.0]);
            b.keys(
                &anim,
                "transform:position",
                &[
                    (0.0, Value::Vec2([100.0, 200.0])),
                    (1.0, Value::Vec2([300.0, 400.0])),
                    (2.0, Value::Vec2([500.0, 200.0])),
                ],
            )
            .keys(
                &anim,
                "transform:rotation",
                &[
                    (0.0, Value::Float(0.0)),
                    (1.0, Value::Float(90.0)),
                    (2.0, Value::Float(45.0)),
                ],
            )
            .set(&anim, "transform:opacity", 80.0)
            .prim(&format!("{anim}/effects"), PrimType::FOLDER);
            b.effect(
                &anim,
                "slider",
                "ADBE Slider Control",
                "Slider Control",
                Value::Float(42.0),
            );
            b.effect(
                &anim,
                "point",
                "ADBE Point Control",
                "Point Control",
                Value::Vec2([10.0, 20.0]),
            );
            b.effect(
                &anim,
                "color",
                "ADBE Color Control",
                "Color Control",
                Value::Color([1.0, 0.5, 0.25, 1.0]),
            );
            b.effect(
                &anim,
                "checkbox",
                "ADBE Checkbox Control",
                "Checkbox Control",
                Value::Bool(true),
            );
            b.effect(
                &anim,
                "angle",
                "ADBE Angle Control",
                "Angle Control",
                Value::Float(45.0),
            );
            b.effect(
                &anim,
                "blur",
                "ADBE Gaussian Blur 2",
                "Gaussian Blur",
                Value::Float(5.0),
            );
            let blur = format!("{anim}/effects/blur");
            b.set(&blur, "param:0002", Value::Float(1.0)).set(
                &blur,
                "param:0003",
                Value::Bool(false),
            );
            let mask = format!("{anim}/masks/m1");
            b.prim(&format!("{anim}/masks"), PrimType::FOLDER)
                .prim(&mask, PrimType::MASK)
                .set(&mask, "name", "Mask 1")
                .set(
                    &mask,
                    "path",
                    Value::Bezier(
                        BezierPath {
                            vertices: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 50.0], [0.0, 50.0]],
                            in_tangents: vec![[0.0; 2]; 4],
                            out_tangents: vec![[0.0; 2]; 4],
                            closed: true,
                            feather: Vec::new(),
                        }
                        .into(),
                    ),
                )
                .prim(&format!("{anim}/markers"), PrimType::FOLDER);
            b.marker(&anim, "m1", 0.5, "m1", 0.0);
            b.marker(&anim, "m2", 1.5, "m2", 0.5);

            let late = b.solid(MAIN, "Late", [100, 100], [0.0, 1.0, 0.0, 1.0]);
            b.set(&late, "start_time", Value::Time(secs(1.0)))
                .set(&late, "in_point", Value::Time(secs(2.0)))
                .set(&late, "out_point", Value::Time(secs(8.0)));

            let cam = b.layer(MAIN, "Cam", "camera");
            b.set(&cam, "three_d", true)
                .set(
                    &cam,
                    "transform:position",
                    Value::Vec3([960.0, 540.0, -1000.0]),
                )
                .set(
                    &cam,
                    "transform:point_of_interest",
                    Value::Vec3([960.0, 540.0, 0.0]),
                )
                .set(&cam, "camera:zoom", 800.0)
                .set(&cam, "camera:focus_distance", 1000.0)
                .set(&cam, "camera:aperture", 20.0);

            let light = b.layer(MAIN, "Light 1", "light");
            b.set(&light, "three_d", true)
                .set(&light, "light:type", Value::Enum("spot".into()))
                .set(
                    &light,
                    "transform:position",
                    Value::Vec3([1060.0, 440.0, -500.0]),
                )
                .set(
                    &light,
                    "transform:point_of_interest",
                    Value::Vec3([960.0, 540.0, 0.0]),
                );

            // Text animators and selectors (`text.animator(…)`).
            let kin = b.layer(MAIN, "Kinetic", "text");
            b.set(
                &kin,
                "text:source",
                Value::TextDocument(Box::new(TextDocument::new("Kinetic", "ArialMT", 50.0))),
            );
            let animators = format!("{kin}/animators");
            let a1 = format!("{animators}/a1");
            b.prim(&animators, PrimType::FOLDER)
                .prim(&a1, PrimType::TEXT_ANIMATOR)
                .set(&a1, "name", "A1")
                .set(&a1, "animator:anchor_point", Value::Vec3([1.0, 2.0, 0.0]))
                .set(&a1, "animator:position", Value::Vec3([10.0, 20.0, 0.0]))
                .set(&a1, "animator:scale", Value::Vec3([120.0, 80.0, 100.0]))
                .set(&a1, "animator:skew", 10.0)
                .set(&a1, "animator:skew_axis", 45.0)
                .set(&a1, "animator:rotation", 30.0)
                .set(&a1, "animator:opacity", 50.0)
                .set(
                    &a1,
                    "animator:fill_color",
                    Value::Color([0.0, 1.0, 0.0, 1.0]),
                )
                .set(&a1, "animator:fill_hue", 90.0)
                .set(&a1, "animator:stroke_width", 3.0)
                .set(&a1, "animator:tracking", 5.0)
                .set(&a1, "animator:line_anchor", 50.0)
                .set(&a1, "animator:line_spacing", Value::Vec2([4.0, 5.0]))
                .set(&a1, "animator:character_offset", 2.0)
                .set(&a1, "animator:blur", Value::Vec2([6.0, 7.0]));
            let r1 = format!("{a1}/r1");
            b.prim(&r1, PrimType::TEXT_SELECTOR)
                .set(&r1, "name", "R1")
                .set(&r1, "start", 10.0)
                .set(&r1, "end", 80.0)
                .set(&r1, "offset", 5.0)
                .set(&r1, "based_on", Value::Enum("words".into()))
                .set(&r1, "mode", Value::Enum("subtract".into()))
                .set(&r1, "amount", 70.0)
                .set(&r1, "shape", Value::Enum("ramp_up".into()))
                .set(&r1, "ease_high", 20.0)
                .set(&r1, "ease_low", 30.0)
                .set(&r1, "randomize_order", true)
                .set(&r1, "random_seed", Value::Int(7));
            let w1 = format!("{a1}/w1");
            b.prim(&w1, PrimType::TEXT_SELECTOR)
                .set(&w1, "name", "W1")
                .set(&w1, "selector_type", Value::Enum("wiggly".into()))
                .set(&w1, "max_amount", 60.0)
                .set(&w1, "min_amount", -40.0)
                .set(&w1, "wiggles_per_second", 3.0)
                .set(&w1, "correlation", 25.0)
                .set(&w1, "temporal_phase", 15.0)
                .set(&w1, "spatial_phase", 35.0)
                .set(&w1, "lock_dimensions", true)
                .set(&w1, "random_seed", Value::Int(9));
            let e1 = format!("{a1}/e1");
            b.prim(&e1, PrimType::TEXT_SELECTOR)
                .set(&e1, "name", "E1")
                .set(&e1, "selector_type", Value::Enum("expression".into()))
                .spec(
                    &e1,
                    "expression_amount",
                    AttrSpec {
                        value: Some(Value::Vec3([100.0, 100.0, 100.0])),
                        expression: Some(Expression::new("selectorValue * textIndex / textTotal")),
                        ..Default::default()
                    },
                );
            let a2 = format!("{animators}/a2");
            b.prim(&a2, PrimType::TEXT_ANIMATOR)
                .set(&a2, "name", "A2")
                .set(&a2, "animator:opacity", 25.0);
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    stage
}

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/expr_compat")
}

struct Case {
    id: String,
    time: f64,
    expr: String,
}

fn cases() -> Vec<Case> {
    std::fs::read_to_string(here().join("cases.tsv"))
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut parts = l.splitn(3, '\t');
            let id = parts.next().unwrap().to_owned();
            let time = parts.next().unwrap().parse().unwrap();
            let expr = parts.next().unwrap().to_owned();
            Case { id, time, expr }
        })
        .collect()
}

/// `id -> (result, expression error)` of one of AE's result files.
fn ae_results(name: &str) -> BTreeMap<String, (String, String)> {
    std::fs::read_to_string(here().join(name))
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut parts = l.splitn(3, '\t');
            let id = parts.next().unwrap().to_owned();
            let result = parts.next().unwrap_or("").to_owned();
            let error = parts.next().unwrap_or("").to_owned();
            (id, (result, error))
        })
        .collect()
}

/// One line, like `ae_scene.jsx` writes it.
fn clean(s: &str) -> String {
    s.replace("\r\n", " / ")
        .replace(['\r', '\n'], " / ")
        .replace('\t', " ")
}

/// BAE's text and expression error for one case.
fn evaluate(stage: &mut Stage, wrapper: &str, case: &Case) -> (String, String) {
    let raw = case.id.starts_with('!');
    let src = if raw {
        case.expr.clone()
    } else {
        wrapper.replace("/*EXPR*/", &case.expr)
    };
    stage
        .transact(&AuthorId::new("user:test").unwrap(), "case", |tx| {
            B(tx).spec(
                PROBE,
                "text:source",
                AttrSpec {
                    value: Some(probe_doc()),
                    expression: Some(Expression::new(&src)),
                    ..Default::default()
                },
            );
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
    let comp = evaluate_comp(stage, &p(MAIN), secs(case.time)).unwrap();
    let text = comp
        .layers
        .iter()
        .find(|l| l.path.as_str() == PROBE)
        .and_then(|l| l.text.as_ref())
        .map_or_else(|| "<no text>".to_owned(), |t| t.text.clone());
    let error = comp
        .errors
        .iter()
        .filter(|e| e.prim.as_str() == PROBE)
        .map(|e| e.message.clone())
        .collect::<Vec<_>>()
        .join(" | ");
    (clean(&text), clean(&error))
}

/// AE's internal tag in front of some messages (`e.message` shows it; the
/// error banner does not).
const AE_TAG: &str = "#SpecialExpressionErrorGroupingTag#";

/// The message of an `expressionError` (AE: "Expression Disabled / Error at
/// line 1 in property ‘Source Text’ of layer 1 (‘Probe’) in comp ‘Main’.  /
/// <message> / ...").
fn error_message(error: &str) -> &str {
    let rest = error.split_once("’.  / ").map_or(error, |(_, r)| r);
    rest.split(" / ").next().unwrap_or(rest).trim()
}

/// Numbers within 0.01 (AE's spatial interpolation reads keyframed positions
/// through a sampled arc-length table: 200.001555 for 200) and the rest equal.
fn same(ae: &str, bae: &str) -> bool {
    let (a, b) = (tokens(ae), tokens(bae));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| match (x, y) {
            (Token::Num(x), Token::Num(y)) => (x - y).abs() <= 0.01 + 1e-6 * x.abs(),
            _ => x == y,
        })
}

#[derive(Debug, PartialEq)]
enum Token {
    Num(f64),
    Text(String),
}

fn tokens(s: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut text = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts_number = c.is_ascii_digit()
            || (c == '-'
                && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())
                && !text.ends_with(|p: char| p.is_alphanumeric()));
        if starts_number {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            let n: String = chars[i..j].iter().collect();
            if let Ok(v) = n.parse::<f64>() {
                if !text.is_empty() {
                    out.push(Token::Text(std::mem::take(&mut text)));
                }
                out.push(Token::Num(v));
                i = j;
                continue;
            }
        }
        text.push(c);
        i += 1;
    }
    if !text.is_empty() {
        out.push(Token::Text(text));
    }
    out
}

/// What AE appends to some messages: its own stack ("…Curate_internal_AE_line_numberError: … at <anonymous>:149:32").
const AE_STACK: &str = "Curate_internal_AE_line_number";

/// Comparable form of a result: for a raw case the text plus the message of
/// the error; AE's internal tag and stack removed.
fn comparable(raw: bool, result: &str, error: &str) -> String {
    let result = result.replace(AE_TAG, "");
    let result = result.split(AE_STACK).next().unwrap_or_default();
    if raw && !error.is_empty() {
        format!("{result} ⟨{}⟩", error_message(error).replace(AE_TAG, ""))
    } else {
        result.to_owned()
    }
}

#[test]
fn expressions_match_after_effects() {
    let wrapper = std::fs::read_to_string(here().join("wrapper.js")).unwrap();
    let js = ae_results("ae-javascript.tsv");
    let es = ae_results("ae-extendscript.tsv");
    let accepted: BTreeMap<&str, &str> = ACCEPTED.iter().copied().collect();
    let pending: BTreeMap<&str, &str> = PENDING.iter().copied().collect();
    bae_anim::set_effect_params(std::sync::Arc::new(BlurParams));
    let mut stage = scene();
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for case in cases() {
        let raw = case.id.starts_with('!');
        let (bae_text, bae_error) = evaluate(&mut stage, &wrapper, &case);
        let bae = comparable(raw, &bae_text, &bae_error);
        let Some(ae) = js.get(&case.id).map(|(r, e)| comparable(raw, r, e)) else {
            failures.push(format!(
                "{}: no AE result (run run_ae.sh) | BAE {bae}",
                case.id
            ));
            continue;
        };
        let legacy = es
            .get(&case.id)
            .map(|(r, e)| comparable(raw, r, e))
            .unwrap_or_default();
        let ok = same(&ae, &bae);
        if ok && pending.contains_key(case.id.as_str()) {
            failures.push(format!(
                "{}: matches AE now, remove it from PENDING",
                case.id
            ));
        }
        let status = match (ok, accepted.get(case.id.as_str())) {
            _ if ae == AE_CRASH => "— AE 26.2.1 求值这一项时崩溃".to_owned(),
            (true, _) => "✓".to_owned(),
            (false, Some(why)) => format!("≈ {why}"),
            (false, None) if pending.contains_key(case.id.as_str()) => {
                format!("✗ 待修：{}", pending[case.id.as_str()])
            }
            (false, None) if ae == "<function>" && bae.starts_with(['<', 'S']) => {
                format!("≈ {FUNCTION_OBJECTS}")
            }
            (false, None) => {
                failures.push(format!("{}: AE {ae} | BAE {bae}", case.id));
                "✗".to_owned()
            }
        };
        rows.push((case, ae, legacy, bae, status));
    }
    if std::env::var_os("BAE_UPDATE_DOCS").is_some() {
        write_doc(&rows);
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ from AE 26:\n{}",
        failures.len(),
        rows.len(),
        failures.join("\n")
    );
}

fn cell(s: &str) -> String {
    let s = s.replace('|', "\\|");
    if s.is_empty() {
        " ".to_owned()
    } else {
        format!("`{}`", s.replace('`', "ˋ"))
    }
}

fn write_doc(rows: &[(Case, String, String, String, String)]) {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec/ae/expressions-compat.md");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let marker = "<!-- table: generated by crates/bae-anim/tests/expr_compat.rs -->";
    let head = old
        .split_once(marker)
        .map_or("# 表达式兼容性（AE 26 对照）\n\n", |(h, _)| h);
    let count = |p: &str| rows.iter().filter(|r| r.4.starts_with(p)).count();
    let mut out = format!(
        "{head}{marker}\n\n共 {} 项：一致 {}，可接受的差异 {}，不一致 {}，AE 崩溃 {}。\n",
        rows.len(),
        count("✓"),
        count("≈"),
        count("✗"),
        count("—"),
    );
    let mut group = "";
    for (case, ae, legacy, bae, status) in rows {
        let g = case
            .id
            .trim_start_matches('!')
            .split('.')
            .next()
            .unwrap_or("");
        let g = if case.id.starts_with('!') { "raw" } else { g };
        if g != group {
            group = g;
            let _ = writeln!(
                out,
                "\n### {g}\n\n| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |\n|---|---|---|---|---|---|---|"
            );
        }
        let legacy = if legacy == ae {
            "同左".to_owned()
        } else {
            cell(legacy)
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} |",
            case.id.trim_start_matches('!'),
            case.time,
            cell(&case.expr),
            cell(ae),
            legacy,
            cell(bae),
            status
        );
    }
    std::fs::write(&path, out).unwrap();
}

/// Every case the Rust path compiles gives what JavaScript gives (values and
/// errors) on a number, a vector and the Source Text property: the compiled
/// path never changes a result, including where AE's engines differ.
#[test]
fn compiled_expressions_match_javascript() {
    bae_anim::set_effect_params(std::sync::Arc::new(BlurParams));
    let mut stage = scene();
    let (mut compiled, mut total) = (0, 0);
    let mut diffs = Vec::new();
    for case in cases() {
        if case.id.starts_with('!') {
            continue;
        }
        total += 1;
        if !bae_anim::expression_compiles(&case.expr) {
            continue;
        }
        compiled += 1;
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "case", |tx| {
                for (attr, v) in [
                    ("transform:rotation", Value::Float(10.0)),
                    ("transform:position", Value::Vec3([100.0, 200.0, 0.0])),
                    ("text:source", probe_doc()),
                ] {
                    B(tx).spec(
                        PROBE,
                        attr,
                        AttrSpec {
                            value: Some(v),
                            expression: Some(Expression::new(&case.expr)),
                            ..Default::default()
                        },
                    );
                }
                Ok::<_, bae_model::ModelError>(())
            })
            .unwrap();
        let run = |on: bool| {
            bae_anim::set_compiled_expressions(on);
            let comp = evaluate_comp(&stage, &p(MAIN), secs(case.time)).unwrap();
            bae_anim::set_compiled_expressions(true);
            let probe = comp
                .layers
                .iter()
                .find(|l| l.path.as_str() == PROBE)
                .unwrap();
            let mut errors: Vec<String> = comp
                .errors
                .iter()
                .filter(|e| {
                    e.prim.as_str() == PROBE
                        && (e.attr.starts_with("transform:") || e.attr == "text:source")
                })
                .map(|e| format!("{}: {}", e.attr, e.message))
                .collect();
            errors.sort();
            let t = &probe.transform;
            let text = probe.text.as_ref().map(|d| d.text.clone());
            (t.rotation.z, t.position.to_array(), errors, text)
        };
        let (js, fast) = (run(false), run(true));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * (1.0 + a.abs()) || a == b;
        let same = close(js.0, fast.0)
            && js.1.iter().zip(fast.1).all(|(a, b)| close(*a, b))
            && js.2 == fast.2
            && js.3 == fast.3;
        if !same {
            diffs.push(format!(
                "{} ({}): js {js:?} | compiled {fast:?}",
                case.id, case.expr
            ));
        }
    }
    println!("{compiled} of {total} cases compile");
    assert!(compiled > 0);
    assert!(diffs.is_empty(), "{}", diffs.join("\n"));
}
