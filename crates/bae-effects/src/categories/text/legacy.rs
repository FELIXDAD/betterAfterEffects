use crate::{
    Builtin, EffectTarget, Registry, TargetEffect,
    catalog::DefBuilder,
    effects::{
        image_grid,
        sampled::{STORE, Shader},
    },
    gpu,
    params::Params,
    rust_builtin,
};
use bae_anim::TextPathOptions;
use bae_gpu::wgpu;
use bae_model::cache_memory::{self, Kept};
use bae_model::{AutoKern, BezierPath, EffectDef, ParamKind, PrimPath, TextDocument, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::MaskSelect,
};
use bae_text::{
    animator::CharacterStyle,
    layout::TextLayout,
    render::{TextProvider, TextSource, pixel_bounds},
};
use kurbo::{Affine, Vec2};
use parking_lot::Mutex;
use std::{collections::VecDeque, sync::Arc};

/// `values[231]`: whether there is text, and whether the layer stays below it.
static COMPOSE: Shader = Shader {
    label: "bae.effects.text.overlay",
    source: &[
        crate::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::Wgsl::plain(
            "
fn evaluate(p:vec2f)->vec4f {
    let base=fx_sample(input_tex,u.images[0],p,false)*u.values[231].y;
    let txt=fx_bilinear(map_a,u.images[1],p,false)*u.values[231].x;
    return txt+base*(1.-txt.a);
}",
        ),
    ],
};

/// What AE asks for in a window of its own, not among the parameters. (It has
/// none with these numbers.)
pub const TEXT: u32 = 101;
pub const FONT: u32 = 102;
pub const DIRECTION: u32 = 103;
pub const ALIGNMENT: u32 = 104;

pub(super) fn register(r: &mut Registry) {
    r.native(prewarm, [basic(), path()]);
}
fn prewarm(rt: &gpu::Runtime, f: wgpu::TextureFormat) -> Result<(), RenderError> {
    COMPOSE.kernel(rt, f)?;
    Ok(())
}

const FILL: (&[&str], &[&str]) = (
    &[
        "Fill Only",
        "Stroke Only",
        "Fill Over Stroke",
        "Stroke Over Fill",
    ],
    &["仅填充", "仅描边", "在描边上填充", "在填充上描边"],
);
const ALIGN: (&[&str], &[&str]) = (&["Left", "Center", "Right"], &["左对齐", "居中", "右对齐"]);
const DIRECTIONS: (&[&str], &[&str]) = (
    &["Horizontal", "Vertical", "Vertical, Rotated"],
    &["水平", "垂直", "垂直，旋转"],
);

