//! Whose pointer is where: other people's mouse pointers on a shared
//! project and, later, agents working in this app, drawn the same way: a
//! small arrow in their color with their name (and what they do) beside it.
//!
//! A source puts its [`Pointer`]s in the [`Pointers`] app resource: the
//! shell those of the collaborators (from their presence), an agent host
//! its agents'. A panel draws those at places it shows ([`PointerAt`]) with
//! a [`Trail`] of its own, which glides each pointer to where it was last
//! seen (updates come a few times a second through a shared folder, many
//! more through a hub) and fades it out once it is gone. The Preferences
//! switch "Show Collaborators' Pointers" empties the collaborators' part.
//!
//! [`PointerAt::Control`] names a control by its accessible name: where an
//! agent will point at, and later click, a control no command reaches.

use bae_model::ColdSort as _;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use bae_model::{PrimPath, Time};
use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};

use crate::theme;

/// Where a pointer is.
#[derive(Clone, Debug, PartialEq)]
pub enum PointerAt {
    /// Over `comp` in a viewer, at comp pixels from its top left corner.
    Viewer { comp: PrimPath, pos: [f64; 2] },
    /// In `comp`'s Timeline: on `layer`'s row, or on the row of `prop` (a
    /// prim and an attribute of it) when it shows, at `time`.
    Timeline {
        comp: PrimPath,
        layer: Option<PrimPath>,
        prop: Option<(PrimPath, String)>,
        time: Time,
    },
    /// On the row of a property (a prim and an attribute: a layer's
    /// Position, an effect's parameter) wherever it shows: the Timeline,
    /// Properties, Effect Controls.
    Property { path: PrimPath, attr: String },
    /// On a control of a panel: the panel's kind (`effect_controls`) and the
    /// control's accessible name.
    Control { panel: String, control: String },
}

/// Who a pointer belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    /// Someone else on the shared project.
    Collaborator,
    /// An agent (MCP), here or a collaborator's.
    Agent,
}

/// One pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointer {
    /// Unique among the pointers: a collaborator's client ID, an agent's.
    pub id: String,
    pub name: String,
    pub color: Color32,
    pub kind: PointerKind,
    pub at: PointerAt,
    /// What its owner does there ("Change Position").
    pub doing: Option<String>,
}

/// Everyone's pointers (an app resource): each source sets its own.
#[derive(Clone, Default)]
pub struct Pointers(Arc<RwLock<HashMap<String, Vec<Pointer>>>>);

impl Pointers {
    /// Replace the pointers of `source` (e.g. `"collaborators"`).
    pub fn set(&self, source: &str, pointers: Vec<Pointer>) {
        let mut all = self.0.write().unwrap();
        if pointers.is_empty() {
            all.remove(source);
        } else {
            all.insert(source.to_owned(), pointers);
        }
    }

    /// The pointers of one source.
    pub fn of_source(&self, source: &str) -> Vec<Pointer> {
        self.0
            .read()
            .unwrap()
            .get(source)
            .cloned()
            .unwrap_or_default()
    }

    /// Every source's pointers.
    pub fn all(&self) -> Vec<Pointer> {
        let all = self.0.read().unwrap();
        let mut sources: Vec<&String> = all.keys().collect();
        sources.cold_sort();
        sources
            .into_iter()
            .flat_map(|s| all[s].iter().cloned())
            .collect()
    }

    /// The pointers of `resources` (none without the resource).
    pub fn of(resources: &bae_app::Resources) -> Vec<Pointer> {
        resources
            .get::<Pointers>()
            .map(Pointers::all)
            .unwrap_or_default()
    }
}

/// How long a pointer takes to fade out once it is gone.
pub const FADE: Duration = Duration::from_millis(300);

/// Each shown pointer's place on screen, gliding to where it was last seen.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    shown: HashMap<String, Shown>,
    last: Option<Instant>,
}

#[derive(Clone, Debug)]
struct Shown {
    pos: Pos2,
    target: Pos2,
    /// When the target last moved, and the time between its last two moves
    /// (how often the source's updates come).
    moved: Instant,
    every: f32,
    name: String,
    color: Color32,
    doing: Option<String>,
    gone: Option<Instant>,
}

/// A pointer to draw: where, how opaque.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub id: String,
    pub pos: Pos2,
    pub alpha: f32,
    pub name: String,
    pub color: Color32,
    pub doing: Option<String>,
}

