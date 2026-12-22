//! A `history.loro` that cannot be read when `bae mcp` opens the project (NAS
//! hiccup, permissions, damaged file) must not be saved over: the agent's
//! saves leave it as it is and say so, and once it can be read again
//! everything in it is back and saved with the new versions.

use std::fs;
use std::path::Path;

use bae_agent::{BaeMcpServer, McpOptions, Workspace, load_named_versions};
use bae_model::Project;
use bae_sync::{History, Line};
use serde_json::{Value as Json, json};

/// A `bae mcp` server on the project at `path`, past the handshake.
fn server(path: &Path) -> BaeMcpServer {
    let workspace = Workspace::new(Project::open(path).unwrap()).shared();
    let server = BaeMcpServer::new(workspace, McpOptions::default());
    call_raw(
        &server,
        json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "claude-code", "version": "2.0.0"}
        }}),
    );
    server
        .handle_line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
    server
}

fn call_raw(server: &BaeMcpServer, msg: Json) -> Json {
    serde_json::from_str(&server.handle_line(&msg.to_string()).unwrap()).unwrap()
}

/// A tool's structured reply.
fn call(server: &BaeMcpServer, tool: &str, args: Json) -> Json {
    let reply = call_raw(
        server,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
               "params": {"name": tool, "arguments": args}}),
    );
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    reply["result"]["structuredContent"].clone()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = History::load(dir)
        .unwrap()
        .checkpoints(&Line::Main)
        .into_iter()
        .map(|c| c.name)
        .collect();
    names.sort();
    names
}

#[test]
fn an_unreadable_history_is_not_saved_over_and_comes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    Project::new().save_as_folder(&dir).unwrap();
    let file = dir.join("history.loro");

    // A named version, saved as usual.
    let first = server(&dir);
    call(
        &first,
        "prim_create",
        json!({"path": "/comp", "prim_type": "Comp"}),
    );
    let made = call(&first, "history_checkpoint", json!({"name": "v1"}));
    assert_eq!(made["saved"], true, "{made}");
    drop(first);
    let good = fs::read(&file).unwrap();
    assert_eq!(names(&dir), ["v1"]);

    // The file cannot be read when the project is opened.
    let garbage = b"not a loro document".to_vec();
    fs::write(&file, &garbage).unwrap();
    let project = Project::open(&dir).unwrap();
    assert!(load_named_versions(&project).is_err());
    let agent = server(&dir);

    // Editing saves the project; the file is not touched.
    let edited = call(
        &agent,
        "prim_create",
        json!({"path": "/comp/title", "prim_type": "Layer"}),
    );
    assert_eq!(edited["saved"], true, "{edited}");
    assert_eq!(fs::read(&file).unwrap(), garbage);

    // Listing and saving a named version say why; the file stays as it is.
    let listed = call(&agent, "history_list", json!({}));
    assert!(
        listed["history_error"]
            .as_str()
            .is_some_and(|e| e.contains("cannot be read")),
        "{listed}"
    );
    let made = call(&agent, "history_checkpoint", json!({"name": "v2"}));
    let saved = made["saved"].as_str().unwrap_or_default();
    assert!(saved.starts_with("not saved:"), "{made}");
    assert_eq!(fs::read(&file).unwrap(), garbage);

    // Readable again: v1 is listed, and the next save keeps v1 and v2.
    fs::write(&file, &good).unwrap();
    let listed = call(&agent, "history_list", json!({}));
    assert!(listed.get("history_error").is_none(), "{listed}");
    let listed: Vec<&str> = listed["checkpoints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        listed.contains(&"v1") && listed.contains(&"v2"),
        "{listed:?}"
    );
    let made = call(&agent, "history_checkpoint", json!({"name": "v3"}));
    assert_eq!(made["saved"], true, "{made}");
    assert_eq!(names(&dir), ["v1", "v2", "v3"]);
}

/// No file is an empty history, not an error.
#[test]
fn a_missing_history_is_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    Project::new().save_as_folder(&dir).unwrap();
    let project = Project::open(&dir).unwrap();
    let history = load_named_versions(&project).unwrap();
    assert!(history.checkpoints(&Line::Main).is_empty());
    let agent = server(&dir);
    let listed = call(&agent, "history_list", json!({}));
    assert!(listed.get("history_error").is_none(), "{listed}");
    let made = call(&agent, "history_checkpoint", json!({"name": "v1"}));
    assert_eq!(made["saved"], true, "{made}");
    assert_eq!(names(&dir), ["v1"]);
}
