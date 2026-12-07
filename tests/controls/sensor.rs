use super::*;

#[test]
#[ignore = "requires the editable eight-port sensor project and an output directory"]
fn sensor_logger_mcp_walkthrough() {
    let source =
        PathBuf::from(std::env::var_os("ETCHLINE_SENSOR_PROJECT").expect("set sensor source path"));
    let target =
        PathBuf::from(std::env::var_os("ETCHLINE_SENSOR_DEMO").expect("set demo output path"));
    let demo = Demo::new("sensor", Some(target));
    let source_bytes = fs::read(&source).unwrap();
    fs::write(demo.project(), &source_bytes).unwrap();
    let mut session = demo.connect();
    let base = demo.read().head();
    let nest = session
        .tool("inspect", json!({"view":"ratsnest","revision":base}))
        .0;
    let initial_svg = session
        .tool(
            "export",
            json!({"format":"svg","revision":base,"ratsnest":true}),
        )
        .0;
    let probe = movement("R20", [75.04, 67.5], 270, "top");
    let preview = session
        .tool(
            "inspect",
            json!({"view":"placement","revision":base,"movement":probe}),
        )
        .0;
    assert_eq!(preview["affected_nets"], json!(["ADC0", "AIN0"]));
    assert_eq!(preview["copper_edge_issues"], 0);
    assert_eq!(demo.bytes(), source_bytes);
    let moved = apply(&mut session, base, json!([move_edit(probe)]));
    let comparison_request = json!({"view":"compare","against":base,"revision":moved["revision"]});
    let comparison = session.tool("inspect", comparison_request.clone()).0;
    fs::write(
        demo.root.join("compare-request.json"),
        comparison_request.to_string(),
    )
    .unwrap();
    assert_eq!(comparison["changed_footprints"], 1);

    let power = apply(
        &mut session,
        base + 1,
        json!([
            {"op":"track","id":"manual-3v3","net":"3V3","from":[9.08,20.275],"to":[11.62,20.275],"side":"top","width":0.28},
            {"op":"lock_copper","objects":["track/manual-3v3"]}
        ]),
    );
    assert_eq!(power["revision"], base + 2);
    let power_state = demo.read();
    let reroute = session
        .tool(
            "apply",
            json!({"revision":base+2,"route":"reroute AIN0 PWR_LED_A"}),
        )
        .0;
    assert_eq!(reroute["unresolved"], json!([]));
    let routed = demo.read();
    let board = routed.board(base + 3).unwrap();
    assert!(board.locked_copper.contains("track/manual-3v3"));
    assert_eq!(
        board.tracks["manual-3v3"],
        power_state.board(base + 2).unwrap().tracks["manual-3v3"]
    );
    let after = session
        .tool("inspect", json!({"view":"ratsnest","revision":base+3}))
        .0;
    let final_svg = session
        .tool(
            "export",
            json!({"format":"svg","revision":base+3,"ratsnest":true}),
        )
        .0;
    let final_png = session
        .tool("export", json!({"revision":base+3,"ratsnest":true}))
        .0;
    let summary = json!({"initial":nest,"initial_svg":initial_svg,"move_preview":preview,
        "comparison":comparison,"lock":power,"reroute":reroute,"final":after,
        "final_svg":final_svg,"final_png":final_png});
    fs::write(
        demo.root.join("summary.json"),
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&summary).unwrap());
    assert_eq!(fs::read(source).unwrap(), source_bytes);
    session.close();
}
