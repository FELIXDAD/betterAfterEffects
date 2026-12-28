//! The Character and Paragraph panels: of the text that is being typed, of the texts that are
//! selected, else of what is typed next.
// Covers in part: `ai:panel/internal palettes posing as plug-in menus-character`, `ai:menu/internal palettes posing as plug-in menus-character`: no rotation, aki, underline, language, anti-aliasing and glyph snapping, not compared with Illustrator in a window yet
// Covers in part: `ai:panel/internal palettes posing as plug-in menus-paragraph`, `ai:menu/internal palettes posing as plug-in menus-paragraph`: no lists, kinsoku, mojikumi and hyphens, not compared with Illustrator in a window yet

use std::ops::Range;

use bae_draw::query;
use bae_model::{
    AutoKern, BaselineOption, PREVIEW, ParagraphStyle, PrimPath, Stage, TextDocument, TextStyle,
    Value,
};
use bae_ui::action::ids::REVERT_PREVIEW;
use bae_ui::{Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::fonts;
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::Ui;
use serde_json::{Value as Json, json};

use crate::state::{self, DrawState, SharedDraw};

pub const CHARACTER: &str = "ai.character";
pub const PARAGRAPH: &str = "ai.paragraph";

/// Leading that goes by the size of the letters.
const AUTO_LEADING: f64 = 1.2;

pub struct TypeSide {
    state: SharedDraw,
    /// It is the Paragraph panel.
    paragraph: bool,
    seen: Seen,
    /// The command that is being shown while a number is dragged.
    shown: Option<Json>,
}

/// The styles of what the panels are about.
#[derive(Default)]
struct Seen {
    at: Option<(u64, Vec<PrimPath>)>,
    /// The texts; none: it is about what is typed next, or what is being typed.
    texts: Vec<PrimPath>,
    characters: Vec<TextStyle>,
    paragraphs: Vec<ParagraphStyle>,
}

impl Seen {
    fn add(&mut self, doc: &TextDocument, range: &Range<usize>) {
        let runs = doc.runs.iter().map(|r| r.start);
        let starts = std::iter::once(range.start).chain(runs.filter(|s| range.contains(s)));
        for start in starts {
            let style = doc.style_at(start);
            if !self.characters.contains(style) {
                self.characters.push(style.clone());
            }
        }
        let runs = doc.paragraphs.iter().map(|r| r.start);
        let starts = std::iter::once(range.start).chain(runs.filter(|s| range.contains(s)));
        for start in starts {
            let style = doc.paragraph_at(start);
            if !self.paragraphs.contains(style) {
                self.paragraphs.push(style.clone());
            }
        }
    }
}

/// The texts in `art`, or it itself.
pub fn texts(stage: &Stage, art: &PrimPath, out: &mut Vec<PrimPath>) {
    let is_text = |v: &bae_model::PrimView<'_>| {
        matches!(v.value("text:source"), Some(Value::TextDocument(_)))
    };
    if stage.prim(art).as_ref().is_some_and(is_text) {
        return out.push(art.clone());
    }
    for inside in query::artwork(stage, art) {
        texts(stage, &inside, out);
    }
}

/// `family` is the first of those that were used last.
pub fn used_now(state: &mut DrawState, family: String) {
    let most = state.prefs.recent_fonts;
    let recent = &mut state.recent_fonts;
    recent.retain(|f| *f != family);
    recent.insert(0, family);
    recent.truncate(most);
}

/// Gives the texts that are selected another style, or what is typed, or what is typed next.
pub fn restyle(cx: &mut PanelContext<'_>, state: &mut DrawState, change: Json, paragraph: bool) {
    if state.typed.is_some() {
        return state.restyle.push((change, paragraph));
    }
    let mut all = Vec::new();
    for art in &state.selection(cx.stage) {
        texts(cx.stage, art, &mut all);
    }
    if !all.is_empty() {
        let params = json!({"objects": all, "style": change});
        return cx.invoke_with("art.set_text_style", params);
    }
    if let Ok(change) = serde_json::from_value::<bae_text::TextStyleChange>(change) {
        change.apply(&mut state.text_style, 0..usize::MAX);
    }
}

fn number(value: f64) -> Shown {
    Shown::Number(value)
}

