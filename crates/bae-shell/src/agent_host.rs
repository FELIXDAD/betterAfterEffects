//! Agents in the running app (workstream 17): the MCP endpoint they connect to
//! and the mailbox that runs their tool calls on the UI thread.
//!
//! The endpoint (Streamable HTTP, `bae_agent::http`) listens on 127.0.0.1 only,
//! with a token made at every launch. Both go in `mcp-endpoint.json` in the state
//! folder, readable by the current user only, where `bae mcp --attach` finds them.
//! Preferences can turn it off (`agent.mcp_endpoint`, on by default).
//!
//! Every tool call becomes a job for the UI thread. It runs between frames on the
//! open document as the user would (one undo step on the user's stack, labelled
//! "<agent>: <command>"), so panels show the change on the next frame.

use std::collections::VecDeque;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use bae_agent::http::{self, Endpoint};
use bae_agent::{
    AuditLog, BaeMcpServer, FrameRenderer, Host, HostError, InstructionsLang, Job, McpOptions,
    Permission,
};
use serde::{Deserialize, Serialize};

/// File in the state folder that says where the endpoint is.
pub const ENDPOINT_FILE: &str = "mcp-endpoint.json";

/// The contents of [`ENDPOINT_FILE`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndpointFile {
    pub url: String,
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

/// Tool calls waiting for the UI thread (a [`Host`] for `bae-agent`).
#[derive(Default)]
pub struct Mailbox {
    /// `None` once the app is closing: calls fail instead of waiting.
    jobs: Mutex<Option<VecDeque<Job>>>,
    /// Wakes the event loop (posts a user event).
    wake: Mutex<Option<Wake>>,
}

impl Host for Mailbox {
    fn run(&self, job: Job) -> Result<(), HostError> {
        {
            let mut jobs = lock(&self.jobs);
            let Some(jobs) = jobs.as_mut() else {
                return Err(HostError("BAE is closing".into()));
            };
            jobs.push_back(job);
        }
        if let Some(wake) = lock(&self.wake).clone() {
            wake();
        }
        Ok(())
    }
}

impl Mailbox {
    fn new() -> Self {
        Mailbox {
            jobs: Mutex::new(Some(VecDeque::new())),
            wake: Mutex::new(None),
        }
    }

    /// The calls posted so far, oldest first.
    pub fn take(&self) -> Vec<Job> {
        lock(&self.jobs)
            .as_mut()
            .map(|jobs| jobs.drain(..).collect())
            .unwrap_or_default()
    }
}

/// The endpoint and its mailbox (one per app, a resource shared with the Agent
/// panel's feed).
pub struct AgentService {
    audit: Arc<AuditLog>,
    mailbox: Arc<Mailbox>,
    /// Draws `render_frame` images (the compositor; a placeholder without one).
    renderer: Mutex<Option<Arc<dyn FrameRenderer>>>,
    /// Tracks motion (`track_start`).
    analyses: Mutex<Option<Arc<dyn bae_agent::Analyses>>>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    endpoint: Option<Endpoint>,
    file: Option<PathBuf>,
    /// Why it is not running although it should.
    error: Option<String>,
    enabled: bool,
}

/// An effect as scripts find it. One of a plug-in that is still to be read is not
/// waited for: this is asked on the UI thread.
fn effect(name: &str) -> Option<Arc<bae_model::EffectDef>> {
    bae_script::find_effect(&bae_effects::registries::global()?.defs, name)
}

impl AgentService {
    pub fn new(audit: Arc<AuditLog>) -> Self {
        AgentService {
            audit,
            mailbox: Arc::new(Mailbox::new()),
            renderer: Mutex::new(None),
            analyses: Mutex::new(None),
            state: Mutex::new(State::default()),
        }
    }