/// Parameters in AE 26.2.1's order, with its numbers.
struct Def(DefBuilder);
impl Def {
    fn new(match_name: &str, name: &str) -> Self {
        let mut b = DefBuilder::new(match_name, name, "Obsolete");
        for (id, en, zh, v) in [
            (TEXT, "Text", "文字", "Text"),
            (FONT, "Font", "字体", "ArialMT"),
        ] {
            b.push(id, en, zh, ParamKind::Text, Some(Value::String(v.into())));
        }
        Self(b)
    }
    fn plain(mut self, id: u32, en: &str, zh: &str, kind: ParamKind) -> Self {
        self.0.push(id, en, zh, kind, None);
        self
    }
    fn group(self, id: u32, en: &str, zh: &str) -> Self {
        self.plain(id, en, zh, ParamKind::GroupStart)
    }
    fn end(self, id: u32) -> Self {
        self.plain(id, "", "", ParamKind::GroupEnd)
    }
    /// A row of AE's own that has no value (its kind 9).
    fn note(mut self, id: u32, en: &str, zh: &str) -> Self {
        self = self.plain(id, en, zh, ParamKind::Display);
        self.0.last().flags.ae_type = Some(9);
        self
    }
    fn number(self, id: u32, names: [&str; 2], v: f64, valid: [f64; 2], slider: [f64; 2]) -> Self {
        let [en, zh] = names;
        Self(self.0.slider(id, en, zh, v, valid, slider, 2, "none"))
    }
    fn angle(mut self, id: u32, en: &str, zh: &str) -> Self {
        let zero = Some(Value::Float(0.));
        self.0.push(id, en, zh, ParamKind::Angle, zero);
        self
    }
    fn color(mut self, id: u32, en: &str, zh: &str, c: [f64; 4]) -> Self {
        let c = Some(Value::Color(c));
        self.0.push(id, en, zh, ParamKind::Color, c);
        self
    }
    /// `at`: on a layer of 640 × 360.
    fn point(mut self, id: u32, en: &str, zh: &str, at: [f64; 2]) -> Self {
        let at = Some(Value::Vec2(at));
        self.0.push(id, en, zh, ParamKind::Point, at);
        self
    }
    fn check(self, id: u32, en: &str, zh: &str, on: bool) -> Self {
        Self(self.0.checkbox(id, en, zh, on))
    }
    fn menu(self, id: u32, en: &str, zh: &str, options: &[&str]) -> Self {
        Self(self.0.popup(id, en, zh, 1, options))
    }
    fn build(self, slug: &str, zh: &str, menus: &[(u32, &[&str])], path: bool) -> Builtin {
        let (mut def, names) = self.0.reference_points().build();
        for p in &mut def.params {
            if p.id > 100 {
                p.match_name = None;
                p.flags.cannot_animate = true;
                p.flags.cannot_time_vary = true;
            }
        }
        let mut fx = rust_builtin(
            (
                Arc::new(TextFx {
                    def,
                    path,
                    cache: Mutex::default(),
                }),
                names,
            ),
            slug,
            zh,
            &["text", "文字", "排版"],
        );
        for (id, options) in menus {
            let options = options.iter().map(|s| s.to_string()).collect();
            fx.info.param_options_zh.push((*id, options));
        }
        fx
    }
}

const RED: [f64; 4] = [1., 0., 0., 1.];
const WHITE: [f64; 4] = [1.; 4];

fn basic() -> Builtin {
    let mut def = Def::new("ADBE Basic Text2", "Basic Text")
        .menu(DIRECTION, "Direction", "方向", DIRECTIONS.0)
        .menu(ALIGNMENT, "Alignment", "对齐方式", ALIGN.0);
    def.0.last().default = Some(Value::Int(2));
    def.point(2, "Position", "位置", [320., 180.])
        .group(10, "Fill and Stroke", "填充和描边")
        .menu(7, "Display Options", "显示选项", FILL.0)
        .color(3, "Fill Color", "填充颜色", RED)
        .color(9, "Stroke Color", "描边颜色", WHITE)
        .number(8, ["Stroke Width", "描边宽度"], 2., [0., 128.], [0., 50.])
        .end(11)
        .number(1, ["Size", "大小"], 36., [0., 1024.], [0., 128.])
        .number(
            5,
            ["Tracking", "字符间距"],
            0.,
            [-8000., 8000.],
            [-20., 100.],
        )
        .number(
            6,
            ["Line Spacing", "行距"],
            100.,
            [-10000., 10000.],
            [0., 200.],
        )
        .check(4, "Composite On Original", "在原始图像上合成", false)
        .build(
            "basic-text",
            "基本文字",
            &[(DIRECTION, DIRECTIONS.1), (ALIGNMENT, ALIGN.1), (7, FILL.1)],
            false,
        )
}

