//! What Illustrator's transfer panel talks to: one click there, and what is selected is in the
//! open comp.
//!
//! The panel only has Illustrator copy the selection and tells BAE; BAE takes it off the
//! clipboard and puts back what the user had there. The panel finds the port and a token made
//! at every launch in `illustrator-link.json` in the state folder, readable by the current user
//! only. Requests are one JSON object posted to `/link`, as plain text: a page of CEP's needs no
//! leave for that, and the token is in the object. `do` is one of
//!
//! - `hello`: is BAE there, which project and comp are open, and whether macOS would ask before
//!   BAE reads the clipboard (`clipboard`: `free`, `asks`, `denied`);
//! - `prepare`: before the copy; keeps what is on the clipboard;
//! - `paste` (`flat`, `fit`, `centered`, `comp`): with the copy, not after it: BAE sees that there is
//!   something new and asks for it at once. Other programs that watch the clipboard ask
//!   Illustrator for a picture of it, which takes half a second, and who comes later waits.
//!   Answers when the layers are there;
//!   `pictures` (`one`, `objects`, `board`) and `scale`: pictures BAE draws of it instead;
//! - `copying` every few seconds and `copied` at the end: while Illustrator copies, which takes
//!   it long on a busy computer. The answer to `copied` may be `again`: another program got in its
//!   way, and Illustrator is to copy once more. `copied` has the `file` the document is saved in:
//!   the layers follow it from then on. Without it (an older panel, a document that never was
//!   saved) the file is looked for as after a paste;
//! - `progress`, `cancel`: of the paste that runs.

use bae_model::ColdSort as _;
use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_artwork::{self as artwork, CANCELLED, Drawn, Job, Place, Progress, take_back};
use bae_interop_ai::{Fit, Pictures, Placing, Where};
use bae_model::{PrimPath, Stage};
use bae_platform::clipboard::{self, Access, Saved};
use bae_ui::Invocation;
use bae_ui::work::{Project, Work};
use bae_ui_artwork::{How, Source, System, TakesArtwork, unlike};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::document::{Document, Outcome};
use crate::local_link::{LocalLink, Panel};

const FILE: &str = "illustrator-link.json";
/// What was on the clipboard before a transfer, while one is under way.
const BEFORE: &str = "clipboard-before-transfer";
/// Without a word from the panel for this long, Illustrator's copy is not waited for any more. (On
/// a busy computer it takes Illustrator half a minute to copy a thousand objects.)
const SILENCE: Duration = Duration::from_secs(120);
/// The copy is made: it is on the clipboard by then.
const ARRIVES: Duration = Duration::from_secs(3);
/// For how long Illustrator is asked to copy again where another program got in its way
/// ([`clipboard::interrupted`]). While a few such programs run it gets through between one time
/// in fourteen and one in two; a copy takes it 30 to 40 ms, a thousand objects too.
const TRYING: Duration = Duration::from_secs(10);

/// What only the document's thread can do.
pub enum Ask {
    /// The open project and what artwork goes into, for the panel.
    Here(Sender<Json>),
    /// Where to paste; makes something of `size` where nothing is open.
    Target {
        size: [f64; 2],
        placing: Placing,
        reply: Sender<Result<Box<dyn Place>, String>>,
    },
    /// Artwork to put there, a few commands at a time.
    Paste(Box<dyn Work>),
    /// A command, after a paste.
    Run(Invocation),
}

impl std::fmt::Debug for Ask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Ask::Here(_) => "Here",
            Ask::Target { .. } => "Target",
            Ask::Paste(_) => "Paste",
            Ask::Run(_) => "Run",
        })
    }
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "do")]
    what: String,
    #[serde(default)]
    flat: bool,
    #[serde(default)]
    fit: bool,
    #[serde(default)]
    centered: bool,
    /// The artboard goes into a comp of its own.
    #[serde(default)]
    comp: bool,
    /// `outlines`: texts become shapes.
    #[serde(default)]
    texts: Option<String>,
    /// `one`, `objects` or `board`: pictures instead of layers to edit.
    #[serde(default)]
    pictures: Option<String>,
    /// Pixels to a point of those.
    #[serde(default)]
    scale: Option<f64>,
    /// With `copied`: the document's file, if it has one.
    #[serde(default)]
    file: Option<PathBuf>,
    /// With `cancel`: `false` where Illustrator did not copy anything and is not going to.
    #[serde(default)]
    copied: Option<bool>,
}