/// What a control shows of a character's style.
fn of_character(id: &str, s: &TextStyle) -> Option<Shown> {
    Some(match id {
        "size" => number(s.font_size),
        "leading" => number(s.leading.unwrap_or(s.font_size * AUTO_LEADING)),
        "kerning" => Shown::Text(match s.auto_kern {
            AutoKern::Metrics => "auto".into(),
            AutoKern::Optical => "optical".into(),
            AutoKern::None => format!("{}", s.kerning),
        }),
        "tracking" => number(s.tracking),
        "scale_v" => number(s.vertical_scale),
        "scale_h" => number(s.horizontal_scale),
        "tsume" => number(s.tsume),
        "baseline" => number(s.baseline_shift),
        "all_caps" => Shown::On(s.all_caps),
        "small_caps" => Shown::On(s.small_caps),
        "superscript" => Shown::On(s.baseline_option == BaselineOption::Superscript),
        "subscript" => Shown::On(s.baseline_option == BaselineOption::Subscript),
        "no_break" => Shown::On(s.no_break),
        "style" => Shown::Text(s.font.clone()),
        "reset" => Shown::On(false),
        _ => return None,
    })
}

/// The alignments: the table's names, the document's.
const ALIGN: &[(&str, &str)] = &[
    ("left", "left"),
    ("center", "center"),
    ("right", "right"),
    ("justify_left", "justify_last_left"),
    ("justify_center", "justify_last_center"),
    ("justify_right", "justify_last_right"),
    ("justify_all", "justify_all"),
];

fn of_paragraph(id: &str, p: &ParagraphStyle) -> Option<Shown> {
    Some(match id {
        "align" => {
            let is = ALIGN.iter().find(|(_, own)| *own == p.justification);
            Shown::Text(is.map_or("left", |(id, _)| id).to_owned())
        }
        "indent_left" => number(p.left_indent),
        "indent_right" => number(p.right_indent),
        "indent_first" => number(p.first_line_indent),
        "space_before" => number(p.space_before),
        "space_after" => number(p.space_after),
        "hanging" => Shown::On(p.hanging_punctuation),
        "top_leading" => Shown::On(p.top_leading),
        "bottom_leading" => Shown::On(!p.top_leading),
        "every_line" => Shown::On(p.every_line),
        "single_line" => Shown::On(!p.every_line),
        "reset" => Shown::On(false),
        _ => return None,
    })
}

/// The change a value of a control is ([`bae_text::TextStyleChange`]).
fn change(id: &str, value: &Shown, paragraph: bool) -> Option<Json> {
    let baseline = |on: bool, is: &str| match on {
        true => json!({ "baseline_option": is }),
        false => json!({"baseline_option": "normal"}),
    };
    Some(match (id, value) {
        ("reset", _) if paragraph => json!({"reset_paragraph": true}),
        ("reset", _) => json!({"reset_character": true}),
        ("size", Shown::Number(v)) => json!({"font_size": v}),
        ("leading", Shown::Number(v)) => json!({"leading": v}),
        ("tracking", Shown::Number(v)) => json!({"tracking": v}),
        ("scale_v", Shown::Number(v)) => json!({"vertical_scale": v}),
        ("scale_h", Shown::Number(v)) => json!({"horizontal_scale": v}),
        ("tsume", Shown::Number(v)) => json!({"tsume": v}),
        ("baseline", Shown::Number(v)) => json!({"baseline_shift": v}),
        ("kerning", Shown::Text(v)) => match v.as_str() {
            "auto" | "metrics" => json!({"auto_kern": "metrics"}),
            "optical" => json!({"auto_kern": "optical"}),
            by_hand => json!({"kerning": by_hand.parse::<f64>().ok()?}),
        },
        ("style", Shown::Text(v)) => json!({"font": v}),
        ("all_caps" | "small_caps" | "no_break", Shown::On(on)) => json!({ id: on }),
        ("superscript" | "subscript", Shown::On(on)) => baseline(*on, id),
        ("align", Shown::Text(v)) => {
            let (_, own) = ALIGN.iter().find(|(id, _)| id == v)?;
            json!({ "justification": own })
        }
        ("indent_left", Shown::Number(v)) => json!({"left_indent": v}),
        ("indent_right", Shown::Number(v)) => json!({"right_indent": v}),
        ("indent_first", Shown::Number(v)) => json!({"first_line_indent": v}),
        ("space_before" | "space_after", Shown::Number(v)) => json!({ id: v }),
        ("hanging", Shown::On(on)) => json!({"hanging_punctuation": on}),
        ("top_leading", _) => json!({"top_leading": true}),
        ("bottom_leading", _) => json!({"top_leading": false}),
        ("every_line", _) => json!({"every_line": true}),
        ("single_line", _) => json!({"every_line": false}),
        _ => return None,
    })
}

impl TypeSide {
    pub fn new(state: SharedDraw, paragraph: bool) -> Self {
        TypeSide {
            state,
            paragraph,
            seen: Seen::default(),
            shown: None,
        }
    }

