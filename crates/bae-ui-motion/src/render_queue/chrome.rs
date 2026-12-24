//! The Render Queue's chrome as AE 26 draws it (measured with Accessibility
//! Color Contrast off): the Current Render bar with the Render button, the
//! column header with its separator ticks, twirls, the template arrows' boxes
//! and the batch footer.

use super::*;
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use egui::{Color32, Rect, Sense, Stroke, Vec2, pos2, vec2};

/// Height of a queue row (item, Render Settings, Output Module); rows are
/// separated by a 1 pt [`LINE`].
pub(super) const ROW_H: f32 = 19.0;
/// Column header height.
pub(super) const HEADER_H: f32 = 18.0;
const BAR_H: f32 = 42.0;
/// Height of the batch footer.
pub(super) const FOOTER_H: f32 = 24.0;
/// The Current Render bar and its progress track.
const BAR_BG: Color32 = Color32::from_rgb(0x17, 0x17, 0x17);
const TRACK: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
/// Background of a render item's row.
pub(super) const ITEM_ROW: Color32 = Color32::from_rgb(0x4b, 0x4b, 0x4b);
/// Around an item's label color.
pub(super) const SWATCH_BORDER: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
/// Border of the + and − buttons.
const BOX_BORDER: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
/// Size of the bar's and the footer's text.
const BAR_FONT: f32 = 14.0;
/// Rule between rows.
pub(super) const LINE: Color32 = color::SEPARATOR;
/// Tick before each column title.
const TICK: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
/// Idle text of the Current Render bar.
const IDLE: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);

/// What the Current Render bar shows.
#[derive(Default)]
pub(super) struct Progress {
    /// The queue is rendering (Stop instead of Render).
    pub running: bool,
    /// Rendering item: frames done and total, seconds since it started.
    pub current: Option<(usize, usize, f64)>,
    /// Queued items left to render (Render is enabled with one or more).
    pub queued: usize,
}

/// The bold UI font AE writes the queue's titles in.
pub(super) fn bold(ctx: &egui::Context, size: f32) -> egui::FontId {
    theme::bold(ctx, size).unwrap_or_else(|| theme::font(size))
}

/// A twirl's or dropdown's arrow around `c`, as thick as AE's.
fn arrow(p: &egui::Painter, c: egui::Pos2, down: bool, ink: Color32) {
    let line = if down {
        [vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)]
    } else {
        [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
    };
    let points = line.map(|d| c + d).to_vec();
    p.add(egui::Shape::line(points, Stroke::new(1.8, ink)));
}

pub(super) enum BarAction {
    Render,
    Stop,
}

