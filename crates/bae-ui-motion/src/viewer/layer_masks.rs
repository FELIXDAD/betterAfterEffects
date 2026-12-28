//! The masks of the layer in a Layer panel, edited there as in the Composition
//! panel (AE): their points with the Selection tool, new ones with the shape and
//! pen tools, their feather. The composition given is the layer alone, in its own
//! space, so what is drawn there lands where it was drawn, however the layer is
//! turned or scaled in its composition.

use bae_anim::EvaluatedComp;
use bae_anim::glam::DVec2;
use bae_model::{BezierPath, PrimPath};
use bae_motion::query::CompInfo;
use bae_ui::PanelContext;
use egui::{Key, Ui};

use super::path_edit::{Hit, PathDrag, VertexSelection};
use super::{feather_tool, overlay, path_edit, pen_tool, select_tool, shape_tool};
use crate::render::View;
use crate::session::SharedSession;
use crate::tools::{Tool, cursor};

#[derive(Default)]
pub(crate) struct LayerMasks {
    select: select_tool::SelectState,
    pen: pen_tool::PenState,
    shape: Option<shape_tool::ShapeDrag>,
    feather: feather_tool::FeatherState,
    /// The arrow keys' moves so far: one undo step when they come up.
    nudge: Option<(PathDrag, DVec2)>,
    eval: crate::common::EvalCache,
}

impl LayerMasks {
    /// Whether `tool` edits masks here.
    pub(crate) fn takes(tool: Tool) -> bool {
        tool == Tool::Selection || tool.is_shape() || tool.is_pen()
    }

    /// Something is being dragged: the keys belong to it.
    pub(crate) fn busy(&self) -> bool {
        self.shape.is_some() || self.pen.busy() || self.select.busy()
    }

    /// `comp` with what is being dragged as it is now.
    pub(crate) fn show_edit(&self, comp: &mut EvaluatedComp) {
        let mut edited: Vec<(PrimPath, BezierPath)> = self.select.path_previews();
        if edited.is_empty() {
            edited.extend(self.pen.path_preview().or(self.feather.path_preview()));
        }
        if edited.is_empty()
            && let Some((nudge, _)) = &self.nudge
        {
            edited = nudge.previews();
        }
        for (prim, path) in &edited {
            overlay::apply_path_preview(comp, prim, path);
        }
    }

    /// Leaves what is being drawn or dragged as it was.
    pub(crate) fn cancel(&mut self) {
        if self.busy() {
            let vertices = std::mem::take(&mut self.select.vertices);
            *self = Self::default();
            self.select.vertices = vertices;
        }
    }