fn path() -> Builtin {
    const SCALE: [f64; 2] = [0., 2000.];
    const MARGIN: [f64; 2] = [-30000., 30000.];
    const SHIFT: [f64; 2] = [-8000., 8000.];
    const JITTER: [f64; 2] = [-2000., 2000.];
    Def::new("ADBE Path Text", "Path Text")
        .note(1, "Information", "信息")
        .group(42, "Path Options", "路径选项")
        .menu(
            21,
            "Shape Type",
            "形状类型",
            &["Bezier", "Circle", "Loop", "Line"],
        )
        .group(30, "Control Points", "控制点")
        .point(17, "Tangent 1/Circle Point", "切线 1/圆点", [160., 144.])
        .point(18, "Vertex 1/Circle Center", "顶点 1/圆心", [128., 180.])
        .point(19, "Tangent 2", "切线 2", [480., 144.])
        .point(20, "Vertex 2", "顶点 2", [512., 180.])
        .end(31)
        .plain(29, "Custom Path", "自定义路径", ParamKind::Path)
        .check(34, "Reverse Path", "反转路径", false)
        .end(43)
        .group(50, "Fill and Stroke", "填充和描边")
        .menu(36, "Options", "选项", FILL.0)
        .color(15, "Fill Color", "填充颜色", RED)
        .color(38, "Stroke Color", "描边颜色", WHITE)
        .number(37, ["Stroke Width", "描边宽度"], 2., [0., 128.], [0., 50.])
        .end(51)
        .group(44, "Character", "字符")
        .number(13, ["Size", "大小"], 36., [0., 1024.], [0., 128.])
        .number(5, ["Tracking", "字符间距"], 0., SHIFT, [-20., 100.])
        .group(40, "Kerning", "字偶间距")
        .note(22, "Kerning Pair", "字偶间距对")
        .number(
            39,
            ["Kerning Value", "字偶间距值"],
            0.,
            MARGIN,
            [-100., 100.],
        )
        .end(41)
        .group(46, "Orientation", "方向")
        .angle(9, "Character Rotation", "字符旋转")
        .check(23, "Perpendicular To Path", "垂直于路径", true)
        .check(25, "Vertical Writing", "直书字", false)
        .check(35, "Rotate Roman Characters", "旋转罗马字符", true)
        .end(47)
        .number(
            12,
            ["Horizontal Shear", "水平切变"],
            0.,
            [-70., 70.],
            [-70., 70.],
        )
        .number(
            10,
            ["Horizontal Scale", "水平缩放"],
            100.,
            SCALE,
            [0., 200.],
        )
        .number(11, ["Vertical Scale", "垂直缩放"], 100., SCALE, [0., 200.])
        .end(45)
        .group(48, "Paragraph", "段落")
        .menu(
            2,
            "Alignment",
            "对齐方式",
            &["Left", "Right", "Center", "Force"],
        )
        .number(3, ["Left Margin", "左边距"], 0., MARGIN, [-100., 100.])
        .number(4, ["Right Margin", "右边距"], 0., MARGIN, [-100., 100.])
        .number(
            54,
            ["Line Spacing", "行距"],
            100.,
            [-10000., 10000.],
            [0., 200.],
        )
        .number(6, ["Baseline Shift", "基线偏移"], 0., SHIFT, [-100., 100.])
        .end(49)
        .group(52, "Advanced", "高级")
        .number(
            27,
            ["Visible Characters", "可视字符"],
            1024.,
            [-1024., 1024.],
            [0., 1024.],
        )
        .number(28, ["Fade Time", "淡化时间"], 0., [0., 1.], [0., 1.])
        .menu(14, "Mode", "模式", &["Normal", "Difference"])
        .group(32, "Jitter Settings", "抖动设置")
        .number(
            7,
            ["Baseline Jitter Max", "基线抖动最大值"],
            0.,
            JITTER,
            [-100., 100.],
        )
        .number(
            8,
            ["Kerning Jitter Max", "字偶间距抖动最大值"],
            0.,
            JITTER,
            [-100., 100.],
        )
        .number(
            24,
            ["Rotation Jitter Max", "旋转抖动最大值"],
            0.,
            [-360., 360.],
            [-100., 100.],
        )
        .number(
            26,
            ["Scale Jitter Max", "缩放抖动最大值"],
            0.,
            [-500., 500.],
            [-100., 100.],
        )
        .end(33)
        .end(53)
        .check(16, "Composite On Original", "在原始图像上合成", false)
        .build(
            "path-text",
            "路径文本",
            &[
                (21, &["贝塞尔曲线", "圆形", "循环", "线"]),
                (36, FILL.1),
                (2, &["左对齐", "右对齐", "居中对齐", "强制对齐"]),
                (14, &["正常", "差值"]),
            ],
            true,
        )
}

