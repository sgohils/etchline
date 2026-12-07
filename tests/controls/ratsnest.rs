use super::*;

#[test]
fn ratsnest_agrees_with_drc_including_vias_and_pours() {
    let demo = Demo::new("ratsnest", None);
    let mut session = demo.fixture();
    let before = demo.bytes();
    let summary = session.tool("inspect", json!({"view":"ratsnest"})).0;
    assert_eq!(summary["connections"], 2);
    assert_eq!(summary["affected_nets"], json!(["SIGNAL"]));
    let detail = report::read(summary);
    let drc = report::read(session.tool("inspect", json!({})).0);
    for (id, net) in detail["nets"].as_object().unwrap() {
        let count = drc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "unconnected" && issue["net"] == id.as_str())
            .map_or(0, |issue| issue["items"].as_array().unwrap().len() - 1);
        assert_eq!(net["links"].as_array().unwrap().len(), count, "{id}");
    }
    assert_eq!(detail["nets"]["POWER"]["groups"], json!([["P1.P", "P2.P"]]));
    assert_eq!(detail["nets"]["GND"]["groups"], json!([["G1.P", "G2.P"]]));
    let ground = report::read(
        session
            .tool("inspect", json!({"view":"ratsnest","net":"GND"}))
            .0,
    );
    assert_eq!(ground["nets"].as_object().unwrap().len(), 1);
    assert_eq!(ground["nets"]["GND"], detail["nets"]["GND"]);
    assert_eq!(demo.bytes(), before);

    apply(&mut session, 1, json!([{"op":"delete_copper_pour"}]));
    let ground = session
        .tool("inspect", json!({"view":"ratsnest","net":"GND"}))
        .0;
    assert_eq!(ground["connections"], 1);
    session.close();
}

#[test]
fn ratsnest_overlay_is_opt_in_for_svg_and_png() {
    let demo = Demo::new("overlay", None);
    let mut session = demo.fixture();
    for (format, key) in [("svg", "svg"), ("preview", "png")] {
        let plain = session
            .tool("export", json!({"format":format,"side":"bottom"}))
            .0;
        let overlay = session
            .tool(
                "export",
                json!({"format":format,"side":"bottom","ratsnest":true}),
            )
            .0;
        assert_ne!(path(&plain, key), path(&overlay, key));
        let base = fs::read(path(&plain, key)).unwrap();
        let drawn = fs::read(path(&overlay, key)).unwrap();
        assert_ne!(base, drawn);
        if format == "svg" {
            let svg = String::from_utf8(drawn).unwrap();
            assert!(svg.contains("id=\"ratsnest\""));
            assert_eq!(svg.matches("data-net=\"SIGNAL\"").count(), 2);
        } else {
            assert_eq!(path(&plain, "native"), path(&overlay, "native"));
        }
    }
    session.close();
}

#[test]
fn unplaced_pads_are_reported_separately() {
    let demo = Demo::new("unplaced", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"add_component","id":"TBD","part":"land","library_revision":1},
            {"op":"connect","net":"SIGNAL","pads":["TBD.P"]}
        ]),
    );
    let result = session
        .tool("inspect", json!({"view":"ratsnest","net":"SIGNAL"}))
        .0;
    assert_eq!(result["missing_pad_nets"], json!(["SIGNAL"]));
    assert_eq!(result["connections"], 2);
    assert_eq!(
        report::read(result)["nets"]["SIGNAL"]["missing_pads"],
        json!(["TBD.P"])
    );
    session.close();
}
