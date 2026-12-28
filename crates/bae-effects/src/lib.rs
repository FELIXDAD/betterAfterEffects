//! # bae-effects — BAE's built-in effects (workstream 07)
//!
//! After Effects compatible effects on the GPU. Each effect keeps AE's
//! matchName as its document identity and AE's parameter disk ids, names,
//! order, defaults and ranges (`docs/spec/ae/_parts/effects--fx-*.md`), so AE
//! projects map 1:1; the mapping table for the AE importer (15) is
//! `docs/interop/ae-effects.md`.
//!
//! Built-ins go through the plugin interfaces (plugin spec §19), like any
//! third-party effect:
//!
//! * **Declarative WGSL packages** embedded in the binary
//!   (`packages/<id>/bae-plugin.toml` + shaders + `locales/zh-CN.toml`),
//!   loaded with `bae_plugin::DeclarativeEffect::load_builtin`: colour
//!   corrections, generators, transitions — pixel-style ones fuse with
//!   neighbouring pixel effects.
//! * **Rust `bae_render::Effect`s** where the pass structure depends on the
//!   parameters (blur pyramids, iterations) or the effect needs data the
//!   declarative format cannot express ([`effects`]).
//!
//! ```ignore
//! let mut defs = bae_model::EffectRegistry::new();
//! let mut library = bae_render::EffectLibrary::new();
//! bae_effects::register(&mut defs, &mut library);
//! bae_effects::prewarm(&gpu, wgpu::TextureFormat::Rgba16Float)?; // off the UI thread
//! ```
//!
//! [`catalog`] gives names, categories and keywords (English and Chinese) for
//! the Effects & Presets panel. [`Standalone`] renders an effect without the
//! render graph (tests, benchmarks, tools).

#![warn(missing_docs)]

mod ae_sliders;
mod ae_start;
mod ae_static;
mod ae_twirl;
mod blur;
pub mod catalog;
mod categories;
pub use bae_model::effect::exr as exr_controls;
mod common;
mod drawn;
pub mod effects;
pub use categories::matte::fill::content_aware_fill;
mod finite_loops;
mod gpu;
mod ink;
mod kept_colors;
mod module;
mod obsolete;
mod packed;
pub(crate) use packed::wgsl;
mod params;
mod picked;
mod plugin_controls;
pub mod premiere;
#[cfg(windows)]
mod project_warmup;
#[cfg(windows)]
pub use project_warmup::{prepare_distribution, prepare_project};
pub mod profile;
pub mod registries;
mod target;
#[cfg(test)]
mod target_tests;
pub mod transitions;

use std::sync::{Arc, OnceLock};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, EffectRegistry, Value};
use bae_plugin::declarative::DeclarativeEffect;
use bae_plugin::manifest::{ParamType, ShaderStyle};
use bae_render::{Effect, EffectLibrary, EffectParams, GpuImage, IRect, RenderError};

pub use blur::Shape as BlurShape;
pub use catalog::{BoxText, EffectInfo, Form, box_text, category_zh, layer_stage_id};
pub use categories::color::ocio::{embed_color_file, ocio_menu};
pub use categories::controls::is_preset_control;
pub use categories::simulation::{particle_world_projection, particle_world_scene_projection};
pub use effects::blur::BLURRINESS_TO_SIGMA;
pub use effects::color::colorama::{
    output_cycle as colorama_output_cycle, output_cycle_value as colorama_output_cycle_value,
};
pub use effects::color::curve_settings::{self as curves, CurveSettings};
pub use effects::color::hue_saturation::ChannelRange as HueSaturationRange;

/// Effects whose controls show one of several stored sets (AE's Hue/Saturation
/// ranges, Levels' channels): the selector, the data and the shown parameters.
pub fn stored_channels(match_name: &str) -> Option<(u32, u32, std::ops::RangeInclusive<u32>)> {
    match match_name {
        "ADBE HUE SATURATION" => Some((2, 3, 4..=6)),
        "ADBE Easy Levels2" | "ADBE Easy Levels" => Some((1, 2, 3..=7)),
        _ => None,
    }
}

