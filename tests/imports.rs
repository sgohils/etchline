use etchline::engine::Engine;
use etchline::model::Side;
use etchline::project::with_project;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "etchline-imports-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn asset(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn project(&self) -> PathBuf {
        self.0.join("board.etch")
    }
}

#[test]
fn kicad_round_trip_preserves_stackup_metadata_through_native_sidecar() {
    let dir = Workspace::new();
    let source = dir.project();
    let engine = Engine::new(&source, Some(dir.0.join("exports")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"CUSTOM":{"name":"Preserved laminate","source":"Local specification"}},
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"CUSTOM"}],
            "thickness_mm":1.6,"fabrication_profile":"prototype"}
    ]})).unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    assert!(Path::new(exported["stackup_sidecar"].as_str().unwrap()).is_file());
    let destination = dir.0.join("round-trip.etch");
    Engine::new(&destination, None)
        .call(
            "import",
            json!({
                "revision":0,"format":"kicad_pcb","path":exported["kicad_pcb"],"preview":false
            }),
        )
        .unwrap();
    let report = Engine::new(&destination, None)
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(
        report["physical_stackup"]["fabrication_profile"],
        "prototype"
    );
    assert_eq!(
        report["physical_stackup"]["materials"]["CUSTOM"]["name"],
        "Preserved laminate"
    );
    assert_eq!(report["physical_stackup"]["dielectrics"][0]["id"], "core");
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn asset(revision: u64, format: &str, path: &Path, preview: bool) -> Value {
    json!({"revision":revision,"format":format,"path":path,"preview":preview})
}

#[cfg(unix)]
#[test]
fn cli_previews_and_applies_a_footprint_from_a_non_utf8_path() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let dir = Workspace::new();
    let project = dir.project();
    let footprint = dir
        .0
        .join(OsString::from_vec(b"connector-\xff.kicad_mod".to_vec()));
    let original = include_bytes!("../fixtures/imports/broader-connector.kicad_mod");
    fs::write(&footprint, original).unwrap();

    for preview in [true, false] {
        let mut import = Command::new(BIN);
        import
            .arg("import")
            .arg(&project)
            .args(["0", "kicad"])
            .arg(&footprint);
        if preview {
            import.arg("--preview");
        }
        let reply = import.output().unwrap();
        assert!(reply.status.success(), "{:?}", reply.stderr);
        let report: Value = serde_json::from_slice(&reply.stdout).unwrap();
        if preview {
            assert_eq!(report["ready"], true);
            assert!(!project.exists());
        } else {
            assert_eq!(report["revision"], 1);
        }
    }
    with_project(&project, false, |project| {
        assert!(project.board(1)?.custom.contains_key("BROADER-CONNECTOR"));
        Ok(())
    })
    .unwrap();
    assert_eq!(fs::read(footprint).unwrap(), original);
}

#[test]
fn imports_rotated_plated_slots_and_mirrors_their_offsets() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let fixture = Path::new("fixtures/imports/broader-connector.kicad_mod");
    let preview = engine
        .call("import", asset(0, "kicad", fixture, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    engine
        .call("import", asset(0, "kicad", fixture, false))
        .unwrap();
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"outline","min":[0,0],"max":[30,20]},
        {"op":"place","id":"J","part":"BROADER-CONNECTOR","library_revision":1,"at":[5,10],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    with_project(&project, false, |project| {
        let board = project.board(2)?;
        let pad = &board.components["J"].pads["1"];
        let slot = pad.slot.unwrap();
        assert_eq!(slot.center, [3000, 9000]);
        assert_eq!(slot.ends(), [[2650, 9606], [3350, 8394]]);
        assert_eq!((slot.width, slot.length), (800, 2200));
        assert_eq!(pad.side, Side::Bottom);
        assert_eq!([0, 1].map(|i| (pad.a[i] + pad.b[i]) / 2), [3013, 8777]);
        assert!(etchline::geometry::check(board).is_empty());
        Ok(())
    })
    .unwrap();
    for (revision, rotation, side) in [(2, 0, "top"), (3, 90, "bottom")] {
        engine
            .call(
                "apply",
                json!({"revision":revision,"edits":[
                    {"op":"move_component","id":"J","at":[5,10],"rotation":rotation,"side":side}
                ]}),
            )
            .unwrap();
    }
    with_project(&project, false, |project| {
        assert_eq!(
            project.board(4)?.components["J"].pads,
            project.board(2)?.components["J"].pads
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn invalid_plated_slots_leave_the_source_revision_unchanged() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[30,20]}
            ]}),
        )
        .unwrap();
    let original = fs::read(&project).unwrap();
    for (width, length, center, diagnostic) in [
        (0.2, 1.2, [0.0, 0.0], "minimum width"),
        (0.8, 0.8, [0.0, 0.0], "end-to-end length"),
        (0.8, 2.2, [1.0, 0.0], "annular ring"),
    ] {
        let mut request = json!({"revision":1,"preview":true,"footprint":{
            "op":"footprint","id":"BAD","revision":1,"description":"Invalid slot","source":"Etchline",
            "pads":{"1":{"at":[0,0],"shape":{"size":[3,1.5]},
                "slot":{"center":center,"width":width,"length":length}}}
        }});
        let result = engine.call("import", request.clone()).unwrap();
        assert_eq!(result["ready"], false, "{result}");
        assert!(
            result["preview"]["errors"].to_string().contains(diagnostic),
            "{result}"
        );
        request["preview"] = json!(false);
        assert!(engine.call("import", request).is_err());
        assert_eq!(fs::read(&project).unwrap(), original);
    }
}

#[test]
fn checks_pin_assignments_and_revision_without_partial_writes() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let place: Value =
        serde_json::from_str(include_str!("../fixtures/imports/usb-uart-placement.json")).unwrap();
    let mut edits = place.as_array().unwrap().clone();
    edits.retain(|item| item["id"] != "J2");
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let original = fs::read(&project).unwrap();
    for source in [
        r#"{"version":2,"nets":[{"name":"GND","pins":["J1.GND"]}]}"#,
        r#"{"version":1,"nets":[{"name":"GND","pins":["J1.GND"]},{"name":"TX","pins":["J1.BAD","X.1"]}]}"#,
        r#"{"version":1,"nets":[{"name":"GND","pins":["J1.GND"]},{"name":"TX","pins":["J1.GND"]}]}"#,
        r#"{"version":1,"nets":[{"name":"GND","pins":["J1.GND"]},{"name":"GND","pins":["U1.7"]}]}"#,
    ] {
        let path = dir.asset("net.json", source);
        let preview = engine
            .call("import", asset(1, "netlist", &path, true))
            .unwrap();
        assert_eq!(preview["ready"], false, "{preview}");
        if source.contains("BAD") {
            assert_eq!(
                preview["preview"]["missing_mappings"],
                json!(["J1.BAD", "X.1"])
            );
        }
        let error = engine
            .call("import", asset(1, "netlist", &path, false))
            .unwrap_err();
        if source.contains("BAD") {
            let error: Value = serde_json::from_str(&error.to_string()).unwrap();
            assert_eq!(error["code"], "import_blocked");
            assert_eq!(error["current_revision"], 1);
            assert_eq!(report::read(error), preview);
        }
        assert_eq!(fs::read(&project).unwrap(), original);
    }
    let valid = dir.asset(
        "net.json",
        r#"{"version":1,"nets":[{"name":"GND","pins":["J1.GND","U1.7"]}]}"#,
    );
    let stale = engine
        .call("import", asset(0, "netlist", &valid, false))
        .unwrap_err();
    assert!(stale.to_string().contains("stale_revision"));
    assert_eq!(fs::read(&project).unwrap(), original);
    assert_eq!(
        engine
            .call("import", asset(1, "netlist", &valid, false))
            .unwrap()["revision"],
        2
    );
    let conflict = dir.asset(
        "net.json",
        r#"{"version":1,"nets":[{"name":"VBUS","pins":["J1.GND"]}]}"#,
    );
    assert!(
        engine
            .call("import", asset(2, "netlist", &conflict, false))
            .unwrap_err()
            .to_string()
            .contains("assigned")
    );
}

#[test]
fn previews_are_read_only_and_cli_matches_the_engine() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let path = Path::new("fixtures/imports/usb-uart-outline.svg");
    let expected = engine.call("import", asset(0, "svg", path, true)).unwrap();
    let cli = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "import",
            project.to_str().unwrap(),
            "0",
            "svg",
            path.to_str().unwrap(),
            "--preview",
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&cli.stdout).unwrap(),
        expected
    );
    assert_eq!(expected["ready"], true);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);

    let bad = dir.asset(
        "outline.svg",
        r#"<svg width="100%" height="27mm"><rect width="38" height="27"/></svg>"#,
    );
    let failed = engine.call("import", asset(0, "svg", &bad, true)).unwrap();
    assert_eq!(failed["ready"], false);
    assert!(
        failed["preview"]["errors"][0]
            .as_str()
            .unwrap()
            .contains("unit")
    );
    assert!(engine.call("import", asset(0, "svg", &bad, false)).is_err());
    assert!(!project.exists());
}

#[test]
fn repeated_failed_import_previews_leave_only_their_input_and_preserve_project() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]}
            ]}),
        )
        .unwrap();
    let before = fs::read(&project).unwrap();
    let malformed = dir.asset("bad.svg", "<svg width=\"100%\"><rect/></svg>");
    for _ in 0..128 {
        let response = engine
            .call(
                "import",
                json!({
                    "revision":1,"format":"svg","path":malformed,"preview":true
                }),
            )
            .unwrap();
        assert_eq!(response["ready"], false);
        assert!(response.get("report").is_none());
    }
    assert_eq!(fs::read(&project).unwrap(), before);
    let mut names: Vec<_> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["bad.svg", "board.etch", "board.etch.lock"]);
}

#[test]
fn kicad_maps_capsules_legend_and_nonplated_drills_through_placement() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let kicad = dir.asset("part.kicad_mod",r#"
        (footprint "DEMO" (layer "F.Cu")
          (pad "" smd oval (at 1 2 90) (size 2 1) (layers "F.Cu" "F.Mask"))
          (pad "B" smd circle (at 3 1) (size 1 1) (layers "B.Cu"))
          (pad "0" np_thru_hole circle (at -1 0) (size 1 1) (drill 1) (layers "*.Cu" "*.Mask"))
          (fp_rect (start 0 0) (end 3 3) (stroke (width 0.15) (type solid)) (fill none) (layer "B.SilkS")))
    "#);
    let preview = engine
        .call("import", asset(0, "kicad", &kicad, true))
        .unwrap();
    let preview = report::read(preview);
    assert_eq!(preview["preview"]["units"], "mm");
    assert_eq!(
        preview["preview"]["missing_mappings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        engine
            .call("import", asset(0, "kicad", &kicad, false))
            .is_err()
    );
    assert!(!project.exists());
    let mut request = asset(0, "kicad", &kicad, false);
    request["options"] = json!({"pin_map":{"#1":"A"}});
    engine.call("import", request).unwrap();
    engine.call("apply",json!({"revision":1,"edits":[
        {"op":"place","id":"P1","part":"DEMO","library_revision":1,"at":[10,10],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    with_project(&project, false, |p| {
        let board = p.board(2)?;
        let local = &board.custom["DEMO"][&1];
        assert_eq!(local.geometry.pad_numbers["A"], "");
        assert_eq!(local.geometry.kicad_name.as_deref(), Some("DEMO"));
        assert_eq!(local.geometry.hole_numbers, ["0"]);
        assert_eq!(local.pads["A"].a, [1000, 2500]);
        assert_eq!(local.pads["A"].b, [1000, 1500]);
        assert!(local.source.contains("KiCad DEMO"));
        let pad = board.pad("P1.A")?;
        assert_eq!(
            (pad.a, pad.b, pad.diameter, pad.side),
            ([7500, 9000], [8500, 9000], 1000, Side::Bottom)
        );
        assert_eq!(board.pad("P1.B")?.side, Side::Top);
        assert!(board.pad("P1.0").is_err());
        assert_eq!(board.holes["P1.hole.1"].at, [10000, 11000]);
        assert_eq!(board.silk.len(), 4);
        assert!(board.silk.values().all(|line| line.side == Side::Top));
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_offset_circular_drills_round_trip_through_placement_and_export() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let kicad = dir.asset(
        "offset.kicad_mod",
        r#"(footprint "OFFSET-DEMO" (layer "F.Cu")
            (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 0.8 (offset 0.2 -0.1)) (layers "*.Cu" "*.Mask")))"#,
    );
    engine
        .call("import", asset(0, "kicad", &kicad, false))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"place","id":"J1","part":"OFFSET-DEMO","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();
    with_project(&project, false, |stored| {
        let pad = &stored.board(2)?.components["J1"].pads["1"];
        assert_eq!(pad.drill_offset, Some([200, -100]));
        Ok(())
    })
    .unwrap();
    let pad_report = engine
        .call("inspect", json!({"revision":2,"view":"pads"}))
        .unwrap();
    let pad_report: Value =
        serde_json::from_slice(&fs::read(pad_report["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        pad_report["pads"]["J1.1"]["drill_offset_um"],
        json!([200, -100])
    );
    assert_eq!(
        pad_report["pads"]["J1.1"]["drill_center_um"],
        json!([10200, 9900])
    );
    let result = engine
        .call("export", json!({"revision":2,"format":"kicad_pcb"}))
        .unwrap();
    let text = fs::read_to_string(result["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(
        text.contains("(drill 0.8 (offset 0.200000 -0.100000))"),
        "{text}"
    );
}

#[test]
fn kicad_offset_nonplated_drills_preserve_center_and_fabrication_hits() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, Some(dir.0.join("exports")));
    let kicad = dir.asset(
        "np-offset.kicad_mod",
        r#"(footprint "NP-OFFSET" (layer "F.Cu")
            (pad "1" np_thru_hole circle (at 0 0) (size 1 1) (drill 1 (offset 0.2 -0.1)) (layers "*.Cu" "*.Mask")))"#,
    );
    engine
        .call("import", asset(0, "kicad", &kicad, false))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"place","id":"H1","part":"NP-OFFSET","library_revision":1,"at":[10,10],"rotation":90,"side":"bottom"}
            ]}),
        )
        .unwrap();
    with_project(&project, false, |stored| {
        let hole = &stored.board(2)?.holes["H1.hole.1"];
        assert_eq!(hole.at, [10000, 10000]);
        assert_eq!(hole.drill_offset, Some([100, -200]));
        Ok(())
    })
    .unwrap();
    let board = engine
        .call("export", json!({"revision":2,"format":"kicad_pcb"}))
        .unwrap();
    let text = fs::read_to_string(board["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(
        text.contains("(drill 1 (offset -0.200000 -0.100000))"),
        "{text}"
    );
    let bundle = engine
        .call("export", json!({"revision":2,"format":"fab"}))
        .unwrap();
    let mut archive =
        zip::ZipArchive::new(fs::File::open(bundle["zip"].as_str().unwrap()).unwrap()).unwrap();
    let mut drill = String::new();
    use std::io::Read;
    archive
        .by_name("non-plated.drl")
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert!(drill.contains("X10.100Y10.200"), "{drill}");
    let round_trip = dir.0.join("round-trip.etch");
    Engine::new(&round_trip, None)
        .call(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":board["kicad_pcb"],"preview":false}),
        )
        .unwrap();
    with_project(&round_trip, false, |stored| {
        let board = stored.board(1)?;
        assert!(
            board.holes.values().any(|hole| {
                let offset = hole.drill_offset.unwrap_or([0, 0]);
                [hole.at[0] + offset[0], hole.at[1] + offset[1]] == [10100, 9800]
            }),
            "{:?}",
            board.holes
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn offset_mechanical_holes_apply_through_cli_and_mcp_and_reject_overflow() {
    let dir = Workspace::new();
    let cli_project = dir.project();
    let edits = dir.asset(
        "holes.json",
        r#"[{"op":"outline","min":[0,0],"max":[20,20]},{"op":"hole","id":"H","at":[10,10],"diameter":1,"drill_offset":[0.2,-0.1]}]"#,
    );
    let applied = Command::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "0",
            edits.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    with_project(&cli_project, false, |saved| {
        let hole = &saved.board(1)?.holes["H"];
        assert_eq!(hole.at, [10000, 10000]);
        assert_eq!(hole.drill_offset, Some([200, -100]));
        Ok(())
    })
    .unwrap();

    let mcp_project = dir.0.join("mcp-hole.etch");
    let mut server =
        mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("mcp-hole-artifacts"), None);
    server.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"hole","id":"H","at":[10,10],"diameter":1,"drill_offset":[0.2,-0.1]}
        ]}),
    );
    let before = fs::read(&mcp_project).unwrap();
    let (error, _) = server.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"hole","id":"overflow","at":[200,200],"diameter":1,"drill_offset":[1,0]}
        ]}}),
    );
    assert_eq!(error["isError"], true, "{error}");
    assert_eq!(fs::read(&mcp_project).unwrap(), before);
}

#[test]
fn kicad_rejects_unsupported_pad_geometry() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    let path = dir.asset(
        "unsupported.kicad_mod",
        r#"
        (footprint "UNSUPPORTED"
          (pad "1" smd trapezoid (at 0 0) (size 2 1) (layers "F.Cu"))
          (pad "2" np_thru_hole oval (at 3 0) (size 2 1) (rect_delta 0.2 0) (drill oval 1.2 0.5) (layers "*.Cu"))
          (fp_circle (center 0 0) (end 1 0) (stroke (width 0.15) (type solid)) (layer "F.SilkS")))
    "#,
    );
    let result = report::read(
        engine
            .call("import", asset(0, "kicad", &path, true))
            .unwrap(),
    );
    assert_eq!(result["ready"], false);
    let diagnostics = result["preview"]["unsupported_geometry"]
        .as_array()
        .unwrap();
    assert!(diagnostics.iter().any(|diagnostic| {
        let diagnostic = diagnostic.as_str().unwrap();
        diagnostic.contains("pad #1 \"1\"")
            && diagnostic.contains("trapezoid pads require rect_delta")
    }));
    assert!(diagnostics.iter().any(|diagnostic| {
        let diagnostic = diagnostic.as_str().unwrap();
        diagnostic.contains("pad #2 \"2\"") && diagnostic.contains("rect_delta")
    }));
    assert!(
        engine
            .call("import", asset(0, "kicad", &path, false))
            .is_err()
    );
    assert!(!dir.project().exists());
}

#[test]
fn kicad_imports_trapezoid_pad_geometry_into_a_placed_component() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    let source = dir.asset(
        "trapezoid.kicad_mod",
        r#"
        (footprint "TRAPEZOID"
          (pad "1" smd trapezoid (at 0 0) (size 2 1)
            (rect_delta 0.4 0) (layers "F.Cu" "F.Mask" "F.Paste")))
    "#,
    );

    let preview = report::read(
        engine
            .call("import", asset(0, "kicad", &source, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], true, "{preview}");
    engine
        .call("import", asset(0, "kicad", &source, false))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]},
                {"op":"place","id":"U1","part":"TRAPEZOID","library_revision":1,"at":[10,8],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();

    with_project(&dir.project(), false, |project| {
        let board = project.board(2)?;
        let shape = board.components["U1"].pads["1"].shape.as_ref().unwrap();
        assert_eq!(shape.trapezoid_delta, Some([400, 0]));
        assert!(etchline::geometry::check(board).is_empty());
        Ok(())
    })
    .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"pad_apertures","pad":"U1.1","settings":{"mask_expansion":0.1}}
            ]}),
        )
        .unwrap();
    let aperture_report = report::read(
        engine
            .call("inspect", json!({"revision":3,"view":"pads"}))
            .unwrap(),
    );
    assert_eq!(aperture_report["pads"]["U1.1"]["mask_expansion_mm"], 0.1);
    engine
        .call(
            "apply",
            json!({"revision":3,"edits":[
                {"op":"move_component","id":"U1","at":[10,8],"rotation":0,"side":"bottom"}
            ]}),
        )
        .unwrap();
    with_project(&dir.project(), false, |project| {
        assert_eq!(
            project.board(4)?.components["U1"].pads["1"]
                .shape
                .as_ref()
                .unwrap()
                .trapezoid_delta,
            Some([-400, 0])
        );
        Ok(())
    })
    .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":4,"edits":[
                {"op":"move_component","id":"U1","at":[10,8],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();
    with_project(&dir.project(), false, |project| {
        assert_eq!(
            project.board(5)?.components["U1"].pads["1"]
                .shape
                .as_ref()
                .unwrap()
                .trapezoid_delta,
            Some([400, 0])
        );
        Ok(())
    })
    .unwrap();
    let exported = engine
        .call("export", json!({"revision":5,"format":"kicad_pcb"}))
        .unwrap();
    let exported = fs::read_to_string(exported["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(exported.contains("smd trapezoid"));
    assert!(exported.contains("(rect_delta 0.4 0)"));
}

#[test]
fn kicad_imports_a_single_filled_custom_polygon_pad() {
    let dir = Workspace::new();
    let source = dir.asset(
        "custom.kicad_mod",
        r#"(footprint "CUSTOM"
          (pad "A" smd custom (at 1 2) (size 4 3) (layers "F.Cu" "F.Mask" "F.Paste")
            (options (anchor none))
            (primitives (gr_poly (pts (xy -2 -1.5) (xy 2 -1.5) (xy 2 1.5) (xy -2 1.5))
              (width 0) (fill yes)))))"#,
    );

    let mcp_project = dir.0.join("mcp.etch");
    let mut session = mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("mcp-artifacts"), None);
    let preview = session
        .tool(
            "import",
            json!({"revision":0,"format":"kicad","path":source,"preview":true}),
        )
        .0;
    assert_eq!(preview["ready"], true, "{preview}");
    session.tool(
        "import",
        json!({"revision":0,"format":"kicad","path":source}),
    );
    session.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"place","id":"P1","part":"CUSTOM","library_revision":1,
             "at":[10,8],"rotation":0,"side":"top"}
        ]}),
    );
    with_project(&mcp_project, false, |project| {
        let pad = &project.board(2)?.components["P1"].pads["A"];
        let shape = pad.shape.as_ref().unwrap();
        assert_eq!(shape.size, [4000, 3000]);
        assert_eq!(shape.polygon.as_ref().unwrap().len(), 4);
        Ok(())
    })
    .unwrap();
    session.close();

    let cli_project = dir.0.join("cli.etch");
    let cli_preview = Command::new(BIN)
        .args(["import", cli_project.to_str().unwrap(), "0", "kicad"])
        .arg(&source)
        .arg("--preview")
        .output()
        .unwrap();
    assert!(
        cli_preview.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_preview.stderr)
    );
    let cli_report: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
    assert_eq!(cli_report["ready"], true, "{cli_report}");
    let cli_import = Command::new(BIN)
        .args(["import", cli_project.to_str().unwrap(), "0", "kicad"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        cli_import.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_import.stderr)
    );
    let edits = dir.asset(
        "place-custom.json",
        r#"[{"op":"place","id":"P1","part":"CUSTOM","library_revision":1,"at":[10,8],"rotation":0,"side":"top"}]"#,
    );
    let cli_apply = Command::new(BIN)
        .args(["apply", cli_project.to_str().unwrap(), "1"])
        .arg(&edits)
        .output()
        .unwrap();
    assert!(
        cli_apply.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_apply.stderr)
    );
    with_project(&cli_project, false, |project| {
        assert_eq!(
            project.board(2)?.components["P1"].pads["A"].shape,
            with_project(&mcp_project, false, |project| {
                Ok(project.board(2)?.components["P1"].pads["A"].shape.clone())
            })?
        );
        Ok(())
    })
    .unwrap();
    let unsupported = dir.asset(
        "custom-union.kicad_mod",
        r#"(footprint "CUSTOM-UNION"
          (pad "A" smd custom (at 0 0) (size 4 3) (layers "F.Cu")
            (options (anchor none))
            (primitives
              (gr_poly (pts (xy -2 -1) (xy 0 -1) (xy 0 1) (xy -2 1)) (width 0) (fill yes))
              (gr_poly (pts (xy 0 -1) (xy 2 -1) (xy 2 1) (xy 0 1)) (width 0) (fill yes)))))"#,
    );
    let rejected = Engine::new(dir.0.join("unsupported.etch"), None)
        .call("import", asset(0, "kicad", &unsupported, true))
        .unwrap();
    let rejected = report::read(rejected);
    assert_eq!(rejected["ready"], false, "{rejected}");
    assert!(
        rejected["preview"]["unsupported_geometry"]
            .to_string()
            .contains("unions and other primitive types are unsupported")
    );
    let unsupported_engine = Engine::new(dir.0.join("unsupported.etch"), None);
    assert!(
        unsupported_engine
            .call("import", asset(0, "kicad", &unsupported, false))
            .is_err()
    );
    assert!(!dir.0.join("unsupported.etch").exists());

    for (file, extra, diagnostic) in [
        (
            "custom-per-layer.kicad_mod",
            "(options (anchor none)) (padstack (layer \"F.Cu\"))",
            "padstack",
        ),
        (
            "custom-anchor.kicad_mod",
            "(options (anchor rect))",
            "pad anchors and other custom options are unsupported",
        ),
    ] {
        let source = dir.asset(
            file,
            &format!(
                "(footprint \"CUSTOM\" (pad \"A\" smd custom (at 0 0) (size 2 2) (layers \"F.Cu\") {extra} (primitives (gr_poly (pts (xy -1 -1) (xy 1 -1) (xy 1 1) (xy -1 1)) (width 0) (fill yes)))))"
            ),
        );
        let report = report::read(
            Engine::new(dir.0.join(format!("{file}.etch")), None)
                .call("import", asset(0, "kicad", &source, true))
                .unwrap(),
        );
        assert_eq!(report["ready"], false, "{report}");
        assert!(
            report["preview"]["unsupported_geometry"]
                .to_string()
                .contains(diagnostic),
            "{report}"
        );
    }
}