/// AE's Current Render bar: twirl, progress track, percent, frame count, Info,
/// Elapsed and Remaining, and the Render button (Stop while rendering) right of
/// it. `details`: the twirl / Info state.
pub(super) fn current_render(
    ui: &mut egui::Ui,
    p: &Progress,
    details: &mut bool,
) -> Option<BarAction> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, BAR_H), Sense::hover());
    // Render at the right (dimmed while rendering), Stop left of it while
    // rendering. Interacted first: Tab reaches Render before the bar.
    let button = |n: f32| {
        Rect::from_min_size(
            pos2(rect.right() - 84.0 * n, rect.center().y - 13.0),
            vec2(80.0, 26.0),
        )
    };
    let mut buttons = vec![(
        button(1.0),
        "Render",
        BarAction::Render,
        !p.running && p.queued > 0,
    )];
    if p.running {
        buttons.push((button(2.0), "Stop", BarAction::Stop, true));
    }
    let band = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 1.0),
        pos2(buttons.last().unwrap().0.left() - 15.0, rect.bottom() - 1.0),
    );
    let mut chosen = None;
    let pressed: Vec<_> = buttons
        .into_iter()
        .map(|(r, text, action, enabled)| {
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(r, ui.id().with(("rq-bar", text)), sense);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tr(text))
            });
            if resp.clicked() {
                chosen = Some(action);
            }
            (r, text, enabled, resp.hovered())
        })
        .collect();
    let painter = ui.painter().clone();
    painter.rect_filled(band, 4.0, BAR_BG);
    let ink = if p.current.is_some() {
        color::TEXT
    } else {
        IDLE
    };
    let mid = band.center().y;
    let font = theme::font(BAR_FONT);

    let twirl = Rect::from_min_size(pos2(band.left() + 4.0, mid - 8.0), vec2(14.0, 16.0));
    let r = ui
        .interact(twirl, ui.id().with("rq-current-twirl"), Sense::click())
        .labeled_toggle(
            egui::WidgetType::CollapsingHeader,
            tr("Current Render"),
            *details,
        );
    if r.clicked() {
        *details = !*details;
    }
    arrow(&painter, twirl.center(), *details, ink);
    let title = painter.text(
        pos2(twirl.right() + 4.0, mid),
        egui::Align2::LEFT_CENTER,
        tr("Current Render"),
        font.clone(),
        ink,
    );

    // Right to left: Remaining, Elapsed, Info, frame count, percent; the track
    // takes the rest and the times go first when the panel is narrow.
    let (fraction, counts, elapsed, remaining) = match p.current {
        Some((done, total, secs)) => {
            let fraction = if total == 0 {
                0.0
            } else {
                done as f32 / total as f32
            };
            let remaining = (done > 0).then(|| secs * (total - done) as f64 / done as f64);
            (
                fraction,
                tr("({done} of {total})")
                    .replace("{done}", &done.to_string())
                    .replace("{total}", &total.to_string()),
                clock(Some(secs)),
                clock(remaining),
            )
        }
        None => (0.0, tr("(-- of --)").to_owned(), clock(None), clock(None)),
    };
    // AE keeps every text in a slot of its own, so the bar stands still while
    // the numbers change.
    let write = |x: f32, text: &str| {
        let at = pos2(x, mid);
        painter.text(at, egui::Align2::LEFT_CENTER, text, font.clone(), ink)
    };
    let mut x = band.right();
    if band.width() > 940.0 {
        for (label, text) in [("Remaining:", &remaining), ("Elapsed:", &elapsed)] {
            write(x - 103.0, text);
            write(x - 206.0, tr(label));
            x -= 223.0;
        }
        x -= 15.0;
    } else {
        x -= 12.0;
    }
    let bold = bold(ui.ctx(), theme::metrics::FONT_SIZE);
    let caption = painter.layout_no_wrap(tr("Info").to_owned(), bold.clone(), color::TEXT);
    let width = (caption.size().x + 45.0).round();
    let info = Rect::from_min_size(pos2(x - width, mid - 13.0), vec2(width, 26.0));
    let r = ui
        .interact(info, ui.id().with("rq-info"), Sense::click())
        .labeled_toggle(egui::WidgetType::Button, tr("Info"), *details);
    if r.clicked() {
        *details = !*details;
    }
    let info_ink = pill(&painter, info, p.current.is_some(), r.hovered());
    let dot = pos2(info.left() + 18.0, mid);
    painter.circle_stroke(dot, 6.5, Stroke::new(1.2, info_ink));
    painter.text(
        dot,
        egui::Align2::CENTER_CENTER,
        "i",
        theme::small(),
        info_ink,
    );
    let at = pos2(info.left() + 33.0, mid - caption.size().y / 2.0);
    painter.galley_with_override_text_color(at, caption, info_ink);
    let measure = |text: &str| {
        let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), ink);
        galley.size().x
    };
    x = info.left() - 15.0 - measure(&counts).max(102.0);
    write(x, &counts);
    x -= 15.0 + 35.0;
    write(x, &format!("{}%", (fraction * 100.0).round() as i32));
    let track = Rect::from_min_max(
        pos2(title.right() + 15.0, mid - 9.0),
        pos2(x - 15.0, mid + 9.0),
    );
    if track.width() > 20.0 {
        painter.rect_filled(track, 9.0, TRACK);
        if fraction > 0.0 {
            let done = Rect::from_min_size(
                track.min,
                vec2(track.width() * fraction.min(1.0), track.height()),
            );
            painter.rect_filled(done, 9.0, color::ACCENT);
        }
    }

    for (r, text, enabled, hovered) in pressed {
        let ink = pill(&painter, r, enabled, hovered);
        let center = egui::Align2::CENTER_CENTER;
        painter.text(r.center(), center, tr(text), bold.clone(), ink);
    }
    chosen
}

