//! UI skins (Preferences ▸ Appearance ▸ Skin): the colors the workbench is
//! drawn in. A skin changes looks only; layouts, shortcuts and what the viewers
//! show stay the same (docs/ui/skins.md).
//!
//! The UI keeps painting with the AE tokens of [`crate::theme::color`] (the
//! "source" colors, measured from AE's Darkest theme). A skin is a [`Palette`]
//! of semantic colors; [`Look`] maps every source color drawn to the skin's
//! color for the same role, after tessellation (`theme::apply_appearance`),
//! the way Color Theme brightens AE's grays. So the 900-odd places that paint
//! with a token need no change, and a role keeps one color everywhere:
//!
//! - grays go through a ramp anchored at the tokens' levels (`#1d` panel →
//!   `panel`, `#b1` text → `text`, …), so in-between grays land in between;
//! - a few tokens with a role of their own (accent, playhead, selection,
//!   keyframe, title bar, …) are matched exactly;
//! - other colors (labels, images, overlays on the viewer) stay as they are.
//!
//! Presets are TOML files in `assets/skins/`, compiled in. Custom skins are
//! the same format: Preferences keeps them, and Import / Export reads and
//! writes one file.

use bae_model::ColdSort as _;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use egui::Color32;
use serde::{Deserialize, Serialize};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

macro_rules! palette {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// The colors of a skin, by role. Every preset sets all of them; a file
        /// that leaves some out takes them from its `base` preset.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Palette {
            $($(#[$doc])* pub $name: Color32,)*
        }

        impl Palette {
            /// Token names, in file order.
            pub const NAMES: &[&str] = &[$(stringify!($name)),*];

            /// The color of the token `name`.
            pub fn get(&self, name: &str) -> Option<Color32> {
                match name {
                    $(stringify!($name) => Some(self.$name),)*
                    _ => None,
                }
            }

            /// The token `name`, to change it.
            pub fn get_mut(&mut self, name: &str) -> Option<&mut Color32> {
                match name {
                    $(stringify!($name) => Some(&mut self.$name),)*
                    _ => None,
                }
            }
        }
    };
}

palette! {
    /// Gaps between panels, the window behind them (AE `#000000`).
    window,
    /// Panel bodies and dialogs (AE `#1d1d1d`).
    panel,
    /// The Timeline's time graph and other secondary areas (AE `#262626`).
    surface,
    /// Wells: text fields, dropdowns, lists (AE `#0e0e0e`).
    field,
    /// A well under the pointer (AE `#161616`).
    field_hover,
    /// Layer rows in the Timeline, borders of fields (AE `#303030`).
    row,
    /// Rows and buttons under the pointer (AE `#2a2a2a`).
    hover,
    /// Pressed buttons, open menus (AE `#3d3d3d`).
    pressed,
    /// Raised controls: button borders, tracks, menu borders (AE `#4b4b4b`).
    control,
    /// Selected rows and on toggles (AE `#4b4b4b`).
    selected,
    /// The field behind a selected item's name (AE `#b1b1b1`).
    name_field,
    /// A selected item's name on `name_field` (AE `#1e1e1e`).
    name_text,
    /// Dividers and group frames (AE `#3a3a3a`).
    border,
    /// Lines between rows (AE `#0e0e0e`).
    separator,
    /// The window's title bar and dialog title bars (AE `#22282b`).
    title_bar,
    /// Title bar text (AE `#9ea4a7`).
    title_text,
    /// The brightest text: menus, alerts (AE `#ffffff`).
    text_bright,
    /// Emphasized text: selected items, headings (AE `#d1d1d1`).
    text_strong,
    /// Body text and icons (AE `#b1b1b1`).
    text,
    /// Secondary text (AE `#808080`).
    text_dim,
    /// Disabled text (AE `#5a5a5a`).
    text_disabled,
    /// Focus, values you can drag, links, selected keyframes (AE `#4096f3`).
    accent,
    /// The accent under the pointer, menu check marks (AE `#6caef6`).
    accent_hover,
    /// A quiet accent fill with body text on it (AE `#2859a8`).
    accent_dim,
    /// Default buttons, the current tool (AE `#066ce7`, `#2f6adf`).
    accent_fill,
    /// A default button under the pointer (AE `#1a7cf0`).
    accent_fill_hover,
    /// Text and icons on `accent_fill` (AE `#ffffff`).
    on_accent,
    /// The current-time indicator (AE: the accent).
    playhead,
    /// Keyframes that are not selected (AE `#b1b1b1`).
    keyframe,
    /// The work area bar (AE `#5e5f5f`).
    work_area,
    /// Cached frames, done (AE `#10bf20`).
    success,
    /// Warnings (AE `#f28c1a`).
    warning,
    /// Errors (AE `#e34a3c`).
    error,
}

