#[allow(dead_code)]
#[path = "support/mcp.rs"]
mod mcp;

use etchline::geometry::{self, Copper};
use etchline::model::{
    Board, Edit, Keepout, KeepoutRestrictions, Point, Polygon, Side, Track, edit,
};
use etchline::project::Project;
use etchline::{parts, pour};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

fn temporary(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let directory = std::env::temp_dir().join(format!(
        "etchline-keepout-{name}-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&directory).unwrap();
    directory
}

fn board(edits: &str) -> Board {
    let mut board = Board::default();
    for change in serde_json::from_str::<Vec<Edit>>(edits).unwrap() {
        edit(&mut board, change, parts::get).unwrap();
    }
    board
}

fn error(edits: &str) -> String {
    let mut board = Board::default();
    let change: Edit = serde_json::from_str(edits).unwrap();
    edit(&mut board, change, parts::get)
        .unwrap_err()
        .to_string()
}

fn track(a: Point, b: Point) -> Copper {
    Copper {
        land: None,
        a,
        b,
        radius: 100.0,
        layers: etchline::geometry::LayerSet::on_face(Side::Top),
    }
}

fn contains_region(regions: &[pour::Region], point: Point) -> bool {
    let inside = |path: &[Point]| {
        let mut inside = false;
        for i in 0..path.len() {
            let (a, b) = (path[i], path[(i + 1) % path.len()]);
            if (a[1] > point[1]) != (b[1] > point[1]) {
                let x = f64::from(a[0])
                    + f64::from(point[1] - a[1]) * f64::from(b[0] - a[0]) / f64::from(b[1] - a[1]);
                if f64::from(point[0]) < x {
                    inside = !inside;
                }
            }
        }
        inside
    };
    regions.iter().any(|region| {
        region
            .contours_um
            .first()
            .is_some_and(|outer| inside(outer))
            && !region.contours_um[1..].iter().any(|hole| inside(hole))
    })
}

#[test]
fn polygon_keepouts_validate_and_store_native_micrometers() {
    let sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"keepout","id":"rect","min":[1,1],"max":[3,3]},
            {"op":"keepout","id":"notch","polygon":[[4,2],[8,2],[8,4],[6,4],[6,8],[4,8]]},
            {"op":"keepout","id":"closed","polygon":[[10,2],[14,2],[14,6],[10,6],[10,2]]}
        ]"#,
    );
    assert_eq!(
        sample.keepouts["rect"],
        Keepout::Rectangle(etchline::model::Rect {
            min: [1000, 1000],
            max: [3000, 3000],
        })
    );
    assert_eq!(
        sample.keepouts["notch"],
        Keepout::Polygon(
            Polygon::new(vec![
                [4000, 2000],
                [8000, 2000],
                [8000, 4000],
                [6000, 4000],
                [6000, 8000],
                [4000, 8000],
            ])
            .unwrap()
        )
    );
    assert_eq!(
        sample.keepouts["closed"],
        Keepout::Polygon(
            Polygon::new(vec![
                [10000, 2000],
                [14000, 2000],
                [14000, 6000],
                [10000, 6000]
            ])
            .unwrap()
        )
    );
    assert_eq!(
        serde_json::to_string(&sample.keepouts["rect"]).unwrap(),
        r#"{"min":[1000,1000],"max":[3000,3000]}"#
    );
    let saved = serde_json::to_value(&sample).unwrap();
    assert_eq!(
        saved["keepouts"]["rect"],
        json!({"min":[1000,1000],"max":[3000,3000]})
    );
    assert_eq!(
        saved["keepouts"]["closed"],
        json!({"polygon":[[10000,2000],[14000,2000],[14000,6000],[10000,6000]]})
    );
    let reloaded: Board = serde_json::from_value(saved).unwrap();
    assert_eq!(reloaded, sample);

    let keepout = &sample.keepouts["notch"];
    assert_eq!(keepout.bounds().min, [4000, 2000]);
    assert_eq!(keepout.bounds().max, [8000, 8000]);
    assert!(keepout.contains([5000, 3000]));
    assert!(!keepout.contains([7000, 5000]));
}

#[test]
fn keepout_restrictions_keep_legacy_serialization_and_round_trip_nondefaults() {
    for (source, expected) in [
        (
            json!({"min":[1000,1000],"max":[3000,3000]}),
            json!({"min":[1000,1000],"max":[3000,3000]}),
        ),
        (
            json!({"polygon":[[0,0],[4000,0],[4000,3000],[0,3000]]}),
            json!({"polygon":[[0,0],[4000,0],[4000,3000],[0,3000]]}),
        ),
    ] {
        let keepout: Keepout = serde_json::from_value(source).unwrap();
        assert!(keepout.restrictions().is_default());
        assert_eq!(serde_json::to_value(&keepout).unwrap(), expected);
    }

    let restricted: Keepout = serde_json::from_value(json!({
        "min":[1000,1000],"max":[3000,3000],
        "restrictions":{"tracks":false,"vias":true,"pads":false,"pours":true,"components":false}
    }))
    .unwrap();
    let encoded = serde_json::to_value(&restricted).unwrap();
    assert_eq!(
        encoded["restrictions"],
        json!({"tracks":false,"vias":true,"pads":false,"pours":true,"components":false})
    );
    let decoded: Keepout = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, restricted);
    assert_eq!(
        restricted.restrictions(),
        &KeepoutRestrictions {
            tracks: false,
            vias: true,
            pads: false,
            pours: true,
            components: false,
        }
    );
}

#[test]
fn keepout_deserialization_rejects_null_mixed_and_unknown_fields() {
    for malformed in [
        json!({"min":null,"max":[3000,3000]}),
        json!({"min":[1000,1000],"max":[3000,3000],"polygon":[[0,0],[1,0],[1,1]]}),
        json!({"polygon":[[0,0],[4000,0],[4000,3000],[0,3000]],"restrictions":null}),
        json!({"polygon":[[0,0],[4000,0],[4000,3000],[0,3000]],"restrictions":{"tracks":false,"bogus":true}}),
        json!({"min":[1000,1000],"max":[3000,3000],"extra":true}),
    ] {
        assert!(
            serde_json::from_value::<Keepout>(malformed.clone()).is_err(),
            "{malformed}"
        );
    }
}

