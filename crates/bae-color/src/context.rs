//! Working space, view and display: the colour context of a render.
//!
//! [`ColorContext`] is what the render graph (04) needs per frame:
//!
//! * [`ColorContext::input_transform`] (via [`crate::interpret`]) — footage →
//!   buffer values, applied when a footage texture enters the graph;
//! * [`WorkingSpace::blend_space`] / [`WorkingSpace::blend_gamma`] —
//!   how layer blending treats the buffer values (AE's two modes, below);
//! * [`ColorContext::display_transform`] — buffer → swapchain, applied in the
//!   final viewer pass (never baked into cached frames, AE-CMP-457);
//! * [`ColorContext::output_transform`] — buffer → output file space (render
//!   queue, AE-CMP-456).
//!
//! # AE's two blending models
//!
//! * **Non-linear blending (AE default).** Buffers hold the working space's
//!   *encoded* values (e.g. sRGB-encoded); blend modes, opacity and effects
//!   operate on those numbers. [`BlendSpace::Stored`].
//! * **Linearize Working Space.** Buffers hold *linear* values in the working
//!   primaries; everything (blending, resampling, blur …) is linear.
//!   [`BlendSpace::LinearBuffers`]: the buffer space itself is linear, so
//!   blending needs no extra conversion.
//! * **Blend Colors Using 1.0 Gamma** (without linearize). Buffers stay
//!   encoded, only layer blending happens in linear light: decode both inputs,
//!   blend, re-encode. [`BlendSpace::LinearBlend`] with the power of
//!   [`WorkingSpace::blend_gamma`]. With colour management off, and with an
//!   sRGB working space, AE uses a pure gamma 2.2 for this (AE-CMP-452;
//!   measured in AE 26.2: 50 % white over red gives 0.7297, not the sRGB
//!   curve's 0.7354).

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::ColorError;
use crate::math::{self, Affine};
use crate::primaries::{Adaptation, Chromaticities, white};
use crate::space::{ColorSpace, ColorSpaceKind, Encoding, builtin};
use crate::transfer::TransferFunction;
use crate::transform::{ColorOp, ColorTransform};

/// AE `Project.workingGamma` with colour management off (Working Color Space =
/// None): the gamma footage of linear light is encoded with, and 32-bit files
/// are decoded with ([`crate::interpret::input_transform`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnmanagedGamma {
    /// 2.2.
    G22,
    /// 2.4, a new project's.
    #[default]
    G24,
    /// OCIO color management: files' numbers are the working space's.
    Ocio,
}

impl UnmanagedGamma {
    /// The curve AE takes it for (measured in AE 26.2.1): "2.2" is the sRGB
    /// curve, 2.4 a pure power.
    pub fn curve(self) -> TransferFunction {
        match self {
            UnmanagedGamma::G22 => TransferFunction::Srgb,
            UnmanagedGamma::G24 => TransferFunction::Gamma(2.4),
            UnmanagedGamma::Ocio => TransferFunction::Linear,
        }
    }
}

/// AE's working space names (Project Settings ▸ Working Space, as an .aep
/// stores them) → colour spaces; other names are tried as colour space ids.
pub fn ae_working_space(name: &str) -> Option<ColorSpace> {
    let p3 = |id: &'static str, name: &'static str, gamma| {
        let curve = TransferFunction::Gamma(gamma);
        ColorSpace::rgb(id, name, Encoding::Sdr, Chromaticities::P3_D65, curve)
    };
    Some(match name {
        "sRGB IEC61966-2.1" => builtin::SRGB,
        "HDTV (Rec. 709)" => builtin::REC709,
        "Rec.709 Gamma 2.4" => builtin::REC709_GAMMA24,
        "Rec.2020 Gamma 2.4" => builtin::REC2020_GAMMA24,
        "Adobe RGB (1998)" => builtin::ADOBE_RGB,
        "image P3" => builtin::DISPLAY_P3,
        "ProPhoto RGB" => ColorSpace::custom_rgb(
            "prophoto",
            "ProPhoto RGB",
            Chromaticities {
                red: [0.7347, 0.2653],
                green: [0.1596, 0.8404],
                blue: [0.0366, 0.0001],
                white: crate::primaries::white::D50,
            },
            TransferFunction::Gamma(1.8),
        ),
        "P3 D65 Gamma 2.6" => p3("p3-d65-gamma26", "P3 D65 Gamma 2.6", 2.6),
        "P3 D65 Gamma 2.4" => p3("p3-d65-gamma24", "P3 D65 Gamma 2.4", 2.4),
        "Rec.2100 PQ" => builtin::REC2100_PQ,
        "Rec.2100 HLG W100" => builtin::REC2100_HLG,
        "ACEScct" => builtin::ACESCCT,
        n if n.starts_with("ACEScg") => builtin::ACESCG,
        n if n.starts_with("ocio:") => return crate::ocio::space(n),
        other => return builtin::by_id(other),
    })
}

