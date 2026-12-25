//! The Character panel (AE: Window > Character, Cmd/Ctrl+6), laid out like AE
//! 26's: font family and style, eyedropper, fill and stroke swatches (swap, set
//! to black / white), size, leading, kerning, tracking, stroke width and order,
//! vertical / horizontal scale, baseline shift, tsume, the six style buttons,
//! Ligatures and Hindi Digits. Changes go to the selected text layers
//! (`text.set_style`, one undo step per change; drags commit on release); with
//! no text layer selected they are the settings new text gets, as in AE.

use bae_model::{FillAndStroke, PrimPath, Stage, TextDocument, Value};
use bae_motion::query;
use bae_motion::text::{DEFAULT_SIZE, SOURCE};
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::dialog::at_x;
use bae_ui::icons::{self, Icon};
use bae_ui::widgets::HotNumber;
use bae_ui::{Panel, PanelContext, tr};
use egui::{Align2, Color32, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

use crate::common;
pub(crate) mod font_menu;

/// The installed fonts, scanned once in the background ([`prewarm`]) so the
/// panel never waits for the scan.
static FONTS: std::sync::OnceLock<std::sync::Mutex<bae_text::FontSystem>> =
    std::sync::OnceLock::new();

/// Starts scanning the installed fonts on a background thread (at startup,
/// before the Character panel first needs them). The font menu then indexes
/// the families on the same font system.
pub(crate) fn prewarm() {
    crate::render::text_preview::start_worker(|| {
        let fonts = FONTS.get_or_init(|| {
            let mut fonts = bae_text::FontSystem::new();
            bae_text::layout_text(&mut fonts, &bae_text::layout::vertical_warmup_document());
            std::sync::Mutex::new(fonts)
        });
        // Its own thread: it goes on drawing sample pages on request.
        let spawned = std::thread::Builder::new()
            .name("bae-font-menu".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                // The menu says which fonts are missing: it has them all. (Before the fonts are
                // locked for the index: texts are measured with them.)
                bae_text::read_font_names();
                font_menu::index(fonts);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the font menu index");
        }
    });
}

/// Runs `f` with the installed fonts; `None`: they are still being scanned, or
/// used right now.
pub(crate) fn with_fonts<T>(f: impl FnOnce(&mut bae_text::FontSystem) -> T) -> Option<T> {
    let mut fonts = FONTS.get()?.try_lock().ok()?;
    Some(f(&mut fonts))
}

/// The installed fonts changed (the app hears it from the OS): they are
/// scanned again in the background, then text is laid out and drawn again
/// (a missing font that is now installed draws) and the font menu lists the
/// families anew.
pub fn installed_fonts_changed() {
    bae_text::reload_system_fonts(|| {
        bae_gpu::warm_up::request_redraw();
        // This thread goes on drawing the menu's sample pages.
        if let Some(fonts) = FONTS.get() {
            font_menu::index(fonts);
        }
    });
}

/// The font index, once it has the faces of all fonts, those of opened
/// projects too: a package brings its own, and they are indexed when it opens.
pub(crate) fn whole_catalog() -> Option<std::sync::Arc<font_menu::Catalog>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// The project fonts an index was made for last.
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    if !bae_text::fonts_are_known() {
        return None;
    }
    let catalog = font_menu::catalog().filter(|c| c.indexed())?;
    if catalog.has_project_fonts() {
        return Some(catalog);
    }
    let count = bae_text::project_font_count();
    if ASKED.swap(count, Ordering::Relaxed) != count
        && let Some(fonts) = FONTS.get()
    {
        // It goes on drawing the menu's sample pages.
        let spawned = std::thread::Builder::new()
            .name("bae-font-menu".into())
            .spawn(move || {
                bae_gpu::warm_up::lower_priority();
                font_menu::index(fonts);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not index the project's fonts");
        }
    }
    None
}

/// Use the warmed font collection for a pointer hit without waiting for a font scan.
pub(crate) fn hit_layout(doc: &TextDocument) -> Option<bae_text::TextLayout> {
    // The viewer asks every frame (bounds, hit tests, the vertical preview):
    // layouts are kept, found by their text (a comp with hundreds of text
    // layers would lay each out again every frame with a short list).
    type Recent = (usize, crate::render::TextCache<bae_text::TextLayout>);
    static RECENT: std::sync::Mutex<Option<Recent>> = std::sync::Mutex::new(None);
    let mut recent = RECENT.lock().unwrap();
    let version = bae_text::fonts_version();
    if recent.as_ref().is_some_and(|(of, _)| *of != version) {
        *recent = None;
    }
    let (_, recent) = recent.get_or_insert_with(|| (version, crate::render::TextCache::new(1024)));
    if let Some(layout) = recent.get(doc) {
        return Some(layout.clone());
    }
    // Another thread may be laying text out or resolving a font for a moment
    // (the fonts are only set once their scan is done): wait that long.
    let fonts = FONTS.get()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(20);
    let mut fonts = loop {
        match fonts.try_lock() {
            Ok(fonts) => break fonts,
            Err(std::sync::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            Err(_) => return None,
        }
    };
    let layout = bae_text::layout_text(&mut fonts, doc);
    recent.insert(doc, layout.clone());
    Some(layout)
}

/// The variation axes of font `name` (Animate Text > Variable Font Axes),
/// remembered per font; empty for a static font or while the fonts are
/// still being scanned.
pub(crate) fn font_axes(name: &str) -> Vec<bae_text::FontAxis> {
    type Known = (usize, Vec<(String, Vec<bae_text::FontAxis>)>);
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new((0, Vec::new()));
    let mut known = KNOWN.lock().unwrap();
    let (of, known) = &mut *known;
    // (Also after the fonts were read: before, one that was not found yet had no axes.)
    if std::mem::replace(of, bae_text::fonts_version()) != *of {
        known.clear();
    }
    if let Some((_, axes)) = known.iter().find(|(n, _)| n == name) {
        return axes.clone();
    }
    let Some(Ok(mut fonts)) = FONTS.get().map(|f| f.try_lock()) else {
        return Vec::new();
    };
    let axes = fonts.axes(name);
    known.push((name.to_owned(), axes.clone()));
    axes
}

/// AE's size and leading presets (px).
pub(crate) const SIZES: [f64; 14] = [
    6.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 18.0, 24.0, 30.0, 36.0, 48.0, 60.0, 72.0,
];
/// AE's tracking presets (1/1000 em).
pub(crate) const TRACKING: [f64; 14] = [
    -100.0, -75.0, -50.0, -25.0, -10.0, -5.0, 0.0, 5.0, 10.0, 25.0, 50.0, 75.0, 100.0, 200.0,
];

/// The fill or the stroke swatch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Swatch {
    #[default]
    Fill,
    Stroke,
}

/// The Character panel.
#[derive(Default)]
pub struct CharacterPanel {
    /// The swatch the open Color Picker edits.
    picking: Option<Swatch>,
    /// The swatch in front: the eyedropper, Set to Black / White and None
    /// set it (AE).
    front: Swatch,
}

impl CharacterPanel {
    /// The change giving the front swatch `color` (`None`: no color).
    fn front_color(&self, color: Option<[f64; 3]>) -> Json {
        match (self.front, color) {
            (Swatch::Fill, Some(c)) => json!({ "fill_color": [c[0], c[1], c[2], 1.0] }),
            (Swatch::Fill, None) => json!({ "fill": false }),
            (Swatch::Stroke, Some(c)) => {
                json!({ "stroke": true, "stroke_color": [c[0], c[1], c[2], 1.0] })
            }
            (Swatch::Stroke, None) => json!({ "stroke": false }),
        }
    }
}

/// Puts `edit`'s fields into `change`.
fn merge(change: &mut Json, edit: Json) {
    for (k, v) in edit.as_object().into_iter().flatten() {
        change[k] = v.clone();
    }
}

/// The style the panel shows: the first selected text layer's at the current
/// time, else the settings for new text.
fn current_doc(
    stage: &Stage,
    layers: &[PrimPath],
    comp_time: bae_model::Time,
) -> Option<TextDocument> {
    let layer = layers.first()?;
    let t = query::to_key_time(stage, layer, comp_time);
    match query::sample_attr(stage, layer, SOURCE, t) {
        Some(Value::TextDocument(d)) => Some(*d),
        _ => None,
    }
}

/// A missing font as the font menu shows it: its name in brackets (AE),
/// once the installed fonts are known (`scanned`). Mixed fonts show nothing.
pub(crate) fn missing_label(scanned: bool, not_installed: bool, font: &str) -> Option<String> {
    (scanned && not_installed && !font.is_empty()).then(|| format!("[{font}]"))
}

/// The style of the font `name`, found as `face`: for a variable font with
/// its axes set by hand, their values.
pub(crate) fn shown_style(face: &bae_text::FontFace, name: &str) -> String {
    let by_hand = (face.instance.as_ref()).and_then(|i| i.set_by_hand(name));
    by_hand.map_or_else(|| style_name(face), str::to_owned)
}

/// The style name of a face for the style menu (`Helvetica-BoldOblique` → "Bold Oblique").
pub(crate) fn style_name(face: &bae_text::FontFace) -> String {
    if let Some(instance) = &face.instance {
        return instance.style.clone();
    }
    let suffix = face
        .postscript_name
        .split_once('-')
        .map(|(_, s)| s.to_owned())
        .unwrap_or_default();
    if suffix.is_empty() {
        return if face.italic {
            "Italic".into()
        } else {
            "Regular".into()
        };
    }
    let mut out = String::new();
    for (i, c) in suffix.chars().enumerate() {
        if i > 0 && c.is_uppercase() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

impl Panel for CharacterPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let session = common::session(cx.resources);
        let (layers, time, defaults) = {
            let s = session.lock();
            let layers: Vec<PrimPath> = s
                .selected_layers
                .iter()
                .filter(|l| query::layer_kind(cx.stage, l).as_deref() == Some("text"))
                .cloned()
                .collect();
            let time = s
                .active_comp
                .as_ref()
                .map_or(bae_model::Time::ZERO, |c| s.time(c));
            (layers, time, s.text_defaults.clone())
        };
        let doc = current_doc(cx.stage, &layers, time)
            .or(defaults)
            .unwrap_or_else(|| bae_motion::text::new_document("", DEFAULT_SIZE));
        let (range, caret) = {
            let s = session.lock();
            (s.text_range(layers.first()), s.caret(layers.first()))
        };
        let mut about = super::text_menu::Selection {
            layers: layers.clone(),
            time,
            range: range.clone(),
            caret,
            doc: doc.clone(),
        };
        let mut kern = None;
        let selected = common::SelectedStyles {
            doc: &doc,
            range: range.clone().unwrap_or(0..usize::MAX),
        };
        let font = selected.character(|s| s.font.clone()).unwrap_or_default();
        let mut change = json!({});
        let mut gesture = Gesture::None;
        let id = ui.id().with("character");
        let catalog = font_menu::catalog();
        let active = catalog
            .as_deref()
            .and_then(|c| c.lookup(&font).map(|(i, face)| (&c.families[i], face)));
        let family = active.map_or(font.as_str(), |(f, _)| f.name.as_str());
        let english =
            crate::prefs::current(cx.resources).bool(bae_prefs::keys::SHOW_ENGLISH_FONT_NAMES);
        let missing = missing_label(catalog.is_some(), active.is_none(), &font);
        let family_shown = missing
            .as_deref()
            .unwrap_or_else(|| active.map_or(font.as_str(), |(f, _)| f.shown(english)));
        let face_style = active
            .and_then(|(_, face)| face)
            .map(|face| shown_style(face, &font))
            .unwrap_or_default();
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.add_space(4.0);

        // Font family / style, eyedropper, swatches.
        let top = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let resp = combo(ui, family_shown, 122.0, tr("Set the font family"));
            bae_ui::a11y::value_source(&resp, bae_ui::a11y::VERBATIM_VALUE);
            family_menu(&resp, id.with("family"), cx, family, english, &mut change);
            if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("eyedropper")) {
                merge(&mut change, self.front_color(Some(rgb)));
            }
        });
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let resp = combo(ui, &face_style, 122.0, tr("Set the font style"));
            bae_ui::a11y::value_source(&resp, bae_ui::a11y::VERBATIM_VALUE);
            let faces = active.map_or(&[][..], |(f, _)| f.faces());
            style_menu(
                &resp,
                id.with("style"),
                cx,
                faces,
                &face_style,
                family,
                &mut change,
            );
            // Set to black / white (AE's two small swatches under the eyedropper).
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            let black = Rect::from_min_size(r.min, vec2(18.0, 8.0));
            let white = Rect::from_min_size(r.min + vec2(0.0, 9.0), vec2(18.0, 8.0));
            let p = ui.painter();
            p.rect_filled(black, 0.0, Color32::BLACK);
            p.rect_filled(white, 0.0, Color32::WHITE);
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, bae_ui::theme::color::DIVIDER),
                egui::StrokeKind::Inside,
            );
            use bae_ui::a11y::Accessible as _;
            if ui
                .interact(black, id.with("black"), Sense::click())
                .labeled(egui::WidgetType::Button, tr("Set to Black"))
                .on_hover_text(tr("Set to Black"))
                .clicked()
            {
                merge(&mut change, self.front_color(Some([0.0; 3])));
            }
            if ui
                .interact(white, id.with("white"), Sense::click())
                .labeled(egui::WidgetType::Button, tr("Set to White"))
                .on_hover_text(tr("Set to White"))
                .clicked()
            {
                merge(&mut change, self.front_color(Some([1.0; 3])));
            }
        });
        // Fill (front, top left) and stroke (back, bottom right) swatches.
        let swatches = Rect::from_min_size(top + vec2(RIGHT - 44.0, 0.0), vec2(44.0, 44.0));
        if let Some(edit) = self.swatches_ui(ui, id, swatches, &selected) {
            merge(&mut change, edit);
        }

        ui.add_space(6.0);
        divider(ui);
        // Size | leading; kerning | tracking.
        fields(ui, |ui| {
            at_x(ui, 5.0);
            field_icon(ui, Icon::TextSize, tr("Set the font size"));
            at_x(ui, VALUE_A);
            if let Some(v) = number(
                ui,
                &mut gesture,
                id.with("size"),
                selected.character(|s| s.font_size),
                tr("px"),
                0.1..=1296.0,
                1,
                tr("Set the font size"),
            ) {
                change["font_size"] = json!(v);
            }
            at_x(ui, ARROW_A);
            if let Some(v) = presets(ui, id.with("size_presets"), &SIZES, tr("px"), None) {
                change["font_size"] = json!(v);
            }
            at_x(ui, ICON_B);
            glyph_icon(ui, "A\u{2195}", tr("Set the leading"));
            at_x(ui, VALUE_B);
            match selected.character(|s| s.leading) {
                Some(Some(l)) => {
                    if let Some(v) = number(
                        ui,
                        &mut gesture,
                        id.with("leading"),
                        Some(l),
                        tr("px"),
                        0.0..=5000.0,
                        1,
                        tr("Set the leading"),
                    ) {
                        change["leading"] = json!(v);
                    }
                }
                None => {
                    if let Some(v) = number(
                        ui,
                        &mut gesture,
                        id.with("leading"),
                        None,
                        tr("px"),
                        0.0..=5000.0,
                        1,
                        tr("Set the leading"),
                    ) {
                        change["leading"] = json!(v);
                    }
                }
                Some(None) => {
                    ui.label(egui::RichText::new(tr("Auto")).color(bae_ui::theme::color::ACCENT));
                }
            }
            at_x(ui, ARROW_B);
            if let Some(v) = presets(
                ui,
                id.with("leading_presets"),
                &SIZES,
                tr("px"),
                Some(tr("Auto")),
            ) {
                if v.is_nan() {
                    change["auto_leading"] = json!(true);
                } else {
                    change["leading"] = json!(v);
                }
            }
        });
        fields(ui, |ui| {
            at_x(ui, 5.0);
            field_icon(
                ui,
                Icon::TextKerning,
                tr("Set the kerning between two characters"),
            );
            at_x(ui, VALUE_A);
            kern = super::kerning::field(ui, cx, &mut gesture, id.with("kerning"), &about, |ui| {
                at_x(ui, ARROW_A);
            });
            at_x(ui, ICON_B);
            field_icon(
                ui,
                Icon::TextTracking,
                tr("Set the tracking for the selected characters"),
            );
            at_x(ui, VALUE_B);
            if let Some(v) = number(
                ui,
                &mut gesture,
                id.with("tracking"),
                selected.character(|s| s.tracking),
                "",
                -1000.0..=10000.0,
                0,
                tr("Set the tracking for the selected characters"),
            ) {
                change["tracking"] = json!(v);
            }
            at_x(ui, ARROW_B);
            if let Some(v) = presets(ui, id.with("tracking_presets"), &TRACKING, "", None) {
                change["tracking"] = json!(v);
            }
        });
        // Stroke width and order.
        fields(ui, |ui| {
            at_x(ui, 5.0);
            field_icon(ui, Icon::TextStroke, tr("Set the stroke width"));
            at_x(ui, VALUE_A);
            if let Some(v) = number(
                ui,
                &mut gesture,
                id.with("stroke_width"),
                selected.character(|s| s.stroke_width),
                tr("px"),
                0.0..=1000.0,
                1,
                tr("Set the stroke width"),
            ) {
                change["stroke_width"] = json!(v);
            }
            at_x(ui, 94.0);
            // The layer's Fill & Stroke when it is not Per Character Palette,
            // else the characters' own order.
            let layer_order = layers.first().map_or(FillAndStroke::PerCharacter, |l| {
                query::attr_spec(cx.stage, l, bae_motion::text::FILL_AND_STROKE)
                    .and_then(|s| s.value.as_ref()?.as_str())
                    .map_or(FillAndStroke::PerCharacter, FillAndStroke::from_token)
            });
            let per_character = selected.character(|s| s.stroke_over_fill);
            let shown = match (layer_order, per_character) {
                (FillAndStroke::AllFillsOverAllStrokes, _) => tr("All Fills Over All Strokes"),
                (FillAndStroke::AllStrokesOverAllFills, _) => tr("All Strokes Over All Fills"),
                (_, Some(true)) => tr("Stroke Over Fill"),
                (_, Some(false)) => tr("Fill Over Stroke"),
                (_, None) => "",
            };
            let resp = combo_sized(ui, shown, vec2(RIGHT - 94.0, 19.0), tr("Stroke"));
            egui::Popup::menu(&resp)
                .id(id.with("stroke_order"))
                .show(|ui| {
                    // The first two are the characters' order (the layer back
                    // to Per Character Palette), the last two the layer's.
                    for (label, over, order) in [
                        ("Fill Over Stroke", Some(false), FillAndStroke::PerCharacter),
                        ("Stroke Over Fill", Some(true), FillAndStroke::PerCharacter),
                        (
                            "All Fills Over All Strokes",
                            None,
                            FillAndStroke::AllFillsOverAllStrokes,
                        ),
                        (
                            "All Strokes Over All Fills",
                            None,
                            FillAndStroke::AllStrokesOverAllFills,
                        ),
                    ] {
                        let current =
                            layer_order == order && (over.is_none() || per_character == over);
                        if ui.selectable_label(current, tr(label)).clicked() {
                            if let Some(over) = over {
                                change["stroke_over_fill"] = json!(over);
                            }
                            change["fill_and_stroke"] = json!(order);
                        }
                    }
                });
        });
        ui.add_space(4.0);
        divider(ui);
        // Scales, baseline shift, tsume.
        fields(ui, |ui| {
            at_x(ui, 5.0);
            for (key, glyph, label, value) in [
                (
                    "vertical_scale",
                    "\u{2195}T",
                    tr("Vertical Scale"),
                    selected.character(|s| s.vertical_scale),
                ),
                (
                    "horizontal_scale",
                    "\u{2194}T",
                    tr("Horizontal Scale"),
                    selected.character(|s| s.horizontal_scale),
                ),
            ] {
                let second = key == "horizontal_scale";
                at_x(ui, if second { ICON_B } else { 5.0 });
                glyph_icon(ui, glyph, label);
                at_x(ui, if second { VALUE_B } else { VALUE_A });
                if let Some(v) = number(
                    ui,
                    &mut gesture,
                    id.with(key),
                    value,
                    "%",
                    1.0..=10000.0,
                    0,
                    label,
                ) {
                    change[key] = json!(v);
                }
            }
        });
        fields(ui, |ui| {
            at_x(ui, 5.0);
            field_icon(ui, Icon::TextBaselineShift, tr("Set the baseline shift"));
            at_x(ui, VALUE_A);
            if let Some(v) = number(
                ui,
                &mut gesture,
                id.with("baseline"),
                selected.character(|s| s.baseline_shift),
                tr("px"),
                -5000.0..=5000.0,
                1,
                tr("Set the baseline shift"),
            ) {
                change["baseline_shift"] = json!(v);
            }
            at_x(ui, ICON_B);
            glyph_icon(
                ui,
                "\u{2192}\u{2190}",
                tr("Set the tsume for the selected characters"),
            );
            at_x(ui, VALUE_B);
            if let Some(v) = number(
                ui,
                &mut gesture,
                id.with("tsume"),
                selected.character(|s| s.tsume),
                "%",
                0.0..=100.0,
                0,
                tr("Set the tsume for the selected characters"),
            ) {
                change["tsume"] = json!(v);
            }
        });
        ui.add_space(4.0);
        divider(ui);
        // Faux Bold, Faux Italic, All Caps, Small Caps, Superscript, Subscript.
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            for (key, on, icon, text, tip, enabled) in [
                (
                    "faux_bold",
                    selected.character(|s| s.faux_bold).unwrap_or(false),
                    Some(Icon::TextBold),
                    "",
                    "Faux Bold",
                    true,
                ),
                (
                    "faux_italic",
                    selected.character(|s| s.faux_italic).unwrap_or(false),
                    Some(Icon::TextItalic),
                    "",
                    "Faux Italic",
                    true,
                ),
                (
                    "all_caps",
                    selected.character(|s| s.all_caps).unwrap_or(false),
                    None,
                    "TT",
                    "All Caps",
                    true,
                ),
                (
                    "small_caps",
                    selected.character(|s| s.small_caps).unwrap_or(false),
                    Some(Icon::SmallCaps),
                    "",
                    "Small Caps",
                    true,
                ),
                (
                    "superscript",
                    selected.character(|s| s.baseline_option)
                        == Some(bae_model::BaselineOption::Superscript),
                    Some(Icon::TextSuperscript),
                    "",
                    "Superscript",
                    true,
                ),
                (
                    "subscript",
                    selected.character(|s| s.baseline_option)
                        == Some(bae_model::BaselineOption::Subscript),
                    Some(Icon::TextSubscript),
                    "",
                    "Subscript",
                    true,
                ),
            ] {
                if style_button(ui, on, icon, text, tr(tip), enabled).clicked() {
                    if matches!(key, "subscript" | "superscript") {
                        change["baseline_option"] = json!(if on { "normal" } else { key });
                    } else {
                        change[key] = json!(!on);
                    }
                    // AE: All Caps and Small Caps exclude each other.
                    if key == "all_caps" && !on {
                        change["small_caps"] = json!(false);
                    } else if key == "small_caps" && !on {
                        change["all_caps"] = json!(false);
                    }
                }
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let mut ligatures = selected.character(|s| s.ligatures).unwrap_or(false);
            if bae_ui::widgets::checkbox(ui, &mut ligatures, tr("Ligatures")).changed() {
                change["ligatures"] = json!(ligatures);
            }
            at_x(ui, ICON_B);
            let mut hindi = selected.character(|s| s.hindi_digits).unwrap_or(false);
            if bae_ui::widgets::checkbox(ui, &mut hindi, tr("Hindi Digits")).changed() {
                change["hindi_digits"] = json!(hindi);
            }
        });

        if let Some((edit, range)) = kern {
            merge(&mut change, edit);
            about.range = range.or(about.range);
        }
        about.send(cx, change, gesture);
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        super::text_menu::show(ui, cx, true);
    }
}

