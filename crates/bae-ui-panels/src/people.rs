//! The others on a shared project, as the panels show them.

use std::sync::Arc;

use bae_model::PrimPath;
use bae_ui::Invocation;
use bae_ui::presence::{Collaborator, Collaborators};
use bae_ui::theme::{self, color};
use egui::{Align2, Color32, Painter, Pos2, Sense, Stroke, Ui, pos2, vec2};

/// Everyone else on the project (empty unless it is shared).
pub fn others(resources: &bae_app::Resources) -> Arc<[Collaborator]> {
    resources
        .get::<Collaborators>()
        .map(Collaborators::get)
        .unwrap_or_default()
}

/// Dots in the colors of the people who have `item` open, ending at `right` (Project panel
/// rows).
pub fn dots(p: &Painter, right: Pos2, people: &[Collaborator], item: &PrimPath) {
    let mut x = right.x - 3.5;
    for c in people.iter().filter(|c| c.open.contains(item)) {
        p.circle_filled(pos2(x, right.y), 3.0, c.color);
        x -= 8.0;
    }
}

/// Text on a collaborator's color: dark on light colors, white on dark ones.
pub fn ink_on(c: Color32) -> Color32 {
    let luma = 0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b());
    if luma > 150.0 {
        color::PANEL_DARK_TEXT
    } else {
        Color32::WHITE
    }
}

/// Follow a collaborator, or stop following them (a face in
/// the toolbar): `{id}`.
pub const FOLLOW: &str = "presence.follow";

/// Faces in the toolbar at most; with more people the last says "+N".
const MAX_FACES: usize = 5;
/// A face's diameter, and the gap between two.
const FACE: f32 = 22.0;
const FACE_GAP: f32 = 4.0;
/// The width [`faces`] needs for one face (its margin and the face).
pub const ONE_FACE_W: f32 = 8.0 + FACE;

/// The letter on someone's face: a Chinese name's first character, another
/// name's first letter in capitals.
pub fn initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// The others on the shared project as faces in the toolbar, in `ui` laid
/// out right to left (left of the sharing status): each a circle in their
/// color with [`initial`], their name and where they are (`place`) on hover and for
/// screen readers, a click follows them ([`FOLLOW`], again: stops). More than
/// [`MAX_FACES`] people, or fewer faces than that fit: the last one says
/// "+N" (a click opens Window ▸ Collaborators). Nothing without others, or
/// without room for one face (a narrow window: the tools before it give way
/// first, as for the status). Returns what a click runs.
pub fn faces(
    ui: &mut Ui,
    resources: &bae_app::Resources,
    place: &dyn Fn(&Collaborator) -> String,
) -> Option<Invocation> {
    let people = others(resources);
    let room = ((ui.available_width() - 8.0 + FACE_GAP) / (FACE + FACE_GAP)).floor();
    let fit = (room.max(0.0) as usize).min(MAX_FACES);
    if people.is_empty() || fit == 0 {
        return None;
    }
    let shown = if people.len() > fit {
        fit - 1
    } else {
        people.len()
    };
    let rest = &people[shown..];
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.x = FACE_GAP;
    let mut out = None;
    // Right to left: "+N" first, then the faces from the last to the first.
    if !rest.is_empty() {
        let text = format!("+{}", rest.len());
        let names: Vec<&str> = rest.iter().map(|c| c.name.as_str()).collect();
        let resp = face(ui, color::DIVIDER, &text, &names.join(", "));
        if resp.on_hover_text(names.join("\n")).clicked() {
            out = Some(Invocation::with_params(
                bae_ui::action::ids::OPEN_PANEL,
                serde_json::json!({ "id": "collaborators" }),
            ));
        }
    }
    for c in people[..shown].iter().rev() {
        let place = place(c);
        let (said, tip) = if place.is_empty() {
            (c.name.clone(), c.name.clone())
        } else {
            (
                format!("{} {place}", c.name),
                format!("{}\n{place}", c.name),
            )
        };
        let resp = face(ui, c.color, &initial(&c.name), &said);
        if resp.on_hover_text(tip).clicked() {
            out = Some(Invocation::with_params(
                FOLLOW,
                serde_json::json!({ "id": c.id }),
            ));
        }
    }
    out
}

/// One face: a circle in `fill` with `text` on it, announced as `said`.
fn face(ui: &mut Ui, fill: Color32, text: &str, said: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(FACE, FACE), Sense::click());
    let p = ui.painter();
    p.circle_filled(rect.center(), FACE / 2.0, fill);
    if resp.hovered() {
        p.circle_stroke(
            rect.center(),
            FACE / 2.0 - 0.75,
            Stroke::new(1.5, color::TEXT_STRONG),
        );
    }
    let font = theme::bold(ui.ctx(), theme::metrics::SMALL_FONT_SIZE).unwrap_or_else(theme::small);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        ink_on(fill),
    );
    bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, said)
}
