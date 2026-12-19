use super::*;

#[test]
fn comparison_with_equal_trial_budgets_is_deterministic_and_read_only() {
    let demo = Demo::new("comparison", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([move_edit(movement("U", [10., 9.], 0, "top"))]),
    );
    let before = demo.bytes();
    let selection = json!({"view":"compare","against":1,"revision":2,"trial_route":true});
    let first = session.tool("inspect", selection.clone()).0;
    let stored = fs::read(path(&first, "report")).unwrap();
    let second = session.tool("inspect", selection.clone()).0;
    assert_eq!(first, second);
    assert_eq!(stored, fs::read(path(&second, "report")).unwrap());
    assert_eq!(first["before"]["courtyard_issues"], 0);
    assert_eq!(first["after"]["courtyard_issues"], 1);
    assert_eq!(first["changed_footprints"], 1);
    assert_eq!(first["before"]["ratsnest"]["connections"], 2);
    assert_eq!(first["after"]["ratsnest"]["estimated_remaining_um"], 14000);
    assert!(
        first["trial"]["after"]["routed_nets"]
            .as_array()
            .unwrap()
            .contains(&json!("SIGNAL"))
    );
    assert!(first["trial"]["after"]["added_vias"].as_u64().unwrap() >= 1);
    let detail = report::read(first.clone());
    assert_eq!(detail["moves"]["U"]["before"]["at_um"], json!([6000, 9000]));
    assert_eq!(detail["nets"]["SIGNAL"]["placement_delta_um"], -4000);
    assert_eq!(detail["trial"]["search_budget"]["nodes_per_search"], 12000);

    let request = demo.root.join("request.json");
    fs::write(&request, serde_json::to_vec(&selection).unwrap()).unwrap();
    let cli = std::process::Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("--request")
        .arg(request)
        .arg(demo.root.join("artifacts"))
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), first);
    assert_eq!(demo.bytes(), before);
    assert_eq!(demo.read().head(), 2);
    session.close();
}

#[test]
fn trials_report_added_copper_separately_from_preconnected_nets() {
    let demo = Demo::new("trial-locked", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"lock_copper","objects":["track/feed","track/return","via/feed"]}]),
    );
    let reply = session
        .tool(
            "inspect",
            json!({"view":"compare","revision":2,"against":2,"trial_route":true}),
        )
        .0;
    let trial = report::read(reply)["trial"].clone();
    assert_eq!(trial["before"], trial["after"]);
    assert_eq!(trial["after"]["routed_nets"], json!(["SIGNAL"]));
    assert_eq!(trial["after"]["added_vias"], 1);
    assert_eq!(trial["after"]["remaining"]["connections"], 0);
    session.close();
}

#[test]
fn move_preview_routes_both_positions_under_the_requested_limit() {
    let demo = Demo::new("move-trial-budget", None);
    let mut session = demo.fixture();
    let bytes = demo.bytes();
    let request = json!({"view":"placement","revision":1,"trial_route":true,"search_nodes":1,
        "movement":movement("U", [10.0,9.0], 0, "top")});
    let first = session.tool("inspect", request.clone()).0;
    let second = session.tool("inspect", request).0;
    assert_eq!(first, second);
    assert_eq!(demo.bytes(), bytes);
    let report = report::read(first);
    assert_eq!(report["trial"]["search_budget"]["nodes_per_search"], 1);
    assert_eq!(report["remaining"]["before"]["connections"], 2);
    assert_eq!(report["net_changes"]["SIGNAL"]["connections_delta"], 0);
    assert!(report["trial"]["before"]["remaining"]["connections"].is_number());
    assert!(report["trial"]["after"]["physical_drc_count"].is_number());
    session.close();
}

#[test]
fn copper_revision_diff_is_deterministic_and_matches_cli_and_mcp() {
    let demo = Demo::new("copper-diff", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"footprint","id":"DIFFPAD","revision":1,"description":"Diff pad","source":"Etchline test","pads":{"1":{"at":[0,0],"diameter":0.5,"drill":0.2,"drill_offset":[0.1,0.05]}}},
            {"op":"place","id":"NEW","part":"DIFFPAD","library_revision":1,"at":[5,7],"rotation":0,"side":"top"},
            {"op":"connect","net":"POWER","pads":["NEW.1"]},
            {"op":"track","id":"added","net":"POWER","side":"top",
                "from":[4,5],"to":[9,5],"width":0.4}
        ]),
    );
    let request = json!({"view":"compare","against":1,"revision":2,"copper_diff":"top"});
    let first = session.tool("inspect", request.clone()).0;
    let second = session.tool("inspect", request).0;
    assert_eq!(first, second);
    let svg = fs::read_to_string(path(&first, "copper_diff_svg")).unwrap();
    assert!(svg.contains("data-state=\"added\" data-item=\"track/added\""));
    assert!(svg.contains("data-state=\"added\" data-item=\"pad/NEW.1\""));
    assert!(svg.contains("data-drill-offset-um=\"100,50\""));
    assert!(svg.contains("#48d597"));
    let detail = report::read(first.clone());
    assert_eq!(detail["copper_diff"]["layer"], "top");
    let added = detail["copper_diff"]["added"].as_array().unwrap();
    assert!(
        added
            .iter()
            .any(|item| item["id"] == "track/added" && item["net"] == "POWER")
    );
    assert!(
        added
            .iter()
            .any(|item| item["id"] == "pad/NEW.1" && item["net"] == "POWER")
    );

    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("2")
        .arg("--copper-diff")
        .arg("1")
        .arg("top")
        .arg(demo.root.join("cli-artifacts"))
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(cli_reply["revision"], first["revision"]);
    assert_eq!(cli_reply["against"], first["against"]);
    let cli_detail = report::read(cli_reply.clone());
    assert_eq!(cli_detail["copper_diff"], detail["copper_diff"]);
    let cli_svg = fs::read_to_string(path(&cli_reply, "copper_diff_svg")).unwrap();
    assert_eq!(cli_svg, svg);
    session.close();
}

