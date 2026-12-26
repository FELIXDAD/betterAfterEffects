//! What BAE's panel in Premiere talks to (`bridges/pr/panel`): comps go to its timeline as
//! movies, clips that are selected there become comps, and what changes here changes there
//! ([`LiveComps`]). `docs/interop/pr-link.md` has what the panel says and is told.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use bae_app::Resources;
use bae_interop_edit::panel;
use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::{Invocation, tr};
use bae_ui_motion::SharedSession;
use bae_ui_motion::live::LiveComps;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::document::{Document, Outcome};
use crate::local_link::{LocalLink, Panel};

const FILE: &str = "premiere-link.json";
/// The panel has Premiere write the sequence here, in a folder of the state folder. (The comps
/// made of it are filed under its name.)
const TAKEN: &str = "Premiere.prproj";

/// One request of the panel, for the document's thread.
#[derive(Debug)]
pub struct Ask {
    asked: Request,
    reply: Sender<Json>,
}

#[derive(Clone, Debug, Deserialize)]
struct Request {
    #[serde(rename = "do")]
    what: String,
    /// `send`: the comp; the open one without it.
    #[serde(default)]
    id: Option<i64>,
    /// `take`: the project Premiere wrote, its sequence and the clips that are selected in it.
    #[serde(default)]
    file: Option<PathBuf>,
    #[serde(default)]
    sequence: Option<String>,
    /// [`bae_interop_edit::ClipPlace`]s.
    #[serde(default)]
    clips: Json,
    /// `shown`: the older movies Premiere still shows.
    #[serde(default)]
    files: Vec<PathBuf>,
}

impl Ask {
    /// The document may be another one afterwards.
    pub fn changes(&self) -> bool {
        self.asked.what == "take"
    }
}

/// The running link; ends when dropped.
pub struct Link {
    _link: LocalLink,
    live: LiveComps,
    /// Where Premiere writes the sequence whose clips are taken.
    taken: PathBuf,
}

impl Link {
    /// `ask` hands something to the document's thread and wakes it.
    pub fn start(dir: &Path, ask: impl Fn(Ask) + Send + Sync + 'static) -> std::io::Result<Link> {
        let folder = dir.join("Premiere");
        std::fs::create_dir_all(&folder)?;
        let own = Panel {
            program: "Premiere",
            file: FILE,
            stack: 8 << 20,
        };
        let taken = folder.join(TAKEN);
        let to = taken.clone();
        let link = LocalLink::start(dir, own, move |asked: &Request| act(asked, &to, &ask))?;
        Ok(Link {
            _link: link,
            live: LiveComps::default(),
            taken,
        })
    }

    /// Answers on the document's thread.
    pub fn answer(
        &self,
        ask: Ask,
        document: &mut Document,
        session: &SharedSession,
        resources: &Resources,
    ) {
        let done = self.act(&ask.asked, document, session, resources);
        let _ = ask
            .reply
            .send(done.unwrap_or_else(|why| json!({"error": why})));
    }

    fn act(
        &self,
        asked: &Request,
        document: &mut Document,
        session: &SharedSession,
        resources: &Resources,
    ) -> Result<Json, String> {
        let live = &self.live;
        // (Which project it is about; and it is this that renders what has changed. The panel
        // asks again before anybody could miss it.)
        let playing = session.lock().is_playing();
        live.work(document.stage(), resources, playing, || {});
        match asked.what.as_str() {
            "hello" => Ok(json!({
                "app": "BAE",
                "version": env!("CARGO_PKG_VERSION"),
                "project": document.display_name(),
                "take_to": self.taken,
                "why_not": live.why_not(),
            })),
            "comps" => Ok(json!({"comps": live.list(document.stage())})),
            "send" => {
                let stage = document.stage();
                let comp = match asked.id {
                    Some(id) => query::comps(stage)
                        .into_iter()
                        .find(|c| stage.persistent_id(c) == id),
                    None => session.lock().active_comp.clone(),
                };
                let comp = comp.ok_or_else(|| tr("Open a composition first."))?;
                Ok(json!({"id": live.send(stage, &comp)?}))
            }
            "take" => {
                if let Some(why) = live.why_not() {
                    return Err(why);
                }
                let (comp, left_out) = take(asked, document)?;
                session.lock().open_comp(&comp);
                let id = live.send(document.stage(), &comp)?;
                Ok(json!({"id": id, "left_out": left_out}))
            }
            "shown" => {
                live.shown(&asked.files);
                Ok(json!({}))
            }
            _ => Err("do: hello, comps, send, take or shown".into()),
        }
    }
}