#[test]
fn kicad_board_import_mirrors_bottom_trapezoid_pad_geometry() {
    let dir = Workspace::new();
    let source_text = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let source_text = source_text.replace(
        "(pad \"1\" smd rect (at 0 0 90) (size 1.7 0.8)",
        "(pad \"1\" smd trapezoid (at 0 0 90) (size 1.7 0.8) (rect_delta 0.3 0)",
    );
    let source = dir.asset("bottom-trapezoid.kicad_pcb", &source_text);
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &source, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    engine
        .call("import", asset(0, "kicad_pcb", &source, false))
        .unwrap();

    with_project(&project, false, |project| {
        let pad = &project.board(1)?.components["U1"].pads["1"];
        assert_eq!(pad.side, Side::Bottom);
        assert_eq!(pad.shape.as_ref().unwrap().trapezoid_delta, Some([-300, 0]));
        Ok(())
    })
    .unwrap();
}

#[test]
fn imports_nonplated_oval_drills_as_placed_mechanical_slots_through_cli_and_mcp() {
    let dir = Workspace::new();
    let source = dir.asset(
        "slot.kicad_mod",
        r#"
        (footprint "NPTH_SLOT" (layer "F.Cu")
          (pad "NPTH" np_thru_hole oval (at 3 0) (size 2 1)
            (drill oval 1.2 0.5) (layers "*.Cu" "*.Mask")))
    "#,
    );
    let batch = dir.asset(
        "place.json",
        r#"[{"op":"outline","min":[0,0],"max":[20,15]},
             {"op":"place","id":"H1","part":"NPTH_SLOT","library_revision":1,
              "at":[10,10],"rotation":90,"side":"top"}]"#,
    );
    let cli_project = dir.0.join("cli.etch");
    let imported = Command::new(BIN)
        .args([
            "import",
            cli_project.to_str().unwrap(),
            "0",
            "kicad",
            source.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let applied = Command::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            batch.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );

    let mcp_project = dir.0.join("mcp.etch");
    let mut server = mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("mcp-artifacts"), None);
    server.tool(
        "import",
        json!({"revision":0,"format":"kicad","path":source,"preview":false}),
    );
    server.tool(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"place","id":"H1","part":"NPTH_SLOT","library_revision":1,
             "at":[10,10],"rotation":90,"side":"top"}
        ]}),
    );

    for project_path in [&cli_project, &mcp_project] {
        with_project(project_path, false, |project| {
            let board = project.board(2)?;
            assert!(board.components["H1"].pads.is_empty());
            let hole = &board.holes["H1.hole.1"];
            let slot = hole.slot.expect("imported non-plated slot");
            assert_eq!(hole.at, slot.center);
            assert_eq!((slot.width, slot.length), (500, 1200));
            assert_eq!(slot.rotation_mdeg, 90_000);
            Ok(())
        })
        .unwrap();
    }
    server.close();
}

#[test]
fn imports_kicad_paste_ratios_with_pad_footprint_precedence_through_cli_and_mcp() {
    let dir = Workspace::new();
    let source = dir.asset(
        "paste-ratio.kicad_mod",
        r#"
        (footprint "PASTE_RATIO" (layer "F.Cu") (attr smd)
          (solder_paste_ratio -0.1)
          (pad "1" smd rect (at 0 0) (size 1 1)
            (solder_paste_margin 0.02) (solder_paste_margin_ratio -0.25)
            (layers "F.Cu" "F.Mask" "F.Paste"))
          (pad "2" smd circle (at 2 0) (size 1 1)
            (layers "F.Cu" "F.Mask" "F.Paste")))
    "#,
    );
    let place = json!({"revision":1,"edits":[
        {"op":"outline","min":[0,0],"max":[10,8]},
        {"op":"place","id":"U1","part":"PASTE_RATIO","library_revision":1,
         "at":[3,3],"rotation":0,"side":"top"}
    ]});
    let batch = dir.asset("place.json", &place["edits"].to_string());
    let cli_project = dir.0.join("ratio-cli.etch");
    let imported = Command::new(BIN)
        .args([
            "import",
            cli_project.to_str().unwrap(),
            "0",
            "kicad",
            source.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let applied = Command::new(BIN)
        .args([
            "apply",
            cli_project.to_str().unwrap(),
            "1",
            batch.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );

    let mcp_project = dir.0.join("ratio-mcp.etch");
    let mut server = mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("ratio-artifacts"), None);
    server.tool(
        "import",
        json!({"revision":0,"format":"kicad","path":source,"preview":false}),
    );
    server.tool("apply", place);
    for project_path in [&cli_project, &mcp_project] {
        let pads = report::read(
            Engine::new(project_path, None)
                .call("inspect", json!({"revision":2,"view":"pads"}))
                .unwrap(),
        );
        assert_eq!(pads["pads"]["U1.1"]["paste_margin_ratio"], -0.25);
        assert_eq!(pads["pads"]["U1.1"]["paste_expansion_mm"], 0.02);
        assert_eq!(pads["pads"]["U1.2"]["paste_margin_ratio"], -0.1);
    }
    server.close();

    let bad = dir.asset(
        "bad-ratio.kicad_mod",
        &fs::read_to_string(source).unwrap().replace("-0.25", "1.5"),
    );
    let empty_project = dir.0.join("bad-ratio.etch");
    let preview = Engine::new(&empty_project, None)
        .call("import", asset(0, "kicad", &bad, true))
        .unwrap();
    assert_eq!(preview["ready"], false);
    assert!(!empty_project.exists());
}

#[test]
fn imports_board_level_kicad_paste_ratio_from_setup() {
    let dir = Workspace::new();
    let source = dir.asset(
        "board-ratio.kicad_pcb",
        &fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb")
            .unwrap()
            .replace(
                "(setup (pad_to_mask_clearance 0))",
                "(setup (pad_to_mask_clearance 0) (solder_paste_ratio -0.2))",
            ),
    );
    let project = dir.project();
    Engine::new(&project, None)
        .call("import", asset(0, "kicad_pcb", &source, false))
        .unwrap();
    let pads = report::read(
        Engine::new(&project, None)
            .call("inspect", json!({"revision":1,"view":"pads"}))
            .unwrap(),
    );
    assert_eq!(pads["pads"]["R1.1"]["paste_margin_ratio"], -0.2);
    assert_eq!(pads["pads"]["U1.1"]["paste_margin_ratio"], -0.2);
}

#[test]
fn imports_supported_kicad_silkscreen_text_through_cli_and_mcp() {
    let dir = Workspace::new();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let base = original.trim_end().strip_suffix(')').unwrap();
    let source = dir.asset(
        "silk-text.kicad_pcb",
        &format!(
            "{base}\n  (gr_text \"TOP MARK\" (at 5 3 90) (layer \"F.SilkS\")\n    (effects (font (size 1 1) (thickness 0.15)) (justify left top)))\n  (gr_text \"BACK\" (at 8 4) (layer \"B.SilkS\")\n    (effects (font (size 1 1) (thickness 0.12)) (justify right top)))\n)"
        ),
    );
    let preview_project = dir.0.join("text-preview.etch");
    let preview = report::read(
        Engine::new(&preview_project, None)
            .call("import", asset(0, "kicad_pcb", &source, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], true);
    assert!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| { object["kind"] == "silkscreen_text" && object["text"] == "TOP MARK" })
    );
    assert_eq!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["kind"] == "silkscreen_text" && object["text"] == "TOP MARK")
            .unwrap()["align"],
        "left"
    );
    assert_eq!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["kind"] == "silkscreen_text" && object["text"] == "BACK")
            .unwrap()["align"],
        "right"
    );
    assert!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| { object["kind"] == "board" && object["legend_text"] == 2 })
    );
    assert!(!preview_project.exists());
    let cli_project = dir.0.join("text-cli.etch");
    let imported = Command::new(BIN)
        .args([
            "import",
            cli_project.to_str().unwrap(),
            "0",
            "kicad-pcb",
            source.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );

    let mcp_project = dir.0.join("text-mcp.etch");
    let mut server = mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("text-artifacts"), None);
    server.tool(
        "import",
        json!({"revision":0,"format":"kicad_pcb","path":source,"preview":false}),
    );
    for project_path in [&cli_project, &mcp_project] {
        with_project(project_path, false, |project| {
            let board = project.board(1)?;
            let top = board
                .silk_text
                .values()
                .find(|text| text.text == "TOP MARK")
                .unwrap();
            assert_eq!(
                (top.at, top.side, top.rotation, top.height, top.width),
                ([5000, 3000], Side::Top, 90, 1000, 150)
            );
            assert_eq!(top.align, etchline::silk::Align::Left);
            let bottom = board
                .silk_text
                .values()
                .find(|text| text.text == "BACK")
                .unwrap();
            assert_eq!(
                (bottom.at, bottom.side, bottom.rotation, bottom.width),
                ([8000, 4000], Side::Bottom, 0, 120)
            );
            assert_eq!(bottom.align, etchline::silk::Align::Right);
            Ok(())
        })
        .unwrap();
    }
    let cli_engine = Engine::new(&cli_project, None);
    let before = report::read(
        cli_engine
            .call("inspect", json!({"revision":1,"view":"silkscreen"}))
            .unwrap(),
    );
    let (text_id, _) = before["text"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, text)| text["text"] == "TOP MARK")
        .unwrap();
    let expected_strokes = before["strokes"][text_id].as_array().unwrap();
    let exported = cli_engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let round_trip_project = dir.0.join("text-round-trip.etch");
    Engine::new(&round_trip_project, None)
        .call(
            "import",
            asset(
                0,
                "kicad_pcb",
                Path::new(exported["kicad_pcb"].as_str().unwrap()),
                false,
            ),
        )
        .unwrap();
    let after = report::read(
        Engine::new(&round_trip_project, None)
            .call("inspect", json!({"revision":1,"view":"silkscreen"}))
            .unwrap(),
    );
    let round_trip_lines = after["lines"].as_object().unwrap();
    for stroke in expected_strokes {
        assert!(
            round_trip_lines.values().any(|line| line == stroke),
            "source text stroke did not survive export: {stroke}"
        );
    }
    server.close();

    let unsupported = dir.asset(
        "unsupported-text.kicad_pcb",
        &format!(
            "{base}\n  (gr_text \"STYLE\" (at 5 3) (layer \"F.SilkS\")\n    (effects (font (face \"Arial\") (size 1 1) (thickness 0.15)) (justify left top)))\n)"
        ),
    );
    let empty = dir.0.join("unsupported-text.etch");
    let preview = report::read(
        Engine::new(&empty, None)
            .call("import", asset(0, "kicad_pcb", &unsupported, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], false);
    assert!(
        preview["preview"]["fallbacks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry["feature"] == "silkscreen_text"
                    && entry["object"].as_str().unwrap().starts_with("KiCadText")
                    && entry["disposition"] == "unsupported"
                    && entry["reason"] == "only KiCad stroke-font text can be mapped"
            })
    );
    assert!(
        preview["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item
                .as_str()
                .unwrap()
                .contains("only KiCad stroke-font text can be mapped"))
    );
    assert!(!empty.exists());
}

#[test]
fn imported_footprint_text_is_revisioned_and_follows_placement_and_moves() {
    let dir = Workspace::new();
    let project = dir.project();
    let footprint = dir.asset(
        "textual.kicad_mod",
        r#"
        (footprint "TEXTUAL" (layer "F.Cu")
          (fp_text reference "REF**" (at 1 2 90) (layer "F.SilkS")
            (effects (font (size 1 1) (thickness 0.15)) (justify left top)))
          (fp_text value "VALUE" (at 1 4) (layer "F.SilkS")
            (effects (font (size 1 1) (thickness 0.15)) (justify center top)))
          (fp_text user "LOCAL" (at -1 3) (layer "B.SilkS")
            (effects (font (size 1 1) (thickness 0.15)) (justify right top)))
          (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask")))
        "#,
    );
    let engine = Engine::new(&project, None);
    engine
        .call("import", asset(0, "kicad", &footprint, false))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"place","id":"U1","part":"TEXTUAL",
                "library_revision":1,"at":[10,20],"rotation":90,"side":"top"}]}),
        )
        .unwrap();
    with_project(&project, false, |project| {
        let board = project.board(2)?;
        let reference = board.silk_text.get("U1.text.1").unwrap();
        assert_eq!(
            (reference.text.as_str(), reference.reference.as_deref()),
            ("U1", Some("U1"))
        );
        assert_eq!(
            (reference.at, reference.side, reference.rotation),
            ([8000, 21000], Side::Top, 180)
        );
        let value = board.silk_text.get("U1.text.2").unwrap();
        assert_eq!((value.text.as_str(), value.at), ("VALUE", [6000, 21000]));
        let local = board.silk_text.get("U1.text.3").unwrap();
        assert_eq!(
            (local.text.as_str(), local.side, local.at),
            ("LOCAL", Side::Bottom, [7000, 19000])
        );
        Ok(())
    })
    .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{"op":"move_component","id":"U1",
                "at":[30,40],"rotation":180,"side":"bottom"}]}),
        )
        .unwrap();
    with_project(&project, false, |project| {
        let board = project.board(3)?;
        assert_eq!(board.silk_text["U1.text.1"].at, [31000, 38000]);
        assert_eq!(board.silk_text["U1.text.1"].side, Side::Bottom);
        assert_eq!(board.silk_text["U1.text.2"].at, [31000, 36000]);
        assert_eq!(board.silk_text["U1.text.3"].side, Side::Top);
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_board_footprint_text_uses_component_side_and_pose() {
    let dir = Workspace::new();
    let project = dir.project();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let with_front = original.replacen(
        "    (pad \"1\" smd roundrect",
        "    (fp_text user \"LOCALTOP\" (at 1 2) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15)) (justify left top)))\n    (pad \"1\" smd roundrect",
        1,
    );
    let source = dir.asset(
        "placed-text.kicad_pcb",
        &with_front.replacen(
            "    (pad \"1\" smd rect (at 0 0 90)",
            "    (fp_text user \"LOCALBOTTOM\" (at 1 2) (layer \"B.SilkS\") (effects (font (size 1 1) (thickness 0.15)) (justify left top)))\n    (pad \"1\" smd rect (at 0 0 90)",
            1,
        ),
    );
    Engine::new(&project, None)
        .call("import", asset(0, "kicad_pcb", &source, false))
        .unwrap();
    with_project(&project, false, |project| {
        let board = project.board(1)?;
        let top = board
            .silk_text
            .values()
            .find(|text| text.text == "LOCALTOP")
            .unwrap();
        assert_eq!((top.at, top.side), ([11000, 10000], Side::Top));
        let bottom = board
            .silk_text
            .values()
            .find(|text| text.text == "LOCALBOTTOM")
            .unwrap();
        assert_eq!((bottom.at, bottom.side), ([22000, 5000], Side::Bottom));
        Ok(())
    })
    .unwrap();
}

#[test]
fn native_import_preview_preserves_the_legacy_request_and_projects() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let footprint = json!({"op":"footprint","id":"NATIVE","revision":1,"description":"legacy",
        "source":"fixture","pads":{"A":{"at":[0,0],"diameter":1.5,"drill":0.8}}});
    let preview = engine
        .call(
            "import",
            json!({"revision":0,"footprint":footprint,"preview":true}),
        )
        .unwrap();
    assert_eq!(preview["ready"], true);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    let applied = engine
        .call("import", json!({"revision":0,"footprint":footprint}))
        .unwrap();
    assert_eq!(applied, json!({"revision":1}));
    let original = fs::read(&project).unwrap();
    let duplicate = engine
        .call(
            "import",
            json!({"revision":1,"footprint":footprint,"preview":true}),
        )
        .unwrap();
    assert_eq!(duplicate["ready"], false);
    assert!(
        engine
            .call("import", json!({"revision":1,"footprint":footprint}))
            .is_err()
    );
    assert_eq!(fs::read(&project).unwrap(), original);
}

#[test]
fn explicit_kicad_mechanical_pad_keeps_copper_without_a_pin() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let path = dir.asset(
        "mount.kicad_mod",
        r#"
        (footprint "MOUNT" (layer "F.Cu") (attr through_hole)
          (fp_text reference "REF**" (at 0 0) (layer "F.SilkS"))
          (pad "" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu" "*.Mask")))
    "#,
    );
    let mut request = asset(0, "kicad", &path, false);
    request["options"] = json!({"pin_map":{"#1":null}});
    let imported = engine.call("import", request).unwrap();
    assert!(
        imported["omissions"]
            .as_array()
            .unwrap()
            .contains(&json!("no footprint courtyard data"))
    );
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"place","id":"M1","part":"MOUNT",
        "library_revision":1,"at":[5,6],"rotation":0,"side":"top"}]}),
        )
        .unwrap();
    let found = engine.call("find", json!({"query":"MOUNT"})).unwrap();
    assert_eq!(found["parts"][0]["pins"], json!([]));
    with_project(&project, false, |project| {
        let board = project.board(2)?;
        assert!(board.pad("M1.mechanical.1").is_err());
        let items = etchline::geometry::items(board);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].copper.a, [5000, 6000]);
        assert_eq!(items[0].copper.layers, etchline::geometry::LayerSet::All);
        assert_eq!(items[0].drill, Some(1000));
        assert_eq!(items[0].net, None);
        Ok(())
    })
    .unwrap();
}
#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/report.rs"]
mod report;

#[test]
fn circular_courtyard_is_imported_with_a_bounded_preview() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    let path = dir.asset(
        "curved.kicad_mod",
        r#"
        (footprint "CURVED" (layer "F.Cu")
          (fp_circle (center 0 0) (end 2 0) (layer "B.CrtYd"))
          (pad "1" smd circle (at 0 0) (size 1 1) (layers "F.Cu")))
    "#,
    );
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad", &path, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], true, "{preview}");
    let approximation = preview["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "courtyard_approximation")
        .unwrap();
    assert_eq!(approximation["side"], "bottom");
    assert_eq!(approximation["maximum_error_um"], 11.0);
    assert!(approximation["segments"].as_u64().unwrap() > 8);
    let cut = engine
        .call("import", asset(0, "kicad", &path, false))
        .unwrap();
    assert_eq!(cut["revision"], 1);
}

