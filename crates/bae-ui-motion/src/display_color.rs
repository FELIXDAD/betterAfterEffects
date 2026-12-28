//! Viewer display colour management (AE's View ▸ Use Display Color
//! Management, Shift+Numpad /, on by default, and View ▸ Simulate Output):
//! the transform every preview applies from buffer values to the display,
//! from the project's working space (Project Settings) and the viewer's
//! choices. bae-render applies it in the viewers' output pass only; exports
//! never. Unmanaged projects (no working space) show their numbers as they
//! are, as before. A project OCIO manages the colours of is seen through the
//! display and view it chose.
//!
//! The display is sRGB: the window is tagged sRGB, and the system converts
//! it to the monitor's own profile and gamut. In the display's extended range
//! (Preferences ▸ Video ▸ Enable HDR Previews, [`set_extended_display`]) the
//! frames end in the window's extended space instead (linear sRGB or
//! extended Display P3), values above 1 brighter than SDR white.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use bae_color::{
    Chromaticities, ColorContext, ColorOp, ColorSpace, ColorTransform, DisplayTarget,
    TransferFunction, WorkingSpace, builtin, primaries,
};
use bae_model::Stage;
use bae_ui::shell_part::ExtendedDisplay;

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
    /// Simulate Output ▸ Custom….
    Custom(CustomOutput),
}

/// What Simulate Output ▸ Custom… sets: positions in [`PROFILES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CustomOutput {
    /// What the composition is written as.
    pub output: usize,
    /// The device shows the file's numbers as its own (nothing converts them).
    pub preserve_rgb: bool,
    /// What it is shown on.
    pub simulation: usize,
}

/// The profiles of Simulate Output ▸ Custom…: those of Project Settings and the devices
/// of the presets.
pub(crate) const PROFILES: [&str; 13] = [
    WORKING_SPACE,
    SRGB,
    "HDTV (Rec. 709)",
    "SDTV NTSC",
    "SDTV PAL",
    LEGACY_MAC,
    "Rec.709 Gamma 2.4",
    "Rec.2020 Gamma 2.4",
    "Adobe RGB (1998)",
    "image P3",
    DCI_P3,
    "ProPhoto RGB",
    "ACEScg ACES Working Space AMPAS S-2014-004",
];
/// The project's own, whatever it is.
pub(crate) const WORKING_SPACE: &str = "Working Space";
const SRGB: &str = "sRGB IEC61966-2.1";
const LEGACY_MAC: &str = "Legacy Macintosh RGB (Gamma 1.8)";
const DCI_P3: &str = "DCI-P3";

/// The space of `PROFILES[i]` in a project of the space `working`.
fn profile(i: usize, working: &ColorSpace) -> Option<ColorSpace> {
    Some(match *PROFILES.get(i)? {
        WORKING_SPACE => working.clone(),
        "SDTV NTSC" => SimulateOutput::Ntsc.output()?.0,
        "SDTV PAL" => SimulateOutput::Pal.output()?.0,
        LEGACY_MAC => builtin::GAMMA18,
        DCI_P3 => builtin::DCI_P3,
        name => bae_color::ae_working_space(name)?,
    })
}

/// The space of the screen, as Simulate Output ▸ Custom… names it.
pub(crate) fn monitor_profile() -> &'static str {
    match extended_display() {
        Some(ExtendedDisplay::DisplayP3) => "Display P3",
        _ => SRGB,
    }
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
            Self::None | Self::Custom(_) => return None,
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

    /// From the values of `buffer` in a project of `working` to those of `screen`; `None`:
    /// nothing is simulated.
    fn on(
        self,
        buffer: &ColorSpace,
        working: &WorkingSpace,
        screen: &ColorSpace,
    ) -> Option<ColorTransform> {
        if let Self::Custom(custom) = self {
            let working = working.space.clone().unwrap_or(builtin::SRGB);
            let output = profile(custom.output, &working)?;
            let device = profile(custom.simulation, &working)?;
            // Neither the file nor the device has more than its profile holds.
            let holds = ColorOp::Clamp { min: 0.0, max: 1.0 };
            let mut t = buffer.transform_to(&output).ok()?;
            t.push(holds.clone());
            if !custom.preserve_rgb {
                t = t.then(&output.transform_to(&device).ok()?);
                t.push(holds);
            }
            return Some(t.then(&device.transform_to(screen).ok()?));
        }
        let (output, shown_as) = self.output()?;
        let shown = shown_as.unwrap_or_else(|| output.clone());
        let t = buffer.transform_to(&output).ok()?;
        Some(t.then(&shown.transform_to(screen).ok()?))
    }
}

/// The window's own space.
fn space_of(extended: ExtendedDisplay) -> ColorSpace {
    match extended {
        ExtendedDisplay::LinearSrgb => builtin::SRGB_LINEAR,
        ExtendedDisplay::DisplayP3 => builtin::DISPLAY_P3,
    }
}

