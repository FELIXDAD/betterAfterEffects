//! The texts of Illustrator's own data. All are in one piece, in the text engine's format that
//! After Effects uses too; an object says which of them it shows.

use bae_interop_ae::{TextOnPath, Unread, illustrator_texts};
use bae_model::BezierPath;
use bae_vector::path::from_bez_path;
use kurbo::{BezPath, ParamCurve as _, ParamCurveArclen as _, PathSeg, Point};

use super::look::{Setup, numbers};
use crate::doc::{AiText, AiTextPath};
use crate::unlike::Difference;

/// A text and what of it is not here as it is in Illustrator, or why it is not read.
type Read = Result<(AiText, Vec<Difference>), &'static str>;

/// The texts of the document, and those that effects drew: what an object with an effect shows
/// has its texts there.
#[derive(Default)]
pub(super) struct Texts([Vec<Read>; 2]);

impl Texts {
    pub fn read(text: &str, setup: &Setup) -> Self {
        Self(find(text, setup).unwrap_or_default())
    }

    /// The text of an object: the lines between `/AI11Text :` and `;`.
    pub fn of<'t>(&self, lines: impl Iterator<Item = &'t str>) -> Read {
        let mut story = None;
        let mut drawn = false;
        for line in lines {
            if let Some(n) = line.strip_suffix(" /StoryIndex ,") {
                story = n.parse::<usize>().ok();
            }
            drawn |= line == "1 /FreeUndo ,";
        }
        let text = story.and_then(|i| self.0[usize::from(drawn)].get(i));
        text.cloned().unwrap_or(Err("a text"))
    }
}

fn find(text: &str, setup: &Setup) -> Option<[Vec<Read>; 2]> {
    // The data that come after `mark`, and where they end.
    let table = |mark: &str| {
        let start = text.find(mark)? + mark.len();
        let end = start + text[start..].find("~>")?;
        let packed = text[start..end].split(['\r', '\n']);
        let packed: String = packed.map(|l| l.strip_prefix('%').unwrap_or(l)).collect();
        Some((crate::pdf::file::ascii85(packed.as_bytes()).ok()?, end))
    };
    let (data, end) = table("/AI11TextDocument : /ASCII85Decode ,")?;
    // Where the engine has the origin of the document's ruler.
    let after = &text[end..text.len().min(end + 200)];
    let ruler = after
        .split(['\r', '\n'])
        .find_map(|l| l.strip_suffix(" /RulerOrigin ,"))?;
    let mut ruler = numbers(ruler);
    let ruler = [ruler.next()?, ruler.next()?];
    let place = |t: bae_interop_ae::IllustratorText| {
        let [[a, b], [c, d]] = t.axes;
        // Its first axis is where it runs; what the second leans is left to its letters.
        let wide = a.hypot(b);
        let high = (a * d - b * c) / wide;
        if !(wide > 0.0 && high.abs() > 0.0) {
            return Err("a text without a size");
        }
        let slant = -((a * c + b * d) / wide / wide).atan().to_degrees();
        if slant.abs() > 70.0 {
            return Err("a text that leans too much");
        }
        let path = t.on_path.map(|p| along(&p));
        let style = &t.document.style;
        let mut out = AiText::new(&*t.document.text, &*style.font, style.font_size);
        out.position = [t.position[0] - ruler[0], t.position[1] - ruler[1]];
        let round = |v: f64| (v * 1e3).round() / 1e3;
        out.rotation = round(b.atan2(a).to_degrees());
        out.scale = [round(wide * 100.0), round(high * 100.0)];
        out.slant = round(slant);
        out.path = path.map(Box::new);
        out.shape = in_shape(&t.shape).map(Box::new);
        out.document = Some(Box::new(t.document));
        let unlike = t.unread.iter().map(|u| match u {
            Unread::Columns => Difference::TextColumns,
            Unread::Shape => Difference::TextShape,
            Unread::Turned => Difference::TextTurned,
            Unread::Lines => Difference::TextLines,
            Unread::Tabs => Difference::TextTabs,
            Unread::List => Difference::TextList,
            Unread::Features => Difference::TextFeatures,
            Unread::Axes => Difference::TextAxes,
            Unread::Pattern => Difference::TextPattern,
        });
        Ok((out, unlike.collect()))
    };
    // `(Anon …=) /Name ,`, then the operators that set it, up to `/Paint ;`.
    let is_pattern = |name: &str| {
        let of_it = text.split_once(&format!("({name}) /Name ,"));
        let mut lines = of_it.map_or("", |(_, after)| after).split(['\r', '\n']);
        let mut setting = lines.by_ref().take_while(|l| !l.starts_with("/Paint ;"));
        setting.any(|l| l.ends_with("] p"))
    };
    let texts = |data: &[u8]| {
        let all = illustrator_texts(data, &|inks| setup.inks(inks), &is_pattern)?;
        Some(all.into_iter().map(|t| t.and_then(place)).collect())
    };
    let drawn = table("/AI11UndoFreeTextDocument : /ASCII85Decode ,");
    let drawn = drawn.and_then(|(data, _)| texts(&data));
    Some([texts(&data)?, drawn.unwrap_or_default()])
}

/// The shape a text is in.
fn in_shape(curves: &[[f64; 8]]) -> Option<BezierPath> {
    let mut line = BezPath::new();
    line.move_to((curves.first()?[0], curves[0][1]));
    for [_, _, ax, ay, bx, by, x, y] in curves {
        line.curve_to((*ax, *ay), (*bx, *by), (*x, *y));
    }
    line.close_path();
    from_bez_path(&line).pop()
}

/// The path of a text, from its first point on: where the text's own space begins.
fn along(on: &TextOnPath) -> AiTextPath {
    let first = Point::new(on.curves[0][0], on.curves[0][1]);
    let mut line = BezPath::new();
    line.move_to((0.0, 0.0));
    for [_, _, ax, ay, bx, by, x, y] in &on.curves {
        let at = |x: &f64, y: &f64| (Point::new(*x, *y) - first).to_point();
        line.curve_to(at(ax, ay), at(bx, by), at(x, y));
    }
    let curves: Vec<PathSeg> = line.segments().collect();
    let length = |c: &PathSeg| c.arclen(1e-3);
    let all: f64 = curves.iter().map(length).sum();
    let until = |t: f64| {
        // (On a closed one it may go on past where that begins.)
        let (rounds, t) = match t > curves.len() as f64 {
            true => (all, t - curves.len() as f64),
            false => (0.0, t.max(0.0)),
        };
        let whole = (t as usize).min(curves.len());
        let rest = curves.get(whole).map(|c| c.subsegment(0.0..t.fract()));
        let before = curves[..whole].iter().map(length).sum::<f64>();
        rounds + before + rest.as_ref().map_or(0.0, length)
    };
    let [begin, end] = on.range.map(until);
    let last = on.curves[on.curves.len() - 1];
    if Point::new(last[6], last[7]).distance(first) < 1e-6 {
        line.close_path();
    }
    let path = from_bez_path(&line).pop().unwrap_or_default();
    let round = |v: f64| (v * 1e3).round() / 1e3;
    // Another way round, the text begins at the path's other end.
    let margins = match on.flipped {
        true => [all - end, -begin],
        false => [begin, end - all],
    };
    AiTextPath {
        path,
        margins: margins.map(round),
        reversed: on.flipped,
    }
}
