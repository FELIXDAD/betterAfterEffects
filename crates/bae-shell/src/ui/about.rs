//! Preferences ▸ About, which Help ▸ About BAE… opens as well: what the program is, its
//! version, and where it is on the web ([`bae_platform::links`] has the addresses).

use bae_platform::links;
use bae_ui::a11y::Accessible as _;
use bae_ui::settings::HostPage;
use bae_ui::theme::{self, color};
use bae_ui::{dialog, widgets};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, pos2, vec2};

use crate::i18n::tr;

/// The page's id in Preferences.
pub const PAGE: &str = "about";
/// What the shell runs: they need to know the graphics card and BAE's folders.
pub const REPORT: &str = "about.report";
pub const LOGS: &str = "about.logs";

/// The picture of the QQ group, a code to scan: as QQ makes it, in fewer colours. It says
/// [`links::JOIN_QQ_GROUP`].
const GROUP: &[u8] = include_bytes!("../../../../assets/about/qq-group-1.png");
/// Its name where the program does not speak Chinese.
const GROUP_NAME: &str = "BAE Users Group 1 (in Chinese)";
/// How large it is shown, in points: its own pixels where a point has two.
const GROUP_SIZE: f32 = 180.0;
const ICON_SIZE: f32 = 76.0;
const HOW_TO_REPORT: &str = "Opens GitHub with BAE's version, the system and the graphics card filled in. Nothing is sent before you submit it there.";
/// How long "Copied" stays, in seconds.
const COPIED: f64 = 1.5;

pub const ZH: &[(&str, &str)] = &[
    ("Click to copy", "点一下复制"),
    ("Copied", "已复制"),
    ("What's New", "更新了什么"),
    ("Repository", "仓库"),
    ("Open Log Folder", "打开日志文件夹"),
    (
        HOW_TO_REPORT,
        "会打开 GitHub，填好 BAE 版本、系统和显卡，其余的你来写。在那边点提交之前，什么都不会发出去。",
    ),
    ("Video Introduction", "视频介绍"),
    ("On Bilibili, in Chinese:", "B 站："),
    ("QQ Group", "QQ 群"),
    (GROUP_NAME, links::QQ_GROUP_NAME),
    (
        "Scan the code with QQ, or click it.",
        "用 QQ 扫这个码，或者点它。",
    ),
    ("Group number: {number}", "群号：{number}"),
    ("Copy Number", "复制群号"),
    ("Join the QQ Group", "加入 QQ 群"),
];

pub fn page() -> HostPage {
    let mut about = About::default();
    Box::new(move |ui| about.ui(ui))
}

