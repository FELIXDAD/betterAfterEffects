//! The brushes of a document. Each is a plug-in's object in the data before the first layer: the
//! tool it is of, its name, and its settings as one text. The artwork of an art brush is a
//! `BrushPattern` beside them, y down as in a symbol. What a stroke is drawn with has the settings
//! again in its look (measured in files of Illustrator 24 to 30.4).

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use bae_model::{PrimPath, PrimView, Value};

use super::write::{number as number_of, string};
use super::{look, quoted};

pub(super) const CALLIGRAPHIC: &str = "Adobe Calligraphic Brush Tool";
pub(super) const ART: &str = "Adobe ArtOnPath Brush Tool";
pub(super) const PATTERN: &str = "Adobe PatternOnPath Brush Tool";
const OTHERS: [(&str, &str); 2] = [
    ("Adobe Scatter Brush Tool", "scatter"),
    ("Adobe dBrush Brush Tool", "bristle"),
];
pub(super) const ORDER: &str = "Adobe Brush Manager Order";
const BEGIN: &str = "%AI8_BeginPluginObject";
const END: &str = "%AI8_EndPluginObject";

/// How one goes by what: the numbers Illustrator has for them.
const BY: [&str; 7] = [
    "fixed", "random", "pressure", "wheel", "tilt", "bearing", "rotation",
];
const TINTS: [&str; 4] = ["none", "tints", "tints_shades", "hue_shift"];

/// The attribute of a brush that says how the file calls it.
pub(super) const CALLED: &str = "ai:brush";

/// Where brush `number` is said to be before it is anywhere.
pub(super) fn brush_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_brushes/b{number}")).expect("a path")
}

/// A brush as the document says it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Said {
    pub tool: String,
    pub name: String,
    /// The attributes of a `Brush`.
    pub set: BTreeMap<String, Value>,
    /// The name of the artwork of an art brush.
    pub artwork: Option<String>,
    /// The tiles of a pattern brush: where each is, and what its artwork is called.
    pub tiles: Vec<(&'static str, String)>,
    /// What a stroke with it has in its look. `None`: with something BAI does not draw.
    pub settings: Option<Vec<(&'static str, f64)>>,
    /// Its own settings, where it is written: [`ARTWORK`] stands for its artwork.
    text: String,
}

const ARTWORK: &str = "\u{1}";
/// The tiles of a pattern brush in the order of its settings. (Which of the corners is which is
/// not measured: borders that have only one have the second, and rectangles go round to the left.)
const TILES: [&str; 5] = ["side", "right_corner", "left_corner", "end", "start"];
/// The attribute with the settings of one that BAI cannot make.
const SAYS: &str = "ai:brush_says";

/// One text in lines of a length that every reader takes: `(…) -`, the last `(…) .`
fn pieces(text: &str) -> String {
    let mut out = String::new();
    let mut line = String::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        // (Nothing that belongs together is torn: `\(`, `\347`.)
        let long = match rest.as_bytes() {
            [b'\\', b'0'..=b'7', _, _, ..] => 4,
            [b'\\', _, ..] => 2,
            _ => first.len_utf8(),
        };
        let (one, more) = rest.split_at_checked(long).unwrap_or((rest, ""));
        if line.len() + one.len() > 64 {
            let _ = write!(out, "({line}) -\r");
            line.clear();
        }
        line.push_str(one);
        rest = more;
    }
    let _ = write!(out, "({line}) .\r");
    out
}

/// The order of the panel, as the document says it: the tool of each and its name.
pub(super) fn order(all: &[(String, String)]) -> String {
    let names = all.iter().map(|(tool, name)| format!(" {tool}/ {name}/"));
    let mut text = String::new();
    for c in string(&names.collect::<String>()).chars() {
        match c.is_ascii() {
            true => text.push(c),
            false => {
                let mut bytes = [0; 4];
                for byte in c.encode_utf8(&mut bytes).bytes() {
                    let _ = write!(text, "\\{byte:03o}");
                }
            }
        }
    }
    let mut out = format!("{BEGIN}\r({ORDER})\r({ORDER})\r");
    out += &pieces(&text);
    out + END + "\r"
}

