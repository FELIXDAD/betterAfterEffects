//! What BPS has open and selected: the panels share it. Not in the project; commands are told
//! what they are about.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_app::Resources;
use bae_model::{PrimPath, Stage};
use bae_photo::query;
use bae_ui_panels::view::Look;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use crate::brushes::Set;
use crate::colors::Picking;
use crate::selecting::{Chosen, Marquee};

/// An app resource.
pub type SharedPhoto = Arc<Mutex<PhotoState>>;

/// What is in front, and what of it is selected.
pub struct PhotoState {
    photo: Option<PrimPath>,
    /// Those with a tab, in their order.
    tabs: Vec<PrimPath>,
    /// Those whose tab was closed.
    closed: Vec<PrimPath>,
    /// Of each document the layers that are selected, the one chosen last at the end.
    selected: BTreeMap<PrimPath, Vec<PrimPath>>,
    /// The layers there were when a new one was asked for, which will be the one that is selected.
    before_new: Option<BeforeNew>,
    /// The tool in use, by its name in the table; and the one before.
    pub tool: &'static str,
    /// What is selected of each document, and what was before there was nothing.
    chosen: BTreeMap<PrimPath, Arc<Chosen>>,
    pub chosen_before: BTreeMap<PrimPath, Arc<Chosen>>,
    /// How the tools that select are set.
    pub marquee: Marquee,
    /// How the tools that paint are set, by their names.
    pub sets: BTreeMap<&'static str, Set>,
    /// The digit that was pressed last, and when.
    pub digit: Option<(u8, Instant)>,
    /// Red, green, blue, 0–1.
    pub foreground: [f64; 3],
    pub background: [f64; 3],
    /// One of them is picked in a window.
    pub picking: Option<Picking>,
    /// What is seen of each document.
    pub looks: BTreeMap<PrimPath, Look>,
    /// Pixels of the screen to a point of it. (100 % is a pixel of the document on one of these.)
    pub fine: f64,
    pub rulers: bool,
    /// Where the pointer is on the document in front.
    pub pointer: Option<[f64; 2]>,
    /// What menus and keys asked of the canvas, until it is drawn.
    asked: Vec<String>,
}

impl Default for PhotoState {
    fn default() -> Self {
        PhotoState {
            photo: None,
            tabs: Vec::new(),
            closed: Vec::new(),
            selected: BTreeMap::new(),
            before_new: None,
            tool: "move",
            chosen: BTreeMap::new(),
            chosen_before: BTreeMap::new(),
            marquee: Marquee::default(),
            sets: BTreeMap::new(),
            digit: None,
            foreground: [0.0; 3],
            background: [1.0; 3],
            picking: None,
            looks: BTreeMap::new(),
            fine: 1.0,
            rulers: false,
            pointer: None,
            asked: Vec::new(),
        }
    }
}

pub fn of(resources: &Resources) -> SharedPhoto {
    resources.get::<SharedPhoto>().cloned().unwrap_or_default()
}

/// The layers of the document in front when a new one was asked for.
struct BeforeNew {
    asked: Instant,
    /// Of the project, when it was looked for last.
    revision: u64,
    layers: BTreeSet<PrimPath>,
}

/// Those in groups, too.
fn all_layers(stage: &Stage, within: &PrimPath) -> Vec<PrimPath> {
    let mut all = Vec::new();
    for layer in query::layers(stage, within) {
        if layer.kind.is_group() {
            all.extend(all_layers(stage, &layer.path));
        }
        all.push(layer.path);
    }
    all
}

impl PhotoState {
    pub fn set_of(&self, tool: &str) -> Set {
        self.sets.get(tool).cloned().unwrap_or_default()
    }

    /// The foreground color, or the background color.
    pub fn color_of(&mut self, back: bool) -> &mut [f64; 3] {
        match back {
            true => &mut self.background,
            false => &mut self.foreground,
        }
    }

    /// The documents with a tab: new ones get one, at the end.
    pub fn tabs(&mut self, stage: &Stage) -> &[PrimPath] {
        let all = query::photos(stage);
        self.tabs.retain(|p| all.contains(p));
        self.closed.retain(|p| all.contains(p));
        for photo in all {
            if !self.tabs.contains(&photo) && !self.closed.contains(&photo) {
                self.tabs.push(photo);
            }
        }
        &self.tabs
    }

