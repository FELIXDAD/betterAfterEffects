//! Edit ▸ Find and Replace, Type ▸ Find/Replace Font and Smart Punctuation: what is found is seen
//! on the canvas while the dialog is open, and is selected in its text when it is done.
// Covers in part: `ai:menu/Find and Replace`: no list of special characters, single places in locked texts are not replaced, not compared with Illustrator yet
// Covers in part: `ai:menu/Find Next`: not compared with Illustrator yet
// Covers in part: `ai:menu/Adobe Illustrator Find Font Menu Item`: the list is not saved, no previews of the fonts, fonts in symbols are not listed, not compared with Illustrator yet
// Covers in part: `ai:menu/Adobe Illustrator Smart Punctuation Menu Item`: of whole texts, only how many places is said, not compared with Illustrator yet

use std::ops::Range;
use std::sync::Arc;

use bae_draw::find::{Marks, Wanted, document, marks, matches, styles, texts, with_font};
use bae_draw::pick;
use bae_model::{PrimPath, Stage, TextDocument};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::fonts::{self, Catalog};
use bae_ui_panels::table::{Listed, Part, Row, Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::i18n::tr;
use crate::state::{self, DrawState};
use crate::tools::Tool;

const TEXT: &str = "ai.find_replace";
const FONT: &str = "ai.find_font";
const MARKS: &str = "ai.smart_punctuation";
/// What OK of that runs.
const SMART: &str = "art.smart_punctuation";
pub const NEXT: &str = "draw.find_next";

/// Letters of a text.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub art: PrimPath,
    pub range: Range<usize>,
}

/// What is looked for, and how far that is.
#[derive(Clone, Default)]
pub struct Finding {
    wanted: Wanted,
    backwards: bool,
    hidden: bool,
    locked: bool,
    /// The last one. It is seen on the canvas.
    pub found: Option<Found>,
    /// It is to be selected in its text, as if it was typed there.
    pub enters: bool,
    /// The fonts of a drawing, and which one at which revision.
    used: Option<(u64, PrimPath, Arc<Vec<String>>)>,
    /// All faces there are: of which family, which.
    faces: Option<(Arc<Catalog>, bool, Arc<Vec<[usize; 2]>>)>,
}

impl std::fmt::Debug for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = (&self.wanted, &self.found);
        f.debug_tuple("Finding").field(&shown).finish()
    }
}

/// The next place in `all` of what `places` says there is in a text, after `from` or before it;
/// from the other end on where there is none.
fn next(
    stage: &Stage,
    all: &[PrimPath],
    places: &dyn Fn(&TextDocument) -> Vec<Range<usize>>,
    from: Option<&Found>,
    backwards: bool,
) -> Option<Found> {
    let mut found: Vec<(usize, Range<usize>)> = Vec::new();
    for (i, art) in all.iter().enumerate() {
        let places = document(stage, art).map_or(Vec::new(), |text| places(&text));
        found.extend(places.into_iter().map(|range| (i, range)));
    }
    let from = from.and_then(|f| Some((all.iter().position(|t| *t == f.art)?, &f.range)));
    let other_end = match backwards {
        true => found.last(),
        false => found.first(),
    };
    let next = from.and_then(|(at, range)| match backwards {
        true => (found.iter().rev()).find(|(i, r)| (*i, r.end) <= (at, range.start)),
        false => (found.iter()).find(|(i, r)| (*i, r.start) >= (at, range.end)),
    });
    let (i, range) = next.or(other_end)?;
    Some(Found {
        art: all[*i].clone(),
        range: range.clone(),
    })
}

/// Shows what was found, or says that nothing was.
fn show(cx: &mut PanelContext<'_>, state: &mut DrawState, found: Option<Found>) {
    let Some(found) = found else {
        state.finding.found = None;
        return cx.notice(tr("Nothing was found"));
    };
    if !pick::is_locked(cx.stage, &found.art) {
        state.select(vec![found.art.clone()]);
    }
    state.go_to = Some(found.art.clone());
    state.finding.found = Some(found);
}

