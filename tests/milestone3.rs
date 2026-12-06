#[path = "support/glb.rs"]
mod glb;
#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/report.rs"]
mod report;
#[path = "support/visual.rs"]
mod visual;

use etchline::model::{Board, Edit, Rect, edit};
use etchline::{geometry, parts, project::with_project};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
const ROOT: &str = "fixtures/imports";

fn load<T: serde::de::DeserializeOwned>(name: &str) -> T {
    serde_json::from_slice(&fs::read(Path::new(ROOT).join(name)).unwrap()).unwrap()
}

#[test]
fn rebuild_usb_uart_from_imported_assets_over_mcp() {
    let retained = std::env::var_os("ETCHLINE_IMPORT_DEMO_DIR").map(PathBuf::from);
    let dir = retained.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("etchline-m3-{}", std::process::id()))
    });
    replay_imports(OsStr::new(BIN), &dir);
    if retained.is_none() {
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
#[ignore = "requires both stripped release executables"]
fn compare_imported_release_archives() {
    let baseline = std::env::var_os("ETCHLINE_M5_BIN").expect("set ETCHLINE_M5_BIN");
    let current = std::env::var_os("ETCHLINE_M6_BIN").expect("set ETCHLINE_M6_BIN");
    let root = std::env::temp_dir().join(format!("etchline-import-builds-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let baseline = replay_imports(&baseline, &root.join("m5"));
    let current = replay_imports(&current, &root.join("m6"));
    assert!(
        baseline == current,
        "imported revision 6 fabrication archive changed"
    );
    println!("Matched the full imported revision 6 fabrication ZIP");
    fs::remove_dir_all(root).unwrap();
}

fn replay_imports(bin: &OsStr, dir: &Path) -> Vec<u8> {
    fs::create_dir(dir).expect("use a fresh demonstration directory");
    let project = dir.join("usb-uart.etch");
    let artifacts = dir.join("artifacts");
    let transcript = fs::File::create(dir.join("requests.jsonl")).unwrap();
    let mut session = mcp::Session::spawn(bin, &project, &artifacts, Some(transcript));
    let (discovery, bytes) = session.request("tools/list", json!({}));
    println!("tools/list {bytes} bytes");
    assert_eq!(discovery["tools"].as_array().unwrap().len(), 6);
    let mut call = |tool: &str, args: Value| {
        println!("> {tool} {args}");
        let (reply, size) = session.tool(tool, args);
        println!("< {reply} ({size} bytes)");
        reply
    };
    assert_eq!(call("tx", json!({"action":"status"}))["revision"], 0);
    let mut outline = |revision, format, filename, units| {
        let path = Path::new(ROOT).join(filename);
        let preview = call(
            "import",
            json!({"revision":revision,"format":format,"path":path,"preview":true}),
        );
        assert_eq!(preview["ready"], true);
        assert_eq!(preview["preview"]["units"], units);
        assert_eq!(
            preview["preview"]["objects"][0],
            json!({"kind":"outline","min_mm":[0.0,0.0],
            "max_mm":[38.0,27.0],"width_mm":38.0,"height_mm":27.0})
        );
        assert_eq!(
            call(
                "import",
                json!({"revision":revision,"format":format,"path":path})
            )["revision"],
            revision + 1
        );
    };
    outline(0, "svg", "usb-uart-outline.svg", "mm");
    outline(1, "dxf", "usb-uart-outline.dxf", "cm");

    let path = Path::new(ROOT).join("uart-test.kicad_mod");
    let options: Value = load("uart-test-options.json");
    let preview = call(
        "import",
        json!({"revision":2,"format":"kicad","path":path,"options":options,"preview":true}),
    );
    assert_eq!(preview["ready"], true);
    let preview = report::read(preview);
    assert_eq!(preview["preview"]["objects"][1]["pin"], "TX");
    assert_eq!(
        preview["preview"]["objects"][3]["geometry_um"]["a"],
        json!([0, 5080])
    );
    assert_eq!(
        call(
            "import",
            json!({"revision":2,"format":"kicad","path":path,"options":options})
        )["revision"],
        3
    );
    let placements: Value = load("usb-uart-placement.json");
    assert_eq!(
        call("apply", json!({"revision":3,"edits":placements}))["revision"],
        4
    );
    let path = Path::new(ROOT).join("usb-uart-netlist.json");
    let preview = call(
        "import",
        json!({"revision":4,"format":"netlist","path":path,"preview":true}),
    );
    assert_eq!(preview["ready"], true);
    let preview = report::read(preview);
    assert_eq!(preview["preview"]["objects"].as_array().unwrap().len(), 7);
    assert_eq!(
        call(
            "import",
            json!({"revision":4,"format":"netlist","path":path})
        )["revision"],
        5
    );
    assert_eq!(
        call("apply", json!({"revision":5,"route":"route"})),
        json!({"revision":6,"unresolved":[]})
    );
    let checked = call("inspect", json!({"revision":6}));
    assert_eq!(checked["ok"], true);
    assert_eq!(checked["nets"], 7);
    assert_eq!(checked["components"], 6);

    let mut reference = Board::default();
    let original: Vec<Edit> =
        serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    for change in original {
        edit(&mut reference, change, parts::get).unwrap();
    }
    let rebuilt = with_project(&project, false, |p| {
        assert_eq!(p.head(), 6);
        let expected = Some(Rect {
            min: [0, 0],
            max: [38000, 27000],
        });
        assert_eq!(p.board(1)?.outline, expected);
        assert_eq!(p.board(2)?.outline, expected);
        let rebuilt = p.board(6)?;
        assert_eq!(rebuilt.outline, expected);
        assert_eq!(rebuilt.nets, reference.nets);
        for (name, placed) in &reference.components {
            assert_eq!(rebuilt.components[name].pads, placed.pads);
            assert_eq!(rebuilt.components[name].at, placed.at);
        }
        assert_eq!(
            rebuilt.custom["UART-TEST-3"][&1].geometry.pad_numbers,
            [
                ("TX".into(), "1".into()),
                ("RX".into(), "2".into()),
                ("GND".into(), "3".into())
            ]
            .into()
        );
        assert_eq!(rebuilt.silk["J2.silk.1"].a, [4000, 7000]);
        assert!(geometry::check(rebuilt).is_empty());
        Ok(rebuilt.clone())
    })
    .unwrap();

    let svg = call("export", json!({"revision":6,"format":"svg"}));
    let svg = visual::Svg::open(Path::new(svg["svg"].as_str().unwrap()));
    svg.frame(38, 27);
    assert_eq!(svg.item("copper-top", "J2.GND")["r"], "0.8");
    let drill = svg.item("drills", "J2.GND");
    assert_eq!(
        (&*drill["cx"], &*drill["cy"], &*drill["r"]),
        ("5", "13.08", "0.45")
    );

    let glb = call("export", json!({"revision":6,"format":"glb"}));
    let mesh = glb::Glb::open(Path::new(glb["glb"].as_str().unwrap()));
    mesh.bounds_mm("Board", [0.0, -0.8, 0.0], [38.0, 0.8, 27.0]);
    mesh.bounds_mm("top/body/U1", [14.35, 0.835, 7.9], [19.65, 2.835, 18.1]);
    mesh.bounds_mm("top/J2.GND", [4.2, 0.8, 12.28], [5.8, 0.835, 13.88]);
    mesh.bounds_mm("bottom/J2.GND", [4.2, -0.835, 12.28], [5.8, -0.8, 13.88]);
    assert!(!mesh.solid_face_at_mm("Board", [5.0, 0.8, 13.08]));
    let report: Value =
        serde_json::from_slice(&fs::read(glb["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["missing_component_models"], json!(["J1", "J2"]));
    assert_eq!(report["omitted_board_drills"], json!([]));

    let preview = call("export", json!({"revision":6}));
    let native = Path::new(preview["native"].as_str().unwrap());
    with_project(native, false, |p| {
        assert_eq!(p.head(), 6);
        assert_eq!(p.board(6)?, &rebuilt);
        Ok(())
    })
    .unwrap();
    let fab = call("export", json!({"format":"fab","revision":6}));
    assert_eq!(fab["check_status"], "pass");
    let zip = fs::read(fab["zip"].as_str().unwrap()).unwrap();
    session.close();
    let restarted = Command::new(bin)
        .arg("tx")
        .arg(project)
        .arg("status")
        .output()
        .unwrap();
    assert!(restarted.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&restarted.stdout).unwrap()["revision"],
        6
    );
    zip
}