/// What to draw, whichever parameters say it.
#[derive(Clone, PartialEq)]
struct Text {
    doc: TextDocument,
    /// "left", "center", "right" or "force".
    align: &'static str,
    direction: i64,
    place: Place,
    composite: bool,
    /// Of each character: its rotation and shear (radians), how many are seen, and
    /// over how much of one it comes.
    rotation: f64,
    shear: f64,
    visible: f64,
    fade: f64,
}
#[derive(Clone, PartialEq)]
enum Place {
    /// The middle of the text's height; its start, middle or end.
    At([f64; 2]),
    Path {
        shape: BezierPath,
        reverse: bool,
        perpendicular: bool,
        first: f64,
        last: f64,
    },
}
struct Entry {
    text: Text,
    source: Arc<TextSource>,
    kept: Kept,
}
struct TextFx {
    def: EffectDef,
    path: bool,
    cache: Mutex<VecDeque<Entry>>,
}

fn circle(center: [f64; 2], start: [f64; 2], closed: bool) -> BezierPath {
    let mut shape = BezierPath {
        closed,
        ..Default::default()
    };
    let mut d = [start[0] - center[0], start[1] - center[1]];
    for _ in 0..if closed { 4 } else { 5 } {
        shape.vertices.push([center[0] + d[0], center[1] + d[1]]);
        let t = [-d[1] * 0.5522847498, d[0] * 0.5522847498];
        shape.in_tangents.push(t.map(|x| -x));
        shape.out_tangents.push(t);
        d = [-d[1], d[0]];
    }
    shape
}
/// The path of a shape type: from `a` by `b` and `c` to `d`, or around `a`.
fn shape(kind: i64, [a, b, c, d]: [[f64; 2]; 4]) -> BezierPath {
    let to = |a: [f64; 2], b: [f64; 2]| match kind {
        4 => [0.; 2],
        _ => [b[0] - a[0], b[1] - a[1]],
    };
    match kind {
        2 | 3 => circle(a, b, kind == 2),
        _ => BezierPath {
            vertices: vec![a, d],
            in_tangents: vec![[0.; 2], to(d, c)],
            out_tangents: vec![to(a, b), [0.; 2]],
            ..Default::default()
        },
    }
}