/// The configuration and the working space of a project OCIO manages the colours of, for effects
/// that choose from the configuration's spaces.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OcioProject {
    /// [`crate::ocio::config`]'s name.
    pub configuration: String,
    /// The working space's name; empty: none.
    pub working: String,
    /// [`crate::ocio::times_read`]: made of what was read then.
    pub read: u64,
}

/// By what a file says its colours, for [`WorkingSpace::take`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Described {
    /// An ICC profile, or nothing (then it is sRGB).
    Profile,
    /// The code points of H.273: videos, PNG with `cICP`.
    Codes,
    /// Floats of linear light: EXR.
    Light,
}

/// From the light of a display (1.0 is the white of SDR) to the one of the scene, as AE
/// has it for files that are `described` so (measured in AE 26.2.1, ACEScct): the space
/// it is done in, and what is done to each channel.
fn to_scene(media: &ColorSpace, described: Described) -> (ColorSpace, Vec<ColorOp>) {
    use TransferFunction as T;
    let light = media.linearized().unwrap_or_else(|| media.clone());
    match (described, media.transfer()) {
        // "Compensate for Scene-referred Profiles": the curve of sRGB against the one of
        // a video camera, always with the primaries of Rec. 709.
        (Described::Light, _) => {
            let curves = vec![ColorOp::Encode(T::Srgb), ColorOp::Decode(T::Rec709)];
            (builtin::SRGB_LINEAR, curves)
        }
        // BT.2100: PQ's light of the scene is that of a camera of BT.709 shown with a
        // gamma of 2.4.
        (_, Some(T::Pq)) => {
            let curves = vec![ColorOp::Encode(T::Gamma(2.4)), ColorOp::Decode(T::Rec709)];
            (light, curves)
        }
        // The system gamma of a display of 1000 cd/m².
        _ => (light, vec![ColorOp::Encode(T::Gamma(1.2))]),
    }
}

/// How layer blending treats buffer values. See the module docs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendSpace {
    /// Blend the stored (encoded) values (AE default).
    #[default]
    Stored,
    /// Buffers are linear ("Linearize Working Space"); blend the stored values.
    LinearBuffers,
    /// Buffers are encoded; blending decodes to linear and re-encodes ("Blend
    /// Colors Using 1.0 Gamma").
    LinearBlend,
}

/// Project colour settings (AE Project Settings > Color, Adobe engine), as
/// stored on the `/project` prim (`working_space`, `linearize`,
/// `blend_colors_using_gamma_1`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WorkingSpace {
    /// The working space; `None` = AE "None" (colour management off).
    pub space: Option<ColorSpace>,
    /// "Linearize Working Space" (unmanaged: only files of linear light, which
    /// then keep their numbers).
    pub linearize: bool,
    /// "Blend Colors Using 1.0 Gamma" (ignored when linearized).
    pub blend_gamma_1: bool,
    /// Working gamma when unmanaged.
    pub unmanaged_gamma: UnmanagedGamma,
    /// The configuration of a project whose colours OCIO manages ([`crate::ocio::config`]).
    pub ocio: Option<String>,
    /// AE's "Compensate for Scene-referred Profiles" is off (it is on in a new project).
    pub uncompensated: bool,
}

impl WorkingSpace {
    /// Colour management off (AE default for new projects).
    pub fn unmanaged() -> Self {
        Self::default()
    }

    /// A managed working space with AE's default (non-linear) blending.
    pub fn managed(space: ColorSpace) -> Self {
        WorkingSpace {
            space: Some(space),
            ..Self::default()
        }
    }

