//! The Streamable HTTP endpoint the desktop app serves, its `--attach` relay, and
//! agents that act as the user (their steps on the user's undo stack).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

use bae_agent::http::{self, Endpoint};
use bae_agent::{
    BaeMcpServer, FrameRenderer, FrameRequest, Host, HostError, Job, McpOptions, Permission,
    RenderError, RgbaImage, Selection, UserSide, Workspace,
};
use bae_agent::{Content, ToolResult};
use bae_model::{AuthorId, PrimPath, Project, Stage, Time};
use parking_lot::Mutex;
use serde_json::{Value as Json, json};

/// One raw HTTP exchange: (status, headers, body).
/// A tool result's text content, joined by newlines.
fn text(r: &ToolResult) -> String {
    let parts: Vec<&str> = r
        .content
        .iter()
        .filter_map(|c| match c {
            Content::Text(t) => Some(t.as_str()),
            Content::Image { .. } => None,
        })
        .collect();
    parts.join("\n")
}

fn exchange(port: u16, request: &str) -> (u16, String, String) {
    try_exchange(port, request).unwrap()
}

fn try_exchange(port: u16, request: &str) -> std::io::Result<(u16, String, String)> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.write_all(request.as_bytes())?;
    let mut r = BufReader::new(s);
    let mut head = String::new();
    loop {
        let mut line = String::new();
        r.read_line(&mut line)?;
        if line.trim().is_empty() {
            break;
        }
        head.push_str(&line);
    }
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    let len: usize = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok((status, head, String::from_utf8(body).unwrap()))
}

fn post(port: u16, token: &str, host: &str, extra: &str, body: &Json) -> (u16, String, String) {
    try_post(port, token, host, extra, body).unwrap()
}

fn try_post(
    port: u16,
    token: &str,
    host: &str,
    extra: &str,
    body: &Json,
) -> std::io::Result<(u16, String, String)> {
    let body = body.to_string();
    try_exchange(
        port,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn initialize() -> Json {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "claude-code", "version": "1"}}})
}

#[test]
fn endpoint_sessions_auth_and_relay() {
    let workspace = Workspace::new(Project::new()).shared();
    let token = http::new_token();
    let ws = workspace.clone();
    let endpoint = Endpoint::start(0, token.clone(), move || {
        BaeMcpServer::new(ws.clone(), McpOptions::default())
    })
    .unwrap();
    let port = endpoint.port();
    let host = format!("127.0.0.1:{port}");

    // Token, Host and Origin are checked before anything else.
    assert_eq!(post(port, "wrong", &host, "", &initialize()).0, 401);
    assert_eq!(
        post(
            port,
            &token,
            &format!("evil.example:{port}"),
            "",
            &initialize()
        )
        .0,
        403
    );
    assert_eq!(
        post(
            port,
            &token,
            &host,
            "Origin: http://evil.example\r\n",
            &initialize()
        )
        .0,
        403
    );
    // A call outside a session.
    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    assert_eq!(post(port, &token, &host, "", &list).0, 400);
    assert_eq!(
        post(port, &token, &host, "Mcp-Session-Id: nope\r\n", &list).0,
        404
    );

    // initialize opens a session; its id comes back in Mcp-Session-Id.
    let (status, head, body) = post(port, &token, &host, "", &initialize());
    assert_eq!(status, 200);
    let id = head
        .lines()
        .find_map(|l| l.strip_prefix("Mcp-Session-Id: "))
        .expect("session id")
        .trim()
        .to_owned();
    let init: Json = serde_json::from_str(&body).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "bae");
    let session = format!("Mcp-Session-Id: {id}\r\n");
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert_eq!(post(port, &token, &host, &session, &note).0, 202);
    let call = json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
        "name": "prim_create", "arguments": {"path": "/c", "prim_type": "Comp"}}});
    let (status, _, body) = post(port, &token, &host, &session, &call);
    assert_eq!(status, 200);
    let reply: Json = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert!(
        workspace
            .lock()
            .project
            .stage
            .has_prim(&PrimPath::new("/c").unwrap())
    );
    let clients = endpoint.clients();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].agent, "claude-code");
    // GET (event streams) is not offered; DELETE ends the session.
    let get = exchange(
        port,
        &format!(
            "GET /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(get.0, 405);
    let delete = exchange(
        port,
        &format!(
            "DELETE /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n{session}Connection: close\r\n\r\n"
        ),
    );
    assert_eq!(delete.0, 204);
    assert!(endpoint.clients().is_empty());

    // The stdio relay (`bae mcp --attach`) keeps one session for its lines.
    let input = [
        initialize().to_string(),
        note.to_string(),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "prim_create", "arguments": {"path": "/d", "prim_type": "Comp"}}})
        .to_string(),
    ]
    .join("\n");
    let mut out = Vec::new();
    http::relay(port, &token, input.as_bytes(), &mut out).unwrap();
    let replies: Vec<Json> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(replies[1]["result"]["isError"], false, "{replies:?}");
    assert!(
        workspace
            .lock()
            .project
            .stage
            .has_prim(&PrimPath::new("/d").unwrap())
    );
    // With a wrong token the relay answers the request with the endpoint's error.
    let mut out = Vec::new();
    http::relay(port, "wrong", initialize().to_string().as_bytes(), &mut out).unwrap();
    let reply: Json = serde_json::from_slice(out.trim_ascii_end()).unwrap();
    assert!(reply["error"]["message"].as_str().unwrap().contains("401"));
    endpoint.stop();
}

