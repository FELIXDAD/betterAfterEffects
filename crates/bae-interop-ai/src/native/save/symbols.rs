//! Symbols in the data: those that are as they were stay so, others are written anew, and the list
//! of their names. As Illustrator 30.4 writes them: what is in one is a group about an origin of its
//! own, y down; gradients, pictures and other symbols in it are on the canvas, which goes up; a
//! symbol goes by its name.

use std::collections::HashMap;

use super::*;

const BEGIN: &[u8] = b"%AI14_BeginSymbol";
const END: &[u8] = b"%AI10_EndSymbol";
const LIST: &[u8] = b"%AI24_BeginSymbolList";
const LIST_END: &[u8] = b"%AI24_EndSymbolList";
/// Says that instances of the symbol can be painted each for itself.
const DYNAMIC: &[u8] = b"(AI19SymbolAppearanceOverride)";

/// A symbol in the data.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block {
    pub name: String,
    pub dynamic: bool,
    /// The line of its name, without its end.
    named: Range<usize>,
    /// All of it, with the end of its last line.
    all: Range<usize>,
}

/// Where the line that begins at `at` ends, and where the next one begins.
pub(super) fn ends(data: &[u8], at: usize) -> (usize, usize) {
    let end = data[at..].iter().position(|b| matches!(b, b'\r' | b'\n'));
    let end = end.map_or(data.len(), |end| at + end);
    let two = data[end..].starts_with(b"\r\n");
    (end, (end + 1 + usize::from(two)).min(data.len()))
}

/// The symbols of a document, in the order in which `head` has them.
pub(crate) fn blocks(head: &[u8]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(begin) = parts::find(head, at, BEGIN) {
        let (_, named) = ends(head, begin);
        let (named_end, body) = ends(head, named);
        let Some(end) = parts::find(head, body, END) else {
            break;
        };
        (_, at) = ends(head, end);
        let name = String::from_utf8_lossy(&head[named..named_end]);
        if let Some(name) = quoted(&name) {
            out.push(Block {
                name,
                dynamic: parts::find(&head[..end], body, DYNAMIC).is_some(),
                named: named..named_end,
                all: begin..at,
            });
        }
    }
    out
}

/// The names in the order of the Symbols panel, and the lines that say it. `None`: it is not said.
fn list(head: &[u8]) -> Option<(Vec<String>, Range<usize>)> {
    let (_, from) = ends(head, parts::find(head, 0, LIST)?);
    let to = parts::find(head, from, LIST_END)?;
    let lines = String::from_utf8_lossy(&head[from..to]).into_owned();
    let names = lines.split(['\r', '\n']).filter_map(quoted).collect();
    Some((names, from..to))
}

/// The names of all symbols of a document, in the order of the Symbols panel.
pub(crate) fn names(head: &[u8]) -> Vec<String> {
    let all = blocks(head).into_iter().map(|b| b.name);
    let mut all: Vec<String> = all.collect();
    if let Some((listed, _)) = list(head) {
        let place = |name: &String| listed.iter().position(|n| n == name);
        all.sort_by_key(|name| place(name).unwrap_or(usize::MAX));
    }
    all
}

/// The attribute of a symbol that says how the file calls it.
pub(crate) const CALLED: &str = "ai:symbol";

/// A symbol of the drawing.
struct Now {
    path: PrimPath,
    name: String,
    /// How the file calls the same one.
    old: Option<String>,
    is_same: bool,
}

/// The names of the arrowheads of a drawing.
pub(super) fn arrows(stage: &Stage, drawing: &PrimPath) -> Vec<String> {
    let all = bae_draw::arrow::all(stage, drawing).into_iter();
    all.filter_map(|path| {
        let view = stage.prim(&path)?;
        Some(view.value("name")?.as_str()?.to_owned())
    })
    .collect()
}

impl Save<'_, '_> {
    /// Puts the arrowheads that the document does not have into what is written up to `head`; how
    /// long that is now. (They are symbols that are not in the list of these.)
    pub(super) fn write_arrows(&mut self, drawing: &PrimPath, head: usize) -> usize {
        let there = blocks(&self.out[..head]);
        let mut new = Vec::new();
        let stage = self.stage;
        for path in bae_draw::arrow::all(stage, drawing) {
            let view = stage.prim(&path);
            let name = view.as_ref().and_then(|v| v.value("name")?.as_str());
            if let Some(name) = name.filter(|name| there.iter().all(|b| b.name != **name)) {
                new.extend(self.symbol(&path, name));
            }
        }
        if new.is_empty() {
            return head;
        }
        let layers = self.out.split_off(head);
        let all = [
            b"%AI5_Begin_NonPrinting\rNp\r".as_slice(),
            &new,
            b"%AI5_End_NonPrinting--\r",
        ];
        // Before the looks, which name them.
        let at = section(&self.out, b"%AI9_BeginArtStyles").or_else(|| after_resources(&self.out));
        match at {
            Some(at) => _ = self.out.splice(at..at, all.concat()),
            None => self.lose(LostKind::Stroke, None),
        }
        let head = self.out.len();
        self.out.extend(layers);
        head
    }