/// The frame of one of the bar's buttons; returns the color of its text.
fn pill(p: &egui::Painter, rect: Rect, enabled: bool, hovered: bool) -> Color32 {
    let radius = rect.height() / 2.0;
    let (border, ink) = match (enabled, hovered) {
        (false, _) => {
            p.rect_filled(rect, radius, BOX_BORDER);
            (IDLE, IDLE)
        }
        (true, true) => (color::TEXT, color::TEXT_STRONG),
        (true, false) => (IDLE, color::TEXT),
    };
    let line = Stroke::new(2.0, border);
    p.rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
    ink
}

/// `--:--:--` or h:mm:ss.
fn clock(seconds: Option<f64>) -> String {
    match seconds {
        Some(s) => {
            let s = s.max(0.0).round() as u64;
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        }
        None => "--:--:--".to_owned(),
    }
}

/// AE's column header: a 1 pt rule above and below, a tick before each title
/// (the Label column shows the tag icon). `menu` attaches the column menu.
pub(super) fn header(
    ui: &mut egui::Ui,
    columns: &[&Column],
    mut menu: impl FnMut(&egui::Response, &Column),
) {
    let width: f32 = columns
        .iter()
        .map(|c| c.width)
        .sum::<f32>()
        .max(ui.available_width());
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEADER_H + 2.0), Sense::hover());
    let p = ui.painter().clone();
    p.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, LINE));
    p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, LINE));
    let mut x = rect.left();
    for col in columns {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(col.width, HEADER_H));
        p.rect_filled(
            Rect::from_center_size(pos2(x + 2.5, cell.center().y), vec2(3.0, 10.0)),
            0.0,
            TICK,
        );
        let resp = ui
            .interact(cell, ui.id().with(("rq-col", col.title)), Sense::click())
            .labeled(egui::WidgetType::Label, tr(col.title));
        if col.title == "Label" {
            icons::paint(
                &p,
                Rect::from_center_size(pos2(x + 13.0, cell.center().y), Vec2::splat(12.0)),
                Icon::Tag,
                color::ICON,
            );
        } else {
            p.text(
                pos2(x + 7.0, cell.center().y),
                egui::Align2::LEFT_CENTER,
                tr(col.title),
                theme::body(),
                color::TEXT,
            );
        }
        menu(&resp, col);
        x += col.width;
    }
}

/// A queue twirl named after its row ("Render Item 1 “Comp 1” · Render Settings").
pub(super) fn twirl(ui: &mut egui::Ui, open: &mut bool, name: &str) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(14.0, ROW_H), Sense::click());
    if resp.clicked() {
        *open = !*open;
        resp.mark_changed();
    }
    let resp = resp.labeled_toggle(egui::WidgetType::CollapsingHeader, name, *open);
    let c = if resp.hovered() {
        color::TEXT_STRONG
    } else {
        color::ICON
    };
    arrow(ui.painter(), rect.center(), *open, c);
    resp
}

/// AE's template arrow: a small dark box with a chevron.
pub(super) fn chevron_box(ui: &mut egui::Ui, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, ROW_H), Sense::click());
    let resp = resp.labeled(egui::WidgetType::Button, name);
    let ink = bae_ui::widgets::field_frame(ui.painter(), rect, resp.hovered(), ui.is_enabled());
    arrow(ui.painter(), rect.center(), true, ink);
    resp
}

/// One of the joined + and − buttons before Output To.
pub(super) fn step_box(ui: &mut egui::Ui, plus: bool, enabled: bool) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), sense);
    let p = ui.painter();
    if enabled {
        let hovered = resp.hovered();
        let fill = if hovered {
            color::FIELD_HOVER
        } else {
            color::FIELD
        };
        p.rect_filled(rect, 0.0, fill);
    }
    let line = Stroke::new(1.0, BOX_BORDER);
    p.rect_stroke(rect, 0.0, line, egui::StrokeKind::Inside);
    let ink = match (enabled, resp.hovered()) {
        (false, _) => IDLE,
        (true, true) => color::TEXT_STRONG,
        (true, false) => color::TEXT,
    };
    let bar = |size| Rect::from_center_size(rect.center(), size);
    p.rect_filled(bar(vec2(10.0, 2.0)), 0.0, ink);
    if plus {
        p.rect_filled(bar(vec2(2.0, 10.0)), 0.0, ink);
    }
    resp
}

/// The rule under a queue row.
pub(super) fn rule(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, LINE);
}

