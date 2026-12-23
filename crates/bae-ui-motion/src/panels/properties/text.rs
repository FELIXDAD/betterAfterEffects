//! A text layer's sections in the Properties panel, as AE 26 lays them out:
//!
//! - Text: font family and style, size and leading, kerning and tracking,
//!   Fill and Stroke (a checkbox, the swatch, the eyedropper); More adds the
//!   scales, baseline shift, tsume, the caps and position buttons, Ligatures
//!   and Hindi Digits. Its ≡ is the Character panel's menu.
//! - Paragraph: the seven alignments; More adds the indents and spacing. Its
//!   ≡ is the Paragraph panel's menu.
//! - Text Animation: Add Animator (the Timeline's Animate menu).
//!
//! Changes go to every selected text layer (`text.set_style`, one undo step;
//! a dragged number is previewed and commits on release), as in the
//! Character and Paragraph panels.

use bae_ui::Accessible as _;
use bae_ui::color_picker::{self, ColorEdit};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::widgets;
use bae_ui::{PanelContext, tr};
use egui::{Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

use super::{PROP_ROW_H, prop_section, rule};
use crate::ae_panels::character::{self, Gesture, font_menu};
use crate::ae_panels::paragraph::{ALIGNMENTS, align_button};
use crate::ae_panels::text_menu::{self, Selection};
use crate::common;

/// Which "More" parts are open (AE keeps them while the panel is open).
#[derive(Default)]
pub(super) struct TextState {
    more_text: bool,
    more_paragraph: bool,
}

/// Columns (from the panel's left edge, AE 26): a row's first icon and
/// value, its second icon and value, and the field width of the font menus.
const ICON_1: f32 = 18.0;
const VALUE_1: f32 = 57.0;
const PRESETS_1: f32 = 110.0;
const ICON_2: f32 = 151.0;
const VALUE_2: f32 = 185.0;
const PRESETS_2: f32 = 237.0;
const FONT_W: f32 = 227.0;
const FIELD_ROW: f32 = 26.0;
const CHECK_ROW: f32 = 22.0;

pub(super) fn sections(ui: &mut Ui, cx: &mut PanelContext<'_>, state: &mut TextState) {
    let mut selection = Selection::read(cx);
    if selection.layers.is_empty() {
        return;
    }
    let mut change = json!({});
    let mut gesture = Gesture::None;
    let id = ui.id().with("properties-text");
    let kern = text_section(ui, cx, &selection, state, id, &mut change, &mut gesture);
    rule(ui);
    paragraph_section(ui, cx, &selection, state, id, &mut change, &mut gesture);
    rule(ui);
    prop_section(ui, tr("Text Animation"), None);
    ui.add_space(6.0);
    let left = ui.max_rect().left();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), FIELD_ROW), Sense::hover());
    let button = Rect::from_min_size(pos2(left + 19.0, r.top()), vec2(107.0, FIELD_ROW));
    let resp = button_ui(
        ui,
        id.with("add-animator"),
        button,
        Icon::Add,
        tr("Add Animator"),
    );
    crate::common::popup_menu(&resp, &mut |ui| {
        if let Some(crate::catalog::Node::Submenu(sub)) =
            crate::timeline::menus::catalog_entry("Animation", "Animate Text")
        {
            crate::timeline::menus::catalog_nodes(ui, cx, sub.children);
        }
    });
    if let Some((edit, range)) = kern {
        for (k, v) in edit.as_object().into_iter().flatten() {
            change[k] = v.clone();
        }
        selection.range = range.or(selection.range);
    }
    selection.send(cx, change, gesture);
}