    /// One frame of `tool` over the picture of `layer`, which `comp` is of and shows
    /// all masks of; `resp`: of the picture's area.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        comp: &EvaluatedComp,
        view: &View,
        layer: &PrimPath,
        tool: Tool,
    ) {
        let on = Some(layer);
        self.select.masks_of = on.cloned();
        let arrows = [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
        ];
        let held = ui.input(|i| arrows.iter().any(|k| i.key_down(*k)));
        if !held
            && let Some((nudge, _)) = self.nudge.take()
            && nudge.changed()
        {
            nudge.commit(cx, session, info);
        }
        let painter = ui.painter_at(resp.rect);
        // As in the Composition panel: Cmd/Ctrl makes the pen the Selection tool, and
        // with Alt/Option the Selection tool the pen over a path.
        let (command, alt) = ui.input(|i| (i.modifiers.command, i.modifiers.alt));
        let over_path = || {
            let paths = self.paths(cx, comp, view);
            let over = resp.hover_pos().and_then(|p| overlay::hit(&paths, view, p));
            over.is_some()
        };
        let tool = if tool.is_pen() && command && !self.pen.busy() {
            Tool::Selection
        } else if tool == Tool::Selection
            && (self.pen.busy() || command && alt && !self.select.busy() && over_path())
        {
            Tool::Pen
        } else {
            tool
        };
        let color = session.lock().info.color;
        shape_tool::frame(
            &mut self.shape,
            ui,
            resp,
            cx,
            session,
            info,
            comp,
            view,
            tool,
            color,
            on,
        );
        if let Some(drag) = &self.shape {
            drag.paint(&painter, view);
        }
        let pen = pen_tool::frame(
            &mut self.pen,
            ui,
            resp,
            cx,
            session,
            info,
            comp,
            view,
            tool,
            &painter,
            on,
        );
        feather_tool::frame(
            &mut self.feather,
            ui,
            resp,
            cx,
            session,
            info,
            comp,
            view,
            tool,
            &painter,
            on,
        );
        let select = select_tool::frame(
            &mut self.select,
            ui,
            resp,
            cx,
            session,
            info,
            comp,
            view,
            tool,
            &painter,
            &mut self.eval,
        );
        if resp.hovered()
            && let Some(pos) = resp.hover_pos()
        {
            let hover = cursor::Hover {
                alt,
                dragging: false,
            };
            let shown = pen.as_ref().map_or(tool, |p| p.tool);
            match select {
                Some(icon) => ui.ctx().set_cursor_icon(icon),
                None => cursor::show(ui, &painter, pos, cursor::for_tool(shown, hover)),
            }
            if pen.is_some_and(|p| p.close) {
                cursor::close_mark(&painter, pos);
            }
        }
    }

    /// The masks of the layer that can be edited.
    fn paths(
        &self,
        cx: &PanelContext<'_>,
        comp: &EvaluatedComp,
        view: &View,
    ) -> Vec<overlay::EditablePath> {
        let layers = self.select.masks_of.as_slice();
        overlay::editable_paths(cx.stage, comp, layers, None, Some(view))
    }

    /// An arrow key: the points selected, else the masks selected whole, move by `d`
    /// layer pixels. `false`: none is.
    pub(crate) fn nudge(
        &mut self,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        comp: &EvaluatedComp,
        view: &View,
        d: DVec2,
    ) -> bool {
        if let Some((nudge, so_far)) = &mut self.nudge {
            *so_far += d;
            nudge.update(*so_far, false);
            return true;
        }
        let paths = self.paths(cx, comp, view);
        let masks = select_tool::whole_masks(cx.stage, &session.lock(), &paths);
        let moved = match self.select.vertices.is_empty() {
            true => masks.first(),
            false => self.select.vertices.prim.as_ref(),
        };
        let Some(path) = moved.and_then(|m| paths.iter().find(|p| &p.prim == m)) else {
            return false;
        };
        let selection = VertexSelection {
            masks: masks.clone(),
            ..self.select.vertices.clone()
        };
        let others = paths.iter().filter(|p| masks.contains(&p.prim));
        let at = Hit::Vertex { path: 0, index: 0 };
        let mut nudge = PathDrag::new(path.clone(), at, &selection, DVec2::ZERO)
            .with_others(others.cloned().collect());
        nudge.update(d, false);
        self.nudge = Some((nudge, d));
        true
    }

    /// Edit ▸ Clear with points selected. `false`: none is.
    pub(crate) fn delete(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &SharedSession,
        info: &CompInfo,
        comp: &EvaluatedComp,
        view: &View,
    ) -> bool {
        if self.select.vertices.is_empty() {
            return false;
        }
        let paths = self.paths(cx, comp, view);
        let done = path_edit::delete(cx, session, info, &paths, &self.select.vertices);
        if done {
            self.select.vertices.clear();
        }
        done
    }

    /// Select All, Deselect All and the next or previous mask. `false`: there is
    /// nothing of the masks to do.
    pub(crate) fn select(
        &mut self,
        id: &str,
        cx: &PanelContext<'_>,
        session: &SharedSession,
        comp: &EvaluatedComp,
        view: &View,
    ) -> bool {
        use crate::actions::ids;
        let paths = self.paths(cx, comp, view);
        let vertices = &mut self.select.vertices;
        match id {
            ids::SELECT_ALL => select_tool::select_all(cx.stage, session, vertices, &paths),
            ids::DESELECT_ALL => select_tool::deselect_paths(cx.stage, session, vertices, &paths),
            super::SELECT_NEXT_MASK | super::SELECT_PREVIOUS_MASK => {
                let next = id == super::SELECT_NEXT_MASK;
                select_tool::step_mask(cx.stage, session, vertices, &paths, next)
            }
            _ => false,
        }
    }
}