#[derive(Default)]
struct About {
    group: Option<TextureHandle>,
    /// What was copied last, and when.
    copied: Option<(&'static str, f64)>,
}

fn open(address: &str) {
    bae_platform::open(std::path::Path::new(address));
}

/// An address without what every one has.
fn short(address: &str) -> &str {
    let address = address.strip_prefix("https://").unwrap_or(address);
    address.strip_prefix("www.").unwrap_or(address)
}

impl About {
    /// Draws the page; what was pressed that the shell runs.
    fn ui(&mut self, ui: &mut Ui) -> Option<&'static str> {
        let mut pressed = None;
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // (The other programs have none of their own yet.)
            if *bae_platform::product() == bae_platform::BAE {
                icon(ui, ICON_SIZE);
                ui.add_space(12.0);
            }
            ui.vertical(|ui| {
                let large =
                    theme::bold(ui.ctx(), 24.0).unwrap_or_else(|| egui::FontId::proportional(24.0));
                let name = egui::RichText::new(super::program_name());
                ui.label(name.font(large).color(color::TEXT_STRONG));
                let version = super::workspace::about_version();
                ui.horizontal(|ui| {
                    let line = widgets::link(ui, &version);
                    if line.on_hover_text(tr("Click to copy")).clicked() {
                        self.copy(ui, "version", bae_platform::version_line());
                    }
                    self.say_copied(ui, "version");
                });
                ui.label(super::workspace::about());
                ui.label(tr("License: {license}").replace("{license}", "Apache-2.0"));
                // (What there is to download is BAE.)
                if crate::updates_itself() {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        if dialog::button(ui, tr("Check for Updates..."), 0.0).clicked() {
                            pressed = Some(crate::updates::CHECK_NOW);
                        }
                        if dialog::button(ui, tr("What's New"), 0.0).clicked() {
                            open(&links::github_downloads(Some(bae_platform::VERSION)));
                        }
                    });
                    ui.add_space(4.0);
                    super::downloads::links(ui, None);
                }
            });
        });
        ui.add_space(14.0);
        dialog::group(ui, tr("Repository"), |ui| {
            if widgets::link(ui, short(links::REPOSITORY)).clicked() {
                open(links::REPOSITORY);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if dialog::button(ui, tr("Report a Problem..."), 0.0).clicked() {
                    pressed = Some(REPORT);
                }
                if dialog::button(ui, tr("Open Log Folder"), 0.0).clicked() {
                    pressed = Some(LOGS);
                }
            });
            let how = egui::RichText::new(tr(HOW_TO_REPORT)).color(color::TEXT_DIM);
            ui.add(egui::Label::new(how).wrap());
        });
        ui.add_space(8.0);
        dialog::group(ui, tr("Video Introduction"), |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("On Bilibili, in Chinese:"));
                if widgets::link(ui, short(links::VIDEO)).clicked() {
                    open(links::VIDEO);
                }
            });
        });
        ui.add_space(8.0);
        dialog::group(ui, tr("QQ Group"), |ui| {
            ui.horizontal(|ui| {
                self.picture(ui);
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.add_space(24.0);
                    ui.strong(tr(GROUP_NAME));
                    ui.label(tr("Scan the code with QQ, or click it."));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(tr("Group number: {number}").replace("{number}", links::QQ_GROUP));
                        if dialog::button(ui, tr("Copy Number"), 0.0).clicked() {
                            self.copy(ui, "group", links::QQ_GROUP.to_owned());
                        }
                        self.say_copied(ui, "group");
                    });
                    ui.add_space(2.0);
                    if dialog::button(ui, tr("Join the QQ Group"), 0.0).clicked() {
                        open(links::JOIN_QQ_GROUP);
                    }
                });
            });
        });
        pressed
    }

    fn copy(&mut self, ui: &Ui, what: &'static str, text: String) {
        ui.ctx().copy_text(text);
        self.copied = Some((what, ui.input(|i| i.time)));
    }

    fn say_copied(&self, ui: &mut Ui, what: &str) {
        let left = |(_, at): (&str, f64)| at + COPIED - ui.input(|i| i.time);
        if let Some(left) = self.copied.filter(|(w, _)| *w == what).map(left)
            && left > 0.0
        {
            ui.label(egui::RichText::new(tr("Copied")).color(color::TEXT_DIM));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    /// The group's picture; a click opens the group in QQ.
    fn picture(&mut self, ui: &mut Ui) {
        if self.group.is_none() {
            let image = decoded(GROUP);
            let how = egui::TextureOptions::LINEAR;
            self.group = image.map(|i| ui.ctx().load_texture("bae.about.qq-group", i, how));
        }
        let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(GROUP_SIZE), Sense::click());
        // (Whole pixels of the screen: a camera reads the dots better.)
        let ppp = ui.ctx().pixels_per_point();
        let corner = pos2(
            (rect.min.x * ppp).round() / ppp,
            (rect.min.y * ppp).round() / ppp,
        );
        let rect = Rect::from_min_size(corner, rect.size());
        let resp = resp.labeled(egui::WidgetType::Link, tr(GROUP_NAME));
        if let Some(texture) = &self.group {
            let all = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(texture.id(), rect, all, Color32::WHITE);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            open(links::JOIN_QQ_GROUP);
        }
    }
}

fn decoded(file: &[u8]) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    let size = [frame.width as usize, frame.height as usize];
    let pixels = pixels.get(..4 * size[0] * size[1])?;
    Some(egui::ColorImage::from_rgba_unmultiplied(size, pixels))
}

