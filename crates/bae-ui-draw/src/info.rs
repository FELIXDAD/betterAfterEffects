//! The Info panel: where the pointer is, how large what is selected is and what it is painted with.
//! The Document Info panel: lines about the document and about what is in it.
// Covers in part: `ai:panel/internal palettes posing as plug-in menus-info`, `ai:menu/internal palettes posing as plug-in menus-info`: no distance and angle while something is dragged, no density under the eyedropper, not compared with Illustrator in a window yet
// Covers in part: `ai:panel/DocInfo1`, `ai:menu/DocInfo1`: document, objects, colors, fonts and pictures; no styles, brushes, repeats, details of fonts and no saving, not compared with Illustrator in a window yet

use std::collections::BTreeSet;

use bae_draw::{look, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::theme::color;
use bae_ui::{Panel, PanelContext, PanelSpawn, TabInfo};
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown, Window};
use egui::{ScrollArea, Ui};

use crate::i18n::tr;
use crate::state::{self, SharedDraw};

pub const INFO: &str = "ai.info";
pub const DOCUMENT_INFO: &str = "ai.document_info";

/// `12.345 pt`, without what is nothing at the end.
fn length(v: f64, unit: Unit) -> String {
    let v = (v * unit.times * 1e4).round() / 1e4;
    format!("{}{}", v + 0.0, unit.sign)
}

/// `R: 255 G: 0 B: 0`, or the inks in percent.
fn paint(stage: &Stage, art: &PrimPath, item: &str) -> Option<String> {
    let view = stage.prim(art)?;
    let of = |what: &str| view.value(&look::attr(item, what));
    let kind = of("kind").and_then(Value::as_str).unwrap_or("none");
    Some(match kind {
        "none" => tr("None").to_owned(),
        "gradient" => tr("Gradient").to_owned(),
        "pattern" => tr("Pattern").to_owned(),
        _ => {
            let all: Vec<(char, f64)> = match (of("ink"), of("color")) {
                (Some(Value::FloatList(ink)), _) if ink.len() == 4 => {
                    "CMYK".chars().zip(ink.iter().map(|v| v * 100.0)).collect()
                }
                (_, Some(Value::Color(c))) => {
                    "RGB".chars().zip(c.iter().map(|v| v * 255.0)).collect()
                }
                _ => return None,
            };
            let one = |(name, v): &(char, f64)| format!("{name}: {}", v.round());
            all.iter().map(one).collect::<Vec<_>>().join("  ")
        }
    })
}

struct Info(SharedDraw);

