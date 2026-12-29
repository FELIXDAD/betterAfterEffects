//! What objects look like by Illustrator's Appearance panel: several fills and strokes, live
//! effects.
//!
//! The document lists these looks by name before its first layer. In the artwork, what such an
//! object draws comes first (`u … U`, then `6 () XW` or `9 () XW`), then the object itself in
//! comments, then the name of its look (`1 (name) XW`). Where something here does what all of
//! the look does, the object is taken as it is, with that: a shadow is a shadow then, not a
//! picture of one. Where not, what it draws is. The outlines the effects make are there to
//! compare with.

use std::collections::{BTreeMap, HashMap};

use bae_draw::NewEffect;
use bae_draw::effects;
use bae_model::BezierPath;
use bae_vector::kurbo::{
    self, Affine, BezPath, ParamCurveArclen, ParamCurveNearest, Rect, Shape, Vec2,
};
use bae_vector::{
    BlendMode, Brush, Composite, DrawItem, Offset, Operator, Paint, PaintKind, Repeater,
    VectorScene,
};

use super::brushes;
use super::look::{Look, Setup};
use super::{Kind, MaskSettings, Node, quoted};
use crate::doc::{AiEffect, AiLight, AiPath};

/// Filters in filters deeper than this are not read.
const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(super) struct Styles {
    all: HashMap<String, Filter>,
    /// Their names as they come.
    names: Vec<String>,
}

/// A filter of a look, or one in it.
#[derive(Debug, Default)]
struct Filter {
    name: String,
    hidden: bool,
    /// Its settings; yes is 1.
    settings: HashMap<String, f64>,
    /// How a fill or stroke paints, the colour of a shadow.
    paint: Option<Painting>,
    /// The name of the brush it draws with.
    brush: Option<String>,
    /// The arrowheads of a stroke: which, and what it is called.
    arrows: HashMap<String, String>,
    within: Vec<Filter>,
}

#[derive(Debug)]
struct Painting {
    look: Look,
    stroke: bool,
    fill: bool,
}

impl Styles {
    /// Reads one, after its `/KnownStyle :`.
    pub fn read(&mut self, lines: &mut dyn Iterator<Item = &str>, setup: &Setup) {
        // (It ends before that in any case.)
        let lines = &mut lines.take_while(|l| !l.starts_with("%%EndSetup"));
        let mut name = None;
        for line in lines.by_ref().map(str::trim) {
            match line {
                // One without effects.
                "/Def ;" => return,
                "/CompoundFilter :" | "/BasicFilter :" => break,
                _ => {}
            }
            if let Some(quote) = line.strip_suffix(" /Name ,") {
                name = quoted(quote);
            }
        }
        if let Some((name, all)) = name.zip(filter(lines, setup, 0)) {
            self.names.push(name.clone());
            self.all.insert(name, all);
        }
    }

    /// The names of the Graphic Styles panel. (What objects look like has one, too.)
    pub fn named(&self) -> Vec<String> {
        let mut out = self.names.clone();
        out.retain(|name| !name.starts_with("Anon"));
        out
    }

    /// All of a document; `head`: its data up to the first layer.
    pub fn of(head: &str, setup: &Setup) -> Self {
        let mut out = Styles::default();
        let mut lines = head.split(['\r', '\n']);
        while let Some(line) = lines.next() {
            if line.trim_end() == "/KnownStyle :" {
                out.read(&mut lines, setup);
            }
        }
        out
    }

