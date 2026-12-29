//! Several fills and strokes of one object, as the Appearance panel has them: a look with a name in
//! the document's list, which the object is drawn with. How it is written is measured in
//! Illustrator 30.4: it draws the object from its look when that is changed.

use std::fmt::Write as _;

use bae_draw::effects::{self, Kind, Set};
use bae_draw::look;
use bae_model::{PrimView, Value};

use super::brushes::{self, Said};
use super::look::{BLENDS, Ink};
use super::parts;
use super::write::{number, string};
use crate::import::blend_token;

/// A fill or stroke of an object, if it is painted at all.
#[derive(Clone, Debug)]
pub(super) struct Item {
    pub name: String,
    pub stroke: bool,
    pub visible: bool,
    /// A stroke that is only on this side of the outline: `true`: inside.
    pub side: Option<bool>,
    pub opacity: f64,
    pub blend: usize,
    /// What the stroke is drawn with.
    pub brush: Option<Said>,
    /// What the arrowheads at its beginning and its end are called.
    pub arrows: [Option<String>; 2],
    /// Its dashes are fitted to corners and ends.
    pub fitted: bool,
    /// What is done to it alone; and whether each is off.
    pub effects: Vec<(Set, bool)>,
}

/// A fill, a stroke, and the opacity and blending of all of it.
pub(super) type Plain<'i> = ([Option<&'i Item>; 2], (f64, usize));

impl Item {
    /// What the look of a stroke says beside how it is painted: arrowheads, fitted dashes.
    fn more(&self) -> String {
        let mut all = String::new();
        for (name, key) in self.arrows.iter().zip(super::style::ARROWS) {
            if let Some(name) = name {
                let _ = write!(
                    all,
                    "/GObjRef : ({}) /SymbolArt ; ({key}) ,\r",
                    string(name)
                );
            }
        }
        if self.fitted {
            all += "1 /Bool (BSDashAdj) ,\r";
        }
        if all.is_empty() {
            return all;
        }
        format!(
            "/Dictionary : /NotRecorded ,\r{all}1 /Int (BSAdvStrokeDictionaryVersion) ,\r\
             ; (kAIBeautifulStrokesParamsDictKey) ,\r"
        )
    }

    /// Those of a path, topmost first.
    pub fn all(view: &PrimView<'_>) -> Vec<Self> {
        let one = |name: String| {
            let of = |what: &str| view.value(&look::attr(&name, what));
            let word = |what: &str| of(what).and_then(Value::as_str);
            if matches!(word("kind"), None | Some("none")) {
                return None;
            }
            let clear = match of("color") {
                Some(Value::Color([.., a])) if word("kind") == Some("color") => *a,
                _ => 1.0,
            };
            let opacity = of("opacity").and_then(Value::as_f64).unwrap_or(100.0);
            let blend = word("blend_mode");
            let blend = BLENDS.iter().position(|b| blend == Some(blend_token(*b)));
            Some(Item {
                stroke: name.starts_with("stroke"),
                visible: of("visible") != Some(&Value::Bool(false)),
                side: match word("align") {
                    Some("inside") => Some(true),
                    Some("outside") => Some(false),
                    _ => None,
                },
                opacity: opacity / 100.0 * clear,
                blend: blend.unwrap_or(0),
                brush: None,
                arrows: [None, None],
                fitted: of("dash_align") == Some(&Value::Bool(true)),
                effects: Vec::new(),
                name,
            })
        };
        look::items(view).into_iter().filter_map(one).collect()
    }

    /// How many of `items`, those of `view`, are above what is in it. `None`: it is a path.
    pub fn above_contents(view: &PrimView<'_>, items: &[Self]) -> Option<usize> {
        let all = look::items(view);
        let at = all.iter().position(|item| item == look::CONTENTS)?;
        let is = |name: &&String| items.iter().any(|i| i.name == **name);
        Some(all[..at].iter().filter(is).count())
    }

