use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

fn temporary(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "etchline-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn five_call_reference_workflow() {
    let retained = std::env::var_os("ETCHLINE_DEMO_DIR").map(PathBuf::from);
    let dir = retained.clone().unwrap_or_else(|| temporary("mcp"));
    std::fs::create_dir(&dir).expect("the demo needs a new directory");
    let project = dir.join("usb-uart.etch");
    let artifact_dir = dir.join("artifacts");
    let mut server = Command::new(BIN)
        .arg("mcp")
        .arg(&project)
        .arg(&artifact_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap());
    let mut request = |id: Option<u64>, method: &str, params: Value| {
        let mut body = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        writeln!(input, "{body}").unwrap();
        input.flush().unwrap();
        id.map(|id| {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["jsonrpc"], "2.0");
            assert_eq!(reply["id"], id);
            assert!(reply.get("error").is_none(), "{reply}");
            reply["result"].clone()
        })
    };

    let init = request(
        Some(0),
        "initialize",
        json!({"protocolVersion":"2025-11-25","capabilities":{},
        "clientInfo":{"name":"milestone-demo","version":"1"}}),
    )
    .unwrap();
    assert_eq!(init["protocolVersion"], "2025-11-25");
    request(None, "notifications/initialized", json!({}));
    let listed = request(Some(1), "tools/list", json!({})).unwrap();
    assert_eq!(listed["tools"].as_array().unwrap().len(), 6);
    let mut tool = |id, name, args: Value| {
        println!("> {name} {args}");
        let reply = request(
            Some(id),
            "tools/call",
            json!({"name":name,"arguments":args}),
        )
        .unwrap();
        assert_ne!(reply["isError"], true, "{reply}");
        let result = reply["content"][0]["text"].as_str().unwrap();
        println!("< {result}");
        serde_json::from_str::<Value>(result).unwrap()
    };

    let found = tool(2, "find", json!({"query":"usb-uart"}));
    assert!(
        found["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|part| part["part"] == "FT232RL")
    );
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    assert_eq!(
        tool(3, "apply", json!({"revision":0,"edits":edits}))["revision"],
        1
    );
    let route = tool(4, "apply", json!({"revision":1,"route":"route"}));
    assert_eq!(route, json!({"revision":2,"unresolved":[]}));
    let inspected = tool(5, "inspect", json!({}));
    assert_eq!(inspected["ok"], true);
    assert_eq!(inspected["components"], 6);
    assert_eq!(inspected["nets"], 7);
    let exported = tool(6, "export", json!({"revision":2}));
    for name in ["report", "png", "native"] {
        let path = inspected.get(name).or_else(|| exported.get(name)).unwrap();
        assert!(Path::new(path.as_str().unwrap()).is_file(), "{name}");
    }
    drop(input);
    assert!(server.wait().unwrap().success());
    if retained.is_none() {
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn separate_cli_processes_recover_and_reject_stale_or_malformed_updates() {
    let dir = temporary("restart");
    std::fs::create_dir(&dir).unwrap();
    let project = dir.join("board.etch");
    let cli = |tool, tail: &[&str]| {
        Command::new(BIN)
            .arg(tool)
            .arg(&project)
            .args(tail)
            .output()
            .unwrap()
    };
    let ok = |tool, tail: &[&str]| {
        let out = cli(tool, tail);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(ok("apply", &["0", "fixtures/led.json"])["revision"], 1);
    assert_eq!(
        ok("tx", &["checkpoint", "1", "design"])["checkpoints"]["design"],
        1
    );
    assert_eq!(ok("route", &["1"])["revision"], 2);
    assert_eq!(ok("inspect", &[])["ok"], true);
    let baseline = std::fs::read(&project).unwrap();

    let stale = cli("route", &["1"]);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale_revision"));
    let malformed = dir.join("broken.json");
    std::fs::write(
        &malformed,
        br#"[{"op":"outline","min":[0,0],"max":[3,3]},{"op":"place"}]"#,
    )
    .unwrap();
    assert!(
        !cli("apply", &["2", malformed.to_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(std::fs::read(&project).unwrap(), baseline);

    // A terminated writer can leave a partial staging file. Only the committed
    // project is read on restart, and the next successful write replaces staging.
    std::fs::write(dir.join("board.etch.pending"), b"{").unwrap();
    assert_eq!(ok("tx", &["status"])["revision"], 2);
    assert_eq!(ok("tx", &["restore", "2", "design"])["revision"], 3);
    assert_eq!(ok("inspect", &[])["ok"], false);
    assert_eq!(ok("tx", &["undo", "3"])["revision"], 4);
    assert_eq!(ok("inspect", &[])["ok"], true);
    std::fs::remove_dir_all(dir).unwrap();
}
