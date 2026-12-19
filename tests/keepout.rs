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
fn keepout_edit_enforces_supported_restriction_classes_only() {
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
        let result = serde_json::from_value::<Edit>(input).unwrap();
        let mut empty = Board::default();
        let error = edit(&mut empty, result, parts::get)
            .unwrap_err()
            .to_string();
        assert!(error.contains("pour and component keepout restrictions are not supported yet"));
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

    let (unsupported, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[{
            "op":"keepout","id":"unsupported","min":[1,1],"max":[2,2],
            "restrictions":{"pours":false}
        }]}}),
    );
    assert_eq!(unsupported["isError"], true);
    assert!(
        unsupported
            .to_string()
            .contains("pour and component keepout restrictions are not supported yet")
    );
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
        br#"[{"op":"keepout","id":"bad","min":[1,1],"max":[2,2],"restrictions":{"components":false}}]"#,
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
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("pour and component keepout restrictions are not supported yet")
    );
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
