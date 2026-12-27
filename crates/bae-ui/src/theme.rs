//! Theme tokens for the AE-style dark UI.
//!
//! Colors were measured from After Effects 2026 (default brightness) on macOS and are
//! stored as the raw display values, so the shell looks the same when shown side by side.
//! Metrics are in egui points (1 pt = 2 px on a Retina display).
//!
//! The UI always paints with these tokens. Preferences ▸ Appearance ▸ Skin and
//! Color Theme recolor the tessellated frame ([`apply_appearance`]): a skin
//! ([`crate::skin`]) maps every token to its own color for the same role.

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Galley, TextStyle};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub mod color {
    use super::rgb;
    use egui::Color32;

    /// Gaps between panels and the window background.
    pub const APP_BG: Color32 = rgb(0x00, 0x00, 0x00);
    pub const TITLE_BAR: Color32 = rgb(0x22, 0x28, 0x2b);
    /// The line under AE's title bar.
    pub const TITLE_LINE: Color32 = rgb(0x23, 0x23, 0x23);
    /// A floating panel window's title bar (AE 26.2.1 on macOS).
    pub const FLOATING_BAR: Color32 = rgb(0x2c, 0x2a, 0x2b);
    /// The line around a floating panel window drawn inside the app window, and
    /// its shadow: what the system draws around a window of its own (the shadow
    /// is blue enough to stay dark in the light theme).
    pub const FLOATING_EDGE: Color32 = rgb(0x6a, 0x6a, 0x6b);
    pub const FLOATING_SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 7, 0xa0);
    pub const TITLE_TEXT: Color32 = rgb(0x9e, 0xa4, 0xa7);
    /// 1px highlight along the top edge of the title bar.
    pub const TITLE_HIGHLIGHT: Color32 = rgb(0x4d, 0x54, 0x57);
    pub const TRAFFIC_CLOSE: Color32 = rgb(0xff, 0x5c, 0x5f);
    pub const TRAFFIC_MIN: Color32 = rgb(0xfa, 0xc8, 0x00);
    pub const TRAFFIC_ZOOM: Color32 = rgb(0x34, 0xc7, 0x59);
    pub const TRAFFIC_IDLE: Color32 = rgb(0x5a, 0x5d, 0x5e);
    pub const PANEL: Color32 = rgb(0x1d, 0x1d, 0x1d);
    /// Darker wells: search fields, dropdowns, list separators.
    pub const FIELD: Color32 = rgb(0x0e, 0x0e, 0x0e);
    pub const FIELD_BORDER: Color32 = rgb(0x30, 0x30, 0x30);
    /// Lines between rows: AE's #0e0e0e, one level bluer so skins can tell
    /// them from wells (invisible).
    pub const SEPARATOR: Color32 = rgb(0x0e, 0x0e, 0x0f);
    pub const DIVIDER: Color32 = rgb(0x3a, 0x3a, 0x3a);
    pub const TEXT: Color32 = rgb(0xb1, 0xb1, 0xb1);
    pub const TEXT_STRONG: Color32 = rgb(0xd1, 0xd1, 0xd1);
    pub const TEXT_DIM: Color32 = rgb(0x80, 0x80, 0x80);
    pub const TEXT_DISABLED: Color32 = rgb(0x5a, 0x5a, 0x5a);
    pub const ICON: Color32 = rgb(0xb1, 0xb1, 0xb1);
    pub const ICON_DIM: Color32 = rgb(0x7a, 0x7a, 0x7a);
    /// Focus border, hot text, current-time indicator, links.
    pub const ACCENT: Color32 = rgb(0x40, 0x96, 0xf3);
    pub const ACCENT_DIM: Color32 = rgb(0x28, 0x59, 0xa8);
    pub const ACCENT_HOVER: Color32 = rgb(0x6c, 0xae, 0xf6);
    /// 1pt border of the focused panel frame.
    pub const FOCUS: Color32 = rgb(0x40, 0x96, 0xf3);
    /// The current-time indicator: AE's accent, one level bluer so skins can
    /// give it its own color (invisible).
    pub const PLAYHEAD: Color32 = rgb(0x40, 0x96, 0xf4);
    /// Text and icons on [`TOOL_SELECTED`] and default buttons: white with a
    /// trace of blue, far enough from white for skins to tell them apart
    /// even while a dialog fades in (invisible on the blue).
    pub const ON_ACCENT: Color32 = rgb(0xfa, 0xfa, 0xff);
    /// AE's frame count under the Timeline's current time.
    pub const ACCENT_DARK: Color32 = rgb(0x1a, 0x66, 0xc0);
    /// Gray rule under hot text fields in the Properties panel.
    pub const UNDERLINE: Color32 = rgb(0x6a, 0x6a, 0x6a);
    /// Keyframe navigator diamond when the playhead is not on a key.
    pub const KEY_OFF: Color32 = rgb(0x8c, 0x8c, 0x8c);
    pub const FIELD_HOVER: Color32 = rgb(0x16, 0x16, 0x16);
    /// Empty switch cells in the timeline.
    pub const SWITCH_BG: Color32 = rgb(0x0e, 0x0e, 0x0e);
    /// Underline of the active tab and active tab text.
    pub const TAB_ACTIVE: Color32 = rgb(0xd0, 0xd0, 0xd0);
    pub const TAB_INACTIVE: Color32 = rgb(0xb0, 0xb0, 0xb0);
    pub const TAB_CLOSE: Color32 = rgb(0x96, 0x96, 0x96);
    /// Separator before the tab overflow chevron.
    pub const TAB_SEPARATOR: Color32 = rgb(0x4b, 0x4b, 0x4b);
    /// The drop zone under the pointer while a panel is dragged, over
    /// [`DROP_ZONE_IDLE`] (AE 26.2.1: the blue-violet center, #35354c over
    /// a #262626 panel).
    pub const DROP_ZONE: Color32 = Color32::from_rgba_premultiplied(0x05, 0x05, 0x1e, 0x40);
    /// The wash over the panel group under a dragged panel (AE 26.2.1:
    /// #262626 shows as #3f3f3f).
    pub const DROP_ZONE_IDLE: Color32 = Color32::from_rgba_premultiplied(0x1c, 0x1c, 0x1c, 0x1c);
    /// The diagonals and the center outline of the drop zones.
    pub const DROP_ZONE_LINE: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 0x40);
    /// A window's docking zone along an edge (AE 26.2.1: a green strip,
    /// #355048 over a #1d1d1d panel).
    pub const DROP_ZONE_EDGE: Color32 = Color32::from_rgba_premultiplied(0x26, 0x41, 0x39, 0x80);
    /// Background of the selected tool in the toolbar.
    pub const TOOL_SELECTED: Color32 = rgb(0x2f, 0x6a, 0xdf);
    pub const BUTTON_ON: Color32 = rgb(0x3d, 0x3d, 0x3d);
    pub const HOVER: Color32 = rgb(0x2a, 0x2a, 0x2a);
    pub const TIMELINE_BG: Color32 = rgb(0x26, 0x26, 0x26);
    pub const ROW: Color32 = rgb(0x30, 0x30, 0x30);
    /// Selected rows and on toggles: AE's #4b4b4b, one level bluer so skins
    /// can tell selection from the borders AE draws in the same gray
    /// (invisible).
    pub const ROW_SELECTED: Color32 = rgb(0x4b, 0x4b, 0x4c);
    /// Dark text on light colors (labels, collaborators' colors).
    pub const PANEL_DARK_TEXT: Color32 = rgb(0x1e, 0x1e, 0x1e);
    /// AE 26's light field behind a selected item's name: body text gray,
    /// one level redder so skins can give it its own color (invisible).
    pub const NAME_FIELD: Color32 = rgb(0xb2, 0xb1, 0xb1);
    /// A selected item's name on [`NAME_FIELD`]: [`PANEL_DARK_TEXT`], one
    /// level bluer (invisible).
    pub const NAME_TEXT: Color32 = rgb(0x1e, 0x1e, 0x1f);
    /// A guide layer's mark in the timeline: the turquoise of guides.
    pub const GUIDE_LAYER: Color32 = rgb(0x45, 0xcb, 0xc3);
    pub const NAVIGATOR: Color32 = rgb(0x65, 0x66, 0x66);
    pub const WORK_AREA: Color32 = rgb(0x5e, 0x5f, 0x5f);
    pub const CACHE_GREEN: Color32 = rgb(0x10, 0xbf, 0x20);
    /// Keyframes that are not selected: AE's #b1b1b1 (body text), one level
    /// bluer so skins can color them apart (invisible).
    pub const KEYFRAME: Color32 = rgb(0xb1, 0xb1, 0xb2);
}

