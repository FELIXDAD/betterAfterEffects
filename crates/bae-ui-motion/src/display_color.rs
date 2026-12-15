//! Viewer display colour management (AE's View ▸ Use Display Color
//! Management, Shift+Numpad /, on by default, and View ▸ Simulate Output):
//! the transform every preview applies from buffer values to the display,
//! from the project's working space (Project Settings) and the viewer's
//! choices. bae-render applies it in the viewers' output pass only; exports
//! never. Unmanaged projects (no working space) show their numbers as they
//! are, as before.
//!
//! The display is sRGB: the window is tagged sRGB, and the system converts
//! it to the monitor's own profile and gamut. In the display's extended range
//! (Preferences ▸ Video ▸ Enable HDR Previews, [`set_extended_display`]) the
//! frames end in the window's extended space instead (linear sRGB or
//! extended Display P3), values above 1 brighter than SDR white.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use bae_color::{
    Chromaticities, ColorContext, ColorSpace, ColorTransform, DisplayTarget, TransferFunction,
    WorkingSpace, builtin, primaries,
};
use bae_model::Stage;

/// View ▸ Simulate Output: how the composition would look in an output
/// format (AE's presets; the Kodak film prints need Adobe's film profiles
/// and stay unavailable).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SimulateOutput {
    #[default]
    None,
    Rec709,
    Ntsc,
    Pal,
    LegacyMac,
    Srgb,
}

impl SimulateOutput {
    /// The catalog's `{"profile": …}` value.
    pub(crate) fn from_param(profile: &str) -> Option<Self> {
        Some(match profile {
            "none" => Self::None,
            "rec709" => Self::Rec709,
            "ntsc" => Self::Ntsc,
            "pal" => Self::Pal,
            "legacy_mac" => Self::LegacyMac,
            "srgb" => Self::Srgb,
            _ => return None,
        })
    }

    /// The output space the composition is converted to and, when its
    /// numbers are kept (Preserve RGB), the space they are then shown as.
    fn output(self) -> Option<(ColorSpace, Option<ColorSpace>)> {
        let sdtv = |id: &str, name: &str, red, green, blue| {
            ColorSpace::custom_rgb(
                id,
                name,
                Chromaticities {
                    red,
                    green,
                    blue,
                    white: primaries::white::D65,
                },
                TransferFunction::Rec709,
            )
        };
        Some(match self {
            Self::None => return None,
            Self::Rec709 => (builtin::REC709, None),
            // SMPTE-C and EBU primaries with the Rec. 601 curve.
            Self::Ntsc => (
                sdtv(
                    "sdtv-ntsc",
                    "SDTV NTSC",
                    [0.630, 0.340],
                    [0.310, 0.595],
                    [0.155, 0.070],
                ),
                None,
            ),
            Self::Pal => (
                sdtv(
                    "sdtv-pal",
                    "SDTV PAL",
                    [0.640, 0.330],
                    [0.290, 0.600],
                    [0.150, 0.060],
                ),
                None,
            ),
            // sRGB numbers seen on a gamma 1.8 Macintosh.
            Self::LegacyMac => (builtin::SRGB, Some(builtin::GAMMA18)),
            Self::Srgb => (builtin::SRGB, None),
        })
    }
}

/// The window's extended (HDR) space, set by the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExtendedDisplay {
    /// Linear Rec.709 primaries (EDR on macOS, scRGB on Windows).
    LinearSrgb,
    /// Display P3 primaries with the sRGB curve, extended range (macOS).
    DisplayP3,
}

impl ExtendedDisplay {
    fn space(self) -> ColorSpace {
        match self {
            Self::LinearSrgb => builtin::SRGB_LINEAR,
            Self::DisplayP3 => builtin::DISPLAY_P3,
        }
    }
}

static EXTENDED: Mutex<Option<ExtendedDisplay>> = Mutex::new(None);

/// The shell's window is in the display's extended range (`Some`) or SDR:
/// viewers then render float frames in that space
/// ([`bae_render::Renderer::set_extended_output`]).
pub fn set_extended_display(space: Option<ExtendedDisplay>) {
    *EXTENDED.lock().unwrap() = space;
}

/// The window's extended space, `None` in SDR.
pub(crate) fn extended_display() -> Option<ExtendedDisplay> {
    *EXTENDED.lock().unwrap()
}

/// Buffer values → display for a project with `working` settings, into
/// `extended` when the window is in the display's extended range.
fn transform(
    working: WorkingSpace,
    managed: bool,
    simulate: SimulateOutput,
    extended: Option<ExtendedDisplay>,
) -> Option<ColorTransform> {
    if let Some(extended) = extended {
        // The window wants its own encoding: unmanaged numbers (or with
        // display colour management off) count as sRGB, as they are shown
        // on an SDR display.
        let buffer = (working.is_managed() && managed)
            .then(|| working.buffer_space())
            .flatten()
            .unwrap_or(builtin::SRGB);
        let target = extended.space();
        let t = match simulate.output() {
            None => buffer.transform_to(&target).ok()?,
            Some((output, shown_as)) => {
                let shown = shown_as.unwrap_or_else(|| output.clone());
                buffer
                    .transform_to(&output)
                    .ok()?
                    .then(&shown.transform_to(&target).ok()?)
            }
        };
        return (!t.is_identity()).then_some(t);
    }
    if !working.is_managed() || !managed {
        return None;
    }
    let display = DisplayTarget::default();
    let t = match simulate.output() {
        None => ColorContext::new(working)
            .with_display(display)
            .display_transform()
            .ok()?,
        Some((output, shown_as)) => {
            let buffer = working.buffer_space()?;
            let shown = shown_as.unwrap_or_else(|| output.clone());
            buffer
                .transform_to(&output)
                .ok()?
                .then(&shown.transform_to(&display.monitor).ok()?)
        }
    };
    (!t.is_identity()).then_some(t)
}