    /// How a posted call wakes the UI thread.
    pub fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.mailbox.wake) = Some(Arc::new(wake));
    }

    /// What draws frames for agents connecting from now on.
    pub fn set_renderer(&self, renderer: Arc<dyn FrameRenderer>) {
        *lock(&self.renderer) = Some(renderer);
    }

    /// What tracks motion for agents connecting from now on.
    pub fn set_analyses(&self, analyses: Arc<dyn bae_agent::Analyses>) {
        *lock(&self.analyses) = Some(analyses);
    }

    pub fn mailbox(&self) -> &Arc<Mailbox> {
        &self.mailbox
    }

    /// Start or stop the endpoint (Preferences: Allow Agents to Connect). The
    /// endpoint file goes in `state_dir`; without one the endpoint still runs.
    pub fn apply(&self, enabled: bool, state_dir: Option<&Path>) {
        let mut state = lock(&self.state);
        if enabled == state.enabled {
            return;
        }
        state.enabled = enabled;
        if !enabled {
            stop(&mut state);
            return;
        }
        let mailbox = self.mailbox.clone();
        let audit = self.audit.clone();
        let renderer = lock(&self.renderer).clone();
        let analyses = lock(&self.analyses).clone();
        let started = Endpoint::start(0, http::new_token(), move || {
            let mut server = BaeMcpServer::with_host(mailbox.clone(), app_options())
                .with_audit_log(audit.clone())
                .with_footage_reader(Arc::new(bae_ui_motion::import::read_footage));
            if let Some(analyses) = &analyses {
                server = server.with_analyses(analyses.clone());
            }
            let server = server.with_effects(bae_agent::EffectLookup::new(effect));
            match &renderer {
                Some(renderer) => server.with_renderer(renderer.clone()),
                None => server,
            }
        });
        match started {
            Ok(endpoint) => {
                tracing::info!("MCP endpoint on {}", endpoint.url());
                if let Some(dir) = state_dir {
                    let path = dir.join(ENDPOINT_FILE);
                    let info = EndpointFile {
                        url: endpoint.url(),
                        port: endpoint.port(),
                        token: endpoint.token().to_owned(),
                        pid: std::process::id(),
                    };
                    match write_private(&path, &info) {
                        Ok(()) => state.file = Some(path),
                        Err(error) => {
                            tracing::warn!("{} not written: {error}", path.display());
                        }
                    }
                }
                state.endpoint = Some(endpoint);
                state.error = None;
            }
            Err(error) => {
                tracing::warn!("MCP endpoint did not start: {error}");
                state.error = Some(error.to_string());
            }
        }
    }

    /// The app is closing: stop the endpoint, remove its file and fail the calls
    /// that wait.
    pub fn shutdown(&self) {
        stop(&mut lock(&self.state));
        lock(&self.mailbox.jobs).take();
    }

    /// What the Agent panel shows.
    pub fn status(&self) -> bae_ui::agent::EndpointStatus {
        let state = lock(&self.state);
        let mut clients: Vec<String> = state
            .endpoint
            .iter()
            .flat_map(Endpoint::clients)
            .map(|c| c.agent)
            .collect();
        clients.dedup();
        bae_ui::agent::EndpointStatus {
            port: state.endpoint.as_ref().map(Endpoint::port),
            clients,
            error: state.error.clone(),
        }
    }
}

fn stop(state: &mut State) {
    if let Some(endpoint) = state.endpoint.take() {
        endpoint.stop();
    }
    if let Some(file) = state.file.take() {
        let _ = std::fs::remove_file(file);
    }
    state.error = None;
}

/// Has the calls run on `ws` wait for the saves their scripts ask for, which
/// the app does after them.
pub fn await_saves(ws: &mut bae_agent::WorkspaceMut<'_>, app: &bae_app::App) {
    let desktop = app.resource::<bae_ui_motion::script_services::Desktop>();
    if let (Some(user), Some(desktop)) = (&mut ws.user, desktop.cloned()) {
        user.saves = Some(Box::new(move || desktop.await_saves()));
    }
}

/// Agents in the app act as the user: anything in the project, on the user's
/// undo stack; the user saves.
pub(crate) fn app_options() -> McpOptions {
    McpOptions {
        permission: Permission::AnyLayer,
        autosave: false,
        as_user: true,
        lang: match bae_ui::i18n::lang() {
            bae_ui::Lang::Zh => InstructionsLang::Zh,
            bae_ui::Lang::En => InstructionsLang::En,
        },
        ..McpOptions::default()
    }
}

/// Write `info` to a new file only the current user can read (mode 0600; on
/// Windows a protected DACL that grants only the user's SID).
pub(crate) fn write_private(path: &Path, info: &EndpointFile) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut file = create_private(path)?;
    file.write_all(&serde_json::to_vec_pretty(info)?)?;
    bae_model::durable::sync_file(&file)
}

/// A new, empty file only the current user can read.
pub(crate) fn create_private(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    #[cfg(windows)]
    windows_acl::current_user_only(path)?;
    Ok(file)
}

