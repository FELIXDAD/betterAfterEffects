//! Effects of artwork: what is seen of an object is another than its outline, and that stays as it
//! is. An effect is an `Effect` prim in the object's folder `effects`, the first one is done first.
//! Its `match_name` is the name Illustrator has for it in its files, its parameters are
//! `param:0001` … as [`Def`] counts them. One with `on` is done to that fill or stroke alone.
//!
//! Here are those that change outlines. Lengths are points of the drawing, whatever was done to the
//! object: Illustrator scales an effect only when it is asked to.

mod made;
mod soft;
mod warp;

use crate::NewEffect;
use bae_model::effect::param_attr;
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_vector::kurbo::{
    Affine, BezPath, Cap, Join, Line, ParamCurve as _, PathEl, PathSeg, Point, Rect, Shape as _,
    Stroke, Vec2,
};
use bae_vector::operators;
use bae_vector::path::{from_bez_path, to_bez_path};
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw, VectorScene};
use bae_vector::{Brush, FillRule, StrokeStyle};

/// The folder of an object's effects.
pub const FOLDER: &str = "effects";

/// What a parameter is in Illustrator's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Real,
    Int,
    Flag,
    /// Red, green or blue, 0 to 1: in the files the color is said in another way.
    Shade,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub id: u32,
    /// Its key in Illustrator's files.
    pub key: &'static str,
    pub kind: Kind,
    pub default: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Def {
    /// Illustrator's name.
    pub name: &'static str,
    /// What the user reads.
    pub title: &'static str,
    pub params: &'static [Param],
}

const fn real(id: u32, key: &'static str, default: f64) -> Param {
    Param {
        id,
        key,
        kind: Kind::Real,
        default,
    }
}

const fn shade(id: u32, key: &'static str) -> Param {
    Param {
        id,
        key,
        kind: Kind::Shade,
        default: 0.0,
    }
}

const fn int(id: u32, key: &'static str, default: f64) -> Param {
    Param {
        id,
        key,
        kind: Kind::Int,
        default,
    }
}

const fn flag(id: u32, key: &'static str, default: bool) -> Param {
    Param {
        id,
        key,
        kind: Kind::Flag,
        default: if default { 1.0 } else { 0.0 },
    }
}

pub const ROUND_CORNERS: &str = "Adobe Round Corners";
pub const PUCKER_BLOAT: &str = "Adobe Punk and Bloat";
pub const ZIG_ZAG: &str = "Adobe Zigzag";
pub const ROUGHEN: &str = "Adobe Roughen";
pub const TWIST: &str = "Adobe Twirl";
pub const OFFSET_PATH: &str = "Adobe Offset Path";
pub const TRANSFORM: &str = "Adobe Transform";
pub const TWEAK: &str = "Adobe Scribble and Tweak";
pub const FREE_DISTORT: &str = "Adobe Free Distort";
pub const SCRIBBLE: &str = "Adobe Scribble Fill";
pub const OUTLINE_STROKE: &str = "Adobe Outline Stroke";
pub const PATHFINDER: &str = "Adobe Pathfinder";
pub const SHAPE: &str = "Adobe Shape Effects";
pub use made::{is_made, is_made_name};
pub const WARP: &str = "Adobe Deform";
pub use warp::{STYLES as WARPS, Warp, bent, warped};
pub const SHADOW: &str = "Adobe Drop Shadow";
pub const OUTER_GLOW: &str = "Adobe Outer Glow";
pub const INNER_GLOW: &str = "Adobe Inner Glow";
pub const FEATHER: &str = "Adobe Fuzzy Mask";
pub const GAUSSIAN_BLUR: &str = "Adobe PSL Gaussian Blur";
pub use soft::{BLENDS, Make, Soft, is_soft, is_soft_name, size as picture_size};

