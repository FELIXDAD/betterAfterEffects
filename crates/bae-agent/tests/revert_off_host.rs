//! Rollbacks over MCP (`history_revert`, `version_revert`): the version they
//! go back to is made on another thread before the call runs on the host,
//! so the host (the app's UI thread) replays no history (#1248).

use bae_agent::{BaeMcpServer, McpOptions, Permission, ToolResult, Workspace};
use bae_model::{PrimPath, Project};
use serde_json::{Value as Json, json};

fn text(r: &ToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| match c {
            bae_agent::Content::Text(t) => Some(t.as_str()),
            bae_agent::Content::Image { .. } => None,
        })
        .collect()
}

fn ok_json(r: &ToolResult) -> Json {
    assert!(!r.is_error, "{}", text(r));
    serde_json::from_str(&text(r)).unwrap_or(Json::Null)
}

#[test]
fn rollbacks_replay_nothing_on_the_host_thread() {
    // This host runs every job right here, on the test's thread.
    let workspace = Workspace::new(Project::new()).shared();
    let options = McpOptions {
        agent_name: Some("tester".into()),
        permission: Permission::AnyLayer,
        autosave: false,
        as_user: true,
        ..McpOptions::default()
    };
    let server = BaeMcpServer::new(workspace.clone(), options);
    for (path, ty) in [("/comps", "Folder"), ("/comps/main", "Comp")] {
        ok_json(&server.call("prim_create", json!({"path": path, "prim_type": ty})));
    }
    ok_json(&server.call(
        "prim_create",
        json!({"path": "/comps/main/a", "prim_type": "Layer"}),
    ));
    ok_json(&server.call(
        "prim_create",
        json!({"path": "/comps/main/b", "prim_type": "Layer"}),
    ));
    let cp = ok_json(&server.call("history_checkpoint", json!({"name": "v1", "note": ""})));
    let id = cp["checkpoint"]["id"].as_str().unwrap().to_owned();
    let version = cp["checkpoint"]["version"].clone();
    ok_json(&server.call("prim_delete", json!({"path": "/comps/main/a"})));
    ok_json(&server.call("prim_delete", json!({"path": "/comps/main/b"})));
    let has = |path: &str| {
        workspace
            .lock()
            .project
            .stage
            .has_prim(&PrimPath::new(path).unwrap())
    };

    let before = bae_sync::history::replays_on_this_thread();
    ok_json(&server.call(
        "history_revert",
        json!({"checkpoint": id, "prim": "/comps/main/a"}),
    ));
    assert!(has("/comps/main/a") && !has("/comps/main/b"));
    ok_json(&server.call(
        "version_revert",
        json!({"version": version, "prim": "/comps/main/b"}),
    ));
    assert!(has("/comps/main/b"));
    assert_eq!(
        bae_sync::history::replays_on_this_thread(),
        before,
        "replayed on the host's thread"
    );
}