    /// The fills and strokes of the look with this name, topmost first, how the whole is seen, and
    /// its effects; `None`: it is another kind of look, or does more than that.
    pub fn painted(&self, name: &str, setup: &Setup) -> Option<LookOf<'_>> {
        let all = self.all.get(name)?;
        let mut out = LookOf {
            items: Vec::new(),
            whole: (1.0, BlendMode::Normal),
            apart: [false; 2],
            effects: Vec::new(),
            contents: None,
        };
        let mut blended = false;
        for part in &all.within {
            match part.name.as_str() {
                "Stack Style Filter" if out.items.is_empty() && !part.hidden => {
                    for one in &part.within {
                        if one.name == CONDUIT {
                            out.contents = Some(out.items.len());
                        }
                        out.items.extend(painted(one, setup)?);
                    }
                }
                "Blend Style Filter" if !part.hidden => {
                    let look = &part.paint.as_ref()?.look;
                    out.whole = (look.opacity, look.blend);
                    out.apart = [look.isolated, look.knockout];
                    blended = true;
                }
                // (What comes after the opacity is another thing than what is before it. One that is
                // off is there, too: it must not be lost.)
                _ if blended => return None,
                _ => out.effects.push(known_effect(part, setup)?),
            }
        }
        Some(out)
    }

    pub fn has(&self, name: &str) -> bool {
        self.all.contains_key(name)
    }

    /// `object`, whose look is called `name`, with all that this does to it. `drawn` is what
    /// it draws. `Err`: what of it nothing here does.
    pub fn apply(
        &self,
        name: &str,
        object: Node,
        drawn: &Node,
        setup: &Setup,
    ) -> Result<Node, String> {
        let all = self
            .all
            .get(name)
            .ok_or("a look that is not in the document")?;
        let mut node = object;
        let mut paints = Vec::new();
        let mut painted = false;
        let mut changed = false;
        for part in &all.within {
            match part.name.as_str() {
                _ if part.hidden => {}
                "Stack Style Filter" => {
                    painted = true;
                    for paint in part.within.iter().filter(|p| !p.hidden) {
                        paints.extend(paint_of(paint, drawn, setup)?);
                    }
                    if let Some(path) = &mut node.path {
                        path.paints = std::mem::take(&mut paints);
                    }
                }
                "Blend Style Filter" => {
                    let look = part.paint.as_ref().map(|p| &p.look);
                    let look = look.ok_or("a blend of another kind")?;
                    (node.opacity, node.blend) = (look.opacity, look.blend);
                }
                _ => changed |= effect(part, &mut node, painted, drawn, setup)?,
            }
        }
        if node.kind == Kind::Path {
            let path = node.path.as_mut().ok_or("an object of another kind")?;
            // (Else they come after the effects.)
            if node.effects.is_empty() && node.mask.is_none() {
                (path.opacity, path.blend) = (node.opacity, node.blend);
            }
            if path.paints.is_empty() {
                return Err("an object that is not painted".into());
            }
            if changed {
                check(path, drawn)?;
            }
        } else if !paints.is_empty() {
            return Err("a group with a fill or stroke of its own".into());
        }
        Ok(node)
    }
}

/// What a look has.
pub(super) struct LookOf<'s> {
    /// Topmost first.
    pub items: Vec<Painted<'s>>,
    pub whole: (f64, BlendMode),
    /// Whether what is in it blends only with that, and does not show the rest of it.
    pub apart: [bool; 2],
    /// The first done first.
    pub effects: Vec<NewEffect>,
    /// How many items are above what the object itself is: its letters, what is in it.
    pub contents: Option<usize>,
}

/// Where the object itself is among its fills and strokes.
const CONDUIT: &str = "Conduit Filter";

/// Settings of effects that say again what others say, or what every one of them has, or what only
/// an older Illustrator needs to know.
const SAID_AGAIN: &[&str] = &[
    "Adobe Effect Expand Before Version",
    "pair",
    "usePSLBlur",
    "blurType",
    "dtal",
    "scaleH_Factor",
    "scaleV_Factor",
    "rotate_Radians",
];

/// An effect with all its numbers. `None`: BAI has none like that.
fn known_effect(part: &Filter, setup: &Setup) -> Option<NewEffect> {
    let def = effects::def(&part.name)?;
    let shaded = def.params.iter().any(|p| p.kind == effects::Kind::Shade);
    if !part.within.is_empty() || part.paint.is_some() && !shaded {
        return None;
    }
    let mut params = BTreeMap::new();
    if shaded {
        let shade = match &part.paint {
            Some(_) => color(part, setup)?,
            None => [0.0; 3],
        };
        // (Older ones say nothing of a color.)
        if part.name == effects::SHADOW && part.paint.is_none() {
            params.insert("csrc".to_owned(), 1.0);
        }
        let shade = shade.map(|v| (f64::from(v) * 1e6).round() / 1e6);
        let names = ["red", "green", "blue"].map(str::to_owned);
        params.extend(names.into_iter().zip(shade));
    }
    for (key, value) in &part.settings {
        let known = def.params.iter().any(|p| p.key == key);
        // (By chance: that is nothing two programs do alike.)
        let plain = key == "randomize" && *value == 0.0 || key.ends_with("random seed");
        match known {
            true => _ = params.insert(key.clone(), *value),
            false if plain || SAID_AGAIN.contains(&key.as_str()) => {}
            false => return None,
        }
    }
    Some(NewEffect {
        effect: part.name.clone(),
        params,
        off: part.hidden,
        on: None,
    })
}