/// The values BAE's numbers in a [`stored_channels`] effect's data keep for
/// slot `slot` (0-based), read at some time; `None` for AE's bytes or no
/// data. While the data is keyframed they are what the controls show.
pub fn stored_shown(match_name: &str, data: Option<&Value>, slot: usize) -> Option<Vec<f64>> {
    if !matches!(data, Some(Value::FloatList(_))) {
        return None;
    }
    match match_name {
        "ADBE HUE SATURATION" => {
            HueSaturationRange::from_value(data).map(|c| c.values[slot.min(6)].to_vec())
        }
        "ADBE Easy Levels2" | "ADBE Easy Levels" => {
            Some(effects::color::levels::channels_in(data)[slot.min(4)].to_vec())
        }
        _ => None,
    }
}

/// A [`stored_channels`] effect's data with slot `slot` (0-based) set to
/// `shown`, as BAE's numbers.
pub fn with_stored(
    match_name: &str,
    data: Option<&Value>,
    slot: usize,
    shown: &[f64],
) -> Option<Value> {
    match match_name {
        "ADBE HUE SATURATION" => {
            let mut c = HueSaturationRange::from_value(data).unwrap_or_default();
            for (k, v) in shown.iter().take(3).enumerate() {
                c.values[slot.min(6)][k] = *v;
            }
            Some(c.to_value())
        }
        "ADBE Easy Levels2" | "ADBE Easy Levels" => {
            Some(effects::color::levels::with_channel(data, slot, shown))
        }
        _ => None,
    }
}

/// The selector of a [`stored_channels`] effect going from `from` to `to`
/// (1-based) while the controls show `shown`: the data to write (none while
/// it is keyframed, as it keeps every slot; else numbers keeping `shown` for
/// `from`), and the values to show for `to`.
pub fn switch_stored_channel(
    match_name: &str,
    data: Option<&Value>,
    keyed: bool,
    from: usize,
    shown: &[f64],
    to: usize,
) -> Option<(Option<Value>, Vec<f64>)> {
    let (from, to) = (from.max(1) - 1, to.max(1) - 1);
    if keyed && let Some(values) = stored_shown(match_name, data, to) {
        return Some((None, values));
    }
    let data = with_stored(match_name, data, from, shown)?;
    let values = stored_shown(match_name, Some(&data), to)?;
    Some((Some(data), values))
}

/// Selective Color's four sliders on top: they show the colour group its menu
/// selects, and Details has every group's. A slider that is set stands for its
/// group (as earlier versions kept it); with all four at 0 Details counts.
#[derive(Clone, Copy, Debug)]
pub struct GroupSliders;

impl GroupSliders {
    /// The menu of colour groups.
    pub const MENU: u32 = 2;
    /// The sliders on top.
    pub const SLIDERS: [u32; 4] = [3, 4, 5, 6];

    /// Those of effect `match_name`, if it has any.
    pub fn of(match_name: &str) -> Option<Self> {
        (match_name == "ADBE SelectiveColor").then_some(Self)
    }

    /// The parameters in Details the sliders show with item `group` (from 1)
    /// of the menu.
    pub fn details(self, group: f64) -> [u32; 4] {
        let first = 9 + 6 * ((group as u32).clamp(1, 9) - 1);
        [0, 1, 2, 3].map(|k| first + k)
    }
}

/// Parameters of an effect as AE keeps what BAE keeps another way, for an AE
/// project; `value`: what the effect has of a parameter, unkeyed.
///
/// - Colorama's preset palettes: choosing one in AE puts its colours into the
///   Output Cycle and leaves the menu at its first item; BAE keeps the choice.
/// - Selective Color's four sliders on top show the colour group Colors
///   selects; AE has every group's in Details, BAE takes the selected one's
///   from the sliders where they are set.
pub fn as_ae_keeps(match_name: &str, value: &dyn Fn(u32) -> Option<Value>) -> Vec<(u32, Value)> {
    let number = |id| value(id).and_then(|v| v.as_f64());
    match match_name {
        "APC Colorama" => match number(10).map(|v| v as i64) {
            Some(preset) if preset > 1 => {
                let stops = colorama_output_cycle(preset, None);
                vec![
                    (10, Value::Float(1.0)),
                    (12, colorama_output_cycle_value(&stops)),
                ]
            }
            _ => Vec::new(),
        },
        "ADBE SelectiveColor" => {
            let shown = GroupSliders::SLIDERS.map(|id| number(id).unwrap_or(0.0));
            if shown == [0.0; 4] {
                return Vec::new();
            }
            let group = number(GroupSliders::MENU).unwrap_or(1.0);
            let details = GroupSliders.details(group).into_iter();
            details.zip(shown.map(Value::Float)).collect()
        }
        _ => Vec::new(),
    }
}

