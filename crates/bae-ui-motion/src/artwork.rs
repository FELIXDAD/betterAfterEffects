//! Edit ▸ Paste of vector artwork another program copied (Illustrator's Edit ▸ Copy):
//! its objects as editable layers in the comp.
//!
//! It is read and turned into layers on a thread of its own: Illustrator makes what it copied
//! only when asked for it, and takes half a second for that when it is busy. That part is
//! common to BAE and BAI (`bae-ui-artwork`), what becomes of it in a comp needs no window
//! (`bae-artwork`); here is what is the session's.

pub(crate) mod follow;
mod out;

use std::sync::Arc;
use std::time::Instant;

use bae_interop_ai::{Placing, Where};
use bae_model::{PrimPath, Stage, Time, UNDO_GROUP, UndoGroup};
use bae_ui::{Actions, Invocation, PanelContext};
use bae_ui_artwork::{Here, How, Paste, TakesArtwork};
use serde_json::json;

pub use bae_artwork::{
    COMPS, Drawn, InComps, Job, NOTHING_CHANGED, Place, Placement, Progress, Target,
};
pub use bae_ui_artwork::{Clipboard, Source, System};
pub(crate) use out::{Format, copied, export, exported};

use crate::common;
use crate::session::{Pending, Session, SharedSession, WeakSession};
use bae_artwork::Comps;
use bae_ui::work::{Project, Work};

pub(crate) const NO_COMP: &str = "Open a composition to paste the copied artwork into.";
pub(crate) const NOTHING: &str = "There is nothing on the clipboard that can be pasted here.";
/// Paste in Front, in Back, on All Artboards.
pub(crate) const NOT_THERE_YET: &str = "BAE does not have this way to paste yet.";
pub(crate) use bae_ui_artwork::NOT_PASTED;

/// Works on a [`Placement`] on the document's thread: a resource of the app while it has a
/// window.
#[derive(Clone)]
pub struct Paster(Arc<dyn Fn(Placement) + Send + Sync>);

impl Paster {
    pub fn new(paste: impl Fn(Placement) + Send + Sync + 'static) -> Self {
        Paster(Arc::new(paste))
    }

    fn paste(&self, placement: Placement) {
        (self.0)(placement);
    }
}

/// The session has the comps open; what was pasted is selected in it.
impl Comps for SharedSession {
    fn front(&self) -> Option<(PrimPath, Vec<PrimPath>)> {
        let s = self.lock();
        Some((s.active_comp.clone()?, s.selected_layers.clone()))
    }

    fn time(&self, comp: &PrimPath) -> Time {
        self.lock().time(comp)
    }

    fn begins(&self, at: Instant) {
        self.lock().artwork.begins(at);
    }

    fn placed(&self, job: &Arc<Job>, comp: &PrimPath, before: &[PrimPath]) {
        let mut s = self.lock();
        s.expect(Pending::NewLayers {
            comp: comp.clone(),
            before: before.to_vec(),
        });
        s.artwork.placed(job);
    }
}

/// What motion says of artwork, for Illustrator's panel and the shell.
struct IntoComps {
    session: WeakSession,
}

/// A comp artwork goes into.
struct InComp {
    target: Target,
    session: SharedSession,
}

/// A placement as the shell works on it.
pub fn work(placement: Placement, session: SharedSession) -> Box<dyn Work> {
    Box::new(InComps {
        placement,
        comps: session,
        said: bae_ui_artwork::unlike::said,
    })
}

impl SharedSession {
    /// What the shell and Illustrator's panel ask of this session; the module registers it.
    pub fn takes_artwork(&self) -> Arc<dyn TakesArtwork> {
        Arc::new(IntoComps {
            session: self.downgrade(),
        })
    }
}

impl TakesArtwork for IntoComps {
    fn window(&self, front: bool) {
        if let Some(session) = self.session.upgrade() {
            session.lock().artwork.window(front);
        }
    }

    fn here(&self, stage: &Stage) -> Option<Here> {
        let info = common::active_comp(stage, &self.session.upgrade()?)?;
        Some(Here {
            name: info.name,
            size: [info.width, info.height],
        })
    }

