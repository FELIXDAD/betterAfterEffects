//! Steps to undo that change nothing in the project: what is selected in a photo document.
//! They are among the steps that do ([`bae_model::OwnStep`]), and nobody else has them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use bae_model::OwnStep;

use crate::Invocation;

/// What a panel changed of its own.
pub trait OwnChange: Send + Sync + 'static {
    /// Takes it back, or (`back` is `false`) does it again. `false`: what it is about is gone, or
    /// is so already: the step before it is undone, too.
    fn swap(&self, back: bool) -> bool;
}

/// App resource: such steps on their way from a panel to the undo.
#[derive(Clone, Default)]
pub struct OwnSteps(Arc<Mutex<Waiting>>);

#[derive(Default)]
struct Waiting {
    count: u64,
    steps: BTreeMap<u64, Arc<dyn OwnChange>>,
}

impl OwnSteps {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// To be invoked after the change was made: it is a step from then on, in its order among the
    /// commands. `label`: what the undo calls it.
    pub fn step(&self, label: &str, change: Arc<dyn OwnChange>) -> Invocation {
        let mut waiting = self.lock();
        waiting.count += 1;
        let count = waiting.count;
        waiting.steps.insert(count, change);
        let params = serde_json::json!({ "step": count, "label": label });
        Invocation::with_params(crate::action::ids::OWN_STEP, params)
    }

    /// The step that `params` of such an invocation mean, with its label.
    pub fn take(&self, params: &serde_json::Value) -> Option<(String, OwnStep)> {
        let label = params.get("label")?.as_str()?.to_owned();
        let step = self.lock().steps.remove(&params.get("step")?.as_u64()?)?;
        Some((label, OwnStep(Arc::new(step))))
    }
}

/// [`OwnChange::swap`] of a step of the undo.
pub fn swap(step: &OwnStep, back: bool) -> bool {
    let change = step.0.downcast_ref::<Arc<dyn OwnChange>>();
    change.is_some_and(|change| change.swap(back))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, Stage};

    struct Set(Arc<Mutex<i32>>, [i32; 2]);

    impl OwnChange for Set {
        fn swap(&self, back: bool) -> bool {
            let to = self.1[usize::from(!back)];
            std::mem::replace(&mut *self.0.lock().unwrap(), to) != to
        }
    }

    #[test]
    fn a_step_of_a_panel_is_undone_and_done_again() {
        let (steps, value) = (OwnSteps::default(), Arc::new(Mutex::new(5)));
        let asked = steps.step("Select", Arc::new(Set(value.clone(), [1, 5])));
        let (label, step) = steps.take(&asked.params).unwrap();
        assert!(steps.take(&asked.params).is_none(), "it is one step");
        let (mut stage, me) = (Stage::new(), AuthorId::new("user:me").unwrap());
        stage.push_own_step(&me, &label, step);
        assert_eq!(stage.undo_label(&me), Some("Select"));
        assert!(stage.undo_with(&me, &mut |s| swap(s, true)).is_some());
        assert_eq!(*value.lock().unwrap(), 1);
        assert!(stage.redo_with(&me, &mut |s| swap(s, false)).is_some());
        assert_eq!(*value.lock().unwrap(), 5);
    }
}