/// Label names in the file (`[labels]`), for labels 1–16.
pub const LABEL_KEYS: [&str; 16] = [
    "red",
    "yellow",
    "aqua",
    "pink",
    "lavender",
    "peach",
    "sea_foam",
    "blue",
    "green",
    "purple",
    "orange",
    "brown",
    "fuchsia",
    "cyan",
    "sandstone",
    "dark_green",
];

/// The preset AE look (the default); Color Theme applies to it only.
pub const ADOBE: &str = "adobe";
/// Ids of custom skins start with this.
pub const CUSTOM_PREFIX: &str = "custom-";

/// Compiled-in presets, in menu order.
const PRESET_FILES: &[(&str, &str)] = &[
    (ADOBE, include_str!("../../../assets/skins/adobe.toml")),
    ("bae", include_str!("../../../assets/skins/bae.toml")),
    (
        "vscode-dark",
        include_str!("../../../assets/skins/vscode-dark.toml"),
    ),
    (
        "vscode-light",
        include_str!("../../../assets/skins/vscode-light.toml"),
    ),
    ("codex", include_str!("../../../assets/skins/codex.toml")),
    ("claude", include_str!("../../../assets/skins/claude.toml")),
    (
        "one-dark",
        include_str!("../../../assets/skins/one-dark.toml"),
    ),
    (
        "dracula",
        include_str!("../../../assets/skins/dracula.toml"),
    ),
    ("nord", include_str!("../../../assets/skins/nord.toml")),
    (
        "github-dark",
        include_str!("../../../assets/skins/github-dark.toml"),
    ),
];

/// A skin: a preset or one the user made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skin {
    /// A preset's id (`bae`, `nord`, …) or `custom-<n>`.
    pub id: String,
    /// English name (a custom skin's only name).
    pub name: String,
    /// Chinese name; empty: [`Skin::name`].
    pub name_zh: String,
    /// A light skin: dark text on light panels (the native title bar and menus
    /// follow).
    pub light: bool,
    /// The preset a custom skin started from (missing colors come from it).
    pub base: String,
    pub colors: Palette,
    /// Labels 1–16 (Preferences ▸ Labels keeps the user's own colors).
    pub labels: [Color32; 16],
}

/// A skin file that cannot be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SkinError {
    #[error("not a skin file: {0}")]
    Syntax(String),
    #[error("`{key}` is not a color (#rrggbb): {value}")]
    Color { key: String, value: String },
}

/// The file format (TOML; JSON in the preferences file).
#[derive(Debug, Default, Serialize, Deserialize)]
struct SkinFile {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name_zh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    light: Option<bool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    base: String,
    #[serde(default)]
    colors: BTreeMap<String, String>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
}

fn parse_hex(key: &str, value: &str) -> Result<Color32, SkinError> {
    bae_prefs::parse_color(value.trim())
        .map(|[r, g, b]| rgb(r, g, b))
        .ok_or_else(|| SkinError::Color {
            key: key.to_owned(),
            value: value.to_owned(),
        })
}

/// `#rrggbb`.
pub fn hex(c: Color32) -> String {
    bae_prefs::format_color([c.r(), c.g(), c.b()])
}

impl Skin {
    /// Reads a skin file (TOML). Colors it leaves out come from its `base`
    /// preset, or BAE's own skin.
    pub fn from_toml(id: &str, text: &str) -> Result<Skin, SkinError> {
        let file: SkinFile =
            toml::from_str(text).map_err(|e| SkinError::Syntax(e.message().to_owned()))?;
        let base = preset(&file.base).or_else(|| preset("bae"));
        Skin::from_file(id, file, base)
    }

