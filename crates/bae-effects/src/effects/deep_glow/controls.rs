//! Where an installed Deep Glow has the controls of the glow: found by name, as the
//! two effects and their versions number them differently and do not all have the same
//! ones; and whether BAE draws an effect with what they are set to.

use bae_model::effect::OWN_LAYER;
use bae_model::{EffectDef, EffectParamDef, ParamKind, Value};
use bae_render::effect::ParameterKeys;

/// A control of the glow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Radius,
    Exposure,
    Mode,
    Blend,
    By,
    Threshold,
    Soft,
    Saturation,
    MaskLayer,
    AutoGamma,
    Gamma,
    Aspect,
    Angled,
    Angle,
    Moved,
    MovedChannels,
    MovedBy,
    Widths,
    WidthRed,
    WidthGreen,
    WidthBlue,
    Tint,
    TintBlend,
    Color,
    Outer,
    TintStrength,
    Tone,
    ToneMix,
    Dirt,
    Quality,
    View,
    DebugView,
    SourceOpacity,
    Unmult,
}

/// What a control holds.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Number,
    Switch,
    Color,
    /// A layer, for something only the plug-in draws.
    Layer,
    /// A menu: its texts, and what each is here. Any other is the plug-in's.
    Menu(&'static [(&'static str, i64)]),
}

use Kind::{Layer, Menu, Number, Switch};

const CONTROLS: &[(Control, &str, Kind)] = &[
    (Control::Radius, "Radius", Number),
    (Control::Exposure, "Exposure", Number),
    (Control::Mode, "Glow Mode", Menu(&[("Exponential", 1)])),
    (
        Control::Blend,
        "Blend Mode",
        Menu(&[("Screen", 1), ("Add", 2)]),
    ),
    (
        Control::By,
        "Threshold Mode",
        // (1.0.2 calls the first one so, and has Saturation too.)
        Menu(&[
            ("Chrominance", 1),
            ("Standard (Per Channel)", 1),
            ("Luminance", 2),
        ]),
    ),
    (Control::Threshold, "Threshold", Number),
    (Control::Soft, "Threshold Smooth", Number),
    (Control::Saturation, "Saturation Bias", Number),
    (Control::MaskLayer, "Mask Layer", Layer),
    (Control::AutoGamma, "Auto Detect Gamma", Switch),
    (Control::Gamma, "Gamma Correction", Number),
    (Control::Aspect, "Aspect Ratio", Number),
    (Control::Angled, "Enable Angle", Switch),
    (Control::Angle, "Aspect Angle", Number),
    (Control::Moved, "Enable Pixel Aberration", Switch),
    (
        Control::MovedChannels,
        "Aberration Channels",
        Menu(&[("Red & Green", 1), ("Red & Blue", 2), ("Green & Blue", 3)]),
    ),
    (Control::MovedBy, "Pixel Offset", Number),
    (Control::Widths, "Enable Glow Aberration", Switch),
    (Control::WidthRed, "Multiply Red", Number),
    (Control::WidthGreen, "Multiply Green", Number),
    (Control::WidthBlue, "Multiply Blue", Number),
    (
        Control::Tint,
        "Tint Mode",
        Menu(&[("Off", 1), ("Monocolor", 3), ("Duocolor", 4)]),
    ),
    (
        Control::TintBlend,
        "Tint Blend Mode",
        Menu(&[("Multiply", 1), ("Overlay", 2), ("Soft Light", 3)]),
    ),
    (Control::Color, "Color", Kind::Color),
    (Control::Outer, "Color Outer", Kind::Color),
    (Control::TintStrength, "Tint Strength", Number),
    (
        Control::Tone,
        "Operation",
        Menu(&[
            ("None", 0),
            ("ACES Filmic", 3),
            ("Filmic", 4),
            ("Hable Filmic", 5),
            ("Reinhard", 6),
            ("Reinhard 2", 7),
        ]),
    ),
    (Control::ToneMix, "Mix", Number),
    (Control::Dirt, "Texture", Layer),
    (
        Control::Quality,
        "Quality Preset",
        Menu(&[
            ("Draft", 0),
            ("Low", 1),
            ("Medium", 2),
            ("Standard", 3),
            ("High", 4),
            ("Extreme", 5),
            ("Custom", 6),
        ]),
    ),
    (
        Control::View,
        "View",
        Menu(&[("Final Result", 1), ("Glow Input", 2)]),
    ),
    (Control::DebugView, "Debug View", Menu(&[("None", 0)])),
    (Control::SourceOpacity, "Source Opacity", Number),
    (Control::Unmult, "Unmult", Switch),
];

