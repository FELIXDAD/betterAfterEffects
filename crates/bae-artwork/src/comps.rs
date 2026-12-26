//! Putting artwork into a comp: many small commands of one undo step, a few milliseconds of
//! them at a time, so that no frame waits for a large drawing.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_actions::work::{Run, Said, Work};
use bae_actions::{Invocation, ids};
use bae_interop_ai::follow::{self, Changes};
use bae_interop_ai::{Artwork, Copied, LAYERS_OF_ARTWORK, artwork_layers};
use bae_model::{
    AttrSpec, FrameRate, PrimPath, PrimTree, Stage, Time, UNDO_GROUP, UndoGroup, Value,
};
use bae_motion::{CopiedLayer, ImportFile, query};
use serde_json::{Value as Json, json};

use crate::job::{CANCELLED, Job, Progress};
use crate::pictures;

/// What has comps open: the interface of motion, which selects what was pasted. `()` for a
/// program without one, where whoever asks says which comp ([`Target::in_comp`]).
pub trait Comps {
    /// The comp in front, and the layers selected in it.
    fn front(&self) -> Option<(PrimPath, Vec<PrimPath>)>;

    /// The playhead of `comp`.
    fn time(&self, comp: &PrimPath) -> Time;

    /// Work on a paste begins.
    fn begins(&self, at: Instant) {
        let _ = at;
    }

    /// The layers of `job` are in `comp`, which had `before`.
    fn placed(&self, job: &Arc<Job>, comp: &PrimPath, before: &[PrimPath]) {
        let _ = (job, comp, before);
    }
}

impl Comps for () {
    fn front(&self) -> Option<(PrimPath, Vec<PrimPath>)> {
        None
    }

    fn time(&self, _: &PrimPath) -> Time {
        Time::ZERO
    }
}

/// Where a paste goes: the open comp, above the selected layer.
#[derive(Clone, Debug)]
pub struct Target {
    pub comp: PrimPath,
    pub(crate) size: [f64; 2],
    pub(crate) before: Vec<PrimPath>,
    pub(crate) above: Option<PrimPath>,
    /// Of the comps its groups become.
    pub(crate) frame_rate: FrameRate,
    pub(crate) duration: Time,
    /// Where the artwork's pictures go.
    pub(crate) pictures: PathBuf,
    /// The project's file.
    pub(crate) project: Option<PathBuf>,
    /// Where in the comp its layers begin, if not at the start.
    pub(crate) start: Option<Time>,
    /// Its comps and pictures go into the folders where the panel has them in After Effects.
    pub(crate) filed: bool,
    /// Pasting is one undo step with what made the comp.
    pub undo_group: Option<UndoGroup>,
}

impl Target {
    pub fn of(stage: &Stage, comps: &dyn Comps) -> Option<Self> {
        let (comp, selected) = comps.front()?;
        let mut target = Self::in_comp(stage, &comp)?;
        target.above = (target.before.iter())
            .find(|l| selected.contains(l))
            .cloned();
        Some(target)
    }

    /// The top of `comp`.
    pub fn in_comp(stage: &Stage, comp: &PrimPath) -> Option<Self> {
        let info = query::comp_info(stage, comp)?;
        Some(Target {
            size: [f64::from(info.width), f64::from(info.height)],
            before: query::comp_layers(stage, &info.path),
            comp: info.path,
            ..Self::nowhere(info.frame_rate, info.duration)
        })
    }

    /// For layers of any comp.
    pub fn nowhere(frame_rate: FrameRate, duration: Time) -> Self {
        Target {
            comp: PrimPath::root(),
            size: [1920.0, 1080.0],
            before: Vec::new(),
            above: None,
            frame_rate,
            duration,
            pictures: pictures::folder(None),
            project: None,
            start: None,
            filed: false,
            undo_group: None,
        }
    }

    /// As the panel has it in After Effects: its layers begin at the playhead and end with the
    /// comp, and what else is made for them is filed.
    #[must_use]
    pub fn at_playhead(self, comps: &dyn Comps) -> Self {
        let at = comps.time(&self.comp);
        let start = Some(at).filter(|at| (Time::ZERO..self.duration).contains(at));
        Target {
            start,
            filed: true,
            ..self
        }
    }