    /// The fill and the stroke of an object that says these itself, and how it is seen as a whole;
    /// `None`: it needs a look.
    pub fn plain(all: &[Self], whole: (f64, usize)) -> Option<Plain<'_>> {
        let is_line =
            |i: &Self| i.brush.is_none() && !i.fitted && i.arrows.iter().all(Option::is_none);
        let is_line = |i: &Self| is_line(i) && i.effects.is_empty();
        let is = |i: &Self| i.visible && i.side.is_none() && is_line(i);
        let seen = |i: &Self| i.opacity >= 1.0 && i.blend == 0;
        if !all.iter().all(is) {
            return None;
        }
        match all {
            [] => Some(([None, None], whole)),
            // (What it has alone is what the whole has.)
            [one] if one.blend == 0 || whole.1 == 0 => {
                let whole = (whole.0 * one.opacity, whole.1.max(one.blend));
                let of = |stroke: bool| (one.stroke == stroke).then_some(one);
                Some(([of(false), of(true)], whole))
            }
            [stroke, fill] if stroke.stroke && !fill.stroke && seen(stroke) && seen(fill) => {
                Some(([Some(fill), Some(stroke)], whole))
            }
            _ => None,
        }
    }
}

/// The looks that are new in a document.
#[derive(Default)]
pub(super) struct Looks {
    /// Each with its name; they are called what no other is.
    all: Vec<(String, String)>,
    /// Graphic styles: what they are called is theirs.
    styles: Vec<(String, String)>,
    before: String,
}

/// What every one of these says, painted or not.
const PLAIN: &str = "0 J 0 j 1 w 10 M []0 d\r0 XR\r";

fn filter(name: &str, inside: &str) -> String {
    format!("/BasicFilter :\r({name}) 0 0 /Filter ,\r1 /Visible ,\r{inside}/Part ,\r")
}

/// `apart`: whether it is isolated, and knocks out: as a line of the data says it.
fn seen((opacity, blend): (f64, usize), apart: &str) -> String {
    let inside = format!(
        "/Dictionary : /NotRecorded ,\r/BlendStyle : {blend} {} {apart} 0 Xy\r{PLAIN}/Def ; \r (BlendStyle) ,\r; /Dict ;\r ",
        number(opacity)
    );
    filter("Blend Style Filter", &inside)
}

/// Whether it is known how Illustrator has this effect in its files. (These were not seen in one
/// yet: their names and settings are what its scripts call them.)
pub(super) fn is_said(set: &Set) -> bool {
    ![effects::PATHFINDER, effects::SHAPE].contains(&set.name)
}

/// An effect as a look has it.
/// `cmyk`: of a document of inks.
fn effect_of(set: &Set, off: bool, cmyk: bool) -> String {
    let file = match set.name {
        effects::ROUND_CORNERS => "Round.aip",
        effects::OFFSET_PATH => "OffsetPath.aip",
        effects::TRANSFORM => "Transform.aip",
        effects::SHADOW | effects::OUTER_GLOW | effects::INNER_GLOW => "DropShadow.aip",
        effects::GAUSSIAN_BLUR => "PSLFilterAdapter.aip",
        _ => "Adobe Illustrator.app",
    };
    let mut lines = String::new();
    let mut say = |key: &str, kind: Kind, value: f64| {
        let kind = match kind {
            Kind::Real => "Real",
            Kind::Int => "Int",
            Kind::Flag => "Bool",
            Kind::Shade => return,
        };
        let _ = write!(lines, "{} /{kind} ({key}) ,\r", number(value));
    };
    let kinds = effects::def(set.name).map_or(&[][..], |def| def.params);
    for ((key, value), param) in set.params().zip(kinds) {
        say(key, param.kind, value);
        // (Illustrator goes by the second of the two.)
        match key {
            "scaleH_Percent" => say("scaleH_Factor", Kind::Real, value / 100.0),
            "scaleV_Percent" => say("scaleV_Factor", Kind::Real, value / 100.0),
            "rotate_Degrees" => say("rotate_Radians", Kind::Real, value.to_radians()),
            "detail" => say("dtal", Kind::Real, value),
            _ => {}
        }
    }
    if set.name == effects::TRANSFORM {
        say("randomize", Kind::Flag, 0.0);
    }
    if let [red, green, blue] = shade(set)[..] {
        let rgb = [red, green, blue];
        let ink = match cmyk {
            true => Ink::Cmyk(crate::rgb_to_ink(rgb)),
            false => Ink::Rgb(rgb),
        };
        let key = if set.name == effects::INNER_GLOW {
            "gclr"
        } else {
            "sclr"
        };
        let _ = write!(
            lines,
            "/FillStyle : 0 O\r{}\r0 1 0 0 0 Xy\r{PLAIN}0 1 Xd\r/Def ; \r ({key}) ,\r",
            ink.line(false)
        );
        lines += match set.name {
            effects::SHADOW => "1 /Bool (pair) ,\r1 /Bool (usePSLBlur) ,\r",
            effects::OUTER_GLOW => "1 /Bool (usePSLBlur) ,\r",
            _ => "",
        };
    }
    if set.name == effects::WARP {
        let style = set.values.first().map_or(1, |v| v.max(1.0) as usize);
        let style = effects::WARPS.get(style - 1).unwrap_or(&effects::WARPS[0]);
        let _ = write!(lines, "(Warp: {style}) /String (DisplayString) ,\r");
    }
    format!(
        "/BasicFilter :\r({}) 1 0 /Filter ,\r{} /Visible ,\r({file}) /PluginFileName ,\r\
         /Dictionary : /NotRecorded ,\r{lines}; /Dict ;\r /Part ,\r",
        set.name,
        u8::from(!off)
    )
}

