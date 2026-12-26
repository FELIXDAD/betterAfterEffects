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
//!   way, and Illustrator is to copy once more;
//! - `progress`, `cancel`: of the paste that runs.

use bae_model::ColdSort as _;
use std::collections::BTreeMap;
use std::io::{self, BufReader, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bae_agent::http::{self, Response};
use bae_interop_ai::{Fit, Pictures, Placing};
use bae_model::{PrimPath, Stage, UNDO_GROUP, UndoGroup};
use bae_motion::query;
use bae_platform::clipboard::{self, Access, Saved};
use bae_ui::Invocation;
use bae_ui_motion::SharedSession;
use bae_ui_motion::artwork::{
    self, CANCELLED, Drawn, Job, Placement, Progress, Source, System, Target,
};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::agent_host::{EndpointFile, write_private};
use crate::document::{Document, Outcome};

const FILE: &str = "illustrator-link.json";
/// What was on the clipboard before a transfer, while one is under way.
const BEFORE: &str = "clipboard-before-transfer";
/// How long an idle panel keeps its connection.
const IDLE: Duration = Duration::from_secs(600);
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
#[derive(Debug)]
pub enum Ask {
    /// The open project and comp, for the panel.
    Here(Sender<Json>),
    /// Where to paste; makes a comp of `size` where none is open.
    Target {
        size: [f64; 2],
        reply: Sender<Option<Target>>,
    },
    /// Artwork to put into the comp, a few commands at a time.
    Paste(Box<Placement>),
}

#[derive(Deserialize)]
struct Request {
    token: String,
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
    /// With `cancel`: `false` where Illustrator did not copy anything and is not going to.
    #[serde(default)]
    copied: Option<bool>,
}

struct Shared {
    port: u16,
    token: String,
    stop: AtomicBool,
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
pub struct Link(Arc<Shared>);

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
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let shared = Arc::new(Shared {
            port: listener.local_addr()?.port(),
            token: http::new_token(),
            stop: AtomicBool::new(false),
            ask: Box::new(ask),
            draw,
            dir: dir.to_owned(),
            before: Mutex::default(),
            job: Mutex::default(),
            late: AtomicBool::new(false),
            copy: Mutex::new(Word::Failed),
            tries: Mutex::default(),
            #[cfg(test)]
            looked: AtomicBool::new(false),
        });
        let info = EndpointFile {
            url: format!("http://127.0.0.1:{}/link", shared.port),
            port: shared.port,
            token: shared.token.clone(),
            pid: std::process::id(),
        };
        let accept = shared.clone();
        let thread = std::thread::Builder::new().name("illustrator link".into());
        thread.spawn(move || {
            for stream in listener.incoming() {
                if accept.stop.load(Ordering::Relaxed) {
                    break;
                }
                let (Ok(stream), shared) = (stream, accept.clone()) else {
                    continue;
                };
                let thread = std::thread::Builder::new()
                    .name("illustrator panel".into())
                    .stack_size(artwork::STACK);
                let _ = thread.spawn(move || {
                    if let Err(error) = serve(&shared, stream) {
                        tracing::debug!("the Illustrator panel's connection: {error}");
                    }
                });
            }
        })?;
        write_private(&dir.join(FILE), &info)?;
        Ok(Link(shared))
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
        // (What is in the file is put back when BAE starts again.)
        put_back(&self.0, Duration::from_secs(1));
        let _ = std::fs::remove_file(self.0.dir.join(FILE));
        // Wakes the accepting thread.
        let to = SocketAddr::from((Ipv4Addr::LOCALHOST, self.0.port));
        let _ = TcpStream::connect_timeout(&to, Duration::from_millis(100));
    }
}

fn serve(shared: &Arc<Shared>, stream: TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(http::FIRST_REQUEST))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    while let Some(request) = http::read_request(&mut reader)? {
        let answer = answer(shared, &request);
        if answer.status == 200 {
            writer.set_read_timeout(Some(IDLE))?;
        }
        let close = answer.status != 200;
        http::write_response(&mut writer, &answer, close)?;
        if close || shared.stop.load(Ordering::Relaxed) {
            break;
        }
    }
    Ok(())
}

