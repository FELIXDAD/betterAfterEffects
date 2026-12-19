//! Dragging panels between floating panel windows that are OS windows (egui
//! viewports not embedded), as in AE: the pointer is followed on the screen
//! (the app gives the OS's pointer each frame, [`set_pointer`]); the window
//! under it, found from the windows' places and stacking last frame, shows
//! the drop zones in its own pass; a floating window whose whole content is
//! dragged follows the pointer, translucent (the app makes it so,
//! [`translucent_window`]); the release lands at the end of the main pass.

use super::*;

/// The pointer on the screen (points on the global desktop) and whether the
/// left button is down, as the OS has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPointer {
    pub pos: Pos2,
    pub down: bool,
}

/// Gives the dock the OS's pointer for this frame while [`dragging`] (a
/// drag leaves the window it started in, which may not hear the pointer).
pub fn set_pointer(ctx: &egui::Context, pointer: Option<ScreenPointer>) {
    ctx.data_mut(|d| match pointer {
        Some(p) => {
            d.insert_temp(pointer_id(), p);
        }
        None => d.remove::<ScreenPointer>(pointer_id()),
    });
}

/// A panel is being dragged between OS windows: the app gives the pointer
/// ([`set_pointer`]) and asks for frames.
pub fn dragging(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(dragging_id()))
        .unwrap_or(false)
}

/// The floating window following the pointer: the app shows it translucent.
pub fn translucent_window(ctx: &egui::Context) -> Option<ViewportId> {
    ctx.data(|d| d.get_temp::<Option<ViewportId>>(translucent_id()))
        .flatten()
}

fn pointer_id() -> Id {
    Id::new("bae-dock-screen-pointer")
}

fn dragging_id() -> Id {
    Id::new("bae-dock-dragging")
}

fn translucent_id() -> Id {
    Id::new("bae-dock-translucent")
}

/// This frame's pointer, for a drag between OS windows.
#[derive(Clone, Copy, Debug)]
struct Pointer {
    /// On the screen.
    screen: Pos2,
    released: bool,
    command: bool,
}

#[derive(Default)]
pub(super) struct NativeDrag {
    pointer: Option<Pointer>,
    /// The left button was down last frame.
    was_down: bool,
    /// The window under the pointer.
    pub(super) over: Option<Tree>,
    /// Where a release lands, as the window under the pointer worked out.
    pub(super) landing: Option<Landing>,
    /// The windows drawn last frame and this one: their tree and outer
    /// rect on the screen.
    shown: Vec<(Tree, Rect)>,
    shown_now: Vec<(Tree, Rect)>,
    /// Floating windows, bottom to top (the one focused last on top).
    z: Vec<u32>,
}