impl CharacterPanel {
    /// AE's fill and stroke swatches with the swap arrow; the Color Picker opens
    /// on a click. Returns the change it made.
    fn swatches_ui(
        &mut self,
        ui: &Ui,
        id: Id,
        r: Rect,
        selected: &common::SelectedStyles<'_>,
    ) -> Option<Json> {
        let doc = selected.doc.style_at(selected.range.start);
        let fill_r = Rect::from_min_size(r.min, vec2(28.0, 28.0));
        let stroke_r = Rect::from_min_size(r.min + vec2(14.0, 14.0), vec2(28.0, 28.0));
        let swap_r = Rect::from_min_size(r.min + vec2(32.0, 0.0), vec2(12.0, 12.0));
        let none_r = Rect::from_min_size(r.min + vec2(1.0, 31.0), vec2(10.0, 10.0));
        let p = ui.painter();
        let c = |c: [f64; 4]| {
            Color32::from_rgb(
                (c[0] * 255.0) as u8,
                (c[1] * 255.0) as u8,
                (c[2] * 255.0) as u8,
            )
        };
        // No color: white with AE's red slash.
        let none = |r: Rect| {
            p.rect_filled(r, 0.0, Color32::WHITE);
            p.line_segment(
                [r.left_bottom(), r.right_top()],
                Stroke::new(2.0, Color32::from_rgb(0xe0, 0x30, 0x30)),
            );
        };
        let outline = |r: Rect| {
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, bae_ui::theme::color::DIVIDER),
                egui::StrokeKind::Inside,
            );
        };
        // Mixed among the selected characters: empty.
        let paint_fill = || {
            match selected.character(|s| s.fill_color) {
                Some(f) if f[3] > 0.0 => {
                    p.rect_filled(fill_r, 0.0, c(f));
                }
                Some(_) => none(fill_r),
                None => {
                    p.rect_filled(fill_r, 0.0, bae_ui::theme::color::PANEL);
                }
            }
            outline(fill_r);
        };
        // The stroke is a hollow square.
        let paint_stroke = || {
            match selected.character(|s| s.stroke_color) {
                Some(Some(s)) => {
                    p.rect_filled(stroke_r, 0.0, c(s));
                    p.rect_filled(stroke_r.shrink(7.0), 0.0, bae_ui::theme::color::PANEL);
                }
                Some(None) => none(stroke_r),
                None => {
                    p.rect_filled(stroke_r, 0.0, bae_ui::theme::color::PANEL);
                }
            }
            outline(stroke_r);
        };
        if self.front == Swatch::Fill {
            paint_stroke();
            paint_fill();
        } else {
            paint_fill();
            paint_stroke();
        }
        none(none_r);
        outline(none_r);
        icons::paint(p, swap_r, Icon::Rotate, bae_ui::theme::color::ICON);
        use bae_ui::a11y::Accessible as _;
        // The front swatch changes its color, the back one comes to the front
        // (AE). Registered last, the front one gets the clicks where they
        // overlap.
        let swatch = |which: Swatch, r: Rect| {
            let tip = match (which, which == self.front) {
                (Swatch::Fill, true) => tr("Fill Color (Click to change)"),
                (Swatch::Fill, false) => tr("Fill Color (Click to enable)"),
                (Swatch::Stroke, true) => tr("Stroke Color (Click to change)"),
                (Swatch::Stroke, false) => tr("Stroke Color (Click to activate)"),
            };
            let key = if which == Swatch::Fill {
                "fill"
            } else {
                "stroke"
            };
            ui.interact(r, id.with(key), Sense::click())
                .labeled(egui::WidgetType::ColorButton, tip)
                .on_hover_text(tip)
        };
        let back = match self.front {
            Swatch::Fill => Swatch::Stroke,
            Swatch::Stroke => Swatch::Fill,
        };
        let rect = |w: Swatch| if w == Swatch::Fill { fill_r } else { stroke_r };
        let back_resp = swatch(back, rect(back));
        let front_resp = swatch(self.front, rect(self.front));
        let none_tip = if self.front == Swatch::Fill {
            tr("No Fill Color")
        } else {
            tr("No Stroke Color")
        };
        let none_resp = ui
            .interact(none_r, id.with("none"), Sense::click())
            .labeled(egui::WidgetType::Button, none_tip)
            .on_hover_text(none_tip);
        let swap = ui
            .interact(swap_r, id.with("swap"), Sense::click())
            .labeled(egui::WidgetType::Button, tr("Swap Fill and Stroke"))
            .on_hover_text(tr("Swap Fill and Stroke"));
        if front_resp.clicked() {
            self.picking = Some(self.front);
        } else if back_resp.clicked() {
            self.front = back;
        }
        if none_resp.clicked() {
            return Some(self.front_color(None));
        }
        if swap.clicked() {
            return Some(json!({ "swap_fill_and_stroke": true }));
        }
        let which = self.picking?;
        let start = match which {
            Swatch::Fill => doc.fill_color,
            Swatch::Stroke => doc.stroke_color.unwrap_or([1.0; 4]),
        };
        match color_picker::picker(
            ui.ctx(),
            id.with(("picker", which == Swatch::Fill)),
            tr("Text Color"),
            [start[0], start[1], start[2], 1.0],
        ) {
            ColorEdit::Commit(c) => {
                self.picking = None;
                Some(match which {
                    Swatch::Fill => json!({ "fill_color": c }),
                    Swatch::Stroke => json!({ "stroke_color": c, "stroke": true }),
                })
            }
            ColorEdit::Cancel => {
                self.picking = None;
                None
            }
            _ => None,
        }
    }
}