#[test]
fn imports_kicad_board_geometry_and_reports_net_aliases() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let fixture = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let preview = engine
        .call("import", asset(0, "kicad_pcb", fixture, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    let preview: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    let objects = preview["preview"]["objects"].as_array().unwrap();
    let bottom = objects
        .iter()
        .find(|entry| entry["kind"] == "component" && entry["reference"] == "U1")
        .unwrap();
    assert_eq!(bottom["source_transform"]["at_um"], json!([20000, 6000]));
    assert_eq!(bottom["source_transform"]["rotation_deg"], 90.0);
    assert_eq!(bottom["native_transform"]["rotation_mdeg"], 270000);
    assert_eq!(bottom["native_transform"]["side"], "bottom");
    assert!(
        preview["preview"]["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("/USB/D-"))
    );
    assert!(!project.exists());
    let result = engine
        .call("import", asset(0, "kicad_pcb", fixture, false))
        .unwrap();
    assert_eq!(result["revision"], 1);
    with_project(&project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.profile.as_ref().unwrap().cutouts.len(), 1);
        assert_eq!(board.outline.unwrap().max, [40_000, 25_000]);
        assert_eq!(board.components["U1"].side, Side::Bottom);
        assert_eq!(board.components["U1"].rotation, 270);
        assert_eq!(board.components["U1"].pads["2"].a, [20_000, 2000]);
        let slot = board.components["J1"].pads["1"].slot.unwrap();
        assert_eq!(slot.center, [27_000, 6000]);
        assert_eq!((slot.width, slot.length), (800, 1800));
        assert_eq!(slot.rotation_mdeg % 180_000, 60_000);
        assert_eq!(board.holes.values().next().unwrap().at, [34_000, 18_000]);
        assert_eq!(board.tracks.len(), 2);
        assert_eq!(board.vias.len(), 1);
        assert_eq!(board.locked_copper.len(), 1);
        assert_eq!(board.nets["GND"].len(), 2);
        assert!(board.nets["KiCadNet1"].contains("R1.2"));
        assert_eq!(
            board.silk.values().filter(|line| line.a == line.b).count(),
            1
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_board_preview_reports_unsupported_external_models_through_all_interfaces() {
    let dir = Workspace::new();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let unreadable_mesh = dir.0.join("present-invalid.json");
    fs::write(&unreadable_mesh, [0xff, 0xfe, 0x00]).unwrap();
    let model_references = [
        "./present-invalid.json",
        "./missing-model.step",
        "/absolute/model.step",
        "${KICAD9_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0805.step",
        "https://models.example.invalid/part.step",
    ];
    let models = model_references
        .iter()
        .map(|path| format!("\n    (model \"{path}\" (at (xyz 0 0 0)) (scale (xyz 1 1 1)))"))
        .collect::<String>();
    let source = dir.asset(
        "model-board.kicad_pcb",
        &original.replacen(
            "(footprint \"Fixture:Resistor\"",
            &format!("(footprint \"Fixture:Resistor\"{models}"),
            1,
        ),
    );
    let engine = Engine::new(dir.project(), None);
    let engine_reply = engine
        .call("import", asset(0, "kicad_pcb", &source, true))
        .unwrap();
    let expected = report::read(engine_reply);
    let fallback = &expected["preview"]["fallbacks"][0];
    assert_eq!(fallback["object"], "R1");
    assert_eq!(fallback["feature"], "external_3d_model");
    assert_eq!(fallback["disposition"], "omitted");
    let fallbacks = expected["preview"]["fallbacks"].as_array().unwrap();
    assert!(expected["preview"]["errors"].as_array().unwrap().is_empty());
    assert_eq!(fallbacks.len(), model_references.len());
    assert!(
        fallbacks
            .iter()
            .all(|item| item["disposition"] == "omitted")
    );
    assert_eq!(fs::read(&unreadable_mesh).unwrap(), [0xff, 0xfe, 0x00]);
    for path in model_references {
        assert!(
            fallbacks
                .iter()
                .any(|fallback| { fallback["reason"].as_str().unwrap().contains(path) }),
            "missing diagnostic for model reference {path}"
        );
    }

    let cli_project = dir.0.join("model-cli.etch");
    let cli = Command::new(BIN)
        .args([
            "import",
            cli_project.to_str().unwrap(),
            "0",
            "kicad-pcb",
            source.to_str().unwrap(),
            "--preview",
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(
        report::read(cli_reply)["preview"]["fallbacks"],
        expected["preview"]["fallbacks"]
    );

    let mcp_project = dir.0.join("model-mcp.etch");
    let mut session = mcp::Session::spawn(BIN, &mcp_project, &dir.0.join("model-artifacts"), None);
    let mcp_reply = session
        .tool(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":source,"preview":true}),
        )
        .0;
    assert_eq!(
        report::read(mcp_reply)["preview"]["fallbacks"],
        expected["preview"]["fallbacks"]
    );
    assert!(!cli_project.exists());
    assert!(!mcp_project.exists());
    session.close();

    engine
        .call("import", asset(0, "kicad_pcb", &source, false))
        .unwrap();
    with_project(&dir.project(), false, |project| {
        let board = project.board(1)?;
        assert!(board.components.len() >= 2);
        assert_eq!(board.tracks.len(), 2);
        assert_eq!(board.vias.len(), 1);
        assert!(board.components.contains_key("R1"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn imports_supported_outer_layer_zones_as_named_polygon_pours() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let source = format!(
        "{}(zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (priority 2)\n\
            (connect_pads (clearance 0.25))\n\
            (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.25))\n\
            (polygon (pts (xy 1 1) (xy 30 1) (xy 30 22) (xy 1 22)))))",
        fixture.trim_end().strip_suffix(')').unwrap()
    );
    let input = dir.asset("zone.kicad_pcb", &source);
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &input, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    let preview: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(preview["preview"]["objects"][0]["kind"], "board");
    assert_eq!(preview["preview"]["objects"][0]["pours"], 1);
    assert!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| object["kind"] == "copper_zone")
    );
    assert_eq!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["kind"] == "copper_zone")
            .unwrap()["layers"],
        json!(["Top"])
    );
    assert!(
        preview["preview"]["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("fill and island behavior"))
    );
    let inner_source = source
        .replace(
            "(0 \"F.Cu\" signal) (31 \"B.Cu\" signal)",
            "(0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (31 \"B.Cu\" signal)",
        )
        .replace(
            "(layer \"F.Cu\") (priority 2)",
            "(layer \"In1.Cu\") (priority 2)",
        );
    let inner_input = dir.asset("inner-zone.kicad_pcb", &inner_source);
    let inner_preview = engine
        .call("import", asset(0, "kicad_pcb", &inner_input, true))
        .unwrap();
    let inner_report: Value =
        serde_json::from_slice(&fs::read(inner_preview["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        inner_preview["ready"], true,
        "{inner_preview}: {inner_report}"
    );
    assert_eq!(
        inner_report["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|object| object["kind"] == "copper_zone")
            .unwrap()["layers"],
        json!(["In1"])
    );
    let inner_project = dir.0.join("inner-zone.etch");
    let inner_engine = Engine::new(&inner_project, Some(dir.0.join("inner-artifacts")));
    inner_engine
        .call("import", asset(0, "kicad_pcb", &inner_input, false))
        .unwrap();
    with_project(&inner_project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.inner_copper_layers, ["In1", "In2"]);
        assert_eq!(board.pours.len(), 1);
        let pour = board.pours.values().next().unwrap();
        assert_eq!(pour.layer, etchline::geometry::CopperLayer::Inner(0));
        assert_eq!(pour.inner_layer_name.as_deref(), Some("In1"));
        Ok(())
    })
    .unwrap();
    let inner_export = inner_engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let inner_text = fs::read_to_string(inner_export["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(inner_text.contains("(layer \"In1.Cu\")"));
    let round_trip_project = dir.0.join("inner-zone-round-trip.etch");
    let round_trip_engine = Engine::new(
        &round_trip_project,
        Some(dir.0.join("inner-round-trip-artifacts")),
    );
    round_trip_engine
        .call(
            "import",
            asset(
                0,
                "kicad_pcb",
                Path::new(inner_export["kicad_pcb"].as_str().unwrap()),
                false,
            ),
        )
        .unwrap();
    with_project(&round_trip_project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.inner_copper_layers, ["In1", "In2"]);
        let pour = board.pours.values().next().unwrap();
        assert_eq!(pour.layer, etchline::geometry::CopperLayer::Inner(0));
        assert_eq!(pour.inner_layer_name.as_deref(), Some("In1"));
        Ok(())
    })
    .unwrap();
    let six_layer_source = source
        .replace(
            "(0 \"F.Cu\" signal) (31 \"B.Cu\" signal)",
            "(0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (3 \"In3.Cu\" signal) (4 \"In4.Cu\" signal) (31 \"B.Cu\" signal)",
        )
        .replace(
            "(layer \"F.Cu\") (priority 2)",
            "(layer \"In4.Cu\") (priority 2)",
        );
    let six_layer_input = dir.asset("six-layer-inner-zone.kicad_pcb", &six_layer_source);
    let six_layer_project = dir.0.join("six-layer-inner-zone.etch");
    let six_layer_engine = Engine::new(&six_layer_project, Some(dir.0.join("six-layer-artifacts")));
    six_layer_engine
        .call("import", asset(0, "kicad_pcb", &six_layer_input, false))
        .unwrap();
    with_project(&six_layer_project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.inner_copper_layers.len(), 4);
        let pour = board.pours.values().next().unwrap();
        assert_eq!(pour.layer, etchline::geometry::CopperLayer::Inner(3));
        assert_eq!(pour.inner_layer_name.as_deref(), Some("In4"));
        Ok(())
    })
    .unwrap();
    let six_layer_export = six_layer_engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let six_layer_text =
        fs::read_to_string(six_layer_export["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(six_layer_text.contains("(layer \"In4.Cu\")"));
    let unsupported: Value =
        serde_json::from_slice(&fs::read(inner_preview["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        unsupported["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    with_project(&project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.pours.len(), 1);
        let (id, pour) = board.pours.iter().next().unwrap();
        assert!(id.starts_with("kicad-zone-") && id.ends_with("-top"));
        assert_eq!(pour.net, "GND");
        assert_eq!(pour.priority, 2);
        assert_eq!(pour.clearance_um, Some(250));
        assert_eq!(pour.thermal_gap, Some(300));
        assert_eq!(pour.spoke_width, Some(250));
        Ok(())
    })
    .unwrap();
    let fill = engine
        .call("inspect", json!({"revision":1,"view":"pour"}))
        .unwrap();
    let fill: Value =
        serde_json::from_slice(&fs::read(fill["report"].as_str().unwrap()).unwrap()).unwrap();
    let summaries = fill["fills"].as_object().unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries.values().next().unwrap()["failure"], Value::Null);
    assert_eq!(
        summaries.values().next().unwrap()["connected_pads"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let exported_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let exported_text = fs::read_to_string(exported_path).unwrap();
    assert!(exported_text.contains("(zone (net 1) (net_name \"GND\")"));
    assert!(exported_text.contains("(connect_pads (clearance 0.25))"));
    assert!(exported_text.contains("(fill yes (thermal_gap 0.3) (thermal_bridge_width 0.25))"));
    let repeated = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    assert_eq!(
        fs::read(exported_path).unwrap(),
        fs::read(repeated["kicad_pcb"].as_str().unwrap()).unwrap()
    );
    let cli_artifacts = dir.0.join("cli-artifacts");
    let cli_output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "export",
            project.to_str().unwrap(),
            "1",
            cli_artifacts.to_str().unwrap(),
            "--kicad",
        ])
        .output()
        .unwrap();
    assert!(
        cli_output.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_result: Value = serde_json::from_slice(&cli_output.stdout).unwrap();
    assert_eq!(
        fs::read(exported_path).unwrap(),
        fs::read(cli_result["kicad_pcb"].as_str().unwrap()).unwrap()
    );
    let round_trip_project = dir.0.join("round-trip.etch");
    let round_trip = Engine::new(&round_trip_project, None);
    round_trip
        .call("import", asset(0, "kicad_pcb", exported_path, false))
        .unwrap();
    with_project(&round_trip_project, false, |project| {
        let board = project.board(1)?;
        let pour = board.pours.values().next().unwrap();
        assert_eq!(pour.net, "GND");
        assert_eq!(pour.layer.face(), Some(Side::Top));
        assert_eq!(pour.connection, etchline::pour::Connection::Thermal);
        assert_eq!(pour.thermal_gap, Some(300));
        assert_eq!(pour.spoke_width, Some(250));
        Ok(())
    })
    .unwrap();
    let solid_source = source
        .replace(
            "(connect_pads (clearance 0.25))",
            "(connect_pads yes (clearance 0.25))",
        )
        .replace(
            "(fill yes (thermal_gap 0.3) (thermal_bridge_width 0.25))",
            "(fill yes)",
        );
    let solid_project = dir.0.join("solid.etch");
    let solid_engine = Engine::new(&solid_project, None);
    let solid_input = dir.asset("solid-zone.kicad_pcb", &solid_source);
    solid_engine
        .call("import", asset(0, "kicad_pcb", &solid_input, false))
        .unwrap();
    with_project(&solid_project, false, |project| {
        let board = project.board(1)?;
        let pour = board.pours.values().next().unwrap();
        assert_eq!(pour.connection, etchline::pour::Connection::Solid);
        assert_eq!(pour.thermal_gap, None);
        assert_eq!(pour.spoke_width, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_preview_keeps_board_contour_roles_separate_from_drawing_geometry() {
    let dir = Workspace::new();
    let fixture = dir.asset("contours.kicad_pcb", r#"
        (kicad_pcb (version 20240108) (generator test)
          (general (thickness 1.6))
          (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user) (46 "Dwgs.User" user))
          (gr_rect (start 0 0) (end 20 20) (stroke (width 0.05) (type solid)) (fill none) (layer "Edge.Cuts"))
          (gr_rect (start 5 5) (end 10 10) (stroke (width 0.05) (type solid)) (fill none) (layer "Edge.Cuts"))
          (gr_line (start 2 2) (end 4 4) (stroke (width 0.1) (type solid)) (layer "Dwgs.User")))
    "#);
    let preview = Engine::new(dir.project(), None)
        .call("import", asset(0, "kicad_pcb", &fixture, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    let detail: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    let objects = detail["preview"]["objects"].as_array().unwrap();
    assert!(
        objects
            .iter()
            .any(|item| item["kind"] == "source_contour" && item["role"] == "board_edge")
    );
    assert!(
        objects
            .iter()
            .any(|item| item["kind"] == "source_contour" && item["role"] == "cutout")
    );
    assert!(objects.iter().any(|item| item["kind"] == "source_geometry"
        && item["role"] == "unrelated_drawing"
        && item["layer"] == "Dwgs.User"));

    let source = Engine::new(dir.0.join("slot-source.etch"), None);
    source
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"board_slot","id":"key","slot":{"center":[10,10],"width":2,"length":6}}
            ]}),
        )
        .unwrap();
    let exported = source
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let slot_preview = Engine::new(dir.0.join("slot-import.etch"), None)
        .call(
            "import",
            json!({"revision":0,"format":"kicad_pcb","path":exported["kicad_pcb"],"preview":true}),
        )
        .unwrap();
    let slot_detail: Value =
        serde_json::from_slice(&fs::read(slot_preview["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert!(
        slot_detail["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "source_contour" && item["role"] == "slot")
    );
}

#[test]
fn kicad_rule_region_sidecar_and_board_keepout_keep_independent_scopes() {
    let dir = Workspace::new();
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let base = fixture.trim_end().strip_suffix(')').unwrap();
    let zone = r#"(zone (net 0) (net_name "") (layer "F.Cu")
        (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))
        (polygon (pts (xy 10 10) (xy 14 10) (xy 14 14) (xy 10 14))))"#;
    let input = dir.asset("independent-regions.kicad_pcb", &format!("{base}{zone})"));
    let sidecar = input.with_extension("etchline-rules.json");
    fs::write(&sidecar, r#"{"format":1,"rule_regions":{"quiet-zone":{"polygon":[[1000,1000],[5000,1000],[5000,5000],[1000,5000]],"layers":["top"],"clearance_um":400}}}"#).unwrap();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    let objects = preview["preview"]["objects"].as_array().unwrap();
    assert!(objects.iter().any(|item| item["kind"] == "regional_rule"
        && item["id"] == "quiet-zone"
        && item["scope"] == "board_region"));
    assert!(
        objects
            .iter()
            .any(|item| item["kind"] == "copper_keepout" && item["layers"] == json!(["Top"]))
    );
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let rules = report::read(
        engine
            .call("inspect", json!({"revision":1,"view":"rules"}))
            .unwrap(),
    );
    assert_eq!(rules["rule_regions"]["quiet-zone"]["clearance_um"], 400);
    with_project(&project, false, |saved| {
        assert_eq!(saved.board(1)?.keepouts.len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_net_alias_sidecar_previews_mappings_and_rejects_collisions_atomically() {
    let dir = Workspace::new();
    let source = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let input = dir.0.join("alias-board.kicad_pcb");
    fs::copy(source, &input).unwrap();
    let sidecar = input.with_extension("etchline-nets.json");
    fs::write(
        &sidecar,
        r#"{"format":1,"net_aliases":{"/USB/D-":"USB_D_MINUS","GND":"GROUND"}}"#,
    )
    .unwrap();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(preview["preview"]["net_aliases"]["/USB/D-"], "USB_D_MINUS");
    assert_eq!(preview["preview"]["net_aliases"]["GND"], "GROUND");
    assert!(
        preview["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| object["kind"] == "net_aliases_sidecar")
    );
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    with_project(&project, false, |saved| {
        let board = saved.board(1)?;
        assert!(board.nets.contains_key("USB_D_MINUS"));
        assert!(board.nets.contains_key("GROUND"));
        Ok(())
    })
    .unwrap();

    let conflicted = dir.0.join("conflicted-board.kicad_pcb");
    fs::copy(source, &conflicted).unwrap();
    fs::write(
        conflicted.with_extension("etchline-nets.json"),
        r#"{"format":1,"net_aliases":{"/USB/D-":"SHARED","GND":"SHARED"}}"#,
    )
    .unwrap();
    let rejected_project = dir.0.join("rejected.etch");
    let rejected = Engine::new(&rejected_project, None);
    let error = rejected
        .call("import", asset(0, "kicad_pcb", &conflicted, false))
        .unwrap_err();
    assert!(
        error.to_string().contains("both resolve to") && error.to_string().contains("SHARED"),
        "{error}"
    );
    assert!(!rejected_project.exists());
}

#[test]
fn conversion_manifest_keeps_source_net_labels_and_native_contact_ids() {
    let dir = Workspace::new();
    let source = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let input = dir.0.join("manifest-board.kicad_pcb");
    fs::copy(source, &input).unwrap();
    fs::write(
        input.with_extension("etchline-nets.json"),
        r#"{"format":1,"net_aliases":{"/USB/D-":"USB_D_MINUS"}}"#,
    )
    .unwrap();
    let preview = report::read(
        Engine::new(dir.project(), None)
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(preview["preview"]["conversion_manifest"]["format"], 1);
    let entries = preview["preview"]["conversion_manifest"]["nets"]
        .as_array()
        .unwrap();
    let usb = entries
        .iter()
        .find(|entry| entry["logical_label"] == "/USB/D-")
        .unwrap();
    assert_eq!(usb["native_id"], "USB_D_MINUS");
    assert!(
        usb["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|contact| contact == "R1.2")
    );
}

#[test]
fn kicad_preview_collects_pin_id_conflicts_across_components_in_source_order() {
    let dir = Workspace::new();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let base = original.trim_end().strip_suffix(')').unwrap();
    let duplicate_component = |reference: &str, x: u32| {
        format!(
            r#"
      (footprint "Test:Duplicate" (layer "F.Cu") (at {x} 10)
        (property "Reference" "{reference}" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
        (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu" "F.Paste" "F.Mask"))
        (pad "1" smd rect (at 1 0) (size 0.6 0.6) (layers "F.Cu" "F.Paste" "F.Mask")))
    "#
        )
    };
    let input = dir.asset(
        "pin-conflicts.kicad_pcb",
        &format!(
            "{base}{}{})",
            duplicate_component("A", 5),
            duplicate_component("B", 15)
        ),
    );
    let preview = report::read(
        Engine::new(dir.project(), None)
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    let conflicts: Vec<_> = preview["preview"]["endpoint_aliases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "pin_id_conflict")
        .collect();
    assert_eq!(conflicts.len(), 2);
    assert_eq!(
        conflicts
            .iter()
            .map(|entry| entry["reference"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    let starts: Vec<_> = conflicts
        .iter()
        .map(|entry| entry["source_byte_range"][0].as_u64().unwrap())
        .collect();
    assert!(starts[0] < starts[1]);
}

#[test]
fn kicad_preview_reports_source_locations_without_creating_a_project() {
    let dir = Workspace::new();
    let base = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .trim_end()
        .strip_suffix(')')
        .unwrap();
    let input = dir.asset(
        "diagnostic.kicad_pcb",
        &format!("{base}\n  (gr_line (start 2 2) (end 4 4) (stroke (width 0.1) (type solid)) (layer \"Dwgs.User\"))\n  (gr_line (start 6 2) (end 8 4) (stroke (width 0.1) (type solid)) (layer \"Dwgs.User\"))\n)"),
    );
    let project = dir.project();
    let report = report::read(
        Engine::new(&project, None)
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], true, "{report}");
    let entry = &report["preview"]["syntax_omissions"]["/kicad_pcb/gr_line"];
    assert_eq!(entry["count"], 2);
    assert_eq!(entry["byte_ranges"].as_array().unwrap().len(), 2);
    assert!(
        entry["byte_ranges"][0][1].as_u64().unwrap() < entry["byte_ranges"][1][0].as_u64().unwrap()
    );
    assert!(entry["first_byte_range"][0].as_u64().is_some());
    assert!(
        entry["first_byte_range"][1].as_u64().unwrap()
            > entry["first_byte_range"][0].as_u64().unwrap()
    );
    assert!(!project.exists());
}

#[test]
fn kicad_variant_manifest_loads_only_the_selected_board() {
    let dir = Workspace::new();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let compact = dir.asset(
        "compact.kicad_pcb",
        &original.replace("(end 40 25)", "(end 30 20)"),
    );
    let unused = dir.asset(
        "wide.kicad_pcb",
        "this unused variant is deliberately not valid KiCad syntax",
    );
    let bundle = dir.0.join("bundle.kicad_pcb");
    fs::write(
        bundle.with_extension("etchline-variants.json"),
        r#"{"format":1,"variants":{"compact":"compact.kicad_pcb","wide":"wide.kicad_pcb"}}"#,
    )
    .unwrap();
    let project = dir.project();
    let preview = report::read(Engine::new(&project, None).call("import", json!({
        "revision":0,"format":"kicad_pcb","path":bundle,"preview":true,"options":{"variant":"compact"}
    })).unwrap());
    let selection = preview["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "board_variant_selection")
        .unwrap();
    assert_eq!(selection["selected"], "compact");
    assert_eq!(selection["unused_variants"], json!(["wide"]));
    let board = preview["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "board")
        .unwrap();
    assert_eq!(board["components"], 4);
    assert!(!project.exists());
    assert!(unused.exists() && compact.exists());

    let no_selection_project = dir.0.join("no-selection.etch");
    let missing_selection = Engine::new(&no_selection_project, None)
        .call("import", asset(0, "kicad_pcb", &bundle, true))
        .unwrap();
    assert_eq!(missing_selection["ready"], false);
    assert!(
        missing_selection["preview"]["errors"][0]
            .as_str()
            .unwrap()
            .contains("select a KiCad board variant")
    );
    assert!(!no_selection_project.exists());
}

#[test]
fn imported_round_strokes_and_closed_square_legend_keep_their_extents() {
    let dir = Workspace::new();
    let original = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let body = original.trim_end().strip_suffix(')').unwrap();
    let source = dir.asset("line-caps.kicad_pcb", &format!(
        "{body}\n  (gr_line (start 3 4) (end 8 4) (stroke (width 0.2) (type solid)) (layer \"F.SilkS\"))\n  (gr_rect (start 10 10) (end 14 12) (stroke (width 0.2) (type solid)) (fill none) (layer \"B.SilkS\"))\n)"
    ));
    let project = dir.0.join("line-caps.etch");
    let engine = Engine::new(&project, None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &source, true))
            .unwrap(),
    );
    let strokes = preview["preview"]["objects"].as_array().unwrap();
    assert!(
        strokes
            .iter()
            .any(|item| item["kind"] == "silkscreen_stroke"
                && item["source_tag"] == "gr_line"
                && item["end_shape"] == "round")
    );
    assert!(
        strokes
            .iter()
            .any(|item| item["kind"] == "silkscreen_stroke"
                && item["source_tag"] == "gr_rect"
                && item["end_shape"] == "closed_path")
    );
    engine
        .call("import", asset(0, "kicad_pcb", &source, false))
        .unwrap();

    let before = report::read(
        engine
            .call("inspect", json!({"revision":1,"view":"silkscreen"}))
            .unwrap(),
    );
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let round_trip = dir.0.join("line-caps-round-trip.etch");
    Engine::new(&round_trip, None)
        .call(
            "import",
            asset(
                0,
                "kicad_pcb",
                Path::new(exported["kicad_pcb"].as_str().unwrap()),
                false,
            ),
        )
        .unwrap();
    let after = report::read(
        Engine::new(&round_trip, None)
            .call("inspect", json!({"revision":1,"view":"silkscreen"}))
            .unwrap(),
    );
    let geometry =
        |report: &Value| -> std::collections::BTreeSet<(i64, i64, i64, i64, i64, String)> {
            report["lines"]
                .as_object()
                .unwrap()
                .values()
                .map(|line| {
                    let mut a = (
                        line["a"][0].as_i64().unwrap(),
                        line["a"][1].as_i64().unwrap(),
                    );
                    let mut b = (
                        line["b"][0].as_i64().unwrap(),
                        line["b"][1].as_i64().unwrap(),
                    );
                    if b < a {
                        std::mem::swap(&mut a, &mut b);
                    }
                    (
                        a.0,
                        a.1,
                        b.0,
                        b.1,
                        line["width"].as_i64().unwrap(),
                        line["side"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        };
    assert_eq!(geometry(&before), geometry(&after));
}

#[test]
fn imports_global_and_layer_scoped_polygonal_kicad_keepouts() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let base = fixture.trim_end().strip_suffix(')').unwrap();
    let zone = |layer: &str, uuid: &str| {
        format!(
            "(zone (net 0) (net_name \"\") (layer \"{layer}\") (uuid {uuid})\n\
                (keepout (tracks not_allowed) (vias not_allowed) (pads allowed)\n\
                    (copperpour not_allowed) (footprints allowed))\n\
                (polygon (pts (xy 10 10) (xy 14 10) (xy 14 14) (xy 10 14))))"
        )
    };
    let top_zone = zone("F.Cu", "11111111-1111-4111-8111-111111111111");
    let bottom_zone = zone("B.Cu", "22222222-2222-4222-8222-222222222222").replace(
        "(xy 10 10) (xy 14 10) (xy 14 14) (xy 10 14)",
        "(xy 10 10) (xy 10 14) (xy 14 14) (xy 14 10)",
    );
    let source = format!("{}{}{})", base, top_zone, bottom_zone);
    let input = dir.asset("global-keepout.kicad_pcb", &source);
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &input, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    let report: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["preview"]["objects"][0]["keepouts"], 1);
    let imported = report["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| {
        object["kind"] == "copper_keepout"
            && object["layers"] == json!(["Bottom", "Top"])
            && object["restrictions"]
                == json!({"tracks":true,"vias":true,"pads":false,"pours":true,"components":false})
        })
        .expect("global copper keepout preview");
    let keepout_id = imported["id"].as_str().unwrap().to_owned();
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    with_project(&project, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.keepouts.len(), 1);
        match &board.keepouts[&keepout_id] {
            etchline::model::Keepout::RestrictedPolygon {
                polygon,
                restrictions,
                layers: None,
            } => {
                assert_eq!(
                    polygon.points(),
                    &[
                        [10_000, 10_000],
                        [14_000, 10_000],
                        [14_000, 14_000],
                        [10_000, 14_000]
                    ]
                );
                assert!(restrictions.tracks && restrictions.vias && restrictions.pours);
                assert!(!restrictions.pads && !restrictions.components);
            }
            other => panic!("unexpected imported keepout: {other:?}"),
        }
        Ok(())
    })
    .unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let board_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let exported_text = fs::read_to_string(board_path).unwrap();
    assert_eq!(exported_text.matches("(net 0) (net_name \"\")").count(), 2);
    assert!(exported_text.contains("(keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))"));
    assert!(
        !exported["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("keepout"))
    );
    let round_trip = dir.0.join("keepout-round-trip.etch");
    let round_trip_engine = Engine::new(&round_trip, None);
    let round_trip_preview = round_trip_engine
        .call("import", asset(0, "kicad_pcb", board_path, true))
        .unwrap();
    let round_trip_report: Value =
        serde_json::from_slice(&fs::read(round_trip_preview["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        round_trip_preview["ready"], true,
        "{round_trip_preview}: {}",
        round_trip_report["preview"]["unsupported_geometry"]
    );
    round_trip_engine
        .call("import", asset(0, "kicad_pcb", board_path, false))
        .unwrap();
    with_project(&project, false, |before| {
        with_project(&round_trip, false, |after| {
            assert_eq!(
                before.board(1)?.keepouts.values().next(),
                after.board(1)?.keepouts.values().next()
            );
            Ok(())
        })
    })
    .unwrap();

    let four_layer_board = base.replace(
        r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
        r#"(0 "F.Cu" signal) (1 "In1.Cu" signal "signal") (2 "In2.Cu" signal "plane") (31 "B.Cu" signal)"#,
    );
    let inner_zone = zone("In1.Cu", "33333333-3333-4333-8333-333333333333");
    let scoped_input = dir.asset(
        "scoped-keepout.kicad_pcb",
        &format!("{four_layer_board}{top_zone}{inner_zone})"),
    );
    let scoped_path = dir.0.join("scoped.etch");
    let scoped_engine = Engine::new(&scoped_path, None);
    let scoped = report::read(
        scoped_engine
            .call("import", asset(0, "kicad_pcb", &scoped_input, true))
            .unwrap(),
    );
    assert_eq!(scoped["ready"], true, "{scoped}");
    assert!(
        scoped["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|object| object["kind"] == "copper_keepout"
                && object["layers"] == json!(["Top", "signal"]))
    );
    scoped_engine
        .call("import", asset(0, "kicad_pcb", &scoped_input, false))
        .unwrap();
    with_project(&scoped_path, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.keepouts.len(), 1);
        let keepout = board.keepouts.values().next().unwrap();
        assert_eq!(
            keepout.layer_names(),
            Some(["signal".to_owned(), "top".to_owned()].as_slice())
        );
        Ok(())
    })
    .unwrap();

    let ambiguous_input = dir.asset(
        "ambiguous-component-keepout.kicad_pcb",
        &format!(
            "{four_layer_board}{})",
            inner_zone.replace("footprints allowed", "footprints not_allowed")
        ),
    );
    let ambiguous = report::read(
        scoped_engine
            .call("import", asset(1, "kicad_pcb", &ambiguous_input, true))
            .unwrap(),
    );
    assert_eq!(ambiguous["ready"], false, "{ambiguous}");
    assert!(
        ambiguous["preview"]["unsupported_geometry"]
            .to_string()
            .contains("component keepout layers must include top or bottom")
    );

    let malformed_zone = zone("F.Cu", "44444444-4444-4444-8444-444444444444").replace(
        "(xy 10 10) (xy 14 10) (xy 14 14) (xy 10 14)",
        "(xy 10 10) (xy 14 14) (xy 10 14) (xy 14 10)",
    );
    let malformed = dir.asset(
        "malformed-keepout.kicad_pcb",
        &format!("{}{})", base, malformed_zone),
    );
    let invalid = engine
        .call("import", asset(1, "kicad_pcb", &malformed, true))
        .unwrap();
    assert_eq!(invalid["ready"], false, "{invalid}");
    let invalid_report: Value =
        serde_json::from_slice(&fs::read(invalid["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        invalid_report["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message.as_str().unwrap().contains("self-intersecting"))
    );
    assert!(
        engine
            .call("import", asset(1, "kicad_pcb", &malformed, false))
            .is_err()
    );
    with_project(&project, false, |project| {
        assert_eq!(project.head(), 1);
        assert_eq!(project.board(1)?.keepouts.len(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn imported_keepout_controls_routing_drc_pours_and_shared_reports() {
    let dir = Workspace::new();
    let project = dir.project();
    let artifacts = dir.0.join("artifacts");
    let engine = Engine::new(&project, Some(artifacts.clone()));
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let base = fixture.trim_end().strip_suffix(')').unwrap();
    let zone = |layer: &str, uuid: &str| {
        format!(
            "(zone (net 0) (net_name \"\") (layer \"{layer}\") (uuid {uuid})\n\
                (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed)\n\
                    (copperpour not_allowed) (footprints allowed))\n\
                (polygon (pts (xy 10 10) (xy 14 10) (xy 14 14) (xy 10 14))))"
        )
    };
    let input = dir.asset(
        "behavior-keepout.kicad_pcb",
        &format!(
            "{}{}{})",
            base,
            zone("F.Cu", "55555555-5555-4555-8555-555555555555"),
            zone("B.Cu", "66666666-6666-4666-8666-666666666666")
        ),
    );
    assert_eq!(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap()["ready"],
        true
    );
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let applied = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"footprint","id":"route-pad","revision":1,"description":"Keepout route test","source":"Etchline tests",
                    "pads":{"1":{"at":[0,0],"diameter":0.8}},"courtyard":{"min":[-0.5,-0.5],"max":[0.5,0.5]}},
                {"op":"place","id":"L","part":"route-pad","library_revision":1,"at":[8,12],"rotation":0,"side":"top"},
                {"op":"place","id":"R","part":"route-pad","library_revision":1,"at":[16,12],"rotation":0,"side":"top"},
                {"op":"connect","net":"ROUTE","pads":["L.1","R.1"]},
                {"op":"copper_pour","id":"ground-fill","net":"GND","layer":"top",
                    "polygon":[[1,1],[39,1],[39,24],[1,24]],"connection":"solid"}
            ],"route":"route ROUTE"}),
        )
        .unwrap();
    assert_eq!(applied["revision"], 2, "{applied}");
    assert_eq!(applied["unresolved"], json!([]), "{applied}");

    with_project(&project, false, |project| {
        let board = project.board(2)?;
        let fill = etchline::pour::fill(board).ok_or("imported pour did not fill")?;
        assert!(fill.failure.is_none(), "{:?}", fill.failure);
        let contains_in = |target: &etchline::pour::Fill, point: [i32; 2]| {
            target.regions.iter().any(|region| {
                region.contours_um.iter().fold(false, |inside, contour| {
                    if contour.len() < 3 {
                        return inside;
                    }
                    let mut contour_contains = false;
                    let mut previous = contour.len() - 1;
                    for current in 0..contour.len() {
                        let [x1, y1] = contour[current];
                        let [x2, y2] = contour[previous];
                        let [x, y] = point;
                        if (y1 > y) != (y2 > y)
                            && f64::from(x)
                                < f64::from(x2 - x1) * f64::from(y - y1) / f64::from(y2 - y1)
                                    + f64::from(x1)
                        {
                            contour_contains = !contour_contains;
                        }
                        previous = current;
                    }
                    if contour_contains { !inside } else { inside }
                })
            })
        };
        let contains = |point| contains_in(&fill, point);
        let mut pour_exempt = board.clone();
        let (keepout_id, keepout) = pour_exempt.keepouts.iter().next().unwrap();
        let mut serialized = serde_json::to_value(keepout).unwrap();
        serialized["restrictions"]["pours"] = json!(false);
        pour_exempt.keepouts.insert(
            keepout_id.clone(),
            serde_json::from_value(serialized).unwrap(),
        );
        let open_fill = etchline::pour::fill(&pour_exempt).unwrap();
        let samples: Vec<_> = (10_500..14_000)
            .step_by(500)
            .flat_map(|x| (10_500..14_000).step_by(500).map(move |y| [x, y]))
            .collect();
        assert!(samples.iter().any(|&point| contains_in(&open_fill, point)));
        assert!(samples.iter().all(|&point| !contains(point)));

        let issues = etchline::geometry::check(board);
        assert!(
            !issues.iter().any(|issue| {
                issue.code == "keepout"
                    && issue
                        .items
                        .first()
                        .is_some_and(|id| id.starts_with("track/"))
            }),
            "{issues:?}"
        );
        let mut blocked = board.clone();
        blocked.tracks.insert(
            "forced-crossing".into(),
            etchline::model::Track {
                taper_end_width_um: None,
                a: [12_000, 9_000],
                b: [12_000, 15_000],
                arc: None,
                layer: etchline::model::TrackLayer::Outer { side: Side::Top },
                width: 320,
                net: "GND".into(),
            },
        );
        assert!(etchline::geometry::check(&blocked).iter().any(|issue| {
            issue.code == "keepout"
                && issue
                    .items
                    .first()
                    .is_some_and(|id| id == "track/forced-crossing")
                && issue
                    .items
                    .get(1)
                    .is_some_and(|id| id.starts_with("kicad-keepout-"))
        }));
        Ok(())
    })
    .unwrap();

    let request = json!({"view":"rules","revision":2});
    let request_path = dir.asset("inspect.json", &request.to_string());
    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(&project)
        .arg("--request")
        .arg(&request_path)
        .arg(&artifacts)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_report = report::read(serde_json::from_slice(&cli.stdout).unwrap());
    let mut server = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (mcp_reply, _) = server.tool("inspect", request);
    let mcp_report = report::read(mcp_reply);
    assert_eq!(cli_report["issues"], mcp_report["issues"]);
    assert!(
        !cli_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "keepout"
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .first()
                        .is_some_and(|id| id.as_str().unwrap().starts_with("track/route"))
            })
    );
    server.close();
}

#[test]
fn kicad_zone_cutouts_round_trip_as_polygon_pour_holes() {
    let dir = Workspace::new();
    let source = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let source = format!(
        "{}(zone (net 1) (net_name \"GND\") (layer \"F.Cu\")\n\
            (connect_pads yes (clearance 0.25)) (fill yes)\n\
            (polygon (pts (xy 1 1) (xy 30 1) (xy 30 22) (xy 1 22)))\n\
            (polygon (pts (xy 10 10) (xy 12 10) (xy 12 12) (xy 10 12)))))",
        source.trim_end().strip_suffix(')').unwrap()
    );
    let input = dir.asset("zone-with-cutout.kicad_pcb", &source);
    let project = dir.0.join("zone-with-cutout.etch");
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &input, true))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(preview["ready"], true, "{preview}: {report}");
    let zone = report["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|object| object["kind"] == "copper_zone")
        .unwrap();
    assert_eq!(zone["cutouts_um"].as_array().unwrap().len(), 1);
    assert!(
        report["preview"]["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("island behavior"))
    );

    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let exported_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let exported_text = fs::read_to_string(exported_path).unwrap();
    let zone_text = exported_text
        .split("(zone (net 1) (net_name \"GND\")")
        .nth(1)
        .unwrap();
    assert_eq!(zone_text.matches("(polygon (pts").count(), 2);

    let round_trip_project = dir.0.join("round-trip-cutout.etch");
    Engine::new(&round_trip_project, None)
        .call("import", asset(0, "kicad_pcb", exported_path, false))
        .unwrap();
    with_project(&project, false, |project| {
        let source_pour = project.board(1)?.pours.values().next().unwrap();
        let round_trip_pour = with_project(&round_trip_project, false, |project| {
            Ok(project.board(1)?.pours.values().next().unwrap().clone())
        })?;
        assert_eq!(source_pour.polygon, round_trip_pour.polygon);
        assert_eq!(source_pour.cutouts, round_trip_pour.cutouts);
        Ok(())
    })
    .unwrap();

    let invalid_source = source.replace(
        "(xy 10 10) (xy 12 10) (xy 12 12) (xy 10 12)",
        "(xy 0 10) (xy 2 10) (xy 2 12) (xy 0 12)",
    );
    let invalid_input = dir.asset("invalid-zone-cutout.kicad_pcb", &invalid_source);
    let invalid_project = dir.0.join("invalid-zone-cutout.etch");
    assert!(
        Engine::new(&invalid_project, None)
            .call("import", asset(0, "kicad_pcb", &invalid_input, false))
            .is_err()
    );
    assert!(!invalid_project.exists());
}

#[test]
fn kicad_export_includes_net_classes_and_net_assignments() {
    let dir = Workspace::new();
    let project = dir.project();
    let artifacts = dir.0.join("artifacts");
    let engine = Engine::new(&project, Some(artifacts.clone()));
    engine
        .call(
            "import",
            asset(
                0,
                "kicad_pcb",
                Path::new("fixtures/imports/kicad-board.kicad_pcb"),
                false,
            ),
        )
        .unwrap();
    let applied = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"net_class","name":"power","revision":1,"trace_width":0.5,
                 "clearance":0.35,"via_land":0.9,"via_drill":0.45},
                {"op":"assign_net_class","net":"GND","class":"power"}
            ]}),
        )
        .unwrap();
    assert_eq!(applied["revision"], 2);
    let exported = engine
        .call("export", json!({"revision":2,"format":"kicad_pcb"}))
        .unwrap();
    let exported_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(exported_path).unwrap();
    assert!(text.contains("(net_class \"Default\" \"\""));
    assert!(text.contains("(via_dia 0.6) (via_drill 0.3)"));
    assert!(text.contains("(add_net \"KiCadNet1\")"));
    assert!(text.contains("(net_class \"power\" \"\""));
    assert!(text.contains("(clearance 0.35) (trace_width 0.5) (via_dia 0.9) (via_drill 0.45)"));
    assert!(text.contains("(add_net \"GND\")"));
    assert!(
        exported["omissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item
                .as_str()
                .unwrap()
                .contains("differential-pair constraints"))
    );

    let cli_artifacts = dir.0.join("cli-artifacts");
    let cli_output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "export",
            project.to_str().unwrap(),
            "2",
            cli_artifacts.to_str().unwrap(),
            "--kicad",
        ])
        .output()
        .unwrap();
    assert!(
        cli_output.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_result: Value = serde_json::from_slice(&cli_output.stdout).unwrap();
    assert_eq!(
        fs::read(exported_path).unwrap(),
        fs::read(cli_result["kicad_pcb"].as_str().unwrap()).unwrap()
    );
}

#[test]
fn kicad_copper_arcs_round_trip_geometry_and_locks() {
    let dir = Workspace::new();
    let project = dir.project();
    let source = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let source = source.replace(
        "(segment (start 10 8) (end 14 8) (width 0.25) (layer \"F.Cu\") (net 1) (locked yes))",
        "(arc (start 10 8) (mid 12 10) (end 14 8) (width 0.25) (layer \"F.Cu\") (net 1) (locked))",
    );
    assert_ne!(
        source,
        fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap()
    );
    let input = dir.asset("arcs.kicad_pcb", &source);
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &input, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let malformed = source.replace("(mid 12 10)", "(mid 12 8)");
    let malformed = dir.asset("malformed-arc.kicad_pcb", &malformed);
    let preview = engine
        .call("import", asset(1, "kicad_pcb", &malformed, true))
        .unwrap();
    assert_eq!(preview["ready"], false, "{preview}");
    let report: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        report["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("non-collinear"))
    );

    with_project(&project, false, |current| {
        let board = current.board(1)?;
        let (id, track) = board
            .tracks
            .iter()
            .find(|(_, track)| track.arc.is_some())
            .ok_or("imported arc track missing")?;
        assert_eq!(track.a, [10_000, 8_000]);
        assert_eq!(track.arc.as_ref().unwrap().mid, [12_000, 10_000]);
        assert_eq!(track.b, [14_000, 8_000]);
        assert!(board.locked_copper.contains(&format!("track/{id}")));
        Ok(())
    })
    .unwrap();

    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let board_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let board_text = fs::read_to_string(board_path).unwrap();
    assert!(
        board_text.contains("(arc (start 10 8) (mid 12 10) (end 14 8)"),
        "{board_text}"
    );
    assert!(board_text.contains("(locked)"));

    let copy = dir.0.join("roundtrip.etch");
    Engine::new(&copy, None)
        .call("import", asset(0, "kicad_pcb", board_path, false))
        .unwrap();
    with_project(&project, false, |before| {
        with_project(&copy, false, |after| {
            let a = before.board(1)?;
            let b = after.board(1)?;
            assert_eq!(a.tracks, b.tracks);
            assert_eq!(a.locked_copper, b.locked_copper);
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn kicad_inner_tracks_and_restricted_vias_round_trip_by_layer_order() {
    let dir = Workspace::new();
    let project = dir.project();
    let fixture = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let source = fixture
        .replace(
            "(0 \"F.Cu\" signal) (31 \"B.Cu\" signal)",
            "(0 \"F.Cu\" signal) (1 \"In1.Cu\" signal \"plane_gnd\") (2 \"In2.Cu\" signal \"power\") (31 \"B.Cu\" signal)",
        )
        .replace(
            "(layer \"F.Cu\") (net 1) (locked yes)",
            "(layer \"In1.Cu\") (net 1) (locked yes)",
        )
        .replace(
            "(via (at 14 8) (size 0.7) (drill 0.35) (layers \"F.Cu\" \"B.Cu\") (net 1) (tenting front back))",
            "(via blind (at 14 8) (size 0.7) (drill 0.35) (layers \"In1.Cu\" \"B.Cu\") (net 1) (tenting front back))",
        );
    assert_ne!(source, fixture);
    let input = dir.asset("multilayer.kicad_pcb", &source);
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &input, true))
        .unwrap();
    assert_eq!(preview["ready"], true, "{preview}");
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let unsupported = source.replace("(via blind", "(via micro");
    let unsupported = dir.asset("microvia.kicad_pcb", &unsupported);
    let preview = engine
        .call("import", asset(1, "kicad_pcb", &unsupported, true))
        .unwrap();
    assert_eq!(preview["ready"], false, "{preview}");
    let unsupported_report: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        unsupported_report["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("via type or attributes"))
    );
    let invalid_span = source.replace(
        "(layers \"In1.Cu\" \"B.Cu\")",
        "(layers \"In3.Cu\" \"B.Cu\")",
    );
    let invalid_span = dir.asset("invalid-span.kicad_pcb", &invalid_span);
    let preview = engine
        .call("import", asset(1, "kicad_pcb", &invalid_span, true))
        .unwrap();
    assert_eq!(preview["ready"], false, "{preview}");
    let invalid_span_report: Value =
        serde_json::from_slice(&fs::read(preview["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        invalid_span_report["preview"]["unsupported_geometry"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("not active"))
    );
    with_project(&project, false, |current| {
        let board = current.board(1)?;
        assert_eq!(board.inner_copper_layers, ["plane_gnd", "power"]);
        assert!(board.tracks.values().any(|track| matches!(
            &track.layer,
            etchline::model::TrackLayer::Inner { layer } if layer == "plane_gnd"
        )));
        let via = board.vias.values().find(|via| via.span.is_some()).unwrap();
        assert_eq!(via.span.as_ref().unwrap().from, "plane_gnd");
        assert_eq!(via.span.as_ref().unwrap().to, "bottom");
        Ok(())
    })
    .unwrap();

    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let board_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let board_text = fs::read_to_string(board_path).unwrap();
    assert!(
        board_text.contains("(1 \"In1.Cu\" signal \"plane_gnd\") (2 \"In2.Cu\" signal \"power\")")
    );
    assert!(board_text.contains("(layer \"In1.Cu\")"));
    assert!(
        board_text
            .contains("(via blind (at 14 8) (size 0.7) (drill 0.35) (layers \"In1.Cu\" \"B.Cu\")")
    );

    let copy = dir.0.join("multilayer-roundtrip.etch");
    Engine::new(&copy, None)
        .call("import", asset(0, "kicad_pcb", board_path, false))
        .unwrap();
    with_project(&project, false, |before| {
        with_project(&copy, false, |after| {
            let a = before.board(1)?;
            let b = after.board(1)?;
            assert_eq!(a.inner_copper_layers, b.inner_copper_layers);
            assert_eq!(a.tracks, b.tracks);
            assert_eq!(a.vias, b.vias);
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn kicad_six_layer_stackup_keeps_tracks_on_declared_layers() {
    let dir = Workspace::new();
    let project = dir.project();
    let fixture = fs::read_to_string("fixtures/imports/kicad-board.kicad_pcb").unwrap();
    let source = fixture
        .replace(
            "(0 \"F.Cu\" signal) (31 \"B.Cu\" signal)",
            "(0 \"F.Cu\" signal) (1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (3 \"In3.Cu\" signal) (4 \"In4.Cu\" signal) (31 \"B.Cu\" signal)",
        )
        .replace(
            "(layer \"F.Cu\") (net 1) (locked yes)",
            "(layer \"In4.Cu\") (net 1) (locked yes)",
        );
    let input = dir.asset("six-layer.kicad_pcb", &source);
    let engine = Engine::new(&project, Some(dir.0.join("artifacts")));
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let board_path = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let board_text = fs::read_to_string(board_path).unwrap();
    assert!(board_text.contains("(4 \"In4.Cu\" signal) (31 \"B.Cu\" signal)"));
    assert!(board_text.contains("(layer \"In4.Cu\")"));
    let copy = dir.0.join("six-layer-roundtrip.etch");
    Engine::new(&copy, None)
        .call("import", asset(0, "kicad_pcb", board_path, false))
        .unwrap();
    with_project(&project, false, |before| {
        with_project(&copy, false, |after| {
            let a = before.board(1)?;
            let b = after.board(1)?;
            assert_eq!(a.inner_copper_layers, b.inner_copper_layers);
            assert_eq!(a.tracks, b.tracks);
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn blocks_unsupported_kicad_board_geometry_and_nonempty_destinations() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    for (name, source) in [
        (
            "zone",
            format!(
                "{}(zone (net 1) (layer \"F.Cu\")))",
                fixture.trim_end().strip_suffix(')').unwrap()
            ),
        ),
        (
            "multilayer",
            fixture.replace(
                "(31 \"B.Cu\" signal)",
                "(1 \"In1.Cu\" signal) (31 \"B.Cu\" signal)",
            ),
        ),
        (
            "arc",
            fixture.replace("(gr_rect (start 0 0)", "(gr_arc (start 0 0)"),
        ),
    ] {
        let path = dir.asset(&format!("{name}.kicad_pcb"), &source);
        let preview = engine
            .call("import", asset(0, "kicad_pcb", &path, true))
            .unwrap();
        assert_eq!(preview["ready"], false, "{preview}");
        assert!(
            engine
                .call("import", asset(0, "kicad_pcb", &path, false))
                .is_err()
        );
        assert!(!project.exists());
    }
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,20]}]}),
        )
        .unwrap();
    let baseline = fs::read(&project).unwrap();
    let source = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let preview = engine
        .call("import", asset(1, "kicad_pcb", source, true))
        .unwrap();
    assert_eq!(preview["ready"], false);
    assert!(
        engine
            .call("import", asset(1, "kicad_pcb", source, false))
            .is_err()
    );
    assert_eq!(fs::read(&project).unwrap(), baseline);
}

#[test]
fn imports_kicad_netlist_for_existing_components() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let source = dir.asset(
        "connectivity.net",
        r#"(export (version "E")
      (nets (net (code "1") (name "/Power")
        (node (ref "R1") (pin "1"))
        (node (ref "R2") (pin "2")))))"#,
    );
    let missing = engine
        .call("import", asset(0, "kicad_netlist", &source, true))
        .unwrap();
    assert_eq!(missing["ready"], false);
    assert!(!project.exists());
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}
    ]})).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("import")
        .arg(&project)
        .args(["1", "kicad-netlist"])
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    with_project(&project, false, |project| {
        assert_eq!(
            project.board(2)?.nets["KiCadNet1"],
            ["R1.1".to_owned(), "R2.2".to_owned()].into()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_exports_are_repeatable_and_round_trip_board_geometry() {
    let dir = Workspace::new();
    let original = dir.0.join("original.etch");
    let copy = dir.0.join("copy.etch");
    let artifacts = dir.0.join("exported");
    let engine = Engine::new(&original, Some(artifacts));
    let fixture = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    engine
        .call("import", asset(0, "kicad_pcb", fixture, false))
        .unwrap();
    let snapshot = fs::read(&original).unwrap();
    let export = |format| {
        engine
            .call("export", json!({"format":format,"revision":1}))
            .unwrap()
    };
    let board = export("kicad_pcb");
    let path = Path::new(board["kicad_pcb"].as_str().unwrap());
    let first = fs::read(path).unwrap();
    assert_eq!(board, export("kicad_pcb"));
    assert_eq!(fs::read(path).unwrap(), first);
    let library = export("kicad_footprints");
    let zip_path = Path::new(library["zip"].as_str().unwrap());
    let bytes = fs::read(zip_path).unwrap();
    assert_eq!(library, export("kicad_footprints"));
    assert_eq!(fs::read(zip_path).unwrap(), bytes);
    let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(archive.len(), 4);
    assert!(
        archive
            .file_names()
            .all(|name| name.starts_with("Etchline.pretty/") && name.ends_with(".kicad_mod"))
    );
    let engine = Engine::new(&copy, None);
    engine
        .call("import", asset(0, "kicad_pcb", path, false))
        .unwrap();
    with_project(&original, false, |before| {
        with_project(&copy, false, |after| {
            let a = before.board(1)?;
            let b = after.board(1)?;
            assert_eq!(a.outline, b.outline);
            assert_eq!(a.profile, b.profile);
            assert_eq!(a.nets, b.nets);
            assert_eq!(a.tracks, b.tracks);
            assert_eq!(a.vias, b.vias);
            assert_eq!(a.holes, b.holes);
            assert_eq!(a.silk, b.silk);
            assert_eq!(a.locked_copper, b.locked_copper);
            for (name, cmp) in &a.components {
                let imported = &b.components[name];
                assert_eq!(cmp.side, imported.side);
                assert_eq!(cmp.rotation, imported.rotation);
                assert_eq!(cmp.at, imported.at);
                assert_eq!(cmp.pads, imported.pads);
            }
            let bottom = &a.components["U1"];
            let read_courtyards = |board: &etchline::model::Board| {
                let component = &board.components["U1"];
                board.custom[&component.part][&component.library_revision]
                    .geometry
                    .courtyards
                    .clone()
            };
            assert_eq!(bottom.side, etchline::model::Side::Bottom);
            let courtyards = read_courtyards(a);
            assert_eq!(courtyards[&etchline::model::Side::Top][0].len(), 6);
            assert!(courtyards[&etchline::model::Side::Top][0].contains(&[-5000, -1000]));
            assert_eq!(courtyards[&etchline::model::Side::Bottom][0].len(), 4);
            assert_eq!(courtyards, read_courtyards(b));
            Ok(())
        })
    })
    .unwrap();
    assert_eq!(fs::read(original).unwrap(), snapshot);
}

#[test]
#[ignore = "requires KiCad CLI 9 or later"]
fn kicad_cli_reads_exported_board_and_footprint_library() {
    use gerber_parser::gerber_types::{Command as Gerber, DCode, FunctionCode, Operation};
    use std::io::BufReader;
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, Some(dir.0.join("exports")));
    let fixture = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    engine
        .call("import", asset(0, "kicad_pcb", fixture, false))
        .unwrap();
    let board = engine
        .call("export", json!({"format":"kicad_pcb"}))
        .unwrap();
    let bundle = engine
        .call("export", json!({"format":"kicad_footprints"}))
        .unwrap();
    let exported = Path::new(board["kicad_pcb"].as_str().unwrap());
    let kicad = std::env::var_os("KICAD_CLI").unwrap_or_else(|| "kicad-cli".into());
    let checked = |command: &mut Command| {
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{command:?}\n{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let read_with_kicad = |source: &Path, label: &str| {
        let output = dir.0.join(label);
        fs::create_dir(&output).unwrap();
        checked(
            Command::new(&kicad)
                .args([
                    "pcb",
                    "export",
                    "gerbers",
                    "--layers",
                    "F.Cu,B.Cu,Edge.Cuts",
                    "--output",
                ])
                .arg(&output)
                .arg(source),
        );
        checked(
            Command::new(&kicad)
                .args([
                    "pcb",
                    "export",
                    "drill",
                    "--excellon-separate-th",
                    "--output",
                ])
                .arg(&output)
                .arg(source),
        );
        let stem = source.file_stem().unwrap().to_str().unwrap();
        let plots = ["F_Cu.gtl", "B_Cu.gbl"].map(|suffix| {
            let plot = fs::File::open(output.join(format!("{stem}-{suffix}"))).unwrap();
            let gerber = gerber_parser::parse(BufReader::new(plot)).unwrap();
            assert!(gerber.errors().is_empty(), "{:?}", gerber.errors());
            let mut flashes: Vec<_> = gerber
                .commands()
                .iter()
                .filter_map(|command| {
                    if let Gerber::FunctionCode(FunctionCode::DCode(DCode::Operation(
                        Operation::Flash(Some(at)),
                    ))) = command
                    {
                        Some([at.x?, at.y?].map(|value| (f64::from(value) * 1000.0).round() as i32))
                    } else {
                        None
                    }
                })
                .collect();
            flashes.sort_unstable();
            assert!(!flashes.is_empty());
            flashes
        });
        let drills = ["PTH", "NPTH"].map(|suffix| {
            let drill = fs::read_to_string(output.join(format!("{stem}-{suffix}.drl"))).unwrap();
            let contents = drill
                .lines()
                .filter(|line| line.starts_with('T') || line.starts_with('X'))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(contents.contains('X'));
            contents
        });
        (plots, drills)
    };
    assert_eq!(
        read_with_kicad(fixture, "source"),
        read_with_kicad(exported, "roundtrip")
    );
    let library = dir.0.join("library");
    zip::ZipArchive::new(fs::File::open(bundle["zip"].as_str().unwrap()).unwrap())
        .unwrap()
        .extract(&library)
        .unwrap();
    checked(
        Command::new(&kicad)
            .args(["fp", "upgrade", "--force"])
            .arg(library.join("Etchline.pretty")),
    );
    assert_eq!(
        fs::read_dir(library.join("Etchline.pretty"))
            .unwrap()
            .count(),
        4
    );
}

#[test]
fn kicad_netlist_resolves_original_footprint_numbers() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let mut request = asset(
        0,
        "kicad",
        Path::new("fixtures/imports/uart-test.kicad_mod"),
        false,
    );
    request["options"] =
        serde_json::from_str(include_str!("../fixtures/imports/uart-test-options.json")).unwrap();
    engine.call("import", request).unwrap();
    engine.call("apply",json!({"revision":1,"edits":[
        {"op":"place","id":"J2","part":"UART-TEST-3","library_revision":1,"at":[8,8],"side":"top","rotation":0}
    ]})).unwrap();
    let netlist = dir.asset(
        "fixture.net",
        r#"(export (version "E") (nets (net (code "1") (name "TX") (node (ref "J2") (pin "1")))))"#,
    );
    engine
        .call("import", asset(2, "kicad_netlist", &netlist, false))
        .unwrap();
    with_project(&project, false, |project| {
        assert_eq!(project.board(3)?.nets["TX"], ["J2.TX".to_owned()].into());
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_via_tenting_import_preserves_effective_mask_openings() {
    let fixture = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    for (source, expected) in [
        (
            fixture.replace("(tenting front back)", "(tenting back)"),
            (Some(false), Some(true)),
        ),
        (
            fixture.replace("(tenting front back)", "").replace(
                "(setup (pad_to_mask_clearance 0))",
                "(setup (pad_to_mask_clearance 0) (tenting none))",
            ),
            (Some(false), Some(false)),
        ),
    ] {
        let dir = Workspace::new();
        let project_path = dir.project();
        let engine = Engine::new(&project_path, None);
        let path = dir.asset("tenting.kicad_pcb", &source);
        let result = engine
            .call("import", asset(0, "kicad_pcb", &path, false))
            .unwrap();
        assert_eq!(result["revision"], 1);
        with_project(&project_path, false, |project| {
            let via = project.board(1)?.vias.values().next().unwrap();
            assert_eq!((via.tenting.top, via.tenting.bottom), expected);
            Ok(())
        })
        .unwrap();
    }
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let source = fixture.replace("(tenting front back)", "(tenting (front yes) (back no))");
    let path = dir.asset("other-tenting.kicad_pcb", &source);
    let preview = engine
        .call("import", asset(0, "kicad_pcb", &path, true))
        .unwrap();
    assert_eq!(preview["ready"], false, "{preview}");
    assert!(
        engine
            .call("import", asset(0, "kicad_pcb", &path, false))
            .is_err()
    );
    assert!(!project.exists());
}

#[test]
fn kicad_9_pad_stack_dialects_have_explicit_import_boundaries() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    // KiCad 9.0.2 writes the front land on the pad itself in both named modes.
    for (fixture, stack) in [
        ("uniform", ""),
        (
            "grouped",
            r#"(padstack (mode front_inner_back) (layer "Inner" (shape circle) (size 2 2)) (layer "B.Cu" (shape circle) (size 2.4 2.4)))"#,
        ),
        (
            "custom",
            r#"(padstack (mode custom) (layer "In1.Cu" (shape rect) (size 2.4 2)) (layer "B.Cu" (shape circle) (size 2.4 2.4)))"#,
        ),
        ("unknown", r#"(padstack (mode unknown))"#),
    ] {
        let source = dir.asset(
            &format!("{fixture}.kicad_mod"),
            &format!(
                r#"(footprint "STACK" (version 20241229) (generator pcbnew)
                  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6)
                    (drill 0.8) (layers "*.Cu" "*.Mask") {stack}))"#
            ),
        );
        let result = report::read(
            engine
                .call("import", asset(0, "kicad", &source, true))
                .unwrap(),
        );
        assert_eq!(result["ready"], stack.is_empty(), "{fixture}: {result}");
        if !stack.is_empty() {
            assert!(
                result["preview"]["unsupported_geometry"]
                    .to_string()
                    .contains("padstack"),
                "{result}"
            );
            assert!(
                engine
                    .call("import", asset(0, "kicad", &source, false))
                    .is_err()
            );
        }
        assert!(!dir.project().exists());
    }
}

#[test]
fn duplicate_padstack_layer_diagnostic_uses_the_second_source_offset() {
    let dir = Workspace::new();
    let input = concat!(
        "\u{feff}",
        r#"(footprint "CAP É"
        (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6)
          (drill 0.8) (layers "*.Cu" "*.Mask")
          (padstack (mode front_inner_back)
            (layer "Inner" (shape circle) (size 2 2))
            (layer "Inner" (shape rect) (size 2.4 2)))))"#
    );
    let second = input.rfind(r#"(layer "Inner""#).unwrap();
    let source = dir.asset("duplicate-stack.kicad_mod", input);
    let report = report::read(
        Engine::new(dir.project(), None)
            .call("import", asset(0, "kicad", &source, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], false);
    assert!(
        report["preview"]["unsupported_geometry"]
            .to_string()
            .contains(&format!("duplicate padstack layer Inner at byte {second}")),
        "{report}"
    );
}

#[test]
fn kicad_grouped_pad_stack_expands_named_inner_lands_on_six_layers() {
    let dir = Workspace::new();
    let original = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let board = original.replace(
        r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
        r#"(0 "F.Cu" signal) (1 "In1.Cu" signal "near") (2 "In2.Cu" signal) (3 "In3.Cu" signal) (4 "In4.Cu" signal "far") (31 "B.Cu" signal)"#,
    ).replace(
        r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
        r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
            (padstack (mode front_inner_back)
              (layer "Inner" (shape circle) (size 2.3 2.3))
              (layer "B.Cu" (shape rect) (size 2.6 2.6))))"#,
    );
    let input = dir.asset("grouped-stack.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert!(!dir.project().exists());
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(dir.project()).unwrap()).unwrap();
    let pad = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    let stack = &pad["layer_overrides"];
    assert_eq!(pad["diameter"], 1700);
    assert_eq!(pad["drill"], 900);
    assert_eq!(stack.as_object().unwrap().len(), 5);
    for plane in ["near", "In2", "In3", "far"] {
        assert_eq!(stack[plane]["geometry"]["diameter"], 2300);
    }
    assert_eq!(
        stack["bottom"]["geometry"]["shape"]["size"],
        json!([2600, 2600])
    );
    assert_eq!(saved["format"], 9);
}

#[test]
fn kicad_custom_pad_stack_maps_explicit_inner_layers_and_rejects_unknown_layer() {
    let dir = Workspace::new();
    let original = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let board = original
        .replace(
            r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(0 "F.Cu" signal) (1 "In1.Cu" signal "near") (2 "In2.Cu" signal "far") (31 "B.Cu" signal)"#,
        )
        .replace(
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
              (padstack (mode custom)
                (layer "In1.Cu" (shape circle) (size 2.1 2.1))
                (layer "In2.Cu" (shape rect) (size 2.3 2.5))
                (layer "B.Cu" (shape circle) (size 2.7 2.7))))"#,
        );
    let input = dir.asset("custom-stack.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(preview["ready"], true, "{preview}");
    assert!(!dir.project().exists());
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(dir.project()).unwrap()).unwrap();
    let pad = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    let stack = &pad["layer_overrides"];
    assert_eq!(stack["near"]["geometry"]["diameter"], 2100);
    assert_eq!(stack["far"]["geometry"]["diameter"], 2300);
    assert_eq!(
        stack["far"]["geometry"]["shape"]["size"],
        json!([2300, 2500])
    );
    assert_eq!(stack["bottom"]["geometry"]["diameter"], 2700);

    let unknown = board.replace(
        r#"(layer "In2.Cu" (shape rect) (size 2.3 2.5))"#,
        r#"(layer "In3.Cu" (shape rect) (size 2.3 2.5))"#,
    );
    let bad_input = dir.asset("unknown-stack.kicad_pcb", &unknown);
    let before = fs::read(dir.project()).unwrap();
    let rejected_engine = Engine::new(dir.project(), None);
    let rejected = report::read(
        rejected_engine
            .call("import", asset(1, "kicad_pcb", &bad_input, true))
            .unwrap(),
    );
    assert_eq!(rejected["ready"], false, "{rejected}");
    assert!(
        rejected["preview"]["unsupported_geometry"]
            .to_string()
            .contains("In3.Cu"),
        "{rejected}"
    );
    assert!(
        rejected_engine
            .call("import", asset(1, "kicad_pcb", &bad_input, false))
            .is_err()
    );
    assert_eq!(fs::read(dir.project()).unwrap(), before);
}

#[test]
fn kicad_pad_unused_layer_flags_only_accept_static_all_land_behavior() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    for (index, (flags, ready, diagnostic)) in [
        ("(remove_unused_layers no) (keep_end_layers yes)", true, ""),
        ("(remove_unused_layers)", false, "depend on connectivity"),
        (
            "(remove_unused_layers yes) (keep_end_layers no)",
            false,
            "depend on connectivity",
        ),
        ("(zone_layer_connections)", false, "depend on connectivity"),
        ("(remove_unused_layers maybe)", false, "expected yes or no"),
    ]
    .into_iter()
    .enumerate()
    {
        let input = dir.asset(
            &format!("remove-{index}.kicad_mod"),
            &format!(
                r#"(footprint "PTH" (pad "1" thru_hole circle (at 0 0) (size 1.8 1.8)
                 (drill 0.8) (layers "*.Cu" "*.Mask") {flags}))"#
            ),
        );
        let report = report::read(
            engine
                .call("import", asset(0, "kicad", &input, true))
                .unwrap(),
        );
        assert_eq!(report["ready"], ready, "{report}");
        if !ready {
            assert!(
                report["preview"]["unsupported_geometry"]
                    .to_string()
                    .contains(diagnostic),
                "{report}"
            );
            assert!(
                engine
                    .call("import", asset(0, "kicad", &input, false))
                    .is_err()
            );
        }
        assert!(!dir.project().exists());
    }
}

#[test]
fn kicad_stacked_roundrect_keeps_corner_radius_on_a_bottom_footprint() {
    let dir = Workspace::new();
    let board = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .replace(r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)"#)
        .replace(r#"(layer "F.Cu") (at 27 5 -90) (attr through_hole)"#,
            r#"(layer "B.Cu") (at 27 5 -90) (attr through_hole)"#)
        .replace(
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
            (padstack (mode custom) (layer "In1.Cu" (shape roundrect) (size 2 2.6) (roundrect_rratio 0.25))))"#);
    let input = dir.asset("stack-roundrect.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), None);
    let report = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], true, "{report}");
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(dir.project()).unwrap()).unwrap();
    let pad = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    assert_eq!(pad["side"], "bottom");
    let shape = &pad["layer_overrides"]["In1"]["geometry"]["shape"];
    assert_eq!(shape["size"], json!([2000, 2600]));
    assert_eq!(shape["corner_radius"], 500);
}

#[test]
fn kicad_stacked_trapezoid_keeps_delta_when_saved_and_reopened() {
    let dir = Workspace::new();
    let board = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .replace(r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)"#)
        .replace(r#"(layer "F.Cu") (at 27 5 -90) (attr through_hole)"#,
            r#"(layer "B.Cu") (at 27 5 -90) (attr through_hole)"#)
        .replace(
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
            (padstack (mode custom) (layer "In1.Cu" (shape trapezoid) (size 2.4 2.8) (rect_delta 0.2 0))))"#);
    let input = dir.asset("stack-trapezoid.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), None);
    let report = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], true, "{report}");
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(dir.project()).unwrap()).unwrap();
    let pad = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    assert_eq!(pad["side"], "bottom");
    let shape = &pad["layer_overrides"]["In1"]["geometry"]["shape"];
    assert_eq!(shape["size"], json!([2400, 2800]));
    assert_eq!(shape["trapezoid_delta"], json!([200, 0]));
    assert_eq!(shape["corner_radius"], 0);
    with_project(&dir.project(), false, |project| {
        assert_eq!(project.head(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn kicad_polygon_stack_keeps_the_notch_on_only_one_layer() {
    let dir = Workspace::new();
    let board = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .replace(r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
            r#"(0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal)"#)
        .replace(
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
            (padstack (mode custom) (layer "In1.Cu" (shape custom) (size 3.2 2.8)
              (options (anchor none))
              (primitives (gr_poly (pts (xy -1.6 -1.4) (xy 1.6 -1.4) (xy 1.6 -0.4)
                (xy 0.9 -0.4) (xy 0.9 0.4) (xy 1.6 0.4) (xy 1.6 1.4) (xy -1.6 1.4))
                (width 0) (fill yes))))))"#);
    let input = dir.asset("stack-notch.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), None);
    let report = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &input, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], true, "{report}");
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let bytes = fs::read(dir.project()).unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    let stack = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"]["layer_overrides"];
    assert_eq!(stack.as_object().unwrap().len(), 1);
    let polygon = stack["In1"]["geometry"]["shape"]["polygon"]
        .as_array()
        .unwrap();
    assert_eq!(polygon.len(), 8);
    assert!(polygon.contains(&json!([900, -400])) && polygon.contains(&json!([900, 400])));
}

#[test]
fn kicad_uniform_polygon_round_trips_with_a_contained_circular_anchor() {
    let dir = Workspace::new();
    let outline = json!([
        [-2, -1.5],
        [2, -1.5],
        [2, -0.4],
        [0.9, -0.4],
        [0.9, 0.4],
        [2, 0.4],
        [2, 1.5],
        [-2, 1.5]
    ]);
    let engine = Engine::new(dir.project(), Some(dir.0.join("artifacts")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,20]},
        {"op":"footprint","id":"POLY","revision":1,"description":"Notched pad","source":"test",
         "pads":{"1":{"at":[0,0],"shape":{"polygon":outline}}}},
        {"op":"place","id":"P1","part":"POLY","library_revision":1,"at":[10,10],"rotation":90,"side":"top"}
    ]})).unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let source = std::path::Path::new(exported["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(source).unwrap();
    assert!(text.contains("(options (anchor circle))"));
    assert!(text.contains("(size 0.001000 0.001000)"));
    let replay = dir.0.join("replayed.etch");
    Engine::new(&replay, None)
        .call("import", asset(0, "kicad_pcb", source, false))
        .unwrap();
    let pad = |path: &std::path::Path| -> Value {
        let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        saved["revisions"][1]["board"]["components"]["P1"]["pads"]["1"].clone()
    };
    let before = pad(&dir.project());
    let after = pad(&replay);
    for field in ["a", "b", "diameter", "shape"] {
        assert_eq!(before[field], after[field], "{field}");
    }
}

#[test]
fn kicad_grouped_stack_exports_and_reimports_named_lands() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), Some(dir.0.join("artifacts")));
    let replace = |layer: &str, diameter| {
        json!({
            "layer":layer,"land":{"mode":"replace","geometry":{"a":[10,10],"b":[10,10],"diameter":diameter}}
        })
    };
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,20]},
        {"op":"set_copper_layers","inner":["near","far"]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
        {"op":"set_pad_stack","pad":"J1.POS","overrides":[
            replace("near",2.1),replace("far",2.1),replace("bottom",2.4)
        ]}
    ]})).unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let source = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(source).unwrap();
    assert!(text.contains("(version 20241229)"));
    assert!(text.contains(
        r#"(padstack (mode front_inner_back) (layer "Inner" (shape circle) (size 2.1 2.1))"#
    ));
    let replay = dir.0.join("replayed.etch");
    Engine::new(&replay, None)
        .call("import", asset(0, "kicad_pcb", source, false))
        .unwrap();
    let saved =
        |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let source_json = saved(&dir.project());
    let destination = saved(&replay);
    let pad = |project: &Value| {
        project["revisions"][1]["board"]["components"]["J1"]["pads"]["POS"].clone()
    };
    for key in ["a", "b", "shape", "diameter", "drill", "layer_overrides"] {
        assert_eq!(pad(&source_json)[key], pad(&destination)[key], "{key}");
    }
}

#[test]
fn kicad_custom_stack_exports_and_reimports_distinct_named_lands() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), Some(dir.0.join("artifacts")));
    let replace = |layer: &str, diameter: f64| json!({"layer":layer,"land":{"mode":"replace","geometry":{"a":[10,10],"b":[10,10],"diameter":diameter}}});
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,20]},
        {"op":"set_copper_layers","inner":["near","mid_a","mid_b","far"]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
        {"op":"set_pad_stack","pad":"J1.POS","overrides":[
            replace("near",2.1),replace("mid_a",2.2),replace("mid_b",2.3),replace("far",2.1),replace("bottom",2.5)
        ]}
    ]})).unwrap();
    let exported = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let source = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(source).unwrap();
    assert!(text.contains("(version 20241229)"));
    assert!(text.contains("(padstack (mode custom)"));
    for layer in ["In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"] {
        assert!(
            text.contains(&format!(r#"(layer "{layer}""#)),
            "missing {layer}"
        );
    }
    for size in ["2.1 2.1", "2.2 2.2", "2.3 2.3", "2.5 2.5"] {
        assert!(text.contains(&format!("(size {size})")), "missing {size}");
    }
    let replay = dir.0.join("replayed.etch");
    Engine::new(&replay, None)
        .call("import", asset(0, "kicad_pcb", source, false))
        .unwrap();
    let saved =
        |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let source_json = saved(&dir.project());
    let destination = saved(&replay);
    let source_pad = &source_json["revisions"][1]["board"]["components"]["J1"]["pads"]["POS"];
    let replay_pad = &destination["revisions"][1]["board"]["components"]["J1"]["pads"]["POS"];
    for key in ["a", "b", "shape", "diameter", "drill"] {
        assert_eq!(source_pad[key], replay_pad[key], "{key}");
    }
    let source_stack = &source_pad["layer_overrides"];
    let replay_stack = &replay_pad["layer_overrides"];
    for (layer, diameter) in [
        ("near", 2100),
        ("mid_a", 2200),
        ("mid_b", 2300),
        ("far", 2100),
        ("bottom", 2500),
    ] {
        assert_eq!(source_stack[layer]["geometry"]["diameter"], diameter);
        assert_eq!(replay_stack[layer]["geometry"]["diameter"], diameter);
    }

    // A second export without overrides keeps the existing uniform file version.
    let uniform_dir = Workspace::new();
    let uniform_engine = Engine::new(uniform_dir.project(), None);
    uniform_engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,20]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}
    ]})).unwrap();
    let uniform = uniform_engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let uniform_text = fs::read_to_string(uniform["kicad_pcb"].as_str().unwrap()).unwrap();
    assert!(uniform_text.contains("(version 20240108)"));
    assert!(!uniform_text.contains("(padstack"));
}