    /// With "Linearize Working Space".
    pub fn linearized(mut self, on: bool) -> Self {
        self.linearize = on;
        self
    }

    /// With "Blend Colors Using 1.0 Gamma".
    pub fn blend_gamma_1(mut self, on: bool) -> Self {
        self.blend_gamma_1 = on;
        self
    }

    /// From the `/project` prim attributes. `working_space` is a colour space
    /// id (empty = None), resolved with `resolve` (e.g. [`builtin::by_id`] or an
    /// OCIO config).
    pub fn from_project_attrs(
        working_space: &str,
        linearize: bool,
        blend_colors_using_gamma_1: bool,
        resolve: impl Fn(&str) -> Option<ColorSpace>,
    ) -> Result<Self, ColorError> {
        let space = if working_space.is_empty() {
            None
        } else {
            Some(
                resolve(working_space)
                    .ok_or_else(|| ColorError::UnknownSpace(working_space.to_string()))?,
            )
        };
        Ok(WorkingSpace {
            space,
            linearize,
            blend_gamma_1: blend_colors_using_gamma_1,
            unmanaged_gamma: UnmanagedGamma::default(),
            ocio: None,
            uncompensated: false,
        })
    }

    /// Of a project with the JSON of its colour engine ([`crate::ocio::Management`]) and working
    /// space, where OCIO is the engine. Asked for each layer of a frame: the last answer is kept.
    pub fn of_management(json: &str, working_space: &str) -> Option<Self> {
        type Last = (String, String, u64, WorkingSpace);
        static LAST: Mutex<Option<Last>> = Mutex::new(None);
        // (As After Effects and BAE write it. A project of Adobe's engine ends here.)
        if !json.contains(r#""colorManagementSystem":1"#) {
            return None;
        }
        let read = |config: &str| {
            // (Reads a file again that has changed.)
            let _ = crate::ocio::config(config);
            crate::ocio::times_read()
        };
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, name, times, space)) = &*last
            && of == json
            && name == working_space
            && space.ocio.as_deref().map(read) == Some(*times)
        {
            return Some(space.clone());
        }
        let colors = crate::ocio::Management::of(json);
        let space = Self::of_ocio(colors.configuration(), working_space);
        let times = crate::ocio::times_read();
        *last = Some((json.into(), working_space.into(), times, space.clone()));
        Some(space)
    }

    /// Of a project whose colours OCIO manages by `config`: its working space as After Effects
    /// calls it (empty = None). Numbers are blended as they are. Without the configuration, or
    /// without such a space in it, files' numbers are the picture's.
    pub fn of_ocio(config: &str, working_space: &str) -> Self {
        let found = crate::ocio::config(config).ok();
        let space = found.and_then(|c| {
            let space = c.labelled(working_space)?;
            c.color_space(&space.name).ok()
        });
        WorkingSpace {
            space: space.filter(|_| !working_space.is_empty()),
            unmanaged_gamma: UnmanagedGamma::Ocio,
            ocio: Some(config.to_owned()),
            ..Self::default()
        }
    }

    /// From an AE project's settings: the working space by AE's name
    /// ([`ae_working_space`]; empty = None). An unknown name is unmanaged.
    pub fn from_ae_project(name: &str, linearize: bool, blend_colors_using_gamma_1: bool) -> Self {
        Self::from_project_attrs(
            name,
            linearize,
            blend_colors_using_gamma_1,
            ae_working_space,
        )
        .unwrap_or_else(|_| Self::unmanaged().blend_gamma_1(blend_colors_using_gamma_1))
    }

    /// What effects are told of a project OCIO manages the colours of. (Kept for good: a frame's
    /// steps pass it on by the hundred, and there is one for each configuration and working
    /// space that was ever open.)
    pub fn ocio_project(&self) -> Option<&'static OcioProject> {
        static ALL: Mutex<Vec<&'static OcioProject>> = Mutex::new(Vec::new());
        let working = self.space.as_ref().map_or("", |s| s.name.as_ref());
        let (configuration, read) = (self.ocio.as_deref()?, crate::ocio::times_read());
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        let is = |p: &&&OcioProject| {
            p.configuration == configuration && p.working == working && p.read == read
        };
        if let Some(project) = all.iter().find(is) {
            return Some(project);
        }
        let project: &'static OcioProject = Box::leak(Box::new(OcioProject {
            configuration: configuration.to_owned(),
            working: working.to_owned(),
            read,
        }));
        all.push(project);
        Some(project)
    }

    /// `true` when colour management is on.
    pub fn is_managed(&self) -> bool {
        self.space.is_some()
    }

    /// The space render buffers hold: the working space, or its linear version
    /// with "Linearize Working Space". `None` when unmanaged (buffers hold the
    /// footage numbers as they are).
    pub fn buffer_space(&self) -> Option<ColorSpace> {
        let space = self.space.as_ref()?;
        if self.linearize {
            Some(space.linearized().unwrap_or_else(|| space.clone()))
        } else {
            Some(space.clone())
        }
    }

    /// The space of the buffers, as AE has it where an ICC profile is on the other side:
    /// displays, images. To ACEScct such a colour comes with its white of D65 as it is,
    /// not adapted to the white of ACES (measured in AE 26.2.1: the white of an sRGB
    /// image is 0.9774, 1.0027, 1.0790 there, and goes back to white).
    pub fn profile_space(&self) -> Option<ColorSpace> {
        let buffer = self.buffer_space()?;
        if self.space != Some(builtin::ACESCCT) {
            return Some(buffer);
        }
        let ap0 = Chromaticities::ACES_AP0;
        let adapt = Adaptation::Bradford.matrix(white::D65, ap0.white);
        let light = math::mul(&ap0.xyz_to_rgb(), &math::mul(&adapt, &ap0.rgb_to_xyz()));
        let adapted = ColorTransform::from_ops([ColorOp::Matrix(Affine::from_mat3(light))]);
        Some(ColorSpace {
            id: format!("{}~profile", buffer.id).into(),
            kind: ColorSpaceKind::Transform {
                to_reference: buffer.to_reference().then(&adapted),
                from_reference: None,
            },
            ..buffer
        })
    }

    /// The colours of a file of the space `media` → buffer values.
    pub(crate) fn take(
        &self,
        media: &ColorSpace,
        described: Described,
    ) -> Result<ColorTransform, ColorError> {
        let (Some(space), Some(buffer)) = (&self.space, self.buffer_space()) else {
            return Ok(ColorTransform::identity());
        };
        // Its own colours stay as they are.
        let same = media.same_definition(space)
            || media.is_data()
            || (media.is_linear() && media.gamut() == space.gamut());
        if same || *space != builtin::ACESCCT {
            return media.transform_to(&buffer);
        }
        if described == Described::Profile {
            return media.transform_to(&self.profile_space().unwrap_or(buffer));
        }
        if described == Described::Light && self.uncompensated {
            return media.transform_to(&buffer);
        }
        if *media == builtin::REC2100_HLG {
            // It is light of the scene; the white of SDR is 100 cd/m² of 1000.
            let white = 0.1_f64.powf(1.0 / 1.2);
            let scene = ColorTransform::from_ops([
                ColorOp::Decode(TransferFunction::Hlg),
                ColorOp::Matrix(Affine::scale([1.0 / white; 3])),
            ]);
            return Ok(scene.then(&builtin::REC2020_LINEAR.transform_to(&buffer)?));
        }
        let (light, curves) = to_scene(media, described);
        let to_light = media.transform_to(&light)?;
        let to_scene = to_light.then(&ColorTransform::from_ops(curves));
        Ok(to_scene.then(&light.transform_to(&buffer)?))
    }

    /// Whether effects take colours to light with a power of 2.2, not 2.4: no
    /// working space, and the working gamma of older projects.
    pub fn effects_at_gamma_22(&self) -> bool {
        self.space.is_none() && self.unmanaged_gamma == UnmanagedGamma::G22
    }

    /// How blending treats buffer values.
    pub fn blend_space(&self) -> BlendSpace {
        let buffers_linear = self.buffer_space().is_some_and(|s| s.is_linear());
        if buffers_linear {
            BlendSpace::LinearBuffers
        } else if self.blend_gamma_1 {
            BlendSpace::LinearBlend
        } else {
            BlendSpace::Stored
        }
    }

    /// The power of [`BlendSpace::LinearBlend`] (`None` otherwise): blending
    /// raises straight colour to it, blends, and raises the result to its
    /// inverse. A pure-gamma working space blends with its own gamma; the
    /// others (sRGB measured in AE 26.2) and unmanaged projects with 2.2.
    pub fn blend_gamma(&self) -> Option<f64> {
        if self.blend_space() != BlendSpace::LinearBlend {
            return None;
        }
        Some(match self.buffer_space().and_then(|s| s.transfer()) {
            Some(TransferFunction::Gamma(g)) => g,
            // Measured in AE 26.2.1 (50 % white over 0.2, 0.6, 0.9).
            Some(TransferFunction::Pq) => 8.76,
            Some(TransferFunction::Hlg) => 5.655,
            Some(TransferFunction::AcesCct) => 11.545,
            Some(_) => 2.2,
            // Whatever the working gamma is.
            None => 2.2,
        })
    }
}