/// A section title with AE's ≡ at the right, opening the Character
/// (`character`) or Paragraph panel's menu.
fn title_with_menu(ui: &mut Ui, cx: &mut PanelContext<'_>, title: &str, character: bool) {
    let top = ui.cursor().top();
    prop_section(ui, title, None);
    let right = ui.max_rect().right();
    let r = Rect::from_center_size(pos2(right - 24.0, top + PROP_ROW_H / 2.0), vec2(14.0, 14.0));
    let resp = ui
        .interact(
            r.expand(3.0),
            ui.id().with(("section-menu", title)),
            Sense::click(),
        )
        .labeled(
            egui::WidgetType::Button,
            &format!("{title} {}", tr("Panel Menu")),
        );
    let ink = if resp.hovered() {
        color::TEXT_STRONG
    } else {
        color::ICON
    };
    icons::paint(ui.painter(), r, Icon::Menu, ink);
    crate::common::popup_menu(&resp, &mut |ui| text_menu::show(ui, cx, character));
}

/// A row of absolutely placed controls (`goto` columns), `height` tall.
fn row<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let left = ui.max_rect().left();
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.set_min_size(size);
            add(ui, left)
        },
    )
    .inner
}

#[allow(clippy::too_many_arguments)]
fn text_section(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    selection: &Selection,
    state: &mut TextState,
    id: egui::Id,
    change: &mut Json,
    gesture: &mut Gesture,
) -> Option<(Json, Option<std::ops::Range<usize>>)> {
    let styles = selection.styles();
    let mut kern = None;
    title_with_menu(ui, cx, tr("Text"), true);
    ui.add_space(4.0);
    // Font family and style.
    let font = styles.character(|s| s.font.clone()).unwrap_or_default();
    let catalog = font_menu::catalog();
    let active = catalog
        .as_deref()
        .and_then(|c| c.lookup(&font).map(|(i, face)| (&c.families[i], face)));
    let family = active.map_or(font.as_str(), |(f, _)| f.name.as_str());
    let english =
        crate::prefs::current(cx.resources).bool(bae_prefs::keys::SHOW_ENGLISH_FONT_NAMES);
    let missing = character::missing_label(catalog.is_some(), active.is_none(), &font);
    let family_shown = missing
        .as_deref()
        .unwrap_or_else(|| active.map_or(font.as_str(), |(f, _)| f.shown(english)));
    let face_style = active
        .and_then(|(_, face)| face)
        .map(character::style_name)
        .unwrap_or_default();
    let width = FONT_W.min(ui.available_width() - 23.0).max(60.0);
    row(ui, FIELD_ROW, |ui, left| {
        common::goto(ui, left + 11.0);
        let resp = character::combo(ui, family_shown, width, tr("Set the font family"));
        bae_ui::a11y::value_source(&resp, bae_ui::a11y::VERBATIM_VALUE);
        character::family_menu(&resp, id.with("family"), cx, family, english, change);
    });
    row(ui, FIELD_ROW, |ui, left| {
        common::goto(ui, left + 11.0);
        let resp = character::combo(ui, &face_style, width, tr("Set the font style"));
        bae_ui::a11y::value_source(&resp, bae_ui::a11y::VERBATIM_VALUE);
        let faces = active.map_or(&[][..], |(f, _)| f.faces());
        character::style_menu(
            &resp,
            id.with("style"),
            cx,
            faces,
            &face_style,
            family,
            change,
        );
    });
    ui.add_space(4.0);
    // Size | leading.
    row(ui, FIELD_ROW, |ui, left| {
        common::goto(ui, left + ICON_1);
        character::field_icon(ui, Icon::TextSize, tr("Set the font size"));
        common::goto(ui, left + VALUE_1);
        if let Some(v) = character::number(
            ui,
            gesture,
            id.with("size"),
            styles.character(|s| s.font_size),
            tr("px"),
            0.1..=1296.0,
            1,
            tr("Set the font size"),
        ) {
            change["font_size"] = json!(v);
        }
        common::goto(ui, left + PRESETS_1);
        if let Some(v) = character::presets(
            ui,
            id.with("size-presets"),
            &character::SIZES,
            tr("px"),
            None,
        ) {
            change["font_size"] = json!(v);
        }
        common::goto(ui, left + ICON_2);
        character::glyph_icon(ui, "A\u{2195}", tr("Set the leading"));
        common::goto(ui, left + VALUE_2);
        match styles.character(|s| s.leading) {
            Some(None) => {
                ui.label(egui::RichText::new(tr("Auto")).color(color::ACCENT));
            }
            leading => {
                if let Some(v) = character::number(
                    ui,
                    gesture,
                    id.with("leading"),
                    leading.flatten(),
                    tr("px"),
                    0.0..=5000.0,
                    1,
                    tr("Set the leading"),
                ) {
                    change["leading"] = json!(v);
                }
            }
        }
        common::goto(ui, left + PRESETS_2);
        if let Some(v) = character::presets(
            ui,
            id.with("leading-presets"),
            &character::SIZES,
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
    // Kerning | tracking.
    row(ui, FIELD_ROW, |ui, left| {
        common::goto(ui, left + ICON_1);
        character::field_icon(
            ui,
            Icon::TextKerning,
            tr("Set the kerning between two characters"),
        );
        common::goto(ui, left + VALUE_1);
        kern = crate::ae_panels::kerning::field(
            ui,
            cx,
            gesture,
            id.with("kerning"),
            selection,
            |ui| {
                common::goto(ui, left + PRESETS_1);
            },
        );
        common::goto(ui, left + ICON_2);
        character::field_icon(
            ui,
            Icon::TextTracking,
            tr("Set the tracking for the selected characters"),
        );
        common::goto(ui, left + VALUE_2);
        if let Some(v) = character::number(
            ui,
            gesture,
            id.with("tracking"),
            styles.character(|s| s.tracking),
            "",
            -1000.0..=10000.0,
            0,
            tr("Set the tracking for the selected characters"),
        ) {
            change["tracking"] = json!(v);
        }
        common::goto(ui, left + PRESETS_2);
        if let Some(v) = character::presets(
            ui,
            id.with("tracking-presets"),
            &character::TRACKING,
            "",
            None,
        ) {
            change["tracking"] = json!(v);
        }
    });
    // Fill and Stroke: AE's applyFill / applyStroke (a fill without one is
    // transparent, BAE's convention for AE's documents).
    let fill = styles.character(|s| s.fill_color);
    let fill_on = fill.is_none_or(|c| c[3] > 0.0);
    paint_row(
        ui,
        id.with("fill"),
        tr("Fill"),
        fill_on,
        fill,
        change,
        // Each character keeps its own color.
        |on, _| json!({ "fill": on }),
        |c| json!({ "fill_color": c }),
    );
    let stroke = styles.character(|s| s.stroke_color);
    let stroke_on = stroke.is_none_or(|c| c.is_some());
    let width = styles.character(|s| s.stroke_width).unwrap_or(0.0);
    paint_row(
        ui,
        id.with("stroke"),
        tr("Stroke"),
        stroke_on,
        stroke.flatten(),
        change,
        |on, c| {
            if on {
                // A stroke you can see (AE's default: black, 1 px).
                let mut out =
                    json!({ "stroke": true, "stroke_color": c.unwrap_or([0.0, 0.0, 0.0, 1.0]) });
                if width <= 0.0 {
                    out["stroke_width"] = json!(1.0);
                }
                out
            } else {
                json!({ "stroke": false })
            }
        },
        |c| json!({ "stroke": true, "stroke_color": c }),
    );
    ui.add_space(4.0);
    if state.more_text {
        text_more(ui, selection, id, change, gesture);
    }
    if more_button(ui, id.with("more-text"), state.more_text) {
        state.more_text = !state.more_text;
    }
    ui.add_space(4.0);
    kern
}

/// Fill / Stroke: the checkbox, the swatch (None's red slash when off), the
/// name and the eyedropper. `toggle(on, color)` and `set(color)` are the
/// style changes.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    on: bool,
    color_now: Option<[f64; 4]>,
    change: &mut Json,
    toggle: impl Fn(bool, Option<[f64; 4]>) -> Json,
    set: impl Fn([f64; 4]) -> Json,
) {
    let mut merge = |patch: Json| {
        for (k, v) in patch.as_object().into_iter().flatten() {
            change[k] = v.clone();
        }
    };
    row(ui, CHECK_ROW, |ui, left| {
        common::goto(ui, left + 25.0);
        let mut checked = on;
        let resp = widgets::checkbox(ui, &mut checked, "").labeled_toggle(
            egui::WidgetType::Checkbox,
            label,
            on,
        );
        if resp.clicked() {
            merge(toggle(!on, color_now));
        }
        common::goto(ui, left + VALUE_1 + 2.0);
        let size = vec2(16.0, 16.0);
        match color_now {
            Some(c) if on && c[3] > 0.0 => {
                let mut rgba = c;
                // One undo step when the Color Picker closes (no live
                // preview of every color on the way).
                if let ColorEdit::Commit(c) =
                    color_picker::color_button(ui, id.with("swatch"), &mut rgba, size, label, label)
                {
                    merge(set(c));
                }
            }
            _ => {
                let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                let p = ui.painter();
                if color_now.is_none() && on {
                    // Different on the selected characters.
                    p.rect_filled(r, 0.0, color::PANEL);
                    p.hline(
                        r.left() + 4.0..=r.right() - 4.0,
                        r.center().y,
                        Stroke::new(1.5, color::TEXT),
                    );
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, color::TEXT),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    p.rect_filled(r, 0.0, Color32::WHITE);
                    p.line_segment(
                        [
                            r.left_bottom() + vec2(1.0, -1.0),
                            r.right_top() + vec2(-1.0, 1.0),
                        ],
                        Stroke::new(1.5, Color32::from_rgb(0xe0, 0x30, 0x30)),
                    );
                    p.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, color::DIVIDER),
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.labeled(egui::WidgetType::ColorButton, label).clicked() && !on {
                    merge(toggle(true, color_now));
                }
            }
        }
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(50.0, CHECK_ROW), Sense::hover());
        widgets::clipped_text(
            ui.painter(),
            pos2(r.left(), r.center().y),
            label,
            theme::body(),
            color::TEXT,
            r.width(),
        );
        common::goto(ui, left + ICON_2);
        if let Some(rgb) = color_picker::eyedropper_button(ui, id.with("dropper")) {
            merge(set([rgb[0], rgb[1], rgb[2], 1.0]));
        }
    });
}

