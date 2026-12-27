//! What BPS has open and selected: the panels share it. Not in the project; commands are told
//! what they are about.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use bae_app::Resources;
use bae_model::{PrimPath, Stage};
use bae_photo::query;
use bae_ui_panels::view::Look;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use crate::brushes::Set;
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
            tool: "move",
            chosen: BTreeMap::new(),
            chosen_before: BTreeMap::new(),
            marquee: Marquee::default(),
            sets: BTreeMap::new(),
            digit: None,
            foreground: [0.0; 3],
            background: [1.0; 3],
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

impl PhotoState {
    pub fn set_of(&self, tool: &str) -> Set {
        self.sets.get(tool).cloned().unwrap_or_default()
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

    /// The selected layers of the document in front that are there; if there are none, the
    /// topmost (a document has one that is active).
    pub fn layers(&mut self, stage: &Stage) -> Vec<PrimPath> {
        let Some(photo) = self.photo(stage) else {
            return Vec::new();
        };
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
