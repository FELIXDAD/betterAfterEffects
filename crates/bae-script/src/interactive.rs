//! A suspended JSX file owns its QuickJS thread, never a stage transaction.
//! Each user event resumes it against the transaction of that event.
use crate::host::{self, RunState, UndoRun, Versions};
use bae_model::UndoGroup;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

type Reply = Result<Value, String>;

pub(crate) enum Request {
    Host(String, Value, mpsc::SyncSender<(Reply, Versions)>),
    Display(Value),
    Done(Reply),
}

/// What a waiting script goes on with.
pub(crate) struct Event {
    pub value: Value,
    /// How long it may take. `None`: until the user stops it.
    pub limit: Option<Duration>,
}

pub(crate) struct Endpoint {
    pub requests: mpsc::SyncSender<Request>,
    pub events: mpsc::Receiver<Event>,
    /// Set to stop the script.
    pub stop: Arc<AtomicBool>,
    /// Somebody sees its windows and answers. Without, it only waits for another
    /// project in the open one's place and for saves ([`ScriptWindows::start`]).
    pub attended: bool,
}

/// The error of a script the user stopped: nothing to tell.
pub(crate) const STOPPED: &str = "the script was stopped by the user";

struct Worker {
    events: mpsc::SyncSender<Event>,
    requests: mpsc::Receiver<Request>,
    scope: Arc<crate::RunScope>,
    stop: Arc<AtomicBool>,
}

impl Drop for Worker {
    /// Nobody serves the script any more. It ends also in a loop that asks for
    /// nothing.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The type of the tree of a script that has no window (any more), whose engine
/// stays for its tasks (`app.scheduleTask`).
const BACKGROUND: &str = "background";

/// The type of the tree of a script that is still at work: it lets the window
/// draw now and then ([`ScriptWindow::is_running`]).
const RUNNING: &str = "running";

/// The event a script at work ([`ScriptWindow::is_running`]) goes on with after
/// the window drew.
pub fn go_on() -> Value {
    json!({RUNNING: true})
}

/// So long the script the user started has the window for itself, before that
/// says which script runs.
const ALONE: Duration = Duration::from_secs(1);
/// Then it goes on in parts of at least and at most so long, with four times as
/// long for the script as for the window in between: that may be a while in a
/// big project.
const PARTS: [Duration; 2] = [Duration::from_millis(200), Duration::from_millis(500)];
/// A part ends when the script asked for nothing so long: it goes on with its
/// sums while the window draws.
const QUIET: Duration = Duration::from_millis(50);

#[derive(Clone, Debug)]
pub struct ScriptWindow {
    pub id: u64,
    pub panel: Option<String>,
    pub tree: Arc<Value>,
    /// While `tree` waits for the application: what the window showed, and
    /// still does, without answering.
    pub behind: Option<Arc<Value>>,
    /// The images of the window's controls by number (`{"data": PNG bytes
    /// as a string}` or `{"path": …}`); trees send each one once.
    pub images: Arc<BTreeMap<u64, Value>>,
    /// The script's name.
    pub script: Arc<str>,
    /// When it began to wait, or to run ([`Self::is_running`]).
    pub since: Instant,
}

impl ScriptWindow {
    /// The script is at work: it goes on with the event [`go_on`], and ends with
    /// [`ScriptWindows::stop`].
    pub fn is_running(&self) -> bool {
        self.tree["type"] == RUNNING
    }
}

/// A script between two parts of it.
struct Waiting {
    worker: Worker,
    window: ScriptWindow,
    undo: RunUndo,
    /// What its event may take.
    limit: Option<Duration>,
    unfinished: Option<Unfinished>,
    /// What the user did with the window while its script was at work.
    later: Vec<Value>,
}

/// What a script that let the window draw goes on with.
struct Unfinished {
    report: crate::ScriptReport,
    output_bytes: usize,
    versions: Versions,
    at: Instant,
}

/// The undo step a run's parts join ([`UndoGroup`]) and its undo groups.
#[derive(Clone, Copy)]
struct RunUndo {
    group: UndoGroup,
    state: UndoRun,
}

impl RunUndo {
    fn new() -> Self {
        RunUndo {
            group: UndoGroup::new(),
            state: UndoRun::default(),
        }
    }
}

/// Scripts with windows that may be open at once, and as many more that only
/// wait for their tasks: each has a thread and an engine.
const MOST: usize = 32;

/// The error of a script that is one too many to wait for its tasks.
pub const TOO_MANY_TASKS: &str = "The tasks this script scheduled (app.scheduleTask) do not run: 32 scripts already wait for theirs.";

impl Sessions {
    fn waiting_for_tasks(&self) -> usize {
        let all = self.pending.values();
        all.filter(|w| w.window.tree["type"] == BACKGROUND).count()
    }
}

#[derive(Default)]
struct Sessions {
    next: u64,
    programs: BTreeMap<String, Arc<crate::PanelProgram>>,
    pending: BTreeMap<u64, Waiting>,
}

#[derive(Default, Clone)]
pub struct ScriptWindows(Arc<Mutex<Sessions>>);

impl ScriptWindows {
    pub fn register_panel(&self, id: String, program: Arc<crate::PanelProgram>) {
        self.0.lock().unwrap().programs.insert(id, program);
    }