/// Text ▸ More: scales, baseline shift and tsume, the caps and position
/// buttons, Ligatures and Hindi Digits (AE 26).
fn text_more(
    ui: &mut Ui,
    selection: &Selection,
    id: egui::Id,
    change: &mut Json,
    gesture: &mut Gesture,
) {
    let styles = selection.styles();
    row(ui, FIELD_ROW, |ui, left| {
        for (x, value_x, key, glyph, tip, value) in [
            (
                ICON_1,
                VALUE_1,
                "vertical_scale",
                "\u{2195}T",
                tr("Vertical Scale"),
                styles.character(|s| s.vertical_scale),
            ),
            (
                ICON_2,
                VALUE_2,
                "horizontal_scale",
                "T\u{2194}",
                tr("Horizontal Scale"),
                styles.character(|s| s.horizontal_scale),
            ),
        ] {
            common::goto(ui, left + x);
            character::glyph_icon(ui, glyph, tip);
            common::goto(ui, left + value_x);
            if let Some(v) =
                character::number(ui, gesture, id.with(key), value, "%", 1.0..=10000.0, 0, tip)
            {
                change[key] = json!(v);
            }
        }
    });
    row(ui, FIELD_ROW, |ui, left| {
        common::goto(ui, left + ICON_1);
        character::field_icon(ui, Icon::TextBaselineShift, tr("Set the baseline shift"));
        common::goto(ui, left + VALUE_1);
        if let Some(v) = character::number(
            ui,
            gesture,
            id.with("baseline"),
            styles.character(|s| s.baseline_shift),
            tr("px"),
            -5000.0..=5000.0,
            1,
            tr("Set the baseline shift"),
        ) {
            change["baseline_shift"] = json!(v);
        }
        common::goto(ui, left + ICON_2);
        character::glyph_icon(
            ui,
            "\u{2192}\u{2190}",
            tr("Set the tsume for the selected characters"),
        );
        common::goto(ui, left + VALUE_2);
        if let Some(v) = character::number(
            ui,
            gesture,
            id.with("tsume"),
            styles.character(|s| s.tsume),
            "%",
            0.0..=100.0,
            0,
            tr("Set the tsume for the selected characters"),
        ) {
            change["tsume"] = json!(v);
        }
    });
    row(ui, FIELD_ROW, |ui, left| {
        let caps = styles.character(|s| s.all_caps).unwrap_or(false);
        let small = styles.character(|s| s.small_caps).unwrap_or(false);
        let position = styles.character(|s| s.baseline_option);
        let sup = position == Some(bae_model::BaselineOption::Superscript);
        let sub = position == Some(bae_model::BaselineOption::Subscript);
        for (x, key, on, icon, text, tip) in [
            (VALUE_1, "all_caps", caps, None, "TT", "All Caps"),
            (
                VALUE_1 + 25.0,
                "small_caps",
                small,
                Some(Icon::SmallCaps),
                "",
                "Small Caps",
            ),
            (
                ICON_2,
                "superscript",
                sup,
                Some(Icon::TextSuperscript),
                "",
                "Superscript",
            ),
            (
                ICON_2 + 25.0,
                "subscript",
                sub,
                Some(Icon::TextSubscript),
                "",
                "Subscript",
            ),
        ] {
            common::goto(ui, left + x);
            if character::style_button(ui, on, icon, text, tr(tip), true).clicked() {
                match key {
                    "superscript" | "subscript" => {
                        change["baseline_option"] = json!(if on { "normal" } else { key });
                    }
                    _ => {
                        change[key] = json!(!on);
                        // AE: All Caps and Small Caps exclude each other.
                        let other = if key == "all_caps" {
                            "small_caps"
                        } else {
                            "all_caps"
                        };
                        if !on {
                            change[other] = json!(false);
                        }
                    }
                }
            }
        }
    });
    row(ui, CHECK_ROW, |ui, left| {
        common::goto(ui, left + 25.0);
        let mut ligatures = styles.character(|s| s.ligatures).unwrap_or(false);
        if widgets::checkbox(ui, &mut ligatures, tr("Ligatures")).changed() {
            change["ligatures"] = json!(ligatures);
        }
        common::goto(ui, left + ICON_2);
        let mut hindi = styles.character(|s| s.hindi_digits).unwrap_or(false);
        if widgets::checkbox(ui, &mut hindi, tr("Hindi Digits")).changed() {
            change["hindi_digits"] = json!(hindi);
        }
    });
    ui.add_space(6.0);
}