/// Controls that change nothing BAE draws, whatever they are set to: they are for what
/// a [`Layer`] or a menu above already leaves to the plug-in, or say how it computes.
/// (Checked: the picture stays as it is.)
const NO_MATTER: &[&str] = &[
    // For Lens Iris.
    "Iris Layer",
    "Iris Sampling Quality",
    "Iris Iterations",
    "Radii Easing",
    "Iris Sample Quality",
    "Iris Cull Small Values",
    "Quality Preset Iris",
    "View Iris",
    // For a mask layer, and the texture of the lens dirt.
    "Mask Mode",
    "Mask Invert",
    "Opacity",
    "Inherit Glow Color",
    "Matte Exposure",
    "Matte Gamma",
    "Repeat Edges",
    // How it computes. (The first three are for the quality Custom, which has the look
    // of what they start at.)
    "Resolution",
    "Steps Multiplier",
    "Glow Iterations",
    "Half Float",
    "Render Quality (Quantization)",
    "Buffer Expansion Mode",
    "Aux Buffer Expansion",
    "Simplified Exposure",
    "Pre Proc Solid Fill",
    "Left",
    "Top",
    "Right",
    "Bottom",
    "Metal GPU Capture",
    "Shaders Per Frame",
    "Show Buffers",
    "Draw Dimensions Comp UI",
    "cout PreRender Rects",
    "cout Buffer Dims",
];

/// A control that decides whether BAE draws the effect.
#[derive(Clone, Debug)]
enum Decides {
    /// By the text chosen: which numbers of the menu BAE draws.
    Menu(Vec<bool>),
    /// It has to be on no layer.
    NoLayer,
    /// BAE does not know it: it has to stay at this.
    Stays(Option<Value>),
}

/// Where a version has a control.
#[derive(Debug)]
struct Found {
    control: Control,
    id: u32,
    /// What it is without a value.
    default: Option<Value>,
    /// For a menu, what its numbers are here.
    numbers: Vec<Option<i64>>,
}

/// The controls of one installed version.
#[derive(Debug)]
pub(super) struct Controls {
    found: Vec<Found>,
    decide: Vec<(u32, Decides)>,
    /// The ids in `decide`.
    pub deciding: Vec<u32>,
}

/// The number of the text chosen in a menu.
fn chosen(value: &Value) -> Option<usize> {
    let number = match value {
        Value::Int(v) => *v,
        Value::Float(v) => v.round() as i64,
        _ => return None,
    };
    usize::try_from(number - 1).ok()
}

fn holds_a_value(kind: &ParamKind) -> bool {
    !matches!(
        kind,
        ParamKind::GroupStart | ParamKind::GroupEnd | ParamKind::Button | ParamKind::Display
    )
}