/// Read the endpoint file of a running BAE.
pub fn read_endpoint_file(state_dir: &Path) -> io::Result<EndpointFile> {
    let bytes = std::fs::read(state_dir.join(ENDPOINT_FILE))?;
    bae_model::read_json(&bytes).map_err(io::Error::other)
}

#[cfg(windows)]
mod windows_acl {
    use std::io;
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::{HSTRING, PWSTR};

    /// Replace the file's DACL with one entry: full access for the user this
    /// process runs as (inherited entries removed).
    pub fn current_user_only(path: &Path) -> io::Result<()> {
        let sid = current_user_sid()?;
        let sddl = HSTRING::from(format!("D:P(A;;FA;;;{sid})"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the out pointer is valid; the descriptor is freed below.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &sddl,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        // SAFETY: `descriptor` is the valid self-relative descriptor made above.
        let set = unsafe {
            SetFileSecurityW(
                &HSTRING::from(path),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                descriptor,
            )
        };
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        set.ok()?;
        Ok(())
    }

    fn current_user_sid() -> io::Result<String> {
        let mut token = HANDLE::default();
        // SAFETY: plain Win32 calls with valid out pointers; the buffer is sized
        // by the first GetTokenInformation call and 8-byte aligned.
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
            let read = GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                len,
                &mut len,
            );
            let _ = CloseHandle(token);
            read?;
            let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut text)?;
            let sid = text.to_string().map_err(io::Error::other);
            let _ = LocalFree(Some(HLOCAL(text.0.cast())));
            sid
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, Outcome};
    use bae_ui::Invocation;
    use bae_ui::history::HistoryLog;
    use serde_json::{Value as Json, json};