/// The color of an effect that has one, else nothing.
fn shade(set: &Set) -> Vec<f64> {
    let params = effects::def(set.name).map_or(&[][..], |def| def.params);
    let own = params.iter().zip(&set.values);
    own.filter(|(p, _)| p.kind == Kind::Shade)
        .map(|(_, v)| *v)
        .collect()
}

/// The look with these `items`, topmost first; of each the lines that say how it is painted.
/// `effects`: and whether each is off. Without items it is that of a group, a text or a picture;
/// `contents`: how many of the items of one are above what is in it.
pub(super) fn look_of(
    items: &[(&Item, Vec<String>)],
    effects: &[(Set, bool)],
    whole: (f64, usize),
    apart: &str,
    cmyk: bool,
    contents: Option<usize>,
) -> String {
    let conduit = "/BasicFilter :\r(Conduit Filter) 0 0 /Filter ,\r1 /Visible ,\r;\r /Part ,\r";
    let mut out = String::from(
        "/ActiveStyle :\r/CompoundFilter :\r(Chain Style Filter) 0 0 /Filter ,\r1 /Visible ,\r\
         /CompoundFilter :\r(Stack Style Filter) 0 0 /Filter ,\r1 /Visible ,\r",
    );
    // (Where the object itself is, if it has something in it: as Illustrator has it, over the
    // fills.)
    let inner = items.iter().position(|(item, _)| !item.stroke);
    let inner = contents.or(inner).filter(|n| *n < items.len());
    for (n, (item, lines)) in items.iter().enumerate() {
        if inner == Some(n) {
            out += conduit;
        }
        let kind = if item.stroke {
            "StrokeStyle"
        } else {
            "FillStyle"
        };
        let mut paint = format!("/{kind} : {}\r/Def ; \r ({kind}) ,\r", lines.join("\r"));
        paint += &item.more();
        let mut one = match (item.stroke, item.side) {
            (true, _) if let Some(brush) = &item.brush => {
                let (file, title) = match brush.tool.as_str() {
                    brushes::ART => ("ArtOnPathBrushTool.aip", "Art Brush"),
                    brushes::PATTERN => ("ArtOnPathBrushTool.aip", "Pattern Brush"),
                    _ => ("CalligraphicBrushTool.aip", "Calligraphic Brush"),
                };
                format!(
                    "/BasicFilter :\r({}) 1 0 /Filter ,\r1 /Visible ,\r({file}) /PluginFileName ,\r\
                     ({title}) /Title ,\r2 /FillOrStroke ,\r/Dictionary : /NotRecorded ,\r\
                     {}{paint}; /Dict ;\r /Part ,\r",
                    brush.tool,
                    brush.in_look()
                )
            }
            (true, Some(inside)) => {
                let side = if inside { "Inside" } else { "Outside" };
                let _ = write!(
                    paint,
                    "{} /Bool (StrokeOffsetInside) ,\r({side}) /String (DisplayString) ,\r",
                    u8::from(inside)
                );
                format!(
                    "/BasicFilter :\r(Adobe Stroke Offset) 1 0 /Filter ,\r1 /Visible ,\r\
                     (Adobe Illustrator.app) /PluginFileName ,\r(Stroke Offset) /Title ,\r\
                     2 /FillOrStroke ,\r/Dictionary : /NotRecorded ,\r{paint}; /Dict ;\r /Part ,\r"
                )
            }
            (true, None) => {
                let inside =
                    format!("2 /FillOrStroke ,\r/Dictionary : /NotRecorded ,\r{paint}; /Dict ;\r ");
                filter("Stroke Style Filter", &inside)
            }
            (false, _) => {
                paint += "0 /Bool (UseEvenOdd) ,\r";
                let inside = format!("/Dictionary : /NotRecorded ,\r{paint}; /Dict ;\r ");
                filter("Fill Style Filter", &inside)
            }
        };
        let own = (item.opacity, item.blend);
        if item.side.is_some() || own != (1.0, 0) || !item.effects.is_empty() {
            // (What is done to the outline is before what paints it.)
            let is_first = |(set, _): &&(Set, bool)| effects::is_first(set.name);
            let first = item.effects.iter().take_while(is_first).count();
            let (first, then) = item.effects.split_at(first);
            let said = |all: &[(Set, bool)]| -> String {
                let one = |(set, off): &(Set, bool)| effect_of(set, *off, cmyk);
                all.iter().map(one).collect()
            };
            one = format!(
                "/CompoundFilter :\r(Chain Style Filter) 0 0 /Filter ,\r1 /Visible ,\r{}{one}{}{};\r /Part ,\r",
                said(first),
                said(then),
                seen(own, "0 0")
            );
        }
        if !item.visible {
            one = one.replacen("\r1 /Visible ,\r", "\r0 /Visible ,\r", 1);
        }
        out += &one;
    }
    if items.is_empty() {
        // (As Illustrator has it: a stroke and a fill that are not painted.)
        let none =
            |kind: &str| format!("/{kind} : 0 1 0 0 0 Xy\r{PLAIN}0 0 Xd\r/Def ; \r ({kind}) ,\r");
        let inside = format!(
            "2 /FillOrStroke ,\r/Dictionary : /NotRecorded ,\r{}; /Dict ;\r ",
            none("StrokeStyle")
        );
        out += &filter("Stroke Style Filter", &inside);
        out += conduit;
        let inside = format!(
            "/Dictionary : /NotRecorded ,\r{}0 /Bool (UseEvenOdd) ,\r; /Dict ;\r ",
            none("FillStyle")
        );
        out += &filter("Fill Style Filter", &inside);
    } else if inner.is_none() {
        out += conduit;
    }
    let effects: String = effects
        .iter()
        .map(|(set, off)| effect_of(set, *off, cmyk))
        .collect();
    let _ = write!(
        out,
        ";\r /Part ,\r{effects}{};\r\r/Execution ;\r /Def ;\r",
        seen(whole, apart)
    );
    out
}

