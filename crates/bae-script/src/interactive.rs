//! A suspended JSX file owns its QuickJS thread, never a stage transaction.
//! Each user event resumes it against the transaction of that event.
use crate::host::{self, RunState, UndoRun};
use bae_model::UndoGroup;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

type Reply = Result<Value, String>;

pub(crate) enum Request {
    Host(String, Value, mpsc::SyncSender<(Reply, u32)>),
    Display(Value),
    Done(Reply),
}

pub(crate) struct Endpoint {
    pub requests: mpsc::SyncSender<Request>,
    pub events: mpsc::Receiver<Value>,
}

struct Worker {
    events: mpsc::SyncSender<Value>,
    requests: mpsc::Receiver<Request>,
    scope: Arc<crate::RunScope>,
}

/// The type of the tree of a script that has no window (any more), whose engine
/// stays for its tasks (`app.scheduleTask`).
const BACKGROUND: &str = "background";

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
        all.filter(|(_, w, _)| w.tree["type"] == BACKGROUND).count()
    }
}

#[derive(Default)]
struct Sessions {
    next: u64,
    programs: BTreeMap<String, Arc<crate::PanelProgram>>,
    pending: BTreeMap<u64, (Worker, ScriptWindow, RunUndo)>,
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
        let all = sessions.pending.values().map(|(_, window, _)| window);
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
            .extract_if(.., |id, (_, window, _)| {
                if !is_its(window) {
                    return false;
                }
                let stays = window.tree["type"] == "panel" && tasks.has_tasks(*id);
                if stays {
                    told.push(json!({"window": id, "event": {"close": true}}));
                }
                !stays
            })
            .collect();
        // (What ends with them takes other locks.)
        drop(sessions);
        drop(ended);
        told
    }

    /// Whether the run waits for an answer: in a modal dialog, or for the
    /// application (a save, a render). No task runs then, as in AE. `None`: it
    /// has ended.
    fn is_busy(&self, id: u64) -> Option<bool> {
        let sessions = self.0.lock().unwrap();
        let (_, window, _) = sessions.pending.get(&id)?;
        let kind = window.tree["type"].as_str();
        Some(matches!(kind, Some("application" | "dialog")))
    }

    pub fn dismiss(&self, id: u64) {
        self.0.lock().unwrap().pending.remove(&id);
    }

    pub(crate) fn start(
        &self,
        state: &mut RunState<'_, '_, '_>,
        source: String,
        panel: Option<String>,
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
        let limit = state.env.time_limit.unwrap_or(crate::TIME_LIMIT);
        std::thread::Builder::new()
            .name("bae-jsx".into())
            .spawn(move || {
                let result = crate::engine::interactive_file(
                    source,
                    Endpoint {
                        requests: requests.clone(),
                        events,
                    },
                    limit,
                );
                let _ = requests.send(Request::Done(result));
            })
            .map_err(|e| e.to_string())?;
        self.segment(
            state,
            Worker {
                events: send,
                requests: receive,
                scope: state.scope.clone(),
            },
            (id, panel, None),
            limit,
            RunUndo::new(),
            Arc::default(),
        )
    }

    pub(crate) fn resume(&self, state: &mut RunState<'_, '_, '_>, id: u64, event: Value) -> Reply {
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
        let Some((worker, window, undo)) = self.0.lock().unwrap().pending.remove(&id) else {
            return Err("script window is closed".into());
        };
        // A script waiting in a modal dialog (`confirm`, `prompt` too) or for
        // the application (save, render, a file picker) goes on with the same
        // run: the same undo step. An event of a palette or a panel is a new
        // action, unless an undo group the script began is still open.
        let waiting = matches!(window.tree["type"].as_str(), Some("dialog" | "application"));
        let undo = if waiting || undo.state.depth > 0 {
            undo
        } else {
            RunUndo::new()
        };
        let behind = match window.tree["type"] == "application" {
            true => window.behind,
            false => Some(window.tree),
        };
        worker.events.send(event).map_err(|_| "script has ended")?;
        self.segment(
            state,
            worker,
            (id, window.panel, behind),
            state.env.time_limit.unwrap_or(crate::TIME_LIMIT),
            undo,
            window.images,
        )
    }

    fn segment(
        &self,
        state: &mut RunState<'_, '_, '_>,
        worker: Worker,
        (id, panel, behind): (u64, Option<String>, Option<Arc<Value>>),
        limit: Duration,
        undo: RunUndo,
        images: Arc<BTreeMap<u64, Value>>,
    ) -> Reply {
        state.scope = worker.scope.clone();
        state.window = Some(id);
        state.tx.join_undo_group(undo.group);
        state.undo = undo.state;
        let start = Instant::now();
        loop {
            let request = worker
                .requests
                .recv_timeout((limit + Duration::from_secs(1)).saturating_sub(start.elapsed()))
                .map_err(|_| "script stopped before completing the event")?;
            match request {
                Request::Done(result) => return result,
                Request::Host(method, args, reply) => {
                    let result = host::call(state, &method, &args);
                    reply
                        .send((result, state.generation))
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
                    let images = match tree.as_object_mut().and_then(|t| t.remove("images")) {
                        Some(Value::Object(new)) if !new.is_empty() => {
                            let mut all = (*images).clone();
                            for (n, source) in new {
                                if let Ok(n) = n.parse() {
                                    all.insert(n, source);
                                }
                            }
                            Arc::new(all)
                        }
                        _ => images,
                    };
                    let window = ScriptWindow {
                        id,
                        panel,
                        behind: behind.filter(|_| tree["type"] == "application"),
                        tree: Arc::new(tree),
                        images,
                    };
                    self.0.lock().unwrap().pending.insert(
                        id,
                        (
                            worker,
                            window,
                            RunUndo {
                                group: undo.group,
                                state: state.undo,
                            },
                        ),
                    );
                    return error.map_or(Ok(json!(null)), Err);
                }
            }
        }
    }
}
