#[path = "support/mcp.rs"]
mod mcp;

use etchline::engine::Engine;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "etchline-agent-workflow-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn project(&self) -> PathBuf {
        self.0.join("board.etch")
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn get(url: &str, path: &str) -> Vec<u8> {
    let address = url.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    response
}

fn json_body(response: &[u8]) -> Value {
    let marker = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    serde_json::from_slice(&response[marker + 4..]).unwrap()
}

#[test]
fn dry_run_commit_compare_and_local_viewer_follow_revision_history() {
    let work = Workspace::new();
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/placement-controls.json")).unwrap();
    let engine = Engine::new(work.project(), None);
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();

    let before = fs::read(work.project()).unwrap();
    let thickness_edit = json!({"op":"set_board_thickness","thickness_mm":2.0});
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"dry_run":true,"edits":[thickness_edit]}),
        )
        .unwrap();
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["revision"], 1);
    assert_eq!(fs::read(work.project()).unwrap(), before);

    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":2.0}]}),
        )
        .unwrap();
    let comparison = engine
        .call(
            "inspect",
            json!({"view":"compare","against":1,"revision":2,"copper_diff":"top"}),
        )
        .unwrap();
    assert!(comparison["copper_diff_svg"].as_str().is_some());

    let mut session = mcp::Session::spawn(BIN, &work.project(), &work.0.join("artifacts"), None);
    let started = session.tool("viewer", json!({"action":"start","port":0})).0;
    let url = started["url"].as_str().unwrap();
    let history = get(url, "/history.json");
    assert!(history.starts_with(b"HTTP/1.1 200 OK"));
    assert_eq!(json_body(&history)["head"], 2);
    let diff = get(url, "/diff.svg?from=1&to=2&kind=copper&layer=top");
    assert!(diff.starts_with(b"HTTP/1.1 200 OK"));

    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{"op":"set_board_thickness","thickness_mm":2.4}]}),
        )
        .unwrap();
    assert_eq!(json_body(&get(url, "/history.json"))["head"], 3);
    assert_eq!(
        session.tool("viewer", json!({"action":"stop"})).0["stopped"],
        true
    );
    session.close();
}