/// The effect's parameters of a kind, read as the instance has them.
struct Read<'a> {
    v: Params<'a>,
    layer: IRect,
}
impl Read<'_> {
    fn string(&self, id: u32) -> &str {
        self.v.value(id).and_then(Value::as_str).unwrap_or_default()
    }
    fn color(&self, id: u32) -> [f64; 4] {
        match self.v.value(id) {
            // (AE's have no alpha.)
            Some(Value::Color([r, g, b, _])) => [*r, *g, *b, 1.],
            _ => [1.; 4],
        }
    }
    /// `default`: on a layer of 640 × 360.
    fn point(&self, id: u32, default: [f64; 2]) -> [f64; 2] {
        if let Some(Value::Vec2(at)) = self.v.raw(id) {
            return *at;
        }
        let [w, h] = self.layer.size().map(f64::from);
        [
            f64::from(self.layer.x0) + default[0] * w / 640.,
            f64::from(self.layer.y0) + default[1] * h / 360.,
        ]
    }
    fn paint(&self, doc: &mut TextDocument, option: u32, fill: u32, stroke: u32, width: u32) {
        let option = self.v.popup(option);
        // They know of no kerning.
        doc.style.auto_kern = AutoKern::None;
        doc.style.fill_color = match option {
            2 => [0.; 4],
            _ => self.color(fill),
        };
        doc.style.stroke_color = (option != 1).then(|| self.color(stroke));
        doc.style.stroke_width = self.v.f(width);
        doc.style.stroke_over_fill = option == 4;
    }

    fn basic(&self) -> Text {
        let v = self.v;
        let size = v.f(1);
        let mut doc = TextDocument::new(self.string(TEXT), self.string(FONT), size);
        // A hundredth of the size.
        doc.style.tracking = v.f(5) * 10.;
        doc.style.leading = Some(size * v.f(6) * 0.01);
        self.paint(&mut doc, 7, 3, 9, 8);
        Text {
            doc,
            align: match v.popup(ALIGNMENT) {
                1 => "left",
                3 => "right",
                _ => "center",
            },
            direction: v.popup(DIRECTION),
            place: Place::At(self.point(2, [320., 180.])),
            composite: v.b(4),
            rotation: 0.,
            shear: 0.,
            visible: f64::INFINITY,
            fade: 0.,
        }
    }

    fn path(&self) -> Text {
        let v = self.v;
        let size = v.f(13);
        let mut doc = TextDocument::new(self.string(TEXT), self.string(FONT), size);
        // In pixels.
        doc.style.tracking = v.f(5) / size.max(1e-3) * 1000.;
        doc.style.leading = Some(size * v.f(54) * 0.01);
        doc.style.baseline_shift = v.f(6);
        doc.style.horizontal_scale = v.f(10);
        doc.style.vertical_scale = v.f(11);
        self.paint(&mut doc, 36, 15, 38, 37);
        let shape = match v.p.mask_paths.first() {
            Some(mask) => mask.shape.clone(),
            None => shape(
                v.popup(21),
                [
                    self.point(18, [128., 180.]),
                    self.point(17, [160., 144.]),
                    self.point(19, [480., 144.]),
                    self.point(20, [512., 180.]),
                ],
            ),
        };
        Text {
            doc,
            align: ["left", "right", "center", "force"][(v.popup(2) - 1).clamp(0, 3) as usize],
            direction: 1,
            place: Place::Path {
                shape,
                reverse: v.b(34),
                perpendicular: v.b(23),
                first: v.f(3),
                last: v.f(4),
            },
            composite: v.b(16),
            rotation: v.f(9).to_radians(),
            shear: v.f(12).to_radians(),
            visible: v.f(27),
            fade: v.f(28),
        }
    }

    /// As BAE had both up to 0.2.3, with numbers of its own: 1 was the text.
    fn before(&self, path: bool) -> Text {
        let v = self.v;
        let number = |id, default| v.raw(id).and_then(Value::as_f64).unwrap_or(default);
        let menu = |id, default: i64| number(id, default as f64) as i64;
        let color = |id, default| match v.raw(id) {
            Some(Value::Color(c)) => *c,
            _ => default,
        };
        let string =
            |id, default: &'static str| v.raw(id).and_then(Value::as_str).unwrap_or(default);
        let size = number(3, 48.);
        let mut doc = TextDocument::new(string(1, "Text"), string(2, "ArialMT"), size);
        doc.style.tracking = number(4, 0.);
        let option = menu(9, 1);
        doc.style.fill_color = match option {
            2 => [0.; 4],
            _ => color(5, WHITE),
        };
        doc.style.stroke_color = (option != 1).then(|| color(6, [0., 0., 0., 1.]));
        doc.style.stroke_width = number(7, 0.);
        doc.style.stroke_over_fill = option == 4;
        let on = |id, default| v.raw(id).and_then(Value::as_bool).unwrap_or(default);
        let place = if path {
            let kind = menu(11, 1);
            Place::Path {
                shape: match v.p.mask_paths.first() {
                    Some(mask) => mask.shape.clone(),
                    None => shape(
                        kind,
                        [
                            self.point(12, [64., 180.]),
                            self.point(13, [200., 60.]),
                            self.point(14, [440., 300.]),
                            self.point(15, [576., 180.]),
                        ],
                    ),
                },
                reverse: on(17, false),
                perpendicular: on(18, true),
                first: number(19, 0.),
                last: -number(20, 0.),
            }
        } else {
            Place::At(self.point(10, [320., 180.]))
        };
        let align = menu(8, if path { 1 } else { 2 });
        Text {
            doc,
            align: ["left", "center", "right", "force"][(align - 1).clamp(0, 3) as usize],
            direction: 1,
            place,
            composite: true,
            rotation: 0.,
            shear: 0.,
            visible: f64::INFINITY,
            fade: 0.,
        }
    }
}

