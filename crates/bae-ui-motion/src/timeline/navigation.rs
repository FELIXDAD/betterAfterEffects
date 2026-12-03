//! The pointer-anchored composition mini-flowchart.
use super::*;
use egui::{Context, Key, Modifiers, StrokeKind};

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FlowOptions {
    alphabetical: bool,
    pub(crate) left_to_right: bool,
}

#[derive(Debug)]
struct Node {
    path: PrimPath,
    name: String,
    label: usize,
}

impl Node {
    fn new(stage: &Stage, path: PrimPath, instances: usize) -> Self {
        let mut name = query::display_name_of(stage, &path);
        if instances > 1 {
            name.push_str(&format!(" ({instances})"));
        }
        let label = stage
            .prim(&path)
            .and_then(|v| v.value("label").and_then(|l| l.as_f64()))
            .unwrap_or_default()
            .clamp(0.0, 16.0) as usize;
        Self { path, name, label }
    }
}

#[derive(Debug)]
pub(crate) struct MiniFlow {
    parents: Vec<Node>,
    current: Node,
    children: Vec<Node>,
    anchor: Option<Pos2>,
    options_open: bool,
}

impl MiniFlow {
    pub(crate) fn new(stage: &Stage, current: &PrimPath) -> Self {
        let mut order = Vec::new();
        let mut counts = HashMap::new();
        for source in query::child_comps(stage, current) {
            let count = counts.entry(source.clone()).or_insert(0);
            if *count == 0 {
                order.push(source);
            }
            *count += 1;
        }
        let mut parents: Vec<_> = query::comps(stage)
            .into_iter()
            .filter_map(|path| {
                let count = query::child_comps(stage, &path)
                    .filter(|s| s == current)
                    .count();
                (count > 0).then(|| Node::new(stage, path, count))
            })
            .collect();
        parents.sort_by_cached_key(|node| node.name.to_lowercase());
        let children = order
            .into_iter()
            .map(|path| {
                let count = counts[&path];
                Node::new(stage, path, count)
            })
            .collect();
        Self {
            parents,
            current: Node::new(stage, current.clone(), 1),
            children,
            anchor: None,
            options_open: false,
        }
    }
}

const ROW: f32 = 30.0;
const CAP: f32 = 18.0;
const EDGE: f32 = 16.0;
const GAP: f32 = 24.0;

fn node_width(ctx: &Context, name: &str) -> f32 {
    let font = theme::bold(ctx, 12.0).unwrap_or_else(|| theme::font(12.0));
    let width = ctx.fonts_mut(|f| {
        f.layout_no_wrap(name.to_owned(), font, color::TEXT)
            .size()
            .x
    });
    (width + 24.0).clamp(52.0, 224.0)
}

fn node_button(ui: &Ui, node: &Node, rect: Rect, current: bool) -> bool {
    let r = ui
        .interact(rect, ui.id().with(&node.path), Sense::click())
        .labeled(egui::WidgetType::Button, &node.name);
    let fill = if node.label != 0 {
        theme::label_color(node.label)
    } else {
        color::BUTTON_ON
    };
    let p = ui.painter();
    p.rect_filled(rect, 12, color::PANEL);
    p.rect_stroke(
        rect,
        12,
        Stroke::new(
            if current { 2.0 } else { 1.0 },
            if current || r.hovered() {
                color::ACCENT
            } else {
                color::DIVIDER
            },
        ),
        StrokeKind::Inside,
    );
    p.rect_filled(rect.shrink(3.5), 10, fill);
    let font = theme::bold(ui.ctx(), 12.0).unwrap_or_else(|| theme::font(12.0));
    let text = if fill.intensity() > 0.55 {
        color::PANEL_DARK_TEXT
    } else {
        color::TEXT_STRONG
    };
    p.with_clip_rect(rect.shrink2(vec2(8.0, 0.0))).text(
        rect.center(),
        Align2::CENTER_CENTER,
        &node.name,
        font,
        text,
    );
    r.on_hover_text(&node.name).clicked()
}

fn branch(ui: &Ui, nodes: &[&Node], width: f32, center: Rect, left: bool) -> Option<PrimPath> {
    let p = ui.painter().clone();
    let sign = if left { -1.0 } else { 1.0 };
    let edge = if left {
        center.left_center()
    } else {
        center.right_center()
    };
    let stroke = Stroke::new(1.6, color::ACCENT);
    let trunk = edge + vec2(sign * GAP * 0.5, 0.0);
    p.line_segment([edge, trunk], stroke);
    if nodes.is_empty() {
        p.vline(trunk.x, (trunk.y - 3.5)..=(trunk.y + 3.5), stroke);
    }
    let mut target = None;
    for (i, node) in nodes.iter().enumerate() {
        let y = center.center().y + (i as f32 - (nodes.len() as f32 - 1.0) / 2.0) * ROW;
        let end = pos2(edge.x + sign * GAP, y);
        p.line_segment([trunk, pos2(trunk.x, y)], stroke);
        p.line_segment([pos2(trunk.x, y), end], stroke);
        let rect = Rect::from_center_size(end + vec2(sign * width * 0.5, 0.0), vec2(width, 23.0));
        if node_button(ui, node, rect, false) {
            target = Some(node.path.clone());
        }
    }
    target
}