/// AE's default label colors (Edit > Preferences > Labels), as shown on screen.
pub const LABELS: [(&str, Color32); 17] = [
    ("None", rgb(0x3a, 0x3a, 0x3a)),
    ("Red", rgb(0xa7, 0x41, 0x3d)),
    ("Yellow", rgb(0xd6, 0xcd, 0x5a)),
    ("Aqua", rgb(0xa5, 0xc6, 0xc2)),
    ("Pink", rgb(0xdc, 0xb9, 0xc5)),
    ("Lavender", rgb(0xa5, 0xa6, 0xc7)),
    ("Peach", rgb(0xde, 0xbf, 0x9f)),
    ("Sea Foam", rgb(0xb0, 0xc3, 0xb0)),
    ("Blue", rgb(0x6b, 0x7c, 0xd9)),
    ("Green", rgb(0x52, 0x9c, 0x4e)),
    ("Purple", rgb(0x86, 0x37, 0x93)),
    ("Orange", rgb(0xde, 0x8f, 0x2b)),
    ("Brown", rgb(0x77, 0x47, 0x30)),
    ("Fuchsia", rgb(0xe5, 0x71, 0xcf)),
    ("Cyan", rgb(0x45, 0x9d, 0xa0)),
    ("Sandstone", rgb(0xa1, 0x92, 0x76)),
    ("Dark Green", rgb(0x2c, 0x43, 0x2c)),
];