#[test]
fn kicad_single_face_mask_aperture_uses_pad_margin_over_footprint_default() {
    let dir = Workspace::new();
    let board = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .replace(r#"(layer "F.Cu") (at 27 5 -90) (attr through_hole)"#,
            r#"(layer "F.Cu") (at 27 5 -90) (attr through_hole) (solder_mask_margin 0.04)"#)
        .replace(
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
            r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "F.Mask")
            (solder_mask_margin 0.13))"#,
        );
    let input = dir.asset("single-mask.kicad_pcb", &board);
    let engine = Engine::new(dir.project(), Some(dir.0.join("artifacts")));
    engine
        .call("import", asset(0, "kicad_pcb", &input, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(dir.project()).unwrap()).unwrap();
    let pad = &saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    assert_eq!(pad["aperture_defaults"]["mask_expansion"], 130);
    assert_eq!(pad["aperture_defaults"]["mask_enabled_top"], true);
    assert_eq!(pad["aperture_defaults"]["mask_enabled_bottom"], false);
    assert_eq!(saved["format"], 12);
    for (side, expected) in [("top", Some("0.98")), ("bottom", None)] {
        let mask = engine
            .call("export", json!({"revision":1,"format":"mask","side":side}))
            .unwrap();
        let text = fs::read_to_string(mask["svg"].as_str().unwrap()).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let circle = doc
            .descendants()
            .find(|node| node.attribute("data-item") == Some("J1.2"));
        assert_eq!(circle.and_then(|node| node.attribute("r")), expected);
    }
    let export = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let path = Path::new(export["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(r#"(layers "*.Cu" "F.Mask") (solder_mask_margin 0.13)"#));
    let replay = dir.0.join("single-mask-replay.etch");
    Engine::new(&replay, None)
        .call("import", asset(0, "kicad_pcb", path, false))
        .unwrap();
    let reopened: Value = serde_json::from_slice(&fs::read(replay).unwrap()).unwrap();
    assert_eq!(
        reopened["revisions"][1]["board"]["components"]["J1"]["pads"]["2"]["aperture_defaults"],
        pad["aperture_defaults"]
    );

    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"pad_apertures","pad":"J1.2","settings":{
                "mask_enabled":true,"mask_expansion_top":0.1,"mask_expansion_bottom":0.2
            }}]}),
        )
        .unwrap();
    let error = engine
        .call("export", json!({"revision":2,"format":"kicad_pcb"}))
        .unwrap_err();
    assert!(error.to_string().contains("J1.2"));
    assert!(
        error
            .to_string()
            .contains("different front and back mask margins")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}