    /// Its pictures go beside `project`, where that is saved.
    #[must_use]
    pub fn beside(self, project: Option<&Path>) -> Self {
        Target {
            pictures: pictures::folder(project),
            project: project.map(Path::to_owned),
            ..self
        }
    }

    pub fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }
}

/// The folders in the project of what the panel sends, named as in After Effects.
pub const COMPS: &str = "Vector Bridge/合成";
const NESTED_COMPS: &str = "Vector Bridge/预合成";
const PICTURES: &str = "Vector Bridge/图片素材";

/// Which layer is a layer's matte.
const MATTE: &str = "track_matte_layer";

/// What shapes made of a text do not have from it, beside that.
const KEPT: [&str; 3] = ["blend_mode", "track_matte", "enabled"];

/// What updates layers that follow their file.
const FOLLOW: &str = "layer.follow_artwork";

/// A wait longer than this is told in the log.
const SLOW: Duration = Duration::from_millis(30);

/// About how many prims one command makes: a millisecond or two.
const PART: usize = 100;

/// One comp and what goes into it.
#[derive(Default)]
struct Sheet {
    /// A comp still to be made: its name and size.
    new: Option<(String, [u32; 2])>,
    comp: Option<PrimPath>,
    above: Option<PrimPath>,
    below: Option<PrimPath>,
    /// What pastes the layers, the lowest first: which, and the command's parameters.
    layers: VecDeque<(Range<usize>, Json)>,
    /// What is still to be added to a layer: where in it, and the prims.
    parts: VecDeque<(usize, Vec<String>, Json)>,
    /// The layers that are pasted without all that is in them, hidden.
    hidden: Vec<usize>,
    /// The texts that become shapes, once they are there, each with what the shapes do not take
    /// over from it.
    texts: Vec<(usize, Vec<(String, Json)>)>,
    /// Layers and the ones that are their mattes, where one of the two is such a text.
    mattes: Vec<(usize, usize)>,
    /// The layers that show another sheet, made before this one.
    shows: BTreeMap<usize, usize>,
    paths: BTreeMap<usize, PrimPath>,
}

/// Artwork on its way into a comp ([`Placement::work`]).
pub struct Placement {
    job: Arc<Job>,
    target: Target,
    /// Each after those that it shows; the last is the comp pasted into.
    sheets: Vec<Sheet>,
    /// The one being worked on.
    at: usize,
    /// How often it was worked on, and for how long; the longest time.
    turns: (u32, Duration, Duration),
    /// When it was made, and first worked on: between the two, the window is busy.
    made: Instant,
    first: Option<Instant>,
    /// Commands before all that, and after it.
    before: VecDeque<(&'static str, Json)>,
    after: VecDeque<(&'static str, Json)>,
    /// Of layers that follow their file: nothing is selected, and this is told how it went.
    done: Option<Done>,
}

type Done = Box<dyn FnOnce(Result<(), String>) + Send>;

/// What a command that did nothing is said to have failed for.
pub const NOTHING_CHANGED: &str = "nothing changed";

impl fmt::Debug for Placement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Placement({:?}, {} comps)",
            self.target,
            self.sheets.len()
        )
    }
}

impl Placement {
    pub fn new(job: &Arc<Job>, copied: &Copied, mut target: Target) -> Result<Self, String> {
        target.undo_group.get_or_insert_with(UndoGroup::new);
        let artwork = artwork_layers(copied, target.size, &job.placing);
        let mut artwork = artwork.map_err(|e| e.to_string())?;
        if artwork.layers.is_empty() {
            return Err("there is nothing to see in it".into());
        }
        job.step("layers");
        if let Some(start) = target.start {
            for layer in &mut artwork.layers {
                let times = [
                    ("start_time", start),
                    ("in_point", start),
                    ("out_point", target.duration),
                ];
                let times =
                    times.map(|(k, t)| (k.to_owned(), AttrSpec::with_value(Value::Time(t))));
                layer.spec.attrs.extend(times);
            }
        }
        let mut sheets = Vec::new();
        let mut before = VecDeque::new();
        // (Pictures of the objects are not what is in the file.)
        if !job.is_drawn() {
            // (What the layers note about themselves is of what is written on them now.)
            follow::tag(&mut artwork, &["start_time", "in_point", "out_point"]);
            let how = follow::link(copied, target.size, &job.placing);
            let link = new_link()?;
            for layer in &mut artwork.layers {
                let link = AttrSpec::with_value(Value::PrimRef(link.clone()));
                layer.spec.attrs.insert(follow::LINK.into(), link);
            }
            *job.link.lock() = Some((link.clone(), how.title.clone(), how.boards.clone()));
            let how = serde_json::to_string(&how).map_err(|e| e.to_string())?;
            before.push_back(("layer.link_artwork", json!({"link": link, "how": how})));
        }
        let last = sheet(job, artwork, &target, &mut sheets)?;
        let main = &mut sheets[last];
        main.comp = Some(target.comp.clone());
        main.above.clone_from(&target.above);
        job.step("commands");
        Ok(Placement {
            before,
            ..Placement::empty(job, target, sheets)
        })
    }