impl Said {
    fn read(tool: &str, name: &str, text: &str) -> Self {
        let mut out = Said {
            tool: tool.to_owned(),
            name: name.to_owned(),
            ..Said::default()
        };
        let kind = match tool {
            CALLIGRAPHIC => {
                out.calligraphic(text);
                "calligraphic"
            }
            ART => {
                out.art(text);
                "art"
            }
            PATTERN => {
                out.pattern(text);
                "pattern"
            }
            _ => OTHERS
                .iter()
                .find(|(other, _)| *other == tool)
                .map_or("scatter", |(_, kind)| kind),
        };
        out.set
            .insert("brush_kind".into(), Value::Enum(kind.into()));
        out
    }

    /// `1 5 5 10 90 -65 35 0 1 1 0`: its diameter, roundness and angle from and to, and what each
    /// goes by; the last is whether the angle is that of the path.
    fn calligraphic(&mut self, text: &str) {
        let Some([_, d0, d1, r0, r1, a0, a1, by @ .., relative]) = look::list::<11>(text) else {
            return;
        };
        let all = [
            (
                "diameter",
                ["Diameter", "DiameterVariation", "DiameterDependsOn"],
                [d0, d1],
                by[0],
            ),
            (
                "roundness",
                ["Roundness", "RoundnessVariation", "RoundnessDependsOn"],
                [r0, r1],
                by[1],
            ),
            (
                "angle",
                ["Angle", "AngleVariation", "AngleDependsOn"],
                [a0, a1],
                by[2],
            ),
        ];
        let mut settings = vec![("AngleRelativeTo", relative)];
        for (attr, said, [from, to], by) in all {
            let (middle, vary) = ((from + to) / 2.0, (to - from) / 2.0);
            settings.extend(said.into_iter().zip([middle, vary, by]));
            self.set.insert(attr.into(), Value::Float(middle));
            if vary != 0.0 {
                self.set.insert(format!("{attr}_vary"), Value::Float(vary));
            }
            if let Some(by) = BY.get(by as usize).filter(|by| **by != BY[0]) {
                let by = Value::Enum((*by).into());
                self.set.insert(format!("{attr}_by"), by);
            }
        }
        self.settings = (relative == 0.0).then_some(settings);
    }

