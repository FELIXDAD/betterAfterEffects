//! Bridge to the merged 02 effect model: AE descriptors → `bae_model::EffectDef`.
//!
//! The compat host registers every AE effect it can run in
//! `bae_model::EffectRegistry` like any other effect (19 spec §8.4, "params"),
//! so the UI, agents, AE import (15) and placeholders see one effect model.
//! This module performs that conversion against the *real* 02 types, which
//! turns the gap review of `docs/spec/aex-compat.md` §4 into compiled code:
//! whatever the 02 model cannot express yet is reported as a [`ModelGap`],
//! and every gap names the reservation request that closes it.
//!
//! Conventions (19 spec §9.4, and `bae_model::effect`):
//!
//! - `EffectParamDef::id` is the AE *disk id* (the number at the end of the
//!   param match name); definition order equals the AE param index minus one
//!   (`params[0]`, the input layer, has no definition), groups occupy a slot.
//! - Popup values are the 1-based index; separators (`(-`) stay in the option
//!   list because they occupy an index in AE.
//! - `EffectDef::match_name` is the AE match name, byte-exact.

use bae_model::{
    EffectDef, EffectParamDef, ParamFlags as ModelFlags, ParamKind as ModelKind, PluginRef, Value,
};

use crate::caps::{Concurrency, EffectCaps};
use crate::error::Result;
use crate::params::{
    DiskId, ParamDescriptor, ParamKind, PopupChoice, ValueDisplay, validate_param_list,
};
use crate::pipl::{EffectVersion, PluginDescriptor, VersionStage};

/// Plug-in id under which the compat host registers AE effects
/// (`EffectDef::plugin`, the `plugin:id` attribute of an `Effect` Prim).
/// `bae.` ids are reserved for first-party packages (bae-plugin `id.rs`).
pub const COMPAT_PLUGIN_ID: &str = "bae.aex-compat";

/// Something an AE param definition carries that the merged 02 model cannot
/// represent yet. The conversion still succeeds with the closest
/// representation; the gap is what is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelGap {
    /// `NO_DATA` rows (custom-UI-only rows without a value) have no
    /// `ParamKind`; represented as a custom-UI `Button` to keep the index slot.
    NoDataKind,
    /// `CANNOT_INTERP` (keyframes always hold) has no flag; numeric params
    /// would interpolate in BAE.
    HoldOnlyFlag,
    /// `USE_VALUE_FOR_OLD_PROJECTS`: projects saved before the param existed
    /// load a different value than new instances get.
    OldProjectValue,
    /// `STD_CONTROL_ONLY`: a standard control without a keyframe stream whose
    /// value the plug-in keeps in sequence data.
    UiOnlyControl,
    /// Custom-UI height/width of the topic or control area.
    CustomUiSize,
    /// Checkbox/button label text next to the control.
    ControlLabel,
    /// Cosmetic UI flags (separator, radio buttons, no Effect Controls row
    /// but a timeline row, don't-erase, skip-reveal, runtime twirl changes).
    CosmeticUi,
}

/// How urgently a gap must be closed (spec §4 classification).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GapClass {
    /// Must be reserved in the 02 schema now: changing it later would change
    /// persisted data.
    ReserveNow,
    /// Can be added when the compat host is built; nothing persisted depends
    /// on it today.
    Later,
    /// Not planned: cosmetic or host-specific.
    NotPlanned,
}

impl ModelGap {
    /// Classification and the request (in `docs/spec/aex-compat.md` §5, or
    /// 19's spec §23 when 19 already asked for it) that closes the gap.
    pub fn triage(self) -> (GapClass, &'static str) {
        match self {
            ModelGap::NoDataKind => (GapClass::ReserveNow, "R02-01"),
            ModelGap::HoldOnlyFlag => (GapClass::ReserveNow, "R02-01"),
            ModelGap::OldProjectValue => (GapClass::ReserveNow, "R02-01"),
            ModelGap::UiOnlyControl => (GapClass::Later, "R02-05"),
            ModelGap::CustomUiSize => (GapClass::Later, "R12-01"),
            ModelGap::ControlLabel => (GapClass::Later, "R02-05"),
            ModelGap::CosmeticUi => (GapClass::NotPlanned, "-"),
        }
    }
}

/// One converted parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelParam {
    /// The 02 definition.
    pub def: EffectParamDef,
    /// What was lost (empty = exact).
    pub gaps: Vec<ModelGap>,
}