    /// Reads a skin stored as JSON (the preferences file).
    pub fn from_json(id: &str, value: &serde_json::Value) -> Result<Skin, SkinError> {
        let file: SkinFile =
            serde_json::from_value(value.clone()).map_err(|e| SkinError::Syntax(e.to_string()))?;
        let base = preset(&file.base).or_else(|| preset("bae"));
        Skin::from_file(id, file, base)
    }

    /// `base` fills in what the file leaves out (AE's colors without one).
    fn from_file(id: &str, file: SkinFile, base: Option<&Skin>) -> Result<Skin, SkinError> {
        let (mut colors, mut labels, light) = base.map_or(
            (ADOBE_PALETTE, crate::theme::default_labels(), false),
            |p| (p.colors, p.labels, p.light),
        );
        for (key, value) in &file.colors {
            if let Some(slot) = colors.get_mut(key) {
                *slot = parse_hex(key, value)?;
            }
        }
        for (key, value) in &file.labels {
            if let Some(i) = LABEL_KEYS.iter().position(|k| k == key) {
                labels[i] = parse_hex(key, value)?;
            }
        }
        let light = file.light.unwrap_or(if file.colors.contains_key("panel") {
            luminance(colors.panel) > 0.4
        } else {
            light
        });
        Ok(Skin {
            id: id.to_owned(),
            name: file.name,
            name_zh: file.name_zh,
            light,
            base: file.base,
            colors,
            labels,
        })
    }

    fn to_file(&self) -> SkinFile {
        SkinFile {
            name: self.name.clone(),
            name_zh: self.name_zh.clone(),
            light: Some(self.light),
            base: self.base.clone(),
            colors: Palette::NAMES
                .iter()
                .filter_map(|n| Some(((*n).to_owned(), hex(self.colors.get(n)?))))
                .collect(),
            labels: LABEL_KEYS
                .iter()
                .zip(self.labels)
                .map(|(k, c)| ((*k).to_owned(), hex(c)))
                .collect(),
        }
    }

    /// The skin as JSON, as the preferences file keeps it.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self.to_file()).unwrap_or_default()
    }

    /// The skin as a file (Export…), colors in the documented order.
    pub fn to_toml(&self) -> String {
        let quote = |s: &str| toml::Value::String(s.to_owned()).to_string();
        let mut out = String::from(
            "# A BAE UI skin (Preferences > Appearance > Skin > Import...).\n\
             # Colors are #rrggbb; see docs/ui/skins.md for what each one paints.\n",
        );
        out += &format!("name = {}\n", quote(&self.name));
        if !self.name_zh.is_empty() {
            out += &format!("name_zh = {}\n", quote(&self.name_zh));
        }
        if !self.base.is_empty() {
            out += &format!("base = {}\n", quote(&self.base));
        }
        out += &format!("light = {}\n\n[colors]\n", self.light);
        for name in Palette::NAMES {
            if let Some(c) = self.colors.get(name) {
                out += &format!("{name} = \"{}\"\n", hex(c));
            }
        }
        out += "\n[labels]\n";
        for (key, c) in LABEL_KEYS.iter().zip(self.labels) {
            out += &format!("{key} = \"{}\"\n", hex(c));
        }
        out
    }

    /// The name in the UI language.
    pub fn display_name(&self) -> &str {
        if crate::i18n::lang() == crate::i18n::Lang::Zh && !self.name_zh.is_empty() {
            &self.name_zh
        } else {
            &self.name
        }
    }

    /// Whether this is a skin the user made.
    pub fn is_custom(&self) -> bool {
        self.id.starts_with(CUSTOM_PREFIX)
    }

    /// Sets one of the colors a custom skin edits ([`KeyColor`]); the others of
    /// its family move by the same amount (in OKLab), so the skin keeps its
    /// shades: a new background lightens or tints every panel, field and row.
    pub fn set_key_color(&mut self, key: KeyColor, to: Color32) {
        let from = self.key_color(key);
        if from == to {
            return;
        }
        let (fl, fa, fb) = oklab(from);
        let (tl, ta, tb) = oklab(to);
        let (dl, da, db) = (tl - fl, ta - fa, tb - fb);
        for name in key.family() {
            if let Some(slot) = self.colors.get_mut(name) {
                let (l, a, b) = oklab(*slot);
                *slot = from_oklab(l + dl, a + da, b + db);
            }
        }
        // The key color itself lands exactly where it was put.
        if let Some(slot) = self.colors.get_mut(key.token()) {
            *slot = to;
        }
        match key {
            KeyColor::Accent => {
                // Text on buttons: white or a dark ink, whichever reads better;
                // the buttons darken or lighten until it reads (AA).
                let dark = if luminance(self.colors.panel) < 0.2 {
                    self.colors.panel
                } else {
                    rgb(0x14, 0x14, 0x14)
                };
                let fill = self.colors.accent_fill;
                let ink = if contrast(Color32::WHITE, fill) >= contrast(dark, fill) {
                    Color32::WHITE
                } else {
                    dark
                };
                self.colors.on_accent = ink;
                let toward = if ink == Color32::WHITE { -1.0 } else { 1.0 };
                for slot in [
                    &mut self.colors.accent_fill,
                    &mut self.colors.accent_fill_hover,
                ] {
                    let (mut l, a, b) = oklab(*slot);
                    while contrast(ink, from_oklab(l, a, b)) < 4.6 && (0.0..=1.0).contains(&l) {
                        l += 0.01 * toward;
                    }
                    *slot = from_oklab(l, a, b);
                }
            }
            KeyColor::Background => self.light = luminance(self.colors.panel) > 0.4,
            KeyColor::Text | KeyColor::Playhead => {}
        }
    }

    /// The current value of a key color.
    pub fn key_color(&self, key: KeyColor) -> Color32 {
        self.colors.get(key.token()).unwrap_or_default()
    }
}

