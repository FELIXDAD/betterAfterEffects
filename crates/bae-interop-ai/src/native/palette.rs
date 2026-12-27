//! The swatches of a document, `%AI5_BeginPalette`: each is said as a path would be painted with
//! it, then its name and `Pc`; `1 (name) 1 Pg` begins a color group. What Illustrator says of them
//! for its own versions (`%AI17_Alternate_Content`) is the same again.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::Range;

use bae_draw::commands::NewSwatch;
use bae_draw::swatches::{self, Entry};
use bae_model::{PrimPath, Stage, Value};

use super::look::{self, Ink, Setup};
use super::ramps::Ramps;
use super::write::{number, string};
use super::{parts, quoted};

/// Those that are in no group, and each group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swatches {
    pub group: Option<String>,
    pub all: Vec<NewSwatch>,
}

/// Where swatch `number` is said to be before it is anywhere.
pub(super) fn swatch_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_swatches/s{number}")).expect("a path")
}

const BEGIN: &[u8] = b"%AI5_BeginPalette";
const END: &[u8] = b"%AI5_EndPalette";

/// The palette of a document.
#[derive(Debug, Default)]
pub(super) struct Palette {
    pub groups: Vec<Swatches>,
    /// The number of a global or spot color by its name.
    pub known: HashMap<String, usize>,
}

/// A color with a name: what `(name) tint kind Xk` says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Said {
    pub name: String,
    /// Percent.
    pub tint: f64,
    pub spot: bool,
    /// All of it.
    pub ink: Ink,
}

impl Said {
    /// `op`: the one for fills.
    pub fn read(args: &str, op: &str) -> Option<Self> {
        let (color, rest) = args.split_once('(')?;
        let (name, rest) = rest.rsplit_once(')')?;
        let mut rest = look::numbers(rest);
        let (tint, kind) = (rest.next()?, rest.next());
        let ink = match (op, kind.map(|k| k as i64)) {
            ("x", _) | ("Xk" | "Xx", Some(0)) => Ink::Cmyk(look::list(color)?),
            ("Xk" | "Xx", Some(1)) => {
                let [_, _, _, _, r, g, b] = look::list(color)?;
                Ink::Rgb([r, g, b])
            }
            _ => return None,
        };
        Some(Said {
            name: quoted(&format!("({name})"))?,
            tint: ((1.0 - tint) * 1e4).round() / 100.0,
            spot: op != "Xk",
            ink,
        })
    }

    /// The line that has it paint, a fill or a `stroke`.
    pub fn line(&self, stroke: bool) -> String {
        let name = string(&self.name);
        let tint = number(1.0 - self.tint / 100.0);
        let list = |v: &[f64]| v.iter().map(|v| number(*v)).collect::<Vec<_>>().join(" ");
        let op = match (self.spot, stroke) {
            (true, false) => "Xx",
            (true, true) => "XX",
            (false, false) => "Xk",
            (false, true) => "XK",
        };
        match self.ink {
            Ink::Rgb(rgb) => format!("0 0 0 0 {} ({name}) {tint} 1 {op}", list(&rgb)),
            Ink::Cmyk(inks) if self.spot => {
                let op = if stroke { "X" } else { "x" };
                format!("{} ({name}) {tint} {op}", list(&inks))
            }
            Ink::Cmyk(inks) => format!("{} ({name}) {tint} 0 {op}", list(&inks)),
        }
    }
}

/// What the data before the first layer say of the palette.
pub(super) fn text(head: &str) -> &str {
    let begin = std::str::from_utf8(BEGIN).unwrap_or_default();
    let end = std::str::from_utf8(END).unwrap_or_default();
    let text = head.find(begin).map_or("", |at| &head[at..]);
    &text[..text.find(end).unwrap_or(text.len())]
}

