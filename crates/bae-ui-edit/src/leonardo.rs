//! The color page controls the effects on the selected timeline clip. The program
//! monitor, scopes and timeline all see the same clip time and uncommitted scrub.
mod graph;
mod pool;
pub(crate) mod primaries;
mod still;
use crate::{EditSession, SharedEdit, pictures::Pictures};
use bae_app::AppBuilder;
use bae_edit::query::{Clip, TrackKind};
use bae_model::effect::grade as routing;
use bae_model::{PrimPath, Stage, Time, Value, effect::param_attr};
use bae_ui::suite::leonardo as skin;
use bae_ui::{Panel, PanelContext, PanelKind, tr};
use bae_ui_panels::values::Scrub;
use egui::{Align2, Color32 as C};
use egui::{Color32, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;

const LUMETRI: &str = "ADBE Lumetri";
const CYAN: Color32 = Color32::from_rgb(99, 191, 241);
const LINE: Stroke = Stroke {
    width: 1.,
    color: Color32::from_gray(77),
};
const UV: Rect = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));

#[derive(Clone, Copy)]
enum Kind {
    Nodes,
    Clips,
    Wheels,
    Curves,
    Stills,
}

pub fn register(app: &mut AppBuilder) {
    primaries::register();
    crate::controls::inspector::register();
    app.register(
        "grade.pool",
        PanelKind::new("Media pool", |_| Box::<pool::Pool>::default()).edits_project(),
    )
    .expect("unique media pool");
    bae_ui::i18n::register(&[
        ("Master bin", "主媒体夹"),
        ("Media bins", "媒体夹"),
        ("Add node", "添加节点"),
        ("Add parallel node", "添加并行节点"),
        ("Add layer node", "添加图层节点"),
        ("Remove mixer and branches", "删除混合器和分支"),
        ("Parallel mixer", "并行混合器"),
        ("Layer mixer", "图层混合器"),
        ("Color burn", "颜色加深"),
        ("Color dodge", "颜色减淡"),
        ("Node window", "节点窗口"),
        ("Add Lumetri", "添加 Lumetri"),
        ("Choose a clip", "请选择片段"),
        ("No color node", "还没有调色节点"),
        ("Grab still", "抓取静帧"),
        ("Master", "主曲线"),
        ("Exposure", "曝光度"),
        ("Contrast", "对比度"),
        ("Saturation", "饱和度"),
        ("Shadows", "阴影"),
        ("Midtones", "中间调"),
        ("Highlights", "高光"),
        ("Move earlier", "向前移动"),
        ("Move later", "向后移动"),
        ("Bypass", "旁路"),
        ("Enable node", "启用节点"),
        ("Remove node", "删除节点"),
        ("Reset node grade", "重置节点调色"),
        ("Reset node", "重置节点"),
        ("Reset all", "全部重置"),
        ("Reset grade", "重置调色"),
        ("Grab a still first", "请先抓取静帧"),
        ("No program frame available", "还没有可用的检视器画面"),
        ("Full screen viewer", "全屏检视器"),
        ("Grade", "调色"),
        ("Stills album", "静帧"),
        ("Albums", "相册"),
        ("Split screen", "分屏"),
        ("Compare frames", "划像"),
        ("Viewer guides", "检视器参考线"),
        ("Previous clip", "上一个片段"),
        ("Next clip", "下一个片段"),
        ("Play reverse", "倒放"),
        ("Loop playback", "循环"),
        ("Color match", "色彩匹配"),
        ("HDR grade", "HDR调色"),
        ("RGB Mixer", "RGB混合器"),
        ("Motion Effects", "运动特效"),
        ("Color slicer", "色彩切片器"),
        ("Color warper", "色彩扭曲器"),
        ("Qualifier", "限定器"),
        ("Tracker", "跟踪器"),
        ("Smart mask", "AI神奇遮罩"),
        ("Key", "键"),
        ("Sizing", "调整大小"),
        ("Stereo", "立体"),
        ("Information", "信息"),
        ("Still gallery is session only", "静帧只保留到关闭工程"),
    ]);
    for (id, title, kind) in [
        ("grade.nodes", "Color nodes", Kind::Nodes),
        ("grade.wheels", "Color wheels", Kind::Wheels),
        ("grade.curves", "Curves", Kind::Curves),
        ("grade.stills", "Stills", Kind::Stills),
        ("grade.clips", "Clips", Kind::Clips),
    ] {
        let panel = PanelKind::new(title, move |_| {
            Box::new(Grade {
                kind,
                pictures: Default::default(),
                posters: Default::default(),
                stills: Vec::new(),
                select_last: false,
                sequence: None,
                channel: 0,
            })
        });
        app.register(id, panel).expect("unique color panel");
    }
}
struct Grade {
    kind: Kind,
    pictures: Pictures,
    posters: crate::monitor::Posters,
    stills: Vec<still::Still>,
    select_last: bool,
    sequence: Option<PrimPath>,
    channel: usize,
}
fn program(ui: &Ui) -> Option<(egui::TextureId, Rect)> {
    ui.ctx().data(|d| d.get_temp(Id::new("grade.image")))
}

