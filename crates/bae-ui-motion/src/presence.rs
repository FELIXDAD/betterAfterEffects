//! Other people on a shared project in the motion panels
//! ([`bae_ui::presence`]): each one's selected layers and the property they
//! edit outlined in their color with their name (Timeline, Composition
//! viewer), their playhead as a thin line in the Timeline, dots on the comps
//! they have open (Project panel, comp tabs), and Window ▸ Collaborators:
//! one row per person saying where they are ("Comp 1 ▸ Text 3 ▸ Transform ▸
//! Position"), a click to go there once, a Follow button to go there and keep
//! the view on theirs (the viewer then has a frame in their color and says
//! so, [`follow_bar`]); and their faces in the toolbar ([`faces`]): a circle
//! in their color with the first letter of their name, the same place on
//! hover, a click follows them as their Follow button does.
//! A property someone else is changing right now gets a small square in
//! their color after its name (Timeline property and layer rows, Effect
//! Controls, Properties; [`editing_marks`]), and the shell tells this user
//! once when they start changing it too.
//! Nothing is locked: two people may change the same property, the document
//! merges (CRDT); the marks and the notice only say so.

use std::sync::Arc;

use bae_model::{PrimPath, PrimType, Stage};
use bae_motion::query;
use bae_ui::presence::{Collaborator, Collaborators};
use bae_ui::theme::{self, color};
use bae_ui::{Invocation, Panel, PanelContext, tr};
use egui::{Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::session::{Reveal, SharedSession};

/// Everyone else on the project (empty unless it is shared).
pub(crate) fn others(resources: &bae_app::Resources) -> Arc<[Collaborator]> {
    resources
        .get::<Collaborators>()
        .map(Collaborators::get)
        .unwrap_or_default()
}

/// Others changing `attr` of `path` right now
/// ([`Collaborator::changing`]).
pub(crate) fn changing(
    resources: &bae_app::Resources,
    path: &PrimPath,
    attr: &str,
) -> Vec<Collaborator> {
    others(resources)
        .iter()
        .filter(|c| c.elsewhere.is_none() && c.changing(path, attr))
        .cloned()
        .collect()
}

/// Others changing a property of `prim` or inside it (a layer's row).
pub(crate) fn changing_in(resources: &bae_app::Resources, prim: &PrimPath) -> Vec<Collaborator> {
    others(resources)
        .iter()
        .filter(|c| c.elsewhere.is_none() && c.changing_in(prim))
        .cloned()
        .collect()
}

/// What an editing mark says when hovered (and to screen readers).
pub fn editing_tip(name: &str) -> String {
    tr("{name} is editing").replace("{name}", name)
}

/// Width one editing mark takes in a row.
pub(crate) const EDITING_MARK_STEP: f32 = 12.0;

/// Paints an editing mark per person in `who`: a small square in their
/// color (the source marker is a dot), the first centered at `first`, each
/// next `step` further (negative: to the left). Hovered, it names them.
pub(crate) fn editing_marks(ui: &Ui, first: Pos2, step: f32, id: egui::Id, who: &[Collaborator]) {
    use bae_ui::a11y::Accessible as _;
    for (i, c) in who.iter().enumerate() {
        let at = first + vec2(step * i as f32, 0.0);
        let square = Rect::from_center_size(at, vec2(7.0, 7.0));
        ui.painter().rect_filled(square, 1.0, c.color);
        ui.painter().rect_stroke(
            square,
            1.0,
            Stroke::new(1.0, Color32::from_black_alpha(140)),
            egui::StrokeKind::Outside,
        );
        let tip = editing_tip(&c.name);
        ui.interact(
            Rect::from_center_size(at, vec2(10.0, 14.0)),
            id.with(("editing", i)),
            Sense::hover(),
        )
        .on_hover_text(tip.clone())
        .labeled(egui::WidgetType::Image, &tip);
    }
}

/// Text on a collaborator's color: dark on light colors, white on dark ones.
fn ink_on(c: Color32) -> Color32 {
    let luma = 0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b());
    if luma > 150.0 {
        color::PANEL_DARK_TEXT
    } else {
        Color32::WHITE
    }
}

/// A name tag ending at `right` (its vertical center): their name on their
/// color. Returns its rect.
fn tag(p: &Painter, right: Pos2, name: &str, c: Color32) -> Rect {
    let galley = p.layout_no_wrap(name.to_owned(), theme::small(), ink_on(c));
    let size = galley.size() + vec2(8.0, 2.0);
    let rect = Rect::from_min_size(pos2(right.x - size.x, right.y - size.y / 2.0), size);
    p.rect_filled(rect, 3.0, c);
    p.galley(rect.min + vec2(4.0, 1.0), galley, ink_on(c));
    rect
}