/// A fill or a stroke of a look.
pub(super) struct Painted<'s> {
    pub look: &'s Look,
    pub stroke: bool,
    pub hidden: bool,
    /// Only on this side of the outline: `true`: inside.
    pub side: Option<bool>,
    pub even_odd: bool,
    pub opacity: f64,
    pub blend: BlendMode,
    /// Its tool, its name, and what the stroke says of it.
    pub brush: Option<(&'s str, &'s str, &'s HashMap<String, f64>)>,
    /// What the arrowheads at its beginning and its end are called.
    pub arrows: [Option<&'s str>; 2],
    /// Its dashes are fitted to corners and ends.
    pub fitted: bool,
    /// What is done to it alone.
    pub effects: Vec<NewEffect>,
}

/// The filters that paint.
const PAINTS: [&str; 6] = [
    "Stroke Style Filter",
    "Adobe Stroke Offset",
    "Fill Style Filter",
    brushes::CALLIGRAPHIC,
    brushes::ART,
    brushes::PATTERN,
];

/// What a stroke says beside how it is painted: how new that is, and that its dashes are fitted.
const FITTED: &str = "BSDashAdj";
const STROKE_SAYS: [&str; 3] = ["BSAdvStrokeDictionaryVersion", FITTED, "StrokeOffsetInside"];
/// The arrowheads at its beginning and its end.
pub(super) const ARROWS: [&str; 2] = ["BSArrowStartSymbol", "BSArrowEndSymbol"];

/// What `part` of a stack is; `Some(None)`: nothing is painted with it.
#[allow(clippy::option_option)]
fn painted<'f>(part: &'f Filter, setup: &Setup) -> Option<Option<Painted<'f>>> {
    let (mut one, mut seen, mut effects) = (part, None, Vec::new());
    if part.name == "Chain Style Filter" {
        let mut all = part.within.as_slice();
        if let [rest @ .., last] = all
            && last.name == "Blend Style Filter"
        {
            (all, seen) = (rest, last.paint.as_ref().filter(|_| !last.hidden));
        }
        // What is done to the outline comes before what paints it, anything else after that.
        let at = all.iter().position(|f| PAINTS.contains(&f.name.as_str()))?;
        one = &all[at];
        for (i, effect) in all.iter().enumerate().filter(|(i, _)| *i != at) {
            if i < at && !effects::is_first(&effect.name) {
                return None;
            }
            effects.push(known_effect(effect, setup)?);
        }
    }
    let on = |key: &str| one.settings.get(key).is_some_and(|v| *v != 0.0);
    let (stroke, side) = match one.name.as_str() {
        CONDUIT => return Some(None),
        "Stroke Style Filter" => (true, None),
        "Adobe Stroke Offset" => (true, Some(on("StrokeOffsetInside"))),
        "Fill Style Filter" => (false, None),
        brushes::CALLIGRAPHIC | brushes::ART | brushes::PATTERN => (true, None),
        _ => return None,
    };
    let brush = match one.name.as_str() {
        tool @ (brushes::CALLIGRAPHIC | brushes::ART | brushes::PATTERN) => {
            Some((tool, one.brush.as_deref()?, &one.settings))
        }
        _ => None,
    };
    let paint = one.paint.as_ref()?;
    if !(if stroke { paint.stroke } else { paint.fill }) {
        return Some(None);
    }
    // (A stroke with something nobody here knows: it would be another one.)
    let known = |key: &String| STROKE_SAYS.contains(&key.as_str());
    let known_arrows = one.arrows.keys().all(|key| ARROWS.contains(&key.as_str()));
    if stroke && !(known_arrows && (brush.is_some() || one.settings.keys().all(known))) {
        return None;
    }
    let look = &paint.look;
    // (Of two blendings one is enough.)
    let (more, blend) = seen.map_or((1.0, BlendMode::Normal), |s| (s.look.opacity, s.look.blend));
    let blend = match (look.blend, blend) {
        (BlendMode::Normal, blend) | (blend, BlendMode::Normal) => blend,
        _ => return None,
    };
    Some(Some(Painted {
        look,
        stroke,
        hidden: part.hidden || one.hidden,
        side,
        even_odd: on("UseEvenOdd"),
        opacity: look.opacity * more,
        blend,
        brush,
        arrows: ARROWS.map(|key| one.arrows.get(key).map(String::as_str)),
        fitted: on(FITTED),
        effects,
    }))
}

