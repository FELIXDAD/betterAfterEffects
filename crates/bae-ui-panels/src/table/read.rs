//! The text of the tables (docs/spec/table-windows.md): a line for a part, what is in it further
//! to the right.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bae_ui::Icon;
use bae_ui::widgets::NumberKeys;

use super::{Drawing, Kind, Names, Number, Part, Picture, Place, Runs, Value, When, Window};

/// The pictures that are drawn in the tables, by their names.
pub type Drawings = HashMap<&'static str, Arc<Drawing>>;

/// A word of a line: `"in quotes"`, or not.
enum Word {
    Name(&'static str),
    Plain(&'static str),
    /// `key="with spaces"`.
    Pair(&'static str, &'static str),
}

#[derive(Clone)]
struct Line {
    at: usize,
    indent: usize,
    kind: &'static str,
    id: &'static str,
    names: Vec<&'static str>,
    /// `key=value`, and flags without a value.
    more: Vec<(&'static str, &'static str)>,
    range: Option<(f64, f64)>,
}

type Result<T> = std::result::Result<T, String>;

fn lines(text: &'static str) -> Result<Vec<Line>> {
    let mut lines = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if !matches!(line.trim_start().chars().next(), None | Some('#')) {
            lines.push(read_line(i + 1, line).map_err(|e| format!("{}: {e}", i + 1))?);
        }
    }
    Ok(lines)
}

/// Adds the drawings of a text to `out`; what is wrong, after the number of its line.
pub fn drawings(text: &'static str, out: &mut Drawings) -> Result<()> {
    for line in lines(text)?.iter().filter(|l| l.kind == "drawing") {
        let new = drawing(line, out).map_err(|e| format!("{}: {e}", line.at))?;
        if out.insert(line.id, Arc::new(new)).is_some() {
            return Err(format!("{}: there are two drawings `{}`", line.at, line.id));
        }
    }
    Ok(())
}

fn drawing(line: &Line, drawn: &Drawings) -> Result<Drawing> {
    let mut line = line.clone();
    let on = line.take("on").map(|name| picture(name, drawn));
    let on = on.transpose()?;
    let text = line.take("text").unwrap_or_default();
    line.done()?;
    let [drawn, filled] = match line.names[..] {
        [drawn] => [drawn, ""],
        [drawn, filled] => [drawn, filled],
        _ => return Err("a drawing has lines, and what is filled".into()),
    };
    Drawing::read(drawn, filled, on, text)
}

/// One that is drawn in the tables, or of the interface's.
fn picture(name: &str, drawn: &Drawings) -> Result<Picture> {
    match drawn.get(name) {
        Some(drawing) => Ok(Picture::Drawn(drawing.clone())),
        None => icon(name).map(Picture::Icon),
    }
}

/// One of the interface's.
fn icon(name: &str) -> Result<Icon> {
    let found = Icon::ALL.iter().find(|i| format!("{i:?}") == name);
    found.copied().ok_or(format!("there is no icon `{name}`"))
}

/// The windows of a text; what is wrong, after the number of its line.
pub fn windows(text: &'static str, drawn: &Drawings) -> Result<Vec<Window>> {
    let lines = lines(text)?;
    let mut rest = lines.as_slice();
    let mut out = Vec::new();
    while let Some((line, more)) = rest.split_first() {
        let inside = inside(line, more);
        if !["drawing", "keys"].contains(&line.kind) {
            let window = window(line, &more[..inside], drawn);
            out.push(window.map_err(|(n, e)| format!("{n}: {e}"))?);
        }
        rest = &more[inside..];
    }
    Ok(out)
}

/// `keys illustrator`: what the keys do in the numbers of all windows of the craft.
pub fn keys(text: &'static str) -> Result<Option<NumberKeys>> {
    let line = lines(text)?.into_iter().find(|l| l.kind == "keys");
    let Some(line) = line else { return Ok(None) };
    match line.id {
        "illustrator" => Ok(Some(NumberKeys::Illustrator)),
        other => Err(format!("{}: nobody has the keys of `{other}`", line.at)),
    }
}

/// How many of `more` are in `line`.
fn inside(line: &Line, more: &[Line]) -> usize {
    more.iter().take_while(|l| l.indent > line.indent).count()
}

fn words(line: &'static str) -> Result<Vec<Word>> {
    let mut out = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find('"').ok_or("a quote does not end")?;
            out.push(Word::Name(&quoted[..end]));
            rest = quoted[end + 1..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            if let Some((key, _)) = rest[..end].split_once("=\"") {
                let quoted = &rest[key.len() + 2..];
                let end = quoted.find('"').ok_or("a quote does not end")?;
                out.push(Word::Pair(key, &quoted[..end]));
                rest = quoted[end + 1..].trim_start();
                continue;
            }
            out.push(Word::Plain(&rest[..end]));
            rest = rest[end..].trim_start();
        }
    }
    Ok(out)
}