fn clips(s: &EditSession, stage: &Stage) -> Vec<Clip> {
    let Some(t) = s.timeline() else {
        return Vec::new();
    };
    let mut list = t
        .clips()
        .filter(|(index, _)| {
            let track = &t.tracks[*index].info;
            track.kind == TrackKind::Video
                && !stage
                    .prim(&track.path)
                    .and_then(|p| p.value("preview:captions"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        })
        .map(|(_, c)| c.clone())
        .collect::<Vec<_>>();
    list.sort_by_key(|c| c.place.start());
    list
}

fn add(cx: &mut PanelContext<'_>, clip: &PrimPath) {
    cx.invoke_with(
        "effect.apply",
        json!({"layers":[clip],"match_name":LUMETRI}),
    );
}

fn is_grade(stage: &Stage, path: &PrimPath) -> bool {
    stage
        .prim(path)
        .and_then(|v| v.value("match_name"))
        .and_then(Value::as_str)
        == Some(LUMETRI)
}

impl Panel for Grade {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(session) = cx.resources.get::<SharedEdit>().cloned() else {
            return;
        };
        let mut s = session.lock();
        s.sync(cx.stage);
        if self.sequence != s.active {
            self.sequence = s.active.clone();
            if matches!(self.kind, Kind::Stills) {
                self.stills.clear();
                self.select_last = false;
                let mut state = skin::viewer(ui.ctx());
                state.select(None);
                skin::set_viewer(ui.ctx(), state);
            }
        }
        let all = clips(&s, cx.stage);
        let at = s.playhead();
        let clip = all
            .iter()
            .find(|c| s.selected.contains(&c.path))
            .or_else(|| all.iter().find(|c| c.place.contains(at)))
            .or_else(|| all.first());
        if matches!(self.kind, Kind::Clips) {
            self.strip(ui, cx, &mut s, &all, clip);
            return;
        }
        if matches!(self.kind, Kind::Stills) {
            self.gallery(ui, cx);
            return;
        }
        let Some(clip) = clip else {
            ui.label(tr("Choose a clip"));
            return;
        };
        let nodes = routing::nodes(cx.stage, &clip.path);
        let choice = s
            .effects
            .iter()
            .find(|e| nodes.contains(e))
            .or_else(|| nodes.iter().find(|e| is_grade(cx.stage, e)))
            .or_else(|| nodes.first())
            .cloned();
        if matches!(self.kind, Kind::Nodes) {
            nodes_ui(ui, cx, &mut s, clip, &nodes, choice.as_ref());
            return;
        }
        let Some(path) = choice.filter(|p| is_grade(cx.stage, p)) else {
            ui.label(tr("No color node"));
            if ui.button(tr("Add Lumetri")).clicked() {
                add(cx, &clip.path);
            }
            return;
        };
        let mut edit = GradeEdit {
            path,
            time: clip.place.clip_time(at),
            s: &mut s,
            cx,
        };
        match self.kind {
            Kind::Wheels => primaries::show(ui, &mut edit),
            Kind::Curves => curve(ui, &mut edit, &mut self.channel),
            _ => {}
        }
    }
}

fn nodes_ui(
    ui: &mut Ui,
    cx: &mut PanelContext<'_>,
    s: &mut EditSession,
    clip: &Clip,
    nodes: &[PrimPath],
    chosen: Option<&PrimPath>,
) {
    let pending = ui.id().with(("added.grade", &clip.path));
    if let Some((index, len)) = ui.data_mut(|d| d.remove_temp::<(usize, usize)>(pending))
        && nodes.len() == len + 1
        && let Some(path) = nodes.get(index)
    {
        s.effects = vec![path.clone()];
    }
    let chosen = s
        .effects
        .iter()
        .find(|p| nodes.contains(p))
        .cloned()
        .or_else(|| chosen.cloned());
    let chosen = chosen.as_ref();
    let input = bae_ui::suite::input::profile(4);
    let insert = input.pressed(ui.ctx(), "node.after");
    let parallel = input.pressed(ui.ctx(), "node.parallel");
    let layer = input.pressed(ui.ctx(), "node.layer");
    let toggle = input.pressed(ui.ctx(), "node.toggle");
    let remove = cx.focused
        && (input.pressed(ui.ctx(), "node.remove")
            || input.pressed(ui.ctx(), "node.ripple_delete"));
    let rect = ui.max_rect();
    let body = skin::title(ui, rect, "Nodes");
    let row = Rect::from_min_max(
        pos2(rect.left() + 66., rect.top() + 3.),
        pos2(rect.right(), body.top()),
    );
    let mut bar = skin::child(ui, row, "nodes.actions");
    let compact = row.width() < 470.;
    if compact {
        bar.spacing_mut().item_spacing.x = 3.;
    }
    bar.horizontal(|ui| {
        if ui
            .button(format!("+ {}", tr("Add node")))
            .on_hover_text(input.hint(ui.ctx(), "node.after", tr("Add node")))
            .clicked()
            || insert
        {
            let trunk = bae_motion::effect::effects_of(cx.stage, &clip.path);
            let anchor = chosen.and_then(|selected| routing::anchor(&clip.path, selected));
            let index = anchor
                .as_ref()
                .and_then(|a| trunk.iter().position(|p| p == a))
                .map_or(trunk.len(), |i| i + 1);
            let next = trunk
                .get(index)
                .and_then(|a| nodes.iter().position(|p| p == a))
                .unwrap_or(nodes.len());
            ui.data_mut(|d| d.insert_temp(pending, (next, nodes.len())));
            cx.invoke_with(
                "effect.apply",
                json!({"layers":[clip.path],"match_name":LUMETRI,"index":index}),
            );
        }
        if let Some(node) = chosen
            && let Some(owner) = bae_motion::effect::layer_of_effect(node)
        {
            let peers = bae_motion::effect::effects_of(cx.stage, &owner);
            let index = peers.iter().position(|p| p == node).unwrap_or_default();
            if is_grade(cx.stage, node) {
                graph::actions(ui, cx, &clip.path, nodes, node, pending, parallel, layer);
            }
            let on = enabled(cx.stage, node);
            let label = tr(if on { "Bypass" } else { "Enable node" });
            if ui
                .button(label)
                .on_hover_text(input.hint(ui.ctx(), "node.toggle", label))
                .clicked()
                || toggle
            {
                cx.invoke_with(
                    "effect.set_enabled",
                    json!({"effects":[node],"enabled":!on}),
                );
            }
            for (name, arrow, to) in [
                ("Move earlier", "←", index.checked_sub(1)),
                (
                    "Move later",
                    "→",
                    (index + 1 < peers.len()).then_some(index + 1),
                ),
            ] {
                if ui
                    .add_enabled(to.is_some(), egui::Button::new(arrow))
                    .on_hover_text(tr(name))
                    .clicked()
                {
                    cx.invoke_with("effect.reorder", json!({"effects":[node],"index":to}));
                }
            }
            if ui.button("×").on_hover_text(tr("Remove node")).clicked() || remove {
                cx.invoke_with("effect.remove", json!({"effects":[node]}));
            }
            if is_grade(cx.stage, node)
                && (ui
                    .button(tr(if compact {
                        "Reset node"
                    } else {
                        "Reset node grade"
                    }))
                    .on_hover_text(input.hint(ui.ctx(), "node.reset", tr("Reset node grade")))
                    .clicked()
                    || input.pressed(ui.ctx(), "node.reset"))
            {
                s.scrub = None;
                cx.invoke_with("grade.reset", json!({"clip":clip.path, "node":node}));
            }
            if nodes.iter().any(|n| is_grade(cx.stage, n))
                && (ui
                    .button(tr(if compact { "Reset all" } else { "Reset grade" }))
                    .on_hover_text(input.hint(ui.ctx(), "grade.reset", tr("Reset grade")))
                    .clicked()
                    || input.pressed(ui.ctx(), "grade.reset"))
            {
                s.scrub = None;
                s.effects.clear();
                cx.invoke_with("grade.reset", json!({"clip":clip.path}));
            }
        }
    });
    let large = body;
    let ui = &mut skin::child(ui, body, "nodes.graph");
    ui.painter().rect_filled(large, 0., skin::PANEL);
    for x in 0..(large.width() / 18.) as i32 {
        for y in 0..(large.height() / 18.) as i32 {
            ui.painter().circle_filled(
                large.min + vec2(x as f32 * 18. + 9., y as f32 * 18. + 9.),
                0.8,
                Color32::from_gray(67),
            );
        }
    }
    graph::paint(ui, cx, s, &clip.path, nodes, chosen, large);
}
fn enabled(stage: &Stage, node: &PrimPath) -> bool {
    stage
        .prim(node)
        .and_then(|v| v.value("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

impl Grade {
    fn strip(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        s: &mut EditSession,
        all: &[Clip],
        selected: Option<&Clip>,
    ) {
        let r = ui.max_rect();
        let (content, toolbar) = r.split_top_bottom_at_y((r.bottom() - 34.).max(r.top()));
        let (clips, tracks) =
            content.split_top_bottom_at_y(content.top() + content.height() * 0.755);
        let p = ui.painter();
        p.rect_filled(clips, 0., skin::BAR);
        p.rect_filled(tracks, 0., skin::DARK);
        p.rect_filled(toolbar, 0., skin::DARK);
        let Some(t) = s.timeline().cloned() else {
            return;
        };
        let mut inner = skin::child(ui, clips.shrink(5.), "clip-list");
        egui::ScrollArea::horizontal().show(&mut inner, |ui| {
            ui.horizontal(|ui| {
                for (i, c) in all.iter().enumerate() {
                    let Some(source) = &c.source else {
                        continue;
                    };
                    let h = (clips.height() - 51.).clamp(25., 98.);
                    let (r, hit) = ui.allocate_exact_size(vec2(h * 1.78, h + 39.), Sense::click());
                    let track = t
                        .clips()
                        .find(|(_, clip)| clip.path == c.path)
                        .map(|(index, _)| t.tracks[index].info.number)
                        .unwrap_or(1);
                    let name = crate::name_of(cx.stage, source);
                    let active = selected.is_some_and(|p| p.path == c.path);
                    if hit.on_hover_text(&name).clicked() {
                        s.select(&c.path, false, true);
                        s.go_to(c.place.start());
                    }
                    let img =
                        Rect::from_min_size(r.min + vec2(0., 18.), vec2(r.width(), h)).shrink(1.);
                    let p = ui.painter();
                    let id = if c.place.contains(s.playhead()) {
                        program(ui).map(|p| p.0)
                    } else {
                        None
                    }
                    .or_else(|| {
                        self.pictures
                            .of(
                                ui.ctx(),
                                (cx.stage, cx.resources),
                                source,
                                c.place.clip_time(c.place.start()),
                            )
                            .map(|t| t.id())
                    })
                    .or_else(|| {
                        if !ui.is_rect_visible(img) {
                            return None;
                        }
                        let middle = c.place.start() + Time(c.place.duration().0 / 2);
                        self.posters.at(ui.ctx(), cx, &t, middle)
                    });
                    if let Some(id) = id {
                        p.image(id, img, UV, C::WHITE);
                    }
                    p.rect_stroke(
                        img,
                        1.,
                        Stroke::new(
                            if active { 2. } else { 1. },
                            if active { skin::RED } else { skin::MUTED },
                        ),
                        StrokeKind::Inside,
                    );
                    skin::label(
                        ui,
                        r.min + vec2(3., 7.),
                        Align2::LEFT_CENTER,
                        format!("{:02}   V{track}", i + 1),
                        11.,
                        skin::TEXT,
                    );
                    skin::label(
                        ui,
                        r.right_top() + vec2(-3., 7.),
                        Align2::RIGHT_CENTER,
                        crate::timecode::timecode(t.sequence.frame_rate, c.place.start()),
                        10.,
                        skin::MUTED,
                    );
                    let codec = cx
                        .stage
                        .prim(source)
                        .and_then(|v| v.value("codec").and_then(Value::as_str).map(str::to_owned))
                        .unwrap_or_else(|| {
                            if bae_motion::query::comps(cx.stage).contains(source) {
                                tr("Composition").to_owned()
                            } else {
                                name
                            }
                        });
                    skin::center(ui, r.with_min_y(img.bottom()), codec, 11., skin::MUTED);
                }
            });
        });
        let p = ui.painter();
        if tracks.height() > 20. {
            let bar = tracks.shrink2(vec2(8., 4.));
            let duration = t.duration().0.max(1);
            let x =
                |t: Time| bar.left() + bar.width() * (t.0 as f32 / duration as f32).clamp(0., 1.);
            for i in 0..=96 {
                let at = bar.left() + bar.width() * i as f32 / 96.;
                p.vline(
                    at,
                    bar.top()..=bar.top() + if i % 8 == 0 { 7. } else { 3. },
                    Stroke::new(1., C::from_gray(102)),
                );
            }
            let video: Vec<_> = t
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| track.info.kind == TrackKind::Video)
                .map(|(n, _)| n)
                .collect();
            let height = ((bar.height() - 10.) / video.len().max(1) as f32).min(10.);
            for (index, c) in t.clips() {
                if let Some(n) = video.iter().position(|v| *v == index) {
                    let y = bar.bottom() - (n + 1) as f32 * height;
                    let b = Rect::from_min_max(
                        pos2(x(c.place.start()), y),
                        pos2(x(c.place.end()), y + height - 1.),
                    );
                    p.rect_filled(
                        b,
                        1.,
                        if selected.is_some_and(|u| u.path == c.path) {
                            C::from_rgb(73, 121, 147)
                        } else {
                            C::from_rgb(71, 78, 89)
                        },
                    );
                }
            }
            let cursor = x(s.playhead());
            p.vline(cursor, bar.y_range(), Stroke::new(1.2, skin::RED));
            p.rect_filled(
                Rect::from_center_size(pos2(cursor, bar.top() + 2.), vec2(8., 5.)),
                1.,
                skin::RED,
            );
            let hit = ui.interact(bar, ui.id().with("grade.timeline"), Sense::click_and_drag());
            if (hit.clicked() || hit.dragged())
                && let Some(pt) = hit.interact_pointer_pos()
            {
                s.go_to(Time(
                    (((pt.x - bar.left()) / bar.width()).clamp(0., 1.) as f64 * duration as f64)
                        as i64,
                ));
            }
        }
        let w = (toolbar.width() / 20.).min(60.);
        for (n, (key, text)) in [
            ("raw", "Camera Raw"),
            ("tiles", "Color match"),
            ("wheels", "Color wheels"),
            ("hdr", "HDR grade"),
            ("mixer", "RGB Mixer"),
            ("motion", "Motion Effects"),
            ("curve", "Curves"),
            ("slice", "Color slicer"),
            ("warp", "Color warper"),
            ("picker", "Qualifier"),
            ("window", "Window"),
            ("track", "Tracker"),
            ("mask", "Smart mask"),
            ("blur", "Blur"),
            ("key", "Key"),
            ("resize", "Sizing"),
            ("stereo", "Stereo"),
            ("diamond", "Keyframes"),
            ("scope", "Scopes"),
            ("info", "Information"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = if n < 17 {
                toolbar.left() + n as f32 * w
            } else {
                toolbar.right() - (20 - n) as f32 * w
            };
            let b = Rect::from_min_size(pos2(x, toolbar.top() + 2.), vec2(w - 1., 30.));
            let id = match key {
                "wheels" => Some("grade.wheels"),
                "curve" => Some("grade.curves"),
                "scope" => Some("grade.scopes"),
                _ => None,
            };
            if skin::button(ui, b, key, text, id.is_some()).clicked() {
                if let Some(id) = id {
                    cx.open_panel(bae_ui::PanelId::new(id));
                } else {
                    cx.notice(tr("Not implemented yet."));
                }
            }
            ui.painter()
                .vline(b.right(), b.y_range(), Stroke::new(1., skin::EDGE));
        }
    }
    fn gallery(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let all = ui.max_rect();
        let body = skin::title(ui, all, "Gallery");
        let (sidebar, grid) = body.split_left_right_at_x(body.left() + body.width() * 0.27);
        let p = ui.painter();
        p.rect_filled(sidebar, 0., skin::DARK);
        let row = Rect::from_min_size(sidebar.min + vec2(0., 6.), vec2(sidebar.width(), 24.));
        p.rect_filled(row, 0., C::from_rgb(63, 64, 69));
        skin::glyph(
            ui,
            row.left_center() + vec2(16., 0.),
            "gallery",
            skin::MUTED,
            0.8,
        );
        skin::label(
            ui,
            row.left_center() + vec2(32., 0.),
            Align2::LEFT_CENTER,
            format!("{}  1", tr("Stills album")),
            11.5,
            skin::TEXT,
        );
        let mut bar = skin::child(
            ui,
            Rect::from_min_size(pos2(all.right() - 117., all.top() + 3.), vec2(112., 20.)),
            "grab",
        );
        if bar
            .button(tr("Grab still"))
            .on_hover_text(tr("Still gallery is session only"))
            .clicked()
        {
            if let Some(still) = still::Still::grab(ui, cx) {
                self.stills.push(still);
                self.select_last = true;
                ui.ctx().request_repaint();
            } else {
                cx.notice(tr("No program frame available"));
            }
        }
        let mut state = skin::viewer(ui.ctx());
        if self.select_last
            && let Some(id) = self.stills.last().and_then(still::Still::texture)
        {
            state.select(Some(id));
            self.select_last = false;
            skin::set_viewer(ui.ctx(), state);
        }
        let mut inner = skin::child(ui, grid.shrink(8.), "gallery");
        egui::ScrollArea::vertical().show(&mut inner, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, still) in self.stills.iter().enumerate().rev() {
                    let Some(id) = still.texture() else {
                        continue;
                    };
                    let size = still.size * (ui.max_rect().width().min(138.) / still.size.x);
                    ui.vertical(|ui| {
                        let hit = ui.add(egui::Image::new((id, size)).sense(Sense::click()));
                        if hit.clicked() {
                            state.select(Some(id));
                            skin::set_viewer(ui.ctx(), state);
                        }
                        if state.reference() == Some(id) {
                            ui.painter().rect_stroke(
                                hit.rect,
                                0.,
                                Stroke::new(1.5, skin::RED),
                                StrokeKind::Inside,
                            );
                        }
                        ui.label(format!("1.{:02}", i + 1));
                    });
                }
            });
        });
        if skin::button(
            ui,
            Rect::from_center_size(pos2(all.right() - 17., all.top() + 12.), vec2(25., 22.)),
            "dots",
            "More",
            false,
        )
        .clicked()
        {
            cx.notice(tr("Not implemented yet."));
        }
    }
}
struct GradeEdit<'a, 'b> {
    path: PrimPath,
    time: Time,
    s: &'a mut EditSession,
    cx: &'a mut PanelContext<'b>,
}
impl GradeEdit<'_, '_> {
    fn get(&self, id: u32) -> Option<Value> {
        let attr = param_attr(id);
        self.s
            .scrub
            .as_ref()
            .and_then(|p| p.value_for(&self.path, &attr))
            .cloned()
            .or_else(|| self.cx.stage.prim(&self.path)?.value(&attr).cloned())
    }
    fn put(&mut self, id: u32, value: Value, commit: bool) {
        let attr = param_attr(id);
        if commit {
            self.cx.invoke_with(
                "attr.set_at",
                json!({"path":self.path,"attr":attr,"time":self.time,"value":value}),
            );
        }
        self.s.scrub = Some(Scrub {
            auto_key: false,
            path: self.path.clone(),
            attr,
            value,
            time: self.time,
            peers: Vec::new(),
            committed: commit.then(|| (self.cx.stage.revision(), std::time::Instant::now())),
        });
    }
}
fn rgb(h: f32) -> [f32; 3] {
    [0., -std::f32::consts::TAU / 3., std::f32::consts::TAU / 3.].map(|d| 0.5 + 0.5 * (h + d).cos())
}
fn curve_strength(e: &GradeEdit<'_, '_>, channel: usize) -> f64 {
    e.get(1020 + channel as u32)
        .and_then(|v| v.as_f64())
        .unwrap_or(100.)
}

