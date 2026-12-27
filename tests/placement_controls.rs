#[path = "controls/comparison.rs"]
mod comparison;
#[path = "controls/fabrication.rs"]
mod fabrication;
#[path = "controls/locks.rs"]
mod locks;
#[path = "support/mcp.rs"]
mod mcp;
#[path = "controls/placement.rs"]
mod placement;
#[path = "controls/ratsnest.rs"]
mod ratsnest;
#[path = "support/report.rs"]
mod report;
#[path = "controls/sensor.rs"]
mod sensor;

use etchline::model::{Board, Edit, MechanicalHole, Side, SilkLine, edit};
use etchline::parts;
use etchline::project::Project;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Demo {
    root: PathBuf,
    keep: bool,
}

impl Demo {
    fn new(name: &str, retained: Option<PathBuf>) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let keep = retained.is_some();
        let root = retained.unwrap_or_else(|| {
            std::env::temp_dir().join(format!(
                "etchline-controls-{name}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
        });
        fs::create_dir(&root).unwrap();
        Self { root, keep }
    }

    fn project(&self) -> PathBuf {
        self.root.join("project.etch")
    }

    fn connect(&self) -> mcp::Session {
        mcp::Session::spawn(
            BIN,
            &self.project(),
            &self.root.join("artifacts"),
            Some(fs::File::create(self.root.join("mcp.jsonl")).unwrap()),
        )
    }

    fn fixture(&self) -> mcp::Session {
        let mut session = self.connect();
        let edits: Value =
            serde_json::from_str(include_str!("../fixtures/placement-controls.json")).unwrap();
        assert_eq!(
            session.tool("apply", json!({"revision":0,"edits":edits})).0["revision"],
            1
        );
        session
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.project()).unwrap()
    }

    fn read(&self) -> Project {
        serde_json::from_slice(&self.bytes()).unwrap()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        if !self.keep && !std::thread::panicking() {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn apply(session: &mut mcp::Session, revision: u64, edits: Value) -> Value {
    session
        .tool("apply", json!({"revision":revision,"edits":edits}))
        .0
}

fn fail(session: &mut mcp::Session, revision: u64, edits: Value) -> Value {
    let (result, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":revision,"edits":edits}}),
    );
    assert_eq!(result["isError"], true, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn placement_reports_courtyard_intersections_with_polygon_keepouts() {
    let demo = Demo::new("courtyard-keepout", None);
    let mut session = demo.connect();
    apply(&mut session, 0, shaped_footprint_edits());
    let keepout = json!([{"op":"keepout","id":"poly","polygon":[
        [10.5,12.5],[12.5,12.5],[12.5,13.5],[10.5,13.5]
    ]}]);
    apply(&mut session, 1, keepout.clone());

    let movement = json!({"id":"C","at":[10,12],"rotation":0,"side":"top"});
    let inspect = session
        .tool("inspect", json!({"view":"placement","movement":movement}))
        .0;
    let report = report::read(inspect);
    assert!(
        report["courtyards"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "courtyard_keepout"
                    && issue["items"] == json!(["C", "keepout/poly"])
            })
    );

    let clear = session
        .tool(
            "inspect",
            json!({"view":"placement","movement":{"id":"C","at":[20,20],"rotation":0,"side":"top"}}),
        )
        .0;
    let clear_report = report::read(clear);
    assert!(
        !clear_report["courtyards"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "courtyard_keepout")
    );
    session.close();

    let cli_demo = Demo::new("courtyard-keepout-cli", None);
    let edits = shaped_footprint_edits();
    assert_eq!(cli_apply(&cli_demo, 0, &edits)["revision"], 1);
    assert_eq!(cli_apply(&cli_demo, 1, &keepout)["revision"], 2);
    let cli = cli_inspect_report(
        &cli_demo,
        &json!({"view":"placement","movement":{"id":"C","at":[10,12],"rotation":0,"side":"top"}}),
    );
    assert_eq!(cli["courtyards"]["issues"], report["courtyards"]["issues"]);
}

#[test]
fn placement_rejects_body_intersecting_a_curved_board_corner() {
    let demo = Demo::new("curved-board-fit", None);
    let mut session = demo.connect();
    let edits = json!([
        {"op":"board_profile","outer_segments":[
            {"type":"line","start":[3,0],"end":[7,0]},
            {"type":"arc","start":[7,0],"mid":[9.121,0.879],"end":[10,3]},
            {"type":"line","start":[10,3],"end":[10,7]},
            {"type":"arc","start":[10,7],"mid":[9.121,9.121],"end":[7,10]},
            {"type":"line","start":[7,10],"end":[3,10]},
            {"type":"arc","start":[3,10],"mid":[0.879,9.121],"end":[0,7]},
            {"type":"line","start":[0,7],"end":[0,3]},
            {"type":"arc","start":[0,3],"mid":[0.879,0.879],"end":[3,0]}]},
        {"op":"footprint","id":"body","revision":1,"description":"curved edge fit","source":"Etchline test","courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"P":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"C1","part":"body","library_revision":1,"at":[1.5,1.5],"rotation":0,"side":"top"},
        {"op":"place","id":"C2","part":"body","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}
    ]);
    apply(&mut session, 0, edits);
    let report = report::read(session.tool("inspect", json!({"view":"placement"})).0);
    let issues = report["courtyards"]["issues"].as_array().unwrap();
    assert!(issues.iter().any(|issue| issue["code"] == "courtyard_board_edge" && issue["items"] == json!(["C1"])));
    assert!(!issues.iter().any(|issue| issue["code"] == "courtyard_board_edge" && issue["items"] == json!(["C2"])));
    session.close();
}

#[test]
fn initial_placement_preview_is_bounded_deterministic_and_read_only() {
    let demo = Demo::new("initial-place-preview", None);
    let mut session = demo.connect();
    apply(&mut session, 0, shaped_footprint_edits());
    apply(
        &mut session,
        1,
        json!([
            {"op":"set_component_lock","id":"C","locked":true},
            {"op":"keepout","id":"reserved","min":[0,0],"max":[10,10]},
            {"op":"add_component","id":"D","part":"shaped","library_revision":1}
        ]),
    );
    let bytes = demo.bytes();
    let request = json!({"view":"auto_place","max_placements":1});
    let mcp_preview = session.tool("inspect", request.clone()).0;
    assert_eq!(mcp_preview["revision"], 2);
    assert_eq!(mcp_preview["dry_run"], true);
    assert_eq!(mcp_preview["placements"].as_array().unwrap().len(), 1);
    assert_eq!(mcp_preview["placements"][0]["id"], "D");
    assert_eq!(mcp_preview["placements"][0]["at_um"], json!([15000, 5000]));
    assert_eq!(
        mcp_preview["placements"][0]["edit"]["op"],
        "place_component"
    );
    assert_eq!(mcp_preview["remaining_unplaced"], json!([]));
    assert_eq!(mcp_preview["locked_components"], json!(["C"]));
    assert_eq!(demo.bytes(), bytes);

    let repeated = session.tool("inspect", request.clone()).0;
    assert_eq!(repeated, mcp_preview);
    let cli = cli_inspect_report(&demo, &request);
    assert_eq!(cli, mcp_preview);
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn initial_placement_apply_is_revision_checked_and_atomic() {
    let setup = || {
        json!([
            {"op":"outline","min":[0,0],"max":[40,30]},
            {"op":"footprint","id":"auto","revision":1,"description":"initial placement","source":"Etchline control verification",
             "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"A":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"C","part":"auto","library_revision":1,"at":[20,15],"rotation":0,"side":"top"},
            {"op":"set_component_lock","id":"C","locked":true},
            {"op":"add_component","id":"D","part":"auto","library_revision":1}
        ])
    };

    let demo = Demo::new("initial-place-apply", None);
    let mut session = demo.connect();
    apply(&mut session, 0, setup());
    let before = demo.bytes();
    let (preview, _) = session.tool("apply", json!({"revision":1,"auto_place":1,"dry_run":true}));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["initial_placement"]["placed"], json!(["D"]));
    assert_eq!(demo.bytes(), before);

    let (applied, _) = session.tool("apply", json!({"revision":1,"auto_place":1}));
    assert_eq!(applied["revision"], 2);
    assert_eq!(applied["initial_placement"]["placed"], json!(["D"]));
    assert_eq!(
        applied["initial_placement"]["remaining_unplaced"],
        json!([])
    );
    let project = demo.read();
    assert!(project.board(2).unwrap().components.contains_key("D"));
    assert!(project.board(2).unwrap().locked_components.contains("C"));
    session.close();

    let cli_demo = Demo::new("initial-place-apply-cli", None);
    assert_eq!(cli_apply(&cli_demo, 0, &setup())["revision"], 1);
    let output = Command::new(BIN)
        .args([
            "apply",
            cli_demo.project().to_str().unwrap(),
            "1",
            "--auto-place",
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli, applied);

    let blocked = Demo::new("initial-place-blocked", None);
    let mut blocked_session = blocked.connect();
    let mut edits = setup();
    edits
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"keepout","id":"all","min":[0,0],"max":[40,30]}));
    apply(&mut blocked_session, 0, edits);
    let before = blocked.bytes();
    let (error, _) = blocked_session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"auto_place":1}}),
    );
    assert_eq!(error["isError"], true);
    assert!(error.to_string().contains("no valid candidates"));
    assert_eq!(blocked.bytes(), before);
    blocked_session.close();
}

#[test]
fn initial_placement_uses_net_proximity_with_stable_ties() {
    let demo = Demo::new("initial-place-net-score", None);
    let mut session = demo.connect();
    apply(
        &mut session,
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[40,30]},
            {"op":"footprint","id":"tiny","revision":1,"description":"net proximity","source":"Etchline control verification",
             "courtyard":{"min":[-0.5,-0.5],"max":[0.5,0.5]},"pads":{"A":{"at":[0,0],"diameter":0.8}}},
            {"op":"place","id":"C","part":"tiny","library_revision":1,"at":[20,15],"rotation":0,"side":"top"},
            {"op":"add_component","id":"D","part":"tiny","library_revision":1},
            {"op":"connect","net":"SIG","pads":["C.A","D.A"]}
        ]),
    );
    let request = json!({"view":"auto_place","max_placements":1});
    let first = session.tool("inspect", request.clone()).0;
    let again = session.tool("inspect", request).0;
    assert_eq!(first, again);
    let placement = &first["placements"][0];
    assert!(placement["net_proximity_score_um"].as_u64().unwrap() < 10_000);
    let [x, y] = placement["at_um"].as_array().unwrap().as_slice() else {
        panic!("expected placement coordinates")
    };
    let dx = (x.as_i64().unwrap() - 20_000).abs();
    let dy = (y.as_i64().unwrap() - 15_000).abs();
    assert!(
        dx.max(dy) < 10_000,
        "placement is not near SIG peer: {placement}"
    );
    session.close();
}

#[test]
fn initial_placement_respects_side_and_rotation_limits() {
    let setup = || {
        json!([
            {"op":"outline","min":[0,0],"max":[40,30]},
            {"op":"footprint","id":"limited","revision":1,"description":"limited placement","source":"Etchline control verification",
             "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"A":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"C","part":"limited","library_revision":1,"at":[20,15],"rotation":0,"side":"top"},
            {"op":"set_component_lock","id":"C","locked":true},
            {"op":"add_component","id":"D","part":"limited","library_revision":1}
        ])
    };
    let options = json!({"max_placements":1,"sides":["bottom"],"rotations":[180]});
    let request =
        json!({"view":"auto_place","max_placements":1,"sides":["bottom"],"rotations":[180]});
    let demo = Demo::new("initial-place-limits", None);
    let mut session = demo.connect();
    apply(&mut session, 0, setup());
    let preview = session.tool("inspect", request.clone()).0;
    assert_eq!(preview["constraints"]["sides"], json!(["bottom"]));
    assert_eq!(preview["constraints"]["rotations"], json!([180.0]));
    assert_eq!(preview["placements"][0]["side"], "bottom");
    assert_eq!(preview["placements"][0]["rotation"], 180.0);

    let cli_demo = Demo::new("initial-place-limits-cli", None);
    assert_eq!(cli_apply(&cli_demo, 0, &setup())["revision"], 1);
    assert_eq!(cli_inspect_report(&cli_demo, &request), preview);
    let options_path = write_json(&cli_demo, "auto-place.json", &options);
    let cli_apply_output = Command::new(BIN)
        .args([
            "apply",
            cli_demo.project().to_str().unwrap(),
            "1",
            "--auto-place-options",
            options_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        cli_apply_output.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_apply_output.stderr)
    );
    let cli_applied: Value = serde_json::from_slice(&cli_apply_output.stdout).unwrap();

    let (applied, _) = session.tool("apply", json!({"revision":1,"auto_place":options}));
    assert_eq!(applied, cli_applied);
    assert_eq!(
        demo.read().board(2).unwrap().components["D"].side,
        Side::Bottom
    );
    assert_eq!(demo.read().board(2).unwrap().components["D"].rotation, 180);
    session.close();

    let blocked = Demo::new("initial-place-limits-blocked", None);
    let mut blocked_session = blocked.connect();
    let mut edits = setup();
    edits
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"keepout","id":"all","min":[0,0],"max":[40,30]}));
    apply(&mut blocked_session, 0, edits);
    let no_fit = blocked_session
        .tool(
            "inspect",
            json!({"view":"auto_place","max_placements":1,"sides":["top"],"rotations":[0]}),
        )
        .0;
    assert_eq!(no_fit["unsatisfied_restrictions"], json!(["D"]));
    assert_eq!(no_fit["unsearched_unplaced"], json!([]));
    blocked_session.close();
}

