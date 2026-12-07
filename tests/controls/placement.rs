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