pub const ALL: &[Def] = &[
    Def {
        name: ROUND_CORNERS,
        title: "Round Corners",
        params: &[real(1, "radius", 10.0)],
    },
    Def {
        name: PUCKER_BLOAT,
        title: "Pucker & Bloat",
        // (Percent; above 0 the anchors go to the middle.)
        params: &[real(1, "d_factor", 0.0)],
    },
    Def {
        name: ZIG_ZAG,
        title: "Zig Zag",
        params: &[
            real(1, "amount", 10.0),
            real(2, "ridges", 4.0),
            real(3, "roundness", 0.0),
            // (For its dialog, as the next one: `amount` is in points anyhow.)
            flag(4, "absoluteness", true),
            // Percent of the longer side.
            real(5, "relAmount", 10.0),
        ],
    },
    Def {
        name: ROUGHEN,
        title: "Roughen",
        params: &[
            // Percent of the longer side.
            real(1, "size", 5.0),
            // (An inch.)
            real(2, "detail", 10.0),
            real(3, "roundness", 0.0),
            // (For its dialog, as the next one: `size` is what counts.)
            flag(4, "absoluteness", false),
            real(5, "asiz", 5.0),
        ],
    },
    Def {
        name: TWIST,
        title: "Twist",
        params: &[real(1, "angle", 0.0)],
    },
    Def {
        name: OFFSET_PATH,
        title: "Offset Path",
        params: &[
            real(1, "ofst", 10.0),
            // 0 round, 1 bevel, 2 miter.
            int(2, "jntp", 2.0),
            real(3, "mlim", 4.0),
        ],
    },
    Def {
        name: TRANSFORM,
        title: "Transform",
        params: &[
            real(1, "scaleH_Percent", 100.0),
            real(2, "scaleV_Percent", 100.0),
            real(3, "moveH_Pts", 0.0),
            // (Up.)
            real(4, "moveV_Pts", 0.0),
            // (Against the clock.)
            real(5, "rotate_Degrees", 0.0),
            int(6, "numCopies", 0.0),
            // One of nine points, from the top left corner, 4 the middle.
            int(7, "pinPoint", 4.0),
            flag(8, "scaleLines", true),
            flag(9, "transformObjects", true),
            flag(10, "transformPatterns", true),
            flag(11, "reflectX", false),
            flag(12, "reflectY", false),
        ],
    },
    Def {
        name: TWEAK,
        title: "Tweak",
        params: &[
            // Percent of the longer side.
            real(1, "horz", 10.0),
            real(2, "vert", 10.0),
            // The same in points, for its dialog.
            real(3, "ahor", 10.0),
            real(4, "aver", 10.0),
            real(5, "absoluteness", 0.0),
            // What goes elsewhere: anchors, and the handles before and after them.
            flag(6, "anch", true),
            flag(7, "in", true),
            flag(8, "out", true),
        ],
    },
    Def {
        name: FREE_DISTORT,
        title: "Free Distort",
        // Corners of a box and where they went: the two at the top, from the left, and the two at
        // the bottom. (Up is above 0. Where the box is and how large makes no difference.)
        params: &[
            real(1, "src0h", 0.0),
            real(2, "src0v", 100.0),
            real(3, "src1h", 100.0),
            real(4, "src1v", 100.0),
            real(5, "src2h", 0.0),
            real(6, "src2v", 0.0),
            real(7, "src3h", 100.0),
            real(8, "src3v", 0.0),
            real(9, "dst0h", 0.0),
            real(10, "dst0v", 100.0),
            real(11, "dst1h", 100.0),
            real(12, "dst1v", 100.0),
            real(13, "dst2h", 0.0),
            real(14, "dst2v", 0.0),
            real(15, "dst3h", 100.0),
            real(16, "dst3v", 0.0),
        ],
    },
    Def {
        name: SCRIBBLE,
        title: "Scribble",
        params: &[
            real(1, "Angle", 30.0),
            // Points beyond the edge.
            real(2, "EdgeOverlap", 0.0),
            real(3, "EdgeOverlapVariation", 5.0),
            real(4, "StrokeWidth", 3.0),
            // 0 to 1, as its variation.
            real(5, "Scribbliness", 0.05),
            real(6, "ScribbleVariation", 0.01),
            real(7, "Spacing", 5.0),
            real(8, "SpacingVariation", 0.5),
        ],
    },
    Def {
        name: OUTLINE_STROKE,
        title: "Outline Stroke",
        params: &[],
    },
    Def {
        name: PATHFINDER,
        title: "Pathfinder",
        params: &[
            // From 0 on as the menu has them: Add, Intersect, Exclude, Subtract, Minus Back,
            // Divide, Trim, Merge, Crop, Outline, Hard Mix, Soft Mix.
            int(1, "Command", 0.0),
            // Of Soft Mix, 0 to 1.
            real(2, "Mix", 0.5),
        ],
    },
    Def {
        name: SHAPE,
        title: "Convert to Shape",
        params: &[
            // 0 a rectangle, 1 one with round corners, 2 an ellipse.
            int(1, "Shape", 0.0),
            flag(2, "Absolute", false),
            real(3, "AbsWidth", 36.0),
            real(4, "AbsHeight", 36.0),
            // On each side.
            real(5, "RelWidth", 18.0),
            real(6, "RelHeight", 18.0),
            real(7, "CornerRadius", 9.0),
        ],
    },
    Def {
        name: WARP,
        title: "Warp",
        params: &[
            // From 1 on, as [`WARPS`].
            int(1, "DeformStyle", 1.0),
            // -1 to 1, as the two below.
            real(2, "DeformValue", 0.5),
            real(3, "DeformHoriz", 0.0),
            real(4, "DeformVert", 0.0),
            // Its axis is vertical.
            flag(5, "Rotate", false),
        ],
    },
    Def {
        name: SHADOW,
        title: "Drop Shadow",
        params: &[
            // (As [`BLENDS`].)
            int(1, "blnd", 1.0),
            real(2, "opac", 0.75),
            real(3, "horz", 7.0),
            real(4, "vert", 7.0),
            real(5, "blur", 5.0),
            shade(6, "red"),
            shade(7, "green"),
            shade(8, "blue"),
            // 0: it has that color; 1: those of what it is of, `dark` percent of the way to black.
            int(9, "csrc", 0.0),
            real(10, "dark", 50.0),
        ],
    },
    Def {
        name: OUTER_GLOW,
        title: "Outer Glow",
        params: &[
            int(1, "blnd", 2.0),
            real(2, "opac", 0.75),
            real(3, "blur", 5.0),
            shade(4, "red"),
            shade(5, "green"),
            shade(6, "blue"),
        ],
    },
    Def {
        name: INNER_GLOW,
        title: "Inner Glow",
        params: &[
            int(1, "blnd", 2.0),
            real(2, "opac", 0.75),
            real(3, "blur", 5.0),
            shade(4, "red"),
            shade(5, "green"),
            shade(6, "blue"),
            // 0: from the middle, 1: from the edge.
            int(7, "gtyp", 1.0),
        ],
    },
    Def {
        name: FEATHER,
        title: "Feather",
        params: &[real(1, "Radius", 5.0)],
    },
    Def {
        name: GAUSSIAN_BLUR,
        title: "Gaussian Blur",
        // (Pixels of the drawing's raster effects.)
        params: &[real(1, "blur", 5.0)],
    },
];