/// A host like the desktop app's: the workspace plus the user's side.
struct AppHost {
    workspace: Mutex<Workspace>,
    user: AuthorId,
    labels: Arc<Mutex<Vec<String>>>,
    selection: Selection,
}

impl Host for AppHost {
    fn run(&self, job: Job) -> Result<(), HostError> {
        let mut ws = self.workspace.lock();
        let labels = self.labels.clone();
        let label_next = move |l: &str| labels.lock().push(l.to_owned());
        let selection = || self.selection.clone();
        let mut view = ws.view();
        view.user = Some(UserSide {
            author: &self.user,
            label_next: &label_next,
            selection: &selection,
            line: bae_sync::Line::Main,
            branches: None,
            read_only: false,
        });
        job(&mut view);
        Ok(())
    }
}

#[test]
fn agents_act_as_the_user_in_the_app() {
    let user = AuthorId::new("user:me").unwrap();
    let labels = Arc::new(Mutex::new(Vec::new()));
    let title = PrimPath::new("/comps/main/layers/title").unwrap();
    let host = Arc::new(AppHost {
        workspace: Mutex::new(Workspace::new(Project::new())),
        user: user.clone(),
        labels: labels.clone(),
        selection: Selection {
            comp: Some(PrimPath::new("/comps/main").unwrap()),
            time: Some(Time::from_seconds(0.5)),
            layers: vec![title.clone()],
            properties: vec![(title.clone(), "transform:opacity".into())],
            ..Selection::default()
        },
    });
    let options = McpOptions {
        agent_name: Some("claude-code".into()),
        permission: Permission::AnyLayer,
        autosave: false,
        as_user: true,
        ..McpOptions::default()
    };
    let server = BaeMcpServer::with_host(host.clone(), options);
    // The instructions and the project summary say there is no proposal layer.
    assert!(server.instructions().contains("In the BAE app"));
    let r = server.call("stage_describe", json!({}));
    assert!(text(&r).contains("you edit as the user"), "{}", text(&r));
    let r = server.call("prim_create", json!({"path": "/c", "prim_type": "Comp"}));
    assert!(!r.is_error, "{}", text(&r));
    {
        let ws = host.workspace.lock();
        let stage = &ws.project.stage;
        // In the user's root layer, on the user's undo stack, named for the agent.
        assert_eq!(stage.layer_stack().len(), 1, "no proposal layer");
        assert_eq!(stage.undo_label(&user), Some("claude-code: Create Prim"));
    }
    assert_eq!(*labels.lock(), ["claude-code: Create Prim"]);
    // The agent undoes its own step, not the user's.
    let r = server.call("history_undo", json!({}));
    assert!(!r.is_error, "{}", text(&r));
    assert!(
        !host
            .workspace
            .lock()
            .project
            .stage
            .has_prim(&PrimPath::new("/c").unwrap())
    );
    {
        let mut ws = host.workspace.lock();
        let ws = &mut *ws;
        ws.registry
            .execute(
                &mut ws.project.stage,
                &user,
                "prim.create",
                json!({"path": "/mine", "prim_type": "Comp"}),
            )
            .unwrap();
    }
    let r = server.call("history_undo", json!({}));
    assert!(r.is_error, "the user's own step");
    assert!(
        host.workspace
            .lock()
            .project
            .stage
            .has_prim(&PrimPath::new("/mine").unwrap())
    );
}