#[test]
fn keepout_edit_accepts_all_restriction_classes_and_enforces_drc_classes() {
    let mut board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[8,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1","R2.1"]},
            {"op":"track","id":"cross","net":"N","side":"top","from":[2,5],"to":[8,5],"width":0.2},
            {"op":"via","id":"cross","net":"N","at":[5,5],"diameter":0.6,"drill":0.3},
            {"op":"keepout","id":"scope","min":[1,1],"max":[9,9]}
        ]"#,
    );
    let issues = geometry::check(&board);
    let keepout_items = |issues: &[etchline::geometry::Issue]| {
        issues
            .iter()
            .filter(|issue| {
                issue.code == "keepout" && issue.items.last().is_some_and(|id| id == "scope")
            })
            .map(|issue| issue.items[0].clone())
            .collect::<BTreeSet<_>>()
    };
    assert!(keepout_items(&issues).contains("track/cross"));
    assert!(keepout_items(&issues).contains("via/cross"));
    assert!(keepout_items(&issues).contains("R1.1"));

    let update = |tracks, vias, pads| {
        serde_json::from_value::<Keepout>(json!({
            "min":[1000,1000],"max":[9000,9000],
            "restrictions":{"tracks":tracks,"vias":vias,"pads":pads}
        }))
        .unwrap()
    };
    board
        .keepouts
        .insert("scope".into(), update(false, true, false));
    assert_eq!(
        keepout_items(&geometry::check(&board)),
        BTreeSet::from(["via/cross".to_owned()])
    );
    board
        .keepouts
        .insert("scope".into(), update(true, false, false));
    assert_eq!(
        keepout_items(&geometry::check(&board)),
        BTreeSet::from(["track/cross".to_owned()])
    );
    board
        .keepouts
        .insert("scope".into(), update(false, false, true));
    let pad_issues = keepout_items(&geometry::check(&board));
    assert!(pad_issues.contains("R1.1"));
    assert!(!pad_issues.contains("track/cross"));
    assert!(!pad_issues.contains("via/cross"));

    let probe = track([5000, 5000], [5000, 5000]);
    board
        .keepouts
        .insert("scope".into(), update(false, false, false));
    assert!(!geometry::intersects_keepout_class(
        &probe,
        &board.keepouts["scope"],
        etchline::geometry::KeepoutClass::Via
    ));
    board
        .keepouts
        .insert("scope".into(), update(true, true, true));
    assert!(geometry::intersects_keepout_class(
        &probe,
        &board.keepouts["scope"],
        etchline::geometry::KeepoutClass::Via
    ));

    for restrictions in [json!({"pours":false}), json!({"components":false})] {
        let input = json!({"op":"keepout","id":"unsupported","min":[1,1],"max":[2,2],"restrictions":restrictions});
        let result = serde_json::from_value::<Edit>(input.clone()).unwrap();
        let mut board = Board::default();
        edit(&mut board, result, parts::get).unwrap();
        assert_eq!(
            board.keepouts["unsupported"].restrictions().pours,
            restrictions["pours"].as_bool().unwrap_or(true)
        );
        assert_eq!(
            board.keepouts["unsupported"].restrictions().components,
            restrictions["components"].as_bool().unwrap_or(true)
        );
    }
    for malformed in [
        json!({"op":"keepout","id":"x","min":[1,1],"max":[2,2],"restrictions":null}),
        json!({"op":"keepout","id":"x","min":[1,1],"max":[2,2],"restrictions":{"tracks":"false"}}),
        json!({"op":"keepout","id":"x","min":[1,1],"max":[2,2],"restrictions":{"unknown":false}}),
    ] {
        assert!(serde_json::from_value::<Edit>(malformed).is_err());
    }
}

#[test]
fn malformed_and_overlapping_polygon_keepouts_are_rejected() {
    for invalid in [
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[1,0]]}"#,
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[4,0],[4,0],[4,4],[0,4]]}"#,
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[4,0],[2,0],[2,2],[0,2]]}"#,
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[4,4],[0,4],[4,0]]}"#,
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[2,0],[4,0]]}"#,
        r#"{"op":"keepout","id":"x","min":[0,0],"max":[1,1],"polygon":[[0,0],[1,0],[1,1]]}"#,
        r#"{"op":"keepout","id":"x","min":[0,0]}"#,
        r#"{"op":"keepout","id":"x","polygon":[[0,0],[200.001,0],[1,1]]}"#,
    ] {
        assert!(!error(invalid).is_empty(), "{invalid}");
    }
}

#[test]
fn concave_keepouts_use_actual_geometry_for_clearance_and_drc() {
    let mut board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"keepout","id":"notch","polygon":[[2,2],[6,2],[6,4],[4,4],[4,6],[2,6]]}
        ]"#,
    );
    board.nets.insert("N".into(), BTreeSet::new());
    let keepout = &board.keepouts["notch"];
    let open = track([5000, 4800], [5000, 5200]);
    assert!(!geometry::intersects_keepout(&open, keepout));
    let inside = track([3000, 3000], [3500, 3000]);
    assert!(geometry::intersects_keepout(&inside, keepout));
    let boundary = track([1800, 3000], [1850, 3000]);
    assert!(geometry::intersects_keepout(&boundary, keepout));
    let clear = track([1600, 3000], [1650, 3000]);
    assert!(!geometry::intersects_keepout(&clear, keepout));

    board.tracks.insert(
        "open".into(),
        Track {
            taper_end_width_um: None,
            a: [5000, 4800],
            b: [5000, 5200],
            arc: None,
            layer: etchline::model::TrackLayer::Outer { side: Side::Top },
            width: 200,
            net: "N".into(),
        },
    );
    assert!(
        geometry::check(&board)
            .iter()
            .all(|issue| { issue.code != "keepout" || issue.items != ["track/open", "notch"] })
    );
    board.tracks.insert(
        "blocked".into(),
        Track {
            taper_end_width_um: None,
            a: [3000, 2500],
            b: [3500, 2500],
            arc: None,
            layer: etchline::model::TrackLayer::Outer { side: Side::Top },
            width: 200,
            net: "N".into(),
        },
    );
    assert!(
        geometry::check(&board)
            .iter()
            .any(|issue| issue.code == "keepout" && issue.items == ["track/blocked", "notch"])
    );
}