pub fn def(name: &str) -> Option<&'static Def> {
    ALL.iter().find(|def| def.name == name)
}

/// The effects of `art`, those too that nobody here knows.
pub fn of(stage: &Stage, art: &PrimPath) -> Vec<PrimPath> {
    let Ok(folder) = art.child(FOLDER) else {
        return Vec::new();
    };
    stage.children_of_type(&folder, &PrimType::EFFECT)
}

/// An effect with its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub name: &'static str,
    params: &'static [Param],
    /// In the order of `params`.
    pub values: Vec<f64>,
}

impl Set {
    /// `values` in the order of `def`'s parameters.
    pub fn new(def: &Def, values: Vec<f64>) -> Self {
        Set {
            name: def.name,
            params: def.params,
            values,
        }
    }

    /// Its parameters by Illustrator's names.
    pub fn params(&self) -> impl Iterator<Item = (&'static str, f64)> {
        let values = self.values.iter().copied();
        self.params.iter().map(|p| p.key).zip(values)
    }

    /// `None`: it is off, or nobody here knows it.
    pub fn wanted(new: &NewEffect) -> Option<Self> {
        let def = def(&new.effect).filter(|_| !new.off)?;
        let of = |p: &Param| new.params.get(p.key).copied().unwrap_or(p.default);
        Some(Set::new(def, def.params.iter().map(of).collect()))
    }

    /// `None`: it is off, or nobody here knows it.
    pub fn read(stage: &Stage, effect: &PrimPath) -> Option<Self> {
        let off = stage.prim(effect)?.value("enabled") == Some(&Value::Bool(false));
        Self::read_any(stage, effect).filter(|_| !off)
    }

