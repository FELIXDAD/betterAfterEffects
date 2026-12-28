//! Type ▸ Glyphs: all letters of the font of what is selected or typed; two clicks put one where the
//! caret is.
// Covers in part: `ai:panel/alternate glyph palette plugin 2`, `ai:menu/alternate glyph palette plugin 2`, `ai:menu/alternate glyph palette plugin`: letters that have a number only, no alternates and no forms of the font's own; only while a text is typed, not compared with Illustrator in a window yet

use bae_ui::{PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::glyphs::Glyphs;
use bae_ui_panels::table::{self, Is, Kind, Part, Side, Step, Unit, Value as Shown, Window};
use egui::Ui;

use crate::i18n::tr;
use crate::state::{self, SharedDraw};
use crate::type_panels::TypeSide;

pub const GLYPHS: &str = "ai.glyphs";
/// So many of the letters that were used last are kept.
const RECENT: usize = 40;

struct GlyphSide {
    state: SharedDraw,
    /// Has the font and its style.
    letters: TypeSide,
    glyphs: Glyphs,
    last: Glyphs,
    recent: Vec<char>,
}

impl GlyphSide {
    fn put(&mut self, cx: &mut PanelContext<'_>, letter: char) {
        self.recent.retain(|l| *l != letter);
        self.recent.insert(0, letter);
        self.recent.truncate(RECENT);
        let mut state = self.state.lock();
        if state.typed.is_some() {
            state.inserted.push(letter);
            return;
        }
        let text =
            tr("Click into a text with the Type tool first: the letter goes where the caret is.");
        let notice = bae_ui::action::ids::NOTICE;
        cx.invoke_with(notice, serde_json::json!({ "text": text }));
    }
}

impl Side for GlyphSide {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let button = |can: bool| match can {
            true => Is::Now(Shown::On(false)),
            false => Is::Idle(None),
        };
        match control.id {
            "smaller" => button(self.glyphs.can_zoom(false)),
            "larger" => button(self.glyphs.can_zoom(true)),
            "show" => Is::Now(Shown::Text("all".into())),
            "font" | "style" => self.letters.is(cx, control),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, control: &Part, value: Shown, step: Step) {
        if control.id == "style" {
            self.letters.set(cx, control, value, step);
        }
    }

    fn press(&mut self, _: &mut PanelContext<'_>, control: &Part) {
        match control.id {
            "smaller" => self.glyphs.zoom(false),
            "larger" => self.glyphs.zoom(true),
            _ => {}
        }
    }

    fn has_choice(&self, control: &Part, choice: &str) -> bool {
        (control.id, choice) != ("show", "alternates")
    }

    fn choices(&self, cx: &PanelContext<'_>, control: &Part) -> Option<Vec<(String, String)>> {
        self.letters.choices(cx, control)
    }

    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, part: &Part) -> bool {
        let font = self.letters.font().unwrap_or_default().to_owned();
        let high = match part.kind {
            Kind::Own(high) if high > 0.0 => high,
            _ => 200.0,
        };
        let picked = match part.id {
            "font" => return self.letters.own(ui, cx, part),
            "list" => self.glyphs.ui(ui, &font, high),
            "recent" => {
                self.last.follow(&self.glyphs);
                let recent = self.recent.clone();
                self.last.line(ui, &recent, high)
            }
            _ => return false,
        };
        if let Some(letter) = picked {
            self.put(cx, letter);
        }
        true
    }

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

pub struct GlyphPanel {
    window: &'static Window,
    side: GlyphSide,
}

impl GlyphPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        let state = state::of(spawn.resources);
        GlyphPanel {
            window,
            side: GlyphSide {
                letters: TypeSide::new(state.clone(), false),
                state,
                glyphs: Glyphs::default(),
                last: Glyphs::default(),
                recent: Vec::new(),
            },
        }
    }
}

impl bae_ui::Panel for GlyphPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.side.letters.look(cx);
        table::show(ui, cx, self.window, &mut self.side);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        table::menu(ui, cx, self.window, &mut self.side);
    }
}

pub const ZH: &[(&str, &str)] = &[(
    "Click into a text with the Type tool first: the letter goes where the caret is.",
    "先用文字工具点进一段文字：双击的字会放在光标那里。",
)];
