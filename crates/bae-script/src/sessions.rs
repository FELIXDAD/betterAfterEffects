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

struct Task {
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
            .retain(|t| t.params["session"] != name);
    }

    pub(crate) fn schedule(
        &self,
        args: &Value,
        session: &str,
        file: Option<&str>,
    ) -> Result<Value, String> {
        let delay = Duration::from_millis(args["delay"].as_u64().ok_or("invalid delay")?);
        let when = Instant::now().checked_add(delay).ok_or("invalid delay")?;
        let mut tasks = self.tasks.lock().unwrap();
        tasks.next += 1;
        let id = tasks.next;
        tasks.pending.push(Task {
            id, when,
            repeat: (args["repeat"] == true).then_some(delay.max(Duration::from_millis(1))),
            params: serde_json::json!({"name":"app.scheduleTask","source":args["source"],"session":session,"file":file}),
        });
        Ok(id.into())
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
        let next = tasks
            .pending
            .iter()
            .map(|task| task.when.saturating_duration_since(now))
            .min();
        (due, next)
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