/// The sliders AE sets when the user picks a color for parameter `id` of effect
/// `match_name`: CC Color Neutralizer's red, green and blue of a region, which
/// alone change the picture.
pub fn picked_sliders(
    match_name: &str,
    id: u32,
    [r, g, b, _]: [f64; 4],
) -> Option<[(u32, f64); 3]> {
    if match_name != "CS Color Neutralizer" || !matches!(id, 1 | 7 | 13) {
        return None;
    }
    let mean = (r + g + b) / 3.0;
    let slider = |channel: f64| ((mean - channel) * 150.0).clamp(-100.0, 100.0);
    Some([
        (id + 2, slider(r)),
        (id + 3, slider(g)),
        (id + 4, slider(b)),
    ])
}

pub use categories::simulation::things_asked;
pub use effects::color::lumetri::{
    LumetriCurve, LumetriLut, lumetri_key_edits, lumetri_rgb_points, lumetri_rgb_samples,
    lumetri_rgb_with, prepare_lumetri_lut,
};
pub use effects::temporal::frames_asked;
pub use module::EffectsModule;
pub use picked::picked_colors;
pub use target::{EffectTarget, IMAGE_USAGE, Standalone, TargetEffect};

/// Slider settings used by the Lumetri white balance selector.
pub use effects::color::lumetri::lumetri_white_balance_settings;

/// Plugin id of the built-in effects (`bae.effects/<id>`).
pub const PLUGIN_ID: &str = "bae.effects";

/// The implementation of a built-in effect.
#[derive(Clone)]
pub enum Implementation {
    /// An embedded declarative package (run by `bae-plugin`).
    Declarative(Arc<DeclarativeEffect>),
    /// A Rust effect.
    Rust(Arc<dyn TargetEffect>),
}

impl std::fmt::Debug for Implementation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Implementation::Declarative(_) => f.write_str("Declarative"),
            Implementation::Rust(_) => f.write_str("Rust"),
        }
    }
}

/// A built-in effect: catalog entry and implementation.
#[derive(Clone, Debug)]
pub struct Builtin {
    /// Catalog metadata.
    pub info: EffectInfo,
    /// Implementation.
    pub implementation: Implementation,
    prepare: Option<Prewarm>,
    alias: Option<Arc<obsolete::Alias>>,
}

impl Builtin {
    /// The effect as the render graph sees it.
    pub fn effect(&self) -> Arc<dyn Effect> {
        match &self.alias {
            Some(alias) => alias.clone(),
            None => ink::told(self.plain(), None),
        }
    }

    /// What draws it, without what [`ink`] says of it.
    fn plain(&self) -> Arc<dyn Effect> {
        match &self.implementation {
            Implementation::Declarative(fx) => fx.clone(),
            Implementation::Rust(fx) => fx.clone(),
        }
    }

    /// The definition the app registers: [`Self::def`] with the parameters
    /// AE 26.2 cannot animate marked so (no stopwatch, as in AE), its groups,
    /// sliders and angles starting twirled open or closed as AE's, and its
    /// sliders' ranges, decimals and units as AE shows them.
    pub fn registered_def(&self) -> EffectDef {
        let mut def = self.def().clone();
        ae_start::apply(&mut def);
        ae_static::apply(&mut def);
        ae_twirl::apply(&mut def);
        ae_sliders::apply(&mut def);
        def
    }

    /// The parameter definition.
    pub fn def(&self) -> &EffectDef {
        if let Some(alias) = &self.alias {
            return &alias.def;
        }
        match &self.implementation {
            Implementation::Declarative(fx) => fx.def(),
            Implementation::Rust(fx) => fx.def(),
        }
    }