#[allow(clippy::too_many_arguments)]
fn paragraph_section(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    selection: &Selection,
    state: &mut TextState,
    id: egui::Id,
    change: &mut Json,
    gesture: &mut Gesture,
) {
    let styles = selection.styles();
    title_with_menu(ui, cx, tr("Paragraph"), false);
    ui.add_space(4.0);
    let token = styles
        .paragraph(|p| p.justification.clone())
        .unwrap_or_default();
    let current = if token == "justify_last_full" {
        "justify_all"
    } else {
        token.as_str()
    };
    row(ui, FIELD_ROW, |ui, left| {
        for (i, (token, icon, tip)) in ALIGNMENTS.iter().enumerate() {
            common::goto(ui, left + 19.0 + 25.0 * i as f32);
            if align_button(ui, *token == current, *icon, token, tr(tip)).clicked() {
                change["justification"] = json!(token);
            }
        }
    });
    ui.add_space(4.0);
    if state.more_paragraph {
        let fields = [
            [
                (
                    "left_indent",
                    styles.paragraph(|p| p.left_indent),
                    "Indent left margin",
                    "\u{2192}\u{2261}",
                ),
                (
                    "right_indent",
                    styles.paragraph(|p| p.right_indent),
                    "Indent right margin",
                    "\u{2261}\u{2190}",
                ),
            ],
            [
                (
                    "first_line_indent",
                    styles.paragraph(|p| p.first_line_indent),
                    "Indent first line",
                    "\u{21b3}\u{2261}",
                ),
                ("", None, "", ""),
            ],
            [
                (
                    "space_before",
                    styles.paragraph(|p| p.space_before),
                    "Add space before paragraph",
                    "\u{2261}\u{2191}",
                ),
                (
                    "space_after",
                    styles.paragraph(|p| p.space_after),
                    "Add space after paragraph",
                    "\u{2261}\u{2193}",
                ),
            ],
        ];
        for fields in fields {
            row(ui, FIELD_ROW, |ui, left| {
                for ((field, value, tip, glyph), (icon_x, value_x)) in fields
                    .into_iter()
                    .zip([(ICON_1, VALUE_1), (ICON_2, VALUE_2)])
                {
                    if field.is_empty() {
                        continue;
                    }
                    common::goto(ui, left + icon_x);
                    character::glyph_icon(ui, glyph, tr(tip));
                    common::goto(ui, left + value_x);
                    if let Some(v) = character::number(
                        ui,
                        gesture,
                        id.with(field),
                        value,
                        tr("px"),
                        -10000.0..=10000.0,
                        1,
                        tr(tip),
                    ) {
                        change[field] = json!(v);
                    }
                }
            });
        }
        if selection.doc.box_size.is_some() {
            box_rows(ui, &selection.doc.text_box, id, change, gesture);
        }
        ui.add_space(6.0);
    }
    if more_button(ui, id.with("more-paragraph"), state.more_paragraph) {
        state.more_paragraph = !state.more_paragraph;
    }
    ui.add_space(4.0);
}