fn options_menu(ui: &mut Ui, options: &mut FlowOptions) {
    ui.set_min_width(155.0);
    let row = |ui: &mut Ui, text: &str, checked: bool| {
        let title = tr(text);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
        let response = response.labeled(egui::WidgetType::Button, title);
        if response.hovered() {
            ui.painter().rect_filled(rect, 3, color::BUTTON_ON);
        }
        if checked {
            widgets::paint_check(
                ui.painter(),
                Rect::from_center_size(rect.left_center() + vec2(9.0, 0.0), vec2(12.0, 12.0)),
                color::TEXT_STRONG,
            );
        }
        ui.painter().text(
            rect.left_center() + vec2(20.0, 0.0),
            Align2::LEFT_CENTER,
            title,
            theme::font(12.5),
            color::TEXT_STRONG,
        );
        response.clicked()
    };
    for (label, value) in [("Layer Order", false), ("Alphabetical", true)] {
        if row(ui, label, options.alphabetical == value) {
            options.alphabetical = value;
            ui.close();
        }
    }
    ui.separator();
    if row(ui, "Toggle Sort Mode  (S)", false) {
        options.alphabetical = !options.alphabetical;
        ui.close();
    }
    ui.separator();
    for (label, value) in [("Flow Right to Left", false), ("Flow Left to Right", true)] {
        if row(ui, label, options.left_to_right == value) {
            options.left_to_right = value;
            ui.close();
        }
    }
}

pub(crate) fn show(ctx: &Context, session: &SharedSession) {
    let mut s = session.lock();
    let Some(mut flow) = s.mini_flow.take() else {
        return;
    };
    let options = &mut s.mini_flow_options;
    let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) || (esc && !flow.options_open) {
        return;
    }
    if esc {
        flow.options_open = false;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::S)) {
        options.alphabetical = !options.alphabetical;
    }

    let parents: Vec<_> = flow.parents.iter().collect();
    let mut children: Vec<_> = flow.children.iter().collect();
    if options.alphabetical {
        children.sort_by_cached_key(|n| n.name.to_lowercase());
    }
    let (left, right) = if options.left_to_right {
        (children, parents)
    } else {
        (parents, children)
    };
    let screen = ctx.content_rect();
    let width = |node: &Node| node_width(ctx, &node.name);
    let current_width = width(&flow.current);
    let column = |nodes: &[&Node]| nodes.iter().map(|n| width(n)).fold(0.0, f32::max);
    let (lw, rw) = (column(&left), column(&right));
    let space = |w| if w == 0.0 { EDGE } else { w + GAP };
    let size = vec2(
        2.0 * EDGE + space(lw) + current_width + space(rw),
        left.len().max(right.len()).max(1) as f32 * ROW + CAP * 2.0,
    );
    let visible = size
        .min(vec2(
            screen.width() - 2.0,
            (screen.height() - 2.0).min(380.0),
        ))
        .max(vec2(1.0, 1.0));
    let opening = flow.anchor.is_none();
    let center_x = EDGE + space(lw) + current_width * 0.5;
    let scroll = vec2(
        (center_x - visible.x * 0.5).clamp(0.0, (size.x - visible.x).max(0.0)),
        (size.y - visible.y) * 0.5,
    );
    let anchor = *flow
        .anchor
        .get_or_insert_with(|| ctx.pointer_hover_pos().unwrap_or(screen.center()));
    let pos = anchor - vec2(center_x - scroll.x, visible.y * 0.5);
    let id = Id::new(("composition_mini_flow", ctx.viewport_id()));
    let mut target = None;
    let mut menu_rect = None;
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .movable(false)
        .fixed_pos(pos)
        .default_size(visible)
        .show(ctx, |ui| {
            let (outer, _) = ui.allocate_exact_size(visible, Sense::hover());
            ui.painter().rect_filled(outer, 0, color::PANEL);
            ui.painter().rect_stroke(
                outer,
                0,
                Stroke::new(1.0, color::DIVIDER),
                StrokeKind::Inside,
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(outer.shrink(1.0)));
            let mut scroller = egui::ScrollArea::both()
                .id_salt("nodes")
                .auto_shrink([false, false]);
            if opening {
                scroller = scroller.scroll_offset(scroll);
            }
            scroller.show(&mut child, |ui| {
                let (graph, _) = ui.allocate_exact_size(size - vec2(2.0, 2.0), Sense::hover());
                let center = Rect::from_center_size(
                    pos2(
                        graph.left() + EDGE + space(lw) + current_width * 0.5 - 1.0,
                        graph.center().y,
                    ),
                    vec2(current_width, 26.0),
                );
                let l = branch(ui, &left, lw, center, true);
                let r = branch(ui, &right, rw, center, false);
                target = l.or(r);
                if node_button(ui, &flow.current, center, true) {
                    target = Some(flow.current.path.clone());
                }
            });
            let menu = Rect::from_min_size(outer.right_top() + vec2(-28.0, 4.0), vec2(22.0, 16.0));
            let button = ui
                .interact(menu, id.with("options"), Sense::click())
                .labeled(egui::WidgetType::Button, tr("Flowchart Options"));
            ui.painter().rect_filled(menu, 3, color::BUTTON_ON);
            icons::paint(
                ui.painter(),
                menu.shrink(2.0),
                Icon::Menu,
                color::TEXT_STRONG,
            );
            if button.clicked() {
                flow.options_open = !flow.options_open;
            }
            let frame = egui::Frame::popup(ui.style())
                .corner_radius(10)
                .inner_margin(5);
            if let Some(popup) = egui::Popup::from_response(&button)
                .id(id.with("menu"))
                .frame(frame)
                .open_bool(&mut flow.options_open)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| options_menu(ui, options))
            {
                menu_rect = Some(popup.response.rect);
            }
        });
    let outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer.interact_pos().is_some_and(|p| {
                !area.response.rect.contains(p) && !menu_rect.is_some_and(|m| m.contains(p))
            })
    });
    if let Some(path) = target {
        s.open_comp(&path);
    } else if !outside {
        s.mini_flow = Some(flow);
    }
}
