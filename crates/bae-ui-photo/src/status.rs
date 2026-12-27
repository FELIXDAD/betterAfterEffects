//! Below the canvas (PS-STATUSBAR-001): how close one looks, what is said about the document, and
//! what of it is not to be seen as it is.

use bae_photo::compose::{Lack, Missing};
use bae_photo::query::{self, ColorMode, PhotoInfo};
use bae_ui::i18n::tr;
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, PanelContext, icons};
use bae_ui_panels::view;
use egui::{Align2, Color32, Rect, Sense, Ui, WidgetType, pos2, vec2};

pub const HIGH: f32 = 16.0;
const BAR: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);
const TOLD: Color32 = Color32::from_rgb(0x32, 0x32, 0x32);
const LINE: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
/// How wide the zoom is, and where what is said and the menu's arrow are.
const ZOOM: [f32; 2] = [8.0, 46.0];
const ABOUT: [f32; 2] = [48.0, 218.0];
const ARROW: [f32; 2] = [218.0, 232.0];

/// What can be said (PS-STATUSBAR-002). The others are not there yet.
const DIMENSIONS: &str = "Document Dimensions";
const TOOL: &str = "Current Tool";
const CHOICES: &[&str] = &[
    "Document Sizes",
    "Document Profile",
    DIMENSIONS,
    "GPU Mode",
    "Compositing Mode",
    "Measurement Scale",
    "Scratch Sizes",
    "Efficiency",
    "Timing",
    TOOL,
    "32-bit Exposure",
    "Save Progress",
    "Smart Objects",
    "Layer Count",
];

pub struct Status {
    says: &'static str,
    /// While the zoom is being typed.
    typed: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Status {
            says: DIMENSIONS,
            typed: None,
        }
    }
}

/// What it is about.
pub struct Below<'a> {
    pub info: &'a PhotoInfo,
    /// 1: a pixel of the document is one of the screen.
    pub zoom: f64,
    pub tool: &'a str,
    pub lacks: &'a [Lack],
    pub waits: bool,
}

impl Status {
    /// The zoom, if another one was typed.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        area: Rect,
        below: &Below<'_>,
    ) -> Option<f64> {
        let p = ui.painter().with_clip_rect(area);
        let part = |[from, to]: [f32; 2]| {
            Rect::from_x_y_ranges(area.left() + from..=area.left() + to, area.y_range())
        };
        let about = part(ABOUT);
        p.rect_filled(area, 0.0, BAR);
        p.rect_filled(about, 0.0, TOLD);
        p.hline(area.x_range(), area.top(), (1.0, LINE));
        let says = match self.says {
            TOOL => crate::tools::name_of(below.tool).to_owned(),
            _ => dimensions(below.info),
        };
        let at = pos2(about.left() + 10.0, area.center().y);
        let text = p.with_clip_rect(about.intersect(area));
        text.text(at, Align2::LEFT_CENTER, says, theme::small(), color::TEXT);
        self.choice(ui, part(ARROW));
        self.lacks(ui, cx, area, below);
        self.zoom(ui, part(ZOOM), below.zoom)
    }

    fn zoom(&mut self, ui: &mut Ui, at: Rect, now: f64) -> Option<f64> {
        let shown = format!("{}%", view::percent(now));
        let text = self.typed.get_or_insert(shown.clone());
        let field = egui::TextEdit::singleline(text)
            .font(theme::small())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .vertical_align(egui::Align::Center);
        let field = ui.put(at, field);
        let field = field.labeled(WidgetType::TextEdit, tr("Zoom"));
        if field.has_focus() {
            return None;
        }
        let typed = self.typed.take()?;
        if !field.lost_focus() || typed == shown || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return None;
        }
        let percent: f64 = typed.trim().trim_end_matches('%').trim().parse().ok()?;
        (percent.is_finite() && percent > 0.0).then_some(percent / 100.0)
    }

    fn choice(&mut self, ui: &Ui, at: Rect) {
        let button = ui.interact(at, ui.id().with("about"), Sense::click());
        let button = button.labeled(WidgetType::Button, tr("Show in the status bar"));
        let ink = match button.hovered() {
            true => color::TEXT_STRONG,
            false => color::ICON,
        };
        let icon = Rect::from_center_size(at.center(), vec2(10.0, 10.0));
        icons::paint(ui.painter(), icon, icons::Icon::ChevronRight, ink);
        egui::Popup::menu(&button).show(|ui| {
            for choice in CHOICES {
                let there = [DIMENSIONS, TOOL].contains(choice);
                let title = egui::RichText::new(tr(choice));
                let line = egui::Button::selectable(self.says == *choice, title);
                if ui.add_enabled(there, line).clicked() {
                    self.says = choice;
                }
            }
        });
    }

    /// At the right end, only while there is something: what is in the document and is not drawn.
    fn lacks(&self, ui: &Ui, cx: &PanelContext<'_>, area: Rect, below: &Below<'_>) {
        let mut lines: Vec<String> = Vec::new();
        if below.waits {
            lines.push(tr(WAITS).to_owned());
        }
        for lack in below.lacks {
            let name =
                query::layer(cx.stage, &lack.of).map(|l| crate::names::of_layer(&l).to_owned());
            lines.push(match name {
                Some(name) => format!("{name}: {}", what(lack.what)),
                None => what(lack.what),
            });
        }
        let Some(first) = lines.first() else {
            return;
        };
        let said = match lines.len() {
            1 => first.clone(),
            n => tr("{n} things are not drawn yet").replace("{n}", &n.to_string()),
        };
        let p = ui.painter().with_clip_rect(area);
        let said = p.layout_no_wrap(said, theme::small(), color::TEXT);
        let left = area.right() - said.size().x - 26.0;
        let at = Rect::from_x_y_ranges(
            left.max(area.left() + ARROW[1])..=area.right(),
            area.y_range(),
        );
        let icon = Rect::from_center_size(pos2(at.left() + 9.0, at.center().y), vec2(12.0, 12.0));
        icons::paint(&p, icon, icons::Icon::Alert, color::KEY_OFF);
        let top = at.center().y - said.size().y / 2.0;
        p.with_clip_rect(at)
            .galley(pos2(at.left() + 18.0, top), said, color::TEXT);
        let response = ui.interact(at, ui.id().with("lacks"), Sense::hover());
        let more = lines.len().saturating_sub(SHOWN);
        lines.truncate(SHOWN);
        if more > 0 {
            lines.push(format!("+ {more}"));
        }
        let text = lines.join("\n");
        let response = response.labeled(WidgetType::Label, &text);
        response.on_hover_text(text);
    }
}