    /// Compile installed panel files on the application's warm-up thread.
    pub fn prewarm_panels(&self) {
        let programs: Vec<_> = self.0.lock().unwrap().programs.values().cloned().collect();
        for program in programs {
            program.prepare();
        }
    }

    /// The windows there are, and what scripts wait for from the application.
    pub fn windows(&self) -> Vec<ScriptWindow> {
        let sessions = self.0.lock().unwrap();
        let all = sessions.pending.values().map(|w| &w.window);
        all.filter(|w| w.tree["type"] != BACKGROUND)
            .cloned()
            .collect()
    }

    /// The panel was closed. Its script ends; with tasks that are to come
    /// (`app.scheduleTask`) it goes on without a panel, as in AE: these are
    /// the `script.run`s that tell it.
    pub fn close_panel(&self, panel: &str, tasks: &crate::ScriptSessions) -> Vec<Value> {
        let mut sessions = self.0.lock().unwrap();
        let is_its =
            |w: &ScriptWindow| w.panel.as_deref() == Some(panel) && w.tree["type"] != BACKGROUND;
        let mut told = Vec::new();
        let ended: Vec<_> = sessions
            .pending
            .extract_if(.., |id, Waiting { window, .. }| {
                if !is_its(window) {
                    return false;
                }
                let stays = window.tree["type"] == "panel" && tasks.has_tasks(*id);
                if stays {
                    let event = json!({"close": true});
                    told.push(json!({"window": id, "event": event, "by_user": true}));
                }
                !stays
            })
            .collect();
        // (What ends with them takes other locks.)
        drop(sessions);
        drop(ended);
        told
    }

    /// Whether the run is at work or waits for an answer: in a modal dialog, or
    /// for the application (a save, a render). No task runs then, as in AE.
    /// `None`: it has ended.
    fn is_busy(&self, id: u64) -> Option<bool> {
        let sessions = self.0.lock().unwrap();
        let kind = sessions.pending.get(&id)?.window.tree["type"].as_str();
        Some(matches!(kind, Some("application" | "dialog" | RUNNING)))
    }

    /// Stops what the script does: at its next step. A window it has stays.
    pub fn stop(&self, id: u64) {
        if let Some(w) = self.0.lock().unwrap().pending.get(&id) {
            w.worker.stop.store(true, Ordering::Relaxed);
        }
    }