impl Text {
    fn layout(&self) -> Result<TextLayout, RenderError> {
        let mut doc = self.doc.clone();
        let on_path = matches!(self.place, Place::Path { .. });
        doc.paragraph.justification = match self.align {
            // By what is drawn, below.
            _ if !on_path => "left",
            "force" => "left",
            other => other,
        }
        .into();
        let mut layout = TextProvider::shared().layout_for_render(&doc)?;
        if layout.lines.is_empty() || layout.chars.is_empty() {
            return Ok(layout);
        }
        layout.styles = (layout.chars.iter())
            .map(|c| CharacterStyle::plain(c.paint))
            .collect();
        self.characters(&mut layout);
        match &self.place {
            Place::At(at) => self.stand(&mut layout, *at),
            Place::Path {
                shape,
                reverse,
                perpendicular,
                first,
                last,
            } => {
                align(
                    &mut layout,
                    self.align,
                    bae_text::path::length(shape),
                    [*first, *last],
                );
                let options = TextPathOptions {
                    mask: PrimPath::root(),
                    reverse: *reverse,
                    perpendicular: *perpendicular,
                    force_alignment: false,
                    first_margin: *first,
                    last_margin: 0.,
                };
                bae_text::path::place_on_path(&mut layout, shape, &options, "left", [0.; 2]);
            }
        }
        Ok(layout)
    }

    /// Each character's rotation and shear, about the middle of its foot, and
    /// how much it is there.
    fn characters(&self, layout: &mut TextLayout) {
        let mut seen = 0.;
        for (c, style) in layout.chars.iter().zip(&mut layout.styles) {
            let foot = Vec2::new(c.origin.x + (c.advance - c.tracking) / 2., c.origin.y);
            if self.rotation != 0. || self.shear != 0. {
                style.transform = Affine::translate(foot)
                    * Affine::rotate(self.rotation)
                    * Affine::skew(-self.shear.tan(), 0.)
                    * Affine::translate(-foot);
            }
            let left = self.visible - seen;
            let there = if self.fade > 0. {
                left / self.fade
            } else {
                left.floor()
            };
            style.opacity = there.clamp(0., 1.) as f32;
            seen += 1.;
        }
    }

    /// AE 26.2.1's Basic Text: a line's middle or end is that of its ink, taken
    /// from where its first character starts; the lines' heights together are
    /// around the position. Vertical text is upright in cells as high as the size,
    /// or turned, where a line is as long as its characters' advances.
    fn stand(&self, layout: &mut TextLayout, [x, y]: [f64; 2]) {
        let size = self.doc.style.font_size;
        let leading = self.doc.style.leading.unwrap_or(size * 1.2);
        let lines = layout.lines.clone();
        let half = (lines.len() - 1) as f64 / 2.;
        for (k, line) in lines.iter().enumerate() {
            let chars = line.chars.clone();
            let across = (k as f64 - half) * leading;
            if self.direction == 2 {
                let between = size * self.doc.style.tracking * 0.001;
                let cell = size + between;
                let whole = cell * chars.len() as f64 - between;
                let start = match self.align {
                    "left" => 0.,
                    "right" => -whole,
                    _ => -whole / 2.,
                };
                for (n, i) in chars.enumerate() {
                    let c = &layout.chars[i];
                    let to = Vec2::new(
                        x - across - (c.advance - c.tracking) / 2.,
                        y + start + n as f64 * cell + c.rise,
                    );
                    let place = Affine::translate(to - c.origin.to_vec2());
                    layout.styles[i].transform = place * layout.styles[i].transform;
                }
                continue;
            }
            let ink = |i: usize| {
                let (from, to) = layout.ink_span(i)?;
                let at = layout.chars[i].origin.x;
                Some((at + from, at + to))
            };
            let ends = chars.clone().filter(|_| self.direction != 3);
            let ends = ends.filter_map(ink);
            let ends = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            let (from, to) = ends.unwrap_or((line.x, line.x + line.width));
            let start = match self.align {
                "left" => 0.,
                "right" => from - to,
                _ => (from - to) / 2.,
            };
            let foot = (line.ascent - line.descent) / 2. + across;
            let place = Affine::translate((start - line.x, foot - line.baseline));
            let turned = match self.direction {
                3 => Affine::rotate(std::f64::consts::FRAC_PI_2),
                _ => Affine::IDENTITY,
            };
            let place = Affine::translate((x, y)) * turned * place;
            for i in chars {
                layout.styles[i].transform = place * layout.styles[i].transform;
            }
        }
    }
}