impl Trail {
    /// Where to draw the pointers now: `targets` are the pointers this panel
    /// shows and where they are in the panel's own space (comp pixels for a
    /// viewer: its zoom and pan then move them at once, only their owner's
    /// moves glide). Returns them in that space and whether any still moves
    /// or fades (repaint then).
    pub fn update(&mut self, now: Instant, targets: &[(Pos2, &Pointer)]) -> (Vec<Drawn>, bool) {
        let dt = self
            .last
            .map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32());
        self.last = Some(now);
        for (pos, p) in targets {
            match self.shown.get_mut(&p.id) {
                Some(s) => {
                    if s.target != *pos {
                        let since = now.saturating_duration_since(s.moved).as_secs_f32();
                        s.every = since.clamp(0.016, 1.0);
                        s.moved = now;
                        s.target = *pos;
                    }
                    if s.gone.take().is_some() {
                        s.pos = *pos;
                    }
                    s.name.clone_from(&p.name);
                    s.color = p.color;
                    s.doing.clone_from(&p.doing);
                }
                None => {
                    self.shown.insert(
                        p.id.clone(),
                        Shown {
                            pos: *pos,
                            target: *pos,
                            moved: now,
                            every: 0.05,
                            name: p.name.clone(),
                            color: p.color,
                            doing: p.doing.clone(),
                            gone: None,
                        },
                    );
                }
            }
        }
        for (id, s) in &mut self.shown {
            if s.gone.is_none() && !targets.iter().any(|(_, p)| p.id == *id) {
                s.gone = Some(now);
            }
        }
        self.shown.retain(|_, s| {
            s.gone
                .is_none_or(|g| now.saturating_duration_since(g) < FADE)
        });
        let mut busy = false;
        let mut out: Vec<Drawn> = self
            .shown
            .iter_mut()
            .map(|(id, s)| {
                // Glide over about the time between two updates, so a
                // pointer seen a few times a second still moves smoothly.
                let tau = (s.every * 0.5).clamp(0.03, 0.25);
                let k = 1.0 - (-dt / tau).exp();
                s.pos += (s.target - s.pos) * k;
                if (s.target - s.pos).length() < 0.25 {
                    s.pos = s.target;
                } else {
                    busy = true;
                }
                let alpha = s.gone.map_or(1.0, |g| {
                    busy = true;
                    1.0 - now.saturating_duration_since(g).as_secs_f32() / FADE.as_secs_f32()
                });
                Drawn {
                    id: id.clone(),
                    pos: s.pos,
                    alpha: alpha.clamp(0.0, 1.0),
                    name: s.name.clone(),
                    color: s.color,
                    doing: s.doing.clone(),
                }
            })
            .collect();
        out.cold_sort_by(|a, b| a.id.cmp(&b.id));
        (out, busy)
    }
}

/// Draws a pointer: an arrow with its tip at `d.pos`, the name (and what
/// its owner does) on a tag in its color below right of it.
pub fn paint(p: &Painter, d: &Drawn) {
    let a = |c: Color32| c.gamma_multiply(d.alpha);
    let tip = d.pos;
    let arrow = vec![
        tip,
        tip + vec2(0.0, 15.0),
        tip + vec2(4.0, 11.5),
        tip + vec2(7.5, 18.0),
        tip + vec2(10.0, 16.8),
        tip + vec2(6.6, 10.5),
        tip + vec2(11.5, 10.5),
    ];
    p.add(Shape::convex_polygon(
        arrow,
        a(d.color),
        Stroke::new(1.0, a(Color32::WHITE)),
    ));
    let text = match &d.doing {
        Some(doing) => format!("{} · {doing}", d.name),
        None => d.name.clone(),
    };
    let ink = if d.color.r() as u32 + d.color.g() as u32 + d.color.b() as u32 > 3 * 160 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let galley = p.layout_no_wrap(text, theme::small(), a(ink));
    let at = tip + vec2(12.0, 16.0);
    let tag = egui::Rect::from_min_size(at, galley.size() + vec2(8.0, 4.0));
    p.rect_filled(tag, 3.0, a(d.color));
    p.galley(pos2(tag.left() + 4.0, tag.top() + 2.0), galley, a(ink));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer(id: &str) -> Pointer {
        Pointer {
            id: id.into(),
            name: "Alex".into(),
            color: Color32::from_rgb(0x40, 0x96, 0xf3),
            kind: PointerKind::Collaborator,
            at: PointerAt::Viewer {
                comp: "/comps/A".parse().unwrap(),
                pos: [0.0, 0.0],
            },
            doing: None,
        }
    }

    /// A pointer shows where it is first seen, glides to where it is seen
    /// next, and fades out once gone.
    #[test]
    fn a_pointer_glides_and_fades_out() {
        let mut trail = Trail::default();
        let p = pointer("c-1");
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let (shown, _) = trail.update(t0, &[(pos2(10.0, 10.0), &p)]);
        assert_eq!(shown[0].pos, pos2(10.0, 10.0));
        // Seen 300 ms later 100 pt to the right (a shared folder's pace):
        // on its way, then there.
        let (shown, busy) = trail.update(ms(300), &[(pos2(110.0, 10.0), &p)]);
        assert!(busy);
        assert!(
            shown[0].pos.x > 10.0 && shown[0].pos.x < 110.0,
            "{:?}",
            shown[0].pos
        );
        let (shown, _) = trail.update(ms(350), &[(pos2(110.0, 10.0), &p)]);
        assert!(
            shown[0].pos.x > 10.0 && shown[0].pos.x < 110.0,
            "{:?}",
            shown[0].pos
        );
        let (shown, busy) = trail.update(ms(2000), &[(pos2(110.0, 10.0), &p)]);
        assert_eq!(shown[0].pos, pos2(110.0, 10.0));
        assert!(!busy);
        // Gone: fading out where it was, then not drawn.
        let (_, busy) = trail.update(ms(2100), &[]);
        assert!(busy);
        let (shown, _) = trail.update(ms(2250), &[]);
        assert_eq!(shown[0].pos, pos2(110.0, 10.0));
        assert!(shown[0].alpha > 0.0 && shown[0].alpha < 1.0);
        let (shown, _) = trail.update(ms(2500), &[]);
        assert!(shown.is_empty());
    }

    #[test]
    fn sources_set_their_own_pointers() {
        let all = Pointers::default();
        all.set("collaborators", vec![pointer("c-1")]);
        all.set("agents", vec![pointer("agent:claude")]);
        assert_eq!(all.all().len(), 2);
        all.set("collaborators", Vec::new());
        assert_eq!(
            all.all().into_iter().map(|p| p.id).collect::<Vec<_>>(),
            ["agent:claude"]
        );
    }
}
