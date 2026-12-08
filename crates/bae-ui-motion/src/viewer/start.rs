//! The Composition panel without a composition, as AE 26 draws it: New
//! Composition and New Composition From Footage as two large buttons, and the
//! Tip of the Day below them (Preferences > Startup & Repair > Show Tip of
//! the Day). Measured from AE 26.2 on macOS; the art is Spectrum's.

use std::sync::OnceLock;

use bae_ui::a11y::Accessible as _;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{PanelContext, tr};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::common;
use crate::session::SharedSession;

/// A button: 215 × 230 pt, the two 65 pt apart.
const TILE: egui::Vec2 = vec2(215.0, 230.0);
const GAP: f32 = 65.0;
/// The panel's bottom bar, which AE keeps without a comp; the buttons centre
/// above it.
const BAR: f32 = 27.0;
/// The Tip of the Day starts this far below the buttons.
const TIP_GAP: f32 = 24.0;
/// The art's gray (both states).
const ART: Color32 = Color32::from_rgb(0x88, 0x8a, 0x8c);

/// Draws the empty Composition panel into the rest of `ui` (its bottom bar's
/// room kept).
pub(super) fn ui(ui: &Ui, cx: &mut PanelContext<'_>, session: &SharedSession) {
    let full = ui.available_rect_before_wrap();
    let body = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - BAR));
    show(ui, body, cx, session);
}

/// The buttons and the tip centred in `body`: AE 26 shows them in the empty
/// Composition, Footage and Layer panels alike.
pub(crate) fn show(ui: &Ui, body: Rect, cx: &mut PanelContext<'_>, session: &SharedSession) {
    let width = TILE.x * 2.0 + GAP;
    let min = pos2(
        (body.center().x - width / 2.0).round(),
        (body.center().y - TILE.y / 2.0).round(),
    );
    let new = Rect::from_min_size(min, TILE);
    let footage = new.translate(vec2(TILE.x + GAP, 0.0));
    if button(
        ui,
        new,
        Art::NewComp,
        "New Composition",
        "Create a new composition",
    )
    .clicked()
    {
        common::new_comp(cx, session, None);
    }
    if button(
        ui,
        footage,
        Art::FromFootage,
        "New Composition\nFrom Footage",
        "Create a new composition from one or more imported footage files",
    )
    .clicked()
    {
        crate::import::new_comp_from_footage(cx, session);
    }
    if crate::prefs::current(cx.resources).bool("startup_repair.show_tip_of_the_day") {
        tip_of_the_day(ui.painter(), min.x, new.bottom(), width);
    }
}

#[derive(Clone, Copy)]
enum Art {
    NewComp,
    FromFootage,
}