/// Path Text's alignment: moves each line's characters along a path `length` long,
/// from its first margin on. By the characters' advances, where a text layer goes
/// by its ink.
fn align(layout: &mut TextLayout, how: &str, length: f64, [first, last]: [f64; 2]) {
    for line in &layout.lines {
        let left = length + last - first - line.width;
        let gaps = line.chars.len().saturating_sub(1).max(1) as f64;
        let (start, gap) = match how {
            "right" => (left, 0.),
            // Both margins move it.
            "center" => ((length - line.width) / 2. + last, 0.),
            "force" => (0., left / gaps),
            _ => (0., 0.),
        };
        for (n, i) in line.chars.clone().enumerate() {
            let style = &mut layout.styles[i];
            style.along = start + gap * n as f64;
            style.transform = Affine::translate((style.along, 0.)) * style.transform;
        }
    }
}

impl TextFx {
    fn text(&self, v: Params<'_>, layer: IRect) -> Text {
        let read = Read { v, layer };
        match v.raw(1) {
            Some(Value::String(_)) => read.before(self.path),
            _ if self.path => read.path(),
            _ => read.basic(),
        }
    }
    fn source(&self, text: Text) -> Result<Arc<TextSource>, RenderError> {
        let mut cache = self.cache.lock();
        if let Some(entry) = cache.iter_mut().find(|e| e.text == text) {
            entry.kept.touch();
            return Ok(entry.source.clone());
        }
        let source = Arc::new(TextSource::new(Arc::new(text.layout()?)));
        if cache.len() >= 16 {
            cache.pop_front();
        }
        let bytes = source.layout().bytes();
        while !cache_memory::fits(bytes)
            && let Some(old) = cache.iter().position(|e| e.kept.is_old())
        {
            cache.remove(old);
        }
        cache.push_back(Entry {
            text,
            source: source.clone(),
            kept: Kept::new(bytes),
        });
        Ok(source)
    }
}

impl Effect for TextFx {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn path_dependencies(&self, p: &EffectParams<'_>) -> Option<MaskSelect> {
        let before = matches!(p.value(1), Some(Value::String(_)));
        match p.value(if before { 16 } else { 29 }) {
            Some(Value::PrimRef(path)) if self.path => Some(MaskSelect::One(path.clone())),
            _ => None,
        }
    }
    fn render(
        &self,
        t: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(t, p, input, roi)
    }
}
impl TargetEffect for TextFx {
    fn encode(
        &self,
        t: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let grid = image_grid::grid_scale(p, input);
        let layer = if p.layer_bounds.is_empty() {
            image_grid::pixel_rect(input.rect, 1. / (p.scale * grid))
        } else {
            p.layer_bounds
        };
        let v = Params::new(&self.def, p);
        let text = self.text(v, layer);
        let composite = text.composite;
        let source = self.source(text)?;
        let bounds = pixel_bounds(source.layout());
        let visible = IRect::new(
            (roi.x0 as f64 / p.scale).floor() as i32,
            (roi.y0 as f64 / p.scale).floor() as i32,
            (roi.x1 as f64 / p.scale).ceil() as i32,
            (roi.y1 as f64 / p.scale).ceil() as i32,
        )
        .inflate(1)
        .intersect(&bounds);
        if visible.is_empty() && composite {
            return Ok(input.clone());
        }
        // Vello returns full-resolution layer coordinates at the requested density.
        let stamp = match visible.is_empty() {
            true => None,
            false => {
                let mut stamp = source.render_on(t.gpu(), visible, p.scale)?;
                stamp.rect = image_grid::pixel_rect(stamp.rect, grid * p.scale);
                stamp.pixel_scale *= grid * p.scale;
                Some(stamp)
            }
        };
        COMPOSE.dispatch_at(
            "main",
            t,
            v,
            roi,
            input,
            [stamp.as_ref()],
            [0, 0],
            |w, header| {
                let shown = f32::from(u8::from(stamp.is_some()));
                w.f32s(header + 231 * 16, &[shown, f32::from(u8::from(composite))]);
                w.u32(STORE, p.store() as u32);
            },
        )
    }
}
