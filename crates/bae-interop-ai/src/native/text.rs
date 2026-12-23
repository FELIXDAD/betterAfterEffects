//! The texts of Illustrator's own data. All are in one piece, in the text engine's format that
//! After Effects uses too; an object says which of them it shows.

use bae_interop_ae::illustrator_texts;

use super::look::{Setup, numbers};
use crate::doc::AiText;

#[derive(Default)]
pub(super) struct Texts(Vec<Result<AiText, &'static str>>);

impl Texts {
    pub fn read(text: &str, setup: &Setup) -> Self {
        Self(find(text, setup).unwrap_or_default())
    }

    /// The text of an object: the lines between `/AI11Text :` and `;`.
    pub fn of<'t>(&self, lines: impl Iterator<Item = &'t str>) -> Result<AiText, &'static str> {
        let mut story = None;
        for line in lines {
            if let Some(n) = line.strip_suffix(" /StoryIndex ,") {
                story = n.parse::<usize>().ok();
            }
        }
        let text = story.and_then(|i| self.0.get(i));
        text.cloned().unwrap_or(Err("a text"))
    }
}

fn find(text: &str, setup: &Setup) -> Option<Vec<Result<AiText, &'static str>>> {
    let start = text.find("/AI11TextDocument : /ASCII85Decode ,")? + 36;
    let end = start + text[start..].find("~>")?;
    let packed = text[start..end].split(['\r', '\n']);
    let packed: String = packed.map(|l| l.strip_prefix('%').unwrap_or(l)).collect();
    let data = crate::pdf::file::ascii85(packed.as_bytes()).ok()?;
    // Where the engine has the origin of the document's ruler.
    let after = &text[end..text.len().min(end + 200)];
    let ruler = after
        .split(['\r', '\n'])
        .find_map(|l| l.strip_suffix(" /RulerOrigin ,"))?;
    let mut ruler = numbers(ruler);
    let ruler = [ruler.next()?, ruler.next()?];
    let place = |t: bae_interop_ae::IllustratorText| {
        let [[a, b], [c, d]] = t.axes;
        let (wide, high) = (a.hypot(b), c.hypot(d));
        if !(wide > 0.0 && high > 0.0) || (a * c + b * d).abs() > 1e-3 * wide * high {
            return Err("a slanted text");
        }
        let high = high.copysign(a * d - b * c);
        let style = &t.document.style;
        let mut out = AiText::new(&*t.document.text, &*style.font, style.font_size);
        out.position = [t.position[0] - ruler[0], t.position[1] - ruler[1]];
        let round = |v: f64| (v * 1e3).round() / 1e3;
        out.rotation = round(b.atan2(a).to_degrees());
        out.scale = [round(wide * 100.0), round(high * 100.0)];
        out.document = Some(Box::new(t.document));
        Ok(out)
    };
    let all = illustrator_texts(&data, &|inks| setup.cmyk(inks))?;
    Some(all.into_iter().map(|t| t.and_then(place)).collect())
}