/// Reads a filter up to its end.
fn filter(lines: &mut dyn Iterator<Item = &str>, setup: &Setup, depth: usize) -> Option<Filter> {
    let mut out = Filter::default();
    while let Some(line) = lines.next() {
        let line = line.trim();
        match line {
            "/Part ," | "/Execution ;" => return Some(out),
            "0 /Visible ," => out.hidden = true,
            "/BasicFilter :" | "/CompoundFilter :" => {
                if depth == MAX_DEPTH {
                    return None;
                }
                out.within.push(filter(lines, setup, depth + 1)?);
            }
            _ => {
                let painting = ["/FillStyle :", "/StrokeStyle :", "/BlendStyle :"];
                if let Some(first) = painting.iter().find_map(|p| line.strip_prefix(p)) {
                    out.paint = Some(painting_of(first, lines, setup)?);
                } else if let Some(other) = line.strip_prefix("/GObjRef : ") {
                    // `(name) (tool) /PluginObject ; (Brush) ,`, `(name) /SymbolArt ; (which) ,`
                    if let Some((name, which)) = other.split_once(" /SymbolArt ; ") {
                        let which = which.strip_suffix(" ,").and_then(quoted);
                        out.arrows.extend(which.zip(quoted(name)));
                    } else if other.contains(" /PluginObject ; ") {
                        let end = other.rfind(" (Adobe ").unwrap_or(0);
                        out.brush = quoted(&other[..end]);
                    }
                } else if let Some(name) = line.strip_suffix(" /Filter ,") {
                    let end = name.rfind(')')?;
                    out.name = quoted(&name[..=end])?;
                } else if let Some((key, value)) = setting(line) {
                    out.settings.insert(key, value);
                }
            }
        }
    }
    None
}

/// `5 /Real (blur) ,`
fn setting(line: &str) -> Option<(String, f64)> {
    let (value, rest) = line.strip_suffix(" ,")?.split_once(" /")?;
    let (kind, key) = rest.split_once(' ')?;
    if !matches!(kind, "Real" | "Int" | "Bool") {
        return None;
    }
    Some((quoted(key)?, value.parse().ok()?))
}

/// The operators of a fill or stroke, up to `/Def ;`. `None`: with one that is not known.
fn painting_of(
    first: &str,
    lines: &mut dyn Iterator<Item = &str>,
    setup: &Setup,
) -> Option<Painting> {
    let mut out = Painting {
        look: Look::default(),
        stroke: false,
        fill: false,
    };
    let mut line = first.trim();
    loop {
        if line == "/Def ;" {
            return Some(out);
        }
        let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
        // Whether it paints at all.
        if op == "Xd" {
            let (stroke, fill) = args.split_once(' ')?;
            (out.stroke, out.fill) = (stroke == "1", fill == "1");
        } else if op != "BB" && !out.look.line(args, op, setup) {
            // (`BB`: what is painted with the gradient ends here. Nothing is yet.)
            return None;
        }
        line = lines.next()?.trim();
    }
}

