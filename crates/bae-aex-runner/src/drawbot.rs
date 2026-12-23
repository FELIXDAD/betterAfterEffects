//! Drawbot, the suites a plug-in draws its own controls with. What it draws is
//! recorded ([`DrawCmd`]): the user interface draws it, in another process.

// The SDK's constants are unsigned on macOS and signed on Windows.
#![allow(clippy::unnecessary_cast)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;

use after_effects_sys as ae;
use bae_aex_host::ui::{Align, DrawCmd, PathEl, Rgba};

const RGB24: i32 = ae::kDRAWBOT_PixelLayout_24RGB as i32;
const BGR24: i32 = ae::kDRAWBOT_PixelLayout_24BGR as i32;
const RGB32: i32 = ae::kDRAWBOT_PixelLayout_32RGB as i32;
const BGR32: i32 = ae::kDRAWBOT_PixelLayout_32BGR as i32;
const ARGB32: i32 = ae::kDRAWBOT_PixelLayout_32ARGB_Straight as i32;
const ARGB32_PREMULTIPLIED: i32 = ae::kDRAWBOT_PixelLayout_32ARGB_Premul as i32;
const BGRA32: i32 = ae::kDRAWBOT_PixelLayout_32BGRA_Straight as i32;
const BGRA32_PREMULTIPLIED: i32 = ae::kDRAWBOT_PixelLayout_32BGRA_Premul as i32;
const EVEN_ODD: i32 = ae::kDRAWBOT_FillType_EvenOdd as i32;
const CENTER: i32 = ae::kDRAWBOT_TextAlignment_Center as i32;
const RIGHT: i32 = ae::kDRAWBOT_TextAlignment_Right as i32;
const WHOLE: i32 = ae::kDRAWBOT_TextTruncation_None as i32;
const CUT_OFF: i32 = ae::kDRAWBOT_TextTruncation_End as i32;

/// A pen, brush, font, path or image. A plug-in only ever has its number, as a
/// pointer nobody follows, so one it made up is an error and nothing else.
struct Object {
    /// How many times it has to be released.
    held: u32,
    what: What,
}

enum What {
    Pen {
        color: Rgba,
        width: f32,
        dashes: Vec<f32>,
    },
    Brush(Rgba),
    Font(f32),
    Path(Vec<PathEl>),
    Image {
        size: [u32; 2],
        rgba8: Vec<u8>,
        scale: f32,
    },
}

struct Canvas {
    objects: BTreeMap<usize, Object>,
    made: usize,
    drawing: Vec<DrawCmd>,
    /// What shows, on the surface: the control, and what was clipped of it.
    clip: [f32; 4],
    /// From what the plug-in draws to the surface: x' = a x + c y + e and
    /// y' = b x + d y + f.
    matrix: [f32; 6],
    kept: Vec<([f32; 4], [f32; 6])>,
    scale: f32,
    smooth: ae::DRAWBOT_InterpolationPolicy,
    antialias: ae::DRAWBOT_AntiAliasPolicy,
}

const AS_IT_IS: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

static CANVAS: Mutex<Canvas> = Mutex::new(Canvas {
    objects: BTreeMap::new(),
    made: 0,
    drawing: Vec::new(),
    clip: [0.0; 4],
    matrix: AS_IT_IS,
    kept: Vec::new(),
    scale: 1.0,
    smooth: ae::kDRAWBOT_InterpolationPolicy_Default as i32,
    antialias: ae::kDRAWBOT_AntiAliasPolicy_Default as i32,
});

/// The commands of one control: a plug-in that never ends does not fill the
/// memory.
const MOST: usize = 1 << 18;

fn canvas() -> std::sync::MutexGuard<'static, Canvas> {
    CANVAS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Begins the drawing of a control at `frame` (left, top, right, bottom).
pub(crate) fn begin(frame: [i32; 4], scale: f32) {
    let mut canvas = canvas();
    canvas.drawing.clear();
    canvas.clip = frame.map(|v| v as f32);
    canvas.matrix = AS_IT_IS;
    canvas.kept.clear();
    canvas.scale = scale;
}

/// What was drawn since [`begin`].
pub(crate) fn end() -> Vec<DrawCmd> {
    std::mem::take(&mut canvas().drawing)
}