    /// At the playhead, as the panel does it in After Effects; into a comp made for it where
    /// none is open.
    fn goes(&self, project: &mut dyn Project, how: &How<'_>) -> Result<Box<dyn Place>, String> {
        // (After Effects has neither of the others.)
        if !matches!(how.at, Where::Middle | Where::InPlace) {
            return Err(NOT_THERE_YET.into());
        }
        let session = self.session.upgrade().ok_or("the window is closed")?;
        let open = |stage: &Stage| Target::of(stage, &session).map(|t| t.at_playhead(&session));
        let mut target = open(project.stage());
        if target.is_none() {
            let group = UndoGroup::new();
            let [width, height] = how.size.map(|v| v.round().clamp(4.0, 30_000.0) as u32);
            let mut params = json!({"width": width, "height": height, "folder": COMPS});
            params[UNDO_GROUP] = json!(group);
            let made = project.run(&Invocation::with_params("comp.create", params))?;
            if let Ok(comp) = serde_json::from_value::<PrimPath>(made["path"].clone()) {
                session.lock().open_comp(&comp);
                target = open(project.stage());
            }
            if let Some(target) = &mut target {
                target.undo_group = Some(group);
            }
        }
        let target = target.ok_or("there is no comp to paste into")?;
        Ok(Box::new(InComp {
            target: target.beside(how.project),
            session,
        }))
    }
}

impl Place for InComp {
    fn project(&self) -> Option<&std::path::Path> {
        self.target.project()
    }

    fn undo_group(&self) -> Option<bae_model::UndoGroup> {
        self.target.undo_group
    }

    fn place(
        self: Box<Self>,
        copied: bae_interop_ai::Copied,
        job: &Arc<Job>,
    ) -> Result<Box<dyn Work>, String> {
        let fonts = copied.fonts();
        let placement = Placement::new(job, &copied, self.target)?;
        job.look_for_fonts(fonts);
        Ok(work(placement, self.session))
    }
}

/// Says in the window, and in the log, why Paste did nothing.
fn say(cx: &PanelContext<'_>, why: &'static str) {
    crate::why::say(cx, crate::actions::ids::PASTE, why);
}

/// Edit ▸ Paste, where neither BAE nor another program has something for it.
pub(crate) fn paste_nothing(cx: &PanelContext<'_>) {
    say(cx, NOTHING);
}

/// Edit ▸ Paste. False: another program's artwork is not what was copied last. Whatever else
/// keeps it from the comp is said.
pub(crate) fn paste(cx: &PanelContext<'_>, session: &SharedSession) -> bool {
    if session.lock().artwork.is_lost() {
        let text = "Another program interrupted Illustrator's copy. Copy once more in Illustrator.";
        say(cx, text);
        return true;
    }
    let copy = session.lock().artwork.last();
    let Some(copy) = copy else {
        let (artwork, now, own) = session.lock().artwork.state();
        tracing::info!(
            "Paste: artwork on the clipboard: {artwork}, its number {now:?}, at BAE's copy {own:?}"
        );
        return false;
    };
    let Some(target) = Target::of(cx.stage, session) else {
        say(cx, NO_COMP);
        return true;
    };
    let resources = cx.resources;
    let project = resources.get::<bae_ui::files::ProjectFile>();
    let project = project.and_then(|p| p.get());
    let target = target.beside(project.as_deref());
    // (Without a window there is nobody to press it.)
    let window = resources.get::<Paster>().zip(resources.get::<Actions>());
    let Some((paster, actions)) = window.map(|(p, a)| (p.clone(), a.clone())) else {
        return false;
    };
    let desktop = resources.get::<crate::script_services::Desktop>().cloned();
    let paste = Paste {
        copy,
        job: Job::new(Placing::default()),
        draw: desktop.map(|desktop| -> bae_ui_artwork::Drawer {
            Arc::new(move |stage: &Stage, comp: &PrimPath| desktop.draw(stage, comp))
        }),
        project,
        actions,
    };
    paste.start(move |job, copied| job.place(copied, target, |p| paster.paste(p)))
}

impl Session {
    /// Paste reads what other programs copy, too.
    pub fn use_system_clipboard(&mut self) {
        self.artwork = Clipboard::system();
    }
}