/// What the viewer does between buffer values and the display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ViewTransform {
    /// AE "Use Display Color Management" off: buffer numbers are shown as if
    /// they were the monitor's own encoded values.
    Raw,
    /// Colorimetric conversion buffer → display (AE "Use Display Color
    /// Management" on, the default).
    #[default]
    Colorimetric,
}

/// How the swapchain stores what the final shader writes. Chosen by the
/// platform layer (bae-gpu's `SurfaceInfo`) — bae-color only describes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceEncoding {
    /// Unorm, non-sRGB format: the shader writes monitor-encoded values.
    Direct,
    /// `*UnormSrgb` format: the hardware applies the sRGB curve on write, so the
    /// shader writes sRGB-decoded monitor values.
    HardwareSrgb,
    /// Float swapchain in an extended linear space (macOS EDR / Windows scRGB:
    /// linear sRGB primaries; `ExtendedDisplayP3`: linear P3). 1.0 = SDR white,
    /// values above 1 use the HDR headroom, negatives express wide gamut.
    ExtendedLinear(ColorSpace),
    /// HDR10 swapchain (BT.2100 PQ, Rec.2020 primaries).
    Pq,
}

/// The display a viewer draws to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DisplayTarget {
    /// The monitor's native space (from the OS display profile: ColorSync on
    /// macOS, Advanced Color on Windows — provided by the platform layer).
    pub monitor: ColorSpace,
    /// Swapchain storage.
    pub surface: SurfaceEncoding,
    /// Brightest displayable value relative to SDR white (1.0 for SDR, the EDR
    /// headroom on macOS).
    pub headroom: f32,
}