#[test]
fn kicad_pad_functions_distinguish_fabrication_loss_from_metadata() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    for (property, ready) in [
        ("pad_prop_fiducial_loc", true),
        ("pad_prop_testpoint", true),
        ("pad_prop_bga", true),
        ("pad_prop_castellated", false),
        ("pad_prop_mechanical", false),
        ("pad_prop_heatsink", false),
        ("pad_prop_future", false),
    ] {
        let input = dir.asset(
            &format!("{property}.kicad_mod"),
            &format!(
                r#"(footprint "FUNC" (pad "1" smd circle (at 0 0) (size 1.8 1.8)
                (layers "F.Cu" "F.Mask") (property {property})))"#
            ),
        );
        let report = report::read(
            engine
                .call("import", asset(0, "kicad", &input, true))
                .unwrap(),
        );
        assert_eq!(report["ready"], ready, "{report}");
        let bucket = if ready {
            "omissions"
        } else {
            "unsupported_geometry"
        };
        assert!(
            report["preview"][bucket].to_string().contains(property),
            "{report}"
        );
        if !ready {
            assert!(
                engine
                    .call("import", asset(0, "kicad", &input, false))
                    .is_err()
            );
        }
        assert!(!dir.project().exists());
    }
}

#[test]
fn kicad_clearance_preview_names_pad_and_inherited_values() {
    let dir = Workspace::new();
    let source = dir.asset(
        "clearance.kicad_mod",
        r#"(footprint "CLEARANCE" (clearance 0.2)
        (pad "1" smd circle (at 0 0) (size 1.8 1.8) (layers "F.Cu" "F.Mask")
            (clearance 0.35))
        (pad "2" smd circle (at 3 0) (size 1.8 1.8) (layers "F.Cu" "F.Mask")))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let report = report::read(
        engine
            .call("import", asset(0, "kicad", &source, true))
            .unwrap(),
    );
    assert_eq!(report["ready"], false);
    let diagnostics = report["preview"]["unsupported_geometry"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics[0]
            .as_str()
            .unwrap()
            .contains(r#"pad #1 "1": clearance override: pad 350 µm, footprint 200 µm"#),
        "{report}"
    );
    assert!(
        diagnostics[1]
            .as_str()
            .unwrap()
            .contains(r#"pad #2 "2": clearance override: pad unset, footprint 200 µm"#),
        "{report}"
    );
    assert!(
        engine
            .call("import", asset(0, "kicad", &source, false))
            .is_err()
    );
    assert!(!dir.project().exists());
}

#[test]
fn standalone_and_board_kicad_padstacks_match_with_selected_stackup() {
    let dir = Workspace::new();
    let project = dir.project();
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[30,20]},
                {"op":"set_copper_layers","inner":["near","mid_a","mid_b","far"]}
            ]}),
        )
        .unwrap();

    let footprint = dir.asset(
        "stack.kicad_mod",
        r#"
      (footprint "STACK" (version 20241229) (generator pcbnew) (layer "F.Cu")
        (pad "1" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
          (padstack (mode front_inner_back)
            (layer "Inner" (shape circle) (size 2.3 2.3))
            (layer "B.Cu" (shape rect) (size 2.6 2.8)))))
    "#,
    );
    engine
        .call("import", asset(1, "kicad", &footprint, false))
        .unwrap();
    engine.call("apply", json!({"revision":2,"edits":[
        {"op":"place","id":"F1","part":"STACK","library_revision":1,"at":[27,5],"rotation":90,"side":"top"}
    ]})).unwrap();

    let original = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let board_source = original
        .replace(r#"(0 "F.Cu" signal) (31 "B.Cu" signal)"#,
                 r#"(0 "F.Cu" signal) (1 "In1.Cu" signal "near") (2 "In2.Cu" signal "mid_a") (3 "In3.Cu" signal "mid_b") (4 "In4.Cu" signal "far") (31 "B.Cu" signal)"#)
        .replace(r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask"))"#,
                 r#"(pad "2" thru_hole circle (at 4 0) (size 1.7 1.7) (drill 0.9) (layers "*.Cu" "*.Mask")
                   (padstack (mode front_inner_back)
                     (layer "Inner" (shape circle) (size 2.3 2.3))
                     (layer "B.Cu" (shape rect) (size 2.6 2.8))))"#);
    let board_path = dir.asset("board-stack.kicad_pcb", &board_source);
    let board_project = dir.0.join("board-source.etch");
    Engine::new(&board_project, None)
        .call("import", asset(0, "kicad_pcb", &board_path, false))
        .unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    let board_saved: Value = serde_json::from_slice(&fs::read(&board_project).unwrap()).unwrap();
    let placed = &saved["revisions"][3]["board"]["components"]["F1"]["pads"]["1"];
    let imported = &board_saved["revisions"][1]["board"]["components"]["J1"]["pads"]["2"];
    for key in ["a", "b", "diameter", "drill", "layer_overrides"] {
        assert_eq!(
            placed[key], imported[key],
            "{key}\nplaced={}\nimported={}",
            placed[key], imported[key]
        );
    }
    assert_eq!(placed["layer_overrides"].as_object().unwrap().len(), 5);
    for name in ["near", "mid_a", "mid_b", "far"] {
        assert_eq!(
            placed["layer_overrides"][name],
            imported["layer_overrides"][name]
        );
    }
    assert_eq!(
        placed["layer_overrides"]["bottom"],
        imported["layer_overrides"]["bottom"]
    );
}

