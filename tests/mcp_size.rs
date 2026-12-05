#[path = "support/mcp.rs"]
mod mcp;

use serde_json::{Value, json};
use std::fs;
use std::path::Path;

#[test]
#[ignore = "requires stripped Milestone 2 and current release executables"]
fn measure_release_and_mcp_wire_bytes() {
    let baseline = std::env::var_os("ETCHLINE_M2_BIN").expect("set ETCHLINE_M2_BIN");
    let current = std::env::var_os("ETCHLINE_M3_BIN").expect("set ETCHLINE_M3_BIN");
    let root = std::env::temp_dir().join(format!("etchline-wire-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    let outline = "fixtures/imports/usb-uart-outline.svg";
    println!(
        "build executable discovery status find apply route inspect PNG/native fabrication outline-preview SVG GLB"
    );
    let edge: Value =
        serde_json::from_str(include_str!("../fixtures/fab-edge-cases.json")).unwrap();
    let mut old_replies = None;
    let mut old_archives = None;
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
        if build == "after_" {
            let (_, import) = server.tool(
                "import",
                json!({"format":"svg","revision":2,"path":outline,"preview":true}),
            );
            let (_, svg) = server.tool("export", json!({"format":"svg","revision":2}));
            let (_, glb) = server.tool("export", json!({"format":"glb","revision":2}));
            print!(" {import} {svg} {glb}");
        }
        println!();
        server.close();
    }
    println!("USB and synthetic fabrication archives are byte-identical across builds");
    fs::remove_dir_all(root).unwrap();
}