impl Eq for DisplayTarget {}

impl Hash for DisplayTarget {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.monitor.hash(state);
        self.surface.hash(state);
        self.headroom.to_bits().hash(state);
    }
}

impl Default for DisplayTarget {
    fn default() -> Self {
        Self::sdr(builtin::SRGB, false)
    }
}

impl DisplayTarget {
    /// An SDR display. `hardware_srgb`: the swapchain format is `*UnormSrgb`.
    pub fn sdr(monitor: ColorSpace, hardware_srgb: bool) -> Self {
        DisplayTarget {
            monitor,
            surface: if hardware_srgb {
                SurfaceEncoding::HardwareSrgb
            } else {
                SurfaceEncoding::Direct
            },
            headroom: 1.0,
        }
    }

    /// macOS EDR / Windows scRGB: `Rgba16Float` with extended linear sRGB.
    pub fn extended_linear_srgb(monitor: ColorSpace, headroom: f32) -> Self {
        DisplayTarget {
            monitor,
            surface: SurfaceEncoding::ExtendedLinear(builtin::SRGB_LINEAR),
            headroom: headroom.max(1.0),
        }
    }

    /// `Rgba16Float` with extended linear Display P3.
    pub fn extended_linear_p3(monitor: ColorSpace, headroom: f32) -> Self {
        DisplayTarget {
            monitor,
            surface: SurfaceEncoding::ExtendedLinear(builtin::P3_D65_LINEAR),
            headroom: headroom.max(1.0),
        }
    }

    /// HDR10 (PQ) swapchain.
    pub fn hdr10(headroom: f32) -> Self {
        DisplayTarget {
            monitor: builtin::REC2100_PQ,
            surface: SurfaceEncoding::Pq,
            headroom: headroom.max(1.0),
        }
    }