static EXTENDED: Mutex<Option<ExtendedDisplay>> = Mutex::new(None);

/// A window of the shell is in its display's extended range (`Some`) or all are in SDR:
/// viewers then render float frames in that space
/// ([`bae_render::Renderer::set_extended_output`]). Whether that is new.
pub(crate) fn set_extended_display(space: Option<ExtendedDisplay>) -> bool {
    std::mem::replace(&mut *EXTENDED.lock().unwrap(), space) != space
}

/// The window's extended space, `None` in SDR.
pub(crate) fn extended_display() -> Option<ExtendedDisplay> {
    *EXTENDED.lock().unwrap()
}

/// Buffer values → display for a project with `working` settings, into
/// `extended` when the window is in the display's extended range.
fn transform(
    working: WorkingSpace,
    view: &str,
    managed: bool,
    simulate: SimulateOutput,
    extended: Option<ExtendedDisplay>,
) -> Option<ColorTransform> {
    if working.ocio.is_some() {
        // A display's numbers: the monitor's own, whatever display it is, as in AE.
        let seen = managed.then(|| through(&working, view)).flatten();
        let window = extended.map(|e| builtin::SRGB.transform_to(&space_of(e)));
        let window = window.and_then(Result::ok).unwrap_or_default();
        let t = seen.unwrap_or_default().then(&window);
        return (!t.is_identity()).then_some(t);
    }
    if let Some(extended) = extended {
        // The window wants its own encoding: unmanaged numbers (or with
        // display colour management off) count as sRGB, as they are shown
        // on an SDR display.
        let buffer = (working.is_managed() && managed)
            .then(|| working.profile_space())
            .flatten()
            .unwrap_or(builtin::SRGB);
        let target = space_of(extended);
        let t = match simulate {
            SimulateOutput::None => buffer.transform_to(&target).ok()?,
            simulate => simulate.on(&buffer, &working, &target)?,
        };
        return (!t.is_identity()).then_some(t);
    }
    if !working.is_managed() || !managed {
        return None;
    }
    let display = DisplayTarget::default();
    let t = match simulate {
        SimulateOutput::None => ColorContext::new(working)
            .with_display(display)
            .display_transform()
            .ok()?,
        simulate => simulate.on(&working.profile_space()?, &working, &display.monitor)?,
    };
    (!t.is_identity()).then_some(t)
}

/// `working` seen through the project's display and view (Project Settings ▸ Display Color
/// Space). `None`: there is none, or BAE cannot draw it: the numbers are shown.
fn through(working: &WorkingSpace, view: &str) -> Option<ColorTransform> {
    let config = bae_color::ocio::config(working.ocio.as_deref()?).ok()?;
    config.seen(&working.space.as_ref()?.name, view)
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
    let view = match &working.ocio {
        Some(_) => bae_motion::project_settings::display_color_space(stage),
        None => String::new(),
    };
    // (A configuration that was read again may have another view of the name.)
    let read = working.ocio.as_ref().map(|_| bae_color::ocio::times_read());
    let key = |extended: Option<ExtendedDisplay>| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&working, managed, simulate, extended, &view, read).hash(&mut h);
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
                    transform(working.clone(), &view, managed, simulate, Some(space)).map(Arc::new),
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
            transform(working, &view, managed, simulate, None).map(Arc::new),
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