/// The next place of the letters that are looked for.
fn find(cx: &mut PanelContext<'_>, state: &mut DrawState) {
    if state.finding.wanted.find.is_empty() {
        return;
    }
    let Some(within) = state.within(cx.stage) else {
        return;
    };
    let f = &state.finding;
    let all = texts(cx.stage, &within, f.hidden, f.locked);
    let places = |text: &TextDocument| matches(&text.text, &f.wanted);
    let found = next(cx.stage, &all, &places, f.found.as_ref(), f.backwards);
    show(cx, state, found);
}

/// Puts `new` where the last one is. `false`: there is none, or somebody typed there meanwhile.
fn replace(cx: &mut PanelContext<'_>, state: &mut DrawState, new: &str) -> bool {
    let f = &mut state.finding;
    let Some(found) = &mut f.found else {
        return false;
    };
    let text = document(cx.stage, &found.art);
    let Some(text) = text.filter(|t| matches(&t.text, &f.wanted).contains(&found.range)) else {
        return false;
    };
    let edit = bae_model::TextReplacement {
        range: found.range.clone(),
        text: new.to_owned(),
    };
    let edits = vec![edit];
    let now = bae_draw::find::with(&text, &edits).text;
    let params = json!({"art": found.art, "text": now, "edits": edits});
    cx.invoke_with("art.set_text", params);
    // (What it says now is not looked at again.)
    found.range.end = found.range.start + new.chars().count();
    true
}

/// After [`replace`], which the project does not know yet: the next one is looked for in what it
/// is now, and is where it will be.
fn find_after(cx: &mut PanelContext<'_>, state: &mut DrawState, was: &Found) {
    let now = state.finding.found.replace(was.clone());
    let by = now.map_or(0, |n| n.range.end as isize - was.range.end as isize);
    find(cx, state);
    let Some(found) = &mut state.finding.found else {
        return;
    };
    if *found == *was {
        // (It was the only one.)
        state.finding.found = None;
    } else if found.art == was.art && found.range.start >= was.range.end {
        let moved = |at: usize| at.saturating_add_signed(by);
        found.range = moved(found.range.start)..moved(found.range.end);
    }
}

fn said<'v>(values: &'v Values, id: &str) -> &'v str {
    match values.get(id) {
        Some(Shown::Text(text)) => text,
        _ => "",
    }
}

fn is_on(values: &Values, id: &str) -> bool {
    values.get(id) == Some(&Shown::On(true))
}