    /// Renders into a [`Standalone`] target (tests, benchmarks, tools).
    pub fn render(
        &self,
        target: &mut Standalone,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let mut render = |params: &EffectParams<'_>| match &self.implementation {
            Implementation::Declarative(fx) => {
                target.render_declarative(fx, params, input, output_roi)
            }
            Implementation::Rust(fx) => fx.encode(target, params, input, output_roi),
        };
        if let Some(alias) = &self.alias {
            alias.with_params(params, render)
        } else {
            render(params)
        }
    }
}

type Prewarm = fn(&gpu::Runtime, wgpu::TextureFormat) -> Result<(), RenderError>;

#[derive(Default)]
struct Registry {
    effects: Vec<Builtin>,
    prewarm: Vec<Prewarm>,
}

impl Registry {
    fn native(&mut self, prepare: Prewarm, effects: impl IntoIterator<Item = Builtin>) {
        if !self
            .prewarm
            .iter()
            .any(|&f| std::ptr::fn_addr_eq(f, prepare))
        {
            self.prewarm.push(prepare);
        }
        self.effects.extend(effects.into_iter().map(|mut effect| {
            effect.prepare = Some(prepare);
            effect
        }));
    }
}

fn registry() -> &'static Registry {
    static BUILTINS: OnceLock<Registry> = OnceLock::new();
    BUILTINS.get_or_init(|| {
        let mut r = Registry::default();
        categories::blur_sharpen::register(&mut r);
        categories::channel::register(&mut r);
        categories::channel_3d::register(&mut r);
        categories::color::register(&mut r);
        categories::audio::register(&mut r);
        categories::controls::register(&mut r);
        categories::distort::register(&mut r);
        categories::generate::register(&mut r);
        categories::immersive::register(&mut r);
        categories::keying::register(&mut r);
        categories::matte::register(&mut r);
        categories::layer_styles::register(&mut r);
        categories::noise_grain::register(&mut r);
        categories::perspective::register(&mut r);
        categories::simulation::register(&mut r);
        categories::stylize::register(&mut r);
        categories::text::register(&mut r);
        categories::time::register(&mut r);
        categories::transition::register(&mut r);
        categories::utility::register(&mut r);
        obsolete::register(&mut r);
        r.effects.sort_by(|a, b| {
            (a.info.category.as_str(), a.info.name.as_str())
                .cmp(&(b.info.category.as_str(), b.info.name.as_str()))
        });
        r
    })
}

/// Every built-in effect (loaded once, on first use).
pub fn builtins() -> &'static [Builtin] {
    &registry().effects
}

/// The built-in effect with document identity `match_name`.
pub fn get(match_name: &str) -> Option<&'static Builtin> {
    builtins().iter().find(|b| b.info.match_name == match_name)
}

/// Registers every built-in effect: definitions into `defs` (UI, agents, AE
/// import) and implementations into `library` (render graph). Returns the
/// number of effects.
pub fn register(defs: &mut EffectRegistry, library: &mut EffectLibrary) -> usize {
    for b in builtins() {
        defs.register(b.registered_def());
        library.register(b.effect());
    }
    for t in transitions::all() {
        library.register(t.plain());
    }
    library.set_frame_interpolator(effects::temporal::interpolator());
    builtins().len()
}

/// Compiles every pipeline for working format `format` ahead of the first
/// frame (call on a worker thread when a project opens).
///
/// Two low-priority workers share the work (most used categories first: the
/// registration order); an item that fails is logged and skipped. The first
/// error is returned at the end.
pub fn prewarm(gpu: &Arc<GpuContext>, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    compile_all(gpu, format, PREWARM_THREADS, true)
}

/// [`prewarm`] on `threads`, which give way to everything else in the
/// `background`.
fn compile_all(
    gpu: &Arc<GpuContext>,
    format: wgpu::TextureFormat,
    threads: usize,
    background: bool,
) -> Result<(), RenderError> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let rt = gpu::runtime(gpu);
    let modules = &registry().prewarm;
    let declarative: Vec<_> = builtins()
        .iter()
        .filter(|b| b.alias.is_none())
        .filter_map(|b| match &b.implementation {
            Implementation::Declarative(fx) => Some(fx.clone()),
            Implementation::Rust(_) => None,
        })
        .collect();
    let total = modules.len() + declarative.len();
    let next = AtomicUsize::new(0);
    let first_error = parking_lot::Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                if background {
                    bae_gpu::warm_up::lower_priority();
                }
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= total {
                        break;
                    }
                    if background {
                        bae_gpu::warm_up::give_way();
                    }
                    let result = match modules.get(i) {
                        Some(warm) => warm(&rt, format),
                        None => declarative[i - modules.len()].prewarm(gpu, format),
                    };
                    if let Err(e) = result {
                        tracing::warn!("effect prewarm: {e}");
                        first_error.lock().get_or_insert(e);
                    }
                }
            });
        }
    });
    first_error.into_inner().map_or(Ok(()), Err)
}