    fn empty(job: &Arc<Job>, target: Target, sheets: Vec<Sheet>) -> Self {
        Placement {
            job: job.clone(),
            target,
            sheets,
            at: 0,
            turns: Default::default(),
            made: Instant::now(),
            first: None,
            before: VecDeque::new(),
            after: VecDeque::new(),
            done: None,
        }
    }

    /// What is to be done for layers to be as their file is (`changes`), as one undo step.
    /// `target`: of the new ones, but for the comp. `done` is told when it is, or why not.
    pub fn follow(
        job: &Arc<Job>,
        changes: Changes,
        target: &Target,
        done: impl FnOnce(Result<(), String>) + Send + 'static,
    ) -> Result<Self, String> {
        let mut sheets = Vec::new();
        for new in changes.layers {
            let last = sheet(job, new.artwork, target, &mut sheets)?;
            sheets[last].comp = Some(new.comp);
            (sheets[last].above, sheets[last].below) = (new.above, new.below);
        }
        let mut target = target.clone();
        target.undo_group.get_or_insert_with(UndoGroup::new);
        let mut all = Placement::empty(job, target, sheets);
        let value = |(path, attr, value): (PrimPath, String, Option<Value>)| json!({"path": path, "attr": attr, "value": value});
        let set: Vec<Json> = changes.set.into_iter().map(value).collect();
        let insert: Vec<Json> = (changes.insert.into_iter())
            .map(|(into, tree, below)| json!({"into": into, "tree": tree, "below": below}))
            .collect();
        let remove: Vec<Json> = changes.remove.iter().map(|p| json!(p)).collect();
        // A millisecond or two each.
        for (what, all_of, most) in [
            ("set", set, 60),
            ("remove", remove, 60),
            ("insert", insert, 30),
        ] {
            let mut rest = all_of.into_iter().peekable();
            while rest.peek().is_some() {
                let some: Vec<Json> = rest.by_ref().take(most).collect();
                all.before.push_back((FOLLOW, json!({ what: some })));
            }
        }
        for (layer, picture) in changes.pictures {
            all.before.push_back(("item.replace_file", {
                let files =
                    pictures::files(job, &[(String::new(), picture)], &all.target.pictures)?;
                let file = files.into_iter().next().ok_or("no picture")?;
                json!({"item": layer, "file": file})
            }));
        }
        for layers in changes.gone.chunks(20) {
            all.after.push_back((FOLLOW, json!({ "layers": layers })));
        }
        if !changes.items.is_empty() {
            all.after
                .push_back((FOLLOW, json!({ "items": changes.items })));
        }
        let order: Vec<Json> = (changes.order.into_iter())
            .map(|(of, children)| json!({"of": of, "children": children}))
            .collect();
        if !order.is_empty() {
            all.after.push_back((FOLLOW, json!({ "order": order })));
        }
        all.done = Some(Box::new(done));
        Ok(all)
    }

    fn run(&mut self, id: &str, mut params: Json, run: Run<'_>) -> Result<Json, String> {
        params[UNDO_GROUP] = json!(self.target.undo_group);
        let made = run(&Invocation::with_params(id, params))?;
        Ok(made)
    }