/// How a panel number was edited this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Gesture {
    #[default]
    None,
    /// Being dragged: previewed on the layers, no command yet.
    Live,
    /// A drag ended (with or without a change).
    Ended,
}

/// The font family menu of `resp` (AE: Recent Fonts first): the picked
/// family's default face goes to `change["font"]`.
pub(crate) fn family_menu(
    resp: &egui::Response,
    id: Id,
    cx: &PanelContext<'_>,
    family: &str,
    english: bool,
    change: &mut Json,
) {
    let catalog = font_menu::catalog();
    egui::Popup::menu(resp).id(id).show(|ui| {
        let Some(catalog) = catalog.as_deref() else {
            ui.spinner();
            return;
        };
        let prefs = crate::prefs::current(cx.resources);
        let height = match prefs.str("type.font_preview_size") {
            "medium" => 26.0,
            "large" => 34.0,
            "extra_large" => 42.0,
            _ => 20.0,
        };
        let count = prefs.str("type.recent_fonts_count").parse().unwrap_or(0);
        let recent: Vec<_> = crate::dialogs::project_fonts::recent(cx.resources, count)
            .iter()
            .filter_map(|name| catalog.lookup(name).map(|(i, _)| i))
            .collect();
        let first = if recent.is_empty() {
            0
        } else {
            recent.len() + 2
        };
        // At most the room a small floating panel window has.
        let room = bae_ui::native_menu::room(ui.ctx()).y - ui.spacing().menu_margin.sum().y;
        egui::ScrollArea::vertical()
            .max_height(room.clamp(60.0, 320.0))
            .show_rows(ui, height, first + catalog.families.len(), |ui, rows| {
                for row in rows {
                    if first > 0 && row == 0 {
                        ui.add_sized([250.0, height], egui::Label::new(tr("Recent Fonts")));
                        continue;
                    }
                    if first > 0 && row == first - 1 {
                        ui.add_sized([250.0, height], egui::Separator::default().horizontal());
                        continue;
                    }
                    let i = if row < first {
                        recent[row - 1]
                    } else {
                        row - first
                    };
                    let f = &catalog.families[i];
                    let row = font_menu::row(ui, f.shown(english), f.name == family, i, height);
                    bae_ui::a11y::value_source(&row, bae_ui::a11y::VERBATIM_VALUE);
                    if row.clicked() {
                        change["font"] = json!(f.default_face());
                        crate::dialogs::project_fonts::selected(cx.resources, &f.name);
                        ui.close();
                    }
                }
            });
    });
}