// The handles of the one drawing there is.
const DRAWING: usize = 0x10;
const SUPPLIER: usize = 0x20;
const SURFACE: usize = 0x30;

fn handle<T>(number: usize) -> *mut T {
    std::ptr::without_provenance_mut(number)
}

fn ok() -> ae::SPErr {
    ae::kSPNoError as ae::SPErr
}

#[track_caller]
fn bad() -> ae::SPErr {
    crate::gaps::refused(ae::PF_Err_BAD_CALLBACK_PARAM as ae::PF_Err) as ae::SPErr
}

/// Writes `value` where the plug-in wants it.
#[track_caller]
fn give<T>(out: *mut T, value: T) -> ae::SPErr {
    if out.is_null() {
        return bad();
    }
    // SAFETY: the plug-in's out pointer.
    unsafe { out.write(value) };
    ok()
}

fn read<T: Copy>(from: *const T) -> Option<T> {
    // SAFETY: a value the plug-in passes for this call, or null.
    unsafe { from.as_ref() }.copied()
}

fn rgba(c: ae::DRAWBOT_ColorRGBA) -> Rgba {
    [c.red, c.green, c.blue, c.alpha].map(|v| if v.is_finite() { v } else { 0.0 })
}

impl Canvas {
    fn make<T>(&mut self, what: What, out: *mut *mut T) -> ae::SPErr {
        self.made += 1;
        let number = SURFACE + self.made * 0x10;
        let object = Object { held: 1, what };
        let done = give(out, handle(number));
        if done == ok() {
            self.objects.insert(number, object);
        }
        done
    }

    fn what<T>(&self, object: *mut T) -> Option<&What> {
        Some(&self.objects.get(&object.addr())?.what)
    }

    fn path(&mut self, path: ae::DRAWBOT_PathRef) -> Option<&mut Vec<PathEl>> {
        match &mut self.objects.get_mut(&path.addr())?.what {
            What::Path(path) if path.len() < MOST => Some(path),
            _ => None,
        }
    }

    fn draw(&mut self, command: DrawCmd) -> ae::SPErr {
        if self.drawing.len() < MOST {
            self.drawing.push(command);
        }
        ok()
    }
}

// ---- the drawing ----

pub(crate) unsafe extern "C" fn drawing_reference(
    context: ae::PF_ContextH,
    out: *mut ae::DRAWBOT_DrawRef,
) -> ae::PF_Err {
    if context.is_null() {
        return bad() as ae::PF_Err;
    }
    give(out, handle(DRAWING)) as ae::PF_Err
}

unsafe extern "C" fn supplier(
    _: ae::DRAWBOT_DrawRef,
    out: *mut ae::DRAWBOT_SupplierRef,
) -> ae::SPErr {
    give(out, handle(SUPPLIER))
}

unsafe extern "C" fn surface(
    _: ae::DRAWBOT_DrawRef,
    out: *mut ae::DRAWBOT_SurfaceRef,
) -> ae::SPErr {
    give(out, handle(SURFACE))
}

pub(crate) static DRAW_SUITE: ae::DRAWBOT_DrawbotSuite1 = ae::DRAWBOT_DrawbotSuite1 {
    GetSupplier: Some(supplier),
    GetSurface: Some(surface),
};

// ---- what it is drawn with ----

unsafe extern "C" fn new_pen(
    _: ae::DRAWBOT_SupplierRef,
    color: *const ae::DRAWBOT_ColorRGBA,
    width: f32,
    out: *mut ae::DRAWBOT_PenRef,
) -> ae::SPErr {
    let Some(color) = read(color).map(rgba) else {
        return bad();
    };
    let dashes = Vec::new();
    let pen = What::Pen {
        color,
        width,
        dashes,
    };
    canvas().make(pen, out)
}

unsafe extern "C" fn new_brush(
    _: ae::DRAWBOT_SupplierRef,
    color: *const ae::DRAWBOT_ColorRGBA,
    out: *mut ae::DRAWBOT_BrushRef,
) -> ae::SPErr {
    match read(color).map(rgba) {
        Some(color) => canvas().make(What::Brush(color), out),
        None => bad(),
    }
}

/// AE 26.2.1's.
const FONT_SIZE: f32 = 12.0;