    /// `true` when values above SDR white are visible.
    pub fn is_hdr(&self) -> bool {
        self.headroom > 1.0
    }

    /// `src` (colorimetric) → what the shader must write.
    fn transform_from(&self, src: &ColorSpace) -> Result<ColorTransform, ColorError> {
        Ok(match &self.surface {
            SurfaceEncoding::Direct => src.transform_to(&self.monitor)?,
            SurfaceEncoding::HardwareSrgb => {
                src.transform_to(&self.monitor)?
                    .then(&ColorTransform::from_ops([ColorOp::Decode(
                        TransferFunction::Srgb,
                    )]))
            }
            SurfaceEncoding::ExtendedLinear(space) => src.transform_to(space)?,
            SurfaceEncoding::Pq => src.transform_to(&builtin::REC2100_PQ)?,
        })
    }
}

/// The colour context of a render: working space, view and display.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ColorContext {
    /// Project working space settings.
    pub working: WorkingSpace,
    /// Viewer transform.
    pub view: ViewTransform,
    /// Display.
    pub display: DisplayTarget,
}

impl ColorContext {
    /// A context with the given working space, colorimetric view and an sRGB display.
    pub fn new(working: WorkingSpace) -> Self {
        ColorContext {
            working,
            ..Self::default()
        }
    }

    /// With a view transform.
    pub fn with_view(mut self, view: ViewTransform) -> Self {
        self.view = view;
        self
    }

    /// With a display.
    pub fn with_display(mut self, display: DisplayTarget) -> Self {
        self.display = display;
        self
    }

    /// Footage in `footage_space` → buffer values. Unmanaged projects pass
    /// numbers through. Prefer [`crate::interpret::input_transform`], which
    /// also applies the footage's Interpret Footage settings.
    pub fn input_transform(
        &self,
        footage_space: &ColorSpace,
    ) -> Result<ColorTransform, ColorError> {
        match self.working.buffer_space() {
            Some(buffer) => footage_space.transform_to(&buffer),
            None => Ok(ColorTransform::identity()),
        }
    }

    /// Buffer values → swapchain values for the viewer.
    pub fn display_transform(&self) -> Result<ColorTransform, ColorError> {
        let managed = self.view == ViewTransform::Colorimetric;
        let src = match self.working.profile_space() {
            Some(buffer) if managed => buffer,
            // Unmanaged or "display colour management" off: the numbers are the
            // monitor's own values.
            _ => self.display.monitor.clone(),
        };
        self.display.transform_from(&src)
    }

    /// The output module's default colour space (AE: "Working Color Space"):
    /// the working space *without* linearization — AE converts linearized
    /// buffers back to the working space's curve when writing files (measured
    /// in AE 26.2). `None` when unmanaged.
    pub fn default_output_space(&self) -> Option<ColorSpace> {
        self.working.space.clone()
    }

    /// Buffer values → linear light, what files of float pixels hold (AE's
    /// output modules: Convert To Linear Light "On for 32 bpc"). An unmanaged
    /// project's numbers are encoded with its working gamma.
    pub fn linear_output_transform(&self) -> Result<ColorTransform, ColorError> {
        match self.default_output_space() {
            Some(space) => self.output_transform(&space.linearized().unwrap_or(space)),
            None if self.working.linearize => Ok(ColorTransform::identity()),
            None => Ok(ColorTransform::from_ops([ColorOp::Decode(
                self.working.unmanaged_gamma.curve(),
            )])),
        }
    }

    /// Buffer values → an output file's colour space (render queue). Unmanaged
    /// projects write numbers unchanged.
    pub fn output_transform(&self, output: &ColorSpace) -> Result<ColorTransform, ColorError> {
        match self.working.buffer_space() {
            Some(buffer) => buffer.transform_to(output),
            None => Ok(ColorTransform::identity()),
        }
    }