impl Controls {
    /// Those of the effect `plugin`; `None` when it is no such glow.
    pub fn of(plugin: &EffectDef) -> Option<Self> {
        // Deep Glow 2 1.0.2 has the switch for wider and narrower channels, but draws the
        // same with it: it is BAE's to draw from 1.1 on.
        // (It shows its version, as "Deep Glow 2 v1.0.2".)
        let mut names = plugin.params.iter().map(|p| p.name.as_str());
        let shown = names.find_map(|n| n.strip_prefix("Deep Glow")?.split_once(" v"));
        let version = plugin.plugin.as_ref().map(|p| p.version.as_str());
        let version = shown.map(|(_, version)| version).or(version);
        let mut parts = version.unwrap_or_default().split('.');
        let mut part = || parts.next().and_then(|n| n.parse::<u32>().ok());
        let draws_widths = (part(), part()) >= (Some(1), Some(1));
        let mut found: Vec<Found> = Vec::new();
        let mut decide = Vec::new();
        // The groups a parameter is in; what the plug-in keeps for old projects only
        // does nothing.
        let mut groups: Vec<bool> = Vec::new();
        for p in &plugin.params {
            match p.kind {
                ParamKind::GroupStart => {
                    let old = p.name.contains("Deprecated") || groups.last() == Some(&true);
                    groups.push(old);
                }
                ParamKind::GroupEnd => {
                    groups.pop();
                }
                _ => {}
            }
            let old = groups.last() == Some(&true) || p.name.contains("Deprecated");
            if old || !holds_a_value(&p.kind) {
                continue;
            }
            // (2 has two of it: the one with the iris in it is for Lens Iris.)
            let for_iris = |p: &EffectParamDef| {
                matches!(&p.kind, ParamKind::Popup { options }
                    if options.iter().any(|o| o == "View Iris"))
            };
            let views = plugin.params.iter().filter(|q| q.name == p.name).count();
            if NO_MATTER.contains(&p.name.as_str()) || (views > 1 && for_iris(p)) {
                continue;
            }
            let known = CONTROLS.iter().find(|(control, name, kind)| {
                *name == p.name
                    && found.iter().all(|f| f.control != *control)
                    && matches!(
                        (kind, &p.kind),
                        (Number, ParamKind::Slider { .. } | ParamKind::Angle)
                            | (Switch, ParamKind::Checkbox)
                            | (Kind::Color, ParamKind::Color)
                            | (Layer, ParamKind::Layer)
                            | (Menu(_), ParamKind::Popup { .. })
                    )
            });
            let mut numbers = Vec::new();
            match (known, &p.kind) {
                (Some((_, _, Menu(texts))), ParamKind::Popup { options }) => {
                    let here = |text: &String| texts.iter().find(|(t, _)| t == text).map(|t| t.1);
                    numbers = options.iter().map(here).collect();
                    let drawn = numbers.iter().map(Option::is_some).collect();
                    decide.push((p.id, Decides::Menu(drawn)));
                }
                (Some((_, _, Layer)), _) if p.flags.default_ref != OWN_LAYER => {
                    decide.push((p.id, Decides::NoLayer));
                }
                (Some((Control::Widths, ..)), _) if !draws_widths => {
                    decide.push((p.id, Decides::Stays(p.default.clone())));
                }
                (Some((_, _, Number | Switch | Kind::Color)), _) => {}
                _ => decide.push((p.id, Decides::Stays(p.default.clone()))),
            }
            if let Some((control, ..)) = known {
                found.push(Found {
                    control: *control,
                    id: p.id,
                    default: p.default.clone(),
                    numbers,
                });
            }
        }
        let has = |control| found.iter().any(|f| f.control == control);
        (has(Control::Radius) && has(Control::Exposure)).then(|| Self {
            deciding: decide.iter().map(|d| d.0).collect(),
            found,
            decide,
        })
    }

    fn place(&self, control: Control) -> Option<&Found> {
        self.found.iter().find(|f| f.control == control)
    }