fn read_line(at: usize, text: &'static str) -> Result<Line> {
    let mut line = Line {
        at,
        indent: text.len() - text.trim_start().len(),
        kind: "",
        id: "",
        names: Vec::new(),
        more: Vec::new(),
        range: None,
    };
    for word in words(text)? {
        match word {
            Word::Name(name) => line.names.push(name),
            Word::Pair(key, value) => line.more.push((key, value)),
            Word::Plain(word) if line.kind.is_empty() => line.kind = word,
            Word::Plain(word) => match (word.split_once('='), word.split_once("..")) {
                (Some(pair), _) => line.more.push(pair),
                (None, Some((from, to))) => line.range = Some((end(from, -1.0)?, end(to, 1.0)?)),
                _ if line.id.is_empty() && line.names.is_empty() => line.id = word,
                _ => line.more.push((word, "")),
            },
        }
    }
    Ok(line)
}

/// `#A0A0A0`, or with the opacity after it `#A0A0A080`.
fn color(text: &str) -> Result<[f64; 4]> {
    let no = || format!("`{text}` is not a color, like #A0A0A0");
    let digits = text.strip_prefix('#').ok_or_else(no)?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(no());
    }
    let mut out = [1.0; 4];
    for (i, v) in out.iter_mut().enumerate().take(digits.len() / 2) {
        let one = u8::from_str_radix(&digits[2 * i..2 * i + 2], 16);
        *v = f64::from(one.map_err(|_| no())?) / 255.0;
    }
    Ok(out)
}

/// An end of a range: nothing is no end.
fn end(text: &str, side: f64) -> Result<f64> {
    match text {
        "" => Ok(side * f64::INFINITY),
        text => number(text),
    }
}

fn number(text: &str) -> Result<f64> {
    text.parse()
        .map_err(|_| format!("`{text}` is not a number"))
}

impl Line {
    fn take(&mut self, key: &str) -> Option<&'static str> {
        let at = self.more.iter().position(|(k, _)| *k == key)?;
        Some(self.more.remove(at).1)
    }

    fn flag(&mut self, key: &str) -> bool {
        self.take(key).is_some()
    }

    fn number(&mut self, key: &str) -> Result<Option<f64>> {
        self.take(key).map(number).transpose()
    }

    fn names(&self) -> Result<Names> {
        match self.names[..] {
            [] => Ok(Names::default()),
            [en, zh] => Ok(Names { en, zh }),
            // (A name that is the same in both: `X`, `pt`.)
            [en] => Ok(Names { en, zh: en }),
            _ => Err("more than two names".into()),
        }
    }

    /// Nothing is left that nobody has read.
    fn done(&self) -> Result<()> {
        match self.more.first() {
            Some((key, _)) => Err(format!("`{}` has no `{key}`", self.kind)),
            None => Ok(()),
        }
    }
}

type At<T> = std::result::Result<T, (usize, String)>;