    /// Runs the next command. `Ok(false)`: that was the last one.
    fn next(&mut self, run: Run<'_>) -> Result<bool, String> {
        if self.job.cancelled() {
            return Err(CANCELLED.into());
        }
        let read = |v: Json| serde_json::from_value(v).map_err(|e| e.to_string());
        if let Some((id, params)) = self.before.pop_front() {
            self.command(id, params, run)?;
            return Ok(self.has_more());
        }
        let count = self.sheets.len();
        let Some(sheet) = self.sheets.get_mut(self.at) else {
            if let Some((id, params)) = self.after.pop_front() {
                self.command(id, params, run)?;
            }
            return Ok(self.has_more());
        };
        if let Some((name, [width, height])) = sheet.new.take() {
            // The comp of a whole artboard is shown by nothing but the comp pasted into.
            let is_board = self.job.placing.board && self.at + 2 == count;
            let folder = match is_board {
                true => COMPS,
                false => NESTED_COMPS,
            };
            let new = json!({
                "name": name,
                "folder": self.target.filed.then_some(folder),
                "width": width,
                "height": height,
                "fps": self.target.frame_rate.as_f64(),
                "duration": self.target.duration,
            });
            let made = self.run("comp.create", new, run)?;
            self.sheets[self.at].comp = Some(read(made["path"].clone())?);
        } else if let Some((which, mut params)) = sheet.layers.pop_front() {
            params["comp"] = json!(sheet.comp);
            params["above"] = json!(sheet.above);
            params["below"] = json!(sheet.below);
            let shown: Vec<_> = (sheet.shows.range(which.clone()))
                .map(|(layer, sheet)| (layer - which.start, *sheet))
                .collect();
            for (layer, of) in shown {
                let comp = self.sheets[of].comp.clone().ok_or("no comp")?;
                let source = AttrSpec::with_value(Value::PrimRef(comp));
                params["layers"][layer]["tree"]["attrs"]["source"] = json!(source);
            }
            let made = self.run("layer.paste_artwork", params, run)?;
            let paths = read_paths(&made["paths"])?;
            let sheet = &mut self.sheets[self.at];
            sheet.above = paths.first().cloned();
            sheet.paths.extend(which.zip(paths));
        } else if let Some((layer, at, prims)) = sheet.parts.pop_front() {
            let mut into = sheet.paths.get(&layer).ok_or("no layer")?.clone();
            for name in at {
                into = into.child(&name).map_err(|e| e.to_string())?;
            }
            let part = json!({"parts": [{"into": into, "prims": prims}]});
            self.run("layer.add_artwork", part, run)?;
        } else if !sheet.hidden.is_empty() {
            let hidden = std::mem::take(&mut sheet.hidden);
            let show: Vec<_> = hidden.iter().filter_map(|i| sheet.paths.get(i)).collect();
            let show = json!({ "show": show });
            self.run("layer.add_artwork", show, run)?;
        } else if let Some((text, kept)) = sheet.texts.pop() {
            let layers = json!({ "layers": [sheet.paths.get(&text)] });
            let made = self.run("text.create_shapes", layers.clone(), run)?;
            let shapes = read_paths(&made["layers"])?;
            for path in &shapes {
                for (attr, value) in &kept {
                    let set = json!({"path": path, "attr": attr, "value": value});
                    self.run("attr.set", set, run)?;
                }
            }
            // (A text of spaces alone has none, and goes, too.)
            self.run("layer.delete", layers, run)?;
            let sheet = &mut self.sheets[self.at];
            sheet.paths.remove(&text);
            sheet.paths.extend(shapes.into_iter().map(|p| (text, p)));
            let of = |(layer, matte): &(usize, usize)| {
                let here = *layer == text || *matte == text;
                let paths = sheet.paths.get(layer).zip(sheet.paths.get(matte));
                paths.filter(|_| here).map(|(l, m)| (l.clone(), m.clone()))
            };
            let mattes: Vec<_> = sheet.mattes.iter().filter_map(of).collect();
            for (layer, matte) in mattes {
                let matte = json!(Value::PrimRef(matte));
                let set = json!({"path": layer, "attr": MATTE, "value": matte});
                self.run("attr.set", set, run)?;
            }
        }
        while self.sheets.get(self.at).is_some_and(Sheet::is_done) {
            self.at += 1;
        }
        Ok(self.has_more())
    }

    fn has_more(&self) -> bool {
        self.at < self.sheets.len() || !self.before.is_empty() || !self.after.is_empty()
    }