    /// What `control` is set to by `value` (of an id), or starts at.
    pub fn value<'a>(
        &'a self,
        control: Control,
        value: impl Fn(u32) -> Option<&'a Value>,
    ) -> Option<&'a Value> {
        let found = self.place(control)?;
        value(found.id).or(found.default.as_ref())
    }

    /// What the text chosen in a menu is here.
    pub fn choice<'a>(
        &'a self,
        control: Control,
        value: impl Fn(u32) -> Option<&'a Value>,
    ) -> Option<i64> {
        let numbers = &self.place(control)?.numbers;
        *numbers.get(chosen(self.value(control, value)?)?)?
    }

    /// Whether BAE draws `value` of `id` as the plug-in does.
    fn drawn(&self, id: u32, value: &Value) -> bool {
        let Some((_, decides)) = self.decide.iter().find(|d| d.0 == id) else {
            return true;
        };
        match decides {
            Decides::Menu(drawn) => chosen(value).and_then(|n| drawn.get(n)) == Some(&true),
            Decides::NoLayer => match value {
                Value::PrimRef(_) => false,
                Value::String(path) => path.is_empty(),
                _ => true,
            },
            Decides::Stays(default) => {
                let number = |v: &Value| match v {
                    Value::Bool(b) => Some(f64::from(u8::from(*b))),
                    Value::Int(i) => Some(*i as f64),
                    Value::Float(f) => Some(*f),
                    _ => None,
                };
                let default = default.as_ref();
                match (number(value), default.and_then(number)) {
                    (Some(a), Some(b)) => (a - b).abs() < 1e-6,
                    _ => default == Some(value),
                }
            }
        }
    }

    /// Whether BAE draws an effect with `values`, at all times: what its controls are
    /// now, at their keyframes, and by no expression, which could make them anything.
    pub fn draws(&self, values: &[(u32, Value)], keys: &[ParameterKeys]) -> bool {
        values.iter().all(|(id, value)| self.drawn(*id, value))
            && keys.iter().all(|k| {
                let mut then = k.keys.iter().map(|key| &key.keyframe.value);
                k.expression.is_none() && then.all(|value| self.drawn(k.id, value))
            })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use bae_model::{Keyframe, PluginRef};
    use bae_render::effect::ParameterKey;

    use super::*;

    fn param(id: u32, name: &str, kind: ParamKind, default: Option<Value>) -> EffectParamDef {
        EffectParamDef {
            id,
            name: name.into(),
            match_name: None,
            kind,
            default,
            flags: Default::default(),
        }
    }

    fn slider(id: u32, name: &str, value: f64) -> EffectParamDef {
        let kind = ParamKind::Slider {
            valid_min: 0.0,
            valid_max: 2000.0,
            slider_min: 0.0,
            slider_max: 500.0,
            precision: 2,
            integer: false,
            display: "none".into(),
        };
        param(id, name, kind, Some(Value::Float(value)))
    }

    fn menu(id: u32, name: &str, texts: &[&str], value: i64) -> EffectParamDef {
        let options = texts.iter().map(|t| (*t).to_owned()).collect();
        param(
            id,
            name,
            ParamKind::Popup { options },
            Some(Value::Int(value)),
        )
    }

    /// An installed glow with controls of its own numbers. Not any real version's:
    /// what the first Deep Glow has was not to be had.
    pub fn plugin(params: Vec<EffectParamDef>) -> EffectDef {
        EffectDef {
            match_name: "TEST Deep Glow".into(),
            name: "Deep Glow".into(),
            category: "Plugin Everything".into(),
            plugin: Some(PluginRef {
                id: "test".into(),
                version: "1.0".into(),
            }),
            params,
            thread_safe: false,
            gpu: false,
        }
    }

    fn older() -> EffectDef {
        plugin(vec![
            param(1, "About", ParamKind::GroupStart, None),
            param(2, "Product Page", ParamKind::Button, None),
            param(3, "", ParamKind::GroupEnd, None),
            slider(7, "Radius", 500.0),
            slider(4, "Exposure", 1.0),
            menu(9, "Blend Mode", &["Add", "Screen", "Lighten"], 2),
            slider(12, "Threshold", 0.0),
            param(15, "Mask Layer", ParamKind::Layer, None),
            slider(20, "Sparkle", 3.0),
            slider(21, "Glow Iterations", 8.0),
            param(30, "Deprecated", ParamKind::GroupStart, None),
            slider(31, "Exposure", 9.0),
            slider(32, "Old Sparkle", 1.0),
            param(33, "", ParamKind::GroupEnd, None),
        ])
    }

    #[test]
    fn a_switch_that_does_nothing_in_an_older_version_is_the_plug_ins() {
        let on = [(3, Value::Bool(true))];
        let draws = |version: &str| {
            let switch = param(
                3,
                "Enable Glow Aberration",
                ParamKind::Checkbox,
                Some(Value::Bool(false)),
            );
            let mut effect = plugin(vec![
                slider(1, "Radius", 5.0),
                slider(2, "Exposure", 1.0),
                switch,
            ]);
            let shown = format!("Deep Glow 2 v{version}");
            let shown = param(9, &shown, ParamKind::Button, None);
            effect.params.push(shown);
            Controls::of(&effect).unwrap().draws(&on, &[])
        };
        assert!(!draws("1.0.2") && !draws("1.0"));
        assert!(draws("1.1") && draws("1.1.0") && draws("2.0"));
    }

    #[test]
    fn controls_are_found_by_name_and_menus_by_text() {
        let glow = Controls::of(&older()).unwrap();
        let values = [
            (4, Value::Float(2.0)),
            (9, Value::Int(1)),
            (31, Value::Float(5.0)),
        ];
        let value = |id| values.iter().find(|v| v.0 == id).map(|v| &v.1);
        assert_eq!(
            glow.value(Control::Exposure, value),
            Some(&Value::Float(2.0))
        );
        // (Where it starts.)
        assert_eq!(
            glow.value(Control::Radius, value),
            Some(&Value::Float(500.0))
        );
        // "Add" is the first of this menu, and 2 here.
        assert_eq!(glow.choice(Control::Blend, value), Some(2));
        assert_eq!(glow.choice(Control::Blend, |_| None), Some(1));
        // It has no such control.
        assert_eq!(glow.value(Control::Aspect, value), None);
        // Another effect.
        assert!(Controls::of(&plugin(vec![slider(1, "Radius", 5.0)])).is_none());
    }

    /// What BAE does not know has to stay where it starts, also at keyframes and
    /// with no expression that could change it; what is known to do nothing need not.
    #[test]
    fn the_plug_in_draws_what_only_it_knows() {
        let glow = Controls::of(&older()).unwrap();
        let draws = |id, value| glow.draws(&[(id, value)], &[]);
        assert!(glow.draws(&[], &[]));
        assert!(draws(7, Value::Float(20.0)));
        assert!(draws(20, Value::Float(3.0)));
        assert!(!draws(20, Value::Float(4.0)));
        assert!(draws(21, Value::Float(6.0)));
        assert!(draws(32, Value::Float(7.0)));
        // A menu's text that is not known here.
        assert!(!draws(9, Value::Int(3)));
        assert!(draws(15, Value::String(String::new())));
        assert!(!draws(
            15,
            Value::PrimRef("/comp/layers/matte".parse().unwrap())
        ));

        let keys = |id, values: &[Value], expression: Option<&str>| ParameterKeys {
            id,
            keys: values
                .iter()
                .map(|v| ParameterKey {
                    time: bae_model::Time::ZERO,
                    keyframe: Keyframe::linear(v.clone()),
                })
                .collect(),
            spatial: false,
            expression: expression.map(str::to_owned),
        };
        let menu = |values: &[i64]| {
            let values: Vec<Value> = values.iter().map(|v| Value::Int(*v)).collect();
            glow.draws(&[], &[keys(9, &values, None)])
        };
        assert!(menu(&[1, 2]));
        assert!(!menu(&[1, 3]), "the plug-in from the first frame on");
        assert!(!glow.draws(&[], &[keys(9, &[], Some("1"))]));
        assert!(glow.deciding.contains(&9) && !glow.deciding.contains(&7));
    }
}