/// What the dialog has is what is looked for.
fn read(finding: &mut Finding, values: &Values) {
    finding.wanted = Wanted {
        find: said(values, "find").to_owned(),
        case: is_on(values, "case"),
        whole: is_on(values, "whole"),
    };
    finding.backwards = is_on(values, "backwards");
    finding.hidden = is_on(values, "hidden");
    finding.locked = is_on(values, "locked");
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if ![TEXT, FONT, MARKS].contains(&window.id) {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let state = &mut *state;
    state.finding.found = None;
    if let Some(typed) = &state.typed {
        // From the caret on. (With another tool what was typed is done, and in the project.)
        let start = typed.range.as_ref().map_or(typed.caret, |r| r.start);
        let art = state.selection(cx.stage).first().cloned();
        let range = start..start;
        state.finding.found = art.map(|art| Found { art, range });
        state.tool = Tool::Selection;
    }
    if window.id == TEXT {
        for id in ["find", "replace"] {
            values.entry(id).or_insert(Shown::Text(String::new()));
        }
    }
    if window.id == FONT {
        let used = used(cx.stage, state);
        if let Some(first) = used.first() {
            let now = said(values, "document_fonts");
            if !used.iter().any(|f| f == now) {
                values.insert("document_fonts", Shown::Text(first.clone()));
            }
        }
        if state.recent_fonts.is_empty() && said(values, "from") == "recent" {
            values.insert("from", Shown::Text("document".into()));
        }
    }
}

const BUTTONS: &[&str] = &[
    "find_next",
    "replace_one",
    "replace_find",
    "replace_all",
    "find_font",
    "change_font",
    "change_all_fonts",
];
const LISTS: &[&str] = &["document_fonts", "fonts"];

/// The buttons and lists these dialogs have.
pub fn takes(control: &str) -> bool {
    BUTTONS.contains(&control) || LISTS.contains(&control)
}

/// What nobody made yet.
pub fn is_missing(window: &str, control: &str) -> bool {
    window == FONT && control == "save_list"
}

pub fn press(cx: &mut PanelContext<'_>, button: &str, values: &Values) {
    if !BUTTONS.contains(&button) {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let state = &mut *state;
    if button.contains("font") {
        return press_font(cx, state, button, values);
    }
    read(&mut state.finding, values);
    if state.finding.wanted.find.is_empty() {
        return;
    }
    let new = said(values, "replace");
    match button {
        "replace_one" | "replace_find" => {
            let was = state.finding.found.clone();
            match was.filter(|_| replace(cx, state, new)) {
                Some(was) if button == "replace_find" => find_after(cx, state, &was),
                Some(_) => {}
                None => find(cx, state),
            }
        }
        "replace_all" => {
            let Some(within) = state.within(cx.stage) else {
                return;
            };
            let f = &mut state.finding;
            let all = texts(cx.stage, &within, f.hidden, f.locked);
            let of = |art| document(cx.stage, art).map(|t| matches(&t.text, &f.wanted).len());
            let count: usize = all.iter().filter_map(of).sum();
            f.found = None;
            if count == 0 {
                return cx.notice(tr("Nothing was found"));
            }
            let params = json!({
                "within": within,
                "find": f.wanted.find,
                "replace": new,
                "case": f.wanted.case,
                "whole": f.wanted.whole,
                "hidden": f.hidden,
                "locked": f.locked,
            });
            cx.invoke_with("art.replace_text", params);
            cx.notice(tr("Replaced in {} places").replace("{}", &count.to_string()));
        }
        _ => find(cx, state),
    }
}

/// The dialog is done: what was found is selected in its text.
pub fn closed(cx: &mut PanelContext<'_>, window: &Window, values: &Values) {
    if ![TEXT, FONT].contains(&window.id) {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    if window.id == TEXT {
        read(&mut state.finding, values);
    }
    let finding = &mut state.finding;
    let is_free = |f: &Found| !pick::is_locked(cx.stage, &f.art) && !f.range.is_empty();
    finding.found = finding.found.take().filter(is_free);
    finding.enters = finding.found.is_some();
}

/// Edit ▸ Find Next, with what the dialog had last.
pub fn act(action: &str, cx: &mut PanelContext<'_>) -> bool {
    if action != NEXT {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let state = &mut *state;
    if let Some(typed) = &state.typed {
        let range = typed.range.clone().unwrap_or(typed.caret..typed.caret);
        let art = state.now().1.first().cloned();
        state.finding.found = art.map(|art| Found { art, range });
    }
    find(cx, state);
    state.finding.enters = state.finding.found.is_some();
    true
}

/// Whether anything was looked for.
pub fn can_go_on(state: &DrawState) -> bool {
    !state.finding.wanted.find.is_empty()
}

// ---- fonts ------------------------------------------------------------------------------------

/// The fonts of the texts, by their names.
fn used(stage: &Stage, state: &mut DrawState) -> Arc<Vec<String>> {
    let Some(within) = state.within(stage) else {
        return Arc::default();
    };
    let revision = stage.revision();
    if let Some((at, of, fonts)) = &state.finding.used
        && (*at, of) == (revision, &within)
    {
        return fonts.clone();
    }
    let mut out: Vec<String> = Vec::new();
    for art in texts(stage, &within, true, true) {
        let Some(text) = document(stage, &art) else {
            continue;
        };
        for (_, style) in styles(&text) {
            if !out.contains(&style.font) {
                out.push(style.font.clone());
            }
        }
    }
    out.sort_by_key(|f| f.to_lowercase());
    let out = Arc::new(out);
    state.finding.used = Some((revision, within, out.clone()));
    out
}

/// Every face of `families`, or of all.
fn faces(catalog: &Catalog, families: Option<&[String]>) -> Vec<[usize; 2]> {
    let of = |i: usize| (0..catalog.families[i].faces().len()).map(move |j| [i, j]);
    match families {
        Some(names) => {
            let known = names.iter().filter_map(|name| catalog.lookup(name));
            known.flat_map(|(i, _)| of(i)).collect()
        }
        None => (0..catalog.families.len()).flat_map(of).collect(),
    }
}

/// The fonts one is replaced with.
enum Choice {
    Names(Arc<Vec<String>>),
    Faces(Arc<Catalog>, Arc<Vec<[usize; 2]>>),
}

fn choice(cx: &PanelContext<'_>, values: &Values) -> Option<Choice> {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let from = said(values, "from");
    if from == "document" {
        return Some(Choice::Names(used(cx.stage, &mut state)));
    }
    let catalog = fonts::catalog()?;
    if from == "recent" {
        let some = faces(&catalog, Some(&state.recent_fonts));
        return Some(Choice::Faces(catalog, Arc::new(some)));
    }
    let indexed = catalog.indexed();
    let known = state.finding.faces.as_ref();
    let known = known.filter(|(of, was, _)| Arc::ptr_eq(of, &catalog) && *was == indexed);
    let all = match known {
        Some((.., all)) => all.clone(),
        None => {
            let all = Arc::new(faces(&catalog, None));
            state.finding.faces = Some((catalog.clone(), indexed, all.clone()));
            all
        }
    };
    Some(Choice::Faces(catalog, all))
}

/// A font as it is called here; in brackets where the computer does not have it.
fn label(name: &str) -> String {
    let Some(catalog) = fonts::catalog() else {
        return name.to_owned();
    };
    match catalog.lookup(name) {
        Some((family, face)) => {
            let family = catalog.families[family].shown(false);
            let style = face.map(|face| fonts::shown_style(face, name));
            format!("{family} {}", style.unwrap_or_default())
        }
        None => fonts::missing_label(true, true, name).unwrap_or_default(),
    }
}

pub fn rows(cx: &PanelContext<'_>, list: &Part, values: &Values) -> usize {
    match list.id {
        "document_fonts" => used(cx.stage, &mut state::of(cx.resources).lock()).len(),
        "fonts" => match choice(cx, values) {
            Some(Choice::Names(all)) => all.len(),
            Some(Choice::Faces(_, all)) => all.len(),
            None => 0,
        },
        _ => 0,
    }
}

pub fn row(cx: &PanelContext<'_>, list: &Part, i: usize, values: &Values) -> Row {
    let from = match list.id {
        "document_fonts" => {
            let used = used(cx.stage, &mut state::of(cx.resources).lock());
            Some(Choice::Names(used))
        }
        _ => choice(cx, values),
    };
    let (id, name) = match from {
        Some(Choice::Names(all)) => match all.get(i) {
            Some(font) => (font.clone(), label(font)),
            None => return Row::default(),
        },
        Some(Choice::Faces(catalog, all)) => {
            let Some([family, face]) = all.get(i).copied() else {
                return Row::default();
            };
            let family = &catalog.families[family];
            let Some(face) = family.faces().get(face) else {
                return Row::default();
            };
            let name = format!("{} {}", family.shown(false), fonts::style_name(face));
            (face.postscript_name.clone(), name)
        }
        None => return Row::default(),
    };
    Row {
        selected: said(values, list.id) == id,
        cells: vec![name.into()],
        id,
        ..Row::default()
    }
}

pub fn listed(list: &Part, did: Listed, values: &mut Values) {
    if !LISTS.contains(&list.id) {
        return;
    }
    if let Listed::Select(rows) = did
        && let Some(last) = rows.last()
    {
        values.insert(list.id, Shown::Text(last.clone()));
    }
}

fn press_font(cx: &mut PanelContext<'_>, state: &mut DrawState, button: &str, values: &Values) {
    let [was, new] = ["document_fonts", "fonts"].map(|list| said(values, list));
    let Some(within) = state.within(cx.stage).filter(|_| !was.is_empty()) else {
        return;
    };
    let all = texts(cx.stage, &within, false, false);
    let places = |text: &TextDocument| with_font(text, was);
    if button != "find_font" && new.is_empty() {
        return cx.notice(tr("Choose the font it is replaced with"));
    }
    if button == "change_all_fonts" {
        let has = |art: &PrimPath| {
            document(cx.stage, art).is_some_and(|t| t.style.font == was || !places(&t).is_empty())
        };
        let some: Vec<_> = all.iter().filter(|art| has(art)).collect();
        state.finding.found = None;
        if some.is_empty() {
            return cx.notice(tr("Only hidden or locked texts have this font"));
        }
        let params = json!({"objects": some, "from": was, "to": new});
        cx.invoke_with("art.replace_font", params);
        return used_now(state, new);
    }
    let found = state.finding.found.clone();
    if button == "change_font" {
        // The one that is seen, if it is still so.
        let is = |f: &Found| {
            document(cx.stage, &f.art).is_some_and(|text| places(&text).contains(&f.range))
        };
        if let Some(f) = found.as_ref().filter(|f| is(f)) {
            let params = json!({"objects": [f.art], "range": f.range, "style": {"font": new}});
            cx.invoke_with("art.set_text_style", params);
            used_now(state, new);
            let next = next(cx.stage, &all, &places, Some(f), false);
            state.finding.found = None;
            if let Some(next) = next.filter(|n| n != f) {
                show(cx, state, Some(next));
            }
            return;
        }
    }
    let found = next(cx.stage, &all, &places, found.as_ref(), false);
    show(cx, state, found);
}

/// It is among the fonts that were used last.
fn used_now(state: &mut DrawState, font: &str) {
    let catalog = fonts::catalog();
    let family = catalog.and_then(|c| Some(c.families[c.lookup(font)?.0].name.clone()));
    if let Some(family) = family {
        crate::type_panels::used_now(&mut state.recent_fonts, family);
    }
}

// ---- marks ------------------------------------------------------------------------------------

/// The texts Smart Punctuation is for.
fn asked(cx: &PanelContext<'_>, state: &mut DrawState, all: bool) -> Vec<PrimPath> {
    let within: Vec<PrimPath> = match all {
        true => state.within(cx.stage).into_iter().collect(),
        false => state.selection(cx.stage),
    };
    let of = |root: &PrimPath| texts(cx.stage, root, false, false);
    within.iter().flat_map(of).collect()
}

/// What OK runs. `None`: it is another command, or there is no text.
pub fn runs(cx: &PanelContext<'_>, v: &Map<String, Json>) -> Option<Invocation> {
    let all = v.get("where").and_then(Json::as_str) == Some("document");
    let shared = state::of(cx.resources);
    let texts = asked(cx, &mut shared.lock(), all);
    if texts.is_empty() {
        return None;
    }
    let mut params = Json::Object(v.clone());
    params["objects"] = json!(texts);
    Some(Invocation::with_params(SMART, params))
}

pub fn is_smart(command: &str) -> bool {
    command == SMART
}

/// Says how many places OK changed, if that is wanted.
pub fn ran(cx: &mut PanelContext<'_>, does: &Invocation) {
    if does.id != SMART || does.params.get("report") != Some(&Json::Bool(true)) {
        return;
    }
    let wanted: Marks = serde_json::from_value(does.params.clone()).unwrap_or_default();
    let objects = does.params.get("objects").cloned().unwrap_or_default();
    let objects: Vec<PrimPath> = serde_json::from_value(objects).unwrap_or_default();
    let of = |art| document(cx.stage, art).map(|t| marks(&t.text, wanted).len());
    let count: usize = objects.iter().filter_map(of).sum();
    cx.notice(tr("Replaced in {} places").replace("{}", &count.to_string()));
}

pub const ZH: &[(&str, &str)] = &[
    ("Nothing was found", "没有找到"),
    ("Replaced in {} places", "已替换 {} 处"),
    (
        "Choose the font it is replaced with",
        "请选择替换成哪种字体",
    ),
    (
        "Only hidden or locked texts have this font",
        "只有隐藏或锁定的文字用了这种字体",
    ),
    ("Find and Replace", "查找和替换"),
    ("Replace Font", "替换字体"),
    ("Smart Punctuation", "智能标点"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;
    use bae_draw::{NewArt, NewKind};

    fn desk(all: &[(&str, &str)]) -> Desk {
        let one = |(text, font): &(&str, &str)| NewArt {
            kind: NewKind::Text {
                at: [10.0, 50.0],
                source: Box::new(TextDocument::new(*text, *font, 12.0)),
                along: None,
            },
            name: None,
            set: [].into(),
            mask: None,
            effects: Vec::new(),
        };
        Desk::new(all.iter().map(one).collect())
    }

    fn says(desk: &Desk) -> String {
        let of = |art| document(&desk.stage, art).unwrap().text;
        desk.objects.iter().map(of).collect::<Vec<_>>().join("|")
    }

    /// Which text, and what of it.
    fn at(desk: &Desk) -> Option<(usize, Range<usize>)> {
        let found = desk.state.lock().finding.found.clone()?;
        let text = desk.objects.iter().position(|o| *o == found.art);
        Some((text.unwrap(), found.range))
    }

    fn values(all: &[(&'static str, &str)]) -> Values {
        let of = |(id, text): &(&'static str, &str)| {
            let value = match *text {
                "on" => Shown::On(true),
                text => Shown::Text(text.into()),
            };
            (*id, value)
        };
        all.iter().map(of).collect()
    }

    #[test]
    fn letters_are_found_one_after_the_other_and_replaced() {
        let mut desk = desk(&[
            ("red, red", "ArialMT"),
            ("no", "ArialMT"),
            ("Red", "ArialMT"),
        ]);
        let mut has = values(&[("find", "red"), ("replace", "orange")]);
        let go = |desk: &mut Desk, button: &str, has: &Values| {
            desk.go(|cx| press(cx, button, has));
            at(desk)
        };
        assert_eq!(go(&mut desk, "find_next", &has), Some((0, 0..3)));
        assert_eq!(desk.state.lock().go_to, Some(desk.objects[0].clone()));
        assert_eq!(go(&mut desk, "find_next", &has), Some((0, 5..8)));
        assert_eq!(go(&mut desk, "find_next", &has), Some((2, 0..3)));
        // From the beginning again.
        assert_eq!(go(&mut desk, "find_next", &has), Some((0, 0..3)));
        // What comes next is where it will be.
        assert_eq!(go(&mut desk, "replace_find", &has), Some((0, 8..11)));
        assert_eq!(says(&desk), "orange, red|no|Red");
        assert_eq!(go(&mut desk, "replace_one", &has), Some((0, 8..14)));
        assert_eq!(says(&desk), "orange, orange|no|Red");
        has.insert("backwards", Shown::On(true));
        assert_eq!(go(&mut desk, "find_next", &has), Some((2, 0..3)));
        assert_eq!(go(&mut desk, "replace_find", &has), None, "it was the last");
        assert_eq!(says(&desk), "orange, orange|no|orange");
        // What it is replaced with has it too: each once.
        let all = values(&[("find", "orange"), ("replace", "orange red")]);
        assert_eq!(go(&mut desk, "replace_all", &all), None);
        assert_eq!(says(&desk), "orange red, orange red|no|orange red");
        desk.undo();
        assert_eq!(says(&desk), "orange, orange|no|orange");
        assert_eq!(go(&mut desk, "find_next", &has), None);
    }

    #[test]
    fn what_was_found_is_selected_when_the_dialog_is_done() {
        let mut desk = desk(&[("one two", "ArialMT")]);
        let window = crate::windows::tables().get(TEXT).unwrap();
        let mut has = Values::new();
        desk.go(|cx| opens(cx, window, &mut has));
        assert_eq!(said(&has, "find"), "");
        desk.go(|cx| closed(cx, window, &has));
        assert!(!desk.state.lock().finding.enters);
        has.insert("find", Shown::Text("two".into()));
        desk.go(|cx| press(cx, "find_next", &has));
        desk.go(|cx| closed(cx, window, &has));
        assert!(desk.state.lock().finding.enters);
        assert_eq!(at(&desk), Some((0, 4..7)));
        // The menu goes on with it.
        assert!(can_go_on(&desk.state.lock()));
        desk.state.lock().finding.found = None;
        assert!(desk.go(|cx| act(NEXT, cx)));
        assert_eq!(at(&desk), Some((0, 4..7)));
    }

    #[test]
    fn a_font_is_found_and_replaced() {
        let mut desk = desk(&[("a", "Courier"), ("b", "ArialMT"), ("c", "Courier")]);
        let window = crate::windows::tables().get(FONT).unwrap();
        let mut has = values(&[("from", "recent")]);
        desk.go(|cx| opens(cx, window, &mut has));
        // (None was used yet.)
        assert_eq!(said(&has, "from"), "document");
        assert_eq!(said(&has, "document_fonts"), "ArialMT");
        let list = |id: &str| window.part(id).unwrap();
        let fonts = |desk: &mut Desk, has: &Values| {
            desk.go(|cx| {
                let all = 0..rows(cx, list("document_fonts"), has);
                all.map(|i| row(cx, list("document_fonts"), i, has).id)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(fonts(&mut desk, &has), ["ArialMT", "Courier"]);
        let choose = |has: &mut Values, id: &str, font: &str| {
            listed(list(id), Listed::Select(vec![font.into()]), has);
        };
        choose(&mut has, "document_fonts", "Courier");
        choose(&mut has, "fonts", "ArialMT");
        desk.go(|cx| press(cx, "find_font", &has));
        assert_eq!(at(&desk), Some((0, 0..1)));
        desk.go(|cx| press(cx, "change_font", &has));
        assert_eq!(at(&desk), Some((2, 0..1)));
        desk.undo();
        desk.go(|cx| press(cx, "change_all_fonts", &has));
        assert_eq!(fonts(&mut desk, &has), ["ArialMT"]);
        desk.undo();
        assert_eq!(fonts(&mut desk, &has), ["ArialMT", "Courier"]);
    }

    #[test]
    fn marks_are_changed_in_what_is_selected_or_in_all() {
        let mut desk = desk(&[("\"a\"", "ArialMT"), ("b...", "ArialMT")]);
        let run = |desk: &mut Desk, place: &str| {
            let v = json!({"where": place, "quotes": true, "ellipses": true, "report": true});
            desk.go(|cx| {
                let does = runs(cx, v.as_object().unwrap());
                if let Some(does) = &does {
                    ran(cx, does);
                    cx.invoke_with(&does.id, does.params.clone());
                }
                does.is_some()
            })
        };
        assert!(!run(&mut desk, "selection"), "nothing is selected");
        let first = desk.objects[0].clone();
        desk.state.lock().select(vec![first]);
        assert!(run(&mut desk, "selection"));
        assert_eq!(says(&desk), "“a”|b...");
        assert!(run(&mut desk, "document"));
        assert_eq!(says(&desk), "“a”|b…");
    }
}