#[test]
fn circular_mechanical_holes_check_keepouts_at_the_offset_drill_center() {
    let board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"keepout","id":"no-drill","min":[3,3],"max":[5,5]},
            {"op":"hole","id":"offset-hole","at":[2,4],"diameter":1,"drill_offset":[1.5,0]}
        ]"#,
    );
    assert!(geometry::check(&board).iter().any(|issue| {
        issue.code == "keepout" && issue.items == ["hole/offset-hole", "no-drill"]
    }));
}

#[test]
fn polygon_keepout_routes_around_concave_outline() {
    let mut board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[24,16]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,7],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"SDA","pads":["R1.2","R2.1"]},
            {"op":"keepout","id":"notch","polygon":[[10,4],[13,4],[13,6],[11.5,6],[11.5,8],[10,8]]}
        ]"#,
    );
    let unresolved = etchline::router::route(&mut board, "route SDA").unwrap();
    assert!(unresolved.is_empty(), "{unresolved:?}");
    assert!(
        board.tracks.values().any(|track| {
            track.a[1].min(track.b[1]) < 4000 || track.a[1].max(track.b[1]) > 8000
        })
    );
    assert!(geometry::check(&board).is_empty());
}

#[test]
fn disabled_track_restriction_allows_route_through_keepout() {
    let mut board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[24,16]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,7],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"SDA","pads":["R1.2","R2.1"]},
            {"op":"keepout","id":"wall","min":[10,4],"max":[14,10],"restrictions":{"tracks":false}}
        ]"#,
    );
    let unresolved = etchline::router::route(&mut board, "route SDA").unwrap();
    assert!(unresolved.is_empty(), "{unresolved:?}");
    assert!(board.tracks.values().any(|track| {
        track.a[0].min(track.b[0]) < 10_000
            && track.a[0].max(track.b[0]) > 14_000
            && (track.a[1] + track.b[1]) / 2 >= 4_000
            && (track.a[1] + track.b[1]) / 2 <= 10_000
    }));
    assert!(geometry::check(&board).iter().all(|issue| {
        issue.code != "keepout" || issue.items.last().is_none_or(|id| id != "wall")
    }));
}

#[test]
fn enabled_track_restriction_blocks_route_without_partial_copper() {
    let mut board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[24,16]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,8],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,8],"rotation":0,"side":"top"},
            {"op":"connect","net":"SDA","pads":["R1.2","R2.1"]},
            {"op":"keepout","id":"wall","min":[11,0],"max":[13,16]}
        ]"#,
    );
    let before = board.tracks.clone();
    let unresolved = etchline::router::route(&mut board, "route SDA").unwrap();
    assert!(!unresolved.is_empty());
    assert_eq!(board.tracks, before);
}