/// A row someone works on: outlined in the first one's color, everyone's
/// name tag at its right end.
pub(crate) fn mark_row(p: &Painter, rect: Rect, people: &[&Collaborator]) {
    let Some(first) = people.first() else {
        return;
    };
    p.rect_stroke(
        rect.shrink(0.5),
        0.0,
        Stroke::new(1.5, first.color),
        egui::StrokeKind::Inside,
    );
    let mut right = pos2(rect.right() - 4.0, rect.center().y);
    for c in people {
        let r = tag(p, right, &c.name, c.color);
        right.x = r.left() - 3.0;
    }
}

/// A layer someone selected in the viewer: its box in their color, their
/// name above its top corner.
pub(crate) fn mark_quad(p: &Painter, quad: [Pos2; 4], c: &Collaborator) {
    p.add(egui::Shape::closed_line(
        quad.to_vec(),
        Stroke::new(1.5, c.color),
    ));
    let top = quad
        .iter()
        .copied()
        .min_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)))
        .unwrap();
    let galley_w = p
        .layout_no_wrap(c.name.clone(), theme::small(), Color32::WHITE)
        .size()
        .x;
    tag(
        p,
        pos2(top.x + galley_w + 8.0, top.y - 9.0),
        &c.name,
        c.color,
    );
}

/// Dots in the colors of the people who have `comp` open, ending at
/// `right` (Project panel rows).
pub(crate) fn dots(p: &Painter, right: Pos2, people: &[Collaborator], comp: &PrimPath) {
    let mut x = right.x - 3.5;
    for c in people.iter().filter(|c| c.open.contains(comp)) {
        p.circle_filled(pos2(x, right.y), 3.0, c.color);
        x -= 8.0;
    }
}

/// The colors of the people who have `comp` open (comp tabs).
pub(crate) fn tab_marks(resources: &bae_app::Resources, comp: &PrimPath) -> Vec<Color32> {
    others(resources)
        .iter()
        .filter(|c| c.open.contains(comp))
        .map(|c| c.color)
        .collect()
}

/// The comp `path` is in (itself for a comp).
fn comp_of(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    let mut p = Some(path.clone());
    while let Some(at) = p {
        if stage.prim(&at).is_some_and(|v| v.is_a(&PrimType::COMP)) {
            return Some(at);
        }
        p = at.parent();
    }
    None
}

