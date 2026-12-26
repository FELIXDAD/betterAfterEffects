//! What a plug-in may want of others installed with it. AE starts its general
//! plug-ins (AEGPs) before every effect, in the process all share; one of them can
//! offer a suite of its own ("SP Suites Suite"), which effects ask for by name like
//! AE's. BAE has a process for each effect, and starts a general plug-in in it once the
//! effect asks for a suite that nobody there has: the one whose file says that name.
//! Others are not started, and one that crashes at that takes only this process with it,
//! which starts again without ([`General::failed`]).
//!
//! BAE knows the files ([`crate::scan::Found::general`]) and answers the runners
//! ([`Question`]); a runner started by hand looks for them itself.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use serde::{Deserialize, Serialize};

/// What a runner asks while its plug-in waits for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Question {
    /// The next general plug-in that may offer `suite`. It is started then, and the runner
    /// asks again if it does not offer it, or says [`Question::Offered`].
    WhoOffers {
        /// The plug-in file that asks for it.
        from: PathBuf,
        /// Its name.
        suite: String,
        /// The one of the last answer, which does not.
        not: Option<PathBuf>,
    },
    /// The general plug-in of the last answer runs and offers the suite.
    Offered,
    /// Every effect there is.
    Effects,
}

impl Question {
    /// The answer where nothing is known of other plug-ins.
    pub fn unknown(&self) -> Answer {
        match self {
            Question::WhoOffers { .. } => Answer::Plugin(None),
            Question::Offered => Answer::Noted,
            Question::Effects => Answer::Effects(Vec::new()),
        }
    }
}

/// The answer to a [`Question`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    /// To [`Question::WhoOffers`]; none has it.
    Plugin(Option<PathBuf>),
    /// To [`Question::Offered`].
    Noted,
    /// To [`Question::Effects`].
    Effects(Vec<InstalledEffect>),
}

/// An effect as a plug-in is told of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledEffect {
    /// AE's identity of it.
    pub match_name: String,
    /// Its name.
    pub name: String,
    /// Its submenu in the Effect menu.
    pub category: String,
}

/// Lists every effect there is.
pub type Effects = dyn Fn() -> Vec<InstalledEffect> + Send + Sync;

/// The general plug-ins there are, and which of them offers what.
pub struct General {
    files: Vec<PathBuf>,
    effects: Box<Effects>,
    /// The files that do not offer a suite: they do not have its name in them, or were
    /// started and did not.
    without: Mutex<HashMap<String, HashSet<PathBuf>>>,
    /// Those that crashed when they were started, or did not come back.
    failed: Mutex<Vec<PathBuf>>,
}

/// The one BAE's runners are answered by.
static INSTALLED: RwLock<Option<Arc<General>>> = RwLock::new(None);

impl General {
    /// Of the plug-in files `files`.
    pub fn new(files: Vec<PathBuf>, effects: Box<Effects>) -> Self {
        General {
            files,
            effects,
            without: Mutex::default(),
            failed: Mutex::default(),
        }
    }

    /// From now on runners are answered by it.
    pub fn install(self) {
        *INSTALLED.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(self));
    }

    /// [`Self::install`]ed last.
    pub(crate) fn installed() -> Option<Arc<General>> {
        INSTALLED
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Answers `question`.
    pub fn answer(&self, question: &Question) -> Answer {
        match question {
            Question::WhoOffers { from, suite, not } => {
                Answer::Plugin(self.who_offers(from, suite, not.as_deref()))
            }
            Question::Offered => Answer::Noted,
            Question::Effects => Answer::Effects((self.effects)()),
        }
    }

    fn who_offers(&self, from: &Path, suite: &str, not: Option<&Path>) -> Option<PathBuf> {
        let mut without = self.without.lock().unwrap_or_else(PoisonError::into_inner);
        let without = without.entry(suite.to_owned()).or_default();
        without.extend(not.map(Path::to_owned));
        // A maker's plug-ins are together: the nearest first, and no more are read than
        // it takes.
        let near = |file: &&PathBuf| {
            let both = file.components().zip(from.components());
            std::cmp::Reverse(both.take_while(|(a, b)| a == b).count())
        };
        let mut files: Vec<&PathBuf> = self.files.iter().collect();
        files.sort_by_key(near);
        files.into_iter().find_map(|file| {
            if without.contains(file) || self.has_failed(file) {
                return None;
            }
            if says(file, suite) {
                return Some(file.clone());
            }
            without.insert(file.clone());
            None
        })
    }

    fn has_failed(&self, plugin: &Path) -> bool {
        let failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.iter().any(|p| p == plugin)
    }

    /// `plugin` crashed when it was started for another plug-in, or did not come back: it
    /// is not started again.
    pub fn failed(&self, plugin: &Path) {
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.push(plugin.to_owned());
    }
}

/// Whether the code of `plugin` has the name `suite` in it, as one that offers it must
/// (so does another that asks for it: it turns out when it is started).
fn says(plugin: &Path, suite: &str) -> bool {
    let Some(library) = crate::binary::library(plugin) else {
        return false;
    };
    let Ok(code) = std::fs::read(library) else {
        return false;
    };
    let name = suite.as_bytes();
    let Some(first) = name.first() else {
        return false;
    };
    let mut rest = code.as_slice();
    while let Some(at) = rest.iter().position(|b| b == first) {
        rest = &rest[at..];
        if rest.starts_with(name) {
            return true;
        }
        rest = &rest[1..];
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only files that have the suite's name in them are named, the ones near the plug-in
    /// that asks first; one that did not offer it is not named again, nor one that crashed.
    #[test]
    fn who_may_offer_a_suite_is_found_by_its_name() {
        let root = std::env::temp_dir().join(format!("bae-aex-general-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = |name: &str, code: &[u8]| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, code).unwrap();
            path
        };
        let far = file("Another/Asks.aex", b"..V.Vendor Suite 1\0..");
        let near = file("Vendor/Offers.aex", b"\0Vendor Suite 1\0Other Suite\0");
        let other = file("Vendor/Other.aex", b"\0Vendor Suit\0Third Suite\0");
        let effect = InstalledEffect {
            match_name: "Vendor Glow".into(),
            name: "Glow".into(),
            category: "Vendor".into(),
        };
        let told = vec![effect.clone()];
        let general = General::new(
            vec![far.clone(), near.clone(), other.clone()],
            Box::new(move || told.clone()),
        );
        let who = |suite: &str, not: Option<&PathBuf>| {
            let question = Question::WhoOffers {
                from: root.join("Vendor/Glow.aex"),
                suite: suite.into(),
                not: not.cloned(),
            };
            match general.answer(&question) {
                Answer::Plugin(plugin) => plugin,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(who("Vendor Suite 1", None).as_ref(), Some(&near));
        assert_eq!(who("Vendor Suite 1", Some(&near)).as_ref(), Some(&far));
        assert_eq!(general.answer(&Question::Offered), Answer::Noted);
        // The next process is not sent to the wrong one again.
        assert_eq!(who("Vendor Suite 1", None).as_ref(), Some(&far));
        general.failed(&far);
        assert_eq!(who("Vendor Suite 1", None), None);
        assert_eq!(who("Third Suite", None).as_ref(), Some(&other));
        assert_eq!(who("Nobody's Suite", None), None);
        assert_eq!(
            general.answer(&Question::Effects),
            Answer::Effects(vec![effect])
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