#[test]
fn polygon_keepout_clips_pours_and_keeps_concave_opening_filled() {
    let board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Test land","source":"Etchline fixture",
                "pads":{"1":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[1,1],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[9,9],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"keepout","id":"notch","polygon":[[2,2],[6,2],[6,4],[4,4],[4,6],[2,6]]},
            {"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[10,10],"connection":"solid"}
        ]"#,
    );
    let fill = pour::fill(&board).unwrap();
    assert!(fill.failure.is_none(), "{:?}", fill.failure);
    assert!(contains_region(&fill.regions, [5500, 5500]));
    assert!(!contains_region(&fill.regions, [3000, 3000]));
    assert!(!contains_region(&fill.regions, [4050, 5000]));
    assert!(!contains_region(&fill.regions, [1900, 3000]));

    let mut through = board.clone();
    through.keepouts.insert(
        "notch".into(),
        serde_json::from_value(json!({
            "polygon":[[2000,2000],[6000,2000],[6000,4000],[4000,4000],[4000,6000],[2000,6000]],
            "restrictions":{"pours":false}
        }))
        .unwrap(),
    );
    let through_fill = pour::fill(&through).unwrap();
    let repeat_fill = pour::fill(&through).unwrap();
    assert!(through_fill.failure.is_none(), "{:?}", through_fill.failure);
    assert!(contains_region(&through_fill.regions, [3000, 3000]));
    assert!(contains_region(&through_fill.regions, [4050, 5000]));
    assert_eq!(
        serde_json::to_value(&through_fill.regions).unwrap(),
        serde_json::to_value(&repeat_fill.regions).unwrap()
    );

    let issues = geometry::check(&board);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn keepout_help_discovery_and_failed_cli_or_mcp_apply_roll_back() {
    let directory = temporary("workflow");
    let project_path = directory.join("board.etch");
    let artifacts = directory.join("artifacts");
    let help = Command::new(BIN)
        .args([
            "inspect",
            project_path.to_str().unwrap(),
            "--help-topic",
            "keepout",
        ])
        .output()
        .unwrap();
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    let help: Value = serde_json::from_slice(&help.stdout).unwrap();
    assert_eq!(help["topic"], "keepout");
    assert_eq!(help["help"]["polygon"]["edits"][0]["op"], json!("keepout"));
    assert!(help["help"]["example"]["edits"][0]["polygon"].is_array());

    let mut session =
        mcp::Session::spawn_with_args(BIN, &project_path, &artifacts, None, &["--full-schema"]);
    let (discovery, _) = session.request("tools/list", json!({}));
    let apply = discovery["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "apply")
        .unwrap();
    let schema = apply["inputSchema"]["properties"]["edits"]["items"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schema| schema["properties"]["op"]["const"] == "keepout")
        .unwrap();
    assert_eq!(schema["properties"]["polygon"]["type"], "array");
    assert_eq!(schema["properties"]["layers"]["minItems"], 1);
    assert_eq!(
        schema["properties"]["restrictions"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["properties"]["restrictions"]["properties"]["tracks"]["default"],
        true
    );
    let (formed, _) = session.tool(
        "apply",
        json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"keepout","id":"notch","polygon":[[2,2],[6,2],[6,4],[4,4],[4,6],[2,6]],"restrictions":{"tracks":false}}
        ]}),
    );
    assert_eq!(formed["revision"], 1);
    let saved: Project = serde_json::from_slice(&fs::read(&project_path).unwrap()).unwrap();
    assert!(
        !saved.board(1).unwrap().keepouts["notch"]
            .restrictions()
            .tracks
    );

    let before = fs::read(&project_path).unwrap();
    let (failed, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"keepout","id":"ok","min":[7,7],"max":[9,9]},
            {"op":"keepout","id":"bad","polygon":[[0,0],[4,4],[0,4],[4,0]]}
        ]}}),
    );
    assert_eq!(failed["isError"], true);
    assert_eq!(fs::read(&project_path).unwrap(), before);
    let (status, _) = session.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 1);
    let saved: Project = serde_json::from_slice(&fs::read(&project_path).unwrap()).unwrap();
    assert!(!saved.board(1).unwrap().keepouts.contains_key("ok"));

    let (malformed_restriction, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[{
            "op":"keepout","id":"unsupported","min":[1,1],"max":[2,2],
            "restrictions":{"components":"false"}
        }]}}),
    );
    assert_eq!(malformed_restriction["isError"], true);
    assert_eq!(fs::read(&project_path).unwrap(), before);

    let input = directory.join("valid.json");
    fs::write(
        &input,
        br#"[{"op":"keepout","id":"notch2","polygon":[[7,2],[9,2],[9,5],[7,5]],"restrictions":{"tracks":false}}]"#,
    )
    .unwrap();
    let output = Command::new(BIN)
        .args([
            "apply",
            project_path.to_str().unwrap(),
            "1",
            input.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let applied: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(applied["revision"], 2);
    let cli_saved: Project = serde_json::from_slice(&fs::read(&project_path).unwrap()).unwrap();
    assert!(
        !cli_saved.board(2).unwrap().keepouts["notch2"]
            .restrictions()
            .tracks
    );

    let invalid = directory.join("invalid.json");
    fs::write(
        &invalid,
        br#"[{"op":"keepout","id":"bad","polygon":[[0,0],[4,0],[2,0],[2,2]]}]"#,
    )
    .unwrap();
    let after = fs::read(&project_path).unwrap();
    let output = Command::new(BIN)
        .args([
            "apply",
            project_path.to_str().unwrap(),
            "2",
            invalid.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&project_path).unwrap(), after);
    let unsupported_file = directory.join("unsupported.json");
    fs::write(
        &unsupported_file,
        br#"[{"op":"keepout","id":"bad","min":[1,1],"max":[2,2],"restrictions":{"components":"false"}}]"#,
    )
    .unwrap();
    let output = Command::new(BIN)
        .args([
            "apply",
            project_path.to_str().unwrap(),
            "2",
            unsupported_file.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&project_path).unwrap(), after);
    let (status, _) = session.tool("tx", json!({"action":"status"}));
    assert_eq!(status["revision"], 2);

    let (svg, _) = session.tool("export", json!({"revision":2,"format":"svg","side":"top"}));
    let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("id=\"keepouts\""));
    assert!(svg.contains("keepout/notch2"));
    assert!(svg.contains("url(#keepout-hatch)"));
    let (preview, _) = session.tool("export", json!({"revision":2,"side":"top"}));
    let png = fs::read(preview["png"].as_str().unwrap()).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    assert!(pixels.as_chunks::<3>().0.contains(&[149, 100, 101]));
    session.close();
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn component_restriction_controls_courtyard_drc_and_initial_placement() {
    for components_restricted in [true, false] {
        let label = format!("components-{components_restricted}");
        let mcp_dir = temporary(&format!("{label}-mcp"));
        let cli_dir = temporary(&format!("{label}-cli"));
        let mcp_project = mcp_dir.join("board.etch");
        let cli_project = cli_dir.join("board.etch");
        let mcp_artifacts = mcp_dir.join("artifacts");
        let cli_artifacts = cli_dir.join("artifacts");
        fs::create_dir(&mcp_artifacts).unwrap();
        fs::create_dir(&cli_artifacts).unwrap();
        let edits = json!([
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"footprint","id":"courtyard-part","revision":1,"description":"keepout courtyard fixture","source":"Etchline tests","courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.2}}},
            {"op":"place","id":"C","part":"courtyard-part","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
            {"op":"add_component","id":"D","part":"courtyard-part","library_revision":1},
            {"op":"keepout","id":"all-board","min":[0,0],"max":[20,20],"restrictions":{"tracks":false,"vias":false,"pads":false,"pours":false,"components":components_restricted}}
        ]);
        let mut session = mcp::Session::spawn(BIN, &mcp_project, &mcp_artifacts, None);
        let applied = session.tool("apply", json!({"revision":0,"edits":edits})).0;
        assert_eq!(applied["revision"], 1);
        let bytes_before_bad_edit = fs::read(&mcp_project).unwrap();
        let (bad_edit, _) = session.request(
            "tools/call",
            json!({"name":"apply","arguments":{"revision":1,"edits":[{
                "op":"keepout","id":"bad","min":[1,1],"max":[2,2],
                "restrictions":{"components":"false"}
            }]}}),
        );
        assert_eq!(bad_edit["isError"], true);
        assert_eq!(fs::read(&mcp_project).unwrap(), bytes_before_bad_edit);

        let mcp_drc = session.tool("inspect", json!({})).0;
        let drc_report: Value =
            serde_json::from_slice(&fs::read(mcp_drc["report"].as_str().unwrap()).unwrap())
                .unwrap();
        let has_courtyard_issue = drc_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "courtyard_keepout"
                    && issue["items"] == json!(["C", "keepout/all-board"])
            });
        assert_eq!(has_courtyard_issue, components_restricted);
        let preview = session
            .tool(
                "inspect",
                json!({"view":"auto_place","max_placements":1,"sides":["top"],"rotations":[0]}),
            )
            .0;
        assert_eq!(
            preview["placements"].as_array().unwrap().is_empty(),
            components_restricted
        );
        assert_eq!(
            preview["unsatisfied_restrictions"]
                .as_array()
                .unwrap()
                .contains(&json!("D")),
            components_restricted
        );

        let manual_place =
            json!([{"op":"place_component","id":"D","at":[5,5],"rotation":0,"side":"top"}]);
        let bytes_before_place = fs::read(&mcp_project).unwrap();
        if components_restricted {
            let (rejected, _) = session.request(
                "tools/call",
                json!({"name":"apply","arguments":{"revision":1,"edits":manual_place}}),
            );
            assert_eq!(rejected["isError"], true);
            assert!(
                rejected
                    .to_string()
                    .contains("courtyard intersects a restricted keepout")
            );
            assert_eq!(fs::read(&mcp_project).unwrap(), bytes_before_place);
        } else {
            assert_eq!(
                session
                    .tool("apply", json!({"revision":1,"edits":manual_place}))
                    .0["revision"],
                2
            );
        }

        let edits_path = mcp_dir.join("edits.json");
        fs::write(&edits_path, serde_json::to_vec(&edits).unwrap()).unwrap();
        let cli_apply = Command::new(BIN)
            .args([
                "apply",
                cli_project.to_str().unwrap(),
                "0",
                edits_path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            cli_apply.status.success(),
            "{}",
            String::from_utf8_lossy(&cli_apply.stderr)
        );
        assert_eq!(fs::read(&cli_project).unwrap(), bytes_before_bad_edit);

        let request_path = cli_dir.join("inspect.json");
        let request =
            json!({"view":"auto_place","max_placements":1,"sides":["top"],"rotations":[0]});
        fs::write(&request_path, serde_json::to_vec(&request).unwrap()).unwrap();
        let cli_preview = Command::new(BIN)
            .args([
                "inspect",
                cli_project.to_str().unwrap(),
                "--request",
                request_path.to_str().unwrap(),
                cli_artifacts.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            cli_preview.status.success(),
            "{}",
            String::from_utf8_lossy(&cli_preview.stderr)
        );
        let cli_preview: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
        assert_eq!(cli_preview, preview);

        let manual_path = cli_dir.join("manual-place.json");
        fs::write(&manual_path, serde_json::to_vec(&manual_place).unwrap()).unwrap();
        let cli_place = Command::new(BIN)
            .args([
                "apply",
                cli_project.to_str().unwrap(),
                "1",
                manual_path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(cli_place.status.success(), !components_restricted);
        if components_restricted {
            assert!(
                String::from_utf8_lossy(&cli_place.stderr)
                    .contains("courtyard intersects a restricted keepout")
            );
            assert_eq!(fs::read(&cli_project).unwrap(), bytes_before_place);
        } else {
            assert_eq!(
                fs::read(&cli_project).unwrap(),
                fs::read(&mcp_project).unwrap()
            );
        }

        session.close();
        fs::remove_dir_all(mcp_dir).unwrap();
        fs::remove_dir_all(cli_dir).unwrap();
    }
}

#[test]
fn legacy_global_keepouts_block_each_class_with_a_named_inner_layer() {
    let base = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Keepout test land","source":"test",
             "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,2],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[9,9],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"inner_track","id":"cross","net":"GND","layer":"signal","from":[5,12],"to":[15,12],"width":0.2},
            {"op":"via","id":"cross","net":"GND","at":[12,12],"diameter":0.6,"drill":0.3},
            {"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[20,20],"connection":"solid"}
        ]"#,
    );
    for legacy in [
        json!({"min":[8000,8000],"max":[14000,14000]}),
        json!({"polygon":[[8000,8000],[14000,8000],[14000,14000],[8000,14000]]}),
    ] {
        for (class, expected) in [
            ("tracks", Some(("keepout", "track/cross", "scope"))),
            ("vias", Some(("keepout", "via/cross", "scope"))),
            ("pads", Some(("keepout", "B.1", "scope"))),
            (
                "components",
                Some(("courtyard_keepout", "B", "keepout/scope")),
            ),
            ("pours", None),
        ] {
            let mut enabled = base.clone();
            enabled.keepouts.insert(
                "scope".into(),
                serde_json::from_value(legacy.clone()).unwrap(),
            );
            let mut input = legacy.clone();
            input["restrictions"] = json!({class:false});
            let mut disabled = base.clone();
            disabled
                .keepouts
                .insert("scope".into(), serde_json::from_value(input).unwrap());
            if let Some((code, item, region)) = expected {
                let blocks = |board: &Board| {
                    geometry::check(board)
                        .iter()
                        .any(|issue| issue.code == code && issue.items == [item, region])
                };
                assert!(blocks(&enabled), "{class} {legacy}");
                assert!(!blocks(&disabled), "{class} {legacy}");
            } else {
                let fills = |board: &Board| {
                    let fill = pour::fill(board).unwrap();
                    assert!(fill.failure.is_none(), "{:?}", fill.failure);
                    contains_region(&fill.regions, [11_000, 11_000])
                };
                assert!(!fills(&enabled), "{legacy}");
                assert!(fills(&disabled), "{legacy}");
            }
        }
    }
}

#[test]
fn named_keepout_layers_validate_before_saving() {
    let dir = temporary("layer-names");
    let path = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(path.clone(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"set_copper_layers","inner":["signal","plane"]}
            ]}),
        )
        .unwrap();
    let original = fs::read(&path).unwrap();
    for (layers, expected) in [
        (json!([]), "nonempty"),
        (json!(["missing"]), "unknown keepout copper layer missing"),
    ] {
        let error = engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"keepout","id":"area","min":[1,1],"max":[3,3],"layers":layers}
                ]}),
            )
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"keepout","id":"area","min":[1,1],"max":[3,3],"layers":["top","signal"]}
            ]}),
        )
        .unwrap();
    etchline::project::with_project(&path, false, |reopened| {
        let keepout = &reopened.board(2)?.keepouts["area"];
        assert_eq!(
            keepout.layer_names(),
            Some(["signal".to_owned(), "top".to_owned()].as_slice())
        );
        Ok(())
    })
    .unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keepout_layer_selections_serialize_in_canonical_order() {
    let first = board(
        r#"[{"op":"set_copper_layers","inner":["signal"]},{"op":"keepout","id":"scope","min":[1,1],"max":[9,9],"layers":["top","signal","bottom"]}]"#,
    );
    let permuted_with_duplicate = board(
        r#"[{"op":"set_copper_layers","inner":["signal"]},{"op":"keepout","id":"scope","min":[1,1],"max":[9,9],"layers":["bottom","top","signal","top"]}]"#,
    );

    let first_saved = serde_json::to_value(&first).unwrap();
    let second_saved = serde_json::to_value(&permuted_with_duplicate).unwrap();
    let expected = json!(["bottom", "signal", "top"]);

    assert_eq!(first_saved["keepouts"]["scope"]["layers"], expected);
    assert_eq!(second_saved["keepouts"]["scope"]["layers"], expected);
    assert_eq!(first_saved, second_saved);

    let mut unordered = first_saved.clone();
    unordered["keepouts"]["scope"]["layers"] = json!(["top", "bottom", "signal", "top"]);
    let reopened: Board = serde_json::from_value(unordered).unwrap();
    assert_eq!(serde_json::to_value(reopened).unwrap(), first_saved);
}