/// So many are named at most.
const SHOWN: usize = 20;
const WAITS: &str = "Some pixels are not on this computer yet";

/// “1280 px x 900 px (72 ppi)”.
fn dimensions(info: &PhotoInfo) -> String {
    let [wide, high] = info.size;
    let resolution = (info.resolution * 1000.0).round() / 1000.0;
    let text = tr("{w} px x {h} px ({r} ppi)");
    let text = text.replace("{w}", &wide.to_string());
    let text = text.replace("{h}", &high.to_string());
    text.replace("{r}", &resolution.to_string())
}

fn what(lack: Missing) -> String {
    let text = match lack {
        Missing::Layer(kind) => crate::layers::kind_name(kind),
        Missing::Styles => "Layer Style",
        Missing::SmartFilters => "Smart Filters",
        Missing::MaskFeather => "Mask Feather",
        Missing::VectorMask => "Vector Mask",
        Missing::Knockout => "Knockout",
        Missing::BlendIf => "Blend If",
        Missing::Channels => "Channels",
        Missing::ClippedAlone => "Blend Clipped Layers as Group",
        Missing::FrameEdge => "Outside the frame",
        Missing::ColorMode(ColorMode::Lab) => "Lab colors are put together in RGB",
        Missing::ColorMode(_) => "CMYK colors are put together in RGB",
        Missing::Linear => "32-bit colors are shown without exposure",
    };
    tr(text).to_owned()
}

pub const ZH: &[(&str, &str)] = &[
    ("Zoom", "缩放"),
    ("{w} px x {h} px ({r} ppi)", "{w} 像素 x {h} 像素 ({r} ppi)"),
    ("Show in the status bar", "状态栏显示的内容"),
    ("Document Sizes", "文档大小"),
    ("Document Profile", "文档配置文件"),
    (DIMENSIONS, "文档尺寸"),
    ("GPU Mode", "GPU 模式"),
    ("Compositing Mode", "合成模式"),
    ("Measurement Scale", "测量比例"),
    ("Scratch Sizes", "暂存盘大小"),
    ("Efficiency", "效率"),
    ("Timing", "计时"),
    (TOOL, "当前工具"),
    ("32-bit Exposure", "32 位曝光"),
    ("Save Progress", "存储进度"),
    ("Smart Objects", "智能对象"),
    ("Layer Count", "图层计数"),
    ("{n} things are not drawn yet", "有 {n} 处还画不出来"),
    (WAITS, "有些像素还没到这台电脑上"),
    ("Layer Style", "图层样式"),
    ("Smart Filters", "智能滤镜"),
    ("Mask Feather", "蒙版羽化"),
    ("Vector Mask", "矢量蒙版"),
    ("Knockout", "挖空"),
    ("Blend If", "混合颜色带"),
    ("Channels", "通道"),
    ("Blend Clipped Layers as Group", "将剪贴图层混合成组"),
    ("Outside the frame", "图框以外的部分"),
    ("Lab colors are put together in RGB", "Lab 颜色按 RGB 合成"),
    (
        "CMYK colors are put together in RGB",
        "CMYK 颜色按 RGB 合成",
    ),
    (
        "32-bit colors are shown without exposure",
        "32 位颜色没有按曝光显示",
    ),
];
