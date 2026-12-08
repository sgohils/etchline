use etchline::{
    geometry,
    model::{Board, Edit, Side, edit},
    parts, router,
};

fn board(fixture: &str) -> Board {
    let mut board = Board::default();
    for change in serde_json::from_str::<Vec<Edit>>(fixture).unwrap() {
        edit(&mut board, change, parts::get).unwrap();
    }
    board
}

#[test]
fn both_fixtures_route_cleanly_and_repeat_exactly() {
    for fixture in [
        include_str!("../fixtures/led.json"),
        include_str!("../fixtures/usb-uart.json"),
    ] {
        let mut a = board(fixture);
        let mut b = a.clone();
        assert_eq!(router::route(&mut a, "route").unwrap(), vec![]);
        for side in [Side::Top, Side::Bottom] {
            assert!(a.tracks.values().any(|track| track.side == side));
        }
        let issues = geometry::check(&a);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(router::route(&mut b, "route").unwrap(), vec![]);
        assert_eq!(a, b);
        assert!(router::route(&mut b, "route").unwrap().is_empty());
        assert_eq!(a, b);
    }
}

const TEST_BOARD: &str = r#"[
  {"op":"outline","min":[0,0],"max":[24,16]},
  {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[4,7],"rotation":0,"side":"top"},
  {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[20,7],"rotation":0,"side":"top"},
  {"op":"connect","net":"SDA","pads":["R1.2","R2.1"]},
  {"op":"connect","net":"WALL","pads":["R1.1"]}
]"#;

fn change(board: &mut Board, edit_json: &str) {
    edit(board, serde_json::from_str(edit_json).unwrap(), parts::get).unwrap();
}

#[test]
fn polygonal_profile_routes_and_pours_around_cutouts() {
    let mut board = board(
        r#"[
      {"op":"board_profile","outer":[[0,0],[38,0],[38,17],[29,17],[29,27],[0,27],[0,0]],
        "cutouts":[[[12,7],[17,7],[17,14],[12,14],[12,7]],[[21,18],[25,18],[25,22],[21,22],[21,18]]]},
      {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,10],"rotation":0,"side":"top"},
      {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[22,10],"rotation":0,"side":"top"},
      {"op":"connect","net":"GND","pads":["R1.2","R2.1"]}
    ]"#,
    );
    assert!(router::route(&mut board, "route").unwrap().is_empty());
    assert!(board.tracks.values().any(|track| {
        [track.a, track.b]
            .iter()
            .any(|p| p[1] < 7000 || p[1] > 14000)
    }));
    change(
        &mut board,
        r#"{"op":"copper_pour","net":"GND","layer":"top","min":[0,0],"max":[38,27],"connection":"solid"}"#,
    );
    let fill = etchline::pour::fill(&board).unwrap();
    assert_eq!(fill.failure, None);
    assert!(
        fill.regions
            .iter()
            .any(|region| region.contours_um.len() >= 3)
    );
    assert!(geometry::check(&board).is_empty());
    change(
        &mut board,
        r#"{"op":"track","id":"invalid","net":"GND","side":"top","from":[5,10],"to":[22,10],"width":0.2}"#,
    );
    assert!(
        geometry::check(&board)
            .iter()
            .any(|issue| issue.code == "board_edge" && issue.items == ["track/invalid"])
    );
}

#[test]
fn design_rules_distinguish_square_and_rounded_pad_corners() {
    let board = board(
        r#"[
      {"op":"outline","min":[0,0],"max":[20,15]},
      {"op":"footprint","id":"CORNERS","revision":1,"description":"Clearance fixture","source":"Etchline",
        "pads":{"A":{"at":[0,0],"shape":{"size":[2,2]}},
                "B":{"at":[5,0],"shape":{"size":[2,2],"corner_radius":0.75}},
                "C":{"at":[10,0],"diameter":1}}},
      {"op":"place","id":"X","part":"CORNERS","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
      {"op":"connect","net":"TEST","pads":["X.C"]},
      {"op":"track","id":"square","net":"TEST","side":"top","from":[5.97,5.97],"to":[6.1,6.1],"width":0.2},
      {"op":"track","id":"round","net":"TEST","side":"top","from":[10.97,5.97],"to":[11.1,6.1],"width":0.2}
    ]"#,
    );
    let issues = geometry::check(&board);
    assert!(
        issues
            .iter()
            .any(|issue| issue.code == "short" && issue.items.contains(&"track/square".into()))
    );
    assert!(
        issues
            .iter()
            .all(|issue| !issue.items.contains(&"track/round".into())),
        "{issues:?}"
    );
}