    /// The one in front.
    pub fn photo(&mut self, stage: &Stage) -> Option<PrimPath> {
        let front = self.photo.take();
        let tabs = self.tabs(stage);
        let front = front.filter(|p| tabs.contains(p));
        let front = front.or_else(|| tabs.last().cloned());
        self.photo.clone_from(&front);
        front
    }

    /// As they were when somebody looked last.
    pub fn now(&self) -> (Option<&PrimPath>, &[PrimPath]) {
        let selected = self.photo.as_ref().and_then(|p| self.selected.get(p));
        (self.photo.as_ref(), selected.map_or(&[], Vec::as_slice))
    }

    pub fn known_tabs(&self) -> &[PrimPath] {
        &self.tabs
    }

    pub fn show(&mut self, photo: PrimPath) {
        self.closed.retain(|p| *p != photo);
        if !self.tabs.contains(&photo) {
            self.tabs.push(photo.clone());
        }
        self.photo = Some(photo);
    }

    pub fn close(&mut self, photo: PrimPath) {
        self.tabs.retain(|p| *p != photo);
        if self.photo.as_ref() == Some(&photo) {
            self.photo = None;
        }
        self.closed.push(photo);
    }

    /// The one whose tab was closed last has one again. `false`: there is none.
    pub fn reopen(&mut self, stage: &Stage) -> bool {
        self.tabs(stage);
        let last = self.closed.last().cloned();
        last.map(|photo| self.show(photo)).is_some()
    }

    /// Those without a tab.
    pub fn closed(&mut self, stage: &Stage) -> Vec<PrimPath> {
        self.tabs(stage);
        self.closed.clone()
    }

    /// The selected layers of the document in front that are there; if there are none, the
    /// topmost (a document has one that is active).
    pub fn layers(&mut self, stage: &Stage) -> Vec<PrimPath> {
        let Some(photo) = self.photo(stage) else {
            return Vec::new();
        };
        if let Some(before) = &mut self.before_new
            && before.revision != stage.revision()
        {
            before.revision = stage.revision();
            let mut new = all_layers(stage, &photo);
            new.retain(|layer| !before.layers.contains(layer));
            // (It came to nothing: what somebody else makes later is not it.)
            let late = before.asked.elapsed() > Duration::from_secs(5);
            if !new.is_empty() || late {
                self.before_new = None;
            }
            if !new.is_empty() && !late {
                self.selected.insert(photo.clone(), new);
            }
        }
        let selected = self.selected.entry(photo.clone()).or_default();
        selected.retain(|l| query::layer(stage, l).is_some());
        if selected.is_empty() {
            let top = query::layers(stage, &photo).into_iter().next();
            selected.extend(top.map(|l| l.path));
        }
        selected.clone()
    }

    /// The one new things go above, and that is painted on.
    pub fn active(&mut self, stage: &Stage) -> Option<PrimPath> {
        self.layers(stage).pop()
    }

    pub fn select(&mut self, layers: Vec<PrimPath>) {
        if let Some(photo) = &self.photo {
            self.selected.insert(photo.clone(), layers);
        }
    }

    /// The command that runs next makes a layer in the document in front: that is selected then.
    pub fn select_new_after(&mut self, stage: &Stage) {
        if let Some(photo) = self.photo(stage) {
            self.before_new = Some(BeforeNew {
                asked: Instant::now(),
                revision: stage.revision(),
                layers: all_layers(stage, &photo).into_iter().collect(),
            });
        }
    }

    /// What is selected of a document is this now.
    pub fn choose(&mut self, photo: &PrimPath, now: Option<Arc<Chosen>>) {
        let was = match now {
            Some(now) => {
                now.used();
                self.chosen.insert(photo.clone(), now)
            }
            None => self.chosen.remove(photo),
        };
        if let Some(was) = was {
            if self
                .chosen
                .get(photo)
                .is_none_or(|now| !Arc::ptr_eq(now, &was))
            {
                was.unused();
            }
            self.chosen_before.insert(photo.clone(), was);
        }
    }

    /// What is selected of a document: known, or still being worked out.
    pub fn seen(&self, photo: &PrimPath) -> Option<Arc<Chosen>> {
        self.chosen.get(photo).cloned()
    }