/// The colors a custom skin edits directly; each moves its family along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyColor {
    Accent,
    Background,
    Text,
    Playhead,
}

impl KeyColor {
    pub const ALL: [KeyColor; 4] = [
        KeyColor::Accent,
        KeyColor::Background,
        KeyColor::Text,
        KeyColor::Playhead,
    ];

    /// The token that is set exactly.
    pub fn token(self) -> &'static str {
        match self {
            KeyColor::Accent => "accent",
            KeyColor::Background => "panel",
            KeyColor::Text => "text",
            KeyColor::Playhead => "playhead",
        }
    }

    /// The English label (translated with `tr`).
    pub fn label(self) -> &'static str {
        match self {
            KeyColor::Accent => "Accent Color",
            KeyColor::Background => "Background Color",
            KeyColor::Text => "Text Color",
            KeyColor::Playhead => "Current Time Indicator",
        }
    }

    /// Tokens that move with this one.
    fn family(self) -> &'static [&'static str] {
        match self {
            KeyColor::Accent => &[
                "accent",
                "accent_hover",
                "accent_dim",
                "accent_fill",
                "accent_fill_hover",
            ],
            KeyColor::Background => &[
                "window",
                "panel",
                "surface",
                "field",
                "field_hover",
                "row",
                "hover",
                "pressed",
                "control",
                "selected",
                "border",
                "separator",
                "title_bar",
                "work_area",
            ],
            KeyColor::Text => &[
                "text_bright",
                "text_strong",
                "text",
                "text_dim",
                "text_disabled",
                "title_text",
                "keyframe",
            ],
            KeyColor::Playhead => &["playhead"],
        }
    }
}