#[test]
fn native_arc_tracks_connect_and_detect_curve_crossings() {
    let edits = json!([
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"footprint","id":"arc-pad","revision":1,"description":"arc track regression","source":"Etchline control verification",
         "courtyard":{"min":[-0.5,-0.5],"max":[0.5,0.5]},"pads":{"A":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"C","part":"arc-pad","library_revision":1,"at":[5,10],"rotation":0,"side":"top"},
        {"op":"place","id":"D","part":"arc-pad","library_revision":1,"at":[15,10],"rotation":0,"side":"top"},
        {"op":"place","id":"E","part":"arc-pad","library_revision":1,"at":[10,15],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["C.A","D.A"]},
        {"op":"connect","net":"OTHER","pads":["E.A"]},
        {"op":"arc_track","id":"curve","net":"N","side":"top","from":[5,10],"mid":[10,15],"to":[15,10],"width":0.2}
    ]);
    let demo = Demo::new("arc-track", None);
    let mut session = demo.connect();
    assert_eq!(apply(&mut session, 0, edits.clone())["revision"], 1);
    let board = demo.read();
    assert_eq!(
        serde_json::from_slice::<Value>(&demo.bytes()).unwrap()["format"],
        3
    );
    assert_eq!(
        board.board(1).unwrap().tracks["curve"]
            .arc
            .as_ref()
            .unwrap()
            .mid,
        [10_000, 15_000]
    );
    let drc = report::read(session.tool("inspect", json!({})).0);
    assert!(
        drc["issues"].as_array().unwrap().iter().any(|issue| {
            issue["code"] == "short"
                && issue["items"].as_array().unwrap().contains(&json!("E.A"))
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/curve"))
        }),
        "{}",
        drc["issues"]
    );
    assert!(
        !drc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "unconnected" && issue["net"] == "N")
    );
    let svg = session
        .tool("export", json!({"revision":1,"format":"svg"}))
        .0;
    assert!(path(&svg, "svg").is_file());

    let fab = session
        .tool("export", json!({"revision":1,"format":"fab"}))
        .0;
    assert!(path(&fab, "zip").is_file());
    let mut archive =
        zip::ZipArchive::new(std::fs::File::open(path(&fab, "zip")).unwrap()).unwrap();
    let mut copper = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("copper-top.gbr").unwrap(), &mut copper)
        .unwrap();
    assert!(copper.contains("G02*"));

    let kicad = session
        .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
        .0;
    assert!(path(&kicad, "kicad_pcb").is_file());
    assert!(
        fs::read_to_string(path(&kicad, "kicad_pcb"))
            .unwrap()
            .contains("(arc (start 5 10) (mid 10 15) (end 15 10)")
    );

    let before = demo.bytes();
    let failed = fail(
        &mut session,
        1,
        json!([{"op":"arc_track","id":"bad","net":"N","side":"top","from":[2,2],"mid":[4,4],"to":[6,6],"width":0.2}]),
    );
    assert!(failed.to_string().contains("non-collinear"));
    assert_eq!(demo.bytes(), before);
    session.close();

    let cli_demo = Demo::new("arc-track-cli", None);
    assert_eq!(cli_apply(&cli_demo, 0, &edits)["revision"], 1);
    let cli = cli_inspect_report(&cli_demo, &json!({}));
    assert_eq!(cli["issues"], drc["issues"]);
}

fn path<'a>(reply: &'a Value, key: &str) -> &'a Path {
    Path::new(reply[key].as_str().unwrap())
}

fn movement(id: &str, at: [f64; 2], rotation: u16, side: &str) -> Value {
    json!({"id":id,"at":at,"rotation":rotation,"side":side})
}

fn move_edit(mut movement: Value) -> Value {
    movement["op"] = json!("move_component");
    movement
}

#[test]
fn polygon_pad_lands_round_trip_through_cli_and_mcp() {
    let edits = json!([
        {"op":"footprint","id":"polygon-land","revision":1,"description":"polygon pad verification","source":"Etchline tests","courtyard":{"min":[-2,-2],"max":[4,4]},
            "pads":{"1":{"at":[0,0],"shape":{"polygon":[[0,0],[3,0],[3,1],[1,1],[1,3],[0,3]]}}}},
        {"op":"place","id":"P","part":"polygon-land","library_revision":1,"at":[10,10],"rotation":0,"side":"top"}
    ]);
    let mcp_demo = Demo::new("polygon-land-mcp", None);
    let mut session = mcp_demo.connect();
    let mcp_result = apply(&mut session, 0, edits.clone());
    assert_eq!(mcp_result["revision"], 1, "{mcp_result}");
    let mcp_pad = mcp_demo
        .read()
        .board(1)
        .unwrap()
        .pad("P.1")
        .unwrap()
        .clone();
    session.close();

    let cli_demo = Demo::new("polygon-land-cli", None);
    let cli_result = cli_apply(&cli_demo, 0, &edits);
    assert_eq!(cli_result["revision"], 1, "{cli_result}");
    let cli_pad = cli_demo
        .read()
        .board(1)
        .unwrap()
        .pad("P.1")
        .unwrap()
        .clone();
    assert_eq!(mcp_pad, cli_pad);
    assert_eq!(
        cli_pad.shape.unwrap().polygon,
        Some(vec![
            [0, 0],
            [3000, 0],
            [3000, 1000],
            [1000, 1000],
            [1000, 3000],
            [0, 3000]
        ])
    );
}

fn shaped_footprint_edits() -> Value {
    json!([
        {"op":"outline","min":[0,0],"max":[40,30]},
        {"op":"footprint","id":"shaped","revision":1,"description":"shaped pad and slot control","source":"Etchline control verification","courtyard":{"min":[-2,-1],"max":[1,2]},
         "pads":{
           "A":{"at":[1,0],"shape":{"size":[1.4,0.6],"corner_radius":0.1,"rotation":0}},
           "B":{"at":[-1,0],"shape":{"size":[1.6,0.9]},
                "slot":{"center":[-1,0],"width":0.5,"length":1.2,"rotation":0}}
         }},
        {"op":"place","id":"C","part":"shaped","library_revision":1,"at":[10,12],"rotation":0,"side":"top"}
    ])
}

fn write_json(demo: &Demo, name: &str, value: &Value) -> PathBuf {
    let path = demo.root.join(name);
    fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    path
}

fn cli_apply(demo: &Demo, revision: u64, edits: &Value) -> Value {
    let batch = write_json(demo, "batch.json", edits);
    let output = Command::new(BIN)
        .arg("apply")
        .arg(demo.project())
        .arg(revision.to_string())
        .arg(batch)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "CLI apply failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn cli_inspect_report(demo: &Demo, request: &Value) -> Value {
    let request = write_json(demo, "request.json", request);
    let output = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("--request")
        .arg(request)
        .arg(demo.root.join("artifacts"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "CLI inspect failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    report::read(serde_json::from_slice(&output.stdout).unwrap())
}

#[test]
fn quarter_turn_placement_is_equivalent_between_cli_and_mcp() {
    for side in ["top", "bottom"] {
        for (rotation, front_pad) in [
            (0, [11000, 12000]),
            (90, [10000, 13000]),
            (180, [9000, 12000]),
            (270, [10000, 11000]),
        ] {
            let label = format!("{side}-{rotation}-deg");
            let at = [10.0, 12.0];

            let mcp_demo = Demo::new(&format!("mcp-{label}"), None);
            let mut session = mcp_demo.connect();
            apply(&mut session, 0, shaped_footprint_edits());
            let mcp_apply = apply(
                &mut session,
                1,
                json!([move_edit(movement("C", at, rotation, side))]),
            );
            assert_eq!(mcp_apply["revision"], 2);
            let project = mcp_demo.read();
            let board = project.board(2).unwrap();
            let opposite_pad = [20000 - front_pad[0], 24000 - front_pad[1]];
            let (expected_pad, expected_slot, expected_angle) = if side == "top" {
                (front_pad, opposite_pad, i32::from(rotation) * 1000)
            } else {
                (
                    opposite_pad,
                    front_pad,
                    (i32::from(rotation) + 180).rem_euclid(360) * 1000,
                )
            };
            let shaped = board.pad("C.A").unwrap();
            let slot = board.pad("C.B").unwrap().slot.unwrap();
            assert_eq!(shaped.a, expected_pad, "{label}");
            assert_eq!(
                shaped.shape.as_ref().unwrap().rotation_mdeg,
                expected_angle,
                "{label}"
            );
            assert_eq!(slot.center, expected_slot, "{label}");
            assert_eq!(slot.rotation_mdeg, expected_angle, "{label}");
            let mcp_bytes = mcp_demo.bytes();
            let mcp_placement = session
                .tool("inspect", json!({"revision":2,"view":"placement"}))
                .0;
            let mcp_pads = session
                .tool("inspect", json!({"revision":2,"view":"pads"}))
                .0;
            session.close();

            let cli_demo = Demo::new(&format!("cli-{label}"), None);
            cli_apply(&cli_demo, 0, &shaped_footprint_edits());
            let cli_move = json!([move_edit(movement("C", at, rotation, side))]);
            let cli_apply = cli_apply(&cli_demo, 1, &cli_move);
            assert_eq!(cli_apply["revision"], 2);
            assert_eq!(
                mcp_bytes,
                cli_demo.bytes(),
                "project bytes diverge for {label}"
            );

            let cli_placement =
                cli_inspect_report(&cli_demo, &json!({"revision":2,"view":"placement"}));
            let cli_pads = cli_inspect_report(&cli_demo, &json!({"revision":2,"view":"pads"}));

            assert_eq!(
                report::read(mcp_placement),
                cli_placement,
                "placement output diverges between MCP and CLI for {label}"
            );
            assert_eq!(
                report::read(mcp_pads),
                cli_pads,
                "pad snapshot diverges between MCP and CLI for {label}"
            );
        }
    }
}

#[test]
fn quarter_turn_rotation_cycle_preserves_snapshot_geometry() {
    for side in ["top", "bottom"] {
        let label = format!("cycle-{side}");
        let demo = Demo::new(&label, None);
        let mut session = demo.connect();
        apply(&mut session, 0, shaped_footprint_edits());
        let at = [10.0, 12.0];
        let mut revision = 1u64;
        let mut snapshots = Vec::new();
        for rotation in [0, 90, 180, 270, 0] {
            let reply = apply(
                &mut session,
                revision,
                json!([move_edit(movement("C", at, rotation, side))]),
            );
            assert_eq!(reply["revision"], revision + 1, "{label} at {rotation} deg");
            revision += 1;
            let placement = report::read(
                session
                    .tool("inspect", json!({"revision":revision,"view":"placement"}))
                    .0,
            );
            let pads = report::read(
                session
                    .tool("inspect", json!({"revision":revision,"view":"pads"}))
                    .0,
            );
            snapshots.push((placement["courtyards"].clone(), pads["pads"].clone()));
        }
        let (initial, restored) = (snapshots.first().unwrap(), snapshots.last().unwrap());
        assert_eq!(
            initial.0, restored.0,
            "{label} courtyard snapshot not restored after a full rotation cycle"
        );
        assert_eq!(
            initial.1, restored.1,
            "{label} pad snapshot not restored after a full rotation cycle"
        );
        assert_ne!(
            snapshots[0].0, snapshots[1].0,
            "{label} 90-degree turn did not change the asymmetric courtyard placement"
        );
        session.close();
    }
}

#[test]
fn placement_coordinate_checks_reject_edits_atomically() {
    let mut board = Board::default();
    let footprint: Edit = serde_json::from_value(json!({
        "op":"footprint","id":"edge","revision":1,
        "description":"edge coordinate control","source":"Etchline control verification",
        "pads":{"A":{"at":[0,0],"diameter":1}}
    }))
    .unwrap();
    edit(&mut board, footprint, parts::get).unwrap();
    let saved = board.custom.get_mut("edge").unwrap().get_mut(&1).unwrap();
    saved.geometry.holes.push(MechanicalHole {
        at: [i32::MAX, 0],
        diameter: 1000,
        drill_offset: None,
        slot: None,
    });
    saved.geometry.silk.push(SilkLine {
        a: [0, 0],
        b: [1, 0],
        width: 200,
        side: Side::Top,
    });
    let before = board.clone();
    let invalid: Edit = serde_json::from_value(json!({
        "op":"place","id":"E","part":"edge","library_revision":1,
        "at":[200,10],"rotation":0,"side":"top"
    }))
    .unwrap();
    let error = edit(&mut board, invalid, parts::get)
        .unwrap_err()
        .to_string();
    assert!(error.contains("outside"), "{error}");
    assert_eq!(board, before);

    let saved = board.custom.get_mut("edge").unwrap().get_mut(&1).unwrap();
    saved.geometry.holes.clear();
    saved.geometry.silk.clear();
    let valid: Edit = serde_json::from_value(json!({
        "op":"place","id":"E","part":"edge","library_revision":1,
        "at":[200,10],"rotation":0,"side":"top"
    }))
    .unwrap();
    edit(&mut board, valid, parts::get).unwrap();
    assert_eq!(board.components["E"].pads["A"].a, [200_000, 10_000]);
}

#[test]
fn move_coordinate_checks_reject_boundary_without_saving() {
    let demo = Demo::new("checked-move", None);
    let mut session = demo.connect();
    apply(&mut session, 0, shaped_footprint_edits());
    let boundary = apply(
        &mut session,
        1,
        json!([move_edit(movement("C", [199.0, 12.0], 0, "top"))]),
    );
    assert_eq!(boundary["revision"], 2);
    assert_eq!(
        demo.read().board(2).unwrap().pad("C.A").unwrap().a,
        [200_000, 12_000]
    );
    let beyond_pad_range = apply(
        &mut session,
        2,
        json!([move_edit(movement("C", [199.001, 12.0], 0, "top"))]),
    );
    assert_eq!(beyond_pad_range["revision"], 3);
    assert_eq!(
        demo.read().board(3).unwrap().pad("C.A").unwrap().a,
        [200_001, 12_000]
    );
    let before = demo.bytes();
    let rejection = fail(
        &mut session,
        3,
        json!([move_edit(movement("C", [200.001, 12.0], 0, "top"))]),
    );
    assert!(
        rejection["message"].as_str().unwrap().contains("outside"),
        "{rejection}"
    );
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn differential_pair_rules_are_revisioned_and_validate_net_lifecycle() {
    let demo = Demo::new("pair-rules", None);
    let mut session = demo.fixture();
    let pair = json!({"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
        "spacing_mm":0.2,"width_mm":0.25,"member_widths_mm":[0.2,0.3],
        "member_clearances_mm":[0.1,0.4],"max_length_mm":250.5,"max_skew_mm":0});
    assert_eq!(cli_apply(&demo, 1, &json!([pair.clone()]))["revision"], 2);
    let rules = cli_inspect_report(&demo, &json!({"view":"rules","revision":2}));
    assert_eq!(
        rules["differential_pairs"]["BUS"],
        json!({
            "nets":["POWER","SIGNAL"],"spacing_um":200,"width_um":250,
            "member_widths_um":[200,300],"member_clearances_um":[100,400],
            "max_length_um":250500,"max_skew_um":0
        })
    );
    assert_eq!(rules["nets"]["POWER"]["minimums_um"]["trace_width"], 200);
    assert_eq!(rules["nets"]["SIGNAL"]["minimums_um"]["trace_width"], 320);
    assert_eq!(rules["nets"]["POWER"]["minimums_um"]["clearance"], 150);
    assert_eq!(rules["nets"]["SIGNAL"]["minimums_um"]["clearance"], 400);
    let (schema, _) = session.tool("inspect", json!({"topic":"edit:differential_pair"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["nets"]["maxItems"],
        2
    );
    let disconnect = json!({"op":"disconnect","net":"SIGNAL","pads":["U.P","S.P","B.P"]});
    let before = demo.bytes();
    for bad in [
        disconnect.clone(),
        pair,
        json!({"op":"differential_pair","id":"OTHER","nets":["GND","SIGNAL"],"spacing_mm":0.2,"width_mm":0.2}),
        json!({"op":"differential_pair","id":"OTHER","nets":["GND","unknown"],"spacing_mm":0.2,"width_mm":0.2}),
        json!({"op":"differential_pair","id":"OTHER","nets":["GND","GND"],"spacing_mm":0.2,"width_mm":0.2}),
    ] {
        let (reply, _) = session.request(
            "tools/call",
            json!({
                "name":"apply","arguments":{"revision":2,"edits":[bad]}
            }),
        );
        assert_eq!(reply["isError"], true, "{reply}");
        assert_eq!(demo.bytes(), before);
    }
    apply(
        &mut session,
        2,
        json!([{"op":"delete_differential_pair","id":"BUS"},disconnect]),
    );
    assert!(
        report::read(
            session
                .tool("inspect", json!({"view":"rules","revision":3}))
                .0
        )
        .get("differential_pairs")
        .is_none()
    );
    session.tool("tx", json!({"action":"undo","revision":3}));
    assert_eq!(demo.read().board(2).unwrap(), demo.read().board(4).unwrap());
    session.close();
}

#[test]
fn differential_pair_length_and_skew_limits_are_reported_by_cli_and_mcp() {
    let demo = Demo::new("pair-length-checks", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    let edits = json!([
        {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
        {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
        {"op":"track","id":"sig-b","net":"SIGNAL","side":"bottom","from":[13,9],"to":[24,9],"width":0.32}
    ]);
    apply(&mut session, 2, edits);
    assert_eq!(
        demo.read()
            .board(3)
            .unwrap()
            .copper_clearance(Some("POWER"), Some("SIGNAL")),
        5000.0
    );
    assert_eq!(
        demo.read()
            .board(3)
            .unwrap()
            .net_rules("SIGNAL")
            .trace_width,
        600
    );

    let cli = cli_inspect_report(&demo, &json!({"view":"rules","revision":3}));
    let mcp = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    );
    let spacing = |report: &Value| {
        let issue = report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "differential_pair_spacing")
            .unwrap();
        assert_eq!(issue["unit"], "um");
        (
            issue["actual_um"].as_i64().unwrap(),
            issue["limit_um"].as_i64().unwrap(),
        )
    };
    assert_eq!(spacing(&cli), spacing(&mcp));
    for issues in [cli["issues"].clone(), mcp["issues"].clone()] {
        assert!(
            issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_max_length"
                    && issue["actual_um"] == 20000
                    && issue["limit_um"] == 10000
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("pair/BUS"))
            }),
            "{issues}"
        );
        assert!(
            issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_skew"
                    && issue["actual_um"] == 2000
                    && issue["limit_um"] == 1000
            }),
            "{issues}"
        );
        assert!(
            issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_spacing"
                    && issue["limit_um"] == 5000
                    && issue["actual_um"].as_i64().unwrap() < 5000
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("pair/BUS"))
            }),
            "{issues}"
        );
        assert!(
            issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_width"
                    && issue["actual_um"].as_i64().unwrap() < 600
                    && issue["limit_um"] == 600
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("pair/BUS"))
            }),
            "{issues}"
        );
    }
    session.close();
}

