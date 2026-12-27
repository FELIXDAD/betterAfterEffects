//! Window ▸ Collaborators ▸ Follow: the view stays where someone else's is, whatever they work
//! on: a composition, a sequence.

use bae_model::{PrimPath, Stage, Time};
use bae_ui::Workbench;
use bae_ui::presence::Collaborators;

/// Where following put the view last.
#[derive(Debug, Default)]
pub struct Following(Option<Put>);

#[derive(Debug)]
struct Put {
    /// Whom the user follows.
    id: String,
    /// What was open in front then, and its playhead: the user's own move takes it elsewhere.
    view: View,
    /// Theirs. (Not always the same: a time between two frames becomes that of a frame.)
    theirs: (PrimPath, Time),
}

type View = (PrimPath, Option<Time>);

impl Following {
    /// Keeps the view on the followed collaborator's playhead (every frame; `escape`: Esc was
    /// pressed with nothing else taking it). Following stops, as in Figma, when the user goes
    /// elsewhere on their own: moves the time or opens something else, or presses Esc.
    pub fn step(
        &mut self,
        workbench: &mut Workbench,
        stage: &Stage,
        collaborators: &Collaborators,
        escape: bool,
    ) {
        let Some(id) = collaborators.following() else {
            self.0 = None;
            return;
        };
        // (From one to another: the click went to them already.)
        let put = self.0.take().filter(|put| put.id == id);
        let here = |workbench: &Workbench| -> Option<View> {
            let shown = workbench.craft()?.selection();
            Some((shown.open?, shown.time))
        };
        let now = here(workbench);
        if escape
            || put
                .as_ref()
                .is_some_and(|put| Some(&put.view) != now.as_ref())
        {
            collaborators.follow(None);
            return;
        }
        let people = collaborators.get();
        let theirs = people.iter().find(|c| c.id == id);
        let Some(theirs) = theirs.and_then(|c| c.playhead.clone()) else {
            self.0 = put;
            return;
        };
        if put.as_ref().is_some_and(|put| put.theirs == theirs) {
            self.0 = put;
            return;
        }
        let (open, time) = &theirs;
        let there = now.is_some_and(|(o, t)| o == *open && t == Some(*time));
        if there || workbench.show(stage, open, Some(*time)) {
            self.0 = here(workbench).map(|view| Put { id, view, theirs });
        }
    }
}