fn slider_display(d: ValueDisplay) -> String {
    if d.percent {
        "percent".to_owned()
    } else if d.pixel {
        "pixels".to_owned()
    } else {
        "none".to_owned()
    }
}

/// Convert one AE param definition.
pub fn param_def(p: &ParamDescriptor) -> ModelParam {
    let mut gaps = Vec::new();
    let default_ref = match &p.kind {
        ParamKind::Layer { default_self: true } => bae_model::effect::OWN_LAYER,
        ParamKind::Path { default_mask } => i32::try_from(*default_mask).unwrap_or(0),
        _ => 0,
    };
    let (kind, default) = match &p.kind {
        ParamKind::Layer { .. } => (ModelKind::Layer, None),
        ParamKind::IntSlider {
            valid,
            slider,
            default,
        } => (
            ModelKind::Slider {
                valid_min: valid.0.into(),
                valid_max: valid.1.into(),
                slider_min: slider.0.into(),
                slider_max: slider.1.into(),
                precision: 0,
                integer: true,
                display: "none".to_owned(),
            },
            Some(Value::Int((*default).into())),
        ),
        ParamKind::FixedSlider {
            valid,
            slider,
            default,
            precision,
            display,
        } => (
            ModelKind::Slider {
                valid_min: valid.0.to_f64(),
                valid_max: valid.1.to_f64(),
                slider_min: slider.0.to_f64(),
                slider_max: slider.1.to_f64(),
                precision: (*precision).min(u8::MAX.into()) as u8,
                integer: false,
                // AE shows a fixed slider's percent as its share of the valid
                // range.
                display: if display.percent {
                    "fraction".to_owned()
                } else {
                    slider_display(*display)
                },
            },
            Some(Value::Float(default.to_f64())),
        ),
        ParamKind::FloatSlider {
            valid,
            slider,
            default,
            precision,
            display,
            ..
        } => (
            ModelKind::Slider {
                valid_min: valid.0,
                valid_max: valid.1,
                slider_min: slider.0,
                slider_max: slider.1,
                precision: (*precision).min(u8::MAX.into()) as u8,
                integer: false,
                display: slider_display(*display),
            },
            Some(Value::Float(*default)),
        ),
        ParamKind::Angle { default } => (ModelKind::Angle, Some(Value::Float(default.to_f64()))),
        ParamKind::Checkbox { default, label } => {
            if !label.is_empty() {
                gaps.push(ModelGap::ControlLabel);
            }
            (ModelKind::Checkbox, Some(Value::Bool(*default)))
        }
        ParamKind::Color { default_rgb8 } => {
            // 8-bit defaults are display-referred code values; 06 decides how
            // they enter the working space (request R06-01). Stored /255 here.
            let c = default_rgb8.map(|v| f64::from(v) / 255.0);
            (
                ModelKind::Color,
                Some(Value::Color([c[0], c[1], c[2], 1.0])),
            )
        }
        // AE gives point defaults in percent of the layer size (z of its
        // height): stored as fractions with `relative_default`, which
        // `effect.apply` turns into layer pixels for the target layer.
        ParamKind::Point {
            default_percent: (x, y),
            ..
        } => (ModelKind::Point, Some(Value::Vec2([x / 100.0, y / 100.0]))),
        ParamKind::Point3D { default: [x, y, z] } => (
            ModelKind::Point3d,
            Some(Value::Vec3([x / 100.0, y / 100.0, z / 100.0])),
        ),
        ParamKind::Popup { choices, default } => (
            ModelKind::Popup {
                options: choices
                    .iter()
                    .map(|c| match c {
                        PopupChoice::Item(s) => s.clone(),
                        PopupChoice::Separator => "(-".to_owned(),
                    })
                    .collect(),
            },
            Some(Value::Int((*default).into())),
        ),
        ParamKind::ArbitraryData { default_flat, .. } => (
            ModelKind::ArbitraryData,
            Some(Value::Bytes(default_flat.clone().into())),
        ),
        ParamKind::Path { .. } => (ModelKind::Path, None),
        ParamKind::GroupStart => (ModelKind::GroupStart, None),
        ParamKind::GroupEnd => (ModelKind::GroupEnd, None),
        ParamKind::Button { label } => {
            if !label.is_empty() {
                gaps.push(ModelGap::ControlLabel);
            }
            (ModelKind::Button, None)
        }
        ParamKind::NoData => {
            gaps.push(ModelGap::NoDataKind);
            (ModelKind::Button, None)
        }
    };

    // A checkbox can have its text beside the box alone: AE calls it that then.
    let beside = match &p.kind {
        ParamKind::Checkbox { label, .. } if p.name.as_str().trim().is_empty() => {
            Some(label).filter(|l| !l.is_empty())
        }
        _ => None,
    };
    let f = &p.flags;
    let ui = &p.ui;
    let custom_ui = ui.topic || ui.control || matches!(p.kind, ParamKind::NoData);
    let flags = ModelFlags {
        default_ref,
        reference_point_default: false,
        hidden: ui.invisible,
        disabled: ui.disabled,
        supervise: f.supervise,
        cannot_animate: f.cannot_time_vary || ui.std_control_only,
        cannot_time_vary: f.cannot_time_vary,
        // AE starts a slider closed whatever the flag (it opens one only when
        // the effect redefines it while running); an angle's dial and a group
        // follow the flag (groups also need the module flag, see `effect_def`).
        collapsed: f.start_collapsed || matches!(kind, ModelKind::Slider { .. }),
        custom_ui,
        relative_default: matches!(p.kind, ParamKind::Point { .. } | ParamKind::Point3D { .. }),
        // What the plug-in declared, for an .aep: a fixed slider is not a
        // float one, a no-data parameter not a button.
        ae_type: Some(pf_param_type(&p.kind)),
        former_id: p.former_id.map(|id| id.0),
        nameless: beside.is_some(),
    };
    // Checkboxes, popups and references hold in BAE anyway; only numeric
    // params lose the hold-only behaviour.
    let holds_anyway = matches!(
        p.kind,
        ParamKind::Checkbox { .. }
            | ParamKind::Popup { .. }
            | ParamKind::Layer { .. }
            | ParamKind::Path { .. }
            | ParamKind::ArbitraryData { .. }
    );
    if f.cannot_interp && !f.cannot_time_vary && !holds_anyway {
        gaps.push(ModelGap::HoldOnlyFlag);
    }
    if f.use_value_for_old_projects {
        gaps.push(ModelGap::OldProjectValue);
    }
    if ui.std_control_only {
        gaps.push(ModelGap::UiOnlyControl);
    }
    if p.custom_ui_size.is_some() {
        gaps.push(ModelGap::CustomUiSize);
    }
    if ui.no_ecw_ui
        || ui.ecw_separator
        || ui.radio_button
        || ui.dont_erase_topic
        || ui.dont_erase_control
        || f.skip_reveal_when_unhidden
        || f.collapse_twirly
    {
        gaps.push(ModelGap::CosmeticUi);
    }

    ModelParam {
        def: EffectParamDef {
            id: p.disk_id.0,
            name: beside.map_or(p.name.as_str(), |l| l.as_str()).to_owned(),
            // Set by `effect_def`, which knows the effect's match name.
            match_name: None,
            kind,
            default,
            flags,
        },
        gaps,
    }
}

