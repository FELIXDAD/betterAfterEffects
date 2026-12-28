//! Make Subclip and Edit Subclip: of what, until their windows ask how (`dialogs/subclip.rs`).

use bae_edit::query;
use bae_model::{PrimPath, Stage, Time};
use bae_ui::PanelContext;

use crate::session::{Deck, EditSession, Marks};

pub(crate) const MAKE: &str = "edit.make_subclip";
pub(crate) const EDIT: &str = "edit.edit_subclip";

pub(crate) const MAKE_WINDOW: &str = "pr.subclip";
pub(crate) const EDIT_WINDOW: &str = "pr.edit_subclip";

/// The item a subclip is made of, or the subclip, and from where to where it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked {
    pub item: PrimPath,
    pub ends: (Time, Time),
}

impl Asked {
    fn of(stage: &Stage, item: &PrimPath, (from, to): Marks) -> Option<Self> {
        let source = query::source(stage, item)?;
        let all = source.duration.map(|long| (Time::ZERO, long));
        let (first, last) = source.part.or(all)?;
        Some(Asked {
            item: item.clone(),
            ends: (from.unwrap_or(first), to.unwrap_or(last)),
        })
    }
}

/// What the key or the menu is for: what the source monitor shows between its marks, where that
/// is in front; what a selected clip shows of its source, or in the project panel an item.
fn meant(
    session: &EditSession,
    stage: &Stage,
    in_project: bool,
    is: impl Fn(&PrimPath) -> bool,
) -> Option<Asked> {
    if session.deck == Deck::Source {
        let item = session.active.as_ref()?;
        return Asked::of(stage, item, session.marks_of(item));
    }
    let clips = session.chosen();
    let clips = clips.iter().filter(|_| !in_project);
    let clip = session.timeline().and_then(|t| {
        let mut own = clips.filter_map(|c| Some(t.clip(c)?.1));
        own.find(|c| c.source.as_ref().is_some_and(&is))
    });
    if let Some(clip) = clip {
        let place = &clip.place;
        let ends = [place.start(), place.end()].map(|t| clip.source_at(t));
        // (What holds a frame shows no part that has two ends.)
        let marks = match clip.remapped != clip.course.is_some() || clip.hold.is_some() {
            true => (None, None),
            false => (Some(ends[0].min(ends[1])), Some(ends[0].max(ends[1]))),
        };
        return Asked::of(stage, clip.source.as_ref()?, marks);
    }
    let item = session.items.iter().find(|i| is(i))?;
    let source = session.source.as_ref().map(|s| s.lock().marks_of(item));
    Asked::of(stage, item, source.unwrap_or_default())
}

/// Opens the window, if there is something it could be about.
pub(crate) fn run(session: &mut EditSession, cx: &mut PanelContext<'_>, id: &str) {
    let stage = cx.stage;
    let in_project = cx.panel.kind() == "edit_project";
    let is_part = |item: &PrimPath| query::whole(stage, item) != *item;
    let (window, asked, none) = match id {
        MAKE => {
            // (Text of the sequence is no item of the project.)
            let is = |i: &PrimPath| !bae_motion::graphics::is_graphic(stage, i);
            let asked = meant(session, stage, in_project, is);
            (MAKE_WINDOW, asked, "No clip is selected.")
        }
        _ => {
            // (All of it is edited, whatever a clip shows.)
            let asked = meant(session, stage, in_project, is_part);
            let asked = asked.and_then(|a| Asked::of(stage, &a.item, (None, None)));
            (EDIT_WINDOW, asked, "No subclip is selected.")
        }
    };
    if asked.is_none() {
        return cx.notice(none);
    }
    session.part = asked;
    cx.invoke(window);
}

/// What the window that opens is about.
pub(crate) fn asked(session: &mut EditSession) -> Option<Asked> {
    let own = session.part.take();
    own.or_else(|| session.source.as_ref()?.lock().part.take())
}