fn soft_clip(e: &GradeEdit<'_, '_>, i: usize) -> [f64; 4] {
    match e.get(1024 + i as u32) {
        Some(Value::Color(clip)) => clip,
        _ if i < 2 => [0.5, 0.5, 0.5, 1.],
        _ => [0., 0., 0., 1.],
    }
}

fn curve(ui: &mut Ui, e: &mut GradeEdit<'_, '_>, channel: &mut usize) {
    let all = ui.max_rect();
    let body = skin::title(ui, all, "Curves – Custom");
    for (n, title) in [
        "Custom",
        "Hue vs Hue",
        "Hue vs Sat",
        "Hue vs Lum",
        "Lum vs Sat",
        "Sat vs Sat",
        "Sat vs Lum",
    ]
    .into_iter()
    .enumerate()
    {
        let c = all.right_top() + vec2(-13. - (6 - n) as f32 * 24., 12.);
        let r = Rect::from_center_size(c, vec2(23., 21.));
        let hit = ui
            .interact(r, ui.id().with(("curve.mode", n)), Sense::click())
            .on_hover_text(tr(title));
        if n == 0 || hit.hovered() {
            ui.painter().rect_filled(r, 2., skin::BAR);
        }
        skin::glyph(
            ui,
            c,
            ["curve", "slice", "warp", "window", "scope", "bars", "rgb"][n],
            if n == 0 { skin::TEXT } else { skin::MUTED },
            0.78,
        );
        if n != 0 && hit.clicked() {
            e.cx.notice(tr("Not implemented yet."));
        }
    }
    let label_width = |text, pt| {
        ui.painter()
            .layout_no_wrap(
                tr(text).to_owned(),
                egui::FontId::proportional(pt),
                skin::TEXT,
            )
            .size()
            .x
            .ceil()
    };
    let soft = label_width("High soft", 10.5).max(label_width("Low soft", 10.5));
    let min_side = (label_width("Curve edit", 11.) + 116.)
        .max(2. * (soft + 49.))
        .max(148.);
    let split = if body.width() > 335. {
        (body.width() * 0.39).min(202.).max(min_side)
    } else {
        0.
    };
    let (graph, side) = body.split_left_right_at_x(body.right() - split);
    let colors = [
        C::WHITE,
        C::from_rgb(227, 95, 85),
        C::from_rgb(105, 201, 133),
        C::from_rgb(103, 159, 236),
    ];
    let side = if split > 0. {
        side
    } else {
        body.with_max_y(body.top() + 24.)
    };
    let graph = if split > 0. {
        graph
    } else {
        graph.with_min_y(body.top() + 25.)
    };
    let p = ui.painter().clone();
    p.rect_filled(side, 0., skin::DARK);
    skin::label(
        ui,
        side.min + vec2(8., 15.),
        Align2::LEFT_CENTER,
        tr("Curve edit"),
        11.,
        skin::TEXT,
    );
    for (i, key) in ["Y", "R", "G", "B"].into_iter().enumerate() {
        let center = pos2(side.right() - 93. + i as f32 * 21., side.top() + 15.);
        let at = Rect::from_center_size(center, vec2(19., 19.));
        let ink = colors[i];
        if ui
            .interact(at, ui.id().with(("curve.channel", i)), Sense::click())
            .clicked()
        {
            *channel = i;
        }
        if *channel == i {
            p.circle_filled(center, 8., ink);
        } else {
            p.circle_stroke(center, 8., Stroke::new(1., ink));
        }
        skin::center(
            ui,
            at,
            key,
            10.,
            if i == *channel { skin::BAR } else { ink },
        );
    }
    let b = Rect::from_center_size(pos2(side.right() - 11., side.top() + 15.), vec2(21., 20.));
    if skin::button(ui, b, "reset", "Reset", false).clicked() {
        let old = e.get(39);
        e.put(
            39,
            bae_effects::lumetri_rgb_with(old.as_ref(), *channel, &[]),
            true,
        );
    }
    let clip_id = ui.id().with(("soft.channel", &e.path));
    let mut clip_channel = ui.data(|d| d.get_temp::<usize>(clip_id));
    if split > 0. {
        let step = ((side.height() - 45.) / 9.).min(25.);
        for (i, ink) in colors.iter().enumerate() {
            let y = side.top() + 43. + i as f32 * step;
            let rail = Rect::from_min_max(
                pos2(side.left() + 10., y - 7.),
                pos2(side.right() - 65., y + 7.),
            );
            p.hline(rail.x_range(), y, Stroke::new(1.5, *ink));
            let id = 1020 + i as u32;
            let strength = curve_strength(e, i);
            let scaled = rail.width() * strength as f32 * 0.01;
            p.circle_filled(rail.left_center() + vec2(scaled, 0.), 4., skin::MUTED);
            let field = Rect::from_center_size(
                side.right_top() + vec2(-40., y - side.top()),
                vec2(33., 17.),
            );
            p.rect_filled(field, 2., skin::BAR);
            if let Some((v, commit)) = primaries::number(
                ui,
                field,
                ui.id().with(("strength", &e.path, id)),
                strength,
                0,
                skin::TEXT,
            ) {
                e.put(id, Value::Float(v.clamp(0., 100.)), commit);
            }
            let reset = Rect::from_center_size(pos2(side.right() - 11., y), vec2(20., 18.));
            skin::glyph(ui, reset.center(), "reset", skin::MUTED, 0.68);
            let hit = ui.interact(
                rail.expand2(vec2(3., 1.)),
                ui.id().with(("curve.strength", i)),
                Sense::click_and_drag(),
            );
            if (hit.clicked() || hit.dragged() || hit.drag_stopped())
                && let Some(at) = hit.interact_pointer_pos()
            {
                let v = ((at.x - rail.left()) / rail.width()).clamp(0., 1.);
                e.put(
                    id,
                    Value::Float((f64::from(v) * 100.).round()),
                    !hit.dragged(),
                );
            }
            if ui
                .interact(reset, ui.id().with(("curve.reset", i)), Sense::click())
                .on_hover_text(tr("Reset"))
                .clicked()
            {
                e.put(id, Value::Float(100.), true);
            }
        }
        let y = side.top() + 42. + step * 4.4;
        p.hline(side.x_range(), y - 12., Stroke::new(1., skin::EDGE));
        skin::label(
            ui,
            pos2(side.left() + 8., y),
            Align2::LEFT_CENTER,
            tr("Soft Clip"),
            11.,
            skin::TEXT,
        );
        for (i, ch) in ["R", "G", "B"].iter().enumerate() {
            let at = pos2(side.right() - 72. + i as f32 * 21., y);
            let r = Rect::from_center_size(at, vec2(19., 19.));
            if ui.interact(r, clip_id.with(i), Sense::click()).clicked() {
                clip_channel = if clip_channel == Some(i) {
                    None
                } else {
                    Some(i)
                };
                ui.data_mut(|d| {
                    if let Some(ch) = clip_channel {
                        d.insert_temp(clip_id, ch);
                    } else {
                        d.remove::<usize>(clip_id);
                    }
                });
            }
            let ink = colors[i + 1];
            p.circle_stroke(at, 8., Stroke::new(1., ink));
            let on = clip_channel.is_none_or(|ch| ch == i);
            if on {
                p.circle_filled(at, 8., ink);
            }
            skin::label(
                ui,
                at,
                Align2::CENTER_CENTER,
                ch,
                10.,
                if on { skin::BAR } else { ink },
            );
        }
        for (i, key) in ["Low", "High", "Low soft", "High soft"].iter().enumerate() {
            let x = side.left() + 5. + side.width() * 0.5 * (i % 2) as f32;
            let at = pos2(x, y + step * (1.6 + (i / 2) as f32));
            skin::label(ui, at, Align2::LEFT_CENTER, tr(key), 10.5, skin::TEXT);
            let field =
                Rect::from_center_size(at + vec2(side.width() * 0.5 - 28., 0.), vec2(36., 18.));
            p.rect_filled(field, 2., skin::BAR);
            let mut values = soft_clip(e, i);
            let selected = clip_channel.unwrap_or(0);
            let id = ui.id().with(("soft.field", &e.path, i));
            let label = Rect::from_min_max(pos2(at.x, field.top()), field.left_bottom());
            let reset = bae_ui::clicks::double_clicked(&ui.interact(
                label,
                id.with("reset"),
                Sense::click(),
            )) && bae_ui::suite::input::profile(4)
                .gesture("reset_label", "double_click");
            let edit = primaries::number(
                ui,
                field,
                id,
                values[selected] * 100.,
                1,
                clip_channel.map_or(skin::TEXT, |c| colors[c + 1]),
            );
            if let Some((v, commit)) =
                edit.or_else(|| reset.then_some((if i < 2 { 50. } else { 0. }, true)))
            {
                for (idx, value) in values[..3].iter_mut().enumerate() {
                    if clip_channel.is_none_or(|ch| ch == idx) {
                        *value = (v * 0.01).clamp(0., 1.);
                    }
                }
                e.put(1024 + i as u32, Value::Color(values), commit);
            }
        }
    }
    let ui = &mut skin::child(ui, graph.shrink(5.), "custom.curves");
    let old = e.get(39);
    let mut points = bae_effects::lumetri_rgb_points(old.as_ref(), *channel);
    if points.len() < 2 {
        points = vec![[0., 0.], [1., 1.]];
    }
    let (outer, hit) = ui.allocate_exact_size(
        ui.available_size().max(vec2(50., 50.)),
        Sense::click_and_drag(),
    );
    let r = outer.shrink(8.);
    let pos = |[x, y]: [f64; 2]| {
        pos2(
            r.left() + x as f32 * r.width(),
            r.bottom() - y as f32 * r.height(),
        )
    };
    let p = ui.painter();
    p.rect_filled(r, 0., Color32::from_gray(21));
    for i in 0..=8 {
        let v = f64::from(i) / 8.;
        p.line_segment([pos([0., v]), pos([1., v])], LINE);
        p.line_segment([pos([v, 0.]), pos([v, 1.])], LINE);
    }
    let strength = curve_strength(e, *channel);
    let clip = if *channel == 0 {
        [0.5, 0.5, 0., 0.]
    } else {
        std::array::from_fn(|i| soft_clip(e, i)[*channel - 1])
    };
    let samples = bae_effects::lumetri_rgb_samples(&points);
    let line = samples
        .iter()
        .enumerate()
        .map(|(x, y)| {
            let input = x as f64 / 255.;
            pos([
                input,
                bae_effects::lumetri_curve_output(input, *y, strength, clip),
            ])
        })
        .collect();
    p.add(egui::Shape::line(line, Stroke::new(1.6, colors[*channel])));
    for pt in &points {
        p.circle_filled(pos(*pt), 3.5, colors[*channel]);
    }
    if (hit.dragged() || hit.drag_stopped() || hit.clicked())
        && let Some(mouse) = hit.interact_pointer_pos()
    {
        let x = f64::from(((mouse.x - r.left()) / r.width()).clamp(0.01, 0.99));
        let y = f64::from(((r.bottom() - mouse.y) / r.height()).clamp(0., 1.));
        let drag = hit.id.with("curve.point");
        // clicked() reads the context and cannot run while data_mut owns it.
        let begin = hit.drag_started() || hit.clicked();
        let index = ui
            .ctx()
            .data_mut(|d| {
                if begin {
                    d.remove::<usize>(drag);
                }
                *d.get_temp_mut_or_insert_with(drag, || {
                    if let Some(i) = points.iter().position(|v| (pos(*v) - mouse).length() < 10.) {
                        i
                    } else {
                        let i = points.partition_point(|v| v[0] < x);
                        points.insert(i, [x, y]);
                        i
                    }
                })
            })
            .min(points.len() - 1);
        if index > 0 && index + 1 < points.len() {
            points[index][0] = x.clamp(points[index - 1][0], points[index + 1][0]);
        }
        points[index][1] = y;
        e.put(
            39,
            bae_effects::lumetri_rgb_with(old.as_ref(), *channel, &points),
            !hit.dragged(),
        );
    }
}