/// A parameter's match name as AE gives it to scripts: the effect's, `-`
/// and the parameter's id in four digits (C's `%04d`, so `-042` for -42),
/// e.g. `com.rimlight.glyph-flow-0006`.
pub fn param_match_name(effect: &str, id: u32) -> String {
    format!("{effect}-{:04}", id as i32)
}

/// `major.minor.bug[-stage].build` as a semver-like string for `PluginRef`.
pub fn version_string(v: EffectVersion) -> String {
    let stage = match v.stage {
        VersionStage::Develop => "-dev",
        VersionStage::Alpha => "-alpha",
        VersionStage::Beta => "-beta",
        VersionStage::Release => "",
    };
    format!("{}.{}.{}{stage}+{}", v.major, v.minor, v.bug, v.build)
}

/// Result of converting a whole effect.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelEffect {
    /// The definition to register in `bae_model::EffectRegistry`.
    pub def: EffectDef,
    /// Gaps per param (disk id), in definition order.
    pub gaps: Vec<(DiskId, ModelGap)>,
}

/// The SDK's `PF_Param_*` of a parameter of kind `kind`, as an .aep says
/// it (`pard` byte 15).
pub fn pf_param_type(kind: &ParamKind) -> u8 {
    match kind {
        ParamKind::Layer { .. } => 0,
        ParamKind::IntSlider { .. } => 1,
        ParamKind::FixedSlider { .. } => 2,
        ParamKind::Angle { .. } => 3,
        ParamKind::Checkbox { .. } => 4,
        ParamKind::Color { .. } => 5,
        ParamKind::Point { .. } => 6,
        ParamKind::Popup { .. } => 7,
        ParamKind::NoData => 9,
        ParamKind::FloatSlider { .. } => 10,
        ParamKind::ArbitraryData { .. } => 11,
        ParamKind::Path { .. } => 12,
        ParamKind::GroupStart => 13,
        ParamKind::GroupEnd => 14,
        ParamKind::Button { .. } => 15,
        ParamKind::Point3D { .. } => 18,
    }
}