impl Dock {
    /// Start of the main pass: the pointer on the screen, the window under
    /// it; Escape cancels; Command / Ctrl turns what is dragged into a new
    /// floating window; a window being dragged follows the pointer.
    pub(super) fn native_drag_begin(&mut self, ctx: &egui::Context) {
        self.native.shown = std::mem::take(&mut self.native.shown_now);
        let Some(drag) = self.drag.clone() else {
            self.native.pointer = None;
            self.native.landing = None;
            self.native.was_down = false;
            ctx.data_mut(|d| {
                d.insert_temp(dragging_id(), false);
                d.insert_temp::<Option<ViewportId>>(translucent_id(), None);
            });
            return;
        };
        ctx.data_mut(|d| d.insert_temp(dragging_id(), true));
        ctx.request_repaint();
        let source = drag.source;
        let (local, down, released, command, escape) = ctx.input_for(source, |i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.modifiers.command,
                i.key_pressed(Key::Escape),
            )
        });
        // The keys may be heard by the main window (a floating window's keys
        // reach it too).
        let (main_command, main_escape) =
            ctx.input(|i| (i.modifiers.command, i.key_pressed(Key::Escape)));
        let (command, escape) = (command || main_command, escape || main_escape);
        let origin = ctx
            .input_for(source, |i| i.viewport().inner_rect)
            .map_or(Pos2::ZERO, |r| r.min);
        let os: Option<ScreenPointer> = ctx.data(|d| d.get_temp(pointer_id()));
        let (screen, down) = match (os, local) {
            (Some(p), _) => (p.pos, p.down),
            (None, Some(local)) => (local + origin.to_vec2(), down),
            (None, None) => return,
        };
        let released = released || (self.native.was_down && !down);
        self.native.was_down = down;
        if escape && ae::ESC_CANCELS {
            self.cancel_drag();
            self.native.pointer = None;
            return;
        }
        // Command / Ctrl: a new floating window that follows the pointer.
        if command && drag.window.is_none() && !released {
            self.float_now(&drag, screen);
        }
        let drag = self.drag.clone().unwrap_or(drag);
        if let Some(w) = drag.window {
            let corner = screen - w.grab;
            if let Some(f) = self
                .layout
                .floating
                .iter_mut()
                .find(|f| f.window == w.window)
            {
                f.pos = Some([corner.x, corner.y]);
            }
        }
        let moving = drag.window.map(|w| self.viewport_id(w.window));
        ctx.data_mut(|d| d.insert_temp(translucent_id(), moving));
        self.native.over = self.window_at(ctx, screen, drag.window.map(|w| w.window));
        self.native.pointer = Some(Pointer {
            screen,
            released,
            command,
        });
        self.native.landing = None;
    }

    /// The topmost window at `screen` (last frame's places), `moving` aside.
    fn window_at(&self, ctx: &egui::Context, screen: Pos2, moving: Option<u32>) -> Option<Tree> {
        let place = |tree: Tree| {
            self.native
                .shown
                .iter()
                .find(|(t, _)| *t == tree)
                .map(|(_, r)| *r)
        };
        let floating = self
            .native
            .z
            .iter()
            .rev()
            .filter(|w| Some(**w) != moving)
            .map(|w| Tree::Floating(*w))
            .find(|tree| place(*tree).is_some_and(|r| r.contains(screen)));
        floating.or_else(|| {
            let main = place(Tree::Main)
                .or_else(|| ctx.input_for(ViewportId::ROOT, |i| i.viewport().outer_rect));
            main.filter(|r| r.contains(screen)).map(|_| Tree::Main)
        })
    }

    /// A window was drawn: its place on the screen, and whether it has the
    /// keyboard (a focused floating window goes on top).
    pub(super) fn native_window_drawn(&mut self, tree: Tree, outer: Option<Rect>, focused: bool) {
        if let Some(outer) = outer {
            self.native.shown_now.push((tree, outer));
        }
        if let Tree::Floating(w) = tree {
            let known = self.native.z.contains(&w);
            if focused || !known {
                self.native.z.retain(|z| *z != w);
                self.native.z.push(w);
            }
        }
        // Closed windows leave the stack.
        let open: Vec<u32> = self.layout.floating.iter().map(|f| f.window).collect();
        self.native.z.retain(|w| open.contains(w));
    }

    /// In a window's pass, after its panels: with the pointer over it, the
    /// zones of where a release lands.
    pub(super) fn native_drop_here(&mut self, ui: &Ui, tree: Tree, area: Rect) {
        let (Some(drag), Some(pointer)) = (self.drag.clone(), self.native.pointer) else {
            return;
        };
        if self.native.over != Some(tree) || pointer.command {
            return;
        }
        let origin = ui
            .input(|i| i.viewport().inner_rect)
            .map_or(Pos2::ZERO, |r| r.min);
        let local = pointer.screen - origin.to_vec2();
        let Some((landing, paint)) = self.drop_in(ui.ctx(), &drag, tree, area, local) else {
            return;
        };
        let painter = ui.ctx().layer_painter(ui.layer_id());
        match paint {
            Paint::Zones(zones, hit, marker, _) => zones.paint(&painter, hit, marker),
            Paint::Edge(area, side, _) => zones::paint_window_edge(&painter, area, side),
            Paint::Nothing => {}
        }
        self.native.landing = Some(landing);
    }

    /// End of the main pass: a release lands where the window under the
    /// pointer said; out of every window, what is dragged floats there; a
    /// floating window being moved stays where it was let go.
    pub(super) fn native_drag_end(&mut self, ctx: &egui::Context) {
        let (Some(drag), Some(pointer)) = (self.drag.clone(), self.native.pointer) else {
            return;
        };
        if !pointer.released {
            return;
        }
        self.drag = None;
        self.native.pointer = None;
        self.native.was_down = false;
        ctx.data_mut(|d| {
            d.insert_temp(dragging_id(), false);
            d.insert_temp::<Option<ViewportId>>(translucent_id(), None);
        });
        let landing = match (self.native.landing.take(), self.native.over) {
            (Some(landing), _) if !pointer.command || drag.window.is_none() => Some(landing),
            (_, None) if drag.window.is_none() => {
                Some(Landing::Float(pointer.screen - Vec2::from(ae::FLOAT_GRAB)))
            }
            _ => None,
        };
        if let Some(landing) = landing {
            self.actions.push(Action::Drop(drag.what, landing));
        }
    }
}