    /// Brings the symbols in what is written up to `head` up to date, and how what shows them
    /// calls them.
    pub(super) fn symbols(&mut self, drawing: &PrimPath, head: usize) {
        let stage = self.stage;
        let was = self.was.clone();
        let text = |stage: &Stage, path: &PrimPath, attr: &str| {
            let view = stage.prim(path)?;
            Some(view.value(attr)?.as_str()?.to_owned())
        };
        let before = query::symbols(&was.stage, &was.drawing).into_iter();
        let before = before.filter_map(|p| Some((text(&was.stage, &p, "name")?, p)));
        let before: Vec<(String, PrimPath)> = before.collect();
        let mut taken: Vec<String> = Vec::new();
        let all = query::symbols(stage, drawing).into_iter().map(|path| {
            let name = text(stage, &path, "name").unwrap_or_default();
            // (A copy of one is another one.)
            let old = text(stage, &path, CALLED).filter(|old| !taken.contains(old));
            let old = old.and_then(|old| before.iter().find(|(name, _)| *name == old));
            taken.extend(old.map(|(name, _)| name.clone()));
            Now {
                is_same: old.is_some_and(|(_, was)| self.same_symbol(&path, was)),
                old: old.map(|(name, _)| name.clone()),
                path,
                name,
            }
        });
        let all: Vec<Now> = all.collect();
        let is_told = all.len() == before.len()
            && all.iter().zip(&before).all(|(now, (was, _))| {
                now.is_same && now.name == *was && now.old.as_ref() == Some(was)
            });
        if is_told {
            return;
        }
        // Those that others show come first.
        let mut order: Vec<usize> = Vec::with_capacity(all.len());
        for i in 0..all.len() {
            self.with_shown(&all, i, &mut order, &mut Vec::new());
        }
        let mut written: HashMap<usize, Vec<u8>> = HashMap::new();
        for i in order.iter().copied().filter(|i| !all[*i].is_same) {
            let lines = self.symbol(&all[i].path, &all[i].name);
            written.insert(i, lines);
        }
        let layers = self.out.split_off(head);
        for block in blocks(&self.out).into_iter().rev() {
            let now = all.iter().position(|n| n.old.as_ref() == Some(&block.name));
            let new = match now {
                // (One that cannot be read is in no drawing: it stays, too.)
                None if before.iter().any(|(name, _)| *name == block.name) => Vec::new(),
                None => continue,
                Some(i) if all[i].is_same => {
                    let named = format!("({})", string(&all[i].name));
                    self.out.splice(block.named, named.into_bytes());
                    continue;
                }
                Some(i) => written.remove(&i).unwrap_or_default(),
            };
            self.out.splice(block.all, new);
        }
        // The new ones after those that are there.
        let new = order.iter().filter_map(|i| written.remove(i));
        let mut new: Vec<u8> = new.flatten().collect();
        let begins = b"%AI5_Begin_NonPrinting\rNp\r".as_slice();
        let ends_with = b"%AI5_End_NonPrinting--\r".as_slice();
        match blocks(&self.out).last().map(|b| b.all.end) {
            Some(at) => _ = self.out.splice(at..at, new),
            None if new.is_empty() => {}
            None => {
                new.splice(..0, begins.iter().copied());
                new.extend_from_slice(ends_with);
                let at = section(&self.out, LIST).or_else(|| after_resources(&self.out));
                match at {
                    Some(at) => _ = self.out.splice(at..at, new),
                    None => self.lose(LostKind::Placed, None),
                }
            }
        }
        // (Those that are not read stay, after the others. Arrowheads were in no list.)
        let listed = list(&self.out).map(|(listed, _)| listed);
        let listed = listed.unwrap_or_else(|| names(&self.out));
        let own = all.iter().map(|now| now.name.clone());
        let mut names: Vec<String> = own.collect();
        for block in blocks(&self.out) {
            let is_arrow = self.arrows.contains(&block.name);
            if !names.contains(&block.name) && listed.contains(&block.name) && !is_arrow {
                names.push(block.name);
            }
        }
        let names = names.iter().map(|name| format!("({})\r", string(name)));
        let names: String = names.collect();
        match list(&self.out) {
            Some((_, range)) => _ = self.out.splice(range, names.into_bytes()),
            None if !names.is_empty() => {
                let list = [
                    begins,
                    LIST,
                    b"\r",
                    names.as_bytes(),
                    LIST_END,
                    b"\r",
                    ends_with,
                ];
                let last = blocks(&self.out).last().map(|b| b.all.end);
                // (After what the symbols are in.)
                let after = last.and_then(|at| {
                    let end = parts::find(&self.out, at, b"%AI5_End_NonPrinting--")?;
                    Some(ends(&self.out, end).1)
                });
                if let Some(at) = after {
                    self.out.splice(at..at, list.concat());
                }
            }
            None => {}
        }
        self.out.extend(layers);
        let renamed = all.iter().filter_map(|now| {
            let old = now.old.as_ref().filter(|old| **old != now.name)?;
            Some((old.as_str(), now.name.as_str()))
        });
        let renamed: HashMap<&str, &str> = renamed.collect();
        self.rename_shown(&renamed);
    }

