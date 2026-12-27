//! For this crate's tests: what the program has that they need, without the program.

use bae_app::Owner;
use bae_ui::craft::Crafts;

/// Motion's craft, for what properties of layers are called.
pub fn crafts() -> Crafts {
    let crafts = Crafts::new();
    let motion = bae_ui_motion::SharedSession::default().craft();
    let id = bae_ui::workspace::MOTION;
    crafts.register_arc(Owner::module(id), id, motion).unwrap();
    crafts
}