/// AE's own colors, the source of every mapping (and the Adobe preset).
const ADOBE_PALETTE: Palette = Palette {
    window: rgb(0x00, 0x00, 0x00),
    panel: rgb(0x1d, 0x1d, 0x1d),
    surface: rgb(0x26, 0x26, 0x26),
    field: rgb(0x0e, 0x0e, 0x0e),
    field_hover: rgb(0x16, 0x16, 0x16),
    row: rgb(0x30, 0x30, 0x30),
    hover: rgb(0x2a, 0x2a, 0x2a),
    pressed: rgb(0x3d, 0x3d, 0x3d),
    control: rgb(0x4b, 0x4b, 0x4b),
    selected: rgb(0x4b, 0x4b, 0x4b),
    name_field: rgb(0xb1, 0xb1, 0xb1),
    name_text: rgb(0x1e, 0x1e, 0x1e),
    border: rgb(0x3a, 0x3a, 0x3a),
    separator: rgb(0x0e, 0x0e, 0x0e),
    title_bar: rgb(0x22, 0x28, 0x2b),
    title_text: rgb(0x9e, 0xa4, 0xa7),
    text_bright: rgb(0xff, 0xff, 0xff),
    text_strong: rgb(0xd1, 0xd1, 0xd1),
    text: rgb(0xb1, 0xb1, 0xb1),
    text_dim: rgb(0x80, 0x80, 0x80),
    text_disabled: rgb(0x5a, 0x5a, 0x5a),
    accent: rgb(0x40, 0x96, 0xf3),
    accent_hover: rgb(0x6c, 0xae, 0xf6),
    accent_dim: rgb(0x28, 0x59, 0xa8),
    accent_fill: rgb(0x2f, 0x6a, 0xdf),
    accent_fill_hover: rgb(0x1a, 0x7c, 0xf0),
    on_accent: rgb(0xff, 0xff, 0xff),
    playhead: rgb(0x40, 0x96, 0xf3),
    keyframe: rgb(0xb1, 0xb1, 0xb1),
    work_area: rgb(0x5e, 0x5f, 0x5f),
    success: rgb(0x10, 0xbf, 0x20),
    warning: rgb(0xf2, 0x8c, 0x1a),
    error: rgb(0xe3, 0x4a, 0x3c),
};

/// Every preset, in menu order (parsed once).
pub fn presets() -> &'static [Skin] {
    static PRESETS: OnceLock<Vec<Skin>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        PRESET_FILES
            .iter()
            .filter_map(|(id, text)| {
                match toml::from_str::<SkinFile>(text)
                    .map_err(|e| SkinError::Syntax(e.message().to_owned()))
                    .and_then(|file| Skin::from_file(id, file, None))
                {
                    Ok(skin) => Some(skin),
                    Err(error) => {
                        tracing::error!("built-in skin {id}: {error}");
                        None
                    }
                }
            })
            .collect()
    })
}

/// The preset `id`.
pub fn preset(id: &str) -> Option<&'static Skin> {
    presets().iter().find(|s| s.id == id)
}

/// The skin Preferences selects: `None` for the Adobe skin (drawn by Color
/// Theme as AE draws it), or when the selected custom skin is gone.
pub fn selected(prefs: &bae_prefs::Preferences) -> Option<Skin> {
    let id = prefs.str(bae_prefs::keys::SKIN);
    if id == ADOBE {
        return None;
    }
    if let Some(p) = preset(id) {
        return Some(p.clone());
    }
    let value = prefs.custom_skin(id)?;
    match Skin::from_json(id, value) {
        Ok(skin) => Some(skin),
        Err(error) => {
            tracing::warn!("custom skin {id}: {error}");
            None
        }
    }
}

/// Every skin Preferences offers: the presets, then the user's (by name).
pub fn all(prefs: &bae_prefs::Preferences) -> Vec<Skin> {
    let mut custom: Vec<Skin> = prefs
        .custom_skins()
        .filter_map(|(id, v)| Skin::from_json(id, v).ok())
        .collect();
    custom.cold_sort_by_key(|s| s.name.to_lowercase());
    presets().iter().cloned().chain(custom).collect()
}

/// An id for a new custom skin in `prefs`.
pub fn new_custom_id(prefs: &bae_prefs::Preferences) -> String {
    (1..)
        .map(|n| format!("{CUSTOM_PREFIX}{n}"))
        .find(|id| prefs.custom_skin(id).is_none())
        .unwrap_or_default()
}

// ---- mapping ------------------------------------------------------------------------

