//! AE 26's Home screen at startup (Preferences ▸ Startup & Repair ▸ Enable
//! Home Screen), drawn over the window below the title bar until a project or
//! a command takes its place:
//! - left: New Project (the blue button), Open Project, Home; New / Open Team
//!   Project at the bottom (greyed: BAE has no team projects yet);
//! - right: the welcome title, a card with an illustration and New file, and
//!   the recent projects.
//!
//! AE's positions and sizes (measured in AE 26.2 at 1×). The logo is BAE's own
//! and the illustration is made of Spectrum icons; nothing of Adobe's art.

use std::path::PathBuf;

use bae_ui::icons::{self, Icon};
use bae_ui::tr;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2,
    epaint::CubicBezierShape, pos2, vec2,
};

use crate::recent::RecentProject;

/// AE Home's colors.
const BG: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
const BAR: Color32 = Color32::from_rgb(0x32, 0x32, 0x32);
const CARD: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
const ROW_HOVER: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
const DIVIDER: Color32 = Color32::from_rgb(0x3e, 0x3e, 0x3e);
/// Spectrum's call-to-action blue (AE's New project and New file).
const CTA: Color32 = Color32::from_rgb(0x14, 0x73, 0xe6);
const CTA_HOVER: Color32 = Color32::from_rgb(0x0d, 0x66, 0xd0);
const TEXT: Color32 = Color32::from_rgb(0xf0, 0xf0, 0xf0);
const TEXT_DIM: Color32 = Color32::from_rgb(0x8e, 0x8e, 0x8e);
const ART: Color32 = Color32::from_rgb(0xc6, 0xc6, 0xc6);

/// What was chosen on Home.
pub(super) enum Choice {
    NewProject,
    OpenProject,
    Open(PathBuf),
    /// Esc: the empty project behind it.
    Close,
}

/// One project of the Recent list.
#[derive(Clone)]
pub(super) struct Row {
    path: PathBuf,
    name: String,
    opened: u64,
    /// Bytes of a packaged project (`.baez`); `None` for a project folder.
    size: Option<u64>,
    kind: String,
}

/// Show the saved list before probing any volume. Even one unavailable network
/// path must not prevent opening another recent project or using the picker.
pub(super) struct Rows {
    rows: Vec<Row>,
    updates: std::sync::mpsc::Receiver<Vec<Row>>,
}

impl Rows {
    pub fn load(dirs: Option<bae_platform::AppDirs>, ctx: egui::Context) -> Self {
        let (tx, updates) = std::sync::mpsc::channel();
        if let Some(dirs) = dirs {
            let _ = std::thread::Builder::new()
                .name("bae-recent-projects".into())
                .spawn(move || {
                    let mut rows: Vec<Row> = crate::recent::load(&dirs)
                        .into_iter()
                        .map(Row::from)
                        .collect();
                    if rows.is_empty() || tx.send(rows.clone()).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                    rows.retain_mut(|row| match std::fs::metadata(&row.path) {
                        Ok(meta) => {
                            row.size = meta.is_file().then_some(meta.len());
                            true
                        }
                        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
                    });
                    if tx.send(rows).is_ok() {
                        ctx.request_repaint();
                    }
                });
        }
        Self {
            rows: Vec::new(),
            updates,
        }
    }

    pub fn current(&mut self) -> &[Row] {
        for rows in self.updates.try_iter() {
            self.rows = rows;
        }
        &self.rows
    }
}

impl From<RecentProject> for Row {
    fn from(r: RecentProject) -> Self {
        Self {
            name: r
                .path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            size: None,
            kind: r
                .path
                .extension()
                .map_or_else(String::new, |e| e.to_string_lossy().to_uppercase()),
            opened: r.opened,
            path: r.path,
        }
    }
}

/// Draws Home over `area` (the window below its title bar); `now` is the
/// time in seconds since 1970 (for "2 hours ago").
pub(super) fn show(ctx: &egui::Context, area: Rect, recent: &[Row], now: u64) -> Option<Choice> {
    let mut choice = None;
    egui::Area::new(egui::Id::new("bae-home"))
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_size(area.size());
            // Home takes every click: nothing reaches the panels behind it.
            ui.interact(area, ui.id().with("block"), Sense::click_and_drag());
            choice = contents(ui, area, recent, now);
        });
    if choice.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        choice = Some(Choice::Close);
    }
    choice
}