/// On the connection's thread: what takes long is done before the document is asked.
fn act(asked: &Request, taken: &Path, ask: &impl Fn(Ask)) -> Json {
    let takes = asked.what == "take";
    if takes {
        // Nothing else of the computer is read for the panel.
        if asked.file.as_deref() != Some(taken) {
            return json!({"error": format!("the file has to be {}", taken.display())});
        }
        // (The import that follows gets it as it is read here.)
        if let Err(e) = bae_interop_edit::read_once(taken) {
            return json!({"error": e.to_string()});
        }
    }
    let (reply, answer) = channel();
    ask(Ask {
        asked: asked.clone(),
        reply,
    });
    let answer = answer.recv_timeout(Duration::from_secs(if takes { 60 } else { 5 }));
    if takes {
        let _ = std::fs::remove_file(taken);
    }
    answer.unwrap_or_else(|_| json!({"error": "BAE is busy"}))
}

/// The selected clips as a comp, and what of them did not come along.
fn take(asked: &Request, document: &mut Document) -> Result<(PrimPath, Vec<String>), String> {
    let import = Invocation::with_params(
        "timeline.import",
        json!({
            "file": asked.file,
            "sequences": asked.sequence.as_ref().map(|s| [s]),
            "clips": asked.clips,
        }),
    );
    let (outcome, output) = document.run_with_output(&import);
    match outcome {
        Outcome::Changed => {}
        Outcome::ReadOnly => return Err("the project is read-only".into()),
        Outcome::Failed(error) => return Err(error.to_string()),
        Outcome::Unchanged | Outcome::Unknown => return Err("nothing changed".into()),
    }
    let comps: Vec<PrimPath> =
        serde_json::from_value(output["comps"].clone()).map_err(|e| e.to_string())?;
    // The sequence's own is the one that no other shows.
    let stage = document.stage();
    let shown = |comp: &PrimPath| {
        let layers = comps.iter().flat_map(|c| query::comp_layers(stage, c));
        let mut sources = layers.filter_map(|l| {
            let view = stage.prim(&l)?;
            view.value("source")?.as_prim_ref().cloned()
        });
        sources.any(|s| s == *comp)
    };
    let comp = comps.iter().find(|c| !shown(c)).or(comps.first());
    let comp = comp.ok_or("no comp came of it")?.clone();
    let entries = output["entries"].as_array().into_iter().flatten();
    let left_out = entries.filter_map(|e| {
        let of = |name: &str| e[name].as_str();
        Some(format!("{}: {}", of("location")?, tr(of("detail")?)))
    });
    Ok((comp, left_out.collect()))
}