/// A source gray level and the palette token drawn for it. Grays in between
/// are interpolated.
const RAMP: [(u8, &str); 15] = [
    (0x00, "window"),
    (0x0e, "field"),
    (0x16, "field_hover"),
    (0x1d, "panel"),
    (0x26, "surface"),
    (0x2a, "hover"),
    (0x30, "row"),
    (0x3a, "border"),
    (0x3d, "pressed"),
    (0x4b, "control"),
    (0x5a, "text_disabled"),
    (0x80, "text_dim"),
    (0xb1, "text"),
    (0xd1, "text_strong"),
    (0xff, "text_bright"),
];

/// Source colors with a role of their own, matched exactly (or, for colored
/// ones drawn see-through, nearly), and the token they become.
fn source_keys() -> Vec<(Color32, &'static str)> {
    use crate::dialog;
    use crate::theme::color;
    vec![
        (color::SEPARATOR, "separator"),
        (color::ROW_SELECTED, "selected"),
        (color::NAME_FIELD, "name_field"),
        (color::NAME_TEXT, "name_text"),
        (color::PANEL_DARK_TEXT, INK),
        (color::KEYFRAME, "keyframe"),
        (color::ON_ACCENT, "on_accent"),
        (color::WORK_AREA, "work_area"),
        (color::ACCENT, "accent"),
        (color::PLAYHEAD, "playhead"),
        (color::ACCENT_HOVER, "accent_hover"),
        (dialog::MENU_CHECK, "accent_hover"),
        // The shortcut editor's focus.
        (rgb(0x4e, 0xa9, 0xf6), "accent_hover"),
        (color::ACCENT_DIM, "accent_dim"),
        // The frame number under the Timeline's current time is text.
        (color::ACCENT_DARK, "accent"),
        (color::TOOL_SELECTED, "accent_fill"),
        (dialog::OK_FILL, "accent_fill"),
        // Home's buttons; the shortcut editor's pressed key.
        (rgb(0x14, 0x73, 0xe6), "accent_fill"),
        (rgb(0x00, 0x71, 0xca), "accent_fill"),
        (dialog::OK_HOVER, "accent_fill_hover"),
        (rgb(0x0d, 0x66, 0xd0), "accent_fill_hover"),
        (dialog::ALERT_RING, "accent"),
        (color::TITLE_BAR, "title_bar"),
        (color::FLOATING_BAR, "title_bar"),
        (dialog::TITLE_BG, "title_bar"),
        (color::TITLE_TEXT, "title_text"),
        (dialog::TITLE_INK, "title_text"),
        (color::TITLE_HIGHLIGHT, TITLE_HIGHLIGHT),
        (color::CACHE_GREEN, "success"),
        // The Timeline's cache bar.
        (rgb(0x10, 0xc0, 0x20), "success"),
        (dialog::ALERT_WARNING, "warning"),
        (dialog::ALERT_ERROR, "error"),
    ]
}

/// Not a token: the title bar's top highlight, a touch above the bar.
const TITLE_HIGHLIGHT: &str = "title_highlight";
/// Not a token: dark text on light colors (labels): the skin's darkest of
/// panel and strong text.
const INK: &str = "ink";

/// A skin's color mapping: source color (premultiplied) → skin color.
#[derive(Clone, Debug)]
pub struct Look {
    ramp: [[u8; 3]; 256],
    /// Source, skin color, whether see-through draws of it match nearly.
    keys: Vec<([u8; 3], [u8; 3], bool)>,
}

impl Look {
    pub fn new(skin: &Skin) -> Look {
        let p = &skin.colors;
        let c = |name: &str| {
            let c = match name {
                TITLE_HIGHLIGHT => crate::theme::lerp(p.title_bar, p.title_text, 0.18),
                INK if luminance(p.text_strong) < luminance(p.panel) => p.text_strong,
                INK => p.panel,
                _ => p.get(name).unwrap_or_default(),
            };
            [c.r(), c.g(), c.b()]
        };
        let mut ramp = [[0; 3]; 256];
        for w in RAMP.windows(2) {
            let ((l0, n0), (l1, n1)) = (w[0], w[1]);
            let (c0, c1) = (c(n0), c(n1));
            for level in l0..=l1 {
                let t = f32::from(level - l0) / f32::from(l1 - l0);
                ramp[usize::from(level)] = std::array::from_fn(|i| lerp_u8(c0[i], c1[i], t));
            }
        }
        let mut keys: Vec<([u8; 3], [u8; 3], bool)> = Vec::new();
        let on_accent = crate::theme::color::ON_ACCENT;
        for (source, token) in source_keys() {
            let key = [source.r(), source.g(), source.b()];
            // Grays one level off AE's match exactly; colors (and the text on
            // buttons, five levels off white) also when drawn see-through.
            let near = !is_gray(key) || source == on_accent;
            if !keys.iter().any(|(k, _, _)| *k == key) {
                keys.push((key, c(token), near));
            }
        }
        Look { ramp, keys }
    }

