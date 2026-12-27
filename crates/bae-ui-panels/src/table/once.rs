//! Every window of a craft's tables is drawn once: for the craft's tests.

use bae_app::Resources;
use bae_model::{AuthorId, Stage};
use bae_ui::i18n::{Lang, lang, set_lang};
use bae_ui::testing::{clashes, ctx_with_fonts};
use bae_ui::{PanelContext, PanelId, PanelRequests};
use egui::{Pos2, RawInput, Rect, vec2};

use super::{Place, Side, Tables, show};

/// Draws each window in both languages, in a wide and in a narrow panel: what is wrong with it. A
/// window that is empty, and controls that have the same ID.
pub fn wrong(tables: &'static Tables, side: &mut dyn Side) -> Vec<String> {
    let was = lang();
    let ctx = ctx_with_fonts();
    let stage = Stage::new();
    let author = AuthorId::new("user:test").expect("an author");
    let resources = Resources::new();
    let id = PanelId::new("test");
    let mut out = Vec::new();
    for language in [Lang::En, Lang::Zh] {
        set_lang(language);
        let all = tables.all().iter().filter(|w| w.place != Place::Menus);
        // (A menu that only a right click opens has nothing to show here.)
        for window in all.filter(|w| !w.id.starts_with("context.")) {
            for wide in [1200.0, 320.0, 160.0] {
                let mut said = Vec::new();
                let mut high = 0.0;
                for _ in 0..2 {
                    let screen = Rect::from_min_size(Pos2::ZERO, vec2(wide, 900.0));
                    let raw = RawInput {
                        screen_rect: Some(screen),
                        ..RawInput::default()
                    };
                    let mut requests = PanelRequests::default();
                    let mut drawn = ctx.run_ui(raw, |ui| {
                        let requests = &mut requests;
                        let mut cx =
                            PanelContext::new(&id, "", &stage, &author, &resources, requests);
                        show(ui, &mut cx, window, side);
                        high = ui.min_size().y;
                    });
                    drawn.textures_delta.clear();
                    said = clashes(&drawn);
                }
                if high < 10.0 {
                    said.push(format!("only {high} high"));
                }
                let of = |what| format!("{} ({language:?}, {wide} wide): {what}", window.id);
                out.extend(said.into_iter().map(of));
            }
        }
    }
    set_lang(was);
    out
}
