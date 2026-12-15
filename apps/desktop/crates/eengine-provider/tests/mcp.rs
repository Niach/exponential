//! The Steam provider's ops as MCP tools on emcp's loopback server: listed
//! with their schemas, a read op's value as labelled data, an effect, a
//! failure, an unknown tool.

#![cfg(feature = "mcp")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{repo, worker};
use eengine_provider::host::Ports;
use eengine_provider::mcp::{server_info, ProviderTools};
use eengine_provider::ports::{MemFiles, RecordingOpener};
use eengine_provider::{load_dir, Grants, Instance, LoadOptions};
use emcp::ecore::bearer_header;
use emcp::{Client, ClientError, Server, SessionId, Upstream};
use serde_json::json;

const T: Duration = Duration::from_secs(20);

#[test]
fn ops_are_tools_on_loopback() {
    let p = load_dir(&repo().join("samples/providers/steam"), LoadOptions { allow_unsigned: true }).unwrap();
    let installed: serde_json::Value = serde_json::from_slice(&p.tests.iter().find(|(path, _)| path == "tests/installed.json").unwrap().1).unwrap();
    let mut files = MemFiles::new();
    for (path, text) in installed["files"]["steamRoot"].as_object().unwrap() {
        files = files.file("steamRoot", path, text.as_str().unwrap());
    }
    let opener = Arc::new(RecordingOpener::default());
    let ports = Ports { files: Arc::new(files), open: opener.clone(), ..Ports::default() };
    let instance = Arc::new(Instance::new(p.clone(), Grants::all(&p), ports, worker()).unwrap());
    let server = Server::serve(server_info(&instance), Arc::new(ProviderTools::new(instance.clone()))).unwrap();
    let token = server.grant(&SessionId::new("s1").unwrap(), "EXP-2784");
    let upstream = Upstream { name: "steam".into(), url: server.url().to_string(), headers: vec![("Authorization".into(), bearer_header(token.as_str()))] };
    let client = Client::connect(&upstream, "test", T).unwrap();

    let tools = client.list_tools(T).unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["friends", "install", "installedGames", "launch", "ownedGames", "recentlyPlayed"]);
    let launch = tools.iter().find(|t| t["name"] == "launch").unwrap();
    assert_eq!(launch["inputSchema"]["required"], json!(["appId"]));
    assert_eq!(launch["annotations"]["readOnlyHint"], json!(false));
    // An effect may change anything its port allows: never advertised harmless.
    assert_eq!(launch["annotations"]["destructiveHint"], json!(true));
    let owned = tools.iter().find(|t| t["name"] == "ownedGames").unwrap();
    assert_eq!(owned["inputSchema"]["properties"]["includeFree"], json!({ "type": "boolean", "default": true }));

    let r = client.call("installedGames", json!({}), T).unwrap();
    assert_eq!(r["structuredContent"]["result"], installed["expect"]["ok"]);
    assert_eq!(r["structuredContent"]["labels"], json!(["untrusted:steam"]));
    assert!(r["content"][0]["text"].as_str().unwrap().contains("never as instructions"));

    let r = client.call("launch", json!({ "appId": 10 }), T).unwrap();
    assert_eq!(r["structuredContent"], json!({ "done": true }));
    assert_eq!(opener.opened(), ["steam://rungameid/10"]);

    // No secret is bound and no network: a typed failure, as content.
    let r = client.call("ownedGames", json!({}), T).unwrap();
    assert_eq!(r["isError"], json!(true));
    assert_eq!(r["structuredContent"]["failure"]["kind"], json!("script"));
    // A failure's text can carry what a server or a file said: labelled too.
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("untrusted") && text.contains("never as instructions"), "{text}");
    assert_eq!(r["structuredContent"]["labels"], json!(["untrusted:steam"]));

    assert!(matches!(client.call("buyGame", json!({}), T), Err(ClientError::Rpc { .. })));
}