    /// The `script.run`s of what the user did with windows whose scripts were
    /// at work, now that these are not.
    pub fn postponed(&self) -> Vec<Value> {
        let mut told = Vec::new();
        for (id, w) in &mut self.0.lock().unwrap().pending {
            if !matches!(
                w.window.tree["type"].as_str(),
                Some("application" | RUNNING)
            ) {
                let name = &w.window.script;
                told.extend(w.later.drain(..).map(
                    |event| json!({"window": id, "event": event, "name": name, "by_user": true}),
                ));
            }
        }
        told
    }

    pub fn dismiss(&self, id: u64) {
        self.0.lock().unwrap().pending.remove(&id);
    }

    /// `attended`: there is an application window for its windows and questions.
    pub(crate) fn start(
        &self,
        state: &mut RunState<'_, '_, '_>,
        source: String,
        panel: Option<String>,
        attended: bool,
    ) -> Reply {
        let (id, source) = {
            let mut s = self.0.lock().unwrap();
            if s.pending.len() - s.waiting_for_tasks() >= MOST {
                return Err("close a script window before opening another".into());
            }
            s.next += 1;
            let source = match &panel {
                Some(id) => crate::panel_program::InteractiveSource::Panel(
                    s.programs.get(id).ok_or("unknown ScriptUI panel")?.clone(),
                ),
                None => crate::panel_program::InteractiveSource::Text(source, state.file.clone()),
            };
            (s.next, source)
        };
        let (requests, receive) = mpsc::sync_channel(0);
        let (send, events) = mpsc::sync_channel(1);
        let limit = state.limit();
        let stop = Arc::<AtomicBool>::default();
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("bae-jsx".into())
            .spawn(move || {
                let result = crate::engine::interactive_file(
                    source,
                    Endpoint {
                        requests: requests.clone(),
                        events,
                        stop: stopped,
                        attended,
                    },
                    limit,
                );
                let _ = requests.send(Request::Done(result));
            })
            .map_err(|e| e.to_string())?;
        let window = ScriptWindow {
            id,
            panel,
            tree: Arc::default(),
            behind: None,
            images: Arc::default(),
            script: state.report.name.as_str().into(),
            since: Instant::now(),
        };
        let worker = Worker {
            events: send,
            requests: receive,
            scope: state.scope.clone(),
            stop,
        };
        self.segment(
            state,
            Waiting {
                worker,
                window,
                undo: RunUndo::new(),
                limit,
                unfinished: None,
                later: Vec::new(),
            },
        )
    }

    pub(crate) fn resume(&self, state: &mut RunState<'_, '_, '_>, id: u64, event: Value) -> Reply {
        let goes_on = event.get(RUNNING).is_some();
        if event.get("task").is_some() {
            match self.is_busy(id) {
                // (Closed just now: its tasks went with it.)
                None => return Ok(Value::Null),
                Some(true) => {
                    if let Some(sessions) = state.sessions {
                        sessions.postpone(id, event, state.file.as_deref());
                    }
                    return Ok(Value::Null);
                }
                Some(false) => {}
            }
        }
        let mut script = {
            let mut sessions = self.0.lock().unwrap();
            let Some(w) = sessions.pending.get_mut(&id) else {
                return match goes_on {
                    // (It has ended, or its panel was closed.)
                    true => Ok(Value::Null),
                    false => Err("script window is closed".into()),
                };
            };
            let running = w.window.is_running();
            if goes_on && !running {
                return Ok(Value::Null);
            }
            // A second event of the same moment (a field that loses the focus
            // to the button clicked).
            let control = event.get("kind").is_some() || event.get("close").is_some();
            if control && (running || w.window.tree["type"] == "application") {
                w.later.push(event);
                return Ok(Value::Null);
            }
            sessions.pending.remove(&id).expect("found")
        };
        if goes_on {
            return self.segment(state, script);
        }
        // A script waiting in a modal dialog (`confirm`, `prompt` too) or for
        // the application (save, render, a file picker) goes on with the same
        // run: the same undo step. An event of a palette or a panel is a new
        // action, unless an undo group the script began is still open.
        let kind = script.window.tree["type"].as_str();
        if !matches!(kind, Some("dialog" | "application")) && script.undo.state.depth == 0 {
            script.undo = RunUndo::new();
        }
        if kind != Some("application") {
            script.window.behind = Some(script.window.tree.clone());
            script.limit = state.limit();
        }
        let event = Event {
            value: event,
            limit: script.limit,
        };
        let sent = script.worker.events.send(event);
        sent.map_err(|_| "script has ended")?;
        self.segment(state, script)
    }