    /// `i` after those it shows.
    fn with_shown(&self, all: &[Now], i: usize, order: &mut Vec<usize>, within: &mut Vec<usize>) {
        if order.contains(&i) || within.contains(&i) {
            return;
        }
        within.push(i);
        let mut open = vec![all[i].path.clone()];
        while let Some(path) = open.pop() {
            open.extend(self.stage.children(&path));
            let view = self.stage.prim(&path);
            let shown = view.filter(|v| v.is_a(&PrimType::ART_INSTANCE));
            let shown = shown.and_then(|v| v.value("source")?.as_prim_ref().cloned());
            let shown = shown.and_then(|s| all.iter().position(|n| n.path == s));
            if let Some(shown) = shown {
                self.with_shown(all, shown, order, within);
            }
        }
        within.pop();
        order.push(i);
    }

    fn same_symbol(&self, now: &PrimPath, was: &PrimPath) -> bool {
        let (inside, before) = (
            query::artwork(self.stage, now),
            query::artwork(&self.was.stage, was),
        );
        let dynamic = |stage: &Stage, path: &PrimPath| {
            stage.prim(path).is_some_and(|v| flag(&v, "dynamic", false))
        };
        dynamic(self.stage, now) == dynamic(&self.was.stage, was)
            && inside.len() == before.len()
            && inside.iter().zip(&before).all(|(a, b)| self.same(a, b))
    }

    /// The lines of what is in a symbol or a brush, below it `lowest`, which is not painted. (They
    /// are made as if it were on the page; there everything is written.)
    pub(super) fn resource(
        &mut self,
        path: &PrimPath,
        name: &str,
        lowest: Option<&Contour>,
    ) -> Vec<u8> {
        let out = std::mem::take(&mut self.out);
        let now = std::mem::replace(&mut self.now, Lines::unknown());
        for line in ["0 A", "0 Xw", "0 Ae", "u"] {
            self.line(line);
        }
        if let Some(lowest) = lowest {
            self.outlines(&[lowest], Affine::IDENTITY, &Coat::default(), false, false);
        }
        for art in query::artwork(self.stage, path).iter().rev() {
            self.art(art, Affine::IDENTITY);
        }
        self.line("U");
        self.now = now;
        let lines = std::mem::replace(&mut self.out, out);
        let ruler = self.ruler.or(self.page).unwrap_or_default();
        let (inside, texts) = match Move::into_symbol(ruler).lines(&lines) {
            Some(there) => there,
            // (Something says where it is in a way that is not known.)
            None => {
                self.lose(LostKind::Placed, Some(name));
                (b"0 A\r0 Xw\r0 Ae\ru\rU\r".to_vec(), Vec::new())
            }
        };
        if self.first_texts.is_empty() {
            if !texts.is_empty() && !self.place_texts(&texts, Affine::translate(-ruler)) {
                self.lose(LostKind::Text, Some(name));
            }
        } else {
            // (All of them are new.)
            for text in texts {
                if let Some(text) = self.first_texts.get_mut(text.story) {
                    shift(text, -ruler);
                }
            }
        }
        inside
    }

    /// The lines of a symbol.
    fn symbol(&mut self, path: &PrimPath, name: &str) -> Vec<u8> {
        let mut out = format!("%AI14_BeginSymbol\r({})\r", string(name)).into_bytes();
        out.extend(self.resource(path, name, None));
        out.extend_from_slice(b"%_/ArtDictionary :\r%_5 /Int (AI13PatternRegistrationType) ,\r");
        let view = self.stage.prim(path);
        if view.is_some_and(|v| flag(&v, "dynamic", false)) {
            out.extend_from_slice(b"%_1 /Bool (AI19SymbolAppearanceOverride) ,\r");
        }
        out.extend_from_slice(b"%_;\r%_\r9 () XW\r%AI10_EndSymbol\r");
        out
    }