/// Where someone is, as the Collaborators panel says it: "Comp 1 ▸ Text 3 ▸
/// Transform ▸ Position", "Effect Controls: Gaussian Blur ▸ Blurriness",
/// "Comp 1 ▸ Text 3", "Comp 1", "On “Client A”" (another branch); empty when
/// nothing tells.
pub(crate) fn location(stage: &Stage, c: &Collaborator) -> String {
    if let Some(line) = &c.elsewhere {
        return tr("On “{name}”").replace("{name}", line);
    }
    let name = |p: &PrimPath| query::display_name_of(stage, p);
    if let Some((path, attr)) = &c.property
        && let Some(layer) = query::owning_layer(stage, path)
    {
        let prop = crate::props::prop_label(stage, path, attr).unwrap_or_else(|| attr.clone());
        if path != &layer {
            // An effect's (or other group's) parameter.
            let group = format!("{} ▸ {prop}", name(path));
            if c.panel.as_deref() == Some("effect_controls") {
                return tr("Effect Controls: {name}").replace("{name}", &group);
            }
            return [
                comp_of(stage, &layer).map(|p| name(&p)),
                Some(name(&layer)),
                Some(group),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ▸ ");
        }
        let mut parts: Vec<String> = comp_of(stage, &layer)
            .map(|p| name(&p))
            .into_iter()
            .collect();
        parts.push(name(&layer));
        if attr.starts_with("transform:") {
            parts.push(tr("Transform").to_owned());
        }
        parts.push(prop);
        return parts.join(" ▸ ");
    }
    if let Some(layer) = c.selection.first() {
        let mut parts: Vec<String> = comp_of(stage, layer)
            .map(|p| name(&p))
            .into_iter()
            .collect();
        parts.push(name(layer));
        return parts.join(" ▸ ");
    }
    c.playhead
        .as_ref()
        .map_or_else(String::new, |(comp, _)| name(comp))
}

/// Go where `c` is: their comp at their time, their layers selected, their
/// property revealed in the Timeline.
pub(crate) fn jump(cx: &mut PanelContext<'_>, session: &SharedSession, c: &Collaborator) {
    let stage = cx.stage;
    let mut s = session.lock();
    if let Some((comp, time)) = &c.playhead
        && let Some(info) = query::comp_info(stage, comp)
    {
        s.open_comp(comp);
        s.set_time(&info, *time);
    }
    let comp = s.active_comp.clone();
    s.selected_layers = c
        .selection
        .iter()
        .filter(|l| comp.as_ref().is_some_and(|comp| comp.is_prefix_of(l)))
        .cloned()
        .collect();
    if let Some((path, attr)) = &c.property
        && let Some(layer) = query::owning_layer(stage, path)
    {
        s.selected_props = vec![(path.clone(), attr.clone())];
        s.reveal
            .insert(layer, Reveal::Props(vec![(path.clone(), attr.clone())]));
    }
    drop(s);
    cx.open_panel("timeline");
}

/// Keep the view on the followed collaborator's comp and time (the shell
/// calls it every frame, `escape`: Esc was pressed with nothing else taking
/// it). Following stops, as in Figma, when the user goes elsewhere on their
/// own: moves the time or opens another comp (anything but this following
/// changed what [`Session::follow_view`](crate::session::Session) recorded),
/// or presses Esc.
pub fn follow(session: &SharedSession, stage: &Stage, collaborators: &Collaborators, escape: bool) {
    let mut s = session.lock();
    let Some(id) = collaborators.following() else {
        s.follow_view = None;
        return;
    };
    let moved = s
        .follow_view
        .as_ref()
        .is_some_and(|(comp, time)| s.active_comp.as_ref() != Some(comp) || s.time(comp) != *time);
    if escape || moved {
        s.follow_view = None;
        drop(s);
        collaborators.follow(None);
        return;
    }
    let people = collaborators.get();
    let Some((comp, time)) = people
        .iter()
        .find(|c| c.id == id)
        .and_then(|c| c.playhead.clone())
    else {
        return;
    };
    let Some(info) = query::comp_info(stage, &comp) else {
        return;
    };
    if s.active_comp.as_ref() != Some(&comp) {
        s.open_comp(&comp);
    }
    if s.time(&comp) != time {
        s.set_time(&info, time);
    }
    let now = s.time(&comp);
    s.follow_view = Some((comp, now));
}

/// Follow `c` (go where they are, then keep the view on theirs), or stop
/// following them if this already does: their Follow button, their face in
/// the toolbar.
pub(crate) fn toggle_follow(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    collaborators: &Collaborators,
    c: &Collaborator,
) {
    if collaborators.following().as_deref() == Some(c.id.as_str()) {
        collaborators.follow(None);
        return;
    }
    jump(cx, session, c);
    session.lock().follow_view = None;
    collaborators.follow(Some(c.id.clone()));
}

/// The viewer while following someone: a frame in their color around
/// `area` and, at its top, "Following Alex · Press Esc or click here to
/// stop" (a click stops).
pub(crate) fn follow_bar(ui: &Ui, cx: &PanelContext<'_>, area: Rect) {
    let Some(collaborators) = cx.resources.get::<Collaborators>() else {
        return;
    };
    let Some(id) = collaborators.following() else {
        return;
    };
    let people = collaborators.get();
    let Some(c) = people.iter().find(|c| c.id == id) else {
        return;
    };
    ui.painter().rect_stroke(
        area.shrink(1.0),
        0.0,
        Stroke::new(2.0, c.color),
        egui::StrokeKind::Inside,
    );
    let text = tr("Following {name} · Press Esc or click here to stop").replace("{name}", &c.name);
    let font = theme::small();
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font, ink_on(c.color));
    let size = galley.size() + vec2(16.0, 6.0);
    let bar = Rect::from_center_size(pos2(area.center().x, area.top() + 2.0 + size.y / 2.0), size);
    let resp = ui
        .interact(bar, ui.id().with("follow_bar"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, &text);
    let p = ui.painter();
    p.rect_filled(bar, 3.0, c.color);
    p.galley(bar.center() - galley.size() / 2.0, galley, ink_on(c.color));
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(FOLLOW_BAR_TEST), bar));
    if resp.clicked() {
        collaborators.follow(None);
    }
}

