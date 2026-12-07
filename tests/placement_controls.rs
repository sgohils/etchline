#[path = "controls/comparison.rs"]
mod comparison;
#[path = "controls/fabrication.rs"]
mod fabrication;
#[path = "controls/locks.rs"]
mod locks;
#[path = "support/mcp.rs"]
mod mcp;
#[path = "controls/placement.rs"]
mod placement;
#[path = "controls/ratsnest.rs"]
mod ratsnest;
#[path = "support/report.rs"]
mod report;
#[path = "controls/sensor.rs"]
mod sensor;

use etchline::project::Project;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Demo {
    root: PathBuf,
    keep: bool,
}

impl Demo {
    fn new(name: &str, retained: Option<PathBuf>) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let keep = retained.is_some();
        let root = retained.unwrap_or_else(|| {
            std::env::temp_dir().join(format!(
                "etchline-controls-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
        });
        fs::create_dir(&root).unwrap();
        Self { root, keep }
    }

    fn project(&self) -> PathBuf {
        self.root.join("project.etch")
    }

    fn connect(&self) -> mcp::Session {
        mcp::Session::spawn(
            BIN,
            &self.project(),
            &self.root.join("artifacts"),
            Some(fs::File::create(self.root.join("mcp.jsonl")).unwrap()),
        )
    }

    fn fixture(&self) -> mcp::Session {
        let mut session = self.connect();
        let edits: Value =
            serde_json::from_str(include_str!("../fixtures/placement-controls.json")).unwrap();
        assert_eq!(
            session.tool("apply", json!({"revision":0,"edits":edits})).0["revision"],
            1
        );
        session
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.project()).unwrap()
    }

    fn read(&self) -> Project {
        serde_json::from_slice(&self.bytes()).unwrap()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        if !self.keep && !std::thread::panicking() {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn apply(session: &mut mcp::Session, revision: u64, edits: Value) -> Value {
    session
        .tool("apply", json!({"revision":revision,"edits":edits}))
        .0
}

fn fail(session: &mut mcp::Session, revision: u64, edits: Value) -> Value {
    let (result, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":revision,"edits":edits}}),
    );
    assert_eq!(result["isError"], true, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn path<'a>(reply: &'a Value, key: &str) -> &'a Path {
    Path::new(reply[key].as_str().unwrap())
}

fn movement(id: &str, at: [f64; 2], rotation: u16, side: &str) -> Value {
    json!({"id":id,"at":at,"rotation":rotation,"side":side})
}

fn move_edit(mut movement: Value) -> Value {
    movement["op"] = json!("move_component");
    movement
}
