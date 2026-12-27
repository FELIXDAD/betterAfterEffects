//! Menus that do not fit in a floating panel window open as system menus.
//!
//! A floating panel in its own OS window can be small; a context menu or a
//! list dropdown drawn by egui stays inside that window and is cut off at its
//! edge. AE's floating panels use the system's menus, which overlap the
//! window, keep on screen and close on a click elsewhere by themselves. So an
//! open popup in such a window that would not fit ([`instead_of_popup`])
//! describes its lines ([`Item`]) instead of drawing them; the shell shows
//! them as a system menu after the frame ([`take_request`]) and hands the
//! choice back ([`deliver`]); the popup's own code then runs the chosen line
//! as a click would. A popup that fits, and every popup of the main window,
//! is drawn as before.

use std::time::{Duration, Instant};

use egui::{Context, Id, Pos2, Ui, Vec2, ViewportId, emath::TSTransform, vec2};

use crate::action::Invocation;

/// One line of a menu shown by the system.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A line that runs something when chosen.
    Action {
        label: String,
        enabled: bool,
        /// A check mark (`Some(true)`) or room for one (`Some(false)`).
        checked: Option<bool>,
        /// The command it runs: the shell shows its keyboard shortcut.
        invocation: Option<Invocation>,
        /// What the popup's code knows the line by (a list index, a title).
        tag: Option<String>,
    },
    Separator,
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<Item>,
    },
}

impl Item {
    /// A line running `invocation`.
    pub fn command(label: impl Into<String>, enabled: bool, invocation: Invocation) -> Self {
        Item::Action {
            label: label.into(),
            enabled,
            checked: None,
            invocation: Some(invocation),
            tag: None,
        }
    }

    /// A line the popup's code runs itself, known by `tag`.
    pub fn tagged(label: impl Into<String>, enabled: bool, tag: impl Into<String>) -> Self {
        Item::Action {
            label: label.into(),
            enabled,
            checked: None,
            invocation: None,
            tag: Some(tag.into()),
        }
    }

    /// A greyed line that only tells something (AE's About… lines).
    pub fn info(label: impl Into<String>) -> Self {
        Item::Action {
            label: label.into(),
            enabled: false,
            checked: None,
            invocation: None,
            tag: None,
        }
    }

    /// The same line with a check mark (`true`) or room for one.
    pub fn checked(mut self, on: bool) -> Self {
        if let Item::Action { checked, .. } = &mut self {
            *checked = Some(on);
        }
        self
    }

    fn label(&self) -> &str {
        match self {
            Item::Action { label, .. } | Item::Submenu { label, .. } => label,
            Item::Separator => "",
        }
    }
}

/// One line of a menu as the user sees it: its title, whether it can be
/// chosen and its check mark (`None`: none). For comparing a system menu's
/// lines ([`top_lines`]) with the drawn ones (`testing::drawn_menu_lines`).
#[derive(Clone, Debug, PartialEq)]
pub struct MenuLine {
    pub label: String,
    pub enabled: bool,
    pub checked: Option<bool>,
}

/// The lines of `items` at their own level (separators left out, a submenu
/// as its title).
pub fn top_lines(items: &[Item]) -> Vec<MenuLine> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Action {
                label,
                enabled,
                checked,
                ..
            } => Some(MenuLine {
                label: label.clone(),
                enabled: *enabled,
                checked: *checked,
            }),
            Item::Submenu { label, enabled, .. } => Some(MenuLine {
                label: label.clone(),
                enabled: *enabled,
                checked: None,
            }),
            Item::Separator => None,
        })
        .collect()
}

/// A list dropdown's lines: `items` (`None`: a separator), the `selected` one
/// checked, those not `enabled` greyed; each line's tag is its index.
pub fn list<S: AsRef<str>>(
    items: &[Option<S>],
    selected: Option<usize>,
    enabled: impl Fn(usize) -> bool,
) -> Vec<Item> {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| match item {
            Some(label) => {
                let item = Item::tagged(label.as_ref(), enabled(i), i.to_string());
                item.checked(selected == Some(i))
            }
            None => Item::Separator,
        })
        .collect()
}

/// What the shell shows: `items` at `at` (points of `viewport`'s window).
#[derive(Clone, Debug)]
pub struct Request {
    pub owner: Id,
    pub viewport: ViewportId,
    pub at: Pos2,
    pub items: Vec<Item>,
}

/// The line chosen in a system menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// Its place: the index in the menu, then in each submenu.
    pub path: Vec<usize>,
    pub invocation: Option<Invocation>,
    pub tag: Option<String>,
}

