use etchline::{
    geometry,
    model::{Board, Edit, Side, TrackLayer, edit},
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
            assert!(
                a.tracks
                    .values()
                    .any(|track| track.layer.face() == Some(side))
            );
        }
        let issues = geometry::check(&a);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(router::route(&mut b, "route").unwrap(), vec![]);
        assert_eq!(a, b);
        assert!(router::route(&mut b, "route").unwrap().is_empty());
        assert_eq!(a, b);
    }
}

#[test]
fn route_search_uses_regional_minimum_trace_width() {
    let mut fixture: serde_json::Value = serde_json::from_str(CONCAVE_ROUTE).unwrap();
    fixture.as_array_mut().unwrap().push(serde_json::json!({
        "op":"rule_region","id":"wide-signal",
        "polygon":[[7,3],[13,3],[13,7],[7,7]],
        "net":"SIGNAL","minimum_trace_width_mm":1.0
    }));
    let mut board = board(&fixture.to_string());
    assert!(
        router::route(&mut board, "route SIGNAL")
            .unwrap()
            .is_empty()
    );
    assert!(
        board
            .tracks
            .values()
            .filter(|track| track.net == "SIGNAL")
            .all(|track| track.width >= 1000)
    );
}

#[test]
fn net_class_trace_profile_selects_only_its_layer_and_assigned_nets() {
    let mut fixture: serde_json::Value = serde_json::from_str(CONCAVE_ROUTE).unwrap();
    fixture.as_array_mut().unwrap().extend([
        serde_json::json!({"op":"set_copper_layers","inner":["L2"]}),
        serde_json::json!({"op":"net_class","name":"profiled","revision":1,
            "trace_width":0.2,"clearance":0.25,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":3,"layer":"top","trace_width_mm":0.45,"permissible_layers":["top","bottom"]}}),
        serde_json::json!({"op":"assign_net_class","net":"SIGNAL","class":"profiled"}),
        serde_json::json!({"op":"place","id":"P4","part":"ROUND","library_revision":1,"at":[16,9],"rotation":0,"side":"top"}),
        serde_json::json!({"op":"connect","net":"OTHER","pads":["P3.1","P4.1"]}),
    ]);
    let mut board = board(&fixture.to_string());
    assert!(
        router::route(&mut board, "route SIGNAL")
            .unwrap()
            .is_empty()
    );
    let signal: Vec<_> = board
        .tracks
        .values()
        .filter(|track| track.net == "SIGNAL")
        .collect();
    let other: Vec<_> = board
        .tracks
        .values()
        .filter(|track| track.net == "OTHER")
        .collect();
    assert!(!signal.is_empty());
    assert!(
        signal.iter().all(|track| {
            if track.layer.face() == Some(Side::Top) {
                track.width == 450
            } else {
                track.width == 200
            }
        }),
        "{signal:?}"
    );
    assert!(!other.is_empty());
    assert!(other.iter().all(|track| track.width == 200), "{other:?}");
    let resolved = board.net_rules("SIGNAL").trace_profile.unwrap();
    assert_eq!(resolved.revision, 3);
    assert_eq!(resolved.trace_width_um, 450);
    assert_eq!(resolved.permissible_layers.count_ones(), 2);
    let rejected = edit(
        &mut board,
        serde_json::from_value(serde_json::json!({
            "op":"inner_track","id":"forbidden-layer","net":"SIGNAL","layer":"L2",
            "from":[10,2],"to":[11,2],"width":0.2
        }))
        .unwrap(),
        parts::get,
    )
    .unwrap_err();
    assert!(
        rejected
            .to_string()
            .contains("trace_profile_layer_forbidden"),
        "{rejected}"
    );
}

#[test]
fn old_trace_profile_layer_lists_load_into_the_permissible_layer_mask() {
    let profile: etchline::rules::TraceProfile = serde_json::from_value(serde_json::json!({
        "revision":3,"layer":"top","trace_width_um":450,"permissible_layers":["top","bottom"]
    }))
    .unwrap();
    assert_eq!(profile.permissible_layers.count_ones(), 2);
    let serialized = serde_json::to_value(profile).unwrap();
    assert_eq!(
        serialized["permissible_layers"],
        serde_json::json!(["top", "bottom"])
    );
}

const CONCAVE_ROUTE: &str = r#"[
      {"op":"outline","min":[0,0],"max":[20,12]},
      {"op":"footprint","id":"POLY","revision":1,"description":"Concave polygon land","source":"test",
        "pads":{"1":{"at":[0,0],"shape":{"polygon":[[-2,-2],[2,-2],[2,-1],[-1,-1],[-1,2],[-2,2]]}}}},
      {"op":"footprint","id":"ROUND","revision":1,"description":"Round land","source":"test",
        "pads":{"1":{"at":[0,0],"diameter":1}}},
      {"op":"place","id":"P1","part":"POLY","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
      {"op":"place","id":"P2","part":"ROUND","library_revision":1,"at":[16,5],"rotation":0,"side":"top"},
      {"op":"place","id":"P3","part":"ROUND","library_revision":1,"at":[8,9],"rotation":0,"side":"top"},
      {"op":"connect","net":"SIGNAL","pads":["P1.1","P2.1"]},
      {"op":"connect","net":"OTHER","pads":["P3.1"]},
      {"op":"track","id":"notch","net":"OTHER","side":"top","from":[5.8,6.8],"to":[6.2,6.8],"width":0.2}
    ]"#;

#[test]
fn polygon_pad_routes_and_clearance_uses_its_concave_contour() {
    let mut board = board(CONCAVE_ROUTE);

    let issues = geometry::check(&board);
    assert!(
        issues.iter().all(|issue| issue.code != "short"),
        "a foreign track inside the polygon notch must remain clear: {issues:?}"
    );
    assert!(
        router::route(&mut board, "route SIGNAL")
            .unwrap()
            .is_empty()
    );
    assert!(geometry::check(&board).is_empty());
    assert!(board.tracks.values().any(|track| track.net == "SIGNAL"));

    change(
        &mut board,
        r#"{"op":"copper_pour","id":"signal-plane","net":"SIGNAL","layer":"top",
          "polygon":[[1,1],[19,1],[19,11],[1,11]],"connection":"solid"}"#,
    );
    let fill = etchline::pour::fill(&board).unwrap();
    assert_eq!(fill.failure, None);
    assert_eq!(
        fill.connected_pads,
        ["P1.1".to_owned(), "P2.1".to_owned()].into()
    );
    assert!(geometry::check(&board).is_empty());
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
            .any(|t| t.net == "SDA" && t.layer.face() == Some(Side::Bottom))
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

const CROSSING: &str = r#"[
  {"op":"outline","min":[0,0],"max":[20,10]},
  {"op":"footprint","id":"TH","revision":1,"description":"Through land","source":"test",
    "pads":{"1":{"at":[0,0],"diameter":1,"drill":0.5}}},
  {"op":"footprint","id":"SM","revision":1,"description":"Surface land","source":"test",
    "pads":{"1":{"at":[0,0],"diameter":1}}},
  {"op":"place","id":"A1","part":"TH","library_revision":1,"at":[10,0.8],"rotation":0,"side":"top"},
  {"op":"place","id":"A2","part":"TH","library_revision":1,"at":[10,9.2],"rotation":0,"side":"top"},
  {"op":"place","id":"B1","part":"SM","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
  {"op":"place","id":"B2","part":"SM","library_revision":1,"at":[17,5],"rotation":0,"side":"top"},
  {"op":"connect","net":"A","pads":["A1.1","A2.1"]},
  {"op":"connect","net":"B","pads":["B1.1","B2.1"]},
  {"op":"net_class","name":"wide-via","revision":1,"trace_width":0.2,"clearance":0.15,
    "via_land":10,"via_drill":0.3},
  {"op":"assign_net_class","net":"B","class":"wide-via"},
  {"op":"place","id":"F1","part":"TH","library_revision":1,"at":[2,2],"rotation":0,"side":"bottom"},
  {"op":"connect","net":"FIXED","pads":["F1.1"]},
  {"op":"track","id":"fixed","net":"FIXED","side":"bottom","from":[2,2],"to":[4,2],"width":0.2},
  {"op":"via","id":"fixed","net":"FIXED","at":[4,2],"diameter":0.6,"drill":0.3},
  {"op":"lock_copper","objects":["track/fixed","via/fixed"]}
]"#;

#[test]
fn ripup_connects_a_crossing_and_keeps_completed_and_locked_copper() {
    let mut original = board(CROSSING);
    assert!(router::route(&mut original, "route A").unwrap().is_empty());
    assert!(
        original
            .tracks
            .values()
            .any(|track| track.net == "A" && track.layer.face() == Some(Side::Top))
    );
    let mut trial = original.clone();
    assert_eq!(
        router::route(&mut trial, "route B --no-retry")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(trial, original);
    assert!(router::route(&mut trial, "route B").unwrap().is_empty());
    assert!(
        trial
            .tracks
            .values()
            .any(|track| track.net == "A" && track.layer.face() == Some(Side::Bottom))
    );
    assert_eq!(trial.tracks["fixed"], original.tracks["fixed"]);
    assert_eq!(trial.vias["fixed"], original.vias["fixed"]);
    assert!(geometry::check(&trial).is_empty());
    let mut repeat = original;
    assert!(router::route(&mut repeat, "route B").unwrap().is_empty());
    assert_eq!(repeat, trial);
}

#[test]
fn accepted_route_obstacles_are_used_by_the_next_net() {
    let mut board = board(CROSSING);

    assert!(router::route(&mut board, "route").unwrap().is_empty());

    let routed_a: Vec<_> = board
        .tracks
        .values()
        .filter(|track| track.net == "A")
        .collect();
    let routed_b: Vec<_> = board
        .tracks
        .values()
        .filter(|track| track.net == "B")
        .collect();
    assert!(!routed_a.is_empty());
    assert!(!routed_b.is_empty());
    assert!(
        routed_a
            .iter()
            .any(|track| { track.layer == (TrackLayer::Outer { side: Side::Bottom }) })
    );
    assert!(
        routed_b
            .iter()
            .all(|track| { track.layer == (TrackLayer::Outer { side: Side::Top }) })
    );
    assert!(geometry::check(&board).is_empty());
}

#[test]
fn congested_reroute_reports_and_retains_locked_copper() {
    let mut board = board(CROSSING);
    change(
        &mut board,
        r#"{"op":"track","id":"over-pad","net":"FIXED","side":"top","from":[2,5],"to":[4,5],"width":0.2}"#,
    );
    change(
        &mut board,
        r#"{"op":"lock_copper","objects":["track/over-pad"]}"#,
    );
    let before = board.clone();

    let unresolved = router::route(&mut board, "reroute B --no-retry").unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].reason, "locked_copper");
    assert!(
        unresolved[0].connections[0]
            .nearby_objects
            .iter()
            .any(|id| id == "track/over-pad")
    );
    assert_eq!(board, before);
}

#[test]
fn diagnostics_separate_blocked_pad_access_from_mid_corridor_congestion() {
    let mut access_blocked = board(CROSSING);
    change(
        &mut access_blocked,
        r#"{"op":"track","id":"over-pad","net":"FIXED","side":"top","from":[2,5],"to":[4,5],"width":0.2}"#,
    );
    change(
        &mut access_blocked,
        r#"{"op":"lock_copper","objects":["track/over-pad"]}"#,
    );
    let access = router::route(&mut access_blocked, "route B").unwrap();
    assert_eq!(access[0].connections[0].reason, "locked_copper");
    assert!(
        access[0].connections[0]
            .nearby_objects
            .contains(&"track/over-pad".into())
    );

    let mut corridor_blocked = board(TEST_BOARD);
    change(
        &mut corridor_blocked,
        r#"{"op":"keepout","id":"wall","min":[10,0],"max":[11,16]}"#,
    );
    let corridor = router::route(&mut corridor_blocked, "route SDA").unwrap();
    assert_eq!(corridor[0].connections[0].reason, "keepout");
    assert_eq!(corridor[0].connections[0].nearby_objects, ["keepout/wall"]);
}

#[test]
fn cleanup_window_bounds_new_routes_and_preserves_external_copper() {
    let mut board = board(TEST_BOARD);
    change(
        &mut board,
        r#"{"op":"track","id":"outside","net":"WALL","side":"top","from":[10,12],"to":[12,12],"width":0.2}"#,
    );
    let outside = board.tracks["outside"].clone();

    assert!(
        router::route(&mut board, "route SDA --cleanup-window 3 6 21 8")
            .unwrap()
            .is_empty()
    );

    assert_eq!(board.tracks["outside"], outside);
    assert!(
        board
            .tracks
            .values()
            .filter(|track| track.net == "SDA")
            .all(|track| {
                [track.a, track.b].iter().all(|point| {
                    (3000..=21000).contains(&point[0]) && (6000..=8000).contains(&point[1])
                })
            })
    );
}

#[test]
fn manual_copper_requires_opt_in_even_with_an_automatic_style_id() {
    let mut original = board(CROSSING);
    change(
        &mut original,
        r#"{"op":"track","id":"auto-1","net":"A","side":"top","from":[10,0.8],"to":[10,9.2],"width":0.2}"#,
    );
    let mut candidate = original.clone();
    assert_eq!(router::route(&mut candidate, "route B").unwrap().len(), 1);
    assert_eq!(candidate, original);
    assert!(
        router::route(&mut candidate, "route B --allow-manual")
            .unwrap()
            .is_empty()
    );
    assert!(geometry::check(&candidate).is_empty());
}

#[test]
fn failed_ripup_rolls_back_and_a_low_search_limit_is_reported() {
    let mut original = board(CROSSING);
    assert!(router::route(&mut original, "route A").unwrap().is_empty());
    change(
        &mut original,
        r#"{"op":"move_component","id":"B1","at":[0.8,5],"rotation":0,"side":"top"}"#,
    );
    change(
        &mut original,
        r#"{"op":"move_component","id":"B2","at":[19.2,5],"rotation":0,"side":"top"}"#,
    );
    change(
        &mut original,
        r#"{"op":"track","id":"bottom-wall","net":"FIXED","side":"bottom","from":[0.35,5],"to":[19.65,5],"width":0.2}"#,
    );
    change(
        &mut original,
        r#"{"op":"lock_copper","objects":["track/bottom-wall"]}"#,
    );
    let before = original.clone();
    assert_eq!(router::route(&mut original, "route B").unwrap().len(), 1);
    assert_eq!(original, before);

    let mut limited = board(CROSSING);
    assert!(router::route(&mut limited, "route A").unwrap().is_empty());
    let before = limited.clone();
    assert_eq!(
        router::route(&mut limited, "route B --search-nodes 1 --no-retry").unwrap()[0].reason,
        "search_limit"
    );
    assert_eq!(limited, before);
}

#[test]
fn identifies_locked_copper_at_a_blocked_pad() {
    let mut board = board(CROSSING);
    change(
        &mut board,
        r#"{"op":"track","id":"over-pad","net":"FIXED","side":"top","from":[2,5],"to":[4,5],"width":0.2}"#,
    );
    change(
        &mut board,
        r#"{"op":"lock_copper","objects":["track/over-pad"]}"#,
    );
    let failed = router::route(&mut board, "route B").unwrap();
    let link = &failed[0].connections[0];
    assert_eq!(link.reason, "locked_copper");
    assert!(link.nearby_objects.iter().any(|id| id == "track/over-pad"));
}

#[test]
fn initial_routing_uses_connected_solid_pour_as_existing_net_copper() {
    let mut board = board(TEST_BOARD);
    change(
        &mut board,
        r#"{"op":"copper_pour","net":"SDA","layer":"top","min":[0,0],"max":[24,16],"connection":"solid"}"#,
    );
    let fill = etchline::pour::fill(&board).unwrap();
    assert_eq!(fill.failure, None);
    assert!(fill.connected_pads.contains("R1.2"));
    assert!(fill.connected_pads.contains("R2.1"));
    assert!(router::route(&mut board, "route SDA").unwrap().is_empty());
    assert!(board.tracks.is_empty());
}

#[test]
fn route_tie_breaking_is_stable_when_net_and_obstacle_inputs_are_permuted() {
    use serde_json::json;

    let setup = json!([
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"footprint","id":"TEST","revision":1,"description":"Routing terminal","source":"test",
         "pads":{"1":{"at":[0,0],"diameter":0.8}}},
        {"op":"place","id":"A","part":"TEST","library_revision":1,"at":[4,8],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"TEST","library_revision":1,"at":[20,8],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"TEST","library_revision":1,"at":[4,2],"rotation":0,"side":"top"},
        {"op":"place","id":"D","part":"TEST","library_revision":1,"at":[20,2],"rotation":0,"side":"top"}
    ]);
    let mut extra = [
        json!({"op":"connect","net":"SIGNAL","pads":["A.1","B.1"]}),
        json!({"op":"connect","net":"ALT","pads":["C.1","D.1"]}),
        json!({"op":"keepout","id":"left","min":[9,6],"max":[11,10]}),
        json!({"op":"keepout","id":"right","min":[13,6],"max":[15,10]}),
    ];
    let mut baseline = None;
    let mut baseline_copper = None;
    for _ in 0..extra.len() {
        let mut edits = setup.as_array().unwrap().clone();
        edits.extend(extra.iter().cloned());
        let mut sample = board(&serde_json::to_string(&edits).unwrap());
        assert!(router::route(&mut sample, "route").unwrap().is_empty());
        assert!(geometry::check(&sample).is_empty());
        assert!(
            sample
                .tracks
                .values()
                .filter(|track| track.net == "SIGNAL")
                .any(
                    |track| track.a[1].min(track.b[1]) < 6000 || track.a[1].max(track.b[1]) > 10000
                )
        );
        let saved_copper = serde_json::to_vec(&(&sample.tracks, &sample.vias)).unwrap();
        if let Some(expected) = &baseline_copper {
            assert_eq!(&saved_copper, expected, "serialized saved copper changed");
        } else {
            baseline_copper = Some(saved_copper);
        }
        if let Some(expected) = &baseline {
            assert_eq!(&sample, expected);
        } else {
            baseline = Some(sample);
        }
        extra.rotate_left(1);
    }
}