/// The font style menu of `resp`: the faces of the current family.
pub(crate) fn style_menu(
    resp: &egui::Response,
    id: Id,
    cx: &PanelContext<'_>,
    faces: &[bae_text::FontFace],
    current: &str,
    family: &str,
    change: &mut Json,
) {
    egui::Popup::menu(resp).id(id).show(|ui| {
        for face in faces {
            let name = style_name(face);
            let response = ui.selectable_label(name == current, &name);
            bae_ui::a11y::value_source(&response, bae_ui::a11y::VERBATIM_VALUE);
            if response.clicked() {
                change["font"] = json!(face.postscript_name);
                crate::dialogs::project_fonts::selected(cx.resources, family);
            }
        }
    });
}

/// A hot number: while dragged its value is previewed (`Gesture::Live`), it
/// commits on release only when it changed (no empty undo step); a typed one
/// commits at once.
#[allow(clippy::too_many_arguments)]
pub(crate) fn number(
    ui: &mut Ui,
    gesture: &mut Gesture,
    id: Id,
    model: Option<f64>,
    suffix: &str,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    label: &str,
) -> Option<f64> {
    number_shown(ui, gesture, id, model, suffix, range, decimals, label, None)
}

/// [`number`], whose value `model` shows as `word`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn number_shown(
    ui: &mut Ui,
    gesture: &mut Gesture,
    id: Id,
    model: Option<f64>,
    suffix: &str,
    range: std::ops::RangeInclusive<f64>,
    decimals: usize,
    label: &str,
    word: Option<&str>,
) -> Option<f64> {
    let key = id.with("scrub");
    let pending = ui.data(|d| d.get_temp::<f64>(key));
    let mut v = pending.or(model).unwrap_or_default();
    // AE: “72 px”, “86.4 px”: no trailing zeros, a space before the unit.
    let word = word.map(str::to_owned);
    let shows_word = word.is_some();
    let display = move |x: f64| match &word {
        Some(word) if Some(x) == model => word.clone(),
        _ => trimmed(x, decimals),
    };
    let typed = std::cell::Cell::new(None);
    let parse = |t: &str| {
        typed.set(bae_ui::widgets::eval(t));
        typed.get()
    };
    let unit = if suffix.is_empty() {
        String::new()
    } else {
        format!(" {suffix}")
    };
    let resp = ui
        .push_id(id, |ui| {
            ui.add(
                HotNumber::new(&mut v)
                    .mixed(pending.is_none() && model.is_none())
                    .decimals(decimals)
                    .text(&display, &parse)
                    .speed(0.5)
                    .suffix(&unit)
                    .range(range.clone())
                    .label(label),
            )
        })
        .inner;
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<f64>(key));
        *gesture = Gesture::Ended;
        return (Some(v) != model).then_some(v);
    }
    if resp.dragged() {
        ui.data_mut(|d| d.insert_temp(key, v));
        if pending != Some(v) {
            *gesture = Gesture::Live;
            return Some(v);
        }
        return None;
    }
    // The number the word stands for, typed, is not the word.
    if let Some(typed) = typed.get().filter(|_| shows_word) {
        return Some(typed.clamp(*range.start(), *range.end()));
    }
    (resp.changed() && Some(v) != model).then_some(v)
}