    /// An agent's call over the endpoint (the `bae mcp --attach` relay) runs on
    /// the open document between "frames": one step on the user's undo stack,
    /// in History, undone by Edit > Undo.
    #[test]
    fn agent_calls_edit_the_document_as_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let service = AgentService::new(Arc::new(AuditLog::new()));
        service.apply(true, Some(dir.path()));
        let info = read_endpoint_file(dir.path()).unwrap();
        let log = Arc::new(HistoryLog::new());
        let mut doc = Document::new(Some(log.clone()));
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "claude-code", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "prim_create", "arguments": {"path": "/title", "prim_type": "Comp"}}}),
        ]
        .map(|m| m.to_string())
        .join("\n");
        let relay = std::thread::spawn(move || {
            let mut out = Vec::new();
            http::relay(info.port, &info.token, input.as_bytes(), &mut out).unwrap();
            out
        });
        // The UI thread's part (`Shell::run_agent_calls`).
        let mut labels = Vec::new();
        while !relay.is_finished() {
            let jobs = service.mailbox().take();
            let ((), written) = doc.with_agent_workspace(&bae_agent::Selection::default, |ws| {
                jobs.into_iter().for_each(|j| j(ws))
            });
            labels.extend(written);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let out = String::from_utf8(relay.join().unwrap()).unwrap();
        let replies: Vec<Json> = out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies[1]["result"]["isError"], false, "{out}");
        let title = bae_model::PrimPath::new("/title").unwrap();
        assert!(doc.stage().has_prim(&title));
        assert_eq!(labels, ["claude-code: Create Prim"]);
        assert_eq!(
            doc.undo_state().0.as_deref(),
            Some("claude-code: Create Prim")
        );
        assert_eq!(
            log.entries().last().unwrap().label,
            "claude-code: Create Prim"
        );
        assert!(matches!(
            doc.run(&Invocation::new(bae_ui::action::ids::UNDO)),
            Outcome::Changed
        ));
        assert!(!doc.stage().has_prim(&title));
        service.shutdown();
    }

    /// An agent's call moves its pointer to what it changed: over the layer
    /// in the viewer, at the layer's position, in its color, saying what it
    /// does; the user's own edits move no agent pointer.
    #[test]
    fn an_agent_call_puts_its_pointer_over_what_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let service = AgentService::new(Arc::new(AuditLog::new()));
        service.apply(true, Some(dir.path()));
        let mut doc = Document::new(None);
        let comp = "/C";
        let layer = "/C/L";
        for (path, ty) in [(comp, "Comp"), (layer, "Layer")] {
            call(
                &service,
                dir.path(),
                &mut doc,
                "prim_create",
                json!({"path": path, "prim_type": ty}),
            );
        }
        let _ = doc.take_agent_touch();
        call(
            &service,
            dir.path(),
            &mut doc,
            "attr_set",
            json!({"path": layer, "attr": "transform:position",
                "value": {"type": "vec3", "value": [100.0, 60.0, 0.0]}}),
        );
        let touch = doc.take_agent_touch().expect("the agent's change");
        assert_eq!(touch.agent.as_str(), "agent:claude-code");
        assert_eq!(touch.path.as_str(), layer);
        assert_eq!(touch.attr.as_deref(), Some("transform:position"));
        let pointers = crate::collab::agent_pointer(
            &crate::testing::crafts(),
            doc.stage(),
            &touch,
            bae_model::Time::ZERO,
            Some("claude-code: Set Value"),
        );
        assert_eq!(pointers.len(), 2, "{pointers:?}");
        // And on the property's row (the Timeline, Properties, Effect
        // Controls).
        assert_eq!(
            pointers[1].at,
            bae_ui::pointers::PointerAt::Property {
                path: layer.parse().unwrap(),
                attr: "transform:position".into()
            }
        );
        assert_ne!(pointers[0].id, pointers[1].id);
        let pointer = pointers[0].clone();
        assert_eq!(pointer.name, "claude-code");
        assert_eq!(pointer.kind, bae_ui::pointers::PointerKind::Agent);
        assert_eq!(
            pointer.at,
            bae_ui::pointers::PointerAt::Viewer {
                comp: comp.parse().unwrap(),
                pos: [100.0, 60.0]
            }
        );
        let doing = pointer.doing.unwrap();
        assert!(doing.starts_with("Set Value · "), "{doing}");
        assert!(doing.contains("Position"), "{doing}");
        // The user's own edit: no agent pointer.
        let inv = Invocation::with_params(
            "attr.set",
            json!({"path": layer, "attr": "transform:opacity",
                "value": {"type": "float", "value": 70.0}}),
        );
        assert!(matches!(doc.run(&inv), Outcome::Changed));
        assert_eq!(doc.take_agent_touch(), None);
        service.shutdown();
    }

    /// One tool call over the endpoint, the document running the jobs (as
    /// `Shell::run_agent_calls`); the call's result.
    fn call(
        service: &AgentService,
        dir: &std::path::Path,
        doc: &mut Document,
        name: &str,
        args: Json,
    ) -> Json {
        let reply = reply(service, dir, doc, name, args);
        assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
        reply["result"]["structuredContent"].clone()
    }

    /// [`call`]'s whole JSON-RPC reply, an error too.
    fn reply(
        service: &AgentService,
        dir: &std::path::Path,
        doc: &mut Document,
        name: &str,
        args: Json,
    ) -> Json {
        let info = read_endpoint_file(dir).unwrap();
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "claude-code", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": name, "arguments": args}}),
        ]
        .map(|m| m.to_string())
        .join("\n");
        let relay = std::thread::spawn(move || {
            let mut out = Vec::new();
            http::relay(info.port, &info.token, input.as_bytes(), &mut out).unwrap();
            out
        });
        while !relay.is_finished() {
            let jobs = service.mailbox().take();
            doc.with_agent_workspace(&bae_agent::Selection::default, |ws| {
                jobs.into_iter().for_each(|j| j(ws))
            });
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let out = String::from_utf8(relay.join().unwrap()).unwrap();
        serde_json::from_str(out.lines().last().unwrap()).unwrap()
    }

    /// #737 E: an agent working in the app of a member who may only read the
    /// shared project cannot change it either: no edit, undo or named
    /// version (it could never reach the others).
    #[test]
    fn agents_cannot_change_a_read_only_shared_project() {
        let data = tempfile::tempdir().unwrap();
        let mut config = bae_hub::HubConfig::new(data.path());
        config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        // Alice made the project; anyone else may only read it.
        config.tokens = vec![bae_hub::TokenConfig {
            name: "alice".into(),
            token: "alice-token-0123456789".into(),
            access: bae_hub::Access::Write,
            projects: None,
        }];
        config.anonymous = bae_hub::Anonymous::Read;
        let hub = bae_hub::start(config).unwrap();
        let address = hub.local_addr().to_string();
        let online = |doc: &Document, access: bae_sync::Access| {
            doc.sharing()
                .and_then(|s| s.connection())
                .is_some_and(|c| c.is_online() && c.status().access == access)
        };
        let mut alice = Document::new(None);
        alice.share_hub(
            &address,
            "film",
            Some("alice-token-0123456789".into()),
            bae_sync::ClientId::new("alice").unwrap(),
            Arc::new(|| {}),
        );
        let mut doc = Document::new(None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !online(&alice, bae_sync::Access::Write) {
            assert!(std::time::Instant::now() < deadline, "alice not online");
            alice.pump_sync();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        doc.share_hub(
            &address,
            "film",
            None,
            bae_sync::ClientId::new("bob").unwrap(),
            Arc::new(|| {}),
        );
        while !online(&doc, bae_sync::Access::Read) {
            assert!(std::time::Instant::now() < deadline, "not online");
            doc.pump_sync();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let dir = tempfile::tempdir().unwrap();
        let service = AgentService::new(Arc::new(AuditLog::new()));
        service.apply(true, Some(dir.path()));
        for (tool, args) in [
            (
                "prim_create",
                json!({"path": "/title", "prim_type": "Comp"}),
            ),
            ("history_checkpoint", json!({"name": "Agent cut"})),
        ] {
            let reply = reply(&service, dir.path(), &mut doc, tool, args);
            assert_eq!(reply["result"]["isError"], true, "{tool}: {reply}");
        }
        let title = bae_model::PrimPath::new("/title").unwrap();
        assert!(!doc.stage().has_prim(&title));
        assert!(
            doc.versions()
                .lock()
                .history
                .checkpoints(&bae_sync::Line::Main)
                .is_empty()
        );
        assert!(!doc.is_dirty());
        service.shutdown();
        doc.stop_sharing();
        alice.stop_sharing();
    }

    /// An agent makes a branch, edits on it, switches back and merges it:
    /// the user's view follows, and Edit > Undo takes the merge back.
    #[test]
    fn agents_make_switch_and_merge_branches() {
        let dir = tempfile::tempdir().unwrap();
        let service = AgentService::new(Arc::new(AuditLog::new()));
        service.apply(true, Some(dir.path()));
        let mut doc = Document::new(None);
        let made = call(
            &service,
            dir.path(),
            &mut doc,
            "branch_create",
            json!({"name": "Client A"}),
        );
        let id = made["branch"].as_str().unwrap().to_owned();
        assert_eq!(
            doc.line(),
            bae_sync::Line::Branch(bae_sync::BranchId::parse(&id).unwrap())
        );
        call(
            &service,
            dir.path(),
            &mut doc,
            "prim_create",
            json!({"path": "/title", "prim_type": "Comp"}),
        );
        let list = call(&service, dir.path(), &mut doc, "branch_list", json!({}));
        assert_eq!(list["editing"], id.as_str());
        assert_eq!(list["lines"][1]["name"], "Client A");

        call(
            &service,
            dir.path(),
            &mut doc,
            "branch_switch",
            json!({"line": ""}),
        );
        let title = bae_model::PrimPath::new("/title").unwrap();
        assert!(!doc.stage().has_prim(&title));
        let merged = call(
            &service,
            dir.path(),
            &mut doc,
            "branch_merge",
            json!({"source": id}),
        );
        assert_eq!(merged["merged"], true, "{merged}");
        assert_eq!(merged["editing"], "");
        assert!(doc.stage().has_prim(&title));
        assert!(matches!(
            doc.run(&Invocation::new(bae_ui::action::ids::UNDO)),
            Outcome::Changed
        ));
        assert!(!doc.stage().has_prim(&title));
        service.shutdown();
    }

    #[test]
    fn endpoint_file_is_private_and_removed_on_stop() {
        let dir = tempfile::tempdir().unwrap();
        let service = AgentService::new(Arc::new(AuditLog::new()));
        service.apply(true, Some(dir.path()));
        let status = service.status();
        let port = status.port.expect("running");
        let info = read_endpoint_file(dir.path()).unwrap();
        assert_eq!(info.port, port);
        assert_eq!(info.url, format!("http://127.0.0.1:{port}/mcp"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(ENDPOINT_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        service.apply(false, Some(dir.path()));
        assert!(service.status().port.is_none());
        assert!(!dir.path().join(ENDPOINT_FILE).exists());
        // Calls after shutdown fail at once.
        service.shutdown();
        assert!(service.mailbox().run(Box::new(|_| {})).is_err());
    }
}