fn contents(ui: &egui::Ui, r: Rect, recent: &[Row], now: u64) -> Option<Choice> {
    let mut choice = None;
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, BG);
    let bar = Rect::from_min_size(r.min, vec2(r.width(), 66.0));
    p.rect_filled(bar, 0.0, BAR);
    logo(
        &p,
        Rect::from_min_size(r.min + vec2(23.0, 14.0), Vec2::splat(38.0)),
    );

    // Left column.
    let x0 = r.left() + 23.0;
    let new = cta(ui, pos2(x0, r.top() + 106.0), tr("New project"));
    if new.clicked() {
        choice = Some(Choice::NewProject);
    }
    if text_button(ui, pos2(x0, r.top() + 148.0), tr("Open project"), true).clicked() {
        choice = Some(Choice::OpenProject);
    }
    p.hline(x0..=x0 + 208.0, r.top() + 195.5, Stroke::new(1.0, DIVIDER));
    let home = r.top() + 234.0;
    p.rect_filled(
        Rect::from_min_size(pos2(x0, home - 11.0), vec2(2.0, 22.0)),
        1.0,
        TEXT,
    );
    icons::paint(
        &p,
        Rect::from_center_size(pos2(x0 + 21.0, home), Vec2::splat(16.0)),
        Icon::Home,
        TEXT,
    );
    bold(
        &p,
        pos2(x0 + 42.0, home),
        Align2::LEFT_CENTER,
        home_label(),
        13.0,
        TEXT,
    );
    // AE's team projects (Creative Cloud): none in BAE yet.
    for (label, from_bottom) in [("New Team Project", 104.0), ("Open Team Project", 62.0)] {
        text_button(ui, pos2(x0, r.bottom() - from_bottom), tr(label), false)
            .on_hover_text(tr("BAE has no team projects yet."));
    }

    // Right: the title, the card, the recent projects.
    let left = r.left() + (r.width() * 0.19).max(260.0);
    let right = r.right() - (r.width() * 0.07).max(40.0);
    let mid = (left + right) / 2.0;
    p.text(
        pos2(mid, r.top() + 156.0),
        Align2::CENTER_CENTER,
        tr("Welcome to BAE"),
        FontId::proportional(28.0),
        TEXT,
    );
    let card = Rect::from_min_max(
        pos2(left, r.top() + 203.0),
        pos2(
            right,
            r.top() + 203.0 + 336.0f32.min((r.height() - 230.0).max(220.0)),
        ),
    );
    p.rect_filled(card, CornerRadius::same(4), CARD);
    let art = (card.top() + card.height() * 0.36).min(card.bottom() - 140.0);
    illustration(&p, pos2(mid, art));
    p.text(
        pos2(mid, card.bottom() - 92.0),
        Align2::CENTER_CENTER,
        tr("Animate your compositions"),
        FontId::proportional(24.0),
        TEXT,
    );
    let label = tr("New file");
    let width = text_width(ui, label, 14.0) + 32.0;
    let at = pos2(mid - width / 2.0, card.bottom() - 58.0);
    if cta(ui, at, label).clicked() {
        choice = Some(Choice::NewProject);
    }
    if let Some(open) = recent_table(
        ui,
        Rect::from_min_max(
            pos2(left, card.bottom() + 28.0),
            pos2(right, r.bottom() - 16.0),
        ),
        recent,
        now,
    ) {
        choice = Some(Choice::Open(open));
    }
    choice
}

fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    // The labels are bold.
    let font = bae_ui::theme::bold(ui.ctx(), size).unwrap_or(FontId::proportional(size));
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, TEXT)
        .size()
        .x
}

/// AE's "Home" (主页). `tr("Home")` is the Media Browser's home folder.
fn home_label() -> &'static str {
    match bae_ui::i18n::lang() {
        bae_ui::i18n::Lang::Zh => "主页",
        _ => "Home",
    }
}

