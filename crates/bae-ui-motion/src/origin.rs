//! Where a property's value comes from, when it is not up to the user: a
//! sublayer stronger than their edit target decides it. A small marker after
//! the property's name says so (Timeline, Effect Controls, Properties);
//! hovered, it names the sublayer. Editing the property then takes an agent's proposal over,
//! or stays hidden under anyone else's sublayer (`docs/spec/data-model.md`
//! §5 "用户接手").

use bae_model::{PrimPath, Stage, SublayerId};
use bae_ui::a11y::Accessible;
use bae_ui::i18n::tr;
use bae_ui::theme::color;
use egui::{Color32, Id, Pos2, Rect, Response, Sense, Ui, pos2, vec2};

/// Marker of a sublayer that is not a proposal (yellow, as warnings).
const COVERED: Color32 = Color32::from_rgb(0xf2, 0xc2, 0x2e);

/// The sublayer stronger than the edit target that decides `path`.`attr`, if
/// one does.
pub fn decided_above(stage: &Stage, path: &PrimPath, attr: &str) -> Option<SublayerId> {
    let source = stage.prim(path)?.attr_source(attr)?;
    let stack = stage.layer_stack();
    let at = |id: &SublayerId| stack.iter().position(|s| s == id);
    (at(source)? < at(stage.edit_target())?).then(|| source.clone())
}

/// What the marker says when hovered.
pub fn tip(layer: &SublayerId) -> String {
    let text = if layer.is_agent_proposal() {
        "Set by “{layer}”, a proposal: editing it takes it over"
    } else {
        "Set by “{layer}”: what you change here stays hidden under it"
    };
    tr(text).replace("{layer}", layer.as_str())
}

/// Paints the marker centred at `at` and shows [`tip`] while it is hovered.
pub fn marker(ui: &mut Ui, at: Pos2, id: Id, layer: &SublayerId) -> Response {
    let rect = Rect::from_center_size(at, vec2(10.0, 14.0));
    let fill = if layer.is_agent_proposal() {
        color::ACCENT
    } else {
        COVERED
    };
    ui.painter().circle_filled(at, 3.0, fill);
    let tip = tip(layer);
    ui.interact(rect, id, Sense::hover())
        .on_hover_text(tip.clone())
        .labeled(egui::WidgetType::Image, &tip)
}

/// A property's name clipped to `rect` (a name column), with its marks at
/// the column's right end: the source marker when a sublayer above the edit
/// target decides the property, and to its left an editing mark per person
/// changing it right now (Effect Controls, Properties).
pub(crate) fn name_with_marker(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    text_color: Color32,
    cx: &bae_ui::PanelContext<'_>,
    path: &PrimPath,
    attr: &str,
) {
    crate::presence::property_row(ui, cx, path, attr, rect);
    let marks = Marks::of(cx, path, attr);
    bae_ui::widgets::clipped_text(
        ui.painter(),
        pos2(rect.left(), rect.center().y),
        text,
        bae_ui::theme::body(),
        text_color,
        (rect.width() - marks.width()).max(0.0),
    );
    marks.paint_at_end(ui, rect, path, attr);
}

/// What marks a property's name gets: whose sublayer decides it (above the
/// edit target) and who else is changing it now.
pub(crate) struct Marks {
    pub by: Option<SublayerId>,
    pub editors: Vec<bae_ui::presence::Collaborator>,
}

impl Marks {
    pub(crate) fn of(cx: &bae_ui::PanelContext<'_>, path: &PrimPath, attr: &str) -> Self {
        Marks {
            by: decided_above(cx.stage, path, attr),
            editors: crate::presence::changing(cx.resources, path, attr),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.by.is_none() && self.editors.is_empty()
    }

    /// The width they take at the end of a name column.
    pub(crate) fn width(&self) -> f32 {
        let n = usize::from(self.by.is_some()) + self.editors.len();
        n as f32 * crate::presence::EDITING_MARK_STEP
    }

    /// At the right end of a name column `rect`: the source marker last,
    /// the editing marks before it.
    pub(crate) fn paint_at_end(&self, ui: &mut Ui, rect: Rect, path: &PrimPath, attr: &str) {
        let id = ui.id().with(("origin", path.as_str(), attr));
        let mut at = pos2(rect.right() - 5.0, rect.center().y);
        if let Some(by) = &self.by {
            marker(ui, at, id, by);
            at.x -= crate::presence::EDITING_MARK_STEP;
        }
        crate::presence::editing_marks(
            ui,
            at,
            -crate::presence::EDITING_MARK_STEP,
            id,
            &self.editors,
        );
    }

    /// After a name ending at `x`: the source marker first, the editing
    /// marks after it (the Timeline), none past `limit`.
    pub(crate) fn paint_after(&self, ui: &mut Ui, x: f32, cy: f32, limit: f32, id: Id) {
        let mut at = pos2(x.min(limit), cy);
        if let Some(by) = &self.by {
            marker(ui, at, id, by);
            at.x = (at.x + crate::presence::EDITING_MARK_STEP).min(limit);
        }
        crate::presence::editing_marks(
            ui,
            at,
            crate::presence::EDITING_MARK_STEP,
            id,
            &self.editors,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry};
    use serde_json::json;

    /// Only a sublayer stronger than the edit target counts.
    #[test]
    fn only_stronger_sublayers_decide_above_the_edit_target() {
        let reg = CommandRegistry::with_builtins();
        let user = AuthorId::new("user:a").unwrap();
        let mut stage = Stage::new();
        let path = PrimPath::new("/c").unwrap();
        let set = |stage: &mut Stage, attr: &str| {
            reg.execute(
                stage,
                &user,
                "attr.set",
                json!({"path": "/c", "attr": attr, "value": {"type": "float", "value": 1.0}}),
            )
            .unwrap();
        };
        reg.execute(
            &mut stage,
            &user,
            "prim.create",
            json!({"path": "/c", "prim_type": "Layer"}),
        )
        .unwrap();
        set(&mut stage, "opacity");
        let anim = SublayerId::new("anim/shot").unwrap();
        let agent = SublayerId::new("agent/claude").unwrap();
        stage.create_sublayer(anim.clone(), 0).unwrap();
        stage.create_sublayer(agent.clone(), 0).unwrap();
        stage.set_edit_target(&anim).unwrap();
        set(&mut stage, "rotation");
        stage.set_edit_target(&agent).unwrap();
        set(&mut stage, "scale_x");
        stage.set_edit_target(&SublayerId::root()).unwrap();

        assert_eq!(decided_above(&stage, &path, "opacity"), None);
        assert_eq!(decided_above(&stage, &path, "rotation"), Some(anim.clone()));
        assert_eq!(decided_above(&stage, &path, "scale_x"), Some(agent.clone()));
        assert_eq!(decided_above(&stage, &path, "unset"), None);
        // From the colleague's sublayer, only the proposal is above.
        stage.set_edit_target(&anim).unwrap();
        assert_eq!(decided_above(&stage, &path, "rotation"), None);
        assert_eq!(decided_above(&stage, &path, "scale_x"), Some(agent.clone()));

        assert!(tip(&agent).contains("“agent/claude”"));
        assert!(tip(&anim).contains("hidden"));
    }
}
