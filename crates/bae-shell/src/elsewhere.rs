//! What another program of the family is for: a drawing in BAE, a composition in BAI. This one
//! draws it; it is changed there, in the same project, which both have open as two people
//! would, each seeing the other's changes as they are made.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bae_model::{PrimPath, PrimType, Stage};
use bae_platform::{AppDirs, PRODUCTS, Product, product, programs};
use bae_ui::Invocation;
use bae_ui::action::ids;
use bae_ui::dialog::{Alert, AlertButton, AlertKind};

use crate::i18n::tr;
use crate::ui::PendingAlert;

/// Another program may know a project a little earlier than what was just made in it.
const PATIENCE: Duration = Duration::from_secs(10);

pub const SAVE_FIRST: &str = "Save the project as a BAE project first. {name} then opens the same one, and each program sees the other’s changes at once.";
pub const NOT_HERE: &str = "This is changed in {name}, which was not found on this computer. Start {name} once, wherever it is, and it will be found.";
pub const TRIED_APART: &str = "This is changed in {name}. Programs that are here to be tried cannot open things in each other yet; the released ones can.";
pub const NOT_STARTED: &str = "Could not start {name}: {error}";
pub const NOT_THERE: &str = "What was to be shown is not in this project.";

/// Whose `path` is, by the drawing, sequence or composition it is or is in. (The nearest: a
/// composition's layer is the composition's, whatever it shows.)
pub fn program_of(stage: &Stage, path: &PrimPath) -> Option<&'static Product> {
    let mut at = Some(path.clone());
    while let Some(path) = at {
        let workspace = stage.prim(&path).and_then(|prim| {
            [
                (PrimType::COMP, "motion"),
                (PrimType::DRAWING, "draw"),
                (PrimType::SEQUENCE, "edit"),
                (PrimType::PHOTO, "photo"),
            ]
            .into_iter()
            .find(|(kind, _)| prim.is_a(kind))
        });
        if let Some((_, workspace)) = workspace {
            let mut all = PRODUCTS.iter().copied();
            return all.find(|p| p.workspace == workspace);
        }
        at = path.parent();
    }
    None
}

/// Opens the project at `place` in `program`, at `what`. What to say when it does not.
pub fn open(
    dirs: Option<&AppDirs>,
    program: &Product,
    place: Option<&Path>,
    what: &PrimPath,
) -> Result<(), PendingAlert> {
    let name = |text: &str| tr(text).replace("{name}", program.name);
    // (Each has folders of its own, and would not find the other however often that is started.)
    if bae_platform::trial().is_some() {
        let text = name(TRIED_APART);
        return Err(PendingAlert::new(Alert::ok(AlertKind::Info, text)));
    }
    let Some(place) = place.filter(|p| crate::collab::is_team_project(p)) else {
        // (Two cannot work on one that is nowhere, or on After Effects' own.)
        let buttons = vec![
            AlertButton::new(tr("Save As...")).default(),
            AlertButton::new(tr("Cancel")).cancel(),
        ];
        return Err(PendingAlert {
            alert: Alert::new(AlertKind::Info, name(SAVE_FIRST), buttons),
            then: vec![Some(Invocation::new(ids::SAVE_AS)), None],
        });
    };
    let Some(exe) = dirs.and_then(|dirs| programs::find(&dirs.common_state, program)) else {
        let text = name(NOT_HERE);
        return Err(PendingAlert::new(Alert::ok(AlertKind::Info, text)));
    };
    let arguments = vec![
        place.into(),
        OsString::from("--show"),
        OsString::from(what.as_str()),
    ];
    programs::start(&exe, arguments).map_err(|error| {
        let text = name(NOT_STARTED).replace("{error}", &error.to_string());
        PendingAlert::new(Alert::ok(AlertKind::Error, text))
    })
}

/// An instance that already runs is handed files only: what to show goes along as one.
const SHOW: &str = "show:";

/// `paths` with what is to be shown.
pub fn with_show(mut paths: Vec<PathBuf>, show: Option<&str>) -> Vec<PathBuf> {
    paths.extend(show.map(|what| PathBuf::from(format!("{SHOW}{what}"))));
    paths
}

/// What [`with_show`] put together.
pub fn take_show(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Option<PrimPath>) {
    let mut show = None;
    let mut files = Vec::new();
    for path in paths {
        match path.to_str().and_then(|p| p.strip_prefix(SHOW)) {
            Some(what) => show = PrimPath::new(what).ok(),
            None => files.push(path),
        }
    }
    (files, show)
}

/// What another program asked to see in the project at `place`, until it is there.
#[derive(Debug)]
pub struct Asked {
    what: PrimPath,
    place: PathBuf,
    /// Since when that project is open.
    since: Option<Instant>,
}

/// What to do about it now.
#[derive(Debug, PartialEq)]
pub enum Then {
    Show(PrimPath),
    /// Another project is open: the user is asked what becomes of it, or it is being read.
    NotOpen,
    /// It is not in the project yet.
    Wait,
    /// It did not come.
    GiveUp,
}