#[test]
fn route_trace_names_the_chosen_concave_pad_access() {
    use serde_json::{Value, json};

    let directory =
        std::env::temp_dir().join(format!("etchline-terminal-trace-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let engine =
        etchline::engine::Engine::new(directory.join("board.etch"), Some(directory.join("out")));
    let edits: Value = serde_json::from_str(CONCAVE_ROUTE).unwrap();
    let reply = engine
        .call(
            "apply",
            json!({"revision":0,"edits":edits,"route":"route SIGNAL --search-stats"}),
        )
        .unwrap();
    assert_eq!(reply["unresolved"], json!([]));
    assert_eq!(reply["search_stats"]["revision"], 1);
    let index_reuse = &reply["search_stats"]["geometry_index_reuse"];
    assert!(index_reuse["index_updates"].as_u64().unwrap() > 0);
    assert!(index_reuse["records_rebuilt"].as_u64().unwrap() > 0);
    assert_eq!(index_reuse.as_object().unwrap().len(), 3);
    assert!(
        !index_reuse
            .to_string()
            .contains(directory.to_str().unwrap())
    );
    let terminals = reply["search_stats"]["by_net"]["SIGNAL"]["paths"][0]["terminals"]
        .as_array()
        .unwrap();
    let access = terminals
        .iter()
        .find(|entry| entry["object"] == "P1.1")
        .unwrap();
    assert_eq!(access["layer"], "top");
    let at: [i32; 2] = serde_json::from_value(access["at_um"].clone()).unwrap();
    let polygon_accesses = [
        [4000, 5000],
        [4000, 3000],
        [6000, 3500],
        [5000, 4000],
        [4000, 5500],
        [3000, 7000],
        [2000, 5000],
    ];
    assert!(polygon_accesses.contains(&at), "{access}");
    assert!(terminals.iter().any(|entry| entry["object"] == "P2.1"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn dry_run_exposes_effective_region_and_discarded_pressure_estimate() {
    use serde_json::{Value, json};

    let dir = std::env::temp_dir().join(format!("etchline-route-choice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    let mut edits: Value = serde_json::from_str(CONCAVE_ROUTE).unwrap();
    edits.as_array_mut().unwrap().push(json!({
        "op":"rule_region","id":"signal-window",
        "polygon":[[3,4],[5,4],[5,6],[3,6]],"layers":["top"],
        "net":"SIGNAL","clearance_mm":0.75
    }));
    let reply = engine
        .call(
            "apply",
            json!({
                "revision":0,"edits":edits,
                "route":"route SIGNAL --search-stats","dry_run":true
            }),
        )
        .unwrap();
    let choice = &reply["search_stats"]["corridor_choices"][0];
    assert_eq!(choice["net"], "SIGNAL");
    assert_eq!(choice["order"], 0);
    assert_eq!(choice["effective_region"], "signal-window");
    assert!(choice["discarded_pressure_estimate_um"].as_i64().is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inspect_route_neighbors_distinguishes_layer_crossings_and_via_junctions() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-neighbors-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"set_copper_layers","inner":["signal"]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,3],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"connect","net":"OTHER","pads":["A.GND"]},
        {"op":"track","id":"main","net":"N","side":"top","from":[2,10],"to":[18,10],"width":0.25},
        {"op":"track","id":"branch","net":"N","side":"top","from":[6,10],"to":[6,14],"width":0.25},
        {"op":"inner_track","id":"inner-cross","net":"N","layer":"signal","from":[6,7],"to":[6,13],"width":0.25},
        {"op":"track","id":"foreign","net":"OTHER","side":"top","from":[14,7],"to":[14,13],"width":0.25}
    ]})).unwrap();
    let inspect = |at| {
        engine
            .call(
                "inspect",
                json!({
                    "view":"route_neighbors","track_point":{"track":"main","at":at}
                }),
            )
            .unwrap()
    };
    let neighbors = inspect([6, 10]);
    assert_eq!(neighbors["neighbors"][0]["track"], "branch");
    assert_eq!(neighbors["neighbors"][0]["relationship"], "junction");
    assert_eq!(neighbors["neighbors"][1]["track"], "inner-cross");
    assert_eq!(neighbors["neighbors"][1]["relationship"], "crossing");
    assert_eq!(
        inspect([14, 10])["neighbors"][0]["relationship"],
        "foreign_copper"
    );
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"via","id":"bridge","net":"N","at":[6,10],"diameter":0.6,"drill":0.3,
                 "span":{"from":"top","to":"signal"}}
            ]}),
        )
        .unwrap();
    let joined = inspect([6, 10]);
    assert_eq!(joined["neighbors"][1]["relationship"], "junction");
    assert_eq!(joined["neighbors"][1]["via"], "bridge");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn track_pick_clamps_endpoints_and_preserves_the_lattice_split_point() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-route-pick-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"diag","net":"N","side":"top","from":[2,2],"to":[10,6],"width":0.25}
    ]})).unwrap();
    let pick = |at| {
        engine
            .call(
                "inspect",
                json!({
                    "view":"route_pick","track_point":{"track":"diag","at":at}
                }),
            )
            .unwrap()
    };
    assert_eq!(pick([0.0, 1.0])["split_at_um"], json!([2000, 2000]));
    assert_eq!(pick([12.0, 8.0])["split_at_um"], json!([10000, 6000]));
    let inside = pick([4.901, 4.2]);
    assert_eq!(inside["split_at_um"], json!([5200, 3600]));
    assert!((inside["projected_um"][0].as_f64().unwrap() - 5200.8).abs() < 1e-7);
    assert!((inside["projected_um"][1].as_f64().unwrap() - 3600.4).abs() < 1e-7);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn arc_pick_uses_the_signed_sweep_and_rejects_the_complementary_circle() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-arc-pick-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = etchline::engine::Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"arc_track","id":"polar","net":"N","side":"top","from":[15,10],"mid":[13,14],"to":[10,15],"width":0.25},
        {"op":"arc_track","id":"reversed","net":"N","side":"bottom","from":[10,15],"mid":[13,14],"to":[15,10],"width":0.25}
    ]})).unwrap();
    let pick = |track, at| {
        engine.call(
            "inspect",
            json!({"view":"route_pick","track_point":{"track":track,"at":at}}),
        )
    };
    let forward = pick("polar", [16, 18]).unwrap();
    let reversed = pick("reversed", [16, 18]).unwrap();
    assert_eq!(forward["split_at_um"], json!([13000, 14000]));
    assert_eq!(reversed["split_at_um"], forward["split_at_um"]);
    assert!(
        (forward["fraction"].as_f64().unwrap() + reversed["fraction"].as_f64().unwrap() - 1.0)
            .abs()
            < 1e-9
    );
    assert_eq!(pick("polar", [15, 10]).unwrap()["fraction"], 0.0);
    assert_eq!(pick("polar", [10, 15]).unwrap()["fraction"], 1.0);
    assert!(
        pick("polar", [7, 6])
            .unwrap_err()
            .to_string()
            .contains("outside the track arc sweep")
    );
    assert!(
        pick("polar", [10, 10])
            .unwrap_err()
            .to_string()
            .contains("undefined at the center")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn split_straight_track_preserves_net_width_layer_and_manual_ownership() {
    use serde_json::{Value, json};

    let dir = std::env::temp_dir().join(format!("etchline-split-track-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"main","net":"N","side":"top","from":[2,7],"to":[12,7],"width":0.25}
    ]})).unwrap();
    let before = std::fs::read(&project).unwrap();
    let split = json!({"op":"split_track","track":"main","new_id":"tail","at":[6.2,7.1],
        "first_width_mm":0.3,"second_width_mm":0.45});
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[split],"dry_run":true}),
        )
        .unwrap();
    assert_eq!(std::fs::read(&project).unwrap(), before);
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"split_track","track":"main","new_id":"main","at":[6,7]}
                ]})
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    engine
        .call("apply", json!({"revision":1,"edits":[split]}))
        .unwrap();

    let project_state: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let updated = project_state.board(2).unwrap();
    let main = &updated.tracks["main"];
    let tail = &updated.tracks["tail"];
    assert_eq!(main.a, [2000, 7000]);
    assert_eq!(main.b, [6200, 7000]);
    assert_eq!(tail.a, main.b);
    assert_eq!(tail.b, [12000, 7000]);
    for track in [main, tail] {
        assert_eq!(track.net, "N");
        assert_eq!(track.layer.face(), Some(Side::Top));
    }
    assert_eq!(main.width, 300);
    assert_eq!(tail.width, 450);
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let inspected = reopened.board(2).unwrap();
    assert_eq!(inspected.tracks["main"].b, [6200, 7000]);
    assert_eq!(inspected.tracks["main"].width, 300);
    assert_eq!(inspected.tracks["tail"].a, [6200, 7000]);
    assert_eq!(inspected.tracks["tail"].width, 450);
    assert!(updated.automatic_copper.is_empty());
    let undo = engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    assert_eq!(undo["revision"], 3);
    let saved: Value = serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    assert_eq!(
        saved["revisions"][3]["board"]["tracks"],
        saved["revisions"][1]["board"]["tracks"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bounded_router_occupancy_is_reported_per_layer_for_pads_vias_and_keepouts() {
    use serde_json::{Value, json};
    let dir =
        std::env::temp_dir().join(format!("etchline-router-occupancy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"set_copper_layers","inner":["signal"]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["P.POS"]},
        {"op":"via","id":"V","net":"N","at":[10,10],"diameter":0.6,"drill":0.3},
        {"op":"keepout","id":"k","min":[15,15],"max":[17,17]}
    ]})).unwrap();
    let response = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,
        "router_grid":{"origin_mm":[0,0],"tile_mm":20,"columns":1,"rows":1}}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let grid = &report["router_occupancy"];
    assert_eq!(grid["tile_um"], 20000);
    let objects = |layer: &str| {
        grid["occupied_cells"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["layer"] == layer)
            .unwrap()["cells"][0]["objects"]
            .as_array()
            .unwrap()
    };
    let top = objects("top");
    assert!(top.iter().any(|id| id == "P.POS"), "{top:?}");
    assert!(top.iter().any(|id| id == "via/V"), "{top:?}");
    assert!(top.iter().any(|id| id == "keepout/k"), "{top:?}");
    for layer in ["signal", "bottom"] {
        let objects = objects(layer);
        assert!(
            objects.iter().any(|id| id == "via/V"),
            "{layer}: {objects:?}"
        );
        assert!(
            objects.iter().any(|id| id == "keepout/k"),
            "{layer}: {objects:?}"
        );
    }
    assert!(
        engine
            .call(
                "inspect",
                json!({"view":"rules","revision":1,
        "router_grid":{"origin_mm":[0,0],"tile_mm":20,"columns":33,"rows":33}})
            )
            .is_err()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn corridor_pressure_ranks_fixed_obstacles_with_stable_ties() {
    use serde_json::{Value, json};
    let dir =
        std::env::temp_dir().join(format!("etchline-corridor-pressure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[8,6]},
                {"op":"keepout","id":"a","min":[0.2,0.2],"max":[1.2,1.2]},
                {"op":"keepout","id":"b","min":[2.2,0.2],"max":[3.2,1.2]},
                {"op":"keepout","id":"c","min":[0.2,2.2],"max":[1.2,3.2]},
                {"op":"keepout","id":"d","min":[2.2,4.2],"max":[3.2,5.2]}
            ]}),
        )
        .unwrap();
    let response = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,
        "router_grid":{"origin_mm":[0,0],"tile_mm":2,"columns":4,"rows":3}}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let overlay_path = report["router_pressure_overlay"]["path"].as_str().unwrap();
    let overlay_source = std::fs::read_to_string(overlay_path).unwrap();
    let overlay = roxmltree::Document::parse(&overlay_source).unwrap();
    let band = overlay
        .descendants()
        .find(|node| {
            node.has_tag_name("rect")
                && node.attribute("data-layer") == Some("top")
                && node.attribute("data-row") == Some("1")
        })
        .unwrap();
    assert_eq!(band.attribute("x"), Some("0"));
    assert_eq!(band.attribute("y"), Some("2"));
    assert_eq!(band.attribute("width"), Some("8"));
    assert_eq!(band.attribute("height"), Some("2"));
    let ranked = &report["router_occupancy"]["corridor_pressure"]["layers"][0]["ranked_rows"];
    assert_eq!(ranked[0]["row"], 1);
    assert_eq!(ranked[0]["pressure"], 1);
    assert_eq!(ranked[1]["row"], 2);
    assert_eq!(ranked[1]["pressure"], 1);
    assert_eq!(ranked[2]["row"], 0);
    assert_eq!(ranked[2]["pressure"], 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn equal_corridor_occupancy_exposes_route_and_placement_pressure_separately() {
    use serde_json::{Value, json};
    let inspect = |suffix: &str, add_trace: bool| {
        let dir = std::env::temp_dir().join(format!(
            "etchline-pressure-source-{suffix}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("board.etch");
        let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
        let mut edits = vec![
            json!({"op":"outline","min":[0,0],"max":[20,20]}),
            json!({"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"N","pads":["P.POS"]}),
        ];
        if add_trace {
            edits.push(json!({"op":"track","id":"route","net":"N","side":"top","from":[10,10],"to":[12,10],"width":0.3}));
        } else {
            edits.push(json!({"op":"keepout","id":"k","min":[10,10],"max":[12,12]}));
        }
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        let response = engine
            .call(
                "inspect",
                json!({"view":"rules","revision":1,
            "router_grid":{"origin_mm":[0,0],"tile_mm":20,"columns":1,"rows":1}}),
            )
            .unwrap();
        let report: Value =
            serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
                .unwrap();
        let top = report["router_occupancy"]["occupied_cells"]
            .as_array()
            .unwrap()
            .iter()
            .find(|layer| layer["layer"] == "top")
            .unwrap();
        let totals =
            json!({"totals":top["attribution_totals"],"objects":top["cells"][0]["objects"]});
        std::fs::remove_dir_all(dir).unwrap();
        totals
    };
    let route_heavy = inspect("route", true);
    let placement_heavy = inspect("placement", false);
    assert_eq!(route_heavy["totals"]["existing_copper"], 1, "{route_heavy}");
    assert_eq!(route_heavy["totals"]["placement_obstacles"], 2);
    assert_eq!(placement_heavy["totals"]["existing_copper"], 0);
    assert_eq!(placement_heavy["totals"]["placement_obstacles"], 3);
    assert_eq!(
        route_heavy["objects"].as_array().unwrap().len(),
        placement_heavy["objects"].as_array().unwrap().len()
    );
}

#[test]
fn split_circular_track_preserves_the_ordered_sweep_and_length() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-arc-split-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,10],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"arc_track","id":"main","net":"N","side":"top","from":[15,10],"mid":[13,14],"to":[10,15],"width":0.25}
    ]})).unwrap();
    let before = std::fs::read(&project).unwrap();
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"split_track","track":"main","new_id":"second","at":[15,10]}
                ]})
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"split_track","track":"main","new_id":"second","at":[13,14]}
            ]}),
        )
        .unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        let tracks = [&board.tracks["main"], &board.tracks["second"]];
        assert_eq!(tracks[0].a, [15000, 10000]);
        assert_eq!(tracks[0].b, [13000, 14000]);
        assert_eq!(tracks[0].b, tracks[1].a);
        assert_eq!(tracks[1].b, [10000, 15000]);
        let length = |track: &etchline::model::Track| {
            let [a, b, c] = [track.a, track.arc.as_ref().unwrap().mid, track.b];
            let d = |p: [i32; 2], q: [i32; 2]| f64::from(p[0] - q[0]).hypot(f64::from(p[1] - q[1]));
            let cross = f64::from(b[0] - a[0]) * f64::from(c[1] - a[1])
                - f64::from(b[1] - a[1]) * f64::from(c[0] - a[0]);
            assert!(cross > 0.0);
            let radius = d(a, b) * d(b, c) * d(a, c) / (2.0 * cross);
            2.0 * radius * (d(a, c) / (2.0 * radius)).asin()
        };
        let total = tracks.into_iter().map(length).sum::<f64>();
        assert!((total - 5000.0 * std::f64::consts::FRAC_PI_2).abs() <= 4.0);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn join_collinear_tracks_refuses_width_changes_and_branches() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-track-join-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,20]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,12],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"first","net":"N","side":"top","from":[2,7],"to":[6,7],"width":0.25},
        {"op":"track","id":"second","net":"N","side":"top","from":[10,7],"to":[6,7],"width":0.25},
        {"op":"track","id":"branch","net":"N","side":"top","from":[6,7],"to":[6,9],"width":0.25},
        {"op":"track","id":"wide","net":"N","side":"top","from":[10,7],"to":[14,7],"width":0.35}
    ]})).unwrap();
    let join = |revision, tracks| {
        engine.call(
            "apply",
            json!({"revision":revision,"edits":[
                {"op":"join_tracks","tracks":tracks}
            ]}),
        )
    };
    let before = std::fs::read(&project).unwrap();
    assert!(
        join(1, ["first", "second"])
            .unwrap_err()
            .to_string()
            .contains("branch")
    );
    assert!(
        join(1, ["second", "wide"])
            .unwrap_err()
            .to_string()
            .contains("width")
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"delete_copper","id":"track/branch"}]}),
        )
        .unwrap();
    join(2, ["first", "second"]).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(3)?;
        assert_eq!(board.tracks["first"].a, [2000, 7000]);
        assert_eq!(board.tracks["first"].b, [10000, 7000]);
        assert!(!board.tracks.contains_key("second"));
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn circular_join_requires_compatible_centers_and_travel_directions() {
    use serde_json::json;

    let root = std::env::temp_dir().join(format!("etchline-arc-join-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    for (case, mid, end, expected) in [
        ("compatible", [7, 14], [5, 10], None),
        ("mismatched", [8, 16], [5, 10], Some("centers")),
        ("backwards", [13, 14], [14, 13], Some("directions")),
    ] {
        let path = root.join(format!("{case}.etch"));
        let engine = etchline::engine::Engine::new(&path, Some(root.join("out")));
        engine.call("apply",json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,17],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["A.POS"]},
            {"op":"arc_track","id":"first","net":"N","side":"top","from":[15,10],"mid":[13,14],"to":[10,15],"width":0.25},
            {"op":"arc_track","id":"second","net":"N","side":"top","from":end,"mid":mid,"to":[10,15],"width":0.25}
        ]})).unwrap();
        let before = std::fs::read(&path).unwrap();
        let joined = engine.call(
            "apply",
            json!({"revision":1,"edits":[{"op":"join_tracks","tracks":["first","second"]}]}),
        );
        if let Some(diagnostic) = expected {
            let error = joined.unwrap_err();
            assert!(error.to_string().contains(diagnostic), "{case}: {error}");
            assert_eq!(std::fs::read(&path).unwrap(), before);
        } else {
            joined.unwrap();
            etchline::project::with_project(&path, false, |project| {
                let board = project.board(2)?;
                let joined = &board.tracks["first"];
                assert_eq!(joined.a, [15000, 10000]);
                assert_eq!(joined.arc.as_ref().unwrap().mid, [10000, 15000]);
                assert_eq!(joined.b, [5000, 10000]);
                assert!(!board.tracks.contains_key("second"));
                Ok(())
            })
            .unwrap();
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn slide_track_moves_both_adjacent_endpoints_and_rolls_back_blocked_slides() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-track-slide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,12],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"left","net":"N","side":"top","from":[6,3],"to":[6,6],"width":0.25},
        {"op":"track","id":"middle","net":"N","side":"top","from":[6,6],"to":[14,6],"width":0.25},
        {"op":"track","id":"right","net":"N","side":"top","from":[14,6],"to":[14,10],"width":0.25},
        {"op":"keepout","id":"block","min":[8,8],"max":[12,9]}
    ]})).unwrap();
    let slide = |revision, offset| {
        engine.call(
            "apply",
            json!({"revision":revision,"edits":[
                {"op":"slide_track","track":"middle","offset_mm":offset}
            ]}),
        )
    };
    slide(1, 1).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        assert_eq!(board.tracks["middle"].a, [6000, 7000]);
        assert_eq!(board.tracks["middle"].b, [14000, 7000]);
        assert_eq!(board.tracks["left"].b, board.tracks["middle"].a);
        assert_eq!(board.tracks["left"].a, [6000, 3000]);
        assert_eq!(board.tracks["right"].a, board.tracks["middle"].b);
        assert_eq!(board.tracks["right"].b, [14000, 10000]);
        Ok(())
    })
    .unwrap();
    let before = std::fs::read(&project).unwrap();
    assert!(slide(2, 2).unwrap_err().to_string().contains("keepout"));
    assert_eq!(std::fs::read(&project).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn corner_drag_checks_direction_and_rolls_back_when_a_leg_hits_a_keepout() {
    use serde_json::json;

    let dir = std::env::temp_dir().join(format!("etchline-corner-drag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"first","net":"N","side":"top","from":[3,4],"to":[7,4],"width":0.25},
        {"op":"track","id":"second","net":"N","side":"top","from":[7,10],"to":[7,4],"width":0.25},
        {"op":"keepout","id":"block","min":[5,5.5],"max":[6,6.5]}
    ]})).unwrap();
    let drag = |at, dry_run| {
        engine.call(
            "apply",
            json!({"revision":1,"dry_run":dry_run,"edits":[
                {"op":"drag_track_corner","tracks":["first","second"],"at":at}
            ]}),
        )
    };
    let before = std::fs::read(&project).unwrap();
    assert!(
        drag([4, 5], false)
            .unwrap_err()
            .to_string()
            .contains("45 degree")
    );
    assert!(
        drag([7, 8], false)
            .unwrap_err()
            .to_string()
            .contains("keepout")
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    let blocked = drag([7, 8], true).unwrap_err();
    let blocked: serde_json::Value = serde_json::from_str(&blocked.to_string()).unwrap();
    assert_eq!(blocked["details"]["drc"]["added"][0]["code"], "keepout");
    assert_eq!(
        blocked["details"]["length_um_by_net"]["N"],
        json!({"before":10000,"after":7657,"delta":-2343})
    );
    let preview = drag([3, 6], true).unwrap();
    assert_eq!(preview["drc"]["added"], json!([]));
    assert_eq!(
        preview["copper"]["by_net"]["N"]["length_um"],
        json!({"before":10000,"after":7657,"delta":-2343})
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    drag([3, 6], false).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        assert_eq!(board.tracks["first"].a, [3000, 4000]);
        assert_eq!(board.tracks["first"].b, [3000, 6000]);
        assert_eq!(board.tracks["second"].a, [7000, 10000]);
        assert_eq!(board.tracks["second"].b, [3000, 6000]);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn two_bend_detour_retains_original_terminal_coordinates() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("etchline-detour-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"first","net":"N","side":"top","from":[3,6],"to":[15,6],"width":0.25},
        {"op":"keepout","id":"repair","min":[8,5],"max":[10,7]},
        {"op":"keepout","id":"lower","min":[7,2],"max":[11,4]}
    ]})).unwrap();
    let detour = |bends| {
        engine.call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"detour_track","track":"first","new_ids":["bridge","tail"],"bends":bends}
            ]}),
        )
    };
    let before = std::fs::read(&project).unwrap();
    assert!(
        detour([[6, 3], [12, 3]])
            .unwrap_err()
            .to_string()
            .contains("keepout")
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    detour([[6, 9], [12, 9]]).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        let first = &board.tracks["first"];
        let bridge = &board.tracks["bridge"];
        let tail = &board.tracks["tail"];
        assert_eq!(first.a, [3000, 6000]);
        assert_eq!(first.b, bridge.a);
        assert_eq!(bridge.b, tail.a);
        assert_eq!(tail.b, [15000, 6000]);
        assert!(
            geometry::check(board)
                .iter()
                .all(|issue| issue.code != "keepout")
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fillet_trims_to_the_requested_radius_and_rejects_an_overlong_radius() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("etchline-fillet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"first","net":"N","side":"top","from":[3,5],"to":[8,5],"width":0.25},
        {"op":"track","id":"second","net":"N","side":"top","from":[8,5],"to":[8,10],"width":0.25}
    ]})).unwrap();
    let apply = |radius| {
        engine.call("apply",json!({"revision":1,"edits":[
        {"op":"fillet_track_corner","tracks":["first","second"],"new_id":"arc","radius_mm":radius}
    ]}))
    };
    let before = std::fs::read(&project).unwrap();
    assert!(apply(6).unwrap_err().to_string().contains("exceeds one"));
    assert_eq!(std::fs::read(&project).unwrap(), before);
    apply(2).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        let arc = &board.tracks["arc"];
        assert_eq!(arc.a, [6000, 5000]);
        assert_eq!(arc.arc.as_ref().unwrap().mid, [7414, 5586]);
        assert_eq!(arc.b, [8000, 7000]);
        assert_eq!(board.tracks["first"].b, arc.a);
        assert_eq!(board.tracks["second"].a, arc.b);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