struct Shared {
    ask: Box<dyn Fn(Ask) + Send + Sync>,
    draw: Draw,
    dir: PathBuf,
    /// What the user had copied, and the clipboard's number then.
    before: Mutex<Option<(Option<u64>, Saved)>>,
    job: Mutex<Option<Arc<Job>>>,
    /// A paste was cancelled before Illustrator's copy arrived: it is waited for, to put the
    /// user's clipboard back then.
    late: AtomicBool,
    copy: Mutex<Word>,
    /// Where the document is saved, once Illustrator has copied.
    file: Mutex<Option<PathBuf>>,
    tries: Mutex<Tries>,
    /// A paste has looked at the clipboard: what comes there now is new to it.
    #[cfg(test)]
    looked: AtomicBool,
}

/// What the panel last said about Illustrator's copy, and when.
#[derive(Clone, Copy)]
enum Word {
    Copying(Instant),
    Copied(Instant),
    /// Other programs kept Illustrator from it each time.
    Interrupted,
    /// There is none and there is not going to be one.
    Failed,
}

/// The copies that did not get through, since when, and who had the clipboard open.
#[derive(Default)]
struct Tries {
    since: Option<Instant>,
    count: u32,
    holders: BTreeMap<String, u32>,
}

impl Word {
    fn may_come(self) -> bool {
        match self {
            Word::Copying(at) => at.elapsed() < SILENCE,
            Word::Copied(at) => at.elapsed() < ARRIVES,
            Word::Interrupted | Word::Failed => false,
        }
    }
}

/// Draws the first frame of a comp.
pub type Draw = Box<dyn Fn(&Stage, &PrimPath) -> Result<Drawn, String> + Send + Sync>;

/// The running link; ends when dropped.
pub struct Link(Arc<Shared>, LocalLink);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    /// `ask` hands something to the document's thread and wakes it.
    pub fn start(
        dir: &Path,
        draw: Draw,
        ask: impl Fn(Ask) + Send + Sync + 'static,
    ) -> io::Result<Link> {
        restore_after_crash(dir);
        let shared = Arc::new(Shared {
            ask: Box::new(ask),
            draw,
            dir: dir.to_owned(),
            before: Mutex::default(),
            job: Mutex::default(),
            late: AtomicBool::new(false),
            copy: Mutex::new(Word::Failed),
            file: Mutex::default(),
            tries: Mutex::default(),
            #[cfg(test)]
            looked: AtomicBool::new(false),
        });
        let panel = Panel {
            program: "Illustrator",
            file: FILE,
            stack: artwork::STACK,
        };
        let own = shared.clone();
        let link = LocalLink::start(dir, panel, move |asked: &Request| act(&own, asked))?;
        Ok(Link(shared, link))
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.1.stop();
        // (What is in the file is put back when BAE starts again.)
        put_back(&self.0, Duration::from_secs(1));
    }
}

fn act(shared: &Arc<Shared>, asked: &Request) -> Json {
    match asked.what.as_str() {
        "hello" => {
            let (reply, here) = channel();
            (shared.ask)(Ask::Here(reply));
            let here = here.recv_timeout(Duration::from_secs(5));
            here.unwrap_or_else(|_| json!({"error": "BAE is busy"}))
        }
        "prepare" => {
            keep(shared);
            json!({"ready": true})
        }
        "paste" => said(&paste(shared, asked)),
        "copying" | "copied" => {
            // (They may overtake each other: nothing comes after `copied`.)
            let mut copy = lock(&shared.copy);
            if let Word::Copying(at) = &mut *copy {
                *at = Instant::now();
                if asked.what == "copied" {
                    if clipboard::interrupted() {
                        let mut tries = lock(&shared.tries);
                        let since = *tries.since.get_or_insert_with(Instant::now);
                        tries.count += 1;
                        if since.elapsed() < TRYING {
                            return json!({"again": true});
                        }
                        *copy = Word::Interrupted;
                    } else {
                        lock(&shared.file).clone_from(&asked.file);
                        *copy = Word::Copied(Instant::now());
                    }
                }
            }
            json!({})
        }
        "progress" => match &*lock(&shared.job) {
            Some(job) => said(&job.progress()),
            None => json!({"error": "nothing is being pasted"}),
        },
        "cancel" => {
            if asked.copied == Some(false) {
                *lock(&shared.copy) = Word::Failed;
            }
            if let Some(job) = &*lock(&shared.job) {
                job.cancel();
            }
            json!({})
        }
        _ => json!({"error": "do: hello, prepare, paste, copying, copied, progress or cancel"}),
    }
}

fn said(progress: &Progress) -> Json {
    let steps: Vec<Json> = (progress.steps.iter())
        .map(|(name, ms)| json!([name, (ms * 10.0).round() / 10.0]))
        .collect();
    let error = progress.failed.as_deref().map(bae_ui::tr);
    let longest = progress.longest_frame.map(|ms| (ms * 10.0).round() / 10.0);
    json!({
        "layers": progress.layers,
        "error": error,
        "steps": steps,
        "longest_frame": longest,
        "missing_fonts": progress.missing_fonts,
        "unlike": unlike::listed(progress),
    })
}

