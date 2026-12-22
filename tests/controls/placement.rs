use super::*;

#[test]
fn move_preview_reports_overlap_edge_and_nets_without_saving() {
    let demo = Demo::new("placement", None);
    let mut session = demo.fixture();
    let before = demo.bytes();
    let placement = session.tool("inspect", json!({"view":"placement"})).0;
    assert_eq!(placement["issue_count"], 0);
    assert_eq!(placement["missing_courtyards"], json!(["G1", "G2", "X"]));
    let detail = report::read(placement);
    assert_eq!(
        detail["courtyards"]["bounds"]["B"],
        json!({"min":[23000,6000],"max":[25000,10000]})
    );
    let overlap = movement("U", [10., 9.], 0, "top");
    let reply = session
        .tool("inspect", json!({"view":"placement","movement":overlap}))
        .0;
    assert_eq!(reply["issue_count"], 1);
    assert_eq!(reply["affected_nets"], json!(["SIGNAL"]));
    assert!(path(&reply, "svg").is_file());
    let detail = report::read(reply);
    assert_eq!(
        detail["courtyards"]["issues"][0]["code"],
        "courtyard_overlap"
    );
    assert_eq!(
        detail["courtyards"]["issues"][0]["items"],
        json!(["S", "U"])
    );
    let edge = movement("B", [0.5, 9.], 90, "bottom");
    let reply = session
        .tool("inspect", json!({"view":"placement","movement":edge}))
        .0;
    assert_eq!(reply["copper_edge_issues"], 1);
    assert_eq!(
        report::read(reply)["courtyards"]["issues"][0]["code"],
        "courtyard_board_edge"
    );
    assert_eq!(demo.bytes(), before);

    apply(&mut session, 1, json!([move_edit(overlap)]));
    let drc = report::read(session.tool("inspect", json!({})).0);
    assert!(
        drc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "courtyard_overlap")
    );
    session.close();
}

#[test]
fn courtyard_touching_and_opposite_faces_are_allowed() {
    let demo = Demo::new("courtyard-faces", None);
    let mut session = demo.fixture();
    for probe in [
        movement("U", [9., 9.], 0, "top"),
        movement("U", [13., 9.], 0, "bottom"),
    ] {
        assert_eq!(
            session
                .tool("inspect", json!({"view":"placement","movement":probe}))
                .0["issue_count"],
            0
        );
    }
    session.close();
}

#[test]
fn imported_courtyard_is_previewed_and_placed_in_native_units() {
    let demo = Demo::new("import-courtyard", None);
    let mut session = demo.connect();
    let request = json!({
        "format":"kicad","revision":0,"path":"fixtures/imports/uart-test.kicad_mod",
        "options":{"id":"test-courtyard","pin_map":{"1":"GND","2":"TX","3":"RX"},
            "courtyard":{"min":[-1.2,-0.8],"max":[1.7,0.8]}}
    });
    let mut preview = request.clone();
    preview["preview"] = json!(true);
    let preview = report::read(session.tool("import", preview).0);
    assert_eq!(
        preview["preview"]["objects"][0]["courtyard_um"],
        json!({"min":[-1200,-800],"max":[1700,800]})
    );
    let imported = session.tool("import", request).0;
    assert_eq!(imported["revision"], 1);
    apply(
        &mut session,
        1,
        json!([
            {"op":"outline","min":[0,0],"max":[20,20]},
            {"op":"place","id":"J","part":"test-courtyard","library_revision":1,"at":[10,12],"rotation":270,"side":"bottom"}
        ]),
    );
    let report = report::read(session.tool("inspect", json!({"view":"placement"})).0);
    assert_eq!(
        report["courtyards"]["bounds"]["J"],
        json!({"min":[9200,10800],"max":[10800,13700]})
    );
    session.close();
}

