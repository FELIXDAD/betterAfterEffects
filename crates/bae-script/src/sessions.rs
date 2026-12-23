//! Persistent script sessions (CEP panels' `evalScript`): each run of
//! `script.run` with a `session` name executes in a context that stays, so
//! the functions and globals one run defines are there for the next. An
//! extension's host script is simply the first run of its session.
//!
//! As in After Effects, scripts share the engine they name: callers pass
//! `"main"` unless the host script asks for its own (`#targetengine`, see
//! [`target_engine`]). Every run is still one command, one undo step.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::host::{self, RunState};
use crate::interactive::Request;

type Reply = Result<Value, String>;

const ENDED: &str = "the script session has ended";

struct Session {
    code: mpsc::SyncSender<String>,
    requests: mpsc::Receiver<Request>,
    scope: Arc<crate::RunScope>,
}

/// The open sessions, by name (an app resource).
#[derive(Clone, Default)]
pub struct ScriptSessions {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    tasks: Arc<Mutex<Tasks>>,
}

#[derive(Default)]
struct Tasks {
    next: u64,
    pending: Vec<Task>,
}

impl Tasks {
    fn next(&self, now: Instant) -> Option<Duration> {
        let waits = |task: &Task| task.when.saturating_duration_since(now);
        self.pending.iter().map(waits).min()
    }
}

/// The engine a task is run in: the one it was scheduled in, where the
/// functions are that it calls.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TaskPlace {
    /// The engine scripts run in by default.
    Main,
    Session(String),
    /// An interactive run, with its windows.
    Window(u64),
}

struct Task {
    place: TaskPlace,
    id: u64,
    when: Instant,
    repeat: Option<Duration>,
    params: Value,
}

impl ScriptSessions {
    /// Ends session `name`: its globals go.
    pub fn close(&self, name: &str) {
        self.sessions.lock().unwrap().remove(name);
        self.tasks
            .lock()
            .unwrap()
            .pending
            .retain(|t| !matches!(&t.place, TaskPlace::Session(s) if s == name));
    }

    pub(crate) fn schedule(
        &self,
        args: &Value,
        place: TaskPlace,
        file: Option<&str>,
        scope: &crate::RunScope,
    ) -> Result<Value, String> {
        let delay = Duration::from_millis(args["delay"].as_u64().ok_or("invalid delay")?);
        let when = Instant::now().checked_add(delay).ok_or("invalid delay")?;
        let source = &args["source"];
        let mut params = serde_json::json!({"name": "app.scheduleTask", "file": file});
        match &place {
            TaskPlace::Main => params["source"] = source.clone(),
            TaskPlace::Session(name) => {
                params["source"] = source.clone();
                params["session"] = name.as_str().into();
            }
            TaskPlace::Window(id) => {
                params["window"] = (*id).into();
                // Its engine goes with it.
                let (tasks, id) = (Arc::downgrade(&self.tasks), *id);
                scope.on_end(move || {
                    if let Some(tasks) = tasks.upgrade() {
                        let mut tasks = tasks.lock().unwrap();
                        tasks.pending.retain(|t| t.place != TaskPlace::Window(id));
                    }
                });
            }
        }
        let mut tasks = self.tasks.lock().unwrap();
        tasks.next += 1;
        let id = tasks.next;
        let repeats = args["repeat"] == true;
        if matches!(place, TaskPlace::Window(_)) {
            params["event"] = serde_json::json!({"task": source, "id": id, "repeats": repeats});
        }
        tasks.pending.push(Task {
            place,
            id,
            when,
            repeat: repeats.then_some(delay.max(Duration::from_millis(1))),
            params,
        });
        Ok(id.into())
    }