/// The viewers' colors are everybody's, also those of the tests that run at the same time:
/// one that changes them does it alone, one that looks at pictures while they stay.
#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

    static TURN: RwLock<()> = RwLock::new(());

    /// Until it is dropped; then the numbers are shown as they are again.
    #[must_use]
    pub(crate) struct Changes(#[expect(dead_code, reason = "held")] RwLockWriteGuard<'static, ()>);

    impl Drop for Changes {
        fn drop(&mut self) {
            *super::cell().lock().unwrap_or_else(PoisonError::into_inner) = (0, None);
        }
    }

    pub(crate) fn changes() -> Changes {
        Changes(TURN.write().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) type Stay = Rc<RwLockReadGuard<'static, ()>>;

    /// Until all that this thread has of them are dropped.
    pub(crate) fn stay() -> Stay {
        thread_local! {
            static HELD: RefCell<Weak<RwLockReadGuard<'static, ()>>> = const { RefCell::new(Weak::new()) };
        }
        HELD.with_borrow_mut(|held| {
            held.upgrade().unwrap_or_else(|| {
                let now = Rc::new(TURN.read().unwrap_or_else(PoisonError::into_inner));
                *held = Rc::downgrade(&now);
                now
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(name: &str, linearize: bool) -> WorkingSpace {
        WorkingSpace::from_ae_project(name, linearize, false)
    }

    #[test]
    fn unmanaged_or_off_shows_the_numbers() {
        assert!(transform(ws("", false), "", true, SimulateOutput::None, None).is_none());
        assert!(
            transform(
                ws("HDTV (Rec. 709)", false),
                "",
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
                "",
                true,
                SimulateOutput::None,
                None
            )
            .is_none()
        );
    }

    /// A project of OCIO is seen through its display and view, as After Effects 26.2.1 draws it,
    /// not with display color management off, and as its numbers without a view.
    #[test]
    fn ocio_projects_are_seen_through_their_view() {
        let working = || WorkingSpace::of_ocio("ACES 1.2", "ACES/ACES - ACEScg");
        let none = SimulateOutput::None;
        let near = |t: ColorTransform, wanted: [f32; 3]| {
            let got = t.apply([0.18, 0.5, 0.9]);
            let all = got.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-3);
            assert!(all, "{got:?}, {wanted:?}");
        };
        let shown = transform(working(), "ACES/sRGB", true, none, None).unwrap();
        near(shown, [0.0, 0.6657, 0.8031]);
        assert!(transform(working(), "ACES/sRGB", false, none, None).is_none());
        for view in ["", "ACES/Nowhere"] {
            assert!(transform(working(), view, true, none, None).is_none());
        }
        // In the window's extended range: the light of those numbers.
        let light = Some(ExtendedDisplay::LinearSrgb);
        let shown = transform(working(), "ACES/sRGB", true, none, light).unwrap();
        near(shown, [0.0, 0.4006, 0.6090]);
    }

    #[test]
    fn managed_projects_convert_to_the_display() {
        // Linearized sRGB: linear 0.5 is shown encoded (≈ 0.735).
        let t = transform(
            ws("sRGB IEC61966-2.1", true),
            "",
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
            "",
            true,
            SimulateOutput::LegacyMac,
            None,
        )
        .unwrap();
        assert!(mac.apply([0.5; 3])[0] > 0.55);
        // Every working space of Project Settings resolves.
        for name in &bae_motion::project_settings::WORKING_SPACES[1..] {
            assert!(bae_color::ae_working_space(name).is_some(), "{name}");
        }
    }

    /// Simulate Output ▸ Custom…: what the presets do, and what a device cannot show.
    #[test]
    fn a_custom_output_is_simulated() {
        let at = |name: &str| PROFILES.iter().position(|p| *p == name).unwrap();
        let shown = |working: &str, simulate, v: [f32; 3]| {
            let t = transform(ws(working, false), "", true, simulate, None);
            t.map_or(v, |t| t.apply(v))
        };
        let custom = |output: &str, preserve_rgb, simulation: &str| {
            SimulateOutput::Custom(CustomOutput {
                output: at(output),
                preserve_rgb,
                simulation: at(simulation),
            })
        };
        let near = |a: [f32; 3], b: [f32; 3]| {
            assert!(
                a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3),
                "{a:?} {b:?}"
            );
        };
        for (i, name) in PROFILES.iter().enumerate() {
            assert!(profile(i, &builtin::SRGB).is_some(), "{name}");
        }
        let v = [0.5, 0.25, 0.75];
        // The presets, chosen by hand.
        near(
            shown(SRGB, custom(SRGB, true, LEGACY_MAC), v),
            shown(SRGB, SimulateOutput::LegacyMac, v),
        );
        near(
            shown(SRGB, custom(WORKING_SPACE, false, WORKING_SPACE), v),
            v,
        );
        near(
            shown(SRGB, custom("SDTV NTSC", false, "SDTV NTSC"), v),
            shown(SRGB, SimulateOutput::Ntsc, v),
        );
        // Converted, a colour both have looks the same; its numbers alone do not.
        near(shown(SRGB, custom("Adobe RGB (1998)", false, SRGB), v), v);
        let numbers = shown(SRGB, custom("Adobe RGB (1998)", true, SRGB), v);
        assert!((numbers[0] - v[0]).abs() > 0.01, "{numbers:?}");
        // The green of a wide space on an sRGB device is that of the device.
        let green = shown(
            "ProPhoto RGB",
            custom("ProPhoto RGB", false, SRGB),
            [0.0, 1.0, 0.0],
        );
        near(green, [0.0, 1.0, 0.0]);
    }

    /// In the display's extended range the frame ends in the window's
    /// space: sRGB numbers become linear, super-whites stay above 1, and an
    /// unmanaged project counts as sRGB.
    #[test]
    fn hdr_frames_end_in_the_windows_extended_space() {
        let linear = Some(ExtendedDisplay::LinearSrgb);
        let t = transform(ws("", false), "", true, SimulateOutput::None, linear).unwrap();
        assert!((t.apply([0.5; 3])[0] - 0.2140).abs() < 1e-3);
        assert!(t.apply([1.5; 3])[0] > 1.5);
        // A linearized sRGB project is already linear: nothing to do.
        assert!(
            transform(
                ws("sRGB IEC61966-2.1", true),
                "",
                true,
                SimulateOutput::None,
                linear
            )
            .is_none()
        );
        // Extended Display P3: sRGB grey stays grey.
        let p3 = transform(
            ws("sRGB IEC61966-2.1", false),
            "",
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