    /// Writes an instance. `to`: from it to the drawing. `false`: there is no such symbol.
    pub(super) fn instance(&mut self, view: &PrimView<'_>, to: Affine) -> bool {
        let source = view.value("source").and_then(Value::as_prim_ref);
        let symbol = source.and_then(|s| self.stage.prim(s));
        let symbol = symbol.filter(|s| s.is_a(&PrimType::SYMBOL));
        let Some(symbol) = symbol.as_ref().and_then(|s| s.value("name")?.as_str()) else {
            return false;
        };
        self.flags(view);
        self.line("/SymbolInstance :");
        // (By the name of today: what was renamed is looked for by that of before.)
        self.line(&format!("({})  /SymbolRef{NOW} ,", string(symbol)));
        let place = (UP * to).as_coeffs().map(number).join(" ");
        self.line(&format!("{place} /RTransformMatrix"));
        self.line(";");
        self.line("");
        self.about(name(view), None);
        if !std::mem::take(&mut self.bare) {
            self.seen(view, "6 () XW");
        }
        true
    }

    /// Has all that shows symbols that are called something else now say so.
    pub(super) fn rename_shown(&mut self, renamed: &HashMap<&str, &str>) {
        let mark = b"  /SymbolRef".as_slice();
        let mut at = 0;
        let mut out: Vec<u8> = Vec::new();
        let mut copied = 0;
        while let Some(found) = parts::find(&self.out, at, mark) {
            at = found + mark.len();
            let begins = self.out[..found]
                .iter()
                .rposition(|b| matches!(b, b'\r' | b'\n'));
            let begins = begins.map_or(0, |b| b + 1);
            let line = String::from_utf8_lossy(&self.out[begins..found]).into_owned();
            let is_new = self.out[at..].starts_with(NOW.as_bytes());
            let name = quoted(line.trim_start_matches("%_"));
            let new = name
                .filter(|_| !is_new)
                .and_then(|n| renamed.get(n.as_str()));
            if new.is_none() && !is_new {
                continue;
            }
            out.extend_from_slice(&self.out[copied..begins]);
            match new {
                Some(new) => {
                    let comment = if line.starts_with("%_") { "%_" } else { "" };
                    out.extend_from_slice(format!("{comment}({})", string(new)).as_bytes());
                }
                None => out.extend_from_slice(&self.out[begins..found]),
            }
            out.extend_from_slice(mark);
            at += if is_new { NOW.len() } else { 0 };
            copied = at;
        }
        if copied > 0 {
            out.extend_from_slice(&self.out[copied..]);
            self.out = out;
        }
    }
}

fn shift(text: &mut IllustratorText, by: Vec2) {
    let by = [by.x, by.y];
    match &mut text.on_path {
        Some(on) => {
            let all = on.curves.iter_mut().flat_map(|c| c.iter_mut().enumerate());
            all.for_each(|(i, v)| *v += by[i % 2]);
        }
        None => (0..2).for_each(|i| text.position[i] += by[i]),
    }
}

/// Behind `/SymbolRef` until all is written: it is by the name of now.
const NOW: &str = "\u{1}";

/// Where the section begins that `what` is in.
pub(super) fn section(data: &[u8], what: &[u8]) -> Option<usize> {
    let at = parts::find(data, 0, what)?;
    let begins = b"%AI5_Begin_NonPrinting";
    data[..at].windows(begins.len()).rposition(|w| w == begins)
}

/// Before what the document says of itself.
pub(super) fn after_resources(data: &[u8]) -> Option<usize> {
    let marks = [b"%AI9_BeginDocumentData".as_slice(), b"%%EndSetup"];
    marks.iter().find_map(|mark| parts::find(data, 0, mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_found_by_name_and_in_order() {
        let block = |name: &str, more: &str| {
            format!("%AI14_BeginSymbol\r({name})\r0 A\r{more}9 () XW\r%AI10_EndSymbol\r")
        };
        let dynamic = "%_1 /Bool (AI19SymbolAppearanceOverride) ,\r";
        let head = format!(
            "Np\r{}{}%AI24_BeginSymbolList\r(b \\(2\\))\r(a)\r%AI24_EndSymbolList\r",
            block("a", dynamic),
            block("b \\(2\\)", "")
        );
        let all = blocks(head.as_bytes());
        let is: Vec<_> = all.iter().map(|b| (b.name.as_str(), b.dynamic)).collect();
        assert_eq!(is, [("a", true), ("b (2)", false)]);
        assert_eq!(names(head.as_bytes()), ["b (2)", "a"]);
        assert_eq!(all[0].all.end, all[1].all.start);
    }
}
