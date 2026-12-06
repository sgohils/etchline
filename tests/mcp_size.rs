#[path = "support/mcp.rs"]
mod mcp;

use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::Instant;

#[test]
#[ignore = "requires paths to the stripped release executables"]
fn measure_release_and_mcp_wire_bytes() {
    let m5 = std::env::var_os("ETCHLINE_M5_BIN");
    let m4 = std::env::var_os("ETCHLINE_M4_BIN");
    let compare_m5 = m5.is_some();
    let compare_mesh = compare_m5 || m4.is_some();
    let m3 = || std::env::var_os("ETCHLINE_M3_BIN").expect("set ETCHLINE_M3_BIN");
    let (baseline, current) = match (m5, m4) {
        (Some(m5), m4) => (m4.expect("set ETCHLINE_M4_BIN"), m5),
        (None, Some(m4)) => (m3(), m4),
        (None, None) => (
            std::env::var_os("ETCHLINE_M2_BIN").expect("set ETCHLINE_M2_BIN"),
            m3(),
        ),
    };
    let root = std::env::temp_dir().join(format!("etchline-wire-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let outline = "fixtures/imports/usb-uart-outline.svg";
    println!(
        "build executable discovery status find apply route inspect PNG/native fabrication outline-preview SVG GLB STL OBJ 3MF"
    );
    let edge: Value =
        serde_json::from_str(include_str!("../fixtures/fab-edge-cases.json")).unwrap();
    let mut old_replies = None;
    let mut old_archives = None;
    let mut old_visuals = None;
    let mut schematic_replies = None;
    for (build, bin) in [("before", baseline), ("after_", current)] {
        let dir = root.join(build);
        fs::create_dir(&dir).unwrap();
        let project = dir.join("usb-uart.etch");
        let mut server = mcp::Session::spawn(&bin, &project, &dir.join("artifacts"), None);
        let (_, discovery) = server.request("tools/list", json!({}));
        let (_, status) = server.tool("tx", json!({"action":"status"}));
        let (_, find) = server.tool("find", json!({"query":"usb-uart"}));
        let (_, apply) = server.tool("apply", json!({"edits":edits,"revision":0}));
        let (_, route) = server.tool("apply", json!({"route":"route","revision":1}));
        let (_, inspect) = server.tool("inspect", json!({"revision":2}));
        let (_, preview) = server.tool("export", json!({"revision":2}));
        let (usb_zip, fabrication) = server.tool("export", json!({"format":"fab","revision":2}));
        assert_eq!(usb_zip["check_status"], "pass");
        let archives = |result: &Value| fs::read(result["zip"].as_str().unwrap()).unwrap();
        let mut synthetic =
            mcp::Session::spawn(&bin, &dir.join("edge.etch"), &dir.join("edge"), None);
        synthetic.tool("apply", json!({"edits":edge,"revision":0}));
        let (edge_zip, _) = synthetic.tool("export", json!({"format":"fab","revision":1}));
        synthetic.close();
        let new_archives = [archives(&usb_zip), archives(&edge_zip)];
        let replies = [status, find, apply, route, inspect, preview, fabrication];
        if let Some(previous) = &old_archives {
            assert!(
                previous == &new_archives,
                "fabrication changed for the USB or synthetic fixture"
            );
            assert_eq!(
                old_replies,
                Some(replies),
                "routine reply wire sizes changed"
            );
        }
        old_archives = Some(new_archives);
        old_replies = Some(replies);
        let size = fs::metadata(Path::new(&bin)).unwrap().len();
        print!(
            "{build} {size} {discovery} {status} {find} {apply} {route} {inspect} {preview} {fabrication}"
        );
        if compare_mesh || build == "after_" {
            let (_, import) = server.tool(
                "import",
                json!({"format":"svg","revision":2,"path":outline,"preview":true}),
            );
            let (svg_paths, svg) = server.tool("export", json!({"format":"svg","revision":2}));
            let (glb_paths, glb) = server.tool("export", json!({"format":"glb","revision":2}));
            print!(" {import} {svg} {glb}");
            let files = [
                (&svg_paths, "svg"),
                (&glb_paths, "glb"),
                (&glb_paths, "report"),
            ]
            .map(|(paths, key)| fs::read(paths[key].as_str().unwrap()).unwrap());
            let visuals = (files, [import, svg, glb]);
            if let Some(previous) = &old_visuals {
                assert!(
                    previous == &visuals,
                    "legacy visual exports or their MCP reply sizes changed"
                );
            }
            old_visuals = Some(visuals);
        }
        if compare_m5 || (compare_mesh && build == "after_") {
            assert!(size < 15_000_000, "stripped release exceeds 15 MB");
            for format in ["stl", "obj", "3mf"] {
                let (_, bytes) = server.tool("export", json!({"format":format,"revision":2}));
                print!(" {bytes}");
            }
        }
        println!();
        if compare_m5 && build == "after_" {
            let (_, generate) = server.tool(
                "apply",
                json!({"revision":2,"edits":[{"op":"generate_schematic"}]}),
            );
            let (_, schematic) = server.tool("inspect", json!({"view":"schematic"}));
            let (_, erc) = server.tool("inspect", json!({"view":"erc"}));
            let (_, svg) = server.tool("export", json!({"format":"schematic"}));
            schematic_replies = Some([generate, schematic, erc, svg]);
        }
        server.close();
    }
    if let Some([generate, schematic, erc, svg]) = schematic_replies {
        println!(
            "schematic replies | generate {generate}, inspect {schematic}, ERC {erc}, SVG {svg}"
        );
    }
    println!("USB and synthetic fabrication archives are byte-identical across builds");
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "requires stripped Milestone 5 and 6 Windows release executables"]
fn compare_reference_workflow_overhead() {
    let required = |name| std::env::var_os(name).unwrap_or_else(|| panic!("set {name}"));
    let baseline = required("ETCHLINE_M5_BIN");
    let current = required("ETCHLINE_M6_BIN");
    let kept = std::env::var_os("ETCHLINE_BENCH_DIR");
    let root = kept.as_ref().map_or_else(
        || std::env::temp_dir().join(format!("etchline-m6-{}", std::process::id())),
        std::path::PathBuf::from,
    );
    let root = std::path::absolute(root).unwrap();
    fs::create_dir(&root).expect("use a new benchmark directory");
    let project = root.join("usb-uart.etch");
    let artifacts = root.join("artifacts");
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let tokenizer = tiktoken_rs::o200k_base_singleton();
    let mut route_ms = [Vec::new(), Vec::new()];
    let mut reference_zip = None;
    let mut reference_legacy = None;
    let mut discovery_bytes = [0; 2];
    println!("build exchange request_B reply_B request_o200k reply_o200k");
    for trial in 0..5 {
        for index in [trial % 2, 1 - trial % 2] {
            if project.exists() {
                fs::remove_file(&project).unwrap();
            }
            let (label, bin) = [("m5", &baseline), ("m6", &current)][index];
            let size = fs::metadata(bin).unwrap().len();
            let mut session = mcp::Session::spawn(bin, &project, &artifacts, None);
            let mut exchange = |label_detail, method, params| {
                let start = Instant::now();
                let (result, request, reply) = session.exchange(method, params);
                let elapsed = start.elapsed();
                let reply_tokens = tokenizer.encode_ordinary(&reply).len();
                let request_tokens = tokenizer.encode_ordinary(&request).len();
                if trial == 0 {
                    println!(
                        "{label} {label_detail} {} {} {request_tokens} {reply_tokens}",
                        request.len(),
                        reply.len()
                    );
                }
                (result, reply.len(), reply_tokens, elapsed)
            };
            let (discovery, bytes, tokens, _) = exchange("tools/list", "tools/list", json!({}));
            assert_eq!(discovery["tools"].as_array().unwrap().len(), 6);
            discovery_bytes[index] = bytes;
            if index == 1 {
                assert!(tokens < 1000, "{tokens} discovery tokens");
                assert!(size < 15_000_000, "{size} executable bytes");
            }
            let batch = json!({"queries":["FT232RL","USB-CABLE","C-0805"],"limit":1});
            let legacy = json!({"query":"usb-uart"});
            let find = if index == 0 { legacy.clone() } else { batch };
            let mut call = |label_detail, name, arguments, routine| {
                let (result, _, tokens, elapsed) = exchange(
                    label_detail,
                    "tools/call",
                    json!({"name":name,"arguments":arguments}),
                );
                assert_ne!(result["isError"], true, "{result}");
                if index == 1 && routine {
                    assert!(tokens < 300, "{label_detail} reply has {tokens} tokens");
                }
                (
                    serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap())
                        .unwrap(),
                    elapsed,
                )
            };
            let (found, _) = call("find", "find", find, true);
            if index == 0 {
                assert_eq!(found["parts"].as_array().unwrap().len(), 3);
                reference_legacy = Some(found);
            } else {
                assert_eq!(found["results"].as_array().unwrap().len(), 3);
            }
            assert_eq!(
                call("apply", "apply", json!({"revision":0,"edits":edits}), true).0["revision"],
                1
            );
            let (route, elapsed) = call(
                "route",
                "apply",
                json!({"revision":1,"route":"route"}),
                true,
            );
            assert_eq!(route, json!({"revision":2,"unresolved":[]}));
            route_ms[index].push(elapsed.as_secs_f64() * 1000.0);
            assert_eq!(
                call("DRC", "inspect", json!({"revision":2}), true).0["ok"],
                true
            );
            let (export, _) = call("PNG/native", "export", json!({"revision":2}), true);
            assert!(Path::new(export["png"].as_str().unwrap()).is_file());
            assert!(Path::new(export["native"].as_str().unwrap()).is_file());
            if trial == 0 {
                println!("{label} PCB tool calls 5, stripped executable {size} bytes");
                let (fab, _) = call(
                    "fabrication",
                    "export",
                    json!({"revision":2,"format":"fab"}),
                    true,
                );
                assert_eq!(fab["check_status"], "pass");
                let zip = fs::read(fab["zip"].as_str().unwrap()).unwrap();
                if index == 0 {
                    reference_zip = Some(zip);
                } else {
                    assert!(
                        reference_zip.take().unwrap() == zip,
                        "fabrication ZIP bytes changed"
                    );
                    let (found, _) = call("legacy find", "find", legacy, false);
                    assert_eq!(reference_legacy.as_ref(), Some(&found));
                    for topic in ["quickstart", "edit:place", "route"] {
                        let (help, _) = call(topic, "inspect", json!({"topic":topic}), false);
                        assert_eq!(help["topic"], topic);
                    }
                }
            }
            session.close();
        }
    }
    assert!(
        discovery_bytes[1] * 2 <= discovery_bytes[0],
        "{discovery_bytes:?}"
    );
    for (label, mut times) in ["m5", "m6"].into_iter().zip(route_ms) {
        times.sort_by(f64::total_cmp);
        println!(
            "{label} route median {:.2} ms, samples {times:.2?}",
            times[2]
        );
    }
    println!("First-time help adds 0 M5 / 3 M6 tool calls. USB fabrication ZIPs match.");
    if kept.is_none() {
        fs::remove_dir_all(root).unwrap();
    }
}