impl Side for Info {
    fn is(&self, cx: &PanelContext<'_>, control: &Part) -> Is {
        let unit = crate::windows::unit(cx, "length");
        let mut state = self.0.lock();
        let seen = state.seen(cx.stage);
        let text = match control.id {
            "x" | "y" => {
                let k = usize::from(control.id == "y");
                state.pointer.map_or(String::new(), |p| {
                    length([p.x, p.y][k] - seen.zero()[k], unit)
                })
            }
            "w" | "h" => {
                let size = seen.frame().map_or([0.0; 2], |f| {
                    let area = f.to.transform_rect_bbox(f.area);
                    [area.width(), area.height()]
                });
                length(size[usize::from(control.id == "h")], unit)
            }
            "fill" | "stroke" => {
                let mut all = seen.painted().iter();
                let mut all = all
                    .by_ref()
                    .take(1000)
                    .map(|p| paint(cx.stage, p, control.id));
                let first = all.next().flatten();
                match all.all(|p| p == first) {
                    true => first.unwrap_or_default(),
                    false => tr("Mixed").to_owned(),
                }
            }
            "distance" => (state.measured).map_or(String::new(), |m| length(m.far, unit)),
            "angle" => (state.measured).map_or(String::new(), |m| format!("{:.2}°", m.angle)),
            _ => return Is::NotDone,
        };
        Is::Now(Shown::Text(text))
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn unit(&self, cx: &PanelContext<'_>, name: &str) -> Unit {
        crate::windows::unit(cx, name)
    }
}

/// What the Document Info panel can tell.
const KINDS: &[&str] = &[
    "document",
    "objects",
    "spot_colors",
    "patterns",
    "gradients",
    "fonts",
    "linked",
    "embedded",
];

struct Document {
    state: SharedDraw,
    kind: &'static str,
    selection_only: bool,
    lines: Vec<String>,
    of: Option<(u64, &'static str, Vec<PrimPath>)>,
}

/// Everything in `within` that is no layer, groups before what is in them.
fn each(stage: &Stage, within: Vec<PrimPath>, does: &mut dyn FnMut(&PrimPath, &PrimType)) {
    let mut open = within;
    open.reverse();
    while let Some(path) = open.pop() {
        if let Some(kind) = stage.prim(&path).and_then(|v| v.prim_type().cloned()) {
            does(&path, &kind);
        }
        open.extend(query::artwork(stage, &path).into_iter().rev());
    }
}

pub fn told(stage: &Stage, drawing: &PrimPath, within: Vec<PrimPath>, kind: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let name = |path: &PrimPath| crate::layers::name_of(stage, path);
    match kind {
        "document" => {
            let info = query::drawing_info(stage, drawing);
            let units = query::units(stage, drawing);
            let times = 1.0 / bae_ui_panels::view::rulers::points_in(&units);
            let mut put = |title: &str, text: String| out.push(format!("{} {text}", tr(title)));
            if let Some(info) = &info {
                put("Name:", info.name.clone());
                let mode = if info.cmyk { "CMYK Color" } else { "RGB Color" };
                put("Color Mode:", tr(mode).to_owned());
            }
            put("Ruler Units:", units.clone());
            for board in query::artboards(stage, drawing) {
                if let Some(board) = query::artboard_info(stage, &board) {
                    let [w, h] = board.size.map(|v| (v * times * 1e3).round() / 1e3);
                    put(
                        "Artboard Dimensions:",
                        format!("{w} × {h} {units}  ({})", board.name),
                    );
                }
            }
        }
        "objects" => {
            let mut counts = [0usize; 9];
            each(stage, within, &mut |path, kind| {
                let view = stage.prim(path);
                let value = |attr: &str| view.as_ref().and_then(|v| v.value(attr));
                match kind {
                    k if *k == PrimType::ART_PATH => {
                        counts[0] += 1;
                        let outline = view.as_ref().and_then(bae_draw::shape::outline);
                        let contours = outline.map_or(0, |o| {
                            let open = o.contours.iter().any(|c| !c.closed);
                            counts[1] += usize::from(open);
                            counts[2] += o.contours.iter().map(|c| c.anchors.len()).sum::<usize>();
                            o.contours.len()
                        });
                        counts[3] += usize::from(contours > 1);
                    }
                    k if *k == PrimType::ART_GROUP => {
                        let clips = query::artwork(stage, path);
                        let clips = clips.iter().any(|p| {
                            let view = stage.prim(p);
                            view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
                        });
                        counts[if clips { 5 } else { 4 }] += 1;
                    }
                    k if *k == PrimType::ART_TEXT => counts[6] += 1,
                    k if *k == PrimType::ART_IMAGE => counts[7] += 1,
                    _ => {}
                }
                let opacity = value("transform:opacity").and_then(Value::as_f64);
                counts[8] += usize::from(opacity.is_some_and(|v| v < 100.0));
            });
            let titles = [
                "Paths:",
                "Open:",
                "Anchor Points:",
                "Compound Paths:",
                "Groups:",
                "Clipping Groups:",
                "Text Objects:",
                "Images:",
                "Transparent Objects:",
            ];
            let lines = titles.iter().zip(counts);
            out.extend(lines.map(|(title, n)| format!("{} {n}", tr(title))));
        }
        "spot_colors" | "patterns" | "gradients" => {
            let wanted = match kind {
                "patterns" => "pattern",
                "gradients" => "gradient",
                _ => "swatch",
            };
            each(stage, within, &mut |path, _| {
                let Some(view) = stage.prim(path) else { return };
                for item in look::items(&view) {
                    let of = view.value(&look::attr(&item, "kind"));
                    if of.and_then(Value::as_str) != Some(wanted) {
                        continue;
                    }
                    // (Of a color that has a name, that.)
                    let of = ["swatch", "pattern"].iter().find_map(|what| {
                        let of = view.value(&look::attr(&item, what))?.as_prim_ref()?;
                        let of = stage.prim(of)?;
                        let name = of.value("name")?.as_str()?.to_owned();
                        Some(name)
                    });
                    names.insert(of.unwrap_or_else(|| name(path)));
                }
            });
        }
        "fonts" => each(stage, within, &mut |path, _| {
            let view = stage.prim(path);
            let text = view.as_ref().and_then(|v| v.value("text:source"));
            if let Some(Value::TextDocument(text)) = text {
                names.insert(text.style.font.clone());
                names.extend(text.runs.iter().map(|r| r.style.font.clone()));
            }
        }),
        _ => each(stage, within, &mut |path, prim| {
            if *prim != PrimType::ART_IMAGE {
                return;
            }
            let view = stage.prim(path);
            let source = view.as_ref().and_then(|v| v.value("source")?.as_prim_ref());
            let source = source.and_then(|s| stage.prim(s));
            let file = bae_model::asset::attrs::ORIGINAL;
            let file = source.as_ref().and_then(|v| v.value(file)?.as_str());
            let is_linked = file.is_some_and(|f| !f.is_empty());
            if is_linked == (kind == "linked") {
                names.insert(file.map_or_else(|| name(path), str::to_owned));
            }
        }),
    }
    if !names.is_empty() {
        out.extend(names);
    } else if out.is_empty() {
        out.push(tr("NONE").to_owned());
    }
    out
}

impl Document {
    fn look(&mut self, stage: &Stage) {
        let mut state = self.state.lock();
        let selection = state.selection(stage);
        let of = Some((stage.revision(), self.kind, selection.clone()));
        if self.of == of {
            return;
        }
        self.of = of;
        self.lines.clear();
        let Some(drawing) = state.drawing(stage) else {
            return;
        };
        let title = match self.kind {
            "document" => "Document:",
            "objects" => "Objects:",
            "spot_colors" => "Spot Color Objects:",
            "patterns" => "Pattern Objects:",
            "gradients" => "Gradient Objects:",
            "fonts" => "Fonts:",
            "linked" => "Linked Images:",
            _ => "Embedded Images:",
        };
        self.lines.push(tr(title).to_owned());
        self.lines.push(String::new());
        let within = match self.selection_only && !selection.is_empty() {
            true => selection,
            false => query::layers(stage, &drawing),
        };
        self.lines.extend(told(stage, &drawing, within, self.kind));
    }
}

impl Side for Document {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match control.id {
            "selection_only" => Is::Now(Shown::On(self.selection_only)),
            id if KINDS.contains(&id) => Is::Now(Shown::On(self.kind == id)),
            _ => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, _: &mut PanelContext<'_>, control: &Part) {
        if control.id == "selection_only" {
            self.selection_only = !self.selection_only;
            self.of = None;
        } else if let Some(kind) = KINDS.iter().find(|k| **k == control.id) {
            self.kind = kind;
        }
    }