#[test]
fn component_keepouts_require_at_least_one_outer_layer() {
    let dir = temporary("component-layers");
    let path = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(path.clone(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"set_copper_layers","inner":["signal"]}
            ]}),
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    for restrictions in [json!({}), json!({"components":true})] {
        let error = engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"keepout","id":"faces","min":[1,1],"max":[3,3],"layers":["bottom"]},
                    {"op":"keepout","id":"signal","min":[5,5],"max":[7,7],"layers":["signal"],"restrictions":restrictions}
                ]}),
            )
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("component keepout layers must include top or bottom"),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"keepout","id":"faces","min":[1,1],"max":[3,3],"layers":["bottom"]},
                {"op":"keepout","id":"signal","min":[5,5],"max":[7,7],"layers":["signal"],"restrictions":{"components":false}}
            ]}),
        )
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stack_changes_preserve_named_keepouts_and_reject_layer_removal() {
    let mut sample = board(
        r#"[
            {"op":"set_copper_layers","inner":["signal","plane","spare"]},
            {"op":"keepout","id":"cross","min":[1,1],"max":[3,3],"layers":["top","signal"]}
        ]"#,
    );
    let original = sample.keepouts["cross"].clone();
    let change = |inner| {
        serde_json::from_value::<Edit>(json!({
            "op":"set_copper_layers", "inner":inner
        }))
        .unwrap()
    };
    edit(&mut sample, change(vec!["plane", "signal"]), parts::get).unwrap();
    assert_eq!(sample.keepouts["cross"], original);

    let before = sample.clone();
    let error = edit(&mut sample, change(vec!["plane"]), parts::get).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("keepout/cross: unknown keepout copper layer signal"),
        "{error}"
    );
    assert_eq!(sample, before);
}