#[test]
#[ignore = "requires KiCad CLI 9.0.2; set KICAD_CLI if it is not on PATH"]
fn kicad_9_0_2_plots_each_exported_pad_stack_land() {
    use gerber_parser::gerber_types::{
        Aperture, Command as Gerber, DCode, FunctionCode, Operation,
    };
    use std::io::BufReader;

    let executable = std::env::var_os("KICAD_CLI").unwrap_or_else(|| "kicad-cli".into());
    let version = Command::new(&executable)
        .arg("version")
        .output()
        .unwrap_or_else(|error| panic!("could not run KiCad CLI 9.0.2 at {executable:?}: {error}"));
    assert!(
        version.status.success(),
        "{}",
        String::from_utf8_lossy(&version.stderr)
    );
    let version = String::from_utf8(version.stdout).unwrap();
    assert_eq!(
        version.trim().split(['-', '+']).next(),
        Some("9.0.2"),
        "KiCad CLI version: {version}"
    );

    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), Some(dir.0.join("etchline")));
    let replace = |layer, diameter| {
        json!({
            "layer":layer,"land":{"mode":"replace","geometry":{"a":[10,10],"b":[10,10],"diameter":diameter}}
        })
    };
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,20]},
        {"op":"set_copper_layers","inner":["wide","wider"]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
        {"op":"set_pad_stack","pad":"J1.POS","overrides":[replace("wide",2.1),replace("wider",2.3),replace("bottom",2.5)]}
    ]})).unwrap();
    let result = engine
        .call("export", json!({"format":"kicad_pcb"}))
        .unwrap();
    let output = dir.0.join("kicad-gerber");
    fs::create_dir(&output).unwrap();
    let plotted = Command::new(&executable)
        .args([
            "pcb",
            "export",
            "gerbers",
            "--layers",
            "F.Cu,In1.Cu,In2.Cu,B.Cu",
            "--output",
        ])
        .arg(&output)
        .arg(result["kicad_pcb"].as_str().unwrap())
        .output()
        .unwrap();
    assert!(
        plotted.status.success(),
        "{}
{}",
        String::from_utf8_lossy(&plotted.stdout),
        String::from_utf8_lossy(&plotted.stderr)
    );
    let plots: Vec<_> = fs::read_dir(output)
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    for (layer, mut expected) in [
        (1, vec![1600, 1600]),
        (2, vec![1600, 2100]),
        (3, vec![1600, 2300]),
        (4, vec![1600, 2500]),
    ] {
        let function = format!("%TF.FileFunction,Copper,L{layer},");
        let plot = plots
            .iter()
            .find(|text| text.contains(&function))
            .unwrap_or_else(|| panic!("missing {function}"));
        let parsed = gerber_parser::parse(BufReader::new(plot.as_bytes())).unwrap();
        assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
        let mut aperture = None;
        let mut flashes = Vec::new();
        for item in parsed.commands() {
            match item {
                Gerber::FunctionCode(FunctionCode::DCode(DCode::SelectAperture(code))) => {
                    aperture = Some(*code);
                }
                Gerber::FunctionCode(FunctionCode::DCode(DCode::Operation(Operation::Flash(
                    _,
                )))) => {
                    let Aperture::Circle(circle) = &parsed.apertures[&aperture.unwrap()] else {
                        panic!("expected circular flash on L{layer}");
                    };
                    flashes.push((circle.diameter * 1000.0).round() as i32);
                }
                _ => {}
            }
        }
        flashes.sort_unstable();
        expected.sort_unstable();
        assert_eq!(flashes, expected, "copper layer {layer}");
    }
}

