#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/glb.rs"]
mod reader;

use etchline::engine::Engine;
use reader::Glb;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::Command;

#[test]
fn legacy_project_exports_two_copper_layers_and_1_6_mm_substrate() {
    let directory =
        std::env::temp_dir().join(format!("etchline-legacy-stack-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("legacy.etch");
    // These are the original format-1 fields. Keep this independent of current serialization.
    let legacy = br#"{
        "format": 1,
        "head": 0,
        "revisions": [{
            "parent": null,
            "board": {
                "outline": {"min": [1000, 2000], "max": [11000, 10000]},
                "keepouts": {}, "custom": {}, "components": {}, "nets": {}, "tracks": {}, "vias": {}
            }
        }],
        "checkpoints": {}
    }"#;
    std::fs::write(&project, legacy).unwrap();
    let artifacts = directory.join("outputs");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &artifacts, None);
    let (output, _) = session.tool("export", json!({"format":"glb","revision":0}));
    let glb = Glb::open(Path::new(output["glb"].as_str().unwrap()));
    glb.bounds_mm("Board", [0.0, -0.8, 0.0], [10.0, 0.8, 8.0]);
    session.close();

    let fabrication = Command::new(bin)
        .args([
            "export",
            project.to_str().unwrap(),
            "0",
            artifacts.to_str().unwrap(),
            "--fab",
        ])
        .output()
        .unwrap();
    assert!(
        fabrication.status.success(),
        "{}",
        String::from_utf8_lossy(&fabrication.stderr)
    );
    let reply: Value = serde_json::from_slice(&fabrication.stdout).unwrap();
    let file = std::fs::File::open(reply["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut copper: Vec<_> = archive
        .file_names()
        .filter(|name| name.starts_with("copper-"))
        .map(str::to_owned)
        .collect();
    copper.sort_unstable();
    assert_eq!(copper, ["copper-bottom.gbr", "copper-top.gbr"]);
    for (name, function) in copper.iter().zip(["Copper,L2,Bot", "Copper,L1,Top"]) {
        let mut layer = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut layer)
            .unwrap();
        assert!(layer.contains(&format!("%TF.FileFunction,{function}*%")));
    }
    assert_eq!(std::fs::read(&project).unwrap(), legacy);
    drop(archive);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn mechanical_glb_renders_named_datum_origin_and_rotated_axes() {
    let directory = std::env::temp_dir().join(format!("etchline-datum-glb-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let project = directory.join("board.etch");
    let artifacts = directory.join("artifacts");
    let mut session =
        mcp::Session::spawn(env!("CARGO_BIN_EXE_etchline"), &project, &artifacts, None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"set_board_thickness","thickness_mm":1.8},
            {"op":"set_assembly_datum","name":"fixture","at":[5,6],"x_axis_deg":90}
        ]}),
    );
    let (output, _) = session.tool("export", json!({"format":"mechanical_glb","revision":1}));
    let glb = Glb::open(Path::new(output["glb"].as_str().unwrap()));
    glb.bounds_mm(
        "assembly-datum/fixture/origin",
        [4.75, 1.0, 5.75],
        [5.25, 1.2, 6.25],
    );
    glb.bounds_mm(
        "assembly-datum/fixture/x-axis",
        [4.88, 1.0001, 6.0],
        [5.12, 1.2, 8.5],
    );
    glb.bounds_mm(
        "assembly-datum/fixture/y-axis",
        [2.5, 1.0001, 5.88],
        [5.0, 1.2, 6.12],
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(output["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["assembly_datums"][0]["name"], "fixture");
    assert_eq!(
        report["assembly_datums"][0]["origin_um"],
        json!([5000, 6000])
    );
    assert_eq!(report["assembly_datums"][0]["x_axis_deg"], 90);
    session.close();
}

#[test]
fn thickness_tracks_revision_and_drives_mechanical_exports() {
    let directory =
        std::env::temp_dir().join(format!("etchline-board-thickness-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("outputs"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
    );
    let batch = directory.join("thickness.json");
    std::fs::write(
        &batch,
        br#"[{"op":"set_board_thickness","thickness_mm":2.4}]"#,
    )
    .unwrap();
    let cli = |command: &str, args: &[&str]| {
        let output = Command::new(bin)
            .arg(command)
            .arg(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(cli("apply", &["1", batch.to_str().unwrap()])["revision"], 2);
    let before = std::fs::read(&project).unwrap();
    for thickness in [0.05, 10.1, 2.4001] {
        let (reply, _) = session.request(
            "tools/call",
            json!({"name":"apply","arguments":{"revision":2,"edits":[
                {"op":"outline","min":[0,0],"max":[11,9]},
                {"op":"set_board_thickness","thickness_mm":thickness}
            ]}}),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(std::fs::read(&project).unwrap(), before);
    }
    assert_eq!(cli("inspect", &["2", "--stackup"])["thickness_um"], 2400);
    for (revision, half_mm) in [(1, 0.8), (2, 1.2)] {
        let (info, _) = session.tool("inspect", json!({"revision":revision,"view":"stackup"}));
        assert_eq!(info["thickness_um"], (half_mm * 2000.0) as i32);
        let (output, _) = session.tool("export", json!({"revision":revision,"format":"glb"}));
        Glb::open(Path::new(output["glb"].as_str().unwrap())).bounds_mm(
            "Board",
            [0.0, -half_mm as f32, 0.0],
            [10.0, half_mm as f32, 8.0],
        );
    }
    for (settings, thickness_m) in [
        (json!({}), 0.0024),
        (json!({"board_thickness_mm":3}), 0.003),
    ] {
        let (output, _) = session.tool(
            "export",
            json!({"revision":2,"format":"glb","render":settings}),
        );
        let report: Value =
            serde_json::from_slice(&std::fs::read(output["report"].as_str().unwrap()).unwrap())
                .unwrap();
        assert!((report["thickness_m"]["board"].as_f64().unwrap() - thickness_m).abs() < 1e-9);
    }
    let (step, _) = session.tool(
        "export",
        json!({"revision":2,"format":"step","board_only":true,"experimental":true}),
    );
    assert!(
        std::fs::read_to_string(step["step"].as_str().unwrap())
            .unwrap()
            .contains("CARTESIAN_POINT('',(10.000000000,8.000000000,2.400000000))")
    );
    let (kicad, _) = session.tool("export", json!({"revision":2,"format":"kicad_pcb"}));
    assert!(
        std::fs::read_to_string(kicad["kicad_pcb"].as_str().unwrap())
            .unwrap()
            .contains("(general (thickness 2.4))")
    );
    let (undo, _) = session.tool("tx", json!({"action":"undo","revision":2}));
    assert_eq!(undo["revision"], 3);
    assert_eq!(cli("inspect", &["3", "--stackup"])["thickness_um"], 1600);
    session.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn independent_gltf_reader_checks_board_holes_copper_and_side_orientation() {
    let directory =
        std::env::temp_dir().join(format!("etchline-visual-glb-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let engine = Engine::new(&project, None);
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/imports/visual-sides.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"outline","min":[2,3],"max":[32,23]}]}),
        )
        .unwrap();
    let output = engine
        .call("export", json!({"format":"glb","revision":1}))
        .unwrap();
    let glb = Glb::open(Path::new(output["glb"].as_str().unwrap()));
    let document = gltf::Gltf::open(output["glb"].as_str().unwrap()).unwrap();
    let digest = |point: [f32; 3], axis: [f32; 4]| -> f32 {
        point.into_iter().zip(axis).map(|(a, b)| a * b).sum()
    };
    let mut cameras = 0;
    for node in document
        .default_scene()
        .unwrap()
        .nodes()
        .filter(|node| node.camera().is_some())
    {
        cameras += 1;
        let camera = node.camera().unwrap();
        let gltf::camera::Projection::Orthographic(projection) = camera.projection() else {
            panic!("expected orthographic view")
        };
        let [right, up, back, eye] = node.transform().matrix();
        assert!(right[0] > 0.0);
        assert_eq!(
            back[1].is_sign_positive(),
            camera.name() == Some("Assembled top")
        );
        assert!((projection.xmag() / projection.ymag() - 4.0 / 3.0).abs() < 1e-5);
        for x in [0.0, 0.02] {
            for y in [-0.001645, 0.001645] {
                for z in [0.0, 0.015] {
                    let relative = [x - eye[0], y - eye[1], z - eye[2]];
                    assert!(digest(relative, right).abs() < projection.xmag());
                    assert!(digest(relative, up).abs() < projection.ymag());
                    let depth = -digest(relative, back);
                    assert!((projection.znear()..projection.zfar()).contains(&depth));
                }
            }
        }
    }
    assert_eq!(cameras, 2);
    glb.bounds_mm("Board", [0.0, -0.8, 0.0], [20.0, 0.8, 15.0]);
    for y in [-0.8, 0.8] {
        assert!(!glb.solid_face_at_mm("Board", [3.0, y, 2.0]));
        assert!(!glb.solid_face_at_mm("Board", [3.49, y, 2.0]));
        assert!(glb.solid_face_at_mm("Board", [3.51, y, 2.0]));
        assert!(!glb.solid_face_at_mm("Board", [17.0, y, 9.95]));
        assert!(glb.solid_face_at_mm("Board", [17.16, y, 9.95]));
    }
    glb.bounds_mm("top/track/one", [1.875, 0.8, 3.925], [4.125, 0.835, 4.175]);
    glb.bounds_mm(
        "bottom/track/two",
        [13.875, -0.835, 9.825],
        [17.125, -0.8, 10.075],
    );
    glb.bounds_mm("top/T1.1", [3.45, 0.8, 3.5], [4.55, 0.835, 4.6]);
    glb.bounds_mm("bottom/B1.1", [13.45, -0.835, 9.4], [14.55, -0.8, 10.5]);
    glb.bounds_mm("top/body/T1", [3.375, 0.835, 4.0], [4.625, 1.635, 6.0]);
    glb.bounds_mm(
        "bottom/body/B1",
        [13.375, -1.635, 8.0],
        [14.625, -0.835, 10.0],
    );
    glb.bounds_mm(
        "top/orientation/T1",
        [4.125, 1.635, 4.25],
        [4.375, 1.645, 4.5],
    );
    glb.bounds_mm(
        "bottom/orientation/B1",
        [14.125, -1.645, 9.5],
        [14.375, -1.635, 9.75],
    );
    assert!(!glb.solid_face_at_mm("top/via/v1", [17.0, 0.835, 9.95]));
    assert!(glb.solid_face_at_mm("top/via/v1", [17.2, 0.835, 9.95]));
    let report: Value =
        serde_json::from_slice(&std::fs::read(output["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["revision"], 1);
    assert_eq!(report["frame"]["origin_native_um"], json!([2000, 3000]));
    assert_eq!(report["frame"]["unit"], "m");
    assert_eq!(
        report["thickness_m"],
        json!({"board":0.0016,"copper":0.000035})
    );
    assert_eq!(report["missing_component_models"], json!([]));
    assert_eq!(report["approximate_component_bodies"], json!(["B1", "T1"]));
    assert_eq!(report["omitted_board_drills"], json!([]));

    let cli = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("export")
        .arg(&project)
        .arg("1")
        .arg(directory.join("cli"))
        .arg("--glb")
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(
        std::fs::read(cli["glb"].as_str().unwrap()).unwrap(),
        std::fs::read(output["glb"].as_str().unwrap()).unwrap()
    );
    assert!(
        engine
            .call("export", json!({"format":"glb","revision":999}))
            .is_err()
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn revisioned_copper_stack_preserves_order_for_kicad_export() {
    let directory =
        std::env::temp_dir().join(format!("etchline-copper-stack-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    session.tool(
        "apply",
        json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
    );
    let layer_names = [
        "plane-gnd",
        "signal-a",
        "plane-power",
        "signal-b",
        "return",
        "signal-c",
    ];
    for (revision, count) in [(1, 0), (2, 2), (3, 4), (4, 6)] {
        let inner = &layer_names[..count];
        let (applied, _) = session.tool(
            "apply",
            json!({"revision":revision,"edits":[
                {"op":"set_copper_layers","inner":inner}
            ]}),
        );
        assert_eq!(applied["revision"], revision + 1);
        let expected: Vec<_> = std::iter::once("top")
            .chain(inner.iter().copied())
            .chain(std::iter::once("bottom"))
            .collect();
        let (report, _) =
            session.tool("inspect", json!({"view":"stackup","revision":revision + 1}));
        assert_eq!(report["copper_layers"], json!(expected));
        assert_eq!(report["thickness_um"], 1600);
    }
    let legacy = Command::new(bin)
        .arg("inspect")
        .arg(&project)
        .args(["1", "--stackup"])
        .output()
        .unwrap();
    assert!(
        legacy.status.success(),
        "{}",
        String::from_utf8_lossy(&legacy.stderr)
    );
    let legacy: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(legacy["copper_layers"], json!(["top", "bottom"]));

    let baseline = std::fs::read(&project).unwrap();
    let saved: Value = serde_json::from_slice(&baseline).unwrap();
    assert_eq!(saved["format"], 2);
    let (legacy_export, _) = session.tool("export", json!({"revision":1}));
    let legacy: Value =
        serde_json::from_slice(&std::fs::read(legacy_export["native"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(legacy["format"], 1);
    for inner in [
        vec!["first", "TOP"],
        vec!["plane", "Plane"],
        vec!["invalid name"],
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({"name":"apply","arguments":{
                "revision":5,"edits":[{"op":"set_board_thickness","thickness_mm":2.0},
                {"op":"set_copper_layers","inner":inner}]
            }}),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(std::fs::read(&project).unwrap(), baseline);
    }
    let (reply, _) = session.tool("export", json!({"revision":5,"format":"kicad_pcb"}));
    let kicad = std::fs::read_to_string(reply["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(kicad.contains("(6 \"In6.Cu\" signal \"signal-c\") (31 \"B.Cu\" signal)"));
    let (legacy, _) = session.tool("export", json!({"revision":1,"format":"kicad_pcb"}));
    assert!(
        std::fs::read_to_string(legacy["kicad_pcb"].as_str().unwrap())
            .unwrap()
            .contains("(layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)")
    );
    session.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn multilayer_history_replays_across_interfaces_and_keeps_fabrication_deterministic() {
    let directory = std::env::temp_dir().join(format!(
        "etchline-multilayer-history-{}",
        std::process::id()
    ));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    let (initial, _) = session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"footprint","id":"terminal","revision":1,"description":"Terminal","source":"Replay test",
                "pads":{"1":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"A","part":"terminal","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"terminal","library_revision":1,"at":[16,6],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["A.1","B.1"]},
            {"op":"inner_track","id":"bridge","net":"N","layer":"signal","from":[4,6],"to":[16,6],"width":0.2}
        ]}),
    );
    assert_eq!(initial["revision"], 1);

    let cli_stackup = Command::new(bin)
        .arg("inspect")
        .arg(&project)
        .args(["1", "--stackup"])
        .output()
        .unwrap();
    assert!(cli_stackup.status.success());
    let cli_stackup: Value = serde_json::from_slice(&cli_stackup.stdout).unwrap();
    assert_eq!(
        cli_stackup["copper_layers"],
        json!(["top", "signal", "plane", "bottom"])
    );

    let (historical, _) = session.tool("export", json!({"revision":1,"format":"fab"}));
    let historical_bytes = std::fs::read(historical["zip"].as_str().unwrap()).unwrap();
    let historical_layer = {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&historical_bytes)).unwrap();
        let mut layer = String::new();
        archive
            .by_name("copper-L2.gbr")
            .unwrap()
            .read_to_string(&mut layer)
            .unwrap();
        layer
    };
    let parsed =
        gerber_parser::parse(std::io::BufReader::new(historical_layer.as_bytes())).unwrap();
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    assert!(historical_layer.contains("%TF.FileFunction,Copper,L2,Inr*%"));

    let thickness = directory.join("thickness.json");
    std::fs::write(
        &thickness,
        br#"[{"op":"set_board_thickness","thickness_mm":2.0}]"#,
    )
    .unwrap();
    let applied = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("1")
        .arg(&thickness)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&applied.stdout).unwrap()["revision"],
        2
    );

    let (undone, _) = session.tool("tx", json!({"revision":2,"action":"undo"}));
    assert_eq!(undone["revision"], 3);
    let bytes_before_failure = std::fs::read(&project).unwrap();
    let (failed, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":3,"edits":[
            {"op":"set_copper_layers","inner":["plane"]}
        ]}}),
    );
    assert_eq!(failed["isError"], true, "{failed}");
    assert_eq!(std::fs::read(&project).unwrap(), bytes_before_failure);

    let restored_stackup = Command::new(bin)
        .arg("inspect")
        .arg(&project)
        .args(["3", "--stackup"])
        .output()
        .unwrap();
    assert!(restored_stackup.status.success());
    let restored_stackup: Value = serde_json::from_slice(&restored_stackup.stdout).unwrap();
    assert_eq!(
        restored_stackup["copper_layers"],
        cli_stackup["copper_layers"]
    );
    assert_eq!(restored_stackup["thickness_um"], 1600);

    let (restored, _) = session.tool("export", json!({"revision":3,"format":"fab"}));
    let restored_bytes = std::fs::read(restored["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&restored_bytes)).unwrap();
    let mut restored_layer = String::new();
    archive
        .by_name("copper-L2.gbr")
        .unwrap()
        .read_to_string(&mut restored_layer)
        .unwrap();
    assert_eq!(restored_layer, historical_layer);

    let cli_export = Command::new(bin)
        .arg("export")
        .arg(&project)
        .arg("3")
        .arg(directory.join("cli"))
        .arg("--fab")
        .output()
        .unwrap();
    assert!(
        cli_export.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_export.stderr)
    );
    let cli_export: Value = serde_json::from_slice(&cli_export.stdout).unwrap();
    assert_eq!(
        std::fs::read(cli_export["zip"].as_str().unwrap()).unwrap(),
        restored_bytes
    );
    session.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn inner_layer_tracks_report_real_layer_and_check_its_clearance() {
    let directory =
        std::env::temp_dir().join(format!("etchline-inner-tracks-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    let (initial, _) = session.tool("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,3],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[15,3],"rotation":0,"side":"top"},
        {"op":"connect","net":"A","pads":["R1.1","R2.1"]},
        {"op":"connect","net":"B","pads":["R1.2","R2.2"]},
        {"op":"track","id":"outer","net":"A","side":"top","from":[4,8],"to":[16,8],"width":0.2},
        {"op":"inner_track","id":"inner","net":"B","layer":"signal","from":[4,8],"to":[16,8],"width":0.2}
    ]}));
    assert_eq!(initial["revision"], 1);
    let report = |session: &mut mcp::Session, view, revision| {
        let (summary, _) = session.tool("inspect", json!({"view":view,"revision":revision}));
        serde_json::from_slice::<Value>(
            &std::fs::read(summary["report"].as_str().unwrap()).unwrap(),
        )
        .unwrap()
    };
    assert!(
        !report(&mut session, "board", 1)["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "short")
    );
    let copper = report(&mut session, "copper", 1);
    assert!(
        copper["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "track/inner" && item["layer"] == "signal")
    );

    let svg = session
        .tool(
            "export",
            json!({
                "revision":1,"format":"svg","inner_layer":"signal"
            }),
        )
        .0;
    let svg_path = svg["svg"].as_str().unwrap();
    let svg = std::fs::read_to_string(svg_path).unwrap();
    assert!(svg.contains("data-view=\"signal\""));
    assert!(svg.contains("data-item=\"track/inner\""));
    assert!(!svg.contains("data-item=\"track/outer\""));
    let png_pixel = |reply: &Value| {
        let file = std::fs::File::open(reply["png"].as_str().unwrap()).unwrap();
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        let mut bytes = vec![0; decoder.output_buffer_size().unwrap()];
        let info = decoder.next_frame(&mut bytes).unwrap();
        let index = (384 * info.width as usize + 474) * 3;
        <[u8; 3]>::try_from(&bytes[index..index + 3]).unwrap()
    };
    let signal = session
        .tool("export", json!({"revision":1,"inner_layer":"signal"}))
        .0;
    let plane = session
        .tool("export", json!({"revision":1,"inner_layer":"plane"}))
        .0;
    assert_ne!(png_pixel(&signal), png_pixel(&plane));
    let preview = Command::new(bin)
        .arg("export")
        .arg(&project)
        .arg("1")
        .arg(directory.join("cli"))
        .args(["--svg", "--inner-layer", "signal"])
        .output()
        .unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let preview: Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(
        std::fs::read_to_string(preview["svg"].as_str().unwrap()).unwrap(),
        svg
    );
    for (revision, layer) in [(0, "signal"), (1, "unknown")] {
        let (failed, _) = session.request(
            "tools/call",
            json!({"name":"export","arguments":{
                "revision":revision,"format":"svg","inner_layer":layer
            }}),
        );
        assert_eq!(failed["isError"], true);
        assert!(failed.to_string().contains("unknown inner copper layer"));
    }

    let batch = directory.join("short.json");
    std::fs::write(&batch, br#"[{"op":"inner_track","id":"conflict","net":"A","layer":"signal","from":[6,8],"to":[14,8],"width":0.2}]"#).unwrap();
    let cli = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("1")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let check = report(&mut session, "board", 2);
    assert!(check["issues"].as_array().unwrap().iter().any(|issue| {
        issue["code"] == "short"
            && issue["layer"] == "signal"
            && issue["items"] == json!(["track/inner", "track/conflict"])
    }));
    let baseline = std::fs::read(&project).unwrap();
    for arguments in [
        json!({"revision":2,"edits":[{"op":"set_copper_layers","inner":["plane"]}]}),
        json!({"revision":2,"edits":[{"op":"inner_track","id":"bad","net":"A","layer":"unknown","from":[6,8],"to":[14,8],"width":0.2}]}),
    ] {
        let (bad, _) = session.request("tools/call", json!({"name":"apply","arguments":arguments}));
        assert_eq!(bad["isError"], true, "{bad}");
        assert_eq!(std::fs::read(&project).unwrap(), baseline);
    }
    session.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn through_vias_and_pads_connect_inner_layers_of_a_multilayer_board() {
    let directory =
        std::env::temp_dir().join(format!("etchline-through-via-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    session.tool("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"footprint","id":"smd-test","revision":1,"description":"Terminal","source":"Test fixture",
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"footprint","id":"pth-test","revision":1,"description":"Terminal","source":"Test fixture",
            "pads":{"1":{"at":[0,0],"diameter":1.2,"drill":0.6}}},
        {"op":"place","id":"A","part":"smd-test","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"pth-test","library_revision":1,"at":[16,6],"rotation":0,"side":"bottom"},
        {"op":"connect","net":"N","pads":["A.1","B.1"]},
        {"op":"track","id":"entry","net":"N","side":"top","from":[4,6],"to":[8,6],"width":0.2},
        {"op":"inner_track","id":"bridge","net":"N","layer":"signal","from":[8,6],"to":[16,6],"width":0.2}
    ]}));
    let inspect = |session: &mut mcp::Session, revision| {
        session
            .tool(
                "inspect",
                json!({"revision":revision,"view":"ratsnest","net":"N"}),
            )
            .0
    };
    assert_eq!(inspect(&mut session, 1)["connections"], 1);
    let batch = directory.join("via.json");
    std::fs::write(
        &batch,
        br#"[{"op":"via","id":"transition","net":"N","at":[8,6],"diameter":0.6,"drill":0.3}]"#,
    )
    .unwrap();
    let output = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("1")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(inspect(&mut session, 2)["connections"], 0);
    assert_eq!(inspect(&mut session, 1)["connections"], 1);
    let copper = session
        .tool("inspect", json!({"revision":2,"view":"copper"}))
        .0;
    let copper: Value =
        serde_json::from_slice(&std::fs::read(copper["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert!(copper["objects"].as_array().unwrap().iter().any(|item| {
        item["id"] == "via/transition"
            && item["layers"] == json!(["top", "signal", "plane", "bottom"])
    }));
    let (engineering, _) = session.tool("export", json!({"revision":2,"format":"glb"}));
    let mesh = Glb::open(Path::new(engineering["glb"].as_str().unwrap()));
    mesh.bounds_mm(
        "inner/signal/track/bridge",
        [7.9, 0.2492, 5.9],
        [16.1, 0.2842, 6.1],
    );
    mesh.bounds_mm(
        "inner/plane/via/transition",
        [7.7, -0.2842, 5.7],
        [8.3, -0.2492, 6.3],
    );
    let report: Value = serde_json::from_reader(
        std::fs::File::open(engineering["report"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let depths = report["inner_copper_layers"].as_array().unwrap();
    assert_eq!(depths[0]["name"], "signal");
    assert_eq!(depths[1]["name"], "plane");
    assert!((depths[0]["center_y_m"].as_f64().unwrap() - 0.0016 / 6.0).abs() < 1e-12);
    assert!((depths[1]["center_y_m"].as_f64().unwrap() + 0.0016 / 6.0).abs() < 1e-12);
    let output = Command::new(bin)
        .arg("export")
        .arg(&project)
        .arg("2")
        .arg(directory.join("cli"))
        .arg("--glb")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        std::fs::read(cli["glb"].as_str().unwrap()).unwrap(),
        std::fs::read(engineering["glb"].as_str().unwrap()).unwrap()
    );
    let (fabrication, _) = session.tool("export", json!({"revision":2,"format":"fab"}));
    let archive = std::fs::File::open(fabrication["zip"].as_str().unwrap()).unwrap();
    let mut bundle = zip::ZipArchive::new(archive).unwrap();
    let manifest: Value =
        serde_json::from_reader(bundle.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(
        manifest["copper_layers"],
        json!([
            {"name":"top","index":1,"file":"copper-top.gbr"},
            {"name":"signal","index":2,"file":"copper-L2.gbr"},
            {"name":"plane","index":3,"file":"copper-L3.gbr"},
            {"name":"bottom","index":4,"file":"copper-bottom.gbr"}
        ])
    );
    for (name, function) in [
        ("copper-top.gbr", "Copper,L1,Top"),
        ("copper-L2.gbr", "Copper,L2,Inr"),
        ("copper-L3.gbr", "Copper,L3,Inr"),
        ("copper-bottom.gbr", "Copper,L4,Bot"),
    ] {
        let mut layer = String::new();
        bundle
            .by_name(name)
            .unwrap()
            .read_to_string(&mut layer)
            .unwrap();
        assert!(layer.contains(&format!("%TF.FileFunction,{function}*%")));
        assert_eq!(
            layer.matches("D01*").count(),
            usize::from(matches!(name, "copper-top.gbr" | "copper-L2.gbr"))
        );
        assert!(layer.contains("X8000000Y9000000D03*"), "{name}");
        let result = gerber_parser::parse(std::io::BufReader::new(layer.as_bytes())).unwrap();
        assert!(result.errors().is_empty(), "{name}: {:?}", result.errors());
    }
    let mut drill = String::new();
    bundle
        .by_name("plated.drl")
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert!(drill.contains("TF.FileFunction,Plated,1,4,PTH"));
    assert!(drill.contains("X8.000Y9.000"));
    drop(bundle);
    session.close();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn partial_vias_connect_and_project_only_their_declared_layers() {
    let directory =
        std::env::temp_dir().join(format!("etchline-partial-via-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    let batch = directory.join("vias.json");
    let edits = json!([
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"footprint","id":"terminal","revision":1,"description":"Terminal","source":"Test fixture",
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"A","part":"terminal","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"terminal","library_revision":1,"at":[16,6],"rotation":0,"side":"bottom"},
        {"op":"connect","net":"N","pads":["A.1","B.1"]},
        {"op":"track","id":"entry","net":"N","side":"top","from":[4,6],"to":[8,6],"width":0.2},
        {"op":"inner_track","id":"signal-bridge","net":"N","layer":"signal","from":[8,6],"to":[12,6],"width":0.2},
        {"op":"inner_track","id":"plane-bridge","net":"N","layer":"plane","from":[12,6],"to":[16,6],"width":0.2},
        {"op":"via","id":"blind","net":"N","at":[8,6],"diameter":0.6,"drill":0.3,
            "span":{"from":"top","to":"signal"}},
        {"op":"via","id":"buried","net":"N","at":[12,6],"diameter":0.6,"drill":0.3,
            "span":{"from":"signal","to":"plane"}}
    ]);
    std::fs::write(&batch, edits.to_string()).unwrap();
    let output = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let inspect = |session: &mut mcp::Session, revision| {
        session
            .tool(
                "inspect",
                json!({"revision":revision,"view":"ratsnest","net":"N"}),
            )
            .0
    };
    assert_eq!(inspect(&mut session, 1)["connections"], 1);
    let copper = session
        .tool("inspect", json!({"revision":1,"view":"copper"}))
        .0;
    let report = std::fs::File::open(copper["report"].as_str().unwrap()).unwrap();
    let report: Value = serde_json::from_reader(report).unwrap();
    for (id, layers) in [
        ("via/blind", json!(["top", "signal"])),
        ("via/buried", json!(["signal", "plane"])),
    ] {
        assert!(
            report["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| { item["id"] == id && item["layers"] == layers })
        );
    }
    for (selection, has_blind, has_buried) in [
        (json!({"side":"top"}), true, false),
        (json!({"inner_layer":"signal"}), true, true),
        (json!({"inner_layer":"plane"}), false, true),
        (json!({"side":"bottom"}), false, false),
    ] {
        let mut request = json!({"revision":1,"format":"svg"});
        request
            .as_object_mut()
            .unwrap()
            .extend(selection.as_object().unwrap().clone());
        let (reply, _) = session.tool("export", request);
        let svg = std::fs::read_to_string(reply["svg"].as_str().unwrap()).unwrap();
        assert_eq!(svg.contains(r#"data-item="via/blind""#), has_blind);
        assert_eq!(svg.contains(r#"data-item="via/buried""#), has_buried);
    }
    let (engineering, _) = session.tool("export", json!({"revision":1,"format":"glb"}));
    let mesh = Glb::open(Path::new(engineering["glb"].as_str().unwrap()));
    assert!(!mesh.solid_face_at_mm("Board", [8.0, 0.8, 6.0]));
    assert!(mesh.solid_face_at_mm("Board", [8.0, -0.8, 6.0]));
    assert!(mesh.solid_face_at_mm("Board", [8.0, 0.24916667, 6.0]));
    for y in [-0.8, -0.28416667, 0.28416667, 0.8] {
        assert!(
            mesh.solid_face_at_mm("Board", [12.0, y, 6.0]),
            "buried cap at {y}"
        );
    }
    assert!(!mesh.solid_face_at_mm("inner/signal/via/buried", [12.0, 0.24916667, 6.0]));
    for arguments in [
        json!({"revision":1,"format":"glb","render":{}}),
        json!({"revision":1,"format":"stl"}),
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({
                "name":"export","arguments":arguments
            }),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert!(
            reply.to_string().contains("blind or buried vias"),
            "{reply}"
        );
    }
    let before = std::fs::read(&project).unwrap();
    for edit in [
        json!({"op":"set_copper_layers","inner":["plane","signal"]}),
        json!({"op":"via","id":"bad","net":"N","at":[14,10],"diameter":0.6,"drill":0.3,
            "span":{"from":"top","to":"missing"}}),
        json!({"op":"via","id":"bad","net":"N","at":[14,10],"diameter":0.6,"drill":0.3,
            "span":{"from":"top","to":"top"}}),
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({
                "name":"apply","arguments":{"revision":1,"edits":[edit]}
            }),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(std::fs::read(&project).unwrap(), before);
    }
    session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"via","id":"exit","net":"N","at":[16,6],"diameter":0.6,"drill":0.3,
                "span":{"from":"plane","to":"bottom"}}
        ]}),
    );
    assert_eq!(inspect(&mut session, 2)["connections"], 0);
    assert_eq!(inspect(&mut session, 1)["connections"], 1);
    let (reply, _) = session.tool("export", json!({"revision":2,"format":"fab"}));
    let archive_path = reply["zip"].as_str().unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(archive_path).unwrap()).unwrap();
    let manifest: Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(
        manifest["partial_drills"],
        json!([
            {"file":"plated-L1-L2.drl","layers":[1,2],"kind":"Blind"},
            {"file":"plated-L2-L3.drl","layers":[2,3],"kind":"Buried"},
            {"file":"plated-L3-L4.drl","layers":[3,4],"kind":"Blind"}
        ])
    );
    assert!(archive.by_name("plated.drl").is_err());
    for (name, span, x) in [
        ("plated-L1-L2.drl", "1,2,Blind", "8.000"),
        ("plated-L2-L3.drl", "2,3,Buried", "12.000"),
        ("plated-L3-L4.drl", "3,4,Blind", "16.000"),
    ] {
        let mut program = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut program)
            .unwrap();
        assert_eq!(
            program,
            format!(
                "M48\n; #@! TF.FileFunction,Plated,{span}\nMETRIC\n;TYPE=PLATED\nT01C0.300\n%\nG05\nT01\nX{x}Y9.000\nM30\n"
            )
        );
    }
    for (name, lands) in [
        ("copper-top.gbr", [true, false, false]),
        ("copper-L2.gbr", [true, true, false]),
        ("copper-L3.gbr", [false, true, true]),
        ("copper-bottom.gbr", [false, false, true]),
    ] {
        let mut copper = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut copper)
            .unwrap();
        for (x, expected) in [8000000, 12000000, 16000000].into_iter().zip(lands) {
            assert_eq!(
                copper.contains(&format!("X{x}Y9000000D03*")),
                expected,
                "{name}"
            );
        }
    }
    let cli_output = Command::new(bin)
        .arg("export")
        .arg(&project)
        .arg("2")
        .arg(directory.join("cli"))
        .arg("--fab")
        .output()
        .unwrap();
    assert!(
        cli_output.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli_output.stdout).unwrap();
    assert_eq!(
        std::fs::read(cli_reply["zip"].as_str().unwrap()).unwrap(),
        std::fs::read(archive_path).unwrap()
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn router_uses_inner_copper_when_both_outer_faces_are_blocked() {
    let directory =
        std::env::temp_dir().join(format!("etchline-inner-route-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let mut session = mcp::Session::spawn(bin, &project, &directory.join("mcp"), None);
    session.tool("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,7],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,7],"rotation":0,"side":"top"},
        {"op":"connect","net":"SDA","pads":["R1.2","R2.1"]},
        {"op":"connect","net":"WALL","pads":["R1.1"]},
        {"op":"track","id":"top-wall","net":"WALL","side":"top","from":[11,0.35],"to":[11,15.65],"width":0.2},
        {"op":"track","id":"bottom-wall","net":"WALL","side":"bottom","from":[11,0.35],"to":[11,15.65],"width":0.2},
        {"op":"lock_copper","objects":["track/top-wall","track/bottom-wall"]}
    ]}));
    let input = std::fs::read(&project).unwrap();
    let cli_project = directory.join("cli.etch");
    std::fs::write(&cli_project, &input).unwrap();
    let (reply, _) = session.tool("apply", json!({"revision":1,"route":"route SDA"}));
    assert_eq!(reply["unresolved"], json!([]), "{reply}");
    let (drc, _) = session.tool("inspect", json!({"revision":2}));
    assert_eq!(drc["issue_count"], 0, "{drc}");
    etchline::project::with_project(&project, false, |project| {
        let before = project.board(1)?;
        let after = project.board(2)?;
        assert_eq!(after.tracks["top-wall"], before.tracks["top-wall"]);
        assert_eq!(after.tracks["bottom-wall"], before.tracks["bottom-wall"]);
        assert_eq!(after.vias.len(), 2);
        assert!(after.vias.values().all(|via| via.span.is_none()));
        assert!(after.tracks.values().any(|track| track.net == "SDA" &&
            matches!(&track.layer, etchline::model::TrackLayer::Inner { layer } if layer == "signal" || layer == "plane")));
        Ok(())
    }).unwrap();
    let output = Command::new(bin)
        .arg("route")
        .arg(&cli_project)
        .arg("1")
        .arg("SDA")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read(&cli_project).unwrap(),
        std::fs::read(&project).unwrap()
    );
    let partial_project = directory.join("partial.etch");
    std::fs::write(&partial_project, &input).unwrap();
    let mut partial = mcp::Session::spawn(bin, &partial_project, &directory.join("partial"), None);
    let spans = json!([{"from":"top","to":"signal"}]);
    let (rejected, _) = partial.request(
        "tools/call",
        json!({
            "name":"apply","arguments":{"revision":1,"edits":[
                {"op":"set_via_spans","net":"SDA","spans":[spans[0].clone(),spans[0].clone()]}
            ]}
        }),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert_eq!(std::fs::read(&partial_project).unwrap(), input);
    partial.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"set_via_spans","net":"SDA","spans":spans}
        ]}),
    );
    let (stackup, _) = partial.tool("inspect", json!({"revision":2,"view":"stackup"}));
    assert_eq!(stackup["routing_via_spans"]["SDA"], spans);
    let output = Command::new(bin)
        .arg("route")
        .arg(&partial_project)
        .arg("2")
        .arg("SDA")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["unresolved"], json!([]), "{result}");
    etchline::project::with_project(&partial_project, false, |project| {
        let board = project.board(3)?;
        assert_eq!(board.vias.len(), 2);
        assert!(board.vias.values().all(|via| {
            via.span
                .as_ref()
                .is_some_and(|span| span.from == "top" && span.to == "signal")
        }));
        let issues = etchline::geometry::check(board);
        assert!(issues.is_empty(), "{issues:?}");
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn glb_inner_copper_bounds_match_physical_inspection_elevations() {
    let directory =
        std::env::temp_dir().join(format!("etchline-physical-inner-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let project = directory.join("board.etch");
    let mut client = mcp::Session::spawn(
        env!("CARGO_BIN_EXE_etchline"),
        &project,
        &directory.join("mcp"),
        None,
    );
    client.tool("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,14]},
        {"op":"set_physical_stackup","inner":["signal"],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"signal","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"signal","thickness_mm":0.12},{"upper":"signal","lower":"bottom","thickness_mm":1.392}]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,9],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["P.POS"]},
        {"op":"inner_track","id":"route","net":"N","layer":"signal","from":[8,6],"to":[16,6],"width":0.2}
    ]}));
    let inspection = client.tool("inspect", json!({"view":"stackup"})).0;
    let conductor = &inspection["physical_stackup"]["conductors"][1];
    let bottom = (conductor["bottom_um"].as_f64().unwrap() / 1000.0) as f32;
    let top = (conductor["top_um"].as_f64().unwrap() / 1000.0) as f32;
    let (glb, _) = client.tool("export", json!({"format":"glb"}));
    let mesh = Glb::open(Path::new(glb["glb"].as_str().unwrap()));
    mesh.bounds_mm(
        "inner/signal/track/route",
        [7.9, bottom, 5.9],
        [16.1, top, 6.1],
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(glb["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["inner_copper_depth_source"], "physical_stackup");
    assert!(
        (report["inner_copper_layers"][0]["thickness_m"]
            .as_f64()
            .unwrap()
            - 0.000018)
            .abs()
            < 1e-12
    );
    client.close();
    std::fs::remove_dir_all(directory).unwrap();
}