/// `v` with up to `decimals` places and no trailing zeros (“72”, “86.4”).
pub(crate) fn trimmed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// The ▾ after a value with AE's presets; `auto` adds "Auto" first (NaN).
pub(crate) fn presets(
    ui: &mut Ui,
    id: Id,
    values: &[f64],
    suffix: &str,
    auto: Option<&str>,
) -> Option<f64> {
    let (r, resp) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::click());
    icons::paint(
        ui.painter(),
        r,
        Icon::ChevronDown,
        bae_ui::theme::color::ICON,
    );
    let mut picked = None;
    egui::Popup::menu(&resp).id(id).show(|ui| {
        if let Some(a) = auto
            && ui.button(a).clicked()
        {
            picked = Some(f64::NAN);
        }
        for v in values {
            let text = if suffix.is_empty() {
                format!("{v}")
            } else {
                format!("{v} {suffix}")
            };
            if ui.button(text).clicked() {
                picked = Some(*v);
            }
        }
    });
    picked
}

/// A Spectrum icon before a field, with the field's AE tooltip.
pub(crate) fn field_icon(ui: &mut Ui, icon: Icon, tip: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    icons::paint(ui.painter(), r, icon, bae_ui::theme::color::ICON);
    resp.on_hover_text(tip);
}

/// A field marker AE draws as letters (leading, scales, tsume).
pub(crate) fn glyph_icon(ui: &mut Ui, text: &str, tip: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(10.0),
        bae_ui::theme::color::ICON,
    );
    resp.on_hover_text(tip);
}

