#[path = "support/mcp.rs"]
mod mcp;

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "etchline-dfm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn edits(preset: &str) -> Value {
    json!([
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"dfm_preset","preset":preset}
    ])
}

fn cli(args: &[&str]) -> Value {
    let output = Command::new(BIN).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn dfm_profile_selection_and_report_match_across_mcp_and_cli() {
    let workspace = Workspace::new();
    let mcp_project = workspace.path("mcp.etch");
    let mut session =
        mcp::Session::spawn(BIN, &mcp_project, &workspace.path("mcp-artifacts"), None);
    let (schema, _) = session.tool("inspect", json!({"topic":"edit:dfm_preset"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["preset"]["enum"],
        json!([
            "etchline",
            "jlcpcb_standard",
            "pcbway_standard",
            "oshpark_two_layer"
        ]),
        "{schema}"
    );
    session.tool(
        "apply",
        json!({"revision":0,"edits":edits("jlcpcb_standard")}),
    );
    let mcp_report = session
        .tool("inspect", json!({"revision":1,"view":"dfm"}))
        .0;
    assert_eq!(mcp_report["preset"], "jlcpcb_standard");
    assert_eq!(mcp_report["rules_um"]["minimum_trace_width_um"], 127);
    assert_eq!(
        mcp_report["rules_um"]["minimum_copper_edge_clearance_um"],
        200
    );

    let before = fs::read(&mcp_project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"dfm_preset","preset":"made_up"}
        ]}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before);
    session.close();

    let cli_project = workspace.path("cli.etch");
    let edit_file = workspace.path("edits.json");
    fs::write(
        &edit_file,
        serde_json::to_vec(&edits("jlcpcb_standard")).unwrap(),
    )
    .unwrap();
    cli(&[
        "apply",
        cli_project.to_str().unwrap(),
        "0",
        edit_file.to_str().unwrap(),
    ]);
    let inspected = cli(&["inspect", cli_project.to_str().unwrap(), "1", "--dfm"]);
    assert_eq!(inspected["preset"], mcp_report["preset"]);
    assert_eq!(inspected["rules_um"], mcp_report["rules_um"]);
}