#[test]
fn differential_pair_detached_track_skips_length_checks() {
    let demo = Demo::new("pair-detached-length", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.25,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b","net":"SIGNAL","side":"bottom","from":[13,9],"to":[24,9],"width":0.32},
            {"op":"track","id":"orphan","net":"SIGNAL","side":"top","from":[4,16],"to":[8,16],"width":0.32}
        ]),
    );
    let cli_issues =
        cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(cli_issues, mcp_issues);
    let issues = cli_issues.as_array().unwrap();
    assert!(
        issues.iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["reason"] == "detached_track_graph"
                && issue["net"] == "SIGNAL"
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("pair/BUS"))
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/orphan"))
        }),
        "{issues:?}"
    );
    assert!(
        !issues.iter().any(|issue| {
            issue["code"] == "differential_pair_max_length"
                || issue["code"] == "differential_pair_skew"
        }),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue["code"] == "differential_pair_spacing"),
        "{issues:?}"
    );
    session.close();
}

#[test]
fn differential_pair_detects_track_endpoints_inside_lines_and_arcs() {
    for (name, route, branch) in [
        (
            "pair-line-interior-junction",
            json!([
                {"op":"track","id":"sig-main","net":"SIGNAL","side":"top",
                 "from":[6,9],"to":[13,9],"width":0.32},
                {"op":"via","id":"sig-via","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
                {"op":"track","id":"sig-tail","net":"SIGNAL","side":"bottom",
                 "from":[13,9],"to":[24,9],"width":0.32}
            ]),
            json!({"op":"track","id":"sig-branch","net":"SIGNAL","side":"top",
                "from":[10,9],"to":[10,12],"width":0.32}),
        ),
        (
            "pair-arc-interior-junction",
            json!([
                {"op":"arc_track","id":"sig-main","net":"SIGNAL","side":"top",
                 "from":[6,9],"mid":[9.5,11],"to":[13,9],"width":0.32},
                {"op":"via","id":"sig-via","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
                {"op":"track","id":"sig-tail","net":"SIGNAL","side":"bottom",
                 "from":[13,9],"to":[24,9],"width":0.32}
            ]),
            json!({"op":"track","id":"sig-branch","net":"SIGNAL","side":"top",
                "from":[9.5,11],"to":[9.5,14],"width":0.32}),
        ),
    ] {
        let demo = Demo::new(name, None);
        let mut session = demo.fixture();
        apply(
            &mut session,
            1,
            json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
                "spacing_mm":0.2,"width_mm":0.25,"max_length_mm":100,"max_skew_mm":100}]),
        );
        let mut copper = route;
        copper.as_array_mut().unwrap().push(branch);
        apply(&mut session, 2, copper);
        let cli_issues =
            cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
        let mcp_issues = report::read(
            session
                .tool("inspect", json!({"view":"rules","revision":3}))
                .0,
        )["issues"]
            .clone();
        assert_eq!(cli_issues, mcp_issues);
        assert!(
            cli_issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_route_ambiguous"
                    && issue["reason"] == "branched_track_graph"
                    && issue["net"] == "SIGNAL"
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("track/sig-main"))
                    && issue["items"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("track/sig-branch"))
            }),
            "{cli_issues}"
        );
        assert!(
            !cli_issues.as_array().unwrap().iter().any(|issue| {
                issue["code"] == "differential_pair_max_length"
                    || issue["code"] == "differential_pair_skew"
            }),
            "{cli_issues}"
        );
        session.close();
    }
}

#[test]
fn differential_pair_nearby_track_endpoint_is_not_an_interior_junction() {
    let demo = Demo::new("pair-nearby-not-junction", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":0.2,"width_mm":0.25,"max_length_mm":100,"max_skew_mm":100}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"track","id":"sig-main","net":"SIGNAL","side":"top",
             "from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-via","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-tail","net":"SIGNAL","side":"bottom",
             "from":[13,9],"to":[24,9],"width":0.32},
            {"op":"track","id":"sig-nearby","net":"SIGNAL","side":"top",
             "from":[10,10],"to":[10,12],"width":0.32}
        ]),
    );
    let issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert!(
        !issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["reason"] == "branched_track_graph"
        }),
        "{issues}"
    );
    session.close();
}

#[test]
fn differential_pair_length_checks_include_bound_alias_endpoints() {
    let demo = Demo::new("pair-bound-alias-length", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"place","id":"U2","part":"land","library_revision":1,"at":[26,9],"rotation":0,"side":"bottom"},
            {"op":"connect","net":"SIGNAL_ALIAS","pads":["U2.P"]},
            {"op":"assign_net_class","net":"SIGNAL_ALIAS","class":"signal"},
            {"op":"add_schematic_sheet","id":"child","name":"Child"},
            {"op":"schematic_port","sheet":"root","name":"PAIR","net":"SIGNAL","direction":"output"},
            {"op":"schematic_port","sheet":"child","name":"PAIR","net":"SIGNAL_ALIAS","direction":"input"},
            {"op":"bind_schematic_port","child_sheet":"child","port_name":"PAIR"},
            {"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL_ALIAS"],
                "spacing_mm":0.2,"width_mm":0.25,"max_length_mm":100,"max_skew_mm":100}
        ]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"clear_route","net":"SIGNAL_ALIAS"},
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b","net":"SIGNAL","side":"bottom","from":[13,9],"to":[24,9],"width":0.32},
            {"op":"track","id":"sig-alias","net":"SIGNAL_ALIAS","side":"bottom","from":[24,9],"to":[26,9],"width":0.32}
        ]),
    );
    let issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert!(
        !issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "stale_route"
                && (issue["net"] == "SIGNAL" || issue["net"] == "SIGNAL_ALIAS")
        }),
        "{issues}"
    );
    assert!(
        !issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous" && issue["net"] == "SIGNAL_ALIAS"
        }),
        "{issues}"
    );
    session.close();
}

#[test]
fn differential_pair_ambiguous_branch_skips_length_checks_but_keeps_spacing_drc() {
    let demo = Demo::new("pair-ambiguous-length", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[10,9],"width":0.32},
            {"op":"track","id":"sig-a-next","net":"SIGNAL","side":"top","from":[10,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b","net":"SIGNAL","side":"bottom","from":[13,9],"to":[24,9],"width":0.32},
            {"op":"track","id":"sig-branch","net":"SIGNAL","side":"top","from":[10,9],"to":[10,11],"width":0.32}
        ]),
    );
    let cli_issues =
        cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(cli_issues, mcp_issues);
    let issues = cli_issues.as_array().unwrap();
    assert!(
        issues.iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["net"] == "SIGNAL"
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("pair/BUS"))
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/sig-a"))
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/sig-branch"))
        }),
        "{issues:?}"
    );
    assert!(
        !issues.iter().any(|issue| {
            issue["code"] == "differential_pair_max_length"
                || issue["code"] == "differential_pair_skew"
        }),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue["code"] == "differential_pair_spacing"),
        "{issues:?}"
    );
    session.close();
}

#[test]
fn differential_pair_detects_branch_across_a_via() {
    let demo = Demo::new("pair-branch-via", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b1","net":"SIGNAL","side":"bottom","from":[13,9],"to":[18,9],"width":0.32},
            {"op":"track","id":"sig-b2","net":"SIGNAL","side":"bottom","from":[18,9],"to":[24,9],"width":0.32},
            {"op":"via","id":"sig-branch-via","net":"SIGNAL","at":[18,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-branch","net":"SIGNAL","side":"top","from":[18,9],"to":[18,11],"width":0.32}
        ]),
    );

    let issues = cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    assert!(
        !issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_max_length"
                || issue["code"] == "differential_pair_skew"
        }),
        "{issues}"
    );
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(issues, mcp_issues);
    assert!(
        issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["net"] == "SIGNAL"
                && issue["reason"] == "branched_track_graph"
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/sig-branch"))
        }),
        "{issues}"
    );
    session.close();
}

#[test]
fn differential_pair_does_not_join_cross_layer_tracks_without_a_via() {
    let demo = Demo::new("pair-cross-layer-no-via", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b1","net":"SIGNAL","side":"bottom","from":[13,9],"to":[18,9],"width":0.32},
            {"op":"track","id":"sig-b2","net":"SIGNAL","side":"bottom","from":[18,9],"to":[24,9],"width":0.32},
            {"op":"track","id":"unconnected-top","net":"SIGNAL","side":"top","from":[18,9],"to":[18,11],"width":0.32}
        ]),
    );
    let cli_issues =
        cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(cli_issues, mcp_issues);
    assert!(
        cli_issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["reason"] == "detached_track_graph"
                && issue["net"] == "SIGNAL"
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/unconnected-top"))
        }),
        "{cli_issues:?}"
    );
    session.close();
}

#[test]
fn differential_pair_branch_detection_respects_partial_via_spans() {
    let demo = Demo::new("pair-partial-via-branch", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"track","id":"sig-a","net":"SIGNAL","side":"top","from":[6,9],"to":[13,9],"width":0.32},
            {"op":"via","id":"sig-transition","net":"SIGNAL","at":[13,9],"diameter":0.8,"drill":0.4},
            {"op":"track","id":"sig-b1","net":"SIGNAL","side":"bottom","from":[13,9],"to":[18,9],"width":0.32},
            {"op":"track","id":"sig-b2","net":"SIGNAL","side":"bottom","from":[18,9],"to":[24,9],"width":0.32},
            {"op":"via","id":"sig-partial","net":"SIGNAL","at":[18,9],"diameter":0.8,"drill":0.4,"span":{"from":"top","to":"signal"}},
            {"op":"inner_track","id":"unconnected-plane","net":"SIGNAL","layer":"plane","from":[18,9],"to":[18,11],"width":0.32}
        ]),
    );
    let cli_issues =
        cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(cli_issues, mcp_issues);
    assert!(
        cli_issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous"
                && issue["reason"] == "detached_track_graph"
                && issue["net"] == "SIGNAL"
                && issue["items"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("track/unconnected-plane"))
        }),
        "{cli_issues:?}"
    );
    session.close();
}

#[test]
fn differential_pair_keeps_disjoint_vias_at_one_coordinate_separate() {
    let demo = Demo::new("pair-disjoint-vias", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":5,"width_mm":0.6,"max_length_mm":10,"max_skew_mm":1}]),
    );
    apply(
        &mut session,
        2,
        json!([
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"via","id":"upper-blind","net":"SIGNAL","at":[18,9],"diameter":0.8,"drill":0.4,"span":{"from":"top","to":"signal"}},
            {"op":"via","id":"lower-blind","net":"SIGNAL","at":[18,9],"diameter":0.8,"drill":0.4,"span":{"from":"plane","to":"bottom"}},
            {"op":"track","id":"upper-top","net":"SIGNAL","side":"top","from":[18,9],"to":[18,11],"width":0.32},
            {"op":"inner_track","id":"upper-inner","net":"SIGNAL","layer":"signal","from":[18,9],"to":[20,9],"width":0.32},
            {"op":"inner_track","id":"lower-inner","net":"SIGNAL","layer":"plane","from":[18,9],"to":[18,11],"width":0.32},
            {"op":"track","id":"lower-bottom","net":"SIGNAL","side":"bottom","from":[18,9],"to":[20,9],"width":0.32}
        ]),
    );
    let cli_issues =
        cli_inspect_report(&demo, &json!({"view":"rules","revision":3}))["issues"].clone();
    let mcp_issues = report::read(
        session
            .tool("inspect", json!({"view":"rules","revision":3}))
            .0,
    )["issues"]
        .clone();
    assert_eq!(cli_issues, mcp_issues);
    assert!(
        !cli_issues.as_array().unwrap().iter().any(|issue| {
            issue["code"] == "differential_pair_route_ambiguous" && issue["net"] == "SIGNAL"
        }),
        "{cli_issues:?}"
    );
    session.close();
}