    /// Reads what it is about, before anything asks for it.
    pub fn look(&mut self, cx: &PanelContext<'_>) {
        let mut state = self.state.lock();
        if let Some(typed) = &state.typed {
            self.seen = Seen::default();
            // (At a caret what is before it: that is how the next letter will be.)
            let before = typed.caret.saturating_sub(1);
            let range = typed.range.clone().unwrap_or(before..before + 1);
            self.seen.add(&typed.doc, &range);
            return;
        }
        let selection = state.selection(cx.stage);
        let at = Some((cx.stage.revision(), selection));
        if self.seen.at == at && !self.seen.texts.is_empty() {
            return;
        }
        let selection = at.as_ref().map_or(&[][..], |(_, s)| s.as_slice());
        let mut all = Vec::new();
        for art in selection {
            texts(cx.stage, art, &mut all);
        }
        let mut seen = Seen::default();
        for text in &all {
            let view = cx.stage.prim(text);
            if let Some(Value::TextDocument(doc)) =
                view.as_ref().and_then(|v| v.value("text:source"))
            {
                seen.add(doc, &(0..usize::MAX));
            }
        }
        if all.is_empty() {
            seen.add(&state.text_style, &(0..1));
        }
        (seen.texts, seen.at) = (all, at);
        self.seen = seen;
    }

    fn change(&mut self, cx: &mut PanelContext<'_>, change: Json, step: Step) {
        let mut state = self.state.lock();
        if state.typed.is_some() {
            if step != Step::Back {
                state.restyle.push((change, self.paragraph));
            }
            return;
        }
        if self.seen.texts.is_empty() {
            let own = serde_json::from_value::<bae_text::TextStyleChange>(change);
            if let (Ok(own), false) = (own, step == Step::Back) {
                own.apply(&mut state.text_style, 0..usize::MAX);
            }
            return;
        }
        drop(state);
        let params = json!({"objects": self.seen.texts, "style": change});
        if step == Step::Going && self.shown.as_ref() == Some(&params) {
            return;
        }
        if self.shown.take().is_some() {
            cx.invoke(REVERT_PREVIEW);
        }
        match step {
            Step::Going => {
                let mut shown = params.clone();
                shown[PREVIEW] = true.into();
                cx.invoke_with("art.set_text_style", shown);
                self.shown = Some(params);
            }
            Step::Done => cx.invoke_with("art.set_text_style", params),
            Step::Back => {}
        }
    }

    fn of(&self, control: &Part) -> Option<Is> {
        let id = control.id;
        let characters = self.seen.characters.iter();
        let paragraphs = self.seen.paragraphs.iter();
        let mut all: Vec<Shown> = match self.paragraph {
            true => paragraphs.filter_map(|p| of_paragraph(id, p)).collect(),
            false => characters.filter_map(|s| of_character(id, s)).collect(),
        };
        let first = all.pop()?;
        Some(match all.iter().all(|v| *v == first) {
            true => Is::Now(first),
            false => Is::Mixed,
        })
    }

    /// The font all of it has.
    pub fn font(&self) -> Option<&str> {
        let mut all = self.seen.characters.iter().map(|s| s.font.as_str());
        let first = all.next()?;
        all.all(|f| f == first).then_some(first)
    }
}

impl Side for TypeSide {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        self.of(control).unwrap_or(Is::NotDone)
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        if let Some(change) = change(control.id, &value, self.paragraph) {
            self.change(cx, change, step);
        }
    }

    /// The styles of the font's family.
    fn choices(&self, _: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        if control.id != "style" {
            return None;
        }
        let catalog = fonts::catalog()?;
        let (family, _) = catalog.lookup(self.font()?)?;
        let faces = catalog.families[family].faces().iter();
        let one = |f: &bae_text::FontFace| (f.postscript_name.clone(), fonts::style_name(f));
        Some(faces.map(one).collect())
    }

    /// The family.
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, control: &Part) -> bool {
        if control.id != "font" {
            return false;
        }
        let font = self.font().unwrap_or_default().to_owned();
        let catalog = fonts::catalog();
        let family = catalog.as_ref().and_then(|c| {
            let (at, _) = c.lookup(&font)?;
            Some((
                c.families[at].name.clone(),
                c.families[at].shown(false).to_owned(),
            ))
        });
        let missing = fonts::missing_label(catalog.is_some(), family.is_none(), &font);
        let (name, shown) = family.unwrap_or_else(|| (font.clone(), missing.unwrap_or(font)));
        let wide = ui.available_width();
        let field = bae_ui::widgets::dropdown_field(ui, wide, &shown, control.name.get());
        let recent = || (20.0, self.state.lock().recent_fonts.clone());
        let picked = fonts::family_menu(&field, ui.id().with("fonts"), &name, false, recent);
        if let Some((family, face)) = picked {
            used_now(&mut self.state.lock(), family);
            self.change(cx, json!({ "font": face }), Step::Done);
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct TypePanel {
    window: &'static Window,
    side: TypeSide,
}

impl TypePanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        TypePanel {
            window,
            side: TypeSide::new(state::of(spawn.resources), window.id == PARAGRAPH),
        }
    }
}