/// Workers compiling effect pipelines during the warm-up.
const PREWARM_THREADS: usize = 2;

/// Catalog entry of a Rust effect (implementation and Chinese param names).
fn rust_builtin(
    (fx, names_zh): (Arc<dyn TargetEffect>, Vec<(u32, String)>),
    id: &str,
    name_zh: &str,
    keywords: &[&str],
) -> Builtin {
    let def = fx.def();
    Builtin {
        info: EffectInfo {
            match_name: def.match_name.clone(),
            full_id: format!("{PLUGIN_ID}/{id}"),
            name: def.name.clone(),
            name_zh: name_zh.to_owned(),
            category: def.category.clone(),
            keywords: keywords.iter().map(|s| (*s).to_owned()).collect(),
            form: Form::Rust,
            obsolete: def.category == "Obsolete",
            param_names_zh: names_zh,
            param_options_zh: rust_options_zh(def),
        },
        implementation: Implementation::Rust(fx),
        prepare: None,
        alias: None,
    }
}

/// Chinese popup options of the Rust effects (AE 26 zh_CN): each effect
/// module's `options_zh` table, then the blurs' Blur Dimensions popup.
fn rust_options_zh(def: &EffectDef) -> Vec<(u32, Vec<String>)> {
    const DIMENSIONS_ZH: &[&str] = &["水平和垂直", "水平", "垂直"];
    def.params
        .iter()
        .filter_map(|p| {
            let m = def.match_name.as_str();
            let zh = catalog::options_zh(m, p.id)
                .or_else(|| effects::options_zh(m, p.id))
                .or_else(|| effects::spatial::options_zh(m, p.id))
                .or_else(|| effects::distort::options_zh(m, p.id))
                .or_else(|| categories::generate::strokes::options_zh(m, p.id))
                .or_else(|| {
                    (m == effects::liquify::MATCH_NAME)
                        .then(|| effects::liquify::options_zh(p.id))
                        .flatten()
                })
                .or_else(|| {
                    (m == effects::puppet::MATCH_NAME)
                        .then(|| effects::puppet::options_zh(p.id))
                        .flatten()
                })
                .or((p.name == "Blur Dimensions").then_some(DIMENSIONS_ZH))?;
            Some((p.id, zh.iter().map(|s| (*s).to_owned()).collect()))
        })
        .collect()
}

fn declarative_info(fx: &DeclarativeEffect, zh: &toml::Table) -> EffectInfo {
    let decl = fx.decl();
    let def = fx.def();
    let entry = zh
        .get("effect")
        .and_then(|e| e.get(&decl.id))
        .and_then(toml::Value::as_table);
    let text = |k: &str| entry.and_then(|e| e.get(k)).and_then(toml::Value::as_str);
    let mut keywords = decl.keywords.clone();
    if let Some(list) = entry
        .and_then(|e| e.get("keywords"))
        .and_then(toml::Value::as_array)
    {
        keywords.extend(
            list.iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned),
        );
    }
    let names = entry
        .and_then(|e| e.get("params"))
        .and_then(toml::Value::as_table);
    let param_names_zh = decl
        .params
        .iter()
        .filter(|p| p.ty != ParamType::Group || names.is_some())
        .filter_map(|p| {
            let n = names?.get(&p.key)?.as_str()?;
            Some((p.id, n.to_owned()))
        })
        .collect();
    EffectInfo {
        match_name: def.match_name.clone(),
        full_id: format!("{PLUGIN_ID}/{}", decl.id),
        name: def.name.clone(),
        name_zh: text("name").unwrap_or(&def.name).to_owned(),
        category: def.category.clone(),
        keywords,
        form: match decl.shader_style() {
            ShaderStyle::Pixel => Form::DeclarativePixel,
            ShaderStyle::Compute => Form::DeclarativeCompute,
        },
        obsolete: def.category == "Obsolete",
        param_names_zh,
        param_options_zh: choices_zh(decl, entry),
    }
}