#[test]
fn coupled_differential_pair_route_commits_both_legs_on_a_shared_layer() {
    let demo = Demo::new("pair-routing", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":0.2,"width_mm":0.25}]),
    );
    let routed = session
        .tool("apply", json!({"revision":2,"route":"route pair BUS"}))
        .0;
    assert_eq!(routed["unresolved"], json!([]), "{routed}");
    assert_eq!(routed["revision"], 3);
    let project = demo.read();
    let board = project.board(3).unwrap();
    for net in ["POWER", "SIGNAL"] {
        assert!(board.tracks.values().any(|track| track.net == net));
    }
    let route_layers = |net: &str| {
        board
            .tracks
            .values()
            .filter(|track| track.net == net)
            .map(|track| match &track.layer {
                etchline::model::TrackLayer::Outer { side } => format!("{side:?}"),
                etchline::model::TrackLayer::Inner { layer } => layer.clone(),
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert!(!route_layers("POWER").is_disjoint(&route_layers("SIGNAL")));
    assert!(
        report::read(
            session
                .tool("inspect", json!({"view":"rules","revision":3}))
                .0
        )["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "differential_pair_spacing")
    );
    session.close();

    let cli_demo = Demo::new("pair-routing-cli", None);
    let mut cli_session = cli_demo.fixture();
    apply(
        &mut cli_session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":0.2,"width_mm":0.25}]),
    );
    cli_session.close();
    let output = Command::new(BIN)
        .args([
            "route",
            cli_demo.project().to_str().unwrap(),
            "2",
            "pair",
            "BUS",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli_result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli_result["revision"], 3);
    assert_eq!(cli_result["unresolved"], json!([]));
}

#[test]
fn failed_coupled_pair_route_discards_both_candidate_legs() {
    let demo = Demo::new("pair-routing-rollback", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"differential_pair","id":"BUS","nets":["POWER","SIGNAL"],
            "spacing_mm":50,"width_mm":0.25}]),
    );
    let project = demo.read();
    let mut candidate = project.board(2).unwrap().clone();
    let before = candidate.clone();
    let unresolved = etchline::router::route(&mut candidate, "route pair BUS").unwrap();
    assert!(!unresolved.is_empty());
    assert_eq!(candidate, before);
    session.close();
}

#[test]
fn via_stitching_uses_filled_outer_layers_deterministically_through_cli_and_mcp() {
    fn edits() -> Value {
        json!([
            {"op":"delete_copper_pour"},
            {"op":"copper_pour","id":"ground-top","net":"GND","layer":"top",
                "min":[0,0],"max":[30,20],"connection":"solid"},
            {"op":"copper_pour","id":"ground-bottom","net":"GND","layer":"bottom",
                "min":[0,0],"max":[30,20],"connection":"solid"},
            {"op":"keepout","id":"logic-clearance","min":[9,5],"max":[16,15]},
            {"op":"stitch_vias","id_prefix":"GND-STITCH","net":"GND","pitch_mm":5,
                "clearance_mm":0.25,"edge_setback_mm":1,"avoid_keepouts":true}
        ])
    }
    let mcp_demo = Demo::new("via-stitch-mcp", None);
    let mut session = mcp_demo.fixture();
    apply(&mut session, 1, edits());
    let mcp_vias = mcp_demo.read().board(2).unwrap().vias.clone();
    let stitched: Vec<_> = mcp_vias
        .iter()
        .filter(|(id, _)| id.starts_with("GND-STITCH-"))
        .collect();
    assert!(!stitched.is_empty());
    assert!(stitched.iter().all(|(_, via)| via.net == "GND"));
    let board = mcp_demo.read();
    let board = board.board(2).unwrap();
    assert!(stitched.iter().all(|(_, via)| {
        !board.keepouts["logic-clearance"].contains(via.at)
            && via.at[0] - via.diameter / 2 >= 1000
            && via.at[1] - via.diameter / 2 >= 1000
            && board.outline.unwrap().max[0] - via.at[0] - via.diameter / 2 >= 1000
            && board.outline.unwrap().max[1] - via.at[1] - via.diameter / 2 >= 1000
    }));
    let (schema, _) = session.tool("inspect", json!({"topic":"edit:stitch_vias"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["pitch_mm"]["type"],
        "number"
    );
    let before = mcp_demo.bytes();
    let (failed, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":2,"edits":[{
            "op":"stitch_vias","id_prefix":"bad","net":"GND","pitch_mm":0.1
        }]}}),
    );
    assert_eq!(failed["isError"], true);
    assert_eq!(mcp_demo.bytes(), before);
    session.close();

    let cli_demo = Demo::new("via-stitch-cli", None);
    let cli_session = cli_demo.fixture();
    cli_apply(&cli_demo, 1, &edits());
    let cli_vias = cli_demo.read().board(2).unwrap().vias.clone();
    assert_eq!(cli_vias, mcp_vias);
    cli_session.close();
}

#[test]
fn moving_between_anchors_preserves_component_local_pad_and_slot_geometry() {
    let demo = Demo::new("component-local-moves", None);
    let mut session = demo.connect();
    apply(&mut session, 0, shaped_footprint_edits());
    let baseline = report::read(
        session
            .tool("inspect", json!({"revision":1,"view":"pads"}))
            .0,
    );
    let mut revision = 1u64;
    for pose in [
        movement("C", [14.0, 12.0], 90, "top"),
        movement("C", [14.0, 17.0], 180, "bottom"),
        movement("C", [10.0, 12.0], 0, "top"),
    ] {
        let reply = apply(&mut session, revision, json!([move_edit(pose)]));
        revision += 1;
        assert_eq!(reply["revision"], revision);
    }
    let restored = report::read(
        session
            .tool("inspect", json!({"revision":revision,"view":"pads"}))
            .0,
    );
    assert_eq!(baseline["pads"], restored["pads"]);

    let request = demo.root.join("local-geometry.json");
    fs::write(
        &request,
        serde_json::to_vec(&json!({"revision":revision,"view":"pads"})).unwrap(),
    )
    .unwrap();
    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("--request")
        .arg(request)
        .arg(demo.root.join("cli-artifacts"))
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(report::read(cli_reply)["pads"], baseline["pads"]);
    session.close();
}

#[test]
fn arbitrary_component_rotation_is_revisioned_and_used_for_pad_geometry() {
    for side in ["top", "bottom"] {
        let demo = Demo::new(&format!("rotation-{side}"), None);
        let mut session = demo.connect();
        let reply = apply(
            &mut session,
            0,
            json!([
                {"op":"outline","min":[0,0],"max":[30,25]},
                {"op":"footprint","id":"angled","revision":1,
                 "description":"Asymmetric angle control","source":"Etchline tests","assembly":"smd",
                 "pads":{"A":{"at":[1.013,0.427],"shape":{"size":[1.2,0.5],"rotation":0}},
                         "B":{"at":[-0.4,0.8],"diameter":2.0,"slot":{"center":[-0.4,0.8],"width":0.5,"length":1.2,"rotation":17.123}}}},
                {"op":"place","id":"A1","part":"angled","library_revision":1,
                 "at":[10,10],"rotation":45.0,"side":side},
                {"op":"silk_text","id":"angled-label","text":"R","at":[20,15],
                 "side":"top","rotation":33.333,"height":1,"width":0.15}
            ]),
        );
        assert_eq!(reply["revision"], 1);
        let project = demo.read();
        let component = project.board(1).unwrap().components.get("A1").unwrap();
        assert_eq!(component.rotation_mdeg, Some(45_000));
        let kicad = session
            .tool("export", json!({"revision":1,"format":"kicad_pcb"}))
            .0;
        assert!(kicad["omissions"].as_array().unwrap().iter().any(|item| {
            item.as_str()
                .unwrap()
                .contains("rounded to KiCad's 1 µm grid")
        }));
        let kicad_board = fs::read_to_string(path(&kicad, "kicad_pcb")).unwrap();
        assert!(kicad_board.contains("(at 10 10 -45.000)"), "{kicad_board}");
        let fab = session
            .tool("export", json!({"revision":1,"format":"fab"}))
            .0;
        let bytes = fs::read(path(&fab, "zip")).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut placement = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("placement.csv").unwrap(),
            &mut placement,
        )
        .unwrap();
        assert!(
            placement
                .lines()
                .any(|line| line.starts_with("A1,angled,1,") && line.ends_with(",315.000")),
            "{placement}"
        );
        let pad_report = session
            .tool("inspect", json!({"revision":1,"view":"pads"}))
            .0;
        let initial_pads = report::read(pad_report)["pads"].clone();
        let roundtrip = Demo::new(&format!("kicad-rotation-{side}"), None);
        let mut imported = roundtrip.connect();
        let import_reply = imported
            .tool(
                "import",
                json!({"revision":0,"format":"kicad_pcb","path":path(&kicad,"kicad_pcb")}),
            )
            .0;
        assert_eq!(import_reply["revision"], 1);
        let imported_pads =
            report::read(imported.tool("inspect", json!({"view":"pads"})).0)["pads"].clone();
        assert_eq!(
            imported_pads["A1.A"]["land_um"],
            initial_pads["A1.A"]["land_um"]
        );
        assert_eq!(
            imported_pads["A1.B"]["land_um"],
            initial_pads["A1.B"]["land_um"]
        );
        assert_eq!(
            imported_pads["A1.B"]["slot_um"],
            initial_pads["A1.B"]["slot_um"]
        );
        imported.close();
        let silk = report::read(session.tool("inspect", json!({"view":"silkscreen"})).0);
        assert_eq!(silk["text"]["angled-label"]["rotation_mdeg"], 33333);
        assert!(
            !silk["strokes"]["angled-label"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let pad = initial_pads["A1.A"]["land_um"]["center"].clone();
        let coordinate = if side == "top" {
            json!([10414, 11018])
        } else {
            json!([8982, 9586])
        };
        assert_eq!(pad, coordinate);

        let cli_move = cli_apply(
            &demo,
            1,
            &json!([{"op":"move_component","id":"A1","at":[12,10],
                "rotation":61.234,"side":side}]),
        );
        assert_eq!(cli_move["revision"], 2);
        apply(
            &mut session,
            2,
            json!([{"op":"move_component","id":"A1","at":[10,10],
                "rotation":45,"side":side}]),
        );
        let restored = report::read(
            session
                .tool("inspect", json!({"revision":3,"view":"pads"}))
                .0,
        );
        assert_eq!(restored["pads"], initial_pads);

        let before = demo.bytes();
        let error = fail(
            &mut session,
            3,
            json!([{"op":"move_component","id":"A1","at":[11,10],
                "rotation":45.0001,"side":side}]),
        );
        assert!(error.to_string().contains("millidegree"));
        assert_eq!(demo.bytes(), before);
        session.close();
    }
}

#[test]
fn mapped_pair_persists_terminal_order_and_breakout_through_reopen_and_undo() {
    let demo = Demo::new("mapped-pair", None);
    let mut session = demo.connect();
    apply(
        &mut session,
        0,
        json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"DP","pins":["C1.1","C2.1"]},
            {"op":"connect_pins","net":"DM","pins":["C1.2","C2.2"]}
        ]),
    );
    let mut definition = json!({
        "op":"differential_pair","id":"USB","nets":["DP","DM"],
        "spacing_mm":0.2,"width_mm":0.25,"terminals":{
            "start":{"positive":"C1.1","negative":"C1.2"},
            "goal":{"positive":"C2.1","negative":"C2.2"}
        }
    });
    let before = demo.bytes();
    let mut swapped = definition.clone();
    swapped["terminals"]["goal"] = json!({"positive":"C2.2","negative":"C2.1"});
    let error = fail(&mut session, 1, json!([swapped]));
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("goal positive pad C2.2")
    );
    assert_eq!(demo.bytes(), before);
    assert_eq!(cli_apply(&demo, 1, &json!([definition]))["revision"], 2);
    let saved = demo.read();
    let first = &saved.board(2).unwrap().differential_pairs["USB"];
    assert_eq!(first.max_breakout_um(), 500);
    assert_eq!(
        serde_json::from_slice::<Value>(&demo.bytes()).unwrap()["format"],
        21
    );
    assert_eq!(
        cli_inspect_report(&demo, &json!({"view":"rules"}))["differential_pairs"]["USB"]["terminals"],
        definition["terminals"]
    );

    definition["max_breakout_mm"] = json!(0.75);
    assert_eq!(
        apply(
            &mut session,
            2,
            json!([
                {"op":"delete_differential_pair","id":"USB"}, definition
            ])
        )["revision"],
        3
    );
    let changed = demo.read();
    assert_eq!(
        changed.board(3).unwrap().differential_pairs["USB"].max_breakout_um(),
        750
    );
    assert_eq!(
        session.tool("tx", json!({"action":"undo","revision":3})).0["revision"],
        4
    );
    assert_eq!(
        &demo.read().board(4).unwrap().differential_pairs["USB"],
        first
    );
    session.close();
}

#[test]
fn stale_pair_finding_names_the_reassigned_terminal_and_preserves_the_mapping() {
    let demo = Demo::new("stale-pair", None);
    let mut session = demo.connect();
    apply(
        &mut session,
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[20,16]},
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"DP","pins":["C1.1","C2.1"]},
            {"op":"connect_pins","net":"DM","pins":["C1.2","C2.2"]},
            {"op":"differential_pair","id":"USB","nets":["DP","DM"],"spacing_mm":0.2,"width_mm":0.25,
                "terminals":{"start":{"positive":"C1.1","negative":"C1.2"},
                             "goal":{"positive":"C2.1","negative":"C2.2"}}}
        ]),
    );
    let reassign = json!([
        {"op":"disconnect_pins","net":"DP","pins":["C2.1"]},
        {"op":"connect_pins","net":"OTHER","pins":["C2.1"]}
    ]);
    let before = demo.bytes();
    let preview = session
        .tool(
            "apply",
            json!({"revision":1,"dry_run":true,"edits":reassign}),
        )
        .0;
    let expected = json!({"code":"differential_pair_terminal_stale","net":"DP",
        "items":["pair/USB","C2.1"],"reason":"reassigned_pad"});
    assert!(
        preview["drc"]["added"]
            .as_array()
            .unwrap()
            .contains(&expected)
    );
    assert_eq!(demo.bytes(), before);
    apply(&mut session, 1, reassign);
    let rules = cli_inspect_report(&demo, &json!({"view":"rules"}));
    assert!(rules["issues"].as_array().unwrap().contains(&expected));
    assert_eq!(
        rules["differential_pairs"]["USB"]["terminals"]["goal"]["positive"],
        "C2.1"
    );
    session.tool("tx", json!({"revision":2,"action":"undo"}));
    assert_eq!(demo.read().board(1).unwrap(), demo.read().board(3).unwrap());
    session.close();
}

fn coupled_terminal_board() -> Value {
    json!([
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"footprint","id":"EDGE","revision":1,"description":"Pair terminal","source":"test",
            "pads":{"P":{"at":[0,0],"diameter":0.6},"N":{"at":[0,1],"diameter":0.6}}},
        {"op":"place","id":"J1","part":"EDGE","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"place","id":"J2","part":"EDGE","library_revision":1,"at":[16,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"DP","pads":["J1.P","J2.P"]},
        {"op":"connect","net":"DM","pads":["J1.N","J2.N"]},
        {"op":"differential_pair","id":"BUS","nets":["DP","DM"],"width_mm":0.25,"spacing_mm":0.25,
            "terminals":{"start":{"positive":"J1.P","negative":"J1.N"},
                         "goal":{"positive":"J2.P","negative":"J2.N"}}}
    ])
}