#[test]
fn track_keepouts_apply_only_on_selected_copper_layers() {
    let sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[18,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1","R2.1"]},
            {"op":"track","id":"top","net":"N","side":"top","from":[3,10],"to":[17,10],"width":0.2},
            {"op":"inner_track","id":"signal","net":"N","layer":"signal","from":[3,10],"to":[17,10],"width":0.2},
            {"op":"inner_track","id":"plane","net":"N","layer":"plane","from":[3,10],"to":[17,10],"width":0.2},
            {"op":"keepout","id":"strip","min":[8,6],"max":[12,14],"layers":["top","signal"]}
        ]"#,
    );
    let blocked: BTreeSet<_> = geometry::check(&sample)
        .into_iter()
        .filter(|issue| issue.code == "keepout" && issue.items[1] == "strip")
        .map(|issue| issue.items[0].clone())
        .collect();
    assert_eq!(
        blocked,
        BTreeSet::from(["track/signal".to_owned(), "track/top".to_owned()])
    );
}
#[test]
fn scoped_via_keepout_uses_via_span_intersection() {
    let mut sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Keepout test land","source":"test",
             "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":1}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,2],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[18,18],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1","B.1"]},
            {"op":"via","id":"signal-span","net":"GND","at":[6,6],"diameter":0.6,"drill":0.3,"span":{"from":"top","to":"signal"}},
            {"op":"via","id":"plane-span","net":"GND","at":[10,10],"diameter":0.6,"drill":0.3,"span":{"from":"plane","to":"bottom"}},
            {"op":"via","id":"through","net":"GND","at":[14,14],"diameter":0.6,"drill":0.3}
        ]"#,
    );
    sample.keepouts.insert(
        "signal-only".into(),
        serde_json::from_value(json!({
            "min":[4000,4000], "max":[16000,16000],
            "layers":["signal"],
            "restrictions":{"tracks":false,"vias":true,"pads":false,"pours":false,"components":false}
        }))
        .unwrap(),
    );

    let keepout_ids: BTreeSet<String> = geometry::check(&sample)
        .into_iter()
        .filter(|issue| issue.code == "keepout" && issue.items.iter().any(|id| id == "signal-only"))
        .flat_map(|issue| issue.items.into_iter().filter(|id| id.starts_with("via/")))
        .collect();
    assert_eq!(
        keepout_ids,
        BTreeSet::from(["via/signal-span".to_owned(), "via/through".to_owned()])
    );
}