/// Where [`follow_bar`] drew its bar (tests read it from the context's data).
#[cfg(test)]
pub(crate) const FOLLOW_BAR_TEST: &str = "presence.follow_bar.rect";

/// Go where a collaborator is, once: `{id}` (their [`Collaborator::id`]).
pub const GO_TO: &str = "presence.go_to";

/// Follow a collaborator, or stop following them ([`toggle_follow`]; a
/// face in the toolbar): `{id}`.
pub const FOLLOW: &str = "presence.follow";

/// Faces in the toolbar at most; with more people the last says "+N".
const MAX_FACES: usize = 5;
/// A face's diameter, and the gap between two.
const FACE: f32 = 22.0;
const FACE_GAP: f32 = 4.0;
/// The width [`faces`] needs for one face (its margin and the face).
pub const ONE_FACE_W: f32 = 8.0 + FACE;

/// The letter on someone's face: a Chinese name's first character, another
/// name's first letter in capitals.
pub(crate) fn initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// The others on the shared project as faces in the toolbar, in `ui` laid
/// out right to left (left of the sharing status): each a circle in their
/// color with [`initial`], their name and [`location`] on hover and for
/// screen readers, a click follows them ([`FOLLOW`], again: stops). More than
/// [`MAX_FACES`] people, or fewer faces than that fit: the last one says
/// "+N" (a click opens Window ▸ Collaborators). Nothing without others, or
/// without room for one face (a narrow window: the tools before it give way
/// first, as for the status). Returns what a click runs.
pub fn faces(ui: &mut Ui, resources: &bae_app::Resources, stage: &Stage) -> Option<Invocation> {
    let people = others(resources);
    let room = ((ui.available_width() - 8.0 + FACE_GAP) / (FACE + FACE_GAP)).floor();
    let fit = (room.max(0.0) as usize).min(MAX_FACES);
    if people.is_empty() || fit == 0 {
        return None;
    }
    let shown = if people.len() > fit {
        fit - 1
    } else {
        people.len()
    };
    let rest = &people[shown..];
    ui.add_space(8.0);
    ui.spacing_mut().item_spacing.x = FACE_GAP;
    let mut out = None;
    // Right to left: "+N" first, then the faces from the last to the first.
    if !rest.is_empty() {
        let text = format!("+{}", rest.len());
        let names: Vec<&str> = rest.iter().map(|c| c.name.as_str()).collect();
        let resp = face(ui, color::DIVIDER, &text, &names.join(", "));
        if resp.on_hover_text(names.join("\n")).clicked() {
            out = Some(Invocation::with_params(
                bae_ui::action::ids::OPEN_PANEL,
                serde_json::json!({ "id": "collaborators" }),
            ));
        }
    }
    for c in people[..shown].iter().rev() {
        let place = location(stage, c);
        let (said, tip) = if place.is_empty() {
            (c.name.clone(), c.name.clone())
        } else {
            (
                format!("{} {place}", c.name),
                format!("{}\n{place}", c.name),
            )
        };
        let resp = face(ui, c.color, &initial(&c.name), &said);
        if resp.on_hover_text(tip).clicked() {
            out = Some(Invocation::with_params(
                FOLLOW,
                serde_json::json!({ "id": c.id }),
            ));
        }
    }
    out
}

/// One face: a circle in `fill` with `text` on it, announced as `said`.
fn face(ui: &mut Ui, fill: Color32, text: &str, said: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(FACE, FACE), Sense::click());
    let p = ui.painter();
    p.circle_filled(rect.center(), FACE / 2.0, fill);
    if resp.hovered() {
        p.circle_stroke(
            rect.center(),
            FACE / 2.0 - 0.75,
            Stroke::new(1.5, color::TEXT_STRONG),
        );
    }
    let font = theme::bold(ui.ctx(), theme::metrics::SMALL_FONT_SIZE).unwrap_or_else(theme::small);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        ink_on(fill),
    );
    bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, said)
}

/// Runs [`GO_TO`] and [`FOLLOW`] (a face clicked in the toolbar) whichever
/// panel has focus.
#[derive(Debug, Default)]
pub(crate) struct PresenceActions;