#[test]
fn coupled_mode_replays_through_cli_and_mcp_with_atomic_previews() {
    let cli = Demo::new("coupled-cli", None);
    let mcp = Demo::new("coupled-mcp", None);
    let mut session = mcp.connect();
    apply(&mut session, 0, coupled_terminal_board());
    let before = mcp.bytes();
    fs::write(cli.project(), &before).unwrap();
    let cli_route = |flags: &[&str]| {
        let output = Command::new(BIN)
            .arg("route")
            .arg(cli.project())
            .args(["1", "pair", "BUS", "--coupled", "--search-stats"])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let mcp_route =
        |session: &mut mcp::Session, dry_run| {
            session.tool("apply",json!({
        "revision":1,"route":"route pair BUS --coupled --search-stats","dry_run":dry_run
    })).0
        };
    assert_eq!(cli_route(&["--dry-run"]), mcp_route(&mut session, true));
    assert_eq!(cli.bytes(), before);
    assert_eq!(mcp.bytes(), before);
    let cli_reply = cli_route(&[]);
    assert_eq!(cli_reply, mcp_route(&mut session, false));
    assert_eq!(cli_reply["search_stats"]["coupled"]["layer"], "top");
    assert_eq!(cli.read().board(2).unwrap(), mcp.read().board(2).unwrap());
    session.close();
}

#[test]
fn blocked_coupled_corridor_reports_an_object_and_rejected_mate() {
    let demo = Demo::new("coupled-blocker", None);
    let mut session = demo.connect();
    let mut edits = coupled_terminal_board();
    edits.as_array_mut().unwrap().push(json!({
        "op":"keepout","id":"wall","min":[9,0],"max":[10,16]
    }));
    apply(&mut session, 0, edits);
    let before = demo.bytes();
    let request = json!({"revision":1,"route":"route pair BUS --coupled --search-nodes 2000"});
    let result = session
        .request("tools/call", json!({"name":"apply","arguments":request}))
        .0;
    assert_eq!(result["isError"], true, "{result}");
    let error: Value =
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    let details = &error["details"]["coupled"];
    assert_eq!(details["pair"], "BUS");
    let blocker = &details["blocker"];
    assert_eq!(blocker["object"], "keepout/wall", "{details}");
    assert!(matches!(
        blocker["obstructed_leg"].as_str(),
        Some("positive" | "negative")
    ));
    assert_eq!(blocker["mate_at_um"].as_array().unwrap().len(), 2);
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn coupled_route_preserves_polarity_and_clearance_on_rotated_bottom_connectors() {
    let mut routed = Vec::new();
    for side in [Side::Top, Side::Bottom] {
        let mut edits = coupled_terminal_board();
        if side == Side::Bottom {
            for change in edits.as_array_mut().unwrap() {
                if change["op"] == "place" {
                    change["rotation"] = json!(180);
                    change["side"] = json!("bottom");
                    change["at"][1] = json!(6);
                }
            }
        }
        let mut board = Board::default();
        for change in serde_json::from_value::<Vec<Edit>>(edits).unwrap() {
            edit(&mut board, change, parts::get).unwrap();
        }
        let pair = &board.differential_pairs["BUS"];
        let plan = etchline::router::plan_coupled_pair(&board, pair)
            .unwrap()
            .unwrap();
        assert_eq!(plan.layer.face(), Some(side));
        for (path, pad) in plan.paths_um.iter().zip(["P", "N"]) {
            assert_eq!(
                path.first(),
                Some(&board.pad(&format!("J1.{pad}")).unwrap().a)
            );
            assert_eq!(
                path.last(),
                Some(&board.pad(&format!("J2.{pad}")).unwrap().a)
            );
        }
        etchline::router::apply_coupled_plan(&mut board, "BUS", &plan).unwrap();
        assert!(etchline::geometry::check(&board).is_empty());
        let copper = etchline::geometry::items(&board);
        let positive = copper
            .iter()
            .filter(|item| item.id.starts_with("track/") && item.net == Some("DP"));
        let min_gap = positive
            .flat_map(|first| {
                copper
                    .iter()
                    .filter(|item| item.id.starts_with("track/") && item.net == Some("DM"))
                    .map(move |second| first.copper.gap(&second.copper))
            })
            .fold(f64::INFINITY, f64::min);
        assert!(min_gap >= 250.0 - 1e-7);
        routed.push(min_gap);
    }
    assert!((routed[0] - routed[1]).abs() < 1e-7);
}

#[test]
fn pair_length_report_keeps_arc_and_straight_lengths_separate_from_barrel_depth() {
    let demo = Demo::new("pair-via-length", None);
    let mut session = demo.connect();
    let mut edits = coupled_terminal_board();
    edits.as_array_mut().unwrap().extend([
        json!({"op":"set_copper_layers","inner":["L2","L3"]}),
        json!({"op":"track","id":"part","net":"DP","side":"top","from":[7,7],"to":[10,7],"width":0.25}),
        json!({"op":"via","id":"blind","net":"DP","at":[7,7],"diameter":0.6,"drill":0.3,
            "span":{"from":"top","to":"L2"}}),
        json!({"op":"via","id":"through","net":"DM","at":[11,7],"diameter":0.6,"drill":0.3}),
        json!({"op":"arc_track","id":"half","net":"DM","side":"top",
            "from":[12,8],"mid":[13,9],"to":[14,8],"width":0.25}),
    ]);
    apply(&mut session, 0, edits);
    let snapshot = demo.read();
    let thickness = i64::from(snapshot.board(1).unwrap().thickness_um());
    let cli = cli_inspect_report(&demo, &json!({"view":"rules"}));
    let mcp = report::read(session.tool("inspect", json!({"view":"rules"})).0);
    let key = "differential_pair_lengths";
    assert_eq!(cli[key], mcp[key]);
    assert_eq!(
        cli[key]["BUS"]["DP"],
        json!({
            "planar_track_length_um":3000,
            "estimated_via_barrel_depth_um":((thickness as f64)/3.0).round() as i64,
            "via_barrel_depths_um":{"via/blind":((thickness as f64)/3.0).round() as i64}
        })
    );
    assert_eq!(
        cli[key]["BUS"]["DM"],
        json!({
            "planar_track_length_um":3142,"estimated_via_barrel_depth_um":thickness,
            "via_barrel_depths_um":{"via/through":thickness}
        })
    );
    session.close();
}

#[test]
fn paired_transition_budget_exhaustion_preserves_project_bytes_on_both_clients() {
    let demo = Demo::new("paired-transition-budget", None);
    let mut session = demo.connect();
    let mut edits = coupled_terminal_board();
    edits.as_array_mut().unwrap().push(json!({
        "op":"keepout","id":"top-wall","min":[8,0],"max":[10,16],"layers":["top"]
    }));
    apply(&mut session, 0, edits);
    let before = demo.bytes();
    let result = session
        .request(
            "tools/call",
            json!({"name":"apply","arguments":{
                "revision":1,"route":"route pair BUS --coupled --search-nodes 1"
            }}),
        )
        .0;
    assert_eq!(result["isError"], true);
    let mcp: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    let output = Command::new(BIN)
        .arg("route")
        .arg(demo.project())
        .args([
            "1",
            "pair",
            "BUS",
            "--coupled",
            "--search-nodes",
            "1",
            "--dry-run",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let cli: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(cli, mcp);
    assert_eq!(cli["details"]["coupled"]["stop"], "search_limit");
    assert_eq!(cli["details"]["coupled"]["expanded_states"], 1);
    assert_eq!(cli["details"]["coupled"]["via_candidates_considered"], 1);
    assert_eq!(demo.bytes(), before);
    let saved = demo.read();
    let unchanged = saved.board(1).unwrap();
    assert!(unchanged.tracks.is_empty());
    assert!(unchanged.vias.is_empty());
    session.close();
}

fn skewed_pair_tracks() -> Value {
    let mut edits = coupled_terminal_board();
    edits.as_array_mut().unwrap().extend([
        json!({"op":"track","id":"p","net":"DP","side":"top","from":[7,9],"to":[17,9],"width":0.25}),
        json!({"op":"track","id":"n","net":"DM","side":"top","from":[7,9.5],"to":[18,9.5],"width":0.25}),
    ]);
    edits
}

#[test]
fn pair_tuning_preview_reports_residual_skew_and_keeps_the_revision() {
    let demo = Demo::new("pair-tuning-preview", None);
    let mut session = demo.connect();
    apply(&mut session, 0, skewed_pair_tracks());
    let before = demo.bytes();
    let request = json!({"view":"pair_tuning","pair_tuning":{"pair":"BUS","max_added_mm":0.4,"search_nodes":20}});
    let preview = session.tool("inspect", request.clone()).0;
    assert_eq!(preview["revision"], 1);
    assert_eq!(preview["baseline_skew_um"], 1000);
    assert_eq!(preview["alternatives"][0]["residual_skew_um"], 600);
    assert_eq!(preview["alternatives"][0]["track"], "p");
    let request = write_json(&demo, "tuning.json", &request);
    let output = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("--request")
        .arg(request)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        preview
    );
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn selected_timing_plan_rechecks_the_preview_geometry_and_retains_copper_locks() {
    let demo = Demo::new("selected-pair-tuning", None);
    let mut session = demo.connect();
    let mut edits = skewed_pair_tracks();
    edits
        .as_array_mut()
        .unwrap()
        .push(json!({"op":"lock_copper","objects":["track/n"]}));
    apply(&mut session, 0, edits);
    let before = demo.bytes();
    let result = session
        .tool(
            "inspect",
            json!({
                "view":"pair_tuning","pair_tuning":{"pair":"BUS","max_added_mm":0.4}
            }),
        )
        .0;
    let selected = &result["alternatives"][0]["edit"];
    assert_eq!(selected["op"], "apply_pair_tuning", "{result}");
    let mut invalid = selected.clone();
    invalid["expected_path_um"][1][1] = json!(8000);
    assert_eq!(
        fail(&mut session, 1, json!([invalid]))["message"],
        "selected tuning geometry is stale"
    );
    assert_eq!(demo.bytes(), before);
    let dry = session
        .tool(
            "apply",
            json!({"revision":1,"dry_run":true,"edits":[selected]}),
        )
        .0;
    assert_eq!(dry["copper"]["by_net"]["DP"]["length_um"]["delta"], 400);
    assert_eq!(demo.bytes(), before);
    apply(&mut session, 1, json!([selected]));
    let project = demo.read();
    let earlier = project.board(1).unwrap();
    let later = project.board(2).unwrap();
    assert_eq!(later.locked_copper, earlier.locked_copper);
    assert_eq!(later.tracks["n"], earlier.tracks["n"]);
    assert_eq!(
        later
            .tracks
            .values()
            .filter(|track| track.net == "DP")
            .count(),
        3
    );
    session.tool("tx", json!({"action":"undo","revision":2}));
    assert_eq!(demo.read().board(3).unwrap(), earlier);
    session.close();
}

#[test]
fn pair_overlay_marks_the_tuned_interval_in_the_copper_view() {
    let demo = Demo::new("pair-interval-svg", None);
    let mut session = demo.connect();
    apply(&mut session, 0, skewed_pair_tracks());
    let preview = session
        .tool(
            "inspect",
            json!({
                "view":"pair_tuning","pair_tuning":{"pair":"BUS","max_added_mm":0.4}
            }),
        )
        .0;
    apply(&mut session, 1, json!([preview["alternatives"][0]["edit"]]));
    let options = json!({"format":"svg","side":"top","uncoupled_pair":"BUS"});
    let response = session.tool("export", options).0;
    let overlay = fs::read_to_string(response["svg"].as_str().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&overlay).unwrap();
    let group = doc
        .descendants()
        .find(|node| node.attribute("id") == Some("pair-uncoupled"))
        .unwrap();
    assert_eq!(group.attribute("data-pair"), Some("BUS"));
    assert!(
        group
            .children()
            .any(|node| node.attribute("data-track") == Some("p"))
    );
    let output = Command::new(BIN)
        .arg("export")
        .arg(demo.project())
        .args(["2", "--svg", "--side", "top", "--pair", "BUS"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        fs::read_to_string(cli["svg"].as_str().unwrap()).unwrap(),
        overlay
    );
    session.close();
}

#[test]
fn a_tuned_coupled_route_preserves_planar_lengths_through_fabrication_and_kicad() {
    let demo = Demo::new("tuned-pair-fabrication", None);
    let mut session = demo.connect();
    let mut edits = coupled_terminal_board();
    let batch = edits.as_array_mut().unwrap();
    batch.insert(2,json!({
        "op":"footprint","id":"SKEW","revision":1,"description":"Offset pair terminal","source":"test",
        "pads":{"P":{"at":[0,0],"diameter":0.6},"N":{"at":[0.7,1],"diameter":0.6}}
    }));
    batch
        .iter_mut()
        .find(|edit| edit["op"] == "place" && edit["id"] == "J2")
        .unwrap()["part"] = json!("SKEW");
    apply(&mut session, 0, edits);
    assert_eq!(
        session
            .tool(
                "apply",
                json!({
                    "revision":1,"route":"route pair BUS --coupled"
                })
            )
            .0["revision"],
        2
    );
    let preview = session
        .tool(
            "inspect",
            json!({
                "view":"pair_tuning","pair_tuning":{"pair":"BUS","max_added_mm":0.4}
            }),
        )
        .0;
    let preview = if preview.get("report").is_some() {
        report::read(preview)
    } else {
        preview
    };
    assert!(preview["baseline_skew_um"].as_u64().unwrap() > 0);
    assert_eq!(preview["alternatives"][0]["residual_skew_um"], 0);
    apply(&mut session, 2, json!([preview["alternatives"][0]["edit"]]));

    let fab = session.tool("export", json!({"format":"fab"})).0;
    assert_eq!(fab["check_status"], "pass", "{fab}");
    let file = std::fs::File::open(fab["zip"].as_str().unwrap()).unwrap();
    let mut bundle = zip::ZipArchive::new(file).unwrap();
    assert!(bundle.by_name("copper-top.gbr").unwrap().size() > 0);
    let pcb = session.tool("export", json!({"format":"kicad_pcb"})).0;
    let imported = Demo::new("tuned-pair-reimport", None);
    let mut reader = imported.connect();
    let reply = reader
        .tool(
            "import",
            json!({
                "revision":0,"format":"kicad_pcb","path":pcb["kicad_pcb"]
            }),
        )
        .0;
    assert_eq!(reply["revision"], 1, "{reply}");
    let lengths = |board: &Board| {
        ["DP", "DM"].map(|net| {
            board
                .tracks
                .values()
                .filter(|track| track.net == net)
                .map(|track| {
                    let [x, y] =
                        std::array::from_fn(|axis| f64::from(track.a[axis] - track.b[axis]));
                    x.hypot(y)
                })
                .sum::<f64>()
        })
    };
    let source = demo.read();
    let reference = lengths(source.board(3).unwrap());
    let untuned = lengths(source.board(2).unwrap());
    assert!((reference[0] - reference[1]).abs() < (untuned[0] - untuned[1]).abs());
    let reloaded = imported.read();
    for (expected, actual) in reference
        .into_iter()
        .zip(lengths(reloaded.board(1).unwrap()))
    {
        assert!((actual - expected).abs() <= 1.0, "{actual} vs {expected}");
    }
    reader.close();
    session.close();
}

#[test]
fn pair_length_reports_unequal_physical_transition_depths() {
    let demo = Demo::new("pair-physical-via-length", None);
    let mut session = demo.connect();
    let mut edits = coupled_terminal_board();
    edits.as_array_mut().unwrap().extend([
        json!({"op":"set_physical_stackup","inner":["L2","L3"],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"L2","thickness_mm":0.018},
                {"layer":"L3","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.07}],
            "dielectrics":[{"upper":"top","lower":"L2","thickness_mm":0.10},
                {"upper":"L2","lower":"L3","thickness_mm":1.242},
                {"upper":"L3","lower":"bottom","thickness_mm":0.10}]}),
        json!({"op":"via","id":"positive","net":"DP","at":[7,7],"diameter":0.6,"drill":0.3,
            "span":{"from":"top","to":"L2"}}),
        json!({"op":"via","id":"negative","net":"DM","at":[11,7],"diameter":0.6,"drill":0.3,
            "span":{"from":"L3","to":"bottom"}}),
    ]);
    apply(&mut session, 0, edits);
    let report = report::read(session.tool("inspect", json!({"view":"rules"})).0);
    let pair = &report["differential_pair_lengths"]["BUS"];
    assert_eq!(pair["DP"]["via_barrel_depths_um"]["via/positive"], 153);
    assert_eq!(pair["DM"]["via_barrel_depths_um"]["via/negative"], 205);
    assert_eq!(pair["DP"]["estimated_via_barrel_depth_um"], 153);
    assert_eq!(pair["DM"]["estimated_via_barrel_depth_um"], 205);
    session.close();
}

#[test]
fn measured_placement_requests_normalize_mil_and_millimeter_inputs() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let board = |units: &str| {
        let demo = Demo::new(units, None);
        let mut session = demo.connect();
        assert_eq!(
            apply(&mut session, 0, fixture["initial"].clone())["revision"],
            1
        );
        assert_eq!(
            apply(&mut session, 1, fixture[units].clone())["revision"],
            2
        );
        session.close();
        serde_json::to_value(demo.read().board(2).unwrap()).unwrap()
    };
    let expected = board("mm");
    assert_eq!(expected["components"]["A"]["at"], json!([5080, 5080]));
    assert_eq!(
        expected["placement_constraints"]["distances"]["limit"]["maximum_um"],
        10160
    );
    assert_eq!(board("mil"), expected);
    assert_eq!(board("legacy"), expected);
}

#[test]
fn measured_movement_uses_a_named_oriented_assembly_datum() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/datum.json")).unwrap();
    let units: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let evaluate = |variant: &str| {
        let demo = Demo::new(variant, None);
        let mut session = demo.connect();
        let mut edits = units["initial"].as_array().unwrap().clone();
        edits.push(fixture["datum"].clone());
        assert_eq!(apply(&mut session, 0, json!(edits))["revision"], 1);
        assert_eq!(
            apply(&mut session, 1, json!([fixture[variant]]))["revision"],
            2
        );
        let saved = demo.bytes();
        let mut unknown = fixture["relative"].clone();
        unknown["datum"] = json!("missing");
        let (reply, _) = session.request(
            "tools/call",
            json!({
                "name":"apply","arguments":{"revision":2,"edits":[unknown]}
            }),
        );
        assert_eq!(reply["isError"], true);
        assert!(
            reply["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("unknown assembly datum missing")
        );
        assert_eq!(demo.bytes(), saved);
        session.close();
        serde_json::to_value(demo.read().board(2).unwrap()).unwrap()
    };
    let relative = evaluate("relative");
    assert_eq!(relative["components"]["A"]["at"], json!([15080, 5540]));
    assert_eq!(relative, evaluate("absolute"));
}

#[test]
fn measured_translation_preview_reports_the_new_origin_and_preserves_source_bytes() {
    let demo = Demo::new("measured-offset", None);
    let mut session = demo.connect();
    let input: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/translate.json")).unwrap();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let before = demo.bytes();
    let proposed = report::read(
        session
            .tool(
                "inspect",
                json!({
                    "view":"placement","revision":1,"movement":input["movement"]
                }),
            )
            .0,
    );
    assert_eq!(proposed["revision"], 1);
    assert_eq!(
        proposed["moves"]["A"]["before"]["at_um"],
        json!([4000, 5000])
    );
    assert_eq!(
        proposed["moves"]["A"]["after"]["at_um"],
        input["expected_origin_um"]
    );
    assert!(proposed["moves"].get("B").is_none());
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_rotation_preview_keeps_its_anchor_and_rotates_the_other_pad() {
    let demo = Demo::new("measured-pad-anchor", None);
    let mut session = demo.connect();
    let input: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/rotation_anchor.json")).unwrap();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let before = demo.bytes();
    let proposed = report::read(
        session
            .tool(
                "inspect",
                json!({
                    "view":"placement","revision":1,"movement":input["movement"]
                }),
            )
            .0,
    );
    assert_eq!(proposed["anchor_pad"], "1");
    assert_eq!(
        proposed["pad_centers_after_um"]["1"],
        input["anchor_point_um"]
    );
    assert_eq!(
        proposed["pad_centers_after_um"]["2"],
        input["second_pad_um"]
    );
    assert_eq!(proposed["moves"]["A"]["after"]["rotation"], 90);
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_rotation_preserves_native_top_and_bottom_pad_conventions() {
    let demo = Demo::new("measured-rotation-side", None);
    let mut session = demo.connect();
    let input: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/rotation_side.json")).unwrap();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, input["edits"].clone())["revision"],
        2
    );
    session.close();
    let project = demo.read();
    let board = project.board(2).unwrap();
    for case in input["cases"].as_array().unwrap() {
        let component = &board.components[case["id"].as_str().unwrap()];
        assert_eq!(component.rotation, 90);
        assert_eq!(json!(component.side), case["side"]);
        assert_eq!(json!(component.pads["1"].a), case["pad1_um"]);
        assert_eq!(json!(component.pads["2"].a), case["pad2_um"]);
    }
}

#[test]
fn measured_group_preview_moves_each_member_and_preserves_the_control_position() {
    let demo = Demo::new("measured-group", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/group_transform.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["edits"].clone())["revision"],
        2
    );
    let bytes = demo.bytes();
    let response = session
        .tool(
            "inspect",
            json!({
                "view":"group_transform","revision":2,"group_transform":fixture["request"]
            }),
        )
        .0;
    assert_eq!(response["revision"], 2);
    assert_eq!(
        response["group"]["positions_before_um"],
        json!({"A":[4000,5000],"B":[12000,5000]})
    );
    assert_eq!(
        response["group"]["positions_after_um"],
        json!({"A":[6540,6270],"B":[14540,6270]})
    );
    assert_eq!(
        response["unselected_positions_um"],
        json!({"control":[20000,10000]})
    );
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn mixed_measurement_declarations_identify_both_fields_without_changing_revision() {
    let demo = Demo::new("ambiguous-measured-units", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let invalid: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/layout_edit/ambiguous_units.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    for case in invalid {
        let error = fail(&mut session, 1, json!([case["edit"]]));
        assert_eq!(error["code"], "invalid_edit");
        assert_eq!(error["path"], case["paths"][0]);
        assert_eq!(error["paths"], case["paths"]);
        assert_eq!(error["current_revision"], 1);
        assert_eq!(demo.bytes(), bytes);
    }
    assert_eq!(demo.read().head(), 1);
    session.close();
}

#[test]
fn measured_placement_preview_identifies_the_violated_region_and_footprint() {
    let demo = Demo::new("measured-region", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/placement_region.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let before = demo.bytes();
    for (position, passed) in [("inside", true), ("outside", false)] {
        let report = report::read(
            session
                .tool(
                    "inspect",
                    json!({"view":"placement","revision":1,
            "movement":fixture[position],"placement_limits":fixture["limits"]}),
                )
                .0,
        );
        let region = &report["placement_limits"]["region"];
        assert_eq!(region["passed"], passed);
        assert_eq!(region["id"], "inner-region");
        assert_eq!(region["component"], "A");
        assert_eq!(
            region["bounds_um"],
            json!({"min":[0,0],"max":[10000,10000]})
        );
    }
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_component_spacing_distinguishes_the_exact_passing_and_failing_gaps() {
    let demo = Demo::new("measured-component-spacing", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let before = demo.bytes();
    for case in fixture["cases"].as_array().unwrap() {
        let report = report::read(
            session
                .tool(
                    "inspect",
                    json!({"view":"placement","revision":1,
            "movement":{"id":"B","at":case["position"],"rotation":0,"side":"top"},
            "placement_limits":fixture["limits"]}),
                )
                .0,
        );
        let spacing = &report["placement_limits"]["spacing"];
        assert_eq!(spacing["component"], "B");
        assert_eq!(spacing["other"], "A");
        assert_eq!(spacing["minimum_um"], 500);
        assert_eq!(spacing["gap_um"], case["gap_um"]);
        assert_eq!(spacing["passed"], case["passed"]);
    }
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_edge_clearance_reports_the_actual_courtyard_gap() {
    let demo = Demo::new("measured-edge-clearance", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/edge_clearance.json")).unwrap();
    assert_eq!(fixture["source"], "component_spacing.json");
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    for case in fixture["cases"].as_array().unwrap() {
        let result = report::read(
            session
                .tool(
                    "inspect",
                    json!({"view":"placement","revision":1,
            "movement":{"id":"B","at":case["position"],"rotation":0,"side":"top"},
            "placement_limits":fixture["limits"]}),
                )
                .0,
        );
        let clearance = &result["placement_limits"]["edge_clearance"];
        assert_eq!(clearance["inside"], true);
        assert_eq!(clearance["gap_um"], case["gap_um"]);
        assert_eq!(clearance["minimum_um"], 1000);
        assert_eq!(clearance["passed"], case["passed"]);
    }
    session.close();
}

#[test]
fn measured_courtyard_preview_reports_the_intersection_area_and_footprints() {
    let demo = Demo::new("measured-courtyard", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/courtyard.json")).unwrap();
    assert_eq!(fixture["source"], "component_spacing.json");
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let preview = |session: &mut mcp::Session, position| {
        report::read(session.tool("inspect", json!({
        "view":"placement","revision":1,"movement":{"id":"B","at":position,"rotation":0,"side":"top"}
    })).0)
    };
    assert!(
        preview(&mut session, &fixture["separated"])["courtyards"]
            .get("overlaps")
            .is_none()
    );
    let intersection = preview(&mut session, &fixture["intersecting"]);
    assert_eq!(
        intersection["courtyards"]["overlaps"],
        json!([fixture["expected"]])
    );
    session.close();
}

#[test]
fn measured_rotation_applies_about_the_selected_board_coordinate() {
    let demo = Demo::new("measured-center", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/rotation_center.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, json!([fixture["edit"]]))["revision"],
        2
    );
    session.close();
    let history = demo.read();
    let rotated = &history.board(2).unwrap().components["A"];
    assert_eq!(json!(rotated.at), fixture["origin_um"]);
    assert_eq!(rotated.rotation, 90);
    assert_eq!(
        json!([rotated.at[0] + 1000, rotated.at[1]]),
        fixture["center_um"]
    );
    for (pin, pad) in &rotated.pads {
        assert_eq!(json!(pad.a), fixture["pads_um"][pin]);
    }
}

#[test]
fn measured_pad_alignment_previews_one_axis_without_moving_unselected_footprints() {
    let demo = Demo::new("measured-pad-alignment", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/pad_alignment.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["initial_change"].clone())["revision"],
        2
    );
    let before = demo.bytes();
    let response = session
        .tool(
            "inspect",
            json!({"view":"measured_layout","revision":2,
        "measured_layout":fixture["action"]}),
        )
        .0;
    assert_eq!(response["revision"], 2);
    assert_eq!(response["anchor_um"], json!([3050, 5000]));
    assert_eq!(response["target_before_um"], fixture["target_before_um"]);
    assert_eq!(response["target_after_um"], fixture["target_after_um"]);
    assert_eq!(response["residual_um"], 0);
    assert_eq!(response["passed"], true);
    assert_eq!(
        response["moves"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["B"]
    );
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_footprint_spacing_applies_the_requested_courtyard_edge_gap() {
    let demo = Demo::new("measured-footprint-spacing", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/footprint_spacing.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["setup"].clone())["revision"],
        2
    );
    assert_eq!(
        apply(&mut session, 2, json!([fixture["spacing"]]))["revision"],
        3
    );
    let detail = report::read(
        session
            .tool("inspect", json!({"view":"placement","revision":3}))
            .0,
    );
    let bounds = &detail["courtyards"]["bounds"];
    let gap = bounds["B"]["min"][0].as_i64().unwrap() - bounds["A"]["max"][0].as_i64().unwrap();
    assert!(gap.abs_diff(3000) <= 10);
    session.close();
    let saved = demo.read();
    let board = saved.board(3).unwrap();
    assert_eq!(board.components["A"].at, [5000, 5000]);
    assert_eq!(board.components["B"].at, [10000, 5000]);
    assert_eq!(board.components["control"].at, [15000, 10000]);
}

#[test]
fn measured_axis_alignment_reports_zero_residual_for_selected_centers() {
    let demo = Demo::new("measured-axis-alignment", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/axis_alignment.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["offset"].clone())["revision"],
        2
    );
    let unchanged = demo.bytes();
    let result = session
        .tool(
            "inspect",
            json!({"revision":2,"view":"measured_layout","measured_layout":fixture["action"]}),
        )
        .0;
    assert_eq!(result["centers_um"], fixture["expected_centers_um"]);
    assert_eq!(result["maximum_residual_um"], 0);
    assert_eq!(result["moves"]["A"]["after"]["at_um"], json!([8000, 5000]));
    assert_eq!(result["moves"]["B"]["after"]["at_um"], json!([8000, 9000]));
    assert_eq!(demo.bytes(), unchanged);
    session.close();
}

#[test]
fn measured_grid_snap_keeps_both_the_requested_and_snapped_previews() {
    let demo = Demo::new("measured-grid-snap", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/grid_snap.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let unchanged = demo.bytes();
    let result = session
        .tool(
            "inspect",
            json!({"revision":1,"view":"measured_layout","measured_layout":fixture["action"]}),
        )
        .0;
    assert_eq!(result["requested_um"], fixture["requested_um"]);
    assert_eq!(result["snapped_um"], fixture["snapped_um"]);
    assert_eq!(result["grid_um"], 500);
    assert_eq!(
        result["moves"]["A"]["after"]["at_um"],
        fixture["snapped_um"]
    );
    assert_eq!(demo.bytes(), unchanged);
    session.close();
}

#[test]
fn measured_layout_preview_reports_signed_quantization_and_absolute_error() {
    let demo = Demo::new("measured-grid-error", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/quantization.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let before = demo.bytes();
    let preview = session
        .tool(
            "inspect",
            json!({"revision":1,"view":"measured_layout",
        "measured_layout":fixture["action"]}),
        )
        .0;
    assert_eq!(preview["requested_um"], fixture["requested_um"]);
    assert_eq!(preview["snapped_um"], fixture["applied_um"]);
    assert_eq!(preview["quantization_delta_um"], fixture["delta_um"]);
    assert_eq!(
        preview["maximum_quantization_error_mm"],
        fixture["maximum_quantization_error_mm"]
    );
    assert_eq!(demo.bytes(), before);
    session.close();
}

#[test]
fn measured_route_preview_moves_only_the_attached_endpoint_and_reports_length() {
    let demo = Demo::new("measured-trace-endpoint", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/trace_endpoint.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    let response = report::read(
        session
            .tool(
                "inspect",
                json!({"revision":1,"view":"placement",
        "preview_route_endpoints":true,"movement":fixture["movement"]}),
            )
            .0,
    );
    let rows = response["route_endpoint_adjustments"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["track"], "link");
    assert_eq!(
        rows[0]["before_um"],
        json!([[10000, 10000], [20000, 10000]])
    );
    assert_eq!(rows[0]["after_um"], json!([[11000, 11000], [20000, 10000]]));
    assert_eq!(rows[0]["length_before_um"].as_f64().unwrap(), 10000.0);
    assert!((rows[0]["length_after_um"].as_f64().unwrap() - 9000.0_f64.hypot(1000.0)).abs() < 1e-6);
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_move_preserves_routed_connectivity_and_records_changed_trace_segments() {
    let demo = Demo::new("routed-measured-move", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/trace_endpoint.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/routed_move.json")).unwrap();
    assert_eq!(fixture["source"], "trace_endpoint.json");
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let mut movement = seed["movement"].clone();
    movement["op"] = json!("move_component");
    movement["preserve_routing"] = json!(true);
    let moved = apply(&mut session, 1, json!([movement]));
    assert_eq!(moved["revision"], 2);
    assert_eq!(moved["changed_trace_segments"], fixture["changed"]);
    assert_eq!(moved["changed_trace_segment_count"], 1);
    let project = demo.read();
    let track = &project.board(2).unwrap().tracks["link"];
    assert_eq!(json!([track.a, track.b]), fixture["after_um"]);
    let ratsnest = session
        .tool(
            "inspect",
            json!({"view":"ratsnest","revision":2,"net":"sig"}),
        )
        .0;
    assert_eq!(ratsnest["connections"], 0);
    assert_eq!(
        apply(
            &mut session,
            2,
            json!([{"op":"lock_copper","objects":["track/link"]}])
        )["revision"],
        3
    );
    let bytes = demo.bytes();
    let blocked = fail(&mut session, 3, json!([movement]));
    assert_eq!(blocked["code"], "invalid_edit");
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_placement_preview_names_the_new_route_obstacle_without_editing_copper() {
    let demo = Demo::new("measured-route-obstacle", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/trace_endpoint.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/route_obstacle.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["extra"].clone())["revision"],
        2
    );
    let bytes = demo.bytes();
    let response = report::read(
        session
            .tool(
                "inspect",
                json!({"revision":2,"view":"placement",
        "movement":fixture["movement"]}),
            )
            .0,
    );
    let rows = response["route_obstacles"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["track"], fixture["track"]);
    assert_eq!(rows[0]["component"], "C");
    assert_eq!(rows[0]["issue"]["code"], "short");
    assert!(
        rows[0]["issue"]["items"]
            .as_array()
            .unwrap()
            .contains(&json!("C.1"))
    );
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_keepout_preview_names_the_rule_and_apply_preserves_the_board() {
    let demo = Demo::new("measured-keepout", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/keepout.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, json!([fixture["keepout"]]))["revision"],
        2
    );
    let bytes = demo.bytes();
    let response = report::read(
        session
            .tool(
                "inspect",
                json!({"revision":2,"view":"placement",
        "movement":fixture["movement"]}),
            )
            .0,
    );
    assert_eq!(response["placement_blocked"], true);
    assert_eq!(
        response["keepout_blockers"],
        json!([{
            "kind":"component_keepout","rule":"sensor-clearance","component":"A",
            "side":"top","issue":"courtyard_keepout"
        }])
    );
    let mut edit = fixture["movement"].clone();
    edit["op"] = json!("move_component");
    let error = fail(&mut session, 2, json!([edit]));
    assert_eq!(error["code"], "invalid_edit");
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_spacing_respects_clearance_while_the_locked_footprint_stays_identical() {
    let demo = Demo::new("measured-lock-clearance", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/locked_object.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let open = demo.bytes();
    let error = fail(&mut session, 1, json!([fixture["spacing"]]));
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("must be locked")
    );
    assert_eq!(demo.bytes(), open);
    assert_eq!(
        apply(&mut session, 1, json!([fixture["lock"]]))["revision"],
        2
    );
    let old = serde_json::to_vec(&demo.read().board(2).unwrap().components["A"]).unwrap();
    assert_eq!(
        apply(&mut session, 2, json!([fixture["spacing"]]))["revision"],
        3
    );
    let report = report::read(
        session
            .tool("inspect", json!({"revision":3,"view":"placement"}))
            .0,
    );
    let bounds = &report["courtyards"]["bounds"];
    let separation =
        bounds["B"]["min"][0].as_i64().unwrap() - bounds["A"]["max"][0].as_i64().unwrap();
    assert_eq!(separation, 2000);
    session.close();
    let project = demo.read();
    let board = project.board(3).unwrap();
    assert_eq!(serde_json::to_vec(&board.components["A"]).unwrap(), old);
    assert_eq!(json!(board.components["B"].at), fixture["target_um"]);
}

#[test]
fn measured_pair_preview_reports_gap_and_skew_and_blocks_an_out_of_limit_move() {
    let demo = Demo::new("measured-differential-pair", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/differential_pair.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    let view = report::read(
        session
            .tool(
                "inspect",
                json!({"view":"placement","revision":1,
        "movement":fixture["movement"],"placement_limits":fixture["limits"]}),
            )
            .0,
    );
    let pair = &view["placement_limits"]["differential_pair"];
    assert_eq!(pair["before"]["lengths_um"], json!([10000, 10000]));
    assert_eq!(pair["after"]["lengths_um"], json!([10400, 10000]));
    assert_eq!(pair["before"]["gap_um"].as_f64().unwrap(), 3800.0);
    assert_eq!(pair["after"]["gap_um"].as_f64().unwrap(), 3800.0);
    assert_eq!(pair["before"]["skew_um"], 0);
    assert_eq!(pair["after"]["skew_um"], 400);
    assert_eq!(pair["passed"], false);
    let mut edit = fixture["movement"].clone();
    edit["op"] = json!("move_component");
    edit["preserve_routing"] = json!(true);
    let failure = fail(&mut session, 1, json!([edit]));
    assert!(
        failure["message"]
            .as_str()
            .unwrap()
            .contains("differential_pair_skew")
    );
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_length_group_reports_every_member_and_rejects_excess_spread() {
    let demo = Demo::new("measured-length-group", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/length_group.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    for case in fixture["cases"].as_array().unwrap() {
        let view = report::read(session.tool("inspect",json!({"view":"placement","revision":1,
            "movement":{"id":"E","at":{"unit":"mm","offset":case["offset"]},"rotation":0,"side":"top"},
            "placement_limits":fixture["limits"]})).0);
        let group = &view["placement_limits"]["length_group"];
        assert_eq!(group["id"], "clock");
        assert_eq!(group["maximum_spread_um"], 250);
        for field in ["members_um", "spread_um", "passed"] {
            assert_eq!(group[field], case[field]);
        }
    }
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_layout_deltas_use_the_selected_frozen_baseline_snapshot() {
    let demo = Demo::new("measured-baseline-delta", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/baseline_delta.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let baseline_id = fixture["baseline"].as_str().unwrap();
    let revision = etchline::project::with_project(&demo.project(), true, |project| {
        project.freeze_assembly_snapshot(1, 1, baseline_id)
    })
    .unwrap();
    assert_eq!(revision, 2);
    assert_eq!(
        apply(&mut session, 2, fixture["edits"].clone())["revision"],
        3
    );
    let bytes = demo.bytes();
    let comparison = session
        .tool(
            "inspect",
            json!({"view":"layout_baseline","revision":3,"layout_baseline":baseline_id}),
        )
        .0;
    assert_eq!(comparison["baseline_revision"], 1);
    assert_eq!(comparison["revision"], 3);
    assert_eq!(comparison["baseline"], baseline_id);
    for (component, expected) in fixture["deltas"].as_object().unwrap() {
        assert_eq!(
            comparison["footprints"][component]["delta_um"],
            expected["position"]
        );
        assert_eq!(
            comparison["footprints"][component]["delta_rotation_mdeg"],
            expected["rotation"]
        );
    }
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn layout_review_renders_measurement_labels_and_endpoint_markers_at_fixture_coordinates() {
    let demo = Demo::new("measured-overlay", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value = serde_json::from_str(include_str!(
        "fixtures/layout_edit/measurement_overlay.json"
    ))
    .unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    let result = session
        .tool(
            "inspect",
            json!({"view":"placement","revision":1,"movement":fixture["movement"]}),
        )
        .0;
    let svg = fs::read_to_string(result["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains(r#"data-measurement="A""#));
    for (endpoint, point) in [("start", "start_svg"), ("end", "end_svg")] {
        let expected = format!(
            r#"data-endpoint="{endpoint}" cx="{}" cy="{}""#,
            fixture[point][0], fixture[point][1]
        );
        assert!(svg.contains(&expected), "{expected}");
    }
    assert!(svg.contains(&format!(
        r#"<text x="{}" y="{}" font-size="0.65" text-anchor="middle">{}</text>"#,
        fixture["label_svg"][0],
        fixture["label_svg"][1],
        fixture["label"].as_str().unwrap()
    )));
    let mut legacy = fixture["movement"].clone();
    legacy["at"] = fixture["movement"]["at"]["value"].clone();
    let result = session
        .tool(
            "inspect",
            json!({"view":"placement","revision":1,"movement":legacy}),
        )
        .0;
    assert!(
        !fs::read_to_string(result["svg"].as_str().unwrap())
            .unwrap()
            .contains("data-measurement")
    );
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_placement_preview_exports_requested_and_applied_dimensions() {
    let demo = Demo::new("measured-preview-dimensions", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/preview_report.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, json!([fixture["datum"]]))["revision"],
        2
    );
    let bytes = demo.bytes();
    let response = session
        .tool(
            "inspect",
            json!({"view":"placement","revision":2,"movement":fixture["movement"]}),
        )
        .0;
    assert!(Path::new(response["report"].as_str().unwrap()).is_file());
    assert_eq!(report::read(response)["dimensions"], fixture["expected"]);
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_apply_preview_commits_every_move_once_and_undo_restores_board() {
    let demo = Demo::new("apply-revision", None);
    let project = demo.project();
    let engine = etchline::engine::Engine::new(&project, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/apply_revision.json")).unwrap();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before: etchline::project::Project = demo.read();
    let before_board = before.board(1).unwrap().clone();
    let edits = fixture["edits"].clone();
    let preview = engine
        .call("apply", json!({"revision":1,"edits":edits,"dry_run":true}))
        .unwrap();
    assert_eq!(preview["candidate_revision"], 2);
    assert_eq!(
        preview["affected_components"]["modified"],
        json!(["component/A", "component/B"])
    );
    assert_eq!(demo.read().head(), 1);
    let applied = engine
        .call(
            "apply",
            json!({"revision":1,"edits":edits,"fingerprint":preview["fingerprint"]}),
        )
        .unwrap();
    assert_eq!(applied["revision"], 2);
    let after: etchline::project::Project = demo.read();
    let board = after.board(2).unwrap();
    for (id, expected) in fixture["expected_um"].as_object().unwrap() {
        assert_eq!(json!(board.components[id].at), *expected, "{id}");
    }
    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    let undone: etchline::project::Project = demo.read();
    assert_eq!(undone.head(), 3);
    assert_eq!(undone.board(3).unwrap(), &before_board);
}

#[test]
fn measured_apply_rejects_preview_fingerprint_after_intervening_revision_atomically() {
    let demo = Demo::new("stale-preview", None);
    let project = demo.project();
    let engine = etchline::engine::Engine::new(&project, None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/stale_preview.json")).unwrap();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let preview_edits = fixture["preview_edits"].clone();
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"edits":preview_edits,"dry_run":true}),
        )
        .unwrap();
    let stale_token = preview["fingerprint"].clone();
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":fixture["intervening_edits"]})
            )
            .unwrap()["revision"],
        2
    );
    let before_rejection: etchline::project::Project = demo.read();
    let expected_board = before_rejection.board(2).unwrap().clone();
    let preserved = demo.bytes();
    let error = engine
        .call(
            "apply",
            json!({"revision":2,"edits":preview_edits,"fingerprint":stale_token}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("stale_fingerprint"), "{error}");
    let after_rejection: etchline::project::Project = demo.read();
    assert_eq!(after_rejection.head(), 2);
    assert_eq!(demo.bytes(), preserved);
    assert_eq!(after_rejection.board(2).unwrap(), &expected_board);
}

#[test]
fn measured_transformation_undo_and_checkpoint_redo_match_fresh_geometry() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/undo_redo.json")).unwrap();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let demo = Demo::new("measured-replay", None);
    let mut session = demo.connect();
    let fresh = Demo::new("measured-fresh-replay", None);
    let mut fresh_session = fresh.connect();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut fresh_session, 0, seed["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, json!([fixture["command"]]))["revision"],
        2
    );
    assert_eq!(
        apply(&mut fresh_session, 1, json!([fixture["fresh"]]))["revision"],
        2
    );
    assert_eq!(
        session
            .tool(
                "tx",
                json!({"action":"checkpoint","revision":2,"name":"transformed"})
            )
            .0["revision"],
        2
    );
    assert_eq!(
        session.tool("tx", json!({"action":"undo","revision":2})).0["revision"],
        3
    );
    let redo = session
        .tool(
            "tx",
            json!({"action":"restore","revision":3,"name":"transformed"}),
        )
        .0;
    assert_eq!(redo["checkpoint_revision"], 2);
    assert_eq!(redo["revision"], 4);
    let project = demo.read();
    let reference = fresh.read();
    for (saved, replay, state) in [
        (1, 1, "original"),
        (2, 2, "transformed"),
        (3, 1, "original"),
        (4, 2, "transformed"),
    ] {
        let board = project.board(saved).unwrap();
        assert_eq!(board, reference.board(replay).unwrap());
        assert_eq!(json!(board.components["A"].at), fixture["states"][state]);
    }
    session.close();
    fresh_session.close();
}

#[test]
fn measured_constraint_conflicts_identify_both_rules_and_the_moved_footprint() {
    let demo = Demo::new("measured-conflict-report", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/conflict_report.json")).unwrap();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/units.json")).unwrap();
    let mut initial = seed["initial"].as_array().unwrap().clone();
    initial.push(fixture["anchor"].clone());
    initial.extend(fixture["rules"].as_array().unwrap().iter().cloned());
    assert_eq!(apply(&mut session, 0, json!(initial))["revision"], 1);
    let bytes = demo.bytes();
    let preview = report::read(
        session
            .tool(
                "inspect",
                json!({"view":"placement","revision":1,"movement":fixture["movement"]}),
            )
            .0,
    );
    assert_eq!(preview["placement_blocked"], true);
    assert_eq!(
        preview["constraint_conflicts"]["conflicts"],
        fixture["conflicts"]
    );
    let mut edit = fixture["movement"].clone();
    edit["op"] = json!("move_component");
    let error = fail(&mut session, 1, json!([edit]));
    assert_eq!(error["code"], "invalid_edit");
    assert_eq!(
        error["details"]["constraint_conflicts"]["conflicts"],
        fixture["conflicts"]
    );
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_placement_comparison_reports_clearance_findings_by_outcome() {
    let demo = Demo::new("measured-review-delta", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/review_delta.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    assert_eq!(
        apply(&mut session, 1, fixture["moves"].clone())["revision"],
        2
    );
    let bytes = demo.bytes();
    let comparison = report::read(
        session
            .tool(
                "inspect",
                json!({"view":"compare","revision":2,"against":1}),
            )
            .0,
    );
    let results = &comparison["placement_findings"];
    assert_eq!(results["before_count"], 2);
    assert_eq!(results["after_count"], 2);
    for (outcome, reference) in fixture["expected"].as_object().unwrap() {
        let findings = results[outcome].as_array().unwrap();
        assert_eq!(findings.len(), 1, "{outcome}");
        assert_eq!(findings[0]["items"], json!([reference]));
        assert_eq!(findings[0]["code"], "courtyard_board_edge");
    }
    assert_eq!(demo.bytes(), bytes);
    session.close();
}

#[test]
fn measured_clearance_disposition_suppresses_only_the_selected_finding() {
    let demo = Demo::new("measured-disposition", None);
    let mut session = demo.connect();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/disposition.json")).unwrap();
    let review = |session: &mut mcp::Session, revision| {
        report::read(
            session
                .tool("inspect", json!({"view":"placement","revision":revision}))
                .0,
        )["clearance_review"]
            .clone()
    };
    assert_eq!(
        apply(&mut session, 0, fixture["initial"].clone())["revision"],
        1
    );
    let baseline = review(&mut session, 1);
    let active = baseline["active"].as_array().unwrap();
    assert_eq!(active.len(), 2);
    let original = &active[0];
    assert_eq!(original["component"], "A");
    assert_eq!(original["clearance_um"], fixture["expected_gap_um"]);
    assert_eq!(
        apply(
            &mut session,
            1,
            json!([{"op":"disposition_layout_clearance",
        "component":"A","edge":original["edge"],"reviewer_note":fixture["note"]}])
        )["revision"],
        2
    );
    let saved = review(&mut session, 2);
    assert_eq!(saved["active"], json!([active[1]]));
    let suppressed = saved["suppressed"].as_array().unwrap();
    assert_eq!(suppressed.len(), 1);
    assert_eq!(suppressed[0]["component"], "A");
    assert_eq!(suppressed[0]["clearance_um"], original["clearance_um"]);
    assert_eq!(
        suppressed[0]["disposition"]["reviewer_note"],
        fixture["note"]
    );
    let document: Value = serde_json::from_slice(&demo.bytes()).unwrap();
    assert_eq!(document["format"], 296);
    assert_eq!(review(&mut session, 1), baseline);
    session.close();
}

#[test]
fn measured_clearance_disposition_stales_for_changed_footprint_geometry() {
    let demo = Demo::new("measured-disposition-stale", None);
    let mut session = demo.connect();
    let baseline: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/disposition.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/disposition_stale.json")).unwrap();
    let review = |session: &mut mcp::Session, revision| {
        report::read(
            session
                .tool("inspect", json!({"view":"placement","revision":revision}))
                .0,
        )["clearance_review"]
            .clone()
    };
    assert_eq!(
        apply(&mut session, 0, baseline["initial"].clone())["revision"],
        1
    );
    let old = review(&mut session, 1);
    let reviewer_note = &baseline["note"];
    assert_eq!(
        apply(
            &mut session,
            1,
            json!([{"op":"disposition_layout_clearance","component":"A",
        "edge":old["active"][0]["edge"],"reviewer_note":reviewer_note}])
        )["revision"],
        2
    );
    let before = review(&mut session, 2);
    let saved = &before["suppressed"][0];
    assert_eq!(saved["disposition_status"], "applied");
    assert_eq!(saved["clearance_um"], fixture["expected_before_gap_um"]);
    assert_eq!(
        apply(&mut session, 2, json!([fixture["movement"]]))["revision"],
        3
    );
    let after = review(&mut session, 3);
    assert_eq!(after["suppressed"], json!([]));
    let restored = &after["active"][0];
    assert_eq!(restored["component"], "A");
    assert_eq!(restored["disposition_status"], "stale");
    assert_eq!(restored["clearance_um"], fixture["expected_after_gap_um"]);
    assert_eq!(restored["disposition"]["reviewer_note"], *reviewer_note);
    assert_ne!(restored["geometry_sha256"], saved["geometry_sha256"]);
    assert_eq!(after["active"][1], before["active"][0]);
    assert_eq!(review(&mut session, 2), before);
    session.close();
}

#[test]
fn measured_clearance_results_record_geometry_units_and_tolerance() {
    let demo = Demo::new("measured-provenance", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value = serde_json::from_str(include_str!(
        "fixtures/layout_edit/measurement_provenance.json"
    ))
    .unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let report = report::read(
        session
            .tool(
                "inspect",
                json!({"view":"placement","revision":1,
        "movement":fixture["movement"],"placement_limits":fixture["limits"]}),
            )
            .0,
    );
    for (kind, evidence) in fixture["results"].as_object().unwrap() {
        let outcome = &report["placement_limits"][kind];
        assert!(outcome["gap_um"].is_number(), "{kind}: {outcome}");
        assert_eq!(outcome["measurement"], *evidence);
    }
    session.close();
}

#[test]
fn equivalent_units_produce_identical_normalized_measured_review_and_saved_geometry() {
    let documents = [
        include_str!("fixtures/layout_edit/unit_mm.json"),
        include_str!("fixtures/layout_edit/unit_mil.json"),
    ];
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let mut reports = Vec::new();
    let mut canonical = Vec::new();
    for (index, document) in documents.into_iter().enumerate() {
        let demo = Demo::new(&format!("measured-unit-equality-{index}"), None);
        let mut session = demo.connect();
        let fixture: Value = serde_json::from_str(document).unwrap();
        assert_eq!(
            apply(&mut session, 0, seed["initial"].clone())["revision"],
            1
        );
        let mut review = report::read(
            session
                .tool(
                    "inspect",
                    json!({"view":"placement","revision":1,
            "movement":fixture["movement"],"placement_limits":fixture["limits"]}),
                )
                .0,
        );
        assert_eq!(
            review["dimensions"]["applied"]["position"],
            json!([5080, 5080])
        );
        assert_eq!(
            review["placement_limits"]["edge_clearance"]["minimum_um"],
            1270
        );
        // Keep physical results and findings. These two fields describe the authored input.
        review["dimensions"]
            .as_object_mut()
            .unwrap()
            .remove("requested");
        review["dimensions"]["units"]
            .as_object_mut()
            .unwrap()
            .remove("requested_position");
        reports.push(serde_json::to_vec(&review).unwrap());
        let mut movement = fixture["movement"].clone();
        movement["op"] = json!("move_component");
        assert_eq!(apply(&mut session, 1, json!([movement]))["revision"], 2);
        canonical.push(serde_json::to_vec(demo.read().board(2).unwrap()).unwrap());
        session.close();
    }
    assert_eq!(reports[0], reports[1]);
    assert_eq!(canonical[0], canonical[1]);
}

#[test]
fn measured_preview_selection_isolated_across_projects() {
    let evaluate = |name: &str, source: &str| {
        let demo = Demo::new(name, None);
        let mut session = demo.connect();
        let fixture: Value = serde_json::from_str(source).unwrap();
        assert_eq!(
            apply(&mut session, 0, fixture["initial"].clone())["revision"],
            1
        );

        let before = demo.bytes();
        let request = json!({
            "view":"placement",
            "revision":1,
            "movement":fixture["movement"]
        });
        let preview = report::read(session.tool("inspect", request.clone()).0);
        assert_eq!(preview["revision"], 1);
        assert_eq!(
            preview["moves"]["A"]["before"]["at_um"],
            fixture["expected_before_origin_um"]
        );
        assert_eq!(
            preview["moves"]["A"]["after"]["at_um"],
            fixture["expected_after_origin_um"]
        );
        assert_eq!(
            preview["pad_centers_after_um"],
            fixture["expected_pad_centers_after_um"]
        );
        assert_eq!(demo.bytes(), before);

        let repeated = report::read(session.tool("inspect", request).0);
        assert_eq!(repeated, preview);
        assert_eq!(demo.bytes(), before);
        session.close();
        preview
    };

    let project_a: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/project_a.json")).unwrap();
    let project_b: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/project_b.json")).unwrap();
    let preview_a = evaluate("measured-preview-project-a", &project_a.to_string());
    let preview_b = evaluate("measured-preview-project-b", &project_b.to_string());

    // Both sessions use the same local footprint key, component origin, and
    // requested +2.5 mm X displacement. Distinct pad geometry stays scoped to
    // its project when the preview is measured.
    assert_eq!(
        preview_a["moves"]["A"]["after"]["at_um"],
        preview_b["moves"]["A"]["after"]["at_um"]
    );
    assert_ne!(
        preview_a["pad_centers_after_um"],
        preview_b["pad_centers_after_um"]
    );
}

#[test]
fn dense_measured_selection_reports_500_results_with_bounded_courtyard_checks() {
    let demo = Demo::new("measured-dense-batch", None);
    let engine = etchline::engine::Engine::new(demo.project(), None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/dense_batch.json")).unwrap();
    let mut edits = vec![
        json!({"op":"outline","min":[0,0],"max":[83,68]}),
        json!({"op":"footprint","id":"batch-box","revision":1,"description":"Batch courtyard","source":"Synthetic fixture",
        "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}}),
    ];
    let mut refs = Vec::new();
    let columns = fixture["columns"].as_i64().unwrap();
    let rows = fixture["rows"].as_i64().unwrap();
    let pitch = fixture["pitch_mm"].as_i64().unwrap();
    for y in 0..rows {
        for x in 0..columns {
            let id = format!("U{}", y * columns + x + 1);
            edits.push(
                json!({"op":"place","id":id,"part":"batch-box","library_revision":1,
                "at":[(x+1)*pitch,(y+1)*pitch],"rotation":0,"side":"top"}),
            );
            refs.push(id);
        }
    }
    edits.push(
        json!({"op":"place","id":"control","part":"batch-box","library_revision":1,
        "at":fixture["control_mm"],"rotation":0,"side":"top"}),
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let bytes = demo.bytes();
    let result = engine
        .call(
            "inspect",
            json!({"view":"group_transform","revision":1,
        "group_transform":{"id":"batch","selection":refs,"displacement":fixture["displacement"]}}),
        )
        .unwrap();
    let after = result["group"]["positions_after_um"].as_object().unwrap();
    let before = result["group"]["positions_before_um"].as_object().unwrap();
    assert_eq!(after.len(), 500);
    for id in refs {
        let (first, second) = (&before[&id], &after[&id]);
        assert_eq!(
            *second,
            json!([
                first[0].as_i64().unwrap() + 500,
                first[1].as_i64().unwrap() + 750
            ])
        );
    }
    assert_eq!(
        result["unselected_positions_um"],
        json!({"control":[79000,63000]})
    );
    assert_eq!(result["courtyard_checks"], fixture["expected_checks"]);
    let count = result["courtyard_checks"]
        .as_object()
        .unwrap()
        .values()
        .map(|value| value.as_u64().unwrap())
        .sum::<u64>();
    assert!(count <= fixture["maximum_total_courtyard_checks"].as_u64().unwrap());
    assert_eq!(demo.bytes(), bytes);
}

fn measured_archive_member(path: &Path, name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut entry = zip.by_name(name).unwrap();
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn measured_review_archive_replays_dimensions_and_findings_after_relocation() {
    use sha2::{Digest, Sha256};
    let demo = Demo::new("measured-review-evidence", None);
    let relocated = Demo::new("measured-review-relocated", None);
    let mut session = demo.connect();
    let seed: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/component_spacing.json")).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/evidence.json")).unwrap();
    assert_eq!(
        apply(&mut session, 0, seed["initial"].clone())["revision"],
        1
    );
    let bytes = demo.bytes();
    let response = session.tool("inspect", fixture["request"].clone()).0;
    let path = Path::new(response["layout_evidence"].as_str().unwrap());
    let copied = relocated.root.join("second-review.zip");
    fs::copy(path, &copied).unwrap();
    let manifest: Value =
        serde_json::from_slice(&measured_archive_member(&copied, "manifest.json")).unwrap();
    let review = measured_archive_member(&copied, "review.json");
    let mut recorded: Value = serde_json::from_slice(&review).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], 1);
    assert_eq!(
        manifest["review_sha256"],
        format!("{:x}", Sha256::digest(&review))
    );
    assert_eq!(
        recorded["dimensions"]["applied"]["position"],
        fixture["position_um"]
    );
    assert_eq!(
        recorded["placement_limits"]["edge_clearance"]["gap_um"],
        fixture["clearance_um"]
    );
    assert_eq!(
        recorded["placement_limits"]["edge_clearance"]["passed"],
        fixture["passes"]
    );
    fs::write(
        relocated.project(),
        measured_archive_member(&copied, "project.etch"),
    )
    .unwrap();
    let mut replay = relocated.connect();
    let request: Value =
        serde_json::from_slice(&measured_archive_member(&copied, "request.json")).unwrap();
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let regenerated = report::read(replay.tool("inspect", request).0);
    recorded["revision"] = manifest["replay_revision"].clone();
    assert_eq!(recorded, regenerated);
    assert_eq!(
        demo.read().board(1).unwrap(),
        relocated.read().board(0).unwrap()
    );
    assert_eq!(demo.bytes(), bytes);
    replay.close();
    session.close();
}

#[test]
fn documented_measured_review_corrects_clearance_and_signs_off_the_applied_revision() {
    let demo = Demo::new("documented-measured-review", None);
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/layout_edit/documented_review.json")).unwrap();
    let expected = &fixture["expected"];
    assert_eq!(cli_apply(&demo, 0, &fixture["initial"])["revision"], 1);
    let bytes = demo.bytes();
    let request = |revision, kind: &str, evidence| {
        json!({"view":"placement","revision":revision,
        "movement":fixture[kind],"placement_limits":fixture["limits"],"layout_review_evidence":evidence})
    };
    let failed = cli_inspect_report(&demo, &request(1, "rejected", false));
    let failed = &failed["placement_limits"]["edge_clearance"];
    assert_eq!(failed["passed"], false);
    assert_eq!(failed["gap_um"], expected["failed_gap_um"]);
    let corrected = cli_inspect_report(&demo, &request(1, "correction", false));
    let corrected = &corrected["placement_limits"]["edge_clearance"];
    assert_eq!(corrected["passed"], true);
    assert_eq!(corrected["gap_um"], expected["corrected_gap_um"]);
    assert_eq!(demo.bytes(), bytes);
    let mut edit = fixture["correction"].clone();
    edit["op"] = json!("move_component");
    assert_eq!(
        cli_apply(&demo, 1, &json!([edit]))["revision"],
        expected["applied_revision"]
    );
    let engine = etchline::engine::Engine::new(demo.project(), Some(demo.root.join("signoff")));
    let review = engine
        .call("inspect", request(2, "correction", true))
        .unwrap();
    let archive = Path::new(review["layout_evidence"].as_str().unwrap());
    let manifest: Value =
        serde_json::from_slice(&measured_archive_member(archive, "manifest.json")).unwrap();
    let report: Value =
        serde_json::from_slice(&measured_archive_member(archive, "review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], expected["applied_revision"]);
    assert_eq!(report["placement_limits"]["edge_clearance"], *corrected);
}