#[test]
fn pad_keepout_layer_scope_distinguishes_top_bottom_and_plated_pads() {
    let board = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal"]},
            {"op":"footprint","id":"fixture","revision":1,"description":"Scoped pad fixture","source":"Etchline tests","pads":{
                "through":{"at":[0,0],"diameter":1,"drill":0.4},
                "smd":{"at":[0,0],"diameter":1}
            }},
            {"op":"place","id":"P","part":"fixture","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
            {"op":"place","id":"B","part":"fixture","library_revision":1,"at":[10,10],"rotation":0,"side":"bottom"},
            {"op":"set_pad_stack","pad":"P.through","overrides":[{"layer":"signal","land":{"mode":"suppress"}}]},
            {"op":"keepout","id":"inner-only","min":[9,9],"max":[11,11],"layers":["signal"],"restrictions":{"tracks":false,"vias":false,"pads":true,"pours":false,"components":false}},
            {"op":"keepout","id":"top-only","min":[9,9],"max":[11,11],"layers":["top"],"restrictions":{"tracks":false,"vias":false,"pads":true,"pours":false,"components":false}}
        ]"#,
    );

    let issues = geometry::check(&board);
    let flagged = |name: &str| -> BTreeSet<String> {
        issues
            .iter()
            .filter(|issue| issue.code == "keepout" && issue.items[1] == name)
            .map(|issue| issue.items[0].clone())
            .collect()
    };
    assert_eq!(
        flagged("top-only"),
        BTreeSet::from([
            "P.through".to_owned(),
            "P.smd".to_owned(),
            "B.through".to_owned()
        ])
    );
    assert_eq!(
        flagged("inner-only"),
        BTreeSet::from(["B.through".to_owned()])
    );
}

#[test]
fn router_uses_an_inner_layer_to_cross_an_outer_keepout() {
    let mut sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[24,16]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,7],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.2","R2.1"]},
            {"op":"keepout","id":"wall","min":[10,0],"max":[14,16],"layers":["top","bottom"]}
        ]"#,
    );
    let unresolved = etchline::router::route(&mut sample, "route N").unwrap();
    assert!(unresolved.is_empty(), "{unresolved:?}");
    assert!(sample.tracks.values().any(|track| {
        matches!(track.layer, etchline::model::TrackLayer::Inner { .. })
            && track.a[0].min(track.b[0]) < 14000
            && track.a[0].max(track.b[0]) > 10000
    }));
    assert!(
        geometry::check(&sample).is_empty(),
        "{:?}",
        geometry::check(&sample)
    );
}

#[test]
fn via_stitching_skips_columns_touching_a_scoped_inner_keepout() {
    let mut sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[3,3],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["J1.POS"]},
            {"op":"copper_pour","id":"ground-top","net":"GND","layer":"top","min":[0,0],"max":[20,20],"connection":"solid"},
            {"op":"copper_pour","id":"ground-bottom","net":"GND","layer":"bottom","min":[0,0],"max":[20,20],"connection":"solid"}
        ]"#,
    );
    sample.keepouts.insert(
        "plane-ban".into(),
        serde_json::from_value(json!({
            "min":[0,0], "max":[20000,20000], "layers":["plane"],
            "restrictions":{"tracks":false,"vias":true,"pads":false,"pours":false,"components":false}
        })).unwrap(),
    );
    let stitch = |avoid_keepouts| {
        serde_json::from_value::<Edit>(json!({
            "op":"stitch_vias", "id_prefix":"STITCH", "net":"GND", "pitch_mm":5,
            "edge_setback_mm":1, "avoid_keepouts":avoid_keepouts
        }))
        .unwrap()
    };
    let error = edit(&mut sample, stitch(true), parts::get).unwrap_err();
    assert!(
        error.to_string().contains("no eligible positions"),
        "{error}"
    );
    assert!(sample.vias.is_empty());
    edit(&mut sample, stitch(false), parts::get).unwrap();
    assert!(!sample.vias.is_empty());
}

#[test]
fn scoped_keepout_clips_only_selected_copper_pour_layer() {
    let sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[10,10]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"footprint","id":"LAND","revision":1,"description":"Plane seed","source":"Etchline tests","pads":{"1":{"at":[0,0],"diameter":1,"drill":0.4}}},
            {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[1,1],"rotation":0,"side":"top"},
            {"op":"connect","net":"GND","pads":["A.1"]},
            {"op":"keepout","id":"plane-ban","min":[4,4],"max":[6,6],"layers":["plane"],"restrictions":{"tracks":false,"vias":false,"pads":false,"pours":true,"components":false}},
            {"op":"copper_pour","id":"signal-fill","net":"GND","layer":"signal","min":[0,0],"max":[10,10],"connection":"solid"},
            {"op":"copper_pour","id":"plane-fill","net":"GND","layer":"plane","min":[0,0],"max":[10,10],"connection":"solid"}
        ]"#,
    );
    for (other_pour, expected) in [("plane-fill", true), ("signal-fill", false)] {
        let mut single_layer = sample.clone();
        single_layer.pours.remove(other_pour).unwrap();
        let fill = pour::fill(&single_layer).unwrap();
        assert!(fill.failure.is_none(), "{:?}", fill.failure);
        assert!(contains_region(&fill.regions, [3000, 3000]));
        assert_eq!(contains_region(&fill.regions, [5000, 5000]), expected);
    }
}