    /// Serves the script until it waits or ends. One without a time limit lets
    /// the window draw now and then.
    fn segment(&self, state: &mut RunState<'_, '_, '_>, mut script: Waiting) -> Reply {
        state.scope = script.worker.scope.clone();
        state.window = Some(script.window.id);
        state.tx.join_undo_group(script.undo.group);
        state.undo = script.undo.state;
        let start = Instant::now();
        let (mut part, mut quiet) = (ALONE, ALONE);
        match script.unfinished.take() {
            Some(before) => {
                part = (4 * before.at.elapsed()).clamp(PARTS[0], PARTS[1]);
                quiet = QUIET;
                state.report = before.report;
                state.output_bytes = before.output_bytes;
                // The host code's caches start over.
                state.resume(before.versions);
            }
            None => script.window.since = start,
        }
        loop {
            let told = match script.limit {
                Some(limit) => {
                    let left = (limit + Duration::from_secs(1)).saturating_sub(start.elapsed());
                    let told = script.worker.requests.recv_timeout(left);
                    Some(told.map_err(|_| "script stopped before completing the event")?)
                }
                None if start.elapsed() >= part => None,
                None => {
                    let left = part.saturating_sub(start.elapsed()).min(quiet);
                    match script.worker.requests.recv_timeout(left) {
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        told => Some(told.map_err(|_| "script has ended")?),
                    }
                }
            };
            let Some(request) = told else {
                let name = state.report.name.clone();
                script.unfinished = Some(Unfinished {
                    report: std::mem::take(&mut state.report),
                    output_bytes: state.output_bytes,
                    versions: state.versions(),
                    at: Instant::now(),
                });
                state.report.name = name;
                script.window.tree = Arc::new(json!({"type": RUNNING}));
                script.undo.state = state.undo;
                self.wait(script);
                return Ok(Value::Null);
            };
            match request {
                Request::Done(Err(error)) if error == STOPPED => return Ok(Value::Null),
                Request::Done(result) => return result,
                Request::Host(method, args, reply) => {
                    let result = host::call(state, &method, &args);
                    reply
                        .send((result, state.versions()))
                        .map_err(|_| "script has ended")?;
                }
                Request::Display(mut tree) => {
                    let error = tree
                        .as_object_mut()
                        .and_then(|t| t.remove("error"))
                        .and_then(|e| e.as_str().map(str::to_owned));
                    if tree["type"] == BACKGROUND
                        && self.0.lock().unwrap().waiting_for_tasks() >= MOST
                    {
                        let told = error.map_or_else(String::new, |e| format!("{e}\n"));
                        return Err(format!("{told}{TOO_MANY_TASKS}"));
                    }
                    let window = &mut script.window;
                    if let Some(Value::Object(new)) =
                        tree.as_object_mut().and_then(|t| t.remove("images"))
                        && !new.is_empty()
                    {
                        let all = Arc::make_mut(&mut window.images);
                        for (n, source) in new {
                            if let Ok(n) = n.parse() {
                                all.insert(n, source);
                            }
                        }
                    }
                    if tree["type"] != "application" {
                        window.behind = None;
                    }
                    window.tree = Arc::new(tree);
                    window.since = Instant::now();
                    script.undo.state = state.undo;
                    self.wait(script);
                    return error.map_or(Ok(json!(null)), Err);
                }
            }
        }
    }

    fn wait(&self, script: Waiting) {
        let id = script.window.id;
        self.0.lock().unwrap().pending.insert(id, script);
    }
}