const VIA_EDIT_BOARD: &str = r#"[
    {"op":"outline","min":[0,0],"max":[20,16]},
    {"op":"set_copper_layers","inner":["signal","plane"]},
    {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"},
    {"op":"connect","net":"N","pads":["A.POS"]},
    {"op":"track","id":"top","net":"N","side":"top","from":[4,8],"to":[8,8],"width":0.25},
    {"op":"inner_track","id":"signal","net":"N","layer":"signal","from":[8,8],"to":[12,8],"width":0.25},
    {"op":"inner_track","id":"plane","net":"N","layer":"plane","from":[8,8],"to":[8,11],"width":0.25},
    {"op":"via","id":"blind","net":"N","at":[8,8],"diameter":0.6,"drill":0.3,"span":{"from":"top","to":"signal"}}
]"#;

#[test]
fn moving_a_via_updates_connected_copper_across_its_span() {
    use serde_json::{Value, json};
    let dir = std::env::temp_dir().join(format!("etchline-move-via-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    let edits: Value = serde_json::from_str(VIA_EDIT_BOARD).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"move_via","id":"blind","at":[8,9]}
            ]}),
        )
        .unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        assert_eq!(board.vias["blind"].at, [8000, 9000]);
        assert_eq!(board.tracks["top"].b, [8000, 9000]);
        assert_eq!(board.tracks["signal"].a, [8000, 9000]);
        assert_eq!(board.tracks["plane"].a, [8000, 8000]);
        Ok(())
    })
    .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"lock_copper","objects":["track/signal"]}
            ]}),
        )
        .unwrap();
    let before = std::fs::read(&project).unwrap();
    let blocked = engine
        .call(
            "apply",
            json!({"revision":3,"edits":[
                {"op":"move_via","id":"blind","at":[8,10]}
            ]}),
        )
        .unwrap_err();
    assert!(blocked.to_string().contains("unlock track/signal"));
    assert_eq!(std::fs::read(&project).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn via_span_changes_refuse_to_strand_an_inner_track() {
    use serde_json::{Value, json};
    let dir = std::env::temp_dir().join(format!("etchline-via-span-edit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    let edits: Value = serde_json::from_str(VIA_EDIT_BOARD).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let change = |revision, span| {
        engine.call(
            "apply",
            json!({"revision":revision,"edits":[
                {"op":"set_via_span","id":"blind","span":span}
            ]}),
        )
    };
    change(1, json!(null)).unwrap();
    let before = std::fs::read(&project).unwrap();
    let blocked = change(2, json!({"from":"top","to":"signal"})).unwrap_err();
    assert!(
        blocked.to_string().contains("strand track/plane"),
        "{blocked}"
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    change(2, json!({"from":"top","to":"plane"})).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(3)?;
        let via = &board.vias["blind"];
        assert_eq!(via.at, [8000, 8000]);
        assert_eq!(via.span.as_ref().unwrap().to, "plane");
        assert_eq!(via.diameter, 600);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tapered_track_clearance_checks_both_sloping_edges_and_renders_as_copper() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("etchline-taper-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, obstacle) in [
        ("clear", None),
        ("above", Some((8.8, 9.1))),
        ("below", Some((6.9, 7.2))),
    ] {
        let project = dir.join(format!("{name}.etch"));
        let engine = etchline::engine::Engine::new(&project, Some(dir.join(name)));
        let mut edits = vec![
            json!({"op":"outline","min":[0,0],"max":[20,16]}),
            json!({"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[2,13],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"N","pads":["A.POS"]}),
            json!({"op":"track","id":"main","net":"N","side":"top","from":[4,8],"to":[14,8],"width":0.25}),
        ];
        if let Some((y0, y1)) = obstacle {
            edits.push(json!({"op":"keepout","id":"near-edge","min":[12.5,y0],"max":[13.5,y1]}));
        }
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        let before = std::fs::read(&project).unwrap();
        let taper = engine.call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"taper_track","track":"main","end_width_mm":2}
            ]}),
        );
        if obstacle.is_some() {
            let error = taper.unwrap_err();
            assert!(error.to_string().contains("keepout"), "{name}: {error}");
            assert_eq!(std::fs::read(&project).unwrap(), before);
            continue;
        }
        taper.unwrap();
        let svg = engine
            .call("export", json!({"format":"svg","side":"top"}))
            .unwrap();
        let svg = std::fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
        let doc = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            doc.descendants().any(|node| node.has_tag_name("path")
                && node.attribute("data-item") == Some("track/main"))
        );
        let fab = engine.call("export", json!({"format":"fab"})).unwrap();
        let file = std::fs::File::open(fab["zip"].as_str().unwrap()).unwrap();
        use std::io::Read;
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut copper = String::new();
        archive
            .by_name("copper-top.gbr")
            .unwrap()
            .read_to_string(&mut copper)
            .unwrap();
        assert!(copper.contains("G36*"));
        assert!(
            engine
                .call("export", json!({"format":"kicad_pcb"}))
                .unwrap_err()
                .to_string()
                .contains("tapered track main")
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn trim_dangling_tail_stops_at_the_branch_and_keeps_locked_copper() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("etchline-trim-tail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"A","part":"POWER-2","library_revision":1,"at":[14,13],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.POS"]},
        {"op":"track","id":"tail","net":"N","side":"top","from":[3,6],"to":[6,6],"width":0.25},
        {"op":"track","id":"link","net":"N","side":"top","from":[6,6],"to":[9,6],"width":0.25},
        {"op":"track","id":"locked","net":"N","side":"top","from":[9,6],"to":[9,12],"width":0.25},
        {"op":"track","id":"continue","net":"N","side":"top","from":[9,6],"to":[15,6],"width":0.25},
        {"op":"lock_copper","objects":["track/locked"]}
    ]})).unwrap();
    let trim = |from| {
        engine.call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"trim_track_tail","track":"tail","from":from}
            ]}),
        )
    };
    let before = std::fs::read(&project).unwrap();
    assert!(trim([6, 6]).is_err());
    assert_eq!(std::fs::read(&project).unwrap(), before);
    trim([3, 6]).unwrap();
    etchline::project::with_project(&project, false, |project| {
        let board = project.board(2)?;
        assert_eq!(
            board.tracks.keys().map(String::as_str).collect::<Vec<_>>(),
            ["continue", "locked"]
        );
        assert!(board.locked_copper.contains("track/locked"));
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn route_chain_follows_a_blind_via_and_stops_at_the_inner_fork() {
    use serde_json::{Value, json};
    let dir = std::env::temp_dir().join(format!("etchline-route-chain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("board.etch");
    let engine = etchline::engine::Engine::new(&project, Some(dir.join("out")));
    let mut edits: Vec<Value> = serde_json::from_str(VIA_EDIT_BOARD).unwrap();
    edits.extend([
        json!({"op":"inner_track","id":"fork-up","net":"N","layer":"signal","from":[12,8],"to":[12,11],"width":0.25}),
        json!({"op":"inner_track","id":"fork-right","net":"N","layer":"signal","from":[12,8],"to":[15,8],"width":0.25}),
    ]);
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let before = std::fs::read(&project).unwrap();
    let query = json!({"revision":1,"view":"route_chain","track_point":{"track":"top","at":[6,8]}});
    let actual = engine.call("inspect", query.clone()).unwrap();
    assert_eq!(actual["revision"], 1);
    assert_eq!(
        actual["objects"],
        json!(["track/top", "via/blind", "track/signal"])
    );
    assert_eq!(engine.call("inspect", query.clone()).unwrap(), actual);
    assert_eq!(std::fs::read(&project).unwrap(), before);
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"lock_copper","objects":["track/top"]}]}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{"op":"lock_track_chain","track":"top","at":[6,8]}]}),
        )
        .unwrap();
    assert_eq!(engine.call("inspect", query).unwrap(), actual);
    engine
        .call("tx", json!({"action":"undo","revision":3}))
        .unwrap();
    etchline::project::with_project(&project, false, |project| {
        let locked = |revision| {
            project.board(revision).map(|board| {
                board
                    .locked_copper
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(locked(3)?, ["track/signal", "track/top", "via/blind"]);
        assert_eq!(locked(4)?, ["track/top"]);
        Ok(())
    })
    .unwrap();

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recovery_replays_a_manual_split_of_previously_automatic_copper() {
    use serde_json::{Value, json};

    let root = std::env::temp_dir().join(format!("etchline-mixed-replay-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut edits: Vec<Value> = serde_json::from_str(CROSSING).unwrap();
    edits.extend([
        json!({"op":"place","id":"X1","part":"SM","library_revision":1,"at":[14,8],"rotation":0,"side":"top"}),
        json!({"op":"place","id":"X2","part":"SM","library_revision":1,"at":[17,8],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"AUX","pads":["X1.1","X2.1"]}),
    ]);
    let mut boards = Vec::new();
    for pass in ["first", "second"] {
        let path = root.join(format!("{pass}.etch"));
        let engine = etchline::engine::Engine::new(&path, Some(root.join(pass)));
        let board_at = |revision| {
            etchline::project::with_project(&path, false, |project| {
                Ok(project.board(revision)?.clone())
            })
            .unwrap()
        };
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":edits,"route":"route A --no-retry"}),
            )
            .unwrap();
        let initial = board_at(1);
        let (id, track) = initial
            .tracks
            .iter()
            .find(|(id, track)| {
                initial.automatic_copper.contains(&format!("track/{id}"))
                    && track.net == "A"
                    && track.arc.is_none()
                    && track.a[0] == track.b[0]
            })
            .expect("vertical automatic track joining A");
        let midpoint = [track.a[0], (track.a[1] + track.b[1]) / 2].map(|um| f64::from(um) / 1000.0);
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
            {"op":"split_track","track":id,"new_id":"manual-split","at":midpoint}
        ],"route":"route AUX --no-retry"}),
            )
            .unwrap();
        let edited = board_at(2);
        assert!(edited.tracks.iter().any(|(id, track)| {
            track.net == "AUX" && edited.automatic_copper.contains(&format!("track/{id}"))
        }));
        let result = engine
            .call(
                "apply",
                json!({"revision":2,
                    "route":"reroute A B --search-nodes 80"
                }),
            )
            .unwrap();
        assert_eq!(result["search_budget"]["nodes_per_search"], 80);
        assert_eq!(result["retry"]["attempted"], 1);
        assert_eq!(result["retry"]["accepted"], 0);
        assert_eq!(result["unresolved_count"], 1);
        assert_eq!(result["unresolved"][0]["net"], "B");
        let after = board_at(3);
        for id in [id.as_str(), "manual-split"] {
            assert_eq!(
                after.tracks.get(id),
                edited.tracks.get(id),
                "manual section {id}"
            );
            assert!(!after.automatic_copper.contains(&format!("track/{id}")));
        }
        assert_eq!(after.tracks, edited.tracks);
        assert_eq!(after.vias, edited.vias);
        assert_eq!(after.locked_copper, initial.locked_copper);
        assert!(
            geometry::check(&after)
                .iter()
                .all(|issue| issue.code == "unconnected")
        );
        boards.push(after);
    }
    assert_eq!(boards[0], boards[1]);
    std::fs::remove_dir_all(root).unwrap();
}