    fn own(&mut self, ui: &mut Ui, _: &mut PanelContext<'_>, part: &Part) -> bool {
        if part.id != "list" {
            return false;
        }
        let area = ScrollArea::both().auto_shrink(false);
        area.show_rows(ui, 14.0, self.lines.len(), |ui, rows| {
            for line in &self.lines[rows] {
                ui.colored_label(color::TEXT, line);
            }
        });
        true
    }
}

/// Either of them.
pub struct InfoPanel {
    window: &'static Window,
    info: Info,
    document: Document,
}

impl InfoPanel {
    pub fn new(spawn: &PanelSpawn<'_>, window: &'static Window) -> Self {
        let state = state::of(spawn.resources);
        InfoPanel {
            window,
            info: Info(state.clone()),
            document: Document {
                state,
                kind: "document",
                selection_only: true,
                lines: Vec::new(),
                of: None,
            },
        }
    }

    fn side(&mut self, stage: &Stage) -> &mut dyn Side {
        if self.window.id == INFO {
            return &mut self.info;
        }
        self.document.look(stage);
        &mut self.document
    }
}

impl Panel for InfoPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(self.window.title.get())
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let window = self.window;
        table::show(ui, cx, window, self.side(cx.stage));
    }

    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let window = self.window;
        table::menu(ui, cx, window, self.side(cx.stage));
    }
}

