//! What a right click on the canvas opens (`windows/context.txt`). It goes by what is selected; what
//! is under the pointer and was not selected is then.

use bae_draw::query;
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::{self, Is, Part, Side, Step, Unit, Value as Shown};
use egui::Ui;

use crate::state::{self, DrawState, SharedDraw};

/// Before the names of these menus: they are no panels.
pub const PREFIX: &str = "context.";

/// The menu for what is selected.
pub fn of(stage: &Stage, selection: &[PrimPath]) -> &'static str {
    let is = |path: &PrimPath, t: &PrimType| stage.prim(path).is_some_and(|v| v.is_a(t));
    match selection {
        [] => "context.nothing",
        all if all.iter().all(|p| is(p, &PrimType::ART_TEXT)) => "context.text",
        [one] if is(one, &PrimType::ART_GROUP) => "context.group",
        [_] => "context.path",
        _ => "context.several",
    }
}

/// The lines of the menu `name`.
pub fn menu(ui: &mut Ui, cx: &mut PanelContext<'_>, name: &str) {
    let Some(window) = crate::windows::tables().get(name) else {
        return;
    };
    let shared = state::of(cx.resources);
    let can = Can::of(cx.stage, &mut shared.lock());
    let mut side = Lines {
        can,
        state: shared,
    };
    table::menu(ui, cx, window, &mut side);
}

/// What can be done to what is selected.
struct Can {
    ungroup: bool,
    unmask: bool,
    paste: bool,
    again: bool,
    /// It has more than one outline.
    compound: bool,
}

impl Can {
    fn of(stage: &Stage, state: &mut DrawState) -> Self {
        let selection = state.selection(stage);
        let group = |masks: bool| {
            let is = |o: &PrimPath| {
                crate::objects::is_group(stage, o) && crate::objects::clips(stage, o) == masks
            };
            selection.iter().any(is)
        };
        let compound = |o: &PrimPath| {
            let outline = stage.prim(o).and_then(|v| bae_draw::shape::outline(&v));
            outline.is_some_and(|outline| outline.contours.len() > 1)
        };
        Can {
            ungroup: group(false),
            unmask: group(true),
            paste: !state.clipboard.is_empty(),
            again: crate::edits::can_again(state),
            compound: selection.iter().any(compound),
        }
    }
}

struct Lines {
    state: SharedDraw,
    can: Can,
}

fn action(line: &Part) -> String {
    match line.runs.action {
        Some(action) => action.to_owned(),
        None => format!("draw.{}", line.id),
    }
}

impl Side for Lines {
    fn is(&self, _: &PanelContext<'_>, line: &Part) -> Is {
        let action = action(line);
        let known = crate::handled(&action) || crate::clip::ACTIONS.contains(&action.as_str());
        let can = match line.id {
            _ if !known => return Is::NotDone,
            "ungroup" => self.can.ungroup,
            "release_mask" => self.can.unmask,
            "paste_in_place" => self.can.paste,
            "transform_again" => self.can.again,
            "compound_release" => self.can.compound,
            _ => true,
        };
        let state = self.state.lock();
        let on = match line.id {
            "rulers" => state.rulers,
            "guides_show" => state.guide_lines.hidden,
            "guides_lock" => state.guide_lines.locked,
            _ => false,
        };
        match can {
            true => Is::Now(Shown::On(on)),
            false => Is::Idle(None),
        }
    }

    fn set(&mut self, cx: &mut PanelContext<'_>, line: &Part, _: Shown, _: Step) {
        cx.invoke(&action(line));
    }

    fn unit(&self, _: &PanelContext<'_>, name: &str) -> Unit {
        Unit::of(name)
    }
}

/// Selects what is at `hit`, if it is not selected with others already.
pub fn choose(stage: &Stage, state: &mut DrawState, hit: Option<PrimPath>) {
    let Some(hit) = hit else { return };
    let selection = state.selection(stage);
    let within = |s: &PrimPath| s.is_prefix_of(&hit) || hit.is_prefix_of(s);
    if !selection.iter().any(within) && query::drawing_of(stage, &hit).is_some() {
        state.partly = false;
        state.select(vec![hit]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use serde_json::json;

    #[test]
    fn the_menu_goes_by_what_is_selected() {
        let square = |x: f64| rectangle([x, 0.0, 10.0, 10.0], &[]);
        let mut desk = Desk::new(vec![square(0.0), square(20.0), square(40.0)]);
        let objects = desk.objects.clone();
        let name = |desk: &Desk| {
            let selection = desk.state.lock().selection(&desk.stage);
            of(&desk.stage, &selection)
        };
        assert_eq!(name(&desk), "context.nothing");
        let press = |desk: &Desk, i: usize| {
            choose(
                &desk.stage,
                &mut desk.state.lock(),
                Some(objects[i].clone()),
            );
        };
        press(&desk, 0);
        assert_eq!(name(&desk), "context.path");
        // Another one takes its place; one of several that are selected keeps them.
        press(&desk, 1);
        assert_eq!(desk.state.lock().selection(&desk.stage), objects[1..2]);
        desk.state.lock().select(objects[..2].to_vec());
        press(&desk, 0);
        assert_eq!(name(&desk), "context.several");
        let group = json!({"objects": objects[..2], "prim": "group_here"});
        desk.state
            .lock()
            .select_after(&desk.stage, vec!["group_here".into()]);
        desk.go(|cx| cx.invoke_with("art.group", group));
        assert_eq!(name(&desk), "context.group");
        let can = Can::of(&desk.stage, &mut desk.state.lock());
        assert!(can.ungroup && !can.unmask && !can.paste && !can.again && !can.compound);
        // Nothing under the pointer: what is selected stays.
        choose(&desk.stage, &mut desk.state.lock(), None);
        assert_eq!(name(&desk), "context.group");
    }

    /// Every line has a line of the menu bar that does the same, or says that it is not done.
    #[test]
    fn the_lines_are_those_of_the_menu_bar() {
        let tables = crate::windows::tables();
        let bar = tables.get("ai.menus").unwrap();
        let mut known = std::collections::HashSet::new();
        bar.each(&mut |line| _ = known.insert(line.id));
        // (These have another name in the menu bar, or only Illustrator's right click has them.)
        let own = ["isolate", "guides_show", "rulers"];
        for name in ["nothing", "path", "several", "group", "text"] {
            let window = tables.get(&format!("{PREFIX}{name}")).unwrap();
            window.each(&mut |line| {
                let is = line.id.is_empty() || known.contains(line.id) || own.contains(&line.id);
                assert!(is, "{name}: {}", line.id);
            });
        }
    }
}