/// Puts this BAE's panel in the place of an older one. One that is not there is not wanted.
pub fn renew_panel(config: &Path) {
    let Some(data) = config.parent() else { return };
    let extensions = panel::extensions_in(data);
    if panel::installed(&extensions) == Some(false)
        && let Err(e) = panel::install(&extensions)
    {
        tracing::warn!("the panel in Premiere is an older one: {e}");
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{Ipv4Addr, TcpStream};
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::agent_host::EndpointFile;

    struct Scene {
        link: Link,
        asks: Receiver<Ask>,
        document: Document,
        session: SharedSession,
        app: bae_app::App,
        dir: tempfile::TempDir,
    }

    fn scene(saved: bool) -> Scene {
        let dir = tempfile::tempdir().unwrap();
        let mut builder = bae_app::AppBuilder::new();
        builder.add_module(bae_motion::MotionModule);
        let file = bae_ui::files::ProjectFile::default();
        file.set(saved.then(|| dir.path().join("Film.bae")));
        builder.insert_resource(file);
        let app = builder.build();
        let mut document = Document::new(None);
        document.add_module_commands(&app);
        let (tell, asks) = channel();
        let state = dir.path().join("State");
        std::fs::create_dir_all(&state).unwrap();
        let link = Link::start(&state, move |ask| tell.send(ask).unwrap()).unwrap();
        Scene {
            link,
            asks,
            document,
            session: SharedSession::default(),
            app,
            dir,
        }
    }

    impl Scene {
        fn info(&self) -> EndpointFile {
            let file = self.dir.path().join("State").join(FILE);
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
        }

        /// What the panel is told: its request comes over the connection, and the document's
        /// thread, this one, answers. The status and the body.
        fn post(&mut self, headers: &str, body: Json) -> (String, String) {
            let port = self.info().port;
            let body = body.to_string();
            let head = format!(
                "POST /link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: text/plain\r\n\
                 Connection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let page = std::thread::spawn(move || {
                let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                stream.write_all(head.as_bytes()).unwrap();
                stream.shutdown(std::net::Shutdown::Write).unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
                answer
            });
            while !page.is_finished() {
                if let Ok(ask) = self.asks.recv_timeout(Duration::from_millis(5)) {
                    let resources = self.app.resources();
                    (self.link).answer(ask, &mut self.document, &self.session, resources);
                }
            }
            let answer = page.join().unwrap();
            let body = answer.split_once("\r\n\r\n").unwrap().1.to_owned();
            (answer[9..12].to_owned(), body)
        }

        fn ask(&mut self, mut body: Json) -> Json {
            body["token"] = self.info().token.into();
            let (status, body) = self.post("Origin: file://\r\n", body);
            assert_eq!(status, "200", "{body}");
            serde_json::from_str(&body).unwrap()
        }
    }

    /// As with Illustrator's: a page of this computer that knows the token, and nobody else.
    #[test]
    fn only_the_panel_is_answered() {
        let mut s = scene(true);
        let token = s.info().token;
        let hello = |token: &str| json!({"token": token, "do": "hello"});
        assert_eq!(s.post("Origin: file://\r\n", hello(&token)).0, "200");
        assert_eq!(s.post("", hello("guess")).0, "401");
        for origin in [
            "https://example.com",
            "http://127.0.0.1",
            "http://localhost",
        ] {
            let headers = format!("Origin: {origin}\r\n");
            assert_eq!(s.post(&headers, hello(&token)).0, "403", "{origin}");
        }
        assert_eq!(s.post("", json!({"do": "hello"})).0, "400");
        let file = s.dir.path().join("State").join(FILE);
        assert!(file.exists());
        drop(s.link);
        assert!(!file.exists());
    }

    #[test]
    fn nothing_is_sent_from_a_project_that_is_not_saved() {
        let mut s = scene(false);
        let hello = s.ask(json!({"do": "hello"}));
        assert_eq!(hello["app"], "BAE");
        let why = hello["why_not"].as_str().unwrap().to_owned();
        assert_eq!(
            why,
            tr("Save the project first: the movies for Premiere go next to it.")
        );
        let open = s.ask(json!({"do": "send"}));
        assert_eq!(open["error"], tr("Open a composition first."));
    }

    /// The clips selected in Premiere: one comp of them, open, and waiting to be rendered.
    #[test]
    fn selected_clips_become_a_comp() {
        let mut s = scene(true);
        let hello = s.ask(json!({"do": "hello"}));
        assert_eq!(hello["why_not"], Json::Null);
        let to = PathBuf::from(hello["take_to"].as_str().unwrap());
        // Only the file Premiere was told to write is read.
        let other = s.ask(json!({"do": "take", "file": s.dir.path().join("x.prproj")}));
        assert!(other["error"].as_str().unwrap().contains(TAKEN), "{other}");
        let missing = s.ask(json!({"do": "take", "file": &to}));
        assert!(missing["error"].is_string());

        let project = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-edit/tests/data/ae_main.prproj"
        );
        std::fs::copy(project, &to).unwrap();
        let ticks = |seconds: f64| ((seconds * 254_016_000_000.0) as i64).to_string();
        let clip = json!({"kind": "video", "track": 0, "start": ticks(0.0)});
        let taken = json!({"do": "take", "file": &to, "sequence": "Main", "clips": [clip]});
        let taken = s.ask(taken);
        let id = taken["id"].as_i64().unwrap_or_else(|| panic!("{taken}"));
        assert!(!to.exists());
        let comp = s.session.lock().active_comp.clone().unwrap();
        let stage = s.document.stage();
        assert_eq!(stage.persistent_id(&comp), id);
        assert_eq!(query::comp_layers(stage, &comp).len(), 1);
        let comps = s.ask(json!({"do": "comps"}));
        assert_eq!(comps["comps"][0]["id"], id);
        assert_eq!(comps["comps"][0]["file"], Json::Null);
        assert_eq!(comps["comps"][0]["state"], "waiting");
        // The open comp once more: it is there already.
        assert_eq!(s.ask(json!({"do": "send"}))["id"], id);
        assert_eq!(
            s.ask(json!({"do": "comps"}))["comps"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(s.ask(json!({"do": "shown", "files": []})), json!({}));
    }
}
