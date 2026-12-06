use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

fn temporary(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    loop {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "etchline-{name}-{}-{timestamp}-{id}",
            std::process::id()
        ));
        match std::fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create test directory: {error}"),
        }
    }
}

#[test]
fn parallel_temporary_directories_are_distinct() {
    let workers: Vec<_> = (0..16)
        .map(|_| std::thread::spawn(|| temporary("mcp")))
        .collect();
    let directories: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    let unique: std::collections::HashSet<_> = directories.iter().collect();
    assert_eq!(unique.len(), directories.len());
    for dir in &directories {
        assert!(dir.is_dir());
        std::fs::remove_dir(dir).unwrap();
    }
}

#[test]
fn five_call_reference_workflow() {
    reference_workflow(false, "ETCHLINE_DEMO_DIR");
}

#[test]
fn fabrication_reference_workflow() {
    reference_workflow(true, "ETCHLINE_FAB_DEMO_DIR");
}

fn reference_workflow(fab: bool, retain_env: &str) {
    let retained = std::env::var_os(retain_env).map(PathBuf::from);
    let dir = if let Some(path) = &retained {
        std::fs::create_dir(path).expect("the demo needs a new directory");
        path.clone()
    } else {
        temporary("mcp")
    };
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
    assert!(Path::new(inspected["report"].as_str().unwrap()).is_file());
    if fab {
        let export_tool = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "export")
            .unwrap();
        assert_eq!(
            export_tool["inputSchema"]["properties"]["format"]["enum"],
            json!([
                "preview",
                "fab",
                "schematic",
                "svg",
                "glb",
                "stl",
                "obj",
                "3mf"
            ])
        );
        let exported = tool(6, "export", json!({"revision":2,"format":"fab"}));
        let zip = exported["zip"].as_str().unwrap();
        assert_eq!(
            exported,
            json!({"revision":2,"check_status":"pass","issue_count":0,"zip":zip})
        );
        assert!(exported.to_string().len() < 512);
        let cli = Command::new(BIN)
            .arg("export")
            .arg(&project)
            .arg("2")
            .arg(dir.join("cli"))
            .arg("--fab")
            .output()
            .unwrap();
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
        let bytes = std::fs::read(zip).unwrap();
        assert_eq!(bytes, std::fs::read(cli["zip"].as_str().unwrap()).unwrap());
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let manifest: Value =
            serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
        assert_eq!(manifest["source_revision"], 2);
        assert_eq!(
            manifest["checks"],
            json!({"status":"pass","issue_count":0,"issues":[]})
        );
        assert_eq!(
            manifest["assembly"]["omitted_components"],
            json!({"J1":"bare_land","J2":"wire_termination"})
        );
        for name in ["silk-top.gbr", "silk-bottom.gbr", "non-plated.drl"] {
            assert!(manifest["omitted_files"][name].is_string(), "{name}");
            assert!(archive.by_name(name).is_err(), "{name}");
        }
    } else {
        let exported = tool(6, "export", json!({"revision":2}));
        for name in ["png", "native"] {
            assert!(
                Path::new(exported[name].as_str().unwrap()).is_file(),
                "{name}"
            );
        }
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