    /// Also one that is off.
    pub fn read_any(stage: &Stage, effect: &PrimPath) -> Option<Self> {
        let view = stage.prim(effect)?;
        let def = def(view.value("match_name")?.as_str()?)?;
        let of = |param: &Param| match view.value(&param_attr(param.id)) {
            Some(Value::Bool(on)) => f64::from(u8::from(*on)),
            Some(value) => value.as_f64().unwrap_or(param.default),
            None => param.default,
        };
        Some(Set {
            name: def.name,
            params: def.params,
            values: def.params.iter().map(of).collect(),
        })
    }

    fn get(&self, key: &str) -> f64 {
        let at = self.params.iter().position(|p| p.key == key);
        at.and_then(|i| self.values.get(i)).copied().unwrap_or(0.0)
    }

    fn on(&self, key: &str) -> bool {
        self.get(key) != 0.0
    }
}

/// The outlines there are of one after `effects`, the lowest first, and where what each is painted
/// with went. `around`: how far its strokes go beyond it.
pub fn shown(path: &BezPath, effects: &[Set], around: f64) -> Vec<(BezPath, Affine)> {
    reshaped(std::slice::from_ref(path), effects, around)
}

/// The same of several outlines of one object.
pub(crate) fn reshaped(paths: &[BezPath], effects: &[Set], around: f64) -> Vec<(BezPath, Affine)> {
    let item = |path: &BezPath| stroked(path, around);
    let of = |item| match item {
        DrawItem::Stroke(s) => Some((s.transform * s.path, s.transform)),
        _ => None,
    };
    let none: Make<'_> = &|_, _| None;
    let changes = |e: &&Set| !is_soft(e) && !is_made(e);
    let outlines: Vec<Set> = effects.iter().filter(changes).cloned().collect();
    let items = paths.iter().map(item).collect();
    let all = done(items, &outlines, 72.0, none).into_iter();
    all.filter_map(of).collect()
}

/// `path` with a stroke that goes so far beyond it.
fn stroked(path: &BezPath, around: f64) -> DrawItem {
    DrawItem::Stroke(StrokeDraw {
        path: path.clone(),
        transform: Affine::IDENTITY,
        style: StrokeStyle {
            width: around * 2.0,
            ..StrokeStyle::default()
        },
        brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
        opacity: 1.0,
        outline: None,
    })
}

/// What the outlines of one object cover after `effects`. `around`: how far its strokes go beyond
/// them.
pub fn covered(paths: &[BezPath], effects: &[NewEffect], around: f64) -> Option<Rect> {
    let all: Vec<Set> = effects.iter().filter_map(Set::wanted).collect();
    if all.iter().any(is_made) {
        let item = |path: &BezPath| match around > 0.0 {
            true => stroked(path, around),
            false => DrawItem::Fill(FillDraw {
                path: path.clone(),
                transform: Affine::IDENTITY,
                rule: FillRule::NonZero,
                brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
                opacity: 1.0,
            }),
        };
        let none: Make<'_> = &|_, _| None;
        let items = done(paths.iter().map(item).collect(), &all, 72.0, none);
        return VectorScene { items }.bounds(false);
    }
    let areas = reshaped(paths, &all, around).into_iter();
    let areas = areas.map(|(path, _)| path.bounding_box());
    areas.reduce(|a, b| a.union(b))
}

/// The fill or stroke that the effect at `path` is done to; `None`: to all of its object.
pub fn item(stage: &Stage, path: &PrimPath) -> Option<String> {
    let on = stage.prim(path)?.value("on")?.as_str()?.to_owned();
    (!on.is_empty()).then_some(on)
}

/// The effects of an object that are not off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// What is done to all of it, one after the other.
    pub whole: Vec<Set>,
    /// What is done to one of its fills and strokes, before that.
    pub items: Vec<(String, Set)>,
}

impl Done {
    pub fn of(stage: &Stage, art: &PrimPath) -> Self {
        let mut out = Done::default();
        for effect in of(stage, art) {
            let Some(set) = Set::read(stage, &effect) else {
                continue;
            };
            match item(stage, &effect) {
                Some(on) => out.items.push((on, set)),
                None => out.whole.push(set),
            }
        }
        out
    }

    /// Those of the fill or stroke `item`.
    pub fn on(&self, item: &str) -> Vec<Set> {
        let own = self.items.iter().filter(|(on, _)| on == item);
        own.map(|(_, set)| set.clone()).collect()
    }
}

/// All that are done to the whole of `art`, one after the other.
pub fn sets(stage: &Stage, art: &PrimPath) -> Vec<Set> {
    Done::of(stage, art).whole
}