/// The one gradient that all in `drawn` with a stroke, or with a fill, has. A look only names its
/// gradient: where that lies is said where Illustrator draws it.
fn gradient_in(drawn: &Node, stroke: bool) -> Option<Paint> {
    fn all<'n>(node: &'n Node, stroke: bool, out: &mut Vec<&'n Paint>) {
        let paints = node.path.iter().flat_map(|p| &p.paints);
        out.extend(paints.filter(|p| {
            matches!(p.brush, Brush::Gradient(_))
                && matches!(p.kind, PaintKind::Stroke(_)) == stroke
        }));
        node.children.iter().for_each(|n| all(n, stroke, out));
    }
    let mut found = Vec::new();
    all(drawn, stroke, &mut found);
    let (first, others) = found.split_first()?;
    let same = others.iter().all(|p| p.brush == first.brush);
    same.then(|| (*first).clone())
}

/// The fill or stroke that `part` of a stack is. The stack's place for the object's own contents
/// is none.
fn paint_of(part: &Filter, drawn: &Node, setup: &Setup) -> Result<Option<Paint>, String> {
    let (op, painting) = match (part.name.as_str(), &part.paint) {
        ("Conduit Filter", _) => return Ok(None),
        ("Stroke Style Filter", Some(p)) => (p.stroke.then_some("s"), p),
        ("Fill Style Filter", Some(p)) => (p.fill.then_some("f"), p),
        _ => return Err("an effect on one of its fills or strokes".into()),
    };
    let Some(op) = op else {
        return Ok(None);
    };
    let look = &painting.look;
    let patterned = look.patterns(op).iter().any(Option::is_some);
    let path = (!patterned).then(|| look.paint(Vec::new(), op, setup));
    let paint = path.flatten().and_then(|mut p| p.paints.pop());
    let placed = || gradient_in(drawn, op == "s").filter(|_| !patterned);
    let paint = paint.or_else(placed);
    let mut paint = paint.ok_or("a gradient or pattern in a look")?;
    if let PaintKind::Fill(rule) = &mut paint.kind
        && part.settings.get("UseEvenOdd").is_some_and(|v| *v != 0.0)
    {
        *rule = bae_vector::FillRule::EvenOdd;
    }
    (paint.opacity, paint.blend) = (look.opacity, look.blend);
    Ok(Some(paint))
}

