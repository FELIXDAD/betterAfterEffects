//! Steps of a program's own among those of the project: selections in a photo document.

use std::sync::{Arc, Mutex};

use bae_model::{AuthorId, CommandRegistry, EventOrigin, OwnStep, Stage};
use serde_json::json;

fn me() -> AuthorId {
    AuthorId::new("user:me").unwrap()
}

/// A program with a selection: a number, and what it was before.
struct Program {
    stage: Stage,
    reg: CommandRegistry,
    selected: Mutex<u32>,
}

struct Selected {
    was: u32,
    is: u32,
}

impl Program {
    fn new() -> Self {
        Program {
            stage: Stage::new(),
            reg: CommandRegistry::with_builtins(),
            selected: Mutex::new(0),
        }
    }

    fn create(&mut self, path: &str) {
        let params = json!({"path": path, "prim_type": "Folder"});
        let done = self
            .reg
            .execute(&mut self.stage, &me(), "prim.create", params);
        done.unwrap();
    }

    fn select(&mut self, is: u32) {
        let was = std::mem::replace(self.selected.get_mut().unwrap(), is);
        let step = OwnStep(Arc::new(Selected { was, is }));
        self.stage.push_own_step(&me(), "Select", step);
    }

    fn go(&mut self, undo: bool, gone: &[u32]) -> bool {
        let selected = &self.selected;
        let mut own = |step: &OwnStep| {
            let step = step.0.downcast_ref::<Selected>().unwrap();
            let to = if undo { step.was } else { step.is };
            if gone.contains(&to) {
                return false;
            }
            *selected.lock().unwrap() = to;
            true
        };
        let event = match undo {
            true => self.stage.undo_with(&me(), &mut own),
            false => self.stage.redo_with(&me(), &mut own),
        };
        let origin = if undo {
            EventOrigin::Undo
        } else {
            EventOrigin::Redo
        };
        event.map(|e| assert_eq!(e.origin, origin)).is_some()
    }

    /// The selection, and which of a, b, c there are.
    fn now(&self) -> String {
        let there = |name: &&str| self.stage.has_prim(&format!("/{name}").parse().unwrap());
        let there: String = ["a", "b", "c"]
            .iter()
            .filter(|n| there(n))
            .copied()
            .collect();
        format!("{}{there}", self.selected.lock().unwrap())
    }
}

fn some() -> Program {
    let mut p = Program::new();
    p.create("/a");
    p.select(1);
    p.select(2);
    p.create("/b");
    p.select(3);
    p
}

#[test]
fn they_are_undone_in_their_turn() {
    let mut p = some();
    assert_eq!(p.stage.undo_label(&me()), Some("Select"));
    let mut seen = vec![p.now()];
    while p.go(true, &[]) {
        seen.push(p.now());
    }
    assert_eq!(seen, ["3ab", "2ab", "2a", "1a", "0a", "0"]);
    assert!(!p.stage.can_undo(&me()));
    let mut again = vec![p.now()];
    while p.go(false, &[]) {
        again.push(p.now());
    }
    again.reverse();
    assert_eq!(again, seen);
    // Something new: there is nothing to do again after it.
    p.go(true, &[]);
    p.select(7);
    assert!(!p.stage.can_redo(&me()));
    assert!(p.go(true, &[]));
    assert_eq!(p.now(), "2ab");
}

/// What it is about is gone (somebody else deleted the document): the step before it is undone.
#[test]
fn one_that_cannot_be_taken_back_is_no_step() {
    let mut p = some();
    assert!(p.go(true, &[2]));
    assert_eq!(p.now(), "3a");
    assert!(p.go(false, &[2]));
    assert_eq!(p.now(), "3ab");
    // All that is left of them: over, and not stuck.
    let mut p = Program::new();
    p.select(1);
    assert!(!p.go(true, &[0]));
    assert!(!p.go(true, &[0]));
}

/// Scripts, agents and the program without windows do not know of them.
#[test]
fn whoever_does_not_know_them_goes_past_them() {
    let mut p = some();
    p.stage.undo(&me()).unwrap();
    assert_eq!(p.now(), "3a");
    p.stage.undo(&me()).unwrap();
    assert_eq!(p.now(), "3");
    assert!(p.stage.undo(&me()).is_none());
    p.stage.redo(&me()).unwrap();
    p.stage.redo(&me()).unwrap();
    assert_eq!(p.now(), "3ab");
}

/// Nothing of them is in the project, and they are only their author's.
#[test]
fn they_are_nobody_elses() {
    let mut p = Program::new();
    p.create("/a");
    let root = p.stage.layer_stack()[0].clone();
    let version = p.stage.sublayer(&root).unwrap().version();
    p.select(1);
    assert_eq!(p.stage.sublayer(&root).unwrap().version(), version);
    let other = AuthorId::new("user:other").unwrap();
    assert!(!p.stage.can_undo(&other));
}

/// They count as steps, and what goes with the oldest is given back.
#[test]
fn the_oldest_go_with_what_they_have() {
    let mut p = Program::new();
    p.stage.set_undo_limit(3);
    let step = Arc::new(5u32);
    p.stage
        .push_own_step(&me(), "Select", OwnStep(step.clone()));
    assert_eq!(Arc::strong_count(&step), 2);
    (0..3).for_each(|n| p.select(n));
    assert_eq!(Arc::strong_count(&step), 1);
    // A new step after an undo: what could be done again goes, too.
    let step = Arc::new(6u32);
    p.stage
        .push_own_step(&me(), "Select", OwnStep(step.clone()));
    p.stage.undo_with(&me(), &mut |_| true).unwrap();
    assert_eq!(Arc::strong_count(&step), 2);
    p.create("/a");
    assert_eq!(Arc::strong_count(&step), 1);
}

/// A list of all steps, for whoever goes back several at once.
#[test]
fn all_steps_are_listed_with_where_one_is() {
    let mut stage = Stage::new();
    for label in ["a", "b", "c"] {
        let step = OwnStep(Arc::new(()));
        stage.push_own_step(&me(), label, step);
    }
    assert_eq!(stage.steps(&me()), [vec!["a", "b", "c"], vec![]]);
    let mut own = |_: &OwnStep| true;
    stage.undo_with(&me(), &mut own);
    stage.undo_with(&me(), &mut own);
    assert_eq!(stage.steps(&me()), [vec!["a"], vec!["b", "c"]]);
    let other = AuthorId::new("user:other").unwrap();
    assert_eq!(stage.steps(&other), [Vec::<&str>::new(), vec![]]);
}