/// What an open popup does this frame ([`instead_of_popup`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Draw it as usual.
    Draw,
    /// Its system menu is open: draw nothing (the popup is off screen).
    Waiting,
    /// Run this line, as if clicked, and close the popup.
    Chosen(Chosen),
    /// Closed without a choice: close the popup.
    Dismissed,
}

#[derive(Clone, Debug)]
enum State {
    Waiting {
        items: Vec<Item>,
        since: Instant,
        viewport: ViewportId,
    },
    /// Handed back when the menu closed: `at` then, and the passes `viewport`
    /// had completed by then.
    Chosen {
        chosen: Chosen,
        at: Instant,
        pass: u64,
    },
    Dismissed {
        at: Instant,
        pass: u64,
    },
}

/// A choice or dismissal its popup did not take this soon after the menu
/// closed is stale: the popup closed meanwhile (its window closed, say), so
/// opening it again starts afresh. Wall-clock time (no frame runs while the
/// menu is open) and passes of its window (it takes it in the very next).
const STALE_CHOICE: Duration = Duration::from_secs(2);
const STALE_PASSES: u64 = 3;
/// A request the shell never answered (no window to show it in).
const STALE_WAIT: Duration = Duration::from_secs(600);
/// Room kept between a popup and its window's edges.
const EDGE: f32 = 4.0;

fn requests_id() -> Id {
    Id::new("bae.native_menu.requests")
}

fn state_id(owner: Id) -> Id {
    Id::new("bae.native_menu.state").with(owner)
}

/// Whether this pass draws a floating panel window that is an OS window of
/// its own (not the main window, nor a floating window drawn inside it).
pub fn in_os_window(ctx: &Context) -> bool {
    !ctx.embed_viewports() && ctx.viewport_id() != ViewportId::ROOT
}

/// Whether something `size` points big fits in this pass's window.
pub fn fits(ctx: &Context, size: Vec2) -> bool {
    let room = ctx.content_rect().size() - vec2(2.0 * EDGE, 2.0 * EDGE);
    size.x <= room.x && size.y <= room.y
}

/// The room a popup has in this pass's window: a floating panel's OS window
/// less a small edge; unbounded in the main window.
pub fn room(ctx: &Context) -> Vec2 {
    if in_os_window(ctx) {
        ctx.content_rect().size() - vec2(2.0 * EDGE, 2.0 * EDGE)
    } else {
        Vec2::INFINITY
    }
}

/// A menu egui draws itself (not described as [`Item`]s) in a floating
/// panel's OS window too small for it: it scrolls inside the window instead
/// of running past its edge. Elsewhere drawn as is.
pub fn scroll_within_window<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !in_os_window(ui.ctx()) {
        return add(ui);
    }
    let max = (room(ui.ctx()).y - ui.spacing().menu_margin.sum().y).max(40.0);
    egui::ScrollArea::vertical()
        .max_height(max)
        .show(ui, add)
        .inner
}

