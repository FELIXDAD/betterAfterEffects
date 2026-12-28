//! Graphic styles in the data: looks with a name of their own. Those that are as they were stay so,
//! others are written anew; an object that has one is said to be drawn with that.

use super::*;
use crate::native::drawing::STYLE_CALLED;

const BEGINS: &[u8] = b"/KnownStyle :";
const ENDS: &[u8] = b"%AI9_EndArtStyles";

/// A graphic style of the drawing.
#[derive(Debug)]
pub(super) struct Now {
    path: PrimPath,
    name: String,
    /// How the file calls it.
    old: Option<String>,
    /// It is as it was, and called so.
    is_same: bool,
    /// What the data say of it, once somebody asked.
    look: Option<String>,
}

fn text(stage: &Stage, path: &PrimPath, attr: &str) -> Option<String> {
    let view = stage.prim(path)?;
    Some(view.value(attr)?.as_str()?.to_owned())
}

/// Where each look of the document is in the data, and its name as it is written there.
pub(super) fn looks(data: &[u8]) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::new();
    let mut from = parts::find(data, 0, BEGINS);
    // (All of them are in one list.)
    let last = parts::find(data, from.unwrap_or(data.len()), ENDS);
    while let Some((at, last)) = from.zip(last) {
        let next = parts::find(&data[..last], at + BEGINS.len(), BEGINS);
        let to = next.unwrap_or(last);
        let said = at + BEGINS.len();
        let name = parts::find(&data[..to], said, b" /Name ,").map(|end| {
            let line = data[said..end]
                .iter()
                .rposition(|b| matches!(b, b'\r' | b'\n'));
            said + line.map_or(0, |l| l + 1)..end
        });
        out.extend(name.map(|name| (at..to, name)));
        from = next;
    }
    out
}

/// The graphic styles of `drawing`, and which of the file's each is.
pub(super) fn all(stage: &Stage, drawing: &PrimPath, was: &Was<'_>) -> Vec<Now> {
    let before = query::styles(&was.stage, &was.drawing).into_iter();
    let before: Vec<(String, PrimPath)> = before
        .filter_map(|p| Some((text(&was.stage, &p, "name")?, p)))
        .collect();
    let mut taken: Vec<PrimPath> = Vec::new();
    let one = |path: PrimPath| {
        let name = text(stage, &path, "name").unwrap_or_default();
        let known = text(stage, &path, STYLE_CALLED);
        // (A copy of one is another one.)
        let old = before
            .iter()
            .find(|(name, was_at)| known.as_ref() == Some(name) && !taken.contains(was_at));
        taken.extend(old.map(|(_, path)| path.clone()));
        let is_same = old.is_some_and(|(called, was_at)| {
            let views = stage.prim(&path).zip(was.stage.prim(was_at));
            let same = views.is_some_and(|(a, b)| same_self(&a, &b, &["name", STYLE_CALLED]));
            type One = (Option<Set>, bool, Option<String>);
            let effects = |stage: &Stage, of: &PrimPath| -> Vec<One> {
                let all = effects::of(stage, of).into_iter();
                all.map(|e| {
                    let on = stage.prim(&e).is_some_and(|v| flag(&v, "enabled", true));
                    (Set::read_any(stage, &e), on, effects::item(stage, &e))
                })
                .collect()
            };
            same && *called == name && effects(stage, &path) == effects(&was.stage, was_at)
        });
        Now {
            old: old.map(|(name, _)| name.clone()),
            is_same,
            look: None,
            name,
            path,
        }
    };
    query::styles(stage, drawing).into_iter().map(one).collect()
}

impl Save<'_, '_> {
    /// Whether both have the same graphic style, or none.
    pub(super) fn same_style(&self, now: &PrimView<'_>, was: &PrimView<'_>) -> bool {
        let of = |view: &PrimView<'_>| view.value("style").and_then(Value::as_prim_ref).cloned();
        let before = of(was).and_then(|path| text(&self.was.stage, &path, "name"));
        let style = of(now).and_then(|path| self.styles.iter().find(|s| s.path == path));
        match style {
            Some(style) => style.is_same && before.as_ref() == style.old.as_ref(),
            None => before.is_none(),
        }
    }

