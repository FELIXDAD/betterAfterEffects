//! What BAE's panel in Premiere talks to: comps of BAE stand on Premiere's timeline as movies that
//! are rendered again when they change, and clips that are selected there become a comp here
//! (`docs/interop/pr-link.md`). The connection is [`crate::local_link`]'s, its file
//! `premiere-link.json`. `do` is one of
//!
//! - `hello`: is BAE there, which project is open, and the `folder` the panel may write files into;
//! - `comps`: every comp that is in Premiere, with its movie and how far that is. The panel asks
//!   again and again; while it does, what changed is rendered;
//! - `send` (`id`): a comp is to be in Premiere; without an `id` the one that is open;
//! - `take` (`file`, `sequence`, `clips`): the clips of a sequence Premiere wrote into a project of
//!   its own become a comp, which is sent back;
//! - `shown` (`files`): of the older movies those Premiere still shows. The others go.
//!
//! What goes wrong is said in `error`, in words for the user.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use bae_app::Resources;
use bae_interop_edit::ClipPlace;
use bae_model::PrimPath;
use bae_ui::{Invocation, tr};
use bae_ui_motion::live::LiveComps;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::document::{Document, Outcome};
use crate::local_link::{LocalLink, Panel};

const FILE: &str = "premiere-link.json";
/// Where Premiere writes what is taken from it.
const FOLDER: &str = "Premiere";
/// A panel that waits longer takes BAE for busy.
const PATIENCE: Duration = Duration::from_secs(5);
/// Reading a long edit takes a while.
const TAKING: Duration = Duration::from_secs(55);

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Request {
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    sequence: Option<String>,
    #[serde(default)]
    clips: Vec<Json>,
    #[serde(default)]
    files: Vec<PathBuf>,
}

/// Something only the document's thread can answer.
#[derive(Debug)]
pub struct Ask {
    asked: Request,
    reply: Sender<Json>,
}

/// The running link; ends when dropped.
pub struct Link {
    _link: LocalLink,
}

impl Link {
    /// `ask` hands something to the document's thread and wakes it.
    pub fn start(dir: &Path, ask: impl Fn(Ask) + Send + Sync + 'static) -> io::Result<Link> {
        let folder = dir.join(FOLDER);
        let panel = Panel {
            program: "Premiere",
            file: FILE,
            stack: 1 << 20,
        };
        let act = move |asked: &Request| {
            let taken = asked.what == "take";
            if taken && let Err(why) = is_ours(&folder, asked.file.as_deref()) {
                return json!({ "error": why });
            }
            if asked.what == "hello"
                && let Err(error) = std::fs::create_dir_all(&folder)
            {
                return json!({"error": format!("{}: {error}", folder.display())});
            }
            let (reply, said) = channel();
            let asked = asked.clone();
            ask(Ask { asked, reply });
            let said = said.recv_timeout(if taken { TAKING } else { PATIENCE });
            let mut said = said.unwrap_or_else(|_| json!({"error": tr("BAE is busy.")}));
            if said.get("app").is_some() {
                said["folder"] = json!(folder);
            }
            said
        };
        let _link = LocalLink::start(dir, panel, act)?;
        Ok(Link { _link })
    }
}

/// A file to take is one the panel was told to write: nothing else is read for whoever has the
/// token.
fn is_ours(folder: &Path, file: Option<&Path>) -> Result<(), String> {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let own = file.and_then(real).zip(real(folder));
    match own.is_some_and(|(file, folder)| file.parent() == Some(&folder)) {
        true => Ok(()),
        false => Err(tr("Premiere's sequence was not found.").to_owned()),
    }
}

/// What the document's thread answers with.
pub struct Here<'a> {
    pub document: &'a mut Document,
    pub resources: &'a Resources,
    pub live: &'a LiveComps,
    /// The comp that is open in front.
    pub open: Option<PrimPath>,
    /// It plays: nothing is rendered meanwhile.
    pub playing: bool,
}

impl Ask {
    pub fn answer(self, here: &mut Here<'_>) {
        let said = here.answer(&self.asked);
        let said = said.unwrap_or_else(|why| json!({ "error": why }));
        // (A panel that was closed meanwhile does not hear it.)
        let _ = self.reply.send(said);
    }
}

