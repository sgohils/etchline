#[path = "support/mcp.rs"]
mod mcp;

use serde_json::{Value, json};
use std::fs;
use std::path::Path;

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