/// Whether it changes outlines before they are painted, where nothing else was done before it.
pub fn is_first(effect: &str) -> bool {
    effect != TRANSFORM && !is_soft_name(effect) && !is_made_name(effect)
}

/// The outline of a path after those of `effects` that come before any other kind; how many these
/// are. (Then it is painted: an outline on one side of it goes by the new one, a pattern stays.)
/// `around`: how far its strokes go beyond it.
pub fn outlined(mut path: BezPath, effects: &[Set], around: f64) -> (BezPath, usize) {
    let count = effects.iter().take_while(|e| is_first(e.name));
    let count = count.count();
    for effect in &effects[..count] {
        if path.is_empty() {
            break;
        }
        let mut area = path.bounding_box();
        if effect.name == WARP {
            area = area.inflate(around, around);
        }
        path = outline(&path, effect, area);
    }
    (path, count)
}

/// What `items`, all of an object, are after `effects`: the lowest first, as they are drawn.
/// `resolution`: pixels an inch of those that are pictures, which `make` makes.
pub fn done(
    mut items: Vec<DrawItem>,
    effects: &[Set],
    resolution: f64,
    make: Make<'_>,
) -> Vec<DrawItem> {
    for effect in effects {
        if is_soft(effect) {
            items = soft::done(items, effect, resolution, make);
            continue;
        }
        // (What is warped goes by all that is seen of it, the others by the outlines.)
        let area = match effect.name {
            WARP => crate::scene::bounds(&items),
            _ => {
                let scene = VectorScene { items };
                let area = scene.bounds(false);
                items = scene.items;
                area
            }
        };
        let Some(area) = area else { break };
        if effect.name == TRANSFORM {
            items = transformed(&items, effect, area);
            continue;
        }
        if is_made(effect) {
            items = made::done(items, effect);
            continue;
        }
        if effect.name == SHAPE {
            // (One around all of them.)
            items = made::around(&items, &made::shape(effect, area));
            continue;
        }
        // (These go by each object, the others by all of them.)
        let each = [PUCKER_BLOAT, ROUGHEN, TWEAK].contains(&effect.name);
        let change = |path: &BezPath| {
            let area = if each { path.bounding_box() } else { area };
            outline(path, effect, area)
        };
        items.iter_mut().for_each(|item| reshape(item, &change));
    }
    items
}

/// One outline of something that covers `area`.
fn outline(path: &BezPath, effect: &Set, area: Rect) -> BezPath {
    let smooth = effect.get("roundness") > 0.5;
    match effect.name {
        ROUND_CORNERS => operators::rounded(path, effect.get("radius")),
        PUCKER_BLOAT => operators::puckered(path, effect.get("d_factor"), area.center()),
        ZIG_ZAG => {
            // (After Effects begins on the other side.)
            let size = -effect.get("amount");
            operators::zigzagged(path, size, effect.get("ridges"), smooth)
        }
        ROUGHEN => {
            let size = effect.get("size") / 100.0 * area.width().max(area.height());
            let detail = effect.get("detail");
            let more = |long: f64| (long / 72.0 * detail - 1.0).max(0.0);
            operators::roughened(path, more, smooth, |i| size * noise(i))
        }
        TWIST => operators::twisted(path, effect.get("angle"), area),
        OFFSET_PATH => offset(path, effect),
        TWEAK => tweaked(path, effect, area),
        FREE_DISTORT => distorted(path, effect, area),
        SHAPE => made::shape(effect, area),
        WARP => {
            let warp = warp::Warp {
                style: effect.get("DeformStyle").max(1.0) as usize,
                bend: effect.get("DeformValue"),
                horizontal: effect.get("DeformHoriz"),
                vertical: effect.get("DeformVert"),
                turned: effect.on("Rotate"),
            };
            warp::warped(path, &warp, area)
        }
        _ => path.clone(),
    }
}