impl bae_ui::ActionHandler for PresenceActions {
    fn actions(&self) -> Vec<String> {
        vec![GO_TO.to_owned(), FOLLOW.to_owned()]
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id != GO_TO && inv.id != FOLLOW {
            return false;
        }
        let id = inv.id_param().unwrap_or_default();
        let people = others(cx.resources);
        let Some(c) = people.iter().find(|c| c.id == id) else {
            return true;
        };
        let session = crate::common::session(cx.resources);
        if inv.id == FOLLOW {
            if let Some(collaborators) = cx.resources.get::<Collaborators>().cloned() {
                toggle_follow(cx, &session, &collaborators, c);
            }
        } else {
            jump(cx, &session, c);
        }
        true
    }
}

/// Window ▸ Collaborators (`"collaborators"`).
#[derive(Default)]
pub(crate) struct CollaboratorsPanel;

const ROW_H: f32 = 38.0;

impl Panel for CollaboratorsPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(collaborators) = cx.resources.get::<Collaborators>().cloned() else {
            return;
        };
        let session = crate::common::session(cx.resources);
        let people = collaborators.get();
        let following = collaborators.following();
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                if people.is_empty() {
                    ui.label(
                        egui::RichText::new(tr(
                            "Nobody else is working on this project. Share it with File > Collaborate.",
                        ))
                        .color(color::TEXT_DIM),
                    );
                    return;
                }
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for c in people.iter() {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(rect, 0.0, color::HOVER);
                    }
                    p.circle_filled(pos2(rect.left() + 8.0, rect.top() + 12.0), 5.0, c.color);
                    let bold = theme::bold(ui.ctx(), theme::metrics::FONT_SIZE)
                        .unwrap_or_else(theme::body);
                    p.text(
                        pos2(rect.left() + 20.0, rect.top() + 12.0),
                        Align2::LEFT_CENTER,
                        &c.name,
                        bold,
                        color::TEXT_STRONG,
                    );
                    let place = location(cx.stage, c);
                    let follow_w = 84.0;
                    p.with_clip_rect(rect.with_max_x(rect.right() - follow_w)).text(
                        pos2(rect.left() + 20.0, rect.top() + 28.0),
                        Align2::LEFT_CENTER,
                        &place,
                        theme::small(),
                        color::TEXT,
                    );
                    let text = format!("{} {place}", c.name);
                    let resp = bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, &text);
                    let button = Rect::from_min_max(
                        pos2(rect.right() - follow_w, rect.top() + 6.0),
                        pos2(rect.right() - 4.0, rect.top() + 26.0),
                    );
                    let on = following.as_deref() == Some(c.id.as_str());
                    let pressed = follow_button(ui, button, c, on).clicked();
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new((FOLLOW_BUTTON_TEST, c.id.as_str())), button)
                    });
                    if pressed {
                        toggle_follow(cx, &session, &collaborators, c);
                    } else if resp.clicked() {
                        jump(cx, &session, c);
                    }
                    resp.on_hover_text(tr("Click to go where they are."));
                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom() - 0.5,
                        Stroke::new(1.0, color::SEPARATOR),
                    );
                }
            });
    }
}

/// Where a row's Follow button is (tests read it from the context's data,
/// keyed with the collaborator's id).
#[cfg(test)]
pub(crate) const FOLLOW_BUTTON_TEST: &str = "presence.follow_button.rect";

/// A row's Follow button: "Follow", or "Following" filled with their color
/// while this follows them.
fn follow_button(ui: &Ui, rect: Rect, c: &Collaborator, on: bool) -> egui::Response {
    let label = if on { tr("Following") } else { tr("Follow") };
    let resp = ui.interact(
        rect,
        ui.id().with(("follow", c.id.as_str())),
        Sense::click(),
    );
    let p = ui.painter();
    let (fill, ink) = if on {
        (c.color, ink_on(c.color))
    } else if resp.hovered() {
        (color::HOVER, color::TEXT_STRONG)
    } else {
        (Color32::TRANSPARENT, color::TEXT)
    };
    p.rect_filled(rect, 3.0, fill);
    if !on {
        p.rect_stroke(
            rect,
            3.0,
            Stroke::new(1.0, color::DIVIDER),
            egui::StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::small(),
        ink,
    );
    let said = format!("{label} {}", c.name);
    bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, &said)
}

/// Chinese strings.
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Collaborators", "协作者"),
    ("Follow", "跟随"),
    ("Following", "正在跟随"),
    (
        "Following {name} · Press Esc or click here to stop",
        "正在跟随 {name} · 按 Esc 或点这里停止",
    ),
    ("Effect Controls: {name}", "效果控件：{name}"),
    ("On “{name}”", "在“{name}”上"),
    ("Click to go where they are.", "点按以转到对方所在的位置。"),
    (
        "Nobody else is working on this project. Share it with File > Collaborate.",
        "没有其他人在编辑此项目。可以用“文件 > 协作”共享它。",
    ),
];