    /// `2 / artwork/ / / / / 0 0/ 0 1 /  1 1 1 0 1 0 0 0 1 1 0 0 0 0 1`: after its artwork (the
    /// others are a pattern brush's) the key color, then its kind, how it is tinted, how thick it
    /// is, and how it is laid; the eighth is whether it keeps its proportions. (Which is which is
    /// measured in files whose looks say them by name. Of kinds 0 and 1 artwork goes to the right;
    /// of 2 and 3 none was seen on a path.)
    fn art(&mut self, text: &str) {
        let fields: Vec<&str> = text.split('/').collect();
        let [_, artwork, _, _, _, _, _, key, numbers] = fields[..] else {
            return;
        };
        let numbers: Vec<f64> = look::numbers(numbers).collect();
        let [kind, tint, scale, laid @ ..] = numbers.as_slice() else {
            return;
        };
        self.artwork = Some(artwork.trim().to_owned());
        self.set.insert("scale".into(), Value::Float(scale * 100.0));
        let tint_name = TINTS.get(*tint as usize).copied();
        if let Some(name) = tint_name {
            self.set.insert("tint".into(), Value::Enum(name.into()));
        }
        // (`5`: light.)
        if let Some([kind, r, g, b]) = look::list::<4>(key)
            && kind == 5.0
        {
            let key = Value::Color([r, g, b, 1.0]);
            self.set.insert("key_color".into(), key);
        }
        // Stretched to the path as a whole, not turned over, its corners laid so that nothing is
        // twice there.
        let proportional = laid.get(4).copied().unwrap_or(0.0);
        let plain = [
            0.0,
            1.0,
            0.0,
            0.0,
            proportional,
            *scale,
            *scale,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        let is_plain = laid.get(..plain.len()) == Some(&plain[..]) && [0.0, 1.0].contains(kind);
        if proportional != 0.0 {
            self.set.insert("proportional".into(), Value::Bool(true));
        }
        self.settings = (is_plain && tint_name.is_some()).then(|| {
            vec![
                ("Spacing", 0.0),
                ("Scaling", *scale),
                ("Colorization", *tint),
                ("MinScaling", *scale),
                ("MaxScaling", *scale),
                ("Segmented", 0.0),
                ("StartSegmentLength", 0.0),
                ("EndSegmentLength", 0.0),
                ("Proportional", proportional),
                ("ScaleYDependsOn", 0.0),
                ("Adjustment", 1.0),
                (
                    "FoldAdjustment",
                    laid.get(plain.len()).copied().unwrap_or(1.0),
                ),
                ("UpsideDown", 0.0),
                ("Counterclockwise", 0.0),
            ]
        });
    }

    /// `2 / side/ corner/ corner/ end/ start/ 0 0/ 0 1 /  1 1 1 0 4 0 0 0 1 1 0 0 0 0 0`: as an
    /// art brush, with up to five pieces of artwork.
    fn pattern(&mut self, text: &str) {
        let fields: Vec<&str> = text.split('/').collect();
        let [_, a, b, c, d, e, _, key, numbers] = fields[..] else {
            return;
        };
        let numbers: Vec<f64> = look::numbers(numbers).collect();
        let [kind, tint, scale, spacing, fit, laid @ ..] = numbers.as_slice() else {
            return;
        };
        let names = [a, b, c, d, e].map(|name| name.trim().to_owned());
        let tiles = TILES.into_iter().zip(names);
        self.tiles = tiles.filter(|(_, name)| !name.is_empty()).collect();
        self.set.insert("scale".into(), Value::Float(scale * 100.0));
        self.set.insert(SAYS.into(), Value::String(text.to_owned()));
        let tint_name = TINTS.get(*tint as usize).copied();
        if let Some(name) = tint_name {
            self.set.insert("tint".into(), Value::Enum(name.into()));
        }
        if let Some([5.0, r, g, b]) = look::list::<4>(key) {
            let key = Value::Color([r, g, b, 1.0]);
            self.set.insert("key_color".into(), key);
        }
        // Without space between them, not turned over, always of one size. (How they are fitted
        // makes no difference on what was measured: 1 and 4.)
        let plain = [0.0, 0.0, 0.0, *scale, *scale, 0.0];
        let is_plain = *spacing == 0.0
            && [1.0, 4.0].contains(fit)
            && [0.0, 1.0].contains(kind)
            && laid.get(..plain.len()) == Some(&plain[..]);
        self.settings = (is_plain && tint_name.is_some()).then(|| {
            vec![
                ("Spacing", 0.0),
                ("Scaling", *scale),
                ("Colorization", *tint),
                ("MinScaling", *scale),
                ("MaxScaling", *scale),
                ("Proportional", 0.0),
                ("ScaleYDependsOn", 0.0),
                ("Adjustment", *fit),
                ("UpsideDown", 0.0),
                ("Counterclockwise", 0.0),
            ]
        });
    }

    /// The one of the document that `view` was read from and is as it was. `None`: it is of another
    /// kind.
    pub fn in_file(view: &PrimView<'_>, name: &str) -> Option<Self> {
        let is = view.value("brush_kind").and_then(Value::as_str) == Some("pattern");
        let says = view.value(SAYS).and_then(Value::as_str).filter(|_| is)?;
        Some(Said::read(PATTERN, name, says))
    }

    /// A brush of a drawing as a document says it. `None`: nothing BAI makes is written for it.
    pub fn of(view: &PrimView<'_>, name: String) -> Option<Self> {
        let number = |attr: &str, or: f64| view.value(attr).and_then(Value::as_f64).unwrap_or(or);
        let word = |attr: &str| view.value(attr).and_then(Value::as_str);
        let on = |attr: &str| view.value(attr) == Some(&Value::Bool(true));
        let mut out = Said {
            name,
            ..Said::default()
        };
        match word("brush_kind").unwrap_or("calligraphic") {
            "calligraphic" => {
                out.tool = CALLIGRAPHIC.to_owned();
                let mut ends = Vec::new();
                let mut by = Vec::new();
                for (attr, usual) in [("diameter", 5.0), ("roundness", 100.0), ("angle", 0.0)] {
                    let (middle, vary) =
                        (number(attr, usual), number(&format!("{attr}_vary"), 0.0));
                    ends.extend([middle - vary, middle + vary]);
                    let goes = word(&format!("{attr}_by")).unwrap_or(BY[0]);
                    by.push(BY.iter().position(|b| *b == goes).unwrap_or(0) as f64);
                }
                let all = [1.0].into_iter().chain(ends).chain(by).chain([0.0]);
                let text: Vec<String> = all.map(number_of).collect();
                out.calligraphic(&text.join(" "));
                out.text = text.join(" ");
            }
            // (One without a box has something that is not drawn here.)
            "art" if view.value("size").is_some() && !on("flip_along") && !on("flip_across") => {
                out.tool = ART.to_owned();
                let tint = word("tint").unwrap_or(TINTS[0]);
                let tint = TINTS.iter().position(|t| *t == tint).unwrap_or(0) as f64;
                let key = match view.value("key_color") {
                    Some(Value::Color([r, g, b, _])) => {
                        let [r, g, b] = [*r, *g, *b].map(number_of);
                        format!("5 {r} {g} {b}")
                    }
                    _ => "0 1".to_owned(),
                };
                let scale = number_of(number("scale", 100.0) / 100.0);
                let tint = number_of(tint);
                let whole = u8::from(on("proportional"));
                let laid = format!("0 1 0 0 {whole} {scale} {scale} 0 0 0 0 1");
                let numbers = format!("1 {tint} {scale} {laid}");
                out.text = format!("2 / {ARTWORK}/ / / / / 0 0/ {key} /  {numbers}");
                let text = out.text.clone();
                out.art(&text);
            }
            _ => return None,
        }
        Some(out)
    }

    /// The lines that have the document know it. `artwork`: what its artwork is called.
    pub fn lines(&self, artwork: &str) -> String {
        let text = self.text.replace(ARTWORK, artwork);
        let mut out = format!("{BEGIN}\r({})\r({})\r", self.tool, string(&self.name));
        out += &pieces(&string(&text));
        out + END + "\r"
    }

    /// What the look of a stroke has of it beside how that is painted.
    pub fn in_look(&self) -> String {
        let mut out = format!(
            "/GObjRef : ({}) ({}) /PluginObject ; (Brush) ,\r({}) /UnicodeString (DisplayString) ,\r",
            string(&self.name),
            self.tool,
            string(&self.name)
        );
        for (key, value) in self.settings.iter().flatten() {
            let kind = match *key {
                "FoldAdjustment" | "Segmented" | "Proportional" => "Bool",
                "Colorization" | "ScaleYDependsOn" | "Adjustment" | "UpsideDown"
                | "Counterclockwise" | "AngleRelativeTo" => "Int",
                key if key.ends_with("DependsOn") => "Int",
                _ => "Real",
            };
            let _ = write!(out, "{} /{kind} ({key}) ,\r", number_of(*value));
        }
        if [ART, PATTERN].contains(&self.tool.as_str()) {
            out += "15 /Int (Adobe Effect Expand Before Version) ,\r";
        }
        out
    }

    /// Whether a stroke whose look has these settings is as the brush says it: one can have others
    /// of its own.
    pub fn is_as(&self, settings: &HashMap<String, f64>) -> bool {
        // (How old it is.)
        const ASIDE: &str = "Adobe Effect Expand Before Version";
        let Some(own) = &self.settings else {
            return false;
        };
        settings.iter().all(|(key, value)| {
            let known = own.iter().find(|(own, _)| own == key);
            key == ASIDE || known.is_some_and(|(_, own)| (own - value).abs() < 1e-6)
        })
    }
}

/// The tool of the brushes of a kind.
pub(super) fn tool_of(kind: &str) -> &'static str {
    match kind {
        "calligraphic" => CALLIGRAPHIC,
        "art" => ART,
        "pattern" => PATTERN,
        _ => {
            (OTHERS.iter().find(|(_, other)| *other == kind)).map_or(OTHERS[0].0, |(tool, _)| tool)
        }
    }
}