fn answer(shared: &Arc<Shared>, request: &http::Request) -> Response {
    let local = (request.header("host")).is_some_and(|h| http::loopback(h, shared.port));
    // A CEP page is a file; a page of the web is not to ask.
    let origin = request.header("origin").unwrap_or("null");
    if !local || !(origin == "null" || origin.starts_with("file:")) {
        return Response::text(403, "only for Illustrator's panel on this computer");
    }
    if request.method != "POST" || request.path != "/link" {
        return Response::text(404, "POST /link");
    }
    let Ok(asked) = bae_model::read_json::<Request>(&request.body) else {
        return Response::text(400, "one JSON object");
    };
    if !http::same(&asked.token, &shared.token) {
        return Response::text(401, "the token is in illustrator-link.json");
    }
    let mut answer = Response::json(&act(shared, &asked));
    (answer.headers).push(("Access-Control-Allow-Origin", "*".into()));
    answer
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
        "unlike": crate::unlike_illustrator::listed(progress),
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
    let copied = job.read(source);
    // While the layers are made; the panel does not wait for it.
    put_back_late(shared, false);
    let size = copied.as_ref().ok().and_then(|c| c.board_size());
    let (reply, target) = channel();
    (shared.ask)(Ask::Target {
        size: size.unwrap_or([1920.0, 1080.0]),
        reply,
    });
    let target = target.recv_timeout(Duration::from_secs(30)).ok().flatten();
    let pictures = match asked.pictures.as_deref() {
        Some("one") => Some(Pictures::One),
        Some("objects") => Some(Pictures::Objects),
        Some("board") => Some(Pictures::Board),
        _ => None,
    };
    let copied = match (copied, &target) {
        (Ok(copied), Some(target)) => Ok(job.with_patterns(copied, target, &shared.draw)),
        (copied, _) => copied,
    };
    let copied = match (copied, pictures, &target) {
        (Ok(copied), Some(what), Some(target)) => {
            let scale = asked.scale.unwrap_or(2.0).clamp(0.1, 8.0);
            job.draw(&copied, what, scale, target, &shared.draw)
        }
        (copied, ..) => copied,
    };
    match target {
        Some(target) => job.place(copied, target, |placement| {
            (shared.ask)(Ask::Paste(Box::new(placement)));
        }),
        None => job.finish(Err("there is no comp to paste into".into())),
    }
    job.wait(Duration::from_secs(60))
}