fn offset(path: &BezPath, effect: &Set) -> BezPath {
    let join = match effect.get("jntp") as i64 {
        0 => Join::Round,
        1 => Join::Bevel,
        _ => Join::Miter,
    };
    let (amount, limit) = (effect.get("ofst"), effect.get("mlim").max(1.0));
    let (mut closed, mut open) = (BezPath::new(), BezPath::new());
    for part in path.subpaths() {
        let is_closed = matches!(part.last(), Some(PathEl::ClosePath));
        let to = if is_closed { &mut closed } else { &mut open };
        to.extend(part.iter().copied());
    }
    let mut out = bae_vector::Offset {
        amount,
        join,
        miter_limit: limit,
        copies: 1.0,
        copy_offset: 1.0,
    }
    .apply(&closed);
    out = straightened(&out);
    // Around an open path it goes on both sides, and around its ends as around its corners.
    if !open.is_empty() && amount != 0.0 {
        let cap = match join {
            Join::Round => Cap::Round,
            _ => Cap::Butt,
        };
        let pen = Stroke::new(amount.abs() * 2.0)
            .with_join(join)
            .with_miter_limit(limit)
            .with_caps(cap);
        let around = bae_vector::kurbo::stroke(open.iter(), &pen, &Default::default(), 0.01);
        let around = operators::uncrossed(&around, false).unwrap_or(around);
        out.extend(straightened(&around).iter());
    }
    out
}

/// Tweak: every anchor and every handle somewhere else, by chance.
fn tweaked(path: &BezPath, effect: &Set, area: Rect) -> BezPath {
    let most = Vec2::new(effect.get("horz"), effect.get("vert"));
    let most = most / 100.0 * area.width().max(area.height());
    let [anchors, before, after] = ["anch", "in", "out"].map(|key| effect.on(key));
    let mut chance = 0;
    let mut by = |goes: bool| {
        chance += 2;
        match goes {
            true => [most.x * noise(chance), most.y * noise(chance + 1)],
            false => [0.0; 2],
        }
    };
    let mut out = BezPath::new();
    for mut one in from_bez_path(path) {
        let handles = one.in_tangents.iter_mut().zip(&mut one.out_tangents);
        for (at, (into, away)) in one.vertices.iter_mut().zip(handles) {
            for (what, goes) in [(at, anchors), (into, before), (away, after)] {
                let [x, y] = by(goes);
                *what = [what[0] + x, what[1] + y];
            }
        }
        out.extend(to_bez_path(&one).iter());
    }
    out
}

/// Free Distort: what was a box has the four corners the effect says. Anchors and handles go where
/// these are in it.
fn distorted(path: &BezPath, effect: &Set, area: Rect) -> BezPath {
    let of = |which: &str, i: usize| {
        let [h, v] = ["h", "v"].map(|way| effect.get(&format!("{which}{i}{way}")));
        Vec2::new(h, -v)
    };
    let (from, far) = (of("src", 0), of("src", 3) - of("src", 0));
    if far.x == 0.0 || far.y == 0.0 || area.width() == 0.0 || area.height() == 0.0 {
        return path.clone();
    }
    let corner = |i: usize| {
        let at = of("dst", i) - from;
        let part = Vec2::new(at.x / far.x, at.y / far.y);
        area.origin().to_vec2() + Vec2::new(part.x * area.width(), part.y * area.height())
    };
    let to: [Vec2; 4] = std::array::from_fn(corner);
    let place = |p: Point| {
        let part = p - area.origin();
        let (u, v) = (part.x / area.width(), part.y / area.height());
        let (top, bottom) = (to[0].lerp(to[1], u), to[2].lerp(to[3], u));
        top.lerp(bottom, v).to_point()
    };
    let mut out = BezPath::new();
    for el in path.elements() {
        out.push(match *el {
            PathEl::MoveTo(p) => PathEl::MoveTo(place(p)),
            PathEl::LineTo(p) => PathEl::LineTo(place(p)),
            PathEl::QuadTo(a, p) => PathEl::QuadTo(place(a), place(p)),
            PathEl::CurveTo(a, b, p) => PathEl::CurveTo(place(a), place(b), place(p)),
            PathEl::ClosePath => PathEl::ClosePath,
        });
    }
    out
}