/// `[effect.<id>.choices]`: per parameter key either an array of options
/// (`channel = ["RGB", "红色", …]`) or a table by 1-based index (`1 = "…"`),
/// as option lists by parameter id.
fn choices_zh(
    decl: &bae_plugin::manifest::EffectDecl,
    entry: Option<&toml::Table>,
) -> Vec<(u32, Vec<String>)> {
    let Some(choices) = entry
        .and_then(|e| e.get("choices"))
        .and_then(toml::Value::as_table)
    else {
        return Vec::new();
    };
    decl.params
        .iter()
        .filter_map(|p| match choices.get(&p.key)? {
            toml::Value::Array(list) => Some((
                p.id,
                list.iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            )),
            toml::Value::Table(table) => {
                let mut items: Vec<(u32, String)> = table
                    .iter()
                    .filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_owned())))
                    .collect();
                items.sort_by_key(|(i, _)| *i);
                Some((p.id, items.into_iter().map(|(_, s)| s).collect()))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod stored_tests {
    use super::*;

    /// A palette becomes its colours, which draw the same; the sliders on top
    /// of Selective Color go to the group they show, and stay out when unset.
    #[test]
    fn what_ae_keeps_another_way() {
        let of = |mn: &str, set: &[(u32, f64)]| {
            as_ae_keeps(mn, &|id| {
                let v = set.iter().find(|(i, _)| *i == id)?.1;
                Some(Value::Float(v))
            })
        };
        assert!(of("APC Colorama", &[(10, 1.0)]).is_empty());
        for preset in [2, 5, 34] {
            let kept = of("APC Colorama", &[(10, f64::from(preset))]);
            let [(10, Value::Float(1.0)), (12, cycle)] = &kept[..] else {
                panic!("{kept:?}");
            };
            let drawn = colorama_output_cycle(1, Some(cycle));
            let palette = colorama_output_cycle(preset.into(), None);
            assert_eq!(drawn.len(), palette.len());
            for (a, b) in drawn.iter().flatten().zip(palette.iter().flatten()) {
                assert!((a - b).abs() < 1e-4, "{preset}: {a} {b}");
            }
        }
        let sliders = [(2, 3.0), (4, -70.0), (6, 5.0)];
        let group = [(21, 0.0), (22, -70.0), (23, 0.0), (24, 5.0)];
        let group = group.map(|(id, v)| (id, Value::Float(v)));
        assert_eq!(of("ADBE SelectiveColor", &sliders), group);
        assert!(of("ADBE SelectiveColor", &[(2, 3.0)]).is_empty());
    }

    /// Switching channel keeps the shown one in BAE's numbers; keyframed
    /// numbers already keep every slot, so switching writes nothing then.
    #[test]
    fn stored_slots_move_into_numbers() {
        let levels = "ADBE Easy Levels2";
        let red = [0.0, 0.6, 1.0, 0.0, 1.0];
        assert_eq!(stored_shown(levels, None, 1), None);
        let (data, shown) = switch_stored_channel(levels, None, false, 2, &red, 3).unwrap();
        let data = data.unwrap();
        assert_eq!(shown, vec![0.0, 1.0, 1.0, 0.0, 1.0]);
        assert_eq!(stored_shown(levels, Some(&data), 1), Some(red.to_vec()));
        let (none, shown) =
            switch_stored_channel(levels, Some(&data), true, 3, &[9.0; 5], 2).unwrap();
        assert!(none.is_none());
        assert_eq!(shown, red.to_vec());

        let hue = "ADBE HUE SATURATION";
        let data = with_stored(hue, None, 1, &[90.0, -50.0, 20.0]).unwrap();
        assert_eq!(
            stored_shown(hue, Some(&data), 1),
            Some(vec![90.0, -50.0, 20.0])
        );
        assert_eq!(stored_shown(hue, Some(&data), 0), Some(vec![0.0; 3]));
    }
}