impl Ask {
    /// Answers on the document's thread. What is to be pasted is left to be worked on.
    pub fn answer(
        self,
        document: &mut Document,
        session: &SharedSession,
    ) -> Option<Box<Placement>> {
        match self {
            Ask::Here(reply) => {
                let comp = (session.lock().active_comp.clone())
                    .and_then(|c| query::comp_info(document.stage(), &c));
                let comp =
                    comp.map(|c| json!({"name": c.name, "width": c.width, "height": c.height}));
                let clipboard = match clipboard::access() {
                    Access::Free => "free",
                    Access::Asks => "asks",
                    Access::Denied => "denied",
                };
                let _ = reply.send(json!({
                    "app": "BAE",
                    "version": env!("CARGO_PKG_VERSION"),
                    "project": document.display_name(),
                    "comp": comp,
                    "clipboard": clipboard,
                }));
            }
            Ask::Target { size, reply } => {
                // At the playhead, as the panel does it in After Effects.
                let mut target =
                    Target::of(document.stage(), session).map(|t| t.at_playhead(session));
                if target.is_none() {
                    let group = UndoGroup::new();
                    let [width, height] = size.map(|v| v.round().clamp(4.0, 30_000.0) as u32);
                    let mut params =
                        json!({"width": width, "height": height, "folder": artwork::COMPS});
                    params[UNDO_GROUP] = json!(group);
                    let new = Invocation::with_params("comp.create", params);
                    let (_, made) = document.run_with_output(&new);
                    if let Ok(comp) = serde_json::from_value::<PrimPath>(made["path"].clone()) {
                        session.lock().open_comp(&comp);
                        target =
                            Target::of(document.stage(), session).map(|t| t.at_playhead(session));
                        if let Some(target) = &mut target {
                            target.undo_group = Some(group);
                        }
                    }
                }
                let _ = reply.send(target.map(|t| t.beside(document.location())));
            }
            Ask::Paste(placement) => return Some(placement),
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

/// Works on `placement` for some milliseconds, before a frame that takes `frame` to draw. `true`:
/// there is more to do.
pub fn work(
    placement: &mut Placement,
    document: &mut Document,
    session: &SharedSession,
    frame: Duration,
) -> bool {
    let mut longest = turn(frame, session.lock().is_playing());
    if placement.is_untouched() {
        // The frame after it is not like the last one: it has new layers to look at.
        longest = longest.min(Duration::from_millis(6));
    }
    placement.work(longest, frame, session, &mut |command| {
        let (outcome, output) = document.run_with_output(command);
        match outcome {
            Outcome::Changed => Ok(output),
            Outcome::ReadOnly => Err("the project is read-only".into()),
            Outcome::Failed(error) => Err(error.to_string()),
            Outcome::Unchanged | Outcome::Unknown => Err(artwork::NOTHING_CHANGED.into()),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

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
                reply.send(None).unwrap();
            }
        });
        let link = link.unwrap();
        let ask = |what: &str| {
            let body = json!({"token": link.0.token, "do": what}).to_string();
            post(link.0.port, "", &body)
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
        let (reply, here) = channel();
        Ask::Here(reply).answer(&mut document, &session);
        assert_eq!(here.recv().unwrap()["comp"], Json::Null);
        let (reply, target) = channel();
        let size = [640.0, 480.0];
        Ask::Target { size, reply }.answer(&mut document, &session);
        let target = target.recv().unwrap().unwrap();
        let (reply, here) = channel();
        Ask::Here(reply).answer(&mut document, &session);
        assert_eq!(here.recv().unwrap()["comp"]["width"], 640);

        let art = "%!PS-Adobe-3.0\r%AI5_BeginLayer\r(Art) Ln\r0 0 0 0 1 0 0 Xa\r\
            0 0 m\r0 9 L\r9 9 L\rf\r20 0 m\r20 9 L\r29 9 L\rf\rLB\r%AI5_EndLayer--\r";
        let copied = bae_interop_ai::read_native(art.as_bytes());
        let job = Job::new(Placing::default());
        let comp = target.comp.clone();
        let folder = |of: &PrimPath| {
            let folder = of.parent().unwrap();
            query::display_name_of(document.stage(), &folder)
        };
        // Filed as in After Effects.
        assert_eq!(folder(&comp), "合成");
        assert_eq!(folder(&comp.parent().unwrap()), "Vector Bridge");
        job.place(copied, target, |mut placement| {
            while work(&mut placement, &mut document, &session, Duration::ZERO) {}
        });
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
        let copied = bae_interop_ai::read_native(art.as_bytes());
        let (reply, target) = channel();
        Ask::Target { size, reply }.answer(&mut document, &session);
        let job = Job::new(Placing::default());
        let mut left = crate::unlike_illustrator::UnlikeIllustrator::default();
        job.place(copied, target.recv().unwrap().unwrap(), |mut placement| {
            while work(&mut placement, &mut document, &session, Duration::ZERO) {}
            assert!(left.collect(&placement.progress()));
        });
        assert!(left.notice().0.ends_with("Card"));
        let told = &said(&job.progress())["unlike"];
        assert_eq!(told[0]["object"], "Card");
        assert_eq!(
            told[0]["what"],
            bae_ui::tr("The knockout group is an ordinary group.")
        );
    }
}