/// Puts what the effect `part` does on `node`; whether that is on its outline. `painted`: its
/// fills and strokes are done.
fn effect(
    part: &Filter,
    node: &mut Node,
    painted: bool,
    drawn: &Node,
    setup: &Setup,
) -> Result<bool, String> {
    let name = part.name.strip_prefix("Adobe ").unwrap_or(&part.name);
    let unlike = || Err(format!("the effect {name}"));
    // With a setting that is not known here it may do something else.
    let known = |keys: &[&str]| part.settings.keys().all(|k| keys.contains(&k.as_str()));
    let number = |key: &str| part.settings.get(key).copied();
    let on = |key: &str| number(key).is_some_and(|v| v != 0.0);
    let light = |color: [f32; 3]| AiLight {
        color,
        opacity: number("opac").unwrap_or(1.0),
        blend: number("blnd")
            .and_then(|b| super::look::blend(b as usize))
            .unwrap_or(BlendMode::Normal),
    };
    // Once it is seen through a mask nothing here comes after that.
    if node.mask.is_some() {
        return unlike();
    }
    // Illustrator makes the mask of a feather in a way nothing here does (at curves and corners,
    // and in what is thin), so this is that mask. Of an inner glow it is a part of the drawing.
    if name == "Fuzzy Mask" && painted && node.effects.is_empty() {
        node.mask = mask_of(drawn).cloned();
        return if node.mask.is_some() {
            Ok(false)
        } else {
            unlike()
        };
    }
    let soft = match name {
        "Drop Shadow" => {
            let color = match number("csrc") {
                Some(0.0) if part.paint.is_none() => [0.0; 3],
                Some(0.0) => color(part, setup).ok_or("a shadow of another colour")?,
                // The object's own colours, so much of all light less.
                _ => {
                    let by = (number("dark").unwrap_or(50.0) / 100.0) as f32;
                    let Some(color) = darker(node, by) else {
                        return unlike();
                    };
                    color
                }
            };
            Some(AiEffect::Shadow {
                offset: [number("horz").unwrap_or(0.0), number("vert").unwrap_or(0.0)],
                blur: number("blur").unwrap_or(0.0),
                light: light(color),
            })
        }
        "Outer Glow" => Some(AiEffect::OuterGlow {
            blur: number("blur").unwrap_or(0.0),
            light: light(color(part, setup).unwrap_or_default()),
        }),
        // Its radius is in pixels of the picture made of it.
        "PSL Gaussian Blur" => number("blur")
            .zip(pixel(drawn))
            .map(|(blur, pixel)| AiEffect::Blur { blur: blur * pixel }),
        _ => None,
    };
    if let Some(soft) = soft {
        // One layer has the blurs before the shadow and the glows, and each of these once.
        let later = |e: &AiEffect| !matches!(e, AiEffect::Blur { .. });
        let same = |e: &AiEffect| std::mem::discriminant(e) == std::mem::discriminant(&soft);
        if !painted
            || node
                .effects
                .iter()
                .any(|e| same(e) || later(e) && !later(&soft))
        {
            return Err(format!("the effect {name} together with others"));
        }
        node.effects.push(soft);
        return Ok(false);
    }
    // The others change the outline: before anything is done to the picture of it.
    let Some(path) = node.path.as_mut().filter(|_| node.effects.is_empty()) else {
        return unlike();
    };
    let operator = match name {
        "Round Corners" if known(&["radius"]) => number("radius").map(Operator::Round),
        "Punk and Bloat" if known(&["d_factor"]) => number("d_factor").map(Operator::Pucker),
        "Offset Path" if known(&["ofst", "jntp", "mlim"]) => {
            let join = match number("jntp") {
                Some(0.0) => kurbo::Join::Round,
                Some(1.0) => kurbo::Join::Bevel,
                _ => kurbo::Join::Miter,
            };
            number("ofst").map(|amount| {
                Operator::Offset(Offset {
                    amount,
                    join,
                    miter_limit: number("mlim").unwrap_or(4.0).max(1.0),
                    copies: 1.0,
                    copy_offset: 1.0,
                })
            })
        }
        // (Its size is in points, whatever it says of being relative.)
        "Zigzag" => {
            // The first point goes to the other side here: seen from the other end of the path
            // it is the same side.
            path.subpaths = path
                .subpaths
                .iter()
                .map(bae_vector::path::reversed)
                .collect();
            number("amount")
                .zip(number("ridges"))
                .map(|(size, detail)| Operator::Zigzag {
                    size,
                    detail,
                    smooth: number("roundness") == Some(1.0),
                })
        }
        "Transform" if !on("randomize") && !on("reflectX") && !on("reflectY") => {
            let done = path.repeater.is_none() && transform(part, path).is_some();
            return if done { Ok(true) } else { unlike() };
        }
        _ => None,
    };
    match operator {
        // (What is repeated has been painted by then.)
        Some(operator) if path.repeater.is_none() => {
            path.operators.push(operator);
            Ok(true)
        }
        _ => unlike(),
    }
}

/// The mask that all of `drawn` has.
fn mask_of(drawn: &Node) -> Option<&(Box<Node>, MaskSettings)> {
    match drawn.children.as_slice() {
        _ if drawn.mask.is_some() => drawn.mask.as_ref(),
        [one] => mask_of(one),
        _ => None,
    }
}

/// The colour of a shadow or glow.
fn color(part: &Filter, setup: &Setup) -> Option<[f32; 3]> {
    let look = &part.paint.as_ref()?.look;
    let painted = look.paint(Vec::new(), "f", setup)?;
    match painted.paints.first()?.brush {
        bae_vector::Brush::Solid([r, g, b, _]) => Some([r, g, b]),
        bae_vector::Brush::Gradient(_) => None,
    }
}

/// The colour of the shadow of `node` with `by` less light; `None`: it has several.
fn darker(node: &Node, by: f32) -> Option<[f32; 3]> {
    let all = |color: [f32; 3]| color.map(|v| (v - by).max(0.0));
    let paints = node.path.as_ref().map_or(&[][..], |path| &path.paints);
    let mut colors = paints.iter().map(|paint| match paint.brush {
        bae_vector::Brush::Solid([r, g, b, _]) => Some(all([r, g, b])),
        bae_vector::Brush::Gradient(_) => None,
    });
    match colors.next() {
        Some(first) => first.filter(|_| colors.all(|c| c == first)),
        // (A group: only what is black whatever is in it.)
        None => (by >= 1.0).then_some([0.0; 3]),
    }
}

