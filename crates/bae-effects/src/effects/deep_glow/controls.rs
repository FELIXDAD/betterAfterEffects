//! Where an installed Deep Glow has the controls of the glow: found by the numbers Deep Glow 2
//! has for them, or by name, as not all versions have the same ones and the first Deep Glow's
//! numbers are not known; and whether BAE draws an effect with what they are set to.

use bae_model::effect::OWN_LAYER;
use bae_model::{EffectDef, EffectParamDef, ParamKind, Value};
use bae_render::effect::ParameterKeys;

use crate::plugin_controls::{Holds, Known, LINE, Told, in_english};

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

use Holds::{Layer, Menu, Number, Switch};

/// The effect whose numbers are in [`CONTROLS`], [`NO_MATTER`] and [`OLD`]: Deep Glow 2, whose
/// versions 1.0.2 and 1.1.0 have the same ones. (Those of the first Deep Glow are not known.)
const NUMBERED: &str = "PEDG2";

const fn is(control: Control, id: u32, name: &'static str, holds: Holds) -> Known<Control> {
    Known {
        control,
        id,
        name,
        holds,
    }
}

const CONTROLS: &[Known<Control>] = &[
    is(Control::Radius, 17, "Radius", Number),
    is(Control::Exposure, 18, "Exposure", Number),
    is(
        Control::Mode,
        103,
        "Glow Mode",
        Menu(&[&["Exponential", "Lens Iris"]]),
    ),
    is(
        Control::Blend,
        24,
        "Blend Mode",
        Menu(&[&["Screen", "Add"]]),
    ),
    is(
        Control::By,
        95,
        "Threshold Mode",
        Menu(&[
            &["Chrominance", "Luminance"],
            &["Standard (Per Channel)", "Saturation", "Luminance"],
        ]),
    ),
    is(Control::Threshold, 20, "Threshold", Number),
    is(Control::Soft, 21, "Threshold Smooth", Number),
    is(Control::Saturation, 96, "Saturation Bias", Number),
    is(Control::MaskLayer, 150, "Mask Layer", Layer),
    is(Control::AutoGamma, 26, "Auto Detect Gamma", Switch),
    is(Control::Gamma, 154, "Gamma Correction", Number),
    is(Control::Aspect, 31, "Aspect Ratio", Number),
    is(Control::Angled, 32, "Enable Angle", Switch),
    is(Control::Angle, 33, "Aspect Angle", Number),
    is(Control::Moved, 36, "Enable Pixel Aberration", Switch),
    is(
        Control::MovedChannels,
        37,
        "Aberration Channels",
        Menu(&[&["Red & Green", "Red & Blue", "Green & Blue"]]),
    ),
    is(Control::MovedBy, 38, "Pixel Offset", Number),
    is(Control::Widths, 1036, "Enable Glow Aberration", Switch),
    is(Control::WidthRed, 97, "Multiply Red", Number),
    is(Control::WidthGreen, 98, "Multiply Green", Number),
    is(Control::WidthBlue, 99, "Multiply Blue", Number),
    is(
        Control::Tint,
        43,
        "Tint Mode",
        Menu(&[&["Off", LINE, "Monocolor", "Duocolor"]]),
    ),
    is(
        Control::TintBlend,
        67,
        "Tint Blend Mode",
        Menu(&[&["Multiply", "Overlay", "Soft Light"]]),
    ),
    is(Control::Color, 42, "Color", Holds::Color),
    is(Control::Outer, 66, "Color Outer", Holds::Color),
    is(Control::TintStrength, 44, "Tint Strength", Number),
    is(
        Control::Tone,
        93,
        "Operation",
        Menu(&[&[
            "None",
            LINE,
            "ACES Filmic",
            "Filmic",
            "Hable Filmic",
            "Reinhard",
            "Reinhard 2",
            LINE,
            "Clamp Chroma",
        ]]),
    ),
    is(Control::ToneMix, 82, "Mix", Number),
    is(Control::Dirt, 86, "Texture", Layer),
    is(
        Control::Quality,
        48,
        "Quality Preset",
        Menu(&[&[
            "Draft", "Low", "Medium", "Standard", "High", "Extreme", LINE, "Custom",
        ]]),
    ),
    is(
        Control::View,
        135,
        "View",
        Menu(&[&[
            "Final Result",
            "Glow Input",
            LINE,
            "Lens Dirt Input",
            "Lens Dirt Matte",
            "Lens Dirt Matted",
        ]]),
    ),
    is(
        Control::DebugView,
        136,
        "Debug View",
        Menu(&[&["Blur W", "Blur H", "None"]]),
    ),
    is(Control::SourceOpacity, 54, "Source Opacity", Number),
    is(Control::Unmult, 55, "Unmult", Switch),
];

