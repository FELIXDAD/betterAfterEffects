//! Putting artwork into a comp: many small commands of one undo step, a few milliseconds of
//! them at a time, so that no frame waits for a large drawing.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_interop_ai::{Copied, artwork_layers};
use bae_model::{AttrSpec, PrimPath, PrimTree, Stage, UNDO_GROUP, UndoGroup, Value};
use bae_motion::{CopiedLayer, query};
use bae_ui::Invocation;
use serde_json::{Value as Json, json};

use super::{CANCELLED, Job};
use crate::common;
use crate::session::SharedSession;

/// Where a paste goes: the open comp, above the selected layer.
#[derive(Clone, Debug)]
pub struct Target {
    pub comp: PrimPath,
    pub(super) size: [f64; 2],
    pub(super) before: Vec<PrimPath>,
    pub(super) above: Option<PrimPath>,
    /// Pasting is one undo step with what made the comp.
    pub undo_group: Option<UndoGroup>,
}

impl Target {
    pub fn of(stage: &Stage, session: &SharedSession) -> Option<Self> {
        let info = common::active_comp(stage, session)?;
        let before = query::comp_layers(stage, &info.path);
        let above = {
            let s = session.lock();
            (before.iter().find(|l| s.selected_layers.contains(l))).cloned()
        };
        Some(Target {
            size: [f64::from(info.width), f64::from(info.height)],
            comp: info.path,
            before,
            above,
            undo_group: None,
        })
    }
}

/// About how many prims one command makes: a millisecond or two.
const PART: usize = 100;

/// Artwork on its way into a comp ([`Placement::work`]).
pub struct Placement {
    job: Arc<Job>,
    target: Target,
    above: Option<PrimPath>,
    /// What pastes the layers, the lowest first: which, and the command's parameters.
    layers: VecDeque<(Range<usize>, Json)>,
    /// What is still to be added to a layer: where in it, and the prims.
    parts: VecDeque<(usize, Vec<String>, Json)>,
    /// The layers that are pasted without all that is in them, hidden.
    hidden: Vec<usize>,
    paths: BTreeMap<usize, PrimPath>,
    /// Something was changed.
    begun: bool,
    /// How often it was worked on, and for how long; the longest time.
    turns: (u32, Duration, Duration),
}

impl fmt::Debug for Placement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Placement({:?}, {} parts)",
            self.target,
            self.parts.len()
        )
    }
}

/// Runs a command on the document: what it returned, or why it did not run.
pub type Run<'r> = &'r mut dyn FnMut(&Invocation) -> Result<Json, String>;

impl Placement {
    pub(super) fn new(job: &Arc<Job>, copied: &Copied, mut target: Target) -> Result<Self, String> {
        target.undo_group.get_or_insert_with(UndoGroup::new);
        let artwork = artwork_layers(copied, target.size, &job.placing);
        let artwork = artwork.map_err(|e| e.to_string())?;
        for warning in &artwork.warnings {
            tracing::info!(%warning, "pasting artwork");
        }
        if artwork.layers.is_empty() {
            return Err("there is nothing to see in it".into());
        }
        job.step("layers");
        let folder = query::layers_folder(&target.comp);
        let mut layers: Vec<CopiedLayer> = Vec::with_capacity(artwork.layers.len());
        for tree in artwork.layers {
            layers.push(CopiedLayer {
                path: folder.child(&tree.name).map_err(|e| e.to_string())?,
                tree,
                parent: None,
            });
        }
        let mut out = Placement {
            job: job.clone(),
            above: target.above.clone(),
            target,
            layers: VecDeque::new(),
            parts: VecDeque::new(),
            hidden: Vec::new(),
            paths: BTreeMap::new(),
            begun: false,
            turns: Default::default(),
        };
        for (i, layer) in layers.iter_mut().enumerate() {
            let rest = bae_motion::split_tree(&mut layer.tree, PART);
            if rest.is_empty() {
                continue;
            }
            let attrs = &mut layer.tree.spec.attrs;
            if !attrs.contains_key("enabled") {
                let off = AttrSpec::with_value(Value::Bool(false));
                attrs.insert("enabled".into(), off);
                out.hidden.push(i);
            }
            let rest = rest.into_iter().map(|(at, prims)| (i, at, json!(prims)));
            out.parts.extend(rest);
        }
        // From the bottom up, each lot above the one before.
        let mut end = layers.len();
        while end > 0 {
            let mut start = end;
            let mut prims = 0;
            while start > 0 && (prims == 0 || prims < PART) {
                start -= 1;
                prims += size(&layers[start].tree);
            }
            let params = json!({"comp": out.target.comp, "layers": layers[start..end]});
            out.layers.push_back((start..end, params));
            end = start;
        }
        job.step("commands");
        Ok(out)
    }