/// One of the two buttons: #0e with a #30 edge, #30 with a #4b edge while
/// hovered (the label brightens to #d0).
fn button(ui: &Ui, rect: Rect, art: Art, label: &str, tip: &str) -> egui::Response {
    let label = tr(label);
    let resp = ui
        .interact(rect, ui.id().with(("start-button", label)), Sense::click())
        .on_hover_text(tr(tip))
        .labeled(egui::WidgetType::Button, label);
    let hot = resp.hovered();
    let (fill, edge, ink) = if hot {
        (color::FIELD_BORDER, color::ROW_SELECTED, color::TEXT_STRONG)
    } else {
        (color::FIELD, color::FIELD_BORDER, color::TEXT)
    };
    let p = ui.painter();
    p.rect(
        rect,
        2.0,
        fill,
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    paint_art(p, rect, art, fill);
    // The label: 15 pt (AE's PictButtonFontSize), its first baseline 165.5 pt
    // down, lines 19 pt apart, centred.
    let mut job = LayoutJob {
        halign: Align::Center,
        ..Default::default()
    };
    job.append(
        label,
        0.0,
        TextFormat {
            font_id: theme::font(LABEL_SIZE),
            color: ink,
            line_height: Some(19.0),
            ..Default::default()
        },
    );
    let galley = p.layout_job(job);
    let top = rect.top() + 165.5 - theme::baseline_offset(&galley);
    p.galley(pos2(rect.center().x, top), galley, ink);
    resp
}

/// AE's 15 px Adobe Clean in the UI font (the same width).
const LABEL_SIZE: f32 = 14.7;

/// The frame (a composition) with Spectrum's triangle, square and circle in
/// it; From Footage puts a film strip over its lower left.
fn paint_art(p: &Painter, tile: Rect, art: Art, fill: Color32) {
    let at = |x: f32, y: f32| tile.min + vec2(x, y);
    let line = Stroke::new(1.75, ART);
    match art {
        Art::NewComp => {
            p.rect_stroke(
                Rect::from_min_max(at(48.5, 53.0), at(165.5, 125.5)),
                1.0,
                line,
                egui::StrokeKind::Middle,
            );
            icons::paint(
                p,
                Rect::from_center_size(at(105.5, 89.5), vec2(50.0, 50.0)),
                Icon::Graphic,
                ART,
            );
        }
        Art::FromFootage => {
            p.rect_stroke(
                Rect::from_min_max(at(58.5, 53.0), at(176.5, 125.5)),
                1.0,
                line,
                egui::StrokeKind::Middle,
            );
            icons::paint(
                p,
                Rect::from_center_size(at(115.5, 90.0), vec2(50.0, 50.0)),
                Icon::Graphic,
                ART,
            );
            // The strip hides the frame behind it.
            let strip = Rect::from_center_size(at(58.5, 99.75), vec2(63.0, 63.0));
            p.rect_filled(
                Rect::from_center_size(strip.center(), vec2(47.0, 52.5)),
                0.0,
                fill,
            );
            icons::paint(p, strip, Icon::FilmStrip, ART);
        }
    }
}

/// The bulb (its top 24 pt below the buttons), "Tip of the Day" (baseline
/// 37.5 pt below them) and one tip, wrapped to the buttons' width, its lines
/// 17 pt apart from 20 pt below the title; its author a blank line below it.
fn tip_of_the_day(p: &Painter, left: f32, bottom: f32, width: f32) {
    let Some(text) = tip_text() else {
        return;
    };
    icons::paint(
        p,
        Rect::from_center_size(pos2(left + 11.5, bottom + TIP_GAP + 10.5), vec2(21.0, 21.0)),
        Icon::Tip,
        color::TEXT,
    );
    let title_baseline = bottom + 37.5;
    let left = left + 32.0;
    let font = theme::font(TIP_SIZE);
    let title = p.layout_no_wrap(tr("Tip of the Day").to_owned(), font.clone(), color::TEXT);
    let top = title_baseline - theme::baseline_offset(&title);
    // AE sets the title in bold; the UI font has no bold face here.
    p.galley(pos2(left, top), title.clone(), color::TEXT);
    p.galley(pos2(left + 0.6, top), title, color::TEXT);
    let mut job = LayoutJob::default();
    job.wrap.max_width = width - 32.0;
    job.append(
        &text,
        0.0,
        TextFormat {
            font_id: font,
            color: color::TEXT,
            line_height: Some(17.0),
            ..Default::default()
        },
    );
    let body = p.layout_job(job);
    let top = title_baseline + 20.0 - theme::baseline_offset(&body);
    p.galley(pos2(left, top), body, color::TEXT);
}

/// AE's 14 px Adobe Clean in the UI font (the same width).
const TIP_SIZE: f32 = 13.8;

/// BAE's own tips (never Adobe's), in `assets/tips/tips.toml`.
const TIPS: &str = include_str!("../../../../assets/tips/tips.toml");

#[derive(serde::Deserialize)]
struct Tips {
    tips: Vec<Tip>,
}

#[derive(serde::Deserialize)]
struct Tip {
    en: String,
    zh: String,
    author: Option<String>,
}

fn tips() -> Vec<Tip> {
    match toml::from_str::<Tips>(TIPS) {
        Ok(t) => t.tips,
        Err(e) => {
            tracing::warn!("assets/tips/tips.toml: {e}");
            Vec::new()
        }
    }
}

/// One tip per launch, like AE, in the UI language, with its author.
fn tip_text() -> Option<String> {
    static PICK: OnceLock<Option<Tip>> = OnceLock::new();
    let tip = PICK
        .get_or_init(|| {
            let mut tips = tips();
            if tips.is_empty() {
                return None;
            }
            let i = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos() as usize
                % tips.len();
            Some(tips.swap_remove(i))
        })
        .as_ref()?;
    Some(format_tip(
        tip,
        bae_ui::i18n::lang(),
        cfg!(target_os = "macos"),
    ))
}

/// The tip in `lang`, its author a blank line below. The file names keys as
/// on Windows; on macOS Ctrl reads Cmd and Alt reads Option, as AE's
/// shortcuts map there.
fn format_tip(tip: &Tip, lang: bae_ui::i18n::Lang, mac: bool) -> String {
    let text = match lang {
        bae_ui::i18n::Lang::Zh if !tip.zh.trim().is_empty() => &tip.zh,
        _ => &tip.en,
    };
    let mut out = text.trim().to_owned();
    if mac {
        out = replace_word(&replace_word(&out, "Ctrl", "Cmd"), "Alt", "Option");
    }
    if let Some(author) = tip
        .author
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        out.push_str("\n\n— ");
        out.push_str(author);
    }
    out
}

/// Replaces `word` where it stands alone (not inside a longer ASCII word).
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(word) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + word.len()..].chars().next();
        let alone = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
        out.push_str(&rest[..i]);
        out.push_str(if alone(before) && alone(after) {
            with
        } else {
            word
        });
        rest = &rest[i + word.len()..];
    }
    out.push_str(rest);
    out
}

pub(super) const ZH: &[(&str, &str)] = &[
    // AE 26: $$$/AE/OnBoarding/EmptyCompViewControllers/...
    ("New Composition\nFrom Footage", "从素材\n新建合成"),
    ("Create a new composition", "创建新合成"),
    (
        "Create a new composition from one or more imported footage files",
        "从一个或多个导入的素材文件创建新合成",
    ),
    ("Tip of the Day", "每日提示"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The tips file parses, every tip has both languages, and the author
    /// goes a blank line below the text.
    #[test]
    fn every_tip_has_english_and_chinese() {
        let tips = tips();
        assert!(!tips.is_empty());
        for t in &tips {
            assert!(
                !t.en.trim().is_empty() && !t.zh.trim().is_empty(),
                "{}",
                t.en
            );
        }
        let t = Tip {
            en: "Press Ctrl+Alt+K, or Alt-drag (Alternate keys stay).".into(),
            zh: "按 Ctrl+Alt+K。".into(),
            author: Some("BAE".into()),
        };
        let en = bae_ui::i18n::Lang::En;
        assert_eq!(
            format_tip(&t, en, false),
            "Press Ctrl+Alt+K, or Alt-drag (Alternate keys stay).\n\n— BAE"
        );
        assert_eq!(
            format_tip(&t, en, true),
            "Press Cmd+Option+K, or Option-drag (Alternate keys stay).\n\n— BAE"
        );
        assert_eq!(
            format_tip(&t, bae_ui::i18n::Lang::Zh, true),
            "按 Cmd+Option+K。\n\n— BAE"
        );
    }
}