fn window(line: &Line, inside: &[Line], drawn: &Drawings) -> At<Window> {
    let number = line.at;
    let at = |e: String| (number, e);
    let place = match line.kind {
        "panel" => Place::Panel,
        "dialog" => Place::Dialog,
        "bar" => Place::Bar,
        "menubar" => Place::Menus,
        other => return Err(at(format!("`{other}` is not a window"))),
    };
    let mut line = line.clone();
    let runs = line.take("runs");
    let preview = line.flag("preview");
    let done = line.flag("done");
    let wide = line.number("wide").map_err(at)?.unwrap_or(0.0) as f32;
    let cell = match place {
        Place::Panel => line.number("cell").map_err(at)?.unwrap_or(0.0) as f32,
        _ => 0.0,
    };
    let title = line.names().map_err(at)?;
    line.done().map_err(at)?;
    if line.id.is_empty() || title.is_empty() {
        return Err(at("a window has an id and a title".into()));
    }
    let window = Window {
        id: line.id,
        place,
        title,
        runs,
        preview,
        done,
        wide,
        cell,
        keys: Default::default(),
        parts: parts(inside, drawn)?,
    };
    let mut wrong = None;
    let mut ids = HashSet::new();
    window.each(&mut |part| {
        // (A line of a menu and a button can be the same.)
        if part.is.is_some() && !ids.insert(part.id) {
            wrong = Some(format!("there are two `{}`", part.id));
        }
        for when in part.when.into_iter().chain(part.shown) {
            wrong = wrong.take().or_else(|| never(&window, part, when));
        }
        if part.shown.is_some() && window.place == Place::Menus {
            wrong = Some(format!("`{}` is always in the menu bar", part.id));
        }
    });
    wrong.map_or(Ok(window), |e| Err(at(e)))
}

/// What is wrong with a condition: nothing is called so, or it is never that.
fn never(window: &Window, part: &Part, when: When) -> Option<String> {
    let Some(other) = window.part(when.id) else {
        let [part, id] = [part.id, when.id];
        return Some(format!("`{part}` waits for `{id}`, which is not there"));
    };
    let mut wanted = when.is.split('|').filter(|is| !is.is_empty());
    let mut options = other.parts.iter().filter(|p| p.kind == Kind::Option);
    // (Without any the craft gives them.)
    let known = options.next().is_some();
    let is_one = |is: &str| other.parts.iter().any(|p| p.id == is);
    let is = wanted.find(|is| known && !is_one(is))?;
    Some(format!("`{}` is never `{is}`", when.id))
}