pub(super) fn is_tool(name: &str) -> bool {
    [CALLIGRAPHIC, ART, PATTERN].contains(&name) || OTHERS.iter().any(|(other, _)| *other == name)
}

/// All of a document, in the order of its panel. `head`: its data up to the first layer.
pub(super) fn read(head: &str) -> Vec<Said> {
    let mut out: Vec<Said> = Vec::new();
    let mut order = String::new();
    let mut lines = head.split(['\r', '\n']).map(str::trim_end);
    while let Some(line) = lines.next() {
        if line != BEGIN {
            continue;
        }
        let mut block = lines.by_ref().take_while(|l| *l != END);
        let tool = block.next().and_then(quoted);
        let name = block.next().and_then(quoted);
        let (Some(tool), Some(name)) = (tool, name) else {
            continue;
        };
        let is_brush = is_tool(&tool);
        if !is_brush && tool != ORDER {
            continue;
        }
        // One text in pieces: `(…) -`, and `(…) .` at its end.
        let mut text = String::new();
        for line in block {
            let piece = line.strip_suffix(" -").or_else(|| line.strip_suffix(" ."));
            text.push_str(&piece.and_then(quoted).unwrap_or_default());
        }
        match is_brush {
            true => out.push(Said::read(&tool, &name, &text)),
            false => order = unescaped(&text),
        }
    }
    // ` tool/ name/ tool/ name/`
    let names: Vec<&str> = order.split("/ ").map(|n| n.trim_matches('/')).collect();
    let names: Vec<[&str; 2]> = names
        .chunks_exact(2)
        .map(|two| [two[0].trim(), two[1]])
        .collect();
    let place = |brush: &Said| {
        let is = |n: &[&str; 2]| n[0] == brush.tool && n[1] == brush.name;
        names.iter().position(is).unwrap_or(names.len())
    };
    out.sort_by_key(place);
    out
}