unsafe extern "C" fn default_font_size(_: ae::DRAWBOT_SupplierRef, out: *mut f32) -> ae::SPErr {
    give(out, FONT_SIZE)
}

unsafe extern "C" fn new_default_font(
    _: ae::DRAWBOT_SupplierRef,
    size: f32,
    out: *mut ae::DRAWBOT_FontRef,
) -> ae::SPErr {
    match size {
        s if s > 0.0 && s < 1000.0 => canvas().make(What::Font(s), out),
        // (No size is the usual one.)
        0.0 => canvas().make(What::Font(FONT_SIZE), out),
        _ => bad(),
    }
}

unsafe extern "C" fn new_path(
    _: ae::DRAWBOT_SupplierRef,
    out: *mut ae::DRAWBOT_PathRef,
) -> ae::SPErr {
    canvas().make(What::Path(Vec::new()), out)
}

unsafe extern "C" fn new_image(
    _: ae::DRAWBOT_SupplierRef,
    width: std::ffi::c_int,
    height: std::ffi::c_int,
    row_bytes: std::ffi::c_int,
    layout: ae::DRAWBOT_PixelLayout,
    data: *const c_void,
    out: *mut ae::DRAWBOT_ImageRef,
) -> ae::SPErr {
    // Where red, green, blue and alpha are in a pixel, and how long it is.
    let (at, alpha, len) = match layout {
        RGB24 => ([0, 1, 2], None, 3),
        BGR24 => ([2, 1, 0], None, 3),
        RGB32 => ([1, 2, 3], None, 4),
        BGR32 => ([2, 1, 0], None, 4),
        ARGB32 | ARGB32_PREMULTIPLIED => ([1, 2, 3], Some(0), 4),
        BGRA32 | BGRA32_PREMULTIPLIED => ([2, 1, 0], Some(3), 4),
        _ => return bad(),
    };
    let straight = matches!(layout, ARGB32 | BGRA32);
    let fits = |v: i32| (1..=8192).contains(&v);
    if data.is_null() || !fits(width) || !fits(height) || row_bytes < width * len {
        return bad();
    }
    let [w, h, row, len] = [width, height, row_bytes, len].map(|v| v as usize);
    let mut rgba8 = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        // SAFETY: the plug-in's image has `height` rows, `row_bytes` apart.
        let pixels = unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(y * row), w * len) };
        for pixel in pixels.chunks_exact(len) {
            let alpha = alpha.map_or(255, |i: usize| pixel[i]);
            let part = |c: u8| match straight {
                true => ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8,
                false => c.min(alpha),
            };
            rgba8.extend(at.map(|i: usize| part(pixel[i])));
            rgba8.push(alpha);
        }
    }
    let image = What::Image {
        size: [w as u32, h as u32],
        rgba8,
        scale: 1.0,
    };
    canvas().make(image, out)
}

unsafe extern "C" fn yes(_: ae::DRAWBOT_SupplierRef, out: *mut ae::DRAWBOT_Boolean) -> ae::SPErr {
    give(out, 1)
}

unsafe extern "C" fn no(_: ae::DRAWBOT_SupplierRef, out: *mut ae::DRAWBOT_Boolean) -> ae::SPErr {
    give(out, 0)
}