const fn default_label_colors() -> [Color32; 17] {
    let mut out = [Color32::BLACK; 17];
    let mut i = 0;
    while i < 17 {
        out[i] = LABELS[i].1;
        i += 1;
    }
    out
}

/// AE's default colors of labels 1–16 (index 0, None, is not a color).
pub fn default_labels() -> [Color32; 16] {
    std::array::from_fn(|i| LABELS[i + 1].1)
}

/// Label `index`'s color before the user changes it: the skin's own, or AE's.
pub fn default_label_color(index: usize) -> Color32 {
    match (index, active_skin()) {
        (1..=16, Some(skin)) => skin.skin.labels[index - 1],
        _ => LABELS.get(index).unwrap_or(&LABELS[0]).1,
    }
}

/// Label colors in use (Preferences > Labels; [`set_label_colors`]).
static LABEL_COLORS: std::sync::RwLock<[Color32; 17]> =
    std::sync::RwLock::new(default_label_colors());
/// Label names the user changed (Preferences > Labels); `None`: the default.
static LABEL_NAMES: std::sync::RwLock<[Option<String>; 17]> =
    std::sync::RwLock::new([const { None }; 17]);

/// Uses `colors` for labels 0..=16 from now on (index 0, None, stays fixed).
pub fn set_label_colors(colors: [Color32; 17]) {
    let mut table = LABEL_COLORS.write().unwrap();
    *table = colors;
    table[0] = LABELS[0].1;
}

/// Uses `names` for labels (`None` or the English default: the translated default).
pub fn set_label_names(names: [Option<String>; 17]) {
    *LABEL_NAMES.write().unwrap() = names;
}

/// Color of label `index` (Preferences > Labels).
pub fn label_color(index: usize) -> Color32 {
    let table = LABEL_COLORS.read().unwrap();
    table.get(index).copied().unwrap_or(table[0])
}

/// Name of label `index` as shown (the user's name or the translated default).
pub fn label_name(index: usize) -> String {
    let names = LABEL_NAMES.read().unwrap();
    match names.get(index).and_then(Option::as_ref) {
        Some(name) => name.clone(),
        None => crate::i18n::tr(LABELS.get(index).map_or(LABELS[0].0, |l| l.0)).to_owned(),
    }
}