pub(crate) fn disabled_value(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(bae_ui::widgets::DISABLED_INK));
}

/// Where the fields' two columns are, from the panel's left edge (AE 26):
/// each has its icon, its value and the arrow of its presets.
const VALUE_A: f32 = 28.0;
const ARROW_A: f32 = 81.0;
const ICON_B: f32 = 110.0;
const VALUE_B: f32 = 132.0;
const ARROW_B: f32 = 188.0;
/// The fields' right edge.
const RIGHT: f32 = 201.0;

/// A row of fields, each placed with [`at_x`].
fn fields<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    bae_ui::dialog::line(ui, 20.0, add)
}

fn divider(ui: &mut Ui) {
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(
        r.left() + 5.0..=r.left() + RIGHT,
        r.top(),
        Stroke::new(1.0, bae_ui::theme::color::DIVIDER),
    );
    ui.add_space(5.0);
}

/// One of the six style buttons (on: highlighted).
pub(crate) fn style_button(
    ui: &mut Ui,
    on: bool,
    icon: Option<Icon>,
    text: &str,
    tip: &str,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(24.0, 22.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    use bae_ui::a11y::Accessible as _;
    let resp = resp
        .labeled_toggle(egui::WidgetType::Button, tip, on)
        .on_hover_text(tip);
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 3.0, bae_ui::theme::color::BUTTON_ON);
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, 3.0, bae_ui::theme::color::HOVER);
    }
    let c = if enabled {
        bae_ui::theme::color::ICON
    } else {
        bae_ui::theme::color::TEXT_DISABLED
    };
    match icon {
        Some(i) => icons::paint(
            p,
            Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
            i,
            c,
        ),
        None => {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(12.0),
                c,
            );
        }
    }
    resp
}