/// How large a pixel is of the picture an effect made.
fn pixel(drawn: &Node) -> Option<f64> {
    let own = drawn.image.as_ref().map(|i| i.to_board.as_coeffs()[0]);
    own.or_else(|| drawn.children.iter().find_map(pixel))
}

/// Moves the object, or adds copies of it that are each moved from the one before.
fn transform(part: &Filter, path: &mut AiPath) -> Option<()> {
    // (What it does is in the second of each pair; the first is for its window.)
    const KNOWN: [&str; 16] = [
        "scaleH_Percent",
        "scaleH_Factor",
        "scaleV_Percent",
        "scaleV_Factor",
        "moveH_Pts",
        "moveV_Pts",
        "rotate_Degrees",
        "rotate_Radians",
        "numCopies",
        "pinPoint",
        "reflectX",
        "reflectY",
        "randomize",
        "scaleLines",
        "transformObjects",
        "transformPatterns",
    ];
    let known = part.settings.keys().all(|k| KNOWN.contains(&k.as_str()));
    let number = |key: &str, else_: f64| part.settings.get(key).copied().unwrap_or(else_);
    // Around one of nine points of its box with the strokes, the rows from the top.
    let pin = number("pinPoint", 4.0) as usize;
    let copies = number("numCopies", 0.0);
    // Here an object that is scaled keeps the width of its strokes, copies do not.
    let as_here = copies >= 1.0;
    let lines = number("scaleLines", 0.0) != 0.0;
    let scale = ["scaleH_Factor", "scaleV_Factor"].map(|key| number(key, 1.0));
    let stroked = |p: &Paint| matches!(p.kind, PaintKind::Stroke(_));
    let scaled = scale != [1.0; 2] && path.paints.iter().any(stroked);
    if !known || pin > 8 || scaled && lines != as_here {
        return None;
    }
    let boxes = path
        .subpaths
        .iter()
        .map(|p| bae_vector::path::to_bez_path(p).bounding_box());
    let wide = path.paints.iter().map(|p| match &p.kind {
        PaintKind::Stroke(s) => s.width / 2.0,
        PaintKind::Fill(_) => 0.0,
    });
    let wide = wide.fold(0.0, f64::max);
    let area = boxes.reduce(|a, b| a.union(b))?.inflate(wide, wide);
    let third = |from: f64, to: f64, n: usize| from + (to - from) * n as f64 / 2.0;
    let around = Vec2::new(
        third(area.x0, area.x1, pin % 3),
        third(area.y0, area.y1, pin / 3),
    );
    let by = Vec2::new(number("moveH_Pts", 0.0), -number("moveV_Pts", 0.0));
    let angle = -number("rotate_Radians", 0.0);
    let turned = Affine::rotate(angle) * Affine::scale_non_uniform(scale[0], scale[1]);
    if copies < 1.0 {
        let all = Affine::translate(around + by) * turned * Affine::translate(-around);
        for p in &mut path.subpaths {
            *p = crate::import::moved_path(p, all);
        }
        return Some(());
    }
    // Every copy is what the last one is moved to, turned and scaled: all of them turn around
    // the point that stays where it is. A Repeater moves each by the same way instead, which is
    // the same only where nothing is turned or scaled.
    let plain = angle == 0.0 && scale == [1.0; 2];
    let (anchor, position) = if plain {
        (around, by)
    } else {
        if angle != 0.0 && scale[0] != scale[1] {
            return None;
        }
        let [a, b, c, d, ..] = turned.as_coeffs();
        let off = around + by - (turned * around.to_point()).to_vec2();
        let (p, q, r, s) = (1.0 - a, -c, -b, 1.0 - d);
        let size = p * s - q * r;
        if size.abs() < 1e-9 {
            return None;
        }
        let stays = Vec2::new(s * off.x - q * off.y, p * off.y - r * off.x) / size;
        (stays, Vec2::ZERO)
    };
    path.repeater = Some(Repeater {
        copies: copies + 1.0,
        offset: 0.0,
        order: Composite::Below,
        anchor: [anchor.x, anchor.y],
        position: [position.x, position.y],
        scale: scale.map(|v| v * 100.0),
        rotation: angle.to_degrees(),
        start_opacity: 100.0,
        end_opacity: 100.0,
    });
    Some(())
}