#[test]
fn connections_are_capped() {
    let workspace = Workspace::new(Project::new()).shared();
    let token = http::new_token();
    let endpoint = Endpoint::start(0, token.clone(), move || {
        BaeMcpServer::new(workspace.clone(), McpOptions::default())
    })
    .unwrap();
    let port = endpoint.port();
    let host = format!("127.0.0.1:{port}");
    // Connections that send nothing hold their slots (until FIRST_REQUEST).
    let idle: Vec<TcpStream> = (0..http::MAX_CONNECTIONS)
        .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
        .collect();
    // Refused: 503, or (should a system still reset the connection) an error.
    match try_post(port, &token, &host, "", &initialize()) {
        Ok((status, ..)) => assert_eq!(status, 503),
        Err(e) => assert!(
            matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ),
            "{e}"
        ),
    }
    drop(idle);
    let served = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        try_post(port, &token, &host, "", &initialize()).is_ok_and(|r| r.0 == 200)
    });
    assert!(served, "slots are given back");
    endpoint.stop();
}

/// Draws only when the workspace is not locked: off-thread renders happen
/// after the host job, not inside it.
struct OutsideTheHost(Arc<Mutex<Workspace>>);

impl FrameRenderer for OutsideTheHost {
    fn render(&self, _stage: &Stage, req: &FrameRequest) -> Result<RgbaImage, RenderError> {
        if self.0.try_lock().is_none() {
            return Err(RenderError::Failed("rendered inside the host job".into()));
        }
        Ok(RgbaImage::new(req.width, req.height, [10, 20, 30, 255]))
    }

    fn off_thread(&self) -> bool {
        true
    }
}

#[test]
fn frames_are_drawn_after_the_host_job() {
    let workspace = Workspace::new(Project::new()).shared();
    let server = BaeMcpServer::new(workspace.clone(), McpOptions::default())
        .with_renderer(Arc::new(OutsideTheHost(workspace.clone())));
    let r = server.call("prim_create", json!({"path": "/c", "prim_type": "Comp"}));
    assert!(!r.is_error, "{}", text(&r));
    let r = server.call("render_frame", json!({"comp": "/c", "frame": 0}));
    assert!(!r.is_error, "{}", text(&r));
    let r = server.call(
        "render_contact_sheet",
        json!({"comp": "/c", "frames": [0, 1]}),
    );
    assert!(!r.is_error, "{}", text(&r));
}