    /// The interactive run `window` was busy when its task `event` was due: it
    /// is due again soon. (One that repeats is, anyway.)
    pub(crate) fn postpone(&self, window: u64, event: Value, file: Option<&str>) {
        const SOON: Duration = Duration::from_millis(50);
        let Some(id) = event["id"].as_u64().filter(|_| event["repeats"] != true) else {
            return;
        };
        self.tasks.lock().unwrap().pending.push(Task {
            place: TaskPlace::Window(window),
            id,
            when: Instant::now() + SOON,
            repeat: None,
            params: serde_json::json!({
                "name": "app.scheduleTask", "file": file, "window": window, "event": event,
            }),
        });
    }

    /// Whether tasks of the interactive run `id` are still to come.
    pub(crate) fn has_tasks(&self, id: u64) -> bool {
        let tasks = self.tasks.lock().unwrap();
        let place = TaskPlace::Window(id);
        tasks.pending.iter().any(|t| t.place == place)
    }

    pub(crate) fn cancel(&self, id: u64) {
        self.tasks.lock().unwrap().pending.retain(|t| t.id != id);
    }

    /// Poll on the application thread. Each due task becomes an ordinary
    /// script.run command; missed intervals never build up while the UI is busy.
    pub fn due_tasks(&self, now: Instant) -> (Vec<Value>, Option<Duration>) {
        let mut tasks = self.tasks.lock().unwrap();
        let mut due = Vec::new();
        tasks.pending.retain_mut(|task| {
            if task.when <= now {
                due.push(task.params.clone());
                let Some(interval) = task.repeat else {
                    return false;
                };
                task.when = now + interval;
            }
            true
        });
        let next = tasks.next(now);
        (due, next)
    }

    /// How long until the next task is due, if there is one.
    pub fn next_task(&self, now: Instant) -> Option<Duration> {
        self.tasks.lock().unwrap().next(now)
    }

    pub(crate) fn run(
        &self,
        state: &mut RunState<'_, '_, '_>,
        name: &str,
        source: String,
    ) -> Reply {
        let limit = state.env.time_limit.unwrap_or(crate::TIME_LIMIT);
        let taken = self.sessions.lock().unwrap().remove(name);
        let session = match taken {
            Some(session) => session,
            None => Session::start(limit)?,
        };
        if session.code.send(source).is_err() {
            return Err(ENDED.into());
        }
        let result = session.serve(state, limit);
        if result.as_ref().err().is_none_or(|e| e != ENDED) {
            self.sessions
                .lock()
                .unwrap()
                .insert(name.to_owned(), session);
        }
        result
    }
}

impl Session {
    fn start(limit: Duration) -> Result<Self, String> {
        // Buffered: the engine's first host calls (loading the prelude) come
        // before it takes the source, while this thread already serves them.
        let (code, receive) = mpsc::sync_channel(1);
        let (send, requests) = mpsc::sync_channel(0);
        std::thread::Builder::new()
            .name("bae-jsx-session".into())
            .spawn(move || crate::engine::session(receive, send, limit))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            code,
            requests,
            scope: Arc::default(),
        })
    }

    /// Serves the run's host calls against this command's transaction until
    /// the run ends.
    fn serve(&self, state: &mut RunState<'_, '_, '_>, limit: Duration) -> Reply {
        state.scope = self.scope.clone();
        let start = Instant::now();
        loop {
            let request = self
                .requests
                .recv_timeout((limit + Duration::from_secs(1)).saturating_sub(start.elapsed()))
                .map_err(|_| ENDED)?;
            match request {
                Request::Done(result) => return result,
                Request::Host(method, args, reply) => {
                    let result = host::call(state, &method, &args);
                    reply.send((result, state.generation)).map_err(|_| ENDED)?;
                }
                // Sessions have no ScriptUI windows (the engine refuses them).
                Request::Display(_) => {}
            }
        }
    }
}

/// The engine a script asks for with `#targetengine "name"`, if any.
pub fn target_engine(source: &str) -> Option<String> {
    source.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("#targetengine")?;
        let name = rest.trim().trim_end_matches(';').trim();
        let name = name
            .strip_prefix('"')
            .and_then(|n| n.strip_suffix('"'))
            .or_else(|| name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')))
            .unwrap_or(name);
        (!name.is_empty()).then(|| name.to_owned())
    })
}