/// `id`, `id:value|value`, either with `!` before it.
fn condition(text: &'static str) -> When {
    let (text, not) = match text.strip_prefix('!') {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (id, is) = text.split_once(':').unwrap_or((text, ""));
    When { id, is, not }
}

fn parts(lines: &[Line], drawn: &Drawings) -> At<Vec<Part>> {
    let mut rest = lines;
    let mut out: Vec<Part> = Vec::new();
    while let Some((line, more)) = rest.split_first() {
        let n = inside(line, more);
        let new = part(line, &more[..n], drawn)?;
        out.push(new);
        rest = &more[n..];
    }
    Ok(out)
}

fn part(line: &Line, inside: &[Line], drawn: &Drawings) -> At<Part> {
    let number = line.at;
    let at = |e: String| (number, e);
    let mut line = line.clone();
    if line.kind == "tab" {
        // (With a check before its name it is that check too.)
        line.id = line.take("check").unwrap_or_default();
    }
    let is = line.take("is");
    let kind = match line.kind {
        "row" => Kind::Row,
        "column" => Kind::Column,
        "group" => Kind::Group,
        "fold" => Kind::Fold(!line.flag("closed")),
        "tabs" => Kind::Tabs,
        "tab" => Kind::Tab,
        "menu" => Kind::Menu,
        "line" => Kind::Line,
        "space" => Kind::Space,
        "note" => Kind::Note,
        "check" => Kind::Check,
        "choice" => Kind::Choice,
        "radio" => Kind::Radio,
        "icons" => Kind::Icons,
        "toggle" => Kind::Toggle,
        "button" => Kind::Button,
        "color" => Kind::Color,
        "text" => Kind::Text,
        "item" => Kind::Item,
        "slot" => Kind::Slot,
        "tool" => Kind::Tool,
        "-" => Kind::Option,
        "list" => Kind::List(line.number("high").map_err(at)?.unwrap_or(0.0) as f32),
        "own" => Kind::Own(line.number("high").map_err(at)?.unwrap_or(0.0) as f32),
        "number" => {
            let (from, to) = line.range.take().unwrap_or((-1e9, 1e9));
            let decimals = line.number("decimals").map_err(at)?.unwrap_or(0.0) as u8;
            let by = line.number("by").map_err(at)?;
            Kind::Number(Number {
                from,
                to,
                decimals,
                by: by.unwrap_or(1.0),
                unit: line.take("in").unwrap_or_default(),
                slider: line.flag("slider"),
                live: line.flag("live"),
                turn: line.number("tab").map_err(at)?.unwrap_or(0.0) as u8,
            })
        }
        other => return Err(at(format!("there is no `{other}`"))),
    };
    let [when, shown] = ["when", "shown"].map(|key| line.take(key).map(condition));
    let icon = line.take("icon").map(|name| picture(name, drawn));
    let icon = icon.transpose().map_err(at)?;
    let sorted = kind == Kind::Menu && line.flag("sorted");
    let wide = line.number("wide").map_err(at)?.unwrap_or(0.0) as f32;
    let deep = line.number("deep").map_err(at)?.unwrap_or(0.0) as f32;
    let runs = match kind {
        Kind::Item | Kind::Tool | Kind::Button => Runs {
            opens: line.take("opens"),
            action: line.take("runs"),
            key: line.take("key"),
            on: line.take("on"),
        },
        _ => Runs::default(),
    };
    let bare = line.flag("bare");
    let down = matches!(kind, Kind::Radio | Kind::Icons) && line.flag("down");
    let ends = kind == Kind::Button && line.flag("ends");
    let name = line.names().map_err(at)?;
    line.done().map_err(at)?;
    if line.range.is_some() {
        return Err(at(format!("`{}` has no range", line.kind)));
    }
    let parts = parts(inside, drawn)?;
    let is = match kind {
        Kind::Tab if !line.id.is_empty() => value(Kind::Check, is, &parts),
        _ => value(kind, is, &parts),
    };
    let is = is.map_err(at)?;
    let needs_id = !matches!(
        kind,
        Kind::Row
            | Kind::Column
            | Kind::Group
            | Kind::Fold(_)
            | Kind::Tab
            | Kind::Slot
            | Kind::Line
            | Kind::Space
            | Kind::Note
    );
    // (The menu of the panel itself has none, one in it has a name.)
    if needs_id && line.id.is_empty() && kind != Kind::Menu {
        return Err(at(format!("`{}` needs an id", line.kind)));
    }
    if (kind == Kind::Slot) != parts.iter().any(|p| p.kind == Kind::Tool) {
        return Err(at("tools are in a slot, and nothing else is".into()));
    }
    let options = parts.iter().any(|p| p.kind == Kind::Option);
    let chooses = matches!(
        kind,
        Kind::Choice | Kind::Radio | Kind::Icons | Kind::Number(_) | Kind::List(_)
    );
    if options && !chooses {
        return Err(at(format!("`{}` has nothing to choose", line.kind)));
    }
    Ok(Part {
        kind,
        id: line.id,
        name,
        bare,
        down,
        ends,
        sorted,
        when,
        shown,
        is,
        icon,
        wide,
        deep,
        runs,
        parts,
    })
}

/// What a control is at first: as the table says it, or 0, off, the first choice, black.
fn value(kind: Kind, is: Option<&str>, options: &[Part]) -> Result<Option<Value>> {
    Ok(Some(match kind {
        Kind::Number(n) => {
            let v = is
                .map(number)
                .transpose()?
                .unwrap_or(0.0f64.clamp(n.from, n.to));
            if v < n.from || v > n.to {
                return Err(format!("{v} is out of its range"));
            }
            Value::Number(v)
        }
        Kind::Check | Kind::Toggle => Value::On(match is {
            None | Some("off") => false,
            Some("on") => true,
            Some(other) => return Err(format!("`{other}` is not on or off")),
        }),
        Kind::Choice | Kind::Radio | Kind::Icons => {
            let mut ids = options.iter().filter(|p| p.kind == Kind::Option);
            let first = match is {
                Some(is) if options.is_empty() || ids.any(|p| p.id == is) => is,
                Some(is) => return Err(format!("`{is}` is none of its choices")),
                None => ids.next().map_or("", |p| p.id),
            };
            Value::Text(first.to_owned())
        }
        Kind::Text => Value::Text(is.unwrap_or_default().to_owned()),
        Kind::Color => Value::Color(is.map_or(Ok([0.0, 0.0, 0.0, 1.0]), color)?),
        _ if is.is_some() => return Err("it has no value".into()),
        _ => return Ok(None),
    }))
}
