//! Cross-workspace actions keep the project path, including any subtree selected.
use super::*;
use egui::{Event, Id, LayerId, Order, Stroke, StrokeKind};

pub(in crate::workbench) fn take(ctx: &Context) -> Vec<PathBuf> {
    let mut files = Vec::new();
    ctx.input_mut(|i| {
        i.raw.dropped_files.retain(|f| {
            let path = f.path();
            let known = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["psd", "psb", "ai", "svg", "pdf", "png"]
                    .iter()
                    .any(|k| e.eq_ignore_ascii_case(k))
            });
            if known {
                files.push(path.to_owned());
            }
            !known
        });
    });
    files
}

fn target(panel: &str) -> Option<&'static str> {
    match panel {
        "composition" | "timeline" => Some("composition"),
        "edit_program" | "edit_timeline" | "grade.clips" => Some("edit"),
        "edit_source" => Some("monitor"),
        "canvas" | "ps.canvas" | "ai.layers" | "ps.layers" | "ai.artboards" => Some("document"),
        "project" | "edit_project" | "grade.pool" | "blend.objects" => Some("project"),
        _ => None,
    }
}

impl Workbench {
    pub(in crate::workbench) fn dropped(
        &mut self,
        ctx: &Context,
        cx: &WorkbenchContext<'_>,
        files: Vec<PathBuf>,
    ) {
        if files.is_empty() && !ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            return;
        }
        let Some(suite) = cx.resources.get::<Suite>() else {
            return;
        };
        let hit = ctx.pointer_latest_pos().and_then(|pos| {
            self.dock
                .suite_paint
                .as_ref()?
                .iter()
                .find(|f| f.rect.contains(pos))
        });
        let destination = hit.and_then(|f| target(f.panel.kind()));
        if let Some(frame) = hit
            && destination.is_some()
        {
            let painter =
                ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("suite.file_drop")));
            painter.rect_stroke(
                frame.rect.shrink(2.),
                1.,
                Stroke::new(2., color::ACCENT),
                StrokeKind::Inside,
            );
        }
        if files.is_empty() {
            return;
        }
        let selection = self.craft().map(|c| c.selection()).unwrap_or_default();
        let params = json!({"target":destination.unwrap_or("project"),"open":selection.open,"at":selection.time});
        (suite.prepare)(cx.resources, files, params);
    }

    pub(super) fn clipboard(&mut self, ctx: &Context, stage: &Stage) {
        let key = |event: &Event, key: Key| matches!(event,Event::Key{key:k,pressed:true,modifiers,..} if *k==key && (modifiers.command||modifiers.ctrl));
        let copy = |e: &Event| matches!(e, Event::Copy) || key(e, Key::C);
        let paste = |e: &Event| matches!(e, Event::Paste(_)) || key(e, Key::V);
        let (copying, pasting) =
            ctx.input(|i| (i.events.iter().any(copy), i.events.iter().any(paste)));
        let index = self.suite_index();
        if copying {
            let selected = self.craft().map(|c| c.selection()).unwrap_or_default();
            let still = |p: &PrimPath| {
                stage
                    .prim(p)
                    .is_some_and(|v| bae_model::document::is_still(&v))
            };
            let mut items: Vec<_> = selected
                .parts
                .iter()
                .map(|p| p.prim())
                .filter(|p| still(p))
                .cloned()
                .collect();
            items.dedup();
            if items.is_empty() && matches!(index, 1 | 3) {
                items.extend(selected.open.filter(still));
            }
            self.suite.as_mut().unwrap().copied = items;
        }
        if pasting && matches!(index, 0 | 2 | 4 | 5) {
            let copied = &self.suite.as_ref().unwrap().copied;
            if copied.is_empty() || copied.iter().any(|p| stage.prim(p).is_none()) {
                return;
            }
            let sources: Vec<_> = copied.iter().map(|p| json!({"existing":p})).collect();
            let selected = self.craft().map(|c| c.selection()).unwrap_or_default();
            let target = if matches!(index, 2 | 4) {
                "edit"
            } else {
                "composition"
            };
            let params =
                json!({"target":target,"open":selected.open,"at":selected.time,"sources":sources});
            self.requests
                .invocations
                .push(Invocation::with_params("suite.place", params));
            ctx.input_mut(|i| i.events.retain(|e| !paste(e)));
        }
    }
}