/// A dark dropdown field.
pub(crate) fn combo(ui: &mut Ui, current: &str, width: f32, label: &str) -> egui::Response {
    combo_sized(ui, current, vec2(width, 22.0), label)
}

fn combo_sized(ui: &mut Ui, current: &str, size: egui::Vec2, label: &str) -> egui::Response {
    let width = size.x;
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    use bae_ui::a11y::Accessible as _;
    let resp = resp
        .labeled_value(egui::WidgetType::ComboBox, label, current)
        .on_hover_text(label);
    let p = ui.painter();
    let ink = bae_ui::widgets::field_frame(p, rect, resp.hovered(), ui.is_enabled());
    bae_ui::widgets::clipped_text(
        p,
        pos2(rect.left() + 7.0, rect.center().y),
        current,
        bae_ui::theme::body(),
        ink,
        width - 28.0,
    );
    icons::paint(
        p,
        Rect::from_center_size(pos2(rect.right() - 11.0, rect.center().y), vec2(14.0, 14.0)),
        Icon::ChevronDown,
        ink,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_drop_trailing_zeros_like_ae() {
        assert_eq!(trimmed(72.0, 1), "72");
        assert_eq!(trimmed(86.4, 1), "86.4");
        assert_eq!(trimmed(-0.5, 2), "-0.5");
        assert_eq!(trimmed(100.0, 0), "100");
    }

    #[test]
    fn style_names_come_from_postscript_names() {
        let face = |ps: &str, italic| bae_text::FontFace {
            family: "Helvetica".into(),
            postscript_name: ps.into(),
            weight: 400.0,
            italic,
            width: 1.0,
            instance: None,
        };
        assert_eq!(
            style_name(&face("Helvetica-BoldOblique", true)),
            "Bold Oblique"
        );
        assert_eq!(style_name(&face("Helvetica", false)), "Regular");
        assert_eq!(style_name(&face("ArialMT", false)), "Regular");
    }
}