impl Palette {
    /// `text`: [`text`]. Of a pattern `pattern` is its name as it is there.
    pub fn read(text: &str, setup: &Setup) -> Self {
        let mut out = Palette::default();
        let mut group = Swatches::default();
        let mut set: Vec<(&'static str, Value)> = Vec::new();
        let mut named: Option<Said> = None;
        let mut name = None;
        let mut again = false;
        for line in text.split(['\r', '\n']).map(str::trim_end) {
            if line.starts_with("%AI17_Alternate_Content") {
                again = true;
            } else if line.starts_with("%AI17_End_Versioned_Content") {
                again = false;
            }
            if again || line.starts_with('%') {
                continue;
            }
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
            match op {
                "Pg" => {
                    let next = args.split_once(' ').and_then(|(_, n)| n.rsplit_once(' '));
                    let next = Swatches {
                        group: next.and_then(|(n, _)| quoted(n)),
                        all: Vec::new(),
                    };
                    let done = std::mem::replace(&mut group, next);
                    out.groups.extend(keep(done));
                }
                "g" | "k" | "Xa" => {
                    set.clear();
                    if let Some(ink) = look::ink(args, op, setup.is_cmyk()) {
                        color(&mut set, ink, setup);
                    }
                }
                "x" | "Xk" | "Xx" => {
                    set.clear();
                    named = Said::read(args, op);
                }
                "Bg" => {
                    set.clear();
                    let ramp = args.split_once('(').and_then(|(_, r)| r.rsplit_once(')'));
                    let ramp = ramp.and_then(|(name, _)| setup.ramp(name));
                    if let Some(ramp) = ramp {
                        let kind = if ramp.radial { "radial" } else { "linear" };
                        set.push(("swatch_kind", Value::Enum("gradient".into())));
                        set.push(("gradient_type", Value::Enum(kind.into())));
                        set.extend(ramp.values(setup));
                    }
                }
                "p" => {
                    set.clear();
                    let of = args.split_once('(').and_then(|(_, r)| r.rsplit_once(')'));
                    if let Some((of, _)) = of {
                        set.push(("swatch_kind", Value::Enum("pattern".into())));
                        set.push(("pattern", Value::String(of.to_owned())));
                    }
                }
                "Pc" => {
                    let called: Option<String> = name.take();
                    if let Some(said) = named.take() {
                        out.named(&mut set, said, setup, &group);
                    }
                    // (The registration color and what is not known are not among them.)
                    if !set.is_empty() {
                        group.all.push(NewSwatch {
                            name: called,
                            set: set.drain(..).map(|(k, v)| (k.to_owned(), v)).collect(),
                        });
                    }
                }
                _ if line.starts_with('(') => name = quoted(line),
                _ => {}
            }
        }
        out.groups.extend(keep(group));
        out
    }

    /// A color that has a name: the first is it, others are tints of it.
    fn named(
        &mut self,
        set: &mut Vec<(&'static str, Value)>,
        said: Said,
        setup: &Setup,
        now: &Swatches,
    ) {
        color(set, said.ink, setup);
        if let Some(number) = self.known.get(&said.name) {
            set.push(("swatch", Value::PrimRef(swatch_path(*number))));
            set.push(("tint", Value::Float(said.tint)));
            return;
        }
        let kind = if said.spot { "spot" } else { "process" };
        set.push(("swatch_kind", Value::Enum(kind.into())));
        set.push(("global", Value::Bool(true)));
        let before = self.groups.iter().map(|g| g.all.len()).sum::<usize>();
        self.known.insert(said.name, before + now.all.len());
    }
}

/// `None`: nothing is in it, and it is no group.
fn keep(group: Swatches) -> Option<Swatches> {
    (group.group.is_some() || !group.all.is_empty()).then_some(group)
}

fn color(set: &mut Vec<(&'static str, Value)>, ink: Ink, setup: &Setup) {
    let [r, g, b] = setup.rgb(ink);
    set.push(("color", Value::Color([r, g, b, 1.0])));
    if let (Ink::Cmyk(inks), true) = (ink, setup.is_cmyk()) {
        set.push(("ink", Value::FloatList(inks.to_vec())));
    }
}

// ---------------------------------------------------------------- writing

/// A swatch with all it says: two documents have the same if these are.
#[derive(Clone, Debug, PartialEq)]
struct Is {
    group: Option<usize>,
    name: String,
    /// Refers to another by its name.
    of: Option<String>,
    values: Vec<(String, Value)>,
}

fn name_of(stage: &Stage, path: &PrimPath) -> String {
    let view = stage.prim(path);
    let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
    name.unwrap_or_default().to_owned()
}

/// Everything of the palette of `drawing`: the names of its groups, and its swatches.
fn told(stage: &Stage, drawing: &PrimPath) -> (Vec<String>, Vec<Is>) {
    let (mut groups, mut all) = (Vec::new(), Vec::new());
    let mut add = |path: &PrimPath, group: Option<usize>| {
        let Some(view) = stage.prim(path) else { return };
        let refers = ["swatch", "pattern"];
        let of = refers
            .iter()
            .find_map(|name| view.value(name)?.as_prim_ref());
        let mut names = view.attr_names();
        names.retain(|n| *n != "name" && !refers.contains(n));
        names.sort_unstable();
        let values = names.into_iter();
        let values = values.filter_map(|n| Some((n.to_owned(), view.static_value(n)?)));
        all.push(Is {
            group,
            name: name_of(stage, path),
            of: of.map(|of| name_of(stage, of)),
            values: values.collect(),
        });
    };
    for entry in swatches::entries(stage, drawing) {
        match entry {
            Entry::Swatch(path) => add(&path, None),
            Entry::Group(path, inside) => {
                groups.push(name_of(stage, &path));
                let number = groups.len() - 1;
                inside.iter().for_each(|p| add(p, Some(number)));
            }
        }
    }
    (groups, all)
}

/// The color `swatch` stands for, as it is said.
pub(super) fn said(stage: &Stage, swatch: &PrimPath, tint: f64, cmyk: bool) -> Option<Said> {
    let view = stage.prim(swatch)?;
    let inks = match view.value("ink") {
        Some(Value::FloatList(v)) => <[f64; 4]>::try_from(v.as_slice()).ok(),
        _ => None,
    };
    let rgb = match view.value("color") {
        Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
        _ => [0.0; 3],
    };
    Some(Said {
        name: name_of(stage, swatch),
        tint,
        spot: view.value("swatch_kind").and_then(Value::as_str) == Some("spot"),
        ink: match cmyk {
            true => Ink::Cmyk(inks.unwrap_or_else(|| super::save::plain_inks(rgb))),
            false => Ink::Rgb(rgb),
        },
    })
}

/// Puts the palette of `drawing` into `data`, unless it is the one that is there. `was`: the
/// document as it was opened.
pub(super) fn write(
    data: &mut Vec<u8>,
    (stage, drawing): (&Stage, &PrimPath),
    was: (&Stage, &PrimPath),
    cmyk: bool,
    ramps: &mut Ramps,
) {
    if told(stage, drawing) == told(was.0, was.1) {
        return;
    }
    let mut lines = String::from("%AI5_BeginPalette\r0 0 Pb\r");
    let registration = match cmyk {
        true => "1 1 1 1 ([Registration]) 0 0 Xz",
        false => "0 0 0 0 0 0 0 ([Registration]) 0 1 Xz",
    };
    let there = parts::find(data, 0, BEGIN);
    let ends = there.and_then(|at| parts::find(data, at, END));
    let old = there.zip(ends).map(|(from, to)| Range {
        start: from,
        end: to,
    });
    // (The name it has in another language.)
    let text = old
        .clone()
        .map(|old| String::from_utf8_lossy(&data[old]).into_owned());
    let mut old_lines = text.iter().flat_map(|t| t.split(['\r', '\n']));
    let registration = old_lines
        .find(|l| l.ends_with(" Xz") && l.contains("(["))
        .unwrap_or(registration);
    let name = registration
        .split_once('(')
        .and_then(|(_, r)| r.rsplit_once(')'));
    let name = name.map_or("[Registration]", |(name, _)| name);
    let _ = write!(lines, "{registration}\r({name})\rPc\r");
    let mut one = |path: &PrimPath, lines: &mut String| {
        let Some(view) = stage.prim(path) else { return };
        let of = |what: &str| view.value(what);
        let kind = of("swatch_kind").and_then(Value::as_str);
        let mut name = name_of(stage, path);
        let base = of("swatch").and_then(Value::as_prim_ref);
        let base = base.filter(|b| stage.has_prim(b));
        match kind {
            Some("gradient") => {
                // (A gradient goes by its name.)
                name = ramps.called(&name, look::Ramp::of(of, cmyk));
                let _ = write!(
                    lines,
                    "Bb\r2 ({}) 0 0 0 1 1 0 0 1 0 0 1 Bg\r0 BB\r",
                    string(&name)
                );
            }
            Some("pattern") => {
                let pattern = of("pattern").and_then(Value::as_prim_ref);
                let Some(pattern) = pattern.map(|p| name_of(stage, p)) else {
                    return;
                };
                let line = "0 0 1 1 0 0 0 0 0 [1 0 0 1 0 0] p";
                let _ = write!(lines, "({}) {line}\r", string(&pattern));
            }
            _ => {
                let is_named = base.is_some() || swatches::is_global(&view);
                let tint = base.and_then(|_| of("tint")?.as_f64()).unwrap_or(100.0);
                let Some(said) = said(stage, base.unwrap_or(path), tint, cmyk) else {
                    return;
                };
                let line = match (is_named, said.ink) {
                    (true, _) => said.line(false),
                    (_, ink) => ink.line(false),
                };
                if is_named {
                    name.clone_from(&said.name);
                }
                let _ = write!(lines, "{line}\r");
            }
        }
        let _ = write!(lines, "({})\rPc\r", string(&name));
    };
    // (Single ones come first, and no gradient and no pattern is in a group.)
    let is_color = |path: &PrimPath| {
        let view = stage.prim(path);
        let kind = view.as_ref().and_then(|v| v.value("swatch_kind")?.as_str());
        !matches!(kind, Some("gradient" | "pattern"))
    };
    let entries = swatches::entries(stage, drawing);
    for entry in &entries {
        match entry {
            Entry::Swatch(path) => one(path, &mut lines),
            Entry::Group(_, inside) => {
                let others = inside.iter().filter(|p| !is_color(p));
                others.for_each(|p| one(p, &mut lines));
            }
        }
    }
    for entry in &entries {
        if let Entry::Group(path, inside) = entry {
            let name = name_of(stage, path);
            let _ = write!(lines, "1 ({}) 1 Pg\r", string(&name));
            let colors = inside.iter().filter(|p| is_color(p));
            colors.for_each(|p| one(p, &mut lines));
        }
    }
    lines.push_str("PB\r");
    match old {
        Some(old) => _ = data.splice(old, lines.into_bytes()),
        None => {
            lines.push_str("%AI5_EndPalette\r");
            // (Where Illustrator has it: after the styles.)
            let after = [
                &b"%AI5_Begin_NonPrinting"[..],
                b"%AI9_BeginDocumentData",
                b"%%EndSetup",
            ];
            let at = after.iter().find_map(|line| parts::find(data, 0, line));
            if let Some(at) = at {
                data.splice(at..at, lines.into_bytes());
            }
        }
    }
}