impl Here<'_> {
    fn answer(&mut self, asked: &Request) -> Result<Json, String> {
        match asked.what.as_str() {
            "hello" => Ok(json!({
                "app": bae_platform::product().name,
                "version": env!("CARGO_PKG_VERSION"),
                "project": self.document.display_name(),
            })),
            "comps" => {
                self.work();
                Ok(json!({ "comps": self.live.list(self.document.stage()) }))
            }
            "send" => {
                let stage = self.document.stage();
                let comp = match asked.id {
                    Some(id) => {
                        let mut all = bae_motion::query::comps(stage).into_iter();
                        all.find(|c| stage.persistent_id(c) == id)
                    }
                    None => self.open.clone(),
                };
                let comp = comp.ok_or_else(|| tr("Open a composition first.").to_owned())?;
                self.send(&comp)
            }
            "take" => {
                let comp = self.take(asked)?;
                self.send(&comp)
            }
            "shown" => {
                self.live.shown(&asked.files);
                Ok(json!({}))
            }
            _ => Err("do: hello, comps, send, take or shown".to_owned()),
        }
    }

    /// Goes on with the movies. The panel asks often enough for nothing else to call this.
    fn work(&self) {
        let stage = self.document.stage();
        self.live.work(stage, self.resources, self.playing, || {});
    }

    fn send(&self, comp: &PrimPath) -> Result<Json, String> {
        // (Which project it is for is known from the first look on.)
        self.work();
        let id = self.live.send(self.document.stage(), comp)?;
        Ok(json!({ "id": id }))
    }

    /// The selected clips as a comp.
    fn take(&mut self, asked: &Request) -> Result<PrimPath, String> {
        let file = asked.file.as_deref().ok_or("file: missing")?;
        let clips: Vec<ClipPlace> = asked
            .clips
            .iter()
            .map(|c| serde_json::from_value(c.clone()).map_err(|e| format!("clips: {e}")))
            .collect::<Result<_, _>>()?;
        if clips.is_empty() {
            return Err(tr("No clip is selected in Premiere.").to_owned());
        }
        let folder = self.document.location().and_then(Path::parent);
        let params = json!({
            "file": file, "sequences": asked.sequence.as_ref().map(|s| [s]),
            "clips": asked.clips, "project_dir": folder,
        });
        let command = Invocation::with_params("timeline.import", params);
        let (outcome, output) = self.document.run_with_output(&command);
        // (It was written for this alone.)
        let _ = std::fs::remove_file(file);
        match outcome {
            Outcome::Changed => {}
            Outcome::ReadOnly => return Err(tr("The project is read-only.").to_owned()),
            Outcome::Failed(why) => return Err(why.to_string()),
            Outcome::Unchanged | Outcome::Unknown => return Err("nothing came in".to_owned()),
        }
        let comps = output["comps"].as_array();
        let first = comps.and_then(|all| all.first()?.as_str());
        let comp = first.and_then(|p| PrimPath::new(p).ok());
        comp.ok_or_else(|| "no comp came in".to_owned())
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("BAE is busy.", "BAE 正忙，请稍后再试。"),
    (
        "Premiere's sequence was not found.",
        "没有找到 Premiere 写出的序列。",
    ),
    (
        "No clip is selected in Premiere.",
        "Premiere 里没有选中片段。",
    ),
    ("The project is read-only.", "这个工程只能看，不能改。"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says_to_the_panel() {
        let mut document = Document::new(None);
        let (resources, live) = (Resources::default(), LiveComps::default());
        let mut say = |asked: Json| {
            let (reply, said) = channel();
            let asked = serde_json::from_value(asked).unwrap();
            Ask { asked, reply }.answer(&mut Here {
                document: &mut document,
                resources: &resources,
                live: &live,
                open: None,
                playing: false,
            });
            said.try_recv().unwrap()
        };
        let hello = say(json!({"do": "hello", "token": "t"}));
        assert_eq!(hello["app"], bae_platform::product().name);
        assert_eq!(say(json!({"do": "comps"})), json!({ "comps": [] }));
        assert_eq!(say(json!({"do": "shown", "files": ["/a.mov"]})), json!({}));
        for (asked, why) in [
            (json!({"do": "send"}), tr("Open a composition first.")),
            (
                json!({"do": "send", "id": 5}),
                tr("Open a composition first."),
            ),
            (
                json!({"do": "take", "file": "/none.prproj"}),
                tr("No clip is selected in Premiere."),
            ),
            (
                json!({"do": "dance"}),
                "do: hello, comps, send, take or shown",
            ),
        ] {
            assert_eq!(say(asked)["error"], why);
        }
    }

    /// Whoever has the token has no way to other files.
    #[test]
    fn only_what_the_panel_was_told_to_write_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let (own, other) = (folder.join("taken.prproj"), dir.path().join("x.prproj"));
        for file in [&own, &other] {
            std::fs::write(file, "x").unwrap();
        }
        assert!(is_ours(&folder, Some(&own)).is_ok());
        for file in [
            Some(other.as_path()),
            Some(folder.join("../x.prproj").as_path()),
            Some(folder.join("none.prproj").as_path()),
            None,
        ] {
            assert!(is_ours(&folder, file).is_err(), "{file:?}");
        }
    }
}
