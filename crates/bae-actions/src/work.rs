//! Work that changes the project in many small commands, so that nothing waits for all of it: a
//! window has a few milliseconds of it done before each frame, a program without one all of it
//! at once ([`finish`]).

use std::time::Duration;

use bae_model::Stage;
use serde_json::Value;

use crate::Invocation;

/// An open project whose commands can be run.
pub trait Project {
    fn stage(&self) -> &Stage;

    /// What the command returned, or why it did not run.
    fn run(&mut self, command: &Invocation) -> Result<Value, String>;
}

/// Runs a command on the project: what it returned, or why it did not run.
pub type Run<'r> = &'r mut dyn FnMut(&Invocation) -> Result<Value, String>;

/// Something to click beside what is said to the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub label: String,
    pub invocation: Invocation,
}

/// What is to be said to the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub text: String,
    pub link: Option<Link>,
}

/// Made on any thread, done on the project's.
pub trait Work: Send {
    /// Goes on for about `longest`, and with one command at least. `frame`: how long the
    /// window's last frame took. `true`: there is more to do. When a command fails nothing is
    /// left of the whole.
    fn turn(&mut self, longest: Duration, frame: Duration, run: Run<'_>) -> bool;

    /// It had no turn yet: the frame after the first is not like the last one.
    fn is_new(&self) -> bool;

    /// Another project was opened before it was whole.
    fn give_up(&mut self);

    /// Once it is over.
    fn said(&self) -> Option<Said> {
        None
    }
}

/// Does all of `work`.
pub fn finish(work: &mut dyn Work, run: Run<'_>) {
    const LONG: Duration = Duration::from_secs(60);
    while work.turn(LONG, Duration::ZERO, run) {}
}