/// `\347\202\271` as the letters these bytes are.
fn unescaped(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, more)) = rest.split_first() {
        let code = more.get(..3).filter(|_| *first == b'\\');
        let code = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &more[3..];
            }
            None => {
                out.push(*first);
                rest = more;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "%AI5_Begin_NonPrinting\rNp\r%AI8_BeginPluginObject\r\
        (Adobe Brush Manager Order)\r(Adobe Brush Manager Order)\r\
        ( Adobe ArtOnPath Brush Tool/ Coal - 1/ Adobe Calligraphi) -\r\
        (c Brush Tool/ \\344\\270\\211/ Adobe Scatter Brush Tool/ Dots/) .\r%AI8_EndPluginObject\r\
        %AI8_BeginPluginObject\r(Adobe Scatter Brush Tool)\r(Dots)\r(1 2 3) .\r%AI8_EndPluginObject\r\
        %AI8_BeginPluginObject\r(Adobe Calligraphic Brush Tool)\r(三)\r\
        (1 3 3 26 74 15 15 0 1 0 0) .\r%AI8_EndPluginObject\r\
        %AI8_BeginPluginObject\r(Adobe ArtOnPath Brush Tool)\r(Coal - 1)\r\
        (2 / Unnamed 7/ / / / / 0 0/ 5 1 0.5 0 /  1 1 1 0 1 0 0 0 1 1 0 0 0 0) -\r\
        ( 1) .\r%AI8_EndPluginObject\r%AI5_End_NonPrinting--\r";

    #[test]
    fn brushes_are_read_in_the_order_of_their_panel() {
        let all = read(HEAD);
        let names: Vec<&str> = all.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["Coal - 1", "三", "Dots"]);
        let [art, nib, other] = &all[..] else {
            panic!("{all:?}")
        };
        assert_eq!(art.artwork.as_deref(), Some("Unnamed 7"));
        let is = |of: &Said, attr: &str| of.set.get(attr).cloned();
        assert_eq!(is(art, "scale"), Some(Value::Float(100.0)));
        assert_eq!(is(art, "tint"), Some(Value::Enum("tints".into())));
        let key = Value::Color([1.0, 0.5, 0.0, 1.0]);
        assert_eq!(is(art, "key_color"), Some(key));
        assert_eq!(is(nib, "roundness"), Some(Value::Float(50.0)));
        assert_eq!(is(nib, "roundness_vary"), Some(Value::Float(24.0)));
        assert_eq!(is(nib, "roundness_by"), Some(Value::Enum("random".into())));
        assert_eq!(is(nib, "diameter_vary"), None);
        assert_eq!(is(other, "brush_kind"), Some(Value::Enum("scatter".into())));
        assert_eq!(other.settings, None);
    }

    #[test]
    fn what_is_written_is_read_again() {
        let all = read(HEAD);
        let order_of = |all: &[Said]| {
            let names = all.iter().map(|b| (b.tool.clone(), b.name.clone()));
            order(&names.collect::<Vec<_>>())
        };
        let mut head = order_of(&all);
        assert!(head.contains("\\344\\270\\211"), "{head}");
        assert!(head.split('\r').all(|l| l.len() < 80));
        // (The other way round in the data.)
        for brush in all.iter().rev() {
            let text = match brush.tool.as_str() {
                CALLIGRAPHIC => "1 3 3 26 74 15 15 0 1 0 0",
                _ => "2 / \u{1}/ / / / / 0 0/ 5 1 0.5 0 /  1 1 1 0 1 0 0 0 1 1 0 0 0 0 1",
            };
            let brush = Said {
                text: text.into(),
                ..brush.clone()
            };
            head += &brush.lines("Unnamed 7");
        }
        let mut again = read(&head);
        assert_eq!(again.len(), 3);
        // (What is not drawn has no settings to write.)
        again.truncate(2);
        assert_eq!(again, all[..2]);
        let look = all[1].in_look();
        assert!(look.contains("1 /Int (RoundnessDependsOn) ,"), "{look}");
        assert!(look.contains("50 /Real (Roundness) ,"), "{look}");
    }

    #[test]
    fn the_tiles_of_a_pattern_brush() {
        let text = "2 / S 1/ / L/ E/ / 0 0/ 5 1 0 0 /  1 2 2 0 4 0 0 0 2 2 0 0 0 0 0";
        let one = Said::read(PATTERN, "Border", text);
        let tiles: Vec<_> = one.tiles.iter().map(|(at, n)| (*at, n.as_str())).collect();
        assert_eq!(tiles, [("side", "S 1"), ("left_corner", "L"), ("end", "E")]);
        assert_eq!(one.set.get("scale"), Some(&Value::Float(200.0)));
        let settings: HashMap<String, f64> = [("Adjustment", 4.0), ("Scaling", 2.0)]
            .map(|(k, v)| (k.to_owned(), v))
            .into();
        assert!(one.is_as(&settings));
        assert!(
            one.in_look()
                .contains("(Border) (Adobe PatternOnPath Brush Tool) /PluginObject")
        );
        // With space between them.
        let text = text.replace("1 2 2 0 4", "1 2 2 0.5 4");
        assert_eq!(Said::read(PATTERN, "Border", &text).settings, None);
    }

    /// The kind, the color, the thickness, and whether it keeps its proportions; as looks in real
    /// files say them by name.
    #[test]
    fn the_numbers_of_an_art_brush() {
        let of = |numbers: &str| {
            Said::read(ART, "a", &format!("2 / art/ / / / / 0 0/ 0 1 /  {numbers}"))
        };
        let scale = |said: &Said| said.set.get("scale").cloned();
        let old = of("0 0 1 0 1 0 0 1 1 1 0 0 0 0 0");
        assert_eq!(scale(&old), Some(Value::Float(100.0)));
        assert_eq!(old.set.get("proportional"), Some(&Value::Bool(true)));
        let settings: HashMap<String, f64> = [("Scaling", 1.0), ("Proportional", 1.0)]
            .map(|(k, v)| (k.to_owned(), v))
            .into();
        assert!(old.is_as(&settings));
        let thick = of("1 2 2 0 1 0 0 0 2 2 0 0 0 0 1");
        assert_eq!(scale(&thick), Some(Value::Float(200.0)));
        assert!(thick.settings.is_some());
        // Its middle alone is stretched; another way to lie: not drawn here.
        assert_eq!(of("1 1 1 0 1 0 0 0 1 1 0 1 25 25 1").settings, None);
        assert_eq!(of("3 1 1 0 1 0 0 0 1 1 0 0 0 0 1").settings, None);
    }

    #[test]
    fn a_stroke_can_have_other_settings_than_its_brush() {
        let all = read(HEAD);
        let settings = |all: &[(&str, f64)]| -> HashMap<String, f64> {
            all.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
        };
        let nib = [
            ("Angle", 15.0),
            ("AngleVariation", 0.0),
            ("Diameter", 3.0),
            ("Roundness", 50.0),
            ("RoundnessVariation", 24.0),
            ("RoundnessDependsOn", 1.0),
            ("AngleRelativeTo", 0.0),
        ];
        assert!(all[1].is_as(&settings(&nib)));
        assert!(!all[1].is_as(&settings(&[("Diameter", 4.0)])));
        assert!(!all[1].is_as(&settings(&[("Something", 0.0)])));
        let art = [
            ("Scaling", 1.0),
            ("Colorization", 1.0),
            ("FoldAdjustment", 1.0),
        ];
        assert!(all[0].is_as(&settings(&art)));
        assert!(!all[0].is_as(&settings(&[("Counterclockwise", 1.0)])));
        assert!(!all[2].is_as(&settings(&[])));
    }
}