/// What the text of a menu is here; any other is the plug-in's.
fn meaning(control: Control, text: &str) -> Option<i64> {
    let texts: &[(&str, i64)] = match control {
        Control::Mode => &[("Exponential", 1)],
        Control::Blend => &[("Screen", 1), ("Add", 2)],
        // (1.0.2 calls the first one so, and has Saturation too.)
        Control::By => &[
            ("Chrominance", 1),
            ("Standard (Per Channel)", 1),
            ("Luminance", 2),
        ],
        Control::MovedChannels => &[("Red & Green", 1), ("Red & Blue", 2), ("Green & Blue", 3)],
        Control::Tint => &[("Off", 1), ("Monocolor", 3), ("Duocolor", 4)],
        Control::TintBlend => &[("Multiply", 1), ("Overlay", 2), ("Soft Light", 3)],
        Control::Tone => &[
            ("None", 0),
            ("ACES Filmic", 3),
            ("Filmic", 4),
            ("Hable Filmic", 5),
            ("Reinhard", 6),
            ("Reinhard 2", 7),
        ],
        Control::Quality => &[
            ("Draft", 0),
            ("Low", 1),
            ("Medium", 2),
            ("Standard", 3),
            ("High", 4),
            ("Extreme", 5),
            ("Custom", 6),
        ],
        Control::View => &[("Final Result", 1), ("Glow Input", 2)],
        Control::DebugView => &[("None", 0)],
        _ => &[],
    };
    texts.iter().find(|(t, _)| *t == text).map(|t| t.1)
}

/// Controls that change nothing BAE draws, whatever they are set to: they are for what
/// a [`Layer`] or a menu above already leaves to the plug-in, or say how it computes.
/// (Checked: the picture stays as it is.)
const NO_MATTER: &[(u32, &str)] = &[
    // For Lens Iris. (Of the two called View the first has it; by name they are told apart by
    // what is in them.)
    (53, "View Iris"),
    (105, "Iris Layer"),
    (107, "Iris Sampling Quality"),
    (118, "Iris Iterations"),
    (119, "Radii Easing"),
    (131, "Iris Sample Quality"),
    (146, "Iris Cull Small Values"),
    (1048, "Quality Preset Iris"),
    // For a mask layer, and the texture of the lens dirt.
    (151, "Mask Mode"),
    (152, "Mask Invert"),
    (88, "Opacity"),
    (148, "Inherit Glow Color"),
    (89, "Matte Exposure"),
    (90, "Matte Gamma"),
    (120, "Repeat Edges"),
    // How it computes. (The first three are for the quality Custom, which has the look
    // of what they start at.)
    (49, "Resolution"),
    (50, "Steps Multiplier"),
    (51, "Glow Iterations"),
    (94, "Half Float"),
    (1107, "Render Quality (Quantization)"),
    (64, "Buffer Expansion Mode"),
    (65, "Aux Buffer Expansion"),
    (143, "Simplified Exposure"),
    (155, "Pre Proc Solid Fill"),
    (59, "Left"),
    (60, "Top"),
    (61, "Right"),
    (62, "Bottom"),
    (109, "Metal GPU Capture"),
    (137, "Shaders Per Frame"),
    (57, "Show Buffers"),
    (132, "Draw Dimensions Comp UI"),
    (114, "cout PreRender Rects"),
    (115, "cout Buffer Dims"),
];