/// A blue pill button (31 pt high) at `at` (its top left).
fn cta(ui: &egui::Ui, at: Pos2, label: &str) -> egui::Response {
    let size = vec2(text_width(ui, label, 14.0) + 33.0, 31.0);
    let rect = Rect::from_min_size(at, size);
    let response = ui.interact(rect, ui.id().with(label), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let fill = if response.hovered() { CTA_HOVER } else { CTA };
    ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
    bold(
        ui.painter(),
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        14.0,
        Color32::WHITE,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A frameless button with its bold text 16 pt in from `at` (AE's Open
/// project); a rounded highlight under the pointer.
fn text_button(ui: &egui::Ui, at: Pos2, label: &str, enabled: bool) -> egui::Response {
    let size = vec2(text_width(ui, label, 14.0) + 32.0, 31.0);
    let rect = Rect::from_min_size(at, size);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, ui.id().with(label), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(16), ROW_HOVER);
    }
    bold(
        ui.painter(),
        pos2(rect.left() + 16.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        14.0,
        if enabled { TEXT } else { TEXT_DIM },
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// AE's bold labels (Adobe Clean Bold): the system UI font's semibold
/// (SF Pro, Segoe UI); without one, the regular font drawn twice, half a
/// point apart.
fn bold(p: &egui::Painter, pos: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
    match bae_ui::theme::bold(p.ctx(), size) {
        Some(font) => {
            p.text(pos, align, text, font, color);
        }
        None => {
            for dx in [0.0, 0.5] {
                p.text(
                    pos + vec2(dx, 0.0),
                    align,
                    text,
                    FontId::proportional(size),
                    color,
                );
            }
        }
    }
}

/// BAE's app icon (assets/icons/app/bae.svg) in `rect`.
fn logo(p: &egui::Painter, rect: Rect) {
    let s = rect.width() / 824.0;
    let at = |x: f32, y: f32| rect.min + vec2((x - 100.0) * s, (y - 100.0) * s);
    p.rect_filled(
        rect,
        CornerRadius::same((185.0 * s) as u8),
        Color32::from_rgb(0x1b, 0x1f, 0x2e),
    );
    let handle = Color32::from_rgb(0x5c, 0x66, 0x84);
    for (a, b) in [
        ((264.8, 709.76), (577.92, 709.76)),
        ((759.2, 314.24), (446.08, 314.24)),
    ] {
        p.line_segment([at(a.0, a.1), at(b.0, b.1)], Stroke::new(18.1 * s, handle));
        p.circle_filled(at(b.0, b.1), 24.7 * s, handle);
    }
    p.add(CubicBezierShape::from_points_stroke(
        [
            at(264.8, 709.76),
            at(577.92, 709.76),
            at(446.08, 314.24),
            at(759.2, 314.24),
        ],
        false,
        Color32::TRANSPARENT,
        Stroke::new(57.7 * s, Color32::from_rgb(0xf4, 0xf1, 0xea)),
    ));
    for ((x, y), color) in [
        ((264.8, 709.76), Color32::from_rgb(0xff, 0x8a, 0x3d)),
        ((759.2, 314.24), Color32::from_rgb(0x2f, 0xd2, 0xb8)),
    ] {
        let c = at(x, y);
        let d = 70.0 * s;
        p.add(Shape::convex_polygon(
            vec![
                c - vec2(0.0, d),
                c + vec2(d, 0.0),
                c + vec2(0.0, d),
                c - vec2(d, 0.0),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

/// The card's picture, AE's motion design line art (about 255 × 95 pt): a
/// pen path, a 3D box, a camera and a screen playing the result, joined by an
/// arrow; Spectrum icons drawn as thin outlines.
fn illustration(p: &egui::Painter, centre: Pos2) {
    let line = Stroke::new(1.2, ART);
    let at = |dx: f32, dy: f32, size: f32| {
        Rect::from_center_size(centre + vec2(dx, dy), Vec2::splat(size))
    };
    icons::outline(p, at(-108.0, 8.0, 64.0), Icon::LinePen, line);
    icons::outline(p, at(-32.0, 0.0, 84.0), Icon::LineBox, line);
    icons::outline(p, at(32.0, 4.0, 32.0), Icon::LineCamera, line);
    icons::outline(p, at(94.0, -12.0, 70.0), Icon::LineMonitor, line);
    icons::outline(p, at(94.0, -18.0, 22.0), Icon::LinePlay, line);
    let a = centre + vec2(30.0, 30.0);
    let b = centre + vec2(98.0, 30.0);
    p.add(CubicBezierShape::from_points_stroke(
        [a, a + vec2(14.0, 18.0), b + vec2(-24.0, 18.0), b],
        false,
        Color32::TRANSPARENT,
        line,
    ));
    p.line_segment([b, b + vec2(-7.0, 2.0)], line);
    p.line_segment([b, b + vec2(-2.0, 7.0)], line);
}

/// The Recent table (AE: Name, Recent, Size, Type); returns the project
/// clicked.
fn recent_table(ui: &egui::Ui, area: Rect, rows: &[Row], now: u64) -> Option<PathBuf> {
    const ROW: f32 = 34.0;
    if rows.is_empty() || area.height() < 3.0 * ROW {
        return None;
    }
    let p = ui.painter().clone();
    p.text(
        area.left_top(),
        Align2::LEFT_TOP,
        tr("Recent"),
        FontId::proportional(16.0),
        TEXT,
    );
    let columns = [0.0, 0.55, 0.75, 0.9].map(|f| area.left() + 12.0 + (area.width() - 12.0) * f);
    let header = area.top() + 38.0;
    for (x, title) in columns.iter().zip(["Name", "Recent", "Size", "Type"]) {
        p.text(
            pos2(*x, header),
            Align2::LEFT_CENTER,
            tr(title),
            FontId::proportional(12.0),
            TEXT_DIM,
        );
    }
    p.hline(area.x_range(), header + 13.5, Stroke::new(1.0, DIVIDER));
    let mut clicked = None;
    let mut y = header + 14.0;
    for row in rows {
        if y + ROW > area.bottom() {
            break;
        }
        let rect = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW));
        let response = ui.interact(rect, ui.id().with(&row.path), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, row.name.as_str())
        });
        if response.hovered() {
            p.rect_filled(rect, CornerRadius::same(4), ROW_HOVER);
        }
        let c = rect.center().y;
        icons::paint(
            &p,
            Rect::from_center_size(pos2(columns[0] + 8.0, c), Vec2::splat(16.0)),
            Icon::Folder,
            TEXT_DIM,
        );
        let cells = [
            (columns[0] + 26.0, row.name.clone()),
            (columns[1], ago(now, row.opened)),
            (columns[2], row.size.map_or_else(|| "—".to_owned(), size)),
            (columns[3], row.kind.clone()),
        ];
        for (x, text) in cells {
            p.text(
                pos2(x, c),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(13.0),
                TEXT,
            );
        }
        if response.clicked() {
            clicked = Some(row.path.clone());
        }
        y += ROW;
    }
    clicked
}

/// "2 hours ago", "Yesterday", or the date for older ones.
fn ago(now: u64, then: u64) -> String {
    let secs = now.saturating_sub(then);
    let n = |text: &str, n: u64| tr(text).replace("{n}", &n.to_string());
    match secs {
        0..60 => tr("Just now").to_owned(),
        60..3600 => n("{n} min ago", secs / 60),
        3600..86_400 => n("{n} hr ago", secs / 3600),
        86_400..172_800 => tr("Yesterday").to_owned(),
        _ if secs < 30 * 86_400 => n("{n} days ago", secs / 86_400),
        _ => date(then),
    }
}

/// `secs` since 1970 as a UTC date, YYYY-MM-DD.
fn date(secs: u64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= 1024.0 * MB {
        format!("{:.1} GB", b / (1024.0 * MB))
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_paths_arrive_before_the_size_and_existence_checks() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = bae_platform::AppDirs::under_root(temp.path());
        let package = temp.path().join("test.baez");
        std::fs::write(&package, b"size").unwrap();
        crate::recent::note(&dirs, &package);
        crate::recent::note(&dirs, &temp.path().join("gone.bae"));
        let rows = Rows::load(Some(dirs), egui::Context::default());
        let deadline = std::time::Duration::from_secs(5);
        let initial = rows.updates.recv_timeout(deadline).unwrap();
        assert_eq!(initial.len(), 2);
        assert!(initial.iter().all(|row| row.size.is_none()));
        let checked = rows.updates.recv_timeout(deadline).unwrap();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].path, package);
        assert_eq!(checked[0].size, Some(4));
    }

    #[test]
    fn dates_and_ages() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_764_633_600), "2025-12-02");
        assert_eq!(ago(100, 100), "Just now");
        assert_eq!(ago(7_200 + 5, 5), "2 hr ago");
        assert_eq!(ago(40 * 86_400, 0), "1970-01-01");
    }
}