/// About how big `items` are drawn as an egui menu in `ui`'s style.
pub fn menu_size(ui: &Ui, items: &[Item]) -> Vec2 {
    let spacing = ui.spacing();
    let row = spacing.interact_size.y + spacing.item_spacing.y;
    let line = 2.0 * spacing.item_spacing.y + 1.0;
    // A submenu opens on its own: the biggest level is what must fit.
    let sub = items
        .iter()
        .filter_map(|i| match i {
            Item::Submenu { items, .. } => Some(menu_size(ui, items)),
            _ => None,
        })
        .fold(Vec2::ZERO, |a, b| a.max(b));
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = items
        .iter()
        .map(|i| {
            ui.painter()
                .layout_no_wrap(i.label().to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);
    let height: f32 = items
        .iter()
        .map(|i| match i {
            Item::Separator => line,
            _ => row,
        })
        .sum();
    let margin = spacing.menu_margin.sum();
    // Room for a check mark before the label and an arrow after it.
    (vec2(widest + 48.0, height) + margin).max(sub)
}

/// In an open popup's contents: when this is a floating panel's OS window
/// and `items` (built only then) do not fit in it, they are shown as a
/// system menu at `at` instead, the popup kept open off screen until the
/// menu closes; `owner` names the popup (stable while it is open). The
/// caller draws the popup on [`Outcome::Draw`], nothing on
/// [`Outcome::Waiting`], and closes it on the other two.
pub fn instead_of_popup(
    ui: &mut Ui,
    owner: Id,
    at: Pos2,
    items: impl FnOnce() -> Vec<Item>,
) -> Outcome {
    let ctx = ui.ctx().clone();
    if !in_os_window(&ctx) {
        return Outcome::Draw;
    }
    let now = Instant::now();
    let pass_now = ctx.cumulative_pass_nr();
    let fresh = |at: Instant, pass: u64| now - at < STALE_CHOICE && pass_now <= pass + STALE_PASSES;
    let id = state_id(owner);
    let state = ctx.data_mut(|d| d.get_temp::<State>(id));
    let outcome = match state {
        Some(State::Waiting { since, .. }) if now - since < STALE_WAIT => Outcome::Waiting,
        Some(State::Chosen { chosen, at, pass }) if fresh(at, pass) => Outcome::Chosen(chosen),
        Some(State::Dismissed { at, pass }) if fresh(at, pass) => Outcome::Dismissed,
        // None, or a stale one: start afresh.
        _ => {
            let items = items();
            if items.is_empty() || fits(&ctx, menu_size(ui, &items)) {
                ctx.data_mut(|d| d.remove::<State>(id));
                set_hidden(ui, false);
                return Outcome::Draw;
            }
            let viewport = ctx.viewport_id();
            ctx.data_mut(|d| {
                d.get_temp_mut_or_default::<Vec<Request>>(requests_id())
                    .push(Request {
                        owner,
                        viewport,
                        at,
                        items: items.clone(),
                    });
                d.insert_temp(
                    id,
                    State::Waiting {
                        items,
                        since: now,
                        viewport,
                    },
                );
            });
            Outcome::Waiting
        }
    };
    tracing::trace!(?owner, ?outcome, "popup as a system menu");
    match outcome {
        Outcome::Waiting => set_hidden(ui, true),
        _ => {
            ctx.data_mut(|d| d.remove::<State>(id));
            set_hidden(ui, false);
        }
    }
    outcome
}

/// Moves the popup's layer out of sight (`true`) or back.
fn set_hidden(ui: &Ui, hidden: bool) {
    let shift = if hidden {
        TSTransform::from_translation(vec2(-1.0e6, -1.0e6))
    } else {
        TSTransform::IDENTITY
    };
    ui.ctx().set_transform_layer(ui.layer_id(), shift);
}

/// The shell: the menus asked for in the frame that just ran.
pub fn take_requests(ctx: &Context) -> Vec<Request> {
    ctx.data_mut(|d| d.remove_temp::<Vec<Request>>(requests_id()))
        .unwrap_or_default()
}

/// The shell: the system menu shown for `owner` closed, with the line at
/// `path` chosen (`None`: without a choice). Its popup runs it next frame.
pub fn deliver(ctx: &Context, owner: Id, path: Option<Vec<usize>>) {
    let id = state_id(owner);
    let now = Instant::now();
    let Some(State::Waiting {
        items, viewport, ..
    }) = ctx.data_mut(|d| d.get_temp::<State>(id))
    else {
        return;
    };
    let pass = ctx.cumulative_pass_nr_for(viewport);
    let state = match path.and_then(|p| chosen(&items, p)) {
        Some(chosen) => State::Chosen {
            chosen,
            at: now,
            pass,
        },
        None => State::Dismissed { at: now, pass },
    };
    ctx.data_mut(|d| d.insert_temp(id, state));
}

/// The line at `path` of `items`, if it is one that can be chosen.
fn chosen(items: &[Item], path: Vec<usize>) -> Option<Chosen> {
    let mut level = items;
    let mut found = None;
    for (depth, i) in path.iter().enumerate() {
        match level.get(*i)? {
            Item::Submenu { items, enabled, .. } if *enabled && depth + 1 < path.len() => {
                level = items;
            }
            Item::Action {
                enabled: true,
                invocation,
                tag,
                ..
            } if depth + 1 == path.len() => {
                found = Some(Chosen {
                    path: path.clone(),
                    invocation: invocation.clone(),
                    tag: tag.clone(),
                });
            }
            _ => return None,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, Rect};

    fn lines(n: usize) -> Vec<Item> {
        (0..n)
            .map(|i| Item::tagged(format!("Line {i}"), true, i.to_string()))
            .collect()
    }

    /// Runs `f` inside an open area of a pass of `viewport` whose window is
    /// `size` points, floating windows being OS windows when `os`.
    fn pass(
        ctx: &Context,
        os: bool,
        viewport: ViewportId,
        size: Vec2,
        time: f64,
        f: &mut dyn FnMut(&mut Ui),
    ) {
        ctx.set_embed_viewports(!os);
        let mut input = RawInput {
            viewport_id: viewport,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            ..Default::default()
        };
        input.viewports.insert(viewport, Default::default());
        let mut output = ctx.run_ui(input, |ui| {
            egui::Area::new(Id::new("popup")).show(ui.ctx(), |ui| f(ui));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn a_menu_that_fits_or_in_the_main_window_is_drawn() {
        let ctx = Context::default();
        let small = vec2(300.0, 200.0);
        let float = ViewportId::from_hash_of("float");
        let mut out = None;
        // Main window: drawn, however small.
        pass(&ctx, true, ViewportId::ROOT, small, 0.0, &mut |ui| {
            out = Some(instead_of_popup(ui, Id::new("m"), Pos2::ZERO, || lines(40)));
        });
        assert_eq!(out, Some(Outcome::Draw));
        // Floating windows drawn inside the main one: drawn.
        pass(&ctx, false, float, small, 0.0, &mut |ui| {
            out = Some(instead_of_popup(ui, Id::new("m"), Pos2::ZERO, || lines(40)));
        });
        assert_eq!(out, Some(Outcome::Draw));
        // An OS window it fits in: drawn.
        pass(&ctx, true, float, small, 0.0, &mut |ui| {
            out = Some(instead_of_popup(ui, Id::new("m"), Pos2::ZERO, || lines(3)));
        });
        assert_eq!(out, Some(Outcome::Draw));
        assert!(take_requests(&ctx).is_empty());
    }

    #[test]
    fn a_menu_too_tall_for_its_os_window_waits_for_the_system_menu() {
        let ctx = Context::default();
        let float = ViewportId::from_hash_of("float");
        let owner = Id::new("menu");
        let at = Pos2::new(20.0, 30.0);
        let small = vec2(300.0, 200.0);
        let mut out = None;
        pass(&ctx, true, float, small, 0.0, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, at, || lines(30)));
        });
        assert_eq!(out, Some(Outcome::Waiting));
        let requests = take_requests(&ctx);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].owner, owner);
        assert_eq!(requests[0].viewport, float);
        assert_eq!(requests[0].at, at);
        assert_eq!(requests[0].items.len(), 30);
        // Still open next frame, nothing asked again.
        pass(&ctx, true, float, small, 0.1, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, at, || lines(30)));
        });
        assert_eq!(out, Some(Outcome::Waiting));
        assert!(take_requests(&ctx).is_empty());
        // Line 7 chosen: the popup runs it once.
        deliver(&ctx, owner, Some(vec![7]));
        pass(&ctx, true, float, small, 0.2, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, at, || lines(30)));
        });
        let Some(Outcome::Chosen(c)) = out.clone() else {
            panic!("{out:?}");
        };
        assert_eq!(c.tag.as_deref(), Some("7"));
        assert_eq!(c.path, [7]);
        // Opened again later: asked again.
        pass(&ctx, true, float, small, 5.0, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, at, || lines(30)));
        });
        assert_eq!(out, Some(Outcome::Waiting));
        deliver(&ctx, owner, None);
        pass(&ctx, true, float, small, 5.1, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, at, || lines(30)));
        });
        assert_eq!(out, Some(Outcome::Dismissed));
    }

    /// No frame runs while the system menu is open: a choice made after it
    /// stayed open a long time still runs.
    #[test]
    fn a_choice_after_a_long_open_menu_still_runs() {
        let ctx = Context::default();
        let float = ViewportId::from_hash_of("float");
        let owner = Id::new("menu");
        let small = vec2(300.0, 200.0);
        let mut out = None;
        pass(&ctx, true, float, small, 1.0, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
        });
        assert_eq!(out, Some(Outcome::Waiting));
        let _ = take_requests(&ctx);
        deliver(&ctx, owner, Some(vec![2]));
        pass(&ctx, true, float, small, 31.0, &mut |ui| {
            out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
        });
        assert!(
            matches!(out, Some(Outcome::Chosen(ref c)) if c.path == [2]),
            "{out:?}"
        );
    }

    /// The popup closed while its system menu was open (its window closed,
    /// say): the choice or dismissal handed back is not taken; opening the
    /// popup again later asks for a system menu again (not closing at once,
    /// not running an old choice).
    #[test]
    fn a_popup_closed_during_its_menu_opens_again_later() {
        let ctx = Context::default();
        let float = ViewportId::from_hash_of("float");
        let owner = Id::new("menu");
        let small = vec2(300.0, 200.0);
        for back in [None, Some(vec![4])] {
            let mut out = None;
            pass(&ctx, true, float, small, 0.0, &mut |ui| {
                out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
            });
            assert_eq!(out, Some(Outcome::Waiting));
            assert_eq!(take_requests(&ctx).len(), 1);
            deliver(&ctx, owner, back.clone());
            // The popup is gone: frames run without it.
            for _ in 0..5 {
                pass(&ctx, true, float, small, 0.0, &mut |_| {});
            }
            pass(&ctx, true, float, small, 0.0, &mut |ui| {
                out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
            });
            assert_eq!(out, Some(Outcome::Waiting), "{back:?}");
            assert_eq!(take_requests(&ctx).len(), 1, "{back:?}");
            deliver(&ctx, owner, None);
            pass(&ctx, true, float, small, 0.0, &mut |ui| {
                out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
            });
            assert_eq!(out, Some(Outcome::Dismissed));
        }
    }

    /// The same, by time: a choice handed back long ago is not taken.
    #[test]
    fn an_old_choice_is_not_taken() {
        let ctx = Context::default();
        let float = ViewportId::from_hash_of("float");
        let owner = Id::new("menu");
        let small = vec2(300.0, 200.0);
        let long_ago = Instant::now() - Duration::from_secs(10);
        for state in [
            State::Dismissed {
                at: long_ago,
                pass: 0,
            },
            State::Chosen {
                chosen: Chosen {
                    path: vec![1],
                    invocation: None,
                    tag: Some("1".into()),
                },
                at: long_ago,
                pass: 0,
            },
        ] {
            ctx.data_mut(|d| d.insert_temp(state_id(owner), state));
            let mut out = None;
            pass(&ctx, true, float, small, 0.0, &mut |ui| {
                out = Some(instead_of_popup(ui, owner, Pos2::ZERO, || lines(30)));
            });
            assert_eq!(out, Some(Outcome::Waiting));
            let _ = take_requests(&ctx);
            deliver(&ctx, owner, None);
        }
    }

    /// A menu whose own lines fit but one submenu does not: a system menu.
    #[test]
    fn a_submenu_too_tall_makes_the_menu_a_system_menu() {
        let ctx = Context::default();
        let float = ViewportId::from_hash_of("float");
        let mut out = None;
        pass(&ctx, true, float, vec2(300.0, 200.0), 0.0, &mut |ui| {
            let items = || {
                vec![
                    Item::tagged("Hide This", true, "hide"),
                    Item::Submenu {
                        label: "Columns".into(),
                        enabled: true,
                        items: lines(20),
                    },
                ]
            };
            out = Some(instead_of_popup(ui, Id::new("cols"), Pos2::ZERO, items));
        });
        assert_eq!(out, Some(Outcome::Waiting));
    }

    #[test]
    fn only_enabled_lines_and_submenu_lines_can_be_chosen() {
        let items = vec![
            Item::tagged("A", true, "a"),
            Item::tagged("B", false, "b"),
            Item::Separator,
            Item::Submenu {
                label: "Sub".into(),
                enabled: true,
                items: vec![Item::command("C", true, Invocation::new("c.run"))],
            },
            Item::Submenu {
                label: "Off".into(),
                enabled: false,
                items: vec![Item::tagged("D", true, "d")],
            },
        ];
        assert_eq!(chosen(&items, vec![0]).unwrap().tag.as_deref(), Some("a"));
        assert!(chosen(&items, vec![1]).is_none());
        assert!(chosen(&items, vec![2]).is_none());
        assert_eq!(
            chosen(&items, vec![3, 0]).unwrap().invocation,
            Some(Invocation::new("c.run"))
        );
        assert!(chosen(&items, vec![3]).is_none());
        assert!(chosen(&items, vec![4, 0]).is_none());
        assert!(chosen(&items, vec![9]).is_none());
    }

    #[test]
    fn a_list_checks_its_selected_line_and_keeps_separators() {
        let items = list(&[Some("Normal"), None, Some("Add")], Some(2), |_| true);
        assert_eq!(items[1], Item::Separator);
        assert_eq!(
            items[2],
            Item::Action {
                label: "Add".into(),
                enabled: true,
                checked: Some(true),
                invocation: None,
                tag: Some("2".into()),
            }
        );
        assert!(matches!(
            items[0],
            Item::Action {
                checked: Some(false),
                ..
            }
        ));
    }
}