/// Takes down what is on the clipboard, unless it is known.
fn keep(shared: &Shared) {
    // What a cancelled paste leaves there for a moment is not the user's.
    while shared.late.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut before = lock(&shared.before);
    let now = clipboard::sequence();
    if before.as_ref().is_some_and(|(at, _)| *at == now) {
        return;
    }
    let saved = Saved::take();
    // A password manager's copy is not for a file.
    let file = shared.dir.join(BEFORE);
    let _ = match saved.is_secret() {
        true => std::fs::remove_file(&file),
        false => write_own(&file, &saved.to_bytes()),
    };
    *before = Some((now, saved));
}

fn write_own(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    crate::agent_host::create_private(path)?.write_all(bytes)
}

/// Gives the user back what they had copied. (Not where they copied something since.)
fn put_back(shared: &Shared, patience: Duration) {
    let before = lock(&shared.before).take();
    if let Some((at, saved)) = before
        && !saved.is_empty()
    {
        let is_there = || {
            clipboard::sequence() != at && (clipboard::has_artwork() || clipboard::interrupted())
        };
        // A program that watches the clipboard has it open while Illustrator makes every kind
        // for it, one after the other: that can take seconds.
        let end = Instant::now() + patience;
        while is_there() && !saved.put_back() {
            if Instant::now() > end {
                tracing::warn!("what was on the clipboard before could not be put back");
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = std::fs::remove_file(shared.dir.join(BEFORE));
}

/// BAE ended in the middle of a transfer: Illustrator's copy is still on the clipboard.
fn restore_after_crash(dir: &Path) {
    let file = dir.join(BEFORE);
    let Ok(bytes) = std::fs::read(&file) else {
        return;
    };
    if let Some(saved) = Saved::from_bytes(&bytes)
        && clipboard::has_artwork()
        && !saved.is_empty()
    {
        saved.put_back();
    }
    let _ = std::fs::remove_file(&file);
}

/// Puts the clipboard back on a thread of its own; `comes`: once there is the copy of a paste
/// that did not wait for it.
fn put_back_late(shared: &Arc<Shared>, comes: bool) {
    shared.late.store(true, Ordering::Release);
    let waiting = shared.clone();
    let wait = move || {
        let old = lock(&waiting.before).as_ref().and_then(|(at, _)| *at);
        // (Again as long where that was too long already.)
        let end = Instant::now() + SILENCE;
        while comes && (clipboard::sequence() == old || !clipboard::has_artwork()) {
            let word = *lock(&waiting.copy);
            let slow = matches!(word, Word::Copying(_)) && Instant::now() < end;
            if !word.may_come() && !slow {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        put_back(&waiting, SILENCE);
        waiting.late.store(false, Ordering::Release);
    };
    let thread = std::thread::Builder::new().name("late copy".into());
    if thread.spawn(wait).is_err() {
        shared.late.store(false, Ordering::Release);
    }
}

/// Why Illustrator could not copy: the programs that had the clipboard open the most.
fn in_the_way(holders: &BTreeMap<String, u32>) -> String {
    let mut programs: Vec<_> = holders.iter().collect();
    programs.cold_sort_by_key(|(_, times)| std::cmp::Reverse(**times));
    let names: Vec<_> = programs
        .iter()
        .take(3)
        .map(|(name, _)| name.as_str())
        .collect();
    let names = match names.is_empty() {
        true => bae_ui::tr("another program").to_owned(),
        false => names.join(", "),
    };
    bae_ui::tr("{program} had the clipboard, and Illustrator could not copy")
        .replace("{program}", &names)
}

/// What tells Illustrator's new copy from artwork that was on the clipboard already. The
/// clipboard's number is not enough: on Windows it also rises when a program asks for a kind of
/// what is there.
struct Arrival {
    before: Option<u64>,
    /// The artwork there can be the one from before: it was never gone.
    old: bool,
}

impl Arrival {
    /// `copied`: Illustrator is done.
    fn is_here(&mut self, artwork: bool, number: Option<u64>, copied: bool) -> bool {
        self.old &= artwork && !copied;
        artwork && !self.old && number != self.before
    }
}

fn paste(shared: &Arc<Shared>, asked: &Request) -> Progress {
    let placing = Placing {
        fit: if asked.fit { Fit::Whole } else { Fit::Corner },
        flat: asked.flat,
        centered: asked.centered,
        board: asked.comp,
        outlines: asked.texts.as_deref() == Some("outlines"),
    };
    let job = Job::new(placing);
    *lock(&shared.copy) = Word::Copying(Instant::now());
    *lock(&shared.file) = None;
    *lock(&shared.tries) = Tries::default();
    let last = lock(&shared.job).replace(job.clone());
    if let Some(last) = last.filter(|last| last.progress().steps.is_empty()) {
        // The panel was closed and opened again: the copy that comes is for the new paste.
        last.cancel();
    }
    let mut arrival = Arrival {
        before: lock(&shared.before).as_ref().and_then(|(at, _)| *at),
        old: true,
    };
    while !arrival.is_here(
        clipboard::has_artwork(),
        clipboard::sequence(),
        matches!(*lock(&shared.copy), Word::Copied(_)),
    ) {
        #[cfg(test)]
        shared.looked.store(true, Ordering::Release);
        let word = *lock(&shared.copy);
        if job.cancelled() || !word.may_come() {
            let why = match word {
                _ if job.cancelled() => CANCELLED.to_owned(),
                Word::Copying(_) => "Illustrator has not finished copying".to_owned(),
                Word::Copied(_) => "Illustrator copied nothing".to_owned(),
                Word::Interrupted => in_the_way(&lock(&shared.tries).holders),
                Word::Failed => CANCELLED.to_owned(),
            };
            let is_last = |last: &Arc<Job>| Arc::ptr_eq(last, &job);
            if lock(&shared.job).as_ref().is_some_and(is_last) {
                put_back_late(shared, true);
            }
            job.finish(Err(why));
            return job.progress();
        }
        if let Some(program) = clipboard::holder() {
            *lock(&shared.tries).holders.entry(program).or_default() += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let tries = lock(&shared.tries).count;
    if tries > 0 {
        tracing::info!("Illustrator had to copy {} times", tries + 1);
    }
    job.step("wait");
    let source: &dyn Source = &System;
    let copied = bae_ui_artwork::read(&job, source);
    // While the layers are made; the panel does not wait for it.
    put_back_late(shared, false);
    let size = copied.as_ref().ok().and_then(|c| c.board_size());
    let (reply, place) = channel();
    (shared.ask)(Ask::Target {
        size: size.unwrap_or([1920.0, 1080.0]),
        placing,
        reply,
    });
    let place = place.recv_timeout(Duration::from_secs(30));
    let place = place.unwrap_or_else(|_| Err("BAE is busy".into()));
    let pictures = match asked.pictures.as_deref() {
        Some("one") => Some(Pictures::One),
        Some("objects") => Some(Pictures::Objects),
        Some("board") => Some(Pictures::Board),
        _ => None,
    };
    let (place, project) = match place {
        Ok(place) => {
            let project = place.project().map(Path::to_owned);
            (Ok(place), project)
        }
        Err(why) => (Err(why), None),
    };
    let folder = artwork::folder(project.as_deref());
    let copied = match (&place, copied) {
        (Ok(_), Ok(copied)) => {
            let copied = job.with_patterns(copied, &folder, &shared.draw);
            match pictures {
                Some(what) => {
                    let scale = asked.scale.unwrap_or(2.0).clamp(0.1, 8.0);
                    job.draw(&copied, what, scale, &folder, &shared.draw)
                }
                None => Ok(copied),
            }
        }
        (_, copied) => copied,
    };
    match place {
        Ok(place) => {
            let group = place.undo_group();
            match copied.and_then(|c| place.place(c, &job)) {
                Ok(work) => (shared.ask)(Ask::Paste(work)),
                Err(why) => {
                    // What was made for it goes, too.
                    (shared.ask)(Ask::Run(take_back(group)));
                    job.finish(Err(why));
                }
            }
        }
        Err(why) => job.finish(Err(why)),
    }
    let progress = job.wait(Duration::from_secs(60));
    if progress.layers.is_some() {
        connect(shared, job, project);
    }
    progress
}

/// The layers of `job` follow the file they are from; the panel does not wait for it.
fn connect(shared: &Arc<Shared>, job: Arc<Job>, project: Option<PathBuf>) {
    let shared = shared.clone();
    let look = move || {
        // The layers can be there before Illustrator says that it has copied them.
        let end = Instant::now() + SILENCE;
        let is_last = || (lock(&shared.job).as_ref()).is_some_and(|last| Arc::ptr_eq(last, &job));
        while is_last() && matches!(*lock(&shared.copy), Word::Copying(_)) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        let file = lock(&shared.file).clone().filter(|f| f.is_absolute());
        let run = |command| (shared.ask)(Ask::Run(command));
        artwork::connect(&job, file.as_deref(), project.as_deref(), &run);
    };
    let thread = std::thread::Builder::new().name("follow artwork".into());
    if let Err(e) = thread.stack_size(artwork::STACK).spawn(look) {
        tracing::warn!("the layers follow no file: {e}");
    }
}

/// The document, for work that is not the shell's.
struct Doc<'a>(&'a mut Document);

impl Project for Doc<'_> {
    fn stage(&self) -> &Stage {
        self.0.stage()
    }

    fn run(&mut self, command: &Invocation) -> Result<Json, String> {
        let (outcome, output) = self.0.run_with_output(command);
        match outcome {
            Outcome::Changed => Ok(output),
            Outcome::ReadOnly => Err("the project is read-only".into()),
            Outcome::Failed(error) => Err(error.to_string()),
            Outcome::Unchanged | Outcome::Unknown => Err(artwork::NOTHING_CHANGED.into()),
        }
    }
}

impl Ask {
    /// Answers on the document's thread. `takes`: of the craft in front. What is to be pasted is
    /// left to be worked on.
    pub fn answer(
        self,
        document: &mut Document,
        takes: Option<&dyn TakesArtwork>,
    ) -> Option<Box<dyn Work>> {
        match self {
            Ask::Paste(work) => return Some(work),
            Ask::Here(reply) => {
                let here = takes.and_then(|t| t.here(document.stage()));
                let here = here.map(|h| {
                    let [width, height] = h.size;
                    json!({"name": h.name, "width": width, "height": height})
                });
                let clipboard = match clipboard::access() {
                    Access::Free => "free",
                    Access::Asks => "asks",
                    Access::Denied => "denied",
                };
                let _ = reply.send(json!({
                    "app": bae_platform::product().name,
                    "version": env!("CARGO_PKG_VERSION"),
                    "project": document.display_name(),
                    "comp": here,
                    "clipboard": clipboard,
                }));
            }
            Ask::Target {
                size,
                placing,
                reply,
            } => {
                let project = document.location().map(Path::to_owned);
                let how = How {
                    placing,
                    at: Where::Middle,
                    size,
                    project: project.as_deref(),
                };
                let place = match takes {
                    Some(takes) => takes.goes(&mut Doc(document), &how),
                    None => Err("artwork cannot be pasted here".into()),
                };
                let _ = reply.send(place);
            }
            Ask::Run(command) => {
                document.run(&command);
            }
        }
        None
    }
}

/// How long putting artwork into a comp may take before a frame that takes `frame` to draw: the two
/// fit into 16 ms with room for what else a busy computer does, and while playing for the next
/// picture. Where a frame is slow by itself there are fewer of them.
fn turn(frame: Duration, playing: bool) -> Duration {
    let ms = Duration::from_millis;
    match playing {
        true => ms(10).saturating_sub(frame).clamp(ms(2), ms(4)),
        // (Where a frame takes long anyway, for a comp of thousands of layers, a few longer ones
        // are sooner over than many.)
        false => (ms(11).saturating_sub(frame).max(frame / 2)).clamp(ms(3), ms(8).max(frame / 3)),
    }
}

/// Does some milliseconds of `work`, before a frame that takes `frame` to draw. `true`: there is
/// more to do.
pub fn work(work: &mut dyn Work, document: &mut Document, playing: bool, frame: Duration) -> bool {
    let mut longest = turn(frame, playing);
    if work.is_new() {
        // The frame after it is not like the last one: it has new layers to look at.
        longest = longest.min(Duration::from_millis(6));
    }
    let mut document = Doc(document);
    work.turn(longest, frame, &mut |command| document.run(command))
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::net::{Ipv4Addr, TcpStream};

    use bae_motion::query;
    use bae_ui_motion::SharedSession;

    use super::*;
    use crate::agent_host::EndpointFile;

    fn post(port: u16, headers: &str, body: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(
            stream,
            "POST /link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: text/plain\r\n\
             Connection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// Only a page of this computer that has read the token gets an answer; the file with the
    /// token goes with the link.
    #[test]
    fn only_the_panel_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let nothing: Draw = Box::new(|_, _| Err("no GPU".into()));
        let link = Link::start(dir.path(), nothing, |ask| {
            let Ask::Here(reply) = ask else { return };
            reply.send(json!({"app": "BAE"})).unwrap();
        });
        let link = link.unwrap();
        let file = dir.path().join(FILE);
        let info: EndpointFile = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let asked = |token: &str| json!({"token": token, "do": "hello"}).to_string();
        let good = asked(&info.token);
        for origin in ["", "Origin: null\r\n", "Origin: file://\r\n"] {
            let answer = post(info.port, origin, &good);
            assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
            assert!(answer.contains("Access-Control-Allow-Origin: *"));
            assert!(answer.ends_with(r#"{"app":"BAE"}"#));
        }
        let status = |headers: &str, body: &str| post(info.port, headers, body)[9..12].to_owned();
        assert_eq!(status("", &asked("guess")), "401");
        assert_eq!(status("Origin: https://example.com\r\n", &good), "403");
        assert_eq!(status("", "{}"), "400");
        drop(link);
        assert!(!file.exists());
    }

    #[test]
    fn who_was_in_the_way_is_said() {
        let who = |times: &[(&str, u32)]| {
            let times = times.iter().map(|(name, n)| ((*name).to_owned(), *n));
            in_the_way(&times.collect())
        };
        assert!(who(&[]).contains(bae_ui::tr("another program")));
        let some = who(&[("a", 1), ("b", 9), ("c", 4), ("d", 2)]);
        assert!(some.contains("b, c, d"), "{some}");
    }

    #[test]
    fn artwork_from_before_is_not_taken_for_the_new_copy() {
        let arrival = || Arrival {
            before: Some(4),
            old: true,
        };
        // Nothing there before: the first artwork is it.
        let mut a = arrival();
        assert!(!a.is_here(false, Some(4), false));
        assert!(!a.is_here(false, Some(5), false));
        assert!(a.is_here(true, Some(6), false));
        // Some there, and another program asks for a kind of it.
        let mut a = arrival();
        assert!(!a.is_here(true, Some(4), false));
        assert!(!a.is_here(true, Some(5), false));
        assert!(!a.is_here(false, Some(6), false));
        assert!(a.is_here(true, Some(7), false));
        // Replaced too quickly to be seen: known once Illustrator is done.
        let mut a = arrival();
        assert!(!a.is_here(true, Some(22), false));
        assert!(a.is_here(true, Some(22), true));
        assert!(!arrival().is_here(true, Some(4), true));
    }

    /// Copies as a program does.
    fn copy(kind: &str, data: &[u8]) {
        let number = |n: usize| (n as u64).to_le_bytes().to_vec();
        let (one, name) = (number(1), kind.as_bytes());
        let sized = |bytes: &[u8]| [&number(bytes.len())[..], bytes].concat();
        let bytes = [b"BAECLIP1", &one[..], &one, &sized(name), &sized(data)].concat();
        assert!(Saved::from_bytes(&bytes).unwrap().put_back());
    }

    /// Whatever the user copied last comes back, also when it came between the pointer over the
    /// panel and the click, and when the paste was cancelled before Illustrator had copied. Only
    /// where nobody is at work, or with a clipboard of its own: it uses the clipboard.
    #[test]
    fn the_user_gets_back_what_they_copied_last() {
        if ["CI", "BAE_CLIPBOARD"]
            .iter()
            .all(|v| std::env::var_os(v).is_none())
        {
            return;
        }
        // (A new one of its own forgets what is put on it until somebody looks at it.)
        let _ = clipboard::sequence();
        let dir = tempfile::tempdir().unwrap();
        let nothing: Draw = Box::new(|_, _| Err("no GPU".into()));
        let link = Link::start(dir.path(), nothing, |ask| {
            if let Ask::Target { reply, .. } = ask {
                reply.send(Err("nothing is open".into())).unwrap();
            }
        });
        let link = link.unwrap();
        let ask = |what: &str| {
            let body = json!({"token": link.1.token(), "do": what}).to_string();
            post(link.1.port(), "", &body)
        };
        let user_copies = |text: &str| match cfg!(windows) {
            true => {
                let wide = text.encode_utf16().chain([0]);
                copy("#13", &wide.flat_map(u16::to_le_bytes).collect::<Vec<_>>());
            }
            false => copy("public.utf8-plain-text", text.as_bytes()),
        };
        let illustrator_copies = || match cfg!(windows) {
            true => copy("Portable Document Format", b"%PDF-1.6"),
            false => copy("com.adobe.pdf", b"%PDF-1.6"),
        };
        // However long a busy computer takes for it.
        let until = |what: &str, is: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            while !is() {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let (looked, late) = (&link.0.looked, &link.0.late);
        // From then on what comes to the clipboard is new to the paste. It asks for that itself.
        let waits_for_the_copy = || {
            until("a paste does not begin", &|| looked.load(Ordering::Acquire));
        };
        assert_eq!(ask("copied").lines().last(), Some("{}"));
        for (since, cancelled) in [(false, false), (true, false), (false, true)] {
            user_copies("first");
            ask("prepare");
            if since {
                // The panel asks once more at the click.
                user_copies("second");
                ask("prepare");
            }
            looked.store(false, Ordering::Release);
            std::thread::scope(|scope| {
                let pasted = scope.spawn(|| ask("paste"));
                waits_for_the_copy();
                if cancelled {
                    ask("cancel");
                    pasted.join().unwrap();
                    illustrator_copies();
                } else {
                    illustrator_copies();
                    pasted.join().unwrap();
                }
            });
            // The answer does not wait for this.
            until("the clipboard is not put back", &|| {
                !late.load(Ordering::Acquire)
            });
            let expected = if since { "second" } else { "first" };
            let text = clipboard::text();
            assert_eq!(text.as_deref(), Some(expected), "cancelled: {cancelled}");
        }
        // Told that Illustrator is done, it does not wait for long.
        ask("prepare");
        looked.store(false, Ordering::Release);
        let said = std::thread::scope(|scope| {
            let pasted = scope.spawn(|| ask("paste"));
            waits_for_the_copy();
            ask("copying");
            ask("copied");
            pasted.join().unwrap()
        });
        assert!(
            said.contains(bae_ui::tr("Illustrator copied nothing")),
            "{said}"
        );
    }

    #[test]
    fn a_turn_and_its_frame_fit_into_one() {
        let turn = |frame, playing| turn(Duration::from_millis(frame), playing).as_millis();
        assert_eq!([0, 4, 8, 11].map(|f| turn(f, false)), [8, 7, 4, 5]);
        assert_eq!([20, 270].map(|f| turn(f, false)), [8, 90]);
        assert_eq!([0, 7, 20].map(|f| turn(f, true)), [4, 3, 2]);
    }

    /// Without an open comp one of the artboard's size is made, in one undo step with the
    /// layers.
    #[test]
    fn a_comp_is_made_for_the_artwork() {
        let mut builder = bae_app::AppBuilder::new();
        builder.add_module(bae_motion::MotionModule);
        let mut document = Document::new(None);
        document.add_module_commands(&builder.build());
        let session = SharedSession::default();
        let takes = session.takes_artwork();
        let here = |document: &mut Document| {
            let (reply, here) = channel();
            Ask::Here(reply).answer(document, Some(&*takes));
            here.recv().unwrap()
        };
        let goes = |document: &mut Document| {
            let (reply, place) = channel();
            let target = Ask::Target {
                size: [640.0, 480.0],
                placing: Placing::default(),
                reply,
            };
            target.answer(document, Some(&*takes));
            place.recv().unwrap().unwrap()
        };
        assert_eq!(here(&mut document)["comp"], Json::Null);
        let place = goes(&mut document);
        assert_eq!(here(&mut document)["comp"]["width"], 640);

        let art = "%!PS-Adobe-3.0\r%AI5_BeginLayer\r(Art) Ln\r0 0 0 0 1 0 0 Xa\r\
            0 0 m\r0 9 L\r9 9 L\rf\r20 0 m\r20 9 L\r29 9 L\rf\rLB\r%AI5_EndLayer--\r";
        let copied = bae_interop_ai::read_native(art.as_bytes()).unwrap();
        let job = Job::new(Placing::default());
        let comp = session.lock().active_comp.clone().unwrap();
        let folder = |of: &PrimPath| {
            let folder = of.parent().unwrap();
            query::display_name_of(document.stage(), &folder)
        };
        // Filed as in After Effects.
        assert_eq!(folder(&comp), "合成");
        assert_eq!(folder(&comp.parent().unwrap()), "Vector Bridge");
        let mut paste = place.place(copied, &job).unwrap();
        while work(&mut *paste, &mut document, false, Duration::ZERO) {}
        assert_eq!(said(&job.progress())["layers"], 2);
        assert_eq!(said(&job.progress())["unlike"], json!([]));
        let count = |stage: &Stage| query::comp_layers(stage, &comp).len();
        assert_eq!(count(document.stage()), 2);
        document.run(&Invocation::new("edit.undo"));
        assert!(query::comp_info(document.stage(), &comp).is_none());

        // What is not as in Illustrator is told to the panel and the user.
        let knockout = "\rf\rU\r%_/XMLUID : (Card) ; (AI10_ArtUID) ,\r0 1 1 1 0 Xy\r6 () XW\rLB";
        let art = art
            .replace("Xa\r", "Xa\ru\r")
            .replace("\r20 0 m", "\r0 0.5 0 0 0 Xy\r20 0 m")
            .replace("\rf\rLB", knockout);
        let copied = bae_interop_ai::read_native(art.as_bytes()).unwrap();
        let place = goes(&mut document);
        let job = Job::new(Placing::default());
        let mut paste = place.place(copied, &job).unwrap();
        while work(&mut *paste, &mut document, false, Duration::ZERO) {}
        let line = paste.said().unwrap();
        assert!(line.text.ends_with("Card"), "{line:?}");
        assert!(unlike::shown(&line.link.unwrap().invocation.params).is_some());
        let told = &said(&job.progress())["unlike"];
        assert_eq!(told[0]["object"], "Card");
        assert_eq!(
            told[0]["what"],
            bae_ui::tr("The knockout group is an ordinary group.")
        );
    }
    /// A drawing that takes many commands, on its way into a comp that was made for it.
    struct Midway {
        document: Document,
        session: SharedSession,
        paste: Box<dyn Work>,
        job: Arc<Job>,
        before: usize,
    }

    impl Midway {
        fn new() -> Self {
            use std::fmt::Write as _;
            let mut builder = bae_app::AppBuilder::new();
            builder.add_module(bae_motion::MotionModule);
            let mut document = Document::new(None);
            document.add_module_commands(&builder.build());
            document.run(&Invocation::with_params(
                "comp.create",
                json!({"name": "Mine"}),
            ));
            let before = document.stage().traverse().len();
            let session = SharedSession::default();
            let takes = session.takes_artwork();
            let mut art =
                String::from("%!PS-Adobe-3.0\r%AI5_BeginLayer\r(L) Ln\r0 0 0 0 1 0 0 Xa\r");
            for i in 0..12 {
                let _ = write!(art, "{i} 0 m\r{i} 9 L\r{} 9 L\rf\r", i + 1);
                art += "u\r";
                for j in 0..120 {
                    let _ = write!(art, "{j} {i} m\r{j} 9 L\r{} 9 L\rf\r", j + 1);
                }
                art += "U\r";
            }
            art += "LB\r%AI5_EndLayer--\r";
            let copied = bae_interop_ai::read_native(art.as_bytes()).unwrap();
            let how = How {
                placing: Placing::default(),
                at: Where::Middle,
                size: [640.0, 480.0],
                project: None,
            };
            let place = takes.goes(&mut Doc(&mut document), &how).unwrap();
            let job = Job::new(how.placing);
            let mut paste = place.place(copied, &job).unwrap();
            for _ in 0..4 {
                assert!(work(&mut *paste, &mut document, false, Duration::ZERO) || paste.is_new());
            }
            Midway {
                document,
                session,
                paste,
                job,
                before,
            }
        }

        fn comp(&self) -> PrimPath {
            self.session.lock().active_comp.clone().unwrap()
        }

        fn finish(&mut self) {
            while work(&mut *self.paste, &mut self.document, false, Duration::ZERO) {}
        }

        /// Nothing of it is there, nor a step to undo or redo it.
        fn left_nothing(&mut self) {
            let stage = self.document.stage();
            assert_eq!(stage.traverse().len(), self.before);
            let (undo, redo) = self.document.undo_state();
            assert_eq!((undo.as_deref(), redo), (Some("New Composition"), None));
        }
    }

    /// The comp it goes into is deleted by somebody: the paste ends, and says so.
    #[test]
    fn a_paste_ends_when_its_comp_is_deleted() {
        let mut m = Midway::new();
        let comp = m.comp();
        let delete = json!({ "paths": [comp], bae_model::BY_ITSELF: true });
        m.document
            .run(&Invocation::with_params("item.delete", delete));
        assert!(!m.document.stage().has_prim(&comp));
        m.finish();
        assert!(m.job.progress().failed.is_some());
        m.left_nothing();
    }

    /// The user undoes what is there of it.
    #[test]
    fn a_paste_ends_when_it_is_undone() {
        let mut m = Midway::new();
        m.document.run(&Invocation::new("edit.undo"));
        m.finish();
        assert!(m.job.progress().failed.is_some());
        m.left_nothing();
    }

    /// The user saves: what is there so far is in the file, and the rest is still to be saved.
    #[test]
    fn a_paste_goes_on_over_a_save() {
        let mut m = Midway::new();
        let dir = tempfile::tempdir().unwrap();
        m.document.save_as(&dir.path().join("a.bae")).unwrap();
        assert!(!m.document.is_dirty());
        m.finish();
        assert_eq!(m.job.progress().failed, None);
        assert!(m.document.is_dirty());
        let layers = query::comp_layers(m.document.stage(), &m.comp());
        assert_eq!(layers.len(), m.job.progress().layers.unwrap());
        // One step with the comp, also over the save.
        m.document.run(&Invocation::new("edit.undo"));
        assert_eq!(m.document.stage().traverse().len(), m.before);
    }

    /// Another project is opened: the panel does not wait for the rest.
    #[test]
    fn a_paste_is_given_up_with_its_project() {
        let mut m = Midway::new();
        m.paste.give_up();
        assert!(m.job.progress().failed.is_some());
    }

    /// What was made for artwork that comes to nothing goes again.
    #[test]
    fn a_comp_made_for_nothing_is_taken_back() {
        let mut m = Midway::new();
        m.finish();
        let there = m.document.stage().traverse().len();
        m.session.lock().active_comp = None;
        let how = How {
            placing: Placing::default(),
            at: Where::Middle,
            size: [100.0, 100.0],
            project: None,
        };
        let takes = m.session.takes_artwork();
        let place = takes.goes(&mut Doc(&mut m.document), &how).unwrap();
        assert!(m.document.stage().traverse().len() > there);
        let group = place.undo_group();
        let empty = bae_interop_ai::Copied::default();
        assert!(place.place(empty, &Job::new(how.placing)).is_err());
        Ask::Run(take_back(group)).answer(&mut m.document, None);
        assert_eq!(m.document.stage().traverse().len(), there);
        let front = How {
            at: Where::InFront,
            ..how
        };
        assert!(takes.goes(&mut Doc(&mut m.document), &front).is_err());
        assert_eq!(m.document.stage().traverse().len(), there);
    }
}