#[test]
fn reports_a_blocked_net_without_removing_copper() {
    let mut board = board(TEST_BOARD);
    change(
        &mut board,
        r#"{"op":"keepout","id":"wall","min":[10,0],"max":[11,16]}"#,
    );
    let before = board.clone();
    let unresolved = router::route(&mut board, "route SDA").unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].net, "SDA");
    assert_eq!(unresolved[0].reason, "keepout");
    assert_eq!(unresolved[0].connections[0].groups, [["R1.2"], ["R2.1"]]);
    assert_eq!(
        unresolved[0].connections[0].nearby_objects,
        ["keepout/wall"]
    );
    assert_eq!(board, before);
}

#[test]
fn routes_around_a_non_plated_hole() {
    let mut board = board(TEST_BOARD);
    change(
        &mut board,
        r#"{"op":"hole","id":"mount","at":[12,7],"diameter":2}"#,
    );
    let mut colliding = board.clone();
    change(
        &mut colliding,
        r#"{"op":"track","id":"collision","net":"SDA","side":"bottom","from":[10,7],"to":[14,7],"width":0.2}"#,
    );
    assert!(
        geometry::check(&colliding)
            .iter()
            .any(|issue| issue.code == "hole_copper_clearance")
    );
    assert!(router::route(&mut board, "route SDA").unwrap().is_empty());
    assert!(geometry::check(&board).is_empty());
}

#[test]
fn crosses_a_top_layer_barrier_without_moving_existing_copper() {
    let mut board = board(TEST_BOARD);
    change(
        &mut board,
        r#"{"op":"track","id":"fixed","net":"WALL","side":"top","from":[11,0.35],"to":[11,15.65],"width":0.2}"#,
    );
    let fixed = board.tracks["fixed"].clone();
    let unresolved = router::route(&mut board, "route SDA").unwrap();
    assert!(unresolved.is_empty(), "{unresolved:?}");
    assert_eq!(board.tracks["fixed"], fixed);
    assert_eq!(board.vias.len(), 2);
    assert!(
        board
            .tracks
            .values()
            .any(|t| t.net == "SDA" && t.side == Side::Bottom)
    );
    assert!(geometry::check(&board).is_empty());
}

#[test]
fn honors_waypoints_and_reports_manual_rule_violations() {
    let mut board = board(TEST_BOARD);
    assert!(
        router::route(&mut board, "route SDA through 18,9")
            .unwrap()
            .is_empty()
    );
    assert!(
        board
            .tracks
            .values()
            .any(|t| geometry::point_distance([18000, 9000], t.a, t.b) < 1e-7)
    );
    change(
        &mut board,
        r#"{"op":"track","id":"thin","net":"WALL","side":"top","from":[3.05,7],"to":[10,7],"width":0.1}"#,
    );
    change(
        &mut board,
        r#"{"op":"via","id":"small","net":"SDA","at":[3.05,7],"diameter":0.4,"drill":0.2}"#,
    );
    change(
        &mut board,
        r#"{"op":"track","id":"near","net":"WALL","side":"top","from":[4.7,7.72],"to":[4.7,8],"width":0.2}"#,
    );
    let issues = geometry::check(&board);
    for code in ["short", "trace_width", "drill_rule", "clearance"] {
        assert!(issues.iter().any(|issue| issue.code == code), "{issues:?}");
    }
}
