use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
fn mcp_tool_envelope_version_preserves_legacy_success_and_failure_payloads() {
    let dir = temporary("mcp-envelope-version");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/mcp-response-envelopes.json")).unwrap();
    let requests = fixture["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let mut output = Vec::new();
    etchline::mcp::serve(&engine, requests.as_bytes(), &mut output).unwrap();
    let output = String::from_utf8(output).unwrap();
    let captured = fixture["legacy"].as_array().unwrap();
    assert_eq!(output.lines().count(), captured.len());
    for (legacy, line) in captured.iter().zip(output.lines()) {
        let mut current: Value = serde_json::from_str(line).unwrap();
        assert_eq!(
            current["result"]["_meta"]["com.github.sgohils.etchline/version"],
            1
        );
        for envelope in [legacy, &current] {
            let payload: Value =
                serde_json::from_str(envelope["result"]["content"][0]["text"].as_str().unwrap())
                    .unwrap();
            if envelope["result"]["isError"] == true {
                assert_eq!(payload["code"], "stale_revision");
            } else {
                assert_eq!(payload["revision"], 0);
            }
        }
        current["result"].as_object_mut().unwrap().remove("_meta");
        assert_eq!(&current, legacy);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn five_call_reference_workflow() {
    reference_workflow(false, "ETCHLINE_DEMO_DIR");
}

#[test]
fn fabrication_reference_workflow() {
    reference_workflow(true, "ETCHLINE_FAB_DEMO_DIR");
}

#[test]
fn cli_quickstart_writes_the_documented_artifacts() {
    let dir = temporary("cli-quickstart");
    std::fs::create_dir(dir.join("etchline-demo")).unwrap();
    let run = |args: &[&str]| -> Value {
        let output = Command::new(BIN)
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let project = "etchline-demo/usb-uart.etch";
    let artifacts = "etchline-demo/artifacts";
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    assert_eq!(run(&["apply", project, "0", fixture])["revision"], 1);
    assert_eq!(
        run(&["route", project, "1"]),
        json!({"revision":2,"unresolved":[]})
    );
    assert_eq!(run(&["inspect", project, "2", artifacts])["ok"], true);
    run(&["export", project, "2", artifacts]);
    assert_eq!(
        run(&["export", project, "2", artifacts, "--fab"])["check_status"],
        "pass"
    );
    run(&["export", project, "2", artifacts, "--schematic"]);
    run(&[
        "render",
        project,
        "2",
        artifacts,
        "--preset",
        "high",
        "--view",
        "isometric",
    ]);
    for file in [
        "drc-r2.json",
        "board-r2.png",
        "board-r2.etch",
        "board-r2-fab.zip",
        "schematic-r2.svg",
        "board-r2-render.glb",
    ] {
        assert!(dir.join(artifacts).join(file).is_file(), "missing {file}");
    }
    std::fs::remove_dir_all(dir).unwrap();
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
    assert_eq!(listed["tools"].as_array().unwrap().len(), 8);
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

    let queries = ["FT232RL", "USB-CABLE", "C-0805"];
    let found = tool(2, "find", json!({"queries":queries,"limit":1}));
    for (hit, id) in found["results"].as_array().unwrap().iter().zip(queries) {
        assert_eq!(hit["parts"], json!([{"part":id,"library_revision":1}]));
    }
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
                "panel",
                "schematic",
                "schematic_hierarchy",
                "schematic_print",
                "electrical_contracts",
                "electrical_contract_evidence",
                "svg",
                "mask",
                "paste",
                "glb",
                "mechanical_glb",
                "stackup_svg",
                "insertion",
                "polarity",
                "stl",
                "obj",
                "3mf",
                "kicad_pcb",
                "kicad_footprints"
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
        // Captured with fabrication manifest board provenance and drill role evidence enabled.
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            "896a7e221a3640c1ae3ca1ee36ed057f143a646a20aac09cd1518ef18482eed0"
        );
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
fn compact_client_discovers_help_and_recovers_from_rejected_batches() {
    let dir = temporary("agent");
    let project = dir.join("usb-uart.etch");
    let artifacts = dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut full =
        mcp::Session::spawn_with_args(BIN, &project, &artifacts, None, &["--full-schema"]);
    let (compact, compact_wire) = session.request("tools/list", json!({}));
    let (full_tools, full_wire) = full.request("tools/list", json!({}));
    full.close();
    assert!(compact_wire * 2 < full_wire);
    let names = |registry: &Value| {
        registry["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&compact),
        [
            "find",
            "apply",
            "import",
            "inspect",
            "viewer",
            "tx",
            "project/open",
            "export"
        ]
    );
    let mut expected_full = names(&compact);
    expected_full.push("library".into());
    assert_eq!(expected_full, names(&full_tools));

    let quickstart = session.tool("inspect", json!({"topic":"quickstart"})).0;
    assert_eq!(
        quickstart["help"]["example"]["arguments"]["edits"][0]["op"],
        "outline"
    );
    let schematic_help = session.tool("inspect", json!({"topic":"schematics"})).0;
    assert_eq!(
        schematic_help["help"]["examples"][0]["op"],
        "add_schematic_sheet"
    );
    let outline = session.tool("inspect", json!({"topic":"edit:outline"})).0;
    let variants = &full_tools["tools"][1]["inputSchema"]["properties"]["edits"]["items"]["oneOf"];
    assert_eq!(outline["help"]["schema"], variants[0]);
    let footprint = variants
        .as_array()
        .unwrap()
        .iter()
        .find(|variant| variant["properties"]["op"]["const"] == "footprint")
        .unwrap();
    assert!(
        footprint["properties"]["pads"]["additionalProperties"]["properties"]["drill_offset"]
            .is_object()
    );
    assert!(footprint["properties"]["pads"]["additionalProperties"]["properties"]["shape"]["properties"]["trapezoid_delta"].is_object());
    assert!(footprint["properties"]["pads"]["additionalProperties"]["properties"]["shape"]["properties"]["polygon"].is_object());
    let pad_help = session.tool("inspect", json!({"topic":"pad_geometry"})).0;
    assert_eq!(
        pad_help["help"]["example"]["pads"]["1"]["drill_offset"],
        json!([0.2, -0.1])
    );
    assert_eq!(
        pad_help["help"]["example"]["pads"]["2"]["shape"]["trapezoid_delta"],
        json!([0.4, 0])
    );
    assert!(pad_help["help"]["example"]["pads"]["3"]["shape"]["polygon"].is_array());
    for operation in [
        "add_schematic_sheet",
        "rename_schematic_sheet",
        "set_schematic_sheet_parent",
        "delete_schematic_sheet",
        "assign_symbol_sheet",
        "schematic_port",
        "delete_schematic_port",
        "schematic_power_flag",
    ] {
        assert!(
            variants
                .as_array()
                .unwrap()
                .iter()
                .any(|variant| { variant["properties"]["op"]["const"] == operation })
        );
    }
    let sheet_help = session
        .tool("inspect", json!({"topic":"edit:add_schematic_sheet"}))
        .0;
    assert!(sheet_help["help"]["schema"]["properties"]["name"].is_object());
    let port_help = session
        .tool("inspect", json!({"topic":"edit:schematic_port"}))
        .0;
    assert_eq!(
        port_help["help"]["schema"]["properties"]["direction"]["enum"],
        json!(["input", "output", "bidirectional"])
    );
    let power_flag_help = session
        .tool("inspect", json!({"topic":"edit:schematic_power_flag"}))
        .0;
    assert!(power_flag_help["help"]["schema"]["properties"]["enabled"].is_object());
    let import = session.tool("inspect", json!({"topic":"import:kicad"})).0;
    assert_eq!(
        import["help"]["schema"],
        full_tools["tools"][2]["inputSchema"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|shape| shape["properties"]["format"]["const"] == "kicad")
            .unwrap()
            .clone()
    );

    let mut rejected = |index, expected_code, edits: Value| {
        let input = json!({"revision":0,"edits":edits});
        let (error, _) = session.request("tools/call", json!({"name":"apply","arguments":input}));
        assert_eq!(error["isError"], true);
        let message = error["content"][0]["text"].as_str().unwrap();
        let diagnostic: Value = serde_json::from_str(message).unwrap();
        assert_eq!(diagnostic["code"], expected_code);
        assert_eq!(diagnostic["edit_index"], index);
        assert_eq!(diagnostic["current_revision"], 0);
        let batch = dir.join("edits.json");
        std::fs::write(&batch, edits.to_string()).unwrap();
        let cli = Command::new(BIN)
            .arg("apply")
            .arg(&project)
            .arg("0")
            .arg(batch)
            .output()
            .unwrap();
        assert!(!cli.status.success());
        assert_eq!(String::from_utf8(cli.stderr).unwrap().trim(), message);
        assert!(!project.exists());
    };
    let outline = json!({"op":"outline","min":[0,0],"max":[38,27]});
    rejected(1, "invalid_edit", json!([outline, {"op":"place"}]));
    rejected(
        1,
        "invalid_edit",
        json!([outline, {"op":"clear_route","net":"absent"}]),
    );
    assert_eq!(
        session.tool("tx", json!({"action":"status"})).0["revision"],
        0
    );
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    assert_eq!(
        session.tool("apply", json!({"revision":0,"edits":edits})).0["revision"],
        1
    );
    let committed = std::fs::read(&project).unwrap();
    for (revision, code, field) in [
        (0, "stale_revision", "revision"),
        (1, "invalid_route", "route"),
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({"name":"apply",
            "arguments":{"revision":revision,"route":"bad-command"}}),
        );
        assert_eq!(reply["isError"], true);
        let diagnostic: Value =
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(diagnostic["code"], code);
        assert_eq!(diagnostic["field"], field);
        assert_eq!(diagnostic["current_revision"], 1);
        if revision == 0 {
            assert_eq!(diagnostic["expected_revision"], 0);
        }
        assert_eq!(std::fs::read(&project).unwrap(), committed);
    }
    assert_eq!(
        session
            .tool("apply", json!({"revision":1,"route":"route"}))
            .0["unresolved"],
        json!([])
    );
    assert_eq!(session.tool("inspect", json!({})).0["ok"], true);
    let fab = session.tool("export", json!({"format":"fab"})).0;
    assert_eq!(fab["check_status"], "pass");
    assert!(Path::new(fab["zip"].as_str().unwrap()).is_file());
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn long_route_diagnostics_are_available_at_the_report_path() {
    let dir = temporary("route-report");
    let mut session =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let mut edits = vec![json!({"op":"outline","min":[0,0],"max":[38,27]})];
    for i in 0..20 {
        let id = format!("R{i}");
        edits.push(json!({"op":"add_component","id":id,"part":"R-0805","library_revision":1}));
        edits.push(json!({"op":"connect_pins","net":format!("N{i}"),"pins":[format!("{id}.1")]}));
    }
    session.tool("apply", json!({"revision":0,"edits":edits}));
    let route = session
        .tool("apply", json!({"revision":1,"route":"route"}))
        .0;
    assert_eq!(route["revision"], 2);
    assert_eq!(route["unresolved_count"], 20);
    let details = report::read(route);
    assert_eq!(details["unresolved"].as_array().unwrap().len(), 20);
    assert_eq!(details["unresolved"][0]["net"], "N0");
    assert_eq!(details["unresolved"][0]["reason"], "missing_board_pad");
    assert_eq!(
        details["unresolved"][0]["connections"][0]["groups"],
        json!([["R0.1"], []])
    );
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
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
#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/report.rs"]
mod report;

#[test]
fn pad_stack_apply_matches_cli_preview_and_rejects_dangling_layers() {
    let dir = temporary("pad-stack");
    let project = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &dir.join("artifacts"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[25,20]},
            {"op":"set_copper_layers","inner":["plane","signal"]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,
             "at":[10,10],"rotation":0,"side":"top"}
        ]}),
    );
    let stack = json!([{"op":"set_pad_stack","pad":"J1.POS","overrides":[
        {"layer":"plane","land":{"mode":"replace","geometry":{"a":[10,10],"b":[10,10],"diameter":2.6}}},
        {"layer":"signal","land":{"mode":"suppress"}}
    ]}]);
    std::fs::write(dir.join("stack.json"), serde_json::to_vec(&stack).unwrap()).unwrap();
    let before = std::fs::read(&project).unwrap();
    let (preview, _) = session.tool("apply", json!({"revision":1,"edits":stack,"dry_run":true}));
    let cli = Command::new(BIN)
        .current_dir(&dir)
        .args(["apply", "board.etch", "1", "stack.json", "--dry-run"])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&cli.stdout).unwrap(),
        preview
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    let (applied, _) = session.tool("apply", json!({"revision":1,"edits":stack}));
    assert_eq!(applied["revision"], 2);
    let saved = std::fs::read(&project).unwrap();
    let encoded: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(encoded["format"], 9);
    assert_eq!(
        encoded["revisions"][2]["board"]["components"]["J1"]["pads"]["POS"]["layer_overrides"]["signal"]
            ["mode"],
        "suppress"
    );
    let (error, _) = session.request("tools/call", json!({
        "name":"apply","arguments":{"revision":2,"edits":[{"op":"set_copper_layers","inner":["plane"]}]}
    }));
    assert!(
        error
            .to_string()
            .contains("cannot remove copper layer signal")
    );
    assert_eq!(std::fs::read(&project).unwrap(), saved);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tx_format_report_matches_cli_for_persistent_history() {
    let dir = temporary("format-report");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let cli = |tail: &[&str]| {
        let output = Command::new(BIN)
            .arg("tx")
            .arg(&project)
            .args(tail)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_copper_layers","inner":["plane-gnd"]}
        ]}),
    );
    session.tool("tx", json!({"action":"undo","revision":1}));
    let before = std::fs::read(&project).unwrap();
    let expected = json!({
        "revision":2,
        "format":2,
        "minimum_format":2,
        "features":[{"format":2,"feature":"inner_copper_layers","first_revision":1}]
    });
    assert_eq!(cli(&["format"]), expected);
    assert_eq!(session.tool("tx", json!({"action":"format"})).0, expected);
    assert_eq!(std::fs::read(&project).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn apply_validation_and_report_failure_preserve_checkpointed_project() {
    let dir = temporary("apply-contract");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let setup = json!([
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"add_component","id":"R1","part":"R-0805","library_revision":1},
        {"op":"connect_pins","net":"N","pins":["R1.1"]}
    ]);
    session.tool("apply", json!({"revision":0,"edits":setup}));
    session.tool(
        "tx",
        json!({"action":"checkpoint","revision":1,"name":"baseline"}),
    );
    let before = std::fs::read(&project).unwrap();
    for (arguments, code) in [
        (
            json!({"revision":0,"edits":"malformed","route":"wrong"}),
            "stale_revision",
        ),
        (json!({"revision":1,"edits":[]}), "invalid_batch"),
        (
            json!({"revision":1,"edits":[{"op":"outline","min":[0,0],"max":[30,20]}],"route":"wrong"}),
            "invalid_route",
        ),
    ] {
        let (reply, _) =
            session.request("tools/call", json!({"name":"apply","arguments":arguments}));
        assert_eq!(reply["isError"], true, "{reply}");
        assert!(reply.to_string().contains(code), "{reply}");
        assert_eq!(std::fs::read(&project).unwrap(), before);
        assert!(!artifacts.exists());
    }
    std::fs::write(&artifacts, b"blocked").unwrap();
    let engine = etchline::engine::Engine::new(&project, Some(artifacts.clone()));
    assert!(
        engine
            .call("apply", json!({"revision":1,"route":"route"}))
            .is_err()
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    assert_eq!(std::fs::read(&artifacts).unwrap(), b"blocked");
    std::fs::remove_file(&artifacts).unwrap();
    let (reply, _) = session.tool("apply", json!({"revision":1,"edits":[setup[0].clone()]}));
    assert_eq!(reply["revision"], 2);
    let after: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    assert_eq!(after["checkpoints"]["baseline"], 1);
    assert_eq!(
        after["revisions"][1]["board"],
        after["revisions"][2]["board"]
    );
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dry_run_matches_cli_and_leaves_project_and_artifacts_untouched() {
    let dir = temporary("dry-run");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    let (preview, _) = session.tool("apply", json!({"revision":0,"edits":edits,"dry_run":true}));
    assert_eq!(preview["revision"], 0);
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["changed"], true);
    assert_eq!(preview["ratsnest"]["connections_delta"], 3);
    for section in ["erc", "drc", "placement"] {
        assert!(preview[section]["added"].is_array());
        assert!(preview[section]["removed"].is_array());
    }
    let cli = |arguments: &[&str]| {
        let mut command = Command::new(BIN);
        let output = command
            .arg(arguments[0])
            .arg(&project)
            .args(&arguments[1..])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(
        cli(&["apply", "0", "fixtures/led.json", "--dry-run"]),
        preview
    );
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    session.tool("apply", json!({"revision":0,"edits":edits}));
    session.tool(
        "tx",
        json!({"action":"checkpoint","revision":1,"name":"before"}),
    );
    let before = std::fs::read(&project).unwrap();
    let (route, _) = session.tool(
        "apply",
        json!({"revision":1,"route":"route","dry_run":true}),
    );
    assert_eq!(route["ratsnest"]["connections_delta"], -3);
    assert_eq!(
        route["ratsnest"]["changed_nets"]["VIN"]["after"]["links"],
        json!([])
    );
    assert!(
        route["copper"]["tracks"]["added"]
            .as_array()
            .unwrap()
            .iter()
            .all(|id| { id.as_str().unwrap().starts_with("track/") })
    );
    assert_ne!(route["copper"]["tracks"]["added"], json!([]));
    assert_ne!(
        route["copper"]["by_net"]["VIN"]["tracks"]["added"],
        json!([])
    );
    assert!(
        route["copper"]["by_net"]["VIN"]["tracks"]["added"]
            .as_array()
            .unwrap()
            .iter()
            .all(|id| id.as_str().unwrap().starts_with("track/"))
    );
    assert_eq!(route["copper"]["tracks"]["removed"], json!([]));
    assert_eq!(route["unresolved"], json!([]));
    assert_eq!(cli(&["route", "1", "--dry-run"]), route);
    let (edge, _) = session.tool(
        "apply",
        json!({"revision":1,"dry_run":true,"edits":[
            {"op":"move_component","id":"R1","at":[0.2,5],"rotation":0,"side":"bottom"}
        ]}),
    );
    assert!(
        edge["drc"]["added"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "board_edge")
    );
    for (revision, code) in [(0, "stale_revision"), (1, "invalid_edit")] {
        let (error, _) = session.request("tools/call", json!({
            "name":"apply","arguments":{"revision":revision,"dry_run":true,"edits":[{"op":"invalid"}]}
        }));
        assert_eq!(error["isError"], true);
        assert!(error.to_string().contains(code), "{error}");
    }
    assert_eq!(std::fs::read(&project).unwrap(), before);
    assert!(!artifacts.exists());
    session.tool("apply", json!({"revision":1,"route":"route"}));
    let routed_bytes = std::fs::read(&project).unwrap();
    let (moved, _) = session.tool(
        "apply",
        json!({"revision":2,"dry_run":true,"edits":[
            {"op":"move_component","id":"R1","at":[9,7],"rotation":0,"side":"bottom"}
        ]}),
    );
    assert_eq!(moved["stale_routes"]["added"], json!(["LED", "VIN"]));
    assert_eq!(moved["copper"]["tracks"]["modified"], json!([]));
    assert_eq!(std::fs::read(&project).unwrap(), routed_bytes);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_help_and_mcp_discovery_cover_every_shared_engine_operation() {
    let dir = temporary("operation-inventory");
    let mut client = mcp::Session::spawn_with_args(
        BIN,
        &dir.join("board.etch"),
        &dir.join("artifacts"),
        None,
        &["--full-schema"],
    );
    let (list, _) = client.request("tools/list", json!({}));
    let mut discovered: Vec<_> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    discovered.sort_unstable();
    let source = include_str!("../src/engine.rs");
    let dispatch = source
        .split_once("pub fn call(&self, name: &str, input: Value)")
        .unwrap()
        .1;
    let end = dispatch.find("\n    }\n").unwrap();
    let mut operations: Vec<_> = dispatch[..end]
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("            \"")?;
            let (name, suffix) = rest.split_once('"')?;
            suffix.starts_with(" =>").then_some(name)
        })
        .collect();
    operations.sort_unstable();
    assert_eq!(operations, discovered);
    let output = Command::new(BIN).arg("--help").output().unwrap();
    assert!(output.status.success());
    let usage = String::from_utf8(output.stdout).unwrap();
    for operation in operations {
        let command = match operation {
            "viewer" => "view",
            "project/open" => "status",
            other => other,
        };
        assert!(
            usage.contains(&format!("{command} PROJECT")),
            "{operation} is missing from CLI help"
        );
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn compact_and_full_discovery_agree_on_common_required_arguments() {
    use std::collections::{BTreeMap, BTreeSet};
    fn required(schema: &Value) -> BTreeSet<String> {
        if let Some(options) = schema["oneOf"].as_array() {
            let mut branches = options.iter().map(required);
            let first = branches.next().unwrap_or_default();
            return branches.fold(first, |common, branch| {
                common.intersection(&branch).cloned().collect()
            });
        }
        schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|name| name.as_str().unwrap().to_owned())
            .collect()
    }
    let dir = temporary("schema-inventory");
    let list = |args: &[&str]| {
        let mut client = mcp::Session::spawn_with_args(
            BIN,
            &dir.join("board.etch"),
            &dir.join("artifacts"),
            None,
            args,
        );
        let (list, _) = client.request("tools/list", json!({}));
        client.close();
        list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| {
                (
                    tool["name"].as_str().unwrap().to_owned(),
                    required(&tool["inputSchema"]),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    let compact = list(&[]);
    let mut full = list(&["--full-schema"]);
    assert_eq!(
        full.remove("library"),
        Some(BTreeSet::from(["action".to_owned()]))
    );
    assert_eq!(compact, full);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn operation_help_examples_execute_in_one_portable_project() {
    let dir = temporary("example-requests");
    let mut client = mcp::Session::spawn_with_args(
        BIN,
        &dir.join("board.etch"),
        &dir.join("artifacts"),
        None,
        &["--full-schema"],
    );
    for name in [
        "apply", "find", "import", "inspect", "export", "tx", "library", "viewer",
    ] {
        let (help, _) = client.tool("inspect", json!({"topic":format!("tool:{name}")}));
        let example = &help["help"]["example"];
        assert_eq!(example["tool"], name);
        let (response, _) = client.tool(name, example["arguments"].clone());
        assert!(response.is_object(), "{name}: {response}");
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capabilities_report_native_ranges_and_catalog_configuration() {
    let dir = temporary("capabilities");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (response, _) = client.tool("inspect", json!({"topic":"capabilities"}));
    let help = &response["help"];
    assert_eq!(help["catalogs"]["configured"], false);
    assert_eq!(help["project_format"]["minimum"], 1);
    assert!(help["project_format"]["maximum"].as_u64().unwrap() >= 39);
    assert!(help["external_tools"]["blender"]["on_path"].is_boolean());
    assert!(
        help["formats"]["export"]
            .as_array()
            .unwrap()
            .contains(&json!("glb"))
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn older_project_format_is_independent_of_the_tool_response_version() {
    let dir = temporary("mcp-older-project");
    let project = dir.join("board.etch");
    let mut saved = serde_json::to_value(etchline::project::Project::default()).unwrap();
    saved["format"] = json!(2);
    let saved = serde_json::to_vec(&saved).unwrap();
    std::fs::write(&project, &saved).unwrap();

    let mut client = mcp::Session::spawn(BIN, &project, &dir.join("artifacts"), None);
    let (result, _) = client.request(
        "tools/call",
        json!({"name":"tx","arguments":{"action":"format"}}),
    );
    assert_ne!(result["isError"], true, "{result}");
    let response_version = &result["_meta"]["com.github.sgohils.etchline/version"];
    assert_eq!(response_version, 1);
    let report: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(report["format"], 2);

    let (capabilities, _) = client.tool("inspect", json!({"topic":"capabilities"}));
    let help = &capabilities["help"];
    assert_eq!(&help["tool_response_version"], response_version);
    assert!(help["project_format"]["minimum"].as_u64().unwrap() <= 2);
    assert!(help["project_format"]["maximum"].as_u64().unwrap() >= 2);
    client.close();
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn operation_reference_matches_discovery_and_engine_aliases() {
    let dir = temporary("operation-reference");
    let mut client = mcp::Session::spawn_with_args(
        BIN,
        &dir.join("board.etch"),
        &dir.join("artifacts"),
        None,
        &["--full-schema"],
    );
    let (listed, _) = client.request("tools/list", json!({}));
    let (reference, _) = client.tool("inspect", json!({"topic":"operations"}));
    let operations = reference["help"]["operations"].as_array().unwrap();
    let listed = listed["tools"].as_array().unwrap();
    assert_eq!(operations.len(), listed.len());
    for (operation, listed) in operations.iter().zip(listed) {
        let name = operation["name"].as_str().unwrap();
        assert_eq!(operation["name"], listed["name"]);
        let (help, _) = client.tool("inspect", json!({"topic":format!("tool:{name}")}));
        assert_eq!(operation["inputSchema"], help["help"]["schema"]);
        if name != "library" {
            assert_eq!(operation["inputSchema"], listed["inputSchema"]);
        }
    }
    let operation = |name| operations.iter().find(|op| op["name"] == name).unwrap();
    assert_eq!(
        operation("apply")["inputSchema"]["required"],
        json!(["revision"])
    );
    assert_eq!(
        operation("import")["inputSchema"]["oneOf"][1]["required"],
        json!(["revision", "format", "path"])
    );
    let aliases = operation("export")["aliases"]["format"]
        .as_object()
        .unwrap();
    assert_eq!(aliases.len(), 1);
    client.tool(
        "apply",
        json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
    );
    for (alias, canonical) in aliases {
        let (canonical_response, _) =
            client.tool("export", json!({"revision":1,"format":canonical}));
        let (alias_response, _) = client.tool("export", json!({"revision":1,"format":alias}));
        assert_eq!(alias_response, canonical_response);
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tool_validation_errors_reference_stable_catalog_codes() {
    let dir = temporary("mcp-error-catalog");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (catalog, _) = client.tool("inspect", json!({"topic":"errors"}));
    let codes = catalog["help"]["codes"].as_array().unwrap();
    let unique: std::collections::BTreeSet<_> =
        codes.iter().map(|code| code.as_str().unwrap()).collect();
    assert_eq!(codes.len(), unique.len());
    for (name, arguments, code) in [
        ("apply", json!({"revision":2}), "stale_revision"),
        ("apply", json!({"revision":"bad"}), "invalid_arguments"),
        (
            "inspect",
            json!({"view":"components","page":{"limit":0}}),
            "invalid_arguments",
        ),
        ("apply", json!({"revision":0,"route":"?"}), "invalid_route"),
        (
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,"bad"],"max":[1,1]}]}),
            "invalid_edit",
        ),
    ] {
        let (result, _) = client.request("tools/call", json!({"name":name,"arguments":arguments}));
        assert_eq!(result["isError"], true, "{result}");
        let diagnostic: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(diagnostic["code"], code);
        assert!(unique.contains(code));
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tool_diagnostics_expose_distinct_catalog_recovery_actions() {
    let dir = temporary("mcp-error-recovery");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (catalog, _) = client.tool("inspect", json!({"topic":"errors"}));
    for (name, arguments, code, action) in [
        (
            "apply",
            json!({"revision":8}),
            "stale_revision",
            "refresh_revision",
        ),
        (
            "apply",
            json!({"revision":false}),
            "invalid_arguments",
            "correct_input",
        ),
        (
            "import",
            json!({"revision":0,"format":"svg","path":dir.join("absent.svg")}),
            "missing_artifact",
            "provide_artifact",
        ),
    ] {
        let (result, _) = client.request("tools/call", json!({"name":name,"arguments":arguments}));
        assert_eq!(result["isError"], true, "{result}");
        let diagnostic: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(diagnostic["code"], code);
        assert_eq!(
            result["_meta"]["com.github.sgohils.etchline/recoveryAction"],
            action
        );
        assert_eq!(catalog["help"]["recovery"][code], action);
    }
    let (status, _) = client.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 0);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn operation_reference_declares_shapes_used_by_preview_commit_and_inspect() {
    let dir = temporary("mcp-response-shapes");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (reference, _) = client.tool("inspect", json!({"topic":"operations"}));
    let operations = reference["help"]["operations"].as_array().unwrap();
    assert!(
        operations
            .iter()
            .all(|op| !op["responseSchemas"].as_object().unwrap().is_empty())
    );

    let edits = json!([{"op":"outline","min":[0,0],"max":[20,15]}]);
    for (name, variant, arguments) in [
        (
            "apply",
            "dry_run",
            json!({"revision":0,"dry_run":true,"edits":edits}),
        ),
        ("apply", "commit", json!({"revision":0,"edits":edits})),
        ("inspect", "board", json!({"view":"board","revision":1})),
    ] {
        let (response, _) = client.tool(name, arguments);
        let operation = operations.iter().find(|op| op["name"] == name).unwrap();
        let shape = &operation["responseSchemas"][variant];
        assert_eq!(shape["type"], "object");
        for key in shape["required"].as_array().unwrap() {
            let key = key.as_str().unwrap();
            let value = response
                .get(key)
                .unwrap_or_else(|| panic!("{name}/{variant}: {key}"));
            let property = &shape["properties"][key];
            if let Some(expected) = property.get("const") {
                assert_eq!(value, expected);
            }
            assert!(match property["type"].as_str() {
                Some("boolean") => value.is_boolean(),
                Some("integer") => value.is_u64(),
                Some("object") => value.is_object(),
                Some("string") => value.is_string(),
                None if property.get("oneOf").is_some() => value.is_string() || value.is_object(),
                None if property.get("const").is_some() => true,
                _ => false,
            });
        }
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_client_reads_additive_fields_in_a_captured_response() {
    #[derive(serde::Deserialize)]
    struct LegacyEnvelope {
        id: u64,
        result: LegacyResult,
    }

    #[derive(serde::Deserialize)]
    struct LegacyResult {
        content: Vec<LegacyText>,
    }

    #[derive(serde::Deserialize)]
    struct LegacyText {
        text: String,
    }

    #[derive(Debug, PartialEq, Eq, serde::Deserialize)]
    struct LegacyStatus {
        revision: u64,
        checkpoints: std::collections::BTreeMap<String, u64>,
    }

    fn read_status(response: Value) -> (u64, LegacyStatus) {
        let envelope: LegacyEnvelope = serde_json::from_value(response).unwrap();
        let status = serde_json::from_str(&envelope.result.content[0].text).unwrap();
        (envelope.id, status)
    }

    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/mcp-response-envelopes.json")).unwrap();
    let captured = fixture["legacy"][0].clone();
    let mut extended = captured.clone();
    extended["extension"] = json!({"optional":true});
    extended["result"]["_meta"] = json!({"com.github.sgohils.etchline/version":1});
    extended["result"]["content"][0]["annotation"] = json!("optional");
    let text = &mut extended["result"]["content"][0]["text"];
    let mut payload: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
    payload["future_hint"] = json!({"available":false});
    *text = json!(payload.to_string());
    assert_eq!(read_status(captured), read_status(extended));

    let dir = temporary("mcp-extension-rules");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (reference, _) = client.tool("inspect", json!({"topic":"operations"}));
    let rules = &reference["help"]["compatibility"];
    assert_eq!(rules["unknown_optional_properties"], "ignore");
    assert_eq!(rules["existing_required_properties"], "retain");
    assert_eq!(rules["existing_property_types"], "retain");
    assert_eq!(rules["breaking_changes"], "increment_tool_response_version");
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn concurrent_requests_keep_distinct_operation_and_rpc_ids() {
    let root = temporary("mcp-operation-ids");
    let start = std::sync::Barrier::new(2);
    let responses = std::thread::scope(|scope| {
        ["first", "second"]
            .map(|id| {
                let root = &root;
                let start = &start;
                scope.spawn(move || {
                    let engine =
                        etchline::engine::Engine::new(root.join(format!("{id}.etch")), None);
                    let request = json!({
                        "jsonrpc":"2.0","id":id,"method":"tools/call",
                        "params":{"name":"apply","arguments":{"revision":0,"dry_run":true,
                            "edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}}
                    });
                    start.wait();
                    let mut output = Vec::new();
                    etchline::mcp::serve(&engine, request.to_string().as_bytes(), &mut output)
                        .unwrap();
                    let response: Value = serde_json::from_slice(&output).unwrap();
                    assert_eq!(response["id"], id);
                    assert_ne!(response["result"]["isError"], true, "{response}");
                    response["result"]["_meta"]["com.github.sgohils.etchline/operationId"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
            })
            .map(|thread| thread.join().unwrap())
    });
    assert!(!responses[0].is_empty() && !responses[1].is_empty());
    assert_ne!(responses[0], responses[1]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn operation_history_records_success_cancellation_and_validation_failure() {
    use std::io::{Cursor, Read};
    use std::sync::mpsc;

    struct WatchedInput {
        data: Cursor<Vec<u8>>,
        eof: Option<mpsc::Sender<()>>,
    }

    impl Read for WatchedInput {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.data.read(buffer)?;
            if count == 0
                && let Some(eof) = self.eof.take()
            {
                eof.send(()).unwrap();
            }
            Ok(count)
        }
    }

    let dir = temporary("mcp-operation-history");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let lock = std::fs::File::create(dir.join("board.etch.lock")).unwrap();
    lock.lock().unwrap();
    let call = |id, name, arguments| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    let edits = json!([{"op":"outline","min":[0,0],"max":[20,15]}]);
    let requests = [
        call("commit", "apply", json!({"revision":0,"edits":edits})),
        call("skip", "apply", json!({"revision":1,"edits":edits})),
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"skip"}}),
        call("stale", "apply", json!({"revision":0,"edits":edits})),
        call("history", "inspect", json!({"view":"operations"})),
        call("head", "tx", json!({"action":"status"})),
    ];
    let data = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let (eof, consumed) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let input = BufReader::new(WatchedInput {
            data: Cursor::new(data.into_bytes()),
            eof: Some(eof),
        });
        let mut output = Vec::new();
        etchline::mcp::serve_queued(&engine, input, &mut output, false).unwrap();
        String::from_utf8(output).unwrap()
    });
    consumed
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    lock.unlock().unwrap();
    let output = server.join().unwrap();
    let responses = output
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 4);
    let response = |id: &str| {
        responses
            .iter()
            .find(|response| response["id"] == id)
            .unwrap()
    };
    let payload = |id| {
        serde_json::from_str::<Value>(
            response(id)["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(payload("head")["revision"], 1);
    let history = payload("history");
    let records = history["operations"].as_array().unwrap();
    assert_eq!(records.len(), 3);
    for (request, outcome) in [
        ("commit", "success"),
        ("skip", "cancelled"),
        ("stale", "validation_failure"),
    ] {
        let record = records
            .iter()
            .find(|record| record["request_id"] == request)
            .unwrap();
        assert_eq!(record["outcome"], outcome);
        assert!(record["operation_id"].is_string());
        if request != "skip" {
            assert_eq!(
                record["operation_id"],
                response(request)["result"]["_meta"]["com.github.sgohils.etchline/operationId"]
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn operation_history_lookup_evicts_the_oldest_completed_operation() {
    let dir = temporary("mcp-operation-retention");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (initial, _) = client.tool("inspect", json!({"view":"operations"}));
    let limit = initial["history_limit"].as_u64().unwrap();
    let mut ids = Vec::new();
    for _ in 0..=limit {
        let (response, _) = client.request(
            "tools/call",
            json!({"name":"apply","arguments":{"revision":0,"dry_run":true,
                "edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}}),
        );
        ids.push(response["_meta"]["com.github.sgohils.etchline/operationId"].clone());
    }
    let (history, _) = client.tool("inspect", json!({"view":"operations"}));
    assert_eq!(
        history["operations"].as_array().unwrap().len() as u64,
        limit
    );
    let (first, _) = client.tool(
        "inspect",
        json!({"view":"operations","operation_id":ids[0]}),
    );
    assert_eq!(first["operations"], json!([]));
    let (last, _) = client.tool(
        "inspect",
        json!({"view":"operations","operation_id":ids.last().unwrap()}),
    );
    assert_eq!(last["operations"].as_array().unwrap().len(), 1);
    assert_eq!(last["operations"][0]["operation_id"], *ids.last().unwrap());
    assert_eq!(last["operations"][0]["outcome"], "success");
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_rejects_legacy_and_current_query_fields_in_the_same_request() {
    let dir = temporary("mcp-query-aliases");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (legacy, _) = client.tool("find", json!({"query":"R-0805"}));
    assert!(legacy["parts"].is_array());
    let (batch, _) = client.tool("find", json!({"queries":["FT232RL"]}));
    assert_eq!(batch["results"][0]["query"], "FT232RL");

    let (result, _) = client.request(
        "tools/call",
        json!({"name":"find","arguments":{"query":"R-0805","queries":["FT232RL"]}}),
    );
    assert_eq!(result["isError"], true, "{result}");
    let error: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["code"], "invalid_arguments");
    assert_eq!(error["paths"], json!(["/query", "/queries"]));
    let (help, _) = client.tool("inspect", json!({"topic":"tool:find"}));
    assert_eq!(
        help["help"]["schema"]["not"]["required"],
        json!(["query", "queries"])
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn feature_gates_discover_model_and_modern_kicad_variants_without_writing() {
    let dir = temporary("mcp-feature-gates");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut client = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (capabilities, _) = client.tool("inspect", json!({"topic":"capabilities"}));
    let gates = &capabilities["help"]["feature_gates"]["export"];
    assert_eq!(
        gates["step"]["request"],
        json!({"format":"step","experimental":true})
    );
    assert_eq!(
        gates["blend"]["request"],
        json!({"format":"blend","experimental":true})
    );
    assert_eq!(
        gates["modern_kicad_board"],
        json!({"request":{"format":"kicad_pcb","kicad_version":"modern"},
            "board_format_version":20241229})
    );
    let (reference, _) = client.tool("inspect", json!({"topic":"operations"}));
    let export = reference["help"]["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|operation| operation["name"] == "export")
        .unwrap();
    assert_eq!(&export["featureGates"], gates);
    assert!(!project.exists());
    assert!(!dir.join("board.etch.lock").exists());
    assert!(!artifacts.exists());
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capability_diff_classifies_sorted_fields_and_matches_cli_inspection() {
    let dir = temporary("mcp-capability-diff");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut client = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (before, _) = client.tool("inspect", json!({"topic":"capabilities"}));
    let mut after = before.clone();
    let help = after["help"].as_object_mut().unwrap();
    let retired = help.remove("formats").unwrap();
    help.insert("z".into(), json!(true));
    help.insert("experimental/~".into(), json!({"enabled":true}));
    help.insert("tool_response_version".into(), json!(2));
    let input = json!({"view":"capability_diff","before":before,"after":after});
    let (diff, _) = client.tool("inspect", input.clone());
    assert_eq!(diff["schema_version"], 1);
    assert_eq!(
        diff["added"],
        json!([{"path":"/help/experimental~1~0","value":{"enabled":true}},
            {"path":"/help/z","value":true}])
    );
    assert_eq!(
        diff["retired"],
        json!([{"path":"/help/formats","value":retired}])
    );
    assert_eq!(
        diff["changed"],
        json!([{"path":"/help/tool_response_version","before":1,"after":2}])
    );
    let request = dir.join("diff.json");
    std::fs::write(&request, input.to_string()).unwrap();
    let output = Command::new(BIN)
        .arg("inspect")
        .arg(&project)
        .arg("--request")
        .arg(&request)
        .arg(&artifacts)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        diff
    );
    assert!(!project.exists());
    assert!(!dir.join("board.etch.lock").exists());
    assert!(!artifacts.exists());
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signoff_gate_inspection_matches_cli_and_mcp_clients() {
    let dir = temporary("signoff-clients");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    let input = json!({
        "view":"signoff",
        "signoff_checks":[
            {"name":"Outline report","status":"accepted","evidence_path":"reports/outline.json"},
            {"name":"Stencil inspection","status":"pending","evidence_path":"reports/stencil.md"}
        ]
    });
    let request = dir.join("signoff-request.json");
    std::fs::write(&request, serde_json::to_vec(&input).unwrap()).unwrap();

    let cli = Command::new(BIN)
        .args(["inspect", project.to_str().unwrap(), "--request"])
        .arg(&request)
        .arg(&artifacts)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_result: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(cli_result["accepted"], 1);
    assert_eq!(cli_result["outstanding"], 1);
    assert!(
        cli_result["checklist"]
            .as_str()
            .unwrap()
            .contains("reports/stencil.md")
    );

    let mut client = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (schema, _) = client.request("tools/list", json!({}));
    let inspect = schema["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "inspect")
        .unwrap();
    assert!(inspect["inputSchema"]["properties"]["signoff_checks"].is_object());
    assert_eq!(
        inspect["inputSchema"]["properties"]["view"]["type"],
        "string"
    );
    let (mcp_result, _) = client.tool("inspect", input);
    assert_eq!(mcp_result["accepted"], cli_result["accepted"]);
    assert_eq!(mcp_result["outstanding"], cli_result["outstanding"]);
    assert_eq!(mcp_result["checklist"], cli_result["checklist"]);

    let (invalid, _) = client.request(
        "tools/call",
        json!({"name":"inspect","arguments":{"view":"signoff"}}),
    );
    assert_eq!(invalid["isError"], true);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn conversion_manifest_is_identical_through_cli_and_mcp_import_preview() {
    let dir = temporary("conversion-map-clients");
    let source = dir.join("board.kicad_pcb");
    std::fs::copy("fixtures/imports/kicad-board.kicad_pcb", &source).unwrap();
    let options = dir.join("import-options.json");
    std::fs::write(&options, r#"{"net_aliases":{"/USB/D-":"USB_D_MINUS"}}"#).unwrap();
    let cli = Command::new(BIN)
        .args([
            "import",
            dir.join("cli.etch").to_str().unwrap(),
            "0",
            "kicad-pcb",
        ])
        .arg(&source)
        .arg("--options")
        .arg(&options)
        .arg("--preview")
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mut client = mcp::Session::spawn(BIN, &dir.join("mcp.etch"), &dir.join("artifacts"), None);
    let (mcp, _) = client.tool(
        "import",
        json!({
            "revision":0,"format":"kicad_pcb","path":source,"options":{"net_aliases":{"/USB/D-":"USB_D_MINUS"}},"preview":true
        }),
    );
    let cli_report: Value =
        serde_json::from_slice(&std::fs::read(cli["report"].as_str().unwrap()).unwrap()).unwrap();
    let mcp_report: Value =
        serde_json::from_slice(&std::fs::read(mcp["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        cli_report["preview"]["conversion_manifest"],
        mcp_report["preview"]["conversion_manifest"]
    );
    let nets = cli_report["preview"]["conversion_manifest"]["nets"]
        .as_array()
        .unwrap_or_else(|| {
            panic!(
                "CLI/MCP import response lacked conversion map: CLI={cli_report}, MCP={mcp_report}"
            )
        });
    assert!(nets.iter().any(|entry| {
        entry["logical_label"] == "/USB/D-"
            && entry["native_id"] == "USB_D_MINUS"
            && entry["contacts"]
                .as_array()
                .is_some_and(|contacts| contacts.contains(&json!("R1.2")))
    }));
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn panel_keepaway_warnings_preserve_region_role_and_location_in_cli_and_mcp() {
    let dir = temporary("panel-warning-clients");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    std::fs::create_dir_all(&artifacts).unwrap();
    let engine = etchline::engine::Engine::new(&project, Some(artifacts.clone()));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let input = json!({
        "view":"panel",
        "panel":{
            "rows":1,"columns":1,"rail_mm":3,
            "keepaway_regions":[
                {"name":"fixture-sweep","role":"assembly","min_mm":[3.5,3.5],"max_mm":[4,4]}
            ]
        }
    });
    let request = dir.join("panel-request.json");
    std::fs::write(&request, serde_json::to_vec(&input).unwrap()).unwrap();
    let cli = Command::new(BIN)
        .args(["inspect", project.to_str().unwrap(), "--request"])
        .arg(&request)
        .arg(&artifacts)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_result: Value = serde_json::from_slice(&cli.stdout).unwrap();

    let mut client = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (schema, _) = client.request("tools/list", json!({}));
    let inspect = schema["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "inspect")
        .unwrap();
    assert!(
        inspect["inputSchema"]["properties"]["panel"]["properties"]["keepaway_regions"].is_object()
    );
    let (mcp_result, _) = client.tool("inspect", input);
    assert_eq!(mcp_result, cli_result);
    let finding = &mcp_result["keepaway_findings"][0];
    assert_eq!(finding["region"], "fixture-sweep");
    assert_eq!(finding["role"], "assembly");
    assert_eq!(finding["instance"], "R01C01");
    assert_eq!(finding["region_min_um"], json!([3500, 3500]));
    assert_eq!(finding["region_max_um"], json!([4000, 4000]));
    assert_eq!(finding["feature_at_um"], json!([3000, 3000]));
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn previous_client_initialize_inspect_and_recovery_conversation_replays() {
    let dir = temporary("mcp-previous-client");
    let artifacts = dir.join("artifacts");
    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/mcp-previous-client.json")).unwrap();
    let mut process = Command::new(BIN)
        .arg("mcp")
        .arg(dir.join("board.etch"))
        .arg(&artifacts)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = process.stdin.take().unwrap();
    for request in fixture["requests"].as_array().unwrap() {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let prior = fixture["responses"].as_array().unwrap();
    assert_eq!(output.lines().count(), prior.len());
    for (line, expected) in output.lines().zip(prior) {
        let mut response: Value = serde_json::from_str(line).unwrap();
        if let Some(text) = response["result"]["content"][0]["text"].as_str() {
            assert_eq!(
                response["result"]["_meta"]["com.github.sgohils.etchline/version"],
                1
            );
            let mut payload: Value = serde_json::from_str(text).unwrap();
            if let Some(report) = payload["report"].as_str() {
                let path = Path::new(report);
                assert_eq!(path.parent().unwrap(), artifacts);
                assert!(path.is_file());
                payload["report"] = json!(format!(
                    "$ARTIFACTS/{}",
                    path.file_name().unwrap().to_str().unwrap()
                ));
            }
            if payload["code"] == "stale_revision" {
                assert_eq!(
                    response["result"]["_meta"]["com.github.sgohils.etchline/recoveryAction"],
                    "refresh_revision"
                );
            }
            response["result"]["content"][0]["text"] = json!(payload.to_string());
            response["result"].as_object_mut().unwrap().remove("_meta");
        }
        assert_eq!(&response, expected, "response {}", expected["id"]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_edit_identifies_the_nested_contour_coordinate() {
    let dir = temporary("edit-path");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let error = engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[10,10]},
                {"op":"board_profile","outer":[[0,0],[7,"bad"],[7,7],[0,7]]}
            ]}),
        )
        .unwrap_err();
    let error: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(error["code"], "invalid_edit");
    assert_eq!(error["edit_index"], 1);
    assert_eq!(error["path"], "/edits/1/outer/1/1");
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        0
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tool_validation_reports_multiple_escaped_pointers_in_one_edit() {
    let dir = temporary("mcp-escaped-pointers");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (result, _) = client.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":0,"edits":[{
            "op":"footprint","id":"DEMO","revision":1,"description":"demo","source":"fixture",
            "pads":{"A/~":{"at":[false,0],"diameter":"wide"}}
        }]}}),
    );
    assert_eq!(result["isError"], true, "{result}");
    let diagnostic: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(diagnostic["code"], "invalid_edit");
    assert_eq!(diagnostic["path"], "/edits/0/pads/A~1~0/at/0");
    assert_eq!(
        diagnostic["paths"],
        json!(["/edits/0/pads/A~1~0/at/0", "/edits/0/pads/A~1~0/diameter"])
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unknown_fields_keep_the_edit_code_and_offer_bounded_suggestions() {
    let dir = temporary("field-suggestions");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let error = engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[10,10],"minn":[0,0]}
            ]}),
        )
        .unwrap_err();
    let error: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(error["code"], "invalid_edit");
    let suggestions = error["details"]["suggested_fields"].as_array().unwrap();
    assert_eq!(suggestions[0], "min");
    assert!(suggestions.len() <= 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_edit_enum_lists_supported_values_on_demand() {
    let dir = temporary("enum-values");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let error = engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"dfm_preset","preset":"unknown-fixture-preset"}
            ]}),
        )
        .unwrap_err();
    let error: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(error["code"], "invalid_edit");
    assert_eq!(error["path"], "/edits/0/preset");
    assert_eq!(error["details"]["supported_count"], 4);
    assert!(
        error["details"]["supported_values"]
            .as_array()
            .unwrap()
            .contains(&json!("etchline"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_skips_an_oversized_record_and_handles_the_next_request() {
    let dir = temporary("request-limit");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let mut input = vec![b' '; etchline::mcp::MAX_REQUEST_BYTES + 1];
    input.extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"id\":42,\"method\":\"ping\"}\n");
    let mut output = Vec::new();
    etchline::mcp::serve(&engine, std::io::Cursor::new(input), &mut output).unwrap();
    let responses = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["error"]["code"], -32001);
    assert_eq!(responses[1], json!({"jsonrpc":"2.0","id":42,"result":{}}));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_batches_are_rejected_before_trial_or_commit() {
    let dir = temporary("edit-limit");
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,10]}]}),
        )
        .unwrap();
    let before = std::fs::read(&project).unwrap();
    let edits = vec![json!({"op":"set_board_thickness","thickness_mm":1.5}); 4097];
    for dry_run in [false, true] {
        let response = engine
            .call(
                "apply",
                json!({"revision":1,"dry_run":dry_run,"edits":edits}),
            )
            .unwrap_err();
        let error: Value = serde_json::from_str(&response.to_string()).unwrap();
        assert_eq!(error["code"], "invalid_batch");
        assert_eq!(error["field"], "edits");
        assert_eq!(std::fs::read(&project).unwrap(), before);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn component_pages_concatenate_to_the_full_stable_order() {
    let dir = temporary("component-pages");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let all = engine
        .call("inspect", json!({"revision":1,"view":"components"}))
        .unwrap();
    let mut pages = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let page = engine
            .call(
                "inspect",
                json!({"revision":1,"view":"components",
            "page":{"limit":2,"cursor":cursor}}),
            )
            .unwrap();
        pages.extend(page["rows"].as_array().unwrap().clone());
        cursor = page["next_cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(all["total"], 6);
    assert_eq!(pages, all["rows"].as_array().unwrap().clone());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn large_component_inspection_constructs_only_the_requested_page() {
    let dir = temporary("large-component-page");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let mut edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let components = edits.as_array_mut().unwrap();
    for index in 0..512 {
        components.push(json!({
            "op":"place", "id":format!("R{index:03}"), "part":"R-0603",
            "library_revision":1, "at":[(index % 32) as i64, (index / 32) as i64],
            "rotation":0, "side":"top"
        }));
    }
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();

    let page = engine
        .call(
            "inspect",
            json!({
                "revision":1,"view":"components","page":{"limit":3}
            }),
        )
        .unwrap();
    assert_eq!(page["total"], 518);
    assert_eq!(page["rows"].as_array().unwrap().len(), 3);
    assert!(page["next_cursor"].as_str().is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_interrupted_previews_preserve_state_before_a_successful_edit() {
    let dir = temporary("interrupted-preview-replay");
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]}
            ]}),
        )
        .unwrap();
    let saved = std::fs::read(&project).unwrap();
    for _ in 0..32 {
        let preview = engine
            .call(
                "apply",
                json!({"revision":1,"dry_run":true,"edits":[
                    {"op":"set_board_thickness","thickness_mm":1.6}
                ]}),
            )
            .unwrap();
        assert_eq!(preview["dry_run"], true);
        assert_eq!(preview["revision"], 1);
        assert_eq!(std::fs::read(&project).unwrap(), saved);
        let failed = engine.call(
            "apply",
            json!({"revision":1,"edits":[{"op":"unknown_edit"}]}),
        );
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&project).unwrap(), saved);
    }
    let committed = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_board_thickness","thickness_mm":1.6}
            ]}),
        )
        .unwrap();
    assert_eq!(committed["revision"], 2);
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        2
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inspection_rejects_previous_schema_tokens_with_a_restart_hint() {
    let dir = temporary("inspection-schema");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut client = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    client.tool("apply", json!({"revision":0,"edits":edits}));
    let base = json!({"revision":1,"view":"components","page":{"limit":1}});
    let (first, _) = client.tool("inspect", base.clone());
    for token in ["components:1:1", "0:1:components:1:1", "1:0:components:1:1"] {
        let mut arguments = base.clone();
        arguments["page"]["cursor"] = json!(token);
        let (result, _) = client.request(
            "tools/call",
            json!({"name":"inspect","arguments":arguments}),
        );
        assert_eq!(result["isError"], true, "{result}");
        let diagnostic: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(diagnostic["code"], "stale_cursor");
        assert_eq!(diagnostic["path"], "/page/cursor");
        assert_eq!(diagnostic["details"]["tool_response_version"], 1);
        assert_eq!(diagnostic["details"]["request_schema_version"], 2);
        assert_eq!(
            result["_meta"]["com.github.sgohils.etchline/recoveryAction"],
            "restart_inspection"
        );
    }
    let mut next = base.clone();
    next["page"]["cursor"] = first["next_cursor"].clone();
    let (next, _) = client.tool("inspect", next);
    assert_ne!(next["rows"], first["rows"]);
    let (restarted, _) = client.tool("inspect", base);
    assert_eq!(restarted, first);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn drc_page_cursor_stays_attached_to_its_revision() {
    let dir = temporary("drc-pages");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let first = engine
        .call("inspect", json!({"view":"drc_findings","page":{"limit":1}}))
        .unwrap();
    let token = first["next_cursor"].as_str().unwrap();
    let next = engine
        .call(
            "inspect",
            json!({"view":"drc_findings","page":{"limit":1,"cursor":token}}),
        )
        .unwrap();
    assert_eq!(next["revision"], 1);
    assert_ne!(next["rows"], first["rows"]);
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":2.0}]}),
        )
        .unwrap();
    let failure = engine
        .call(
            "inspect",
            json!({"view":"drc_findings","page":{"limit":1,"cursor":token}}),
        )
        .unwrap_err();
    let failure: Value = serde_json::from_str(&failure.to_string()).unwrap();
    assert_eq!(failure["code"], "stale_cursor");
    let pinned = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"drc_findings","page":{"limit":1,"cursor":token}}),
        )
        .unwrap();
    assert_eq!(pinned, next);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn component_inspection_returns_only_requested_fields() {
    let dir = temporary("inspection-fields");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"components","fields":["reference","side"]}),
        )
        .unwrap();
    assert_eq!(result["rows"][0], json!({"reference":"C1","side":"top"}));
    let error = engine
        .call(
            "inspect",
            json!({"view":"components","fields":["source_file"]}),
        )
        .unwrap_err();
    let error: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(error["field"], "fields");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inspection_size_matches_compact_serialization() {
    let dir = temporary("inspection-size");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let mut result = engine
        .call(
            "inspect",
            json!({"view":"components","estimate_bytes":true}),
        )
        .unwrap();
    let size = result
        .as_object_mut()
        .unwrap()
        .remove("serialized_bytes")
        .unwrap();
    assert_eq!(size, serde_json::to_vec(&result).unwrap().len());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_inspection_references_the_configured_artifact_directory() {
    let dir = temporary("inspection-artifact");
    let artifacts = dir.join("output");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(artifacts.clone()));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let reply = engine
        .call("inspect", json!({"view":"components","inline_bytes":256}))
        .unwrap();
    let inline = engine
        .call("inspect", json!({"view":"components"}))
        .unwrap();
    assert!(reply.get("rows").is_none());
    let report = std::path::PathBuf::from(reply["report"].as_str().unwrap());
    assert!(report.starts_with(artifacts.canonicalize().unwrap()));
    let recorded = std::fs::read(report).unwrap();
    assert_eq!(reply["serialized_bytes"], recorded.len());
    assert_eq!(recorded, serde_json::to_vec(&inline).unwrap());
    let rows: Value = serde_json::from_slice(&recorded).unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 6);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn apply_fingerprints_bind_the_exact_previewed_edits_and_catalogs() {
    let dir = temporary("dry-run-fingerprint");
    let project = dir.join("board.etch");
    let catalog = dir.join("catalog.json");
    std::fs::write(&catalog, "{}").unwrap();
    let engine = etchline::engine::Engine::new(&project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    let changes = json!([{"op":"outline","min":[0,0],"max":[10,10]}]);
    let preview = || {
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":changes,"dry_run":true}),
            )
            .unwrap()
    };
    let fingerprint = preview()["fingerprint"].clone();
    let changed = engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[12,10]}],
        "fingerprint":fingerprint}),
        )
        .unwrap_err();
    assert!(changed.to_string().contains("stale_fingerprint"));
    std::fs::write(&catalog, "{}\n").unwrap();
    let drift = engine
        .call(
            "apply",
            json!({"revision":0,"edits":changes,"fingerprint":fingerprint}),
        )
        .unwrap_err();
    assert!(drift.to_string().contains("stale_fingerprint"));
    assert!(!project.exists());
    let result = engine
        .call(
            "apply",
            json!({"revision":0,"edits":changes,"fingerprint":preview()["fingerprint"]}),
        )
        .unwrap();
    assert_eq!(result["revision"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn offline_replay_emits_portable_artifact_references() {
    let dir = temporary("mcp-replay");
    let result = Command::new(BIN)
        .arg("replay")
        .arg(dir.join("board.etch"))
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fixtures/mcp-replay.jsonl"
        ))
        .arg(dir.join("artifacts"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(output.lines().count(), 2);
    assert!(output.contains("$ARTIFACTS/drc-r1.json"), "{output}");
    assert!(!output.contains(dir.to_str().unwrap()), "{output}");
    assert!(dir.join("artifacts/drc-r1.json").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_and_mcp_reject_the_same_batch_and_recover_on_retry() {
    let dir = temporary("parity-retry");
    let project = dir.join("board.etch");
    let batch = dir.join("batch.json");
    let mut client = mcp::Session::spawn(BIN, &project, &dir.join("artifacts"), None);
    let valid = json!([{"op":"outline","min":[0,0],"max":[10,10]}]);
    client.tool("apply", json!({"revision":0,"edits":valid}));
    let snapshot = std::fs::read(&project).unwrap();
    let invalid = json!([{"op":"board_profile","outer":[[0,0],[5,"broken"],[5,5],[0,5]]}]);
    for (revision, edits) in [(0, &valid), (1, &invalid)] {
        std::fs::write(&batch, serde_json::to_vec(edits).unwrap()).unwrap();
        let cli = Command::new(BIN)
            .arg("apply")
            .arg(&project)
            .arg(revision.to_string())
            .arg(&batch)
            .output()
            .unwrap();
        assert!(!cli.status.success());
        let cli: Value = serde_json::from_slice(&cli.stderr).unwrap();
        let (tool, _) = client.request(
            "tools/call",
            json!({"name":"apply","arguments":{"revision":revision,"edits":edits}}),
        );
        assert_eq!(tool["isError"], true);
        let mcp: Value =
            serde_json::from_str(tool["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(mcp, cli);
        assert_eq!(std::fs::read(&project).unwrap(), snapshot);
    }
    let (retry, _) = client.tool(
        "apply",
        json!({"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":2.0}]}),
    );
    assert_eq!(retry["revision"], 2);
    std::fs::write(&batch, serde_json::to_vec(&valid).unwrap()).unwrap();
    let result = Command::new(BIN)
        .arg("apply")
        .arg(&project)
        .arg("2")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discovery_token_cost_by_operation() {
    let dir = temporary("discovery-token-metrics");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut compact = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let mut full =
        mcp::Session::spawn_with_args(BIN, &project, &artifacts, None, &["--full-schema"]);
    let tokenizer = tiktoken_rs::cl100k_base().unwrap();
    let count = |value: &Value| tokenizer.encode_ordinary(&value.to_string()).len();
    let (compact_schema, _) = compact.request("tools/list", json!({}));
    let (full_schema, _) = full.request("tools/list", json!({}));
    for operation in full_schema["tools"].as_array().unwrap() {
        let name = &operation["name"];
        let corresponding = compact_schema["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| &tool["name"] == name);
        let (help, _) = compact.tool(
            "inspect",
            json!({"topic":format!("tool:{}",name.as_str().unwrap())}),
        );
        let compact_tokens = corresponding.map_or(0, count);
        let full_tokens = count(operation);
        let delta = full_tokens as i64 - compact_tokens as i64;
        println!(
            "{}",
            json!({"operation":name,"compact_tokens":compact_tokens,"full_tokens":full_tokens,
            "full_minus_compact":delta,"help_tokens":count(&help)})
        );
    }
    let cli = Command::new(BIN).arg("--help").output().unwrap();
    assert!(cli.status.success());
    println!(
        "{}",
        json!({"cli_help_tokens":tokenizer.encode_ordinary(&String::from_utf8_lossy(&cli.stdout)).len()})
    );
    assert!(count(&compact_schema) < count(&full_schema));
    compact.close();
    full.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_reports_affected_objects_for_each_requested_revision() {
    use etchline::model::{
        ChangeRequestAffectedObjects, ChangeRequestIdentity, ChangeRequestObject,
    };
    use etchline::project::with_project;

    let dir = temporary("eco-affected-objects");
    let project_path = dir.join("board.etch");
    let owner = ChangeRequestIdentity {
        board_id: "controller".into(),
        request_key: "R7".into(),
    };
    with_project(&project_path, true, |project| {
        project.apply(0, |board| {
            board.change_request_identities.push(owner.clone());
            board
                .change_request_affected_objects
                .push(ChangeRequestAffectedObjects {
                    owner,
                    objects: [ChangeRequestObject::Net("RESET".into())].into(),
                });
            Ok(())
        })?;
        project.apply(1, |board| {
            board.change_request_affected_objects[0]
                .objects
                .insert(ChangeRequestObject::Net("CLK".into()));
            Ok(())
        })
    })
    .unwrap();

    let before = std::fs::read(&project_path).unwrap();
    let mut session = mcp::Session::spawn(BIN, &project_path, &dir.join("artifacts"), None);
    for (revision, expected) in [
        (1, json!([{"kind":"net","id":"RESET"}])),
        (
            2,
            json!([{"kind":"net","id":"CLK"},{"kind":"net","id":"RESET"}]),
        ),
    ] {
        let (reply, _) = session.tool(
            "tx",
            json!({
                "action":"change_request_affected_objects",
                "revision":revision,
                "board_id":"controller",
                "request_key":"R7",
            }),
        );
        assert_eq!(
            reply,
            json!({
                "revision":revision,
                "board_id":"controller",
                "request_key":"R7",
                "affected_objects":expected,
            })
        );
    }
    assert_eq!(std::fs::read(&project_path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_reports_branch_origins_for_each_requested_revision() {
    use etchline::model::BranchOrigin;
    use etchline::project::with_project;

    let dir = temporary("branch-origins");
    let project_path = dir.join("board.etch");
    let digest = with_project(&project_path, true, |project| {
        let digest = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(project.board(0)?)?)
        );
        project.apply(0, |board| {
            board.branch_origins.push(BranchOrigin {
                branch_id: "initial".into(),
                origin_revision: 0,
                origin_snapshot_sha256: digest.clone(),
            });
            Ok(())
        })?;
        project.apply(1, |board| {
            board.branch_origins[0].branch_id = "renamed".into();
            Ok(())
        })?;
        Ok(digest)
    })
    .unwrap();

    let before = std::fs::read(&project_path).unwrap();
    let mut session = mcp::Session::spawn(BIN, &project_path, &dir.join("artifacts"), None);
    for (revision, branch_id) in [(1, "initial"), (2, "renamed")] {
        let (actual, _) =
            session.tool("tx", json!({"action":"branch_origins","revision":revision}));
        assert_eq!(
            actual,
            json!({
                "revision": revision,
                "branch_origins": [{
                    "origin": {"branch_id":branch_id,"origin_revision":0,"origin_snapshot_sha256":digest},
                    "verified": true,
                }],
            })
        );
    }
    assert_eq!(std::fs::read(&project_path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_pin_reconnect_reports_follow_the_requested_revision() {
    use etchline::model::{PinReconnectMatch, edit};
    use etchline::project::with_project;

    let dir = temporary("pin-reconnect");
    let path = dir.join("board.etch");
    with_project(&path, true, |project| {
        let apply = |board: &mut etchline::model::Board, operations: Vec<Value>| {
            for operation in operations {
                edit(board, serde_json::from_value(operation)?, etchline::parts::get)?;
            }
            Ok(())
        };
        project.apply(0, |board| apply(board, vec![
            json!({"op":"footprint","id":"TEST-PIN4","revision":1,"description":"Pin fixture","source":"Test","pads":{"4":{"at":[0,0],"diameter":1}}}),
            json!({"op":"place","id":"U1","part":"TEST-PIN4","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
            json!({"op":"connect_pins","net":"ORIGINAL","pins":["U1.4"]}),
        ]))?;
        project.apply(1, |board| apply(board, vec![
            json!({"op":"disconnect_pins","net":"ORIGINAL","pins":["U1.4"]}),
            json!({"op":"connect_pins","net":"LEFT","pins":["U1.4"]}),
        ]))?;
        project.undo(2)?;
        project.apply(3, |board| {
            apply(board, vec![
                json!({"op":"disconnect_pins","net":"ORIGINAL","pins":["U1.4"]}),
                json!({"op":"connect_pins","net":"RIGHT","pins":["U1.4"]}),
            ])?;
            board.pin_reconnect_matches.push(PinReconnectMatch {
                match_id: "input-four".into(), ancestor_revision: 1, left_revision: 2,
                right_revision: 4, ancestor_pin: "U1.4".into(), left_pin: "U1.4".into(),
                right_pin: "U1.4".into(),
            });
            Ok(())
        })?;
        project.apply(4, |board| {
            board.pin_reconnect_matches[0].right_revision = 3;
            Ok(())
        })
    }).unwrap();
    let mut fixture: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // Place the restored branch fixture directly under the original ancestor.
    fixture["revisions"][3]["parent"] = json!(1);
    std::fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();

    let before = std::fs::read(&path).unwrap();
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let report = |session: &mut mcp::Session, revision| {
        session
            .tool(
                "tx",
                json!({"action":"pin_reconnect","revision":revision,"match_id":"input-four"}),
            )
            .0
    };
    let conflict = report(&mut session, 4);
    let one_side = report(&mut session, 5);
    assert_eq!(conflict["revision"], 4);
    assert_eq!(conflict["outcome"], "conflicting_reconnects");
    assert_eq!(conflict["right_net"], "RIGHT");
    assert_eq!(one_side["revision"], 5);
    assert_eq!(one_side["right_net"], "ORIGINAL");
    assert_eq!(one_side["outcome"], "reconnected_left");
    assert_eq!(one_side["proposed_net"], "LEFT");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_trace_replacement_reports_follow_the_requested_revision() {
    use etchline::model::{Board, Side, TraceReplacementMatch, Track, TrackLayer};
    use etchline::project::with_project;

    let dir = temporary("trace-replacement");
    let path = dir.join("board.etch");
    let replace_track = |board: &mut Board, id: &str, end| {
        let mut track = board.tracks.remove("original").unwrap();
        track.b = end;
        board.tracks.insert(id.into(), track);
    };
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.nets.insert("SIGNAL".into(), Default::default());
            board.tracks.insert(
                "original".into(),
                Track {
                    a: [1000, 1000],
                    b: [6000, 1000],
                    arc: None,
                    taper_end_width_um: None,
                    layer: TrackLayer::Outer { side: Side::Top },
                    width: 200,
                    net: "SIGNAL".into(),
                },
            );
            Ok(())
        })?;
        project.apply(1, |board| {
            replace_track(board, "left", [6000, 1200]);
            Ok(())
        })?;
        project.undo(2)?;
        project.apply(3, |board| {
            replace_track(board, "right", [6000, 800]);
            board.trace_replacement_matches.push(TraceReplacementMatch {
                match_id: "signal-edit".into(),
                ancestor_revision: 1,
                left_revision: 2,
                right_revision: 4,
                ancestor_segment: "original".into(),
                left_segment: Some("left".into()),
                right_segment: Some("right".into()),
            });
            Ok(())
        })?;
        project.apply(4, |board| {
            let record = &mut board.trace_replacement_matches[0];
            record.right_revision = 3;
            record.right_segment = Some("original".into());
            Ok(())
        })
    })
    .unwrap();
    let mut fixture: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    fixture["revisions"][3]["parent"] = json!(1);
    std::fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();

    let before = std::fs::read(&path).unwrap();
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let report = |session: &mut mcp::Session, revision| {
        session
            .tool(
                "tx",
                json!({"action":"trace_replacement","revision":revision,"match_id":"signal-edit"}),
            )
            .0
    };
    let conflict = report(&mut session, 4);
    let proposal = report(&mut session, 5);
    assert_eq!(conflict["revision"], 4);
    assert_eq!(conflict["outcome"], "conflicting_replacements");
    assert_eq!(conflict["right_track"]["b"], json!([6000, 800]));
    assert_eq!(proposal["revision"], 5);
    assert_eq!(proposal["outcome"], "replace_from_left");
    assert_eq!(proposal["proposed_track"]["b"], json!([6000, 1200]));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_quorum_reports_expose_each_revision_policy() {
    use etchline::model::{ApprovalQuorum, DisciplineApproval, ReviewerAssignment};
    use etchline::project::with_project;

    let dir = temporary("approval-quorum");
    let path = dir.join("board.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.reviewer_assignments.push(ReviewerAssignment {
                package_id: "pilot".into(),
                reviewer_id: "jo".into(),
                disciplines: ["electrical".into(), "manufacturing".into()].into(),
            });
            board.approval_quorums.push(ApprovalQuorum {
                package_id: "pilot".into(),
                required: [("electrical".into(), 1), ("manufacturing".into(), 1)].into(),
                approvals: [DisciplineApproval {
                    discipline: "electrical".into(),
                    reviewer_id: "jo".into(),
                }]
                .into(),
            });
            Ok(())
        })?;
        project.apply(1, |board| {
            board.approval_quorums[0]
                .required
                .insert("manufacturing".into(), 2);
            Ok(())
        })
    })
    .unwrap();

    let before = std::fs::read(&path).unwrap();
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    for (revision, threshold) in [(1, 1), (2, 2)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"approval_quorum","revision":revision,"package_id":"pilot",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["package_id"], "pilot");
        assert_eq!(report["pending_disciplines"], json!(["manufacturing"]));
        assert_eq!(report["reviews"][1]["required"], threshold);
        assert_eq!(report["reviews"][1]["pending"], threshold);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_block_parameter_report_follows_the_selected_revision() {
    let dir = temporary("block-parameters");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let parameter = |default| {
        json!({"op":"set_sheet_template_parameters","id":"divider",
        "parameters":{"resistance":{"unit":"ohm","default":default}}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"define_sheet_template","id":"divider","name":"Divider"}, parameter(10000),
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[parameter(22000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, default) in [(1, 10000), (2, 22000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"block_parameters","revision":revision,"template_id":"divider",
            }),
        );
        assert_eq!(
            report,
            json!({
                "revision":revision,"template_id":"divider",
                "parameters":{"resistance":{"unit":"ohm","default":default}},
            })
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_parameter_migration_reports_the_overrides_at_each_revision() {
    let dir = temporary("parameter-migration");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let migration = |value| {
        json!({"op":"set_block_parameter_migration","id":"upgrade","migration":{
            "source_template":"old","target_template":"new","renames":{"r":"resistance"},"overrides":{"r":value}
        }})
    };
    session.tool("apply", json!({"revision":0,"edits":[
        {"op":"define_sheet_template","id":"old","name":"Old"},
        {"op":"define_sheet_template","id":"new","name":"New"},
        {"op":"set_sheet_template_parameters","id":"old","parameters":{"r":{"unit":"ohm","default":10000}}},
        {"op":"set_sheet_template_parameters","id":"new","parameters":{"resistance":{"unit":"ohm","default":10000}}},
        migration(15000),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[migration(20000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, value) in [(1, 15000), (2, 20000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"block_parameter_migration","revision":revision,"migration_id":"upgrade",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["migration_id"], "upgrade");
        assert_eq!(report["ready"], true);
        assert_eq!(report["migration"]["overrides"], json!({"r":value}));
        assert_eq!(report["proposed_overrides"], json!({"resistance":value}));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_sparse_bus_reports_holes_for_the_requested_revision() {
    let dir = temporary("sparse-bus");
    let path = dir.join("bus.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"define_bus_range","id":"status","prefix":"S","first":0,"last":3},
            {"op":"set_sparse_bus_members","id":"status","members":{"0":"ready","3":"fault"}},
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[
        {"op":"set_sparse_bus_members","id":"status","members":{"0":"ready","2":"busy","3":"fault"}},
    ]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, members, holes) in [
        (1, json!(["ready", null, null, "fault"]), json!([1, 2])),
        (2, json!(["ready", null, "busy", "fault"]), json!([1])),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"bus_sparse_members","revision":revision,"bus_id":"status",
            }),
        );
        assert_eq!(
            report,
            json!({"revision":revision,"bus_id":"status","indices":[0,1,2,3],"members":members,"holes":holes})
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_configuration_pin_reports_are_revision_scoped() {
    let dir = temporary("configuration-pins");
    let path = dir.join("plan.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    for (revision, requested_use) in [(0, "gpio"), (1, "configuration")] {
        session.tool(
            "apply",
            json!({"revision":revision,"edits":[{
                "op":"set_configuration_pin","device":"FPGA1","pin":"A3",
                "reservation":{"reserved_for":"boot","requested_use":requested_use},
            }]}),
        );
    }
    let before = std::fs::read(&path).unwrap();
    for (revision, requested_use, outcome) in [
        (1, "gpio", "reserved_pin"),
        (2, "configuration", "configuration_use"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"configuration_pin","revision":revision,"device":"FPGA1","pin":"A3",
            }),
        );
        assert_eq!(
            report,
            json!({
                "revision":revision,"device":"FPGA1","pin":"A3",
                "reservation":{"reserved_for":"boot","requested_use":requested_use},"outcome":outcome,
            })
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_firmware_polarity_reports_follow_each_revision() {
    let dir = temporary("firmware-polarity");
    let path = dir.join("map.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    session.tool("apply", json!({"revision":0,"edits":[
        {"op":"set_firmware_gpio_map","id":"control","map":{"device":"MCU1","signals":{"reset-n":"A3"}}},
        {"op":"set_firmware_signal_polarity","map_id":"control","signal":"reset-n","polarity":"active_low"},
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[
        {"op":"set_firmware_signal_polarity","map_id":"control","signal":"reset-n","polarity":"active_high"},
    ]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, polarity, assert_level) in [(1, "active_low", 0), (2, "active_high", 1)] {
        let (report, _) = session.tool("tx", json!({
            "action":"firmware_signal_polarity","revision":revision,"map_id":"control","signal":"reset-n",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["map_id"], "control");
        assert_eq!(report["pin"], "A3");
        assert_eq!(report["polarity"], polarity);
        assert_eq!(report["assert_level"], assert_level);
        assert_eq!(
            report["macros"][0],
            format!("#define GPIO_RESET_N_ASSERT_LEVEL {assert_level}")
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_rail_settling_report_follows_the_selected_revision() {
    let dir = temporary("rail-settling");
    let path = dir.join("sequence.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_rail_enable_dependencies","id":"boot","enable_dependencies":{
                "core":[],"consumer":["core"],
            }},
            {"op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":5000}},
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":7500}},
        ]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, wait) in [(1, 5000), (2, 7500)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"rail_settling","revision":revision,"sequence_id":"boot",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["sequence_id"], "boot");
        assert_eq!(report["rails"][0]["stable_us"], wait);
        assert_eq!(report["rails"][1]["rail"], "consumer");
        assert_eq!(report["rails"][1]["enable_us"], wait);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_duty_profile_reports_the_requested_revisions_average() {
    let dir = temporary("power-duty");
    let path = dir.join("budget.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    session.tool("apply", json!({"revision":0,"edits":[
        {"op":"set_power_operating_mode","budget_id":"main","mode_id":"tx","mode":{"currents_ua":{"radio":20000}}},
        {"op":"set_power_duty_profile","budget_id":"main","id":"routine","profile":{"mode_ppm":{"tx":500000}}},
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[
        {"op":"set_power_duty_profile","budget_id":"main","id":"routine","profile":{"mode_ppm":{"tx":250000}}},
    ]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, average, duty) in [(1, 10000, 500000), (2, 5000, 250000)] {
        let (report, _) = session.tool("tx", json!({
            "action":"power_duty_profile","revision":revision,"budget_id":"main","duty_profile_id":"routine",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["profile_id"], "routine");
        assert_eq!(report["average_ua"], average);
        assert_eq!(report["contributions"][0]["duty_ppm"], duty);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_battery_standby_reports_each_revisions_quiescent_draw() {
    let dir = temporary("battery-standby");
    let path = dir.join("battery.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_battery_capacity","id":"main","capacity":{
                "nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":800000,
            }},
            {"op":"set_battery_standby_load","battery_id":"main","id":"converter",
                "load":{"enabled":false,"enabled_input_ua":1500,"disabled_quiescent_ua":140}},
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"set_battery_standby_load","battery_id":"main","id":"converter",
                "load":{"enabled":false,"enabled_input_ua":1500,"disabled_quiescent_ua":250}},
        ]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, draw) in [(1, 140), (2, 250)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"battery_standby_drain","revision":revision,"battery_id":"main",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["battery_id"], "main");
        assert_eq!(report["total_ua"], draw);
        assert_eq!(report["loads"][0]["input_ua"], draw);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_dc_parallel_group_resistance_follows_the_requested_revision() {
    let dir = temporary("parallel-dc");
    let path = dir.join("network.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let branch = |id, length| {
        json!({
            "op":"set_dc_copper_branch","network_id":"source","id":id,"branch":{
                "from":"supply","to":"load","length_um":length,"width_um":1000,
                "thickness_um":20,"resistivity_nano_ohm_m":20,
            },
        })
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            branch("first",10000),branch("second",10000),
            json!({"op":"set_dc_parallel_group","network_id":"source","id":"shared",
                "group":{"branches":["first","second"]}}),
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[branch("first",20000),branch("second",20000)]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, equivalent) in [(1, 5000000.0), (2, 10000000.0)] {
        let (report, _) = session.tool("tx", json!({
            "action":"dc_parallel_group","revision":revision,"network_id":"source","group_id":"shared",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["network_id"], "source");
        assert_eq!(report["group_id"], "shared");
        assert_eq!(report["equivalent_nano_ohms"].as_f64(), Some(equivalent));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_dc_fixed_current_solutions_follow_the_requested_revision() {
    let dir = temporary("dc-fixed");
    let path = dir.join("network.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let branch = |id, to, length| {
        json!({
            "op":"set_dc_copper_branch","network_id":"main","id":id,"branch":{
                "from":"supply","to":to,"length_um":length,"width_um":1000,
                "thickness_um":20,"resistivity_nano_ohm_m":20,
            },
        })
    };
    let study = |draw| {
        json!({"op":"set_dc_fixed_current_study","network_id":"main","id":"loaded",
        "study":{"selection_id":"refs","sinks_ua":{"load":draw}}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            branch("feed","load",100000),branch("shunt","ground",1000000),
            json!({"op":"set_dc_island_study","network_id":"main","id":"power",
                "study":{"source_potentials_uv":{"supply":1000000}}}),
            json!({"op":"set_dc_reference_selection","network_id":"main","id":"refs",
                "selection":{"study_id":"power","reference_nodes":["ground"]}}),
            study(1000000),
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[study(500000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, load_uv) in [(1, 900000.0), (2, 950000.0)] {
        let (report, _) = session.tool("tx", json!({
            "action":"dc_fixed_current","revision":revision,"network_id":"main","study_id":"loaded",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["study_id"], "loaded");
        let voltage = report["operating_point"]["node_voltages_uv"]["load"]
            .as_f64()
            .unwrap();
        assert!((voltage - load_uv).abs() < 0.001, "{voltage}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_thermal_reports_the_ambient_scenario_at_each_revision() {
    let dir = temporary("thermal-ambient");
    let path = dir.join("thermal.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let scenario = |ambient_millic| {
        json!({"op":"set_thermal_ambient_scenario","id":"outdoor",
        "scenario":{"loss_id":"regulator","ambient_millic":ambient_millic,
            "junction_to_ambient_mk_per_w":45000}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            json!({"op":"set_thermal_component_loss","id":"regulator",
                "loss":{"component":"U1","input_uw":3000000,"output_uw":2000000}}),
            scenario(25000),
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[scenario(35000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, ambient, junction) in [(1, 25000, 70000), (2, 35000, 80000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"thermal_ambient","revision":revision,"scenario_id":"outdoor",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["scenario_id"], "outdoor");
        assert_eq!(report["scenario"]["ambient_millic"], ambient);
        assert_eq!(report["junction_millic"], junction);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_spice_terminal_report_identifies_the_requested_binding_revision() {
    let dir = temporary("spice-terminals");
    let path = dir.join("circuit.etch");
    std::fs::write(dir.join("model.lib"), ".subckt Demo A B OUT\n.ends\n").unwrap();
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let binding = |terminals| {
        json!({"op":"set_spice_subcircuit_binding","id":"U1",
        "binding":{"model_id":"amp","subcircuit":"Demo","terminals":terminals}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_spice_local_model_file","id":"amp","model":{"relative_path":"model.lib"}},
            binding(["A","B","OUT"]),
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[binding(["B","A","OUT"])]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, outcome, first) in [(1, "matches", "A"), (2, "terminal_order_mismatch", "B")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"spice_subcircuit","revision":revision,"binding_id":"U1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["binding_id"], "U1");
        assert_eq!(report["declared_terminals"], json!(["A", "B", "OUT"]));
        assert_eq!(report["binding"]["terminals"][0], first);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_spice_passive_value_report_selects_the_requested_revision() {
    let dir = temporary("spice-passive-values");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let record = |exponent| {
        json!({"op":"set_spice_passive_value","component":"R1",
        "value":{"kind":"resistance","coefficient":1,"decimal_exponent":exponent}})
    };
    session.tool("apply", json!({"revision":0,"edits":[record(-3)]}));
    session.tool("apply", json!({"revision":1,"edits":[record(6)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, value) in [(1, "1e-3"), (2, "1e6")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"spice_passive_value","revision":revision,"component":"R1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["component"], "R1");
        assert_eq!(report["spice_value"], value);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_ac_decade_grid_uses_the_requested_revision() {
    let dir = temporary("experiment-ac");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let record = |stop| {
        json!({"op":"set_ac_decades","id":"frequency",
        "sweep":{"start_mhz":1_000,"stop_mhz":stop,"points_per_decade":1}})
    };
    session.tool("apply", json!({"revision":0,"edits":[record(10_000)]}));
    session.tool("apply", json!({"revision":1,"edits":[record(100_000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, expected) in [
        (1, json!([1_000, 10_000])),
        (2, json!([1_000, 10_000, 100_000])),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"experiment_ac_decades","revision":revision,"sweep_id":"frequency",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["sweep_id"], "frequency");
        assert_eq!(report["points_mhz"], expected);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_waveform_crossings_observe_each_selected_revision() {
    let dir = temporary("waveform-crossings");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let crossing = |threshold| {
        json!({"op":"set_waveform_crossing","id":"edge",
        "crossing":{"trace_id":"rail","threshold_uv":threshold,"edge":"rising"}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_voltage_trace","id":"rail","trace":{"unit":"V","samples":[
                {"time_ns":0,"value":0},{"time_ns":10,"value":1},
            ]}},
            crossing(250_000),
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[crossing(750_000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, threshold, time_ps) in [(1, 250_000, 2500), (2, 750_000, 7500)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"waveform_crossing","revision":revision,"crossing_id":"edge",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["trace_id"], "rail");
        assert_eq!(report["crossing_id"], "edge");
        assert_eq!(report["threshold_uv"], threshold);
        assert_eq!(report["times_ps"], json!([time_ps]));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_correlated_tolerances_report_values_from_each_revision() {
    let dir = temporary("correlated-tolerances");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let member = |name| {
        json!({"op":"set_component_tolerance","component":name,
        "range":{"unit":"microohm","nominal":100_000_000,"tolerance_ppm":50_000}})
    };
    let variation = |position| {
        json!({"op":"set_correlated_tolerance","id":"matched",
        "variation":{"members":["R1","R2"],"position_ppm":position}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[member("R1"),member("R2"),variation(500_000)]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[variation(-500_000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, position, value) in [(1, 500_000, 102_500_000), (2, -500_000, 97_500_000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"correlated_tolerance","revision":revision,"variation_id":"matched",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["variation_id"], "matched");
        assert_eq!(report["position_ppm"], position);
        assert_eq!(report["members"][0]["value"], value);
        assert_eq!(report["members"][1]["value"], value);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_clock_divider_reports_follow_the_requested_revision() {
    let dir = temporary("clock-divider");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let divider = |factor| {
        json!({"op":"set_clock_divider_chain","id":"processor",
        "chain":{"source_id":"reference","stages":[{"id":"prescale","divide_by":factor}]}})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"set_clock_source","id":"reference","source":{"oscillator":"Y1","frequency_hz":24_000_000,"buffers":[]}},
        divider(4),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[divider(3)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, factor, frequency) in [(1, 4, 6_000_000), (2, 3, 8_000_000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"clock_divider_chain","revision":revision,"chain_id":"processor",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["chain_id"], "processor");
        assert_eq!(report["stages"][0]["divide_by"], factor);
        assert_eq!(report["stages"][0]["frequency_hz"], frequency);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_channel_package_skew_reports_follow_the_requested_revision() {
    let dir = temporary("channel-skew");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let package = |skew| {
        json!({"op":"set_channel_package_skew","id":"packages",
        "package":{"pair_id":"lane","offsets_fs":{"U1":400,"U2":skew}}})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"DP","pads":["P.POS"]},
        {"op":"connect","net":"DN","pads":["P.GND"]},
        {"op":"differential_pair","id":"lane","nets":["DP","DN"],"spacing_mm":0.3,"width_mm":0.2},
        package(-400),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[package(-250)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, skew, total) in [(1, -400, 0), (2, -250, 150)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"channel_package_skew","revision":revision,"record_id":"packages",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["pair_id"], "lane");
        assert_eq!(report["offsets_fs"]["U2"], skew);
        assert_eq!(report["total_skew_fs"], total);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_flex_layer_availability_follows_the_requested_revision() {
    let dir = temporary("flex-availability");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let availability = |layers: &[&str]| {
        json!({"op":"set_flex_layer_availability","id":"seam",
        "availability":{"region_id":"hinge","seam":"left","flex_layers":layers}})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_flex_region","id":"hinge","bounds_mm":{"min":[5,3],"max":[15,8]},
                "bend_zone_mm":{"min":[8,3],"max":[12,8]}},
            {"op":"set_copper_layers","inner":["inner1"]},
            availability(&["top","bottom"]),
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[availability(&["top","inner1","bottom"])]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, continues) in [(1, false), (2, true)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"flex_layer_availability","revision":revision,"availability_id":"seam",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["region_id"], "hinge");
        assert_eq!(report["layers"][1]["layer"], "inner1");
        assert_eq!(report["layers"][1]["continues_into_flex"], continues);
        assert_eq!(report["layers"][1]["terminates_at_um"].is_null(), continues);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_signed_fold_pose_reports_follow_the_selected_revision() {
    let dir = temporary("fold-pose");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let pose = |angle| {
        json!({"op":"set_fold_pose","id":"folded","pose":{
            "graph_id":"assembly","angles_mdeg":{"tab":angle},
            "markers":{"tip":{"hinge_id":"tab","flat_um":[13000,5000,0]}},
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"set_flex_region","id":"hinge","bounds_mm":{"min":[5,3],"max":[15,8]},
            "bend_zone_mm":{"min":[8,3],"max":[12,8]}},
        {"op":"set_flex_bend_axis","id":"axis","region_id":"hinge","endpoints_mm":[[11,3],[11,8]]},
        {"op":"set_fold_hinge_graph","id":"assembly","graph":{"hinges":{"tab":{"bend_axis_id":"axis"}}}},
        pose(90_000),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[pose(-90_000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, angle, height) in [(1, 90_000, -2000), (2, -90_000, 2000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"fold_pose","revision":revision,"pose_id":"folded",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["pose_id"], "folded");
        assert_eq!(report["angles_mdeg"]["tab"], angle);
        assert_eq!(
            report["markers"][0]["folded_um"],
            json!([11000, 5000, height])
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_hdi_laser_entry_reports_follow_the_selected_revision() {
    let dir = temporary("hdi-laser-entry");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let drill = |entry| {
        json!({"op":"set_hdi_laser_drill","id":"hole","drill":{
            "plan_id":"build","stage_id":"outer","entry_layer":entry,"span":{"from":"top","to":"core-a"},
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"set_copper_layers","inner":["core-a","core-b"]},
        {"op":"set_hdi_lamination_plan","id":"build","plan":{"stages":[
            {"id":"outer","present_layers":["top","core-a","core-b","bottom"],"buried_spans":{}},
        ]}},
        drill("top"),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[drill("core-a")]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, entry, outcome) in [
        (1, "top", "blind_entry_exposed"),
        (2, "core-a", "entry_not_exposed"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"hdi_laser_drill","revision":revision,"drill_id":"hole",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["drill_id"], "hole");
        assert_eq!(report["inputs"]["entry_layer"], entry);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_coupon_impedance_witness_reports_follow_the_selected_revision() {
    let dir = temporary("coupon-witness");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let witness = |origin| {
        json!({"op":"set_coupon_impedance_witness","id":"trace","rail_id":"north",
        "coupon_id":"witness","source_track_id":"source","origin_mm":origin})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,10]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
        {"op":"set_copper_layers","inner":["inner1"]},
        {"op":"inner_track","id":"source","net":"SIGNAL","layer":"inner1","from":[1,1],"to":[5,1],"width":0.23},
        {"op":"set_coupon_rail","id":"north","reserved":true,
            "bounds_mm":{"min":[0,12],"max":[20,16]},
            "coupons_mm":{"witness":{"min":[2,13],"max":[10,15]}}},
        witness([3,14]),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[witness([4,14])]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, x) in [(1, 3000), (2, 4000)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"coupon_impedance_witness","revision":revision,"witness_id":"trace",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["inputs"]["source_track_id"], "source");
        assert_eq!(report["layer"], "inner1");
        assert_eq!(report["witness_trace"]["a"], json!([x, 14000]));
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_panel_serial_reports_follow_revision_without_reassigning_rotated_cells() {
    let dir = temporary("panel-serial");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let mapping = |rotation| {
        json!({"op":"set_panel_serial_mapping","id":"panel-a","panel":{
            "batch_id":"pilot","rows":1,"columns":2,"rotations_deg":{"R01C02":rotation},
            "slots":{"R01C01":0,"R01C02":1},
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[10,10]},
        {"op":"set_board_serial_batch","id":"pilot","batch":{"prefix":"LOT","first":7,"count":3,"minimum_width":5}},
        mapping(0),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[mapping(180)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, rotation) in [(1, 0), (2, 180)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"panel_serial_mapping","revision":revision,"mapping_id":"panel-a",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["mapping_id"], "panel-a");
        assert_eq!(report["cells"][1]["cell_id"], "R01C02");
        assert_eq!(report["cells"][1]["rotation_deg"], rotation);
        assert_eq!(report["cells"][1]["serial"], "LOT-00008");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_probe_tip_clearance_uses_each_requested_revision() {
    let dir = temporary("probe-tip");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let check = |diameter_um| {
        json!({"op":"set_probe_tip_check","id":"power-tip","check":{
            "pad":"P1.POS","side":"top","diameter_um":diameter_um,
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        check(4000),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[check(500)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, diameter, outcome) in [(1, 4000, "overlap"), (2, 500, "clear")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"probe_tip_clearance","revision":revision,"check_id":"power-tip",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["check_id"], "power-tip");
        assert_eq!(report["inputs"]["diameter_um"], diameter);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_fixture_spring_travel_reports_each_requested_revision() {
    let dir = temporary("fixture-spring");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let check = |free_height_um| {
        json!({"op":"set_fixture_spring_check","id":"spring-P1","check":{
            "pad":"P1.POS","free_height_um":free_height_um,"working_height_um":5300,
            "minimum_compression_um":500,"maximum_compression_um":1100,
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        check(5500),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[check(6000)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, height, compression, outcome) in [
        (1, 5500, 200, "under_compressed"),
        (2, 6000, 700, "within_limits"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"fixture_spring_travel","revision":revision,"check_id":"spring-P1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["check_id"], "spring-P1");
        assert_eq!(report["inputs"]["free_height_um"], height);
        assert_eq!(report["compression_um"], compression);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_flying_probe_lift_reports_each_requested_revision() {
    let dir = temporary("flying-lift");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let lift = |minimum_lift_um| {
        json!({"op":"set_flying_probe_lift","id":"traverse","plan":{
            "side":"top","clearance_um":250,"minimum_lift_um":minimum_lift_um,
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        lift(900),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[lift(1500)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, height) in [(1, 900), (2, 1500)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"flying_probe_lift","revision":revision,"plan_id":"traverse",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["plan_id"], "traverse");
        assert_eq!(report["inputs"]["minimum_lift_um"], height);
        assert_eq!(report["modeled_lift_um"], height);
        assert_eq!(report["outcome"], "modeled_clearance");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_boundary_scan_chain_uses_the_requested_device_order() {
    let dir = temporary("boundary-scan-chain");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let chain = |order: [&str; 2]| {
        let devices =
            order.map(|component| json!({"component":component,"tdi_pad":"1","tdo_pad":"2"}));
        json!({"op":"set_boundary_scan_chain","id":"primary","chain":{"devices":devices}})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"place","id":"U2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"SCAN_LINK","pads":["U1.2","U2.1"]},
        chain(["U1","U2"]),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[chain(["U2","U1"])]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, first, connected) in [(1, "U1", true), (2, "U2", false)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"boundary_scan_chain","revision":revision,"chain_id":"primary",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["chain_id"], "primary");
        assert_eq!(report["devices"][0]["component"], first);
        assert_eq!(report["links"][0]["connected"], connected);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_functional_stimulus_limit_reports_each_requested_revision() {
    let dir = temporary("functional-stimulus");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let limit = |requested_mv| {
        json!({"op":"set_functional_stimulus_limit","id":"pilot","limits":{
            "pad":"P1.POS","maximum_mv":3300,"requested_mv":requested_mv,
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        limit(5000),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[limit(3300)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, requested, excess, outcome) in [
        (1, 5000, 1700, "stimulus_blocked"),
        (2, 3300, 0, "stimulus_allowed"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"functional_stimulus_limit","revision":revision,"limit_id":"pilot",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["limit_id"], "pilot");
        assert_eq!(report["inputs"]["requested_mv"], requested);
        assert_eq!(report["excess_mv"], excess);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_calibration_expiry_reports_each_requested_revision() {
    let dir = temporary("calibration-expiry");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let expiry = |measurement_day| {
        json!({"op":"set_calibration_expiry","id":"meter-7","record":{
            "calibration_day":10,"valid_days":30,"measurement_day":measurement_day,
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        expiry(45),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[expiry(40)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, measurement, late, outcome) in [
        (1, 45, 5, "marked_for_review"),
        (2, 40, 0, "calibration_current"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"calibration_expiry","revision":revision,"record_id":"meter-7",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["record_id"], "meter-7");
        assert_eq!(report["inputs"]["measurement_day"], measurement);
        assert_eq!(report["expires_day"], 40);
        assert_eq!(report["days_late"], late);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_line_nozzle_compatibility_reports_each_requested_revision() {
    let dir = temporary("line-nozzle");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let check = |package_size_mm, nozzle_capacity_mm| {
        json!({
            "op":"set_nozzle_compatibility","id":"nozzle-check","record":{
                "package":"qfn-32","nozzle":"nz-01",
                "package_size_mm":package_size_mm,"nozzle_capacity_mm":nozzle_capacity_mm,
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[check(60,12)]}));
    session.tool("apply", json!({"revision":1,"edits":[check(10,12)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, package_size, shortfall, outcome) in [
        (1, 60, 48, "nozzle_too_small"),
        (2, 10, 0, "nozzle_compatible"),
    ] {
        let (report, _) = session.tool("tx",json!({
            "action":"line_nozzle_compatibility","revision":revision,"compatibility_id":"nozzle-check",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["check_id"], "nozzle-check");
        assert_eq!(report["inputs"]["package_size_mm"], package_size);
        assert_eq!(report["shortfall_mm"], shortfall);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_printing_paste_volume_reports_each_requested_revision() {
    let dir = temporary("printing-paste");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let estimate = |stencil_thickness_um| {
        json!({
            "op":"set_paste_volume_estimate","id":"volume-1","record":{
                "aperture":"aperture-1","aperture_area_mm2":4,
                "stencil_thickness_um":stencil_thickness_um,
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[estimate(100)]}));
    session.tool("apply", json!({"revision":1,"edits":[estimate(200)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, thickness, ideal) in [(1, 100, 400), (2, 200, 800)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"printing_paste_volume","revision":revision,"estimate_id":"volume-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["estimate_id"], "volume-1");
        assert_eq!(report["inputs"]["stencil_thickness_um"], thickness);
        assert_eq!(report["ideal_volume_nl"], ideal);
        assert_eq!(report["outcome"], "volume_estimated");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_reflow_ramp_rate_reports_each_requested_revision() {
    let dir = temporary("reflow-ramp");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let limit = |max_rise_c_per_s| {
        json!({
            "op":"set_ramp_rate_limit","id":"ramp-1","record":{
                "zone":"zone-a","start_c":25,"end_c":225,
                "duration_s":10,"max_rise_c_per_s":max_rise_c_per_s,
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[limit(15)]}));
    session.tool("apply", json!({"revision":1,"edits":[limit(25)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, max_rise, outcome) in [(1, 15, "ramp_exceeded"), (2, 25, "ramp_within_limit")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"reflow_ramp_rate","revision":revision,"ramp_limit_id":"ramp-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["limit_id"], "ramp-1");
        assert_eq!(report["inputs"]["max_rise_c_per_s"], max_rise);
        assert_eq!(report["rise_c_per_s"], 20);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_aoi_polarity_region_reports_each_requested_revision() {
    let dir = temporary("aoi-polarity");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let region = |mirrored| {
        json!({
            "op":"set_polarity_inspection_region","id":"polarity-1","record":{
                "region":"region-a","diode":"D1","base_side":"left","mirrored":mirrored,
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[region(false)]}));
    session.tool("apply", json!({"revision":1,"edits":[region(true)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, mirrored, mark, outcome) in [
        (1, false, "cathode_left", "mark_expected"),
        (2, true, "cathode_right", "mark_flipped"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"aoi_polarity_region","revision":revision,"polarity_id":"polarity-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["region_id"], "polarity-1");
        assert_eq!(report["inputs"]["mirrored"], mirrored);
        assert_eq!(report["expected_mark"], mark);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_xray_view_angle_reports_each_requested_revision() {
    let dir = temporary("xray-view-angle");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let angle = |oblique_deg, azimuth_deg| {
        json!({
            "op":"set_view_angle_assignment","id":"angle-1","record":{
                "projection":"projection-a","oblique_deg":oblique_deg,
                "azimuth_deg":azimuth_deg,
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[angle(30, 45)]}));
    session.tool("apply", json!({"revision":1,"edits":[angle(60, 120)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, oblique, azimuth) in [(1, 30, 45), (2, 60, 120)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"xray_view_angle","revision":revision,"view_angle_id":"angle-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["projection_id"], "angle-1");
        assert_eq!(report["projection"], "projection-a");
        assert_eq!(report["inputs"]["oblique_deg"], oblique);
        assert_eq!(report["inputs"]["azimuth_deg"], azimuth);
        assert_eq!(report["oblique_deg"], oblique);
        assert_eq!(report["azimuth_deg"], azimuth);
        assert_eq!(report["outcome"], "angle_assigned");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_lots_reel_split_reports_each_requested_revision() {
    let dir = temporary("lots-reel-split");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let split = |parent_quantity, first_quantity, second_quantity| {
        json!({
            "op":"set_reel_split","id":"split-1","record":{
                "parent_reel":"reel-parent","parent_quantity":parent_quantity,
                "children":[
                    {"reel":"reel-a","quantity":first_quantity},
                    {"reel":"reel-b","quantity":second_quantity},
                ],
            }
        })
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[split(500, 200, 300)]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[split(700, 200, 500)]}),
    );
    let before = std::fs::read(&path).unwrap();
    for (revision, parent, total, first, second) in
        [(1, 500, 500, 200, 300), (2, 700, 700, 200, 500)]
    {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"lots_reel_split","revision":revision,"split_id":"split-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["split_id"], "split-1");
        assert_eq!(report["parent_quantity"], parent);
        assert_eq!(report["child_total"], total);
        assert_eq!(report["child_quantities"], json!([first, second]));
        assert_eq!(report["child_reels"], json!(["reel-a", "reel-b"]));
        assert_eq!(report["balanced"], true);
        assert_eq!(report["outcome"], "balanced_split");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_inventory_stock_reservation_reports_each_requested_revision() {
    let dir = temporary("inventory-stock-reservation");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let reservation = |on_hand| {
        json!({
            "op":"set_stock_reservation","id":"reservation-1","record":{
                "part":"part-a","on_hand":on_hand,
                "jobs":[
                    {"job":"job-1","quantity":1},
                    {"job":"job-2","quantity":1},
                ],
            }
        })
    };
    session.tool("apply", json!({"revision":0,"edits":[reservation(1)]}));
    session.tool("apply", json!({"revision":1,"edits":[reservation(2)]}));
    let before = std::fs::read(&path).unwrap();
    for (revision, reserved, short_jobs, outcome) in [
        (1, 1, json!(["job-2"]), "reservation_limited"),
        (2, 2, json!([]), "all_reserved"),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"inventory_stock_reservation","revision":revision,
                "reservation_id":"reservation-1",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["reservation_id"], "reservation-1");
        assert_eq!(report["part"], "part-a");
        assert_eq!(report["on_hand"], revision);
        assert_eq!(report["reserved_units"], reserved);
        assert_eq!(report["short_jobs"], short_jobs);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_sourcing_price_breaks_follow_the_requested_revision() {
    let dir = temporary("sourcing-price-breaks");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |quantity| {
        json!({"op":"set_quantity_price_breaks","id":"trial-order","record":{
            "quote_id":"quote-1","quantity":quantity,"tiers":[
                {"minimum_quantity":1,"unit_price_minor":42},
                {"minimum_quantity":100,"unit_price_minor":35},
            ],
        }})
    };
    session.tool("apply", json!({"revision":0,"edits":[input(99)]}));
    session.tool("apply", json!({"revision":1,"edits":[input(100)]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, quantity, price) in [(1, 99, 42), (2, 100, 35)] {
        let (report,_) = session.tool("tx",json!({
            "action":"sourcing_quantity_price_breaks","revision":revision,"record_id":"trial-order",
        }));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["record_id"], "trial-order");
        assert_eq!(report["inputs"]["quantity"], quantity);
        assert_eq!(report["selected_tier"]["unit_price_minor"], price);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_repair_tool_access_uses_each_revisions_sweep() {
    let dir = temporary("repair-tool-access");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let sweep = |right| {
        json!({"op":"set_repair_tool_access","id":"iron","region":{
            "target":"U1","face":"top","bounds_um":{"min":[3500,3500],"max":[right,4500]},
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"place","id":"J1","part":"B2B-PH-K-S","library_revision":1,"at":[10,4],"rotation":0,"side":"top"},
        sweep(9000),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[sweep(6000)]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, right, outcome) in [(1, 9000, "approach_blocked"), (2, 6000, "approach_clear")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"repair_tool_access","revision":revision,"region_id":"iron",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["region_id"], "iron");
        assert_eq!(report["inputs"]["bounds_um"]["max"][0], right);
        assert_eq!(report["outcome"], outcome);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_service_symptom_tree_uses_each_revisions_routes() {
    let dir = temporary("service-symptom-tree");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let tree = |step| {
        json!({"op":"set_service_symptom_tree","id":"power-diagnostics","tree":{
            "steps":{"supply-check":"Check the supply reading","seat-check":"Inspect the connector seating"},
            "routes":{"no-output":["supply-check"],"unstable-output":[step]},
        }})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[tree("supply-check")]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[tree("seat-check")]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, step, count) in [(1, "supply-check", 1), (2, "seat-check", 2)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"service_symptom_tree","revision":revision,"record_id":"power-diagnostics",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["tree_id"], "power-diagnostics");
        assert_eq!(report["routes"]["unstable-output"][0], step);
        assert_eq!(report["diagnostic_steps"].as_array().unwrap().len(), count);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_failure_mode_catalog_uses_the_requested_revision() {
    let dir = temporary("failure-modes");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |symptom| {
        json!({"op":"set_failure_mode_catalog","id":"status-led","catalog":{
            "modes":{"bad-contact":{"symptoms":["no-status"]},"missing-supply":{"symptoms":[symptom]}},
        }})
    };
    session.tool("apply", json!({"revision":0,"edits":[input("no-status")]}));
    session.tool("apply", json!({"revision":1,"edits":[input("no-power")]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, count) in [(1, 2), (2, 1)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"failure_mode_catalog","revision":revision,"record_id":"status-led",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["catalog_id"], "status-led");
        assert_eq!(report["mode_count"], 2);
        assert_eq!(
            report["modes_by_symptom"]["no-status"]
                .as_array()
                .unwrap()
                .len(),
            count
        );
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_cycle_exposure_reports_the_requested_revisions() {
    let dir = temporary("reliability-exposure");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |status| {
        json!({"op":"set_reliability_cycle_exposure","id":"run-a","exposure":{
            "cohort_id":"cohort-1","unit_id":"unit-a","cycles":{"cycle-1":"completed","cycle-2":status},
        }})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_sample_cohort","id":"cohort-1","record":{"units":["unit-a"],"withdrawn":[]}},
            input("interrupted"),
        ]}),
    );
    session.tool("apply", json!({"revision":1,"edits":[input("completed")]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, count) in [(1, 1), (2, 2)] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"reliability_cycle_exposure","revision":revision,"record_id":"run-a",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["exposure_id"], "run-a");
        assert_eq!(report["total_completed"], count);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_numeric_query_returns_matches_from_the_requested_revision() {
    let dir = temporary("resistance-query");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |value| {
        json!({"op":"set_resistance_query","id":"pullup","query":{
            "expected":{"value":value,"unit":"kiloohm"},
            "candidates":{"R1":{"value":1000,"unit":"ohm"},"R2":{"value":2000000,"unit":"milliohm"}},
        }})
    };
    session.tool("apply", json!({"revision":0,"edits":[input(1)]}));
    session.tool("apply", json!({"revision":1,"edits":[input(2)]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, reference) in [(1, "R1"), (2, "R2")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"search_resistance_query","revision":revision,"record_id":"pullup",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["query_id"], "pullup");
        assert_eq!(report["inputs"]["expected"]["value"], revision);
        assert_eq!(report["hits"][0]["reference"], reference);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_review_pseudonyms_follow_the_requested_revision() {
    let dir = temporary("review-pseudonyms");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |alias| {
        json!({"op":"set_review_pseudonyms","id":"supplier-aliases","map":{
            "profile_id":"supplier-profile","aliases":{"PRIVATE_PWR":alias},
        }})
    };
    session.tool("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"PRIVATE_PWR","pads":["P1.POS"]},
        {"op":"set_disclosure_profile","id":"supplier-profile","record":{
            "recipient":"supplier-a","approved_layers":["top","bottom"],
        }},
        input("net-07"),
    ]}));
    session.tool("apply", json!({"revision":1,"edits":[input("net-08")]}));
    let original = std::fs::read(&path).unwrap();
    for (revision, alias) in [(1, "net-07"), (2, "net-08")] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"review_pseudonyms","revision":revision,"record_id":"supplier-aliases",
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["map_id"], "supplier-aliases");
        assert_eq!(report["drawings"][0]["aliases"], json!([alias]));
        assert_eq!(report["drawings"][1]["aliases"], json!([alias]));
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_power_redesign_returns_values_from_the_requested_revision() {
    let dir = temporary("power-redesign");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let input = |regulator, efficiency| {
        json!({"op":"set_power_redesign_rehearsal","id":"main-power","power_redesigns":{
            "owner_id":"power-module","battery_id":"pack","regulator_id":regulator,"load_mw":800,"efficiency_ppm":efficiency,
        }})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"set_battery_capacity","id":"pack","capacity":{
                "nominal_capacity_uah":1000000,"nominal_voltage_mv":4000,"derating_ppm":1000000,
            }},
            input("original",800000)
        ]}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[input("replacement",1000000)]}),
    );
    for (revision, regulator, loss, runtime) in [
        (1, "original", 200000, 14400000),
        (2, "replacement", 0, 18000000),
    ] {
        let (report,_) = session.tool("tx",json!({"action":"power_redesign_rehearsal","revision":revision,"record_id":"main-power"}));
        assert_eq!(report["revision"], revision);
        assert_eq!(report["regulator_id"], regulator);
        assert_eq!(report["loss_uw"], loss);
        assert_eq!(report["runtime_ms"], runtime);
    }
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_native_run_coverage_selects_the_requested_revision() {
    let dir = temporary("native-run-coverage");
    let path = dir.join("board.etch");
    let mut session = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let native = |logs| {
        json!({"op":"set_native_run","id":"native-evidence","native_runs":{
            "source_id":"build-44","logs":logs,
        }})
    };
    session.tool(
        "apply",
        json!({"revision":0,"edits":[native(json!({"linux":"linux log at first revision"}))]}),
    );
    session.tool("apply",json!({"revision":1,"edits":[native(json!({"linux":"linux log at second revision","windows":"windows log"}))]}));
    for (revision, log, complete) in [
        (1, "linux log at first revision", false),
        (2, "linux log at second revision", true),
    ] {
        let (report, _) = session.tool(
            "tx",
            json!({
                "action":"native_run_coverage","revision":revision,"evidence_id":"native-evidence",
                "targets":["linux","windows"],
            }),
        );
        assert_eq!(report["revision"], revision);
        assert_eq!(report["source_id"], "build-44");
        assert_eq!(report["targets"][0]["log"], log);
        assert_eq!(report["complete"], complete);
        let missing = if complete {
            json!([])
        } else {
            json!(["windows"])
        };
        assert_eq!(report["missing_targets"], missing);
        assert_eq!(
            report["targets"][1]["log"],
            if complete {
                json!("windows log")
            } else {
                serde_json::Value::Null
            }
        );
    }
    session.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tool_discovery_advertises_read_mutation_and_publication_effects() {
    let directory = temporary("tool-effect-categories");
    let mut client = mcp::Session::spawn(
        BIN,
        &directory.join("board.etch"),
        &directory.join("artifacts"),
        None,
    );
    let (list, _) = client.request("tools/list", json!({}));
    let tools = list["tools"].as_array().unwrap();
    let effects =
        |name| &tools.iter().find(|tool| tool["name"] == name).unwrap()["effectCategories"];
    assert_eq!(effects("inspect"), &json!(["read"]));
    assert_eq!(effects("apply"), &json!(["read", "mutate"]));
    assert_eq!(effects("export"), &json!(["publish"]));
    client.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn apply_catalog_requires_an_integer_expected_revision_in_both_schema_modes() {
    let directory = temporary("expected-revision-schema");
    for flags in [&[][..], &["--full-schema"][..]] {
        let mut client = mcp::Session::spawn_with_args(
            BIN,
            &directory.join("board.etch"),
            &directory.join("artifacts"),
            None,
            flags,
        );
        let (list, _) = client.request("tools/list", json!({}));
        let apply = list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "apply")
            .unwrap();
        let schema = &apply["inputSchema"];
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!("revision"))
        );
        assert_eq!(schema["properties"]["revision"]["type"], "integer");
        assert!(
            schema["properties"]["revision"]["description"]
                .as_str()
                .unwrap()
                .contains("Expected current project revision")
        );
        client.close();
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn capability_discovery_reports_unavailable_native_action_on_legacy_project() {
    use etchline::project::with_project;
    let directory = temporary("format-action-availability");
    let path = directory.join("old.etch");
    with_project(&path, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut client = mcp::Session::spawn(BIN, &path, &directory.join("artifacts"), None);
    let (response, _) = client.tool("inspect", json!({"topic":"capabilities"}));
    let help = &response["help"];
    assert_eq!(help["project_format"]["current_feature_format"], 1);
    let action = help["native_action_support"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["action"] == "service_symptom_tree")
        .unwrap();
    assert_eq!(
        action,
        &json!({"tool":"tx","action":"service_symptom_tree","minimum_format":262,"available":false})
    );
    client.close();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn via_edit_help_advertises_both_layers_when_a_span_is_supplied() {
    let directory = temporary("via-span-help");
    let mut client = mcp::Session::spawn(
        BIN,
        &directory.join("board.etch"),
        &directory.join("artifacts"),
        None,
    );
    let (answer, _) = client.tool("inspect", json!({"topic":"edit:via"}));
    let help = &answer["help"];
    let condition = &help["conditional_requirements"][0];
    assert_eq!(condition["when_present"], "span");
    assert_eq!(condition["required"], json!(["from", "to"]));
    assert_eq!(
        help["schema"]["properties"]["span"]["required"],
        condition["required"]
    );
    assert!(
        !help["schema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("span"))
    );
    client.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn missing_nested_layer_reports_the_second_of_three_edits() {
    let dir = temporary("nested-layer-diagnostic");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (result, _) = client.request(
        "tools/call",
        json!({
            "name":"apply","arguments":{"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[15,10]},
                {"op":"net_class","name":"data","revision":1,"trace_width":0.2,
                 "clearance":0.2,"via_land":0.6,"via_drill":0.3,
                 "trace_profile":{"revision":1,"trace_width_mm":0.2}},
                {"op":"outline","min":[0,0],"max":[16,10]}
            ]}
        }),
    );
    assert_eq!(result["isError"], true);
    let failure: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(failure["edit_index"], 1);
    assert_eq!(failure["path"], "/edits/1/trace_profile/layer");
    let message = failure["message"].as_str().unwrap();
    assert!(
        message.contains("edits[1]") && message.contains("layer"),
        "{message}"
    );
    let (status, _) = client.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 0);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stale_mcp_apply_after_another_session_lists_both_revisions_and_recovery() {
    let dir = temporary("session-stale-recovery");
    let path = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let mut first = mcp::Session::spawn(BIN, &path, &artifacts, None);
    let mut second = mcp::Session::spawn(BIN, &path, &artifacts, None);
    let edits = json!([{"op":"outline","min":[0,0],"max":[20,15]}]);
    let (status, _) = first.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 0);
    let (written, _) = second.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(written["revision"], 1);
    let (result, _) = first.request(
        "tools/call",
        json!({
            "name":"apply","arguments":{"revision":0,"edits":edits}
        }),
    );
    assert_eq!(result["isError"], true);
    let failure: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(failure["code"], "stale_revision");
    assert_eq!(failure["current_revision"], 1);
    assert_eq!(failure["expected_revision"], 0);
    assert_eq!(
        result["_meta"]["com.github.sgohils.etchline/recoveryAction"],
        "refresh_revision"
    );
    let (status, _) = first.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 1);
    first.close();
    second.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inline_and_file_inspections_share_revision_and_schema_version() {
    let dir = temporary("inspection-transport-schema");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (written, _) = client.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(written["revision"], 1);
    let (inline, _) = client.tool("inspect", json!({"view":"components","revision":1}));
    let (file, _) = client.tool(
        "inspect",
        json!({"view":"components","revision":1,"inline_bytes":256}),
    );
    assert_eq!(inline["transport"], "inline");
    assert_eq!(file["transport"], "file");
    assert!(inline["schema_version"].is_u64());
    assert_eq!(file["schema_version"], inline["schema_version"]);
    assert_eq!(file["revision"], inline["revision"]);
    let payload: Value =
        serde_json::from_slice(&std::fs::read(file["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(payload, inline);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mcp_file_report_reference_preserves_its_relative_filename_after_relocation() {
    let dir = temporary("mcp-relative-report");
    let original = dir.join("original");
    let moved = dir.join("relocated");
    std::fs::create_dir(&original).unwrap();
    let path = original.join("board.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &original.join("reports"), None);
    let (schemas, _) = client.request("tools/list", json!({}));
    let inspect = schemas["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "inspect")
        .unwrap();
    assert_eq!(
        inspect["inputSchema"]["properties"]["relative_reports"]["type"],
        "boolean"
    );
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (saved, _) = client.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(saved["revision"], 1);
    let (report, _) = client.tool(
        "inspect",
        json!({
            "view":"components","revision":1,"inline_bytes":256,"relative_reports":true
        }),
    );
    let reference = &report["report_ref"];
    assert_eq!(reference["base"], "project_directory");
    let relative = std::path::Path::new(reference["path"].as_str().unwrap());
    assert!(relative.starts_with("reports"));
    let earlier = std::fs::read(original.join(relative)).unwrap();
    client.close();
    std::fs::rename(&original, &moved).unwrap();
    let result = etchline::workspace::resolve_report(&moved.join("board.etch"), reference).unwrap();
    assert_eq!(result["exists"], true);
    assert_eq!(
        result["path"],
        json!(moved.canonicalize().unwrap().join(relative))
    );
    assert_eq!(std::fs::read(moved.join(relative)).unwrap(), earlier);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn read_only_mcp_batch_matches_separate_stackup_and_net_membership_requests() {
    let dir = temporary("inspect-batch");
    let path = dir.join("board.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (saved, _) = client.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(saved["revision"], 1);
    let original = std::fs::read(&path).unwrap();
    let (stackup, _) = client.tool("inspect", json!({"view":"stackup","revision":1}));
    let (net, _) = client.tool(
        "inspect",
        json!({"view":"net_membership","revision":1,"net":"USB_DP"}),
    );
    let (batch, _) = client.tool(
        "inspect",
        json!({"view":"batch","revision":1,"requests":[
            {"view":"stackup"},{"view":"net_membership","net":"USB_DP"}
        ]}),
    );
    assert_eq!(batch["revision"], 1);
    assert_eq!(batch["results"], json!([stackup, net]));
    assert_eq!(net["members"], json!(["J1.DP", "U1.15"]));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_inspection_results_preserve_each_caller_key() {
    let dir = temporary("keyed-inspect-batch");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let (report, _) = client.tool(
        "inspect",
        json!({"view":"batch","revision":0,"requests":[
            {"view":"stackup","key":"first"},{"view":"stackup","key":"second"}
        ]}),
    );
    let results = report["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["key"], "first");
    assert_eq!(results[1]["key"], "second");
    assert_eq!(results[0]["copper_layers"], results[1]["copper_layers"]);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn duplicate_batch_keys_fail_before_reading_the_project() {
    let dir = temporary("duplicate-inspect-keys");
    let path = dir.join("malformed.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    std::fs::write(&path, b"this is not a project").unwrap();
    let (result, _) = client.request("tools/call",json!({"name":"inspect","arguments":{
        "view":"batch","revision":0,"requests":[
            {"view":"stackup","key":"first"},{"view":"net_membership","net":"invalid","key":"first"}
        ]
    }}));
    assert_eq!(result["isError"], true);
    let diagnostic: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(diagnostic["code"], "invalid_arguments");
    assert_eq!(diagnostic["path"], "/requests/1/key");
    assert_eq!(diagnostic["details"]["key"], "first");
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_net_membership_is_bound_only_to_its_batch_key() {
    let dir = temporary("inspect-batch-partial-failure");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (saved, _) = client.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(saved["revision"], 1);
    let (report, _) = client.tool(
        "inspect",
        json!({"view":"batch","revision":1,"requests":[
            {"view":"net_membership","net":"USB_DP","key":"present"},
            {"view":"net_membership","net":"missing","key":"absent"}
        ]}),
    );
    let results = report["results"].as_array().unwrap();
    assert_eq!(results[0]["key"], "present");
    assert_eq!(results[0]["members"], json!(["J1.DP", "U1.15"]));
    assert!(results[0].get("error").is_none());
    assert_eq!(results[1]["key"], "absent");
    assert_eq!(results[1]["error"]["field"], "net");
    assert!(
        results[1]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("unknown net missing")
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inspection_batch_limit_matches_discovery_and_precedes_project_loading() {
    let dir = temporary("inspect-batch-size");
    let path = dir.join("damaged.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    std::fs::write(&path, b"invalid project").unwrap();
    let (list, _) = client.request("tools/list", json!({}));
    let rows = list["tools"].as_array().unwrap();
    let inspect = rows.iter().find(|tool| tool["name"] == "inspect").unwrap();
    let maximum = inspect["inputSchema"]["properties"]["requests"]["maxItems"]
        .as_u64()
        .unwrap();
    let requests = vec![json!({"view":"stackup"}); maximum as usize + 1];
    let (response, _) = client.request(
        "tools/call",
        json!({"name":"inspect","arguments":{
            "view":"batch","revision":0,"requests":requests
        }}),
    );
    assert_eq!(response["isError"], true);
    let failure: Value =
        serde_json::from_str(response["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(failure["path"], "/requests");
    assert_eq!(failure["details"]["maximum"], maximum);
    assert_eq!(failure["details"]["provided"], maximum + 1);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inspection_batch_keeps_older_revision_while_another_client_advances_head() {
    use etchline::project::with_project;
    use std::sync::Barrier;
    let dir = temporary("inspect-batch-concurrent-head");
    let path = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&path, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let query = json!({"view":"batch","revision":1,"requests":[
        {"view":"stackup","key":"stack"},{"view":"net_membership","net":"USB_DP","key":"net"}
    ]});
    let initial = engine.call("inspect", query.clone()).unwrap();
    let barrier = Barrier::new(2);
    let batch = std::thread::scope(|scope| {
        let write = scope.spawn(|| {
            barrier.wait();
            with_project(&path, true, |project| {
                project.apply(1, |board| {
                    board.thickness_um = Some(1900);
                    board.nets.get_mut("USB_DP").unwrap().remove("J1.DP");
                    Ok(())
                })
            })
            .unwrap();
        });
        barrier.wait();
        let result = engine.call("inspect", query).unwrap();
        write.join().unwrap();
        result
    });
    assert_eq!(batch, initial);
    let latest = engine
        .call(
            "inspect",
            json!({"view":"batch","revision":2,"requests":[
                {"view":"stackup"},{"view":"net_membership","net":"USB_DP"}
            ]}),
        )
        .unwrap();
    assert_eq!(latest["results"][0]["thickness_um"], 1900);
    assert_ne!(
        latest["results"][0]["thickness_um"],
        batch["results"][0]["thickness_um"]
    );
    assert_eq!(latest["results"][1]["members"], json!(["U1.15"]));
    assert_eq!(batch["results"][1]["members"], json!(["J1.DP", "U1.15"]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn placement_dry_run_reports_predicted_revision_changed_component_and_diagnostics() {
    let dir = temporary("placement-dry-run-contract");
    let path = dir.join("board.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let (initial, _) = client.tool("apply", json!({"revision":0,"edits":edits}));
    assert_eq!(initial["revision"], 1);
    let before = std::fs::read(&path).unwrap();
    let (preview, _) = client.tool(
        "apply",
        json!({"revision":1,"dry_run":true,"edits":[
            {"op":"move_component","id":"C3","at":[9,7],"rotation":90,"side":"top"}
        ]}),
    );
    assert_eq!(preview["revision"], 1);
    assert_eq!(preview["candidate_revision"], 2);
    assert_eq!(
        preview["affected_components"]["modified"],
        json!(["component/C3"])
    );
    assert!(preview["drc"].is_object());
    assert!(preview["placement"].is_object());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rejected_replacement_keeps_a_successful_dry_run_reproducible() {
    let dir = temporary("repeat-preview-after-failure");
    let path = dir.join("board.etch");
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let request = json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]});
    let (saved, _) = client.tool("apply", request);
    assert_eq!(saved["revision"], 1);
    let committed = std::fs::read(&path).unwrap();
    let good = json!({"revision":1,"dry_run":true,"edits":[
        {"op":"outline","min":[0,0],"max":[22,16]}
    ]});
    let (first, _) = client.tool("apply", good.clone());
    assert_eq!(first["candidate_revision"], 2);
    let (rejected, _) = client.request("tools/call",json!({"name":"apply","arguments":{
        "revision":1,"dry_run":true,"edits":[{"op":"move_component","id":"missing","at":[1,1],"rotation":0,"side":"top"}]
    }}));
    assert_eq!(rejected["isError"], true);
    assert_eq!(std::fs::read(&path).unwrap(), committed);
    let (repeat, _) = client.tool("apply", good);
    assert_eq!(repeat, first);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn initialize_reports_unsupported_client_capability_version_without_project_access() {
    let dir = temporary("mcp-capability-negotiation");
    let path = dir.join("unreadable.etch");
    std::fs::write(&path, b"intentionally invalid project").unwrap();
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let (reply, _) = client.request(
        "initialize",
        json!({
            "protocolVersion":"2025-11-25","capabilities":{"experimental":{
                "etchline.batchInspection":{"version":99},"client.unsupported":{"version":2}
            }},"clientInfo":{"name":"negotiation-fixture","version":"1"}
        }),
    );
    let findings = reply["negotiation_findings"].as_array().unwrap();
    let batch = findings
        .iter()
        .find(|row| row["key"] == "etchline.batchInspection")
        .unwrap();
    assert_eq!(batch["requested_version"], 99);
    assert_eq!(batch["supported_version"], 1);
    let unknown = findings
        .iter()
        .find(|row| row["key"] == "client.unsupported")
        .unwrap();
    assert_eq!(unknown["supported_protocol_version"], "2025-11-25");
    assert!(unknown["supported_version"].is_null());
    assert!(!dir.join("unreadable.etch.lock").exists());
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn large_invalid_edit_batch_reports_total_and_bounded_initial_findings() {
    let dir = temporary("bounded-invalid-edits");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let edits = vec![json!({"op":"move_component","id":"missing","rotation":0,"side":"top"}); 192];
    let (reply, bytes) = client.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":0,"edits":edits}}),
    );
    assert_eq!(reply["isError"], true);
    assert!(bytes < 4096, "{bytes}");
    let error: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    let batch = &error["details"]["batch_validation"];
    assert_eq!(batch["finding_count"], 192);
    assert_eq!(batch["omitted_findings"], 184);
    let findings = batch["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 8);
    for (index, finding) in findings.iter().enumerate() {
        assert_eq!(finding["edit_index"], index);
        assert_eq!(finding["path"], format!("/edits/{index}/at"));
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn five_drc_findings_keep_sorted_ids_across_three_pages() {
    let dir = temporary("paged-drc-identities");
    let path = dir.join("board.etch");
    etchline::project::with_project(&path, true, |project| {
        project.apply(0, |board| {
            etchline::model::edit(
                board,
                serde_json::from_value(json!({
                    "op":"outline","min":[0,0],"max":[30,25]
                }))?,
                |_, _| None,
            )?;
            for i in 0..5 {
                board.unplaced.insert(
                    format!("R{i}"),
                    serde_json::from_value(json!({
                        "part":"R-0805","library_revision":1
                    }))?,
                );
            }
            Ok(())
        })
    })
    .unwrap();
    let mut client = mcp::Session::spawn(BIN, &path, &dir.join("artifacts"), None);
    let query =
        |page| json!({"view":"drc_findings","revision":1,"fields":["finding_id"],"page":page});
    let (all, _) = client.tool("inspect", query(json!({"limit":5})));
    assert_eq!(all["total"], 5);
    let expected = all["rows"].as_array().unwrap();
    assert!(
        expected
            .windows(2)
            .all(|pair| pair[0]["finding_id"].as_str().unwrap()
                < pair[1]["finding_id"].as_str().unwrap())
    );
    let mut actual = Vec::new();
    let mut cursor: Option<Value> = None;
    for _ in 0..3 {
        let page = cursor.take().map_or_else(
            || json!({"limit":2}),
            |cursor| json!({"limit":2,"cursor":cursor}),
        );
        let (reply, _) = client.tool("inspect", query(page));
        actual.extend(reply["rows"].as_array().unwrap().iter().cloned());
        cursor = (!reply["next_cursor"].is_null()).then(|| reply["next_cursor"].clone());
    }
    assert!(cursor.is_none());
    assert_eq!(&actual, expected);
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wrong_revision_cursor_error_names_both_revisions_and_refresh_action() {
    let dir = temporary("cursor-revision-details");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    client.tool("apply", json!({"revision":0,"edits":edits}));
    let (first, _) = client.tool(
        "inspect",
        json!({"view":"components","revision":1,"page":{"limit":1}}),
    );
    client.tool(
        "apply",
        json!({"revision":1,"edits":[{"op":"outline","min":[0,0],"max":[40,30]}]}),
    );
    let (reply, _) = client.request(
        "tools/call",
        json!({"name":"inspect","arguments":{
            "view":"components","revision":2,"page":{"limit":1,"cursor":first["next_cursor"]}
        }}),
    );
    assert_eq!(reply["isError"], true);
    let error: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(error["code"], "stale_cursor");
    assert_eq!(error["details"]["cursor_revision"], 1);
    assert_eq!(error["details"]["requested_revision"], 2);
    assert_eq!(
        reply["_meta"]["com.github.sgohils.etchline/recoveryAction"],
        "restart_inspection"
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn alternating_mcp_sessions_keep_matching_component_ids_project_local() {
    let dir = temporary("session-project-isolation");
    let mut first = mcp::Session::spawn(BIN, &dir.join("first.etch"), &dir.join("left"), None);
    let mut second = mcp::Session::spawn(BIN, &dir.join("second.etch"), &dir.join("right"), None);
    for (client, x) in [(&mut first, 5), (&mut second, 14)] {
        let (reply, _) = client.tool("apply",json!({"revision":0,"edits":[
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[x,5],"rotation":0,"side":"top"}
        ]}));
        assert_eq!(reply["revision"], 1);
    }
    for _ in 0..3 {
        let (left, _) = first.tool("inspect", json!({"view":"components","revision":1}));
        let (right, _) = second.tool("inspect", json!({"view":"components","revision":1}));
        assert_eq!(left["rows"][0]["reference"], "R1");
        assert_eq!(right["rows"][0]["reference"], "R1");
        assert_eq!(left["rows"][0]["at_um"], json!([5000, 5000]));
        assert_eq!(right["rows"][0]["at_um"], json!([14000, 5000]));
    }
    first.close();
    second.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recorded_catalog_diff_distinguishes_compatible_response_fields_from_required_inputs() {
    let dir = temporary("tool-schema-summary");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let before = json!({"operations":[{
        "name":"apply","inputSchema":{"required":["revision"]},
        "responseSchemas":{"commit":{"properties":{"revision":{"type":"integer"}}}}
    }]});
    let after = json!({"operations":[{
        "name":"apply","inputSchema":{"required":["revision","edits"]},
        "responseSchemas":{"commit":{"properties":{"revision":{"type":"integer"},"operations":{"type":"array"}}}}
    }]});
    let (report, _) = client.tool(
        "inspect",
        json!({"view":"schema_change_summary","before":before,"after":after}),
    );
    assert_eq!(
        report["additive"],
        json!([{
            "tool":"apply","kind":"response_field_added","response":"commit","field":"operations"
        }])
    );
    assert_eq!(
        report["incompatible"],
        json!([{
            "tool":"apply","kind":"required_input_added","field":"edits"
        }])
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shipped_catalog_fixture_matches_local_mcp_session_replies() {
    let dir = temporary("catalog-session-fixture");
    let mut client =
        mcp::Session::spawn(BIN, &dir.join("board.etch"), &dir.join("artifacts"), None);
    let sample: Value =
        serde_json::from_str(include_str!("fixtures/mcp/catalog-session.json")).unwrap();
    let (catalog, _) = client.tool("inspect", json!({"topic":"operations"}));
    for case in sample.as_array().unwrap() {
        let tool = case["tool"].as_str().unwrap();
        let shape = case["shape"].as_str().unwrap();
        let row = catalog["help"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|operation| operation["name"] == tool)
            .unwrap();
        let schema = &row["responseSchemas"][shape];
        let (reply, _) = client.tool(tool, case["arguments"].clone());
        for (field, kind) in case["fields"].as_object().unwrap() {
            assert_eq!(&schema["properties"][field]["type"], kind);
            assert!(
                schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field))
            );
            let actual = &reply[field];
            assert!(match kind.as_str().unwrap() {
                "integer" => actual.is_u64() || actual.is_i64(),
                "object" => actual.is_object(),
                "string" => actual.is_string(),
                other => panic!("unsupported fixture type {other}"),
            });
        }
    }
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}