    /// What is selected of a document, for whoever does something with it: waits until it is known.
    pub fn chosen(&mut self, photo: &PrimPath) -> Option<Arc<Chosen>> {
        let now = self.seen(photo)?;
        now.pixels();
        self.settle(photo);
        self.seen(photo)
    }

    /// Where nothing came of it nothing is selected. The reason, if that is an error.
    pub fn settle(&mut self, photo: &PrimPath) -> Option<String> {
        let why = match self.chosen.get(photo)?.is_something()? {
            Ok(true) => return None,
            Ok(false) => None,
            Err(why) => Some(why.to_owned()),
        };
        self.chosen.remove(photo);
        why
    }

    pub fn ask(&mut self, action: &str) {
        self.asked.push(action.to_owned());
    }

    pub fn asked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.asked)
    }

    /// Another project is open; `kept`: [`PhotoState::kept`] of when it was saved.
    pub fn begin(&mut self, stage: &Stage, kept: &Value) {
        let (tool, sets) = (self.tool, std::mem::take(&mut self.sets));
        let colors = (self.foreground, self.background);
        *self = PhotoState {
            tool,
            sets,
            marquee: self.marquee.clone(),
            foreground: colors.0,
            background: colors.1,
            fine: self.fine,
            rulers: self.rulers,
            ..PhotoState::default()
        };
        let path = |v: &Value| PrimPath::new(v.as_str()?).ok();
        let list = |key: &str| {
            let list = kept.get(key).and_then(Value::as_array);
            list.map(|l| l.iter().filter_map(path).collect::<Vec<_>>())
        };
        if let Some(open) = list("open") {
            let all = query::photos(stage);
            self.closed = all.into_iter().filter(|p| !open.contains(p)).collect();
            self.tabs = open;
        }
        self.photo = kept.get("active").and_then(path);
        let looks = kept.get("looks").and_then(Value::as_object);
        for (photo, look) in looks.into_iter().flatten() {
            let look = serde_json::from_value(look.clone());
            if let (Ok(photo), Ok(look)) = (PrimPath::new(photo), look) {
                self.looks.insert(photo, look);
            }
        }
    }

    /// For the project's view.
    pub fn kept(&self) -> Map<String, Value> {
        let mut out = Map::new();
        if self.tabs.is_empty() {
            return out;
        }
        let looks = self
            .looks
            .iter()
            .filter(|(photo, _)| self.tabs.contains(photo));
        let looks = looks.filter_map(|(p, l)| Some((p.to_string(), serde_json::to_value(l).ok()?)));
        out.insert("open".to_owned(), json!(self.tabs));
        out.insert("active".to_owned(), json!(self.photo));
        out.insert("looks".to_owned(), Value::Object(looks.collect()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_blocks::{Blocks, OpenBlocks};
    use bae_model::{AuthorId, CommandRegistry};

    #[test]
    fn a_new_layer_is_the_one_that_is_selected() {
        let dir = tempfile::tempdir().unwrap();
        let open = OpenBlocks::default();
        open.set(Some(Blocks::new(dir.path(), None)));
        let mut commands = CommandRegistry::new();
        bae_photo::register_commands(&mut commands, &open).unwrap();
        let (mut stage, me) = (Stage::new(), AuthorId::new("user:me").unwrap());
        let run = |stage: &mut Stage, id: &str, params: Value| {
            let done = commands.execute(stage, &me, id, params).unwrap();
            PrimPath::new(done.output["path"].as_str().unwrap()).unwrap()
        };
        let size = json!({"name": "a", "size": [64, 64], "background": "white"});
        let photo = run(&mut stage, "photo.create", size);
        let mut state = PhotoState::default();
        let ground = state.layers(&stage);
        assert_eq!(ground.len(), 1);
        state.select_new_after(&stage);
        assert_eq!(state.layers(&stage), ground);
        let group = json!({"within": photo, "name": "g", "kind": "group"});
        let group = run(&mut stage, "photo.create_layer", group);
        assert_eq!(state.layers(&stage), std::slice::from_ref(&group));
        state.select_new_after(&stage);
        let inner = run(&mut stage, "photo.create_layer", json!({"within": group}));
        assert_eq!(state.active(&stage), Some(inner.clone()));
        // One that nobody here asked for is not taken.
        run(&mut stage, "photo.create_layer", json!({"within": photo}));
        assert_eq!(state.layers(&stage), [inner]);
    }
}