unsafe extern "C" fn retain(object: ae::DRAWBOT_ObjectRef) -> ae::SPErr {
    match canvas().objects.get_mut(&object.addr()) {
        Some(object) => {
            object.held += 1;
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn release(object: ae::DRAWBOT_ObjectRef) -> ae::SPErr {
    let objects = &mut canvas().objects;
    let Some(found) = objects.get_mut(&object.addr()) else {
        // (The surface and the supplier live as long as BAE.)
        return if object.addr() <= SURFACE {
            ok()
        } else {
            bad()
        };
    };
    found.held -= 1;
    if found.held == 0 {
        objects.remove(&object.addr());
    }
    ok()
}

pub(crate) static SUPPLIER_SUITE: ae::DRAWBOT_SupplierSuite1 = ae::DRAWBOT_SupplierSuite1 {
    NewPen: Some(new_pen),
    NewBrush: Some(new_brush),
    SupportsText: Some(yes),
    GetDefaultFontSize: Some(default_font_size),
    NewDefaultFont: Some(new_default_font),
    NewImageFromBuffer: Some(new_image),
    NewPath: Some(new_path),
    SupportsPixelLayoutBGRA: Some(yes),
    PrefersPixelLayoutBGRA: Some(yes),
    SupportsPixelLayoutARGB: Some(yes),
    PrefersPixelLayoutARGB: Some(no),
    RetainObject: Some(retain),
    ReleaseObject: Some(release),
};

unsafe extern "C" fn set_dashes(
    pen: ae::DRAWBOT_PenRef,
    pattern: *const f32,
    count: std::ffi::c_int,
) -> ae::SPErr {
    let count = count.clamp(0, 64) as usize;
    if pattern.is_null() && count > 0 {
        return bad();
    }
    let given = match count {
        0 => Vec::new(),
        // SAFETY: the plug-in's `count` numbers.
        _ => unsafe { std::slice::from_raw_parts(pattern, count) }.to_vec(),
    };
    let given = match given.iter().all(|v| *v > 0.0 && v.is_finite()) {
        true => given,
        false => Vec::new(),
    };
    match canvas().objects.get_mut(&pen.addr()).map(|o| &mut o.what) {
        Some(What::Pen { dashes, .. }) => {
            *dashes = given;
            ok()
        }
        _ => bad(),
    }
}

pub(crate) static PEN_SUITE: ae::DRAWBOT_PenSuite1 = ae::DRAWBOT_PenSuite1 {
    SetDashPattern: Some(set_dashes),
};

unsafe extern "C" fn set_scale(image: ae::DRAWBOT_ImageRef, factor: f32) -> ae::SPErr {
    match canvas().objects.get_mut(&image.addr()).map(|o| &mut o.what) {
        Some(What::Image { scale, .. }) if factor > 0.0 && factor.is_finite() => {
            // An image made for a screen with two pixels a point has 2.
            *scale = 1.0 / factor;
            ok()
        }
        _ => bad(),
    }
}

pub(crate) static IMAGE_SUITE: ae::DRAWBOT_ImageSuite1 = ae::DRAWBOT_ImageSuite1 {
    SetScaleFactor: Some(set_scale),
};

// ---- paths ----

fn add(path: ae::DRAWBOT_PathRef, pieces: impl IntoIterator<Item = PathEl>) -> ae::SPErr {
    match canvas().path(path) {
        Some(path) => {
            path.extend(pieces);
            ok()
        }
        None => bad(),
    }
}

unsafe extern "C" fn move_to(path: ae::DRAWBOT_PathRef, x: f32, y: f32) -> ae::SPErr {
    add(path, [PathEl::Move([x, y])])
}

unsafe extern "C" fn line_to(path: ae::DRAWBOT_PathRef, x: f32, y: f32) -> ae::SPErr {
    add(path, [PathEl::Line([x, y])])
}

unsafe extern "C" fn bezier_to(
    path: ae::DRAWBOT_PathRef,
    a: *const ae::DRAWBOT_PointF32,
    b: *const ae::DRAWBOT_PointF32,
    c: *const ae::DRAWBOT_PointF32,
) -> ae::SPErr {
    let point = |p| read::<ae::DRAWBOT_PointF32>(p).map(|p| [p.x, p.y]);
    match (point(a), point(b), point(c)) {
        (Some(a), Some(b), Some(c)) => add(path, [PathEl::Curve([a, b, c])]),
        _ => bad(),
    }
}

fn rectangle(r: ae::DRAWBOT_RectF32) -> [PathEl; 5] {
    let [right, bottom] = [r.left + r.width, r.top + r.height];
    [
        PathEl::Move([r.left, r.top]),
        PathEl::Line([right, r.top]),
        PathEl::Line([right, bottom]),
        PathEl::Line([r.left, bottom]),
        PathEl::Close,
    ]
}

unsafe extern "C" fn add_rect(
    path: ae::DRAWBOT_PathRef,
    rect: *const ae::DRAWBOT_RectF32,
) -> ae::SPErr {
    match read(rect) {
        Some(rect) => add(path, rectangle(rect)),
        None => bad(),
    }
}

unsafe extern "C" fn add_arc(
    path: ae::DRAWBOT_PathRef,
    center: *const ae::DRAWBOT_PointF32,
    radius: f32,
    start: f32,
    sweep: f32,
) -> ae::SPErr {
    let Some(center) = read(center) else {
        return bad();
    };
    let arc = PathEl::Arc {
        center: [center.x, center.y],
        radius,
        start,
        sweep,
    };
    add(path, [arc])
}

unsafe extern "C" fn close(path: ae::DRAWBOT_PathRef) -> ae::SPErr {
    add(path, [PathEl::Close])
}

pub(crate) static PATH_SUITE: ae::DRAWBOT_PathSuite1 = ae::DRAWBOT_PathSuite1 {
    MoveTo: Some(move_to),
    LineTo: Some(line_to),
    BezierTo: Some(bezier_to),
    AddRect: Some(add_rect),
    AddArc: Some(add_arc),
    Close: Some(close),
};

// ---- drawing ----

unsafe extern "C" fn push(_: ae::DRAWBOT_SurfaceRef) -> ae::SPErr {
    let mut canvas = canvas();
    let now = (canvas.clip, canvas.matrix);
    canvas.kept.push(now);
    canvas.draw(DrawCmd::Save)
}

unsafe extern "C" fn pop(_: ae::DRAWBOT_SurfaceRef) -> ae::SPErr {
    let mut canvas = canvas();
    match canvas.kept.pop() {
        Some(kept) => {
            (canvas.clip, canvas.matrix) = kept;
            canvas.draw(DrawCmd::Restore)
        }
        None => bad(),
    }
}

unsafe extern "C" fn paint_rect(
    _: ae::DRAWBOT_SurfaceRef,
    color: *const ae::DRAWBOT_ColorRGBA,
    rect: *const ae::DRAWBOT_RectF32,
) -> ae::SPErr {
    let (Some(color), Some(rect)) = (read(color).map(rgba), read(rect)) else {
        return bad();
    };
    let path = rectangle(rect).to_vec();
    canvas().draw(DrawCmd::Fill {
        path,
        color,
        even_odd: false,
    })
}

unsafe extern "C" fn fill_path(
    _: ae::DRAWBOT_SurfaceRef,
    brush: ae::DRAWBOT_BrushRef,
    path: ae::DRAWBOT_PathRef,
    fill: ae::DRAWBOT_FillType,
) -> ae::SPErr {
    let mut canvas = canvas();
    let (Some(What::Brush(color)), Some(What::Path(path))) =
        (canvas.what(brush), canvas.what(path))
    else {
        return bad();
    };
    let (color, path) = (*color, path.clone());
    let even_odd = fill == EVEN_ODD;
    canvas.draw(DrawCmd::Fill {
        path,
        color,
        even_odd,
    })
}

unsafe extern "C" fn stroke_path(
    _: ae::DRAWBOT_SurfaceRef,
    pen: ae::DRAWBOT_PenRef,
    path: ae::DRAWBOT_PathRef,
) -> ae::SPErr {
    let mut canvas = canvas();
    let (
        Some(What::Pen {
            color,
            width,
            dashes,
        }),
        Some(What::Path(path)),
    ) = (canvas.what(pen), canvas.what(path))
    else {
        return bad();
    };
    let stroke = DrawCmd::Stroke {
        path: path.clone(),
        color: *color,
        width: *width,
        dashes: dashes.clone(),
    };
    canvas.draw(stroke)
}

fn sides(r: ae::DRAWBOT_Rect32) -> [f32; 4] {
    let [right, bottom] = [
        r.left.saturating_add(r.width),
        r.top.saturating_add(r.height),
    ];
    [r.left, r.top, right, bottom].map(|v| v as f32)
}

fn common([a, b, c, d]: [f32; 4], [e, f, g, h]: [f32; 4]) -> [f32; 4] {
    let (left, top) = (a.max(e), b.max(f));
    [left, top, c.min(g).max(left), d.min(h).max(top)]
}

/// The least rect (left, top, right, bottom) that has all of `rect` through `m`.
fn around([left, top, right, bottom]: [f32; 4], m: [f32; 6]) -> [f32; 4] {
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let none = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    corners.iter().fold(none, |r, (x, y)| {
        let (x, y) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]
    })
}

/// How many times as large `m` makes an area.
fn area(m: [f32; 6]) -> f32 {
    m[0] * m[3] - m[1] * m[2]
}

fn undone(m: [f32; 6]) -> Option<[f32; 6]> {
    let area = area(m);
    let [a, b, c, d, e, f] = m;
    (area != 0.0).then(|| {
        let [a, b, c, d] = [d / area, -b / area, -c / area, a / area];
        [a, b, c, d, -(a * e + c * f), -(b * e + d * f)]
    })
}

unsafe extern "C" fn clip(
    _: ae::DRAWBOT_SurfaceRef,
    _: ae::DRAWBOT_SupplierRef,
    rect: *const ae::DRAWBOT_Rect32,
) -> ae::SPErr {
    let Some(rect) = read(rect).map(sides) else {
        return bad();
    };
    let mut canvas = canvas();
    canvas.clip = common(canvas.clip, around(rect, canvas.matrix));
    canvas.draw(DrawCmd::Clip(rect))
}

unsafe extern "C" fn clip_bounds(
    _: ae::DRAWBOT_SurfaceRef,
    out: *mut ae::DRAWBOT_Rect32,
) -> ae::SPErr {
    // In what the plug-in draws in now, whole numbers around it.
    let canvas = canvas();
    let clip = undone(canvas.matrix).map_or([0.0; 4], |back| around(canvas.clip, back));
    let [left, top] = [clip[0], clip[1]].map(|v| v.floor() as i32);
    let [right, bottom] = [clip[2], clip[3]].map(|v| v.ceil() as i32);
    drop(canvas);
    let bounds = ae::DRAWBOT_Rect32 {
        left,
        top,
        width: right - left,
        height: bottom - top,
    };
    give(out, bounds)
}

unsafe extern "C" fn is_within_clip(
    _: ae::DRAWBOT_SurfaceRef,
    rect: *const ae::DRAWBOT_Rect32,
    out: *mut ae::DRAWBOT_Boolean,
) -> ae::SPErr {
    let Some(rect) = read(rect).map(sides) else {
        return bad();
    };
    let canvas = canvas();
    let [left, top, right, bottom] = common(canvas.clip, around(rect, canvas.matrix));
    drop(canvas);
    give(out, u8::from(right > left && bottom > top))
}

unsafe extern "C" fn transform(
    _: ae::DRAWBOT_SurfaceRef,
    matrix: *const ae::DRAWBOT_MatrixF32,
) -> ae::SPErr {
    // A point is a row before the matrix, as everywhere in AE.
    match read(matrix).map(|m| m.mat) {
        Some([a, b, c]) if [a, b, c].as_flattened().iter().all(|v| v.is_finite()) => {
            let mut canvas = canvas();
            let new = [a[0], a[1], b[0], b[1], c[0], c[1]];
            // The new one first, then what was there.
            let m = canvas.matrix;
            let through = |x: f32, y: f32| [m[0] * x + m[2] * y, m[1] * x + m[3] * y];
            let ([a, b], [c, d]) = (through(new[0], new[1]), through(new[2], new[3]));
            let [e, f] = through(new[4], new[5]);
            canvas.matrix = [a, b, c, d, e + m[4], f + m[5]];
            canvas.draw(DrawCmd::Transform(new))
        }
        _ => bad(),
    }
}

unsafe extern "C" fn draw_string(
    _: ae::DRAWBOT_SurfaceRef,
    brush: ae::DRAWBOT_BrushRef,
    font: ae::DRAWBOT_FontRef,
    string: *const ae::DRAWBOT_UTF16Char,
    origin: *const ae::DRAWBOT_PointF32,
    align: ae::DRAWBOT_TextAlignment,
    truncation: ae::DRAWBOT_TextTruncation,
    width: f32,
) -> ae::SPErr {
    let mut canvas = canvas();
    let (Some(What::Brush(color)), Some(What::Font(size))) =
        (canvas.what(brush), canvas.what(font))
    else {
        return bad();
    };
    let (color, size) = (*color, *size);
    let Some(origin) = read(origin).filter(|_| !string.is_null()) else {
        return bad();
    };
    // SAFETY: UTF-16 that ends with a zero.
    let units = (0..4096)
        .map(|i| unsafe { *string.add(i) })
        .take_while(|u| *u != 0);
    let units: Vec<u16> = units.collect();
    canvas.draw(DrawCmd::Text {
        origin: [origin.x, origin.y],
        text: String::from_utf16_lossy(&units),
        size,
        color,
        align: match align {
            CENTER => Align::Center,
            RIGHT => Align::Right,
            _ => Align::Left,
        },
        width: (truncation != WHOLE && width > 0.0).then_some(width),
        ellipsis: truncation != CUT_OFF,
    })
}

unsafe extern "C" fn draw_image(
    _: ae::DRAWBOT_SurfaceRef,
    image: ae::DRAWBOT_ImageRef,
    origin: *const ae::DRAWBOT_PointF32,
    opacity: f32,
) -> ae::SPErr {
    let mut canvas = canvas();
    let (Some(What::Image { size, rgba8, scale }), Some(origin)) =
        (canvas.what(image), read(origin))
    else {
        return bad();
    };
    let image = DrawCmd::Image {
        origin: [origin.x, origin.y],
        size: *size,
        rgba8: rgba8.clone(),
        opacity,
        scale: *scale,
    };
    canvas.draw(image)
}

unsafe extern "C" fn set_smooth(
    _: ae::DRAWBOT_SurfaceRef,
    policy: ae::DRAWBOT_InterpolationPolicy,
) -> ae::SPErr {
    canvas().smooth = policy;
    ok()
}

unsafe extern "C" fn smooth(
    _: ae::DRAWBOT_SurfaceRef,
    out: *mut ae::DRAWBOT_InterpolationPolicy,
) -> ae::SPErr {
    give(out, canvas().smooth)
}

unsafe extern "C" fn set_antialias(
    _: ae::DRAWBOT_SurfaceRef,
    policy: ae::DRAWBOT_AntiAliasPolicy,
) -> ae::SPErr {
    canvas().antialias = policy;
    ok()
}

unsafe extern "C" fn antialias(
    _: ae::DRAWBOT_SurfaceRef,
    out: *mut ae::DRAWBOT_AntiAliasPolicy,
) -> ae::SPErr {
    give(out, canvas().antialias)
}

unsafe extern "C" fn flush(_: ae::DRAWBOT_SurfaceRef) -> ae::SPErr {
    ok()
}

unsafe extern "C" fn screen_scale(_: ae::DRAWBOT_SurfaceRef, out: *mut f32) -> ae::SPErr {
    let canvas = canvas();
    let scale = canvas.scale * area(canvas.matrix).abs().sqrt();
    drop(canvas);
    give(out, scale)
}

/// Version 2 has the last function, which 1 had not.
pub(crate) static SURFACE_SUITE: ae::DRAWBOT_SurfaceSuite2 = ae::DRAWBOT_SurfaceSuite2 {
    PushStateStack: Some(push),
    PopStateStack: Some(pop),
    PaintRect: Some(paint_rect),
    FillPath: Some(fill_path),
    StrokePath: Some(stroke_path),
    Clip: Some(clip),
    GetClipBounds: Some(clip_bounds),
    IsWithinClipBounds: Some(is_within_clip),
    Transform: Some(transform),
    DrawString: Some(draw_string),
    DrawImage: Some(draw_image),
    SetInterpolationPolicy: Some(set_smooth),
    GetInterpolationPolicy: Some(smooth),
    SetAntiAliasPolicy: Some(set_antialias),
    GetAntiAliasPolicy: Some(antialias),
    Flush: Some(flush),
    GetTransformToScreenScale: Some(screen_scale),
};

// ---- AE's own handles ----

/// Handles and guides as AE draws its own (PF_EffectCustomUIOverlayThemeSuite1):
/// what AE 26.2.1 tells a plug-in.
const FOREGROUND: Rgba = [0.7, 0.7, 0.7, 1.0];
const SHADOW: Rgba = [0.3, 0.3, 0.3, 0.75];
const STROKE: f32 = 2.0;
const VERTEX: f32 = 5.0;
const SHADOW_OFFSET: i32 = 1;

fn give_color(out: *mut ae::DRAWBOT_ColorRGBA, [red, green, blue, alpha]: Rgba) -> ae::PF_Err {
    let color = ae::DRAWBOT_ColorRGBA {
        red,
        green,
        blue,
        alpha,
    };
    give(out, color) as ae::PF_Err
}

unsafe extern "C" fn foreground(out: *mut ae::DRAWBOT_ColorRGBA) -> ae::PF_Err {
    give_color(out, FOREGROUND)
}

unsafe extern "C" fn shadow(out: *mut ae::DRAWBOT_ColorRGBA) -> ae::PF_Err {
    give_color(out, SHADOW)
}

unsafe extern "C" fn stroke_width(out: *mut f32) -> ae::PF_Err {
    give(out, STROKE) as ae::PF_Err
}

unsafe extern "C" fn vertex_size(out: *mut f32) -> ae::PF_Err {
    give(out, VERTEX) as ae::PF_Err
}

unsafe extern "C" fn shadow_offset(out: *mut ae::A_LPoint) -> ae::PF_Err {
    let (x, y) = (SHADOW_OFFSET as _, SHADOW_OFFSET as _);
    give(out, ae::A_LPoint { x, y }) as ae::PF_Err
}

/// Draws what `draw` makes of a colour: first its shadow, if it has one.
fn with_shadow(has_shadow: ae::PF_Boolean, draw: impl Fn(Rgba) -> DrawCmd) -> ae::PF_Err {
    let mut canvas = canvas();
    if has_shadow != 0 {
        let by = SHADOW_OFFSET as f32;
        canvas.draw(DrawCmd::Save);
        canvas.draw(DrawCmd::Transform([1.0, 0.0, 0.0, 1.0, by, by]));
        canvas.draw(draw(SHADOW));
        canvas.draw(DrawCmd::Restore);
    }
    canvas.draw(draw(FOREGROUND)) as ae::PF_Err
}

fn pieces(path: ae::DRAWBOT_PathRef) -> Option<Vec<PathEl>> {
    match canvas().what(path) {
        Some(What::Path(path)) => Some(path.clone()),
        _ => None,
    }
}

unsafe extern "C" fn stroke_handle(
    _: ae::DRAWBOT_DrawRef,
    path: ae::DRAWBOT_PathRef,
    has_shadow: ae::PF_Boolean,
) -> ae::PF_Err {
    let Some(path) = pieces(path) else {
        return bad() as ae::PF_Err;
    };
    with_shadow(has_shadow, |color| DrawCmd::Stroke {
        path: path.clone(),
        color,
        width: STROKE,
        dashes: Vec::new(),
    })
}

fn filled(has_shadow: ae::PF_Boolean, path: &[PathEl]) -> ae::PF_Err {
    with_shadow(has_shadow, |color| DrawCmd::Fill {
        path: path.to_vec(),
        color,
        even_odd: false,
    })
}

unsafe extern "C" fn fill_handle(
    _: ae::DRAWBOT_DrawRef,
    path: ae::DRAWBOT_PathRef,
    has_shadow: ae::PF_Boolean,
) -> ae::PF_Err {
    match pieces(path) {
        Some(path) => filled(has_shadow, &path),
        None => bad() as ae::PF_Err,
    }
}

unsafe extern "C" fn fill_vertex(
    _: ae::DRAWBOT_DrawRef,
    center: *const ae::A_FloatPoint,
    has_shadow: ae::PF_Boolean,
) -> ae::PF_Err {
    let Some(center) = read(center) else {
        return bad() as ae::PF_Err;
    };
    let square = ae::DRAWBOT_RectF32 {
        left: center.x as f32 - VERTEX / 2.0,
        top: center.y as f32 - VERTEX / 2.0,
        width: VERTEX,
        height: VERTEX,
    };
    filled(has_shadow, &rectangle(square))
}

pub(crate) static OVERLAY_THEME_SUITE: ae::PF_EffectCustomUIOverlayThemeSuite1 =
    ae::PF_EffectCustomUIOverlayThemeSuite1 {
        PF_GetPreferredForegroundColor: Some(foreground),
        PF_GetPreferredShadowColor: Some(shadow),
        PF_GetPreferredStrokeWidth: Some(stroke_width),
        PF_GetPreferredVertexSize: Some(vertex_size),
        PF_GetPreferredShadowOffset: Some(shadow_offset),
        PF_StrokePath: Some(stroke_handle),
        PF_FillPath: Some(fill_handle),
        PF_FillVertex: Some(fill_vertex),
    };