    /// The name of the graphic style of `view`, if it still looks so: `look` is what the data say of
    /// it.
    pub(super) fn style_name(&mut self, view: &PrimView<'_>, look: &str) -> Option<String> {
        let path = view.value("style")?.as_prim_ref()?;
        let at = self.styles.iter().position(|s| s.path == *path)?;
        if self.styles[at].look.is_none() {
            let own = self.style_look(path);
            self.styles[at].look = Some(own);
        }
        let style = &self.styles[at];
        (style.look.as_deref() == Some(look)).then(|| style.name.clone())
    }

    /// What the data say of a graphic style.
    fn style_look(&mut self, path: &PrimPath) -> String {
        let Some(view) = self.stage.prim(path) else {
            return String::new();
        };
        let items = self.items_of(&view);
        let square = bae_vector::kurbo::Rect::new(-50.0, -50.0, 50.0, 50.0).to_path(0.1);
        let mut lines = Vec::with_capacity(items.len());
        for item in &items {
            let found = [false, true].map(|stroke| Some(item).filter(|i| i.stroke == stroke));
            let how = (item.opacity, item.blend);
            let (coat, want) = self.paint(&view, None, found, how, &square, Affine::IDENTITY);
            lines.push((item, want.of_look(item.stroke, self.cmyk, &coat)));
        }
        let done = effects::of(self.stage, path).into_iter().filter_map(|e| {
            if effects::item(self.stage, &e).is_some() {
                return None;
            }
            let on = self
                .stage
                .prim(&e)
                .is_some_and(|v| flag(&v, "enabled", true));
            Some((
                Set::read_any(self.stage, &e).filter(appearance::is_said)?,
                !on,
            ))
        });
        let done: Vec<(Set, bool)> = done.collect();
        appearance::look_of(&lines, &done, whole(&view), "0 0", self.cmyk, None)
    }

    /// Brings the graphic styles in what is written up to `head` up to date; how long that is now.
    pub(super) fn write_styles(&mut self, head: usize) -> usize {
        let before = query::styles(&self.was.stage, &self.was.drawing).into_iter();
        let before = before.filter_map(|p| text(&self.was.stage, &p, "name"));
        let before: Vec<String> = before.collect();
        let kept = |styles: &[Now], name: &String| {
            let is = |s: &Now| s.is_same && s.old.as_ref() == Some(name);
            styles.iter().any(is)
        };
        let gone: Vec<String> = before
            .into_iter()
            .filter(|name| !kept(&self.styles, name))
            .collect();
        if !gone.is_empty() {
            let layers = self.out.split_off(head);
            for (all, name) in looks(&self.out).into_iter().rev() {
                let name = quoted(&String::from_utf8_lossy(&self.out[name]));
                if name.is_some_and(|name| gone.contains(&name)) {
                    self.out.splice(all, []);
                }
            }
            let now = self.out.len();
            self.out.extend(layers);
            return self.new_styles(now);
        }
        self.new_styles(head)
    }

    /// Has those that are new or another be written with the looks of the objects.
    fn new_styles(&mut self, head: usize) -> usize {
        for at in 0..self.styles.len() {
            if self.styles[at].is_same {
                continue;
            }
            let (path, name) = (self.styles[at].path.clone(), self.styles[at].name.clone());
            let look = match self.styles[at].look.take() {
                Some(look) => look,
                None => self.style_look(&path),
            };
            self.looks.known(name, look);
        }
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_found_with_their_names() {
        let data = b"Np\r%AI9_BeginArtStyles\r/KnownStyle :\r(Anon 1) /Name ,\r/ActiveStyle :\rx\r\
            /KnownStyle :\r(Card \\(2\\)) /Name ,\r/SimpleStyle : 0 Xy\r/Def ;\r%AI9_EndArtStyles\r";
        let all = looks(data);
        let names: Vec<_> = all
            .iter()
            .map(|(_, n)| quoted(&String::from_utf8_lossy(&data[n.clone()])).unwrap())
            .collect();
        assert_eq!(names, ["Anon 1", "Card (2)"]);
        assert_eq!(all[0].0.end, all[1].0.start);
        assert!(data[all[1].0.end..].starts_with(ENDS));
        assert!(looks(b"nothing").is_empty());
    }
}