/// BAE's icon (`assets/icons/app/bae.svg`), sharp at any scale.
fn icon(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(side), Sense::hover());
    // The drawing is 824 wide, from 100 on.
    let unit = side / 824.0;
    let at = |x: f32, y: f32| rect.min + vec2(x - 100.0, y - 100.0) * unit;
    let (from, to) = (at(264.8, 709.76), at(759.2, 314.24));
    let (first, second) = (at(577.92, 709.76), at(446.08, 314.24));
    let p = ui.painter();
    p.rect_filled(rect, 185.0 * unit, Color32::from_rgb(0x1b, 0x1f, 0x2e));
    let grey = Color32::from_rgb(0x5c, 0x66, 0x84);
    for (end, handle) in [(from, first), (to, second)] {
        p.line_segment([end, handle], Stroke::new(18.128 * unit, grey));
        p.circle_filled(handle, 24.72 * unit, grey);
    }
    let curve = [from, first, second, to];
    p.add(egui::epaint::CubicBezierShape::from_points_stroke(
        curve,
        false,
        Color32::TRANSPARENT,
        Stroke::new(57.68 * unit, Color32::from_rgb(0xf4, 0xf1, 0xea)),
    ));
    for (middle, fill) in [
        (from, Color32::from_rgb(0xff, 0x8a, 0x3d)),
        (to, Color32::from_rgb(0x2f, 0xd2, 0xb8)),
    ] {
        let r = 70.04 * unit;
        let corners = [vec2(0.0, -r), vec2(r, 0.0), vec2(0.0, r), vec2(-r, 0.0)];
        let corners = corners.map(|d| middle + d).to_vec();
        p.add(egui::Shape::convex_polygon(corners, fill, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_platform::Launch;
    use egui_kittest::kittest::Queryable as _;

    #[test]
    fn every_button_of_the_page_does_what_it_says() {
        #[derive(Default)]
        struct State {
            pressed: Vec<&'static str>,
        }
        let mut page = page();
        let mut h = egui_kittest::Harness::builder()
            .with_size(vec2(600.0, 760.0))
            .build_ui_state(
                move |ui, state: &mut State| state.pressed.extend(page(ui)),
                State::default(),
            );
        h.run();
        let _ = bae_platform::take_launches();
        let click = |h: &mut egui_kittest::Harness<'_, State>, label: &str| {
            h.get_by_label(label).click();
            h.run_steps(3);
        };
        let places = crate::ui::downloads::places(None);
        for (label, address) in [
            (short(links::REPOSITORY), links::REPOSITORY.to_owned()),
            (
                tr("What's New"),
                links::github_downloads(Some(bae_platform::VERSION)),
            ),
            (short(links::VIDEO), links::VIDEO.to_owned()),
            (tr("Join the QQ Group"), links::JOIN_QQ_GROUP.to_owned()),
        ]
        .into_iter()
        .chain(places.into_iter().map(|place| (tr(place.name), place.page)))
        {
            click(&mut h, label);
            assert_eq!(
                bae_platform::take_launches(),
                [Launch::Open(address.into())],
                "{label}"
            );
        }
        for (label, request) in [
            ("Check for Updates...", crate::updates::CHECK_NOW),
            ("Report a Problem...", REPORT),
            ("Open Log Folder", LOGS),
        ] {
            click(&mut h, tr(label));
            assert_eq!(h.state().pressed.last(), Some(&request), "{label}");
        }
        assert!(h.query_by_label(tr("Copied")).is_none());
        click(&mut h, tr("Copy Number"));
        assert!(h.query_by_label(tr("Copied")).is_some());
    }

    /// It is there, with its corners cut and its dots light on dark.
    #[test]
    fn the_picture_is_read() {
        let image = decoded(GROUP).unwrap();
        assert_eq!(image.size, [360, 360]);
        assert_eq!(image.pixels[0].a(), 0);
        let (dark, light) = (image[(180, 20)], image[(62, 25)]);
        assert!(light.g() > 150 && dark.g() < 60, "{dark:?} {light:?}");
        assert!(GROUP.len() < 30_000);
    }
}