/// A text box's own settings, below the paragraph's: AE has them in scripts
/// only.
fn box_rows(
    ui: &mut Ui,
    settings: &bae_model::TextBox,
    id: egui::Id,
    change: &mut Json,
    gesture: &mut Gesture,
) {
    use bae_model::{BoxAlign, FirstBaseline as First};
    // Named here: the 3D views' "Top" and "Bottom" are other words in Chinese.
    const ALIGNS: [Choice<BoxAlign>; 4] = [
        (BoxAlign::Top, "Top", "顶部"),
        (BoxAlign::Center, "Center", "居中"),
        (BoxAlign::Bottom, "Bottom", "底部"),
        (BoxAlign::Justify, "Justify", "两端对齐"),
    ];
    const FIRSTS: [Choice<First>; 9] = [
        (First::Ascent, "Ascent", "字母上缘"),
        (First::CapHeight, "Cap Height", "大写字母高度"),
        (First::Leading, "Leading", "行距"),
        (First::XHeight, "x Height", "x 高度"),
        (First::EmBox, "Em Box", "全角字框"),
        (First::TypoAscent, "Typo Ascent", "字体上缘"),
        (First::Legacy, "Legacy", "旧版"),
        (First::Minimum, "Minimum", "最小值"),
        (First::MinimumAsian, "Minimum (Asian)", "最小值（亚洲文字）"),
    ];
    ui.add_space(4.0);
    for (key, label, value) in [
        ("box_inset", "Inset Spacing", settings.inset),
        (
            "first_baseline_min",
            "First Baseline Minimum",
            settings.first_baseline_min,
        ),
    ] {
        if key == "first_baseline_min" {
            choice_row(ui, id, "Vertical Alignment", &ALIGNS, settings.align, |v| {
                change["box_align"] = json!(v);
            });
            choice_row(
                ui,
                id,
                "First Baseline",
                &FIRSTS,
                settings.first_baseline,
                |v| {
                    change["first_baseline"] = json!(v);
                },
            );
        }
        row(ui, FIELD_ROW, |ui, left| {
            label_at(ui, left, tr(label));
            common::goto(ui, left + BOX_VALUE);
            let range = -30000.0..=30000.0;
            let v = Some(value);
            if let Some(v) =
                character::number(ui, gesture, id.with(key), v, tr("px"), range, 1, tr(label))
            {
                change[key] = json!(v);
            }
        });
    }
}

