//! File ▸ Interpret Footage ▸ Main (AE: Cmd/Ctrl+Alt+G): how footage items are
//! read — alpha (ignore / straight / premultiplied with a matte color), frame
//! rate (the file's or an assumed one), pixel aspect ratio, loop count and
//! whether the pixels are linear light.
//! `footage.interpret` changes the selected items in one undo step.

use bae_model::{Command, CommandError, FrameRate, PrimPath, PrimType, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::query;
use crate::util::{ensure_unlocked, fail, set};

/// The file's own frame rate, kept while an assumed rate is in use.
pub use bae_model::asset::attrs::FRAME_RATE as FILE_FRAME_RATE;

/// Layers that were made while the item was longer end where the file does,
/// where nothing of its interpretation says that they keep their times
/// ([`bae_model::asset::interpreted_end`]).
fn end_with_the_file(tx: &mut Transaction<'_>, item: &PrimPath) -> Result<(), CommandError> {
    let view = tx.stage().prim(item);
    if view.is_some_and(|v| bae_model::asset::interpreted_end(&v).is_some()) {
        return Ok(());
    }
    for layer in crate::layer::layers_showing(tx.stage(), std::slice::from_ref(item)) {
        let Some(end) = query::source_duration(tx.stage(), &layer) else {
            continue;
        };
        if query::is_remapped(tx.stage(), &layer) {
            continue;
        }
        let was = query::layer_timing(tx.stage(), &layer);
        let now = was.ending_at(end);
        for (attr, was, now) in [
            ("in_point", was.in_point, now.in_point),
            ("out_point", was.out_point, now.out_point),
        ] {
            if was != now {
                set(tx, &layer, attr, Value::Time(now))?;
            }
        }
    }
    Ok(())
}

pub struct InterpretFootage;

#[derive(Default, Deserialize, JsonSchema)]
pub struct InterpretFootageParams {
    /// Footage items (Asset prims of kind footage or sequence).
    pub items: Vec<PrimPath>,
    /// `ignore`, `straight` or `premultiplied`.
    #[serde(default)]
    pub alpha_mode: Option<String>,
    /// Matte color of premultiplied alpha, straight RGBA 0–1.
    #[serde(default)]
    pub premultiply_color: Option<[f64; 4]>,
    /// Invert Alpha (AE).
    #[serde(default)]
    pub invert_alpha: Option<bool>,
    /// Interpret As Linear Light: `off`, `on` or `on_32bpc` (files of float
    /// pixels only: EXR, float TIFF).
    #[serde(default)]
    pub linear_light: Option<String>,
    /// In a project OCIO manages the colors of: the file's color space, one of the
    /// configuration's as After Effects lists it (`Utility/Utility - sRGB - Texture`) or its
    /// name alone; empty: the one the configuration gives the file.
    #[serde(default)]
    pub color_space: Option<String>,
    /// Assume this frame rate (fps); see `use_file_frame_rate`.
    #[serde(default)]
    pub frame_rate: Option<f64>,
    /// Use the frame rate from the file again (drops an assumed rate).
    #[serde(default)]
    pub use_file_frame_rate: bool,
    #[serde(default)]
    pub pixel_aspect: Option<f64>,
    /// Times the footage plays (1 or more).
    #[serde(default)]
    pub loop_count: Option<i64>,
}

impl Command for InterpretFootage {
    type Params = InterpretFootageParams;
    type Output = ();
    const ID: &'static str = "footage.interpret";
    const TITLE: &'static str = "Interpret Footage";
    const DESCRIPTION: &'static str = "Change how footage items are interpreted (AE File > Interpret Footage > Main): alpha (ignore, straight, premultiplied with a matte color; invert), linear light (off, on, on_32bpc), color space (OCIO projects), frame rate (the file's or an assumed one), pixel aspect ratio, loop count. One undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if p.items.is_empty() {
            return Err(fail("no items given"));
        }
        if let Some(a) = &p.alpha_mode
            && !matches!(a.as_str(), "ignore" | "straight" | "premultiplied")
        {
            return Err(fail("alpha_mode must be ignore, straight or premultiplied"));
        }
        if let Some(l) = &p.linear_light
            && !matches!(l.as_str(), "off" | "on" | "on_32bpc")
        {
            return Err(fail("linear_light must be off, on or on_32bpc"));
        }
        if p.frame_rate.is_some_and(|f| !(f.is_finite() && f > 0.0)) {
            return Err(fail("frame_rate must be positive"));
        }
        if p.pixel_aspect.is_some_and(|a| !(a.is_finite() && a > 0.0)) {
            return Err(fail("pixel_aspect must be positive"));
        }
        if p.loop_count.is_some_and(|n| n < 1) {
            return Err(fail("loop_count must be at least 1"));
        }
        let colors = crate::project_settings::management(tx.stage());
        let config = match &p.color_space {
            Some(space) if !space.is_empty() => {
                if !colors.is_ocio() {
                    return Err(fail(
                        "color_space is for projects OCIO manages the colors of",
                    ));
                }
                let name = colors.configuration();
                let config = bae_color::ocio::config(name)
                    .map_err(|e| fail(format!("the OCIO configuration {name}: {e}")))?;
                if config.labelled(space).is_none() {
                    return Err(fail(format!(
                        "the OCIO configuration has no color space {space}"
                    )));
                }
                Some(config)
            }
            _ => None,
        };
        ensure_unlocked(tx.stage(), &p.items)?;
        for item in &p.items {
            let view = tx
                .stage()
                .prim(item)
                .filter(|v| v.is_a(&PrimType::ASSET))
                .ok_or_else(|| fail(format!("{item} is not a footage item")))?;
            let kind = view
                .value("kind")
                .and_then(Value::as_str)
                .unwrap_or("footage");
            if !matches!(kind, "footage" | "sequence") {
                return Err(fail(format!("{item} is not footage")));
            }
            let current_rate = view.value("frame_rate").cloned();
            let file_rate = view.value(FILE_FRAME_RATE).cloned();
            if let Some(a) = &p.alpha_mode {
                set(tx, item, "alpha_mode", Value::Enum(a.clone()))?;
            }
            if let Some(c) = p.premultiply_color {
                set(tx, item, "premultiply_color", Value::Color(c))?;
            }
            if let Some(invert) = p.invert_alpha {
                set(tx, item, "invert_alpha", Value::Bool(invert))?;
            }
            if let Some(l) = &p.linear_light {
                set(tx, item, "linear_light", Value::Enum(l.clone()))?;
            }
            if let Some(space) = &p.color_space {
                let file = tx.stage().prim(item);
                let file = file.and_then(|v| bae_model::asset::AssetFile::from_prim(&v));
                let file = file.map_or_else(String::new, |f| f.original);
                // (As the configuration has it: it stays so if that has another one day.)
                let own = config.as_ref().and_then(|c| c.label_of_file(&file));
                match space.is_empty() || own.as_ref() == Some(space) {
                    true => tx.clear_attr(item, "color_space")?,
                    false => set(tx, item, "color_space", Value::String(space.clone()))?,
                }
            }
            let mut file_rate_again = false;
            if p.use_file_frame_rate {
                if let Some(rate) = file_rate {
                    set(tx, item, "frame_rate", rate)?;
                    tx.apply(bae_model::Op::SetValue {
                        path: item.clone(),
                        attr: FILE_FRAME_RATE.into(),
                        value: None,
                    })?;
                    file_rate_again = true;
                }
            } else if let Some(fps) = p.frame_rate {
                // Keep the file's rate the first time another is assumed.
                if file_rate.is_none()
                    && let Some(rate) = current_rate
                {
                    set(tx, item, FILE_FRAME_RATE, rate)?;
                }
                set(
                    tx,
                    item,
                    "frame_rate",
                    Value::FrameRate(FrameRate::from_fps(fps)),
                )?;
            }
            if let Some(a) = p.pixel_aspect {
                set(tx, item, "pixel_aspect", Value::Float(a))?;
            }
            // Kept when it is once, too: the item may have been longer.
            if let Some(n) = p.loop_count {
                set(tx, item, bae_model::asset::LOOP, Value::Int(n))?;
            }
            if file_rate_again {
                end_with_the_file(tx, item)?;
            }
        }
        Ok(())
    }
}