/// What the footer says of the memory: how much of the computer's BAE has. On a Mac that is
/// its footprint, as Activity Monitor shows it: with what it has on the GPU, which is the same
/// memory, and which `resident_bytes` leaves out.
pub(super) fn ram() -> Option<String> {
    let used = if cfg!(target_os = "macos") {
        bae_platform::process::memory_of_pid(std::process::id())
    } else {
        bae_platform::memory::resident_bytes()
    };
    let total = bae_platform::memory::total_bytes()?;
    Some(ram_text(used?, total))
}

fn ram_text(used: u64, total: u64) -> String {
    let percent = used as f64 / total.max(1) as f64 * 100.0;
    let gigabytes = total as f64 / (1u64 << 30) as f64;
    tr("{used}% used of {total} GB")
        .replace("{used}", &format!("{percent:.0}"))
        .replace("{total}", &format!("{gigabytes:.1}"))
}

/// Between a label of the footer and its value, and after that.
const FOOTER_GAP: f32 = 4.0;

/// AE's batch footer: Message, RAM, Renders Started, Total Time Elapsed, bold, each
/// followed by the same room for its value. In a panel too narrow for that a value has
/// less, and ends in "…". Returns where each label and its value are, if there is room.
pub(super) fn footer(
    ui: &mut egui::Ui,
    message: &str,
    ram: Option<&str>,
    started: Option<&str>,
    total: Option<f64>,
) -> [Option<[Rect; 2]>; 4] {
    let total = total.map(|s| clock(Some(s))).unwrap_or_default();
    let font = bold(ui.ctx(), BAR_FONT);
    let fields = [
        (tr("Message:"), message),
        ("RAM:", ram.unwrap_or("")),
        (tr("Renders Started:"), started.unwrap_or("")),
        (tr("Total Time Elapsed:"), total.as_str()),
    ];
    ui.horizontal(|ui| {
        ui.set_min_height(FOOTER_H);
        ui.spacing_mut().item_spacing.x = FOOTER_GAP;
        let value_font = egui::TextStyle::Body.resolve(ui.style());
        let width = |text: &str, font: &egui::FontId| {
            let text = text.to_owned();
            let galley = ui.painter().layout_no_wrap(text, font.clone(), color::TEXT);
            galley.size().x.ceil()
        };
        let needs = fields.map(|(label, value)| [width(label, &font), width(value, &value_font)]);
        let rooms = footer_rooms(ui.available_width(), needs);
        std::array::from_fn(|i| {
            let (label, value) = fields[i];
            let room = rooms[i]?;
            let label = egui::RichText::new(label).font(font.clone());
            let label = ui.add(egui::Label::new(label).extend()).rect;
            let left_to_right = egui::Layout::left_to_right(egui::Align::Center);
            let value = ui.allocate_ui_with_layout(vec2(room, FOOTER_H), left_to_right, |ui| {
                ui.set_min_width(room);
                ui.add(egui::Label::new(value).truncate()).rect
            });
            Some([label, value.inner])
        })
    })
    .inner
}

/// The room each value of the footer has in a panel `available` wide, for labels and values
/// that need so much ([label, value]); none for a field that is left out.
fn footer_rooms(available: f32, needs: [[f32; 2]; 4]) -> [Option<f32>; 4] {
    // Room for a digit or two and "…".
    const LEAST: f32 = 24.0;
    // Of a panel narrower than its labels: first the memory goes, then when it began.
    const LAST_TO_GO: [usize; 4] = [3, 0, 2, 1];
    for shown in (1..=4).rev() {
        let shown = &LAST_TO_GO[..shown];
        let labels: f32 = shown.iter().map(|&i| needs[i][0] + 2.0 * FOOTER_GAP).sum();
        let space = available - labels;
        let least = |i: usize| (needs[i][1] + FOOTER_GAP).min(LEAST);
        if space < shown.iter().map(|&i| least(i)).sum() {
            continue;
        }
        // The fifth part is AE's checkbox at the right end.
        let even = (space / 5.0).clamp(2.0 * FOOTER_GAP, 309.0);
        let wants = |i: usize| (needs[i][1] + FOOTER_GAP).max(even);
        let all: f32 = shown.iter().map(|&i| wants(i)).sum();
        // What is missing, those with the most room give.
        let most = if all <= space {
            f32::INFINITY
        } else {
            let mut sorted: Vec<f32> = shown.iter().map(|&i| wants(i)).collect();
            sorted.sort_by(f32::total_cmp);
            let (mut left, mut n) = (space, sorted.len());
            for want in sorted {
                if want * n as f32 > left {
                    break;
                }
                left -= want;
                n -= 1;
            }
            left / n.max(1) as f32
        };
        let mut rooms = [None; 4];
        for &i in shown {
            rooms[i] = Some(wants(i).min(most).floor());
        }
        return rooms;
    }
    [None; 4]
}

