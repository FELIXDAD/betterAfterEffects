//! Several fills and strokes of one object, as the Appearance panel has them: a look with a name in
//! the document's list, which the object is drawn with. How it is written is measured in
//! Illustrator 30.4: it draws the object from its look when that is changed.

use std::fmt::Write as _;

use bae_draw::look;
use bae_model::{PrimView, Value};

use super::look::BLENDS;
use super::parts;
use super::write::number;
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
}

/// A fill, a stroke, and the opacity and blending of all of it.
pub(super) type Plain<'i> = ([Option<&'i Item>; 2], (f64, usize));

impl Item {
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
                name,
            })
        };
        look::items(view).into_iter().filter_map(one).collect()
    }

    /// The fill and the stroke of an object that says these itself, and how it is seen as a whole;
    /// `None`: it needs a look.
    pub fn plain(all: &[Self], whole: (f64, usize)) -> Option<Plain<'_>> {
        let is = |i: &Self| i.visible && i.side.is_none();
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
    before: String,
}

/// What every one of these says, painted or not.
const PLAIN: &str = "0 J 0 j 1 w 10 M []0 d\r0 XR\r";

fn filter(name: &str, inside: &str) -> String {
    format!("/BasicFilter :\r({name}) 0 0 /Filter ,\r1 /Visible ,\r{inside}/Part ,\r")
}

fn seen((opacity, blend): (f64, usize)) -> String {
    let inside = format!(
        "/Dictionary : /NotRecorded ,\r/BlendStyle : {blend} {} 0 0 0 Xy\r{PLAIN}/Def ; \r (BlendStyle) ,\r; /Dict ;\r ",
        number(opacity)
    );
    filter("Blend Style Filter", &inside)
}

/// The look with these `items`, topmost first; of each the lines that say how it is painted.
pub(super) fn look_of(items: &[(&Item, Vec<String>)], whole: (f64, usize)) -> String {
    let conduit = "/BasicFilter :\r(Conduit Filter) 0 0 /Filter ,\r1 /Visible ,\r;\r /Part ,\r";
    let mut out = String::from(
        "/ActiveStyle :\r/CompoundFilter :\r(Chain Style Filter) 0 0 /Filter ,\r1 /Visible ,\r\
         /CompoundFilter :\r(Stack Style Filter) 0 0 /Filter ,\r1 /Visible ,\r",
    );
    // (Where the object itself is, if it has something in it: as Illustrator has it, over the
    // fills.)
    let inner = items.iter().position(|(item, _)| !item.stroke);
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
        let mut one = match (item.stroke, item.side) {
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
        if item.side.is_some() || own != (1.0, 0) {
            one = format!(
                "/CompoundFilter :\r(Chain Style Filter) 0 0 /Filter ,\r1 /Visible ,\r{one}{};\r /Part ,\r",
                seen(own)
            );
        }
        if !item.visible {
            one = one.replacen("\r1 /Visible ,\r", "\r0 /Visible ,\r", 1);
        }
        out += &one;
    }
    if inner.is_none() {
        out += conduit;
    }
    let _ = write!(
        out,
        ";\r /Part ,\r{};\r\r/Execution ;\r /Def ;\r",
        seen(whole)
    );
    out
}

impl Looks {
    pub fn of(head: &str) -> Self {
        let names = head.split(['\r', '\n']).filter(|l| l.ends_with(" /Name ,"));
        Looks {
            all: Vec::new(),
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

    /// Puts what is new into the document's list.
    pub fn write(&self, data: &mut Vec<u8>) {
        if self.all.is_empty() {
            return;
        }
        let one =
            |(name, look): &(String, String)| format!("/KnownStyle :\r({name}) /Name ,\r{look}");
        let mut lines: String = self.all.iter().map(one).collect();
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