/// Where the box settings' values start.
const BOX_VALUE: f32 = 130.0;

fn label_at(ui: &mut Ui, left: f32, text: &str) {
    common::goto(ui, left + ICON_1);
    let (r, _) = ui.allocate_exact_size(vec2(BOX_VALUE - ICON_1 - 4.0, FIELD_ROW), Sense::hover());
    widgets::clipped_text(
        ui.painter(),
        pos2(r.left(), r.center().y),
        text,
        theme::body(),
        color::TEXT,
        r.width(),
    );
}

/// A setting that is one of `all`.
/// A value and its English and Chinese names.
type Choice<T> = (T, &'static str, &'static str);

fn choice_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: egui::Id,
    label: &'static str,
    all: &[Choice<T>],
    now: T,
    mut set: impl FnMut(T),
) {
    row(ui, FIELD_ROW, |ui, left| {
        label_at(ui, left, tr(label));
        common::goto(ui, left + BOX_VALUE);
        let zh = bae_ui::i18n::lang() == bae_ui::i18n::Lang::Zh;
        let name = |c: &Choice<T>| if zh { c.2 } else { c.1 };
        let shown = all.iter().find(|c| c.0 == now).map_or("", name);
        let resp = character::combo(ui, shown, 120.0, tr(label));
        egui::Popup::menu(&resp).id(id.with(label)).show(|ui| {
            for c in all {
                if ui.selectable_label(c.0 == now, name(c)).clicked() {
                    set(c.0);
                }
            }
        });
    });
}

