//! Outlines: a whole one, or some of its anchors.

use super::*;
use crate::shape;
use bae_model::outline::{Anchor, Contour, ContourJson, Outline};
use serde::Deserialize;

/// A change of an outline. Contours and anchors are counted from 0, as they were before the
/// command.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum AnchorChange {
    /// What is left out stays. (Its handles are from the anchor: they go with it.)
    Set {
        contour: usize,
        anchor: usize,
        #[serde(default)]
        at: Option<[f64; 2]>,
        #[serde(default, rename = "in")]
        into: Option<[f64; 2]>,
        #[serde(default)]
        out: Option<[f64; 2]>,
        #[serde(default)]
        smooth: Option<bool>,
    },
    /// A new one before `anchor`; as many as there are: at the end.
    Insert {
        contour: usize,
        anchor: usize,
        at: [f64; 2],
        #[serde(default, rename = "in")]
        into: [f64; 2],
        #[serde(default)]
        out: [f64; 2],
        #[serde(default)]
        smooth: bool,
    },
    Delete {
        contour: usize,
        anchor: usize,
    },
    Close {
        contour: usize,
        closed: bool,
    },
}

pub struct SetPath;

#[derive(Deserialize, JsonSchema)]
pub struct SetPathParams {
    pub path: PrimPath,
    /// Another outline for all of it.
    #[serde(default)]
    #[schemars(with = "Option<Vec<ContourJson>>")]
    pub outline: Option<Outline>,
    /// Or some anchors of the one it has: what others change at the same time stays.
    #[serde(default)]
    pub changes: Vec<AnchorChange>,
}

impl Command for SetPath {
    type Params = SetPathParams;
    type Output = ();
    const ID: &'static str = "art.set_path";
    const TITLE: &'static str = "Edit Outline";
    const DESCRIPTION: &'static str = "Give a path of a drawing another outline, or move, add and delete some of its anchors, in its own coordinates (they are placed by its transform). A live shape becomes an ordinary path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        require_art(tx.stage(), &p.path)?;
        let view = tx.stage().require_prim(&p.path)?;
        if !view.is_a(&PrimType::ART_PATH) {
            return Err(fail(format!("{} is not a path", p.path)));
        }
        let mut now = match p.outline {
            Some(outline) => outline,
            None => shape::outline(&view).unwrap_or_default(),
        };
        change(&mut now.contours, &p.changes)?;
        now.contours.retain(|c| !c.anchors.is_empty());
        if now.is_empty() {
            return Err(fail("nothing of the path would be left: delete it"));
        }
        let all = now.anchors().flat_map(|a| [a.at, a.into, a.out]).flatten();
        finite("the outline", &all.collect::<Vec<_>>())?;
        set(tx, &p.path, "path", Value::Outline(Arc::new(now)))?;
        let live = tx.stage().require_prim(&p.path)?;
        let live = live.value("shape:kind").and_then(Value::as_str);
        if live.is_some_and(|kind| kind != "none") {
            set(tx, &p.path, "shape:kind", Value::Enum("none".into()))?;
        }
        Ok(())
    }
}

fn change(contours: &mut [Contour], changes: &[AnchorChange]) -> Result<(), CommandError> {
    let none = |c: usize, a: usize| fail(format!("the path has no anchor {a} in a contour {c}"));
    // Those that others are counted by come last, from the back.
    let mut counted: Vec<(usize, usize, Option<Anchor>)> = Vec::new();
    for change in changes {
        match *change {
            AnchorChange::Set {
                contour,
                anchor,
                at,
                into,
                out,
                smooth,
            } => {
                let all = contours.get_mut(contour).map(|c| &mut c.anchors);
                let one = all.and_then(|all| all.get_mut(anchor));
                let one = one.ok_or_else(|| none(contour, anchor))?;
                one.at = at.unwrap_or(one.at);
                one.into = into.unwrap_or(one.into);
                one.out = out.unwrap_or(one.out);
                one.smooth = smooth.unwrap_or(one.smooth);
            }
            AnchorChange::Insert {
                contour,
                anchor,
                at,
                into,
                out,
                smooth,
            } => {
                let all = contours.get(contour).map(|c| c.anchors.len());
                if all.is_none_or(|all| anchor > all) {
                    return Err(none(contour, anchor));
                }
                let new = Anchor {
                    at,
                    into,
                    out,
                    smooth,
                    ..Anchor::default()
                };
                counted.push((contour, anchor, Some(new)));
            }
            AnchorChange::Delete { contour, anchor } => {
                let all = contours.get(contour).map(|c| c.anchors.len());
                if all.is_none_or(|all| anchor >= all) {
                    return Err(none(contour, anchor));
                }
                if !counted.contains(&(contour, anchor, None)) {
                    counted.push((contour, anchor, None));
                }
            }
            AnchorChange::Close { contour, closed } => {
                let one = contours.get_mut(contour).ok_or_else(|| none(contour, 0))?;
                one.closed = closed;
            }
        }
    }
    // At one place: what is there goes first, then the new ones, the last of them first.
    counted.reverse();
    counted.sort_by_key(|(c, a, new)| (*c, std::cmp::Reverse(*a), new.is_some()));
    for (contour, anchor, new) in counted {
        let all = &mut contours[contour].anchors;
        match new {
            Some(new) => all.insert(anchor, new),
            None => drop(all.remove(anchor)),
        }
    }
    Ok(())
}
