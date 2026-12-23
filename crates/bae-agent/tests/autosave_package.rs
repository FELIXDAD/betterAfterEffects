//! `bae mcp --project <file>.baez` saves the project after every edit
//! (`McpOptions::autosave`, on by default): the footage and fonts the package
//! embeds must still be in it afterwards, byte for byte.

use std::fs;

use bae_agent::{BaeMcpServer, McpOptions, Workspace};
use bae_model::{BaezAsset, PrimPath, Project, extract_baez};
use serde_json::{Value as Json, json};

fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

#[test]
fn autosave_keeps_the_files_a_package_embeds() {
    let dir = tempfile::tempdir().unwrap();
    let footage = noise(1 << 20, 3);
    let font = noise(20_000, 5);
    fs::write(dir.path().join("clip.mov"), &footage).unwrap();
    fs::write(dir.path().join("Font.otf"), &font).unwrap();
    let baez = dir.path().join("Handoff.baez");
    Project::new()
        .write_baez(
            &baez,
            &[
                BaezAsset {
                    name: "assets/footage/clip.mov".into(),
                    source: dir.path().join("clip.mov"),
                },
                BaezAsset {
                    name: "fonts/Font.otf".into(),
                    source: dir.path().join("Font.otf"),
                },
            ],
        )
        .unwrap();

    // What `bae mcp --project Handoff.baez` serves (stdio lines).
    let workspace = Workspace::new(Project::open(&baez).unwrap()).shared();
    let server = BaeMcpServer::new(workspace, McpOptions::default());
    let rpc = |msg: Json| -> Option<Json> {
        server
            .handle_line(&msg.to_string())
            .map(|reply| serde_json::from_str(&reply).unwrap())
    };
    rpc(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "claude-code", "version": "2.0.0"}
        }}),
    )
    .unwrap();
    rpc(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    for (id, path) in [(2, "/comp"), (3, "/comp/title")] {
        let prim_type = if path == "/comp" { "Comp" } else { "Layer" };
        let reply = rpc(
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {
                "name": "prim_create", "arguments": {"path": path, "prim_type": prim_type}
            }}),
        )
        .unwrap();
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        assert_eq!(
            reply["result"]["structuredContent"]["saved"], true,
            "{reply}"
        );
    }

    // The edits are in the package, and so are its files.
    let reopened = Project::open(&baez).unwrap();
    assert!(
        reopened
            .stage
            .has_prim(&PrimPath::new("/comp/title").unwrap())
    );
    let out = dir.path().join("Unpacked.bae");
    extract_baez(&baez, &out).unwrap();
    assert_eq!(
        fs::read(out.join("assets").join("footage").join("clip.mov")).unwrap(),
        footage
    );
    assert_eq!(fs::read(out.join("fonts").join("Font.otf")).unwrap(), font);
}