/// What the plug-in keeps for old projects only, which does nothing: a group of these, and
/// two outside of it. Also what has the word in its name.
const OLD: &[(u32, &str)] = &[(133, "Deprecated"), (58, "Deprecated"), (102, "Deprecated")];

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
        let told = Told::of(plugin, NUMBERED, CONTROLS);
        let is_old = |p: &EffectParamDef| {
            p.name.contains("Deprecated") || (told.by_number && told.is_one(p, OLD))
        };
        let mut found: Vec<Found> = Vec::new();
        let mut decide = Vec::new();
        // The groups a parameter is in; what the plug-in keeps for old projects only
        // does nothing.
        let mut groups: Vec<bool> = Vec::new();
        for p in &plugin.params {
            match p.kind {
                ParamKind::GroupStart => {
                    let old = is_old(p) || groups.last() == Some(&true);
                    groups.push(old);
                }
                ParamKind::GroupEnd => {
                    groups.pop();
                }
                _ => {}
            }
            let old = groups.last() == Some(&true) || is_old(p);
            if old || !holds_a_value(&p.kind) {
                continue;
            }
            // (2 has two called View: the one with the iris in it is for Lens Iris.)
            let for_iris = |p: &EffectParamDef| {
                matches!(&p.kind, ParamKind::Popup { options }
                    if options.iter().any(|o| o == "View Iris"))
            };
            let views = plugin.params.iter().filter(|q| q.name == p.name).count();
            let iris = !told.by_number && views > 1 && for_iris(p);
            if told.is_one(p, NO_MATTER) || iris {
                continue;
            }
            let known = told
                .control(p)
                .filter(|k| found.iter().all(|f| f.control != k.control));
            let mut numbers = Vec::new();
            match (known.map(|k| (k.control, k.holds)), &p.kind) {
                (Some((control, Menu(menus))), ParamKind::Popup { options }) => {
                    let texts = in_english(options, menus).into_iter();
                    numbers = texts.map(|text| meaning(control, text)).collect();
                    let drawn = numbers.iter().map(Option::is_some).collect();
                    decide.push((p.id, Decides::Menu(drawn)));
                }
                (Some((_, Layer)), _) if p.flags.default_ref != OWN_LAYER => {
                    decide.push((p.id, Decides::NoLayer));
                }
                (Some((Control::Widths, _)), _) if !draws_widths => {
                    decide.push((p.id, Decides::Stays(p.default.clone())));
                }
                (Some((_, Number | Switch | Holds::Color)), _) => {}
                _ => decide.push((p.id, Decides::Stays(p.default.clone()))),
            }
            if let Some(known) = known {
                found.push(Found {
                    control: known.control,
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

    /// Deep Glow 2 with the controls known of it, each text as `text` has it.
    fn second(text: impl Fn(&str) -> String) -> EffectDef {
        let control = |k: &Known<Control>| match k.holds {
            Number => slider(k.id, k.name, 1.0),
            Switch => param(k.id, k.name, ParamKind::Checkbox, Some(Value::Bool(false))),
            Holds::Color => param(k.id, k.name, ParamKind::Color, None),
            Layer => param(k.id, k.name, ParamKind::Layer, None),
            Menu(menus) => menu(k.id, k.name, menus[0], 1),
        };
        let mut params = vec![param(2, "Deep Glow 2 v1.1.0", ParamKind::Button, None)];
        params.extend(CONTROLS.iter().map(control));
        params.extend([
            menu(53, "View", &["Final Result", "Glow Input", "View Iris"], 1),
            slider(118, "Iris Iterations", 10.0),
            slider(9999, "New", 1.0),
            param(133, "Deprecated", ParamKind::GroupStart, None),
            slider(27, "Gamma Correction", 1.0),
            param(134, "", ParamKind::GroupEnd, None),
        ]);
        for p in &mut params[1..] {
            p.name = text(&p.name);
            if let ParamKind::Popup { options } = &mut p.kind {
                for option in options.iter_mut().filter(|o| *o != LINE) {
                    *option = text(option);
                }
            }
        }
        EffectDef {
            match_name: NUMBERED.into(),
            ..plugin(params)
        }
    }

    /// The names of a translated one are others, its numbers are not.
    #[test]
    fn a_translated_plug_in_has_the_same_controls() {
        let english = second(str::to_owned);
        let translated = second(|text| format!("译 {text}"));
        let layer = Value::PrimRef("/comp/layers/matte".parse().unwrap());
        for effect in [&english, &translated] {
            let glow = Controls::of(effect).unwrap();
            assert_eq!(glow.found.len(), CONTROLS.len());
            for (found, known) in glow.found.iter().zip(CONTROLS) {
                assert_eq!((found.control, found.id), (known.control, known.id));
            }
            let set = [(43, Value::Int(4)), (24, Value::Int(2))];
            let value = |id| set.iter().find(|v| v.0 == id).map(|v| &v.1);
            assert_eq!(glow.choice(Control::Tint, value), Some(4));
            assert_eq!(glow.choice(Control::Blend, value), Some(2));
            assert_eq!(glow.choice(Control::Quality, |_| None), Some(0));
            for (id, value, drawn) in [
                (17, Value::Float(200.0), true),
                (118, Value::Float(3.0), true),
                (53, Value::Int(3), true),
                (27, Value::Float(3.0), true),
                (93, Value::Int(7), true),
                // Clamp Chroma, Lens Iris, a mask layer, and what is not known.
                (93, Value::Int(9), false),
                (103, Value::Int(2), false),
                (150, layer.clone(), false),
                (9999, Value::Float(3.0), false),
            ] {
                let draws = glow.draws(&[(id, value)], &[]);
                assert_eq!(draws, drawn, "{id}, {}", effect.params[1].name);
            }
        }
    }

    /// A version with other numbers is told by its names, or left to the plug-in: never by
    /// numbers that mean something else.
    #[test]
    fn other_numbers_are_not_taken_for_those_known() {
        let renumbered = |mut effect: EffectDef| {
            // (Radius is where Glow Mode was, and the other way round.)
            for p in &mut effect.params {
                p.id = match p.id {
                    17 => 103,
                    103 => 17,
                    id => id,
                };
            }
            effect
        };
        let glow = Controls::of(&renumbered(second(str::to_owned))).unwrap();
        let radius = glow.place(Control::Radius).unwrap();
        assert_eq!(radius.id, 103);
        assert!(glow.draws(&[(103, Value::Float(5.0))], &[]));
        assert!(Controls::of(&renumbered(second(|text| format!("译 {text}")))).is_none());
        // The first Deep Glow has numbers of its own.
        let mut first = second(|text| format!("译 {text}"));
        first.match_name = "PEDG".into();
        assert!(Controls::of(&first).is_none());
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