pub(crate) type Current = (u64, Option<Arc<ColorTransform>>);

fn cell() -> &'static Mutex<Current> {
    static CURRENT: Mutex<Current> = Mutex::new((0, None));
    &CURRENT
}

/// Recomputes the transform when the project's working space or the
/// viewer's choices changed; returns it with its key (part of the playback
/// cache key: cached frames are display-converted).
pub(crate) fn update(stage: &Stage, managed: bool, simulate: SimulateOutput) -> Current {
    let working = bae_render::project_working_space(stage);
    let key = |extended: Option<ExtendedDisplay>| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&working, managed, simulate, extended).hash(&mut h);
        h.finish().max(1)
    };
    // The viewers' float frames in the window's extended space.
    let extended = extended_display();
    {
        let mut current = extended_cell().lock().unwrap();
        match extended {
            Some(space) if current.0 != key(Some(space)) => {
                *current = (
                    key(Some(space)),
                    transform(working.clone(), managed, simulate, Some(space)).map(Arc::new),
                );
            }
            None => *current = (0, None),
            _ => {}
        }
    }
    let sdr = key(None);
    let mut current = cell().lock().unwrap();
    if current.0 != sdr {
        *current = (
            sdr,
            transform(working, managed, simulate, None).map(Arc::new),
        );
    }
    current.clone()
}

fn extended_cell() -> &'static Mutex<Current> {
    static CURRENT: Mutex<Current> = Mutex::new((0, None));
    &CURRENT
}

/// The transform of the viewers' float frames in the window's extended
/// space, with its key; `None` in SDR (8-bit frames and playback's caches
/// use [`current`]).
pub(crate) fn current_extended() -> Option<Current> {
    extended_display().map(|_| extended_cell().lock().unwrap().clone())
}

/// The current transform and its key (0 before any viewer computed one).
pub(crate) fn current() -> Current {
    cell().lock().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(name: &str, linearize: bool) -> WorkingSpace {
        WorkingSpace::from_ae_project(name, linearize, false)
    }

    #[test]
    fn unmanaged_or_off_shows_the_numbers() {
        assert!(transform(ws("", false), true, SimulateOutput::None, None).is_none());
        assert!(
            transform(
                ws("HDTV (Rec. 709)", false),
                false,
                SimulateOutput::None,
                None
            )
            .is_none()
        );
        // sRGB on an sRGB display: nothing to do.
        assert!(
            transform(
                ws("sRGB IEC61966-2.1", false),
                true,
                SimulateOutput::None,
                None
            )
            .is_none()
        );
    }

    #[test]
    fn managed_projects_convert_to_the_display() {
        // Linearized sRGB: linear 0.5 is shown encoded (≈ 0.735).
        let t = transform(
            ws("sRGB IEC61966-2.1", true),
            true,
            SimulateOutput::None,
            None,
        )
        .unwrap();
        let v = t.apply([0.5; 3]);
        assert!((v[0] - 0.7354).abs() < 1e-3, "{v:?}");
        // Legacy Macintosh RGB shows sRGB numbers as gamma 1.8: lighter.
        let mac = transform(
            ws("sRGB IEC61966-2.1", false),
            true,
            SimulateOutput::LegacyMac,
            None,
        )
        .unwrap();
        assert!(mac.apply([0.5; 3])[0] > 0.55);
        // Every working space of Project Settings resolves.
        for name in [
            "sRGB IEC61966-2.1",
            "HDTV (Rec. 709)",
            "Adobe RGB (1998)",
            "image P3",
            "ProPhoto RGB",
            "ACEScg ACES Working Space AMPAS S-2014-004",
        ] {
            assert!(bae_color::ae_working_space(name).is_some(), "{name}");
        }
    }

    /// In the display's extended range the frame ends in the window's
    /// space: sRGB numbers become linear, super-whites stay above 1, and an
    /// unmanaged project counts as sRGB.
    #[test]
    fn hdr_frames_end_in_the_windows_extended_space() {
        let linear = Some(ExtendedDisplay::LinearSrgb);
        let t = transform(ws("", false), true, SimulateOutput::None, linear).unwrap();
        assert!((t.apply([0.5; 3])[0] - 0.2140).abs() < 1e-3);
        assert!(t.apply([1.5; 3])[0] > 1.5);
        // A linearized sRGB project is already linear: nothing to do.
        assert!(
            transform(
                ws("sRGB IEC61966-2.1", true),
                true,
                SimulateOutput::None,
                linear
            )
            .is_none()
        );
        // Extended Display P3: sRGB grey stays grey.
        let p3 = transform(
            ws("sRGB IEC61966-2.1", false),
            true,
            SimulateOutput::None,
            Some(ExtendedDisplay::DisplayP3),
        )
        .unwrap();
        let v = p3.apply([0.5; 3]);
        assert!(
            (v[0] - 0.5).abs() < 1e-3 && (v[2] - 0.5).abs() < 1e-3,
            "{v:?}"
        );
    }
}
