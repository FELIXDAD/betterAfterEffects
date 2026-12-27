//! Gestures of the trackpad that egui has no event for.

use egui::Context;

const SMART_ZOOM: &str = "mac.smart_zoom";

/// Two fingers tapped twice (macOS): the picture under the pointer fits its panel, or goes back
/// to 100 %. For the next pass.
pub fn request_smart_zoom(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(SMART_ZOOM), pass));
}

/// Whether that was asked for just now.
pub fn smart_zoom(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(egui::Id::new(SMART_ZOOM))) == Some(pass)
}