    /// Converts one working-space colour (a colour property / picker value,
    /// interpreted in the working space as AE does, AE-CMP-447) to what the
    /// viewer shows, for UI swatches that must match the image.
    pub fn display_rgb(&self, working_rgb: [f32; 3]) -> Result<[f32; 3], ColorError> {
        Ok(self.display_transform()?.apply(working_rgb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ae_blend_modes() {
        let ws = WorkingSpace::unmanaged();
        assert_eq!(ws.blend_space(), BlendSpace::Stored);
        assert_eq!(ws.blend_gamma(), None);

        let ws = WorkingSpace::unmanaged().blend_gamma_1(true);
        assert_eq!(ws.blend_space(), BlendSpace::LinearBlend);
        assert_eq!(ws.blend_gamma(), Some(2.2));

        let ws = WorkingSpace::managed(builtin::SRGB).blend_gamma_1(true);
        assert_eq!(ws.blend_gamma(), Some(2.2));
        let ws = WorkingSpace::managed(builtin::ADOBE_RGB).blend_gamma_1(true);
        assert_eq!(ws.blend_gamma(), Some(563.0 / 256.0));

        let ws = WorkingSpace::managed(builtin::SRGB)
            .linearized(true)
            .blend_gamma_1(true);
        assert_eq!(ws.blend_space(), BlendSpace::LinearBuffers);
        assert_eq!(ws.blend_gamma(), None);
        assert_eq!(
            ws.buffer_space().unwrap().transfer(),
            Some(TransferFunction::Linear)
        );

        let ws = WorkingSpace::managed(builtin::ACESCG);
        assert_eq!(ws.blend_space(), BlendSpace::LinearBuffers);
    }

    #[test]
    fn project_attrs() {
        let ws = WorkingSpace::from_project_attrs("", false, true, builtin::by_id).unwrap();
        assert!(!ws.is_managed());
        let ws = WorkingSpace::from_project_attrs("acescg", false, false, builtin::by_id).unwrap();
        assert_eq!(ws.space, Some(builtin::ACESCG));
        assert!(WorkingSpace::from_project_attrs("bogus", false, false, builtin::by_id).is_err());
    }

    #[test]
    fn display_transforms() {
        // sRGB working, sRGB monitor, non-sRGB surface: identity.
        let ctx = ColorContext::new(WorkingSpace::managed(builtin::SRGB));
        assert!(ctx.display_transform().unwrap().is_identity());
        // Linearized sRGB working on the same display: one encode.
        let ctx = ColorContext::new(WorkingSpace::managed(builtin::SRGB).linearized(true));
        assert_eq!(
            ctx.display_transform().unwrap().ops(),
            &[ColorOp::Encode(TransferFunction::Srgb)]
        );
        // ... on a hardware-sRGB surface: nothing left to do.
        let ctx = ctx.with_display(DisplayTarget::sdr(builtin::SRGB, true));
        assert!(ctx.display_transform().unwrap().is_identity());
        // Unmanaged on hardware sRGB: numbers must survive the hardware encode.
        let ctx = ColorContext::default().with_display(DisplayTarget::sdr(builtin::SRGB, true));
        assert_eq!(
            ctx.display_transform().unwrap().ops(),
            &[ColorOp::Decode(TransferFunction::Srgb)]
        );
        // EDR: ACEScg → linear sRGB is one matrix.
        let ctx = ColorContext::new(WorkingSpace::managed(builtin::ACESCG)).with_display(
            DisplayTarget::extended_linear_srgb(builtin::DISPLAY_P3, 2.0),
        );
        assert!(ctx.display_transform().unwrap().as_matrix().is_some());
        // Raw view: monitor numbers.
        let ctx =
            ColorContext::new(WorkingSpace::managed(builtin::ACESCG)).with_view(ViewTransform::Raw);
        assert!(ctx.display_transform().unwrap().is_identity());
    }

    #[test]
    fn linearized_output_returns_to_working_curve() {
        let ctx = ColorContext::new(WorkingSpace::managed(builtin::SRGB).linearized(true));
        let input = ctx.input_transform(&builtin::SRGB).unwrap();
        let output = ctx
            .output_transform(&ctx.default_output_space().unwrap())
            .unwrap();
        assert!(input.then(&output).is_identity());
    }

    #[test]
    fn display_rgb_for_ui() {
        let ctx = ColorContext::new(WorkingSpace::managed(builtin::SRGB).linearized(true));
        let v = ctx
            .display_rgb([0.214_041_14, 0.214_041_14, 0.214_041_14])
            .unwrap();
        assert!((v[0] - 0.5).abs() < 1e-5, "{v:?}");
    }
}