/// `path` without the anchors that are in the middle of a straight line.
fn straightened(path: &BezPath) -> BezPath {
    let goes_on = |a: &Line, b: &Line| {
        let (a, b) = (a.p1 - a.p0, b.p1 - b.p0);
        a.cross(b).abs() < 1e-6 * a.hypot() * b.hypot() && a.dot(b) > 0.0
    };
    let mut out = BezPath::new();
    for part in path.subpaths() {
        let mut all: Vec<PathSeg> = Vec::new();
        for seg in bae_vector::kurbo::segments(part.iter().copied()) {
            if seg.start().distance(seg.end()) < 1e-9 && matches!(seg, PathSeg::Line(_)) {
                continue;
            }
            match (all.last_mut(), &seg) {
                (Some(PathSeg::Line(a)), PathSeg::Line(b)) if goes_on(a, b) => a.p1 = b.p1,
                _ => all.push(seg),
            }
        }
        let closed = matches!(part.last(), Some(PathEl::ClosePath));
        if closed
            && let [PathSeg::Line(first), .., PathSeg::Line(last)] = all.as_mut_slice()
            && goes_on(last, first)
        {
            first.p0 = last.p0;
            all.pop();
        }
        let Some(first) = all.first() else { continue };
        out.move_to(first.start());
        all.iter().for_each(|seg| out.push(seg.as_path_el()));
        if closed {
            out.close_path();
        }
    }
    out
}

/// From -1 to 1, the same for the same `i`. (Illustrator's are others: it draws them by chance.)
fn noise(i: usize) -> f64 {
    let mut x = (i as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let x = (x ^ (x >> 31)) >> 11;
    x as f64 / (1u64 << 52) as f64 - 1.0
}

/// Has every outline in `item` be another; `change` is asked in the coordinates of all of them.
pub(crate) fn reshape(item: &mut DrawItem, change: &impl Fn(&BezPath) -> BezPath) {
    let within = |path: &BezPath, to: Affine| -> BezPath {
        let back = to.inverse();
        match back.is_finite() {
            true => back * change(&(to * path)),
            false => path.clone(),
        }
    };
    match item {
        DrawItem::Fill(f) => f.path = within(&f.path, f.transform),
        DrawItem::Stroke(s) => s.path = within(&s.path, s.transform),
        DrawItem::Image(_) => {}
        DrawItem::Layer(l) => {
            l.items.iter_mut().for_each(|i| reshape(i, change));
            if let Some(clip) = &mut l.clip {
                clip.path = within(&clip.path, clip.transform);
            }
        }
    }
}

/// The Transform effect: it and its copies, each what is done to the one before it, the first on
/// top.
fn transformed(items: &[DrawItem], effect: &Set, area: Rect) -> Vec<DrawItem> {
    let pin = (effect.get("pinPoint") as i64).clamp(0, 8);
    let pin = Point::new(
        area.x0 + area.width() * (pin % 3) as f64 / 2.0,
        area.y0 + area.height() * (pin / 3) as f64 / 2.0,
    );
    let turned = |key: &str| if effect.on(key) { -1.0 } else { 1.0 };
    let scale = Vec2::new(
        effect.get("scaleH_Percent") / 100.0 * turned("reflectX"),
        effect.get("scaleV_Percent") / 100.0 * turned("reflectY"),
    );
    let by = Vec2::new(effect.get("moveH_Pts"), -effect.get("moveV_Pts"));
    let once = Affine::translate(pin.to_vec2() + by)
        * Affine::rotate(-effect.get("rotate_Degrees").to_radians())
        * Affine::scale_non_uniform(scale.x, scale.y)
        * Affine::translate(-pin.to_vec2());
    let copies = (effect.get("numCopies") as i64).clamp(0, 1000) as usize;
    // (Without copies it is moved itself.)
    let (first, last) = if copies == 0 { (1, 1) } else { (0, copies) };
    let mut to = Affine::IDENTITY;
    let mut all = Vec::with_capacity(last + 1);
    for i in 0..=last {
        if i > 0 {
            to = once * to;
        }
        if i >= first {
            let mut one = items.to_vec();
            for item in &mut one {
                place(item, to, effect.on("scaleLines"));
            }
            all.push(one);
        }
    }
    all.into_iter().rev().flatten().collect()
}

/// Moves `item`; `lines`: its strokes are scaled with it.
fn place(item: &mut DrawItem, by: Affine, lines: bool) {
    match item {
        DrawItem::Stroke(s) if !lines => {
            // As wide as before, on another outline.
            let back = s.transform.inverse();
            s.path = back * (by * (s.transform * &s.path));
        }
        DrawItem::Layer(l) => {
            l.items.iter_mut().for_each(|i| place(i, by, lines));
            if let Some(clip) = &mut l.clip {
                clip.transform = by * clip.transform;
            }
            let mask = l.mask.iter_mut().flat_map(|m| &mut m.items);
            mask.for_each(|i| place(i, by, lines));
        }
        item => crate::scene::place_item(item, by),
    }
}