pub const ZH: &[(&str, &str)] = &[
    ("Name:", "名称："),
    ("Color Mode:", "颜色模式："),
    ("RGB Color", "RGB 颜色"),
    ("CMYK Color", "CMYK 颜色"),
    ("Ruler Units:", "标尺单位："),
    ("Artboard Dimensions:", "画板尺寸："),
    ("Paths:", "路径："),
    ("Open:", "开放："),
    ("Anchor Points:", "锚点："),
    ("Compound Paths:", "复合路径："),
    ("Groups:", "编组："),
    ("Clipping Groups:", "剪切组："),
    ("Text Objects:", "文字对象："),
    ("Images:", "图像："),
    ("Transparent Objects:", "透明对象："),
    ("NONE", "无"),
    ("Document:", "文档："),
    ("Objects:", "对象："),
    ("Spot Color Objects:", "专色对象："),
    ("Pattern Objects:", "图案对象："),
    ("Gradient Objects:", "渐变对象："),
    ("Fonts:", "字体："),
    ("Linked Images:", "链接的图像："),
    ("Embedded Images:", "嵌入的图像："),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn the_document_tells_what_is_in_it() {
        let fill = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.5, 0.0, 1.0])),
        ];
        let desk = Desk::new(vec![
            rectangle([10.0, 20.0, 40.0, 30.0], &fill),
            rectangle(
                [0.0, 0.0, 9.0, 9.0],
                &[("fill:kind", Value::Enum("gradient".into()))],
            ),
        ]);
        let one = desk.objects[0].clone();
        let state = desk.state.clone();
        let mut document = Document {
            state: state.clone(),
            kind: "objects",
            selection_only: true,
            lines: Vec::new(),
            of: None,
        };
        document.look(&desk.stage);
        let line = |document: &Document, title: &str| {
            let title = format!("{} ", tr(title));
            let mut all = document.lines.iter();
            all.find_map(|l| l.strip_prefix(&title).map(str::to_owned))
        };
        assert_eq!(line(&document, "Paths:").as_deref(), Some("2"));
        assert_eq!(line(&document, "Anchor Points:").as_deref(), Some("8"));
        // Of what is selected alone.
        state.lock().select(vec![one.clone()]);
        document.look(&desk.stage);
        assert_eq!(line(&document, "Paths:").as_deref(), Some("1"));
        document.kind = "gradients";
        document.look(&desk.stage);
        assert_eq!(document.lines.last().map(String::as_str), Some(tr("NONE")));
        document.kind = "document";
        document.look(&desk.stage);
        assert!(document.lines.iter().any(|l| l.contains("1920 × 1080 pt")));
        assert_eq!(
            paint(&desk.stage, &one, "fill").as_deref(),
            Some("R: 255  G: 128  B: 0")
        );
        assert_eq!(
            paint(&desk.stage, &one, "stroke").as_deref(),
            Some(tr("None"))
        );
    }
}