    /// `c` (premultiplied) as the skin draws it.
    pub fn map(&self, c: Color32) -> Color32 {
        self.map_with(c, |v| v)
    }

    /// Like [`Look::map`]; grays first go through `text` (Accessibility Color
    /// Contrast brightens glyphs).
    pub fn map_with(&self, c: Color32, text: impl Fn(f32) -> f32) -> Color32 {
        let alpha = c.a();
        if alpha == 0 {
            return c;
        }
        let a = u32::from(alpha);
        let un = |v: u8| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8;
        let src = [un(c.r()), un(c.g()), un(c.b())];
        let out = self.map_rgb(src, alpha, text);
        match out {
            Some(o) if alpha == 255 => Color32::from_rgb(o[0], o[1], o[2]),
            Some(o) => {
                let pre = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
                Color32::from_rgba_premultiplied(pre(o[0]), pre(o[1]), pre(o[2]), alpha)
            }
            None => c,
        }
    }

    fn map_rgb(&self, src: [u8; 3], alpha: u8, text: impl Fn(f32) -> f32) -> Option<[u8; 3]> {
        if alpha == 255 {
            if let Some((_, out, _)) = self.keys.iter().find(|(k, _, _)| *k == src) {
                return Some(*out);
            }
        } else {
            // Unpremultiplying a see-through color is off by up to 255 / 2a.
            let tolerance = (255 / (2 * i32::from(alpha))) + 1;
            let near = self
                .keys
                .iter()
                .filter(|(_, _, near)| *near)
                .map(|(k, out, _)| {
                    let d = (0..3)
                        .map(|i| (i32::from(k[i]) - i32::from(src[i])).abs())
                        .max()
                        .unwrap_or(0);
                    (d, out)
                })
                .filter(|(d, _)| *d <= tolerance)
                .min_by_key(|(d, _)| *d);
            if let Some((_, out)) = near {
                return Some(*out);
            }
        }
        if !is_gray(src) {
            return None;
        }
        let level = (f32::from(src[0]) + f32::from(src[1]) + f32::from(src[2])) / 3.0;
        let level = text(level).round().clamp(0.0, 255.0) as usize;
        Some(self.ramp[level])
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// A gray as AE's themes see one: channels within 6 levels.
fn is_gray(c: [u8; 3]) -> bool {
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    max - min <= 6
}

// ---- color math ---------------------------------------------------------------------

fn to_linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Relative luminance (WCAG 2).
pub fn luminance(c: Color32) -> f32 {
    0.2126 * to_linear(c.r()) + 0.7152 * to_linear(c.g()) + 0.0722 * to_linear(c.b())
}

/// WCAG 2 contrast ratio of two opaque colors (1–21; AA body text needs 4.5).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// OKLab (L, a, b) of an sRGB color.
pub fn oklab(c: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (to_linear(c.r()), to_linear(c.g()), to_linear(c.b()));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// The sRGB color of OKLab (L, a, b), clipped to the gamut.
pub fn from_oklab(l: f32, a: f32, b: f32) -> Color32 {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Color32::from_rgb(
        from_linear(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        from_linear(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        from_linear(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    )
}

/// OKLab distance (about 0.02 is a just-noticeable difference).
pub fn difference(a: Color32, b: Color32) -> f32 {
    let (a, b) = (oklab(a), oklab(b));
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) + (a.2 - b.2).powi(2)).sqrt()
}

#[cfg(test)]
mod tests;