#[test]
fn kicad_export_emits_only_selected_layers_for_scoped_keepout() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), Some(dir.0.join("artifacts")));
    let restrictions =
        json!({"tracks":false,"vias":true,"pads":false,"pours":true,"components":false});
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"set_copper_layers","inner":["signal","plane"]},
                {"op":"keepout","id":"signal-ban","min":[2,2],"max":[8,8],"layers":["signal","top"],
                 "restrictions":restrictions}
            ]}),
        )
        .unwrap();
    let export = engine
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    let path = Path::new(export["kicad_pcb"].as_str().unwrap());
    let text = fs::read_to_string(path).unwrap();
    let zones: Vec<_> = text
        .lines()
        .filter(|line| line.contains("(keepout "))
        .collect();
    assert_eq!(zones.len(), 2, "{zones:#?}");
    assert!(zones[0].contains(r#"(layer "F.Cu")"#), "{}", zones[0]);
    assert!(zones[1].contains(r#"(layer "In1.Cu")"#), "{}", zones[1]);
    assert!(zones.iter().all(|zone| zone.contains(
        "(keepout (tracks allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))"
    )));
    let destination = dir.0.join("round-trip.etch");
    Engine::new(&destination, None)
        .call("import", asset(0, "kicad_pcb", path, false))
        .unwrap();
    with_project(&destination, false, |project| {
        let board = project.board(1)?;
        assert_eq!(board.keepouts.len(), 1);
        let keepout = board.keepouts.values().next().unwrap();
        assert_eq!(
            keepout.layer_names(),
            Some(["signal".to_owned(), "top".to_owned()].as_slice())
        );
        assert_eq!(
            serde_json::to_value(keepout.restrictions()).unwrap(),
            restrictions
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn board_model_options_validate_named_roots_before_import() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    let fixture = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let mut request = asset(0, "kicad_pcb", fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"LIB","path":dir.0}]});
    assert!(engine.call("import", request.clone()).is_ok());
    request["options"]["model_roots"] =
        json!([{"alias":"LIB","path":dir.0},{"alias":"LIB","path":dir.0}]);
    let duplicate = report::read(engine.call("import", request.clone()).unwrap());
    assert!(!duplicate["ready"].as_bool().unwrap());
    assert!(
        duplicate["preview"]["errors"][0]
            .as_str()
            .unwrap()
            .contains("duplicate model root")
    );
    request["options"]["model_roots"] = json!([{"alias":"LIB","path":""}]);
    let empty = report::read(engine.call("import", request).unwrap());
    assert!(!empty["ready"].as_bool().unwrap());
    assert!(
        empty["preview"]["errors"][0]
            .as_str()
            .unwrap()
            .contains("needs a directory path")
    );
    assert!(!dir.project().exists());
}

fn board_with_models(dir: &Workspace, refs: &[&str]) -> std::path::PathBuf {
    let source = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let models = refs
        .iter()
        .map(|value| format!(" (model \"{value}\")"))
        .collect::<String>();
    dir.asset(
        "board-model-options.kicad_pcb",
        &source.replacen(
            "(footprint \"Fixture:Resistor\"",
            &format!("(footprint \"Fixture:Resistor\"{models}"),
            1,
        ),
    )
}

#[test]
fn opt_in_model_paths_reject_traversal_and_empty_components() {
    let dir = Workspace::new();
    let fixture = board_with_models(&dir, &["../outside.json", "./pkg//asset.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let fallbacks = result["preview"]["fallbacks"].as_array().unwrap();
    assert_eq!(
        fallbacks
            .iter()
            .filter(|value| value["reason"]
                .as_str()
                .unwrap()
                .contains("empty or parent"))
            .count(),
        2
    );
}

#[cfg(unix)]
#[test]
fn opted_in_model_symlinks_must_stay_under_their_named_root() {
    let dir = Workspace::new();
    let local = dir.0.join("models");
    fs::create_dir(&local).unwrap();
    let outside = dir.asset("outside.json", "{}");
    std::os::unix::fs::symlink(outside, local.join("escape.json")).unwrap();
    let fixture = board_with_models(&dir, &["escape.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":local}]});
    let reply = report::read(engine.call("import", request).unwrap());
    assert!(
        reply["preview"]["fallbacks"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("outside its configured directory")
    );
}

#[test]
fn opted_in_model_references_never_resolve_urls_or_network_shares() {
    let dir = Workspace::new();
    let fixture = board_with_models(
        &dir,
        &[
            "https://example.invalid/model.json",
            "//server/share/model.json",
            "file:///model.json",
        ],
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let reply = report::read(engine.call("import", request).unwrap());
    let fallbacks = reply["preview"]["fallbacks"].as_array().unwrap();
    assert_eq!(
        fallbacks
            .iter()
            .filter(|item| item["reason"]
                .as_str()
                .unwrap()
                .starts_with("remote model reference"))
            .count(),
        3
    );
}

#[test]
fn kicad_variables_only_resolve_explicitly_configured_aliases() {
    let dir = Workspace::new();
    let model = dir.asset("mesh.json", "{}");
    assert!(model.is_file());
    let configured = "${KICAD9_3DMODEL_DIR}/mesh.json";
    let unconfigured = "${PATH}/mesh.json";
    let fixture = board_with_models(&dir, &[configured, unconfigured]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"KICAD9_3DMODEL_DIR","path":dir.0}]});
    let imported = report::read(engine.call("import", request).unwrap());
    let reasons = imported["preview"]["fallbacks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| record["reason"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(reasons.iter().any(|reason| reason.contains(configured)));
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("no configured model root PATH"))
    );
    assert!(
        !reasons
            .iter()
            .any(|reason| reason.contains("no configured model root KICAD9"))
    );
}

#[test]
fn opted_in_native_models_are_bounded_before_json_decoding() {
    let dir = Workspace::new();
    let oversize = dir.0.join("big.json");
    fs::File::create(oversize)
        .unwrap()
        .set_len(2 * 1024 * 1024 + 1)
        .unwrap();
    dir.asset("unsupported.step", "not a native mesh");
    let fixture = board_with_models(&dir, &["big.json", "unsupported.step"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let details = result["preview"]["fallbacks"].as_array().unwrap();
    assert!(details.iter().any(|entry| {
        entry["reason"]
            .as_str()
            .unwrap()
            .contains("model exceeds 2 MiB")
    }));
    assert!(details.iter().any(|entry| {
        entry["reason"]
            .as_str()
            .unwrap()
            .contains("unsupported model file type")
    }));
}

#[test]
fn invalid_native_model_coordinates_report_the_asset_and_triangle_index() {
    let dir = Workspace::new();
    dir.asset(
        "triangles.json",
        r#"{"units":"um","triangles":[[[0,0,0],[10,0,0],[0,10,1]],[[0,0,-2],[2,0,0],[0,2,0]]]}"#,
    );
    let fixture = board_with_models(&dir, &["triangles.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let error = result["preview"]["fallbacks"][0]["reason"]
        .as_str()
        .unwrap();
    assert!(
        error.contains("triangles.json") && error.contains("triangle 2"),
        "{error}"
    );
}

#[test]
fn imported_native_models_share_a_content_budget_across_repeated_references() {
    let dir = Workspace::new();
    let mut names = vec!["mesh-0.json".to_owned(); 10];
    for index in 0..9 {
        let name = format!("mesh-{index}.json");
        let mut bytes = br#"{"units":"um","triangles":[[[0,0,0],[100,0,0],[0,100,25]]]}"#.to_vec();
        bytes.resize(2 * 1024 * 1024 - index, b' ');
        fs::write(dir.0.join(&name), bytes).unwrap();
        if index > 0 {
            names.push(name);
        }
    }
    let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
    let fixture = board_with_models(&dir, &refs);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let problems = result["preview"]["fallbacks"].as_array().unwrap();
    assert_eq!(
        result["preview"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|object| object["kind"] == "component_model")
            .count(),
        17
    );
    assert!(
        problems.last().unwrap()["reason"]
            .as_str()
            .unwrap()
            .contains("16 MiB aggregate")
    );
}

#[test]
fn downgrade_preview_lists_the_imported_asset_and_checkpoints_requiring_it() {
    let dir = Workspace::new();
    let mesh = include_str!("../fixtures/library/uart-wire-model.json");
    dir.asset("mesh.json", mesh);
    let fixture = board_with_models(&dir, &["mesh.json"]);
    let project = dir.project();
    let engine = Engine::new(&project, None);
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":0,"name":"empty"}),
        )
        .unwrap();
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":1,"name":"assembly"}),
        )
        .unwrap();
    let original = fs::read(&project).unwrap();
    let report = engine
        .call("tx", json!({"action":"conversion_preview","format":25}))
        .unwrap();
    assert_eq!(report["compatible"], false);
    assert_eq!(report["minimum_format"], 26);
    assert_eq!(
        report["blocking_features"],
        json!([{"format":26,"feature":"imported_models","revisions":[1]}])
    );
    let saved: Value = serde_json::from_slice(&original).unwrap();
    let digest = saved["revisions"][1]["board"]["imported_models"]["assets"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap();
    assert_eq!(
        report["blocking_assets"],
        json!([{"kind":"imported_model","digest":digest,"format":26,"revisions":[1]}])
    );
    assert_eq!(
        report["blocking_checkpoints"],
        json!([{"name":"assembly","revision":1,"blocking_revisions":[1]}])
    );
    assert_eq!(
        engine
            .call("tx", json!({"action":"conversion_preview","format":26}))
            .unwrap()["compatible"],
        true
    );
    assert_eq!(fs::read(project).unwrap(), original);
}

#[test]
fn imported_model_blobs_deduplicate_and_reopen_after_source_removal() {
    let dir = Workspace::new();
    let mesh = include_str!("../fixtures/library/uart-wire-model.json");
    let first = dir.asset("mesh.json", mesh);
    let second = dir.asset("copy.json", mesh);
    let fixture = board_with_models(&dir, &["mesh.json", "copy.json"]);
    let path = dir.project();
    let engine = Engine::new(&path, None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    fs::remove_file(first).unwrap();
    fs::remove_file(second).unwrap();
    fs::remove_file(fixture).unwrap();
    let project: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(project["format"], 26);
    let models = &project["revisions"][1]["board"]["imported_models"];
    let assets = models["assets"].as_object().unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(assets.values().next().unwrap(), mesh);
    assert_eq!(models["attachments"]["R1"].as_array().unwrap().len(), 2);
    assert!(!models.to_string().contains(dir.0.to_str().unwrap()));
    assert_eq!(
        Engine::new(&path, None)
            .call("tx", json!({"action":"status"}))
            .unwrap()["revision"],
        1
    );
}

#[test]
fn damaged_or_missing_embedded_model_assets_are_rejected_on_project_load() {
    let dir = Workspace::new();
    dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_models(&dir, &["mesh.json"]);
    let path = dir.project();
    let engine = Engine::new(&path, None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let intact: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (name, damage, expected) in [
        ("missing.etch", None, "missing imported model bytes"),
        (
            "altered.etch",
            Some("altered"),
            "invalid imported model bytes",
        ),
    ] {
        let mut copy = intact.clone();
        let assets = copy["revisions"][1]["board"]["imported_models"]["assets"]
            .as_object_mut()
            .unwrap();
        if let Some(text) = damage {
            *assets.values_mut().next().unwrap() = json!(text);
        } else {
            assets.clear();
        }
        let damaged = dir.asset(name, &serde_json::to_string(&copy).unwrap());
        let error = Engine::new(&damaged, None)
            .call("tx", json!({"action":"status"}))
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn publishing_imported_mesh_preserves_embedded_and_packed_content_identity() {
    use etchline::library::Catalog;
    let dir = Workspace::new();
    let model = dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_models(&dir, &["mesh.json"]);
    let catalog = dir.0.join("models-catalog.json");
    let path = dir.project();
    let engine = Engine::new(&path, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    fs::remove_file(model).unwrap();
    let state: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let embedded =
        &state["revisions"][1]["board"]["imported_models"]["attachments"]["R1"][0]["model"];
    let key = json!({"namespace":"imported","part":"RESISTOR-MODEL","revision":1});
    engine
        .call(
            "library",
            json!({"action":"publish","catalog":0,"revision":1,"component":"R1","key":key}),
        )
        .unwrap();
    let pack = dir.0.join("portable.zip");
    engine
        .call(
            "library",
            json!({"action":"export_pack","catalog":0,"path":pack,"parts":[key]}),
        )
        .unwrap();
    let imported = Catalog::read_pack(&pack).unwrap();
    assert_eq!(
        serde_json::to_value(imported.parts()[0].model.as_ref().unwrap()).unwrap(),
        *embedded
    );
}

fn board_with_model_transforms(dir: &Workspace, entries: &str) -> std::path::PathBuf {
    let source = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    dir.asset(
        "board-model-transforms.kicad_pcb",
        &source.replacen(
            "(footprint \"Fixture:Resistor\"",
            &format!("(footprint \"Fixture:Resistor\" {entries}"),
            1,
        ),
    )
}

#[test]
fn kicad_model_offsets_support_millimeters_and_legacy_inches() {
    let dir = Workspace::new();
    dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_model_transforms(
        &dir,
        r#"(model "mesh.json" (offset (xyz .125 -0.2 .05)))
        (model "mesh.json" (at (xyz 0.01 -0.02 0.03)))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let offsets = result["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "component_model")
        .map(|item| item["transform"]["offset_um"].clone())
        .collect::<Vec<_>>();
    assert_eq!(offsets, vec![json!([125, 200, 50]), json!([254, 508, 762])]);
}

#[test]
fn kicad_model_scale_accepts_positive_factors_and_rejects_reflections() {
    let dir = Workspace::new();
    dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_model_transforms(
        &dir,
        r#"(model "mesh.json" (scale (xyz 1.25 .9 2)))
        (model "mesh.json" (scale (xyz 1 -1 1))) (model "mesh.json" (scale (xyz 0 1 1)))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let result = report::read(engine.call("import", request).unwrap());
    let models = result["preview"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "component_model")
        .collect::<Vec<_>>();
    assert_eq!(models.len(), 1);
    assert_eq!(
        models[0]["transform"]["scale_ppm"],
        json!([1250000, 900000, 2000000])
    );
    assert_eq!(
        result["preview"]["fallbacks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["reason"]
                .as_str()
                .unwrap()
                .contains("model scale must be positive"))
            .count(),
        2
    );
}

#[test]
fn opted_in_model_preview_distinguishes_usable_missing_and_unsupported_assets() {
    let dir = Workspace::new();
    dir.asset(
        "usable.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    dir.asset("unsupported.wrl", "not native model JSON");
    let fixture = board_with_models(&dir, &["usable.json", "missing.json", "unsupported.wrl"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, true);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let reply = report::read(engine.call("import", request).unwrap());
    let states = reply["preview"]["component_models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["status"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(states, ["usable", "missing", "unsupported"]);
    assert!(!dir.project().exists());
}

#[test]
fn native_model_board_import_commits_identical_projects_over_cli_and_mcp() {
    let dir = Workspace::new();
    dir.asset(
        "asset.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_models(&dir, &["asset.json"]);
    let roots = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    let options = dir.asset("models.json", &serde_json::to_string(&roots).unwrap());
    let cli_path = dir.0.join("cli.etch");
    let mcp_path = dir.0.join("mcp.etch");
    let cli = Command::new(BIN)
        .args([
            "import",
            cli_path.to_str().unwrap(),
            "0",
            "kicad-pcb",
            fixture.to_str().unwrap(),
            "--options",
            options.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let mut mcp = mcp::Session::spawn(BIN, &mcp_path, &dir.0.join("model-mcp"), None);
    mcp.tool(
        "import",
        json!({"revision":0,"format":"kicad_pcb","path":fixture,"options":roots}),
    );
    mcp.close();
    assert_eq!(fs::read(cli_path).unwrap(), fs::read(mcp_path).unwrap());
}

#[test]
fn imported_projects_with_embedded_assets_move_without_original_directories() {
    let source = Workspace::new();
    let mesh = include_str!("../fixtures/library/uart-wire-model.json");
    source.asset("portable.json", mesh);
    let fixture = board_with_models(&source, &["portable.json"]);
    let engine = Engine::new(source.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":source.0}]});
    engine.call("import", request).unwrap();
    let bytes = fs::read(source.project()).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains(source.0.to_str().unwrap()));
    let destination = Workspace::new();
    fs::write(destination.project(), bytes).unwrap();
    drop(engine);
    drop(source);
    let reopened = Engine::new(destination.project(), None);
    assert_eq!(
        reopened.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
    let json: Value = serde_json::from_slice(&fs::read(destination.project()).unwrap()).unwrap();
    let assets = json["revisions"][1]["board"]["imported_models"]["assets"]
        .as_object()
        .unwrap();
    assert_eq!(assets.values().next().unwrap(), mesh);
}

#[test]
fn engineering_scene_resolves_imported_models_by_reference_and_digest() {
    let dir = Workspace::new();
    dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_models(&dir, &["mesh.json", "mesh.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let response = engine.call("export", json!({"format":"glb"})).unwrap();
    let result = report::read(response.clone());
    let digests = result["imported_component_models"]["R1"]
        .as_array()
        .unwrap();
    assert_eq!(digests.len(), 2);
    assert_eq!(digests[0], digests[1]);
    assert_eq!(result["exact_component_models"], json!(["R1"]));
    let gltf = gltf::Gltf::open(response["glb"].as_str().unwrap()).unwrap();
    let names = gltf
        .nodes()
        .filter_map(|node| node.name())
        .collect::<Vec<_>>();
    assert!(names.contains(&"top/body/R1"));
    assert!(names.contains(&"top/body/R1/2"));
}

#[test]
fn repeated_native_models_share_one_glb_mesh_and_keep_distinct_node_transforms() {
    let dir = Workspace::new();
    dir.asset(
        "mesh.json",
        include_str!("../fixtures/library/uart-wire-model.json"),
    );
    let fixture = board_with_model_transforms(
        &dir,
        r#"(model "mesh.json" (offset (xyz 0 0 .1)))
        (model "mesh.json" (offset (xyz 0 0 .4)))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let exported = engine.call("export", json!({"format":"glb"})).unwrap();
    let gltf = gltf::Gltf::open(exported["glb"].as_str().unwrap()).unwrap();
    let a = gltf
        .nodes()
        .find(|node| node.name() == Some("top/body/R1"))
        .unwrap();
    let b = gltf
        .nodes()
        .find(|node| node.name() == Some("top/body/R1/2"))
        .unwrap();
    assert_eq!(a.mesh().unwrap().index(), b.mesh().unwrap().index());
    assert_eq!(a.mesh().unwrap().primitives().count(), 1);
    let delta = b.transform().matrix()[3][1] - a.transform().matrix()[3][1];
    assert!((delta - 0.0003).abs() < 1e-7, "{delta}");
}

#[test]
fn v2_model_normals_and_nonuniform_scale_remain_in_the_glb() {
    let dir = Workspace::new();
    let n = std::f64::consts::FRAC_1_SQRT_2;
    let mesh = json!({"version":2,"units":"um","source":"Etchline normal fixture","license":"CC0-1.0",
        "origin_um":[0,0,0],"rotation_deg":[0,0,0],
        "materials":[{"name":"fixture material","color":[0.4,0.4,0.4,1],"metallic":0,"roughness":0.5}],
        "faces":[{"points":[[0,0,0],[1000,0,0],[0,1000,1000]],"material":0,"normals":[[0,-n,n],[0,-n,n],[0,-n,n]]}]});
    dir.asset("normal.json", &mesh.to_string());
    let fixture =
        board_with_model_transforms(&dir, r#"(model "normal.json" (scale (xyz 2 1 .5)))"#);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let exported = engine.call("export", json!({"format":"glb"})).unwrap();
    let gltf = gltf::Gltf::open(exported["glb"].as_str().unwrap()).unwrap();
    let node = gltf
        .nodes()
        .find(|node| node.name() == Some("top/body/R1"))
        .unwrap();
    let primitive = node.mesh().unwrap().primitives().next().unwrap();
    let read = primitive.reader(|_| gltf.blob.as_deref());
    let normal = read.read_normals().unwrap().next().unwrap();
    assert!((normal[1] - n as f32).abs() < 1e-6);
    assert!((normal[2] + n as f32).abs() < 1e-6);
    let matrix = node.transform().matrix();
    assert_eq!(matrix[1][1], 0.5);
    let scaled = [
        f64::from(normal[1] / matrix[1][1]),
        f64::from(normal[2] / matrix[2][2]),
    ];
    assert!((scaled[0] / scaled[0].hypot(scaled[1]) - 2.0 / 5.0_f64.sqrt()).abs() < 1e-6);
}

#[test]
fn assembly_export_reports_missing_imported_assets_by_component_reference() {
    let dir = Workspace::new();
    let fixture = board_with_models(&dir, &["missing.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let result = report::read(engine.call("export", json!({"format":"glb"})).unwrap());
    assert_eq!(result["imported_model_omissions"]["R1"], json!(["missing"]));
    assert!(
        result["missing_component_models"]
            .as_array()
            .unwrap()
            .contains(&json!("R1"))
    );
}

#[test]
fn step_emits_a_closed_faceted_model_alongside_the_substrate() {
    let dir = Workspace::new();
    dir.asset(
        "tetrahedron.json",
        r#"{"units":"um","triangles":[
        [[0,0,0],[0,600,0],[500,0,0]],[[0,0,0],[500,0,0],[0,0,700]],
        [[500,0,0],[0,600,0],[0,0,700]],[[0,600,0],[0,0,0],[0,0,700]]
    ]}"#,
    );
    let fixture = board_with_models(&dir, &["tetrahedron.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let exported = engine
        .call("export", json!({"format":"step","experimental":true}))
        .unwrap();
    let contents = fs::read_to_string(exported["step"].as_str().unwrap()).unwrap();
    let find_entity = |id: &str| {
        contents
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{id}=")))
            .unwrap()
    };
    let body = contents
        .lines()
        .find(|line| line.contains("MANIFOLD_SOLID_BREP('Model R1'"))
        .unwrap();
    let start = body.rfind('#').unwrap();
    let id = body[start..].trim_end_matches(");");
    let shell = find_entity(id);
    let faces = shell
        .split_once('(')
        .unwrap()
        .1
        .split_once('(')
        .unwrap()
        .1
        .trim_end_matches("));");
    assert_eq!(faces.split(',').count(), 4);
    for id in faces.split(',') {
        assert!(find_entity(id).starts_with("ADVANCED_FACE("));
    }
    assert!(contents.contains("MANIFOLD_SOLID_BREP('Board'"));
}

#[test]
fn step_retains_the_board_when_an_imported_model_shell_is_open() {
    let dir = Workspace::new();
    dir.asset(
        "open.json",
        r#"{"units":"um","triangles":[[[0,0,0],[100,0,0],[0,100,25]]]}"#,
    );
    let fixture = board_with_models(&dir, &["open.json"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let output = engine
        .call("export", json!({"format":"step","experimental":true}))
        .unwrap();
    assert_eq!(output["omitted_step_component_models"], json!(["R1"]));
    assert!(
        output["step_model_diagnostics"]["R1"]
            .as_str()
            .unwrap()
            .contains("at least four")
    );
    let contents = fs::read_to_string(output["step"].as_str().unwrap()).unwrap();
    assert!(contents.contains("MANIFOLD_SOLID_BREP('Board'"));
    assert!(!contents.contains("MANIFOLD_SOLID_BREP('Model R1'"));
}

#[test]
fn mirrored_model_extents_match_between_glb_and_step_frames() {
    let dir = Workspace::new();
    dir.asset(
        "mirror.json",
        r#"{"units":"um","triangles":[
        [[0,0,0],[0,600,0],[500,0,0]],[[0,0,0],[500,0,0],[0,0,700]],
        [[500,0,0],[0,600,0],[0,0,700]],[[0,600,0],[0,0,0],[0,0,700]]
    ]}"#,
    );
    let original = board_with_model_transforms(
        &dir,
        r#"(model "mirror.json" (offset (xyz .25 -.15 .4)) (rotate (xyz 0 0 30)))"#,
    );
    let text = fs::read_to_string(&original).unwrap();
    let start = text.find("(footprint \"Fixture:Resistor\"").unwrap();
    let next = text[start + 1..]
        .find("(footprint ")
        .map_or(text.len(), |index| start + 1 + index);
    let tail = text[start..next]
        .replace("F.Cu", "B.Cu")
        .replace("F.Paste", "B.Paste")
        .replace("F.Mask", "B.Mask");
    let mut mirrored = text;
    mirrored.replace_range(start..next, &tail);
    let source = dir.asset("mirrored.kicad_pcb", &mirrored);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &source, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();

    let glb = engine.call("export", json!({"format":"glb"})).unwrap();
    let doc = gltf::Gltf::open(glb["glb"].as_str().unwrap()).unwrap();
    let node = doc
        .nodes()
        .find(|node| node.name() == Some("bottom/body/R1"))
        .unwrap();
    let matrix = node.transform().matrix();
    let primitive = node.mesh().unwrap().primitives().next().unwrap();
    let read = primitive.reader(|_| doc.blob.as_deref());
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for vertex in read.read_positions().unwrap() {
        let world: [f64; 3] = std::array::from_fn(|axis| {
            f64::from(matrix[3][axis])
                + (0..3)
                    .map(|n| f64::from(matrix[n][axis]) * f64::from(vertex[n]))
                    .sum::<f64>()
        });
        // The fixture spans 25 mm on Y and its substrate is 1.6 mm thick.
        let step = [
            1000.0 * world[0],
            25.0 - 1000.0 * world[2],
            0.8 + 1000.0 * world[1],
        ];
        for axis in 0..3 {
            low[axis] = low[axis].min(step[axis]);
            high[axis] = high[axis].max(step[axis]);
        }
    }
    assert!(high[2] < 0.0);
    let exported = engine
        .call("export", json!({"format":"step","experimental":true}))
        .unwrap();
    let bounds = &exported["step_model_bounds_mm"]["Model R1"];
    for (index, values) in [low, high].into_iter().enumerate() {
        for (axis, expect) in values.into_iter().enumerate() {
            let actual = bounds[index][axis].as_f64().unwrap();
            assert!((actual - expect).abs() < 0.002, "{actual} vs {expect}");
        }
    }
}

#[test]
fn mechanical_inspection_distinguishes_faces_from_the_board_substrate() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[11,6],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["board_thickness_um"], 1600);
    assert_eq!(
        detail["face_elevations_um"],
        json!({"top":800.0,"bottom":-800.0})
    );
    assert_eq!(detail["components"]["R1"]["side"], "top");
    assert_eq!(detail["components"]["R2"]["side"], "bottom");
    assert_eq!(detail["components"]["R1"]["geometry"], "nominal_envelope");
    for reference in ["R1", "R2"] {
        let height = detail["components"][reference]["height_above_face_um"]
            .as_f64()
            .unwrap();
        assert!((height - 585.0).abs() < 0.01, "{detail}");
    }
}

#[test]
fn mechanical_height_regions_are_versioned_and_reject_contradictory_overlaps() {
    let dir = Workspace::new();
    let path = dir.project();
    let engine = Engine::new(&path, None);
    let edit = json!({"op":"set_height_region","id":"LID","side":"top","min":[0,0],"max":[10,10],"max_height_mm":2});
    engine
        .call("apply", json!({"revision":0,"edits":[edit]}))
        .unwrap();
    let saved = fs::read(&path).unwrap();
    let project: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(project["format"], 27);
    let mut second = edit;
    second["id"] = json!("BAR");
    second["max_height_mm"] = json!(3);
    let err = engine
        .call("apply", json!({"revision":1,"edits":[second]}))
        .unwrap_err();
    assert!(err.to_string().contains("overlap with different limits"));
    assert_eq!(fs::read(&path).unwrap(), saved);
    second["side"] = json!("bottom");
    engine
        .call("apply", json!({"revision":1,"edits":[second]}))
        .unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["height_regions"]["LID"]["max_height_um"], 2000);
    assert_eq!(detail["height_regions"]["BAR"]["side"], "bottom");
}

#[test]
fn mechanical_height_rule_reports_exact_excess_for_the_selected_face() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"bottom"},
        {"op":"set_height_region","id":"LID","side":"top","min":[0,0],"max":[10,10],"max_height_mm":0.5}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(
        detail["issues"],
        json!([{"id":"height_region/LID/R1","code":"height_region_exceeded",
        "region":"LID","reference":"R1","side":"top","height_um":585.0,"allowed_um":500,"excess_um":85.0}])
    );
}

#[test]
fn mechanical_overlap_candidates_exclude_disjoint_height_intervals() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    let mut edits = vec![json!({"op":"outline","min":[0,0],"max":[25,15]})];
    for (id, x, side) in [
        ("A", 5.0, "top"),
        ("B", 5.4, "top"),
        ("C", 5.0, "bottom"),
        ("D", 15.0, "top"),
    ] {
        edits.push(json!({"op":"place","id":id,"part":"R-0805","library_revision":1,"at":[x,6],"rotation":0,"side":side}));
    }
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["body_overlap_candidates"], json!([["A", "B"]]));
}

fn two_local_model_bodies(dir: &Workspace, first: &str, second: &str) -> std::path::PathBuf {
    let board = format!(
        r#"(kicad_pcb (version 20240108) (generator test)
        (general (thickness 1.6))
        (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
        (footprint "Test:One" (layer "F.Cu") (at 8 8)
          (property "Reference" "A" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)) (justify top)))
          (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu" "F.Paste" "F.Mask"))
          {first})
        (footprint "Test:Two" (layer "F.Cu") (at 9 8)
          (property "Reference" "B" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)) (justify top)))
          (pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu" "F.Paste" "F.Mask"))
          {second})
        (gr_rect (start 0 0) (end 20 20) (stroke (width 0.05) (type solid)) (fill none) (layer "Edge.Cuts"))
    )"#
    );
    dir.asset("fit.kicad_pcb", &board)
}

#[test]
fn mechanical_interference_filters_overlapping_boxes_with_separated_triangles() {
    let dir = Workspace::new();
    dir.asset(
        "slanted.json",
        r#"{"units":"um","triangles":[[[0,0,0],[1000,0,0],[0,1000,1000]]]}"#,
    );
    let fixture = two_local_model_bodies(
        &dir,
        r#"(model "slanted.json")"#,
        r#"(model "slanted.json" (offset (xyz -1 0 .2)))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["body_overlap_candidates"], json!([["A", "B"]]));
    assert_eq!(detail["issues"], json!([]));
    assert_eq!(
        detail["body_overlap_assessments"],
        json!([
            {"components":["A","B"],"result":"aabb_only","mode":null,"geometry_evidence":"certified_model_mesh"}
        ])
    );
}

#[test]
fn mechanical_review_detects_nested_closed_bodies_without_surface_crossing() {
    let dir = Workspace::new();
    dir.asset(
        "closed.json",
        r#"{"units":"um","triangles":[
        [[0,0,0],[0,4000,0],[4000,0,0]],[[0,0,0],[4000,0,0],[0,0,4000]],
        [[4000,0,0],[0,4000,0],[0,0,4000]],[[0,4000,0],[0,0,0],[0,0,4000]]
    ]}"#,
    );
    let fixture = two_local_model_bodies(
        &dir,
        r#"(model "closed.json")"#,
        r#"(model "closed.json" (scale (xyz .15 .15 .15)) (offset (xyz -.7 -.3 .3)))"#,
    );
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["issues"][0]["mode"], "containment");
    assert_eq!(detail["issues"][0]["components"], json!(["A", "B"]));
    assert_eq!(
        detail["body_overlap_assessments"][0]["result"],
        "contour_intersection"
    );
    assert_eq!(
        detail["body_overlap_assessments"][0]["geometry_evidence"],
        "certified_model_mesh"
    );
    assert_eq!(
        detail["body_interferences"],
        json!([detail["issues"][0].clone()])
    );
    assert_eq!(detail["service_access_blocks"], json!([]));
}

#[test]
fn mechanical_compatibility_findings_follow_the_selected_population_variant() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"full","populate":{}},
        {"op":"assembly_variant","name":"service","populate":{"R2":false}}
    ]})).unwrap();
    let full = report::read(
        engine
            .call("inspect", json!({"view":"mechanical","variant":"full"}))
            .unwrap(),
    );
    let service = report::read(
        engine
            .call("inspect", json!({"view":"mechanical","variant":"service"}))
            .unwrap(),
    );
    assert_eq!(full["variant"], "full");
    assert_eq!(full["body_interferences"].as_array().unwrap().len(), 1);
    assert_eq!(service["variant"], "service");
    assert_eq!(service["components"].as_object().unwrap().len(), 1);
    assert_eq!(service["body_interferences"], json!([]));
}

#[test]
fn mechanical_review_findings_match_across_cli_and_mcp_clients() {
    let dir = Workspace::new();
    let project = dir.project();
    Engine::new(&project, None)
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"set_assembly_datum","name":"fixture","at":[4,3],"x_axis_deg":90},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}
        ]}))
        .unwrap();

    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(&project)
        .arg("1")
        .arg(dir.0.join("cli-artifacts"))
        .arg("--mechanical")
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let cli_report = report::read(cli_reply);

    let mut session = mcp::Session::spawn(BIN, &project, &dir.0.join("mcp-artifacts"), None);
    let (reply, _) = session.tool("inspect", json!({"revision":1,"view":"mechanical"}));
    let mcp_report = report::read(reply);
    for report in [&cli_report, &mcp_report] {
        assert_eq!(report["assembly_datums"][0]["name"], "fixture");
        assert_eq!(
            report["assembly_datums"][0]["origin_um"],
            json!([4000, 3000])
        );
        assert_eq!(report["assembly_datums"][0]["x_axis_deg"], 90);
        assert_eq!(
            report["body_interferences"][0]["components"],
            json!(["R1", "R2"])
        );
        assert_eq!(report["body_interferences"][0]["code"], "body_intersection");
    }
    assert_eq!(cli_report, mcp_report);
    session.close();
}