/// The property rows a panel drew this frame ([`property_row`]).
#[derive(Clone, Default)]
struct Rows(Vec<(PrimPath, String, Rect)>);

fn rows_id(cx: &PanelContext<'_>) -> egui::Id {
    egui::Id::new(("pointer_rows", cx.panel.0.as_str()))
}

/// A property's row in a panel this frame (`rect`: the whole row), for the
/// pointers on it ([`row_pointers`]).
pub(crate) fn property_row(
    ui: &Ui,
    cx: &PanelContext<'_>,
    path: &PrimPath,
    attr: &str,
    rect: Rect,
) {
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Rows>(rows_id(cx)).0.push((
            path.clone(),
            attr.to_owned(),
            rect,
        ));
    });
}

/// Where a pointer on a property's row points: the middle of the row.
fn on_row(rows: &[(PrimPath, String, Rect)], path: &PrimPath, attr: &str) -> Option<Pos2> {
    rows.iter()
        .find(|(p, a, _)| p == path && a == attr)
        .map(|(_, _, r)| pos2(r.center().x, r.center().y))
}

/// Turns a point of a panel into where it is ([`row_pointers`]).
pub(crate) type Locate<'a> = &'a dyn Fn(Pos2) -> Option<bae_ui::pointers::PointerAt>;
/// Puts a pointer at a place of a panel ([`row_pointers`]).
pub(crate) type Place<'a> = &'a dyn Fn(&bae_ui::pointers::PointerAt) -> Option<Pos2>;

/// After a panel drew its rows ([`property_row`]): this user's pointer over
/// one of them, for the others (`mine` turns a point into where it is; a
/// property's row by default), and everyone's pointers on them, gliding
/// from row to row (`place` puts the panel's own kinds of places, e.g. the
/// Timeline's rows at a time; property rows are placed by default).
/// Returns where they were drawn.
pub(crate) fn row_pointers(
    ui: &Ui,
    cx: &PanelContext<'_>,
    mine: Option<Locate<'_>>,
    place: Option<Place<'_>>,
) -> Vec<(String, Pos2)> {
    use bae_ui::pointers::{PointerAt, Pointers, Trail};
    let rows = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<Rows>(rows_id(cx)))
        .unwrap_or_default()
        .0;
    let clip = ui.clip_rect();
    let session = crate::common::session(cx.resources);
    let hover = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| clip.contains(*p) && ui.rect_contains_pointer(clip));
    let at = hover.and_then(|p| match mine {
        Some(mine) => mine(p),
        None => rows
            .iter()
            .find(|(_, _, r)| r.contains(p))
            .map(|(path, attr, _)| PointerAt::Property {
                path: path.clone(),
                attr: attr.clone(),
            }),
    });
    {
        let mut s = session.lock();
        match at {
            Some(at) => s.my_pointer = Some((cx.panel.clone(), at)),
            None => {
                if s.my_pointer.as_ref().is_some_and(|(id, _)| id == cx.panel) {
                    s.my_pointer = None;
                }
            }
        }
    }
    let all = Pointers::of(cx.resources);
    let targets: Vec<(Pos2, &bae_ui::pointers::Pointer)> = all
        .iter()
        .filter_map(|p| {
            let at = match &p.at {
                PointerAt::Property { path, attr } => on_row(&rows, path, attr),
                _ => None,
            }
            .or_else(|| place.and_then(|place| place(&p.at)))?;
            Some((at, p))
        })
        .collect();
    let id = egui::Id::new(("pointer_trail", cx.panel.0.as_str()));
    let mut trail: Trail = ui.ctx().data_mut(|d| d.remove_temp(id)).unwrap_or_default();
    let (drawn, busy) = trail.update(std::time::Instant::now(), &targets);
    ui.ctx().data_mut(|d| d.insert_temp(id, trail));
    let painter = ui.painter().with_clip_rect(clip);
    for d in &drawn {
        bae_ui::pointers::paint(&painter, d);
    }
    if busy {
        ui.ctx().request_repaint();
    }
    let drawn: Vec<(String, Pos2)> = drawn.into_iter().map(|d| (d.id, d.pos)).collect();
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("pointer_drawn", cx.panel.0.as_str())),
            drawn.clone(),
        );
    });
    drawn
}