impl Panel for TypePanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.look(cx);
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;

    /// A text in each of two styles.
    fn desk() -> Desk {
        let one = |size: f64, x: f64| {
            let mut doc = crate::canvas::letters::first_style();
            doc.text = "Two words".into();
            doc.style.font_size = size;
            bae_draw::NewArt {
                kind: bae_draw::NewKind::Text {
                    at: [x, 50.0],
                    source: Box::new(doc),
                    along: None,
                },
                name: None,
                set: [].into(),
                mask: None,
                effects: Vec::new(),
            }
        };
        Desk::new(vec![one(12.0, 0.0), one(20.0, 200.0)])
    }

    fn is(desk: &mut Desk, side: &mut TypeSide, window: &str, id: &str) -> Is {
        let part = crate::windows::tables().get(window).unwrap().part(id);
        desk.go(|cx| {
            side.look(cx);
            side.is(cx, part.unwrap())
        })
    }

    fn set(desk: &mut Desk, side: &mut TypeSide, id: &str, value: Shown, step: Step) {
        let window = if side.paragraph { PARAGRAPH } else { CHARACTER };
        let part = crate::windows::tables().get(window).unwrap().part(id);
        desk.go(|cx| {
            side.look(cx);
            side.set(cx, part.unwrap(), value, step);
        });
    }

    #[test]
    fn texts_get_the_style_of_the_panels() {
        let mut desk = desk();
        let mut side = TypeSide::new(desk.state.clone(), false);
        let all = desk.objects.clone();
        desk.state.lock().select(all.clone());
        let now = |v| Is::Now(Shown::Number(v));
        assert_eq!(is(&mut desk, &mut side, CHARACTER, "size"), Is::Mixed);
        assert_eq!(is(&mut desk, &mut side, CHARACTER, "tracking"), now(0.0));
        assert_eq!(is(&mut desk, &mut side, CHARACTER, "rotation"), Is::NotDone);
        for (to, step) in [(30.0, Step::Going), (36.0, Step::Going), (40.0, Step::Done)] {
            set(&mut desk, &mut side, "size", number(to), step);
            assert_eq!(is(&mut desk, &mut side, CHARACTER, "size"), now(to));
        }
        // Leading goes by the size until it has one of its own.
        assert_eq!(is(&mut desk, &mut side, CHARACTER, "leading"), now(48.0));
        // All of it is one step.
        desk.undo();
        desk.state.lock().select(vec![all[0].clone()]);
        assert_eq!(is(&mut desk, &mut side, CHARACTER, "size"), now(12.0));
        // Without anything selected it is what is typed next.
        desk.state.lock().select(Vec::new());
        set(&mut desk, &mut side, "size", number(8.0), Step::Done);
        assert_eq!(desk.state.lock().text_style.style.font_size, 8.0);
        desk.state.lock().select(all);
        let mut side = TypeSide::new(desk.state.clone(), true);
        let right = || Shown::Text("justify_right".into());
        set(&mut desk, &mut side, "align", right(), Step::Done);
        assert_eq!(
            is(&mut desk, &mut side, PARAGRAPH, "align"),
            Is::Now(right())
        );
    }

    /// What a panel shows of a style is what sets it.
    #[test]
    fn every_control_changes_what_it_shows() {
        for (window, paragraph) in [(CHARACTER, false), (PARAGRAPH, true)] {
            let mut ids = Vec::new();
            let window = crate::windows::tables().get(window).unwrap();
            window.each(&mut |part| ids.push(part.id));
            for id in ids {
                let doc = crate::canvas::letters::first_style();
                let shown = |doc: &TextDocument| match paragraph {
                    true => of_paragraph(id, &doc.paragraph),
                    false => of_character(id, &doc.style),
                };
                let other = match shown(&doc) {
                    None => continue,
                    Some(_) if ["reset", "style", "kerning"].contains(&id) => continue,
                    // (One of two: what is on is chosen already.)
                    Some(Shown::On(true)) if paragraph => continue,
                    Some(Shown::Number(_)) => number(7.0),
                    Some(Shown::On(on)) => Shown::On(!on),
                    Some(Shown::Text(_)) => Shown::Text("right".into()),
                    Some(_) => panic!("{id}"),
                };
                let change = change(id, &other, paragraph).unwrap_or_else(|| panic!("{id}"));
                let change: bae_text::TextStyleChange = serde_json::from_value(change).unwrap();
                let mut now = doc.clone();
                change.apply(&mut now, 0..usize::MAX);
                assert_eq!(shown(&now), Some(other), "{id}");
            }
        }
    }
}