#[test]
fn inner_layer_pour_revision_diff_uses_the_selected_copper_layer() {
    let demo = Demo::new("inner-copper-diff", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"delete_copper_pour"},
            {"op":"set_copper_layers","inner":["plane-gnd"]},
            {"op":"copper_pour","id":"plane","net":"GND","layer":"plane-gnd",
                "min":[1,10],"max":[8,18],"connection":"solid"}
        ]),
    );
    apply(
        &mut session,
        2,
        json!([{"op":"copper_pour","id":"plane","net":"GND","layer":"plane-gnd",
            "min":[1,10],"max":[12,19],"connection":"solid"}]),
    );

    let request = json!({"view":"compare","against":2,"revision":3,"copper_diff":"plane-gnd"});
    let first = session.tool("inspect", request.clone()).0;
    let second = session.tool("inspect", request).0;
    assert_eq!(first, second);
    let svg = fs::read_to_string(path(&first, "copper_diff_svg")).unwrap();
    assert!(
        svg.contains("data-state=\"modified-before\" data-item=\"pour/plane/0\""),
        "{svg}"
    );
    assert!(
        svg.contains("data-state=\"modified-after\" data-item=\"pour/plane/0\""),
        "{svg}"
    );
    assert_eq!(report::read(first)["copper_diff"]["layer"], "plane-gnd");
    session.close();
}

#[test]
fn silkscreen_revision_diff_is_deterministic_and_matches_cli_and_mcp() {
    let demo = Demo::new("silk-diff", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([
            {"op":"silk_line","id":"marker","side":"top","from":[3,4],"to":[6,4],"width":0.2},
            {"op":"silk_text","id":"label","text":"REV","at":[3,6],"side":"top","rotation":0,"height":1,"width":0.15}
        ]),
    );
    let request = json!({"view":"compare","against":1,"revision":2,"silk_diff":"top"});
    let first = session.tool("inspect", request.clone()).0;
    let second = session.tool("inspect", request).0;
    assert_eq!(first, second);
    let svg = fs::read_to_string(path(&first, "silk_diff_svg")).unwrap();
    assert!(svg.contains("data-view=\"silkscreen-diff\""));
    assert!(svg.contains("data-state=\"added\" data-item=\"silk/marker\""));
    assert!(svg.contains("data-state=\"added\" data-item=\"silk-text/label/0000\""));
    let detail = report::read(first.clone());
    assert_eq!(detail["silk_diff"]["side"], "top");
    let added = detail["silk_diff"]["added"].as_array().unwrap();
    assert!(added.iter().any(|item| item["id"] == "silk/marker"));
    assert!(
        added
            .iter()
            .any(|item| item["id"] == "silk-text/label/0000")
    );

    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("2")
        .arg("--silk-diff")
        .arg("1")
        .arg("top")
        .arg(demo.root.join("cli-artifacts"))
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let cli_detail = report::read(cli_reply.clone());
    assert_eq!(cli_detail["silk_diff"], detail["silk_diff"]);
    assert_eq!(
        fs::read_to_string(path(&cli_reply, "silk_diff_svg")).unwrap(),
        svg
    );
    session.close();
}

#[test]
fn schematic_revision_diff_is_deterministic_and_matches_cli_and_mcp() {
    let demo = Demo::new("schematic-diff", None);
    let mut session = demo.fixture();
    apply(
        &mut session,
        1,
        json!([{"op":"move_symbol","id":"U","at":[-300,480]}]),
    );
    let request = json!({"view":"compare","against":1,"revision":2,"schematic_diff":true});
    let first = session.tool("inspect", request.clone()).0;
    let second = session.tool("inspect", request).0;
    assert_eq!(first, second);
    let svg = fs::read_to_string(path(&first, "schematic_diff_svg")).unwrap();
    assert!(svg.contains("data-view=\"schematic-diff\""));
    assert!(svg.contains("Before revision 1"));
    assert!(svg.contains("After revision 2"));
    let detail = report::read(first.clone());
    assert_eq!(detail["schematic_diff"]["schematic_layout_changed"], true);

    let cli = Command::new(BIN)
        .arg("inspect")
        .arg(demo.project())
        .arg("2")
        .arg("--schematic-diff")
        .arg("1")
        .arg(demo.root.join("cli-artifacts"))
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_reply: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let cli_detail = report::read(cli_reply.clone());
    assert_eq!(cli_detail["schematic_diff"], detail["schematic_diff"]);
    assert_eq!(
        fs::read_to_string(path(&cli_reply, "schematic_diff_svg")).unwrap(),
        svg
    );
    session.close();
}
