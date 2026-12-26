//! The others on a shared project, as the panels show them.

use std::sync::Arc;

use bae_model::PrimPath;
use bae_ui::presence::{Collaborator, Collaborators};
use egui::{Painter, Pos2, pos2};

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