/// How far the outlines may be from Illustrator's, in points.
const NEAR: f64 = 0.15;

/// Longer outlines are not compared: that takes the square of the time.
const MOST: usize = 2000;

/// Whether `path` has the outlines here that it has in Illustrator, after effects on them.
fn check(path: &AiPath, drawn: &Node) -> Result<(), String> {
    let group = crate::doc::path_group(path);
    let mut ours = Vec::new();
    fn outlines(items: &[DrawItem], out: &mut Vec<BezPath>) {
        for item in items {
            match item {
                DrawItem::Fill(f) => out.push(f.transform * f.path.clone()),
                DrawItem::Stroke(s) => out.push(s.transform * s.path.clone()),
                DrawItem::Layer(l) => outlines(&l.items, out),
                DrawItem::Image(_) => {}
            }
        }
    }
    outlines(&VectorScene::from_group(&group).items, &mut ours);
    let mut theirs = Vec::new();
    fn paths<'n>(node: &'n Node, out: &mut Vec<&'n [BezierPath]>) {
        match &node.path {
            // (Filled and stroked at once it is two here.)
            Some(p) => out.extend(p.paints.iter().map(|_| p.subpaths.as_slice())),
            None => node.children.iter().for_each(|c| paths(c, out)),
        }
    }
    paths(drawn, &mut theirs);
    let theirs = theirs.iter().map(|subpaths| {
        let mut all = BezPath::new();
        for p in *subpaths {
            bae_vector::path::append_bezier(p, &mut all);
        }
        all
    });
    let theirs: Vec<BezPath> = theirs.collect();
    if theirs.iter().any(|p| p.elements().len() > MOST) {
        return Err("an effect on a long outline".into());
    }
    // (A glow draws more.)
    let mut theirs = theirs.iter();
    let off = tolerance(path);
    let same = ours.iter().all(|a| theirs.any(|b| near(a, b, off)));
    same.then_some(())
        .ok_or_else(|| "an effect that changes the outline otherwise".into())
}

/// How far from Illustrator's outline that of `path` may be. Illustrator measures along a path only
/// roughly: a ridge can be a twentieth of the way to the next one off.
fn tolerance(path: &AiPath) -> f64 {
    let segments = path.subpaths.iter().flat_map(|p| {
        let path = bae_vector::path::to_bez_path(p);
        path.segments().collect::<Vec<_>>()
    });
    let longest = segments.map(|s| s.arclen(0.1)).fold(0.0, f64::max);
    let ridges = path.operators.iter().map(|o| match o {
        Operator::Zigzag { detail, .. } => 0.06 * longest / (detail + 1.0),
        _ => NEAR,
    });
    ridges.fold(NEAR, f64::max)
}

/// Whether each is where the other is, `off` points apart at most.
fn near(a: &BezPath, b: &BezPath, off: f64) -> bool {
    let corners = |r: Rect| [r.x0, r.y0, r.x1, r.y1];
    let boxes = corners(a.bounding_box())
        .into_iter()
        .zip(corners(b.bounding_box()));
    if !boxes.into_iter().all(|(a, b)| (a - b).abs() <= off) {
        return false;
    }
    let on = |from: &BezPath, to: &BezPath| {
        let segments: Vec<_> = to.segments().map(|s| (s.bounding_box(), s)).collect();
        from.segments().all(|s| {
            [0.0, 0.25, 0.5, 0.75].iter().all(|t| {
                let p = kurbo::ParamCurve::eval(&s, *t);
                let close = segments
                    .iter()
                    .filter(|(area, _)| area.inflate(off, off).contains(p));
                let mut close = close.map(|(_, s)| s.nearest(p, 1e-3).distance_sq);
                close.any(|d| d <= off * off)
            })
        })
    };
    on(a, b) && on(b, a)
}