impl Looks {
    pub fn of(head: &str) -> Self {
        let names = head.split(['\r', '\n']).filter(|l| l.ends_with(" /Name ,"));
        Looks {
            all: Vec::new(),
            styles: Vec::new(),
            before: names.collect::<Vec<_>>().join("\r"),
        }
    }

    /// The name of this one.
    pub fn name(&mut self, look: String) -> String {
        if let Some((name, _)) = self.all.iter().find(|(_, other)| *other == look) {
            return name.clone();
        }
        let mut number = self.all.len() + 1;
        let name = loop {
            let name = format!("Anon BAI {number}");
            let is = |known: &str| known.contains(&format!("({name})"));
            if !is(&self.before) && !self.all.iter().any(|(known, _)| *known == name) {
                break name;
            }
            number += 1;
        };
        self.all.push((name.clone(), look));
        name
    }

    /// Has a graphic style with this name.
    pub fn known(&mut self, name: String, look: String) {
        self.styles.push((name, look));
    }

    /// Puts what is new into the document's list.
    pub fn write(&self, data: &mut Vec<u8>) {
        if self.all.is_empty() && self.styles.is_empty() {
            return;
        }
        let one = |(name, look): &(String, String)| {
            format!("/KnownStyle :\r({}) /Name ,\r{look}", string(name))
        };
        let mut lines: String = self.all.iter().chain(&self.styles).map(one).collect();
        let list = parts::find(data, 0, b"%AI9_EndArtStyles");
        let at = list.or_else(|| {
            lines = format!(
                "%AI5_Begin_NonPrinting\rNp\r%AI9_BeginArtStyles\r{lines}%AI9_EndArtStyles\r%AI5_End_NonPrinting--\r"
            );
            let after = [&b"%AI9_BeginDocumentData"[..], b"%%EndSetup"];
            after.iter().find_map(|line| parts::find(data, 0, line))
        });
        if let Some(at) = at {
            data.splice(at..at, lines.into_bytes());
        }
    }
}