#[test]
fn the_app_tells_the_selection_and_evaluated_values() {
    let user = AuthorId::new("user:me").unwrap();
    let title = PrimPath::new("/comps/main/layers/title").unwrap();
    let host = Arc::new(AppHost {
        workspace: Mutex::new(Workspace::new(Project::new())),
        user,
        labels: Arc::default(),
        selection: Selection {
            comp: Some(PrimPath::new("/comps/main").unwrap()),
            time: Some(Time::from_seconds(0.5)),
            layers: vec![title.clone()],
            properties: vec![(title.clone(), "transform:opacity".into())],
            ..Selection::default()
        },
    });
    let options = McpOptions {
        agent_name: Some("claude-code".into()),
        permission: Permission::AnyLayer,
        autosave: false,
        as_user: true,
        ..McpOptions::default()
    };
    let server = BaeMcpServer::with_host(host.clone(), options);
    let t = title.as_str();
    let r = server.call(
        "command_batch",
        json!({"label": "fade", "commands": [
            {"command": "prim.create", "params": {"path": "/comps", "prim_type": "Folder"}},
            {"command": "prim.create", "params": {"path": "/comps/main", "prim_type": "Comp"}},
            {"command": "prim.create", "params": {"path": "/comps/main/layers", "prim_type": "Folder"}},
            {"command": "prim.create", "params": {"path": t, "prim_type": "Layer"}},
            {"command": "key.set", "params": {"path": t, "attr": "transform:opacity",
                "time": {"frame": 0}, "keyframe": {"value": {"type": "float", "value": 0.0}}}},
            {"command": "key.set", "params": {"path": t, "attr": "transform:opacity",
                "time": {"frame": 10}, "keyframe": {"value": {"type": "float", "value": 100.0}}}},
        ]}),
    );
    assert!(!r.is_error, "{}", text(&r));

    let r = server.call("selection_get", json!({}));
    assert!(!r.is_error, "{}", text(&r));
    let sel: Json = serde_json::from_str(&text(&r)).unwrap();
    assert_eq!(sel["comp"], "/comps/main");
    assert_eq!(sel["layers"][0], t);
    assert_eq!(sel["properties"][0]["attr"], "transform:opacity");
    assert!(sel["frame"].as_i64().is_some(), "{sel}");

    let r = server.call(
        "attribute_evaluate",
        json!({"prim": t, "attr": "transform:opacity", "frames": [0, 5, 10, 20]}),
    );
    assert!(!r.is_error, "{}", text(&r));
    let out: Json = serde_json::from_str(&text(&r)).unwrap();
    let v: Vec<f64> = out["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["value"]["value"].as_f64().unwrap())
        .collect();
    assert_eq!((v[0], v[2], v[3]), (0.0, 100.0, 100.0), "{out}");
    assert!(v[1] > 0.0 && v[1] < 100.0, "{out}");
    let r = server.call(
        "attribute_evaluate",
        json!({"prim": "/nope", "attr": "opacity"}),
    );
    assert!(r.is_error);
    // Without the app there is no selection tool.
    let plain = BaeMcpServer::new(
        Workspace::new(Project::new()).shared(),
        McpOptions::default(),
    );
    assert!(plain.call("selection_get", json!({})).is_error);
}

#[test]
fn attribute_evaluate_reports_only_the_requested_expression_error() {
    let server = BaeMcpServer::new(
        Workspace::new(Project::new()).shared(),
        McpOptions {
            permission: Permission::AnyLayer,
            autosave: false,
            ..McpOptions::default()
        },
    );
    let call = |tool: &str, params| -> Json {
        let r = server.call(tool, params);
        assert!(!r.is_error, "{}", text(&r));
        serde_json::from_str(&text(&r)).unwrap()
    };
    let title = "/c/layers/title";
    let other = "/c/layers/other";
    let doc = bae_model::TextDocument::new("Original", "Arial", 24.0);
    call(
        "command_batch",
        json!({"label":"expressions", "commands":[
            {"command":"prim.create","params":{"path":"/c","prim_type":"Comp"}},
            {"command":"prim.create","params":{"path":"/c/layers","prim_type":"Folder"}},
            {"command":"prim.create","params":{"path":title,"prim_type":"Layer"}},
            {"command":"prim.create","params":{"path":other,"prim_type":"Layer"}},
            {"command":"attr.set","params":{"path":other,"attr":"name","value":{"type":"string","value":"other"}}},
            {"command":"attr.set","params":{"path":title,"attr":"kind","value":{"type":"enum","value":"text"}}},
            {"command":"attr.set","params":{"path":title,"attr":"text:source","value":{"type":"text_document","value":doc}}},
            {"command":"attr.set_expression","params":{"path":title,"attr":"text:source","source":"thisComp.layer('Missing').name"}},
            {"command":"attr.set_expression","params":{"path":other,"attr":"transform:rotation","source":"unknownVariable"}},
            {"command":"attr.set_expression","params":{"path":title,"attr":"transform:rotation","source":"var x = thisComp.layer('other').transform.rotation;\ntime == 0 ? thisComp.layer('Missing').index : x + 7"}}
        ]}),
    );
    let single = call(
        "attribute_evaluate",
        json!({"prim":title,"attr":"text:source","frame":0}),
    );
    let multi = call(
        "attribute_evaluate",
        json!({"prim":title,"attr":"transform:rotation","frames":[0,1,0]}),
    );
    let entry = &single["values"][0];
    assert_eq!(entry["value"]["value"]["text"], "Original");
    let error = &entry["expression_error"];
    assert_eq!(error["prim"], title, "{single} {multi}");
    assert_eq!(error["attr"], "text:source");
    assert!(
        error["message"].as_str().unwrap().contains("Missing"),
        "{single}"
    );
    let samples = &multi["values"];
    assert_eq!(samples[0], samples[2]);
    assert_eq!(samples[0]["value"]["value"], 0.0);
    let error = &samples[0]["expression_error"];
    assert_eq!(error["prim"], title, "{multi}");
    assert_eq!(error["attr"], "transform:rotation");
    assert_eq!(error["line"], 2, "{multi}");
    assert!(
        error["message"].as_str().unwrap().contains("Missing"),
        "{multi}"
    );
    assert_eq!(
        samples[1],
        json!({"frame":1,"value":{"type":"float","value":7.0}})
    );
    let raw = call("prim_get", json!({"path":title})).to_string();
    assert!(raw.contains("Missing") && !raw.contains("expression_error"));
}