/// AE's "••• More" / "••• Less" button under a section.
fn more_button(ui: &mut Ui, id: egui::Id, open: bool) -> bool {
    let left = ui.max_rect().left();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), FIELD_ROW), Sense::hover());
    let text = if open { tr("Less") } else { tr("More") };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
    let button = Rect::from_min_size(
        pos2(left + 19.0, r.top()),
        vec2(galley.size().x + 41.0, FIELD_ROW),
    );
    let resp = ui
        .interact(button, id, Sense::click())
        .labeled(egui::WidgetType::Button, text)
        .on_hover_text(if open {
            tr("Show fewer properties")
        } else {
            tr("Show more properties")
        });
    let p = ui.painter();
    frame(p, button, resp.hovered());
    for k in 0..3 {
        p.circle_filled(
            pos2(button.left() + 11.0 + 4.5 * k as f32, button.center().y),
            1.4,
            color::ICON,
        );
    }
    p.galley(
        pos2(
            button.left() + 30.0,
            button.center().y - galley.size().y / 2.0,
        ),
        galley,
        color::TEXT,
    );
    resp.clicked()
}

/// A bordered button with an icon and a name (Add Animator).
fn button_ui(ui: &Ui, id: egui::Id, r: Rect, icon: Icon, text: &str) -> egui::Response {
    let resp = ui
        .interact(r, id, Sense::click())
        .labeled(egui::WidgetType::Button, text);
    let p = ui.painter();
    frame(p, r, resp.hovered());
    icons::paint(
        p,
        Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(12.0, 12.0)),
        icon,
        color::ICON,
    );
    let galley = p.layout_no_wrap(text.to_owned(), theme::body(), color::TEXT);
    p.galley(
        pos2(r.left() + 29.0, r.center().y - galley.size().y / 2.0),
        galley,
        color::TEXT,
    );
    resp
}

fn frame(p: &egui::Painter, r: Rect, hovered: bool) {
    let fill = if hovered { color::HOVER } else { color::PANEL };
    p.rect_filled(r, 4.0, fill);
    p.rect_stroke(
        r,
        4.0,
        Stroke::new(1.0, color::FIELD_BORDER),
        egui::StrokeKind::Inside,
    );
}