/// Layer bar color in the timeline (AE 26): the label color pulled toward the
/// timeline background, the label color itself when the layer is selected
/// (Red: #753737, selected #a94747).
pub fn layer_bar_color(label: usize, selected: bool) -> Color32 {
    let c = label_color(label);
    if selected {
        return brighten(c, 2);
    }
    // With a skin, mixed into the skin's time graph; a mix that comes out
    // gray is left to the skin's mapping (it would map it again).
    if let Some(skin) = active_skin() {
        let mixed = lerp(skin.skin.colors.surface, c, 0.62);
        let (max, min) = (
            mixed.r().max(mixed.g()).max(mixed.b()),
            mixed.r().min(mixed.g()).min(mixed.b()),
        );
        if max - min > 6 {
            return mixed;
        }
    }
    lerp(color::TIMELINE_BG, c, 0.62)
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Brightness offset like AE's "User Interface Colors > Brightness" slider.
pub fn brighten(c: Color32, amount: i16) -> Color32 {
    let f = |x: u8| (x as i16 + amount).clamp(0, 255) as u8;
    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

/// Preferences > Appearance > Color Theme (AE 26: Darkest, Dark, Light). The
/// theme tokens are measured from Darkest; every color the UI draws goes
/// through [`adjust`] (the shell applies it to the tessellated frame,
/// [`apply_appearance`]), so the tokens stay constants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// AE 26's default; the measured tokens as they are.
    #[default]
    Darkest,
    /// Grays lifted (panels about #323232).
    Dark,
    /// Grays inverted to a light UI with dark text.
    Light,
}

impl Appearance {
    /// From the stored option value (`darkest`, `dark`, `light`).
    pub fn from_id(id: &str) -> Self {
        match id {
            "dark" => Appearance::Dark,
            "light" => Appearance::Light,
            _ => Appearance::Darkest,
        }
    }
}

static GRADIENTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub(crate) fn set_gradients(enabled: bool) {
    GRADIENTS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Surface of a panel header or title bar. AE 26 draws them flat even with
/// Use Gradients on (measured: tab rows #1d1d1d top to bottom), so the
/// preference only reaches buttons.
pub(crate) fn bar_fill(painter: &egui::Painter, rect: egui::Rect, base: Color32) {
    painter.rect_filled(rect, 0.0, title_gray(base, appearance()));
}

/// `c` as drawn in appearance `a` on a title bar: AE's macOS title bar
/// grays are tinted, and Light remaps only plain grays, so there they
/// become the gray of the same luma and turn light with the rest of the
/// chrome (they stayed dark over the light workbench).
pub(crate) fn title_gray(c: Color32, a: Appearance) -> Color32 {
    if a != Appearance::Light {
        return c;
    }
    let luma = 0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b());
    let v = luma.round() as u8;
    Color32::from_rgba_premultiplied(v, v, v, c.a())
}

static APPEARANCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Preferences > Appearance > Accessibility Color Contrast (AE 26: off by default).
static ACCESSIBLE_CONTRAST: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Turns Accessibility Color Contrast on or off from the next frame on.
pub fn set_accessible_contrast(enabled: bool) {
    ACCESSIBLE_CONTRAST.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Whether Accessibility Color Contrast is on.
pub fn accessible_contrast() -> bool {
    ACCESSIBLE_CONTRAST.load(std::sync::atomic::Ordering::Relaxed)
}

/// Border of fields, dropdowns and buttons: AE's dim #303030, or #8d8d8d with
/// Accessibility Color Contrast on (measured in AE 26.2).
pub fn field_border() -> Color32 {
    if accessible_contrast() {
        rgb(0x8d, 0x8d, 0x8d)
    } else {
        color::FIELD_BORDER
    }
}

/// Keeps egui's own widgets (buttons, text fields, combo boxes) on
/// [`field_border`]. Call once per frame before drawing.
pub fn sync_contrast(ui: &mut egui::Ui) {
    let border = field_border();
    if ui.visuals().widgets.inactive.bg_stroke.color == border {
        return;
    }
    ui.ctx()
        .all_styles_mut(|style| style.visuals.widgets.inactive.bg_stroke.color = border);
    ui.visuals_mut().widgets.inactive.bg_stroke.color = border;
}

/// The skin in use and its mapping ([`set_skin`]).
#[derive(Debug)]
pub struct ActiveSkin {
    pub skin: crate::skin::Skin,
    pub look: crate::skin::Look,
}

static SKIN: std::sync::RwLock<Option<std::sync::Arc<ActiveSkin>>> = std::sync::RwLock::new(None);
static SKIN_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Draws the UI in `skin` from the next frame on; `None` (or the Adobe
/// skin): AE's colors, with Color Theme.
pub fn set_skin(skin: Option<crate::skin::Skin>) {
    let skin = skin.filter(|s| s.id != crate::skin::ADOBE);
    let mut current = SKIN
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if current.as_ref().map(|a| &a.skin) == skin.as_ref() {
        return;
    }
    *current = skin.map(|skin| {
        std::sync::Arc::new(ActiveSkin {
            look: crate::skin::Look::new(&skin),
            skin,
        })
    });
    SKIN_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The skin in use; `None`: the Adobe skin.
pub fn active_skin() -> Option<std::sync::Arc<ActiveSkin>> {
    SKIN.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// Changes on every [`set_skin`] that changes the skin.
pub fn skin_generation() -> u64 {
    SKIN_GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the UI is light (dark text on light panels): a light skin, or
/// the Adobe skin's Light theme. The native title bar and menus follow.
pub fn is_light() -> bool {
    match active_skin() {
        Some(skin) => skin.skin.light,
        None => appearance() == Appearance::Light,
    }
}

/// `c` (premultiplied) as the UI draws it now: the skin's color for it, or
/// AE's with Color Theme. For colors drawn outside egui's own meshes (icons,
/// native menus, the window background).
pub fn shade(c: Color32) -> Color32 {
    match active_skin() {
        Some(skin) => skin.look.map(c),
        None => adjust(c, appearance()),
    }
}

/// A text token as drawn now, including Accessibility Color Contrast.
pub fn shade_text(c: Color32) -> Color32 {
    let accessible = accessible_contrast();
    match active_skin() {
        Some(skin) if accessible => skin.look.map_with(c, contrast_text_gray),
        Some(skin) => skin.look.map(c),
        None => adjust_text(c, appearance(), accessible),
    }
}

/// Keeps egui's selection (selected list rows, text selection) on the
/// skin's quiet accent: AE's accent with the Adobe skin. Call once per frame.
pub fn sync_skin(ui: &mut egui::Ui) {
    let fill = if active_skin().is_some() {
        color::ACCENT_DIM
    } else {
        color::ACCENT
    };
    if ui.visuals().selection.bg_fill == fill {
        return;
    }
    ui.ctx()
        .all_styles_mut(|style| style.visuals.selection.bg_fill = fill);
    ui.visuals_mut().selection.bg_fill = fill;
}

/// A 1×1 white texture: meshes drawn with it keep their colors whatever the
/// skin or Color Theme (only egui's own texture is recolored). For content
/// colors: a solid's swatch, the Color Picker's field, a skin's preview.
pub fn true_color_texture(ctx: &Context) -> egui::TextureId {
    let id = egui::Id::new("bae.true-color");
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return texture.id();
    }
    let texture = ctx.load_texture(
        "bae.true-color",
        egui::ColorImage::filled([1, 1], Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    let tid = texture.id();
    ctx.data_mut(|d| d.insert_temp(id, texture));
    tid
}

/// An empty mesh for content colors ([`true_color_texture`]); its vertices are
/// [`true_color_vertex`]s (`Mesh::colored_vertex` is for egui's own texture).
pub fn true_color_mesh(ctx: &Context) -> egui::Mesh {
    egui::Mesh::with_texture(true_color_texture(ctx))
}

/// A vertex of a [`true_color_mesh`].
pub fn true_color_vertex(pos: egui::Pos2, color: Color32) -> egui::epaint::Vertex {
    egui::epaint::Vertex {
        pos,
        uv: egui::pos2(0.5, 0.5),
        color,
    }
}

/// Fills `rect` with `color` as it is, unchanged by the skin
/// ([`true_color_texture`]).
pub fn paint_true_color(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    let texture = true_color_texture(painter.ctx());
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    painter.image(texture, rect, uv, color);
}

/// Uses `a` from the next frame on.
pub fn set_appearance(a: Appearance) {
    APPEARANCE.store(a as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The Color Theme in use: the Adobe skin's; with another skin the UI is
/// painted in Darkest's tokens and the skin recolors them, so Darkest.
pub fn appearance() -> Appearance {
    if SKIN
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some()
    {
        return Appearance::Darkest;
    }
    match APPEARANCE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Appearance::Dark,
        2 => Appearance::Light,
        _ => Appearance::Darkest,
    }
}

/// `c` (premultiplied) as drawn with appearance `a`: only grays change; accent,
/// label and image colors keep their values.
pub fn adjust(c: Color32, a: Appearance) -> Color32 {
    map_gray(c, |v| theme_gray(v, a))
}

/// A text token as displayed in the workbench, including accessible contrast.
pub fn adjust_text(c: Color32, a: Appearance, accessible: bool) -> Color32 {
    map_gray(c, |g| {
        theme_gray(if accessible { contrast_text_gray(g) } else { g }, a)
    })
}

/// A Darkest gray as drawn with appearance `a`.
fn theme_gray(v: f32, a: Appearance) -> f32 {
    match a {
        Appearance::Darkest => v,
        Appearance::Dark => v + (255.0 - v) * 0.09,
        Appearance::Light => 240.0 - v * 0.8,
    }
}

/// Text gray with Accessibility Color Contrast on, as AE 26 draws it: body
/// text #b0 becomes #eb, strong text #d0 white; dim and disabled text (#6a
/// and below) stay.
fn contrast_text_gray(v: f32) -> f32 {
    const DIM: f32 = 106.0;
    const BODY: (f32, f32) = (176.0, 235.0);
    const STRONG: f32 = 208.0;
    if v <= DIM {
        v
    } else if v <= BODY.0 {
        DIM + (v - DIM) * (BODY.1 - DIM) / (BODY.0 - DIM)
    } else {
        (BODY.1 + (v - BODY.0) * (255.0 - BODY.1) / (STRONG - BODY.0)).min(255.0)
    }
}

/// Applies `f` to `c` (premultiplied) when it is a gray; other colors stay.
fn map_gray(c: Color32, f: impl Fn(f32) -> f32) -> Color32 {
    let alpha = c.a();
    if alpha == 0 {
        return c;
    }
    let un = |v: u8| (f32::from(v) * 255.0 / f32::from(alpha)).min(255.0);
    let (r, g, b) = (un(c.r()), un(c.g()), un(c.b()));
    if r.max(g).max(b) - r.min(g).min(b) > 6.0 {
        return c;
    }
    let q = |v: f32| (f(v) * f32::from(alpha) / 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(q(r), q(g), q(b), alpha)
}

/// Applies the skin, or the current [`Appearance`], and Accessibility Color
/// Contrast to a tessellated frame. Only meshes drawn with egui's own texture
/// (shapes and text) change; images, icons (tinted when drawn, `icons`) and
/// the viewer are left alone. The Adobe skin's Darkest without accessible
/// contrast (AE's default) is drawn as measured.
pub fn apply_appearance(prims: &mut [egui::ClippedPrimitive]) {
    let skin = active_skin();
    let a = appearance();
    let accessible = accessible_contrast();
    if skin.is_none() && a == Appearance::Darkest && !accessible {
        return;
    }
    // Runs of vertices share a color (a rectangle, a word): map each once.
    let mut last: Option<(Color32, bool, Color32)> = None;
    for prim in prims {
        if let egui::epaint::Primitive::Mesh(mesh) = &mut prim.primitive
            && mesh.texture_id == egui::TextureId::default()
        {
            for v in &mut mesh.vertices {
                // Glyphs sample the font atlas; shapes use its white texel.
                let text = accessible && v.uv != egui::epaint::WHITE_UV;
                if let Some((from, was_text, to)) = last
                    && from == v.color
                    && was_text == text
                {
                    v.color = to;
                    continue;
                }
                let to = match &skin {
                    Some(skin) if text => skin.look.map_with(v.color, contrast_text_gray),
                    Some(skin) => skin.look.map(v.color),
                    None => adjust_text(v.color, a, text),
                };
                last = Some((v.color, text, to));
                v.color = to;
            }
        }
    }
}

pub mod metrics {
    pub const TITLE_BAR_H: f32 = 24.0;
    pub const TOOLBAR_H: f32 = 40.0;
    pub const PANEL_GAP: f32 = 4.0;
    pub const TOOLBAR_GAP: f32 = 2.0;
    /// Tab row of a panel frame; also the header of the expanded panel in a stack.
    pub const TAB_BAR_H: f32 = 28.0;
    /// Header of a collapsed panel in a stacked frame.
    pub const STACK_HEADER_H: f32 = 24.0;
    /// Title bar of a floating panel window drawn inside the app window
    /// (AE 26.2.1 on macOS: 25 pt).
    pub const FLOATING_TITLE_H: f32 = 25.0;
    /// How far the shadow of such a window reaches.
    pub const FLOATING_SHADOW: u8 = 24;
    /// Width of the drop zones' lines.
    pub const DROP_ZONE_LINE: f32 = 1.0;
    /// Width of the marker showing where a dropped tab goes.
    pub const DROP_MARKER: f32 = 2.0;
    /// Inner margin of panels laid out as forms (Render Queue, …), the
    /// inset of the Preview and Timeline controls.
    pub const PANEL_PADDING: f32 = 8.0;
    /// AE uses Adobe Clean; SF at 11.5pt matches its text widths within ~1%.
    pub const FONT_SIZE: f32 = 11.5;
    pub const SMALL_FONT_SIZE: f32 = 10.5;
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Distance from the top of a single-line galley to its text baseline,
/// so text can be placed on baselines measured from AE.
pub fn baseline_offset(galley: &Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|r| r.row.glyphs.first().map(|g| r.pos.y + g.pos.y))
        .unwrap_or(galley.size().y * 0.8)
}

pub fn body() -> FontId {
    font(metrics::FONT_SIZE)
}

pub fn small() -> FontId {
    font(metrics::SMALL_FONT_SIZE)
}

/// One UI font found on the system: the egui font name, the file's bytes (memory
/// mapped, alive for the process) and the face index in the file.
#[derive(Clone, Copy, Debug)]
pub struct SystemFont {
    pub name: &'static str,
    pub family: &'static str,
    pub data: &'static [u8],
    pub index: u32,
    /// A variable font's `wght` for this face (`None`: the face as it is).
    pub weight: Option<f32>,
}

/// The UI's fonts, in fallback order. Nothing is bundled (egui's own fonts are off):
///
/// 1. `ui-text`: the system UI font (SF on macOS, Segoe UI on Windows);
/// 2. `ui-cjk`: the Simplified Chinese UI font (PingFang SC, Microsoft YaHei);
/// 3. `ui-ja`: the Japanese font (Hiragino Sans, Yu Gothic / Meiryo) for kana and
///    punctuation the Chinese font lacks on some systems (`・`);
/// 4. `ui-ko`: the Korean font (Apple SD Gothic Neo, Malgun Gothic) for Hangul;
/// 5. `ui-symbols`: the platform symbol font (Apple Symbols, Segoe UI Symbol) for
///    arrows, marks and the missing-glyph box `◻`.
///
/// Found through fontique, the font database bae-text and parley use, once per process.
pub fn system_ui_fonts() -> &'static [SystemFont] {
    static FONTS: std::sync::OnceLock<Vec<SystemFont>> = std::sync::OnceLock::new();
    FONTS.get_or_init(find_system_ui_fonts)
}

/// Starts [`system_ui_fonts`] on a background thread, so the font lookup (about 20 ms:
/// fontique scans the installed fonts) overlaps startup work such as creating the GPU
/// device instead of delaying the first frame.
pub fn prefetch_system_ui_fonts() {
    let _ = std::thread::Builder::new()
        .name("bae-ui-fonts".into())
        .spawn(|| {
            system_ui_fonts();
        });
}

fn find_system_ui_fonts() -> Vec<SystemFont> {
    let started = std::time::Instant::now();
    let fonts = find_system_ui_fonts_uncached();
    let families: Vec<&str> = fonts.iter().map(|f| f.family).collect();
    tracing::info!(
        "UI fonts: {} ({:.1} ms)",
        families.join(", "),
        started.elapsed().as_secs_f64() * 1e3
    );
    fonts
}

fn find_system_ui_fonts_uncached() -> Vec<SystemFont> {
    use fontique::{
        Collection, CollectionOptions, FallbackKey, FamilyId, GenericFamily, Language, Script,
        SourceCache,
    };
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let mut cache = SourceCache::default();
    let ui: Vec<FamilyId> = collection
        .generic_families(GenericFamily::SystemUi)
        .collect();
    let zh = Language::parse("zh-Hans").ok();
    let cjk: Vec<FamilyId> = collection
        .fallback_families(FallbackKey::new(Script::from_bytes(*b"Hani"), zh.as_ref()))
        .collect();
    let named = |collection: &mut Collection, names: &[&str]| {
        names
            .iter()
            .find_map(|n| collection.family_by_name(n).map(|f| f.id()))
    };
    let ui = ui
        .first()
        .copied()
        .or_else(|| named(&mut collection, &["SF Pro", "Helvetica Neue", "Segoe UI"]));
    let cjk = cjk.first().copied().or_else(|| {
        named(
            &mut collection,
            &["PingFang SC", "Microsoft YaHei UI", "Microsoft YaHei"],
        )
    });
    let ja_locale = Language::parse("ja").ok();
    let japanese: Vec<FamilyId> = collection
        .fallback_families(FallbackKey::new(
            Script::from_bytes(*b"Hira"),
            ja_locale.as_ref(),
        ))
        .collect();
    // The first Japanese fallback that is not the Chinese font already chosen.
    let japanese = japanese
        .iter()
        .copied()
        .find(|id| Some(*id) != cjk)
        .or_else(|| {
            named(
                &mut collection,
                &["Hiragino Sans", "Yu Gothic UI", "Meiryo UI", "Meiryo"],
            )
            .filter(|id| Some(*id) != cjk)
        });
    let ko_locale = Language::parse("ko").ok();
    let korean: Vec<FamilyId> = collection
        .fallback_families(FallbackKey::new(
            Script::from_bytes(*b"Hang"),
            ko_locale.as_ref(),
        ))
        .collect();
    let korean = korean
        .iter()
        .copied()
        .find(|id| Some(*id) != cjk && Some(*id) != japanese)
        .or_else(|| named(&mut collection, &["Apple SD Gothic Neo", "Malgun Gothic"]))
        .filter(|id| Some(*id) != cjk && Some(*id) != japanese);
    let symbols = named(&mut collection, &["Apple Symbols", "Segoe UI Symbol"]);

    let mut out = Vec::new();
    for (name, id) in [
        ("ui-text", ui),
        ("ui-cjk", cjk),
        ("ui-ja", japanese),
        ("ui-ko", korean),
        ("ui-symbols", symbols),
    ] {
        let Some(family) = id.and_then(|id| collection.family(id)) else {
            tracing::warn!("no system font for {name}");
            continue;
        };
        let Some(font) = family.default_font() else {
            continue;
        };
        let Some(blob) = font.load(Some(&mut cache)) else {
            tracing::warn!("cannot load the system font {} for {name}", family.name());
            continue;
        };
        // The UI keeps its fonts for the life of the process.
        let blob: &'static fontique::Blob<u8> = Box::leak(Box::new(blob));
        out.push(SystemFont {
            name,
            family: Box::leak(family.name().to_owned().into_boxed_str()),
            data: blob.data(),
            index: font.index(),
            weight: None,
        });
    }
    // The semibold faces of the UI and Chinese fonts (AE's bold labels): a
    // static Semibold / Bold face (Segoe UI Semibold, PingFang SC Semibold,
    // Hiragino Sans GB W6, Microsoft YaHei UI Bold), or the variable font at
    // wght 600 (SF Pro). The Chinese fallback may lack one (Heiti SC).
    let bold_cjk = named(
        &mut collection,
        &[
            "PingFang SC",
            "Hiragino Sans GB",
            "Microsoft YaHei UI",
            "Microsoft YaHei",
        ],
    )
    .or(cjk);
    for (name, id) in [(BOLD_TEXT, ui), (BOLD_CJK, bold_cjk)] {
        let Some(family) = id.and_then(|id| collection.family(id)) else {
            continue;
        };
        let Some(font) = family.match_font(
            fontique::FontWidth::NORMAL,
            fontique::FontStyle::Normal,
            fontique::FontWeight::SEMI_BOLD,
            false,
        ) else {
            continue;
        };
        let weight = if font.weight().value() >= 550.0 {
            None
        } else if font.has_weight_axis() {
            Some(600.0)
        } else {
            continue;
        };
        let Some(blob) = font.load(Some(&mut cache)) else {
            continue;
        };
        let blob: &'static fontique::Blob<u8> = Box::leak(Box::new(blob));
        out.push(SystemFont {
            name,
            family: Box::leak(family.name().to_owned().into_boxed_str()),
            data: blob.data(),
            index: font.index(),
            weight,
        });
    }
    out
}

const BOLD_TEXT: &str = "ui-text-bold";
const BOLD_CJK: &str = "ui-cjk-bold";
/// The egui family of [`bold`].
const BOLD_FAMILY: &str = "ui-bold";

/// The UI font's semibold weight at `size` (AE's bold labels), when the
/// system has one and `ctx` uses the UI fonts.
pub fn bold(ctx: &Context, size: f32) -> Option<FontId> {
    let family = FontFamily::Name(BOLD_FAMILY.into());
    ctx.fonts(|f| f.definitions().families.contains_key(&family))
        .then(|| FontId::new(size, family))
}

/// Installs [`ui_font_definitions`] in `ctx`.
pub fn install_fonts(ctx: &Context) {
    ctx.set_fonts(ui_font_definitions());
}

/// [`system_ui_fonts`] as egui's proportional and monospace families (the UI's
/// monospace text also uses the system UI font, as AE does).
pub fn ui_font_definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::empty();
    let mut names = Vec::new();
    let mut bold = Vec::new();
    for font in system_ui_fonts() {
        let mut data = FontData::from_static(font.data);
        data.index = font.index;
        if let Some(w) = font.weight {
            data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", w)]);
        }
        defs.font_data.insert(font.name.to_owned(), data.into());
        if matches!(font.name, BOLD_TEXT | BOLD_CJK) {
            bold.push(font.name.to_owned());
        } else {
            names.push(font.name.to_owned());
        }
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        defs.families.insert(family, names.clone());
    }
    if bold.iter().any(|n| n == BOLD_TEXT) {
        bold.extend(names.iter().cloned());
        defs.families
            .insert(FontFamily::Name(BOLD_FAMILY.into()), bold);
    }
    defs
}

/// Apply the AE dark look to egui's built-in widgets.
pub fn apply(ctx: &Context) {
    install_fonts(ctx);
    crate::clicks::configure(ctx, None);
    ctx.options_mut(|o| {
        // One palette whatever the system's theme: the other appearances are
        // drawn by mapping its grays (`apply_appearance`).
        o.theme_preference = egui::ThemePreference::Dark;
        // The shell sets the native window theme from the workbench
        // appearance; egui would hand it back to the system's on the first
        // pass (a dark title bar over Light on a dark-mode Mac).
        o.sync_window_theme = false;
    });
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, small()),
            (TextStyle::Body, body()),
            (TextStyle::Button, body()),
            (TextStyle::Heading, font(13.0)),
            (TextStyle::Monospace, FontId::monospace(11.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(6.0, 2.0);
        style.spacing.interact_size.y = 18.0;
        style.spacing.menu_margin = egui::Margin::same(4);
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = color::PANEL;
        v.window_fill = color::PANEL;
        v.extreme_bg_color = color::FIELD;
        v.faint_bg_color = color::ROW;
        v.override_text_color = Some(color::TEXT);
        v.selection.bg_fill = color::ACCENT;
        v.selection.stroke.color = color::TEXT_STRONG;
        v.hyperlink_color = color::ACCENT;
        v.window_stroke = egui::Stroke::new(1.0, color::DIVIDER);
        v.window_corner_radius = egui::CornerRadius::same(4);
        v.menu_corner_radius = egui::CornerRadius::same(4);
        v.popup_shadow = egui::Shadow::NONE;
        v.window_shadow = egui::Shadow::NONE;
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = color::PANEL;
        w.noninteractive.fg_stroke.color = color::TEXT;
        w.noninteractive.bg_stroke.color = color::DIVIDER;
        w.inactive.bg_fill = color::FIELD;
        w.inactive.weak_bg_fill = color::FIELD;
        w.inactive.fg_stroke.color = color::TEXT;
        w.inactive.bg_stroke = egui::Stroke::new(1.0, color::FIELD_BORDER);
        w.hovered.bg_fill = color::HOVER;
        w.hovered.weak_bg_fill = color::HOVER;
        w.hovered.fg_stroke.color = color::TEXT_STRONG;
        w.hovered.bg_stroke = egui::Stroke::new(1.0, color::DIVIDER);
        w.active.bg_fill = color::BUTTON_ON;
        w.active.weak_bg_fill = color::BUTTON_ON;
        w.active.fg_stroke.color = color::TEXT_STRONG;
        for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            s.corner_radius = egui::CornerRadius::same(3);
        }
    });
}

#[cfg(test)]
#[test]
fn accessible_contrast_brightens_text_like_ae() {
    let gray = |v: f32| contrast_text_gray(v).round() as u8;
    // AE 26.2 with Accessibility Color Contrast on: body text #b0 -> #eb,
    // strong text #d0 -> #ff, dim text #6a unchanged.
    assert_eq!(gray(176.0), 0xeb);
    assert_eq!(gray(208.0), 0xff);
    assert_eq!(gray(106.0), 0x6a);
    assert_eq!(gray(29.0), 29);
    for theme in [Appearance::Darkest, Appearance::Dark, Appearance::Light] {
        let difference = |accessible| {
            let text = if accessible {
                contrast_text_gray(177.0)
            } else {
                177.0
            };
            (theme_gray(text, theme) - theme_gray(29.0, theme)).abs()
        };
        assert!(difference(true) > difference(false), "{theme:?}");
        assert_eq!(adjust(Color32::RED, theme), Color32::RED);
    }
    assert_eq!(adjust(color::PANEL, Appearance::Darkest), color::PANEL);
}

#[cfg(test)]
#[test]
fn the_native_window_theme_is_left_to_the_shell() {
    let ctx = Context::default();
    apply(&ctx);
    // egui would hand the window back to the system's theme on the first
    // pass: a dark title bar over the Light appearance on a dark-mode Mac.
    let input = egui::RawInput {
        system_theme: Some(egui::Theme::Light),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |_| {});
    out.textures_delta.clear();
    let commands = out
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default();
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::SetTheme(_))),
        "{commands:?}"
    );
    // One palette whatever the system's theme.
    assert_eq!(ctx.theme(), egui::Theme::Dark);
}

#[cfg(test)]
#[test]
fn the_title_bar_turns_light_with_the_light_appearance() {
    let bar = |a| adjust(title_gray(color::TITLE_BAR, a), a);
    // Darkest keeps AE's measured tint.
    assert_eq!(bar(Appearance::Darkest), color::TITLE_BAR);
    let light = bar(Appearance::Light);
    assert!(light.r() > 0xc0, "{light:?}");
    assert!(
        light.r() == light.g() && light.g() == light.b(),
        "{light:?}"
    );
}