impl Asked {
    pub fn new(what: PrimPath, place: PathBuf) -> Self {
        Asked {
            what,
            place,
            since: None,
        }
    }

    /// Whether that is the project at `open`.
    pub fn is_in(&self, open: Option<&Path>) -> bool {
        open.is_some_and(|open| {
            open.file_name() == self.place.file_name()
                && crate::document::same_path(open, &self.place)
        })
    }

    pub fn now(&mut self, open: Option<&Path>, stage: &Stage, now: Instant) -> Then {
        if !self.is_in(open) {
            return Then::NotOpen;
        }
        let since = *self.since.get_or_insert(now);
        match stage.prim(&self.what) {
            Some(_) => Then::Show(self.what.clone()),
            None if now < since + PATIENCE => Then::Wait,
            None => Then::GiveUp,
        }
    }
}

/// This program, for the others.
pub fn remember_this(dirs: &AppDirs) {
    let known = std::env::current_exe()
        .and_then(|exe| programs::remember(&dirs.common_state, product(), &exe));
    if let Err(error) = known {
        tracing::warn!("the other programs do not learn where this one is: {error}");
    }
}

#[cfg(test)]
mod tests {
    use bae_model::{AuthorId, CommandRegistry};
    use bae_platform::{BAE, BAI, BPR, Launch, record_launches, take_launches};
    use serde_json::json;

    use super::*;

    fn path(p: &str) -> PrimPath {
        PrimPath::new(p).unwrap()
    }

    fn stage() -> Stage {
        let mut stage = Stage::new();
        let commands = CommandRegistry::with_builtins();
        let author = AuthorId::new("user:test").unwrap();
        for (path, kind) in [
            ("/c", "Comp"),
            ("/c/layer", "Layer"),
            ("/d", "Drawing"),
            ("/d/l", "ArtLayer"),
            ("/s", "Sequence"),
            ("/a", "Asset"),
        ] {
            let params = json!({"path": path, "prim_type": kind});
            commands
                .execute(&mut stage, &author, "prim.create", params)
                .unwrap();
        }
        stage
    }

    #[test]
    fn a_thing_is_the_programs_that_changes_it() {
        let stage = stage();
        let of = |p: &str| program_of(&stage, &path(p));
        assert_eq!(of("/c/layer"), Some(&BAE));
        assert_eq!(of("/d"), Some(&BAI));
        assert_eq!(of("/d/l"), Some(&BAI));
        assert_eq!(of("/s"), Some(&BPR));
        assert_eq!(of("/a"), None);
        assert_eq!(of("/gone"), None);
    }

    #[test]
    fn the_same_project_opens_at_it() {
        record_launches();
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::under_root(dir.path());
        let project = dir.path().join("Film.bae");
        let what = path("/d");
        let try_it = |place: Option<&Path>| open(Some(&dirs), &BAI, place, &what);
        // One that is not saved, one of After Effects', and no BAI here.
        let aep = dir.path().join("Film.aep");
        for place in [None, Some(aep.as_path())] {
            let ask = try_it(place).unwrap_err();
            assert_eq!(ask.then[0].as_ref().unwrap().id, ids::SAVE_AS);
        }
        assert_eq!(try_it(Some(&project)).unwrap_err().then, [None]);
        let exe = dir.path().join("bai");
        std::fs::write(&exe, b"").unwrap();
        programs::remember(&dirs.common_state, &BAI, &exe).unwrap();
        take_launches();
        assert!(try_it(Some(&project)).is_ok());
        let arguments = ["--show", "/d"].map(OsString::from);
        let arguments = [project.clone().into()].into_iter().chain(arguments);
        assert_eq!(take_launches(), [Launch::Program(exe, arguments.collect())]);
        // And that is what a running one hears.
        let sent = with_show(vec![project.clone()], Some("/d"));
        assert_eq!(take_show(sent), (vec![project], Some(what)));
    }

    #[test]
    fn what_was_just_made_is_waited_for() {
        let mut stage = Stage::new();
        let place = Path::new("/films/Film.bae");
        let mut asked = Asked::new(path("/d"), place.to_owned());
        let now = Instant::now();
        // (However long the user takes to say what becomes of the last one.)
        for open in [None, Some(Path::new("/films/Other.bae"))] {
            assert_eq!(asked.now(open, &stage, now), Then::NotOpen);
        }
        let now = now + 3 * PATIENCE;
        assert_eq!(asked.now(Some(place), &stage, now), Then::Wait);
        let late = now + 2 * PATIENCE;
        assert_eq!(asked.now(Some(place), &stage, late), Then::GiveUp);
        CommandRegistry::with_builtins()
            .execute(
                &mut stage,
                &AuthorId::new("user:test").unwrap(),
                "prim.create",
                json!({"path": "/d", "prim_type": "Drawing"}),
            )
            .unwrap();
        assert_eq!(asked.now(Some(place), &stage, now), Then::Show(path("/d")));
    }
}