    fn run(&mut self, id: &str, mut params: Json, run: Run<'_>) -> Result<Json, String> {
        params[UNDO_GROUP] = json!(self.target.undo_group);
        let made = run(&Invocation::with_params(id, params))?;
        self.begun = true;
        Ok(made)
    }

    /// Runs the next command. `Ok(false)`: that was the last one.
    fn next(&mut self, run: Run<'_>) -> Result<bool, String> {
        if self.job.cancelled() {
            return Err(CANCELLED.into());
        }
        if let Some((which, mut params)) = self.layers.pop_front() {
            params["above"] = json!(self.above);
            let made = self.run("layer.paste", params, run)?;
            let paths: Vec<PrimPath> =
                serde_json::from_value(made["paths"].clone()).map_err(|e| e.to_string())?;
            self.above = paths.first().cloned();
            self.paths.extend(which.zip(paths));
        } else if let Some((layer, at, prims)) = self.parts.pop_front() {
            let mut into = self.paths.get(&layer).ok_or("no layer")?.clone();
            for name in at {
                into = into.child(&name).map_err(|e| e.to_string())?;
            }
            let part = json!({"parts": [{"into": into, "prims": prims}]});
            self.run("layer.add_artwork", part, run)?;
        } else if !self.hidden.is_empty() {
            let hidden = std::mem::take(&mut self.hidden);
            let show: Vec<_> = hidden.iter().filter_map(|i| self.paths.get(i)).collect();
            let show = json!({ "show": show });
            self.run("layer.add_artwork", show, run)?;
        }
        Ok(!(self.layers.is_empty() && self.parts.is_empty() && self.hidden.is_empty()))
    }

    /// Nothing of it is in the comp yet.
    pub fn is_untouched(&self) -> bool {
        self.turns.0 == 0
    }

    /// Another project was opened before it was whole.
    pub fn give_up(&self) {
        self.job.finish(Err("another project was opened".into()));
    }

    /// Runs commands until `longest` has passed or all are done. `true`: there are more, for
    /// another time. What was made goes again if one fails.
    pub fn work(&mut self, longest: Duration, session: &SharedSession, run: Run<'_>) -> bool {
        let start = Instant::now();
        if self.turns.0 == 0 {
            session.lock().artwork.frames = Some((start, Duration::ZERO));
        }
        let more = self.turn(start + longest, run);
        let took = start.elapsed();
        let (turns, all, longest) = self.turns;
        self.turns = (turns + 1, all + took, longest.max(took));
        match more {
            Ok(true) => return true,
            Ok(false) => {
                let (turns, all, longest) = self.turns;
                tracing::info!(
                    "put into the comp in {turns} turns, {all:.0?} of work, {longest:.1?} at most"
                );
                self.job.step("paste");
                let count = self.paths.len();
                self.job.placed(session, &self.target, count);
            }
            Err(why) => {
                if self.begun {
                    let _ = run(&Invocation::new(bae_ui::action::ids::UNDO));
                }
                self.job.finish(Err(why));
            }
        }
        false
    }

    fn turn(&mut self, end: Instant, run: Run<'_>) -> Result<bool, String> {
        while self.next(run)? {
            if Instant::now() >= end {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn size(tree: &PrimTree) -> usize {
    1 + tree.children.iter().map(size).sum::<usize>()
}

/// Works on a [`Placement`] on the document's thread: a resource of the app while it has a
/// window.
#[derive(Clone)]
pub struct Paster(Arc<dyn Fn(Placement) + Send + Sync>);

impl Paster {
    pub fn new(paste: impl Fn(Placement) + Send + Sync + 'static) -> Self {
        Paster(Arc::new(paste))
    }

    pub(super) fn paste(&self, placement: Placement) {
        (self.0)(placement);
    }
}