#[test]
fn imports_concave_and_back_courtyards_with_board_clearance() {
    let demo = Demo::new("courtyard-polygons", None);
    let mut session = demo.connect();
    let asset = demo.root.join("courtyard.kicad_mod");
    fs::write(
        &asset,
        r#"(footprint "dual" (layer "F.Cu")
        (pad "1" smd circle (at 0.5 0.5) (size 0.3 0.3) (layers "F.Cu"))
        (fp_poly (pts (xy 0 0) (xy 4 0) (xy 4 1) (xy 1 1) (xy 1 4) (xy 0 4)) (layer "F.CrtYd"))
        (fp_line (start 0 1) (end -1 0) (layer "B.CrtYd"))
        (fp_line (start -1 0) (end 0 0) (layer "B.CrtYd"))
        (fp_line (start 0 0) (end 0 1) (layer "B.CrtYd"))
    )"#,
    )
    .unwrap();
    session.tool(
        "import",
        json!({"format":"kicad","revision":0,"path":asset}),
    );
    apply(
        &mut session,
        1,
        json!([
            {"op":"board_profile","outer":[[0,0],[16,0],[16,16],[10,16],[10,9],[0,9],[0,0]],
             "cutouts":[[[8,4],[9,4],[9,5],[8,5],[8,4]]]},
            {"op":"place","id":"U","part":"dual","library_revision":1,"at":[4.1,4.1],"rotation":0,"side":"top"},
            {"op":"place","id":"V","part":"dual","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
            {"op":"place","id":"W","part":"dual","library_revision":1,"at":[13,8],"rotation":90,"side":"bottom"}
        ]),
    );
    let detail = report::read(session.tool("inspect", json!({"view":"placement"})).0);
    assert_eq!(
        detail["courtyards"]["outlines"]["U"]["top"]
            .as_array()
            .unwrap()[0]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        detail["courtyards"]["outlines"]["W"]["top"],
        json!([[[13000, 9000], [13000, 8000], [12000, 8000]]])
    );
    let issues = detail["courtyards"]["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i["code"] == "courtyard_cutout" && i["items"][0] == "U")
    );
    assert!(
        issues
            .iter()
            .any(|i| i["code"] == "courtyard_board_edge" && i["items"][0] == "V")
    );
    assert!(!issues.iter().any(|i| i["code"] == "courtyard_overlap"));
    session.close();
}

#[test]
fn component_pose_locks_are_revisioned_and_block_atomic_moves() {
    let demo = Demo::new("component-locks", None);
    let mut session = demo.fixture();
    assert_eq!(
        cli_apply(
            &demo,
            1,
            &json!([
                {"op":"set_component_lock","id":"U","locked":true},
                {"op":"set_component_lock","id":"B","locked":true}
            ])
        )["revision"],
        2
    );
    let (placement, _) = session.tool("inspect", json!({"view":"placement","revision":2}));
    assert_eq!(placement["locked_components"], json!(["B", "U"]));
    let detail = cli_inspect_report(&demo, &json!({"view":"placement","revision":2}));
    assert_eq!(detail["locked_components"], json!(["B", "U"]));
    let before = demo.bytes();
    let probe = movement("U", [10., 9.], 90, "bottom");
    for (name, arguments) in [
        (
            "inspect",
            json!({"view":"placement","revision":2,"movement":probe}),
        ),
        (
            "apply",
            json!({"revision":2,"edits":[
                {"op":"set_component_lock","id":"B","locked":false}, move_edit(probe.clone())
            ]}),
        ),
    ] {
        let (reply, _) = session.request("tools/call", json!({"name":name,"arguments":arguments}));
        assert_eq!(reply["isError"], true, "{reply}");
        assert!(
            reply
                .to_string()
                .contains("placement of component U is locked"),
            "{reply}"
        );
        assert_eq!(demo.bytes(), before);
    }
    apply(
        &mut session,
        2,
        json!([
            {"op":"set_component_lock","id":"U","locked":false},
            move_edit(probe)
        ]),
    );
    assert_eq!(
        demo.read().board(3).unwrap().components["U"].at,
        [10000, 9000]
    );
    session.tool("tx", json!({"action":"undo","revision":3}));
    let project = demo.read();
    assert_eq!(project.board(4).unwrap(), project.board(2).unwrap());
    assert!(project.board(1).unwrap().locked_components.is_empty());
    session.close();
}

#[test]
fn grouped_transform_preserves_history_and_reopens_without_rewriting_external_tracks() {
    let demo = Demo::new("group-history-reopen", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"set_placement_group","id":"edge-pair","members":["P1","P2"]}]),
    );
    apply(
        &mut session,
        2,
        json!([{"op":"translate_placement_group","id":"edge-pair","delta":[1,0]}]),
    );
    let moved = demo.read();
    let moved_board = moved.board(3).unwrap();
    assert_eq!(moved_board.components["P1"].at, [5000, 4000]);
    assert_eq!(moved_board.components["P2"].at, [25000, 4000]);
    assert_eq!(moved_board.tracks["feed"].a, [4000, 4000]);
    session.tool("tx", json!({"action":"undo","revision":3}));
    let restored = demo.read();
    assert_eq!(restored.board(4).unwrap(), restored.board(2).unwrap());
    session.close();
    let mut reopened = demo.connect();
    let (placement, _) = reopened.tool("inspect", json!({"view":"placement","revision":4}));
    assert_eq!(placement["revision"], 4);
    reopened.close();
}

#[test]
fn legacy_placement_group_without_copper_membership_round_trips() {
    let demo = Demo::new("legacy-placement-group", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"set_placement_group","id":"legacy","members":["P1","P2"]}]),
    );
    let original = demo.read().board(2).unwrap().clone();
    let encoded = serde_json::to_vec(&original).unwrap();
    let decoded: Board = serde_json::from_slice(&encoded).unwrap();
    let value: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(value["placement_groups"]["legacy"], json!(["P1", "P2"]));
    assert_eq!(decoded.components["P1"].at, original.components["P1"].at);
    assert!(decoded.tracks.contains_key("feed"));
    session.close();
}