    /// One of the commands around the layers. (What it says can be so already.)
    fn command(&mut self, id: &str, params: Json, run: Run<'_>) -> Result<(), String> {
        match self.run(id, params, run) {
            Err(why) if why != NOTHING_CHANGED => Err(why),
            _ => Ok(()),
        }
    }

    /// Nothing of it is in the comp yet.
    pub fn is_untouched(&self) -> bool {
        self.turns.0 == 0
    }

    /// What has become of it.
    pub fn progress(&self) -> Progress {
        self.job.progress()
    }

    /// Another project was opened before it was whole.
    pub fn give_up(&self) {
        self.job.finish(Err("another project was opened".into()));
    }

    /// Runs commands until `longest` has passed or all are done. `true`: there are more, for
    /// another time. What was made goes again if one fails. `frame`: how long the window's last
    /// one took.
    pub fn work(
        &mut self,
        longest: Duration,
        frame: Duration,
        comps: &dyn Comps,
        run: Run<'_>,
    ) -> bool {
        let start = Instant::now();
        if self.first.is_none() {
            self.first = Some(start);
            comps.begins(start);
            self.job.step("wait for the window");
            if self.made.elapsed() >= SLOW {
                tracing::info!(
                    "the artwork waited {:.0?} for the window, whose last frame took {frame:.0?}",
                    self.made.elapsed()
                );
            }
        }
        let more = self.turn(start + longest, run);
        let took = start.elapsed();
        let (turns, all, longest) = self.turns;
        self.turns = (turns + 1, all + took, longest.max(took));
        match more {
            Ok(true) => return true,
            Ok(false) => {
                let (turns, all, longest) = self.turns;
                let between = self.first.map_or(Duration::ZERO, |f| f.elapsed());
                let between = between.saturating_sub(all);
                tracing::info!(
                    "put into the comp in {turns} turns, {all:.0?} of work, {longest:.1?} at most, \
                     {between:.0?} between them"
                );
                self.job.step("paste");
                if let Some(done) = self.done.take() {
                    self.job.finish(Ok(0));
                    done(Ok(()));
                    return false;
                }
                let count = self.sheets.last().map_or(0, |s| s.paths.len());
                (comps).placed(&self.job, &self.target.comp, &self.target.before);
                self.job.finish(Ok(count));
            }
            Err(why) => {
                // Also what was made for it before, and not what the user did meanwhile.
                let _ = run(&take_back(self.target.undo_group));
                if let Some(done) = self.done.take() {
                    done(Err(why.clone()));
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

    /// All of it at once, on a stage of its own.
    pub(crate) fn all(mut self, run: Run<'_>) -> Result<(), String> {
        while self.next(run)? {}
        Ok(())
    }
}

impl Sheet {
    fn is_done(&self) -> bool {
        self.new.is_none()
            && self.layers.is_empty()
            && self.parts.is_empty()
            && self.hidden.is_empty()
            && self.texts.is_empty()
    }
}

/// Where nobody else makes one, also on another computer.
fn new_link() -> Result<PrimPath, String> {
    use std::hash::{BuildHasher as _, RandomState};
    let name = RandomState::new().hash_one(std::time::SystemTime::now());
    let path = format!("{}/ai_{name:016x}", follow::LINKS);
    PrimPath::new(&path).map_err(|e| e.to_string())
}

fn read_paths(made: &Json) -> Result<Vec<PrimPath>, String> {
    serde_json::from_value(made.clone()).map_err(|e| e.to_string())
}

/// Adds the sheet for `artwork` to `out`, after those of the comps in it; which one it is.
fn sheet(
    job: &Job,
    artwork: Artwork,
    target: &Target,
    out: &mut Vec<Sheet>,
) -> Result<usize, String> {
    for warning in &artwork.warnings {
        tracing::info!(%warning, "pasting artwork");
    }
    job.differs(&artwork.unlike);
    let mut files = pictures::files(job, &artwork.images, &target.pictures)?;
    if target.filed {
        for file in &mut files {
            file.folder = Some(PICTURES.into());
        }
    }
    let folder = PrimPath::new(LAYERS_OF_ARTWORK).map_err(|e| e.to_string())?;
    let mut layers: Vec<CopiedLayer> = Vec::with_capacity(artwork.layers.len());
    for tree in artwork.layers {
        layers.push(CopiedLayer {
            path: folder.child(&tree.name).map_err(|e| e.to_string())?,
            tree,
            parent: None,
        });
    }
    let place = |name: &str| layers.iter().position(|l| l.tree.name == name);
    let pictures: Vec<(usize, ImportFile)> = (artwork.images.iter().zip(files))
        .filter_map(|((name, _), file)| Some((place(name)?, file)))
        .collect();
    let mut sheet = Sheet::default();
    for (name, comp) in artwork.comps {
        let Some(layer) = place(&name) else { continue };
        let inside = self::sheet(job, comp.artwork, target, out)?;
        out[inside].new = Some((comp.name, comp.size));
        sheet.shows.insert(layer, inside);
    }
    let is_text = |l: &CopiedLayer| l.tree.spec.attrs.contains_key("text:source");
    if job.placing.outlines {
        let kept = |l: &CopiedLayer| {
            let attrs = KEPT.iter().filter_map(|attr| {
                let value = l.tree.spec.attrs.get(attr)?.value.as_ref()?;
                Some(((*attr).to_owned(), json!(value)))
            });
            attrs.collect()
        };
        let texts = layers.iter().enumerate().filter(|(_, l)| is_text(l));
        sheet.texts = texts.map(|(i, l)| (i, kept(l))).collect();
        let mattes = layers.iter().enumerate().filter_map(|(i, l)| {
            let matte = l
                .tree
                .spec
                .attrs
                .get(MATTE)?
                .value
                .as_ref()?
                .as_prim_ref()?;
            let matte = layers.iter().position(|l| l.path == *matte)?;
            (is_text(l) || is_text(&layers[matte])).then_some((i, matte))
        });
        sheet.mattes = mattes.collect();
    }
    for (i, layer) in layers.iter_mut().enumerate() {
        let rest = bae_motion::split_tree(&mut layer.tree, PART);
        if rest.is_empty() {
            continue;
        }
        let attrs = &mut layer.tree.spec.attrs;
        if !attrs.contains_key("enabled") {
            let off = AttrSpec::with_value(Value::Bool(false));
            attrs.insert("enabled".into(), off);
            sheet.hidden.push(i);
        }
        let rest = rest.into_iter().map(|(at, prims)| (i, at, json!(prims)));
        sheet.parts.extend(rest);
    }
    // From the bottom up, each lot above the one before.
    let mut end = layers.len();
    while end > 0 {
        let mut start = end;
        let (mut prims, mut alone) = (0, true);
        while start > 0 && (prims == 0 || prims < PART || !alone) {
            start -= 1;
            prims += size(&layers[start].tree);
            // Only among layers pasted together does one find its matte, which is right above it.
            let attrs = &layers[start].tree.spec.attrs;
            alone = !attrs.contains_key(MATTE);
        }
        let here = pictures.iter().filter(|(l, _)| (start..end).contains(l));
        let shown: Vec<_> = (here.clone().enumerate())
            .map(|(i, (layer, _))| [layer - start, i])
            .collect();
        let here: Vec<_> = here.map(|(_, file)| file).collect();
        let params = json!({
            "layers": layers[start..end],
            "pictures": here,
            "shown": shown,
        });
        sheet.layers.push_back((start..end, params));
        end = start;
    }
    out.push(sheet);
    Ok(out.len() - 1)
}

fn size(tree: &PrimTree) -> usize {
    1 + tree.children.iter().map(size).sum::<usize>()
}

/// The command that leaves nothing of what was done in `group`.
pub fn take_back(group: Option<UndoGroup>) -> Invocation {
    Invocation::with_params(ids::TAKE_BACK, json!({ UNDO_GROUP: group }))
}

/// A placement with whoever has the comps open.
pub struct InComps<C: Comps + Send> {
    pub placement: Placement,
    pub comps: C,
    /// What to say of a paste that is done.
    pub said: fn(&Progress) -> Option<Said>,
}

impl<C: Comps + Send> Work for InComps<C> {
    fn turn(&mut self, longest: Duration, frame: Duration, run: Run<'_>) -> bool {
        self.placement.work(longest, frame, &self.comps, run)
    }

    fn is_new(&self) -> bool {
        self.placement.is_untouched()
    }

    fn give_up(&mut self) {
        self.placement.give_up();
    }

    fn said(&self) -> Option<Said> {
        (self.said)(&self.placement.progress())
    }
}