/// Convert a described and parameterised AE effect. The param list is
/// validated first (dense indices, unique disk ids, balanced groups).
pub fn effect_def(
    desc: &PluginDescriptor,
    caps: &EffectCaps,
    params: &[ParamDescriptor],
) -> Result<ModelEffect> {
    validate_param_list(params)?;
    let mut defs = Vec::with_capacity(params.len());
    let mut gaps = Vec::new();
    for p in params {
        let mut m = param_def(p);
        gaps.extend(m.gaps.into_iter().map(|g| (p.disk_id, g)));
        m.def.match_name = Some(param_match_name(desc.match_name.as_str(), p.disk_id.0));
        // AE honours START_COLLAPSED only for effects that set
        // `PARAM_GROUP_START_COLLAPSED_FLAG`; the others' groups start closed.
        if matches!(m.def.kind, ModelKind::GroupStart) && !caps.param_group_start_collapsed {
            m.def.flags.collapsed = true;
        }
        defs.push(m.def);
    }
    let req = caps.requirements();
    Ok(ModelEffect {
        def: EffectDef {
            match_name: desc.match_name.as_str().to_owned(),
            name: desc.name.clone(),
            // Where AE lists an effect that says so of itself, whatever its own is.
            category: match (caps.obsolete, caps.deprecated) {
                (true, _) => bae_model::effect::UNLISTED.to_owned(),
                (_, true) => "Obsolete".to_owned(),
                _ => desc.category.clone(),
            },
            plugin: Some(PluginRef {
                id: COMPAT_PLUGIN_ID.to_owned(),
                version: version_string(desc.version),
            }),
            params: defs,
            thread_safe: req.concurrency != Concurrency::SerialPerModule,
            gpu: req.gpu,
        },
        gaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Fixed;
    use crate::params::{ParamFlags, ParamName, ParamUiFlags};

    fn p(index: u32, kind: ParamKind) -> ParamDescriptor {
        ParamDescriptor {
            index,
            disk_id: DiskId(index + 100),
            former_id: None,
            name: ParamName::new(format!("p{index}")).unwrap(),
            kind,
            flags: ParamFlags::default(),
            ui: ParamUiFlags::default(),
            custom_ui_size: None,
        }
    }

    fn sample_descriptor() -> PluginDescriptor {
        use crate::pipl::{
            CodeArch, DescriptorSource, EntryPoint, MatchName, PluginKind, RawOutFlags, SpecVersion,
        };
        PluginDescriptor {
            kind: PluginKind::Effect,
            name: "Fancy Glow".into(),
            category: "Vendor".into(),
            match_name: MatchName::new("VENDOR Fancy Glow").unwrap(),
            version: EffectVersion {
                major: 1,
                minor: 2,
                bug: 0,
                stage: VersionStage::Release,
                build: 1,
            },
            spec_version: SpecVersion {
                major: 13,
                minor: 28,
            },
            entry_points: vec![EntryPoint {
                arch: CodeArch::MacArm64,
                symbol: "EffectMain".into(),
            }],
            declared_flags: RawOutFlags::default(),
            support_url: None,
            search_keywords_json: None,
            description: None,
            source: DescriptorSource::Pipl,
        }
    }

    fn all_kinds() -> Vec<ParamKind> {
        vec![
            ParamKind::Layer {
                default_self: false,
            },
            ParamKind::IntSlider {
                valid: (0, 100),
                slider: (0, 10),
                default: 3,
            },
            ParamKind::FixedSlider {
                valid: (Fixed(0), Fixed::ONE),
                slider: (Fixed(0), Fixed::ONE),
                default: Fixed(1 << 15),
                precision: 2,
                display: ValueDisplay::default(),
            },
            ParamKind::FloatSlider {
                valid: (0.0, 1000.0),
                slider: (0.0, 100.0),
                default: 10.0,
                precision: 1,
                display: ValueDisplay {
                    percent: true,
                    pixel: false,
                },
                want_phase: false,
                curve_tolerance: 0.0,
            },
            ParamKind::Angle {
                default: Fixed(45 << 16),
            },
            ParamKind::Checkbox {
                default: true,
                label: String::new(),
            },
            ParamKind::Color {
                default_rgb8: [255, 0, 51],
            },
            ParamKind::Popup {
                choices: vec![
                    PopupChoice::Item("A".into()),
                    PopupChoice::Separator,
                    PopupChoice::Item("B".into()),
                ],
                default: 3,
            },
            ParamKind::GroupStart,
            ParamKind::ArbitraryData {
                arb_type: 1,
                default_flat: vec![1, 2, 3],
            },
            ParamKind::Path { default_mask: 0 },
            ParamKind::GroupEnd,
            ParamKind::Button {
                label: String::new(),
            },
        ]
    }

    /// Each parameter keeps the type the plug-in declared (`PF_Param_*`),
    /// for an .aep: a fixed slider is not a float one, a parameter without
    /// data not a button, though BAE shows them alike.
    #[test]
    fn button_flags_are_independent() {
        let mut button = p(
            1,
            ParamKind::Button {
                label: "Launch".into(),
            },
        );
        for supervise in [false, true] {
            for disabled in [false, true] {
                button.flags.supervise = supervise;
                button.ui.disabled = disabled;
                let flags = param_def(&button).def.flags;
                assert_eq!(flags.supervise, supervise);
                assert_eq!(flags.disabled, disabled);
            }
        }
    }

    #[test]
    fn parameters_keep_the_type_the_plugin_declared() {
        let mut kinds = all_kinds();
        kinds.push(ParamKind::NoData);
        kinds.push(ParamKind::Point {
            default_percent: (50.0, 50.0),
            restrict_bounds: false,
        });
        kinds.push(ParamKind::Point3D {
            default: [0.5, 0.5, 0.0],
        });
        for (i, k) in kinds.into_iter().enumerate() {
            let want = match &k {
                ParamKind::Layer { .. } => 0,
                ParamKind::IntSlider { .. } => 1,
                ParamKind::FixedSlider { .. } => 2,
                ParamKind::Angle { .. } => 3,
                ParamKind::Checkbox { .. } => 4,
                ParamKind::Color { .. } => 5,
                ParamKind::Point { .. } => 6,
                ParamKind::Popup { .. } => 7,
                ParamKind::NoData => 9,
                ParamKind::FloatSlider { .. } => 10,
                ParamKind::ArbitraryData { .. } => 11,
                ParamKind::Path { .. } => 12,
                ParamKind::GroupStart => 13,
                ParamKind::GroupEnd => 14,
                ParamKind::Button { .. } => 15,
                ParamKind::Point3D { .. } => 18,
            };
            let m = param_def(&p(i as u32 + 1, k));
            assert_eq!(m.def.flags.ae_type, Some(want), "{:?}", m.def.kind);
        }
        // A fixed and a float slider look the same to BAE.
        let fixed = param_def(&p(
            1,
            ParamKind::FixedSlider {
                valid: (Fixed(0), Fixed(100 << 16)),
                slider: (Fixed(0), Fixed(100 << 16)),
                default: Fixed(50 << 16),
                precision: 1,
                display: ValueDisplay::default(),
            },
        ));
        let float = param_def(&p(
            2,
            ParamKind::FloatSlider {
                valid: (0.0, 100.0),
                slider: (0.0, 100.0),
                default: 50.0,
                precision: 1,
                display: ValueDisplay::default(),
                want_phase: false,
                curve_tolerance: 0.0,
            },
        ));
        assert_eq!(fixed.def.kind, float.def.kind);
        assert_eq!(
            (fixed.def.flags.ae_type, float.def.flags.ae_type),
            (Some(2), Some(10))
        );
    }

    #[test]
    fn exact_kinds_convert_without_gaps() {
        for (i, k) in all_kinds().into_iter().enumerate() {
            let d = p(i as u32 + 1, k);
            let m = param_def(&d);
            assert!(m.gaps.is_empty(), "{:?}: {:?}", d.kind, m.gaps);
            assert_eq!(m.def.id, d.disk_id.0);
            assert_eq!(
                d.bae_mapping().shape.value_type(),
                m.def.kind.value_type(),
                "{:?}",
                d.kind
            );
            // The stored default must have the value type 02 expects.
            if let (Some(want), Some(v)) = (m.def.kind.value_type(), &m.def.default) {
                assert_eq!(v.value_type(), want, "{:?}", d.kind);
            }
        }
    }

    #[test]
    fn whole_effect_registers_and_checks_values() {
        let params: Vec<_> = all_kinds()
            .into_iter()
            .enumerate()
            .map(|(i, k)| p(i as u32 + 1, k))
            .collect();
        let desc = sample_descriptor();
        let caps = EffectCaps {
            smart_render: true,
            threaded_rendering: true,
            ..EffectCaps::default()
        };
        let m = effect_def(&desc, &caps, &params).unwrap();
        assert!(m.gaps.is_empty());
        assert!(m.def.thread_safe);
        assert_eq!(m.def.plugin.as_ref().unwrap().id, COMPAT_PLUGIN_ID);
        let mut reg = bae_model::EffectRegistry::new();
        let name = m.def.match_name.clone();
        reg.register(m.def.clone());
        // Popup: separators count as indices, as in AE (3 = "B").
        let popup = m.def.params.iter().find(|d| d.id == 108).unwrap();
        assert_eq!(popup.default, Some(Value::Int(3)));
        reg.check_param(&name, &bae_model::effect::param_attr(108), &Value::Int(3))
            .unwrap();
        assert!(
            reg.check_param(&name, &bae_model::effect::param_attr(108), &Value::Int(4))
                .is_err()
        );
        // Definition order is the AE param order (index - 1), groups included.
        let ids: Vec<u32> = m.def.params.iter().map(|d| d.id).collect();
        assert_eq!(ids, (101..=113).collect::<Vec<_>>());
    }

    #[test]
    fn gaps_are_reported_with_requests() {
        let mut d = p(
            1,
            ParamKind::Point {
                default_percent: (50.0, 50.0),
                restrict_bounds: false,
            },
        );
        d.flags.use_value_for_old_projects = true;
        let m = param_def(&d);
        assert_eq!(m.gaps, vec![ModelGap::OldProjectValue]);
        // AE's percent of the layer size, as a fraction `effect.apply`
        // resolves against the layer.
        assert_eq!(m.def.default, Some(Value::Vec2([0.5, 0.5])));
        assert!(m.def.flags.relative_default);
        let mut s = p(
            2,
            ParamKind::FloatSlider {
                valid: (0.0, 1.0),
                slider: (0.0, 1.0),
                default: 0.0,
                precision: 0,
                display: ValueDisplay::default(),
                want_phase: false,
                curve_tolerance: 0.0,
            },
        );
        s.flags.cannot_interp = true;
        assert_eq!(param_def(&s).gaps, vec![ModelGap::HoldOnlyFlag]);
        let n = param_def(&p(3, ParamKind::NoData));
        assert_eq!(n.gaps, vec![ModelGap::NoDataKind]);
        assert!(n.def.flags.custom_ui);
        for g in [
            ModelGap::NoDataKind,
            ModelGap::HoldOnlyFlag,
            ModelGap::OldProjectValue,
            ModelGap::UiOnlyControl,
            ModelGap::CustomUiSize,
            ModelGap::ControlLabel,
            ModelGap::CosmeticUi,
        ] {
            let (class, req) = g.triage();
            assert_eq!(class == GapClass::NotPlanned, req == "-", "{g:?}");
        }
    }

    #[test]
    fn versions_format() {
        let v = EffectVersion {
            major: 2,
            minor: 1,
            bug: 0,
            stage: VersionStage::Beta,
            build: 7,
        };
        assert_eq!(version_string(v), "2.1.0-beta+7");
    }

    #[test]
    fn parameters_have_ae_match_names() {
        assert_eq!(
            param_match_name("com.rimlight.glyph-flow", 6),
            "com.rimlight.glyph-flow-0006"
        );
        assert_eq!(param_match_name("FMT Fluid", 215), "FMT Fluid-0215");
        assert_eq!(param_match_name("PEDG2", (-42i32) as u32), "PEDG2--042");
    }
}