/// AE's dropdown field in a queue row (Log): dark well, thin border, the value
/// and a chevron; `menu` fills the popup.
pub(super) fn field_menu(
    ui: &mut egui::Ui,
    width: f32,
    value: &str,
    name: &str,
    menu: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let resp = resp.labeled_value(egui::WidgetType::ComboBox, name, value);
    let p = ui.painter();
    let ink = bae_ui::widgets::field_frame(p, rect, resp.hovered(), ui.is_enabled());
    p.text(
        pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        value,
        theme::body(),
        ink,
    );
    arrow(p, pos2(rect.right() - 13.0, rect.center().y), true, ink);
    egui::Popup::menu(&resp).width(width).show(menu);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_says_how_much_of_the_memory_is_used() {
        assert_eq!(ram_text(5 << 30, 16 << 30), "31% used of 16.0 GB");
        assert_eq!(ram_text(0, 34_208_743_424), "0% used of 31.9 GB");
        let now = ram().unwrap();
        assert!(
            now.ends_with(" GB") && !now.starts_with("0% used of 0"),
            "{now}"
        );
    }

    /// However narrow the panel is, no label or value lies over another or outside, and
    /// what is written there first is whole again in a wide one.
    #[test]
    fn nothing_in_the_footer_lies_over_another() {
        let ctx = bae_ui::testing::ctx_with_fonts();
        let long = "Rendering 12 of 240, a message as long as a sentence";
        for (message, ram, started) in [
            (
                "Rendering",
                "已使用 16.0 GB 的 100%",
                "2026/12/24, 18:28:50",
            ),
            (long, "100% used of 128.0 GB", "12/24/2026, 10:28:50 PM"),
            ("", "", ""),
        ] {
            for width in (40..=1600).step_by(20) {
                let width = width as f32;
                let size = vec2(width, 40.0);
                let mut found = [None; 4];
                // (Twice: the fonts are there from the second frame on.)
                for _ in 0..2 {
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    };
                    let mut out = ctx.run_ui(raw, |ui| {
                        let total = Some(3_725.0);
                        found = footer(ui, message, Some(ram), Some(started), total);
                    });
                    out.textures_delta.clear();
                }
                let shown: Vec<Rect> = found.iter().flatten().flatten().copied().collect();
                assert!(width < 200.0 || !shown.is_empty(), "nothing at {width}");
                let mut end = 0.0;
                for rect in &shown {
                    assert!(rect.left() >= end - 0.01, "{width}: {shown:?}");
                    end = rect.right().max(end);
                }
                assert!(end <= width + 0.01, "{width}: {shown:?}");
                assert!(width < 1500.0 || shown.len() == 8, "{width}: {shown:?}");
            }
        }
    }

    #[test]
    fn a_narrow_footer_keeps_the_message_and_the_time() {
        let needs = [[50.0, 60.0], [30.0, 120.0], [100.0, 130.0], [120.0, 40.0]];
        let shown = |available: f32| footer_rooms(available, needs).map(|r| r.is_some());
        assert_eq!(shown(1600.0), [true; 4]);
        assert_eq!(shown(420.0), [true, false, true, true]);
        assert_eq!(shown(250.0), [true, false, false, true]);
        assert_eq!(shown(160.0), [false, false, false, true]);
        assert_eq!(shown(60.0), [false; 4]);
        // Wide enough: AE's even spread, a value never less than it needs.
        let wide = footer_rooms(1600.0, needs).map(Option::unwrap);
        assert!(wide.iter().all(|&r| (r - wide[0]).abs() < 1.0), "{wide:?}");
        // Less: the long ones give, the short one stays whole.
        let some = footer_rooms(560.0, needs).map(Option::unwrap);
        assert!(some[3] >= 44.0 && some[2] < 134.0, "{some:?}");
    }
}