#[test]
fn component_can_be_placed_on_the_face_outside_the_keepout() {
    let dir = temporary("face-placement");
    let path = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(path.clone(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,20]},
                {"op":"footprint","id":"COURT","revision":1,"description":"Face keepout test","source":"test",
                 "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}},
                {"op":"add_component","id":"C1","part":"COURT","library_revision":1},
                {"op":"keepout","id":"top","min":[8,8],"max":[12,12],"layers":["top"]}
            ]}),
        )
        .unwrap();
    let before = fs::read(&path).unwrap();
    let place = |side| {
        json!({"revision":1,"edits":[
            {"op":"place_component","id":"C1","at":[10,10],"rotation":0,"side":side}
        ]})
    };
    let error = engine.call("apply", place("top")).unwrap_err();
    assert!(error.to_string().contains("keepout"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), before);
    engine.call("apply", place("bottom")).unwrap();
    etchline::project::with_project(&path, false, |project| {
        let board = project.board(2)?;
        assert_eq!(board.components["C1"].side, Side::Bottom);
        assert!(geometry::check(board).is_empty());
        Ok(())
    })
    .unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn previews_hide_keepouts_outside_the_selected_copper_layer() {
    let dir = temporary("scoped-preview");
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"set_copper_layers","inner":["signal","plane"]},
        {"op":"keepout","id":"signal-ban","min":[5,5],"max":[15,15],"layers":["signal"],"restrictions":{"components":false}}
    ]})).unwrap();
    for (layer, expected) in [("signal", true), ("plane", false)] {
        let svg = engine
            .call("export", json!({"format":"svg","inner_layer":layer}))
            .unwrap();
        let svg = fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
        assert_eq!(svg.contains(r#"data-item="keepout/signal-ban""#), expected);

        let png = engine
            .call("export", json!({"format":"preview","inner_layer":layer}))
            .unwrap();
        let bytes = fs::read(png["png"].as_str().unwrap()).unwrap();
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
        let frame = decoder.next_frame(&mut pixels).unwrap();
        assert_eq!(
            pixels[..frame.buffer_size()]
                .as_chunks::<3>()
                .0
                .contains(&[149, 100, 101]),
            expected
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn named_layers_raise_the_project_format_only_for_affected_history() {
    let dir = temporary("layer-format");
    let path = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(path.clone(), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"keepout","id":"class-only","min":[1,1],"max":[2,2],"restrictions":{"pads":false}}
    ]})).unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"keepout","id":"scoped","min":[4,4],"max":[6,6],"layers":["top"]}
            ]}),
        )
        .unwrap();
    let report = engine.call("tx", json!({"action":"format"})).unwrap();
    assert_eq!(report["minimum_format"], 13);
    assert_eq!(
        report["features"],
        json!([
            {"format":8,"feature":"scoped_keepouts","first_revision":1},
            {"format":13,"feature":"layer_scoped_keepouts","first_revision":2}
        ])
    );
    etchline::project::with_project(&path, false, |project| {
        for (revision, format) in [(0, 1), (1, 8), (2, 13)] {
            assert_eq!(
                serde_json::to_value(project.selected(revision)?).unwrap()["format"],
                format
            );
        }
        Ok(())
    })
    .unwrap();

    let mut json: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    json["format"] = json!(12);
    fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    let error = etchline::project::with_project(&path, false, |_| Ok(())).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("named keepout layer sets require Etchline project format 13")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scoped_keepout_replacements_are_atomic_via_cli_and_mcp() {
    let dir = temporary("layer-edit");
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    fs::create_dir(&artifacts).unwrap();
    let engine = etchline::engine::Engine::new(project.clone(), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"set_copper_layers","inner":["signal"]},
                {"op":"keepout","id":"wall","min":[1,1],"max":[4,4],"layers":["top"]}
            ]}),
        )
        .unwrap();
    let before = fs::read(&project).unwrap();
    let update = json!({"op":"keepout","id":"wall","min":[1,1],"max":[4,4],"layers":["bottom","signal"],"replace":true});
    let invalid =
        json!({"op":"keepout","id":"invalid","min":[6,6],"max":[8,8],"layers":["unknown"]});
    let batch = json!([update, invalid]);
    let edit_file = dir.join("batch.json");
    fs::write(&edit_file, serde_json::to_vec(&batch).unwrap()).unwrap();
    let cli = || {
        Command::new(BIN)
            .arg("apply")
            .arg(&project)
            .arg("1")
            .arg(&edit_file)
            .output()
            .unwrap()
    };
    let rejected = cli();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("unknown keepout copper layer unknown")
    );
    assert_eq!(fs::read(&project).unwrap(), before);

    let mut session = mcp::Session::spawn(BIN, &project, &artifacts, None);
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":batch}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&project).unwrap(), before);
    session.close();

    fs::write(&edit_file, serde_json::to_vec(&json!([update])).unwrap()).unwrap();
    let updated = cli();
    assert!(
        updated.status.success(),
        "{}",
        String::from_utf8_lossy(&updated.stderr)
    );
    etchline::project::with_project(&project, false, |project| {
        let keepout = &project.board(2)?.keepouts["wall"];
        assert!(keepout.includes_layer("bottom"));
        assert!(keepout.includes_layer("signal"));
        assert!(!keepout.includes_layer("top"));
        Ok(())
    })
    .unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn suppressed_pad_lands_clear_the_keepout_without_erasing_barrel_checks() {
    let sample = board(
        r#"[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"set_copper_layers","inner":["signal","plane"]},
            {"op":"place","id":"J1","part":"POWER-2","library_revision":1,"at":[10,10],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["J1.POS"]},
            {"op":"set_pad_stack","pad":"J1.POS","overrides":[{"layer":"signal","land":{"mode":"suppress"}}]},
            {"op":"keepout","id":"signal-ban","min":[9,9],"max":[11,11],"layers":["signal"],"restrictions":{"components":false}},
            {"op":"via","id":"blind","net":"N","at":[10.35,10],"diameter":0.6,"drill":0.3,
             "span":{"from":"top","to":"signal"}}
        ]"#,
    );
    let issues = geometry::check(&sample);
    let blocks = |item| {
        issues
            .iter()
            .any(|issue| issue.code == "keepout" && issue.items == [item, "signal-ban"])
    };
    assert!(!blocks("J1.POS"), "{issues:?}");
    assert!(blocks("via/blind"), "{issues:?}");
    assert!(
        issues.iter().any(|issue| {
            issue.code == "drill_clearance"
                && issue.items.iter().any(|item| item == "via/blind")
                && issue.items.iter().any(|item| item == "J1.POS")
        }),
        "{issues:?}"
    );
}
