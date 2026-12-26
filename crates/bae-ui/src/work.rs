//! Long changes of the project, a few milliseconds before each frame ([`Work`]).

use std::fmt;
use std::sync::Arc;

pub use bae_actions::work::{Link, Project, Run, Said, Work, finish};

/// Hands work to the shell, from any thread: a resource of the app while it has a window. Works
/// are done one after the other, and given up when another project is opened.
#[derive(Clone)]
pub struct Works(Arc<dyn Fn(Box<dyn Work>) + Send + Sync>);

impl Works {
    pub fn new(add: impl Fn(Box<dyn Work>) + Send + Sync + 'static) -> Self {
        Works(Arc::new(add))
    }

    pub fn add(&self, work: Box<dyn Work>) {
        (self.0)(work);
    }
}

impl fmt::Debug for Works {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Works")
    }
}