#[test]
fn mechanical_enclosure_fixture_replays_population_and_height_changes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"set_assembly_datum","name":"case","at":[0,0]},
            {"op":"set_enclosure_envelope","id":"shell","datum":"case","min":[0,0,0],"max":[20,15,8]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"set_height_region","id":"lid","side":"top","min":[0,0],"max":[20,15],"max_height_mm":0.1},
            {"op":"assembly_variant","name":"populated","populate":{}},
            {"op":"assembly_variant","name":"service","populate":{"R2":false}}
        ]}))
        .unwrap();
    let populated = report::read(
        engine
            .call(
                "inspect",
                json!({
                    "revision":1,"view":"mechanical","variant":"populated"
                }),
            )
            .unwrap(),
    );
    let service = report::read(
        engine
            .call(
                "inspect",
                json!({
                    "revision":1,"view":"mechanical","variant":"service"
                }),
            )
            .unwrap(),
    );
    assert_eq!(populated["body_interferences"].as_array().unwrap().len(), 1);
    assert_eq!(service["body_interferences"], json!([]));
    assert_eq!(populated["height_regions"]["lid"]["max_height_um"], 100);
    assert_eq!(populated["assembly_datums"][0]["name"], "case");

    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_height_region","id":"lid","side":"top","min":[0,0],"max":[20,15],"max_height_mm":5}
    ]})).unwrap();
    let alternate_height = report::read(
        engine
            .call(
                "inspect",
                json!({
                    "revision":2,"view":"mechanical","variant":"populated"
                }),
            )
            .unwrap(),
    );
    assert_eq!(
        alternate_height["body_interferences"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        alternate_height["height_regions"]["lid"]["max_height_um"],
        5000
    );
    assert_eq!(alternate_height["issues"].as_array().unwrap().len(), 1);
}

#[test]
fn mounting_fastener_clearance_names_the_nearest_package_body() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"hole","id":"mount-a","at":[5,5],"diameter":2},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[14,5],"rotation":0,"side":"top"}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(detail["mounting_fastener_clearances"][0]["hole"], "mount-a");
    assert_eq!(detail["mounting_fastener_clearances"][0]["component"], "R1");
    assert_eq!(
        detail["mounting_fastener_clearances"][0]["surface_clearance_um"],
        1000.0
    );
}

#[test]
fn cable_approach_envelopes_report_clear_and_blocked_fixture_routes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"set_assembly_datum","name":"case","at":[0,0]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"top"},
        {"op":"set_cable_approach","id":"cable-blocked","datum":"case","start":[5,5,0],"end":[12,5,0],"width_mm":1,"height_mm":2},
        {"op":"set_cable_approach","id":"cable-clear","datum":"case","start":[5,10,0],"end":[12,10,0],"width_mm":1,"height_mm":2}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    let approaches = detail["cable_approaches"].as_array().unwrap();
    let blocked = approaches
        .iter()
        .find(|entry| entry["id"] == "cable-blocked")
        .unwrap();
    let clear = approaches
        .iter()
        .find(|entry| entry["id"] == "cable-clear")
        .unwrap();
    assert_eq!(blocked["status"], "blocked");
    assert_eq!(blocked["blocked_by"], json!(["R1"]));
    assert_eq!(clear["status"], "clear");
    assert_eq!(clear["blocked_by"], json!([]));
}

#[test]
fn mechanical_review_separates_board_intrusion_from_a_model_inside_its_plated_bore() {
    let dir = Workspace::new();
    dir.asset(
        "tip.json",
        r#"{"units":"um","triangles":[[[0,0,0],[100,0,0],[0,100,100]]]}"#,
    );
    let fixture = two_local_model_bodies(&dir, r#"(model "tip.json" (offset (xyz 0 0 -1)))"#, "");
    let original = fs::read_to_string(fixture).unwrap();
    for (index, plated) in [false, true].into_iter().enumerate() {
        let text = if plated {
            original.replacen(r#"(pad "1" smd rect (at 0 0) (size 0.6 0.6) (layers "F.Cu" "F.Paste" "F.Mask"))"#,
                r#"(pad "1" thru_hole circle (at 0 0) (size 1.0 1.0) (drill .4) (layers "*.Cu" "*.Mask"))"#,1)
        } else {
            original.clone()
        };
        let board = dir.asset(&format!("fit-tip-{index}.kicad_pcb"), &text);
        let engine = Engine::new(dir.0.join(format!("tip-{index}.etch")), None);
        let mut request = asset(0, "kicad_pcb", &board, false);
        request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
        engine.call("import", request).unwrap();
        let inspected = report::read(
            engine
                .call("inspect", json!({"view":"mechanical"}))
                .unwrap(),
        );
        assert_eq!(inspected["issues"][0]["reference"], "A");
        assert_eq!(
            inspected["issues"][0]["code"],
            if plated {
                "substrate_lead"
            } else {
                "substrate_intrusion"
            }
        );
    }
}

#[test]
fn connector_mating_volume_mirrors_and_rotates_with_a_bottom_component() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[8,8],"rotation":90,"side":"bottom"},
        {"op":"set_mating_clearance","id":"POWER-PLUG","component":"J1","min":[1,-2,0.5],"max":[3,1,2]}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(
        detail["mating_clearances"]["POWER-PLUG"],
        json!({"min_um":[7000.0,5000.0,-2800.0],"max_um":[10000.0,7000.0,-1300.0]})
    );
}

#[test]
fn mechanical_review_names_the_neighbor_blocking_connector_mating() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"bottom"},
        {"op":"set_mating_clearance","id":"PLUG","component":"J1","min":[2,-1,0.1],"max":[5,1,2]},
        {"op":"set_mating_approach","id":"J1-approach","clearance":"PLUG","offsets_mm":[[-4,0,0],[-2,0,0],[0,0,0]]}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    let blocks: Vec<&Value> = detail["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["code"] == "mating_clearance_blocked")
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["id"], "mating_clearance/PLUG/R1");
    assert_eq!(blocks[0]["components"], json!(["J1", "R1"]));
    assert_eq!(detail["service_access_blocks"], json!([blocks[0].clone()]));
    assert_eq!(detail["body_interferences"], json!([]));
    assert_eq!(
        detail["insertion_approach_blocks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(detail["insertion_approach_blocks"][0]["step"], 1);
    assert_eq!(
        detail["insertion_approach_blocks"][0]["offset_um"],
        json!([-2000, 0, 0])
    );
    assert_eq!(
        detail["insertion_approach_blocks"][0]["blockers"],
        json!(["R1"])
    );
}

#[test]
fn mechanical_glb_names_highlight_nodes_after_the_reported_issue_ids() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"set_height_region","id":"LID","side":"top","min":[0,0],"max":[10,10],"max_height_mm":0.5}
    ]})).unwrap();
    let result = engine
        .call("export", json!({"format":"mechanical_glb"}))
        .unwrap();
    let details = report::read(result.clone());
    let issue = details["mechanical_issues"][0]["id"].as_str().unwrap();
    let name = format!("mechanical/{issue}");
    assert_eq!(details["mechanical_nodes"], json!([name]));
    let doc = gltf::Gltf::open(result["glb"].as_str().unwrap()).unwrap();
    assert!(doc.nodes().any(|node| node.name() == Some(name.as_str())));
}

#[test]
fn assembly_dimensions_include_transformed_model_peaks_on_both_board_faces() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.project(), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[25,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"C1","part":"C-0805","library_revision":1,"at":[10,6],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    let detail = report::read(
        engine
            .call("inspect", json!({"view":"mechanical"}))
            .unwrap(),
    );
    let dimension = &detail["assembly_dimensions"];
    assert_eq!(
        dimension["dimensions_um"],
        json!([25000.0, 15000.0, 3020.0])
    );
    assert_eq!(dimension["above_top_face_um"], 585.0);
    assert_eq!(dimension["below_bottom_face_um"], 835.0);
}

#[test]
fn unsupported_local_model_omission_is_consistent_across_assembly_formats() {
    let dir = Workspace::new();
    dir.asset("unconverted.wrl", "#VRML V2.0 utf8");
    let fixture = board_with_models(&dir, &["unconverted.wrl"]);
    let engine = Engine::new(dir.project(), None);
    let mut request = asset(0, "kicad_pcb", &fixture, false);
    request["options"] = json!({"model_roots":[{"alias":"PROJECT","path":dir.0}]});
    engine.call("import", request).unwrap();

    let expected = json!({"R1":["unsupported"]});
    for format in ["glb", "stl", "step"] {
        let output = engine
            .call(
                "export",
                json!({"format":format,"experimental":format=="step"}),
            )
            .unwrap();
        let detail = report::read(output);
        assert_eq!(detail["imported_model_omissions"], expected, "{format}");
        assert!(
            detail["missing_component_models"]
                .as_array()
                .unwrap()
                .contains(&json!("R1"))
        );
    }
    let studio = report::read(
        engine
            .call(
                "export",
                json!({"format":"glb","render":{"preset":"draft"}}),
            )
            .unwrap(),
    );
    assert_eq!(studio["component_models"]["imported_omissions"], expected);
}

#[test]
fn strict_loss_policy_blocks_apply_and_leaves_the_normal_preview_ready() {
    let dir = Workspace::new();
    let source = include_str!("../fixtures/imports/kicad-board.kicad_pcb");
    let (body, end) = source.trim_end().rsplit_once(')').unwrap();
    assert!(end.is_empty());
    let path = dir.asset(
        "display-loss.kicad_pcb",
        &format!("{body}\n  (gr_text \"unmapped annotation\" (at 5 5) (layer \"Dwgs.User\"))\n)"),
    );
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let options = json!({"reject_loss":["display"]});
    let mut preview = asset(0, "kicad_pcb", &path, true);
    preview["options"] = options.clone();
    let preview = report::read(engine.call("import", preview).unwrap());
    assert_eq!(preview["ready"], true, "{preview}");
    assert!(
        preview["loss_categories"]
            .as_array()
            .unwrap()
            .contains(&json!("display"))
    );
    let mut apply = asset(0, "kicad_pcb", &path, false);
    apply["options"] = options;
    let issue = engine.call("import", apply).unwrap_err();
    assert!(issue.to_string().contains("import_blocked"));
    assert!(!project.exists());
}

#[test]
fn import_loss_policy_rejects_geometry_while_accepting_display_omissions() {
    let dir = Workspace::new();
    let base = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .trim_end()
        .strip_suffix(')')
        .unwrap();
    let source = dir.asset(
        "scoped-losses.kicad_pcb",
        &format!("{base}\n  (gr_text \"ignored note\" (at 5 5) (layer \"Dwgs.User\"))\n)"),
    );
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let options = json!({"reject_loss":["display"],"allow_loss":["display"]});
    let mut preview_request = asset(0, "kicad_pcb", &source, true);
    preview_request["options"] = options.clone();
    let preview = report::read(engine.call("import", preview_request).unwrap());
    assert_eq!(preview["ready"], true, "{preview}");
    assert_eq!(preview["preview"]["accepted_losses"], json!(["display"]));
    assert!(
        preview["loss_categories"]
            .as_array()
            .unwrap()
            .contains(&json!("display"))
    );
    assert_eq!(
        preview["preview"]["syntax_omissions"]["/kicad_pcb/gr_text"]["count"],
        1
    );
    assert!(
        engine
            .call("import", asset(0, "kicad_pcb", &source, false))
            .is_ok()
    );
}

#[test]
fn strict_import_rejects_source_changed_after_review_without_project_commit() {
    let dir = Workspace::new();
    let source = dir.asset(
        "reviewed.kicad_pcb",
        include_str!("../fixtures/imports/kicad-board.kicad_pcb"),
    );
    let project = dir.project();
    let engine = Engine::new(&project, None);
    let preview = report::read(
        engine
            .call("import", asset(0, "kicad_pcb", &source, true))
            .unwrap(),
    );
    let digest = preview["preview"]["source_sha256"].as_str().unwrap();
    fs::write(
        &source,
        format!("{}\n", fs::read_to_string(&source).unwrap()),
    )
    .unwrap();
    let mut apply = asset(0, "kicad_pcb", &source, false);
    apply["options"] = json!({"expected_source_sha256":digest});
    let error = engine.call("import", apply).unwrap_err();
    assert!(error.to_string().contains("source changed after review"));
    assert!(!project.exists());
}

#[test]
fn damaged_kicad_sources_preserve_source_and_sidecar_bytes_on_rejection() {
    let dir = Workspace::new();
    for (index, source_text) in ["(kicad_pcb (version 20241229)", "not a board document"]
        .into_iter()
        .enumerate()
    {
        let source = dir.asset(&format!("damaged-{index}.kicad_pcb"), source_text);
        let sidecar = source.with_extension("etchline-nets.json");
        let original_sidecar = br#"{"format":1,"net_aliases":{"/USB/D-":"USB_D_MINUS"}}"#;
        fs::write(&sidecar, original_sidecar).unwrap();
        let project = dir.0.join(format!("rejected-{index}.etch"));
        let engine = Engine::new(&project, None);
        if let Ok(preview) = engine.call("import", asset(0, "kicad_pcb", &source, true)) {
            assert_eq!(preview["ready"], false, "{preview}");
        }
        assert!(
            engine
                .call("import", asset(0, "kicad_pcb", &source, false))
                .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), source_text.as_bytes());
        assert_eq!(fs::read(&sidecar).unwrap(), original_sidecar);
        assert!(!project.exists());
    }
}

#[test]
fn coordinate_rounding_tolerance_accepts_equality_and_reports_excess() {
    let dir = Workspace::new();
    let source =
        r#"(footprint "ROUNDING" (pad "1" smd circle (at 1.0004 2) (size 1 1) (layers "F.Cu")))"#;
    let asset_path = dir.asset("round.kicad_mod", source);
    let engine = Engine::new(dir.project(), None);
    for (limit, ready) in [(0.4, true), (0.399, false)] {
        let mut request = asset(0, "kicad", &asset_path, true);
        request["options"] = json!({"maximum_rounding_error_um":limit});
        let response = report::read(engine.call("import", request).unwrap());
        assert_eq!(response["ready"], ready, "{response}");
        assert_eq!(
            response["preview"]["quantization"]["coordinates_rounded"],
            1
        );
    }
}

#[test]
fn newer_kicad_writer_reimports_explicit_via_tenting_and_preserves_legacy_mode() {
    let dir = Workspace::new();
    let source = include_str!("../fixtures/imports/kicad-board.kicad_pcb")
        .replace("(tenting front back)", "(tenting front)");
    let path = dir.asset("tenting.kicad_pcb", &source);
    let engine = Engine::new(dir.project(), None);
    engine
        .call("import", asset(0, "kicad_pcb", &path, false))
        .unwrap();
    let legacy = engine.call(
        "export",
        json!({"format":"kicad_pcb","kicad_version":"legacy"}),
    );
    assert!(legacy.unwrap_err().to_string().contains("via tenting"));
    let exported = engine
        .call(
            "export",
            json!({"format":"kicad_pcb","kicad_version":"modern"}),
        )
        .unwrap();
    let exported = Path::new(exported["kicad_pcb"].as_str().unwrap());
    assert!(
        fs::read_to_string(exported)
            .unwrap()
            .contains("(tenting front)")
    );
    let destination = dir.0.join("copy.etch");
    Engine::new(&destination, None)
        .call("import", asset(0, "kicad_pcb", exported, false))
        .unwrap();
    with_project(&destination, false, |project| {
        let via = project.board(1)?.vias.values().next().unwrap();
        assert_eq!(
            (via.tenting.top, via.tenting.bottom),
            (Some(true), Some(false))
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn edited_mixed_board_reimports_with_profile_connections_and_locks() {
    let dir = Workspace::new();
    let fixture = Path::new("fixtures/imports/kicad-board.kicad_pcb");
    let source = dir.project();
    let first = Engine::new(&source, None);
    first
        .call("import", asset(0, "kicad_pcb", fixture, false))
        .unwrap();
    first
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":2.0}]}),
        )
        .unwrap();
    let exported = first
        .call(
            "export",
            json!({"format":"kicad_pcb","kicad_version":"modern"}),
        )
        .unwrap();
    let exported = Path::new(exported["kicad_pcb"].as_str().unwrap());
    let destination = dir.0.join("reimport.etch");
    Engine::new(&destination, None)
        .call("import", asset(0, "kicad_pcb", exported, false))
        .unwrap();
    with_project(&source, false, |left| {
        with_project(&destination, false, |right| {
            let left = left.board(2)?;
            let right = right.board(1)?;
            assert_eq!(left.outline, right.outline);
            assert_eq!(left.profile, right.profile);
            assert_eq!(left.nets, right.nets);
            assert_eq!(left.locked_copper.len(), right.locked_copper.len());
            assert_eq!(left.vias.len(), right.vias.len());
            assert_eq!(
                left.tracks.keys().collect::<Vec<_>>(),
                right.tracks.keys().collect::<Vec<_>>()
            );
            assert_eq!(left.thickness_um(), right.thickness_um());
            assert_eq!(
                left.components.keys().collect::<Vec<_>>(),
                right.components.keys().collect::<Vec<_>>()
            );
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn truncated_asset_formats_leave_project_and_catalog_bytes_untouched() {
    let dir = Workspace::new();
    let destination = dir.project();
    let catalog = dir.asset("catalog.json", "{}");
    let engine = Engine::new(&destination, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,10]}]}),
        )
        .unwrap();
    let project_bytes = fs::read(&destination).unwrap();
    let catalog_bytes = fs::read(&catalog).unwrap();
    for (format, text) in [
        ("kicad", "(footprint \"A\" (pad"),
        ("kicad_pcb", "(kicad_pcb (version 20241229)"),
        ("kicad_netlist", "(export (nets (net"),
        ("netlist", "{\"nets\":["),
        ("svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><path"),
        ("dxf", "0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n"),
    ] {
        let path = dir.asset(&format!("broken.{format}"), text);
        let preview = engine
            .call("import", asset(1, format, &path, true))
            .unwrap();
        assert_eq!(preview["ready"], false, "{format}: {preview}");
        assert!(
            engine
                .call("import", asset(1, format, &path, false))
                .is_err(),
            "{format}"
        );
        assert_eq!(fs::read(&destination).unwrap(), project_bytes, "{format}");
        assert_eq!(fs::read(&catalog).unwrap(), catalog_bytes, "{format}");
    }
}
