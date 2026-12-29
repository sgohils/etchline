use etchline::engine::Engine;
use etchline::model::{Edit, edit};
use etchline::project::with_project;

fn cli_path_workspace() -> std::path::PathBuf {
    let workspace = std::env::temp_dir().join(format!(
        "etchline-native-argv-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&workspace).unwrap();
    workspace
}

#[test]
fn cold_start_interactive_and_report_work_counters_repeat_for_the_same_fixture() {
    use serde_json::{Value, json};

    let run = || {
        let workspace = cli_path_workspace();
        let engine = Engine::new(
            workspace.join("board.etch"),
            Some(workspace.join("artifacts")),
        );
        let edits: Value =
            serde_json::from_str(include_str!("../fixtures/dense-render.json")).unwrap();
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        let started = engine
            .call("viewer", json!({"action":"start","revision":1}))
            .unwrap();
        assert_eq!(started["running"], true);
        let stopped = engine.call("viewer", json!({"action":"stop"})).unwrap();
        assert_eq!(stopped["stopped"], true);

        let inspection = engine
            .call("inspect", json!({"revision":1,"view":"components"}))
            .unwrap();
        let inspection_bytes = serde_json::to_vec(&inspection).unwrap().len();
        let svg = engine
            .call("export", json!({"revision":1,"format":"svg"}))
            .unwrap();
        let svg_bytes = std::fs::metadata(svg["svg"].as_str().unwrap())
            .unwrap()
            .len();
        let counters = json!({
            "viewer_revision":started["revision"],
            "component_rows":inspection["rows"].as_array().unwrap().len(),
            "inspection_bytes":inspection_bytes,
            "svg_bytes":svg_bytes
        });
        std::fs::remove_dir_all(workspace).unwrap();
        counters
    };
    assert_eq!(run(), run());
}

#[test]
fn unsupported_project_format_gets_read_only_compatibility_guidance() {
    use serde_json::json;

    let workspace = cli_path_workspace();
    let project = workspace.join("future-format.etch");
    let bytes = br#"{"format":999,"head":0,"revisions":[],"checkpoints":{}}"#;
    std::fs::write(&project, bytes).unwrap();
    let engine = Engine::new(&project, Some(workspace.join("artifacts")));
    let preview = engine
        .call("tx", json!({"action":"compatibility_preview"}))
        .unwrap();
    assert_eq!(preview["source_format"], 999);
    assert_eq!(preview["compatible"], false);
    assert_eq!(
        preview["format_gap"],
        999 - preview["supported_format_range"][1].as_u64().unwrap()
    );
    assert!(
        preview["guidance"]
            .as_str()
            .unwrap()
            .contains("supports this project format")
    );
    assert_eq!(preview["creates_output"], false);
    assert_eq!(std::fs::read(&project).unwrap(), bytes);
    assert!(!workspace.join("artifacts").exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_descriptor_and_native_path_open_the_same_project_revision() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let descriptor = workspace.join("project descriptor.json");
    let project = workspace.join("design.etch");
    let edits = workspace.join("edits.json");
    let config = json!({"version":1,"project":"design.etch"}).to_string();
    std::fs::write(&descriptor, &config).unwrap();
    std::fs::write(
        &edits,
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = Command::new(bin)
        .args(["apply", "--workspace"])
        .arg(&descriptor)
        .arg("0")
        .arg(&edits)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&applied.stdout).unwrap()["revision"],
        1
    );
    for action in ["status", "format"] {
        let described = Command::new(bin)
            .args(["tx", "--workspace"])
            .arg(&descriptor)
            .arg(action)
            .output()
            .unwrap();
        let native = Command::new(bin)
            .arg("tx")
            .arg(&project)
            .arg(action)
            .output()
            .unwrap();
        assert!(described.status.success() && native.status.success());
        assert_eq!(described.stdout, native.stdout);
        assert_eq!(
            serde_json::from_slice::<Value>(&native.stdout).unwrap()["revision"],
            1
        );
    }
    assert_eq!(std::fs::read_to_string(&descriptor).unwrap(), config);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn named_polygonal_rule_regions_persist_and_reject_self_intersection_atomically() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-rules.etch");
    let engine = Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]},
                {"op":"set_copper_layers","inner":["L2"]},
                {"op":"net_class","name":"fast","revision":1,"trace_width":0.25,"clearance":0.3,"via_land":0.6,"via_drill":0.3,"requested_impedance_ohm":90.5},
                {"op":"rule_region","id":"quiet-zone","polygon":[[2,2],[12,2],[12,10],[2,10]],"precedence":10,"clearance_mm":0.4},
                {"op":"rule_region","id":"priority-zone","polygon":[[8,5],[16,5],[16,12],[8,12]],"precedence":20,"clearance_mm":0.75},
                {"op":"rule_region","id":"inner-only","polygon":[[8,5],[16,5],[16,12],[8,12]],"layers":["L2"],"precedence":30,"clearance_mm":1.0},
                {"op":"rule_region","id":"class-only","polygon":[[8,5],[16,5],[16,12],[8,12]],"net_class":"fast","precedence":40,"clearance_mm":0.8},
                {"op":"rule_region","id":"net-only","polygon":[[8,5],[16,5],[16,12],[8,12]],"net":"NFAST","precedence":50,"clearance_mm":0.9}
            ]}),
        )
        .unwrap();

    let reopened = Engine::new(&path, None);
    let inspection = reopened
        .call("inspect", json!({"view":"rules","rule_point":[9,6]}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        report["classes_um"]["fast"]["requested_impedance_mohm"],
        90500
    );
    assert!(
        report["classes_um"]["fast"]
            .get("measured_impedance_mohm")
            .is_none()
    );
    assert_eq!(
        report["rule_regions"]["quiet-zone"]["polygon"],
        json!([[2000, 2000], [12000, 2000], [12000, 10000], [2000, 10000]])
    );
    assert_eq!(
        report["regional_clearance"]["resolution"]["selected_region"],
        "priority-zone"
    );
    assert_eq!(
        report["regional_clearance"]["resolution"]["clearance_um"],
        750
    );
    assert_eq!(
        report["regional_clearance"]["resolution"]["source"],
        "region"
    );
    let inner = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_layer":"L2"}),
        )
        .unwrap();
    let inner: Value =
        serde_json::from_slice(&std::fs::read(inner["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        inner["regional_clearance"]["resolution"]["selected_region"],
        "inner-only"
    );
    assert_eq!(
        inner["regional_clearance"]["resolution"]["source"],
        "layer_region"
    );
    let outer = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_layer":"top"}),
        )
        .unwrap();
    let outer: Value =
        serde_json::from_slice(&std::fs::read(outer["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        outer["regional_clearance"]["resolution"]["selected_region"],
        "priority-zone"
    );
    let fast = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_class":"fast"}),
        )
        .unwrap();
    let fast: Value =
        serde_json::from_slice(&std::fs::read(fast["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        fast["regional_clearance"]["resolution"]["selected_region"],
        "class-only"
    );
    assert_eq!(
        fast["regional_clearance"]["resolution"]["source"],
        "net_class_region"
    );
    let default = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_class":"default"}),
        )
        .unwrap();
    let default: Value =
        serde_json::from_slice(&std::fs::read(default["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        default["regional_clearance"]["resolution"]["selected_region"],
        "priority-zone"
    );
    let net_exception = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_net":"NFAST"}),
        )
        .unwrap();
    let net_exception: Value =
        serde_json::from_slice(&std::fs::read(net_exception["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        net_exception["regional_clearance"]["resolution"]["selected_region"],
        "net-only"
    );
    assert_eq!(
        net_exception["regional_clearance"]["resolution"]["source"],
        "net_override"
    );
    let inherited = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[9,6],"rule_net":"NSLOW"}),
        )
        .unwrap();
    let inherited: Value =
        serde_json::from_slice(&std::fs::read(inherited["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        inherited["regional_clearance"]["resolution"]["selected_region"],
        "priority-zone"
    );
    assert_eq!(
        inherited["regional_clearance"]["resolution"]["source"],
        "region"
    );

    let defaults = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[18,13],"rule_class":"default"}),
        )
        .unwrap();
    let defaults: Value =
        serde_json::from_slice(&std::fs::read(defaults["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        defaults["regional_clearance"]["resolution"]["source"],
        "board_default"
    );
    let explicit = reopened
        .call(
            "inspect",
            json!({"view":"rules","rule_point":[18,13],"rule_class":"fast"}),
        )
        .unwrap();
    let explicit: Value =
        serde_json::from_slice(&std::fs::read(explicit["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        explicit["regional_clearance"]["resolution"]["source"],
        "net_class"
    );

    reopened
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"rule_region","id":"priority-zone","polygon":[[8,5],[16,5],[16,12],[8,12]],"precedence":10,"clearance_mm":0.75}
            ]}),
        )
        .unwrap();
    let tied = reopened
        .call("inspect", json!({"view":"rules","rule_point":[9,6]}))
        .unwrap();
    let tied: Value =
        serde_json::from_slice(&std::fs::read(tied["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        tied["regional_clearance"]["resolution"]["selected_region"],
        Value::Null
    );
    assert_eq!(
        tied["regional_clearance"]["resolution"]["tied_regions"],
        json!(["priority-zone", "quiet-zone"])
    );

    let before = std::fs::read(&path).unwrap();
    let error = reopened
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"rule_region","id":"crossing","polygon":[[2,2],[12,10],[2,10],[12,2]]}
            ]}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("self-intersect"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn trace_profile_layer_target_keeps_its_identity_when_layer_is_renamed() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let project = workspace.join("trace-profile-layer.etch");
    let engine = Engine::new(&project, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"set_copper_layers","inner":["L2"]},
            {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
            {"op":"net_class","name":"fast","revision":1,"trace_width":0.2,"clearance":0.25,"via_land":0.6,"via_drill":0.3,
                "trace_profile":{"revision":7,"layer":"L2","trace_width_mm":0.45,"permissible_layers":["L2"]}},
            {"op":"assign_net_class","net":"SIGNAL","class":"fast"}
        ]})).unwrap();
    let before = engine
        .call("inspect", json!({"revision":1,"view":"rules"}))
        .unwrap();
    let before: Value =
        serde_json::from_slice(&std::fs::read(before["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        before["nets"]["SIGNAL"]["requested_trace_profile"]["revision"],
        7
    );
    assert_eq!(
        before["nets"]["SIGNAL"]["requested_trace_profile"]["layer"],
        "L2"
    );
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"set_copper_layers","inner":["signal"]}]}),
        )
        .unwrap();
    let after = engine
        .call("inspect", json!({"revision":2,"view":"rules"}))
        .unwrap();
    let after: Value =
        serde_json::from_slice(&std::fs::read(after["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        after["nets"]["SIGNAL"]["requested_trace_profile"]["revision"],
        7
    );
    assert_eq!(
        after["nets"]["SIGNAL"]["requested_trace_profile"]["layer"],
        "signal"
    );
    assert_eq!(
        after["nets"]["SIGNAL"]["requested_trace_profile"]["trace_width_um"],
        450
    );
    assert_eq!(
        after["nets"]["SIGNAL"]["requested_trace_profile"]["permissible_layers"],
        json!(["signal"])
    );
}

#[test]
fn trace_profile_tolerance_accepts_equality_and_reports_exact_violating_segments() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let project = workspace.join("trace-profile-tolerance.etch");
    let engine = Engine::new(&project, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
            {"op":"net_class","name":"fast","revision":1,"trace_width":0.2,"clearance":0.25,"via_land":0.6,"via_drill":0.3,
                "trace_profile":{"revision":4,"layer":"top","trace_width_mm":0.5,"tolerance_mm":0.1,"permissible_layers":["top"]}},
            {"op":"assign_net_class","net":"SIGNAL","class":"fast"},
            {"op":"track","id":"at-boundary","net":"SIGNAL","side":"top","from":[2,8],"to":[5,8],"width":0.6},
            {"op":"track","id":"outside-boundary","net":"SIGNAL","side":"top","from":[8,8],"to":[11,8],"width":0.601}
        ]})).unwrap();
    let inspection = engine
        .call("inspect", json!({"revision":1,"view":"rules"}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let measurements = report["trace_profile_measurements"].as_array().unwrap();
    let at_boundary = measurements
        .iter()
        .find(|row| row["track_id"] == "at-boundary")
        .unwrap();
    assert_eq!(at_boundary["within_tolerance"], true);
    assert_eq!(at_boundary["endpoint_widths_um"], json!([600, 600]));
    let outside = measurements
        .iter()
        .find(|row| row["track_id"] == "outside-boundary")
        .unwrap();
    assert_eq!(outside["within_tolerance"], false);
    assert_eq!(outside["from_um"], json!([8000, 8000]));
    assert_eq!(outside["to_um"], json!([11000, 8000]));
    assert_eq!(
        report["trace_profile_violations"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        report["trace_profile_violations"][0]["track_id"],
        "outside-boundary"
    );
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"trace_profile_escape","id":"connector-pad-transition","track":"outside-boundary",
            "reason":"Required local neck-down at connector clearance boundary","revision":1,"expires_revision":5}
    ]})).unwrap();
    let inspection = engine
        .call("inspect", json!({"revision":2,"view":"rules"}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["trace_profile_exceptions"][0]["status"], "active");
    assert_eq!(
        report["trace_profile_exceptions"][0]["reason"],
        "Required local neck-down at connector clearance boundary"
    );
    assert_eq!(
        report["trace_profile_exceptions"][0]["measured_interval_um"],
        json!([[8000, 8000], [11000, 8000]])
    );
    assert_eq!(
        report["trace_profile_exceptions"][0]["actual_width_um"],
        json!([601, 601])
    );
    assert!(
        report["trace_profile_violations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    engine.call("apply", json!({"revision":2,"edits":[
        {"op":"delete_copper","id":"track/outside-boundary"},
        {"op":"track","id":"outside-boundary","net":"SIGNAL","side":"top","from":[8,8],"to":[11,9],"width":0.601}
    ]})).unwrap();
    let inspection = engine
        .call("inspect", json!({"revision":3,"view":"rules"}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["trace_profile_exceptions"][0]["status"], "expired");
    assert_eq!(
        report["trace_profile_exceptions"][0]["expiration_reason"],
        "referenced_trace_changed"
    );
    assert_eq!(
        report["trace_profile_exceptions"][0]["measured_interval_um"],
        json!([[8000, 8000], [11000, 9000]])
    );
    assert_eq!(
        report["trace_profile_violations"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn trace_profile_dry_run_lists_existing_tracks_and_rejects_invalid_profiles_atomically() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("trace-profile-preview.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
        {"op":"track","id":"existing","net":"SIGNAL","side":"top","from":[2,8],"to":[10,8],"width":0.3}
    ]})).unwrap();
    let before = std::fs::read(&project).unwrap();
    let class_edit = |width| {
        json!({"revision":1,"dry_run":true,"edits":[
            {"op":"net_class","name":"fast","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
                "trace_profile":{"revision":1,"layer":"top","trace_width_mm":width,"tolerance_mm":0.05,"permissible_layers":["top"]}},
            {"op":"assign_net_class","net":"SIGNAL","class":"fast"}
        ]})
    };
    assert!(engine.call("apply", class_edit(0.01)).is_err());
    assert_eq!(std::fs::read(&project).unwrap(), before);
    let preview = engine.call("apply", class_edit(0.5)).unwrap();
    assert_eq!(preview["dry_run"], true);
    assert_eq!(
        preview["trace_profile_preview"]["affected_tracks"][0]["track_id"],
        "existing"
    );
    assert!(preview["trace_profile_preview"]["affected_tracks"][0]["before"].is_null());
    assert_eq!(
        preview["trace_profile_preview"]["affected_tracks"][0]["after"]["within_tolerance"],
        false
    );
    assert_eq!(
        preview["trace_profile_preview"]["affected_tracks"][0]["after"]["endpoint_widths_um"],
        json!([300, 300])
    );
    assert_eq!(std::fs::read(&project).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn portable_route_measurement_fixture_preserves_units_identity_and_spans() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let project = workspace.join("route-measurement.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"CLOCK","pads":["P.POS"]},
        {"op":"net_class","name":"timing","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":9,"layer":"top","trace_width_mm":0.45,"tolerance_mm":0.05,"permissible_layers":["top"]}},
        {"op":"assign_net_class","net":"CLOCK","class":"timing"},
        {"op":"track","id":"clock-segment","net":"CLOCK","side":"top","from":[2,8],"to":[6,8],"width":0.4}
    ]})).unwrap();
    let inspection = engine
        .call("inspect", json!({"view":"rules","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("../fixtures/route-measurement-report.json")).unwrap();
    assert_eq!(report["route_measurement_report"], fixture);
    assert_eq!(fixture["coordinate_unit"], "um");
    assert_eq!(fixture["tracks"][0]["track_id"], "clock-segment");
    assert_eq!(fixture["tracks"][0]["from_um"], json!([2000, 8000]));
    assert_eq!(fixture["tracks"][0]["to_um"], json!([6000, 8000]));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn trace_profile_revision_diff_separates_policy_only_changes_from_geometry() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("route-profile-revisions.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"CLOCK","pads":["P.POS"]},
        {"op":"net_class","name":"timing","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":1,"layer":"top","trace_width_mm":0.45,"tolerance_mm":0.05,"permissible_layers":["top"]}},
        {"op":"assign_net_class","net":"CLOCK","class":"timing"},
        {"op":"track","id":"clock-segment","net":"CLOCK","side":"top","from":[2,8],"to":[6,8],"width":0.4}
    ]})).unwrap();
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"net_class","name":"timing","revision":2,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":2,"layer":"top","trace_width_mm":0.5,"tolerance_mm":0.05,"permissible_layers":["top"]}}
    ]})).unwrap();
    let policy_diff = engine
        .call("inspect", json!({"view":"rules","revision":2,"against":1}))
        .unwrap();
    let policy_diff: serde_json::Value =
        serde_json::from_slice(&std::fs::read(policy_diff["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        policy_diff["trace_profile_revision_diff"]["metadata_only_tracks"][0]["track_id"],
        "clock-segment"
    );
    assert!(
        policy_diff["trace_profile_revision_diff"]["changed_measurement_tracks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[
                {"op":"taper_track","track":"clock-segment","end_width_mm":0.45}
            ]}),
        )
        .unwrap();
    let geometry_diff = engine
        .call("inspect", json!({"view":"rules","revision":3,"against":2}))
        .unwrap();
    let geometry_diff: serde_json::Value =
        serde_json::from_slice(&std::fs::read(geometry_diff["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert!(
        geometry_diff["trace_profile_revision_diff"]["metadata_only_tracks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        geometry_diff["trace_profile_revision_diff"]["changed_measurement_tracks"][0]["track_id"],
        "clock-segment"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn legacy_layout_without_optional_profile_records_matches_measurement_baseline() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let project = workspace.join("legacy-profile-layout.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
        {"op":"track","id":"legacy-track","net":"SIGNAL","side":"top","from":[2,8],"to":[6,8],"width":0.3}
    ]})).unwrap();
    let mut legacy: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    for revision in legacy["revisions"].as_array_mut().unwrap() {
        let Some(board) = revision.get_mut("board").and_then(Value::as_object_mut) else {
            continue;
        };
        for key in [
            "trace_profile_escapes",
            "net_classes",
            "rule_regions",
            "physical_stackup",
        ] {
            board.remove(key);
        }
    }
    std::fs::write(&project, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
    let legacy_engine = Engine::new(&project, None);
    let inspection = legacy_engine
        .call("inspect", json!({"view":"rules","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let baseline: Value = serde_json::from_str(include_str!(
        "../fixtures/legacy-route-measurement-baseline.json"
    ))
    .unwrap();
    assert_eq!(report["route_measurement_report"], baseline);
    assert!(
        report["trace_profile_violations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        report["trace_profile_exceptions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn profile_provenance_survives_layer_reordering_and_revision_updates() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let project = workspace.join("profile-layer-provenance.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_copper_layers","inner":["L1","L2"]},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"SIGNAL","pads":["P.POS"]},
        {"op":"net_class","name":"fast","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":7,"layer":"L2","trace_width_mm":0.45,"tolerance_mm":0.05,"permissible_layers":["L2"]}},
        {"op":"assign_net_class","net":"SIGNAL","class":"fast"},
        {"op":"inner_track","id":"signal-L2","net":"SIGNAL","layer":"L2","from":[2,8],"to":[6,8],"width":0.45}
    ]})).unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_copper_layers","inner":["L2","L1"]}
            ]}),
        )
        .unwrap();
    engine.call("apply", json!({"revision":2,"edits":[
        {"op":"net_class","name":"fast","revision":2,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
            "trace_profile":{"revision":8,"layer":"L2","trace_width_mm":0.5,"tolerance_mm":0.05,"permissible_layers":["L2"]}}
    ]})).unwrap();
    let inspection = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":3,"against":2,"rule_trace":"signal-L2"}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspection["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        report["route_measurement_report"]["tracks"][0]["layer"],
        "L2"
    );
    assert_eq!(
        report["route_measurement_report"]["tracks"][0]["target_width_um"],
        500
    );
    assert_eq!(
        report["regional_trace_segments"][0]["policy_sources"]["profile"]["revision"],
        8
    );
    assert_eq!(
        report["regional_trace_segments"][0]["policy_sources"]["profile"]["layer"],
        "L2"
    );
    assert_eq!(
        report["trace_profile_revision_diff"]["metadata_only_tracks"][0]["track_id"],
        "signal-L2"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn regional_rule_probe_splits_a_straight_trace_without_changing_its_identity() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("trace-region.etch");
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"rule_region","id":"tight-band","polygon":[[8,2],[12,2],[12,8],[8,8]],"clearance_mm":0.6,"minimum_trace_width_mm":0.5},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[18,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1","R2.1"]},
            {"op":"net_class","name":"clock","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":0.6,"via_drill":0.3,
                "trace_profile":{"revision":1,"layer":"top","trace_width_mm":0.5,"tolerance_mm":0.1,"permissible_layers":["top"]}},
            {"op":"assign_net_class","net":"N","class":"clock"},
            {"op":"track","id":"T1","net":"N","side":"top","from":[2,5],"to":[18,5],"width":0.3}
        ]}))
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let report = engine
        .call(
            "inspect",
            json!({"view":"rules","rule_trace":"T1","rule_point":[10,5],"rule_layer":"top"}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(report["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let segments = report["regional_trace_segments"].as_array().unwrap();
    assert_eq!(segments.len(), 3, "{segments:?}");
    assert!(segments.iter().all(|segment| segment["track_id"] == "T1"));
    assert_eq!(segments[0]["from_um"], json!([2000, 5000]));
    assert_eq!(segments[0]["to_um"], json!([8000, 5000]));
    assert_eq!(segments[1]["region"], "tight-band");
    assert_eq!(segments[1]["clearance_um"], 600);
    assert_eq!(segments[1]["minimum_trace_width_um"], 500);
    assert_eq!(segments[1]["profile_target_width_um"], 500);
    assert_eq!(segments[1]["profile_tolerance_um"], 100);
    assert_eq!(segments[1]["profile_width_within_tolerance"], false);
    assert_eq!(
        segments[1]["policy_sources"]["profile"]["kind"],
        "net_class"
    );
    assert_eq!(segments[1]["policy_sources"]["profile"]["class"], "clock");
    assert_eq!(segments[1]["policy_sources"]["profile"]["layer"], "top");
    assert_eq!(
        segments[1]["policy_sources"]["regional_minimum_width"]["id"],
        "tight-band"
    );
    assert_eq!(
        segments[1]["policy_sources"]["clearance"]["region"],
        "tight-band"
    );
    assert_eq!(segments[1]["from_um"], json!([8000, 5000]));
    assert_eq!(segments[1]["to_um"], json!([12000, 5000]));
    assert_eq!(segments[2]["from_um"], json!([12000, 5000]));
    assert_eq!(segments[2]["to_um"], json!([18000, 5000]));
    let table = &report["portable_resolved_rules"];
    assert_eq!(table["schema_version"], 1);
    let region = table["regions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|region| region["id"] == "tight-band" && region["class"] == "default")
        .unwrap();
    assert_eq!(region["effective_trace_width_um"], 500);
    assert_eq!(region["effective_clearance_um"], 600);
    assert_eq!(
        report["regional_clearance"]["resolution"]["clearance_um"],
        600
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn regional_rule_probe_uses_analytic_arc_boundary_crossings() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("arc-region.etch");
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"rule_region","id":"upper-band","polygon":[[8,7],[12,7],[12,10],[8,10]],"clearance_mm":0.6},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,5],"rotation":0,"side":"top"},
            {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[18,5],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1","R2.1"]},
            {"op":"arc_track","id":"A1","net":"N","side":"top","from":[2,5],"mid":[10,9],"to":[18,5],"width":0.3}
        ]}))
        .unwrap();
    let report = engine
        .call("inspect", json!({"view":"rules","rule_trace":"A1"}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(report["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let segments = report["regional_trace_segments"].as_array().unwrap();
    assert_eq!(segments.len(), 3, "{segments:?}");
    assert_eq!(segments[0]["track_id"], "A1");
    assert_eq!(segments[1]["region"], "upper-band");
    assert!((segments[1]["from_um"][0].as_i64().unwrap() - 8000).abs() <= 1);
    assert!((segments[1]["from_um"][1].as_i64().unwrap() - 8798).abs() <= 1);
    assert!((segments[1]["to_um"][0].as_i64().unwrap() - 12000).abs() <= 1);
    assert!((segments[1]["to_um"][1].as_i64().unwrap() - 8798).abs() <= 1);
}

#[test]
fn regional_via_check_uses_only_layers_in_its_selected_span() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("via-region.etch");
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"set_copper_layers","inner":["L1","L2"]},
            {"op":"rule_region","id":"untraversed-L1","polygon":[[5,5],[15,5],[15,12],[5,12]],"layers":["L1"],"precedence":100,"minimum_via_diameter_mm":2.0,"minimum_via_drill_mm":0.5},
            {"op":"rule_region","id":"traversed-L2","polygon":[[5,5],[15,5],[15,12],[5,12]],"layers":["L2"],"precedence":20,"minimum_via_diameter_mm":1.0,"minimum_via_drill_mm":0.3},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[3,3],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1"]},
            {"op":"via","id":"V1","net":"N","at":[10,8],"diameter":0.8,"drill":0.3,"span":{"from":"L2","to":"bottom"}}
        ]}))
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let report = engine
        .call("inspect", json!({"view":"rules","rule_via":"V1"}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(report["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        report["regional_via_constraint"]["span_layers"],
        json!(["L2", "bottom"])
    );
    assert_eq!(
        report["regional_via_constraint"]["selected_region"],
        "traversed-L2"
    );
    assert_eq!(
        report["regional_via_constraint"]["minimum_diameter_um"],
        1000
    );
    assert_eq!(report["regional_via_constraint"]["diameter_ok"], false);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn regional_via_capture_restriction_checks_land_not_only_drill() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("via-capture-region.etch");
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,15]},
            {"op":"rule_region","id":"forbidden","polygon":[[8,2],[12,2],[12,12],[8,12]]},
            {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[3,3],"rotation":0,"side":"top"},
            {"op":"connect","net":"N","pads":["R1.1"]},
            {"op":"via","id":"V1","net":"N","at":[7,7],"diameter":2.0,"drill":0.3}
        ]}))
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let result = engine.call("apply", json!({"revision":1,"edits":[
        {"op":"rule_region","id":"forbidden","polygon":[[8,2],[12,2],[12,12],[8,12]],"forbid_via_capture":true}
    ]}));
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("capture land intersects restricted region")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn batch_rejects_a_track_in_a_regional_clearance_violation() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-adjustment.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"A1","part":"R-0805","library_revision":1,"at":[2,4],"rotation":0,"side":"top"},
        {"op":"place","id":"A2","part":"R-0805","library_revision":1,"at":[18,4],"rotation":0,"side":"top"},
        {"op":"place","id":"B1","part":"R-0805","library_revision":1,"at":[2,4.8],"rotation":0,"side":"top"},
        {"op":"place","id":"B2","part":"R-0805","library_revision":1,"at":[18,4.8],"rotation":0,"side":"top"},
        {"op":"connect","net":"N1","pads":["A1.1","A2.1"]},
        {"op":"connect","net":"N2","pads":["B1.1","B2.1"]},
        {"op":"track","id":"T1","net":"N1","side":"top","from":[4,4],"to":[16,4],"width":0.2},
        {"op":"track","id":"T0","net":"N1","side":"top","from":[4,3],"to":[4,4],"width":0.2},
        {"op":"track","id":"T3","net":"N1","side":"top","from":[16,4],"to":[16,5],"width":0.2},
        {"op":"track","id":"T2","net":"N2","side":"top","from":[4,4.8],"to":[16,4.8],"width":0.2}
    ]})).unwrap();
    let before = std::fs::read(&path).unwrap();
    let failed = engine.call("apply", json!({"revision":1,"edits":[
        {"op":"rule_region","id":"tight","polygon":[[1,3],[19,3],[19,5],[1,5]],"net":"N1","clearance_mm":0.8},
        {"op":"slide_track","track":"T1","offset_mm":0.1}
    ]}));
    let message = failed.unwrap_err().to_string();
    assert!(message.contains("regional clearance"), "{message}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn rules_report_lists_new_clearance_violations_against_a_prior_revision() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-rule-impact.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"A1","part":"R-0805","library_revision":1,"at":[2,4],"rotation":0,"side":"top"},
        {"op":"place","id":"A2","part":"R-0805","library_revision":1,"at":[18,4],"rotation":0,"side":"top"},
        {"op":"place","id":"B1","part":"R-0805","library_revision":1,"at":[2,4.8],"rotation":0,"side":"top"},
        {"op":"place","id":"B2","part":"R-0805","library_revision":1,"at":[18,4.8],"rotation":0,"side":"top"},
        {"op":"connect","net":"N1","pads":["A1.1","A2.1"]},
        {"op":"connect","net":"N2","pads":["B1.1","B2.1"]},
        {"op":"track","id":"T1","net":"N1","side":"top","from":[4,4],"to":[16,4],"width":0.2},
        {"op":"track","id":"T2","net":"N2","side":"top","from":[4,4.8],"to":[16,4.8],"width":0.2}
    ]})).unwrap();
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"rule_region","id":"tight","polygon":[[1,3],[19,3],[19,5],[1,5]],"net":"N1","clearance_mm":0.8}
    ]})).unwrap();
    let response = engine
        .call("inspect", json!({"view":"rules","revision":2,"against":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let impact = report["regional_hierarchy_impact"]["newly_violating_objects"]
        .as_array()
        .unwrap();
    assert!(
        impact
            .iter()
            .any(|item| item["track"] == "T1" && item["other"] == "track/T2"),
        "{impact:?}"
    );
    let finding = report["regional_clearance_violations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["track"] == "T1" && item["other"] == "track/T2")
        .unwrap();
    assert_eq!(finding["rule_id"], "tight");
    assert_eq!(finding["source_region"], "tight");
    assert_eq!(
        finding["overridden_rules"],
        json!(["board.default_clearance"])
    );
    assert_eq!(finding["at_um"], json!([10000, 4000]));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn rule_region_layer_scope_follows_reordering_and_blocks_removal() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-layer-scope.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_copper_layers","inner":["L1","L2"]},
        {"op":"rule_region","id":"plane-zone","polygon":[[2,2],[10,2],[10,8],[2,8]],"layers":["L1"],"clearance_mm":0.5}
    ]})).unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_copper_layers","inner":["L2","L1"]}
            ]}),
        )
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let failed = engine.call(
        "apply",
        json!({"revision":2,"edits":[
            {"op":"set_copper_layers","inner":["L2"]}
        ]}),
    );
    assert!(
        failed
            .unwrap_err()
            .to_string()
            .contains("referenced by a rule region")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let rules = engine
        .call("inspect", json!({"view":"rules","revision":2}))
        .unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(rules["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(
        report["rule_regions"]["plane-zone"]["layers"],
        json!(["L1"])
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn placement_route_and_rule_review_share_regional_width_resolution() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-route-review.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"rule_region","id":"wide-channel","polygon":[[0,0],[20,0],[20,12],[0,12]],"layers":["top"],"net":"N","minimum_trace_width_mm":0.5,"clearance_mm":0.3},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[2,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[18,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.1","B.1"]}
    ]})).unwrap();
    let routed = engine
        .call("apply", json!({"revision":1,"edits":[],"route":"route N"}))
        .unwrap();
    assert_eq!(routed["unresolved"], json!([]));
    let copper = engine
        .call("inspect", json!({"view":"copper","revision":2,"net":"N"}))
        .unwrap();
    let copper: Value =
        serde_json::from_slice(&std::fs::read(copper["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert!(
        copper["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["id"].as_str().unwrap().starts_with("track/"))
            .all(|item| item["diameter_um"].as_f64().unwrap() >= 500.0)
    );
    let rules = engine.call("inspect", json!({"view":"rules","revision":2,"rule_point":[10,5],"rule_layer":"top","rule_net":"N"})).unwrap();
    let rules: Value =
        serde_json::from_slice(&std::fs::read(rules["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(rules["nets"]["N"]["effective_route_trace_width_um"], 500);
    assert_eq!(
        rules["regional_clearance"]["resolution"]["selected_region"],
        "wide-channel"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn legacy_project_without_regional_rules_replays_homogeneous_routing() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let source = workspace.join("legacy-source.etch");
    let reopened = workspace.join("legacy-reopened.etch");
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    Engine::new(&source, None)
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let bytes = std::fs::read(&source).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("rule_regions"));
    std::fs::write(&reopened, &bytes).unwrap();
    let first = Engine::new(&source, None);
    let second = Engine::new(&reopened, None);
    let first_route = first
        .call("apply", json!({"revision":1,"edits":[],"route":"route"}))
        .unwrap();
    let second_route = second
        .call("apply", json!({"revision":1,"edits":[],"route":"route"}))
        .unwrap();
    assert_eq!(first_route["unresolved"], second_route["unresolved"]);
    let first_copper = first
        .call("inspect", json!({"view":"copper","revision":2}))
        .unwrap();
    let second_copper = second
        .call("inspect", json!({"view":"copper","revision":2}))
        .unwrap();
    let first_report: Value =
        serde_json::from_slice(&std::fs::read(first_copper["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let second_report: Value =
        serde_json::from_slice(&std::fs::read(second_copper["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(first_report["objects"], second_report["objects"]);
    let rules = first
        .call("inspect", json!({"view":"rules","revision":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(rules["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["portable_resolved_rules"]["regions"], json!([]));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn named_dielectric_material_records_persist_with_source_metadata() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("materials.etch");
    let engine = Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},
                {"op":"set_copper_thicknesses","layers":[
                    {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
                ]}
            ]}),
        )
        .unwrap();
    let before = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert!(
        before["physical_stackup"]["materials"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_dielectric_material","id":"FR4-STD","name":"Standard FR-4","source":"Local fabrication datasheet","source_revision":"2026-04"}
    ]})).unwrap();
    let reopened = Engine::new(&path, None);
    let report = reopened
        .call("inspect", json!({"view":"stackup","revision":2}))
        .unwrap();
    assert_eq!(
        report["physical_stackup"]["materials"]["FR4-STD"]["name"],
        "Standard FR-4"
    );
    assert_eq!(
        report["physical_stackup"]["materials"]["FR4-STD"]["source"],
        "Local fabrication datasheet"
    );
    assert_eq!(
        report["physical_stackup"]["materials"]["FR4-STD"]["source_revision"],
        "2026-04"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn dielectric_intervals_bind_materials_and_keep_ids_when_layers_reorder() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("dielectric-identities.etch");
    let engine = Engine::new(&path, None);
    let original = json!({"op":"set_physical_stackup","inner":["L1","L2"],
        "copper":[
            {"layer":"top","thickness_mm":0.035},{"layer":"L1","thickness_mm":0.035},
            {"layer":"L2","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
        "materials":{"FR4":{"name":"Standard FR-4","source":"Local process card","source_revision":"A"}},
        "dielectrics":[
            {"id":"upper-core","upper":"top","lower":"L1","thickness_mm":0.48,"material_id":"FR4"},
            {"id":"middle-core","upper":"L1","lower":"L2","thickness_mm":0.48,"material_id":"FR4"},
            {"id":"lower-prepreg","upper":"L2","lower":"bottom","thickness_mm":0.5,"material_id":"FR4"}],
        "thickness_mm":1.6});
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},original
            ]}),
        )
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let removal = engine.call(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"remove_dielectric_material","id":"FR4"}
        ]}),
    );
    assert!(
        removal
            .unwrap_err()
            .to_string()
            .contains("while a dielectric interval references it")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_physical_stackup","inner":["L2","L1"],
            "copper":[
                {"layer":"top","thickness_mm":0.035},{"layer":"L2","thickness_mm":0.035},
                {"layer":"L1","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"FR4":{"name":"Standard FR-4","source":"Local process card","source_revision":"A"}},
            "dielectrics":[
                {"id":"upper-core","upper":"top","lower":"L2","thickness_mm":0.48,"material_id":"FR4"},
                {"id":"middle-core","upper":"L2","lower":"L1","thickness_mm":0.48,"material_id":"FR4"},
                {"id":"lower-prepreg","upper":"L1","lower":"bottom","thickness_mm":0.5,"material_id":"FR4"}],
            "thickness_mm":1.6}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":2}))
        .unwrap();
    let intervals = report["physical_stackup"]["dielectrics"]
        .as_array()
        .unwrap();
    assert_eq!(
        intervals
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["upper-core", "middle-core", "lower-prepreg"]
    );
    assert!(intervals.iter().all(|item| item["material_id"] == "FR4"));
    assert_eq!(intervals[1]["upper"], "L2");
    assert_eq!(intervals[1]["lower"], "L1");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn dielectric_loss_tangent_round_trips_as_parts_per_million_and_is_bounded() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("dielectric-loss.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,
                "relative_permittivity":4.2,"loss_tangent":0.02}],
            "thickness_mm":1.6}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    let interval = &report["physical_stackup"]["dielectrics"][0];
    assert_eq!(interval["thickness_um"], 1530);
    assert_eq!(interval["relative_permittivity_milli"], 4200);
    assert_eq!(interval["loss_tangent_ppm"], 20000);
    let before = std::fs::read(&path).unwrap();
    let rejected = engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_dielectrics","intervals":[{"upper":"top","lower":"bottom","thickness_mm":1.53,"loss_tangent":0.2}]}
    ]}));
    assert!(rejected.unwrap_err().to_string().contains("loss tangent"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn dielectric_material_measurements_keep_distinct_frequency_contexts() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("material-frequency.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_copper_thicknesses","layers":[
            {"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}
        ]},
        {"op":"set_dielectric_material","id":"FR4","name":"FR-4","source":"Material test sheet",
            "measurements":[
                {"frequency_hz":1000000,"relative_permittivity":4.5,"loss_tangent":0.02},
                {"frequency_hz":1000000000,"relative_permittivity":4.1,"loss_tangent":0.025}
            ]}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    let report: Value = report;
    let measurements = report["physical_stackup"]["materials"]["FR4"]["measurements"]
        .as_array()
        .unwrap();
    assert_eq!(measurements[0]["frequency_hz"], 1000000);
    assert_eq!(measurements[0]["relative_permittivity_milli"], 4500);
    assert_eq!(measurements[1]["frequency_hz"], 1000000000);
    assert_eq!(measurements[1]["relative_permittivity_milli"], 4100);
    assert_ne!(
        measurements[0]["frequency_hz"],
        measurements[1]["frequency_hz"]
    );
    let before = std::fs::read(&path).unwrap();
    let duplicate = engine.call(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"set_dielectric_material","id":"FR4","name":"FR-4","source":"Material test sheet",
                "measurements":[
                    {"frequency_hz":1000000,"relative_permittivity":4.5},
                    {"frequency_hz":1000000,"relative_permittivity":4.1}
                ]}
        ]}),
    );
    assert!(
        duplicate
            .unwrap_err()
            .to_string()
            .contains("frequencies must be unique")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn nominal_and_guaranteed_dielectric_thicknesses_are_distinct() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("dielectric-tolerances.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"bottom","thickness_mm":1.53,
                "guaranteed_min_thickness_mm":1.5,"guaranteed_max_thickness_mm":1.56}],
            "thickness_mm":1.6}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    let report: Value = report;
    let interval = &report["physical_stackup"]["dielectrics"][0];
    assert_eq!(interval["thickness_um"], 1530);
    assert_eq!(interval["guaranteed_min_thickness_um"], 1500);
    assert_eq!(interval["guaranteed_max_thickness_um"], 1560);
    let before = std::fs::read(&path).unwrap();
    let invalid = engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_dielectrics","intervals":[{"upper":"top","lower":"bottom","thickness_mm":1.53,
            "guaranteed_min_thickness_mm":1.54,"guaranteed_max_thickness_mm":1.56}]}
    ]}));
    assert!(
        invalid
            .unwrap_err()
            .to_string()
            .contains("guaranteed thickness")
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn copper_foil_and_finished_thicknesses_round_trip_separately() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("copper-foil-finished.etch");
    let engine = Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,12]},
                {"op":"set_copper_thicknesses","layers":[
                    {"layer":"top","foil_thickness_mm":0.018,"thickness_mm":0.035},
                    {"layer":"bottom","thickness_mm":0.035}
                ]}
            ]}),
        )
        .unwrap();
    let reopened = Engine::new(&path, None);
    let stackup = reopened
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(stackup["physical_stackup"]["copper_um"]["top"], 35);
    assert_eq!(stackup["physical_stackup"]["foil_um"]["top"], 18);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cross_section_preview_uses_the_selected_material_record() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-material-preview.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"FR4":{"name":"Standard FR-4","source":"Fabricator datasheet"}},
            "dielectrics":[{"id":"core-main","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"FR4"}],
            "thickness_mm":1.6}
    ]})).unwrap();
    let preview = engine
        .call("export", json!({"revision":1,"format":"stackup_svg"}))
        .unwrap();
    let svg = std::fs::read_to_string(preview["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("Standard FR-4 · FR4 · 1530 µm"), "{svg}");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn board_thickness_tolerance_allows_rounding_but_rejects_larger_mismatches() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-thickness-tolerance.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_board_thickness","thickness_mm":1.6},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.532}],
            "thickness_mm":1.6,"thickness_tolerance_mm":0.003}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(report["physical_stackup"]["thickness_tolerance_um"], 3);

    let rejected = engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.537}],
            "thickness_mm":1.6,"thickness_tolerance_mm":0.003}
    ]}));
    assert!(rejected.is_err());
    let unchanged = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(
        unchanged["physical_stackup"]["dielectrics"][0]["thickness_um"],
        1532
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fabrication_profile_defaults_yield_to_explicit_project_values() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-fabrication-profile.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_board_thickness","thickness_mm":1.6},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"CUSTOM":{"name":"Explicit laminate","source":"Project specification"}},
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.529,"material_id":"CUSTOM"}],
            "thickness_mm":1.6,"fabrication_profile":"prototype"}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(
        report["physical_stackup"]["fabrication_profile"],
        "prototype"
    );
    assert_eq!(report["physical_stackup"]["fabrication_profile_version"], 1);
    assert_eq!(report["physical_stackup"]["thickness_tolerance_um"], 5);
    assert_eq!(
        report["physical_stackup"]["missing_material_facts"]["CUSTOM"],
        json!(["relative_permittivity", "loss_tangent"])
    );
    assert_eq!(
        report["physical_stackup"]["materials"]["CUSTOM"]["name"],
        "Explicit laminate"
    );
    let reopened = Engine::new(&path, None)
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(
        reopened["physical_stackup"]["fabrication_profile_version"],
        1
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fabrication_profile_enforces_via_drill_and_pad_ranges() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-via-capability.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[18,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"GND","pads":["R1.1","R2.1"]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53}],
            "thickness_mm":1.6,"fabrication_profile":"prototype"},
        {"op":"via","id":"V1","net":"GND","at":[5,5],"diameter":0.6,"drill":0.3}
    ]})).unwrap();
    let rejected = engine.call(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"via","id":"V2","net":"GND","at":[8,5],"diameter":0.6,"drill":0.6}
        ]}),
    );
    assert!(rejected.is_err());
    let report = engine
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(
        report["physical_stackup"]["via_capability_um"]["drill_min_um"],
        200
    );
    assert_eq!(
        report["physical_stackup"]["via_capability_um"]["pad_max_um"],
        1200
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn alternate_fabrication_profile_preview_does_not_replace_saved_stackup() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-alternative-profile.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"CUSTOM":{"name":"Project laminate","source":"Local specification"}},
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"CUSTOM"}],
            "thickness_mm":1.6}
    ]})).unwrap();
    let preview = engine
        .call(
            "inspect",
            json!({"view":"stackup","revision":1,"alternative_profile":"prototype"}),
        )
        .unwrap();
    assert_eq!(
        preview["alternative_profile_preview"]["thickness_tolerance_um"],
        5
    );
    assert_eq!(
        preview["alternative_profile_preview"]["saved_materials_unchanged"]["CUSTOM"]["name"],
        "Project laminate"
    );
    let saved = Engine::new(&path, None)
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert!(saved["physical_stackup"]["fabrication_profile"].is_null());
    assert_eq!(
        saved["physical_stackup"]["materials"]["CUSTOM"]["name"],
        "Project laminate"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn stackup_revision_comparison_classifies_layer_interval_and_material_changes() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-revision-comparison.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"M":{"name":"Material one","source":"Spec"}},
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53,"material_id":"M"}],"thickness_mm":1.6}
    ]})).unwrap();
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.04},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"M":{"name":"Material two","source":"Spec"}},
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.525,"material_id":"M"}],"thickness_mm":1.6}
    ]})).unwrap();
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"stackup","revision":2,"stackup_against":1}),
        )
        .unwrap();
    assert_eq!(
        report["revision_comparison"]["changed_copper_layers"][0],
        "top"
    );
    assert_eq!(
        report["revision_comparison"]["changed_dielectric_intervals"][0],
        "core"
    );
    assert_eq!(
        report["revision_comparison"]["changed_material_records"][0],
        "M"
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fabrication_profile_rejects_a_mismatched_copper_layer_schema() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stackup-profile-layer-schema.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":["L2"],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"L2","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"upper":"top","lower":"L2","thickness_mm":0.8},{"upper":"L2","lower":"bottom","thickness_mm":0.712}],
            "thickness_mm":1.6,"fabrication_profile":"prototype"}
    ]})).unwrap_err();
    assert!(
        engine
            .call("inspect", json!({"view":"stackup","revision":0}))
            .is_ok()
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn multilayer_stackup_provenance_and_tolerances_survive_backup_restore() {
    use serde_json::json;
    use std::process::Command;
    let workspace = cli_path_workspace();
    let source = workspace.join("multilayer-stackup.etch");
    let backup_dir = workspace.join("backup");
    let backup = backup_dir.join("backup-r1.zip");
    let restored = workspace.join("multilayer-stackup-restored.etch");
    Engine::new(&source, None).call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[40,30]},
        {"op":"set_physical_stackup","inner":["L2","L3"],
            "copper":[{"layer":"top","thickness_mm":0.035,"foil_thickness_mm":0.018},{"layer":"L2","thickness_mm":0.018},{"layer":"L3","thickness_mm":0.018},{"layer":"bottom","thickness_mm":0.035}],
            "materials":{"CORE":{"name":"Documented core","source":"Process card","source_revision":"R7"}},
            "dielectrics":[{"id":"upper-prepreg","upper":"top","lower":"L2","thickness_mm":0.5,"material_id":"CORE","guaranteed_min_thickness_mm":0.48,"guaranteed_max_thickness_mm":0.52},{"id":"core-main","upper":"L2","lower":"L3","thickness_mm":0.5,"material_id":"CORE","guaranteed_min_thickness_mm":0.49,"guaranteed_max_thickness_mm":0.51},{"id":"lower-prepreg","upper":"L3","lower":"bottom","thickness_mm":0.494,"material_id":"CORE","guaranteed_min_thickness_mm":0.48,"guaranteed_max_thickness_mm":0.52}],
            "thickness_mm":1.6,"thickness_tolerance_mm":0.002}
        ,{"op":"set_dielectric_material","id":"CORE","name":"Documented core","source":"Process card","source_revision":"R7","measurements":[{"frequency_hz":1000000000,"relative_permittivity":4.2,"loss_tangent":0.018}]}
    ]})).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "tx",
            source.to_str().unwrap(),
            "backup",
            backup_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "tx",
            restored.to_str().unwrap(),
            "restore-backup",
            backup.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    with_project(&source, false, |original| {
        with_project(&restored, false, |copy| {
            assert_eq!(copy.board(copy.head())?, original.board(original.head())?);
            Ok(())
        })
    })
    .unwrap();
    let report = Engine::new(&restored, None)
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(report["physical_stackup"]["thickness_tolerance_um"], 2);
    assert_eq!(
        report["physical_stackup"]["materials"]["CORE"]["source_revision"],
        "R7"
    );
    assert_eq!(
        report["physical_stackup"]["dielectrics"][1]["guaranteed_min_thickness_um"],
        490
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn plane_findings_survive_backup_restore_and_named_layer_reordering() {
    use serde_json::json;
    use std::process::Command;
    let workspace = cli_path_workspace();
    let source = workspace.join("planes.etch");
    let backup_dir = workspace.join("backup");
    let backup = backup_dir.join("backup-r1.zip");
    let restored = workspace.join("planes-restored.etch");
    let engine = Engine::new(&source, None);
    engine
        .call("apply", json!({"revision":0,"edits":[
            {"op":"outline","min":[0,0],"max":[20,12]},
            {"op":"set_physical_stackup","inner":["L2","L3"],
                "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"L2","thickness_mm":0.035},{"layer":"L3","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
                "dielectrics":[{"upper":"top","lower":"L2","thickness_mm":0.5},{"upper":"L2","lower":"L3","thickness_mm":0.5},{"upper":"L3","lower":"bottom","thickness_mm":0.46}]},
            {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"RETURN","pads":["P.POS"]},
            {"op":"connect","net":"SIGNAL","pads":["P.GND"]},
            {"op":"copper_pour","id":"return-l2","net":"RETURN","layer":"L2","min":[1,1],"max":[18,10],"cutouts":[[[9.5,1.5],[10.5,1.5],[10.5,9.5],[9.5,9.5]]],"connection":"solid"},
            {"op":"track","id":"TRACE","net":"SIGNAL","side":"top","from":[8,7],"to":[15,7],"width":0.25},
            {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-l2","net":"RETURN"}]}
        ]})).unwrap();
    let before = engine
        .call("inspect", json!({"revision":1,"view":"dfm"}))
        .unwrap();
    let backup_result = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "tx",
            source.to_str().unwrap(),
            "backup",
            backup_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        backup_result.status.success(),
        "{}",
        String::from_utf8_lossy(&backup_result.stderr)
    );
    let restore_result = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "tx",
            restored.to_str().unwrap(),
            "restore-backup",
            backup.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        restore_result.status.success(),
        "{}",
        String::from_utf8_lossy(&restore_result.stderr)
    );
    let restored_engine = Engine::new(&restored, None);
    restored_engine
        .call("apply", json!({"revision":1,"edits":[
            {"op":"set_physical_stackup","inner":["L3","L2"],
                "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"L3","thickness_mm":0.035},{"layer":"L2","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
                "dielectrics":[{"upper":"top","lower":"L3","thickness_mm":0.5},{"upper":"L3","lower":"L2","thickness_mm":0.5},{"upper":"L2","lower":"bottom","thickness_mm":0.46}]},
            {"op":"set_reference_planes","references":[{"signal_layer":"top","pour":"return-l2","net":"RETURN"}]}
        ]})).unwrap();
    let after = restored_engine
        .call("inspect", json!({"revision":2,"view":"dfm"}))
        .unwrap();
    assert_eq!(
        before["reference_planes"]["TRACE"],
        after["reference_planes"]["TRACE"]
    );
}

#[test]
fn stackup_without_material_records_still_reopens_exports_and_runs_drc() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("legacy-stackup-no-materials.etch");
    let engine = Engine::new(&path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_physical_stackup","inner":[],
            "copper":[{"layer":"top","thickness_mm":0.035},{"layer":"bottom","thickness_mm":0.035}],
            "dielectrics":[{"id":"core","upper":"top","lower":"bottom","thickness_mm":1.53}],"thickness_mm":1.6}
    ]})).unwrap();
    let reopened = Engine::new(&path, None);
    let stackup = reopened
        .call("inspect", json!({"view":"stackup","revision":1}))
        .unwrap();
    assert_eq!(stackup["physical_stackup"]["copper_um"]["top"], 35);
    assert!(
        stackup["physical_stackup"]["materials"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    let exported = reopened
        .call("export", json!({"revision":1,"format":"kicad_pcb"}))
        .unwrap();
    assert!(std::path::Path::new(exported["kicad_pcb"].as_str().unwrap()).is_file());
    let drc = reopened.call("inspect", json!({"revision":1})).unwrap();
    assert!(drc["ok"].is_boolean());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_artifacts_are_project_relative_across_working_directories() {
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let config = workspace.join("config");
    let design = workspace.join("design");
    let sibling = workspace.join("sibling");
    for path in [&config, &design, &sibling] {
        std::fs::create_dir(path).unwrap();
    }
    let descriptor = config.join("project.json");
    std::fs::write(
        &descriptor,
        json!({"version":1,"project":"../design/board.etch","artifacts":"output/images"})
            .to_string(),
    )
    .unwrap();
    let edits = workspace.join("edits.json");
    std::fs::write(
        &edits,
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = Command::new(bin)
        .current_dir(&config)
        .args(["apply", "--workspace", "project.json", "0"])
        .arg(&edits)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );

    let export = |cwd: &Path, prefix: &[&str], descriptor: &str, destination: Option<&str>| {
        let mut command = Command::new(bin);
        command
            .current_dir(cwd)
            .args(prefix)
            .args(["export", "--workspace", descriptor, "1"]);
        command.args(destination).arg("--svg");
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        PathBuf::from(report["svg"].as_str().unwrap())
            .canonicalize()
            .unwrap()
    };
    let first = export(&config, &[], "project.json", None);
    let second = export(&sibling, &[], "../config/project.json", None);
    assert_eq!(first, second);
    assert_eq!(
        first,
        design
            .join("output/images/board-r1.svg")
            .canonicalize()
            .unwrap()
    );
    let named = export(
        &sibling,
        &["--artifact-dir", "named"],
        "../config/project.json",
        None,
    );
    let positional = export(&sibling, &[], "../config/project.json", Some("positional"));
    assert_eq!(
        named,
        sibling.join("named/board-r1.svg").canonicalize().unwrap()
    );
    assert_eq!(
        positional,
        sibling
            .join("positional/board-r1.svg")
            .canonicalize()
            .unwrap()
    );
    assert!(!sibling.join("output").exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_reports_both_duplicate_catalog_registrations_before_opening_the_project() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let descriptor = workspace.join("project.json");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_etchline"))
            .args(["inspect", "--workspace"])
            .arg(&descriptor)
            .args(["--help-topic", "capabilities"])
            .output()
            .unwrap()
    };
    let mut config = json!({"version":1,"project":"board.etch","catalogs":[
        {"name":"parts","path":"parts.json"},{"name":"parts","path":"other.json"}
    ]});
    std::fs::write(&descriptor, config.to_string()).unwrap();
    let rejected = run();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    let error: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(error["code"], "conflicting_options");
    assert_eq!(error["field"], "workspace");
    assert_eq!(
        error["paths"],
        json!(["/catalogs/0/name", "/catalogs/1/name"])
    );
    assert_eq!(error["details"]["descriptor"], json!(descriptor));
    assert_eq!(error["details"]["name"], "parts");
    assert_eq!(error["details"]["entries"], json!([0, 1]));
    config["catalogs"][1]["name"] = json!("spares");
    std::fs::write(&descriptor, config.to_string()).unwrap();
    let accepted = run();
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&accepted.stdout).unwrap()["help"]["catalogs"]["configured"],
        true
    );
    assert_eq!(std::fs::read_dir(&workspace).unwrap().count(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_configuration_reports_descriptor_flag_and_builtin_sources() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    std::fs::write(
        workspace.join("project.json"),
        json!({
            "version":1,"project":"board.etch","artifacts":"declared",
            "catalogs":[{"name":"parts","path":"parts.json"}]
        })
        .to_string(),
    )
    .unwrap();
    let config = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(args)
            .arg("--workspace-config")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let descriptor = config(&["inspect", "--workspace", "project.json"]);
    assert_eq!(
        descriptor["descriptor"],
        json!(workspace.join("project.json"))
    );
    assert_eq!(
        descriptor["project"],
        json!({"path":workspace.join("board.etch"),"source":"descriptor"})
    );
    assert_eq!(
        descriptor["artifacts"],
        json!({"path":workspace.join("declared"),"source":"descriptor"})
    );
    assert_eq!(descriptor["catalogs"]["entries"][0]["name"], "parts");
    assert_eq!(descriptor["catalogs"]["source"], "descriptor");

    let explicit = config(&[
        "--artifact-dir",
        "chosen",
        "--catalog",
        "alternate.json",
        "inspect",
        "--workspace",
        "project.json",
    ]);
    assert_eq!(
        explicit["artifacts"],
        json!({"path":workspace.join("chosen"),"source":"flag"})
    );
    assert_eq!(
        explicit["overridden_artifact_directory"],
        json!({"path":workspace.join("declared"),"source":"descriptor"})
    );
    assert_eq!(
        explicit["catalogs"],
        json!({"entries":[{"path":workspace.join("alternate.json")}],"source":"flag"})
    );

    let built_in = config(&["inspect", "board.etch"]);
    assert_eq!(built_in["project"]["source"], "argument");
    assert_eq!(
        built_in["artifacts"],
        json!({"path":workspace.join("board.etch.artifacts"),"source":"built_in"})
    );
    assert_eq!(
        built_in["catalogs"],
        json!({"entries":[],"source":"built_in"})
    );
    assert_eq!(std::fs::read_dir(&workspace).unwrap().count(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_preflight_collects_missing_required_and_optional_inputs_without_writes() {
    use serde_json::{Value, json};
    use std::path::Path;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let config = workspace.join("config");
    let sibling = workspace.join("sibling");
    for path in [&config, &sibling] {
        std::fs::create_dir(path).unwrap();
    }
    std::fs::write(
        config.join("project.json"),
        json!({
            "version":1,"project":"board.etch","artifacts":"artifacts",
            "catalogs":[{"name":"inventory","path":"catalog.json"}],
            "inputs":[{"role":"footprint","path":"footprint.kicad_mod"},
                {"role":"preview_image","path":"render.png","required":false}]
        })
        .to_string(),
    )
    .unwrap();
    let check = || {
        let report = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&sibling)
            .args([
                "inspect",
                "--workspace",
                "../config/project.json",
                "--workspace-check",
            ])
            .output()
            .unwrap();
        assert!(
            report.status.success(),
            "{}",
            String::from_utf8_lossy(&report.stderr)
        );
        serde_json::from_slice::<Value>(&report.stdout).unwrap()
    };
    let report = check();
    assert_eq!(report["ready"], false);
    let unresolved = report["unresolved"].as_array().unwrap();
    for (issue, (role, name, required)) in unresolved.iter().zip([
        ("project", "board.etch", true),
        ("inventory", "catalog.json", true),
        ("footprint", "footprint.kicad_mod", true),
        ("preview_image", "render.png", false),
    ]) {
        assert_eq!(issue["role"], role);
        assert_eq!(issue["required"], required);
        assert_eq!(issue["status"], "missing");
        assert!(
            Path::new(issue["path"].as_str().unwrap()).ends_with(Path::new("config").join(name))
        );
    }
    assert_eq!(unresolved.len(), 4);
    assert_eq!(std::fs::read_dir(&config).unwrap().count(), 1);
    for name in ["board.etch", "catalog.json", "footprint.kicad_mod"] {
        std::fs::write(config.join(name), "").unwrap();
    }
    let ready = check();
    assert_eq!(ready["ready"], true);
    assert_eq!(ready["unresolved"].as_array().unwrap().len(), 1);
    assert_eq!(ready["unresolved"][0]["role"], "preview_image");
    assert!(!config.join("artifacts").exists());
    assert!(!config.join("board.etch.lock").exists());
    assert!(!config.join("catalog.json.lock").exists());
    assert_eq!(std::fs::read_dir(&sibling).unwrap().count(), 0);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_resolves_named_artifact_roles_after_relocation() {
    use serde_json::{Value, json};
    use std::path::Path;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let original = workspace.join("original");
    let relocated = workspace.join("relocated");
    std::fs::create_dir_all(original.join("design")).unwrap();
    std::fs::write(
        original.join("project.json"),
        json!({
            "version":1,"project":"design/board.etch","artifacts":"deliverables",
            "artifact_roles":{"overview":"board-r1.svg","checks":"drc-r1.json"}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        original.join("edits.json"),
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let run = |root: &Path, command: &str, rest: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(root)
            .arg(command)
            .args(["--workspace", "project.json"])
            .args(rest)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(&original, "apply", &["0", "edits.json"]);
    run(&original, "export", &["1", "--svg"]);
    run(&original, "inspect", &["1"]);
    let before = run(&original, "inspect", &["--workspace-artifacts"]);
    let content = |roles: &Value, role: &str| {
        std::fs::read(roles["roles"][role]["path"].as_str().unwrap()).unwrap()
    };
    let overview = content(&before, "overview");
    let checks = content(&before, "checks");
    std::fs::rename(&original, &relocated).unwrap();
    let after = run(&relocated, "inspect", &["--workspace-artifacts"]);
    for (role, file) in [("overview", "board-r1.svg"), ("checks", "drc-r1.json")] {
        assert_eq!(after["roles"][role]["relative"], file);
        assert_eq!(after["roles"][role]["present"], true);
        assert_eq!(
            after["roles"][role]["path"],
            json!(relocated.join("design/deliverables").join(file))
        );
    }
    assert_eq!(content(&after, "overview"), overview);
    assert_eq!(content(&after, "checks"), checks);
    assert!(!original.exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_publishes_an_export_group_and_returns_final_paths() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let project = workspace.join("board.etch");
    let group = workspace.join("release");
    let edits = workspace.join("edits.json");
    std::fs::write(
        &edits,
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(edits)
        .output()
        .unwrap();
    assert!(applied.status.success());
    let output = Command::new(bin)
        .arg("--publish-dir")
        .arg(&group)
        .arg("export")
        .arg(&project)
        .arg("1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        response["publication"],
        json!(group.canonicalize().unwrap())
    );
    for (role, file) in [("png", "board-r1.png"), ("native", "board-r1.etch")] {
        let path = group.join(file).canonicalize().unwrap();
        assert_eq!(response[role], json!(path));
        assert!(path.is_file());
    }
    assert!(!workspace.join("board.etch.artifacts").exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn concurrent_workspace_publications_produce_one_complete_manifest() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::process::Command;
    use std::sync::Barrier;

    let workspace = cli_path_workspace();
    let project = workspace.join("board.etch");
    let group = workspace.join("shared");
    let edits = workspace.join("edits.json");
    std::fs::write(
        &edits,
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(edits)
        .output()
        .unwrap();
    assert!(applied.status.success());
    let ready = &Barrier::new(2);
    let group_path = &group;
    let project_path = &project;
    let results = std::thread::scope(|scope| {
        [(), ()]
            .map(|()| {
                scope.spawn(move || {
                    ready.wait();
                    Command::new(bin)
                        .arg("--publish-dir")
                        .arg(group_path)
                        .arg("export")
                        .arg(project_path)
                        .arg("1")
                        .output()
                        .unwrap()
                })
            })
            .map(|worker| worker.join().unwrap())
    });
    let success = results
        .iter()
        .find(|output| output.status.success())
        .unwrap();
    let failure = results
        .iter()
        .find(|output| !output.status.success())
        .unwrap();
    let error: Value = serde_json::from_slice(&failure.stderr).unwrap();
    assert_eq!(error["code"], "publication_conflict");
    let report: Value = serde_json::from_slice(&success.stdout).unwrap();
    assert_eq!(
        report["publication_manifest"],
        json!(
            group
                .join("publication-manifest.json")
                .canonicalize()
                .unwrap()
        )
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(group.join("publication-manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["source_revision"], 1);
    let members = manifest["members"].as_object().unwrap();
    assert_eq!(members.len(), 2);
    for (name, claim) in members {
        let bytes = std::fs::read(group.join(name)).unwrap();
        assert_eq!(claim["bytes"], bytes.len());
        assert_eq!(claim["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    }
    assert_eq!(
        std::fs::read_dir(&group).unwrap().count(),
        members.len() + 1
    );
    assert!(!std::fs::read_dir(&workspace).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".etchline-stage-")
    }));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn publication_reserves_every_expected_filename_before_exporting() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let project = workspace.join("board.etch");
    let group = workspace.join("release");
    let edits = workspace.join("edits.json");
    std::fs::write(
        &edits,
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = Command::new(bin)
        .arg("apply")
        .arg(&project)
        .arg("0")
        .arg(edits)
        .output()
        .unwrap();
    assert!(applied.status.success());
    let run = |members: &[&str], revision: &str| {
        let mut command = Command::new(bin);
        command.arg("--publish-dir").arg(&group);
        for member in members {
            command.arg("--expect-member").arg(member);
        }
        command
            .arg("export")
            .arg(&project)
            .arg(revision)
            .output()
            .unwrap()
    };
    let failed = run(&["board-r1.png", "../escape.etch"], "999");
    assert!(!failed.status.success());
    let error: Value = serde_json::from_slice(&failed.stderr).unwrap();
    assert_eq!(error["field"], "publication_members");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("Invalid publication filename")
    );
    assert!(!group.exists());
    assert!(!workspace.join("escape.etch").exists());
    assert!(!std::fs::read_dir(&workspace).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".etchline-stage-")
    }));

    let missing = run(&["board-r1.png", "missing.etch"], "1");
    assert!(!missing.status.success());
    assert!(!group.exists());
    let success = run(&["board-r1.png", "board-r1.etch"], "1");
    assert!(
        success.status.success(),
        "{}",
        String::from_utf8_lossy(&success.stderr)
    );
    assert!(group.join("board-r1.png").is_file());
    assert!(group.join("board-r1.etch").is_file());
    assert!(!group.join(".reservation").exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_can_replace_a_verified_publication_with_a_new_revision() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let project = workspace.join("board.etch");
    let group = workspace.join("published");
    let edits = workspace.join("edits.json");
    let bin = env!("CARGO_BIN_EXE_etchline");
    let write = |revision: &str, changes: Value| {
        std::fs::write(&edits, changes.to_string()).unwrap();
        let output = Command::new(bin)
            .arg("apply")
            .arg(&project)
            .arg(revision)
            .arg(&edits)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let publish = |revision: &str, replace: bool| {
        let mut command = Command::new(bin);
        command.arg("--publish-dir").arg(&group);
        if replace {
            command.arg("--replace-publication");
        }
        command
            .arg("export")
            .arg(&project)
            .arg(revision)
            .arg("--svg")
            .output()
            .unwrap()
    };
    write("0", json!([{"op":"outline","min":[0,0],"max":[20,15]}]));
    assert!(publish("1", false).status.success());
    let original = std::fs::read(group.join("board-r1.svg")).unwrap();
    write(
        "1",
        json!([{"op":"set_board_thickness","thickness_mm":2.0}]),
    );
    assert!(!publish("999", true).status.success());
    assert_eq!(std::fs::read(group.join("board-r1.svg")).unwrap(), original);
    let replaced = publish("2", true);
    assert!(
        replaced.status.success(),
        "{}",
        String::from_utf8_lossy(&replaced.stderr)
    );
    assert!(!group.join("board-r1.svg").exists());
    assert!(group.join("board-r2.svg").is_file());
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(group.join("publication-manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["source_revision"], 2);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn project_relative_report_reference_resolves_after_automation_moves_the_workspace() {
    use serde_json::{Value, json};
    use std::path::Path;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let original = workspace.join("original");
    let relocated = workspace.join("relocated");
    std::fs::create_dir(&original).unwrap();
    std::fs::write(
        original.join("project.json"),
        json!({
            "version":1,"project":"board.etch","artifacts":"reports"
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        original.join("request.json"),
        json!({"relative_reports":true,"view":"board"}).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let report = Command::new(bin)
        .current_dir(&original)
        .args([
            "inspect",
            "--workspace",
            "project.json",
            "--request",
            "request.json",
        ])
        .output()
        .unwrap();
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let report: Value = serde_json::from_slice(&report.stdout).unwrap();
    let reference = &report["report_ref"];
    assert_eq!(reference["base"], "project_directory");
    assert_eq!(
        std::path::PathBuf::from(reference["path"].as_str().unwrap()),
        Path::new("reports").join("drc-r0.json")
    );
    let data = std::fs::read(report["report"].as_str().unwrap()).unwrap();
    std::fs::write(original.join("reference.json"), reference.to_string()).unwrap();
    std::fs::rename(&original, &relocated).unwrap();

    let output = Command::new(bin)
        .current_dir(&relocated)
        .args([
            "inspect",
            "--workspace",
            "project.json",
            "--resolve-report",
            "reference.json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let resolved: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(resolved["exists"], true);
    assert_eq!(
        resolved["path"],
        json!(
            relocated
                .canonicalize()
                .unwrap()
                .join("reports/drc-r0.json")
        )
    );
    assert_eq!(
        std::fs::read(resolved["path"].as_str().unwrap()).unwrap(),
        data
    );
    assert!(!original.exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_managed_scan_excludes_unregistered_operator_outputs() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let artifacts = workspace.join("artifacts");
    let group = artifacts.join("release");
    std::fs::create_dir(&artifacts).unwrap();
    std::fs::create_dir(artifacts.join("operator")).unwrap();
    std::fs::write(artifacts.join("notes.txt"), "local meeting notes").unwrap();
    std::fs::write(artifacts.join("operator/board-r1.svg"), "unmanaged svg").unwrap();
    std::fs::write(artifacts.join("review.txt"), "declared review").unwrap();
    std::fs::write(
        workspace.join("project.json"),
        json!({
            "version":1,"project":"board.etch","artifacts":"artifacts",
            "artifact_roles":{"review":"review.txt","missing":"absent.pdf"}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        workspace.join("edits.json"),
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let run = |args: &[&str]| {
        let output = Command::new(bin)
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(&["apply", "--workspace", "project.json", "0", "edits.json"]);
    run(&[
        "--publish-dir",
        "artifacts/release",
        "export",
        "--workspace",
        "project.json",
        "1",
        "--svg",
    ]);
    let managed = run(&[
        "inspect",
        "--workspace",
        "project.json",
        "--workspace-managed",
    ]);
    assert_eq!(
        managed["roles"],
        json!({"review":artifacts.join("review.txt")})
    );
    assert_eq!(
        managed["publications"],
        json!([{
            "directory":group, "source_revision":1, "files":["board-r1.svg"]
        }])
    );
    assert!(artifacts.join("notes.txt").is_file());
    assert!(artifacts.join("operator/board-r1.svg").is_file());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_cleanup_preview_keeps_current_linked_and_checkpointed_publications() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let artifacts = workspace.join("artifacts");
    std::fs::write(workspace.join("project.json"), json!({
        "version":1,"project":"board.etch","artifacts":"artifacts","active_publications":["linked"]
    }).to_string()).unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let run = |args: &[&str]| {
        let output = Command::new(bin)
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    for (revision, group, edits) in [
        (
            1,
            "stale",
            json!([{"op":"outline","min":[0,0],"max":[20,15]}]),
        ),
        (
            2,
            "checkpointed",
            json!([{"op":"set_board_thickness","thickness_mm":1.7}]),
        ),
        (
            3,
            "linked",
            json!([{"op":"set_board_thickness","thickness_mm":1.8}]),
        ),
        (
            4,
            "current",
            json!([{"op":"set_board_thickness","thickness_mm":1.9}]),
        ),
    ] {
        std::fs::write(workspace.join("edits.json"), edits.to_string()).unwrap();
        run(&[
            "apply",
            "--workspace",
            "project.json",
            &(revision - 1).to_string(),
            "edits.json",
        ]);
        run(&[
            "--publish-dir",
            &format!("artifacts/{group}"),
            "export",
            "--workspace",
            "project.json",
            &revision.to_string(),
            "--svg",
        ]);
        if revision == 2 {
            run(&[
                "tx",
                "--workspace",
                "project.json",
                "checkpoint",
                "2",
                "release",
            ]);
        }
    }
    std::fs::write(artifacts.join("operator-notes.txt"), "leave these alone").unwrap();
    let report = run(&[
        "inspect",
        "--workspace",
        "project.json",
        "--workspace-cleanup",
    ]);
    assert_eq!(report["revision"], 4);
    assert_eq!(
        report["stale_publications"],
        json!([{
            "directory":artifacts.join("stale"),"source_revision":1,"files":["board-r1.svg"]
        }])
    );
    for group in ["stale", "checkpointed", "linked", "current"] {
        assert!(
            artifacts
                .join(group)
                .join("publication-manifest.json")
                .is_file()
        );
    }
    assert!(artifacts.join("operator-notes.txt").is_file());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn historical_artifact_group_restores_fresh_without_changing_current_outputs() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let run = |args: &[&str]| {
        let output = Command::new(bin)
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    for (revision, group, edit) in [
        (
            1,
            "historical",
            json!({"op":"outline","min":[0,0],"max":[20,15]}),
        ),
        (
            2,
            "current",
            json!({"op":"set_board_thickness","thickness_mm":2.0}),
        ),
    ] {
        std::fs::write(workspace.join("edits.json"), json!([edit]).to_string()).unwrap();
        run(&[
            "apply",
            "board.etch",
            &(revision - 1).to_string(),
            "edits.json",
        ]);
        run(&[
            "--publish-dir",
            group,
            "export",
            "board.etch",
            &revision.to_string(),
            "--svg",
        ]);
    }
    let checked = |group: &str| {
        let path = workspace.join(group);
        let manifest = std::fs::read(path.join("publication-manifest.json")).unwrap();
        let decoded: Value = serde_json::from_slice(&manifest).unwrap();
        let payloads: Vec<_> = decoded["members"]
            .as_object()
            .unwrap()
            .keys()
            .map(|name| (name.clone(), std::fs::read(path.join(name)).unwrap()))
            .collect();
        (manifest, payloads)
    };
    let original = checked("historical");
    let current = checked("current");
    let restored = run(&[
        "tx",
        "board.etch",
        "restore-publication",
        "historical",
        "fresh",
    ]);
    assert_eq!(restored["revision"], 1);
    assert_eq!(checked("fresh"), original);
    assert_eq!(checked("current"), current);
    assert_eq!(checked("historical"), original);
    let refused = Command::new(bin)
        .current_dir(&workspace)
        .args([
            "tx",
            "board.etch",
            "restore-publication",
            "historical",
            "current",
        ])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert_eq!(checked("current"), current);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_snapshot_copies_declared_inputs_and_reopens_with_equal_preview() {
    use serde_json::{Value, json};
    use std::path::Path;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let source = workspace.join("source");
    let snapshot = workspace.join("detached");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("workspace.json"), json!({
        "version":1,"project":"my-board.etch","catalogs":[{"name":"verified","path":"catalog.json"}],
        "inputs":[{"role":"fixture","path":"shape.svg"},
            {"role":"optional","path":"preview.png","required":false}]
    }).to_string()).unwrap();
    std::fs::write(
        source.join("catalog.json"),
        json!({"version":1,"catalog":{"parts":[],"models":{}}}).to_string(),
    )
    .unwrap();
    std::fs::write(
        source.join("shape.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
    )
    .unwrap();
    std::fs::write(
        workspace.join("edits.json"),
        json!([{"op":"outline","min":[0,0],"max":[20,15]}]).to_string(),
    )
    .unwrap();
    std::fs::write(
        workspace.join("trial.json"),
        json!([{"op":"set_board_thickness","thickness_mm":2.0}]).to_string(),
    )
    .unwrap();
    let run = |cwd: &Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(
        &source,
        &[
            "apply",
            "--workspace",
            "workspace.json",
            "0",
            "../edits.json",
        ],
    );
    let before = run(
        &source,
        &[
            "apply",
            "--workspace",
            "workspace.json",
            "1",
            "../trial.json",
            "--dry-run",
        ],
    );
    let copied = run(
        &source,
        &[
            "tx",
            "--workspace",
            "workspace.json",
            "workspace-snapshot",
            "../detached",
        ],
    );
    assert!(Path::new(copied["descriptor"].as_str().unwrap()).is_file());
    assert!(snapshot.join("board.etch").is_file());
    assert_eq!(
        std::fs::read(source.join("catalog.json")).unwrap(),
        std::fs::read(snapshot.join("catalogs/0-verified.json")).unwrap()
    );
    assert_eq!(
        std::fs::read(source.join("shape.svg")).unwrap(),
        std::fs::read(snapshot.join("inputs/0-fixture/shape.svg")).unwrap()
    );
    std::fs::rename(&source, workspace.join("source-away")).unwrap();
    let after = run(
        &snapshot,
        &[
            "apply",
            "--workspace",
            "workspace.json",
            "1",
            "../trial.json",
            "--dry-run",
        ],
    );
    assert_eq!(after, before);
    let ready = run(
        &snapshot,
        &[
            "inspect",
            "--workspace",
            "workspace.json",
            "--workspace-check",
        ],
    );
    assert_eq!(ready["ready"], true);
    assert_eq!(ready["unresolved"][0]["role"], "optional");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_input_drift_lists_only_outputs_linked_to_the_changed_optional_source() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    std::fs::write(
        workspace.join("board.etch"),
        serde_json::to_vec(&etchline::project::Project::default()).unwrap(),
    )
    .unwrap();
    std::fs::write(workspace.join("descriptor.json"), json!({
        "version":1,"project":"board.etch",
        "inputs":[
            {"role":"reference","path":"reference.svg","required":false,"affects":["overview"]},
            {"role":"requirements","path":"requirements.txt","required":false,"affects":["review"]}
        ],
        "artifact_roles":{"overview":"preview.svg","review":"report.json"}
    }).to_string()).unwrap();
    std::fs::write(workspace.join("reference.svg"), "original reference").unwrap();
    std::fs::write(workspace.join("requirements.txt"), "stable requirements").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(&[
        "tx",
        "--workspace",
        "descriptor.json",
        "workspace-snapshot",
        "baseline",
    ]);
    let drift = || {
        run(&[
            "inspect",
            "--workspace",
            "descriptor.json",
            "--workspace-drift",
            "baseline/snapshot-manifest.json",
        ])
    };
    assert_eq!(drift()["regenerate"], json!([]));
    std::fs::write(workspace.join("reference.svg"), "updated reference").unwrap();
    let changed = drift();
    assert_eq!(
        changed["regenerate"],
        json!([{"role":"overview","relative":"preview.svg"}])
    );
    assert_eq!(changed["changed_inputs"].as_array().unwrap().len(), 1);
    assert_eq!(changed["changed_inputs"][0]["role"], "reference");
    assert_ne!(
        changed["changed_inputs"][0]["previous_sha256"],
        changed["changed_inputs"][0]["current_sha256"]
    );
    assert_eq!(
        std::fs::read(workspace.join("baseline/inputs/0-reference/reference.svg")).unwrap(),
        b"original reference"
    );
    assert!(!workspace.join("board.etch.artifacts").exists());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_expansion_verification_reports_a_corrupt_borrowed_catalog_without_writes() {
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let design = workspace.join("design");
    let borrowed = workspace.join("borrowed");
    std::fs::create_dir(&design).unwrap();
    std::fs::create_dir(&borrowed).unwrap();
    let project = serde_json::to_vec(&etchline::project::Project::default()).unwrap();
    let descriptor = json!({
        "version":1,"project":"board.etch",
        "catalogs":[{"name":"borrowed","path":"../borrowed/parts.json"}]
    })
    .to_string();
    let corrupt = b"{ malformed catalog content";
    std::fs::write(design.join("board.etch"), &project).unwrap();
    std::fs::write(design.join("workspace.json"), &descriptor).unwrap();
    std::fs::write(borrowed.join("parts.json"), corrupt).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&design)
        .args([
            "inspect",
            "--workspace",
            "workspace.json",
            "--workspace-verify",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ready"], false);
    assert_eq!(report["unresolved"], json!([]));
    assert_eq!(report["checks"][0]["valid"], true);
    assert_eq!(report["checks"][1]["kind"], "catalog");
    assert_eq!(report["checks"][1]["role"], "borrowed");
    assert_eq!(report["checks"][1]["valid"], false);
    assert!(report["checks"][1]["message"].is_string());
    assert_eq!(std::fs::read(design.join("board.etch")).unwrap(), project);
    assert_eq!(
        std::fs::read_to_string(design.join("workspace.json")).unwrap(),
        descriptor
    );
    assert_eq!(std::fs::read(borrowed.join("parts.json")).unwrap(), corrupt);
    assert_eq!(std::fs::read_dir(&design).unwrap().count(), 2);
    assert_eq!(std::fs::read_dir(&borrowed).unwrap().count(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn workspace_relocatable_export_matches_native_paths() {
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let source = workspace.join("circuit café");
    let snapshot = workspace.join("detached board");
    std::fs::create_dir_all(source.join("design with spaces")).unwrap();
    let outline = json!([{"op":"outline","min":[0,0],"max":[20,15]}]);
    std::fs::write(source.join("outline fixture.json"), outline.to_string()).unwrap();
    std::fs::write(
        source.join("work plan.json"),
        json!({
            "version":1,"project":"design with spaces/design.etch","artifacts":"artifacts",
            "inputs":[{"role":"source_outline","path":"outline fixture.json"}],
            "artifact_roles":{"overview":"board-r1.svg","checks":"drc-r1.json"}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        workspace.join("inspect.json"),
        json!({"revision":1,"view":"board","relative_reports":true}).to_string(),
    )
    .unwrap();
    let run = |cwd: &Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    run(
        &source,
        &[
            "apply",
            "--workspace",
            "work plan.json",
            "0",
            "outline fixture.json",
        ],
    );
    run(
        &source,
        &[
            "tx",
            "--workspace",
            "work plan.json",
            "workspace-snapshot",
            "../detached board",
        ],
    );
    let exercise = |cwd: &Path, descriptor: &str| {
        let exported = run(cwd, &["export", "--workspace", descriptor, "1", "--svg"]);
        let inspected = run(
            cwd,
            &[
                "inspect",
                "--workspace",
                descriptor,
                "--request",
                "../inspect.json",
            ],
        );
        let roles = run(
            cwd,
            &[
                "inspect",
                "--workspace",
                descriptor,
                "--workspace-artifacts",
            ],
        );
        assert_eq!(roles["roles"]["overview"]["relative"], "board-r1.svg");
        assert_eq!(roles["roles"]["checks"]["relative"], "drc-r1.json");
        assert_eq!(roles["roles"]["overview"]["present"], true);
        assert_eq!(roles["roles"]["checks"]["present"], true);
        assert_eq!(
            PathBuf::from(inspected["report_ref"]["path"].as_str().unwrap()),
            Path::new("artifacts").join("drc-r1.json")
        );
        (
            std::fs::read(exported["svg"].as_str().unwrap()).unwrap(),
            std::fs::read(inspected["report"].as_str().unwrap()).unwrap(),
        )
    };
    assert_eq!(
        exercise(&source, "work plan.json"),
        exercise(&snapshot, "workspace.json")
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(snapshot.join("snapshot-manifest.json")).unwrap())
            .unwrap();
    assert!(
        manifest["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|input| input["role"] == "source_outline")
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[cfg(unix)]
#[test]
fn cli_reports_a_non_utf8_revision_argument_before_writing() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let revision = OsString::from_vec(b"0\xff".to_vec());
    let batch = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["apply", "board.etch"])
        .arg(revision)
        .arg(batch)
        .output()
        .unwrap();
    let workspace_is_empty = std::fs::read_dir(&workspace).unwrap().next().is_none();
    std::fs::remove_dir_all(workspace).unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "invalid_arguments");
    assert_eq!(error["field"], "arguments");
    assert_eq!(
        error["message"],
        "Command-line argument 3 must be valid UTF-8."
    );
    assert!(workspace_is_empty);
}

#[cfg(unix)]
#[test]
fn cli_creates_and_reopens_a_non_utf8_project_path() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let project = workspace.join(OsString::from_vec(b"board-\xff.etch".to_vec()));
    let batch = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    let applied = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("apply")
        .arg(&project)
        .args(["0", batch])
        .output()
        .unwrap();
    let reopened = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&project)
        .arg("status")
        .output()
        .unwrap();
    let saved = project.is_file();
    std::fs::remove_dir_all(workspace).unwrap();

    assert!(applied.status.success(), "{:?}", applied.stderr);
    assert!(reopened.status.success(), "{:?}", reopened.stderr);
    let status: serde_json::Value = serde_json::from_slice(&reopened.stdout).unwrap();
    assert_eq!(status["revision"], 1);
    assert!(saved);
}

#[cfg(unix)]
#[test]
fn cli_writes_artifacts_to_the_exact_non_utf8_directory() {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let project = workspace.join("board.etch");
    let artifacts = workspace.join(OsString::from_vec(b"artifacts-\xff".to_vec()));
    let batch = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    let apply = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("apply")
        .arg(&project)
        .args(["0", batch])
        .output()
        .unwrap();
    assert!(apply.status.success(), "{:?}", apply.stderr);

    let export = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("export")
        .arg(&project)
        .arg("1")
        .arg(&artifacts)
        .arg("--svg")
        .output()
        .unwrap();
    let inspect = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("inspect")
        .arg(&project)
        .arg("1")
        .arg(&artifacts)
        .arg("--rules")
        .output()
        .unwrap();
    let svg = artifacts.join("board-r1.svg");
    let rules = artifacts.join("rules-r1.json");
    let saved = svg.is_file() && rules.is_file();
    std::fs::remove_dir_all(workspace).unwrap();

    assert!(export.status.success(), "{:?}", export.stderr);
    assert!(inspect.status.success(), "{:?}", inspect.stderr);
    assert!(saved);
    for (output, key, path) in [(export, "svg", svg), (inspect, "report", rules)] {
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            result[key],
            serde_json::json!({"encoding":"unix-bytes","units":path.as_os_str().as_bytes()})
        );
    }
}

#[cfg(unix)]
#[test]
fn cli_reads_native_batch_and_transcript_paths_without_changing_inputs() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let batch = workspace.join(OsString::from_vec(b"batch-\xff.json".to_vec()));
    let transcript = workspace.join(OsString::from_vec(b"transcript-\xfe.jsonl".to_vec()));
    let batch_content = include_bytes!("../fixtures/usb-uart.json");
    let transcript_content = include_bytes!("../fixtures/mcp-replay.jsonl");
    std::fs::write(&batch, batch_content).unwrap();
    std::fs::write(&transcript, transcript_content).unwrap();
    let apply = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["apply", "batch.etch", "0"])
        .arg(&batch)
        .output()
        .unwrap();
    let replay = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["replay", "replay.etch"])
        .arg(&transcript)
        .output()
        .unwrap();
    let files = std::fs::read(&batch).unwrap() == batch_content
        && std::fs::read(&transcript).unwrap() == transcript_content;
    let projects =
        workspace.join("batch.etch").is_file() && workspace.join("replay.etch").is_file();
    std::fs::remove_dir_all(workspace).unwrap();

    assert!(apply.status.success(), "{:?}", apply.stderr);
    assert!(replay.status.success(), "{:?}", replay.stderr);
    assert!(files && projects);
    let replay = String::from_utf8(replay.stdout).unwrap();
    assert_eq!(replay.lines().count(), 2);
    assert!(replay.contains("$ARTIFACTS/drc-r1.json"));
}

#[test]
fn cli_terminator_accepts_a_literal_project_path_and_keeps_option_validation() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    let batch = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    let applied = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["apply", "--", "--board.etch", "0", batch])
        .output()
        .unwrap();
    let valid = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["tx", "--", "--board.etch", "status"])
        .output()
        .unwrap();
    let invalid = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["export", "--", "--board.etch", "--unknown-option"])
        .output()
        .unwrap();
    let saved = workspace.join("--board.etch").is_file();
    std::fs::remove_dir_all(workspace).unwrap();

    assert!(applied.status.success(), "{:?}", applied.stderr);
    assert!(valid.status.success(), "{:?}", valid.stderr);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&valid.stdout).unwrap()["revision"],
        1
    );
    assert!(saved);
    assert_eq!(invalid.status.code(), Some(1));
}

#[test]
fn cli_distinguishes_an_unknown_command_from_an_unsupported_option() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    for (args, code, field) in [
        (
            vec!["unknown-command", "board.etch"],
            "unknown_command",
            "command",
        ),
        (
            vec!["export", "board.etch", "--unknown-option"],
            "invalid_option",
            "option",
        ),
        (vec!["--unknown-option"], "invalid_option", "option"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], code);
        assert_eq!(error["field"], field);
    }
    assert!(std::fs::read_dir(&workspace).unwrap().next().is_none());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reports_closed_stdout_for_help_inspection_and_replay() {
    use std::process::{Command, Stdio};

    let workspace = cli_path_workspace();
    let transcript = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/mcp-replay.jsonl");
    for args in [
        vec!["--help"],
        vec!["inspect", "board.etch", "0"],
        vec!["replay", "replay.etch", transcript],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(args)
            .stdout(Stdio::from(writer))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "broken_pipe");
        assert_eq!(error["field"], "stdout");
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_can_emit_json_for_an_unstructured_startup_error() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    let invoke = |json_errors| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_etchline"));
        command.current_dir(&workspace);
        if json_errors {
            command.arg("--json-errors");
        }
        command.args(["tx", "board.etch"]).output().unwrap()
    };
    let plain = invoke(false);
    let structured = invoke(true);
    let known = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&workspace)
        .args(["--json-errors", "unknown-command"])
        .output()
        .unwrap();
    let no_writes = std::fs::read_dir(&workspace).unwrap().next().is_none();
    std::fs::remove_dir_all(workspace).unwrap();

    assert_eq!(plain.status.code(), Some(1));
    assert!(plain.stderr.starts_with(b"etchline "));
    assert_eq!(structured.status.code(), Some(1));
    assert!(structured.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_slice(&structured.stderr).unwrap();
    assert_eq!(error["code"], "cli_error");
    assert!(error["message"].as_str().unwrap().starts_with("etchline "));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&known.stderr).unwrap()["code"],
        "unknown_command"
    );
    assert!(no_writes);
}

#[test]
fn cli_rejects_conflicting_artifact_locations_before_exporting() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_etchline"));
        command.current_dir(&workspace);
        command
    };
    let batch = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/usb-uart.json");
    let applied = command()
        .args(["apply", "board.etch", "0", batch])
        .output()
        .unwrap();
    assert!(applied.status.success(), "{:?}", applied.stderr);
    let conflict = command()
        .args([
            "--artifact-dir",
            "named",
            "export",
            "board.etch",
            "1",
            "positional",
            "--svg",
        ])
        .output()
        .unwrap();
    let created = workspace.join("named").exists() || workspace.join("positional").exists();
    let error: serde_json::Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(conflict.status.code(), Some(1));
    assert!(!created);
    assert_eq!(error["code"], "conflicting_options");
    assert_eq!(error["field"], "artifact_directory");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("--artifact-dir") && message.contains("positional"));

    let named = command()
        .args([
            "--artifact-dir",
            "named",
            "export",
            "board.etch",
            "1",
            "--svg",
        ])
        .output()
        .unwrap();
    assert!(named.status.success(), "{:?}", named.stderr);
    assert!(workspace.join("named/board-r1.svg").is_file());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_rejects_malformed_numeric_options_before_creating_a_project_lock() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    for args in [
        vec!["view", "board.etch", "65536"],
        vec!["render", "board.etch", "--board-thickness-mm", "NaN"],
        vec!["render", "board.etch", "--copper-thickness-um", "inf"],
        vec!["render", "board.etch", "--resolution", "64x0"],
        vec!["route", "board.etch", "0", "--search-nodes", "0"],
        vec![
            "route",
            "board.etch",
            "0",
            "--trace-bytes",
            "18446744073709551616",
        ],
        vec!["apply", "board.etch", "0", "--auto-place", "-1"],
        vec!["apply", "board.etch", "0", "--auto-place", "33"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            std::fs::read_dir(&workspace).unwrap().next().is_none(),
            "{args:?}"
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_scopes_help_to_import_viewer_and_release_topics() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    for (args, expected, unrelated) in [
        (
            ["import", "--help"],
            ["kicad-pcb", "--preview"],
            "view PROJECT",
        ),
        (["help", "view"], ["PORT", "ARTIFACT_DIR"], "import PROJECT"),
        (
            ["help", "release"],
            ["--release", "fab-inspect"],
            "render PROJECT",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(
            expected.iter().all(|needle| help.contains(needle)),
            "{help}"
        );
        assert!(!help.contains(unrelated), "{help}");
    }
    assert!(std::fs::read_dir(&workspace).unwrap().next().is_none());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_command_inventory_matches_documented_dispatch() {
    use std::process::Command;

    let binary = env!("CARGO_BIN_EXE_etchline");
    let inventory = Command::new(binary).arg("--commands").output().unwrap();
    assert!(inventory.status.success(), "{:?}", inventory.stderr);
    let inventory: serde_json::Value = serde_json::from_slice(&inventory.stdout).unwrap();
    let items = inventory["commands"].as_array().unwrap();
    let names: Vec<_> = items
        .iter()
        .map(|command| command["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "apply",
            "export",
            "fab-compare",
            "fab-inspect",
            "find",
            "help",
            "import",
            "inspect",
            "library",
            "mcp",
            "render",
            "replay",
            "reroute",
            "route",
            "tx",
            "view",
        ]
    );
    assert_eq!(inventory["help_topics"], serde_json::json!(["release"]));
    for item in items {
        let name = item["id"].as_str().unwrap();
        assert_eq!(
            item["project_argument"],
            !matches!(name, "fab-compare" | "fab-inspect" | "help")
        );
        let help = Command::new(binary)
            .args([name, "--help"])
            .output()
            .unwrap();
        assert!(help.status.success(), "{name}: {:?}", help.stderr);
        let help = String::from_utf8(help.stdout).unwrap();
        let (usage, notes) = help.split_once("\n\n").unwrap_or((&help, ""));
        assert_eq!(!notes.is_empty(), name == "apply");
        let lines: Vec<_> = usage
            .lines()
            .map(|line| line.strip_prefix("etchline ").unwrap())
            .collect();
        assert_eq!(item["usage"], serde_json::json!(lines));
        assert!(!lines.is_empty());
        assert!(
            lines
                .iter()
                .all(|line| line.split_ascii_whitespace().next() == Some(name))
        );
    }
}

#[test]
fn cli_identifies_input_and_output_path_errors_by_role() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_etchline"));
        command.current_dir(&workspace);
        command
    };
    let missing = command()
        .args(["apply", "board.etch", "0", "missing.json"])
        .output()
        .unwrap();
    assert!(!workspace.join("board.etch").exists());
    let occupied = workspace.join("occupied");
    std::fs::write(&occupied, b"owned by the caller").unwrap();
    let failed_export = command()
        .args(["export", "board.etch", "0", "occupied", "--svg"])
        .output()
        .unwrap();
    let entry = std::fs::read(&occupied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();

    for (reply, code, field, path) in [
        (missing, "input_file", "input_path", "missing.json"),
        (failed_export, "output_file", "output_path", "occupied"),
    ] {
        assert_eq!(reply.status.code(), Some(1));
        assert!(reply.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&reply.stderr).unwrap();
        assert_eq!(error["code"], code);
        assert_eq!(error["field"], field);
        assert!(error["message"].as_str().unwrap().contains(path));
    }
    assert_eq!(entry, b"owned by the caller");
}

#[test]
fn cli_smoke_uses_native_separators_and_whitespace_paths() {
    use std::path::Path;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let nested = Path::new(if cfg!(windows) {
        r"Design review\Revision A"
    } else {
        "Design review/Revision A"
    });
    let name = if cfg!(unix) {
        r"Board \ proof.etch"
    } else {
        "Board proof.etch"
    };
    let board = nested.join(name);
    let batch = nested.join("Edit batch.json");
    let artifacts = nested.join("Published artwork");
    std::fs::create_dir_all(workspace.join(nested)).unwrap();
    std::fs::write(
        workspace.join(&batch),
        include_bytes!("../fixtures/usb-uart.json"),
    )
    .unwrap();
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_etchline"));
        command.current_dir(&workspace);
        command
    };
    let edit = command()
        .arg("apply")
        .arg(&board)
        .arg("0")
        .arg(batch)
        .output()
        .unwrap();
    let export = command()
        .arg("export")
        .arg(&board)
        .arg("1")
        .arg(&artifacts)
        .arg("--svg")
        .output()
        .unwrap();
    #[cfg(windows)]
    let board = std::path::PathBuf::from(board.to_str().unwrap().replace('\\', "/"));
    let read = command()
        .arg("tx")
        .arg(&board)
        .arg("status")
        .output()
        .unwrap();
    let files = workspace.join(&board).is_file()
        && workspace.join(artifacts).join("board-r1.svg").is_file();
    std::fs::remove_dir_all(workspace).unwrap();

    assert!(edit.status.success(), "{:?}", edit.stderr);
    assert!(export.status.success(), "{:?}", export.stderr);
    assert!(read.status.success(), "{:?}", read.stderr);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&read.stdout).unwrap()["revision"],
        1
    );
    assert!(files);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires the util-linux script command to allocate a pseudoterminal"]
fn cli_status_and_diagnostics_match_under_a_pseudoterminal() {
    use std::process::Command;

    let workspace = cli_path_workspace();
    let binary = env!("CARGO_BIN_EXE_etchline");
    for (args, shell, expected_exit, prints_to_stdout) in [
        (
            vec!["--help"],
            r#"exec "$ETCHLINE_TEST_BIN" --help"#,
            0,
            true,
        ),
        (
            vec!["--json-errors", "tx", "board.etch"],
            r#"exec "$ETCHLINE_TEST_BIN" --json-errors tx board.etch"#,
            1,
            false,
        ),
    ] {
        let redirected = Command::new(binary)
            .current_dir(&workspace)
            .args(args)
            .output()
            .unwrap();
        let terminal = Command::new("script")
            .current_dir(&workspace)
            .env("ETCHLINE_TEST_BIN", binary)
            .args(["--quiet", "--return", "--command", shell, "/dev/null"])
            .output()
            .unwrap();
        assert_eq!(redirected.status.code(), Some(expected_exit));
        assert_eq!(terminal.status.code(), Some(expected_exit));
        assert!(terminal.stderr.is_empty(), "{:?}", terminal.stderr);
        let terminal_text = String::from_utf8(terminal.stdout)
            .unwrap()
            .replace("\r\n", "\n");
        if prints_to_stdout {
            assert!(redirected.stderr.is_empty());
            assert_eq!(terminal_text.as_bytes(), redirected.stdout);
        } else {
            assert!(redirected.stdout.is_empty());
            assert_eq!(terminal_text.as_bytes(), redirected.stderr);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&terminal_text).unwrap()["code"],
                "cli_error"
            );
        }
    }
    assert!(std::fs::read_dir(&workspace).unwrap().next().is_none());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn revisions_survive_reopen_and_failed_batches_leave_no_edits() {
    let dir = std::env::temp_dir().join(format!(
        "etchline-core-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("board.etch");
    let outline =
        || serde_json::from_str::<Edit>(r#"{"op":"outline","min":[0,0],"max":[20,12]}"#).unwrap();
    assert!(
        serde_json::from_str::<Vec<Edit>>(
            r#"[{"op":"outline","min":[0,0],"max":[20,12]},{"op":"place"}]"#
        )
        .is_err()
    );
    let result = with_project(&file, true, |p| {
        p.apply(0, |board| {
            edit(board, outline(), |_, _| None)?;
            let bad = serde_json::from_str(r#"{"op":"connect","net":"LED","pads":["D1.A"]}"#)?;
            edit(board, bad, |_, _| None)
        })
    });
    assert!(result.is_err());
    assert!(!file.exists());

    with_project(&file, true, |p| {
        p.checkpoint(0, "blank".into())?;
        p.apply(0, |board| edit(board, outline(), |_, _| None))
    })
    .unwrap();
    let previous = std::fs::read(&file).unwrap();
    assert!(
        with_project(&file, true, |p| p.apply(0, |_| Ok(())))
            .unwrap_err()
            .to_string()
            .contains("stale_revision")
    );
    assert_eq!(std::fs::read(&file).unwrap(), previous);
    with_project(&file, true, |p| p.restore(1, "blank")).unwrap();
    with_project(&file, true, |p| {
        assert!(p.board(2)?.outline.is_none());
        p.undo(2)
    })
    .unwrap();
    with_project(&file, false, |p| {
        assert_eq!(p.head(), 3);
        assert_eq!(p.board(3)?, p.board(1)?);
        assert_eq!(p.checkpoints()["blank"], 0);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn concurrent_revision_writers_with_same_head_only_save_the_winner() {
    use std::sync::{Arc, Barrier};
    use std::thread;

    let dir = std::env::temp_dir().join(format!(
        "etchline-race-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let file = Arc::new(dir.join("board.etch"));
    with_project(&file, true, |_| Ok(())).unwrap();

    let barrier = Arc::new(Barrier::new(3));
    let writers: Vec<_> = ["winner-a", "winner-b"]
        .into_iter()
        .map(|label| {
            let file = Arc::clone(&file);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                let result = with_project(&file, true, |project| {
                    project.checkpoint(0, label.to_string())?;
                    project.apply(0, |board| {
                        board.thickness_um = if label == "winner-a" {
                            Some(1300)
                        } else {
                            Some(1700)
                        };
                        Ok(())
                    })?;
                    Ok(project.board(1)?.thickness_um())
                });
                (label, result.map_err(|error| error.to_string()))
            })
        })
        .collect();
    barrier.wait();
    let results: Vec<_> = writers
        .into_iter()
        .map(|writer| writer.join().unwrap())
        .collect();

    let winners: Vec<_> = results
        .iter()
        .filter(|(_, result)| result.is_ok())
        .collect();
    let losers: Vec<_> = results
        .iter()
        .filter(|(_, result)| result.is_err())
        .collect();
    assert_eq!(winners.len(), 1);
    assert_eq!(losers.len(), 1);
    assert!(
        losers[0]
            .1
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("stale_revision")
    );
    let winner = winners[0].0;
    with_project(&file, false, |project| {
        assert_eq!(project.head(), 1);
        assert_eq!(project.checkpoints().get(winner), Some(&0));
        assert_eq!(
            project.board(1)?.thickness_um(),
            if winner == "winner-a" { 1300 } else { 1700 }
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_backup_verify_restore_round_trip_and_refuses_locked_occupied_destination() {
    use std::fs::{self, OpenOptions};
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "etchline-cli-backup-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("基板 Ω.etch");
    let artifacts = dir.join("出力");
    let backup = artifacts.join("backup-r1.zip");
    let restored = dir.join("restored.etch");
    let occupied = dir.join("occupied.etch");

    with_project(&source, true, |project| {
        project.apply(0, |board| {
            board.thickness_um = Some(1400);
            Ok(())
        })?;
        project.checkpoint(1, "unicode".into())?;
        Ok(())
    })
    .unwrap();
    let source_bytes = fs::read(&source).unwrap();

    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_etchline"))
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&[
        "tx",
        source.to_str().unwrap(),
        "backup",
        artifacts.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(backup.exists());
    assert_eq!(fs::read(&source).unwrap(), source_bytes);

    let output = run(&[
        "tx",
        source.to_str().unwrap(),
        "verify-backup",
        backup.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"verified\":true"));

    let output = run(&[
        "tx",
        restored.to_str().unwrap(),
        "restore-backup",
        backup.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    with_project(&source, false, |original| {
        with_project(&restored, false, |copy| {
            assert_eq!(copy.head(), original.head());
            assert_eq!(copy.checkpoints(), original.checkpoints());
            assert_eq!(copy.board(copy.head())?, original.board(original.head())?);
            assert_eq!(copy.board(copy.head())?.thickness_um(), 1400);
            Ok(())
        })
    })
    .unwrap();
    assert_eq!(fs::read(&source).unwrap(), source_bytes);

    fs::write(&occupied, b"preserve me").unwrap();
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&occupied)
        .unwrap();
    // Hold an advisory exclusive lock during the refusal check.
    lock_file.lock().unwrap();
    let output = run(&[
        "tx",
        occupied.to_str().unwrap(),
        "restore-backup",
        backup.to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    drop(lock_file);
    assert_eq!(fs::read(&occupied).unwrap(), b"preserve me");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn footprint_contact_labels_and_mechanical_ids_survive_backup_restore() {
    use serde_json::json;
    use std::process::Command;

    let dir = cli_path_workspace();
    let source = dir.join("pin-identity.etch");
    let restored = dir.join("pin-identity-restored.etch");
    let artifacts = dir.join("backup-artifacts");
    Engine::new(&source, None).call("apply", json!({"revision":0,"edits":[
        {"op":"footprint","id":"stable-contacts","revision":1,"description":"Identity fixture","source":"test",
            "pad_numbers":{"1":"VIN","2":"GND","MP1":"MOUNT"},
            "logical_pins":{"SUPPLY":["1","2"]},"mechanical_pads":["MP1"],
            "pads":{"1":{"at":[-1,0],"diameter":1},"2":{"at":[1,0],"diameter":1},"MP1":{"at":[0,2],"diameter":1}}}
    ]})).unwrap();
    with_project(&source, true, |project| {
        project.checkpoint(project.head(), "pin-identity".into())
    })
    .unwrap();
    let cli = env!("CARGO_BIN_EXE_etchline");
    let backup = Command::new(cli)
        .args(["tx"])
        .arg(&source)
        .arg("backup")
        .arg(&artifacts)
        .output()
        .unwrap();
    assert!(
        backup.status.success(),
        "{}",
        String::from_utf8_lossy(&backup.stderr)
    );
    let archive = artifacts.join("backup-r1.zip");
    let verify = Command::new(cli)
        .args(["tx"])
        .arg(&source)
        .arg("verify-backup")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let restore = Command::new(cli)
        .args(["tx"])
        .arg(&restored)
        .arg("restore-backup")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        restore.status.success(),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );
    with_project(&source, false, |original| {
        with_project(&restored, false, |copy| {
            let original = &original.board(original.head())?.custom["stable-contacts"][&1];
            let copy = &copy.board(copy.head())?.custom["stable-contacts"][&1];
            assert_eq!(copy.geometry.pad_numbers, original.geometry.pad_numbers);
            assert_eq!(
                copy.geometry.logical_pin_contacts,
                original.geometry.logical_pin_contacts
            );
            assert_eq!(
                copy.geometry.mechanical_pads,
                original.geometry.mechanical_pads
            );
            assert_eq!(copy.geometry.pad_numbers["1"], "VIN");
            assert_eq!(copy.geometry.logical_pin_contacts["SUPPLY"], vec!["1", "2"]);
            assert!(copy.geometry.mechanical_pads.contains("MP1"));
            Ok(())
        })
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn local_substitution_decision_survives_project_reopen_with_source_identity() {
    use serde_json::{Value, json};

    let workspace = cli_path_workspace();
    let path = workspace.join("substitution.etch");
    let client = Engine::new(&path, None);
    client.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"record_substitution_decision","id":"R1",
            "original":{"namespace":"supplier-a","part":"RES-0805-1K","revision":3},
            "selected":{"namespace":"etchline-ref","part":"R-0805","revision":1},
            "reason":"Supplier part unavailable; equivalent resistance and package verified",
            "sources":[{"document":"drawings/RES-0805-1K-rev-C.pdf","revision":"C"}]}
    ]})).unwrap();
    with_project(&path, false, |project| {
        let board = project.board(project.head())?;
        let decision = board.components["R1"]
            .substitution_decision
            .as_ref()
            .unwrap();
        assert_eq!(decision.original.part, "RES-0805-1K");
        assert_eq!(decision.selected.part, "R-0805");
        assert!(decision.reason.contains("unavailable"));
        assert_eq!(decision.sources[0].revision.as_deref(), Some("C"));
        let reopened: Value = serde_json::to_value(decision)?;
        assert_eq!(reopened["original"]["namespace"], "supplier-a");
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reports_eco_identity_for_selected_revision() {
    use etchline::model::ChangeRequestIdentity;
    use serde_json::{Value, json};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let path = workspace.join("board.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.change_request_identities.push(ChangeRequestIdentity {
                board_id: "controller".into(),
                request_key: "R7".into(),
            });
            Ok(())
        })
    })
    .unwrap();

    let lookup = |revision| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(&path)
            .args(["eco-identity", revision, "controller", "R7"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(
        lookup("1"),
        json!({"revision":1,"board_id":"controller","request_key":"R7",
        "outcome":"found","identity":{"board_id":"controller","request_key":"R7"}})
    );
    assert_eq!(
        lookup("0"),
        json!({"revision":0,"board_id":"controller","request_key":"R7",
        "outcome":"missing","identity":null})
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_eco_lookup_keeps_project_local_keys_isolated() {
    use etchline::model::ChangeRequestIdentity;
    use serde_json::Value;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let left = workspace.join("left.etch");
    let right = workspace.join("right.etch");
    for (path, alternate) in [(&left, "left-only"), (&right, "right-only")] {
        with_project(path, true, |project| {
            project.apply(0, |board| {
                board.change_request_identities = ["R7", alternate]
                    .into_iter()
                    .map(|request_key| ChangeRequestIdentity {
                        board_id: "controller".into(),
                        request_key: request_key.into(),
                    })
                    .collect();
                Ok(())
            })
        })
        .unwrap();
    }

    let lookup = |path: &std::path::Path, key: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(path)
            .args(["eco-identity", "1", "controller", key])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    assert_eq!(lookup(&left, "R7"), lookup(&right, "R7"));
    assert_eq!(lookup(&left, "left-only")["outcome"], "found");
    assert_eq!(lookup(&right, "left-only")["outcome"], "missing");
    assert_eq!(lookup(&right, "right-only")["outcome"], "found");
    assert_eq!(lookup(&left, "right-only")["outcome"], "missing");
    assert_eq!(lookup(&left, "left-only")["outcome"], "found");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn eco_review_report_links_deadline_to_request_identity() {
    use etchline::model::{ChangeRequestIdentity, ChangeRequestReviewDeadline, ReviewDate};
    use std::process::Command;

    let workspace = cli_path_workspace();
    let path = workspace.join("board.etch");
    let owner = ChangeRequestIdentity {
        board_id: "controller".into(),
        request_key: "R7".into(),
    };
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.change_request_identities.push(owner.clone());
            board
                .change_request_review_deadlines
                .push(ChangeRequestReviewDeadline {
                    owner: owner.clone(),
                    due_on: ReviewDate::try_from("2028-08-10".to_owned()).unwrap(),
                });
            Ok(())
        })
    })
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["eco-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = workspace.join("review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let finding = &report["findings"][0];
    let request: ChangeRequestIdentity =
        serde_json::from_value(finding["request"].clone()).unwrap();
    assert_eq!(report["revision"], 1);
    assert_eq!(request, owner);
    assert_eq!(finding["status"], "scheduled");
    assert_eq!(finding["due_on"], "2028-08-10");
    assert_eq!(
        finding["explanation"],
        "A review deadline is configured for this request."
    );
    with_project(&path, false, |project| {
        assert_eq!(
            project.change_request_identity(1, &request.board_id, &request.request_key)?,
            Some(&owner)
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn eco_dependency_archive_reopens_with_revision_inputs_and_outcome() {
    use etchline::model::{ChangeRequestDependencies, ChangeRequestIdentity};
    use serde_json::{Value, json};
    use std::fs;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let reopened = cli_path_workspace();
    let path = workspace.join("board.etch");
    let archive = workspace.join("evidence.zip");
    let identity = |key: &str| ChangeRequestIdentity {
        board_id: "controller".into(),
        request_key: key.into(),
    };
    let requests = [identity("A"), identity("B"), identity("C")];
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.change_request_identities = requests.to_vec();
            for (owner, prerequisite) in [(0, 1), (1, 2), (2, 0)] {
                board
                    .change_request_dependencies
                    .push(ChangeRequestDependencies {
                        owner: requests[owner].clone(),
                        prerequisites: [requests[prerequisite].clone()].into(),
                    });
            }
            Ok(())
        })
    })
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["eco-dependencies", "1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();

    let copied = reopened.join("copied.zip");
    fs::copy(archive, &copied).unwrap();
    let mut archive = zip::ZipArchive::new(fs::File::open(copied).unwrap()).unwrap();
    archive.extract(&reopened).unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(reopened.join(name)).unwrap()).unwrap();
    let inputs = read("dependency-inputs.json");
    let outcome = read("approval-outcome.json");
    assert_eq!(inputs["revision"], 1);
    assert_eq!(inputs["requests"], json!(requests));
    assert_eq!(inputs["dependencies"][0]["owner"], json!(requests[0]));
    assert_eq!(
        inputs["dependencies"][0]["prerequisites"],
        json!([&requests[1]])
    );
    assert_eq!(inputs["snapshot_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(outcome, report);
    assert_eq!(outcome["revision"], inputs["revision"]);
    assert_eq!(outcome["approval_allowed"], false);
    assert_eq!(outcome["blocked_requests"], inputs["requests"]);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(reopened).unwrap();
}

#[test]
fn cli_reports_assembly_baseline_source_revision_and_bom() {
    use std::process::Command;
    let workspace = cli_path_workspace();
    let path = workspace.join("project.etch");
    let expected = with_project(&path, true, |project| {
        let revision = project.freeze_assembly_snapshot(0, 0, "pilot")?;
        Ok(project
            .frozen_assembly_snapshot(revision, "pilot")?
            .unwrap()
            .clone())
    })
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["baseline-assembly", "1", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report,
        serde_json::json!({
            "revision": 1, "baseline_id": "pilot", "outcome": "found", "assembly": expected,
        })
    );
    assert_eq!(report["assembly"]["source_revision"], 0);
    assert_eq!(
        report["assembly"]["source_snapshot_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_assembly_baseline_is_scoped_to_the_selected_project() {
    use std::process::Command;
    let workspace = cli_path_workspace();
    let left = workspace.join("controller.etch");
    let right = workspace.join("power.etch");

    for (path, reference) in [(&left, "R1"), (&right, "R2")] {
        with_project(path, true, |project| {
            project.apply(0, |board| {
                let operation = serde_json::from_value(serde_json::json!({
                    "op":"place", "id":reference, "part":"R-0805", "library_revision":1,
                    "at":[5, 5], "rotation":0, "side":"top",
                }))?;
                edit(board, operation, etchline::parts::get)
            })?;
            project.freeze_assembly_snapshot(1, 1, "pilot")?;
            Ok(())
        })
        .unwrap();
    }
    let read = |path: &std::path::Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(path)
            .args(["baseline-assembly", "2", "pilot"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let left_before = read(&left);
    let right_report = read(&right);
    assert_eq!(left_before["outcome"], "found");
    assert_eq!(right_report["outcome"], "found");
    assert_eq!(left_before["baseline_id"], right_report["baseline_id"]);
    assert_ne!(
        left_before["assembly"]["source_snapshot_sha256"],
        right_report["assembly"]["source_snapshot_sha256"]
    );
    assert!(
        left_before["assembly"]["bom_csv"]
            .as_str()
            .unwrap()
            .contains("R1")
    );
    assert!(
        right_report["assembly"]["bom_csv"]
            .as_str()
            .unwrap()
            .contains("R2")
    );
    assert_eq!(read(&left), left_before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_baseline_report_finding_resolves_to_the_exclusion_record() {
    use etchline::model::BaselineExclusion;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("project.etch");
    let finding_record = BaselineExclusion {
        baseline_id: "pilot".into(),
        artifact_id: "assembly-drawing".into(),
        reason: "Mechanical dimensions are still under review.".into(),
    };
    with_project(&path, true, |project| {
        project.freeze_assembly_snapshot(0, 0, "pilot")?;
        project.apply(1, |board| {
            board.baseline_exclusions.push(finding_record.clone());
            Ok(())
        })
    })
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["baseline-review", "2", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(report["baseline_id"], "pilot");
    assert_eq!(report["source_revision"], 0);
    assert_eq!(finding["code"], "baseline_artifact_excluded");
    assert_eq!(finding["explanation"], finding_record.reason);
    with_project(&path, false, |project| {
        let baseline_id = finding["record"]["baseline_id"].as_str().unwrap();
        let artifact_id = finding["record"]["artifact_id"].as_str().unwrap();
        let records =
            project.baseline_exclusions(report["revision"].as_u64().unwrap(), baseline_id)?;
        assert_eq!(
            records
                .into_iter()
                .find(|record| record.artifact_id == artifact_id),
            Some(&finding_record)
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn baseline_retirement_archive_reopens_with_the_recorded_outcome() {
    use etchline::model::{BaselineRetirement, ChangeRequestIdentity};
    use serde_json::Value;
    use std::fs;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("project.etch");
    let archive = workspace.join("retirement.zip");
    let request = ChangeRequestIdentity {
        board_id: "controller".into(),
        request_key: "R7".into(),
    };
    let captured = with_project(&path, true, |project| {
        project.freeze_assembly_snapshot(0, 0, "pilot")?;
        project.apply(1, |board| {
            board.change_request_identities.push(request.clone());
            board.baseline_retirements.push(BaselineRetirement {
                baseline_id: "pilot".into(),
                reason: "A production assembly baseline is ready.".into(),
                active_requests: [request.clone()].into(),
            });
            Ok(())
        })?;
        Ok(project
            .frozen_assembly_snapshot(2, "pilot")?
            .unwrap()
            .clone())
    })
    .unwrap();
    let export = || {
        Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(&path)
            .args(["baseline-retirement", "2", "pilot"])
            .arg(&archive)
            .output()
            .unwrap()
    };
    let output = export();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&archive).unwrap();
    assert!(!export().status.success());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    let stdout: Value = serde_json::from_slice(&output.stdout).unwrap();

    let copied = offline.join("copied.zip");
    fs::copy(&archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let inputs = read("retirement-inputs.json");
    let outcome = read("retirement-outcome.json");
    assert_eq!(inputs["revision"], 2);
    assert_eq!(inputs["baseline_id"], "pilot");
    assert_eq!(inputs["source_revision"], 0);
    assert_eq!(
        inputs["source_snapshot_sha256"],
        captured.source_snapshot_sha256
    );
    assert_eq!(inputs["snapshot_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        inputs["retirement"]["active_requests"][0],
        serde_json::json!(request)
    );
    assert_eq!(outcome, stdout);
    assert_eq!(outcome["revision"], inputs["revision"]);
    assert_eq!(outcome["status"], "retained_for_active_requests");
    assert_eq!(
        fs::read_to_string(offline.join("bom.csv")).unwrap(),
        captured.bom_csv
    );
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_symbol_merge_fixture(path: &std::path::Path, renamed_to: &str) {
    use etchline::model::SymbolRenameMatch;
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let operation = serde_json::from_value(json!({
                "op":"place","id":"R1","part":"R-0805","library_revision":1,
                "at":[5,5],"rotation":0,"side":"top",
            }))?;
            edit(board, operation, etchline::parts::get)
        })?;
        project.apply(1, |board| {
            edit(
                board,
                Edit::RenameComponentReference {
                    from: "R1".into(),
                    to: renamed_to.into(),
                },
                etchline::parts::get,
            )
        })?;
        project.undo(2)?;
        project.apply(3, |board| {
            board.symbol_rename_matches.push(SymbolRenameMatch {
                match_id: "resistor".into(),
                ancestor_revision: 1,
                left_revision: 2,
                right_revision: 3,
                ancestor_reference: "R1".into(),
                left_reference: renamed_to.into(),
                right_reference: "R1".into(),
            });
            Ok(())
        })
    })
    .unwrap();
    let mut fixture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    // Turn the restored copy into a sibling in this synthetic three-way fixture.
    fixture["revisions"][3]["parent"] = json!(1);
    std::fs::write(path, serde_json::to_vec(&fixture).unwrap()).unwrap();
}

fn inspect_symbol_merge(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["merge-symbol", "4", "resistor"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_symbol_rename_reports_source_revisions_and_outcome() {
    let workspace = cli_path_workspace();
    let path = workspace.join("symbols.etch");
    write_symbol_merge_fixture(&path, "R9");
    let before = std::fs::read(&path).unwrap();
    let report = inspect_symbol_merge(&path);
    assert_eq!(
        report,
        serde_json::json!({
            "revision":4,
            "match":{
                "match_id":"resistor","ancestor_revision":1,"left_revision":2,"right_revision":3,
                "ancestor_reference":"R1","left_reference":"R9","right_reference":"R1",
            },
            "outcome":"renamed_left","proposed_reference":"R9",
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_symbol_merge_reports_are_scoped_to_each_project() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_symbol_merge_fixture(&controller, "R9");
    write_symbol_merge_fixture(&power, "R17");

    let first = inspect_symbol_merge(&controller);
    let second = inspect_symbol_merge(&power);
    assert_eq!(first["match"]["match_id"], second["match"]["match_id"]);
    assert_eq!(
        first["match"]["ancestor_revision"],
        second["match"]["ancestor_revision"]
    );
    assert_eq!(first["proposed_reference"], "R9");
    assert_eq!(second["proposed_reference"], "R17");
    assert_eq!(inspect_symbol_merge(&controller), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_property_review_names_the_input_record_and_explains_the_merge() {
    use etchline::model::ParallelPropertyMatch;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("project.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.parallel_property_matches.push(ParallelPropertyMatch {
                match_id: "capacitor".into(),
                symbol_reference: "C1".into(),
                ancestor: [("voltage".into(), "16 V".into())].into(),
                left: [("voltage".into(), "25 V".into())].into(),
                right: [("voltage".into(), "16 V".into())].into(),
            });
            Ok(())
        })
    })
    .unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["merge-properties", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("property-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let result = &report["matches"][0];
    let finding = &result["findings"][0];
    assert_eq!(report["revision"], 1);
    assert_eq!(result["symbol_reference"], "C1");
    assert_eq!(
        finding["explanation"],
        "Only the left branch changed this property."
    );
    with_project(&path, false, |project| {
        let id = result["match_id"].as_str().unwrap();
        let field = finding["property"].as_str().unwrap();
        let record = project
            .board(1)?
            .parallel_property_matches
            .iter()
            .find(|record| record.match_id == id)
            .unwrap();
        assert_eq!(finding["value"], record.left[field]);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn merge_replay_archive_reopens_with_input_revision_and_stale_outcome() {
    use etchline::model::SymbolResolutionReplay;
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::process::Command;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("symbols.etch");
    write_symbol_merge_fixture(&path, "R9");
    let digest = with_project(&path, true, |project| {
        let digest = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(project.board(1)?)?)
        );
        project.apply(4, |board| {
            board
                .symbol_resolution_replays
                .push(SymbolResolutionReplay {
                    decision_id: "approved-rename".into(),
                    match_id: "resistor".into(),
                    ancestor_revision: 1,
                    ancestor_snapshot_sha256: digest.clone(),
                    selected_reference: "R9".into(),
                    reviewer: "Jo".into(),
                });
            Ok(())
        })?;
        Ok(digest)
    })
    .unwrap();
    let archive = workspace.join("replay.zip");
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["merge-replay", "5", "approved-rename", "0"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    let copy = offline.join("copied.zip");
    fs::copy(&archive, &copy).unwrap();
    zip::ZipArchive::new(fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read = |name| {
        serde_json::from_slice::<serde_json::Value>(&fs::read(offline.join(name)).unwrap()).unwrap()
    };
    let input = read("replay-inputs.json");
    let outcome = read("replay-outcome.json");
    assert_eq!(input["revision"], 5);
    assert_eq!(input["decision"]["ancestor_revision"], 1);
    assert_eq!(input["decision"]["ancestor_snapshot_sha256"], digest);
    assert_eq!(input["candidate_ancestor_revision"], 0);
    assert_ne!(
        input["candidate_ancestor_snapshot_sha256"],
        input["decision"]["ancestor_snapshot_sha256"]
    );
    assert_eq!(outcome, stdout);
    assert_eq!(outcome["revision"], input["revision"]);
    assert_eq!(outcome["decision"], input["decision"]);
    assert_eq!(outcome["status"], "stale_ancestor");
    assert!(outcome["replay_reference"].is_null());
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_layout_move_fixture(path: &std::path::Path, left_target: i32) {
    use etchline::model::FootprintMoveMatch;
    use serde_json::json;

    let apply = |board: &mut etchline::model::Board, input: serde_json::Value| {
        edit(board, serde_json::from_value(input)?, etchline::parts::get)
    };
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for (reference, x) in [("R1", 10), ("R2", 70)] {
                apply(
                    board,
                    json!({"op":"place","id":reference,"part":"R-0805","library_revision":1,
                    "at":[x,10],"rotation":0,"side":"top"}),
                )?;
            }
            Ok(())
        })?;
        project.apply(1, |board| {
            apply(
                board,
                json!({
                    "op":"move_component","id":"R1","at":[left_target,10],"rotation":0,"side":"top",
                }),
            )
        })?;
        project.undo(2)?;
        project.apply(3, |board| {
            apply(
                board,
                json!({"op":"move_component","id":"R2","at":[77,10],"rotation":0,"side":"top"}),
            )?;
            board.footprint_move_matches.push(FootprintMoveMatch {
                match_id: "placement".into(),
                ancestor_revision: 1,
                left_revision: 2,
                right_revision: 4,
                references: ["R1".to_owned(), "R2".to_owned()].into(),
            });
            Ok(())
        })
    })
    .unwrap();
    let mut fixture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    fixture["revisions"][3]["parent"] = json!(1);
    std::fs::write(path, serde_json::to_vec(&fixture).unwrap()).unwrap();
}

fn inspect_layout_moves(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["layout-moves", "4", "placement"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_layout_move_report_identifies_sources_and_both_proposals() {
    let workspace = cli_path_workspace();
    let path = workspace.join("layout.etch");
    write_layout_move_fixture(&path, 17);
    let before = std::fs::read(&path).unwrap();
    let report = inspect_layout_moves(&path);
    assert_eq!(report["revision"], 4);
    assert_eq!(report["match"]["ancestor_revision"], 1);
    assert_eq!(report["match"]["left_revision"], 2);
    assert_eq!(report["match"]["right_revision"], 4);
    assert_eq!(report["conflicts"], serde_json::json!([]));
    assert_eq!(report["proposed_moves"][0]["reference"], "R1");
    assert_eq!(
        report["proposed_moves"][0]["to"]["at_um"],
        serde_json::json!([17000, 10000])
    );
    assert_eq!(report["proposed_moves"][1]["reference"], "R2");
    assert_eq!(
        report["proposed_moves"][1]["to"]["at_um"],
        serde_json::json!([77000, 10000])
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_layout_move_proposals_are_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_layout_move_fixture(&controller, 17);
    write_layout_move_fixture(&power, 24);

    let first = inspect_layout_moves(&controller);
    let second = inspect_layout_moves(&power);
    assert_eq!(first["match"], second["match"]);
    assert_eq!(first["proposed_moves"][0]["reference"], "R1");
    assert_eq!(second["proposed_moves"][0]["reference"], "R1");
    assert_eq!(
        first["proposed_moves"][0]["to"]["at_um"],
        serde_json::json!([17000, 10000])
    );
    assert_eq!(
        second["proposed_moves"][0]["to"]["at_um"],
        serde_json::json!([24000, 10000])
    );
    assert_eq!(inspect_layout_moves(&controller), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn outline_review_links_an_overlap_to_its_corner_record() {
    use etchline::model::{OutlineBoundaryMatch, OutlineCornerMatch, Rect};
    use serde_json::{Value, json};

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("outline.etch");
    with_project(&path, true, |project| {
        let outline = |max| Some(Rect { min: [0, 0], max });
        project.apply(0, |board| {
            board.outline = outline([20000, 20000]);
            Ok(())
        })?;
        project.apply(1, |board| {
            board.outline = outline([30000, 20000]);
            Ok(())
        })?;
        project.undo(2)?;
        project.apply(3, |board| {
            board.outline = outline([20000, 31000]);
            board.outline_boundary_matches.push(OutlineBoundaryMatch {
                match_id: "outer".into(),
                ancestor_revision: 1,
                left_revision: 2,
                right_revision: 4,
                corners: [(
                    "far-corner".into(),
                    OutlineCornerMatch {
                        ancestor_index: 2,
                        left_index: 2,
                        right_index: 2,
                    },
                )]
                .into(),
            });
            Ok(())
        })
    })
    .unwrap();
    let mut fixture: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    fixture["revisions"][3]["parent"] = json!(1);
    std::fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["layout-outline", "4"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("outline-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let boundary = &report["boundaries"][0];
    let finding = &boundary["findings"][0];
    assert_eq!(report["revision"], 4);
    assert_eq!(finding["outcome"], "requires_review");
    assert_eq!(
        finding["explanation"],
        "Both branches moved this corner to different points."
    );
    let record: OutlineBoundaryMatch = serde_json::from_value(boundary["match"].clone()).unwrap();
    assert_eq!(record.match_id, "outer");
    let corner = &record.corners[finding["corner_id"].as_str().unwrap()];
    assert_eq!(finding["indices"], json!(corner));
    assert_eq!(finding["right_at_um"], json!([20000, 31000]));
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn layout_lock_archive_reopens_with_input_revision_and_blocked_rotation() {
    use etchline::model::LayoutLockMatch;
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("lock.etch");
    let archive = workspace.join("layout-lock.zip");
    let operation = |board: &mut etchline::model::Board, input| {
        edit(board, serde_json::from_value(input)?, etchline::parts::get)
    };
    with_project(&path, true, |project| {
        project.apply(0, |board| operation(board, json!({"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"})))?;
        project.apply(1, |board| operation(board, json!({"op":"set_component_lock","id":"R1","locked":true})))?;
        project.undo(2)?;
        project.apply(3, |board| {
            operation(board, json!({"op":"move_component","id":"R1","at":[5,5],"rotation":90,"side":"top"}))?;
            board.layout_lock_matches.push(LayoutLockMatch {
                match_id: "rotation-review".into(), reference: "R1".into(),
                ancestor_revision: 1, left_revision: 2, right_revision: 4,
            });
            Ok(())
        })
    }).unwrap();
    let mut fixture: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    fixture["revisions"][3]["parent"] = json!(1);
    fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["layout-lock", "4", "rotation-review"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout: Value = serde_json::from_slice(&output.stdout).unwrap();
    let copy = offline.join("copied.zip");
    fs::copy(&archive, &copy).unwrap();
    zip::ZipArchive::new(fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let inputs = read("lock-inputs.json");
    let outcome = read("lock-outcome.json");
    assert_eq!(inputs["revision"], 4);
    assert_eq!(inputs["match"]["reference"], "R1");
    assert_eq!(inputs["snapshot_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(inputs["left"]["locked"], true);
    assert_eq!(inputs["right"]["rotation_mdeg"], 90000);
    assert_eq!(outcome, stdout);
    assert_eq!(outcome["revision"], inputs["revision"]);
    assert_eq!(outcome["match"], inputs["match"]);
    assert_eq!(outcome["outcome"], "rotation_blocked_by_lock");
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_reviewers_fixture(path: &std::path::Path, disciplines: &[&str]) {
    use etchline::model::ReviewerAssignment;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            board.reviewer_assignments.push(ReviewerAssignment {
                package_id: "pilot".into(),
                reviewer_id: "jo".into(),
                disciplines: disciplines.iter().map(|name| (*name).into()).collect(),
            });
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_reviewers(path: &std::path::Path, revision: &str) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["approval-reviewers", revision, "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_reviewer_report_names_package_revision_and_disciplines() {
    let workspace = cli_path_workspace();
    let path = workspace.join("approval.etch");
    write_reviewers_fixture(&path, &["manufacturing", "electrical"]);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_reviewers(&path, "1"),
        serde_json::json!({
            "revision":1,"package_id":"pilot","outcome":"assigned",
            "reviewers":{"jo":["electrical","manufacturing"]},
        })
    );
    assert_eq!(
        inspect_reviewers(&path, "0"),
        serde_json::json!({
            "revision":0,"package_id":"pilot","outcome":"no_assignments","reviewers":{},
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reviewer_assignments_are_scoped_to_each_project() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_reviewers_fixture(&controller, &["electrical", "manufacturing"]);
    write_reviewers_fixture(&power, &["purchasing"]);

    let first = inspect_reviewers(&controller, "1");
    let second = inspect_reviewers(&power, "1");
    assert_eq!(first["package_id"], second["package_id"]);
    assert_eq!(first["revision"], second["revision"]);
    assert_eq!(
        first["reviewers"]["jo"],
        serde_json::json!(["electrical", "manufacturing"])
    );
    assert_eq!(second["reviewers"]["jo"], serde_json::json!(["purchasing"]));
    assert_eq!(inspect_reviewers(&controller, "1"), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_rejection_finding_points_to_the_original_reason() {
    use etchline::model::{RejectionVote, ReviewerAssignment};
    use serde_json::Value;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("review.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.reviewer_assignments.push(ReviewerAssignment {
                package_id: "pilot".into(),
                reviewer_id: "jo".into(),
                disciplines: ["electrical".into()].into(),
            });
            Ok(())
        })?;
        project.record_rejection(
            1,
            RejectionVote {
                package_id: "pilot".into(),
                event_id: "reset-check".into(),
                reviewer_id: "jo".into(),
                discipline: "electrical".into(),
                vote_number: 0,
                reason: "Check the reset polarity.".into(),
            },
        )?;
        Ok(())
    })
    .unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["approval-rejections", "2", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("rejections.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let finding = &report["findings"][0];
    assert_eq!(finding["code"], "review_rejected");
    assert_eq!(finding["explanation"], "Check the reset polarity.");
    with_project(&path, false, |project| {
        let votes = project.rejection_history(
            report["revision"].as_u64().unwrap(),
            finding["record"]["package_id"].as_str().unwrap(),
        )?;
        let record = votes
            .into_iter()
            .find(|vote| vote.event_id == finding["record"]["event_id"].as_str().unwrap())
            .unwrap();
        assert_eq!(finding["explanation"], record.reason);
        assert_eq!(finding["vote_number"], record.vote_number);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn approval_transfer_archive_reopens_with_a_fresh_design_review() {
    use etchline::model::{
        ApprovalQuorum, ApprovalTransfer, DisciplineApproval, ReviewerAssignment,
    };
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("original.etch");
    let archive = workspace.join("approval-copy.zip");
    let anchor = with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.reviewer_assignments.push(ReviewerAssignment {
                package_id: "pilot".into(),
                reviewer_id: "jo".into(),
                disciplines: ["electrical".into()].into(),
            });
            board.approval_quorums.push(ApprovalQuorum {
                package_id: "pilot".into(),
                required: [("electrical".into(), 1)].into(),
                approvals: [DisciplineApproval {
                    discipline: "electrical".into(),
                    reviewer_id: "jo".into(),
                }]
                .into(),
            });
            Ok(())
        })?;
        let digest = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(project.board(1)?)?)
        );
        project.apply(1, |board| {
            board.approval_transfers.push(ApprovalTransfer {
                transfer_id: "pilot-copy".into(),
                package_id: "pilot".into(),
                source_revision: 1,
                source_snapshot_sha256: digest.clone(),
            });
            Ok(())
        })?;
        Ok(digest)
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["approval-transfer", "2", "pilot-copy"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let stdout: Value = serde_json::from_slice(&output.stdout).unwrap();

    let relocated = offline.join("copy.zip");
    fs::copy(archive, &relocated).unwrap();
    zip::ZipArchive::new(fs::File::open(relocated).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let evidence: Value =
        serde_json::from_slice(&fs::read(offline.join("transfer-evidence.json")).unwrap()).unwrap();
    assert_eq!(evidence, stdout);
    assert_eq!(evidence["revision"], 2);
    assert_eq!(evidence["transfer"]["source_revision"], 1);
    assert_eq!(evidence["transfer"]["source_snapshot_sha256"], anchor);
    assert_eq!(evidence["outcome"], "fresh_approval_required");
    assert_eq!(evidence["source"]["satisfied"], true);
    with_project(&offline.join("design.etch"), false, |copy| {
        assert_eq!(copy.head(), 0);
        assert_eq!(evidence["copied"], copy.approval_quorum_report(0, "pilot")?);
        assert_eq!(evidence["copied"]["satisfied"], false);
        assert!(copy.board(0)?.approval_quorums[0].approvals.is_empty());
        Ok(())
    })
    .unwrap();
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_block_ports_fixture(path: &std::path::Path, port: &str, net: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for operation in [
                json!({"op":"define_sheet_template","id":"power","name":"Power stage",
                "ports":[{"name":port,"net":net,"direction":"input","supply":true}]}),
                json!({"op":"instantiate_sheet_template","path":"root/source","template":"power"}),
            ] {
                edit(
                    board,
                    serde_json::from_value(operation)?,
                    etchline::parts::get,
                )?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_block_ports(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["block-ports", "1", "root/source"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_block_ports_report_template_instance_and_unbound_supply() {
    let workspace = cli_path_workspace();
    let path = workspace.join("block.etch");
    write_block_ports_fixture(&path, "VIN", "input");
    let before = std::fs::read(&path).unwrap();
    let report = inspect_block_ports(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["instance"], "root/source");
    assert_eq!(report["template_id"], "power");
    assert_eq!(
        report["ports"][0],
        serde_json::json!({
            "port":"VIN","local_net":"input","direction":"input","supply":true,
            "resolved_net":"root/source/input","parent_net":null,"status":"unbound_supply",
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_block_ports_are_isolated_between_projects() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_block_ports_fixture(&controller, "VIN", "input");
    write_block_ports_fixture(&power, "VBUS", "usb-power");

    let first = inspect_block_ports(&controller);
    let second = inspect_block_ports(&power);
    assert_eq!(first["template_id"], second["template_id"]);
    assert_eq!(first["instance"], second["instance"]);
    assert_eq!(first["ports"][0]["port"], "VIN");
    assert_eq!(first["ports"][0]["resolved_net"], "root/source/input");
    assert_eq!(second["ports"][0]["port"], "VBUS");
    assert_eq!(second["ports"][0]["resolved_net"], "root/source/usb-power");
    assert_eq!(inspect_block_ports(&controller), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_block_isolation_finding_links_to_the_named_policy() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("pair.etch");
    with_project(&path, true, |project| project.apply(0, |board| {
        for operation in [
            json!({"op":"define_sheet_template","id":"cell","name":"Cell","ports":[
                {"name":"VIN","net":"input","direction":"input"}
            ]}),
            json!({"op":"define_sheet_template","id":"wrapper","name":"Wrapper","ports":[
                {"name":"SUPPLY","net":"feed","direction":"input"}
            ]}),
            json!({"op":"set_sheet_template_children","id":"wrapper","children":[
                {"name":"a","template":"cell"},{"name":"b","template":"cell"}
            ]}),
            json!({"op":"set_sheet_template_bindings","id":"wrapper","bindings":[
                {"child":"a","port":"VIN","parent_net":"feed"},{"child":"b","port":"VIN","parent_net":"feed"}
            ]}),
            json!({"op":"instantiate_sheet_template","path":"root/pair","template":"wrapper"}),
            json!({"op":"set_block_isolation","id":"pair-check",
                "policy":{"first":"root/pair/a","second":"root/pair/b","shared_ports":[]}}),
        ] {
            edit(board, serde_json::from_value(operation)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["block-isolation", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("isolation-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let record = &report["policies"][0];
    assert_eq!(record["policy_id"], "pair-check");
    assert_eq!(record["findings"][0]["outcome"], "unexpected_shared_net");
    assert_eq!(
        record["findings"][0]["explanation"],
        "This electrical net shares an undeclared local connection between the instances."
    );
    with_project(&path, false, |project| {
        assert_eq!(
            *record,
            project.block_isolation_report(1, record["policy_id"].as_str().unwrap())?
        );
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn block_version_archive_reopens_with_captured_definitions() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("library.etch");
    let archive = workspace.join("pin.zip");
    with_project(&path, true, |project| {
        let apply = |board: &mut etchline::model::Board, input| {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        };
        project.apply(0, |board| {
            apply(
                board,
                json!({"op":"define_sheet_template","id":"divider","name":"Divider"}),
            )?;
            apply(
                board,
                json!({"op":"set_sheet_template_parameters","id":"divider",
                "parameters":{"resistance":{"unit":"ohm","default":10000}}}),
            )?;
            apply(
                board,
                json!({"op":"pin_block_version","id":"divider-v7","template":"divider",
                "library_revision":7,"instance":"root/pinned"}),
            )
        })?;
        project.apply(1, |board| {
            apply(
                board,
                json!({"op":"set_sheet_template_parameters","id":"divider",
            "parameters":{"resistance":{"unit":"ohm","default":22000}}}),
            )
        })
    })
    .unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["block-version", "2", "divider-v7"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout: Value = serde_json::from_slice(&output.stdout).unwrap();
    let copy = offline.join("copied.zip");
    fs::copy(archive, &copy).unwrap();
    zip::ZipArchive::new(fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let input = read("pin-inputs.json");
    let captured = read("captured-definitions.json");
    assert_eq!(input["revision"], 2);
    assert_eq!(input["snapshot_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(input["pin"]["library_revision"], 7);
    assert_eq!(captured, stdout);
    assert_eq!(input["pin"], captured["pin"]);
    let template = captured["pin"]["captured_template"].as_str().unwrap();
    assert_eq!(
        captured["captured_templates"][template]["parameters"]["resistance"]["default"],
        10000
    );
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_block_migration_fixture(path: &std::path::Path, target_port: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"host","name":"Host","ports":[{"name":"FEED","net":"power","direction":"input"}]}),
                json!({"op":"define_sheet_template","id":"cell-v1","name":"Cell v1","ports":[{"name":"VIN","net":"old-input","direction":"input"}]}),
                json!({"op":"define_sheet_template","id":"cell-v2","name":"Cell v2","ports":[{"name":target_port,"net":"new-input","direction":"input"}]}),
                json!({"op":"set_sheet_template_children","id":"host","children":[{"name":"stage","template":"cell-v1"}]}),
                json!({"op":"set_sheet_template_bindings","id":"host","bindings":[{"child":"stage","port":"VIN","parent_net":"power"}]}),
                json!({"op":"instantiate_sheet_template","path":"root/assembly","template":"host"}),
                json!({"op":"set_block_port_migration","id":"power-upgrade","migration":{
                    "parent_template":"host","child":"stage","source_template":"cell-v1","target_template":"cell-v2",
                    "port_map":{"VIN":target_port}
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })?;
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({"op":"apply_block_port_migration","id":"power-upgrade"}))?;
            edit(board, input, etchline::parts::get)
        })
    }).unwrap();
}

fn inspect_block_migration(path: &std::path::Path, revision: &str) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["block-port-migration", revision, "power-upgrade"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_block_port_migration_reports_the_retained_parent_net() {
    let workspace = cli_path_workspace();
    let path = workspace.join("upgrade.etch");
    write_block_migration_fixture(&path, "VCC");
    let before = std::fs::read(&path).unwrap();
    let source = inspect_block_migration(&path, "1");
    let target = inspect_block_migration(&path, "2");
    assert_eq!(source["revision"], 1);
    assert_eq!(source["outcome"], "source_selected");
    assert_eq!(
        source["current_bindings"],
        serde_json::json!({"VIN":"power"})
    );
    assert_eq!(target["revision"], 2);
    assert_eq!(target["migration_id"], "power-upgrade");
    assert_eq!(target["migration"]["source_template"], "cell-v1");
    assert_eq!(target["migration"]["target_template"], "cell-v2");
    assert_eq!(target["outcome"], "target_selected");
    assert_eq!(
        target["current_bindings"],
        serde_json::json!({"VCC":"power"})
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_port_migrations_are_isolated_between_projects() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_block_migration_fixture(&controller, "VCC");
    write_block_migration_fixture(&power, "VBUS");

    let first = inspect_block_migration(&controller, "2");
    let second = inspect_block_migration(&power, "2");
    assert_eq!(first["migration_id"], second["migration_id"]);
    assert_eq!(
        first["migration"]["target_template"],
        second["migration"]["target_template"]
    );
    assert_eq!(
        first["current_bindings"],
        serde_json::json!({"VCC":"power"})
    );
    assert_eq!(
        second["current_bindings"],
        serde_json::json!({"VBUS":"power"})
    );
    assert_eq!(inspect_block_migration(&controller, "2"), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_nested_upgrade_finding_links_to_the_saved_plan() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("upgrade.etch");
    write_block_migration_fixture(&path, "VCC");
    with_project(&path, true, |project| project.apply(2, |board| {
        for input in [
            json!({"op":"define_sheet_template","id":"host-v2","name":"Host v2"}),
            json!({"op":"set_sheet_template_children","id":"host-v2","children":[{"name":"stage","template":"cell-v2"}]}),
            json!({"op":"set_nested_upgrade_plan","id":"host-upgrade","targets":{
                "root/assembly":"host-v2","root/assembly/stage":"cell-v2"
            }}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["block-upgrade-review", "3"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("upgrade-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(&report_path).unwrap()).unwrap();
    let plan = &report["plans"][0];
    let finding = &plan["steps"][1];
    assert_eq!(report["revision"], 3);
    assert_eq!(plan["plan_id"], "host-upgrade");
    assert_eq!(finding["path"], "root/assembly");
    assert_eq!(
        finding["target_template"],
        plan["plan"]["targets"]["root/assembly"]
    );
    assert_eq!(finding["prerequisites"], json!(["root/assembly/stage"]));
    assert_eq!(
        finding["explanation"],
        "Upgrade the selected descendants before replacing their parent definition."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn block_upgrade_archive_reopens_with_the_failed_step_and_revision() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("upgrade.etch");
    let archive = workspace.join("rollback.zip");
    with_project(&path, true, |project| project.apply(0, |board| {
        let mut ops = vec![
            json!({"op":"define_sheet_template","id":"host","name":"Host","ports":[{"name":"FEED","net":"power","direction":"input"}]}),
            json!({"op":"define_sheet_template","id":"cell-v1","name":"Cell v1","ports":[{"name":"VIN","net":"old-input","direction":"input"}]}),
            json!({"op":"define_sheet_template","id":"cell-v2","name":"Cell v2","ports":[{"name":"VCC","net":"new-input","direction":"input"}]}),
        ];
        let children = ["first", "second", "third"];
        ops.push(json!({"op":"set_sheet_template_children","id":"host","children":
            children.map(|name| json!({"name":name,"template":"cell-v1"}))
        }));
        ops.push(json!({"op":"set_sheet_template_bindings","id":"host","bindings":
            children.map(|child| json!({"child":child,"port":"VIN","parent_net":"power"}))
        }));
        ops.push(json!({"op":"instantiate_sheet_template","path":"root/assembly","template":"host"}));
        for child in children {
            let map = if child == "third" { json!({}) } else { json!({"VIN":"VCC"}) };
            ops.push(json!({"op":"set_block_port_migration","id":child,"migration":{
                "parent_template":"host","child":child,"source_template":"cell-v1","target_template":"cell-v2","port_map":map
            }}));
        }
        ops.push(json!({"op":"set_block_upgrade_batch","id":"all","migrations":children}));
        for operation in ops {
            edit(board, serde_json::from_value(operation)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();

    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["block-upgrade-batch", "1", "all"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let stdout: Value = serde_json::from_slice(&output.stdout).unwrap();
    let copy = offline.join("copy.zip");
    fs::copy(archive, &copy).unwrap();
    zip::ZipArchive::new(fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let inputs = read("upgrade-inputs.json");
    let outcome = read("upgrade-outcome.json");
    assert_eq!(inputs["revision"], 1);
    assert_eq!(inputs["migrations"], json!(["first", "second", "third"]));
    assert_eq!(outcome, stdout);
    assert_eq!(outcome["revision"], inputs["revision"]);
    assert_eq!(outcome["outcome"], "rolled_back");
    assert_eq!(outcome["prepared_on_copy"], json!(["first", "second"]));
    assert_eq!(outcome["failed_migration"], "third");
    assert_eq!(outcome["persisted"], false);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_bus_range_fixture(path: &std::path::Path, prefix: &str, first: u16, last: u16) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let operation = serde_json::from_value(serde_json::json!({
                "op":"define_bus_range","id":"data","prefix":prefix,"first":first,"last":last,
            }))?;
            edit(board, operation, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_bus_range(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["bus-range", "1", "data"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_bus_range_reports_the_source_and_descending_members() {
    let workspace = cli_path_workspace();
    let path = workspace.join("bus.etch");
    write_bus_range_fixture(&path, "D", 7, 0);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_bus_range(&path),
        serde_json::json!({
            "revision":1,"bus_id":"data","range":{"prefix":"D","first":7,"last":0},
            "direction":"descending","indices":[7,6,5,4,3,2,1,0],"members":["D7","D6","D5","D4","D3","D2","D1","D0"],
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_bus_ranges_are_isolated_between_projects() {
    let workspace = cli_path_workspace();
    let controller = workspace.join("controller.etch");
    let power = workspace.join("power.etch");
    write_bus_range_fixture(&controller, "D", 7, 0);
    write_bus_range_fixture(&power, "IO", 3, 1);
    let first = inspect_bus_range(&controller);
    let second = inspect_bus_range(&power);
    assert_eq!(first["bus_id"], second["bus_id"]);
    assert_eq!(first["members"][0], "D7");
    assert_eq!(second["members"], serde_json::json!(["IO3", "IO2", "IO1"]));
    assert_eq!(inspect_bus_range(&controller), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_bus_slice_finding_identifies_the_rejected_record() {
    use serde_json::{Value, json};

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("bus.etch");
    write_bus_range_fixture(&path, "D", 7, 0);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let edit_input = serde_json::from_value(json!({
                "op":"define_bus_slice_connection","id":"header","slice":{
                    "source":"data","first":7,"last":4,"destinations":["J3","J2","J1","J0","Jextra"]
                },
            }))?;
            edit(board, edit_input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["bus-slice-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_file = offline.join("bus-slice.json");
    std::fs::write(&report_file, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_file).unwrap()).unwrap();
    let rejected = &report["connections"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(rejected["connection_id"], "header");
    assert_eq!(
        rejected["finding"]["connection_id"],
        rejected["connection_id"]
    );
    assert_eq!(rejected["finding"]["code"], "bus_slice_width_mismatch");
    assert_eq!(
        rejected["finding"]["explanation"],
        "The slice has 4 bits but 5 destinations were supplied."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn bus_alias_evidence_reopens_with_source_identity_and_resolution() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("bus.etch");
    let archive = workspace.join("aliases.zip");
    write_bus_range_fixture(&path, "D", 7, 0);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for id in ["strobe", "sample"] {
                let input = serde_json::from_value(json!({
                    "op":"define_bus_bit_alias","id":id,"target":{"range":"data","index":7},
                }))?;
                edit(board, input, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();

    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["bus-aliases", "2"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let copied = offline.join("aliases.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(&copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("bus-alias-source.json");
    let outcome = read("bus-alias-outcome.json");
    let same_source = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "2"])
        .output()
        .unwrap();
    assert!(
        same_source.status.success(),
        "{}",
        String::from_utf8_lossy(&same_source.stderr)
    );
    assert_eq!(
        source,
        serde_json::from_slice::<Value>(&same_source.stdout).unwrap()
    );
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&cli.stdout).unwrap()
    );
    assert_eq!(outcome["revision"], source["revision"]);
    assert_eq!(
        outcome["bits"],
        json!([{
            "range":"data","index":7,"member":"D7","aliases":["sample","strobe"],"outcome":"resolved",
        }])
    );
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_pin_bank_fixture(path: &std::path::Path, supply_mv: u16) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let operation = serde_json::from_value(serde_json::json!({
                "op":"set_pin_bank_voltage","device":"FPGA1","bank":"BANK0",
                "voltage":{"supply_mv":supply_mv,"requests_mv":{"A3":3300}},
            }))?;
            edit(board, operation, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_pin_bank(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["pin-bank-voltage", "1", "FPGA1", "BANK0"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_pin_bank_report_identifies_the_bank_and_voltage_mismatch() {
    let workspace = cli_path_workspace();
    let path = workspace.join("pins.etch");
    write_pin_bank_fixture(&path, 1800);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_pin_bank(&path),
        serde_json::json!({
            "revision":1,"device":"FPGA1","bank":"BANK0","supply_mv":1800,"outcome":"voltage_mismatch",
            "pins":[{"pin":"A3","requested_mv":3300,"outcome":"voltage_mismatch"}],
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_pin_bank_reports_follow_the_opened_project() {
    let workspace = cli_path_workspace();
    let low_path = workspace.join("low.etch");
    let high_path = workspace.join("high.etch");
    write_pin_bank_fixture(&low_path, 1800);
    write_pin_bank_fixture(&high_path, 3300);
    let low = inspect_pin_bank(&low_path);
    let high = inspect_pin_bank(&high_path);
    for field in ["revision", "device", "bank"] {
        assert_eq!(low[field], high[field]);
    }
    assert_eq!(low["supply_mv"], 1800);
    assert_eq!(low["outcome"], "voltage_mismatch");
    assert_eq!(high["supply_mv"], 3300);
    assert_eq!(high["outcome"], "matches_supply");
    assert_eq!(inspect_pin_bank(&low_path), low);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_pin_pair_finding_identifies_the_pair_and_banks() {
    use serde_json::{Value, json};

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("pair.etch");
    write_pin_bank_fixture(&path, 3300);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_pin_bank_voltage","device":"FPGA1","bank":"BANK1",
                "voltage":{"supply_mv":1800,"requests_mv":{"B7":1800}}}),
                json!({"op":"set_planned_pin_pair","device":"FPGA1","id":"pair-one",
                "pair":{"positive":"A3","negative":"B7"}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["pin-pair-review", "2", "FPGA1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("pin-pairs.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let review: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let pair = &review["pairs"][0];
    assert_eq!(review["revision"], 2);
    assert_eq!(pair["pair_id"], "pair-one");
    assert_eq!(pair["finding"]["pair_id"], pair["pair_id"]);
    assert_eq!(
        pair["banks"],
        json!({"positive":["BANK0"],"negative":["BANK1"]})
    );
    assert_eq!(pair["finding"]["code"], "cross_bank");
    assert_eq!(
        pair["finding"]["explanation"],
        "Both pins in a pair must belong to the same bank."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pin_package_archive_reopens_with_revision_and_reassignment() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("pinplan.etch");
    with_project(&path, true, |project| project.apply(0, |board| {
        for (id, pin) in [("OLD","A1"),("NEW","B1")] {
            let source = json!({"op":"footprint","id":id,"revision":1,"description":id,"source":"Fixture",
                "pads":{(pin):{"at":[0,0],"diameter":1}}});
            edit(board, serde_json::from_value(source)?, etchline::parts::get)?;
        }
        let input = json!({"op":"set_pin_package_migration","device":"FPGA1","id":"updated",
            "migration":{"source":{"part":"OLD","library_revision":1},
                "target":{"part":"NEW","library_revision":1},"balls":{"A1":"A1"}}});
        edit(board, serde_json::from_value(input)?, etchline::parts::get)
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let zip_path = workspace.join("pinplan.zip");
    let run_tx = |args: &[&str], destination: Option<&std::path::Path>| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"));
        command.arg("tx").arg(&path).args(args);
        if let Some(output) = destination {
            command.arg(output);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let report = run_tx(
        &["pin-package-migration", "1", "FPGA1", "updated"],
        Some(&zip_path),
    );
    let identity = run_tx(&["snapshot-identity", "1"], None);
    let copied = offline.join("copy.zip");
    fs::copy(zip_path, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(&copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    assert_eq!(read("pinplan-source.json"), identity);
    assert_eq!(read("pinplan-outcome.json"), report);
    assert_eq!(report["revision"], identity["revision"]);
    assert_eq!(report["migration_id"], "updated");
    assert_eq!(report["outcome"], "reassignment_required");
    assert_eq!(report["mappings"][0]["outcome"], "missing_target_ball");
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_firmware_gpio_fixture(path: &std::path::Path, signals: serde_json::Value) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
        let input = serde_json::from_value(serde_json::json!({
            "op":"set_firmware_gpio_map","id":"control","map":{"device":"MCU1","signals":signals},
        }))?;
        edit(board, input, etchline::parts::get)
    })
    })
    .unwrap();
}

fn inspect_firmware_gpio(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["firmware-gpio", "1", "control"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_firmware_gpio_report_identifies_colliding_signals() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("controller.etch");
    write_firmware_gpio_fixture(&path, json!({"wake-up":"A1","wake_up":"B2"}));
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_firmware_gpio(&path),
        json!({
            "revision":1,"map_id":"control","device":"MCU1","outcome":"name_collision",
            "bindings":[],"collisions":[{"name":"GPIO_WAKE_UP","candidates":[
                {"signal":"wake-up","pin":"A1"},{"signal":"wake_up","pin":"B2"}
            ]}],
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_firmware_gpio_mapping_is_scoped_to_the_open_project() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let a_path = workspace.join("left.etch");
    let b_path = workspace.join("right.etch");
    write_firmware_gpio_fixture(&a_path, json!({"irq":"A1"}));
    write_firmware_gpio_fixture(&b_path, json!({"irq":"B2"}));
    let a = inspect_firmware_gpio(&a_path);
    let b = inspect_firmware_gpio(&b_path);
    for field in ["revision", "map_id", "device", "outcome"] {
        assert_eq!(a[field], b[field]);
    }
    assert_eq!(
        a["bindings"],
        json!([{"name":"GPIO_IRQ","signal":"irq","pin":"A1"}])
    );
    assert_eq!(
        b["bindings"],
        json!([{"name":"GPIO_IRQ","signal":"irq","pin":"B2"}])
    );
    assert_eq!(inspect_firmware_gpio(&a_path), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_mux_finding_identifies_the_table_and_conflicting_pad() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("mux.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_firmware_mux_table","id":"io",
                "table":{"device":"MCU1","functions":{"spi-clock":"A3","uart-tx":"A3"}},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["firmware-mux-review", "1", "MCU1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("mux.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let table = &report["tables"][0];
    let finding = &table["findings"][0];
    assert_eq!(report["revision"], 1);
    assert_eq!(table["table_id"], "io");
    assert_eq!(finding["table_id"], table["table_id"]);
    assert_eq!(finding["pad"], table["table"]["functions"]["spi-clock"]);
    assert_eq!(finding["functions"], json!(["spi-clock", "uart-tx"]));
    assert_eq!(
        finding["explanation"],
        "Pad A3 is assigned to more than one peripheral function."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn firmware_map_archive_reopens_with_source_snapshots_and_changed_interrupt() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("firmware.etch");
    write_firmware_gpio_fixture(&path, json!({"irq":"A1","wait":"C7"}));
    with_project(&path, true, |project| {
        for (revision, input) in [
            (
                1,
                json!({"op":"set_firmware_gpio_map","id":"control","map":{
                    "device":"MCU1","signals":{"irq":"B2","wait":"C7"},
                }}),
            ),
            (
                2,
                json!({"op":"set_firmware_map_comparison","id":"review","comparison":{
                    "map_id":"control","from_revision":1,"to_revision":2,
                }}),
            ),
        ] {
            project.apply(revision, |board| {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)
            })?;
        }
        Ok(())
    })
    .unwrap();

    let before = fs::read(&path).unwrap();
    let archive = workspace.join("firmware.zip");
    let command = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["firmware-map-comparison", "3", "review"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        command.status.success(),
        "{}",
        String::from_utf8_lossy(&command.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let sources = read("firmware-inputs.json");
    let outcome = read("firmware-outcome.json");
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&command.stdout).unwrap()
    );
    assert_eq!(outcome["revision"], sources["comparison"]["revision"]);
    assert_eq!(outcome["comparison"]["map_id"], sources["map_id"]);
    assert_eq!(
        outcome["comparison"]["from_revision"],
        sources["from"]["revision"]
    );
    assert_eq!(
        outcome["comparison"]["to_revision"],
        sources["to"]["revision"]
    );
    assert_ne!(sources["from"]["snapshot_id"], sources["to"]["snapshot_id"]);
    assert_eq!(
        outcome["changes"],
        json!([{"signal":"irq","old_pin":"A1","new_pin":"B2"}])
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_power_sequence_fixture(path: &std::path::Path, dependencies: serde_json::Value) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_rail_enable_dependencies","id":"boot","enable_dependencies":dependencies,
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_power_sequence(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["power-sequence", "1", "boot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_power_sequence_report_identifies_the_input_and_cycle() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("rails.etch");
    let dependencies = json!({"avdd":["dvdd"],"dvdd":["avdd"]});
    write_power_sequence_fixture(&path, dependencies.clone());
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_power_sequence(&path),
        json!({
            "revision":1,"sequence_id":"boot","enable_dependencies":dependencies,"outcome":"enable_cycle",
            "enable_order":[],"blocked_rails":["avdd","dvdd"],"cycle_rails":["avdd","dvdd"],
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_power_sequence_reports_follow_the_open_project() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let cyclic = workspace.join("cyclic.etch");
    let independently_ordered = workspace.join("ordered.etch");
    write_power_sequence_fixture(&cyclic, json!({"avdd":["dvdd"],"dvdd":["avdd"]}));
    write_power_sequence_fixture(&independently_ordered, json!({"avdd":["dvdd"],"dvdd":[]}));
    let a = inspect_power_sequence(&cyclic);
    let b = inspect_power_sequence(&independently_ordered);
    assert_eq!(a["sequence_id"], b["sequence_id"]);
    assert_eq!(a["revision"], b["revision"]);
    assert_eq!(a["outcome"], "enable_cycle");
    assert_eq!(b["outcome"], "ordered");
    assert_eq!(b["enable_order"], json!(["dvdd", "avdd"]));
    assert_eq!(inspect_power_sequence(&cyclic), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_shutdown_finding_references_the_rail_constraint_and_reason() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("shutdown.etch");
    write_power_sequence_fixture(&path, json!({"cpu":[],"storage":[]}));
    with_project(&path, true, |project| {
        project.apply(1, |board| {
        let input = serde_json::from_value(json!({
            "op":"set_rail_shutdown_constraint","sequence_id":"boot","rail":"storage",
            "constraint":{"after":["cpu"],"reason":"Retain storage until CPU shutdown completes."},
        }))?;
        edit(board, input, etchline::parts::get)
    })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["power-shutdown-review", "2", "boot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("shutdown.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["rail"], "storage");
    assert_eq!(finding["after"], report["constraints"]["storage"]["after"]);
    assert_eq!(
        finding["explanation"],
        "Retain storage until CPU shutdown completes."
    );
    assert_eq!(
        finding["explanation"],
        report["constraints"]["storage"]["reason"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn brownout_archive_reopens_with_revision_and_asserted_reset() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("power.etch");
    write_power_sequence_fixture(&path, json!({"core":[]}));
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":5000}}),
                json!({"op":"set_reset_release","sequence_id":"boot","reset":"rst-n",
                "release":{"rail":"core","release_us":5000}}),
                json!({"op":"set_brownout_case","sequence_id":"boot","id":"short",
                "case":{"reset":"rst-n","dip_us":50,"recovery_us":300}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();

    let before = fs::read(&path).unwrap();
    let archive = workspace.join("brownout.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["power-brownout", "2", "boot", "short"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("brownout-source.json");
    let report = read("brownout-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["revision"], 2);
    assert_eq!(report["case_id"], "short");
    assert_eq!(report["outcome"], "reset_asserted");
    assert_eq!(
        report["transitions"],
        json!([{"time_us":0,"reset":"asserted"}])
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_power_budget_fixture(path: &std::path::Path, transmit_ua: u64) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for (id, load_ua) in [("sleep", 1000), ("transmit", transmit_ua)] {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_power_operating_mode","budget_id":"main","mode_id":id,
                    "mode":{"currents_ua":{"radio":load_ua}},
                }))?;
                edit(board, input, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_power_budget(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["power-budget-modes", "1", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_power_budget_report_identifies_the_budget_and_mode_totals() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("budget.etch");
    write_power_budget_fixture(&path, 20000);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_power_budget(&path),
        json!({
            "revision":1,"budget_id":"main","outcome":"calculated","modes":[
                {"mode_id":"sleep","currents_ua":{"radio":1000},"total_ua":1000},
                {"mode_id":"transmit","currents_ua":{"radio":20000},"total_ua":20000},
            ],
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_power_budget_modes_are_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_power_budget_fixture(&first, 20000);
    write_power_budget_fixture(&second, 90000);
    let a = inspect_power_budget(&first);
    let b = inspect_power_budget(&second);
    assert_eq!(a["budget_id"], b["budget_id"]);
    assert_eq!(a["modes"][1]["mode_id"], b["modes"][1]["mode_id"]);
    assert_eq!(a["modes"][1]["total_ua"], 20000);
    assert_eq!(b["modes"][1]["total_ua"], 90000);
    assert_eq!(inspect_power_budget(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_power_load_review_links_the_exclusive_peak_to_its_group() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("budget.etch");
    write_power_budget_fixture(&path, 20000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_power_load_group","budget_id":"main","id":"peak",
                "group":{"simultaneous_modes":[],"exclusive_modes":["sleep","transmit"]},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["power-load-review", "2", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("load-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let group = &report["groups"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["group_id"], group["group_id"]);
    assert_eq!(finding["code"], "exclusive_loads_use_maximum");
    assert_eq!(
        finding["selected_mode"],
        group["peak"]["selected_exclusive_mode"]
    );
    assert_eq!(
        finding["explanation"],
        "Only the largest mutually exclusive load contributes to the simultaneous peak."
    );
    assert_eq!(group["peak"]["peak_ua"], 20000);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn supply_headroom_archive_reopens_with_revision_and_shortfall() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("budget.etch");
    write_power_budget_fixture(&path, 101000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_power_load_group","budget_id":"main","id":"peak",
                "group":{"simultaneous_modes":["transmit"],"exclusive_modes":[]}}),
                json!({"op":"set_power_supply_limit","budget_id":"main","id":"usb",
                "supply":{"group_id":"peak","limit_ua":100000}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();

    let before = fs::read(&path).unwrap();
    let archive = workspace.join("headroom.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["power-headroom", "2", "main", "usb"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("power-budget-source.json");
    let report = read("power-budget-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["source_id"], "usb");
    assert_eq!(report["supply"]["group_id"], "peak");
    assert_eq!(report["outcome"], "exceeds_rating");
    assert_eq!(report["shortfall_ua"], 1000);
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_battery_capacity_fixture(path: &std::path::Path, derating_ppm: u32) {
    with_project(path, true, |project| project.apply(0, |board| {
        let edit_input = serde_json::from_value(serde_json::json!({
            "op":"set_battery_capacity","id":"main","capacity":{
                "nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":derating_ppm,
            },
        }))?;
        edit(board, edit_input, etchline::parts::get)
    })).unwrap();
}

fn inspect_battery_capacity(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["battery-capacity", "1", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_battery_capacity_report_identifies_inputs_and_estimate() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("battery.etch");
    write_battery_capacity_fixture(&path, 800000);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_battery_capacity(&path),
        json!({
            "revision":1,"battery_id":"main","outcome":"calculated",
            "capacity":{"nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":800000},
            "derated":{"available_capacity_uah":1600000,"available_energy_uwh":5920000},
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_battery_derating_is_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_battery_capacity_fixture(&first, 800000);
    write_battery_capacity_fixture(&second, 500000);
    let a = inspect_battery_capacity(&first);
    let b = inspect_battery_capacity(&second);
    assert_eq!(a["battery_id"], b["battery_id"]);
    assert_eq!(a["derated"]["available_capacity_uah"], 1600000);
    assert_eq!(b["derated"]["available_capacity_uah"], 1000000);
    assert_eq!(inspect_battery_capacity(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_battery_reserve_finding_links_to_the_capacity_reduction() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("battery.etch");
    write_battery_capacity_fixture(&path, 800000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_battery_reserve","battery_id":"main","id":"minimum","reserve_ppm":100000,
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["battery-reserve-review", "2", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("reserves.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let entry = &report["reserves"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["reserve_id"], entry["reserve_id"]);
    assert_eq!(finding["code"], "reserve_reduces_usable_energy");
    assert_eq!(
        finding["explanation"],
        "The reserve is withheld from derated battery capacity and energy."
    );
    assert_eq!(entry["reserved_energy_uwh"], 592000);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn battery_runtime_archive_reopens_with_revision_and_shorter_estimate() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("battery.etch");
    write_battery_capacity_fixture(&path, 800000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_battery_runtime_scenario","battery_id":"main","id":"idle",
                "scenario":{"baseline_idle_ua":10000,"comparison_idle_ua":20000},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("runtime.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["battery-runtime", "2", "main", "idle"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("runtime.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("battery-runtime-source.json");
    let report = read("battery-runtime-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["revision"], 2);
    assert_eq!(report["battery_id"], "main");
    assert_eq!(report["scenario_id"], "idle");
    assert_eq!(report["baseline"]["runtime_seconds"], 576000);
    assert_eq!(report["comparison"]["runtime_seconds"], 288000);
    assert_eq!(report["outcome"], "shorter");
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_dc_branch_fixture(path: &std::path::Path, length_um: u32) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_dc_copper_branch","network_id":"source","id":"feed","branch":{
                    "from":"supply","to":"load","length_um":length_um,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20,
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_dc_branch(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["dc-copper-branch", "1", "source", "feed"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_dc_copper_branch_report_identifies_inputs_and_resistance() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("network.etch");
    write_dc_branch_fixture(&path, 10000);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_dc_branch(&path),
        json!({
            "revision":1,"network_id":"source","branch_id":"feed",
            "branch":{"from":"supply","to":"load","length_um":10000,"width_um":1000,
                "thickness_um":20,"resistivity_nano_ohm_m":20},
            "resistance_nano_ohms":10000000,"outcome":"calculated",
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_dc_copper_branch_resistance_is_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_dc_branch_fixture(&first, 10000);
    write_dc_branch_fixture(&second, 20000);
    let a = inspect_dc_branch(&first);
    let b = inspect_dc_branch(&second);
    assert_eq!(a["network_id"], b["network_id"]);
    assert_eq!(a["branch_id"], b["branch_id"]);
    assert_eq!(a["resistance_nano_ohms"], 10000000);
    assert_eq!(b["resistance_nano_ohms"], 20000000);
    assert_eq!(inspect_dc_branch(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_dc_temperature_finding_identifies_the_record_and_branch() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("network.etch");
    write_dc_branch_fixture(&path, 10000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_dc_temperature_model","network_id":"source","id":"reference",
                "model":{"branch_id":"feed","coefficient_ppm_per_c":5000,
                    "reference_millic":20000,"temperature_millic":20000},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["dc-temperature-review", "2", "source"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("temperature.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let model = &report["models"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["model_id"], model["model_id"]);
    assert_eq!(finding["branch_id"], model["model"]["branch_id"]);
    assert_eq!(
        finding["explanation"],
        "At the reference temperature the copper resistance is unchanged."
    );
    assert_eq!(model["adjusted_nano_ohms"], model["base_nano_ohms"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn dc_island_archive_reopens_with_revision_and_floating_nodes() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("network.etch");
    write_dc_branch_fixture(&path, 10000);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_dc_copper_branch","network_id":"source","id":"island","branch":{
                    "from":"a","to":"b","length_um":10000,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20,
                }}),
                json!({"op":"set_dc_island_study","network_id":"source","id":"review",
                "study":{"source_potentials_uv":{"supply":3300000}}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("islands.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["dc-island-study", "2", "source", "review"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("dc-island-source.json");
    let report = read("dc-island-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["study_id"], "review");
    assert_eq!(report["floating_count"], 1);
    assert_eq!(
        report["components"][0]["node_voltages_uv"],
        json!({"a":null,"b":null})
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_dc_reference_fixture(path: &std::path::Path, references: &[&str]) {
    use serde_json::json;
    write_dc_branch_fixture(path, 10000);
    with_project(path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_dc_copper_branch","network_id":"source","id":"aux","branch":{
                    "from":"aux-source","to":"aux-return","length_um":10000,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20,
                }}),
                json!({"op":"set_dc_island_study","network_id":"source","id":"review",
                "study":{"source_potentials_uv":{"supply":3300000,"aux-source":1800000}}}),
                json!({"op":"set_dc_reference_selection","network_id":"source","id":"refs",
                "selection":{"study_id":"review","reference_nodes":references}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_dc_references(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["dc-reference-review", "2", "source", "refs"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_dc_reference_review_identifies_the_missing_source_reference() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("network.etch");
    write_dc_reference_fixture(&path, &["load"]);
    let before = std::fs::read(&path).unwrap();
    let report = inspect_dc_references(&path);
    assert_eq!(report["revision"], 2);
    assert_eq!(report["network_id"], "source");
    assert_eq!(report["selection_id"], "refs");
    assert_eq!(
        report["selection"],
        json!({"study_id":"review","reference_nodes":["load"]})
    );
    assert_eq!(report["outcome"], "missing_references");
    assert_eq!(report["components"][0]["sources"], json!(["aux-source"]));
    assert_eq!(report["components"][0]["outcome"], "missing_reference");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_dc_reference_selections_are_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_dc_reference_fixture(&first, &["load"]);
    write_dc_reference_fixture(&second, &["load", "aux-return"]);
    let a = inspect_dc_references(&first);
    let b = inspect_dc_references(&second);
    assert_eq!(a["network_id"], b["network_id"]);
    assert_eq!(a["selection_id"], b["selection_id"]);
    assert_eq!(a["missing_reference_count"], 1);
    assert_eq!(b["missing_reference_count"], 0);
    assert_eq!(b["outcome"], "ready");
    assert_eq!(inspect_dc_references(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_dc_operating_point_fixture(path: &std::path::Path) {
    use serde_json::json;

    with_project(path, true, |project| {
        project.apply(0, |board| {
        for (id, node, length) in [("feed","load",100000),("shunt","ground",1000000)] {
            let input = json!({"op":"set_dc_copper_branch","network_id":"main","id":id,"branch":{
                "from":"supply","to":node,"length_um":length,"width_um":1000,
                "thickness_um":20,"resistivity_nano_ohm_m":20,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        for input in [
            json!({"op":"set_dc_island_study","network_id":"main","id":"power",
                "study":{"source_potentials_uv":{"supply":1000000}}}),
            json!({"op":"set_dc_reference_selection","network_id":"main","id":"refs",
                "selection":{"study_id":"power","reference_nodes":["ground"]}}),
            json!({"op":"set_dc_fixed_current_study","network_id":"main","id":"loaded",
                "study":{"selection_id":"refs","sinks_ua":{"load":1000000}}}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })
    })
    .unwrap();
}

#[test]
fn offline_dc_voltage_finding_identifies_the_limit_and_node() {
    use serde_json::{Value, json};

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("network.etch");
    write_dc_operating_point_fixture(&path);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_dc_voltage_limit","network_id":"main","id":"load-min",
                "limit":{"study_id":"loaded","node":"load","minimum_uv":950000},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["dc-voltage-review", "2", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("voltage-review.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let check = &report["checks"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["limit_id"], check["limit_id"]);
    assert_eq!(finding["node"], check["limit"]["node"]);
    assert_eq!(finding["code"], "below_minimum");
    assert_eq!(
        finding["explanation"],
        "The solved node voltage is below the saved minimum."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn dc_current_balance_archive_reopens_with_revision_and_residual() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("dc.etch");
    write_dc_operating_point_fixture(&path);
    with_project(&path, true, |project| project.apply(1, |board| {
        let input = serde_json::from_value(json!({
            "op":"set_dc_current_balance_check","network_id":"main","id":"source-check",
            "check":{"study_id":"loaded","source_node":"supply","expected_ua":2000000,"tolerance_ua":1},
        }))?;
        edit(board, input, etchline::parts::get)
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("balance.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["dc-current-balance", "2", "main", "source-check"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("dc-balance-source.json");
    let report = read("dc-balance-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["revision"], 2);
    assert_eq!(report["check_id"], "source-check");
    assert_eq!(report["outcome"], "balanced");
    assert!(report["residual_ua"].as_f64().unwrap().abs() < 0.001);
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_thermal_loss_fixture(path: &std::path::Path, input_uw: u64) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_component_loss","id":"regulator","loss":{
                    "component":"U1","input_uw":input_uw,"output_uw":2000000,
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_thermal_loss(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["thermal-component-loss", "1", "regulator"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_thermal_loss_report_identifies_the_component_and_dissipation() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal.etch");
    write_thermal_loss_fixture(&path, 3000000);
    let before = std::fs::read(&path).unwrap();
    assert_eq!(
        inspect_thermal_loss(&path),
        json!({
            "revision":1,"loss_id":"regulator","outcome":"calculated",
            "loss":{"component":"U1","input_uw":3000000,"output_uw":2000000},
            "dissipated_uw":1000000,
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_thermal_component_loss_follows_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_thermal_loss_fixture(&first, 3000000);
    write_thermal_loss_fixture(&second, 2400000);
    let a = inspect_thermal_loss(&first);
    let b = inspect_thermal_loss(&second);
    assert_eq!(a["loss_id"], b["loss_id"]);
    assert_eq!(a["loss"]["component"], b["loss"]["component"]);
    assert_eq!(a["dissipated_uw"], 1000000);
    assert_eq!(b["dissipated_uw"], 400000);
    assert_eq!(inspect_thermal_loss(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_heatsink_finding_identifies_the_sink_and_its_component_losses() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("thermal.etch");
    write_thermal_loss_fixture(&path, 3000000);
    with_project(&path, true, |project| project.apply(1, |board| {
        for input in [
            json!({"op":"set_thermal_component_loss","id":"driver",
                "loss":{"component":"U2","input_uw":700000,"output_uw":200000}}),
            json!({"op":"set_thermal_shared_heatsink","id":"common","heatsink":{
                "loss_ids":["driver","regulator"],"ambient_millic":25000,"sink_to_ambient_mk_per_w":10000,
            }}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["thermal-heatsink-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("heatsinks.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let sink = &report["heatsinks"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["sink_id"], sink["sink_id"]);
    assert_eq!(finding["loss_ids"], sink["heatsink"]["loss_ids"]);
    assert_eq!(
        finding["explanation"],
        "All assigned component losses contribute to the common heatsink temperature."
    );
    assert_eq!(sink["sink_millic"], 40000);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn thermal_margin_archive_reopens_with_revision_and_unknown_margin() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("thermal.etch");
    write_thermal_loss_fixture(&path, 3000000);
    with_project(&path, true, |project| project.apply(1, |board| {
        for input in [
            json!({"op":"set_thermal_ambient_scenario","id":"ambient","scenario":{
                "loss_id":"regulator","ambient_millic":25000,"junction_to_ambient_mk_per_w":45000,
            }}),
            json!({"op":"set_thermal_temperature_margin","id":"review","margin":{"scenario_id":"ambient"}}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("margin.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["thermal-temperature-margin", "2", "review"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("thermal-margin-source.json");
    let report = read("thermal-margin-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["margin_id"], "review");
    assert_eq!(report["scenario_id"], "ambient");
    assert_eq!(report["outcome"], "unknown_margin");
    assert!(report["margin_mk"].is_null());
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_spice_model_fixture(path: &std::path::Path, relative_path: &str) {
    let model = path.parent().unwrap().join(relative_path);
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(model, "* Project-local SPICE fixture\n").unwrap();
    with_project(path, true, |project| project.apply(0, |board| {
        let input = serde_json::from_value(serde_json::json!({
            "op":"set_spice_local_model_file","id":"amplifier","model":{"relative_path":relative_path},
        }))?;
        edit(board, input, etchline::parts::get)
    })).unwrap();
}

fn inspect_spice_model(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["spice-model-file", "1", "amplifier"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_spice_model_file_report_identifies_the_model_and_path() {
    let workspace = cli_path_workspace();
    let path = workspace.join("spice.etch");
    write_spice_model_fixture(&path, "models/main.lib");
    let before = std::fs::read(&path).unwrap();
    let report = inspect_spice_model(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["model_id"], "amplifier");
    assert_eq!(report["relative_path"], "models/main.lib");
    assert_eq!(report["outcome"], "resolved");
    let resolved = std::path::Path::new(report["resolved_path"].as_str().unwrap());
    assert_eq!(
        resolved.canonicalize().unwrap(),
        workspace.join("models/main.lib").canonicalize().unwrap()
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_spice_local_model_files_are_scoped_to_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first/board.etch");
    let second = workspace.join("second/board.etch");
    write_spice_model_fixture(&first, "models/a.lib");
    write_spice_model_fixture(&second, "models/b.lib");
    let a = inspect_spice_model(&first);
    let b = inspect_spice_model(&second);
    assert_eq!(a["model_id"], b["model_id"]);
    assert_eq!(a["relative_path"], "models/a.lib");
    assert_eq!(b["relative_path"], "models/b.lib");
    assert_eq!(a["outcome"], "resolved");
    assert_eq!(b["outcome"], "resolved");
    assert_ne!(a["resolved_path"], b["resolved_path"]);
    assert_eq!(inspect_spice_model(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_spice_include_finding_names_the_graph_and_recursive_models() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("spice.etch");
    write_spice_model_fixture(&path, "models/amp.lib");
    with_project(&path, true, |project| project.apply(1, |board| {
        for input in [
            json!({"op":"set_spice_local_model_file","id":"bias","model":{"relative_path":"models/bias.lib"}}),
            json!({"op":"set_spice_include_graph","id":"main","graph":{
                "includes":{"amplifier":["bias"],"bias":["amplifier"]},
            }}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["spice-include-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_path = offline.join("spice-includes.json");
    std::fs::write(&report_path, output.stdout).unwrap();
    let report: Value = serde_json::from_slice(&std::fs::read(report_path).unwrap()).unwrap();
    let graph = &report["graphs"][0];
    let finding = &report["findings"][0];
    assert_eq!(report["revision"], 2);
    assert_eq!(finding["graph_id"], graph["graph_id"]);
    assert_eq!(finding["cycle_models"], json!(["amplifier", "bias"]));
    assert_eq!(finding["cycle_models"], graph["cycle_models"]);
    assert_eq!(
        finding["explanation"],
        "These local model dependencies form a recursive include cycle."
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn spice_share_archive_reopens_with_revision_and_only_shareable_model_bytes() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("spice.etch");
    write_spice_model_fixture(&path, "models/amp.lib");
    fs::write(workspace.join("models/amp.lib"), b"* Public fixture\xFF\n").unwrap();
    fs::write(workspace.join("models/bias.lib"), b"* Restricted fixture\n").unwrap();
    with_project(&path, true, |project| project.apply(1, |board| {
        for input in [
            json!({"op":"set_spice_local_model_file","id":"bias","model":{"relative_path":"models/bias.lib"}}),
            json!({"op":"set_spice_include_graph","id":"main","graph":{"includes":{"amplifier":[],"bias":[]}}}),
            json!({"op":"set_spice_model_redistribution","model_id":"amplifier","redistribution":"shareable"}),
            json!({"op":"set_spice_model_redistribution","model_id":"bias","redistribution":"restricted"}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("models.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["spice-share", "2", "main"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("spice-model-source.json");
    let report = read("spice-model-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], report["revision"]);
    assert_eq!(report["included_models"], json!(["amplifier"]));
    assert_eq!(report["models"]["bias"]["outcome"], "restricted");
    assert_eq!(
        fs::read(offline.join("model-files/models/amp.lib")).unwrap(),
        b"* Public fixture\xFF\n"
    );
    assert!(!offline.join("model-files/models/bias.lib").exists());
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_dir_all(workspace).unwrap();
    fs::remove_dir_all(offline).unwrap();
}

fn write_spice_ground_alias_fixture(path: &std::path::Path, return_net: &str) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
        board.nets.insert("AGND".into(), Default::default());
        board.nets.insert(return_net.into(), Default::default());
        let input = serde_json::from_value(serde_json::json!({
            "op":"set_spice_ground_aliases","id":"nominal","aliases":{"nets":["AGND",return_net]},
        }))?;
        edit(board, input, etchline::parts::get)
    })
    })
    .unwrap();
}

fn inspect_spice_ground_aliases(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["spice-ground-aliases", "1", "nominal"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_spice_ground_alias_report_names_each_source_net_and_outcome() {
    let workspace = cli_path_workspace();
    let path = workspace.join("grounds.etch");
    write_spice_ground_alias_fixture(&path, "DGND");
    let original = std::fs::read(&path).unwrap();
    let report = inspect_spice_ground_aliases(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["alias_id"], "nominal");
    assert_eq!(report["outcome"], "resolved");
    assert_eq!(
        report["nodes"],
        serde_json::json!([
            {"source_net":"AGND","resolved_net":"AGND","node":"0"},
            {"source_net":"DGND","resolved_net":"DGND","node":"0"},
        ])
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_spice_ground_alias_sets_are_project_local() {
    let workspace = cli_path_workspace();
    let analog = workspace.join("analog.etch");
    let motor = workspace.join("motor.etch");
    write_spice_ground_alias_fixture(&analog, "DGND");
    write_spice_ground_alias_fixture(&motor, "PGND");
    let analog_report = inspect_spice_ground_aliases(&analog);
    let motor_report = inspect_spice_ground_aliases(&motor);
    assert_eq!(analog_report["alias_id"], motor_report["alias_id"]);
    assert_eq!(analog_report["nodes"][1]["source_net"], "DGND");
    assert_eq!(motor_report["nodes"][1]["source_net"], "PGND");
    assert_eq!(inspect_spice_ground_aliases(&analog), analog_report);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_spice_subcircuit_finding_links_to_its_instance_and_binding() {
    use serde_json::json;

    let workspace = cli_path_workspace();
    let path = workspace.join("hierarchy.etch");
    with_project(&path, true, |project| project.apply(0, |board| {
        for input in [
            json!({"op":"define_sheet_template","id":"cell","name":"Cell"}),
            json!({"op":"instantiate_sheet_template","path":"root/A","template":"cell"}),
            json!({"op":"set_spice_local_model_file","id":"model","model":{"relative_path":"model.lib"}}),
            json!({"op":"set_spice_subcircuit_binding","id":"cell","binding":{
                "model_id":"model","subcircuit":"DemoCell","terminals":["RETURN"]}}),
            json!({"op":"set_spice_hierarchical_subcircuit","id":"stage","instance":{
                "path":"root/A","binding_id":"cell","nets":["0"]}}),
        ] {
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = std::fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["spice-subcircuit-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    std::fs::write(&offline, output.stdout).unwrap();
    std::fs::remove_file(&path).unwrap();
    let review: serde_json::Value =
        serde_json::from_slice(&std::fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let instance = &review["report"]["instances"][0];
    assert_eq!(review["revision"], 1);
    assert_eq!(finding["record_id"], instance["id"]);
    assert_eq!(finding["source_path"], "root/A");
    assert_eq!(finding["binding_id"], instance["binding_id"]);
    assert_eq!(instance["terminal_order"], json!(["RETURN"]));
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("terminal order from binding cell")
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn spice_exclusion_archive_reopens_with_revision_and_geometry_outcome() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("simulation.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"hole","id":"H1","at":[10.0,10.0],"diameter":3.0}),
                json!({"op":"set_spice_simulation_exclusion","id":"mounting","exclusion":{
                    "target":"mechanical_hole","target_id":"H1","reason":"Mounting screw",
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("simulation.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["spice-exclusion-review", "1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("spice-exclusions-source.json");
    let report = read("spice-exclusions-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["exclusions"][0]["record"]["target_id"], "H1");
    assert_eq!(report["exclusions"][0]["outcome"], "geometry_only");
    assert!(report["controlled_sources"].as_array().unwrap().is_empty());
    assert!(report["subcircuits"].as_array().unwrap().is_empty());
    fs::remove_dir_all(offline).unwrap();
}

fn write_dc_sweep_fixture(path: &std::path::Path, step_uv: i64) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_dc_sweep","id":"voltage","sweep":{
                    "source":"V1","start_uv":0,"stop_uv":1_000_000,"step_uv":step_uv,
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_dc_sweep(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["experiment-dc-sweep", "1", "voltage"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_dc_sweep_report_names_its_source_and_generated_grid() {
    let workspace = cli_path_workspace();
    let path = workspace.join("sweep.etch");
    write_dc_sweep_fixture(&path, 250_000);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_dc_sweep(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["sweep_id"], "voltage");
    assert_eq!(report["source"], "V1");
    assert_eq!(report["outcome"], "resolved");
    assert_eq!(
        report["points_uv"],
        serde_json::json!([0, 250_000, 500_000, 750_000, 1_000_000])
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_dc_sweep_ids_resolve_only_in_the_open_project() {
    let workspace = cli_path_workspace();
    let first = workspace.join("quarter-volt.etch");
    let second = workspace.join("half-volt.etch");
    write_dc_sweep_fixture(&first, 250_000);
    write_dc_sweep_fixture(&second, 500_000);
    let quarter = inspect_dc_sweep(&first);
    let half = inspect_dc_sweep(&second);
    assert_eq!(quarter["sweep_id"], half["sweep_id"]);
    assert_eq!(quarter["points_uv"].as_array().unwrap().len(), 5);
    assert_eq!(
        half["points_uv"],
        serde_json::json!([0, 500_000, 1_000_000])
    );
    assert_eq!(inspect_dc_sweep(&first), quarter);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_experiment_review_finding_names_the_parameter_plan() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let path = workspace.join("plan.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_experiment_parameter_plan","id":"temperature","plan":{
                    "corners":["cold","hot","typical"],"parameter_values":{"bias_mv":[10,20]},
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["experiment-parameter-review", "1", "temperature"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let report: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &report["findings"][0];
    assert_eq!(finding["plan_id"], report["report"]["plan_id"]);
    assert_eq!(finding["job_count"], 6);
    assert_eq!(
        report["report"]["inputs"]["parameter_values"]["bias_mv"],
        json!([10, 20])
    );
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("every selected corner")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn experiment_cancellation_archive_reopens_with_completed_jobs() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("batch.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"set_experiment_parameter_plan","id":"bias","plan":{
                    "corners":["typical"],"parameter_values":{"bias_mv":[10,20]},
                }}),
                json!({"op":"record_experiment_run","id":"batch","plan_id":"bias","completed_jobs":["typical/bias_mv=10"]}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })?;
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"cancel_experiment_run","id":"batch","reason":"Bench unavailable",
            }))?;
            edit(board, input, etchline::parts::get)
        })
    }).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("batch.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["experiment-run", "2", "batch"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("experiment-run-source.json");
    let report = read("experiment-run-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 2);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["parent"], 1);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["run_id"], "batch");
    assert_eq!(report["outcome"], "cancelled");
    assert_eq!(report["jobs"][0]["job"]["id"], "typical/bias_mv=10");
    assert_eq!(report["jobs"][0]["status"], "completed");
    assert_eq!(report["jobs"][1]["status"], "cancelled");
    fs::remove_dir_all(offline).unwrap();
}

fn write_voltage_trace_fixture(path: &std::path::Path, unit: &str, value: i64) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_voltage_trace","id":"rail","trace":{"unit":unit,"samples":[
                    {"time_ns":0,"value":0},{"time_ns":10,"value":value},
                ]},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_voltage_trace(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["waveform-trace", "1", "rail"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_waveform_trace_report_names_the_source_and_normalized_unit() {
    let workspace = cli_path_workspace();
    let path = workspace.join("trace.etch");
    write_voltage_trace_fixture(&path, "mV", 1250);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_voltage_trace(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["trace_id"], "rail");
    assert_eq!(report["source_unit"], "mV");
    assert_eq!(report["normalized_unit"], "V");
    assert_eq!(report["outcome"], "normalized");
    assert_eq!(report["samples"][1]["volts"], "1.25");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_waveform_trace_ids_and_units_are_project_local() {
    let workspace = cli_path_workspace();
    let analog = workspace.join("analog.etch");
    let sensor = workspace.join("sensor.etch");
    write_voltage_trace_fixture(&analog, "mV", 1250);
    write_voltage_trace_fixture(&sensor, "uV", 1250);
    let first = inspect_voltage_trace(&analog);
    let second = inspect_voltage_trace(&sensor);
    assert_eq!(first["trace_id"], second["trace_id"]);
    assert_eq!(first["source_unit"], "mV");
    assert_eq!(first["samples"][1]["volts"], "1.25");
    assert_eq!(second["source_unit"], "uV");
    assert_eq!(second["samples"][1]["volts"], "0.00125");
    assert_eq!(inspect_voltage_trace(&analog), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_waveform_settling_finding_links_to_the_check_and_excursion() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let path = workspace.join("settling.etch");
    with_project(&path, true, |project| {
        project.apply(0,|board| {
        for input in [
            json!({"op":"set_voltage_trace","id":"regulator","trace":{"unit":"mV","samples":[
                {"time_ns":0,"value":1000},{"time_ns":10,"value":1100},
                {"time_ns":20,"value":1000},{"time_ns":25,"value":1000},
            ]}}),
            json!({"op":"set_waveform_settling_check","id":"startup","check":{
                "trace_id":"regulator","target_uv":1_000_000,"tolerance_uv":10_000,"dwell_ns":10,
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["waveform-settling-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let report: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &report["findings"][0];
    let check = &report["reports"][0];
    assert_eq!(report["revision"], 1);
    assert_eq!(finding["check_id"], check["check_id"]);
    assert_eq!(finding["trace_id"], "regulator");
    assert_eq!(finding["last_excursion_ns"], 10);
    assert_eq!(check["inputs"]["dwell_ns"], 10);
    assert_eq!(finding["outcome"], "unconfirmed");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("last excursion")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn waveform_alignment_evidence_preserves_its_revision_and_trigger_offset() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("alignment.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for (trace, edge, start) in [
                ("reference", "reference-edge", 10),
                ("observed", "observed-edge", 0),
            ] {
                for input in [
                    json!({"op":"set_voltage_trace","id":trace,"trace":{"unit":"V","samples":[
                        {"time_ns":start,"value":0},{"time_ns":start + 10,"value":1},
                    ]}}),
                    json!({"op":"set_waveform_crossing","id":edge,"crossing":{
                        "trace_id":trace,"threshold_uv":500_000,"edge":"rising",
                    }}),
                ] {
                    edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
                }
            }
            let input = serde_json::from_value(
                json!({"op":"set_waveform_alignment","id":"trigger","alignment":{
                    "reference_crossing_id":"reference-edge","observed_crossing_id":"observed-edge",
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("alignment.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["waveform-alignment", "1", "trigger"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("waveform-alignment-source.json");
    let report = read("waveform-alignment-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["alignment_id"], "trigger");
    assert_eq!(report["offset_ps"], -10_000);
    assert_eq!(
        report["aligned_reference_trigger_ps"],
        report["observed_trigger_ps"]
    );
    fs::remove_dir_all(offline).unwrap();
}

fn write_component_tolerance_fixture(path: &std::path::Path, tolerance_ppm: u32) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_component_tolerance","component":"R1","range":{
                    "unit":"microohm","nominal":100_000_000,"tolerance_ppm":tolerance_ppm,
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_component_tolerance(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["component-tolerance", "1", "R1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_component_tolerance_reports_the_owner_units_and_bounds() {
    let workspace = cli_path_workspace();
    let path = workspace.join("tolerance.etch");
    write_component_tolerance_fixture(&path, 50_000);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_component_tolerance(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["component"], "R1");
    assert_eq!(report["unit"], "microohm");
    assert_eq!(report["inputs"]["tolerance_ppm"], 50_000);
    assert_eq!(report["outcome"], "bounded");
    assert_eq!(report["lower"], 95_000_000);
    assert_eq!(report["upper"], 105_000_000);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_component_tolerances_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("standard.etch");
    let second = workspace.join("precision.etch");
    write_component_tolerance_fixture(&first, 50_000);
    write_component_tolerance_fixture(&second, 10_000);
    let standard = inspect_component_tolerance(&first);
    let precision = inspect_component_tolerance(&second);
    assert_eq!(standard["component"], precision["component"]);
    assert_eq!(standard["lower"], 95_000_000);
    assert_eq!(precision["lower"], 99_000_000);
    assert_eq!(precision["upper"], 101_000_000);
    assert_eq!(inspect_component_tolerance(&first), standard);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_tolerance_pruning_finding_links_to_each_source_corner() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("corners.etch");
    write_component_tolerance_fixture(&path, 50_000);
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = serde_json::from_value(json!({
            "op":"set_tolerance_corner_plan","id":"three","plan":{
                "corners":{"alias":{"R1":95_000_000},"min":{"R1":95_000_000},"max":{"R1":105_000_000}},
            },
        }))?;
        edit(board,input,etchline::parts::get)
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["tolerance-corner-review", "2", "three"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    assert_eq!(finding["plan_id"], review["report"]["plan_id"]);
    assert_eq!(finding["source_corner_ids"], json!(["alias", "min"]));
    assert_eq!(finding["values"], review["report"]["runs"][0]["values"]);
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("each component endpoint is identical")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn tolerance_yield_archive_reopens_with_input_revision_and_case_counts() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("yield.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_tolerance_yield_study","id":"pilot","study":{"cases":{
                    "A01":"pass","A02":"pass","A03":"pass","A04":"fail","A05":"pass",
                    "A06":"pass","A07":"pass","A08":"pass","A09":"fail","A10":"pass",
                }},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("yield.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["tolerance-yield", "1", "pilot"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("tolerance-yield-source.json");
    let report = read("tolerance-yield-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["study_id"], "pilot");
    assert_eq!(report["total"], 10);
    assert_eq!(report["passes"], 8);
    assert_eq!(report["failures"], 2);
    assert_eq!(report["cases"]["A04"], "fail");
    assert_eq!(report["cases"]["A09"], "fail");
    fs::remove_dir_all(offline).unwrap();
}

fn write_clock_source_fixture(path: &std::path::Path, oscillator: &str, frequency_hz: u64) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_clock_source","id":"reference","source":{
                    "oscillator":oscillator,"frequency_hz":frequency_hz,"buffers":["U3","U2"],
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_clock_source(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["clock-source", "1", "reference"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_clock_source_reports_oscillator_buffer_edges_and_frequency() {
    let workspace = cli_path_workspace();
    let path = workspace.join("clock.etch");
    write_clock_source_fixture(&path, "Y1", 24_000_000);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_clock_source(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["source_id"], "reference");
    assert_eq!(report["outcome"], "resolved");
    assert_eq!(
        report["edges"],
        serde_json::json!([
            {"from":"Y1","to":"U2","frequency_hz":24_000_000},
            {"from":"Y1","to":"U3","frequency_hz":24_000_000},
        ])
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_clock_sources_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("main.etch");
    let second = workspace.join("aux.etch");
    write_clock_source_fixture(&first, "Y1", 24_000_000);
    write_clock_source_fixture(&second, "Y8", 16_000_000);
    let main = inspect_clock_source(&first);
    let aux = inspect_clock_source(&second);
    assert_eq!(main["source_id"], aux["source_id"]);
    assert_eq!(main["edges"][0]["from"], "Y1");
    assert_eq!(main["edges"][0]["frequency_hz"], 24_000_000);
    assert_eq!(aux["edges"][0]["from"], "Y8");
    assert_eq!(aux["edges"][0]["frequency_hz"], 16_000_000);
    assert_eq!(inspect_clock_source(&first), main);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_clock_jitter_finding_points_to_the_unspecified_contributor() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("jitter.etch");
    write_clock_source_fixture(&path, "Y1", 24_000_000);
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = serde_json::from_value(json!({
            "op":"set_clock_jitter_budget","id":"main","budget":{
                "source_id":"reference","limit_fs":500,"contributions_fs":{"buffer":null,"oscillator":300},
            },
        }))?;
        edit(board,input,etchline::parts::get)
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["clock-jitter-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let budget = &review["reports"][0];
    assert_eq!(finding["budget_id"], budget["budget_id"]);
    assert_eq!(finding["source_id"], "reference");
    assert_eq!(finding["contributors"], json!(["buffer"]));
    assert!(budget["inputs"]["contributions_fs"]["buffer"].is_null());
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("sum remains unknown")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn clock_domain_crossing_archive_preserves_revision_and_domain_names() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("domains.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_clock_domain_crossing","id":"ready","crossing":{
                    "signal":"READY","from_domain":"sensor","to_domain":"core",
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("crossing.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["clock-domain-crossing", "1", "ready"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copy = offline.join("copy.zip");
    fs::copy(archive, &copy).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("clock-crossing-source.json");
    let report = read("clock-crossing-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["crossing_id"], "ready");
    assert_eq!(report["inputs"]["from_domain"], "sensor");
    assert_eq!(report["inputs"]["to_domain"], "core");
    assert_eq!(report["outcome"], "unsynchronized");
    fs::remove_dir_all(offline).unwrap();
}

fn write_channel_connector_delay_fixture(path: &std::path::Path, second_delay_fs: u64) {
    use serde_json::json;
    with_project(path,true,|project| project.apply(0,|board| {
        board.nets.insert("DP".into(),Default::default());
        board.nets.insert("DN".into(),Default::default());
        for input in [
            json!({"op":"differential_pair","id":"lane","nets":["DP","DN"],"spacing_mm":0.3,"width_mm":0.2}),
            json!({"op":"set_channel_connector_delays","id":"link","connectors":{
                "pair_id":"lane","delays_fs":{"J1":1200,"J2":second_delay_fs},
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
}

fn inspect_channel_connector_delays(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["channel-connectors", "1", "link"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_channel_connector_report_names_each_term_and_the_pair() {
    let workspace = cli_path_workspace();
    let path = workspace.join("channel.etch");
    write_channel_connector_delay_fixture(&path, 1800);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_channel_connector_delays(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["pair_id"], "lane");
    assert_eq!(report["record_id"], "link");
    assert_eq!(report["outcome"], "resolved");
    assert_eq!(
        report["terms"],
        serde_json::json!([
            {"connector":"J1","delay_fs":1200},{"connector":"J2","delay_fs":1800},
        ])
    );
    assert_eq!(report["total_fs"], 3000);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_channel_connector_delays_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_channel_connector_delay_fixture(&first, 1800);
    write_channel_connector_delay_fixture(&second, 2800);
    let a = inspect_channel_connector_delays(&first);
    let b = inspect_channel_connector_delays(&second);
    assert_eq!(a["pair_id"], b["pair_id"]);
    assert_eq!(a["record_id"], b["record_id"]);
    assert_eq!(a["total_fs"], 3000);
    assert_eq!(b["total_fs"], 4000);
    assert_eq!(inspect_channel_connector_delays(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_channel_deskew_finding_points_to_its_window_and_lane() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("deskew.etch");
    write_channel_connector_delay_fixture(&path, 1800);
    with_project(&path,true,|project| project.apply(1,|board| {
        board.nets.insert("P2".into(),Default::default());
        board.nets.insert("N2".into(),Default::default());
        for input in [
            json!({"op":"differential_pair","id":"lane2","nets":["P2","N2"],"spacing_mm":0.3,"width_mm":0.2}),
            json!({"op":"set_channel_deskew_window","id":"rx","window":{
                "reference_lane":"lane","window_fs":300,"lane_delays_fs":{"lane":1000,"lane2":1500},
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["channel-deskew-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    assert_eq!(finding["window_id"], review["reports"][0]["window_id"]);
    assert_eq!(
        finding["lane_id"],
        review["reports"][0]["lanes"][1]["lane_id"]
    );
    assert_eq!(finding["skew_fs"], 500);
    assert_eq!(finding["window_fs"], 300);
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("more than the receiver window")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn channel_uncertainty_archive_preserves_revision_and_missing_package_delay() {
    use serde_json::{Value, json};
    use std::fs;

    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("budget.etch");
    write_channel_connector_delay_fixture(&path, 1800);
    with_project(&path, true, |project| {
        project.apply(1,|board| {
        let input = serde_json::from_value(json!({
            "op":"set_channel_uncertainty","id":"timing","budget":{
                "pair_id":"lane","limit_fs":1000,
                "contributions_fs":{"connectors":{"lower_fs":200,"upper_fs":300},"package":null},
            },
        }))?;
        edit(board,input,etchline::parts::get)
    })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("timing.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["channel-uncertainty", "2", "timing"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("channel-uncertainty-source.json");
    let report = read("channel-uncertainty-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 2);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["budget_id"], "timing");
    assert_eq!(report["missing_terms"], json!(["package"]));
    assert_eq!(report["outcome"], "unknown_bounds");
    assert!(report["total_upper_fs"].is_null());
    fs::remove_dir_all(offline).unwrap();
}

fn write_flex_region_fixture(path: &std::path::Path, bend_right_mm: i32) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_flex_region","id":"hinge","bounds_mm":{"min":[5,3],"max":[15,8]},
                "bend_zone_mm":{"min":[8,3],"max":[bend_right_mm,8]},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_flex_region(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["flex-region", "1", "hinge"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_flex_region_report_names_bounds_bend_and_containment() {
    let workspace = cli_path_workspace();
    let path = workspace.join("hinge.etch");
    write_flex_region_fixture(&path, 12);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_flex_region(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["region_id"], "hinge");
    assert_eq!(report["bounds_um"]["min"], serde_json::json!([5000, 3000]));
    assert_eq!(
        report["bend_zone_um"]["max"],
        serde_json::json!([12000, 8000])
    );
    assert_eq!(report["outcome"], "bend_inside_flex");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_flex_regions_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("inside.etch");
    let second = workspace.join("outside.etch");
    write_flex_region_fixture(&first, 12);
    write_flex_region_fixture(&second, 16);
    let inside = inspect_flex_region(&first);
    let outside = inspect_flex_region(&second);
    assert_eq!(inside["region_id"], outside["region_id"]);
    assert_eq!(inside["outcome"], "bend_inside_flex");
    assert_eq!(outside["outcome"], "bend_outside_flex");
    assert_eq!(
        outside["bend_zone_um"]["max"],
        serde_json::json!([16000, 8000])
    );
    assert_eq!(inspect_flex_region(&first), inside);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_flex_radius_finding_links_the_axis_and_saved_minimum() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("radius.etch");
    write_flex_region_fixture(&path, 12);
    with_project(&path,true,|project| project.apply(1,|board| {
        for input in [
            json!({"op":"set_flex_bend_axis","id":"axis","region_id":"hinge","endpoints_mm":[[10,3],[10,8]]}),
            json!({"op":"set_flex_bend_radius","id":"tight","radius":{
                "axis_id":"axis","proposed_um":600,"minimum_um":800,
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["flex-radius-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    assert_eq!(finding["radius_id"], review["reports"][0]["radius_id"]);
    assert_eq!(finding["axis_id"], "axis");
    assert_eq!(finding["region_id"], "hinge");
    assert_eq!(finding["shortfall_um"], 200);
    assert_eq!(review["reports"][0]["minimum_um"], 800);
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("smaller than the saved minimum")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn flex_stiffener_archive_preserves_revision_and_overlap_coordinates() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("flex.etch");
    write_flex_region_fixture(&path, 12);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_flex_stiffener","id":"plate","region_id":"hinge","side":"bottom",
                "bounds_mm":{"min":[6,4],"max":[9,7]},
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("plate.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["flex-stiffener", "2", "plate"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("flex-stiffener-source.json");
    let report = read("flex-stiffener-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 2);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["region_id"], "hinge");
    assert_eq!(report["stiffener_id"], "plate");
    assert_eq!(report["outcome"], "bend_zone_overlap");
    assert_eq!(
        report["overlap_um"],
        json!({"min":[8000,4000],"max":[9000,7000]})
    );
    fs::remove_dir_all(offline).unwrap();
}

fn write_fold_hinge_fixture(path: &std::path::Path, root_parent: Option<&str>) {
    use serde_json::json;
    write_flex_region_fixture(path, 12);
    with_project(path,true,|project| project.apply(1,|board| {
        for input in [
            json!({"op":"set_flex_bend_axis","id":"axis","region_id":"hinge","endpoints_mm":[[10,3],[10,8]]}),
            json!({"op":"set_flex_bend_axis","id":"tab-axis","region_id":"hinge","endpoints_mm":[[11,3],[11,8]]}),
            json!({"op":"set_fold_hinge_graph","id":"assembly","graph":{"hinges":{
                "root":{"bend_axis_id":"axis","parent":root_parent},
                "tab":{"bend_axis_id":"tab-axis","parent":"root"},
            }}}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
}

fn inspect_fold_hinges(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["fold-hinges", "2", "assembly"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_fold_hinge_report_names_axes_parents_and_fold_order() {
    let workspace = cli_path_workspace();
    let path = workspace.join("hinges.etch");
    write_fold_hinge_fixture(&path, None);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_fold_hinges(&path);
    assert_eq!(report["revision"], 2);
    assert_eq!(report["graph_id"], "assembly");
    assert_eq!(report["hinges"]["tab"]["bend_axis_id"], "tab-axis");
    assert_eq!(report["hinges"]["tab"]["parent"], "root");
    assert_eq!(report["outcome"], "acyclic");
    assert_eq!(report["fold_order"], serde_json::json!(["root", "tab"]));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_fold_hinge_parent_graphs_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("acyclic.etch");
    let second = workspace.join("cyclic.etch");
    write_fold_hinge_fixture(&first, None);
    write_fold_hinge_fixture(&second, Some("tab"));
    let acyclic = inspect_fold_hinges(&first);
    let cyclic = inspect_fold_hinges(&second);
    assert_eq!(acyclic["graph_id"], cyclic["graph_id"]);
    assert_eq!(acyclic["can_fold"], true);
    assert_eq!(cyclic["can_fold"], false);
    assert_eq!(cyclic["cycle"], serde_json::json!(["root", "tab"]));
    assert_eq!(inspect_fold_hinges(&first), acyclic);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_fold_sequence_finding_names_the_affected_pose_and_envelopes() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("sequence.etch");
    write_fold_hinge_fixture(&path, None);
    with_project(&path, true, |project| {
        project.apply(2,|board| {
        for (name,angle) in [("start",-90_000),("middle",0),("end",90_000)] {
            let input = serde_json::from_value(json!({"op":"set_fold_pose","id":name,"pose":{
                "graph_id":"assembly","angles_mdeg":{"tab":angle},"markers":{},
            }}))?;
            edit(board,input,etchline::parts::get)?;
        }
        let input = serde_json::from_value(json!({"op":"set_fold_sequence","id":"sweep","sequence":{
            "stages":["start","middle","end"],"envelopes":{
                "tab":{"hinge_id":"tab","min_um":[12900,4900,-100],"max_um":[13100,5100,100]},
                "fixture":{"min_um":[12900,4800,-250],"max_um":[13200,5200,250]},
            },
        }}))?;
        edit(board,input,etchline::parts::get)
    })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["fold-sequence-review", "3"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let sequence = &review["reports"][0];
    assert_eq!(finding["sequence_id"], sequence["sequence_id"]);
    assert_eq!(finding["pose_id"], sequence["stages"][1]["pose_id"]);
    assert_eq!(finding["pose_id"], "middle");
    assert_eq!(finding["envelopes"], json!(["fixture", "tab"]));
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("bounding boxes overlap")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fold_flat_archive_preserves_revision_and_restored_coordinates() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("recovery.etch");
    write_fold_hinge_fixture(&path, None);
    with_project(&path,true,|project| project.apply(2,|board| {
        for input in [
            json!({"op":"set_fold_pose","id":"folded","pose":{
                "graph_id":"assembly","angles_mdeg":{"tab":90000},
                "markers":{"tip":{"hinge_id":"tab","flat_um":[13000,5000,0]}},
            }}),
            json!({"op":"set_fold_flat_recovery","id":"flat","recovery":{"pose_id":"folded","marker_ids":["tip"]}}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("flat.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["fold-flat-recovery", "3", "flat"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("fold-flat-source.json");
    let report = read("fold-flat-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 3);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["recovery_id"], "flat");
    assert_eq!(report["outcome"], "restored");
    assert_eq!(report["markers"][0]["restored_um"], json!([13000, 5000, 0]));
    fs::remove_dir_all(offline).unwrap();
}

fn write_hdi_lamination_fixture(path: &std::path::Path, buildup: &str) {
    use serde_json::json;
    with_project(path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"set_copper_layers","inner":["core-a","core-b"]}),
            json!({"op":"set_hdi_lamination_plan","id":"build","plan":{"stages":[
                {"id":"core","present_layers":["core-a","core-b"],"buried_spans":{"pair":{"from":"core-a","to":"core-b"}}},
                {"id":buildup,"present_layers":["top","core-a","core-b","bottom"],"buried_spans":{}},
            ]}}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
}

fn inspect_hdi_lamination(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["hdi-lamination", "1", "build"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_hdi_lamination_report_names_stage_order_and_buried_pair() {
    let workspace = cli_path_workspace();
    let path = workspace.join("lamination.etch");
    write_hdi_lamination_fixture(&path, "outer");
    let original = std::fs::read(&path).unwrap();
    let report = inspect_hdi_lamination(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["plan_id"], "build");
    assert_eq!(report["outcome"], "resolved");
    assert_eq!(report["first_outer_stage"], "outer");
    assert_eq!(report["stages"][0]["stage_id"], "core");
    assert_eq!(
        report["stages"][0]["buried_spans"]["pair"],
        serde_json::json!({"from":"core-a","to":"core-b"})
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_hdi_lamination_plans_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_hdi_lamination_fixture(&first, "outer-a");
    write_hdi_lamination_fixture(&second, "outer-b");
    let a = inspect_hdi_lamination(&first);
    let b = inspect_hdi_lamination(&second);
    assert_eq!(a["plan_id"], b["plan_id"]);
    assert_eq!(a["first_outer_stage"], "outer-a");
    assert_eq!(b["first_outer_stage"], "outer-b");
    assert_eq!(inspect_hdi_lamination(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_hdi_stagger_finding_points_to_the_drills_and_saved_policy() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("stagger.etch");
    write_hdi_lamination_fixture(&path, "outer");
    with_project(&path,true,|project| project.apply(1,|board| {
        for input in [
            json!({"op":"set_hdi_laser_drill","id":"outer-hole","drill":{
                "plan_id":"build","stage_id":"outer","entry_layer":"top","span":{"from":"top","to":"core-a"},
            }}),
            json!({"op":"set_hdi_laser_drill","id":"inner-hole","drill":{
                "plan_id":"build","stage_id":"core","entry_layer":"core-a","span":{"from":"core-a","to":"core-b"},
            }}),
            json!({"op":"set_hdi_stagger_check","id":"offset","check":{
                "drills":["outer-hole","inner-hole"],"centers_um":[[8500,7500],[8500,7500]],"minimum_um":200,
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["hdi-stagger-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    assert_eq!(finding["check_id"], review["reports"][0]["check_id"]);
    assert_eq!(finding["drills"], json!(["outer-hole", "inner-hole"]));
    assert_eq!(finding["minimum_um"], 200);
    assert_eq!(finding["distance_squared_um2"], 0);
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("closer than the required stagger")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn hdi_via_fill_archive_preserves_revision_and_open_via_outcome() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("hdi.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"footprint","id":"BALL","revision":1,"description":"Synthetic ball land","source":"Etchline",
                "assembly":"smd","pads":{"A1":{"at":[0,0],"diameter":0.8}}}),
            json!({"op":"place","id":"U1","part":"BALL","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"SIGNAL","pads":["U1.A1"]}),
            json!({"op":"via","id":"V1","net":"SIGNAL","at":[5,5],"diameter":0.5,"drill":0.2}),
            json!({"op":"set_hdi_via_fill_requirement","id":"under-ball","requirement":{
                "via_id":"V1","ball_pad":"U1.A1","fill":"open",
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("fill.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["hdi-via-fill", "1", "under-ball"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("hdi-via-fill-source.json");
    let report = read("hdi-via-fill-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["requirement_id"], "under-ball");
    assert_eq!(report["inputs"]["via_id"], "V1");
    assert_eq!(report["inputs"]["ball_pad"], "U1.A1");
    assert_eq!(report["under_ball"], true);
    assert_eq!(report["outcome"], "needs_review");
    fs::remove_dir_all(offline).unwrap();
}

fn write_coupon_rail_fixture(path: &std::path::Path, coupon_right_mm: i32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"outline","min":[0,0],"max":[20,10]}),
                json!({"op":"set_coupon_rail","id":"north","reserved":true,
                "bounds_mm":{"min":[0,12],"max":[20,16]},
                "coupons_mm":{"witness":{"min":[2,13],"max":[coupon_right_mm,15]}}}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_coupon_rail(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["coupon-rail", "1", "north"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_coupon_rail_report_names_the_reservation_and_assigned_coupon() {
    let workspace = cli_path_workspace();
    let path = workspace.join("rail.etch");
    write_coupon_rail_fixture(&path, 8);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_coupon_rail(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["rail_id"], "north");
    assert_eq!(report["coupon_count"], 1);
    assert_eq!(
        report["coupon_bounds_um"]["witness"]["max"],
        serde_json::json!([8000, 15000])
    );
    assert_eq!(report["outcome"], "allocated");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_coupon_rail_allocations_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("inside.etch");
    let second = workspace.join("outside.etch");
    write_coupon_rail_fixture(&first, 8);
    write_coupon_rail_fixture(&second, 22);
    let inside = inspect_coupon_rail(&first);
    let outside = inspect_coupon_rail(&second);
    assert_eq!(inside["rail_id"], outside["rail_id"]);
    assert_eq!(inside["outcome"], "allocated");
    assert_eq!(outside["outcome"], "outside_rail");
    assert_eq!(
        outside["outside_coupon_ids"],
        serde_json::json!(["witness"])
    );
    assert_eq!(inspect_coupon_rail(&first), inside);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_coupon_registration_finding_links_to_the_layer_marker() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("registration.etch");
    write_coupon_rail_fixture(&path, 8);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_coupon_registration","id":"markers","pattern":{
                    "rail_id":"north","coupon_id":"witness",
                    "markers":{"top-marker":{"layer":"top","at_um":[3000,14000],"diameter_um":400}},
                },
            }))?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["coupon-registration-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let pattern = &review["reports"][0];
    assert_eq!(finding["pattern_id"], pattern["pattern_id"]);
    assert_eq!(finding["marker_id"], pattern["markers"][0]["marker_id"]);
    assert_eq!(finding["layer"], "top");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("declared copper layer")
    );
    assert_eq!(review["findings"][1]["layer"], "bottom");
    assert_eq!(review["findings"][1]["kind"], "missing_registration_marker");
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn coupon_removal_archive_preserves_revision_and_the_product_outline() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("coupon.etch");
    write_coupon_rail_fixture(&path, 8);
    with_project(&path, true, |project| {
        project.apply(1,|board| {
        let input = serde_json::from_value(json!({
            "op":"set_coupon_removal_boundary","id":"trim","rail_id":"north","coupon_id":"witness",
            "bounds_mm":{"min":[1,12],"max":[9,16]},
        }))?;
        edit(board,input,etchline::parts::get)
    })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("coupon.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["coupon-removal", "2", "trim"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("coupon-removal-source.json");
    let report = read("coupon-removal-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 2);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["outcome"], "coupon_removed");
    assert_eq!(
        report["before"]["product_outline_um"],
        report["after"]["product_outline_um"]
    );
    assert_eq!(report["after"]["coupons"], json!({}));
    fs::remove_dir_all(offline).unwrap();
}

fn write_board_serial_fixture(path: &std::path::Path, first: u64) {
    with_project(path,true,|project| project.apply(0,|board| {
        let input = serde_json::from_value(serde_json::json!({
            "op":"set_board_serial_batch","id":"pilot","batch":{"prefix":"LOT","first":first,"count":3,"minimum_width":5},
        }))?;
        edit(board,input,etchline::parts::get)
    })).unwrap();
}

fn inspect_board_serial_batch(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["board-serial-batch", "1", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_board_serial_batch_names_its_range_and_formatted_endpoints() {
    let workspace = cli_path_workspace();
    let path = workspace.join("batch.etch");
    write_board_serial_fixture(&path, 7);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_board_serial_batch(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["batch_id"], "pilot");
    assert_eq!(report["inputs"]["count"], 3);
    assert_eq!(report["first_serial"], "LOT-00007");
    assert_eq!(report["last_serial"], "LOT-00009");
    assert_eq!(report["outcome"], "reserved");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_board_serial_batches_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_board_serial_fixture(&first, 7);
    write_board_serial_fixture(&second, 37);
    let a = inspect_board_serial_batch(&first);
    let b = inspect_board_serial_batch(&second);
    assert_eq!(a["batch_id"], b["batch_id"]);
    assert_eq!(a["first_serial"], "LOT-00007");
    assert_eq!(b["first_serial"], "LOT-00037");
    assert_eq!(inspect_board_serial_batch(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_serial_data_matrix_finding_links_mark_cell_and_decoded_serial() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("serial-matrix.etch");
    write_board_serial_fixture(&path, 7);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            for input in [
                json!({"op":"outline","min":[0,0],"max":[10,10]}),
                json!({"op":"set_panel_serial_mapping","id":"panel-a","panel":{
                    "batch_id":"pilot","rows":1,"columns":1,"rotations_deg":{},"slots":{"R01C01":0},
                }}),
                json!({"op":"set_serial_data_matrix","id":"mark","mark":{
                    "panel_id":"panel-a","cell_id":"R01C01","module_um":250,
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["serial-data-matrix-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let mark = &review["reports"][0];
    assert_eq!(finding["mark_id"], mark["mark_id"]);
    assert_eq!(finding["cell_id"], "R01C01");
    assert_eq!(finding["decoded"], "LOT-00007");
    assert_eq!(finding["decoded"], mark["serial"]);
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("reproduced the serial")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn serial_retirement_archive_preserves_input_revision_and_blocked_identity() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("serials.etch");
    write_board_serial_fixture(&path, 7);
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = serde_json::from_value(json!({
            "op":"retire_board_serial","id":"reject","batch_id":"pilot","slot":1,"reason":"Failed inspection",
        }))?;
        edit(board,input,etchline::parts::get)
    })).unwrap();
    let original = fs::read(&path).unwrap();
    let archive = workspace.join("retirement.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["serial-retirement", "2", "reject"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("serial-retirement-source.json");
    let report = read("serial-retirement-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 2);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["record"]["serial"], "LOT-00008");
    assert_eq!(report["outcome"], "retired");
    assert_eq!(report["reentry_blocked"], true);
    fs::remove_dir_all(offline).unwrap();
}

fn write_probe_coverage_fixture(path: &std::path::Path, include_supply: bool) {
    use serde_json::json;
    let mut targets = vec!["P2.GND", "P1.GND"];
    if include_supply {
        targets.push("P1.POS");
    }
    with_project(path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"GND","pads":["P1.GND","P2.GND"]}),
            json!({"op":"connect","net":"SUPPLY","pads":["P1.POS"]}),
            json!({"op":"set_probe_coverage","id":"production","objective":{
                "nets":["SUPPLY","GND"],"targets":targets,
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
}

fn inspect_probe_coverage(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["probe-coverage", "1", "production"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_probe_coverage_names_the_objective_and_nominated_pads() {
    let workspace = cli_path_workspace();
    let path = workspace.join("probe.etch");
    write_probe_coverage_fixture(&path, false);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_probe_coverage(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["objective_id"], "production");
    assert_eq!(
        report["covered"],
        serde_json::json!([{"net":"GND","targets":["P1.GND","P2.GND"]}])
    );
    assert_eq!(report["missing_nets"], serde_json::json!(["SUPPLY"]));
    assert_eq!(report["outcome"], "incomplete");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_probe_coverage_objectives_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("partial.etch");
    let second = workspace.join("complete.etch");
    write_probe_coverage_fixture(&first, false);
    write_probe_coverage_fixture(&second, true);
    let partial = inspect_probe_coverage(&first);
    let complete = inspect_probe_coverage(&second);
    assert_eq!(partial["objective_id"], complete["objective_id"]);
    assert_eq!(partial["outcome"], "incomplete");
    assert_eq!(partial["covered_net_count"], 1);
    assert_eq!(complete["outcome"], "covered");
    assert_eq!(complete["covered_net_count"], 2);
    assert_eq!(
        complete["covered"][1],
        serde_json::json!({"net":"SUPPLY","targets":["P1.POS"]})
    );
    assert_eq!(inspect_probe_coverage(&first), partial);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_probe_spacing_finding_links_to_the_affected_pair() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("spacing.etch");
    write_probe_coverage_fixture(&path, false);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(
                json!({"op":"set_probe_spacing","id":"power-pair","check":{
                    "side":"top","minimum_um":3400,"targets":[
                        {"pad":"P1.POS","alternate_offsets_um":[[0,-500]]},
                        {"pad":"P1.GND","alternate_offsets_um":[[0,500]]},
                    ],
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["probe-spacing-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("offline.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["check_id"], report["check_id"]);
    assert_eq!(finding["check_id"], "power-pair");
    assert_eq!(finding["target_pads"], json!(["P1.POS", "P1.GND"]));
    assert_eq!(finding["minimum_um"], report["inputs"]["minimum_um"]);
    assert_eq!(finding["outcome"], "alternate_locations");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("pad centers are too close")
    );
    assert_eq!(report["selected_um"], json!([[4000, 3500], [4000, 7040]]));
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn probe_selection_archive_preserves_the_source_revision_and_shared_setup() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("selection.etch");
    write_probe_coverage_fixture(&path, false);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(
                json!({"op":"set_probe_selection","id":"power-cycle","plan":{
                    "required_pads":["P1.GND","P1.POS"],"setups":{
                        "ground-only":{"cost_units":10,"pads":["P1.GND"]},
                        "power-only":{"cost_units":10,"pads":["P1.POS"]},
                        "shared":{"cost_units":12,"pads":["P1.GND","P1.POS"]},
                    },
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let identity = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "2"])
        .output()
        .unwrap();
    assert!(
        identity.status.success(),
        "{}",
        String::from_utf8_lossy(&identity.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&identity.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("selection.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["probe-selection", "2", "power-cycle"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("probe-selection-source.json");
    let report = read("probe-selection-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 2);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["selected_setups"][0]["setup_id"], "shared");
    assert_eq!(report["total_cost_units"], 12);
    assert_eq!(report["outcome"], "covered");
    fs::remove_dir_all(offline).unwrap();
}

fn write_fixture_datum_project(path: &std::path::Path, origin: [i32; 2], third: [i32; 2]) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"outline","min":[0,0],"max":[20,20]}),
                json!({"op":"hole","id":"H1","at":origin,"diameter":1}),
                json!({"op":"hole","id":"H2","at":[origin[0]+6,origin[1]],"diameter":1}),
                json!({"op":"hole","id":"H3","at":third,"diameter":1}),
                json!({"op":"set_fixture_datums","id":"plate","datums":{
                    "origin_hole":"H1","x_axis_hole":"H2","orientation_hole":"H3",
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_fixture_datums(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["fixture-datums", "1", "plate"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_fixture_datums_name_the_source_holes_and_frame() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("plate.etch");
    write_fixture_datum_project(&path, [4, 4], [4, 12]);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_fixture_datums(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["datum_id"], "plate");
    assert_eq!(report["source_holes"], json!(["H1", "H2", "H3"]));
    assert_eq!(report["origin_um"], json!([4000, 4000]));
    assert_eq!(
        report["axis_vectors_um"],
        json!({"x":[6000,0],"y":[0,6000]})
    );
    assert_eq!(report["outcome"], "frame_resolved");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_fixture_datum_sets_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("plate-a.etch");
    let second = workspace.join("plate-b.etch");
    write_fixture_datum_project(&first, [4, 4], [4, 12]);
    write_fixture_datum_project(&second, [5, 11], [5, 2]);
    let a = inspect_fixture_datums(&first);
    let b = inspect_fixture_datums(&second);
    assert_eq!(a["datum_id"], b["datum_id"]);
    assert_eq!(a["source_holes"], b["source_holes"]);
    assert_eq!(a["origin_um"], json!([4000, 4000]));
    assert_eq!(b["origin_um"], json!([5000, 11000]));
    assert_eq!(a["axis_vectors_um"]["y"], json!([0, 6000]));
    assert_eq!(b["axis_vectors_um"]["y"], json!([0, -6000]));
    assert_eq!(inspect_fixture_datums(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_fixture_force_finding_links_to_the_affected_budget() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("force.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"set_fixture_spring_check","id":"pin-a","check":{
                "pad":"P1.POS","free_height_um":6000,"working_height_um":5300,
                "minimum_compression_um":500,"maximum_compression_um":1100,
            }}),
            json!({"op":"set_fixture_force_budget","id":"pilot","budget":{
                "limit_mn":200,"spring_forces_mn":{"pin-a":250},
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["fixture-force-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("force-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["budget_id"], report["budget_id"]);
    assert_eq!(finding["budget_id"], "pilot");
    assert_eq!(finding["excess_mn"], 50);
    assert_eq!(
        finding["total_force_mn"],
        report["spring_forces"][0]["force_mn"]
    );
    assert_eq!(report["spring_forces"][0]["spring_id"], "pin-a");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("exceed the fixture force limit")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fixture_drill_chart_archive_reopens_with_the_source_revision_and_holes() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("plate.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"set_fixture_spring_check","id":"pin-a","check":{
                "pad":"P1.POS","free_height_um":6000,"working_height_um":5300,
                "minimum_compression_um":500,"maximum_compression_um":1100,
            }}),
            json!({"op":"set_fixture_drill_chart","id":"pilot","chart":{"probe_diameters_um":{"pin-a":700}}}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("plate.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["fixture-drill-chart", "1", "pilot"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("fixture-drill-source.json");
    let report = read("fixture-drill-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["outcome"], "holes_numbered");
    assert_eq!(
        report["holes"],
        json!([{"number":1,"probe_id":"pin-a","pad":"P1.POS","at_um":[4000,4000],"diameter_um":700}])
    );
    fs::remove_dir_all(offline).unwrap();
}

fn write_flying_probe_reach_project(path: &std::path::Path, corner: [i32; 2]) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::from_value(
                json!({"op":"set_flying_probe_reach","id":"station","plan":{
                    "heads":{
                        "west":{"side":"top","bounds_um":{"min":[0,0],"max":[7000,10000]}},
                        "east":{"side":"top","bounds_um":{"min":[5000,0],"max":[12000,10000]}},
                    },
                    "targets":{"corner":{"side":"top","at_um":corner}},
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_flying_probe_reach(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["flying-probe-reach", "1", "station"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_flying_probe_reach_names_the_plan_target_and_reachable_head() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("reach.etch");
    write_flying_probe_reach_project(&path, [12000, 10000]);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_flying_probe_reach(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["plan_id"], "station");
    assert_eq!(
        report["targets"],
        json!([{"target_id":"corner","at_um":[12000,10000],"side":"top","reachable_heads":["east"]}])
    );
    assert_eq!(report["outcome"], "reachable");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_flying_probe_reach_plans_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("east.etch");
    let second = workspace.join("west.etch");
    write_flying_probe_reach_project(&first, [12000, 10000]);
    write_flying_probe_reach_project(&second, [1000, 10000]);
    let east = inspect_flying_probe_reach(&first);
    let west = inspect_flying_probe_reach(&second);
    assert_eq!(east["plan_id"], west["plan_id"]);
    assert_eq!(
        east["targets"][0]["target_id"],
        west["targets"][0]["target_id"]
    );
    assert_eq!(east["targets"][0]["reachable_heads"], json!(["east"]));
    assert_eq!(west["targets"][0]["reachable_heads"], json!(["west"]));
    assert_eq!(inspect_flying_probe_reach(&first), east);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_flying_continuity_finding_links_to_its_check_and_anchor() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("continuity.etch");
    write_probe_coverage_fixture(&path, false);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(
                json!({"op":"set_flying_probe_continuity","id":"ground-check","check":{
                    "net":"GND","anchor_pad":"P1.GND",
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["flying-continuity-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("continuity-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["check_id"], report["check_id"]);
    assert_eq!(finding["check_id"], "ground-check");
    assert_eq!(finding["anchor_pad"], report["inputs"]["anchor_pad"]);
    assert_eq!(finding["net"], "GND");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("every other endpoint")
    );
    assert_eq!(report["pairs"], json!([["P1.GND", "P2.GND"]]));
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn flying_probe_isolation_archive_preserves_the_source_revision_and_pair() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("isolation.etch");
    write_probe_coverage_fixture(&path, true);
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::from_value(
                json!({"op":"set_flying_probe_isolation","id":"separate","check":{
                    "first_pad":"P1.POS","second_pad":"P2.GND",
                }}),
            )?;
            edit(board, input, etchline::parts::get)
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "2"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("isolation.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["flying-isolation", "2", "separate"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("flying-isolation-source.json");
    let report = read("flying-isolation-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 2);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(
        report["measurement"],
        json!({
            "kind":"isolation","pads":["P1.POS","P2.GND"],"nets":["SUPPLY","GND"],
        })
    );
    assert_eq!(report["outcome"], "isolation_pair_planned");
    fs::remove_dir_all(offline).unwrap();
}

fn write_bsdl_package_project(path: &std::path::Path, second_pad: &str) {
    use serde_json::json;
    with_project(path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"set_bsdl_package_map","id":"device-map","map":{
                "component":"U1","package":"DEMO-2","pins":{
                    "1":{"pad":"1","cell":0},"2":{"pad":second_pad,"cell":3},
                },
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
}

fn inspect_bsdl_package(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["bsdl-package", "1", "device-map"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_bsdl_package_names_the_map_component_and_missing_pin() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("package.etch");
    write_bsdl_package_project(&path, "3");
    let before = std::fs::read(&path).unwrap();
    let report = inspect_bsdl_package(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["map_id"], "device-map");
    assert_eq!(report["component"], "U1");
    assert_eq!(report["package"], "DEMO-2");
    assert_eq!(
        report["missing_pins"],
        json!([{"package_pin":"2","pad":"3","endpoint":"U1.3","cell":3}])
    );
    assert_eq!(report["outcome"], "missing_package_pins");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_bsdl_package_maps_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("mapped.etch");
    let second = workspace.join("missing.etch");
    write_bsdl_package_project(&first, "2");
    write_bsdl_package_project(&second, "3");
    let mapped = inspect_bsdl_package(&first);
    let missing = inspect_bsdl_package(&second);
    assert_eq!(mapped["map_id"], missing["map_id"]);
    assert_eq!(mapped["component"], missing["component"]);
    assert_eq!(mapped["outcome"], "mapped");
    assert_eq!(mapped["resolved_pins"][1]["endpoint"], "U1.2");
    assert_eq!(missing["outcome"], "missing_package_pins");
    assert_eq!(missing["missing_pins"][0]["endpoint"], "U1.3");
    assert_eq!(inspect_bsdl_package(&first), mapped);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_boundary_bypass_finding_identifies_the_bypassed_device() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("bypass.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"place","id":"U2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
                json!({"op":"connect","net":"SCAN_LINK","pads":["U1.2","U2.1"]}),
                json!({"op":"set_boundary_scan_chain","id":"primary","chain":{"devices":[
                    {"component":"U1","tdi_pad":"1","tdo_pad":"2"},
                    {"component":"U2","tdi_pad":"1","tdo_pad":"2"},
                ]}}),
                json!({"op":"set_boundary_scan_bypass_plan","id":"mixed","plan":{
                    "chain_id":"primary",
                    "by_device":{"U1":{"mode":"register","bits":12},"U2":{"mode":"bypass"}},
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    }).unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["boundary-bypass-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("bypass-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["plans"][0];
    assert_eq!(finding["plan_id"], report["plan_id"]);
    assert_eq!(finding["plan_id"], "mixed");
    assert_eq!(finding["component"], "U2");
    assert_eq!(report["devices"][1]["component"], finding["component"]);
    assert_eq!(report["devices"][1]["mode"], "bypass");
    assert_eq!(report["total_data_bits"], 13);
    assert_eq!(
        finding["explanation"],
        "A bypassed boundary scan device contributes one data bit to the chain data register."
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn boundary_output_states_archive_preserves_the_revision_and_withheld_outcome() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("outputs.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"place","id":"U2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
            json!({"op":"connect","net":"SCAN_LINK","pads":["U1.2","U2.1"]}),
            json!({"op":"set_boundary_scan_chain","id":"primary","chain":{"devices":[
                {"component":"U1","tdi_pad":"1","tdo_pad":"2"},
                {"component":"U2","tdi_pad":"1","tdo_pad":"2"},
            ]}}),
            json!({"op":"set_boundary_scan_output_states","id":"unsafe","states":{
                "chain_id":"primary","by_pad":{"U1.1":"high","U2.2":"uncontrolled"},
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("outputs.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["boundary-output-states", "1", "unsafe"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("boundary-output-states-source.json");
    let report = read("boundary-output-states-outcome.json");
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["states_id"], "unsafe");
    assert_eq!(report["outcome"], "unsafe_drive_withheld");
    assert!(report["drive_vector"].is_null());
    assert_eq!(report["uncontrolled_pads"], json!(["U2.2"]));
    fs::remove_dir_all(offline).unwrap();
}

fn write_functional_resource_project(path: &std::path::Path, second: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_functional_resource_binding","id":"pilot","binding":{
                "steps":{"step-a":"meter-1","step-b":second},
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_functional_resource_binding(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["functional-resource-binding", "1", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_functional_resource_binding_names_conflicting_steps() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("functional.etch");
    write_functional_resource_project(&path, "meter-1");
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_functional_resource_binding(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["binding_id"], "pilot");
    assert_eq!(report["inputs"]["steps"]["step-a"], "meter-1");
    assert_eq!(
        report["steps"][0],
        json!({"step":"step-a","resource":"meter-1"})
    );
    assert_eq!(report["contested_resources"], json!(["meter-1"]));
    assert_eq!(report["outcome"], "resource_conflict");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_functional_resource_bindings_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("plan-a.etch");
    let second = workspace.join("plan-b.etch");
    write_functional_resource_project(&first, "meter-2");
    write_functional_resource_project(&second, "meter-1");
    let a = inspect_functional_resource_binding(&first);
    let b = inspect_functional_resource_binding(&second);
    assert_eq!(a["binding_id"], b["binding_id"]);
    assert_eq!(a["steps"][0], b["steps"][0]);
    assert_eq!(a["steps"][1]["resource"], "meter-2");
    assert_eq!(b["steps"][1]["resource"], "meter-1");
    assert_eq!(a["outcome"], "resources_available");
    assert_eq!(b["outcome"], "resource_conflict");
    assert_eq!(a["contested_resources"], json!([]));
    assert_eq!(b["contested_resources"], json!(["meter-1"]));
    assert_eq!(inspect_functional_resource_binding(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_functional_retry_finding_records_the_first_failure() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("retry.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_functional_retry_rule","id":"pilot","rule":{
                "attempts":[
                    {"outcome":"failed","detail":"probe_no_contact"},
                    {"outcome":"passed","detail":"probe_contact"},
                ],
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["functional-retry-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("retry-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["rule_id"], report["rule_id"]);
    assert_eq!(finding["rule_id"], "pilot");
    assert_eq!(finding["first_failure"], report["first_failure"]);
    assert_eq!(finding["first_failure"], report["attempts"][0]);
    assert_eq!(report["attempts"][0]["outcome"], "failed");
    assert_eq!(finding["failed_attempt"], 1);
    assert_eq!(report["outcome"], "retry_succeeded");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("failed attempt")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn functional_cleanup_archive_reopens_with_the_aborted_outcome() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("cleanup.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for input in [
            json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
            json!({"op":"set_functional_cleanup_steps","id":"pilot","cleanup":{
                "run_status":"aborted",
                "supplies":{"supply-5v":"shutdown","supply-3v3":"discharge"},
            }}),
        ] {
            edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    })).unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("cleanup.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["functional-cleanup", "1", "pilot"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("functional-cleanup-source.json");
    let report = read("functional-cleanup-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["cleanup_id"], "pilot");
    assert_eq!(report["run_status"], "aborted");
    assert_eq!(report["outcome"], "shutdown_scheduled");
    assert_eq!(
        report["scheduled_steps"],
        json!([
            {"supply":"supply-3v3","action":"discharge"},
            {"supply":"supply-5v","action":"shutdown"},
        ])
    );
    fs::remove_dir_all(offline).unwrap();
}

fn write_station_identity_project(path: &std::path::Path, second: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_station_identity","id":"incoming","record":{
                "stations":{"ict-1":"station-alpha","fct-1":second},
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_station_identity(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["station-identity", "1", "incoming"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_station_identity_reports_the_source_stations_and_outcome() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("stations.etch");
    write_station_identity_project(&path, "station-beta");
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_station_identity(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["record_id"], "incoming");
    assert_eq!(report["inputs"]["stations"]["ict-1"], "station-alpha");
    assert_eq!(
        report["stations"][0],
        json!({"station":"fct-1","identifier":"station-beta"})
    );
    assert_eq!(report["duplicate_identifiers"], json!([]));
    assert_eq!(report["outcome"], "identifiers_distinct");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_station_identities_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("stations-a.etch");
    let second = workspace.join("stations-b.etch");
    write_station_identity_project(&first, "station-beta");
    write_station_identity_project(&second, "station-alpha");
    let a = inspect_station_identity(&first);
    let b = inspect_station_identity(&second);
    assert_eq!(a["record_id"], b["record_id"]);
    assert_eq!(a["stations"][0]["identifier"], "station-beta");
    assert_eq!(b["stations"][0]["identifier"], "station-alpha");
    assert_eq!(a["outcome"], "identifiers_distinct");
    assert_eq!(b["outcome"], "identifier_conflict");
    assert_eq!(a["duplicate_identifiers"], json!([]));
    assert_eq!(b["duplicate_identifiers"], json!(["station-alpha"]));
    assert_eq!(inspect_station_identity(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_failure_localization_finding_identifies_the_affected_pad() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("failures.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                "at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"set_failure_localization","id":"probe-4","record":{
                    "probe":"probe-4","pad":"P1.POS",
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["test-result-failure-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("failure-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["record_id"], report["record_id"]);
    assert_eq!(finding["record_id"], "probe-4");
    assert_eq!(finding["pad"], report["pad"]);
    assert_eq!(finding["pad"], "P1.POS");
    assert_eq!(report["outcome"], "pad_resolved");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("failed production probe")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn test_result_retest_archive_reopens_with_the_linked_runs() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("retests.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_retest_lineage","id":"repair-1","record":{
                "unit_serial":"unit-042","original_run":"run-100","retest_run":"run-205",
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("retests.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["test-results-retest", "1", "repair-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("test-results-source.json");
    let report = read("test-results-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["record_id"], "repair-1");
    assert_eq!(report["outcome"], "runs_linked");
    assert_eq!(
        report["runs"],
        json!([
            {"role":"original","run_id":"run-100"},
            {"role":"retest","run_id":"run-205"},
        ])
    );
    fs::remove_dir_all(offline).unwrap();
}

fn write_feeder_slot_project(path: &std::path::Path, second_slot: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_feeder_slot_assignment","id":"pilot","assignment":{
                "reels":{"reel-1":"slot-1","reel-2":second_slot},
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_feeder_slot_assignment(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["line-feeder-assignment", "1", "pilot"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_line_feeder_assignment_reports_the_source_reels_and_outcome() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("line.etch");
    write_feeder_slot_project(&path, "slot-1");
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_feeder_slot_assignment(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["assignment_id"], "pilot");
    assert_eq!(report["inputs"]["reels"]["reel-1"], "slot-1");
    assert_eq!(report["reels"][0], json!({"reel":"reel-1","slot":"slot-1"}));
    assert_eq!(report["contested_slots"], json!(["slot-1"]));
    assert_eq!(report["outcome"], "slot_conflict");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_line_feeder_assignments_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("line-a.etch");
    let second = workspace.join("line-b.etch");
    write_feeder_slot_project(&first, "slot-2");
    write_feeder_slot_project(&second, "slot-1");
    let a = inspect_feeder_slot_assignment(&first);
    let b = inspect_feeder_slot_assignment(&second);
    assert_eq!(a["assignment_id"], b["assignment_id"]);
    assert_eq!(a["reels"][0], b["reels"][0]);
    assert_eq!(a["reels"][1]["slot"], "slot-2");
    assert_eq!(b["reels"][1]["slot"], "slot-1");
    assert_eq!(a["outcome"], "slots_available");
    assert_eq!(b["outcome"], "slot_conflict");
    assert_eq!(a["contested_slots"], json!([]));
    assert_eq!(b["contested_slots"], json!(["slot-1"]));
    assert_eq!(inspect_feeder_slot_assignment(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_tray_pocket_finding_identifies_the_advanced_pickup() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("tray.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_tray_pocket_index","id":"tray-1","record":{
                "tray":"tray-1","requested_index":4,"skipped_index":4,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["line-tray-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("tray-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["record_id"], report["record_id"]);
    assert_eq!(finding["record_id"], "tray-1");
    assert_eq!(finding["pickup_index"], report["pickup_index"]);
    assert_eq!(finding["pickup_index"], 5);
    assert_eq!(finding["skipped_index"], 4);
    assert_eq!(report["outcome"], "pickup_advanced");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("skipped tray pocket")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn line_changeover_archive_reopens_with_the_retained_feeder() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("changeover.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_changeover_count","id":"pilot","record":{
                "line":"line-a","first_job":"job-100","second_job":"job-200",
                "first_feeders":["feeder-8","feeder-3"],"second_feeders":["feeder-8","feeder-5"],
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("changeover.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["line-changeover", "1", "pilot"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("line-source.json");
    let report = read("line-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["record_id"], "pilot");
    assert_eq!(report["outcome"], "shared_feeder_retained");
    assert_eq!(report["retained_feeders"], json!(["feeder-8"]));
    assert_eq!(report["added_feeders"], json!(["feeder-5"]));
    assert_eq!(report["removed_feeders"], json!(["feeder-3"]));
    fs::remove_dir_all(offline).unwrap();
}

fn write_squeegee_limit_project(path: &std::path::Path, stroke_mm: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_squeegee_travel_limit","id":"squeegee-1","record":{
                "frame":"frame-a","start_mm":70,"stroke_mm":stroke_mm,"frame_edge_mm":100,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_squeegee_limit(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["squeegee-limit", "1", "squeegee-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_squeegee_limit_reports_the_source_frame_and_outcome() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("printing.etch");
    write_squeegee_limit_project(&path, 50);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_squeegee_limit(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["limit_id"], "squeegee-1");
    assert_eq!(report["inputs"]["frame"], "frame-a");
    assert_eq!(report["start_mm"], 70);
    assert_eq!(report["bounded_stroke_mm"], 30);
    assert_eq!(report["end_mm"], json!(100));
    assert_eq!(report["outcome"], "stroke_bounded");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_squeegee_limits_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("printing-a.etch");
    let second = workspace.join("printing-b.etch");
    write_squeegee_limit_project(&first, 20);
    write_squeegee_limit_project(&second, 50);
    let a = inspect_squeegee_limit(&first);
    let b = inspect_squeegee_limit(&second);
    assert_eq!(a["limit_id"], b["limit_id"]);
    assert_eq!(a["frame_edge_mm"], b["frame_edge_mm"]);
    assert_eq!(a["bounded_stroke_mm"], 20);
    assert_eq!(b["bounded_stroke_mm"], 30);
    assert_eq!(a["outcome"], "stroke_within_frame");
    assert_eq!(b["outcome"], "stroke_bounded");
    assert_eq!(a["end_mm"], json!(90));
    assert_eq!(b["end_mm"], json!(100));
    assert_eq!(inspect_squeegee_limit(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_deposit_imbalance_finding_identifies_the_flagged_pad() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("deposits.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                "at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"set_deposit_imbalance","id":"pair-1","record":{
                    "pad":"P1.POS","paired_pad":"P1.GND",
                    "deposit_nl":100,"paired_deposit_nl":250,
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["printing-deposit-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("deposit-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    let report = &review["reports"][0];
    assert_eq!(finding["record_id"], report["record_id"]);
    assert_eq!(finding["record_id"], "pair-1");
    assert_eq!(finding["flagged_pad"], report["flagged_pad"]);
    assert_eq!(finding["flagged_pad"], "P1.POS");
    assert_eq!(report["outcome"], "under_deposit");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("undersized printing deposit")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn printing_inspection_archive_reopens_with_the_resolved_aperture() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("inspection.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                "at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"set_print_inspection","id":"inspect-1","record":{
                    "pad":"P1.POS","aperture":"aperture-3","measured_deposit_nl":180,
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("printing.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["print-inspection", "1", "inspect-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("printing-source.json");
    let report = read("printing-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["record_id"], "inspect-1");
    assert_eq!(report["aperture"], "aperture-3");
    assert_eq!(report["outcome"], "aperture_resolved");
    fs::remove_dir_all(offline).unwrap();
}

fn write_thermocouple_project(path: &std::path::Path, site: &str, channel: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            for input in [
                json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"set_thermocouple_assignment","id":"tc-1","record":{
                    "sensor":"sensor-1","site":site,"channel":channel,
                }}),
            ] {
                edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            }
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_thermocouple_assignment(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["thermocouple-assignment", "1", "tc-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_thermocouple_assignment_reports_the_board_site() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("reflow.etch");
    write_thermocouple_project(&path, "P1.POS", 2);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_thermocouple_assignment(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["assignment_id"], "tc-1");
    assert_eq!(report["inputs"]["sensor"], "sensor-1");
    assert_eq!(report["sensor"], "sensor-1");
    assert_eq!(report["site"], "P1.POS");
    assert_eq!(report["channel"], 2);
    assert_eq!(report["outcome"], "site_assigned");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    assert_eq!(report["site"], json!("P1.POS"));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_thermocouple_assignments_are_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("reflow-a.etch");
    let second = workspace.join("reflow-b.etch");
    write_thermocouple_project(&first, "P1.POS", 2);
    write_thermocouple_project(&second, "P1.GND", 5);
    let a = inspect_thermocouple_assignment(&first);
    let b = inspect_thermocouple_assignment(&second);
    assert_eq!(a["assignment_id"], b["assignment_id"]);
    assert_eq!(a["sensor"], b["sensor"]);
    assert_eq!(a["site"], "P1.POS");
    assert_eq!(b["site"], "P1.GND");
    assert_eq!(a["channel"], json!(2));
    assert_eq!(b["channel"], json!(5));
    assert_eq!(a["outcome"], "site_assigned");
    assert_eq!(b["outcome"], "site_assigned");
    assert_eq!(inspect_thermocouple_assignment(&first), a);
    assert_eq!(inspect_thermocouple_assignment(&second), b);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_liquidus_project(path: &std::path::Path, pre_c: u32, post_c: u32, interval_ms: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_time_above_liquidus","id":"liquidus-1","record":{
                "zone":"zone-a","liquidus_c":217,"pre_c":pre_c,"post_c":post_c,
                "interval_ms":interval_ms,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn offline_time_above_liquidus_finding_explains_the_crossing() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("liquidus.etch");
    write_liquidus_project(&path, 200, 234, 100);
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["time-above-liquidus-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("liquidus-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(&offline).unwrap()).unwrap();
    let report = &review["reports"][0];
    let finding = &review["findings"][0];
    assert_eq!(finding["record_id"], report["record_id"]);
    assert_eq!(finding["record_id"], "liquidus-1");
    assert_eq!(finding["zone"], report["zone"]);
    assert_eq!(finding["outcome"], report["outcome"]);
    assert_eq!(finding["outcome"], "crossing_fractional");
    assert_eq!(report["time_above_liquidus_ms"], json!(50));
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("fractional time above liquidus")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn peak_temperature_review_archive_reopens_with_the_lowest_ceiling() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("reflow.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_peak_temperature_review","id":"peak-1","record":{
                "profile":"profile-a","measured_peak_c":245,
                "ceilings":[
                    {"component":"U1","ceiling_c":260},
                    {"component":"U2","ceiling_c":240},
                    {"component":"U3","ceiling_c":250},
                ],
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("reflow.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["peak-temperature-review", "1", "peak-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("reflow-source.json");
    let report = read("reflow-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["review_id"], "peak-1");
    assert_eq!(report["governing_component"], "U2");
    assert_eq!(report["lowest_ceiling_c"], 240);
    assert_eq!(report["outcome"], "ceiling_exceeded");
    fs::remove_dir_all(offline).unwrap();
}

fn write_camera_project(path: &std::path::Path, panel_width_mm: u32, overlap_mm: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_camera_field_coverage","id":"coverage-1","record":{
                "panel":"panel-a","panel_width_mm":panel_width_mm,
                "field_width_mm":120,"overlap_mm":overlap_mm,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_camera_coverage(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["camera-field-coverage", "1", "coverage-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_camera_field_coverage_reports_the_required_views() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("aoi.etch");
    write_camera_project(&path, 200, 10);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_camera_coverage(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["coverage_id"], "coverage-1");
    assert_eq!(report["inputs"]["panel"], "panel-a");
    assert_eq!(report["panel_width_mm"], 200);
    assert_eq!(report["field_width_mm"], 120);
    assert_eq!(report["overlap_mm"], json!(10));
    assert_eq!(report["views_required"], 2);
    assert_eq!(report["outcome"], "overlapping_views");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_camera_field_coverage_is_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("aoi-a.etch");
    let second = workspace.join("aoi-b.etch");
    write_camera_project(&first, 200, 10);
    write_camera_project(&second, 100, 10);
    let a = inspect_camera_coverage(&first);
    let b = inspect_camera_coverage(&second);
    assert_eq!(a["coverage_id"], b["coverage_id"]);
    assert_eq!(a["panel_width_mm"], json!(200));
    assert_eq!(b["panel_width_mm"], json!(100));
    assert_eq!(a["views_required"], json!(2));
    assert_eq!(b["views_required"], json!(1));
    assert_eq!(a["outcome"], "overlapping_views");
    assert_eq!(b["outcome"], "single_view");
    assert_eq!(inspect_camera_coverage(&first), a);
    assert_eq!(inspect_camera_coverage(&second), b);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_defect_project(path: &std::path::Path, machine_x_mm: u32, machine_y_mm: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_inspection_defect_import","id":"defect-1","record":{
                "inspector":"inspector-1","machine_x_mm":machine_x_mm,
                "machine_y_mm":machine_y_mm,"origin_x_mm":5,"origin_y_mm":8,
                "cell_size_mm":10,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn offline_inspection_defect_finding_identifies_the_mapped_cell() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("defects.etch");
    write_defect_project(&path, 25, 38);
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["inspection-defect-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("defect-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(&offline).unwrap()).unwrap();
    let report = &review["reports"][0];
    let finding = &review["findings"][0];
    assert_eq!(finding["record_id"], report["record_id"]);
    assert_eq!(finding["record_id"], "defect-1");
    assert_eq!(finding["cell_id"], report["cell_id"]);
    assert_eq!(finding["cell_id"], "cell-2-3");
    assert_eq!(finding["inspector"], "inspector-1");
    assert_eq!(finding["outcome"], "cell_mapped");
    assert_eq!(report["cell_id"], json!("cell-2-3"));
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("machine defect coordinate maps")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn false_positive_disposition_archive_reopens_with_the_expired_exception() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("aoi.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_false_positive_disposition","id":"disposition-1","record":{
                "waiver":"waiver-1","footprint_revision":1,"current_footprint_revision":2,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("false-positive.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["false-positive-disposition", "1", "disposition-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("aoi-source.json");
    let report = read("aoi-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["record_id"], "disposition-1");
    assert_eq!(report["waiver"], "waiver-1");
    assert_eq!(report["outcome"], "exception_expired");
    assert_eq!(report["active"], false);
    fs::remove_dir_all(offline).unwrap();
}

fn write_joint_project(path: &std::path::Path, declared_balls: u32, visible_balls: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_hidden_joint_inventory","id":"joints-1","record":{
                "package":"U1","package_type":"bga","declared_balls":declared_balls,
                "visible_balls":visible_balls,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_joint_inventory(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["joint-inventory", "1", "joints-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_joint_inventory_reports_every_ball() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("xray.etch");
    write_joint_project(&path, 4, 2);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_joint_inventory(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["inventory_id"], "joints-1");
    assert_eq!(report["package"], "U1");
    assert_eq!(report["declared_balls"], 4);
    assert_eq!(report["visible_balls"], 2);
    assert_eq!(report["hidden_balls"], json!(2));
    assert_eq!(report["balls"].as_array().unwrap().len(), 4);
    assert_eq!(report["balls"][0], "U1-1");
    assert_eq!(report["outcome"], "hidden_joints_inventoried");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_joint_inventory_is_isolated_across_projects() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let first = workspace.join("xray-a.etch");
    let second = workspace.join("xray-b.etch");
    write_joint_project(&first, 4, 2);
    write_joint_project(&second, 9, 1);
    let a = inspect_joint_inventory(&first);
    let b = inspect_joint_inventory(&second);
    assert_eq!(a["inventory_id"], b["inventory_id"]);
    assert_eq!(a["declared_balls"], json!(4));
    assert_eq!(b["declared_balls"], json!(9));
    assert_eq!(a["balls"].as_array().unwrap().len(), 4);
    assert_eq!(b["balls"].as_array().unwrap().len(), 9);
    assert_eq!(a["hidden_balls"], json!(2));
    assert_eq!(b["hidden_balls"], json!(8));
    assert_eq!(inspect_joint_inventory(&first), a);
    assert_eq!(inspect_joint_inventory(&second), b);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_bridge_project(path: &std::path::Path) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_bridge_annotation","id":"bridge-1","record":{
                "package":"U1","first_ball":"A1","second_ball":"A2",
                "resistance_m_ohm":150,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn offline_bridge_annotation_finding_identifies_both_balls() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("xray.etch");
    write_bridge_project(&path);
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["bridge-annotation-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("bridge-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(&offline).unwrap()).unwrap();
    let report = &review["reports"][0];
    let finding = &review["findings"][0];
    assert_eq!(finding["record_id"], report["annotation_id"]);
    assert_eq!(finding["record_id"], "bridge-1");
    assert_eq!(finding["neighboring_balls"], report["neighboring_balls"]);
    assert_eq!(finding["neighboring_balls"], json!(["A1", "A2"]));
    assert_eq!(finding["package"], "U1");
    assert_eq!(finding["outcome"], "bridge_identified");
    assert_eq!(report["first_ball"], "A1");
    assert_eq!(report["second_ball"], "A2");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("identifies both neighboring balls")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn inspection_sampling_rule_archive_reopens_with_the_sample_count() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("xray.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_inspection_sampling_rule","id":"sampling-1","record":{
                "lot":"lot-2026-01","lot_size":3,"sampling_percent":10,"defect_limit":1,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("xray.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["inspection-sampling-rule", "1", "sampling-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("xray-source.json");
    let report = read("xray-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["rule_id"], "sampling-1");
    assert_eq!(report["lot"], "lot-2026-01");
    assert_eq!(report["lot_size"], 3);
    assert_eq!(report["sample_count"], 1);
    assert_eq!(report["outcome"], "partial_lot_sample");
    fs::remove_dir_all(offline).unwrap();
}

fn write_supplier_lot_project(path: &std::path::Path, supplier: &str) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_supplier_lot_identity","id":"lot-1","record":{
                "supplier":supplier,"lot_code":"lot-code-x","received_units":500,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_supplier_lot(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["supplier-lot", "1", "lot-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_supplier_lot_reports_the_supplier_identity() {
    let workspace = cli_path_workspace();
    let path = workspace.join("lots.etch");
    write_supplier_lot_project(&path, "supplier-a");
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_supplier_lot(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["lot_id"], "lot-1");
    assert_eq!(report["supplier"], "supplier-a");
    assert_eq!(report["lot_code"], "lot-code-x");
    assert_eq!(report["received_units"], 500);
    assert_eq!(report["identity_key"], "supplier-a:lot-code-x");
    assert_eq!(report["outcome"], "supplier_lot_identified");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_supplier_lot_is_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("lots-a.etch");
    let second = workspace.join("lots-b.etch");
    write_supplier_lot_project(&first, "supplier-a");
    write_supplier_lot_project(&second, "supplier-b");
    let a = inspect_supplier_lot(&first);
    let b = inspect_supplier_lot(&second);
    assert_eq!(a["lot_id"], b["lot_id"]);
    assert_eq!(a["lot_code"], b["lot_code"]);
    assert_eq!(a["supplier"], "supplier-a");
    assert_eq!(b["supplier"], "supplier-b");
    assert_eq!(a["identity_key"], "supplier-a:lot-code-x");
    assert_eq!(b["identity_key"], "supplier-b:lot-code-x");
    assert_ne!(a["identity_key"], b["identity_key"]);
    assert_eq!(inspect_supplier_lot(&first), a);
    assert_eq!(inspect_supplier_lot(&second), b);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_quarantine_project(path: &std::path::Path, blocked: bool) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_lot_quarantine","id":"quarantine-1","record":{
                "reel":"reel-a","requested_job":"job-200","blocked":blocked,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn offline_lot_quarantine_finding_explains_the_blocked_reel() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("lots.etch");
    write_quarantine_project(&path, true);
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["lot-quarantine-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("quarantine-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(&offline).unwrap()).unwrap();
    let report = &review["reports"][0];
    let finding = &review["findings"][0];
    assert_eq!(finding["record_id"], report["quarantine_id"]);
    assert_eq!(finding["record_id"], "quarantine-1");
    assert_eq!(finding["reel"], report["reel"]);
    assert_eq!(finding["reel"], "reel-a");
    assert_eq!(finding["requested_job"], "job-200");
    assert_eq!(finding["can_supply"], report["can_supply"]);
    assert_eq!(finding["can_supply"], json!(false));
    assert_eq!(report["blocked"], true);
    assert_eq!(finding["outcome"], "job_blocked");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("blocked reel cannot supply a new job")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn recall_scope_archive_reopens_with_only_affected_units() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("lots.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_recall_scope","id":"recall-1","record":{
                "affected_lot":"lot-a",
                "units":[
                    {"unit":"U1","lots":["lot-a","lot-b"]},
                    {"unit":"U2","lots":["lot-b"]},
                    {"unit":"U3","lots":["lot-a"]},
                ],
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("recall.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["recall-scope", "1", "recall-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("lots-source.json");
    let report = read("lots-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["scope_id"], "recall-1");
    assert_eq!(report["affected_lot"], "lot-a");
    assert_eq!(report["affected_units"], json!(["U1", "U3"]));
    assert_eq!(report["affected_count"], 2);
    assert_eq!(report["outcome"], "recall_limited");
    fs::remove_dir_all(offline).unwrap();
}

fn write_conversion_project(path: &std::path::Path, trays: u32, per_tray: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_unit_conversion","id":"conversion-1","record":{
                "item":"part-a","trays":trays,"per_tray":per_tray,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

fn inspect_unit_conversion(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["unit-conversion", "1", "conversion-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_unit_conversion_reports_the_device_total() {
    let workspace = cli_path_workspace();
    let path = workspace.join("inventory.etch");
    write_conversion_project(&path, 2, 10);
    let saved = std::fs::read(&path).unwrap();
    let report = inspect_unit_conversion(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["conversion_id"], "conversion-1");
    assert_eq!(report["item"], "part-a");
    assert_eq!(report["trays"], 2);
    assert_eq!(report["per_tray"], 10);
    assert_eq!(report["device_total"], 20);
    assert_eq!(report["outcome"], "converted_to_devices");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_unit_conversion_is_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("inventory-a.etch");
    let second = workspace.join("inventory-b.etch");
    write_conversion_project(&first, 2, 10);
    write_conversion_project(&second, 3, 10);
    let a = inspect_unit_conversion(&first);
    let b = inspect_unit_conversion(&second);
    assert_eq!(a["conversion_id"], b["conversion_id"]);
    assert_eq!(a["trays"], 2);
    assert_eq!(b["trays"], 3);
    assert_eq!(a["device_total"], 20);
    assert_eq!(b["device_total"], 30);
    assert_eq!(inspect_unit_conversion(&first), a);
    assert_eq!(inspect_unit_conversion(&second), b);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_multiple_project(path: &std::path::Path, required_units: u32, pack_size: u32) {
    use serde_json::json;
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_minimum_order_multiple","id":"multiple-1","record":{
                "item":"part-a","required_units":required_units,"pack_size":pack_size,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn offline_minimum_order_multiple_finding_explains_the_rounding() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let path = workspace.join("inventory.etch");
    write_multiple_project(&path, 11, 10);
    let before = fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["minimum-order-multiple-review", "1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let offline = workspace.join("multiple-review.json");
    fs::write(&offline, output.stdout).unwrap();
    fs::remove_file(&path).unwrap();
    let review: Value = serde_json::from_slice(&fs::read(&offline).unwrap()).unwrap();
    let report = &review["reports"][0];
    let finding = &review["findings"][0];
    assert_eq!(finding["record_id"], report["multiple_id"]);
    assert_eq!(finding["record_id"], "multiple-1");
    assert_eq!(finding["item"], report["item"]);
    assert_eq!(finding["item"], "part-a");
    assert_eq!(finding["required_units"], 11);
    assert_eq!(finding["order_units"], report["order_units"]);
    assert_eq!(finding["order_units"], json!(20));
    assert_eq!(report["packs"], 2);
    assert_eq!(finding["outcome"], "rounded_to_pack_multiple");
    assert!(
        finding["message"]
            .as_str()
            .unwrap()
            .contains("rounds up to whole packs")
    );
    fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn shortage_dates_archive_reopens_with_the_projected_shortage() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("inventory.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_shortage_dates","id":"shortage-1","record":{
                "item":"part-a","on_hand":0,
                "deliveries":[{"delivery":"delivery-1","arrival_day":5,"quantity":10}],
                "jobs":[
                    {"job":"job-a","due_day":3,"quantity":5},
                    {"job":"job-b","due_day":6,"quantity":5},
                ],
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let revision_output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["snapshot-identity", "1"])
        .output()
        .unwrap();
    assert!(
        revision_output.status.success(),
        "{}",
        String::from_utf8_lossy(&revision_output.stderr)
    );
    let expected_source: Value = serde_json::from_slice(&revision_output.stdout).unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("shortage.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["shortage-dates", "1", "shortage-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("inventory-source.json");
    let report = read("inventory-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["shortage_id"], "shortage-1");
    assert_eq!(report["item"], "part-a");
    assert_eq!(report["short_jobs"], json!(["job-a"]));
    assert_eq!(report["shortfall_units"], 5);
    assert_eq!(report["outcome"], "shortage_projected");
    assert_eq!(report["schedule"][0]["due_day"], 3);
    assert_eq!(report["schedule"][0]["fulfilled_units"], 0);
    assert_eq!(report["schedule"][1]["fulfilled_units"], 5);
    fs::remove_dir_all(offline).unwrap();
}

fn write_supplier_quote_project(path: &std::path::Path, evaluation_day: u32) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::json!({"op":"set_dated_supplier_quote","id":"quote-1","record":{
                "item":"part-a","supplier":"supplier-a","issued_day":2,"expires_day":10,
                "evaluation_day":evaluation_day,"unit_price_minor":42,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_supplier_quote(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["supplier-quote", "1", "quote-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_supplier_quote_reports_the_source_and_expiration() {
    let workspace = cli_path_workspace();
    let path = workspace.join("quote.etch");
    write_supplier_quote_project(&path, 11);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_supplier_quote(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["quote_id"], "quote-1");
    assert_eq!(report["inputs"]["item"], "part-a");
    assert_eq!(report["inputs"]["supplier"], "supplier-a");
    assert_eq!(report["inputs"]["evaluation_day"], 11);
    assert_eq!(report["outcome"], "expired");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_supplier_quotes_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let early = workspace.join("eligible.etch");
    let late = workspace.join("expired.etch");
    write_supplier_quote_project(&early, 9);
    write_supplier_quote_project(&late, 11);
    let eligible = inspect_supplier_quote(&early);
    let expired = inspect_supplier_quote(&late);
    assert_eq!(eligible["quote_id"], expired["quote_id"]);
    assert_eq!(
        eligible["inputs"]["supplier"],
        expired["inputs"]["supplier"]
    );
    assert_eq!(eligible["outcome"], "eligible");
    assert_eq!(expired["outcome"], "expired");
    assert_eq!(inspect_supplier_quote(&early), eligible);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn lead_time_evidence_reopens_on_a_second_path_with_source_and_outcome() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("sourcing.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let input = json!({"op":"set_lead_time_alternatives","id":"lead-time-1","record":{
                "item":"part-a","baseline_lead_time_days":10,"baseline_cost_minor":1000,
                "alternatives":[
                    {"id":"standard","lead_time_days":10,"additional_cost_minor":0},
                    {"id":"expedite","lead_time_days":3,"additional_cost_minor":250}
                ]
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)?;
            Ok(())
        })
    })
    .unwrap();
    let expected_source: Value = serde_json::from_slice(
        &std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(&path)
            .args(["snapshot-identity", "1"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("sourcing-evidence.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["lead-time", "1", "lead-time-1"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = offline.join("copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read =
        |name| serde_json::from_slice::<Value>(&fs::read(offline.join(name)).unwrap()).unwrap();
    let source = read("sourcing-source.json");
    let report = read("sourcing-outcome.json");
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(
        report,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(report["revision"], source["revision"]);
    assert_eq!(report["alternatives_id"], "lead-time-1");
    assert_eq!(report["selected_option"], "expedite");
    assert_eq!(report["additional_cost_minor"], 250);
    assert_eq!(report["total_cost_minor"], 1250);
    fs::remove_dir_all(offline).unwrap();
}

fn write_repair_removal_project(path: &std::path::Path, blocker: &str) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::json!({"op":"set_removal_sequence","id":"removal-1","record":{
                "requires_removed":{"device":[blocker],"clip":[],"shield":[]},
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_repair_removals(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["repair-removal", "1", "removal-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn inspect_field_replaceable_unit(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["field-replaceable-unit", "1", "display-module"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_field_replaceable_units_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let single = workspace.join("single.etch");
    let sealed = workspace.join("sealed.etch");
    let make = |path: &std::path::Path, components: &[&str], sealed: bool| {
        with_project(path,true,|project| project.apply(0,|board| {
            for (index,name) in components.iter().enumerate() {
                edit(board,serde_json::from_value(serde_json::json!({"op":"place","id":name,
                    "part":"R-0805","library_revision":1,"at":[4 + index as i64 * 4,4],
                    "rotation":0,"side":"top"}))?,etchline::parts::get)?;
            }
            edit(board,serde_json::from_value(serde_json::json!({"op":"set_field_replaceable_unit",
                "id":"display-module","unit":{"owner_id":"assembly-main","component_ids":components,"sealed":sealed}}))?,etchline::parts::get)
        })).unwrap();
    };
    make(&single, &["U1"], false);
    make(&sealed, &["U1", "R1"], true);
    let first = inspect_field_replaceable_unit(&single);
    let second = inspect_field_replaceable_unit(&sealed);
    assert_eq!(first["unit_id"], second["unit_id"]);
    assert_eq!(first["owner_id"], second["owner_id"]);
    assert_eq!(first["source_component_ids"], serde_json::json!(["U1"]));
    assert_eq!(first["outcome"], "components_serviceable_individually");
    assert_eq!(
        second["source_component_ids"],
        serde_json::json!(["R1", "U1"])
    );
    assert_eq!(second["outcome"], "sealed_as_one_unit");
    assert_eq!(inspect_field_replaceable_unit(&single), first);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_field_replaceable_unit_reports_fixture_sources_and_outcome() {
    let workspace = cli_path_workspace();
    let path = workspace.join("service.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        for (name,at) in [("U1",[4,4]),("R1",[8,4])] {
            edit(board,serde_json::from_value(serde_json::json!({"op":"place","id":name,
                "part":"R-0805","library_revision":1,"at":at,"rotation":0,"side":"top"}))?,etchline::parts::get)?;
        }
        edit(board,serde_json::from_value(serde_json::json!({"op":"set_field_replaceable_unit",
            "id":"display-module","unit":{"owner_id":"assembly-main","component_ids":["U1","R1"],"sealed":true}}))?,etchline::parts::get)
    })).unwrap();
    let report = inspect_field_replaceable_unit(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["unit_id"], "display-module");
    assert_eq!(report["owner_id"], "assembly-main");
    assert_eq!(
        report["source_component_ids"],
        serde_json::json!(["R1", "U1"])
    );
    assert_eq!(report["outcome"], "sealed_as_one_unit");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_repair_removal_reports_source_targets_and_order() {
    let workspace = cli_path_workspace();
    let path = workspace.join("repair.etch");
    write_repair_removal_project(&path, "shield");
    let original = std::fs::read(&path).unwrap();
    let report = inspect_repair_removals(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["sequence_id"], "removal-1");
    assert_eq!(
        report["inputs"]["requires_removed"]["device"],
        serde_json::json!(["shield"])
    );
    assert_eq!(
        report["removal_order"],
        serde_json::json!(["clip", "shield", "device"])
    );
    assert_eq!(report["outcome"], "ordered");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_repair_removal_sequences_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("shield.etch");
    let second = workspace.join("clip.etch");
    write_repair_removal_project(&first, "shield");
    write_repair_removal_project(&second, "clip");
    let a = inspect_repair_removals(&first);
    let b = inspect_repair_removals(&second);
    assert_eq!(a["sequence_id"], b["sequence_id"]);
    assert_eq!(
        a["removal_order"],
        serde_json::json!(["clip", "shield", "device"])
    );
    assert_eq!(
        b["removal_order"],
        serde_json::json!(["clip", "device", "shield"])
    );
    assert_eq!(inspect_repair_removals(&first), a);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn service_revision_applicability_evidence_relocates_with_input_revision_and_outcome() {
    use serde_json::{Value, json};
    use std::fs;
    let workspace = cli_path_workspace();
    let relocated = cli_path_workspace();
    let path = workspace.join("service.etch");
    with_project(&path,true,|project| {
        project.apply(0,|board| {
            let procedure = |unit_revision| json!({"op":"set_service_procedure","id":format!("replace-display-v{unit_revision}"),
                "procedure":{"required_tools":["insulated-driver"],"steps":[format!("Service procedure for unit revision {unit_revision}")]}});
            let applicability = |unit_revision| json!({"op":"set_service_revision_applicability","id":format!("display-procedure-v{unit_revision}"),
                "applicability":{"owner_id":"assembly-main","unit_id":"display-module","unit_revision":unit_revision,
                    "procedure_id":format!("replace-display-v{unit_revision}")}});
            edit(board,serde_json::from_value(procedure(1))?,etchline::parts::get)?;
            edit(board,serde_json::from_value(procedure(2))?,etchline::parts::get)?;
            edit(board,serde_json::from_value(applicability(1))?,etchline::parts::get)?;
            edit(board,serde_json::from_value(applicability(2))?,etchline::parts::get)?;
            Ok(())
        })
    }).unwrap();
    let expected_source: Value = serde_json::from_slice(
        &std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("tx")
            .arg(&path)
            .args(["snapshot-identity", "1"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    let archive = workspace.join("service-evidence.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args([
            "service-revision-applicability",
            "1",
            "assembly-main",
            "display-module",
            "1",
        ])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let copied = relocated.join("evidence-copy.zip");
    fs::copy(archive, &copied).unwrap();
    fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(fs::File::open(copied).unwrap())
        .unwrap()
        .extract(&relocated)
        .unwrap();
    let source: Value =
        serde_json::from_slice(&fs::read(relocated.join("service-source.json")).unwrap()).unwrap();
    let outcome: Value =
        serde_json::from_slice(&fs::read(relocated.join("service-outcome.json")).unwrap()).unwrap();
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(source, expected_source);
    assert_eq!(source["revision"], 1);
    assert_eq!(outcome, printed);
    assert_eq!(outcome["revision"], source["revision"]);
    assert_eq!(outcome["owner_id"], "assembly-main");
    assert_eq!(outcome["unit_revision"], 1);
    assert_eq!(outcome["procedure_id"], "replace-display-v1");
    assert_eq!(outcome["outcome"], "matching_procedure_selected");
    fs::remove_dir_all(relocated).unwrap();
}

fn write_incident_project(path: &std::path::Path, summary: &str) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::json!({"op":"set_incident_intake","id":"incident-1","record":{
                "source":"bench-a","summary":summary,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_incident(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["incident-intake", "1", "incident-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_incident_intake_reports_the_case_and_recorded_source() {
    let workspace = cli_path_workspace();
    let path = workspace.join("intake.etch");
    write_incident_project(&path, "Intermittent status LED");
    let original = std::fs::read(&path).unwrap();
    let report = inspect_incident(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["incident_id"], "incident-1");
    assert_eq!(report["inputs"]["source"], "bench-a");
    assert_eq!(report["inputs"]["summary"], "Intermittent status LED");
    assert_eq!(report["outcome"], "case_recorded");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_incident_intake_is_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_incident_project(&first, "Intermittent status LED");
    write_incident_project(&second, "Display does not initialize");
    let original = inspect_incident(&first);
    let switched = inspect_incident(&second);
    assert_eq!(original["incident_id"], switched["incident_id"]);
    assert_eq!(original["case_count"], 1);
    assert_eq!(switched["case_count"], 1);
    assert_eq!(original["inputs"]["summary"], "Intermittent status LED");
    assert_eq!(switched["inputs"]["summary"], "Display does not initialize");
    assert_eq!(inspect_incident(&first), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn corrective_closure_archive_reopens_with_revision_and_open_outcome() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("case.etch");
    write_incident_project(&path, "Intermittent status LED");
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = json!({"op":"set_corrective_closure","id":"status-led-fix","closure":{
            "incident_id":"incident-1","verifications":{"inspection":"passed","bench-replay":"pending"},
        }});
        edit(board,serde_json::from_value(input)?,etchline::parts::get)
    })).unwrap();
    let original = std::fs::read(&path).unwrap();
    let archive = workspace.join("case.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["corrective-closure", "2", "status-led-fix"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let copy = offline.join("moved.zip");
    std::fs::copy(archive, &copy).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(std::fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read = |name| {
        serde_json::from_slice::<Value>(&std::fs::read(offline.join(name)).unwrap()).unwrap()
    };
    let source = read("closure-source.json");
    let outcome = read("closure-outcome.json");
    assert_eq!(source["revision"], 2);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(outcome["revision"], source["revision"]);
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(outcome["inputs"]["incident_id"], "incident-1");
    assert_eq!(outcome["unresolved_verifications"], json!(["bench-replay"]));
    assert_eq!(outcome["outcome"], "open");
    std::fs::remove_dir_all(offline).unwrap();
}

fn write_reliability_cohort(path: &std::path::Path, withdrawn: &[&str]) {
    with_project(path, true, |project| {
        project.apply(0, |board| {
            let input = serde_json::json!({"op":"set_sample_cohort","id":"cohort-1","record":{
                "units":["unit-a","unit-b"],"withdrawn":withdrawn,
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        })
    })
    .unwrap();
}

fn inspect_reliability_cohort(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["reliability-cohort", "1", "cohort-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_reliability_cohort_reports_the_active_sample_ids() {
    let workspace = cli_path_workspace();
    let path = workspace.join("cohort.etch");
    write_reliability_cohort(&path, &["unit-b"]);
    let original = std::fs::read(&path).unwrap();
    let report = inspect_reliability_cohort(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["cohort_id"], "cohort-1");
    assert_eq!(report["inputs"]["withdrawn"], serde_json::json!(["unit-b"]));
    assert_eq!(report["active_units"], serde_json::json!(["unit-a"]));
    assert_eq!(report["outcome"], "population_resolved");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reliability_cohorts_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_reliability_cohort(&first, &["unit-b"]);
    write_reliability_cohort(&second, &["unit-a"]);
    let original = inspect_reliability_cohort(&first);
    let switched = inspect_reliability_cohort(&second);
    assert_eq!(original["cohort_id"], switched["cohort_id"]);
    assert_eq!(original["active_units"], serde_json::json!(["unit-a"]));
    assert_eq!(switched["active_units"], serde_json::json!(["unit-b"]));
    assert_eq!(inspect_reliability_cohort(&first), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reliability_review_derives_a_finding_from_the_denominator_record() {
    let workspace = cli_path_workspace();
    let path = workspace.join("review.etch");
    with_project(&path, true, |project| {
        project.apply(0,|board| edit(board,serde_json::from_value(serde_json::json!({
            "op":"set_sample_cohort","id":"cohort-1","record":{"units":["unit-a"],"withdrawn":[]}
        }))?,etchline::parts::get))?;
        project.apply(1, |board| {
            edit(
                board,
                serde_json::from_value(serde_json::json!({
                    "op":"set_reliability_rate_denominator","id":"rate-a","denominator":{
                        "cohort_id":"cohort-1","owner":"reviewer-a","unit_hours":100,"failures":2
                    }
                }))?,
                etchline::parts::get,
            )
        })?;
        Ok(())
    })
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["reliability-review", "2", "rate-a"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["finding"]["denominator_id"], "rate-a");
    assert_eq!(report["finding"]["unit_hours"], 100);
    assert!(
        report["finding"]["explanation"]
            .as_str()
            .unwrap()
            .contains("unit-hours")
    );
    std::fs::remove_dir_all(workspace).unwrap();
}
#[test]
fn campaign_comparison_archive_reopens_with_source_revision_and_outcome() {
    use serde_json::Value;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("campaign.etch");
    with_project(&path,true,|project| project.apply(0,|board| {
        edit(board,serde_json::from_value(serde_json::json!({"op":"set_campaign_comparison","id":"campaign-review",
            "comparison":{"baseline_campaign_id":"baseline-run","candidate_campaign_id":"candidate-run",
                "baseline":{"failures":4,"exposure_unit_hours":200},"candidate":{"failures":3,"exposure_unit_hours":75}}}))?,etchline::parts::get)
    })).unwrap();
    let original = std::fs::read(&path).unwrap();
    let archive = workspace.join("campaign.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["reliability-campaign", "1", "campaign-review"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let copy = offline.join("moved.zip");
    std::fs::copy(archive, &copy).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(std::fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read = |name| {
        serde_json::from_slice::<Value>(&std::fs::read(offline.join(name)).unwrap()).unwrap()
    };
    let source = read("campaign-source.json");
    let outcome = read("campaign-outcome.json");
    assert_eq!(source["revision"], 1);
    assert_eq!(outcome["revision"], source["revision"]);
    assert_eq!(outcome["candidate"]["exposure_unit_hours"], 75);
    assert_eq!(outcome["outcome"], "campaigns_compared");
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    std::fs::remove_dir_all(offline).unwrap();
}

fn write_reference_index(path: &std::path::Path, second_reference: &str) {
    with_project(path,true,|project| project.apply(0,|board| {
        let input = serde_json::json!({"op":"set_reference_index","id":"index-1","record":{
            "reference":"R1","projects":{"alpha":{"main":["R1","U1"]},"beta":{"main":[second_reference]}},
        }});
        edit(board,serde_json::from_value(input)?,etchline::parts::get)
    })).unwrap();
}

fn inspect_reference_index(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["reference-index", "1", "index-1"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_reference_index_identifies_each_matching_project_and_board() {
    let workspace = cli_path_workspace();
    let path = workspace.join("index.etch");
    write_reference_index(&path, "R1");
    let original = std::fs::read(&path).unwrap();
    let report = inspect_reference_index(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["index_id"], "index-1");
    assert_eq!(
        report["hits"],
        serde_json::json!([
            {"project_id":"alpha","board_id":"main","reference":"R1"},
            {"project_id":"beta","board_id":"main","reference":"R1"},
        ])
    );
    assert_eq!(report["outcome"], "search_resolved");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_reference_indexes_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_reference_index(&first, "R1");
    write_reference_index(&second, "R2");
    let original = inspect_reference_index(&first);
    let switched = inspect_reference_index(&second);
    assert_eq!(original["index_id"], switched["index_id"]);
    assert_eq!(original["hit_count"], 2);
    assert_eq!(switched["hit_count"], 1);
    assert_eq!(switched["hits"][0]["project_id"], "alpha");
    assert_eq!(inspect_reference_index(&first), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn offline_saved_query_finding_links_to_the_blocked_record() {
    let workspace = cli_path_workspace();
    let path = workspace.join("queries.etch");
    write_reference_index(&path, "R1");
    with_project(&path, true, |project| {
        project.apply(1, |board| {
            let input = serde_json::json!({"op":"set_saved_reference_query","id":"unbound","query":{
                "index_id":"index-1","project_id":"alpha",
            }});
            edit(board, serde_json::from_value(input)?, etchline::parts::get)
        })
    })
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["saved-reference-review", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let offline = workspace.join("review.json");
    std::fs::write(&offline, output.stdout).unwrap();
    std::fs::remove_file(path).unwrap();
    let review: serde_json::Value =
        serde_json::from_slice(&std::fs::read(offline).unwrap()).unwrap();
    let finding = &review["findings"][0];
    assert_eq!(finding["query_id"], review["reports"][0]["query_id"]);
    assert_eq!(finding["index_id"], "index-1");
    assert_eq!(finding["outcome"], "missing_board_binding");
    assert!(
        finding["explanation"]
            .as_str()
            .unwrap()
            .contains("Bind a board")
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_search_provenance_archive_reopens_after_relocation_with_input_revision_and_outcome() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let relocated = cli_path_workspace();
    let path = workspace.join("search.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            let query = serde_json::json!({"op":"set_resistance_query","id":"pullup","query":{
                "expected":{"value":1,"unit":"kiloohm"},
                "candidates":{"R1":{"value":1000,"unit":"ohm"}}
            }});
            edit(board, serde_json::from_value(query)?, etchline::parts::get)
        })
    })
    .unwrap();
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = json!({"op":"set_search_provenance","id":"saved-search","provenance":{
            "source_revision":1,"owner_ids":["owner-a","owner-b"],"query_id":"pullup",
            "query":{"expected":{"value":1,"unit":"kiloohm"},"candidates":{"R1":{"value":1000,"unit":"ohm"}}}
        }});
        edit(board,serde_json::from_value(input)?,etchline::parts::get)
    })).unwrap();
    let source = std::fs::read(&path).unwrap();
    let archive = workspace.join("search.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["search-provenance-archive", "2", "saved-search"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), source);
    let copy = relocated.join("moved.zip");
    std::fs::copy(archive, &copy).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(std::fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&relocated)
        .unwrap();
    let read = |name| {
        serde_json::from_slice::<Value>(&std::fs::read(relocated.join(name)).unwrap()).unwrap()
    };
    let input = read("search-input.json");
    let outcome = read("search-outcome.json");
    assert_eq!(input["input_revision"], 2);
    assert_eq!(input["source_revision"], 1);
    assert_eq!(input["owner_ids"], json!(["owner-a", "owner-b"]));
    assert_eq!(outcome["source_revision"], input["source_revision"]);
    assert_eq!(outcome["outcome"], "current");
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    std::fs::remove_dir_all(relocated).unwrap();
}

fn write_review_drawing_profile(path: &std::path::Path, layer: &str) {
    with_project(path,true,|project| project.apply(0,|board| {
        let input = serde_json::json!({"op":"set_disclosure_profile","id":"supplier-profile","record":{
            "recipient":"supplier-a","approved_layers":[layer],
        }});
        edit(board,serde_json::from_value(input)?,etchline::parts::get)
    })).unwrap();
}

fn inspect_review_drawings(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["review-drawings", "1", "supplier-profile"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_review_drawings_identifies_the_profile_recipient_and_approved_layer() {
    let workspace = cli_path_workspace();
    let path = workspace.join("review.etch");
    write_review_drawing_profile(&path, "top");
    let before = std::fs::read(&path).unwrap();
    let report = inspect_review_drawings(&path);
    assert_eq!(report["revision"], 1);
    assert_eq!(report["profile_id"], "supplier-profile");
    assert_eq!(report["recipient"], "supplier-a");
    assert_eq!(
        report["drawings"],
        serde_json::json!([{"layer":"top","file":"drawing-L1.gbr"}])
    );
    assert_eq!(report["outcome"], "approved_drawings_resolved");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_review_drawing_profiles_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_review_drawing_profile(&first, "top");
    write_review_drawing_profile(&second, "bottom");
    let original = inspect_review_drawings(&first);
    let switched = inspect_review_drawings(&second);
    assert_eq!(original["profile_id"], switched["profile_id"]);
    assert_eq!(
        original["drawings"],
        serde_json::json!([{"layer":"top","file":"drawing-L1.gbr"}])
    );
    assert_eq!(
        switched["drawings"],
        serde_json::json!([{"layer":"bottom","file":"drawing-L2.gbr"}])
    );
    assert_eq!(inspect_review_drawings(&first), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn disclosure_audit_archive_reopens_with_revision_and_blocked_outcome() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("audit.etch");
    write_review_drawing_profile(&path, "top");
    with_project(&path,true,|project| project.apply(1,|board| {
        let input = json!({"op":"set_disclosure_audit","id":"preflight","audit":{
            "profile_id":"supplier-profile","observed_members":["drawing-L1.gbr","private-model.step"],
        }});
        edit(board,serde_json::from_value(input)?,etchline::parts::get)
    })).unwrap();
    let before = std::fs::read(&path).unwrap();
    let archive = workspace.join("audit.zip");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&path)
        .args(["disclosure-audit", "2", "preflight"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let copy = offline.join("moved.zip");
    std::fs::copy(archive, &copy).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    zip::ZipArchive::new(std::fs::File::open(copy).unwrap())
        .unwrap()
        .extract(&offline)
        .unwrap();
    let read = |name| {
        serde_json::from_slice::<Value>(&std::fs::read(offline.join(name)).unwrap()).unwrap()
    };
    let source = read("disclosure-source.json");
    let outcome = read("disclosure-outcome.json");
    assert_eq!(source["revision"], 2);
    assert_eq!(source["snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(outcome["revision"], source["revision"]);
    assert_eq!(
        outcome,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    assert_eq!(outcome["unexpected_members"], json!(["private-model.step"]));
    assert_eq!(outcome["outcome"], "distribution_blocked");
    std::fs::remove_dir_all(offline).unwrap();
}

fn write_controller_rehearsal(path: &std::path::Path, pins: [&str; 2]) {
    let mut project = etchline::project::Project::default();
    project.apply(0,|board| {
        for input in [
            serde_json::json!({"op":"set_firmware_gpio_map","id":"gpio","map":{
                "device":"controller","signals":{"READY":"P1","RESET":"P2"},
            }}),
            serde_json::json!({"op":"set_controller_change_rehearsal","id":"swap","controller_changes":{
                "owner_id":"controller","firmware_map_id":"gpio","fixture_map_id":"production-probes",
                "signals":["READY","RESET"],"fixture_pins":pins,
            }}),
        ] {
            etchline::model::edit(board,serde_json::from_value(input)?,etchline::parts::get)?;
        }
        Ok(())
    }).unwrap();
    std::fs::write(path, serde_json::to_vec(&project).unwrap()).unwrap();
}

fn inspect_controller_rehearsal(path: &std::path::Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args([
            "tx",
            path.to_str().unwrap(),
            "controller-rehearsal",
            "1",
            "swap",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_controller_rehearsal_reports_source_maps_and_outcome() {
    let workspace = cli_path_workspace();
    let path = workspace.join("controller.etch");
    write_controller_rehearsal(&path, ["FP1", "FP2"]);
    let bytes = std::fs::read(&path).unwrap();
    let report = inspect_controller_rehearsal(&path);
    assert_eq!(report["firmware_map_id"], "gpio");
    assert_eq!(report["fixture_map_id"], "production-probes");
    assert_eq!(report["rehearsal_id"], "swap");
    assert_eq!(report["owner_id"], "controller");
    assert_eq!(report["outcome"], "swap_rehearsed");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_controller_rehearsals_are_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    write_controller_rehearsal(&first, ["FP1", "FP2"]);
    write_controller_rehearsal(&second, ["FP3", "FP4"]);
    let original = inspect_controller_rehearsal(&first);
    let switched = inspect_controller_rehearsal(&second);
    assert_eq!(original["fixture_map_id"], switched["fixture_map_id"]);
    assert_eq!(original["fixture_after"]["READY"], "FP2");
    assert_eq!(switched["fixture_after"]["READY"], "FP4");
    assert_eq!(inspect_controller_rehearsal(&first), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn write_historical_replay(path: &std::path::Path, source_id: &str) {
    let mut project = etchline::project::Project::default();
    project.apply(0,|board| edit(board,serde_json::from_value(serde_json::json!({
        "op":"set_historical_replay","id":"replay","historical_replays":{
            "owner_id":"release","source_id":source_id,"expected_format":1,"expected_revision":0,
        },
    }))?,etchline::parts::get)).unwrap();
    std::fs::write(path, serde_json::to_vec(&project).unwrap()).unwrap();
}

fn inspect_historical_replay(
    path: &std::path::Path,
    source: &std::path::Path,
) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(path)
        .args(["historical-replay", "1", "replay"])
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_historical_replay_reports_source_and_outcome() {
    let workspace = cli_path_workspace();
    let source = workspace.join("source.etch");
    let path = workspace.join("qualification.etch");
    let bytes = serde_json::to_vec(&etchline::project::Project::default()).unwrap();
    std::fs::write(&source, &bytes).unwrap();
    write_historical_replay(&path, "legacy-board");
    let result = inspect_historical_replay(&path, &source);
    assert_eq!(result["replay_id"], "replay");
    assert_eq!(result["owner_id"], "release");
    assert_eq!(result["source_id"], "legacy-board");
    assert_eq!(result["outcome"], "historical_project_replayed");
    assert_eq!(std::fs::read(source).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn cli_historical_replay_is_isolated_across_projects() {
    let workspace = cli_path_workspace();
    let source = workspace.join("source.etch");
    let first = workspace.join("first.etch");
    let second = workspace.join("second.etch");
    std::fs::write(
        &source,
        serde_json::to_vec(&etchline::project::Project::default()).unwrap(),
    )
    .unwrap();
    write_historical_replay(&first, "legacy-a");
    write_historical_replay(&second, "legacy-b");
    let original = inspect_historical_replay(&first, &source);
    let switched = inspect_historical_replay(&second, &source);
    assert_eq!(original["replay_id"], switched["replay_id"]);
    assert_eq!(original["source_id"], "legacy-a");
    assert_eq!(switched["source_id"], "legacy-b");
    assert_eq!(inspect_historical_replay(&first, &source), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn dry_run_format_matches_the_committed_native_edit() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("predicted-format.etch");
    let engine = Engine::new(&path, None);
    with_project(&path, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let before = std::fs::read(&path).unwrap();
    let initial = engine.call("tx", json!({"action":"format"})).unwrap();
    let edits = json!([{"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}}]);
    let preview = engine
        .call("apply", json!({"revision":1,"dry_run":true,"edits":edits}))
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    engine
        .call("apply", json!({"revision":1,"edits":edits}))
        .unwrap();
    let current = engine.call("tx", json!({"action":"format"})).unwrap();
    assert_ne!(current["format"], initial["format"]);
    assert_eq!(preview["candidate_format"], current["format"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn checkpoint_restore_report_links_both_diverged_revisions() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("checkpoint-origin.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.thickness_um = Some(1700);
            Ok(())
        })?;
        project.checkpoint(1, "approved".into())?;
        project.undo(1)?;
        project.apply(2, |board| {
            board.thickness_um = Some(2000);
            Ok(())
        })?;
        Ok(())
    })
    .unwrap();
    let engine = Engine::new(&path, None);
    let report = engine
        .call(
            "tx",
            json!({"action":"restore","revision":3,"name":"approved"}),
        )
        .unwrap();
    assert_eq!(report["parent_revision"], 3);
    assert_eq!(report["checkpoint_revision"], 1);
    assert_eq!(report["revision"], 4);
    with_project(&path, false, |project| {
        assert_eq!(project.board(4)?.thickness_um(), 1700);
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn history_export_reports_exact_uncompressed_sizes_for_three_members() {
    use std::{io::Read, process::Command};
    let temp = cli_path_workspace();
    let project = temp.join("board.etch");
    with_project(&project, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let archive = temp.join("history.zip");
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&project)
        .arg("history-bundle")
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["revision"], 1);
    let members = report["member_sizes"].as_object().unwrap();
    assert_eq!(members.len(), 3);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
    assert_eq!(zip.len(), 3);
    for name in ["project.json", "manifest.json", "history.json"] {
        let mut payload = Vec::new();
        zip.by_name(name)
            .unwrap()
            .read_to_end(&mut payload)
            .unwrap();
        assert_eq!(members[name].as_u64(), Some(payload.len() as u64), "{name}");
    }
    let inspected = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&archive)
        .arg("bundle-history")
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn compatibility_preview_reports_feature_origins_from_the_saved_history() {
    let workspace = cli_path_workspace();
    let path = workspace.join("feature-origin.etch");
    let engine = Engine::new(&path, None);
    with_project(&path, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    engine
        .call(
            "apply",
            serde_json::json!({"revision":1,"edits":[
                {"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}}
            ]}),
        )
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let result = engine
        .call("tx", serde_json::json!({"action":"compatibility_preview"}))
        .unwrap();
    assert_eq!(result["compatible"], true);
    assert!(
        result["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|feature| {
                feature["feature"] == "minimum_paste_web" && feature["first_revision"] == 2
            }),
        "{result}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn rejected_edit_at_revision_three_leaves_revision_four_available() {
    use serde_json::json;
    let temp = cli_path_workspace();
    let path = temp.join("stable-index.etch");
    let engine = Engine::new(&path, None);
    with_project(&path, true, |project| {
        for revision in 0..3 {
            project.apply(revision, |_| Ok(()))?;
        }
        Ok(())
    })
    .unwrap();
    let original = std::fs::read(&path).unwrap();
    let rejected = engine
        .call(
            "apply",
            json!({"revision":3,"edits":[
                {"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}},
                {"op":"dfm_rules","rules":{"minimum_paste_web_mm":-1.0}}
            ]}),
        )
        .unwrap_err();
    assert!(
        rejected.to_string().contains("dimension must be positive"),
        "{rejected}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let response = engine
        .call(
            "apply",
            json!({"revision":3,"edits":[
                {"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}}
            ]}),
        )
        .unwrap();
    assert_eq!(response["revision"], 4);
    let history = engine.call("tx", json!({"action":"history"})).unwrap();
    assert_eq!(history["revisions"].as_array().unwrap().len(), 5);
    assert_eq!(history["revisions"][4]["parent"], 3);
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn first_branch_difference_follows_equal_initial_snapshots_on_both_sides() {
    use serde_json::json;
    let dir = cli_path_workspace();
    let path = dir.join("branched.etch");
    with_project(&path, true, |project| {
        project.apply(0, |board| {
            board.thickness_um = Some(1600);
            Ok(())
        })?;
        project.apply(1, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })?;
        project.undo(2)?;
        project.apply(3, |board| {
            board.thickness_um = Some(1900);
            Ok(())
        })?;
        Ok(())
    })
    .unwrap();
    let result = etchline::project::compare_branch_snapshots(&path, 2, 4).unwrap();
    assert_eq!(
        result,
        json!({"common_base":0,"first_difference":{"left_revision":2,"right_revision":4},
            "latest_shared_checkpoint":null})
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn repeated_history_inspection_keeps_source_bytes_and_revision_count() {
    use serde_json::json;
    let dir = cli_path_workspace();
    let path = dir.join("inspection.etch");
    let engine = Engine::new(&path, None);
    with_project(&path, true, |project| {
        project.apply(0, |_| Ok(()))?;
        project.checkpoint(1, "accepted".into())?;
        project.apply(1, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })?;
        Ok(())
    })
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(dir.join("inspection.etch.pending-10-1"), &bytes).unwrap();
    let count = || {
        engine.call("tx", json!({"action":"history"})).unwrap()["revisions"]
            .as_array()
            .unwrap()
            .len()
    };
    let original_count = count();
    for _ in 0..3 {
        let preview = engine
            .call("tx", json!({"action":"compatibility_preview"}))
            .unwrap();
        let audit = engine.call("tx", json!({"action":"audit"})).unwrap();
        let pending = engine.call("tx", json!({"action":"pending"})).unwrap();
        assert_eq!(preview["compatible"], true);
        assert_eq!(
            audit["revision_count"].as_u64(),
            Some(original_count as u64)
        );
        assert_eq!(pending["candidates"][0]["head"], 2);
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(count(), original_count);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stale_native_write_reports_both_expected_and_actual_revisions() {
    use serde_json::json;
    let directory = cli_path_workspace();
    let path = directory.join("revision-conflict.etch");
    let stale_client = Engine::new(&path, None);
    with_project(&path, true, |project| {
        for revision in 0..4 {
            project.apply(revision, |_| Ok(()))?;
        }
        Ok(())
    })
    .unwrap();
    let edits = json!([{"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}}]);
    let current = Engine::new(&path, None)
        .call("apply", json!({"revision":4,"edits":edits}))
        .unwrap();
    assert_eq!(current["revision"], 5);
    let failure = stale_client
        .call("apply", json!({"revision":4,"edits":edits}))
        .unwrap_err();
    let diagnostic: serde_json::Value = serde_json::from_str(&failure.to_string()).unwrap();
    assert_eq!(diagnostic["code"], "stale_revision");
    assert_eq!(diagnostic["expected_revision"], 4);
    assert_eq!(diagnostic["current_revision"], 5);
    assert_eq!(diagnostic["message"], "Retry with the current revision.");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn only_one_concurrent_native_edit_from_the_same_base_commits() {
    use serde_json::json;
    use std::sync::Barrier;
    let directory = cli_path_workspace();
    let path = directory.join("concurrent-native.etch");
    with_project(&path, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let barrier = Barrier::new(2);
    let run = |width| {
        let engine = Engine::new(&path, None);
        barrier.wait();
        engine
            .call(
                "apply",
                json!({
                    "revision":1,
                    "edits":[{"op":"dfm_rules","rules":{"minimum_paste_web_mm":width}}]
                }),
            )
            .map_err(|error| serde_json::from_str::<serde_json::Value>(&error.to_string()).unwrap())
    };
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| run(0.2));
        let b = scope.spawn(|| run(0.3));
        [a.join().unwrap(), b.join().unwrap()]
    });
    let committed: Vec<_> = results
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect();
    assert_eq!(committed.len(), 1);
    assert_eq!(committed[0]["revision"], 2);
    let stale = results
        .iter()
        .find_map(|result| result.as_ref().err())
        .unwrap();
    assert_eq!(stale["code"], "stale_revision");
    assert_eq!(stale["current_revision"], 2);
    assert_eq!(stale["expected_revision"], 1);
    with_project(&path, false, |project| {
        assert_eq!(project.head(), 2);
        let value = project.board(2)?.dfm_rules.minimum_paste_web_um;
        assert!(matches!(value, Some(200 | 300)));
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn restored_snapshot_recovers_its_warnings_and_diagnostic_identity() {
    use serde_json::json;
    let directory = cli_path_workspace();
    let path = directory.join("warning-history.etch");
    let engine = Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[30,25]}]}),
        )
        .unwrap();
    let edits: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":1,"edits":edits}))
        .unwrap();
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":2,"name":"warnings"}),
        )
        .unwrap();
    let inspect = || {
        engine
            .call("inspect", json!({"view":"drc_findings","page":{"limit":1}}))
            .unwrap()
    };
    let warning = inspect();
    assert_eq!(warning["revision"], 2);
    assert_eq!(warning["rows"].as_array().unwrap().len(), 1);
    assert!(warning["snapshot_id"].is_string());
    engine
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    let clean = inspect();
    assert_eq!(clean["revision"], 3);
    assert_eq!(clean["rows"], json!([]));
    assert_ne!(clean["snapshot_id"], warning["snapshot_id"]);
    engine
        .call(
            "tx",
            json!({"action":"restore","revision":3,"name":"warnings"}),
        )
        .unwrap();
    let restored = inspect();
    assert_eq!(restored["revision"], 4);
    assert_eq!(restored["rows"], warning["rows"]);
    assert_eq!(restored["snapshot_id"], warning["snapshot_id"]);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn branch_inspection_selects_latest_checkpoint_on_shared_ancestry() {
    use serde_json::json;
    let directory = cli_path_workspace();
    let path = directory.join("checkpoint-branches.etch");
    with_project(&path, true, |project| {
        project.checkpoint(0, "origin".into())?;
        project.apply(0, |_| Ok(()))?;
        project.checkpoint(1, "common".into())?;
        project.apply(1, |_| Ok(()))?;
        project.apply(2, |_| Ok(()))?;
        project.checkpoint(3, "left-only".into())?;
        project.undo(3)?;
        project.apply(4, |_| Ok(()))?;
        project.checkpoint(5, "right-only".into())?;
        Ok(())
    })
    .unwrap();
    let report = etchline::project::compare_branch_snapshots(&path, 3, 5).unwrap();
    assert_eq!(report["common_base"], 1);
    assert_eq!(
        report["latest_shared_checkpoint"],
        json!({"name":"common","revision":1})
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn history_bundle_comparison_reports_only_checkpoint_labels_when_boards_match() {
    use serde_json::json;
    let directory = cli_path_workspace();
    let source = directory.join("branch.etch");
    with_project(&source, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let copy = directory.join("branch-copy.etch");
    std::fs::copy(&source, &copy).unwrap();
    with_project(&source, true, |project| {
        project.checkpoint(1, "review-in-progress".into())
    })
    .unwrap();
    with_project(&copy, true, |project| {
        project.checkpoint(1, "review-complete".into())
    })
    .unwrap();
    let earlier = directory.join("earlier.zip");
    let later = directory.join("later.zip");
    Engine::new(&source, None)
        .write_history_bundle(&earlier)
        .unwrap();
    Engine::new(&copy, None)
        .write_history_bundle(&later)
        .unwrap();
    let difference = Engine::new(&earlier, None)
        .compare_history_bundles(&later)
        .unwrap();
    assert_eq!(
        difference["checkpoint_label_changes"],
        json!([{
            "revision":1,"before":["review-in-progress"],"after":["review-complete"],
        }])
    );
    assert_eq!(difference["changed_boards"], json!([]));
    assert_eq!(difference["changed_parents"], json!([]));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cli_and_engine_return_the_same_native_history_error_codes() {
    use serde_json::{Value, json};
    use std::process::Command;
    let directory = cli_path_workspace();
    let valid = directory.join("valid.etch");
    with_project(&valid, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let native: Value = serde_json::from_slice(&std::fs::read(&valid).unwrap()).unwrap();
    let mut missing = native.clone();
    missing["revisions"][1]["parent"] = json!(9);
    let mut unsupported = native;
    unsupported["format"] = json!(u32::MAX);
    let packed = directory.join("deduplicated.etch");
    Engine::new(&valid, None)
        .deduplicate_project(&packed)
        .unwrap();
    let packed = std::fs::read_to_string(packed).unwrap();
    let entries = packed.split_once(r#""snapshots":{"#).unwrap().1;
    let key = entries.split_once(':').unwrap().0;
    let id: String = serde_json::from_str(key).unwrap();
    let board = serde_json::from_str::<Value>(&packed).unwrap()["snapshots"][&id].clone();
    let duplicate = packed.replacen(
        r#""snapshots":{"#,
        &format!(r#""snapshots":{{{key}:{board},"#),
        1,
    );
    for (name, bytes, code) in [
        (
            "missing.etch",
            serde_json::to_vec(&missing).unwrap(),
            "native_history_missing_parent",
        ),
        (
            "unknown.etch",
            serde_json::to_vec(&unsupported).unwrap(),
            "native_history_unsupported_format",
        ),
        (
            "duplicate.etch",
            duplicate.into_bytes(),
            "native_history_duplicate_snapshot",
        ),
    ] {
        let path = directory.join(name);
        std::fs::write(&path, bytes).unwrap();
        let engine = Engine::new(&path, None);
        let api = engine.call("tx", json!({"action":"history"})).unwrap_err();
        let api: Value = serde_json::from_str(&api.to_string()).unwrap();
        let cli = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .args(["--json-errors", "tx"])
            .arg(&path)
            .arg("history")
            .output()
            .unwrap();
        assert_eq!(cli.status.code(), Some(1));
        assert!(cli.stdout.is_empty());
        let cli: Value = serde_json::from_slice(&cli.stderr).unwrap();
        assert_eq!(cli, api);
        assert_eq!(cli["code"], code);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cli_dry_run_reports_current_and_planned_revision() {
    use serde_json::{Value, json};
    use std::process::Command;
    let dir = cli_path_workspace();
    let path = dir.join("board.etch");
    with_project(&path, true, |project| {
        project.apply(0, |_| Ok(()))?;
        project.apply(1, |_| Ok(()))
    })
    .unwrap();
    let batch = dir.join("edit.json");
    std::fs::write(
        &batch,
        serde_json::to_vec(&json!([{
            "op":"outline","min":[0,0],"max":[20,16]
        }]))
        .unwrap(),
    )
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("apply")
        .arg(&path)
        .arg("2")
        .arg(&batch)
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["revision"], 2);
    assert_eq!(preview["candidate_revision"], 3);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn interrupted_cli_verification_has_a_distinct_exit_from_completed_drc_failure() {
    use serde_json::{Value, json};
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let dir = cli_path_workspace();
    let path = dir.join("drc.etch");
    let engine = Engine::new(&path, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let binary = env!("CARGO_BIN_EXE_etchline");
    let completed = Command::new(binary)
        .arg("inspect")
        .arg(&path)
        .arg("--verify")
        .output()
        .unwrap();
    assert_eq!(completed.status.code(), Some(2));
    let report: Value = serde_json::from_slice(&completed.stdout).unwrap();
    assert_eq!(report["ok"], false);
    assert!(report["issue_count"].as_u64().unwrap() > 0);
    let error: Value = serde_json::from_slice(&completed.stderr).unwrap();
    assert_eq!(error["code"], "verification_rule_failure");

    let slow = dir.join("slow.etch");
    assert!(
        Command::new("mkfifo")
            .arg(&slow)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(binary)
        .arg("inspect")
        .arg(&slow)
        .arg("--verify")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let lock = dir.join("slow.etch.lock");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lock.exists() && child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !lock.exists() {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("CLI verification did not enter its blocked native read");
    }
    assert!(
        Command::new("kill")
            .arg("-INT")
            .arg(child.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    let until = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    if child.try_wait().unwrap().is_none() {
        child.kill().unwrap();
    }
    let interrupted = child.wait_with_output().unwrap();
    assert_eq!(interrupted.status.signal(), Some(2));
    assert!(interrupted.stdout.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_revision_argument_diagnostics_distinguish_negative_and_overflow() {
    use serde_json::Value;
    use std::process::Command;
    let dir = cli_path_workspace();
    let path = dir.join("board.etch");
    with_project(&path, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    for (revision, explanation) in [
        ("-1", "cannot be negative"),
        ("18446744073709551616", "larger than the maximum"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .args(["--json-errors", "inspect"])
            .arg(&path)
            .arg(revision)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["field"], "revision");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains(revision) && message.contains(explanation),
            "{message}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn machine_readable_native_inspection_names_missing_project_input() {
    use serde_json::Value;
    use std::process::Command;
    let dir = cli_path_workspace();
    let path = dir.join("missing board.etch");
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args(["--json-errors", "inspect"])
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "project_not_found");
    assert_eq!(error["field"], "project");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("missing board.etch")
    );
    assert!(!path.exists());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optional_inspection_warning_leaves_stdout_as_one_json_result() {
    use serde_json::{Value, json};
    use std::process::Command;
    let dir = cli_path_workspace();
    let path = dir.join("drc.etch");
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    Engine::new(&path, None)
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args(["--json-errors", "inspect"])
        .arg(&path)
        .arg("--warn-findings")
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], false);
    let warning: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(warning["code"], "verification_warning");
    assert!(report["issue_count"].as_u64().unwrap() > 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn svg_export_group_plan_matches_later_export_filename_roles() {
    use serde_json::{Value, json};
    use std::{path::Path, process::Command};
    let dir = cli_path_workspace();
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    Engine::new(&project, None)
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]}
            ]}),
        )
        .unwrap();
    let binary = env!("CARGO_BIN_EXE_etchline");
    let plan = Command::new(binary)
        .arg("export")
        .arg(&project)
        .args(["1", "--plan", "svg,schematic"])
        .output()
        .unwrap();
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    assert!(!artifacts.exists());
    let plan: Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(plan["revision"], 1);
    let published = ["svg", "schematic"]
        .into_iter()
        .map(|role| {
            let output = Command::new(binary)
                .arg("export")
                .arg(&project)
                .arg("1")
                .arg(&artifacts)
                .arg(format!("--{role}"))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["revision"], 1);
            let filename = Path::new(report["svg"].as_str().unwrap())
                .file_name()
                .unwrap();
            json!({"role":role,"filename":filename.to_str().unwrap()})
        })
        .collect::<Vec<_>>();
    assert_eq!(plan["members"], json!(published));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn historical_svg_export_identifies_the_revision_that_supplied_copper() {
    use serde_json::{Value, json};
    use std::process::Command;
    let dir = cli_path_workspace();
    let project = dir.join("board.etch");
    let artifacts = dir.join("artifacts");
    let engine = Engine::new(&project, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/usb-uart.json")).unwrap();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let added = engine.call("apply",json!({"revision":1,"edits":[
        {"op":"track","id":"new-copper","net":"USB_DP","side":"top","from":[5,5],"to":[8,5],"width":0.25}
    ]})).unwrap();
    assert_eq!(added["revision"], 2);
    let run = |selection: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("--artifact-dir")
            .arg(&artifacts)
            .arg("export")
            .arg(&project)
            .args(selection)
            .arg("--svg")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let latest = run(&[]);
    let saved = run(&["1"]);
    assert_eq!(latest["revision"], 2);
    assert_eq!(saved["revision"], 1);
    let bytes = |report: &Value| std::fs::read(report["svg"].as_str().unwrap()).unwrap();
    assert_ne!(bytes(&latest), bytes(&saved));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn native_apply_help_explains_expected_revision_and_edit_file_prerequisites() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args(["apply", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("apply PROJECT REVISION BATCH.json"));
    assert!(help.contains("REVISION is the expected current revision"));
    assert!(help.contains("BATCH.json is a file containing the ordered edit array"));
    assert!(help.contains("--dry-run to preview the batch"));
}

#[test]
fn cli_read_catalog_excludes_edit_and_publication_tools() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args(["--tool-catalog", "--effect", "read"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let catalog: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = catalog["tools"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["name"] == "inspect"));
    assert!(
        rows.iter()
            .all(|row| row["effectCategories"] == serde_json::json!(["read"]))
    );
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row["name"].as_str(), Some("apply" | "export")))
    );
}

#[test]
fn cli_inspection_writes_literal_report_name_after_option_terminator() {
    use serde_json::Value;
    let dir = cli_path_workspace();
    let project = dir.join("board.etch");
    with_project(&project, true, |project| project.apply(0, |_| Ok(()))).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .current_dir(&dir)
        .arg("inspect")
        .arg(&project)
        .args(["1", "--report-output", "--", "-report.json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(reply["revision"], 1);
    assert_eq!(
        std::path::Path::new(reply["report"].as_str().unwrap())
            .file_name()
            .unwrap(),
        "-report.json"
    );
    let report: Value =
        serde_json::from_slice(&std::fs::read(dir.join("-report.json")).unwrap()).unwrap();
    assert_eq!(report["revision"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_reads_edit_request_with_unicode_and_spaces_then_reopens_the_project() {
    use serde_json::{Value, json};
    let dir = cli_path_workspace();
    let located = dir.join("révision de la carte");
    std::fs::create_dir(&located).unwrap();
    let file = located.join("édit numéro un.json");
    let path = located.join("circuit imprimé.etch");
    std::fs::write(
        &file,
        serde_json::to_vec(&json!([{
            "op":"outline","min":[0,0],"max":[18,12]
        }]))
        .unwrap(),
    )
    .unwrap();
    let bin = env!("CARGO_BIN_EXE_etchline");
    let applied = std::process::Command::new(bin)
        .arg("apply")
        .arg(&path)
        .arg("0")
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let result: Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(result["revision"], 1);
    let reopened = std::process::Command::new(bin)
        .arg("tx")
        .arg(&path)
        .arg("history")
        .output()
        .unwrap();
    assert!(
        reopened.status.success(),
        "{}",
        String::from_utf8_lossy(&reopened.stderr)
    );
    let history: Value = serde_json::from_slice(&reopened.stdout).unwrap();
    assert_eq!(history["revision"], 1);
    assert_eq!(history["revisions"][1]["parent"], 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_apply_lists_the_two_operations_that_committed_in_input_order() {
    use serde_json::{Value, json};
    let dir = cli_path_workspace();
    let path = dir.join("board.etch");
    let batch = dir.join("two-edits.json");
    let edits = json!([
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}
    ]);
    std::fs::write(&batch, serde_json::to_vec(&edits).unwrap()).unwrap();
    let response = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("apply")
        .arg(&path)
        .arg("0")
        .arg(&batch)
        .output()
        .unwrap();
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    let result: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert_eq!(result["revision"], 1);
    assert_eq!(result["operations"], json!(["outline", "place"]));
    with_project(&path, false, |project| {
        assert_eq!(project.head(), 1);
        assert!(project.board(1)?.components.contains_key("R1"));
        Ok(())
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_json_inspection_matches_between_file_and_stdin_requests() {
    use serde_json::{Value, json};
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let dir = cli_path_workspace();
    let path = dir.join("board.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(engine.call("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}
    ]})).unwrap()["revision"],1);
    let json = serde_json::to_vec(&json!({"view":"components","revision":1})).unwrap();
    let file = dir.join("inspection request.json");
    std::fs::write(&file, &json).unwrap();
    let binary = env!("CARGO_BIN_EXE_etchline");
    let stored = Command::new(binary)
        .arg("inspect")
        .arg(&path)
        .arg("--request")
        .arg(file)
        .output()
        .unwrap();
    let mut child = Command::new(binary)
        .arg("inspect")
        .arg(&path)
        .args(["--request", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&json).unwrap();
    let piped = child.wait_with_output().unwrap();
    assert!(
        stored.status.success(),
        "{}",
        String::from_utf8_lossy(&stored.stderr)
    );
    assert!(
        piped.status.success(),
        "{}",
        String::from_utf8_lossy(&piped.stderr)
    );
    let stored: Value = serde_json::from_slice(&stored.stdout).unwrap();
    let piped: Value = serde_json::from_slice(&piped.stdout).unwrap();
    assert_eq!(stored, piped);
    assert_eq!(piped["revision"], 1);
    assert_eq!(piped["rows"][0]["reference"], "R1");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn export_plan_roles_and_names_are_stable_after_independent_placement_reordering() {
    use serde_json::{Value, json};
    use std::process::Command;
    let dir = cli_path_workspace();
    let left = dir.join("left.etch");
    let right = dir.join("right.etch");
    let first = json!({"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"});
    let second = json!({"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[14,7],"rotation":90,"side":"top"});
    let apply = |path: &std::path::Path, edits| {
        let engine = Engine::new(path, None);
        let result = engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        assert_eq!(result["revision"], 1);
    };
    apply(&left, [first.clone(), second.clone()]);
    apply(&right, [second, first]);
    let plan = |path: &std::path::Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_etchline"))
            .arg("export")
            .arg(path)
            .args(["1", "--plan", "svg,schematic"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let a = plan(&left);
    let b = plan(&right);
    assert_eq!(a, b);
    assert_eq!(
        a["members"],
        json!([
            {"role":"svg","filename":"board-r1.svg"},{"role":"schematic","filename":"schematic-r1.svg"}
        ])
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn drc_class_clearance_fixture_retains_authored_inputs_and_object_ids() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("class-clearance.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let project: etchline::project::Project = serde_json::from_slice(&bytes).unwrap();
    let board = project.board(1).unwrap();
    let source = &fixture["source"];
    let net = source["net"].as_str().unwrap();
    let class = source["class"].as_str().unwrap();
    assert_eq!(board.class_name(net), class);
    assert_eq!(
        json!(board.net_classes[class].clearance),
        source["class_clearance_um"]
    );
    assert_eq!(
        json!(board.net_clearance_overrides[net]),
        source["clearance_um"]
    );
    assert_eq!(board.tracks["usb"].net, net);
    assert_eq!(json!(board.tracks["usb"].width), source["width_um"]);
    assert_eq!(
        json!(board.tracks["neighbor"].a[1] - board.tracks["usb"].a[1] - board.tracks["usb"].width),
        source["gap_um"]
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["clear"]]}))
            .unwrap()["revision"],
        2
    );
    let cleared: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(
        !cleared
            .board(2)
            .unwrap()
            .net_clearance_overrides
            .contains_key(net)
    );
    assert_eq!(cleared.board(2).unwrap().class_name(net), class);
    std::fs::remove_dir_all(workspace).unwrap();
}

fn drc_rule_report(engine: &Engine, revision: u64) -> serde_json::Value {
    let response = engine
        .call(
            "inspect",
            serde_json::json!({"view":"rules","revision":revision}),
        )
        .unwrap();
    serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap()).unwrap()
}

#[test]
fn drc_explicit_net_clearance_wins_and_clearing_restores_inheritance() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("class-clearance-check.etch");
    let engine = Engine::new(path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let source = &fixture["source"];
    let net = source["net"].as_str().unwrap();
    let report = drc_rule_report(&engine, 1);
    assert_eq!(
        report["nets"][net]["minimums_um"]["clearance"],
        source["clearance_um"]
    );
    let violations = report["issues"].as_array().unwrap();
    assert!(
        violations
            .iter()
            .any(|issue| issue["code"] == "clearance" && issue["items"] == source["tracks"])
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["clear"]]}))
            .unwrap()["revision"],
        2
    );
    let inherited = drc_rule_report(&engine, 2);
    assert_eq!(
        inherited["nets"][net]["minimums_um"]["clearance"],
        source["class_clearance_um"]
    );
    assert!(
        !inherited["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "clearance" && issue["items"] == source["tracks"])
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_rules_inspection_explains_clearance_and_tracks_the_original_source() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("class-clearance-source.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let source = &fixture["source"];
    let net = source["net"].as_str().unwrap();
    let prior = drc_rule_report(&engine, 1);
    assert_eq!(
        prior["nets"][net]["clearance_policy"],
        json!({"net":net,"class":source["class"],
        "source":"net_override","inherited_um":source["class_clearance_um"],"explicit_um":source["clearance_um"],
        "effective_um":source["clearance_um"],"pair_floor_um":null})
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["clear"]]}))
            .unwrap()["revision"],
        2
    );
    let bytes = std::fs::read(&path).unwrap();
    let restored = drc_rule_report(&engine, 2);
    assert_eq!(
        restored["nets"][net]["clearance_policy"],
        json!({"net":net,"class":source["class"],
        "source":"net_class","inherited_um":source["class_clearance_um"],"explicit_um":null,
        "effective_um":source["class_clearance_um"],"pair_floor_um":null})
    );
    assert_eq!(prior, drc_rule_report(&engine, 1));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_missing_class_reports_the_name_and_preserves_a_saved_override() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("class-clearance-atomic.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = drc_rule_report(&engine, 1);
    let bytes = std::fs::read(&path).unwrap();
    for dry_run in [true, false] {
        let error = engine
            .call(
                "apply",
                json!({"revision":1,"dry_run":dry_run,
            "edits":[fixture["clear"],fixture["unknown_class"]]}),
            )
            .unwrap_err();
        let error = error.downcast_ref::<etchline::error::CallError>().unwrap();
        assert_eq!(serde_json::to_value(error).unwrap()["edit_index"], 1);
        assert!(
            error.to_string().contains("unknown net class unknown-usb"),
            "{error}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(drc_rule_report(&engine, 1), before);
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_class_clearance_evidence_replays_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let other = cli_path_workspace();
    let path = workspace.join("class-clearance-evidence.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let reply = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,"rules_evidence":true}),
        )
        .unwrap();
    let copy = other.join("moved-clearance-review.zip");
    std::fs::copy(reply["rules_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let mut report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let restored = other.join("project.etch");
    std::fs::write(&restored, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(report["revision"], 1);
    assert_eq!(manifest["replay_revision"], request["revision"]);
    assert_eq!(
        report["nets"]["USB_D+"]["clearance_policy"]["effective_um"],
        fixture["source"]["clearance_um"]
    );
    assert_eq!(
        report["nets"]["USB_D+"]["clearance_policy"]["source"],
        "net_override"
    );
    let engine = Engine::new(restored, Some(other.join("review")));
    let reply = engine.call("inspect", request).unwrap();
    let replay: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    report["revision"] = manifest["replay_revision"].clone();
    assert_eq!(replay, report);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(other).unwrap();
}

#[test]
fn drc_region_overlap_fixture_retains_both_regions_and_authored_track_geometry() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("clearance-fragment-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let declared = serde_json::to_value(board).unwrap();
    assert_eq!(
        declared["rule_regions"]["base-overlap"]["clearance_um"],
        fixture["base_um"]
    );
    assert_eq!(
        declared["rule_regions"]["strict-overlap"]["clearance_um"],
        fixture["strict_um"]
    );
    let victim = &board.tracks[fixture["track"].as_str().unwrap()];
    let neighbor = &board.tracks["neighbor"];
    assert_eq!(victim.a, [2000, 5000]);
    assert_eq!(victim.b, [18000, 5000]);
    assert_eq!(victim.net, "victim");
    assert_eq!(victim.width, 200);
    assert_eq!(neighbor.width, 200);
    assert_eq!(
        json!(neighbor.a[1] - victim.a[1] - (victim.width + neighbor.width) / 2),
        fixture["gap_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_region_clearance_flags_only_the_stricter_positive_length_fragment() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("clearance-fragment.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rule_report(&engine, 1);
    let findings = report["regional_clearance_violations"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    let issue = &findings[0];
    assert_eq!(issue["track"], fixture["track"]);
    assert_eq!(issue["other"], fixture["other"]);
    assert_eq!(issue["source_region"], "strict-overlap");
    assert_eq!(issue["fragment_um"], fixture["interval_um"]);
    assert_eq!(issue["actual_gap_um"], fixture["gap_um"]);
    assert_eq!(issue["effective_clearance_um"], fixture["strict_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_rules_inspection_identifies_the_decision_and_source_for_a_regional_fragment() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("review-regional-fragment.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let response = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,"rule_trace":fixture["track"]}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let verdict = &report["regional_clearance_violations"][0];
    let provenance = &verdict["provenance"];
    assert_eq!(
        *provenance,
        json!({"units":"um","layer":"top","class":"default","net":"victim",
        "selection":"net_override","precedence":20,"region":"strict-overlap","net_selector":"victim"})
    );
    let region = provenance["region"].as_str().unwrap();
    assert_eq!(
        report["rule_regions"][region]["clearance_um"],
        verdict["effective_clearance_um"]
    );
    let spans = report["regional_trace_segments"].as_array().unwrap();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0]["region"], "base-overlap");
    assert_eq!(spans[1]["region"], region);
    assert_eq!(spans[2]["region"], "base-overlap");
    assert_eq!(
        json!([spans[1]["from_um"], spans[1]["to_um"]]),
        verdict["fragment_um"]
    );
    assert_eq!(spans[1]["clearance_um"], fixture["strict_um"]);
    assert_eq!(spans[0]["clearance_um"], fixture["base_um"]);
    assert_eq!(spans[2]["clearance_um"], fixture["base_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_region_vertex_contact_does_not_create_a_strict_fragment() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-clearance-tangent.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["tangent"]]}))
            .unwrap()["revision"],
        2
    );
    let saved = std::fs::read(&path).unwrap();
    let reply = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":2,"rule_trace":fixture["track"]}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(report["regional_clearance_violations"], json!([]));
    let fragments = report["regional_trace_segments"].as_array().unwrap();
    assert_eq!(fragments.len(), 2);
    for fragment in fragments {
        assert_eq!(fragment["region"], "base-overlap");
        assert_eq!(fragment["clearance_um"], fixture["base_um"]);
        assert_ne!(fragment["from_um"], fragment["to_um"]);
    }
    let former = drc_rule_report(&engine, 1);
    assert_eq!(
        former["regional_clearance_violations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_region_fragment_evidence_replays_exact_measurements_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("region-fragment-evidence.etch");
    let relocation = cli_path_workspace();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let source_bytes = std::fs::read(&path).unwrap();
    let captured = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,"rules_evidence":true,
        "rule_trace":fixture["track"]}),
        )
        .unwrap();
    let copied = relocation.join("portable-region-review.zip");
    std::fs::copy(captured["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = relocation.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let stored: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(stored["revision"], manifest["source"]["revision"]);
    let finding = &stored["regional_clearance_violations"][0];
    assert_eq!(finding["track"], fixture["track"]);
    assert_eq!(finding["other"], fixture["other"]);
    assert_eq!(finding["actual_gap_um"], fixture["gap_um"]);
    assert_eq!(finding["fragment_um"], fixture["interval_um"]);
    assert_eq!(finding["effective_clearance_um"], fixture["strict_um"]);
    let engine = Engine::new(&source, Some(relocation.join("artifacts")));
    let replay = engine.call("inspect", request).unwrap();
    let replay: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        replay["regional_trace_segments"],
        stored["regional_trace_segments"]
    );
    assert_eq!(
        replay["regional_clearance_violations"],
        stored["regional_clearance_violations"]
    );
    assert_eq!(std::fs::read(path).unwrap(), source_bytes);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(relocation).unwrap();
}

#[test]
fn drc_native_regional_via_fixture_retains_spans_and_adjacent_layer_policy() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("native-regional-via-span.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = serde_json::to_value(project.board(1).unwrap()).unwrap();
    let expected = &fixture["expected"];
    for entry in ["legal", "restricted"] {
        let via = &board["vias"][expected[entry].as_str().unwrap()];
        assert_eq!(via["span"], expected["span"]);
        assert_eq!(via["diameter"], expected["diameter_um"]);
        assert_eq!(via["drill"], expected["drill_um"]);
    }
    assert_eq!(
        board["vias"]["restricted"]["at"],
        expected["restrained_at_um"]
    );
    assert_eq!(
        board["rule_regions"]["adjacent-span"]["adjacent_vias_only"],
        true
    );
    assert!(
        board["rule_regions"]["broad-span"]
            .get("adjacent_vias_only")
            .is_none()
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_regional_via_span_flags_only_the_nonadjacent_via_inside_the_overlap() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("regional-via-span.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rule_report(&engine, 1);
    let findings = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|issue| issue["code"] == "regional_via_span")
        .collect::<Vec<_>>();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0]["items"],
        json!(["via/restricted", "rule_region/adjacent-span"])
    );
    assert_eq!(findings[0]["net"], "signal");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_via_span_inspection_explains_layers_limit_and_regional_source() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("regional-via-span-explanation.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let via = |id: &str| {
        let reply = engine
            .call(
                "inspect",
                json!({"view":"rules","revision":1,"rule_via":id}),
            )
            .unwrap();
        let report: Value =
            serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap())
                .unwrap();
        report["regional_via_constraint"].clone()
    };
    let expected = &fixture["expected"];
    let restricted = via("restricted");
    assert_eq!(restricted["via_id"], expected["restricted"]);
    assert_eq!(restricted["span_layers"], expected["span_layers"]);
    assert_eq!(
        restricted["span_policy"],
        json!({"actual_steps":2,"maximum_steps":expected["limits_steps"],"region_ids":[expected["region"]],"passed":false})
    );
    assert!(via("legal").get("span_policy").is_none());
    assert_eq!(via("adjacent")["span_policy"]["passed"], true);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_zero_length_span_is_rejected_before_rules_and_without_mutation() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-zero-length-span.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let existing = drc_rule_report(&engine, 1);
    let bytes = std::fs::read(&path).unwrap();
    let failure = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[fixture["zero_span"]]}),
        )
        .unwrap_err();
    let error = failure
        .downcast_ref::<etchline::error::CallError>()
        .unwrap();
    assert_eq!(serde_json::to_value(error).unwrap()["edit_index"], 0);
    assert!(
        error
            .to_string()
            .contains("via span must run from an earlier to a later copper layer"),
        "{error}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(drc_rule_report(&engine, 1), existing);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_regional_via_span_evidence_retains_revision_and_rule_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("via-span-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let expected = &fixture["expected"];
    let capture = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,"rules_evidence":true,
        "rule_via":expected["restricted"]}),
        )
        .unwrap();
    let moved = offline.join("portable-via-span.zip");
    std::fs::copy(capture["rules_evidence"].as_str().unwrap(), &moved).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(moved).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let review: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(review["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let original = &review["regional_via_constraint"];
    assert_eq!(original["via_id"], expected["restricted"]);
    assert_eq!(original["span_layers"], expected["span_layers"]);
    assert_eq!(
        original["span_policy"]["region_ids"],
        json!([expected["region"]])
    );
    assert_eq!(original["span_policy"]["passed"], false);
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replay: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(&replay["regional_via_constraint"], original);
    assert_eq!(replay["issues"], review["issues"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn drc_regional_clearance_quantization_fixture_persists_authored_and_native_values() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("regional-clearance-quantization.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let serialized = serde_json::to_value(project.board(1).unwrap()).unwrap();
    let expected = &fixture["expected"];
    let region = &serialized["rule_regions"][expected["rule"].as_str().unwrap()];
    assert_eq!(region["clearance_authored_mm"], expected["authored_mm"]);
    assert_eq!(region["clearance_um"], expected["resolved_um"]);
    assert_eq!(
        region["polygon"],
        json!([[2000, 2000], [15000, 2000], [15000, 12000], [2000, 12000]])
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

fn drc_rules_requested(engine: &Engine, request: serde_json::Value) -> serde_json::Value {
    let reply = engine.call("inspect", request).unwrap();
    serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap()
}

#[test]
fn drc_regional_clearance_quantization_reports_signed_and_absolute_error() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-quantization-probe.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rules_requested(&engine, fixture["query"].clone());
    let expected = &fixture["expected"];
    let probe = &report["regional_clearance"];
    assert_eq!(probe["resolution"]["clearance_um"], expected["resolved_um"]);
    let trace = &probe["quantization"];
    assert_eq!(trace["authored_mm"], expected["authored_mm"]);
    assert_eq!(trace["resolved_um"], expected["resolved_um"]);
    assert_eq!(trace["direction"], expected["direction"]);
    let signed = expected["difference_um"].as_f64().unwrap();
    assert!((trace["signed_delta_um"].as_f64().unwrap() - signed).abs() < 1e-10);
    assert!((trace["absolute_delta_um"].as_f64().unwrap() - signed.abs()).abs() < 1e-10);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_quantization_inspection_links_authored_input_to_rule_and_board_floor() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-quantization-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rules_requested(&engine, fixture["query"].clone());
    let probe = &report["regional_clearance"];
    let trace = &probe["quantization"];
    assert_eq!(probe["at_um"], json!([5000, 5000]));
    let id = trace["rule_id"].as_str().unwrap();
    assert_eq!(trace["rule_id"], fixture["expected"]["rule"]);
    assert_eq!(trace["rule_id"], probe["resolution"]["selected_region"]);
    assert_eq!(trace["input_field"], "clearance_mm");
    assert_eq!(
        trace["authored_mm"],
        report["rule_regions"][id]["clearance_authored_mm"]
    );
    assert_eq!(
        trace["resolved_um"],
        report["rule_regions"][id]["clearance_um"]
    );
    assert_eq!(
        trace["board_floor_um"],
        fixture["expected"]["decision_floor_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_negative_regional_clearance_preserves_the_previous_quantization_result() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-negative-clearance.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let original = drc_rules_requested(&engine, fixture["query"].clone());
    let bytes = std::fs::read(&path).unwrap();
    let failure = engine
        .call("apply", json!({"revision":1,"edits":[fixture["negative"]]}))
        .unwrap_err();
    let error = failure
        .downcast_ref::<etchline::error::CallError>()
        .unwrap();
    assert_eq!(serde_json::to_value(error).unwrap()["edit_index"], 0);
    assert!(error.to_string().contains("positive"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let current = drc_rules_requested(&engine, fixture["query"].clone());
    assert_eq!(current, original);
    assert_eq!(
        current["regional_clearance"]["resolution"]["clearance_um"],
        fixture["expected"]["resolved_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_quantization_evidence_replays_signed_error_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-quantized-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let mut query = fixture["query"].clone();
    query["rules_evidence"] = json!(true);
    let archive = engine.call("inspect", query).unwrap();
    let copied = offline.join("quantization-review.zip");
    std::fs::copy(archive["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let review: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], fixture["query"]["revision"]);
    assert_eq!(manifest["source"]["revision"], review["revision"]);
    assert_eq!(manifest["replay_revision"], request["revision"]);
    let engine = Engine::new(source, Some(offline.join("artifacts")));
    let replay = drc_rules_requested(&engine, request);
    let trace = &replay["regional_clearance"]["quantization"];
    assert_eq!(trace["rule_id"], fixture["expected"]["rule"]);
    assert_eq!(trace["authored_mm"], fixture["expected"]["authored_mm"]);
    assert_eq!(trace["resolved_um"], fixture["expected"]["resolved_um"]);
    assert_eq!(*trace, review["regional_clearance"]["quantization"]);
    assert_eq!(replay["regional_clearance"], review["regional_clearance"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn drc_pad_waiver_fixture_retains_source_identity_and_clearance_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-pad-waiver-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "tx",
                json!({"action":"approve_clearance_waiver","revision":1,
        "waiver":fixture["approval"]})
            )
            .unwrap()["revision"],
        2
    );
    let snapshot = engine
        .call("tx", json!({"action":"snapshot_identity","revision":1}))
        .unwrap();
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let expected = &fixture["expected"];
    let board = saved.board(2).unwrap();
    let a = board.pad(expected["pad"].as_str().unwrap()).unwrap();
    let b = board.pad(expected["other"].as_str().unwrap()).unwrap();
    assert_eq!(json!(a.diameter), expected["diameter_um"]);
    assert_eq!(
        json!(b.a[0] - a.a[0] - (a.diameter + b.diameter) / 2),
        expected["original_gap_um"]
    );
    assert_eq!(
        etchline::model::CLEARANCE,
        expected["minimum_um"].as_f64().unwrap()
    );
    let state = serde_json::to_value(board).unwrap();
    let stored = &state["drc_waivers"]["clearance"]["original-p1"];
    assert_eq!(stored["pad"], expected["pad"]);
    assert_eq!(stored["other"], expected["other"]);
    assert_eq!(stored["source_revision"], snapshot["revision"]);
    assert_eq!(stored["source_snapshot_id"], snapshot["snapshot_id"]);
    assert_eq!(stored["source_pad"]["generation"], 0);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_clearance_waiver_does_not_follow_a_replaced_pad_with_the_same_label() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-pad-waiver-replacement.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "tx",
                json!({"action":"approve_clearance_waiver","revision":1,
        "waiver":fixture["approval"]})
            )
            .unwrap()["revision"],
        2
    );
    let original = drc_rule_report(&engine, 2);
    let endpoints = json!([fixture["expected"]["other"], fixture["expected"]["pad"]]);
    let has_clearance = |issues: &Value| {
        issues
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["code"] == "clearance" && finding["items"] == endpoints)
    };
    assert!(!has_clearance(&original["issues"]));
    assert!(has_clearance(&original["waived_clearance"]));
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":2,"edits":[fixture["replacement"]]})
            )
            .unwrap()["revision"],
        3
    );
    let updated = drc_rule_report(&engine, 3);
    assert!(has_clearance(&updated["issues"]));
    assert!(updated.get("waived_clearance").is_none());
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = serde_json::to_value(saved.board(3).unwrap()).unwrap();
    assert_eq!(board["drc_waivers"]["pads"]["A.P1"], 1);
    assert_eq!(
        board["drc_waivers"]["clearance"]["original-p1"]["source_pad"]["generation"],
        0
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_waiver_review_names_the_source_revision_and_replacement_identity() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("pad-waiver-review.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "tx",
                json!({"action":"approve_clearance_waiver","revision":1,
        "waiver":fixture["approval"]})
            )
            .unwrap()["revision"],
        2
    );
    let original = drc_rule_report(&engine, 2);
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":2,"edits":[fixture["replacement"]]})
            )
            .unwrap()["revision"],
        3
    );
    let outcome = drc_rule_report(&engine, 3);
    let provenance = &outcome["clearance_waiver_review"][0];
    assert_eq!(provenance["id"], fixture["approval"]["id"]);
    assert_eq!(provenance["status"], "stale_replaced_pad");
    assert_eq!(provenance["rule"], "clearance");
    let saved = &provenance["waiver"];
    assert_eq!(
        saved["source_revision"],
        fixture["approval"]["source_revision"]
    );
    assert_eq!(saved["reviewer_note"], fixture["approval"]["reviewer_note"]);
    assert_eq!(saved["source_pad"]["generation"], 0);
    assert_eq!(provenance["current_pad"]["generation"], 1);
    assert_eq!(
        provenance["finding"]["items"],
        json!([saved["other"], saved["pad"]])
    );
    assert_eq!(provenance["measurement"]["minimum_um"], 150.0);
    assert!((provenance["measurement"]["actual_um"].as_f64().unwrap() - 90.0).abs() < 1e-7);
    assert_eq!(original["clearance_waiver_review"][0]["status"], "applied");
    assert_eq!(original["clearance_waiver_review"][0]["waiver"], *saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_waiver_rejects_a_source_revision_without_the_named_pad_atomically() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pad-waiver-missing-source.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = drc_rule_report(&engine, 1);
    let bytes = std::fs::read(&path).unwrap();
    let mut waiver = fixture["approval"].clone();
    waiver["source_revision"] = json!(0);
    let failure = engine
        .call(
            "tx",
            json!({"action":"approve_clearance_waiver","revision":1,
        "waiver":waiver}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        failure.contains("A.P1") && failure.contains("source revision 0"),
        "{failure}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(drc_rule_report(&engine, 1), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_waiver_evidence_keeps_the_replacement_active_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-pad-replacement-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "tx",
                json!({"action":"approve_clearance_waiver","revision":1,
        "waiver":fixture["approval"]})
            )
            .unwrap()["revision"],
        2
    );
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":2,"edits":[fixture["replacement"]]})
            )
            .unwrap()["revision"],
        3
    );
    let original = engine
        .call("tx", json!({"action":"snapshot_identity","revision":1}))
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":3,"rules_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("relocated-pad-review.zip");
    std::fs::copy(result["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let replay: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], 3);
    assert_eq!(report["revision"], 3);
    assert_eq!(manifest["replay_revision"], replay["revision"]);
    let row = &report["clearance_waiver_review"][0];
    assert_eq!(row["status"], "stale_replaced_pad");
    assert_eq!(row["waiver"]["source_snapshot_id"], original["snapshot_id"]);
    assert_eq!(row["waiver"]["source_revision"], original["revision"]);
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .contains(&row["finding"])
    );
    let engine = Engine::new(source, Some(offline.join("review")));
    let replay = drc_rules_requested(&engine, replay);
    assert_eq!(
        replay["clearance_waiver_review"],
        report["clearance_waiver_review"]
    );
    assert_eq!(replay["issues"], report["issues"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn drc_clearance_witness_fixture_round_trips_both_rotated_rectangles() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("rotated-witness-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = saved.board(1).unwrap();
    let expected = &fixture["expected"];
    for (index, request_field) in ["first", "second"].into_iter().enumerate() {
        let component = fixture["request"][request_field].as_str().unwrap();
        let pad = board.pad(component).unwrap();
        assert_eq!(json!(pad.a), expected["centers_um"][index]);
        let shape = serde_json::to_value(pad.shape.as_ref().unwrap()).unwrap();
        assert_eq!(shape["size"], expected["size_um"]);
        assert_eq!(shape["rotation_mdeg"], expected["rotation_mdeg"][index]);
    }
    assert_eq!(
        board.copper_clearance(Some("left"), Some("right")),
        expected["minimum_um"].as_f64().unwrap()
    );
    let report = drc_rule_report(&engine, 1);
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["code"] == "clearance"
                && finding["items"] == json!(["B.P1", "A.P1"]))
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_two_rotated_rectangles_emit_one_matching_nearest_point_pair() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("rotated-clearance-witness.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":1,
        "clearance_witness":fixture["request"]}),
    );
    let expected = &fixture["expected"];
    let sample = &report["clearance_witness"];
    assert_eq!(sample["first_um"], expected["first_um"]);
    assert_eq!(sample["second_um"], expected["second_um"]);
    assert!(
        (sample["gap_um"].as_f64().unwrap() - expected["actual_um"].as_f64().unwrap()).abs() < 1e-8
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_clearance_witness_inspection_explains_objects_layer_and_rule() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("clearance-witness-provenance.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":1,
        "clearance_witness":fixture["request"]}),
    );
    let finding = &report["clearance_witness"];
    assert_eq!(finding["units"], "um");
    assert_eq!(finding["layer"], fixture["request"]["layer"]);
    assert_eq!(
        finding["first"],
        json!({"id":fixture["request"]["first"],"net":"left"})
    );
    assert_eq!(
        finding["second"],
        json!({"id":fixture["request"]["second"],"net":"right"})
    );
    assert_eq!(
        finding["rule"],
        json!({"kind":"net_clearance","minimum_um":fixture["expected"]["minimum_um"],"passed":false})
    );
    assert_eq!(
        report["nets"]["left"]["clearance_policy"]["effective_um"],
        200
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_clearance_witness_reverses_roles_without_changing_saved_bytes() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("clearance-witness-reversal.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let check = |first: &Value, second: &Value| {
        drc_rules_requested(
            &engine,
            json!({"view":"rules","revision":1,
        "clearance_witness":{"first":first,"second":second,"layer":fixture["request"]["layer"]}}),
        )["clearance_witness"]
            .clone()
    };
    let first = &fixture["request"]["first"];
    let second = &fixture["request"]["second"];
    let direct = check(first, second);
    let reversed = check(second, first);
    assert_eq!(direct["first_um"], reversed["second_um"]);
    assert_eq!(direct["second_um"], reversed["first_um"]);
    assert_eq!(direct["first"], reversed["second"]);
    assert_eq!(direct["second"], reversed["first"]);
    assert_eq!(direct["rule"], reversed["rule"]);
    assert_eq!(direct["gap_um"], reversed["gap_um"]);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_clearance_witness_evidence_replays_exact_points_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("witness-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,"rules_evidence":true,
        "clearance_witness":fixture["request"]}),
        )
        .unwrap();
    let copied = offline.join("witness-evidence.zip");
    std::fs::copy(result["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let expected = &fixture["expected"];
    assert_eq!(
        recorded["clearance_witness"]["first_um"],
        expected["first_um"]
    );
    assert_eq!(
        recorded["clearance_witness"]["second_um"],
        expected["second_um"]
    );
    let engine = Engine::new(source, Some(offline.join("artifacts")));
    let replay = drc_rules_requested(&engine, request);
    assert_eq!(replay["clearance_witness"], recorded["clearance_witness"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn drc_dependency_fixture_keeps_the_moved_component_zone_and_distant_edge() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-dependency-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["move"]]}))
            .unwrap()["revision"],
        2
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let old = project.board(1).unwrap();
    let new = project.board(2).unwrap();
    let expected = &fixture["expected"];
    assert_eq!(json!(old.components["U1"].at), expected["before_um"]);
    assert_eq!(json!(new.components["U1"].at), expected["after_um"]);
    assert_eq!(old.pad("E1.1").unwrap(), new.pad("E1.1").unwrap());
    let state = serde_json::to_value(new).unwrap();
    assert_eq!(state["pours"]["zone"]["bounds"], expected["zone_bounds_um"]);
    assert_eq!(
        etchline::model::EDGE,
        expected["limit_um"].as_f64().unwrap()
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_dependency_comparison_reuses_the_unchanged_edge_but_refreshes_component_and_zone() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-dependency-cache.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["move"]]}))
            .unwrap()["revision"],
        2
    );
    let bytes = std::fs::read(&path).unwrap();
    let report = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":2,"against":1,"drc_dependencies":fixture["query"]}),
    );
    let dependencies = &report["drc_dependencies"];
    let old = &dependencies["baseline"]["checks"];
    let current = &dependencies["current"];
    assert_eq!(current["component"]["reused"], false);
    assert_eq!(current["zone"]["reused"], false);
    assert_eq!(current["edge"]["reused"], true);
    assert_eq!(old["edge"]["result"], current["edge"]["result"]);
    assert_eq!(
        current["edge"]["result"]["clearance_um"],
        fixture["expected"]["edge_um"]
    );
    assert_eq!(
        current["edge"]["result"]["minimum_um"],
        fixture["expected"]["limit_um"]
    );
    assert_eq!(
        current["component"]["result"]["position_um"],
        fixture["expected"]["after_um"]
    );
    assert_eq!(
        old["component"]["result"]["position_um"],
        fixture["expected"]["before_um"]
    );
    assert_ne!(
        old["zone"]["result"]["fill"],
        current["zone"]["result"]["fill"]
    );
    let fresh = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":2,"drc_dependencies":fixture["query"]}),
    );
    for kind in ["component", "edge", "zone"] {
        assert_eq!(
            fresh["drc_dependencies"]["current"][kind]["result"], current[kind]["result"],
            "{kind}"
        );
        assert_eq!(fresh["drc_dependencies"]["current"][kind]["reused"], false);
    }
    assert_eq!(report["issues"], fresh["issues"]);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_dependency_inspection_traces_each_reuse_decision_to_inputs_and_results() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-dependency-review.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["move"]]}))
            .unwrap()["revision"],
        2
    );
    let report = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":2,"against":1,"drc_dependencies":fixture["query"]}),
    );
    let dependencies = &report["drc_dependencies"];
    let baseline = &dependencies["baseline"]["checks"];
    let current = &dependencies["current"];
    assert_eq!(report["revision"], 2);
    assert_eq!(dependencies["baseline"]["revision"], 1);
    assert_eq!(
        current["component"]["result"]["component"],
        fixture["query"]["component"]
    );
    assert_eq!(current["zone"]["result"]["id"], fixture["query"]["zone"]);
    assert_eq!(
        current["zone"]["result"]["bounds_um"],
        fixture["expected"]["zone_bounds_um"]
    );
    assert_eq!(
        current["edge"]["result"]["object"],
        fixture["query"]["edge_pad"]
    );
    for kind in ["component", "zone", "edge"] {
        let now = &current[kind]["inputs_sha256"];
        let then = &baseline[kind]["inputs_sha256"];
        assert_eq!(now.as_str().unwrap().len(), 64);
        assert_eq!(current[kind]["reused"], now == then, "{kind}");
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_dependency_evidence_replays_real_cache_decisions_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-cache-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["move"]]}))
            .unwrap()["revision"],
        2
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":2,"against":1,
        "drc_dependencies":fixture["query"],"rules_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("dependency-results.zip");
    std::fs::copy(review["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 2);
    assert_eq!(manifest["baseline_source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["against"], manifest["replay_baseline"]);
    let replay = drc_rules_requested(
        &Engine::new(source, Some(offline.join("artifacts"))),
        request,
    );
    let expected = &recorded["drc_dependencies"];
    let actual = &replay["drc_dependencies"];
    assert_eq!(actual["baseline"]["revision"], manifest["replay_baseline"]);
    assert_eq!(actual["baseline"]["checks"], expected["baseline"]["checks"]);
    assert_eq!(actual["current"], expected["current"]);
    assert_eq!(actual["current"]["edge"]["reused"], true);
    assert_eq!(actual["current"]["zone"]["reused"], false);
    assert_eq!(replay["issues"], recorded["issues"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn drc_batch_gate_fixture_keeps_the_three_native_findings_and_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-batch-gate-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = saved.board(1).unwrap();
    let expected = &fixture["expected"];
    for endpoint in expected["object_ids"].as_array().unwrap() {
        assert_eq!(
            json!(board.pad(endpoint.as_str().unwrap()).unwrap().diameter),
            expected["pad_diameter_um"]
        );
    }
    let (a, b) = (board.pad("A.1").unwrap(), board.pad("B.1").unwrap());
    assert_eq!(
        json!(b.a[0] - a.a[0] - (a.diameter + b.diameter) / 2),
        expected["gap_um"]
    );
    assert_eq!(
        board.copper_clearance(Some("left"), Some("right")),
        expected["minimum_um"].as_f64().unwrap()
    );
    assert_eq!(
        etchline::model::EDGE,
        expected["edge_minimum_um"].as_f64().unwrap()
    );
    let issues = etchline::geometry::check(board);
    assert_eq!(
        issues
            .iter()
            .filter(|issue| issue.code == "clearance")
            .count(),
        1
    );
    assert_eq!(
        issues
            .iter()
            .filter(|issue| issue.code == "board_edge")
            .count(),
        2
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

fn drc_cli_gate(
    path: &std::path::Path,
    profile: &serde_json::Value,
) -> (std::process::Output, serde_json::Value) {
    let profile_path = path.with_file_name("review profile.json");
    std::fs::write(&profile_path, serde_json::to_vec(profile).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .args(["--json-errors", "inspect"])
        .arg(path)
        .args(["--verify", "--profile"])
        .arg(profile_path)
        .output()
        .unwrap();
    let summary: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    let review =
        serde_json::from_slice(&std::fs::read(summary["report"].as_str().unwrap()).unwrap())
            .unwrap();
    (output, review)
}

#[test]
fn drc_batch_gate_uses_blocking_exit_status_and_three_ordered_finding_ids() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-batch-gate.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let (output, review) = drc_cli_gate(&path, &fixture["profile"]);
    assert_eq!(output.status.code(), Some(2));
    let gate = &review["drc_gate"];
    assert_eq!(gate["ok"], false);
    assert_eq!(gate["blocking_count"], 1);
    assert_eq!(gate["advisory_count"], 2);
    let findings = gate["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    let ids = findings
        .iter()
        .map(|row| row["finding_id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "verification_rule_failure");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_gate_inspection_names_the_source_objects_measurements_and_policy() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-gate-provenance.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = drc_rules_requested(
        &engine,
        json!({"view":"rules","revision":1,"drc_gate":fixture["profile"]}),
    );
    let rows = report["drc_gate"]["findings"].as_array().unwrap();
    let blocker = rows
        .iter()
        .find(|row| row["severity"] == "blocking")
        .unwrap();
    assert_eq!(blocker["code"], fixture["expected"]["blocking"]);
    assert_eq!(blocker["items"], json!(["B.1", "A.1"]));
    assert_eq!(blocker["decision"], "blocking_default");
    let amount = &blocker["measurement"];
    assert_eq!(amount["units"], "um");
    assert_eq!(
        amount["actual_um"].as_f64().unwrap(),
        fixture["expected"]["gap_um"].as_f64().unwrap()
    );
    assert_eq!(amount["minimum_um"], fixture["expected"]["minimum_um"]);
    let advisory = rows
        .iter()
        .filter(|row| row["severity"] == "advisory")
        .collect::<Vec<_>>();
    assert_eq!(advisory.len(), 2);
    for row in advisory {
        assert_eq!(row["code"], fixture["expected"]["advisory"]);
        assert_eq!(row["decision"], "profile_advisory");
        assert_eq!(
            row["measurement"]["minimum_um"],
            fixture["expected"]["edge_minimum_um"]
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_batch_gate_profile_excludes_the_blocker_without_changing_saved_bytes() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("drc-gate-exclusion.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let (blocked, before) = drc_cli_gate(&path, &fixture["profile"]);
    assert_eq!(blocked.status.code(), Some(2));
    let original = before["drc_gate"]["findings"].as_array().unwrap();
    let mut profile = fixture["profile"].clone();
    profile["excluded_codes"] = json!([fixture["expected"]["blocking"]]);
    let (output, after) = drc_cli_gate(&path, &profile);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let gate = &after["drc_gate"];
    assert_eq!(gate["ok"], true);
    assert_eq!(gate["blocking_count"], 0);
    assert_eq!(gate["advisory_count"], 2);
    let expected = original
        .iter()
        .filter(|row| row["severity"] == "advisory")
        .collect::<Vec<_>>();
    assert_eq!(gate["findings"], json!(expected));
    assert_eq!(gate["excluded"].as_array().unwrap().len(), 1);
    assert_eq!(gate["excluded"][0]["decision"], "profile_exclusion");
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn drc_batch_gate_replays_the_same_blocker_advisories_and_exit_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/drc/drc_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("drc-gate-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"rules","revision":1,
        "drc_gate":fixture["profile"],"rules_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("portable-drc-gate.zip");
    std::fs::copy(review["rules_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], report["revision"]);
    assert_eq!(report["revision"], 1);
    assert_eq!(manifest["replay_revision"], request["revision"]);
    assert_eq!(request["drc_gate"], fixture["profile"]);
    let (result, replayed) = drc_cli_gate(&source, &request["drc_gate"]);
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(replayed["drc_gate"], report["drc_gate"]);
    assert_eq!(replayed["drc_gate"]["blocking_count"], 1);
    assert_eq!(replayed["drc_gate"]["advisory_count"], 2);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_shove_budget_fixture_retains_the_track_dimensions_and_clearance() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-shove-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let moving = &board.tracks[expected["moving"].as_str().unwrap()];
    let obstacle = &board.tracks[expected["obstacle"].as_str().unwrap()];
    assert_eq!(json!(moving.width), expected["width_um"]);
    assert_eq!(json!(obstacle.width), expected["width_um"]);
    assert_eq!(json!(obstacle.a[0]), expected["obstacle_before_um"]);
    assert_eq!(moving.layer, obstacle.layer);
    let gap = board.copper_clearance(Some(&moving.net), Some(&obstacle.net));
    assert_eq!(gap, expected["clearance_um"].as_f64().unwrap());
    let displacement = expected["target_um"].as_i64().unwrap()
        + i64::from((moving.width + obstacle.width) / 2)
        + gap as i64
        - i64::from(obstacle.a[0]);
    assert_eq!(json!(displacement), expected["displacement_um"]);
    assert!(displacement <= expected["budget_um"].as_i64().unwrap());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_native_shove_moves_one_unlocked_track_within_the_budget() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-native-shove.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let mut request = fixture["request"].clone();
    request["op"] = json!("shove_track");
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"dry_run":true,"edits":[request]}),
        )
        .unwrap();
    assert_eq!(preview["candidate_revision"], 2);
    assert_eq!(
        preview["copper"]["tracks"]["modified"],
        json!(["track/moving", "track/obstacle"])
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[request],"fingerprint":preview["fingerprint"]})
            )
            .unwrap()["revision"],
        2
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(2).unwrap();
    assert_eq!(
        json!(board.tracks["moving"].a[0]),
        fixture["expected"]["target_um"]
    );
    assert_eq!(
        json!(board.tracks["obstacle"].a[0]),
        fixture["expected"]["obstacle_after_um"]
    );
    let displacement =
        board.tracks["obstacle"].a[0] - project.board(1).unwrap().tracks["obstacle"].a[0];
    assert_eq!(json!(displacement), fixture["expected"]["displacement_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_shove_inspection_reports_both_track_ids_and_budget_measurements() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-shove-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"route_shove","revision":1,"route_shove":fixture["request"]}),
        )
        .unwrap();
    let expected = &fixture["expected"];
    let preview = &result["shove"];
    assert_eq!(result["revision"], 1);
    assert_eq!(preview["moving"]["track"], expected["moving"]);
    assert_eq!(preview["moving"]["width_um"], expected["width_um"]);
    assert_eq!(preview["moving"]["after_um"][0][0], expected["target_um"]);
    assert_eq!(preview["displaced"]["track"], expected["obstacle"]);
    assert_eq!(
        preview["displaced"]["before_um"][0][0],
        expected["obstacle_before_um"]
    );
    assert_eq!(
        preview["displaced"]["after_um"][0][0],
        expected["obstacle_after_um"]
    );
    assert_eq!(preview["displacement_um"], expected["displacement_um"]);
    assert_eq!(preview["budget_um"], expected["budget_um"]);
    assert_eq!(
        preview["required_clearance_um"].as_f64().unwrap(),
        expected["clearance_um"].as_f64().unwrap()
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_shove_over_budget_leaves_both_tracks_and_saved_bytes_unchanged() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-shove-blocked.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let mut request = fixture["request"].clone();
    request["displacement_budget_mm"] = json!(0.20);
    let failure = engine
        .call(
            "inspect",
            json!({"view":"route_shove","revision":1,"route_shove":request}),
        )
        .unwrap_err();
    let evidence = failure.to_string();
    assert!(
        evidence.contains("track/obstacle")
            && evidence.contains("300 um")
            && evidence.contains("200 um"),
        "{evidence}"
    );
    request["op"] = json!("shove_track");
    assert!(
        engine
            .call("apply", json!({"revision":1,"edits":[request]}))
            .is_err()
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_shove_evidence_replays_requested_budget_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("shove-evidence-source.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let response = engine
        .call(
            "inspect",
            json!({"view":"route_shove","revision":1,"route_evidence":true,
        "route_shove":fixture["request"]}),
        )
        .unwrap();
    let copied = offline.join("portable-shove.zip");
    std::fs::copy(response["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(
        original["shove"]["displaced"]["track"],
        fixture["expected"]["obstacle"]
    );
    assert_eq!(
        original["shove"]["displacement_um"],
        fixture["expected"]["displacement_um"]
    );
    assert_eq!(
        original["shove"]["budget_um"],
        fixture["expected"]["budget_um"]
    );
    let engine = Engine::new(source, Some(offline.join("artifacts")));
    let replay = engine.call("inspect", request).unwrap();
    assert_eq!(replay["shove"], original["shove"]);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_via_candidate_fixture_retains_the_partial_span_and_clearance_land() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-via-preview-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = saved.board(1).unwrap();
    assert_eq!(board.inner_copper_layers, ["inner1", "inner2"]);
    let span = &board.via_spans["signal"];
    assert_eq!(json!(span), json!([fixture["request"]["candidates"][0]]));
    let pad = board
        .pad(fixture["expected"]["pad"].as_str().unwrap())
        .unwrap();
    assert_eq!(json!(pad.a), fixture["expected"]["pad_position_um"]);
    assert_eq!(json!(pad.diameter), fixture["expected"]["pad_diameter_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_via_preview_offers_the_partial_span_and_withholds_the_unlisted_through_span() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("router-via-candidates.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let preview = engine
        .call(
            "inspect",
            json!({"view":"route_via_candidates","revision":1,
        "route_via_candidates":fixture["request"]}),
        )
        .unwrap();
    let review = &preview["via_review"];
    assert_eq!(review["position_um"], fixture["expected"]["position_um"]);
    assert_eq!(
        review["candidates"][0]["span"],
        fixture["request"]["candidates"][0]
    );
    assert_eq!(review["candidates"][0]["offered"], true);
    assert_eq!(review["candidates"][0]["reasons"], json!([]));
    assert_eq!(
        review["candidates"][1]["span"],
        fixture["request"]["candidates"][1]
    );
    assert_eq!(review["candidates"][1]["offered"], false);
    assert_eq!(
        review["candidates"][1]["reasons"][0]["code"],
        fixture["expected"]["excluded"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_via_candidate_inspection_exposes_dimensions_and_source_span_rule() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("router-via-provenance.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let preview = engine
        .call(
            "inspect",
            json!({"view":"route_via_candidates","revision":1,
        "route_via_candidates":fixture["request"]}),
        )
        .unwrap();
    let review = &preview["via_review"];
    assert_eq!(preview["revision"], 1);
    assert_eq!(review["net"], fixture["request"]["net"]);
    assert_eq!(review["position_um"], fixture["expected"]["position_um"]);
    assert_eq!(review["diameter_um"], fixture["expected"]["diameter_um"]);
    assert_eq!(review["drill_um"], fixture["expected"]["drill_um"]);
    let excluded = &review["candidates"][1]["reasons"][0];
    assert_eq!(excluded["code"], fixture["expected"]["excluded"]);
    assert_eq!(excluded["rule"], "set_via_spans");
    assert_eq!(
        excluded["allowed_spans"],
        json!([fixture["request"]["candidates"][0]])
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_via_candidate_clearance_rejects_both_spans_without_mutation() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("router-via-blocked.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let mut request = fixture["request"].clone();
    request["at"] = fixture["blocked_at"].clone();
    let preview = engine
        .call(
            "inspect",
            json!({"view":"route_via_candidates","revision":1,
        "route_via_candidates":request}),
        )
        .unwrap();
    let review = &preview["via_review"];
    assert_eq!(
        review["position_um"],
        fixture["expected"]["blocked_position_um"]
    );
    for candidate in review["candidates"].as_array().unwrap() {
        assert_eq!(candidate["offered"], false);
        assert!(
            candidate["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reason| {
                    reason["code"] == "copper_clearance"
                        && reason["object"] == fixture["expected"]["pad"]
                })
        );
    }
    assert_eq!(
        review["candidates"][0]["reasons"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        review["candidates"][1]["reasons"][0]["code"],
        fixture["expected"]["excluded"]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_via_candidates_replay_the_same_geometry_and_rule_from_relocated_evidence() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("via-preview-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let archive = engine
        .call(
            "inspect",
            json!({"view":"route_via_candidates","revision":1,"route_evidence":true,
        "route_via_candidates":fixture["request"]}),
        )
        .unwrap();
    let copied = offline.join("via-review-evidence.zip");
    std::fs::copy(archive["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let outcome = &recorded["via_review"];
    assert_eq!(outcome["position_um"], fixture["expected"]["position_um"]);
    assert_eq!(outcome["candidates"][0]["offered"], true);
    assert_eq!(
        outcome["candidates"][1]["reasons"][0]["code"],
        fixture["expected"]["excluded"]
    );
    let engine = Engine::new(source, Some(offline.join("artifacts")));
    let replay = engine.call("inspect", request).unwrap();
    assert_eq!(replay["via_review"], *outcome);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_connector_escape_fixture_preserves_source_pad_and_corridor_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("connector-escape-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let component = fixture["request"]["start_pad"].as_str().unwrap();
    assert_eq!(
        json!(board.pad(component).unwrap().a),
        fixture["expected"]["point_um"][0]
    );
    let state = serde_json::to_value(board).unwrap();
    let region = &state["rule_regions"]["connector-corridor"];
    assert_eq!(region["net"], fixture["request"]["net"]);
    assert_eq!(
        region["minimum_trace_width_um"],
        fixture["expected"]["width_um"]
    );
    let width =
        region["polygon"][2][1].as_i64().unwrap() - region["polygon"][0][1].as_i64().unwrap();
    assert_eq!(json!(width), fixture["expected"]["corridor_width_um"]);
    assert_eq!(
        board.copper_clearance(Some("signal"), Some("neighbor")),
        fixture["expected"]["minimum_clearance_um"]
            .as_f64()
            .unwrap()
    );
    assert!(board.tracks.is_empty());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_connector_escape_applies_two_segments_and_preserves_neighbor_clearance() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("connector-escape-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let mut request = fixture["request"].clone();
    request["op"] = json!("connector_escape");
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[request],"dry_run":true}),
        )
        .unwrap();
    assert_eq!(
        preview["copper"]["tracks"]["added"],
        json!(["track/escape-a", "track/escape-b"])
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[request],"fingerprint":preview["fingerprint"]})
            )
            .unwrap()["revision"],
        2
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(2).unwrap();
    let [first, second] = [&board.tracks["escape-a"], &board.tracks["escape-b"]];
    assert_eq!(
        json!([first.a, first.b, second.b]),
        fixture["expected"]["point_um"]
    );
    assert_eq!(first.b, second.a);
    for track in [first, second] {
        assert_eq!(json!(track.width), fixture["expected"]["width_um"]);
    }
    assert_eq!(
        board.pad("J1.P2").unwrap(),
        project.board(1).unwrap().pad("J1.P2").unwrap()
    );
    let neighbor = board.pad("J1.P2").unwrap();
    let gap =
        f64::from(neighbor.a[1] - first.a[1]) - f64::from(first.width + neighbor.diameter) / 2.0;
    assert_eq!(gap, fixture["expected"]["gap_um"].as_f64().unwrap());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_connector_escape_inspection_reports_corridor_and_adjacent_pad_gap() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("connector-escape-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_escape","revision":1,"route_escape":fixture["request"]}),
        )
        .unwrap();
    let details = &review["escape_review"];
    let expected = &fixture["expected"];
    assert_eq!(review["revision"], 1);
    assert_eq!(details["corridor"], fixture["request"]["corridor"]);
    assert_eq!(details["trace_ids"], fixture["request"]["trace_ids"]);
    assert_eq!(details["neighbor_pad"], expected["neighbor"]);
    assert_eq!(
        details["corridor_bounding_width_um"],
        expected["corridor_width_um"]
    );
    assert_eq!(details["trace_width_um"], expected["width_um"]);
    assert_eq!(details["points_um"], expected["point_um"]);
    assert_eq!(details["actual_gap_um"], expected["gap_um"]);
    assert_eq!(
        details["minimum_clearance_um"],
        expected["minimum_clearance_um"]
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_connector_escape_rejects_the_narrow_corridor_without_mutation() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("connector-escape-narrow.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["narrow"]]}))
            .unwrap()["revision"],
        2
    );
    let bytes = std::fs::read(&path).unwrap();
    let original: etchline::project::Project = serde_json::from_slice(&bytes).unwrap();
    let board = serde_json::to_value(original.board(2).unwrap()).unwrap();
    let limits = &board["rule_regions"]["connector-corridor"]["polygon"];
    assert_eq!(
        json!(limits[2][1].as_i64().unwrap() - limits[0][1].as_i64().unwrap()),
        fixture["expected"]["narrow_width_um"]
    );
    let failure = engine
        .call(
            "inspect",
            json!({"view":"route_escape","revision":2,"route_escape":fixture["request"]}),
        )
        .unwrap_err();
    assert!(
        failure
            .to_string()
            .contains("does not fit the declared corridor"),
        "{failure}"
    );
    let mut request = fixture["request"].clone();
    request["op"] = json!("connector_escape");
    assert!(
        engine
            .call("apply", json!({"revision":2,"edits":[request]}))
            .is_err()
    );
    let saved = std::fs::read(path).unwrap();
    let after: etchline::project::Project = serde_json::from_slice(&saved).unwrap();
    assert_eq!(saved, bytes);
    assert_eq!(
        after.board(2).unwrap().tracks,
        original.board(2).unwrap().tracks
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_connector_escape_replays_both_segments_and_clearance_from_offline_evidence() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("escape-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_escape","revision":1,"route_evidence":true,
        "route_escape":fixture["request"]}),
        )
        .unwrap();
    let copied = offline.join("portable-escape.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let outcome = &recorded["escape_review"];
    assert_eq!(outcome["trace_ids"], fixture["request"]["trace_ids"]);
    assert_eq!(outcome["points_um"], fixture["expected"]["point_um"]);
    assert_eq!(outcome["actual_gap_um"], fixture["expected"]["gap_um"]);
    let engine = Engine::new(source, Some(offline.join("artifacts")));
    let replay = engine.call("inspect", request).unwrap();
    assert_eq!(replay["escape_review"], *outcome);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_rip_up_budget_fixture_retains_the_original_track_and_four_failures() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("rip-up-budget-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let track = &board.tracks[expected["track"].as_str().unwrap()];
    assert_eq!(json!([track.a, track.b]), expected["track_um"]);
    assert_eq!(json!(track.width), expected["width_um"]);
    let report = engine
        .call(
            "apply",
            json!({"revision":1,"dry_run":true,"route":fixture["route"]}),
        )
        .unwrap();
    assert_eq!(report["copper"]["tracks"]["added"], json!([]));
    let unresolved = report["unresolved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["net"].clone())
        .collect::<Vec<_>>();
    assert_eq!(json!(unresolved), expected["blocked"]);
    assert_eq!(project.head(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_rip_up_budget_counts_three_rejected_trials_without_changing_copper() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("rip-up-budget-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let route = format!(
        "{} --rip-up-attempts {}",
        fixture["route"].as_str().unwrap(),
        fixture["expected"]["budget"]
    );
    let preview = engine
        .call("apply", json!({"revision":1,"route":route,"dry_run":true}))
        .unwrap();
    assert_eq!(
        preview["rip_up"],
        json!({"budget":3,"considered":3,"accepted":0,"rejected":3,"exhausted":true})
    );
    let trials = preview["rip_up_trials"].as_array().unwrap();
    assert_eq!(trials.len(), 3);
    assert!(
        trials
            .iter()
            .all(|trial| trial["outcome"] == "disconnects_complete_net")
    );
    assert!(
        trials
            .iter()
            .all(|trial| trial["removed_objects"] == json!(["track/borrowable"]))
    );
    assert_eq!(
        preview["copper"]["tracks"],
        json!({"added":[],"modified":[],"removed":[]})
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_rip_up_inspection_exposes_trial_targets_removed_objects_and_rejections() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("rip-up-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let command = format!("{} --rip-up-attempts 3", fixture["route"].as_str().unwrap());
    let reply = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_rip_up","route_rip_up":command}),
        )
        .unwrap();
    let review = &reply["rip_up_review"];
    assert_eq!(reply["revision"], 1);
    assert_eq!(review["command"], command);
    assert_eq!(review["search_budget"]["retry_trials"], 3);
    assert_eq!(review["accounting"]["considered"], 3);
    for (trial, net) in review["trials"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&fixture["expected"]["blocked"].as_array().unwrap()[..3])
    {
        assert_eq!(trial["net"], *net);
        assert_eq!(trial["removed_objects"], json!(["track/borrowable"]));
        assert!(
            trial["outcome"]
                .as_str()
                .is_some_and(|reason| reason != "accepted")
        );
    }
    assert_eq!(review["unresolved"].as_array().unwrap().len(), 4);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_rip_up_zero_budget_never_starts_a_removal_trial() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("rip-up-zero-budget.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let command = format!("{} --rip-up-attempts 0", fixture["route"].as_str().unwrap());
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"route":command,"dry_run":true}),
        )
        .unwrap();
    assert_eq!(
        preview["rip_up"],
        json!({"budget":0,"considered":0,"accepted":0,"rejected":0,"exhausted":true})
    );
    assert_eq!(preview["rip_up_trials"], json!([]));
    assert_eq!(
        preview["copper"]["tracks"],
        json!({"added":[],"modified":[],"removed":[]})
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_rip_up_evidence_replays_the_budget_and_trial_order_offline() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("rip-up-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let command = format!("{} --rip-up-attempts 3", fixture["route"].as_str().unwrap());
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_rip_up","revision":1,"route_evidence":true,
        "route_rip_up":command}),
        )
        .unwrap();
    let copied = offline.join("portable-rip-up.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(recorded["rip_up_review"]["accounting"]["rejected"], 3);
    assert_eq!(
        recorded["rip_up_review"]["trials"][0]["removed_objects"],
        json!(["track/borrowable"])
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["rip_up_review"], recorded["rip_up_review"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_locked_waypoint_fixture_retains_clk_track_endpoints_and_locks() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("locked-waypoint-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    for track_id in expected["tracks"].as_array().unwrap() {
        let id = track_id.as_str().unwrap();
        let track = &board.tracks[id.strip_prefix("track/").unwrap()];
        assert!(board.locked_copper.contains(id));
        assert_eq!(track.net, expected["blocker_net"].as_str().unwrap());
        assert_eq!(json!(track.a), expected["from_um"]);
        assert_eq!(json!(track.b), expected["to_um"]);
        assert_eq!(track.width, expected["width_um"].as_i64().unwrap() as i32);
    }
    assert!(
        board
            .locked_copper
            .contains(expected["remote"].as_str().unwrap())
    );
    assert_eq!(board.pad("D1.1").unwrap().a, [2000, 4000]);
    assert_eq!(board.pad("D2.1").unwrap().a, [10000, 4000]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_locked_waypoint_rejection_reports_exact_clk_tracks_and_witness() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("locked-waypoint-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let bytes = std::fs::read(&path).unwrap();
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"route":fixture["route"],"dry_run":true}),
        )
        .unwrap();
    let expected = &fixture["expected"];
    let unresolved = preview["unresolved"].as_array().unwrap();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0]["net"], expected["net"]);
    let blockers = unresolved[0]["locked_waypoint_blockers"]
        .as_array()
        .unwrap();
    assert_eq!(blockers.len(), 2);
    for (blocker, id) in blockers.iter().zip(expected["tracks"].as_array().unwrap()) {
        assert_eq!(blocker["object"], *id);
        assert_eq!(blocker["net"], expected["blocker_net"]);
        assert_eq!(blocker["waypoint_um"], expected["waypoint_um"]);
        assert_eq!(
            blocker["segment_um"],
            json!([expected["from_um"], expected["to_um"]])
        );
        assert!(blocker["signed_copper_gap_nm"].as_i64().unwrap() < 0);
    }
    assert_eq!(
        preview["copper"]["tracks"],
        json!({"added":[],"modified":[],"removed":[]})
    );
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_locked_waypoint_inspection_connects_the_witness_to_its_layer_and_rule() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("locked-waypoint-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_waypoint","route_waypoint":fixture["route"]}),
        )
        .unwrap();
    assert_eq!(review["revision"], 1);
    assert_eq!(review["waypoint_review"]["command"], fixture["route"]);
    assert_eq!(
        review["waypoint_review"]["search_budget"]["nodes_per_search"],
        80
    );
    let target = &review["waypoint_review"]["unresolved"][0];
    assert_eq!(target["net"], fixture["expected"]["net"]);
    assert_eq!(
        target["connections"][0]["groups"],
        json!([["D1.1"], ["D2.1"]])
    );
    let blockers = target["locked_waypoint_blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 2);
    for (index, layer) in ["bottom", "top"].into_iter().enumerate() {
        assert_eq!(
            blockers[index]["object"],
            fixture["expected"]["tracks"][index]
        );
        assert_eq!(
            blockers[index]["waypoint_um"],
            fixture["expected"]["waypoint_um"]
        );
        assert_eq!(blockers[index]["layer"], layer);
        assert_eq!(blockers[index]["minimum_clearance_um"], 150);
    }
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_locked_clk_waypoint_witness_survives_unlocking_an_unrelated_track() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("locked-waypoint-unrelated.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let first_bytes = std::fs::read(&path).unwrap();
    let before = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_waypoint","route_waypoint":fixture["route"]}),
        )
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), first_bytes);
    let result = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"unlock_copper",
        "objects":[fixture["expected"]["remote"]]}]}),
        )
        .unwrap();
    assert_eq!(result["revision"], 2);
    let second_bytes = std::fs::read(&path).unwrap();
    let after = engine
        .call(
            "inspect",
            json!({"revision":2,"view":"route_waypoint","route_waypoint":fixture["route"]}),
        )
        .unwrap();
    let expected = &before["waypoint_review"]["unresolved"][0]["locked_waypoint_blockers"];
    assert_eq!(expected.as_array().unwrap().len(), 2);
    assert_eq!(
        after["waypoint_review"]["unresolved"][0]["locked_waypoint_blockers"],
        *expected
    );
    let project: etchline::project::Project = serde_json::from_slice(&second_bytes).unwrap();
    assert!(
        !project
            .board(2)
            .unwrap()
            .locked_copper
            .contains(fixture["expected"]["remote"].as_str().unwrap())
    );
    assert_eq!(std::fs::read(path).unwrap(), second_bytes);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_locked_waypoint_evidence_replays_the_source_copper_from_a_relocated_archive() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("locked-waypoint-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_waypoint","revision":1,"route_evidence":true,
        "route_waypoint":fixture["route"]}),
        )
        .unwrap();
    let copied = offline.join("portable-locked-waypoint.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let blocker = &recorded["waypoint_review"]["unresolved"][0]["locked_waypoint_blockers"][0];
    assert_eq!(blocker["object"], fixture["expected"]["tracks"][0]);
    assert_eq!(blocker["waypoint_um"], fixture["expected"]["waypoint_um"]);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["waypoint_review"], recorded["waypoint_review"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_completion_fixture_materializes_each_candidate_in_native_track_geometry() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_06.json")).unwrap();
    let workspace = cli_path_workspace();
    for candidate in fixture["request"]["candidates"].as_array().unwrap() {
        let id = candidate["id"].as_str().unwrap();
        let path = workspace.join(format!("{id}.etch"));
        let engine = Engine::new(&path, None);
        assert_eq!(
            engine
                .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
                .unwrap()["revision"],
            1
        );
        assert_eq!(
            engine
                .call("apply", json!({"revision":1,"edits":candidate["edits"]}))
                .unwrap()["revision"],
            2
        );
        let project: etchline::project::Project =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let board = project.board(2).unwrap();
        let mut total = 0;
        for edit in candidate["edits"].as_array().unwrap() {
            let track = &board.tracks[edit["id"].as_str().unwrap()];
            assert_eq!(track.net, "DATA");
            assert_eq!(track.width, 250);
            assert_eq!(
                json!(track.a),
                json!(
                    edit["from"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_i64().unwrap() * 1000)
                        .collect::<Vec<_>>()
                )
            );
            assert_eq!(
                json!(track.b),
                json!(
                    edit["to"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_i64().unwrap() * 1000)
                        .collect::<Vec<_>>()
                )
            );
            total += (track.a[0] - track.b[0]).abs() + (track.a[1] - track.b[1]).abs();
        }
        assert_eq!(total, if id == "straight" { 12000 } else { 14000 });
        assert!(board.vias.is_empty());
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_completion_preview_ranks_twelve_mm_before_fourteen_with_equal_via_count() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-completion-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_completion","route_completion":fixture["request"]}),
        )
        .unwrap();
    let result = &review["completion_review"];
    assert_eq!(result["winner"], "straight");
    let ranked = result["candidates"].as_array().unwrap();
    assert_eq!(ranked.len(), 2);
    for (index, row) in ranked.iter().enumerate() {
        assert_eq!(row["id"], fixture["expected"]["ordered_ids"][index]);
        assert_eq!(row["length_um"], fixture["expected"]["lengths_um"][index]);
        assert_eq!(row["cost_um"], row["length_um"]);
        assert_eq!(row["via_count"], fixture["expected"]["via_count"]);
    }
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_completion_review_traces_rank_and_lengths_to_named_track_geometry() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-completion-explanation.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = std::fs::read(&path).unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_completion","route_completion":fixture["request"]}),
        )
        .unwrap();
    let result = &review["completion_review"];
    assert_eq!(review["revision"], 1);
    assert_eq!(result["net"], "DATA");
    assert_eq!(
        result["ranking_rule"]["sort"],
        json!(["cost_um", "candidate_id"])
    );
    assert_eq!(result["ranking_rule"]["via_penalty_um"], 2500);
    let straight = &result["candidates"][0];
    assert_eq!(
        straight["track_geometry"],
        json!([{"id":"straight-1","layer":"top",
        "from_um":[4000,6000],"to_um":[16000,6000],"width_um":250}])
    );
    assert_eq!(straight["via_cost_um"], 0);
    assert_eq!(
        result["candidates"][1]["track_ids"],
        json!(["detour-1", "detour-2", "detour-3"])
    );
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_completion_equal_cost_candidates_use_stable_id_after_reversal() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-completion-tie.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let mut candidates = fixture["tie"].as_array().unwrap().clone();
    let inspect = |options: &[Value]| {
        engine
            .call(
                "inspect",
                json!({"revision":1,"view":"route_completion",
        "route_completion":{"net":"DATA","candidates":options}}),
            )
            .unwrap()
    };
    let before = inspect(&candidates);
    candidates.reverse();
    assert_eq!(inspect(&candidates), before);
    let review = &before["completion_review"];
    assert_eq!(review["winner"], "detour");
    assert_eq!(review["candidates"][0]["id"], "detour");
    assert_eq!(review["candidates"][1]["id"], "equal-detour");
    for row in review["candidates"].as_array().unwrap() {
        assert_eq!(row["cost_um"], 14000);
        assert_eq!(row["via_count"], 0);
    }
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_completion_evidence_replays_ranking_and_track_identity_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("completion-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_completion","revision":1,"route_evidence":true,
        "route_completion":fixture["request"]}),
        )
        .unwrap();
    let copied = offline.join("portable-completion.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["route_completion"], fixture["request"]);
    assert_eq!(recorded["completion_review"]["winner"], "straight");
    assert_eq!(
        recorded["completion_review"]["candidates"][0]["track_ids"],
        json!(["straight-1"])
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["completion_review"], recorded["completion_review"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_checkpoint_fixture_preserves_both_nets_and_the_blocked_endpoint_geometry() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-batch-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    assert_eq!(json!(board.pad("A2.1").unwrap().a), json!([13000, 3000]));
    assert_eq!(
        json!(board.pad("B2.1").unwrap().a),
        fixture["expected"]["before_pad_um"]
    );
    assert_eq!(
        board.nets.keys().map(String::as_str).collect::<Vec<_>>(),
        ["A_GOOD", "B_BLOCKED"]
    );
    assert!(board.keepouts.contains_key("endpoint-wall"));
    assert!(board.tracks.is_empty());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_checkpoint_identifies_both_the_failed_net_and_the_rolled_back_route() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-batch-roll-back.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let preview = engine
        .call(
            "apply",
            json!({"revision":1,"route":fixture["route"],"dry_run":true}),
        )
        .unwrap();
    let expected = &fixture["expected"];
    let rollback = &preview["route_checkpoint_rollback"];
    assert_eq!(rollback["failed_nets"], json!([expected["failed_net"]]));
    let discarded = rollback["rolled_back"].as_object().unwrap();
    assert_eq!(discarded.len(), 1);
    let ids = discarded[expected["rolled_back_net"].as_str().unwrap()]
        .as_array()
        .unwrap();
    assert!(!ids.is_empty());
    assert!(
        ids.iter()
            .all(|id| id.as_str().unwrap().starts_with("track/"))
    );
    assert_eq!(
        preview["copper"]["tracks"],
        json!({"added":[],"modified":[],"removed":[]})
    );
    assert_eq!(
        preview["copper"]["vias"],
        json!({"added":[],"modified":[],"removed":[]})
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_checkpoint_review_names_the_blocking_pad_and_rejected_candidate_tracks() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-checkpoint-explanation.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_checkpoint","route_checkpoint":fixture["route"]}),
        )
        .unwrap();
    assert_eq!(review["revision"], 1);
    let result = &review["checkpoint_review"];
    assert_eq!(result["command"], fixture["route"]);
    assert_eq!(result["status"], "rolled_back");
    assert_eq!(result["search_budget"]["nodes_per_search"], 120);
    assert_eq!(result["rollback"]["failed_nets"], json!(["B_BLOCKED"]));
    assert!(
        !result["rollback"]["rolled_back"]["A_GOOD"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let failure = &result["unresolved"][0]["connections"][0];
    assert_eq!(failure["groups"], json!([["B1.1"], ["B2.1"]]));
    assert!(
        failure["nearby_objects"]
            .as_array()
            .unwrap()
            .contains(&fixture["expected"]["blocker"])
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_corrected_endpoint_keeps_each_completed_checkpoint_track_on_its_own_net() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-batch-rejected.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let failure = engine
        .call(
            "apply",
            json!({"revision":1,"route":fixture["route"],"dry_run":true}),
        )
        .unwrap();
    assert_eq!(
        failure["route_checkpoint_rollback"]["failed_nets"],
        json!(["B_BLOCKED"])
    );
    let corrected_path = workspace.join("route-batch-corrected.etch");
    std::fs::write(&corrected_path, &saved).unwrap();
    let corrected = Engine::new(&corrected_path, None);
    let result = corrected
        .call(
            "apply",
            json!({"revision":1,"edits":fixture["corrected"],"route":fixture["route"]}),
        )
        .unwrap();
    assert_eq!(result["revision"], 2);
    assert!(result["route_checkpoint_rollback"].is_null());
    assert_eq!(result["unresolved"], json!([]));
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(corrected_path).unwrap()).unwrap();
    let board = project.board(2).unwrap();
    assert_eq!(
        json!(board.pad("B2.1").unwrap().a),
        fixture["expected"]["after_pad_um"]
    );
    let nets = board
        .tracks
        .values()
        .map(|track| track.net.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        nets,
        std::collections::BTreeSet::from(["A_GOOD", "B_BLOCKED"])
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_checkpoint_rollback_evidence_retains_both_net_identities_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("checkpoint-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_checkpoint","revision":1,"route_evidence":true,
        "route_checkpoint":fixture["route"]}),
        )
        .unwrap();
    let copied = offline.join("portable-checkpoint.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(
        recorded["checkpoint_review"]["rollback"]["failed_nets"],
        json!(["B_BLOCKED"])
    );
    assert!(
        !recorded["checkpoint_review"]["rollback"]["rolled_back"]["A_GOOD"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["checkpoint_review"], recorded["checkpoint_review"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn router_transcript_fixture_round_trips_endpoints_obstacle_and_replay_limits() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-transcript-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    assert_eq!(json!(board.nets["SIGNAL"]), expected["pads"]);
    assert_eq!(board.pad("S1.1").unwrap().a, [3000, 5000]);
    assert_eq!(board.pad("S2.1").unwrap().a, [11000, 5000]);
    let rect = board.keepouts[expected["obstacle"].as_str().unwrap()]
        .rectangle()
        .unwrap();
    assert_eq!(json!(rect.min), expected["min_um"]);
    assert_eq!(json!(rect.max), expected["max_um"]);
    assert_eq!(fixture["seed"], 19);
    assert_eq!(
        fixture["route"],
        "route SIGNAL --no-retry --search-nodes 800 --trace-bytes 65536"
    );
    assert!(board.tracks.is_empty());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_transcript_seed_replays_ordered_search_candidates_and_connectivity() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-transcript-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let route = format!(
        "{} --transcript-seed {}",
        fixture["route"].as_str().unwrap(),
        fixture["seed"]
    );
    let args = json!({"revision":1,"route":route,"dry_run":true});
    let first = engine.call("apply", args.clone()).unwrap();
    let replay = engine.call("apply", args).unwrap();
    let transcript = &first["route_transcript"];
    assert_eq!(transcript, replay.get("route_transcript").unwrap());
    assert_eq!(transcript["seed"], fixture["seed"]);
    let candidates = transcript["candidate_ids"].as_array().unwrap();
    assert!(candidates.len() > 2);
    assert!(
        candidates
            .iter()
            .all(|id| id.as_str().unwrap().starts_with("SIGNAL/initial/"))
    );
    assert_eq!(transcript["retained_candidates"], candidates.len());
    assert_eq!(transcript["omitted_candidates"], 0);
    assert_eq!(transcript["connectivity"]["connections"], 0);
    assert_eq!(first["unresolved"], json!([]));
    assert_eq!(first["copper"], replay["copper"]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_transcript_inspection_traces_candidate_order_to_native_inputs_and_route_rules() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-transcript-inspect.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let command = format!(
        "{} --transcript-seed {}",
        fixture["route"].as_str().unwrap(),
        fixture["seed"]
    );
    let report = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_transcript","route_transcript":command}),
        )
        .unwrap();
    let details = &report["transcript_review"];
    let fixture_inputs = &fixture["expected"];
    assert_eq!(report["revision"], 1);
    assert_eq!(details["net"], fixture_inputs["net"]);
    assert_eq!(
        details["terminals"],
        json!([{"id":"S1.1","anchor_um":[3000,5000]},{"id":"S2.1","anchor_um":[11000,5000]}])
    );
    assert_eq!(
        details["search_budget"]["nodes_per_search"],
        fixture_inputs["search_nodes"]
    );
    assert_eq!(details["search_budget"]["transcript_seed"], fixture["seed"]);
    assert_eq!(
        details["transcript"]["trace_limit_bytes"],
        fixture_inputs["trace_bytes"]
    );
    let obstacle = &details["keepouts"][fixture_inputs["obstacle"].as_str().unwrap()];
    let decoded: etchline::model::Keepout = serde_json::from_value(obstacle.clone()).unwrap();
    let obstacle = decoded.rectangle().unwrap();
    assert_eq!(json!(obstacle.min), fixture_inputs["min_um"]);
    assert_eq!(json!(obstacle.max), fixture_inputs["max_um"]);
    assert_eq!(details["clearance_um"], 150);
    assert_eq!(details["transcript"]["connectivity"]["connections"], 0);
    assert!(
        details["transcript"]["candidate_ids"]
            .as_array()
            .unwrap()
            .len()
            > 2
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_transcript_obstacle_change_reports_the_first_different_native_candidate() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("route-transcript-divergence.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let command = format!(
        "{} --transcript-seed {}",
        fixture["route"].as_str().unwrap(),
        fixture["seed"]
    );
    let original = std::fs::read(&path).unwrap();
    let base = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"route_transcript","route_transcript":command}),
        )
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let changed = workspace.join("route-transcript-changed.etch");
    std::fs::write(&changed, &original).unwrap();
    let changed_engine = Engine::new(&changed, None);
    assert_eq!(
        changed_engine
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["obstacle_variant"]]})
            )
            .unwrap()["revision"],
        2
    );
    let revised = std::fs::read(&changed).unwrap();
    let review = changed_engine
        .call(
            "inspect",
            json!({"revision":2,"view":"route_transcript","route_transcript":command,
        "against":1}),
        )
        .unwrap();
    let before = &base["transcript_review"];
    let after = &review["transcript_review"];
    assert_eq!(review["baseline_revision"], 1);
    assert_eq!(before["terminals"], after["terminals"]);
    assert_eq!(before["search_budget"], after["search_budget"]);
    assert_ne!(before["keepouts"], after["keepouts"]);
    assert_eq!(before["transcript"]["omitted_candidates"], 0);
    assert_eq!(after["transcript"]["omitted_candidates"], 0);
    let a = before["transcript"]["candidate_ids"].as_array().unwrap();
    let b = after["transcript"]["candidate_ids"].as_array().unwrap();
    let index = a
        .iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .expect("changed obstacle must change a candidate");
    assert_eq!(
        review["transcript_comparison"],
        json!({"status":"diverged",
        "first_changed_candidate":{"index":index,"before":a[index],"after":b[index]}})
    );
    assert_eq!(std::fs::read(changed).unwrap(), revised);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn router_transcript_evidence_replays_seed_and_obstacles_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/router/router_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("transcript-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let command = format!(
        "{} --transcript-seed {}",
        fixture["route"].as_str().unwrap(),
        fixture["seed"]
    );
    let review = engine
        .call(
            "inspect",
            json!({"view":"route_transcript","revision":1,"route_evidence":true,
        "route_transcript":command}),
        )
        .unwrap();
    let copied = offline.join("portable-transcript.zip");
    std::fs::copy(review["route_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["route_transcript"], command);
    assert_eq!(
        recorded["transcript_review"]["transcript"]["seed"],
        fixture["seed"]
    );
    assert_eq!(
        recorded["transcript_review"]["transcript"]["connectivity"]["connections"],
        0
    );
    assert!(
        recorded["transcript_review"]["keepouts"]
            .get("transcript-obstacle")
            .is_some()
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["transcript_review"], recorded["transcript_review"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_thermal_contact_fixture_round_trips_the_pad_and_authored_spoke_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-contact-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let pad = board.pad(expected["pad"].as_str().unwrap()).unwrap();
    assert_eq!(json!(pad.a), expected["center_um"]);
    assert_eq!(pad.a, pad.b);
    assert_eq!(json!(pad.diameter), expected["diameter_um"]);
    let pour = &board.pours[expected["pour"].as_str().unwrap()];
    assert_eq!(json!(pour.net), expected["net"]);
    assert_eq!(json!(pour.thermal_gap), expected["gap_um"]);
    assert_eq!(json!(pour.spoke_width), expected["spoke_width_um"]);
    assert_eq!(json!(pour.thermal_spokes), "pad_relative");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_contact_measurement_names_four_retained_spokes_at_the_clearance_edge() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-contact-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let expected = &fixture["expected"];
    let fill = &report["fills"][expected["pour"].as_str().unwrap()];
    assert_eq!(fill["connected_pads"], json!(["TP1.1"]));
    assert_eq!(fill["thermal_spokes"]["TP1.1"], 4);
    let spokes = fill["thermal_spoke_geometry"].as_array().unwrap();
    assert_eq!(json!(spokes.len()), expected["contact_count"]);
    for (index, spoke) in spokes.iter().enumerate() {
        assert_eq!(spoke["pad"], expected["pad"]);
        assert_eq!(spoke["layer"], "top");
        assert!(!spoke["contours_um"].as_array().unwrap().is_empty());
        let contact = &spoke["round_contact"];
        assert_eq!(contact["id"], format!("TP1.1/spoke/{}", index + 1));
        assert_eq!(contact["pad_diameter_um"], expected["diameter_um"]);
        assert_eq!(contact["pad_contact_um"], expected["contact_um"][index]);
        assert_eq!(contact["relief_edge_um"], expected["relief_edge_um"][index]);
        assert_eq!(contact["clearance_gap_um"], expected["gap_um"]);
        assert_eq!(contact["spoke_width_um"], expected["spoke_width_um"]);
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_review_indexes_actual_contact_ids_by_native_pour_pad_and_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-contact-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["revision"], 1);
    assert_eq!(report["pours_um"]["ground"]["net"], "GND");
    let contacts = report["thermal_contact_review"]["ground"]["TP1.1"]
        .as_array()
        .unwrap();
    let native = report["fills"]["ground"]["thermal_spoke_geometry"]
        .as_array()
        .unwrap();
    assert_eq!(contacts.len(), 4);
    for (contact, spoke) in contacts.iter().zip(native) {
        assert_eq!(contact, &spoke["round_contact"]);
        assert_eq!(contact["pad_center_um"], fixture["expected"]["center_um"]);
        assert_eq!(
            contact["clearance_gap_um"],
            report["pours_um"]["ground"]["thermal_gap"]
        );
        assert_eq!(
            contact["spoke_width_um"],
            report["pours_um"]["ground"]["spoke_width"]
        );
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_pad_rotation_keeps_named_contacts_and_rotates_the_witness_coordinates() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-contact-original.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = std::fs::read(&path).unwrap();
    let rotated = workspace.join("thermal-contact-rotated.etch");
    std::fs::write(&rotated, &before).unwrap();
    let variant = Engine::new(&rotated, None);
    assert_eq!(
        variant
            .call("apply", json!({"revision":1,"edits":fixture["rotated"]}))
            .unwrap()["revision"],
        2
    );
    let updated = std::fs::read(&rotated).unwrap();
    let contacts = |engine: &Engine, revision| {
        let result = engine
            .call("inspect", json!({"view":"pour","revision":revision}))
            .unwrap();
        let report: Value =
            serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
                .unwrap();
        report["thermal_contact_review"]["ground"]["TP1.1"]
            .as_array()
            .unwrap()
            .clone()
    };
    let first = contacts(&engine, 1);
    let second = contacts(&variant, 2);
    assert_eq!(first.len(), 4);
    assert_eq!(second.len(), 4);
    let [cx, cy]: [i32; 2] =
        serde_json::from_value(fixture["expected"]["center_um"].clone()).unwrap();
    for (a, b) in first.iter().zip(second) {
        assert_eq!(a["id"], b["id"]);
        for field in ["pad_contact_um", "relief_edge_um"] {
            let [x, y]: [i32; 2] = serde_json::from_value(a[field].clone()).unwrap();
            assert_eq!(b[field], json!([cx - (y - cy), cy + (x - cx)]));
        }
        assert_eq!(a["clearance_gap_um"], b["clearance_gap_um"]);
    }
    assert_eq!(std::fs::read(rotated).unwrap(), updated);
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_evidence_replays_the_four_named_contact_witnesses_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("thermal-archive-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-pour.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let contacts = recorded["thermal_contact_review"]["ground"]["TP1.1"]
        .as_array()
        .unwrap();
    assert_eq!(contacts.len(), 4);
    assert_eq!(
        contacts[0]["pad_contact_um"],
        fixture["expected"]["contact_um"][0]
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let review: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        review["thermal_contact_review"],
        recorded["thermal_contact_review"]
    );
    assert_eq!(review["pours_um"], recorded["pours_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_named_island_fixture_round_trips_the_exact_small_island_and_threshold() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("named-island-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let expected = &fixture["expected"];
    let pour_id = expected["pour"].as_str().unwrap();
    assert_eq!(report["pours_um"][pour_id]["net"], expected["net"]);
    let islands = report["fills"][pour_id]["removed_islands"]
        .as_array()
        .unwrap();
    assert_eq!(islands.len(), 1);
    assert_eq!(islands[0]["bounds_um"], expected["bounds_um"]);
    assert_eq!(islands[0]["area_um2"], expected["area_um2"]);
    assert_eq!(
        fixture["retention"]["minimum_area_um2"],
        expected["minimum_area_um2"]
    );
    assert!(
        expected["area_um2"].as_f64().unwrap()
            < (expected["minimum_area_um2"].as_u64().unwrap() as f64)
    );
    assert_eq!(
        fixture["retention"]["exceptions"][0]["id"],
        expected["exception_id"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_small_island_is_retained_only_when_its_named_exception_matches_geometry() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("named-island-acceptance.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let mut pour = fixture["initial"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    pour["island_retention"] = fixture["retention"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[pour]}))
            .unwrap()["revision"],
        2
    );
    let inspect = |revision| {
        let result = engine
            .call("inspect", json!({"view":"pour","revision":revision}))
            .unwrap();
        serde_json::from_slice::<Value>(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap()
    };
    let retained = inspect(2);
    assert_eq!(
        retained["pours_um"]["ground"]["island_retention"]["exceptions"]["sensor-shield"],
        json!([10400, 2500])
    );
    assert_eq!(
        retained["fills"]["ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(retained["fills"]["ground"]["removed_islands"], json!([]));
    assert_eq!(
        retained["fills"]["ground"]["connected_pads"],
        json!(["G1.1"])
    );
    pour["island_retention"]["exceptions"][0]["at"] = json!([5, 2.5]);
    assert_eq!(
        engine
            .call("apply", json!({"revision":2,"edits":[pour]}))
            .unwrap()["revision"],
        3
    );
    let removed = inspect(3);
    assert_eq!(
        removed["fills"]["ground"]["regions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        removed["fills"]["ground"]["removed_islands"][0]["area_um2"],
        fixture["expected"]["area_um2"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_island_inspection_explains_its_measured_area_and_named_exception_match() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("named-island-explanation.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["island_retention"] = fixture["retention"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["pours_um"]["ground"]["net"], "GND");
    let decisions = report["fills"]["ground"]["island_retention_decisions"]
        .as_array()
        .unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(
        decisions[0],
        json!({"bounds_um":fixture["expected"]["bounds_um"],
        "area_um2":800000.0,"minimum_area_um2":1000000,"retained":true,
        "reason":"named_exception","exception":["sensor-shield",[10400,2500]]})
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_named_exception_retains_one_island_and_removes_the_equal_area_neighbor() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("named-island-original.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["island_retention"] = fixture["retention"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let candidate = workspace.join("named-island-with-neighbor.etch");
    std::fs::write(&candidate, &saved).unwrap();
    let variant = Engine::new(&candidate, None);
    let mut pour = edits.last().unwrap().clone();
    pour["max"] = json!([12, 3]);
    assert_eq!(
        variant
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["second_island"],pour]})
            )
            .unwrap()["revision"],
        2
    );
    let updated = std::fs::read(&candidate).unwrap();
    let result = variant
        .call("inspect", json!({"view":"pour","revision":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let fill = &report["fills"]["ground"];
    let decisions = fill["island_retention_decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 2);
    for decision in decisions {
        assert_eq!(decision["area_um2"], 800000.0);
    }
    assert_eq!(decisions[0]["bounds_um"], fixture["expected"]["bounds_um"]);
    assert_eq!(decisions[0]["retained"], true);
    assert_eq!(decisions[0]["reason"], "named_exception");
    assert_eq!(
        decisions[1]["bounds_um"],
        json!({"min":[11200,2000],"max":[12000,3000]})
    );
    assert_eq!(decisions[1]["retained"], false);
    assert_eq!(decisions[1]["reason"], "below_minimum_area");
    assert!(decisions[1].get("exception").is_none());
    assert_eq!(fill["removed_islands"].as_array().unwrap().len(), 1);
    assert_eq!(fill["regions"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read(candidate).unwrap(), updated);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_named_island_archive_replays_its_area_and_exception_from_a_relocated_snapshot() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("named-island-source.etch"), None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["island_retention"] = fixture["retention"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-island-retention.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(recorded["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let report = &recorded["fills"]["ground"]["island_retention_decisions"];
    assert_eq!(report[0]["area_um2"], fixture["expected"]["area_um2"]);
    assert_eq!(
        report[0]["exception"][0],
        fixture["expected"]["exception_id"]
    );
    assert_eq!(report[0]["retained"], true);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replayed["pours_um"], recorded["pours_um"]);
    assert_eq!(
        replayed["fills"]["ground"]["island_retention_decisions"],
        *report
    );
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_neck_fixture_preserves_the_connected_region_and_two_parallel_neck_boundaries() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-neck-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let expected = &fixture["expected"];
    assert_eq!(report["pours_um"]["ground"]["net"], expected["net"]);
    assert_eq!(report["fills"]["ground"]["connected_pads"], json!(["G1.1"]));
    let regions = report["fills"]["ground"]["regions"].as_array().unwrap();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0]["id"], expected["link_id"]);
    let contour = regions[0]["contours_um"][0].as_array().unwrap();
    for point in [[7000, 5000], [11000, 5000], [11000, 5600], [7000, 5600]] {
        assert!(
            contour.contains(&json!(point)),
            "missing neck point {point:?}"
        );
    }
    assert_eq!(expected["minimum_width_um"], 5600 - 5000);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_neck_width_reports_the_exact_600_um_cross_cut_on_connected_copper() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-neck-width.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"neck_width_pour":"ground"}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let expected = &fixture["expected"];
    assert_eq!(
        report["neck_width"]["minimum_width_um"],
        expected["minimum_width_um"]
    );
    assert_eq!(report["neck_width"]["witness_um"], expected["witness_um"]);
    assert_eq!(report["neck_width"]["region"], expected["link_id"]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_neck_width_inspection_connects_the_witness_to_the_native_connected_region() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-neck-inspection.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = std::fs::read(&path).unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"neck_width_pour":"ground"}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["revision"], 1);
    let width = &report["neck_width"];
    assert_eq!(width["method"], "parallel_boundary_cross_cut");
    assert_eq!(width["axis"], "y");
    assert_eq!(width["pour"], "ground");
    assert_eq!(report["pours_um"]["ground"]["net"], "GND");
    let region = &report["fills"]["ground"]["regions"][0];
    assert_eq!(width["region"], region["id"]);
    assert!(
        region["contact_ids"]
            .as_array()
            .unwrap()
            .contains(&json!("G1.1"))
    );
    assert_eq!(width["witness_um"], fixture["expected"]["witness_um"]);
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_neck_width_selects_the_added_550_um_bridge_and_preserves_saved_bytes() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-neck-original.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let original = std::fs::read(&path).unwrap();
    let variant_path = workspace.join("pour-two-necks.etch");
    std::fs::write(&variant_path, &original).unwrap();
    let variant = Engine::new(&variant_path, None);
    assert_eq!(
        variant
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["second_neck"]]})
            )
            .unwrap()["revision"],
        2
    );
    let revised = std::fs::read(&variant_path).unwrap();
    let width = |engine: &Engine, revision| {
        let result = engine
            .call(
                "inspect",
                json!({"view":"pour","revision":revision,"neck_width_pour":"ground"}),
            )
            .unwrap();
        let report: Value =
            serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
                .unwrap();
        report["neck_width"].clone()
    };
    let before = width(&engine, 1);
    let after = width(&variant, 2);
    assert_eq!(before["minimum_width_um"], 600);
    assert_eq!(
        after["minimum_width_um"],
        fixture["expected"]["variant_width_um"]
    );
    assert_eq!(
        after["witness_um"],
        fixture["expected"]["variant_witness_um"]
    );
    assert_eq!(before["region"], after["region"]);
    assert_eq!(std::fs::read(variant_path).unwrap(), revised);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_neck_width_evidence_replays_the_native_witness_after_archive_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("pour-neck-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"pour_evidence":true,"neck_width_pour":"ground"}),
        )
        .unwrap();
    let copy = offline.join("portable-neck-width.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(report["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["neck_width_pour"], "ground");
    assert_eq!(
        report["neck_width"]["witness_um"],
        fixture["expected"]["witness_um"]
    );
    assert_eq!(report["neck_width"]["minimum_width_um"], 600);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replayed["neck_width"], report["neck_width"]);
    assert_eq!(replayed["pours_um"], report["pours_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_shared_void_fixture_round_trips_the_keepout_and_both_native_plane_ids() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("shared-void-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let void = board.keepouts[expected["keepout"].as_str().unwrap()]
        .rectangle()
        .unwrap();
    assert_eq!(json!(void.min), expected["authored_min_um"]);
    assert_eq!(json!(void.max), expected["authored_max_um"]);
    assert_eq!(
        json!([void.max[0] - void.min[0], void.max[1] - void.min[1]]),
        expected["dimensions_um"]
    );
    for id in expected["pours"].as_array().unwrap() {
        let pour = &board.pours[id.as_str().unwrap()];
        assert_eq!(pour.net, "GND");
        assert!(
            pour.bounds
                .min
                .iter()
                .zip(void.min)
                .all(|(bound, coordinate)| *bound < coordinate)
        );
        assert!(
            pour.bounds
                .max
                .iter()
                .zip(void.max)
                .all(|(bound, coordinate)| *bound > coordinate)
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_shared_void_tracks_the_same_native_keepout_in_both_subtraction_reports() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("shared-void-measurement.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    for name in ["P1", "P2"] {
        let fill = &report["fills"][name];
        let rows = fill["keepout_subtractions"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0],
            json!({"source_id":"shared-void","clearance_um":150,
            "clipped_area_um2":5290000.0,"clipped_bounds_um":[{"min":[8850,4850],"max":[11150,7150]}]})
        );
        assert_eq!(fill["discarded_area_um2"]["other_clipping"], 5290000.0);
    }
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_shared_void_inspection_connects_both_pour_ids_to_the_authored_rectangle() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("shared-void-inspection.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let ownership = &report["void_ownership"][fixture["expected"]["keepout"].as_str().unwrap()];
    assert_eq!(report["revision"], 1);
    assert_eq!(
        ownership["rectangle_size_um"],
        fixture["expected"]["dimensions_um"]
    );
    assert_eq!(
        ownership["basis"],
        "expanded_keepout_intersection_with_pour_domain"
    );
    let source: etchline::model::Keepout =
        serde_json::from_value(ownership["source"].clone()).unwrap();
    assert_eq!(
        json!(source.rectangle().unwrap().min),
        fixture["expected"]["authored_min_um"]
    );
    assert_eq!(
        json!(source.rectangle().unwrap().max),
        fixture["expected"]["authored_max_um"]
    );
    for (id, name) in [("P1", "top"), ("P2", "bottom")] {
        assert_eq!(report["pours_um"][id]["layer"], name);
        assert_eq!(
            ownership["pours"][id],
            report["fills"][id]["keepout_subtractions"][0]
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_shared_void_outside_p2_only_keeps_native_source_attribution_for_p1() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("shared-void-original.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let original = std::fs::read(&path).unwrap();
    let variant_path = workspace.join("shared-void-moved.etch");
    std::fs::write(&variant_path, &original).unwrap();
    let variant = Engine::new(&variant_path, None);
    assert_eq!(
        variant
            .call("apply", json!({"revision":1,"edits":[fixture["moved"]]}))
            .unwrap()["revision"],
        2
    );
    let revised = std::fs::read(&variant_path).unwrap();
    let inspected = variant
        .call("inspect", json!({"view":"pour","revision":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(inspected["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let ownership = &report["void_ownership"]["shared-void"];
    assert_eq!(
        ownership["pours"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["P1"]
    );
    assert_eq!(ownership["pours"]["P1"]["clipped_area_um2"], 5290000.0);
    assert!(report["fills"]["P2"].get("keepout_subtractions").is_none());
    assert_eq!(
        report["fills"]["P2"]["discarded_area_um2"]["other_clipping"],
        0.0
    );
    assert_eq!(std::fs::read(variant_path).unwrap(), revised);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_shared_void_evidence_replays_both_subtractions_after_archive_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("shared-void-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-shared-void.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(report["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let captured = &report["void_ownership"]["shared-void"];
    assert_eq!(
        captured["rectangle_size_um"],
        fixture["expected"]["dimensions_um"]
    );
    for id in ["P1", "P2"] {
        assert_eq!(captured["pours"][id]["clipped_area_um2"], 5290000.0);
    }
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replayed["void_ownership"], report["void_ownership"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_thermal_fallback_fixture_round_trips_the_pad_and_the_nearby_pour_edge() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-fallback-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let expected = &fixture["expected"];
    let board = project.board(1).unwrap();
    let pad = board.pad(expected["pad"].as_str().unwrap()).unwrap();
    assert_eq!(json!(pad.a), expected["pad_um"]);
    let pour = &board.pours[expected["pour"].as_str().unwrap()];
    assert_eq!(json!(pour.bounds.min[0]), expected["pour_edge_x_um"]);
    assert_eq!(pour.thermal_gap, Some(300));
    assert_eq!(pour.spoke_width, Some(250));
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        report["fills"]["ground"]["thermal_spokes"]["TP1.1"],
        expected["viable"]
    );
    assert_eq!(
        fixture["policy"]["minimum_spokes"],
        expected["minimum_spokes"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_edge_thermal_uses_solid_fallback_only_after_an_explicit_pad_disposition() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-fallback-native.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let first = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let before: Value =
        serde_json::from_slice(&std::fs::read(first["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        before["fills"]["ground"]
            .get("thermal_fallback_decisions")
            .is_none()
    );
    assert_eq!(before["fills"]["ground"]["thermal_spokes"]["TP1.1"], 3);
    let mut pour = edits.pop().unwrap();
    pour["thermal_fallback"] = fixture["policy"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[pour]}))
            .unwrap()["revision"],
        2
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let fill = &report["fills"]["ground"];
    assert_eq!(fill["connected_pads"], json!(["G1.1", "TP1.1"]));
    assert_eq!(fill["thermal_spokes"]["TP1.1"], 0);
    let decision = &fill["thermal_fallback_decisions"][0];
    assert_eq!(decision["outcome"], "solid_fallback");
    assert_eq!(decision["pad"], fixture["expected"]["pad"]);
    assert_eq!(decision["viable_spokes"], 3);
    assert_eq!(decision["minimum_spokes"], 4);
    let failed = decision["failed_targets"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["blockers"], json!(["pour_boundary"]));
    assert!(
        failed[0]["candidate_um"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pt| pt[0] == fixture["expected"]["candidate_exit_x_um"])
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_fallback_inspection_names_the_authored_decision_and_failed_spoke_target() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-fallback-inspection.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["thermal_fallback"] = fixture["policy"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let review = &report["thermal_fallback_review"]["ground"];
    assert_eq!(report["revision"], 1);
    assert_eq!(review["policy"], fixture["policy"]);
    let row = &review["decisions"][0];
    assert_eq!(row["pad"], "TP1.1");
    assert_eq!(row["outcome"], "solid_fallback");
    assert_eq!(row["failed_targets"][0]["pad"], row["pad"]);
    assert_eq!(
        row["failed_targets"][0]["blockers"],
        json!(["pour_boundary"])
    );
    assert_eq!(
        row["failed_targets"][0],
        report["fills"]["ground"]["clipped_thermal_spokes"][0]
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_declined_solid_fallback_keeps_the_pad_unresolved_and_preserves_saved_bytes() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("thermal-fallback-original.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["thermal_fallback"] = fixture["policy"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let original = std::fs::read(&path).unwrap();
    let declined = workspace.join("thermal-fallback-declined.etch");
    std::fs::write(&declined, &original).unwrap();
    let variant = Engine::new(&declined, None);
    let mut pour = edits.pop().unwrap();
    pour["thermal_fallback"]["pad_decisions"]["TP1.1"] = json!("leave_unresolved");
    assert_eq!(
        variant
            .call("apply", json!({"revision":1,"edits":[pour]}))
            .unwrap()["revision"],
        2
    );
    let updated = std::fs::read(&declined).unwrap();
    let result = variant
        .call("inspect", json!({"view":"pour","revision":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let decision = &report["thermal_fallback_review"]["ground"]["decisions"][0];
    assert_eq!(decision["pad"], "TP1.1");
    assert_eq!(decision["outcome"], "unresolved");
    assert_eq!(
        decision["failed_targets"][0]["blockers"],
        json!(["pour_boundary"])
    );
    assert_eq!(report["fills"]["ground"]["connected_pads"], json!(["G1.1"]));
    assert_eq!(std::fs::read(declined).unwrap(), updated);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_thermal_fallback_archive_replays_the_native_policy_outcome_and_failed_target() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("thermal-fallback-source.etch"), None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.last_mut().unwrap()["thermal_fallback"] = fixture["policy"].clone();
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-thermal-fallback.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(report["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let review = &report["thermal_fallback_review"];
    assert_eq!(review["ground"]["policy"], fixture["policy"]);
    let decision = &review["ground"]["decisions"][0];
    assert_eq!(decision["pad"], "TP1.1");
    assert_eq!(decision["outcome"], "solid_fallback");
    assert_eq!(
        decision["failed_targets"][0]["blockers"],
        json!(["pour_boundary"])
    );
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replayed["thermal_fallback_review"], *review);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_cutout_delta_fixture_round_trips_the_native_cutout_and_both_ground_regions() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-connectivity-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let profile = board.profile.as_ref().unwrap();
    let cut = &profile.cutouts[0];
    assert_eq!(cut.iter().map(|p| p[0]).min(), Some(6000));
    assert_eq!(cut.iter().map(|p| p[0]).max(), Some(6200));
    assert_eq!(cut.iter().map(|p| p[1]).min(), Some(3850));
    assert_eq!(cut.iter().map(|p| p[1]).max(), Some(4600));
    assert_eq!(etchline::model::EDGE, 250.0);
    assert_eq!(board.pours["ground"].net, "GND");
    let reply = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    let regions = report["fills"]["ground"]["regions"].as_array().unwrap();
    assert_eq!(
        json!(regions.iter().map(|row| &row["id"]).collect::<Vec<_>>()),
        fixture["expected"]["before_regions"]
    );
    assert_eq!(
        json!(
            regions
                .iter()
                .map(|row| &row["contact_ids"])
                .collect::<Vec<_>>()
        ),
        fixture["expected"]["before_contacts"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_cutout_move_reconnects_two_native_ground_regions_into_one() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-connectivity-delta.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["moved"]]}))
            .unwrap()["revision"],
        2
    );
    let edited = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":2,"against":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let summary = &report["pour_connectivity_delta"];
    assert_eq!(summary["baseline_revision"], 1);
    assert_eq!(report["revision"], 2);
    let delta = &summary["pours"]["ground"];
    assert_eq!(delta["before_count"], 2);
    assert_eq!(delta["after_count"], 1);
    let expected = &fixture["expected"];
    for name in ["before", "after"] {
        let rows = delta[name].as_array().unwrap();
        assert_eq!(
            json!(rows.iter().map(|row| &row["id"]).collect::<Vec<_>>()),
            expected[format!("{name}_regions")]
        );
        assert_eq!(
            json!(
                rows.iter()
                    .map(|row| &row["contact_ids"])
                    .collect::<Vec<_>>()
            ),
            expected[format!("{name}_contacts")]
        );
    }
    assert_eq!(std::fs::read(path).unwrap(), edited);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_connectivity_inspection_names_cutout_bounds_edge_clearance_and_ground_contacts() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-cutout-inspection.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["moved"]]}))
            .unwrap()["revision"],
        2
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call("inspect", json!({"view":"pour","revision":2,"against":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let delta = &report["pour_connectivity_delta"];
    let change = &delta["cutout_changes"][0];
    assert_eq!(change["id"], "profile/cutout/1");
    assert_eq!(
        change["before_bounds_um"]["min"],
        fixture["expected"]["before_cutout_min_um"]
    );
    assert_eq!(
        change["after_bounds_um"]["min"],
        fixture["expected"]["after_cutout_min_um"]
    );
    assert_eq!(change["before_edge_clearance_um"], 250.0);
    assert_eq!(change["after_edge_clearance_um"], 250.0);
    assert_eq!(
        delta["pours"]["ground"]["before"][1]["contact_ids"],
        json!(["G2.1"])
    );
    assert_eq!(
        delta["pours"]["ground"]["after"][0]["contact_ids"],
        json!(["G1.1", "G2.1"])
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_cutout_move_undo_restores_both_original_region_ids_and_contact_groups() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-cutout-undo.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let original = std::fs::read(&path).unwrap();
    let variant_path = workspace.join("pour-cutout-undo-variant.etch");
    std::fs::write(&variant_path, &original).unwrap();
    let variant = Engine::new(&variant_path, None);
    assert_eq!(
        variant
            .call("apply", json!({"revision":1,"edits":[fixture["moved"]]}))
            .unwrap()["revision"],
        2
    );
    etchline::project::with_project(&variant_path, true, |project| project.undo(2)).unwrap();
    let restored = std::fs::read(&variant_path).unwrap();
    let result = variant
        .call("inspect", json!({"view":"pour","revision":3,"against":2}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let delta = &report["pour_connectivity_delta"]["pours"]["ground"];
    assert_eq!(delta["before_count"], 1);
    assert_eq!(delta["after_count"], 2);
    let restored_regions = delta["after"].as_array().unwrap();
    assert_eq!(
        json!(
            restored_regions
                .iter()
                .map(|row| &row["id"])
                .collect::<Vec<_>>()
        ),
        fixture["expected"]["before_regions"]
    );
    assert_eq!(
        json!(
            restored_regions
                .iter()
                .map(|row| &row["contact_ids"])
                .collect::<Vec<_>>()
        ),
        fixture["expected"]["before_contacts"]
    );
    assert_eq!(std::fs::read(variant_path).unwrap(), restored);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_cutout_connectivity_evidence_replays_both_native_revisions_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("cutout-delta-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["moved"]]}))
            .unwrap()["revision"],
        2
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":2,"against":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-cutout-delta.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 2);
    assert_eq!(manifest["baseline_source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["against"], manifest["replay_baseline"]);
    let evidence = &report["pour_connectivity_delta"];
    assert_eq!(report["revision"], 2);
    assert_eq!(evidence["baseline_revision"], 1);
    assert_eq!(evidence["pours"]["ground"]["before_count"], 2);
    assert_eq!(evidence["pours"]["ground"]["after_count"], 1);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let rebuilt = &replayed["pour_connectivity_delta"];
    assert_eq!(rebuilt["baseline_revision"], manifest["replay_baseline"]);
    assert_eq!(replayed["revision"], manifest["replay_revision"]);
    assert_eq!(rebuilt["pours"], evidence["pours"]);
    assert_eq!(rebuilt["cutout_changes"], evidence["cutout_changes"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_incremental_refill_fixture_round_trips_the_named_overlap_and_isolated_control() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("incremental-pour-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let a = &board.pours["P1"];
    let b = &board.pours["P2"];
    let c = &board.pours["P3"];
    assert_eq!(
        [a.net.as_str(), b.net.as_str(), c.net.as_str()],
        ["GND", "VCC", "AUX"]
    );
    assert_eq!(a.priority, 1);
    assert_eq!(b.priority, 0);
    assert_eq!(
        json!(a.bounds.max[0] - b.bounds.min[0]),
        fixture["expected"]["overlap_um"]
    );
    assert!(c.bounds.min[0] > b.bounds.max[0]);
    let result = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert!(
        report["fills"]["P2"]["discarded_area_um2"]["other_clipping"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert_eq!(
        report["fills"]["P3"]["discarded_area_um2"]["other_clipping"],
        0.0
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_incremental_refill_rebuilds_p1_and_p2_and_reuses_p3_equal_to_full_replay() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("incremental-pour-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["expand_p1"]]})
            )
            .unwrap()["revision"],
        2
    );
    let saved = std::fs::read(&path).unwrap();
    let read = |request| {
        let reply = engine.call("inspect", request).unwrap();
        serde_json::from_slice::<Value>(&std::fs::read(reply["report"].as_str().unwrap()).unwrap())
            .unwrap()
    };
    let cached = read(json!({"view":"pour","revision":2,"against":1}));
    let fresh = read(json!({"view":"pour","revision":2}));
    let earlier = read(json!({"view":"pour","revision":1}));
    assert_eq!(cached["fills"], fresh["fills"]);
    assert_ne!(cached["fills"]["P1"], earlier["fills"]["P1"]);
    assert_ne!(cached["fills"]["P2"], earlier["fills"]["P2"]);
    assert_eq!(cached["fills"]["P3"], earlier["fills"]["P3"]);
    let decisions = &cached["incremental_refill"];
    assert_eq!(decisions["P1"]["reused"], false);
    assert_eq!(decisions["P2"]["reused"], false);
    assert_eq!(decisions["P3"]["reused"], true);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_incremental_refill_inspection_maps_each_decision_to_its_native_dependency() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("incremental-pour-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["expand_p1"]]})
            )
            .unwrap()["revision"],
        2
    );
    let result = engine
        .call("inspect", json!({"view":"pour","revision":2,"against":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let decisions = &report["incremental_refill"];
    assert_eq!(
        decisions["P1"],
        json!({"reused":false,"reason":"configuration_changed","source":"P1"})
    );
    assert_eq!(
        decisions["P2"],
        json!({"reused":false,"reason":"higher_priority_copper_changed","source":"P1"})
    );
    assert_eq!(
        decisions["P3"],
        json!({"reused":true,"reason":"local_fill_inputs_unchanged"})
    );
    let sources = &report["incremental_refill_sources"];
    assert_eq!(
        sources["P1"]["bounds_um"]["max"][0],
        fixture["expected"]["expanded_x_um"]
    );
    assert_eq!(sources["P1"]["priority"], 1);
    assert_eq!(sources["P2"]["net"], "VCC");
    for (id, source) in sources.as_object().unwrap() {
        assert_eq!(
            source["region_count"],
            report["fills"][id]["regions"].as_array().unwrap().len()
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_incremental_refill_keeps_p1_reusable_when_the_new_keepout_only_touches_p3() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("incremental-pour-keepout.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["expand_p1"]]})
            )
            .unwrap()["revision"],
        2
    );
    let before = std::fs::read(&path).unwrap();
    let variant_path = workspace.join("incremental-pour-p3-obstacle.etch");
    std::fs::write(&variant_path, &before).unwrap();
    let variant = Engine::new(&variant_path, None);
    assert_eq!(
        variant
            .call(
                "apply",
                json!({"revision":2,"edits":[fixture["p3_obstacle"]]})
            )
            .unwrap()["revision"],
        3
    );
    let saved = std::fs::read(&variant_path).unwrap();
    let report = |engine: &Engine, request| {
        let result = engine.call("inspect", request).unwrap();
        serde_json::from_slice::<Value>(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap()
    };
    let baseline = report(&engine, json!({"view":"pour","revision":2}));
    let cached = report(&variant, json!({"view":"pour","revision":3,"against":2}));
    let fresh = report(&variant, json!({"view":"pour","revision":3}));
    assert_eq!(cached["fills"], fresh["fills"]);
    assert_eq!(cached["fills"]["P1"], baseline["fills"]["P1"]);
    assert_ne!(cached["fills"]["P3"], baseline["fills"]["P3"]);
    let decisions = &cached["incremental_refill"];
    assert_eq!(decisions["P1"]["reused"], true);
    assert_eq!(decisions["P2"]["reused"], true);
    assert_eq!(
        decisions["P3"],
        json!({"reused":false,"reason":"local_keepout_changed","source":"keepout/aux-cut"})
    );
    assert_eq!(std::fs::read(variant_path).unwrap(), saved);
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_incremental_refill_evidence_replays_actual_cached_fills_and_dependencies_offline() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_07.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("incremental-pour-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["expand_p1"]]})
            )
            .unwrap()["revision"],
        2
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":2,"against":1,"pour_evidence":true}),
        )
        .unwrap();
    let copy = offline.join("portable-incremental-pour.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["baseline_source"]["revision"], 1);
    assert_eq!(manifest["source"]["revision"], 2);
    assert_eq!(request["against"], manifest["replay_baseline"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(report["incremental_refill"]["P2"]["source"], "P1");
    assert_eq!(report["incremental_refill"]["P3"]["reused"], true);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let reproduced: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    for field in ["incremental_refill", "incremental_refill_sources", "fills"] {
        assert_eq!(reproduced[field], report[field]);
    }
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn pour_gerber_parity_fixture_round_trips_the_exact_one_millimeter_native_region() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-gerber-parity-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let pour = &board.pours[expected["pour"].as_str().unwrap()];
    assert_eq!(json!(pour.bounds), expected["bounds_um"]);
    assert_eq!(
        json!(etchline::fab::Frame::new(board.outline).origin),
        expected["frame_origin_um"]
    );
    let reply = engine
        .call("inspect", json!({"view":"pour","revision":1}))
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    let region = &report["fills"]["parity-plane"]["regions"][0];
    assert_eq!(region["id"], expected["region"]);
    assert_eq!(region["contact_ids"], json!(["G1.1"]));
    let contour = region["contours_um"][0].as_array().unwrap();
    let xs = contour
        .iter()
        .map(|point| point[0].as_i64().unwrap())
        .collect::<Vec<_>>();
    let ys = contour
        .iter()
        .map(|point| point[1].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        json!([
            xs.iter().max().unwrap() - xs.iter().min().unwrap(),
            ys.iter().max().unwrap() - ys.iter().min().unwrap()
        ]),
        expected["extent_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_gerber_reader_reconstructs_the_native_one_millimeter_fill_extent() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-gerber-reader.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let reply = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"gerber_replay":{"pour":"parity-plane"}}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    let parity = &report["filled_copper_parity"];
    let expected = &fixture["expected"];
    assert_eq!(parity["matches"], true);
    assert_eq!(parity["native_bounds_um"], expected["bounds_um"]);
    assert_eq!(parity["reader_bounds_um"], expected["bounds_um"]);
    assert_eq!(parity["native_extent_um"], expected["extent_um"]);
    assert_eq!(parity["reader_extent_um"], expected["extent_um"]);
    assert!(parity["gerber"].as_str().unwrap().contains("G36*"));
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_gerber_parity_inspection_names_the_region_and_shared_metric_frame() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-gerber-reader-report.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let reply = engine
        .call(
            "inspect",
            json!({"view":"pour","revision":1,"gerber_replay":{"pour":"parity-plane"}}),
        )
        .unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap()).unwrap();
    let parity = &report["filled_copper_parity"];
    assert_eq!(report["revision"], 1);
    assert_eq!(parity["pour"], fixture["expected"]["pour"]);
    assert_eq!(
        parity["frame_origin_um"],
        fixture["expected"]["frame_origin_um"]
    );
    assert_eq!(parity["net"], "GND");
    assert_eq!(parity["region_ids"], json!([fixture["expected"]["region"]]));
    assert_eq!(
        parity["reader"],
        json!({"coordinate_format":"4.6 absolute","units":"mm",
        "region_interpolation":"linear","coordinate_grid_um":1,"native_regions":1,"reconstructed_regions":1})
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_gerber_shift_reports_the_first_different_coordinate_without_changing_the_project() {
    use serde_json::{Value, json};
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("pour-gerber-reader-shift.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let read = |request| {
        let reply = engine.call("inspect", request).unwrap();
        let report: Value =
            serde_json::from_slice(&std::fs::read(reply["report"].as_str().unwrap()).unwrap())
                .unwrap();
        report["filled_copper_parity"].clone()
    };
    let baseline =
        read(json!({"view":"pour","revision":1,"gerber_replay":{"pour":"parity-plane"}}));
    assert_eq!(baseline["matches"], true);
    let offset = fixture["expected"]["shift_um"][0].as_i64().unwrap() * 1000;
    let original = baseline["gerber"].as_str().unwrap();
    let shifted = original
        .lines()
        .map(|line| {
            if let Some((x, remainder)) = line
                .strip_prefix('X')
                .and_then(|coords| coords.split_once('Y'))
            {
                format!("X{}Y{remainder}", x.parse::<i64>().unwrap() + offset)
            } else {
                line.into()
            }
        })
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    let variant = read(
        json!({"view":"pour","revision":1,"gerber_replay":{"pour":"parity-plane","gerber":shifted}}),
    );
    assert_eq!(variant["matches"], false);
    assert_eq!(variant["reader_extent_um"], baseline["reader_extent_um"]);
    assert_eq!(
        variant["first_different_coordinate"],
        json!({"region_index":0,"vertex_index":0,
        "native_um":[4000,4000],"reader_um":[4100,4000]})
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn pour_gerber_parity_evidence_replays_the_bounding_extent_from_a_relocated_archive() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value = serde_json::from_str(include_str!("fixtures/pour/pour_08.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("pour-geometry-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let result=engine.call("inspect",json!({"view":"pour","revision":1,"gerber_replay":{"pour":"parity-plane"},"pour_evidence":true})).unwrap();
    let copy = offline.join("portable-pour-parity.zip");
    std::fs::copy(result["pour_evidence"].as_str().unwrap(), &copy).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let source = offline.join("project.etch");
    std::fs::write(&source, member("project.etch")).unwrap();
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let report: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(report["revision"], manifest["source"]["revision"]);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let parity = &report["filled_copper_parity"];
    assert_eq!(parity["region_ids"], json!([fixture["expected"]["region"]]));
    assert_eq!(parity["native_extent_um"], fixture["expected"]["extent_um"]);
    assert_eq!(parity["reader_extent_um"], parity["native_extent_um"]);
    assert_eq!(parity["matches"], true);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let replayed: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replayed["filled_copper_parity"], *parity);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn fab_handoff_coordinate_frame_fixture_round_trips_the_datum_pad_and_drill_dimensions() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-handoff-frame-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let datum = fixture["request"]["datum"].as_str().unwrap();
    let stored = serde_json::to_value(board).unwrap();
    assert_eq!(stored["assembly_datum"], datum);
    assert_eq!(stored["assembly_datums"][datum], expected["origin_um"]);
    let pad = board.pad(expected["pad"].as_str().unwrap()).unwrap();
    assert_eq!(json!(pad.a), expected["native_um"]);
    assert_eq!(pad.a, pad.b);
    assert_eq!(json!(pad.drill), expected["drill_um"]);
    let frame = etchline::fab::Frame::new(board.outline);
    assert_eq!(json!(frame.origin), expected["origin_um"]);
    assert_eq!(json!(frame.point(pad.a)), expected["plot_um"]);
    assert_eq!(
        json!(board.components["R1"].at),
        expected["placement_native_um"]
    );
    assert_eq!(
        json!(frame.point(board.components["R1"].at)),
        expected["placement_plot_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_coordinate_attestation_reads_all_three_published_members_in_the_declared_frame() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-handoff-frame-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let export = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":export["zip"],
        "frame_attestation":fixture["request"]}),
        )
        .unwrap();
    let measured = &report["frame_attestation"];
    assert_eq!(measured["origin_um"], fixture["expected"]["origin_um"]);
    assert_eq!(measured["datum_matches"], true);
    assert_eq!(measured["matches"], true);
    for role in ["copper", "drill", "placement"] {
        let position = if role == "placement" {
            &fixture["expected"]["placement_plot_um"]
        } else {
            &fixture["expected"]["plot_um"]
        };
        assert_eq!(&measured["members"][role]["actual_um"], position);
        assert_eq!(&measured["members"][role]["expected_um"], position);
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_coordinate_review_links_each_normalized_member_location_to_the_native_anchor() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-handoff-frame-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let archive = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let review = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":archive["zip"],
        "frame_attestation":fixture["request"]}),
        )
        .unwrap();
    assert_eq!(review["project_revision"], 1);
    let frame = &review["frame_attestation"];
    assert_eq!(frame["measurement"], "native_lower_left_frame");
    assert_eq!(frame["axis_rotation_deg"], 0);
    assert_eq!(frame["origin_um"], frame["outline_frame_origin_um"]);
    let members = &frame["members"];
    for (role, file, id) in [
        ("copper", "copper-top.gbr", "J1.1"),
        ("drill", "plated.drl", "J1.1"),
        ("placement", "placement.csv", "R1"),
    ] {
        assert_eq!(members[role]["native_id"], id);
        assert_eq!(members[role]["file"], file);
        assert_eq!(
            members[role]["native_um"],
            fixture["expected"][if role == "placement" {
                "placement_native_um"
            } else {
                "native_um"
            }]
        );
        assert_eq!(members[role]["offset_um"], json!([0, 0]));
        assert_eq!(members[role]["matches"], true);
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_shifted_drill_member_disagrees_with_the_shared_copper_and_placement_frame() {
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-handoff-shifted-drill.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let bundle = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let source = std::fs::File::open(bundle["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(source).unwrap();
    let mutated = workspace.join("shifted-drill.zip");
    let mut output = zip::ZipWriter::new(std::fs::File::create(&mutated).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let mut changed = false;
    for index in 0..archive.len() {
        let mut member = archive.by_index(index).unwrap();
        let name = member.name().to_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if name == "plated.drl" {
            let text = String::from_utf8(bytes).unwrap();
            assert_eq!(text.matches("X4.000Y4.000").count(), 1);
            bytes = text.replace("X4.000Y4.000", "X4.250Y4.000").into_bytes();
            changed = true;
        }
        output.start_file(name, options).unwrap();
        output.write_all(&bytes).unwrap();
    }
    output.finish().unwrap();
    assert!(changed);
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":mutated,
        "frame_attestation":fixture["request"]}),
        )
        .unwrap();
    let frame = &report["frame_attestation"];
    assert_eq!(frame["datum_matches"], true);
    assert_eq!(frame["matches"], false);
    assert_eq!(frame["members"]["drill"]["matches"], false);
    assert_eq!(
        frame["members"]["drill"]["offset_um"],
        fixture["expected"]["drill_shift_um"]
    );
    assert_eq!(frame["members"]["copper"]["matches"], true);
    assert_eq!(frame["members"]["placement"]["matches"], true);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_shared_frame_evidence_relocates_the_exact_bundle_and_native_revision() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("fab-frame-original.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let archive = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":archive["zip"],
        "frame_attestation":fixture["request"],"fabrication_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("portable-fabrication-frame.zip");
    std::fs::copy(result["fabrication_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut zipped = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        zipped
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let binary = member("fabrication.zip");
    assert_eq!(
        binary,
        std::fs::read(archive["zip"].as_str().unwrap()).unwrap()
    );
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    assert_eq!(
        manifest["fabrication_sha256"],
        format!("{:x}", Sha256::digest(&binary))
    );
    assert_eq!(manifest["source"]["revision"], 1);
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(request["bundle"], "fabrication.zip");
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let replay_bundle = offline.join("fabrication.zip");
    let replay_source = offline.join("project.etch");
    std::fs::write(&replay_bundle, binary).unwrap();
    std::fs::write(&replay_source, member("project.etch")).unwrap();
    request["bundle"] = json!(replay_bundle);
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let replay = Engine::new(replay_source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(recorded["project_revision"], 1);
    assert_eq!(replay["project_revision"], 0);
    assert_eq!(replay["frame_attestation"], recorded["frame_attestation"]);
    assert_eq!(replay["frame_attestation"]["matches"], true);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn fab_handoff_drill_fixture_round_trips_distinct_plated_and_nonplated_diameters() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-handoff-drills-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let planted = &fixture["expected"]["plated"];
    let pad = board.pad(planted["id"].as_str().unwrap()).unwrap();
    assert_eq!(json!(pad.drill), planted["diameter_um"]);
    assert_eq!(json!(pad.a), planted["native_um"]);
    let mechanical = &fixture["expected"]["non_plated"];
    let hole = &board.holes[mechanical["id"].as_str().unwrap()];
    assert_eq!(json!(hole.diameter), mechanical["diameter_um"]);
    assert_eq!(json!(hole.at), mechanical["native_um"]);
    let snapshot = etchline::fab::Snapshot { revision: 1, board };
    let bundle = etchline::fab::Bundle::build(snapshot).unwrap();
    assert!(bundle.files()[planted["file"].as_str().unwrap()].contains("T01C0.800"));
    assert!(bundle.files()[mechanical["file"].as_str().unwrap()].contains("T01C1.200"));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_drill_manifest_distinguishes_plated_800_um_and_nonplated_1200_um_members() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let engine = Engine::new(workspace.join("fab-drill-handoff.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let archive = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":archive["zip"]}),
        )
        .unwrap();
    let review = &result["drill_role_review"];
    assert_eq!(review["matches"], true);
    let members = review["members"].as_array().unwrap();
    assert_eq!(members.len(), 2);
    for (plating, role) in [("plated", "PTH"), ("non_plated", "NPTH")] {
        let expected = &fixture["expected"][plating];
        let row = members
            .iter()
            .find(|row| row["file"] == expected["file"])
            .unwrap();
        assert_eq!(row["declared"], row["observed"]);
        assert_eq!(
            row["observed"],
            json!({"plating":plating,"role":role,"layers":[1,2],
            "tools":[{"diameter_um":expected["diameter_um"],"hits":1}]})
        );
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_drill_role_review_maps_diameter_and_plating_to_the_native_source_ids() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-drill-role-review.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let archive = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":archive["zip"]}),
        )
        .unwrap();
    let members = report["drill_role_review"]["members"].as_array().unwrap();
    assert_eq!(report["project_revision"], 1);
    for role in ["plated", "non_plated"] {
        let expected = &fixture["expected"][role];
        let member = members
            .iter()
            .find(|row| row["file"] == expected["file"])
            .unwrap();
        let sources = member["native_sources"].as_array().unwrap();
        assert_eq!(member["observed"]["plating"], role);
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["id"], expected["id"]);
        assert_eq!(sources[0]["diameter_um"], expected["diameter_um"]);
        assert_eq!(sources[0]["native_um"], expected["native_um"]);
    }
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_swapped_manifest_roles_report_both_drills_against_unchanged_native_geometry() {
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-drill-swap.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let before = std::fs::read(&path).unwrap();
    let generated = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let mut original =
        zip::ZipArchive::new(std::fs::File::open(generated["zip"].as_str().unwrap()).unwrap())
            .unwrap();
    let altered = workspace.join("swapped-drill-roles.zip");
    let mut output = zip::ZipWriter::new(std::fs::File::create(&altered).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for index in 0..original.len() {
        let mut member = original.by_index(index).unwrap();
        let name = member.name().to_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if name == "manifest.json" {
            let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
            manifest["drill_roles"]["plated.drl"]["role"] = json!("NPTH");
            manifest["drill_roles"]["non-plated.drl"]["role"] = json!("PTH");
            bytes = serde_json::to_vec_pretty(&manifest).unwrap();
        }
        output.start_file(name, options).unwrap();
        output.write_all(&bytes).unwrap();
    }
    output.finish().unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,"bundle":altered}),
        )
        .unwrap();
    let review = &result["drill_role_review"];
    assert_eq!(review["matches"], false);
    let rows = review["members"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["matches"], false);
        assert_ne!(row["observed"]["role"], row["declared"]["role"]);
        assert_eq!(row["observed"]["tools"], row["declared"]["tools"]);
        assert_eq!(row["native_sources"].as_array().unwrap().len(), 1);
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_drill_role_archive_replays_plating_diameters_and_source_ids_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_02.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("fab-drill-evidence-source.etch"), None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let generated = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let report=engine.call("inspect",json!({"view":"fabrication_bundle","revision":1,"bundle":generated["zip"],"fabrication_evidence":true})).unwrap();
    let copied = offline.join("portable-drill-roles.zip");
    std::fs::copy(report["fabrication_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["bundle"], "fabrication.zip");
    let source = offline.join("project.etch");
    let binary = offline.join("fabrication.zip");
    std::fs::write(&source, member("project.etch")).unwrap();
    std::fs::write(&binary, member("fabrication.zip")).unwrap();
    request["bundle"] = json!(binary);
    let replay = Engine::new(source, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay["drill_role_review"], original["drill_role_review"]);
    assert_eq!(replay["drill_role_review"]["matches"], true);
    let roles = replay["drill_role_review"]["members"].as_array().unwrap();
    assert_eq!(roles.len(), 2);
    assert_eq!(roles[0]["native_sources"][0]["diameter_um"], 1200);
    assert_eq!(roles[1]["native_sources"][0]["diameter_um"], 800);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn fab_handoff_instruction_fixture_round_trips_the_native_outline_edge_not_its_ordinal() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-instruction-outline-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let outline = board.outline.unwrap();
    let expected = &fixture["expected"];
    let from: [i32; 2] = serde_json::from_value(expected["from_um"].clone()).unwrap();
    let to: [i32; 2] = serde_json::from_value(expected["to_um"].clone()).unwrap();
    assert_eq!(from, [outline.max[0], outline.min[1]]);
    assert_eq!(to, outline.max);
    assert_eq!(json!((from[1] - to[1]).abs()), expected["length_um"]);
    assert_eq!(fixture["note"]["edge_id"], expected["edge_id"]);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_instruction_resolves_edge_2_to_the_selected_native_revision() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-instruction-native.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    assert_eq!(
        engine
            .call("apply", json!({"revision":1,"edits":[fixture["note"]]}))
            .unwrap()["revision"],
        2
    );
    let checked = engine
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":2}),
        )
        .unwrap();
    assert_eq!(checked["revision"], 2);
    let note = &checked["instructions"]["edge-deburr"];
    assert_eq!(note["status"], "resolved");
    assert_eq!(note["edge_id"], fixture["expected"]["edge_id"]);
    assert_eq!(note["instruction"], fixture["note"]["instruction"]);
    assert_eq!(note["edge"]["revision"], 2);
    assert_eq!(note["edge"]["from_um"], fixture["expected"]["from_um"]);
    assert_eq!(note["edge"]["to_um"], fixture["expected"]["to_um"]);
    let older = engine
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":1}),
        )
        .unwrap();
    assert_eq!(older["instructions"], json!({}));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_instruction_review_traces_the_physical_line_target_and_revision_identity() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-instruction-review.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.push(fixture["note"].clone());
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":1}),
        )
        .unwrap();
    assert_eq!(result["source"]["revision"], 1);
    assert_eq!(result["source"]["parent"], 0);
    let instruction = &result["instructions"]["edge-deburr"];
    assert_eq!(
        instruction["target"]["match_rule"],
        "exact_native_outer_line"
    );
    assert_eq!(
        instruction["target"]["from_um"],
        fixture["expected"]["from_um"]
    );
    assert_eq!(instruction["target"]["to_um"], fixture["expected"]["to_um"]);
    assert_eq!(
        instruction["edge"]["length_um"].as_f64(),
        fixture["expected"]["length_um"].as_f64()
    );
    assert_eq!(
        instruction["edge"]["revision"],
        result["source"]["revision"]
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_removed_outline_edge_leaves_the_instruction_unresolved_without_retargeting() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-instruction-original.etch");
    let engine = Engine::new(&path, None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.push(fixture["note"].clone());
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let original = std::fs::read(&path).unwrap();
    let variant_path = workspace.join("fab-instruction-without-edge.etch");
    std::fs::write(&variant_path, &original).unwrap();
    let variant = Engine::new(&variant_path, None);
    assert_eq!(
        variant
            .call(
                "apply",
                json!({"revision":1,"edits":[fixture["without_edge"]]})
            )
            .unwrap()["revision"],
        2
    );
    let saved = std::fs::read(&variant_path).unwrap();
    let before = variant
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":1}),
        )
        .unwrap();
    let after = variant
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":2}),
        )
        .unwrap();
    let old = &before["instructions"]["edge-deburr"];
    let new = &after["instructions"]["edge-deburr"];
    assert_eq!(old["status"], "resolved");
    assert_eq!(old["edge"]["revision"], 1);
    assert_eq!(new["status"], "unresolved");
    assert!(new["edge"].is_null());
    for field in ["edge_id", "instruction", "target"] {
        assert_eq!(new[field], old[field]);
    }
    assert_eq!(std::fs::read(variant_path).unwrap(), saved);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_instruction_evidence_replays_the_resolved_edge_from_a_relocated_snapshot() {
    use serde_json::{Value, json};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let engine = Engine::new(workspace.join("fab-instruction-source.etch"), None);
    let mut edits = fixture["initial"].as_array().unwrap().clone();
    edits.push(fixture["note"].clone());
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    let result = engine
        .call(
            "inspect",
            json!({"view":"fabrication_instructions","revision":1,"instruction_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("portable-fab-instruction.zip");
    std::fs::copy(result["instruction_evidence"].as_str().unwrap(), &copied).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"], recorded["source"]);
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let project = offline.join("project.etch");
    std::fs::write(&project, member("project.etch")).unwrap();
    let replay = Engine::new(project, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let old = &recorded["instructions"]["edge-deburr"];
    let new = &replay["instructions"]["edge-deburr"];
    assert_eq!(old["edge_id"], fixture["expected"]["edge_id"]);
    assert_eq!(new["status"], "resolved");
    assert_eq!(new["edge"]["revision"], manifest["replay_revision"]);
    for field in ["edge_id", "instruction", "target"] {
        assert_eq!(new[field], old[field]);
    }
    assert_eq!(new["edge"]["length_um"], old["edge"]["length_um"]);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn fab_handoff_review_receipt_fixture_round_trips_native_dimensions_ids_and_limits() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_06.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-review-receipt-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let outline = board.outline.as_ref().expect("fixture outline is retained");
    assert_eq!(json!(outline.min), expected["outline_um"]["min"]);
    assert_eq!(json!(outline.max), expected["outline_um"]["max"]);
    let pad = board
        .pad(expected["plated"]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(json!(pad.a), expected["plated"]["native_um"]);
    assert_eq!(json!(pad.drill), expected["plated"]["diameter_um"]);
    let (hole_id, hole) = board
        .holes
        .iter()
        .find(|(id, _)| id.as_str() == expected["non_plated"]["id"].as_str().unwrap())
        .expect("native non-plated hole is retained");
    assert_eq!(hole_id, expected["non_plated"]["id"].as_str().unwrap());
    assert_eq!(json!(hole.at), expected["non_plated"]["native_um"]);
    assert_eq!(json!(hole.diameter), expected["non_plated"]["diameter_um"]);
    assert_eq!(project.head(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_package_role_fixture_round_trips_native_dimensions_and_object_ids() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_05.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-package-role-fixture.etch");
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let outline = board.outline.as_ref().expect("fixture outline is retained");
    assert_eq!(json!(outline.min), expected["outline_um"]["min"]);
    assert_eq!(json!(outline.max), expected["outline_um"]["max"]);
    let pad = board
        .pad(expected["plated"]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(json!(pad.a), expected["plated"]["native_um"]);
    assert_eq!(json!(pad.drill), expected["plated"]["diameter_um"]);
    let (hole_id, hole) = board
        .holes
        .iter()
        .find(|(id, _)| id.as_str() == expected["non_plated"]["id"].as_str().unwrap())
        .expect("native non-plated hole is retained");
    assert_eq!(hole_id, expected["non_plated"]["id"].as_str().unwrap());
    assert_eq!(json!(hole.at), expected["non_plated"]["native_um"]);
    assert_eq!(json!(hole.diameter), expected["non_plated"]["diameter_um"]);
    assert_eq!(project.head(), 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_assembly_fixture_round_trips_r4_dnp_and_the_restored_eighth_revision() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_04.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-assembly-variant-fixture.etch");
    let engine = Engine::new(&path, None);
    for (index, edits) in fixture["revisions"].as_array().unwrap().iter().enumerate() {
        let applied = engine
            .call("apply", json!({"revision":index,"edits":edits}))
            .unwrap();
        assert_eq!(applied["revision"], index + 1);
    }
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(project.head(), 8);
    let expected = &fixture["expected"];
    let rev7 = project.board(7).unwrap();
    let rev8 = project.board(8).unwrap();
    assert_eq!(json!(rev7.components["R4"].at), expected["r4_um"]);
    assert_eq!(json!(rev8.components["R5"].at), expected["control_um"]);
    let early = engine
        .call(
            "inspect",
            json!({"view":"assembly","revision":7,"variant":"prototype"}),
        )
        .unwrap();
    let late = engine
        .call(
            "inspect",
            json!({"view":"assembly","revision":8,"variant":"prototype"}),
        )
        .unwrap();
    assert_eq!(
        early["variants"]["prototype"],
        json!({"R4":false,"R5":true})
    );
    assert_eq!(late["variants"]["prototype"], json!({"R4":true,"R5":true}));
    std::fs::remove_dir_all(workspace).unwrap();
}

fn fab_handoff_assembly_prototype_fixture(path: &std::path::Path, count: usize) {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_04.json")).unwrap();
    let engine = Engine::new(path, None);
    for (index, edits) in fixture["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .take(count)
        .enumerate()
    {
        engine
            .call("apply", serde_json::json!({"revision":index,"edits":edits}))
            .unwrap();
    }
}

#[test]
fn fab_handoff_assembly_variant_evaluates_r4_dnp_at_the_revision_that_changed_it() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("prototype-dnp.etch");
    fab_handoff_assembly_prototype_fixture(&path, 7);
    let inspected = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"assembly","revision":7,"variant":"prototype"}),
        )
        .unwrap();
    let report = &inspected["variant_population_provenance"];
    assert_eq!(report["variant"], "prototype");
    assert_eq!(report["rows"]["R4"]["populate"], false);
    assert_eq!(report["rows"]["R4"]["source_revision"], 7);
    assert_eq!(report["rows"]["R5"]["populate"], true);
    assert_eq!(report["rows"]["R5"]["source_revision"], 1);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_assembly_inspection_explains_authored_dnp_and_its_snapshot() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("prototype-inspection.etch");
    fab_handoff_assembly_prototype_fixture(&path, 7);
    let before = std::fs::read(&path).unwrap();
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"assembly","revision":7,"variant":"prototype"}),
        )
        .unwrap();
    let rows = &report["variant_population_provenance"]["rows"];
    assert_eq!(rows["R4"]["decision"], "explicit_dnp");
    assert_eq!(rows["R4"]["authored_populate"], false);
    assert_eq!(rows["R4"]["source_revision"], 7);
    assert_eq!(rows["R4"]["source_snapshot_id"].as_str().unwrap().len(), 64);
    assert_eq!(rows["R5"]["decision"], "explicit_populated");
    assert_eq!(rows["R5"]["authored_populate"], true);
    assert_eq!(rows["R5"]["source_revision"], 1);
    assert_ne!(
        rows["R4"]["source_snapshot_id"],
        rows["R5"]["source_snapshot_id"]
    );
    assert_eq!(before, std::fs::read(path).unwrap());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_assembly_revision_eight_restores_only_r4_and_preserves_project_bytes() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("prototype-restored.etch");
    fab_handoff_assembly_prototype_fixture(&path, 8);
    let before = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let inspected = |revision| {
        engine
            .call(
                "inspect",
                json!({"view":"assembly","revision":revision,"variant":"prototype"}),
            )
            .unwrap()["variant_population_provenance"]["rows"]
            .clone()
    };
    let old = inspected(7);
    let new = inspected(8);
    let changed: Vec<_> = new
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(reference, row)| {
            (old.get(reference) != Some(row)).then_some(reference.as_str())
        })
        .collect();
    assert_eq!(changed, ["R4"]);
    assert_eq!(
        old.as_object().unwrap().len(),
        new.as_object().unwrap().len()
    );
    assert_eq!(old["R4"]["decision"], "explicit_dnp");
    assert_eq!(new["R4"]["populate"], true);
    assert_eq!(new["R4"]["decision"], "explicit_populated");
    assert_eq!(new["R4"]["source_revision"], 8);
    assert_eq!(old, inspected(7));
    assert_eq!(before, std::fs::read(path).unwrap());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_assembly_evidence_replays_dnp_and_both_source_decisions_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("prototype-source.etch");
    fab_handoff_assembly_prototype_fixture(&path, 8);
    let saved = std::fs::read(&path).unwrap();
    let report = Engine::new(&path, None)
        .call("inspect", json!({
            "view":"assembly","revision":7,"variant":"prototype","assembly_variant_evidence":true
        }))
        .unwrap();
    let copied = offline.join("prototype-proof.zip");
    std::fs::copy(
        report["assembly_variant_evidence"].as_str().unwrap(),
        &copied,
    )
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert!(request.get("assembly_variant_evidence").is_none());
    assert_eq!(manifest["source"]["revision"], 7);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert!(manifest["source_to_replay_revisions"].get("8").is_none());
    let snapshot = member("project.etch");
    assert_ne!(snapshot, saved);
    let replay_path = offline.join("project.etch");
    std::fs::write(&replay_path, &snapshot).unwrap();
    let replayed = Engine::new(&replay_path, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    let recorded_rows = &recorded["variant_population_provenance"]["rows"];
    let replayed_rows = &replayed["variant_population_provenance"]["rows"];
    assert_eq!(recorded_rows["R4"]["decision"], "explicit_dnp");
    assert_eq!(recorded_rows["R4"]["source_revision"], 7);
    assert_eq!(recorded_rows["R5"]["source_revision"], 1);
    assert_eq!(
        manifest["source"]["snapshot_id"],
        recorded_rows["R4"]["source_snapshot_id"]
    );
    for id in ["R4", "R5"] {
        let original_revision = recorded_rows[id]["source_revision"]
            .as_u64()
            .unwrap()
            .to_string();
        assert_eq!(
            replayed_rows[id]["source_revision"],
            manifest["source_to_replay_revisions"][original_revision]
        );
        for field in [
            "decision",
            "populate",
            "authored_populate",
            "source_snapshot_id",
        ] {
            assert_eq!(replayed_rows[id][field], recorded_rows[id][field]);
        }
    }
    assert_eq!(std::fs::read(replay_path).unwrap(), snapshot);
    std::fs::remove_dir_all(offline).unwrap();
}

fn fab_handoff_package_role_fixture(path: &std::path::Path) -> (serde_json::Value, String) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_05.json")).unwrap();
    let engine = Engine::new(path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    let export = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    (fixture, export["zip"].as_str().unwrap().to_owned())
}

fn fab_handoff_copy_bundle_with_edit(
    original: &std::path::Path,
    destination: &std::path::Path,
    mut edit: impl FnMut(&str, Vec<u8>) -> Option<Vec<u8>>,
) {
    use std::io::{Read, Write};
    let mut input = zip::ZipArchive::new(std::fs::File::open(original).unwrap()).unwrap();
    let mut output = zip::ZipWriter::new(std::fs::File::create(destination).unwrap());
    for index in 0..input.len() {
        let mut file = input.by_index(index).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if let Some(bytes) = edit(file.name(), bytes) {
            output
                .start_file(file.name(), zip::write::SimpleFileOptions::default())
                .unwrap();
            output.write_all(&bytes).unwrap();
        }
    }
    output.finish().unwrap();
}

#[test]
fn fab_handoff_missing_top_copper_reports_required_role_and_keeps_drill_data() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("fab-package-role.etch");
    let (fixture, source) = fab_handoff_package_role_fixture(&project);
    let top = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let copied = workspace.join("missing-top-copper.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &copied, |name, bytes| {
        (name != top).then_some(bytes)
    });
    let report = Engine::new(project, None)
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":copied}),
        )
        .unwrap();
    assert_eq!(report["inventory"]["missing"], json!([top]));
    assert_eq!(report["gerber_functions"]["matches"], false);
    let issue = &report["gerber_functions"]["issues"][0];
    assert_eq!(issue["file"], top);
    assert_eq!(issue["code"], "required_copper_member_missing");
    assert_eq!(
        issue["expected"],
        fixture["expected"]["top_copper"]["function"]
    );
    let drill = report["drills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["file"] == fixture["expected"]["plated"]["file"])
        .unwrap();
    assert_eq!(drill["tools"][0]["diameter_mm"], 0.8);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_package_role_inspection_traces_missing_layer_and_native_drill_sources() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("fab-package-role-review.etch");
    let (fixture, source) = fab_handoff_package_role_fixture(&project);
    let saved = std::fs::read(&project).unwrap();
    let top = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let copied = workspace.join("missing-review-layer.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &copied, |name, bytes| {
        (name != top).then_some(bytes)
    });
    let report = Engine::new(&project, None)
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":copied,"revision":1}),
        )
        .unwrap();
    let issue = &report["gerber_functions"]["issues"][0];
    assert_eq!(issue["source_revision"], 1);
    assert_eq!(
        issue["rule"],
        "declared_copper_layer_requires_an_archive_member"
    );
    assert_eq!(issue["layer"], json!({"name":"top","index":1,"file":top}));
    assert_eq!(report["project_revision"], 1);
    assert_eq!(
        report["board_dimensions"]["designed_outline"]["size_um"],
        json!([16000, 12000])
    );
    let drills = report["drill_role_review"]["members"].as_array().unwrap();
    for name in ["plated", "non_plated"] {
        let expected = &fixture["expected"][name];
        let drill = drills
            .iter()
            .find(|row| row["file"] == expected["file"])
            .unwrap();
        assert_eq!(drill["observed"]["plating"], name);
        let native = &drill["native_sources"][0];
        assert_eq!(native["id"], expected["id"]);
        assert_eq!(native["diameter_um"], expected["diameter_um"]);
    }
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_restoring_empty_top_copper_fails_semantic_review_without_writing_the_project() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("fab-empty-copper.etch");
    let (fixture, source) = fab_handoff_package_role_fixture(&project);
    let before = std::fs::read(&project).unwrap();
    let top = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let copied = workspace.join("replaced-with-empty-top-copper.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &copied, |name, bytes| {
        if name == top {
            // Correct file function and coordinate format, with no drawing operations.
            Some(b"%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\nM02*\n".to_vec())
        } else {
            Some(bytes)
        }
    });
    let report = Engine::new(&project, None)
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":copied,"revision":1}),
        )
        .unwrap();
    assert_eq!(report["inventory"]["matches"], true);
    assert_eq!(report["gerber_functions"]["matches"], false);
    let issues = report["gerber_functions"]["issues"].as_array().unwrap();
    let issue = issues
        .iter()
        .find(|issue| issue["code"] == "required_copper_member_empty")
        .unwrap();
    assert_eq!(issue["file"], top);
    assert_eq!(issue["source_revision"], 1);
    assert_eq!(issue["observed_operations"], 0);
    assert!(issue["expected_operations"].as_u64().unwrap() > 0);
    assert_eq!(std::fs::read(project).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_required_role_evidence_replays_the_missing_layer_and_retained_drill_members() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let project = workspace.join("fab-package-role-evidence.etch");
    let (fixture, source) = fab_handoff_package_role_fixture(&project);
    let saved = std::fs::read(&project).unwrap();
    let top = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let incomplete = workspace.join("missing-layer.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &incomplete, |name, bytes| {
        (name != top).then_some(bytes)
    });
    let report = Engine::new(&project, None).call("inspect", json!({
        "view":"fabrication_bundle","bundle":incomplete,"revision":1,"fabrication_evidence":true
    })).unwrap();
    assert_eq!(std::fs::read(&project).unwrap(), saved);
    let copied = offline.join("required-role-evidence.zip");
    std::fs::copy(report["fabrication_evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let inspected: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(
        manifest["source"]["snapshot_id"],
        inspected["board_provenance"]["expected"]
    );
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["bundle"], manifest["fabrication_archive"]);
    let local_archive = offline.join(request["bundle"].as_str().unwrap());
    let local_snapshot = offline.join(manifest["snapshot"].as_str().unwrap());
    let archive_bytes = member("fabrication.zip");
    assert_eq!(
        manifest["fabrication_sha256"],
        format!("{:x}", Sha256::digest(&archive_bytes))
    );
    std::fs::write(&local_archive, archive_bytes).unwrap();
    std::fs::write(&local_snapshot, member("project.etch")).unwrap();
    request["bundle"] = json!(local_archive);
    let replayed = Engine::new(local_snapshot, Some(offline.join("artifacts")))
        .call("inspect", request)
        .unwrap();
    for field in [
        "inventory",
        "gerber_functions",
        "drills",
        "drill_role_review",
    ] {
        assert_eq!(replayed[field], inspected[field]);
    }
    assert_eq!(replayed["inventory"]["missing"], json!([top]));
    assert_eq!(
        replayed["gerber_functions"]["issues"][0]["code"],
        "required_copper_member_missing"
    );
    std::fs::remove_dir_all(offline).unwrap();
}

fn fab_handoff_receipt_fixture(
    path: &std::path::Path,
) -> (serde_json::Value, String, serde_json::Value) {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_06.json")).unwrap();
    let engine = Engine::new(path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"fab","revision":1,"member_digests":true}),
        )
        .unwrap();
    let source = result["zip"].as_str().unwrap().to_owned();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&source).unwrap()).unwrap();
    let mut manifest = Vec::new();
    archive
        .by_name("manifest.json")
        .unwrap()
        .read_to_end(&mut manifest)
        .unwrap();
    let data: Value = serde_json::from_slice(&manifest).unwrap();
    let receipt = json!({
        "decision":fixture["expected"]["receipt"]["decision"],
        "manifest_sha256":format!("{:x}", Sha256::digest(&manifest)),
        "members":data["member_sha256"],"declared_roles":data["files"]
    });
    assert!(
        receipt["members"]
            .as_object()
            .is_some_and(|members| !members.is_empty())
    );
    (fixture, source, receipt)
}

#[test]
fn fab_handoff_review_receipt_tracks_exact_manifest_and_actual_archive_membership() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("fab-review-receipt.etch");
    let (fixture, source, receipt) = fab_handoff_receipt_fixture(&project);
    let engine = Engine::new(&project, None);
    let current = engine
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle", "bundle":source, "revision":1,
                "fabrication_review_receipt":receipt
            }),
        )
        .unwrap();
    assert_eq!(current["fabrication_review_receipt"]["state"], "current");
    let copied = workspace.join("receipt-missing-member.zip");
    let missing = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &copied, |name, bytes| {
        (name != missing).then_some(bytes)
    });
    let report = engine
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle", "bundle":copied, "revision":1,
                "fabrication_review_receipt":receipt
            }),
        )
        .unwrap();
    let review = &report["fabrication_review_receipt"];
    assert_eq!(review["decision"], "accepted");
    assert_eq!(review["state"], "stale");
    assert_eq!(review["manifest_sha256"]["matches"], true);
    assert_eq!(review["members"]["matches"], false);
    assert_eq!(review["members"]["actual"].get(missing), None);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_review_receipt_inspection_explains_an_exact_missing_member() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("receipt-missing-explanation.etch");
    let (fixture, source, receipt) = fab_handoff_receipt_fixture(&project);
    let missing = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let copied = workspace.join("missing-member-explanation.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &copied, |name, bytes| {
        (name != missing).then_some(bytes)
    });
    let report = Engine::new(&project, None).call("inspect", json!({
        "view":"fabrication_bundle","bundle":copied,"revision":1,"fabrication_review_receipt":receipt
    })).unwrap();
    let reason = &report["fabrication_review_receipt"];
    assert_eq!(reason["source_revision"], 1);
    assert_eq!(reason["state"], "stale");
    assert_eq!(reason["members"]["removed"], json!([missing]));
    assert_eq!(reason["members"]["added"], json!([]));
    assert_eq!(reason["members"]["changed"], json!([]));
    assert_eq!(reason["manifest_sha256"]["matches"], true);
    assert_eq!(reason["declared_roles"]["matches"], true);
    assert_eq!(reason["stale_reasons"], json!(["archive_members_changed"]));
    assert_eq!(report["inventory"]["missing"], json!([missing]));
    std::fs::remove_dir_all(workspace).unwrap();
}

fn fab_handoff_replace_required_role(
    original: &str,
    copied: &std::path::Path,
    required: &str,
    renamed: &str,
) {
    use serde_json::{Value, json};
    fab_handoff_copy_bundle_with_edit(original.as_ref(), copied, |name, bytes| {
        if name != "manifest.json" {
            return Some(bytes);
        }
        let mut manifest: Value = serde_json::from_slice(&bytes).unwrap();
        let slot = manifest["files"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|declared| **declared == required)
            .unwrap();
        *slot = json!(renamed);
        Some(serde_json::to_vec_pretty(&manifest).unwrap())
    });
}

#[test]
fn fab_handoff_renaming_a_declared_role_stales_a_receipt_without_changing_member_bytes() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("fab-receipt-role-rename.etch");
    let (fixture, source, receipt) = fab_handoff_receipt_fixture(&project);
    let saved = std::fs::read(&project).unwrap();
    let required = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let renamed = "renamed-required-copper.gbr";
    let copied = workspace.join("role-renamed.zip");
    fab_handoff_replace_required_role(&source, &copied, required, renamed);
    let report = Engine::new(&project, None).call("inspect", json!({
        "view":"fabrication_bundle","bundle":copied,"revision":1,"fabrication_review_receipt":receipt
    })).unwrap();
    let reason = &report["fabrication_review_receipt"];
    assert_eq!(reason["state"], "stale");
    assert_eq!(reason["stale_reasons"], json!(["declared_roles_changed"]));
    assert_eq!(reason["members"]["matches"], true);
    assert_eq!(reason["members"]["actual"], receipt["members"]);
    assert_eq!(reason["manifest_sha256"]["matches"], false);
    assert_eq!(reason["declared_roles"]["matches"], false);
    assert_eq!(report["inventory"]["missing"], json!([renamed]));
    assert_eq!(report["inventory"]["unexpected"], json!([required]));
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_review_receipt_evidence_replays_the_original_binding_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let project = workspace.join("fab-receipt-evidence.etch");
    let (fixture, source, receipt) = fab_handoff_receipt_fixture(&project);
    let removed = fixture["expected"]["top_copper"]["file"].as_str().unwrap();
    let incomplete = workspace.join("receipt-missing-member.zip");
    fab_handoff_copy_bundle_with_edit(source.as_ref(), &incomplete, |name, bytes| {
        (name != removed).then_some(bytes)
    });
    let engine = Engine::new(project, None);
    let result = engine
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle","bundle":incomplete,"revision":1,
                "fabrication_review_receipt":receipt,"fabrication_evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("receipt-evidence.zip");
    std::fs::copy(result["fabrication_evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["fabrication_review_receipt"], receipt);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let source = offline.join(manifest["snapshot"].as_str().unwrap());
    let bundle = offline.join(request["bundle"].as_str().unwrap());
    std::fs::write(&source, member("project.etch")).unwrap();
    std::fs::write(&bundle, member("fabrication.zip")).unwrap();
    request["bundle"] = json!(bundle);
    let replay = Engine::new(&source, None).call("inspect", request).unwrap();
    assert_eq!(
        replay["fabrication_review_receipt"],
        original["fabrication_review_receipt"]
    );
    assert_eq!(
        replay["fabrication_review_receipt"]["members"]["removed"],
        json!([removed])
    );
    assert_eq!(replay["fabrication_review_receipt"]["state"], "stale");
    std::fs::remove_dir_all(offline).unwrap();
}

fn fab_handoff_publication_fixture(path: &std::path::Path) -> serde_json::Value {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_07.json")).unwrap();
    let applied = Engine::new(path, None)
        .call(
            "apply",
            serde_json::json!({"revision":0,"edits":fixture["initial"]}),
        )
        .unwrap();
    assert_eq!(applied["revision"], fixture["expected"]["revision"]);
    fixture
}

#[test]
fn fab_handoff_staging_fixture_round_trips_every_native_publication_input() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-staging-input.etch");
    let fixture = fab_handoff_publication_fixture(&path);
    let saved = std::fs::read(&path).unwrap();
    let reopened: etchline::project::Project = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        reopened.head(),
        fixture["expected"]["revision"].as_u64().unwrap()
    );
    let board = reopened.board(reopened.head()).unwrap();
    let outline = board.outline.unwrap();
    assert_eq!(outline.min, [0, 0]);
    assert_eq!(json!(outline.max), fixture["expected"]["outline_um"]);
    assert_eq!(
        json!(board.components["R7"].at),
        fixture["expected"]["r7_um"]
    );
    assert!(
        board
            .pad(fixture["expected"]["pad"].as_str().unwrap())
            .is_ok()
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_failed_staging_leaves_no_receipt_and_valid_retry_publishes_both_files() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-staging-retry.etch");
    let fixture = fab_handoff_publication_fixture(&path);
    let saved = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let unavailable = workspace.join(fixture["failed_parent"].as_str().unwrap());
    std::fs::write(&unavailable, b"ordinary file blocks directory creation").unwrap();
    let destination = unavailable.join(fixture["destination"].as_str().unwrap());
    let file = fixture["expected"]["zip"].as_str().unwrap();
    let receipt_name = fixture["expected"]["receipt"].as_str().unwrap();
    let publish = |destination: &std::path::Path| {
        engine.call(
            "export",
            json!({"format":"fab","revision":1,"publish_directory":destination}),
        )
    };
    assert!(publish(&destination).is_err());
    assert!(!destination.join(file).exists());
    assert!(!destination.join(receipt_name).exists());
    assert_eq!(
        std::fs::read(&unavailable).unwrap(),
        b"ordinary file blocks directory creation"
    );
    let result = publish(&workspace.join(fixture["destination"].as_str().unwrap())).unwrap();
    let publication = &result["fabrication_publication"];
    assert_eq!(publication["status"], "published");
    assert_eq!(publication["archive"], result["zip"]);
    let zip_path = std::path::Path::new(publication["archive"].as_str().unwrap());
    let receipt = std::path::Path::new(publication["success_receipt"].as_str().unwrap());
    assert_eq!(zip_path.file_name().unwrap(), file);
    assert_eq!(receipt.file_name().unwrap(), receipt_name);
    assert_eq!(result["check_status"], "pass");
    let bytes = std::fs::read(zip_path).unwrap();
    let recorded: Value = serde_json::from_slice(&std::fs::read(receipt).unwrap()).unwrap();
    assert_eq!(recorded["source_revision"], 1);
    assert_eq!(recorded["members"][file]["bytes"], bytes.len());
    assert_eq!(
        recorded["members"][file]["sha256"],
        format!("{:x}", Sha256::digest(bytes))
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_staging_inspection_explains_the_verified_publication_receipt() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let path = workspace.join("fab-staging-review.etch");
    let fixture = fab_handoff_publication_fixture(&path);
    let saved = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let published = engine
        .call(
            "export",
            json!({"format":"fab","revision":1,
        "publish_directory":workspace.join(fixture["destination"].as_str().unwrap())}),
        )
        .unwrap();
    let reviewed = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,
        "bundle":published["zip"],"verify_fabrication_publication":true}),
        )
        .unwrap();
    let evidence = &reviewed["fabrication_publication"];
    assert_eq!(evidence["status"], "verified");
    assert_eq!(evidence["file"], fixture["expected"]["zip"]);
    assert_eq!(evidence["receipt"], fixture["expected"]["receipt"]);
    assert_eq!(evidence["source_revision"], 1);
    assert_eq!(
        evidence["source_board_sha256"],
        reviewed["board_provenance"]["expected"]
    );
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(published["publication_manifest"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let name = evidence["file"].as_str().unwrap();
    assert_eq!(evidence["member"], manifest["members"][name]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn fab_handoff_staging_evidence_reopens_with_the_same_verified_publication_receipt() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("fab-staging-evidence.etch");
    let fixture = fab_handoff_publication_fixture(&path);
    let engine = Engine::new(&path, None);
    let destination = fixture["destination"].as_str().unwrap();
    let blocked = workspace.join(fixture["failed_parent"].as_str().unwrap());
    std::fs::write(&blocked, b"blocks publication").unwrap();
    let failed = blocked.join(destination);
    assert!(
        engine
            .call(
                "export",
                json!({"format":"fab","revision":1,"publish_directory":failed})
            )
            .is_err()
    );
    assert!(
        !failed
            .join(fixture["expected"]["receipt"].as_str().unwrap())
            .exists()
    );
    let result = engine
        .call(
            "export",
            json!({"format":"fab","revision":1,
        "publish_directory":workspace.join(destination)}),
        )
        .unwrap();
    let recorded_receipt = std::fs::read(result["publication_manifest"].as_str().unwrap()).unwrap();
    let reviewed = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","revision":1,
        "bundle":result["zip"],"verify_fabrication_publication":true,"fabrication_evidence":true}),
        )
        .unwrap();
    let copied = offline.join("portable-publication.zip");
    std::fs::copy(reviewed["fabrication_evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(manifest["fabrication_archive"], request["bundle"]);
    let relative_archive = request["bundle"].as_str().unwrap();
    let relative_receipt = manifest["publication_receipt"]["member"].as_str().unwrap();
    let archive_path = offline.join(relative_archive);
    let receipt_path = offline.join(relative_receipt);
    std::fs::create_dir(archive_path.parent().unwrap()).unwrap();
    std::fs::write(&archive_path, member(relative_archive)).unwrap();
    let bundled_receipt = member(relative_receipt);
    assert_eq!(bundled_receipt, recorded_receipt);
    assert_eq!(
        manifest["publication_receipt"]["sha256"],
        format!("{:x}", Sha256::digest(&bundled_receipt))
    );
    std::fs::write(receipt_path, bundled_receipt).unwrap();
    let replay = offline.join("project.etch");
    std::fs::write(&replay, member("project.etch")).unwrap();
    request["bundle"] = json!(archive_path);
    let rerun = Engine::new(replay, None).call("inspect", request).unwrap();
    assert_eq!(
        rerun["fabrication_publication"],
        reviewed["fabrication_publication"]
    );
    assert_eq!(rerun["fabrication_publication"]["status"], "verified");
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn fab_handoff_cross_root_fixture_round_trips_native_dimensions_ids_and_limits() {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_08.json")).unwrap();
    let left_root = cli_path_workspace();
    let right_root = cli_path_workspace();
    assert_ne!(left_root, right_root);
    let paths = [
        left_root.join("fab_handoff_08.etch"),
        right_root.join("fab_handoff_08.etch"),
    ];
    let mut projects = Vec::new();
    for path in &paths {
        let engine = Engine::new(path, None);
        let applied = engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap();
        assert_eq!(applied["revision"], 1);
        let project: etchline::project::Project =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let board = project.board(1).unwrap();
        let expected = &fixture["expected"];
        let outline = board
            .outline
            .as_ref()
            .expect("fixture outline is persisted");
        assert_eq!(json!(outline.min), expected["outline_min_um"]);
        assert_eq!(json!(outline.max), expected["outline_max_um"]);
        assert_eq!(expected["native_limit_um"], etchline::model::LIMIT);
        for coordinate in outline.min.into_iter().chain(outline.max) {
            assert!(coordinate.abs() <= etchline::model::LIMIT);
        }
        assert_eq!(json!(board.components["R8"].at), expected["resistor_um"]);
        for id in ["mount-a", "mount-b"] {
            let (stored_id, hole) = board
                .holes
                .iter()
                .find(|(stored_id, _)| stored_id.as_str() == id)
                .unwrap();
            assert_eq!(stored_id, id);
            assert_eq!(json!(hole.at), expected["holes"][id]["at_um"]);
            assert_eq!(json!(hole.diameter), expected["holes"][id]["diameter_um"]);
        }
        projects.push(std::fs::read(path).unwrap());
    }
    assert_eq!(
        projects[0], projects[1],
        "same native input must persist identically across roots"
    );
    for root in [left_root, right_root] {
        std::fs::remove_dir_all(root).unwrap();
    }
}

fn fab_handoff_cross_root_pair(
    left: &std::path::Path,
    right: &std::path::Path,
) -> (String, String) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/fab_handoff/fab_handoff_08.json")).unwrap();
    let publish = |path| {
        let engine = Engine::new(path, None);
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap();
        let exported = engine
            .call(
                "export",
                json!({"format":"fab","revision":1,"member_digests":true}),
            )
            .unwrap();
        exported["zip"].as_str().unwrap().to_owned()
    };
    (publish(left), publish(right))
}

#[test]
fn fab_handoff_cross_root_bundle_evaluation_reports_exact_member_parity() {
    use serde_json::json;
    let left_root = cli_path_workspace();
    let right_root = cli_path_workspace();
    assert_ne!(left_root, right_root);
    let left_project = left_root.join("fab_handoff_08.etch");
    let right_project = right_root.join("fab_handoff_08.etch");
    let (left_bundle, right_bundle) = fab_handoff_cross_root_pair(&left_project, &right_project);
    assert_ne!(left_bundle, right_bundle);
    let report = Engine::new(&left_project, None)
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle", "bundle":left_bundle, "other_bundle":right_bundle
            }),
        )
        .unwrap();
    assert_eq!(report["exact_member_parity"], true);
    assert_eq!(report["matches"], true);
    let mut left = zip::ZipArchive::new(std::fs::File::open(left_bundle).unwrap()).unwrap();
    let mut right = zip::ZipArchive::new(std::fs::File::open(right_bundle).unwrap()).unwrap();
    let mut names: Vec<_> = left.file_names().map(str::to_owned).collect();
    names.sort_unstable();
    let rows = report["member_checksums"].as_array().unwrap();
    assert_eq!(rows.len(), names.len());
    for (row, name) in rows.iter().zip(&names) {
        use std::io::Read;
        assert_eq!(row["member"], name.as_str());
        assert_eq!(row["changed"], false);
        let mut left_bytes = Vec::new();
        let mut right_bytes = Vec::new();
        left.by_name(name)
            .unwrap()
            .read_to_end(&mut left_bytes)
            .unwrap();
        right
            .by_name(name)
            .unwrap()
            .read_to_end(&mut right_bytes)
            .unwrap();
        assert_eq!(left_bytes, right_bytes);
    }
    for root in [left_root, right_root] {
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn fab_handoff_cross_root_inspection_explains_source_revisions_and_named_member_measurements() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let left = cli_path_workspace();
    let right = cli_path_workspace();
    let project = left.join("parity-inspection-left.etch");
    let (left_zip, right_zip) =
        fab_handoff_cross_root_pair(&project, &right.join("parity-inspection-right.etch"));
    let reviewed = Engine::new(project, None)
        .call(
            "inspect",
            json!({"view":"fabrication_bundle",
        "bundle":left_zip,"other_bundle":right_zip}),
        )
        .unwrap();
    let left_source = &reviewed["source_packages"]["left"];
    assert_eq!(left_source["revision"], 1);
    assert_eq!(left_source, &reviewed["source_packages"]["right"]);
    assert_eq!(left_source["board_sha256"].as_str().unwrap().len(), 64);
    let mut archive = zip::ZipArchive::new(std::fs::File::open(left_zip).unwrap()).unwrap();
    let mut copper = Vec::new();
    archive
        .by_name("copper-top.gbr")
        .unwrap()
        .read_to_end(&mut copper)
        .unwrap();
    let members = reviewed["member_checksums"].as_array().unwrap();
    let entry = members
        .iter()
        .find(|member| member["member"] == "copper-top.gbr")
        .unwrap();
    assert_eq!(entry["left_bytes"], copper.len());
    assert_eq!(entry["left_bytes"], entry["right_bytes"]);
    assert_eq!(entry["left"], format!("{:x}", Sha256::digest(copper)));
    assert_eq!(entry["left"], entry["right"]);
    assert_eq!(entry["changed"], false);
    std::fs::remove_dir_all(left).unwrap();
    std::fs::remove_dir_all(right).unwrap();
}

#[test]
fn fab_handoff_cross_root_boundary_names_only_the_changed_member_and_preserves_both_projects() {
    use serde_json::json;
    let left = cli_path_workspace();
    let right = cli_path_workspace();
    let project = left.join("boundary-left.etch");
    let other = right.join("boundary-right.etch");
    let (left_zip, right_zip) = fab_handoff_cross_root_pair(&project, &other);
    let before = std::fs::read(&project).unwrap();
    let other_before = std::fs::read(&other).unwrap();
    let replaced = right.join("changed-member.zip");
    let changed_file = "outline.gbr";
    fab_handoff_copy_bundle_with_edit(right_zip.as_ref(), &replaced, |name, mut bytes| {
        if name == changed_file {
            bytes.extend_from_slice(b"\n");
        }
        Some(bytes)
    });
    let report = Engine::new(&project, None)
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle","bundle":left_zip,"other_bundle":replaced
            }),
        )
        .unwrap();
    let changed: Vec<_> = report["member_checksums"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["changed"] == true)
        .collect();
    assert_eq!(report["exact_member_parity"], false);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["member"], changed_file);
    assert_ne!(changed[0]["left"], changed[0]["right"]);
    assert_eq!(report["manifest_checksums"]["changed"], false);
    let encoded = serde_json::to_string(&report).unwrap();
    assert!(!encoded.contains(left.to_str().unwrap()));
    assert!(!encoded.contains(right.to_str().unwrap()));
    assert_eq!(std::fs::read(project).unwrap(), before);
    assert_eq!(std::fs::read(other).unwrap(), other_before);
    std::fs::remove_dir_all(left).unwrap();
    std::fs::remove_dir_all(right).unwrap();
}

#[test]
fn fab_handoff_cross_root_evidence_replays_exact_parity_from_two_local_archive_identities() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let left = cli_path_workspace();
    let right = cli_path_workspace();
    let offline = cli_path_workspace();
    let left_project = left.join("portable-left.etch");
    let (left_zip, right_zip) =
        fab_handoff_cross_root_pair(&left_project, &right.join("portable-right.etch"));
    let result = Engine::new(left_project, None)
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle","bundle":left_zip,"other_bundle":right_zip,
                "fabrication_comparison_evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("fabrication-parity.zip");
    std::fs::copy(
        result["fabrication_comparison_evidence"].as_str().unwrap(),
        &copied,
    )
    .unwrap();
    std::fs::remove_dir_all(left).unwrap();
    std::fs::remove_dir_all(right).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    for key in ["bundle", "other_bundle"] {
        let name = request[key].as_str().unwrap().to_owned();
        let path = offline.join(&name);
        let bytes = member(&name);
        assert_eq!(
            manifest["members"][&name],
            format!("{:x}", Sha256::digest(&bytes))
        );
        std::fs::write(&path, bytes).unwrap();
        request[key] = json!(path);
    }
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["sources"], recorded["source_packages"]);
    assert_eq!(manifest["sources"]["left"]["revision"], 1);
    assert_eq!(manifest["sources"]["right"]["revision"], 1);
    let replay = Engine::new(offline.join("archive-only.etch"), None)
        .call("inspect", request)
        .unwrap();
    assert_eq!(replay, recorded);
    assert_eq!(replay["exact_member_parity"], true);
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_numeric_upgrade_fixture(path: &std::path::Path, include_newest: bool) -> String {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_01.json")).unwrap();
    let edits: Vec<_> = fixture["initial"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edit| {
            include_newest || edit["op"] != "footprint" || edit["revision"] != fixture["newest"]
        })
        .collect();
    assert_eq!(
        Engine::new(path, None)
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
    fixture["part"].as_str().unwrap().to_owned()
}

#[test]
fn library_numeric_revision_fixture_round_trips_catalog_footprints() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("numeric-source.etch");
    let part = library_numeric_upgrade_fixture(&path, true);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let stored = &board.custom[&part];
    assert_eq!(stored.keys().copied().collect::<Vec<_>>(), [2, 10, 11]);
    let current = &board.components["J2"];
    assert_eq!(current.library_revision, 10);
    assert_eq!(current.part, part);
    assert_eq!(current.at, [5000, 8000]);
    assert_eq!(stored[&10].pads["TX"].diameter, 1600);
    assert_eq!(stored[&11].pads["TX"].diameter, 1700);
    assert_eq!(stored[&2].pads["TX"].diameter, 1500);
    for footprint in stored.values() {
        assert_eq!(
            footprint
                .pads
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["GND", "RX", "TX"]
        );
        assert_eq!(json!(footprint.pads["GND"].a), json!([0, 5080]));
        assert_eq!(footprint.pads["GND"].drill, Some(900));
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_upgrade_preview_defaults_to_highest_numeric_newer_revision() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("numeric-default.etch");
    let part = library_numeric_upgrade_fixture(&path, true);
    let engine = Engine::new(&path, None);
    let automatic = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade","revision":1,
        "footprint_upgrade_preview":{"part":part}}),
        )
        .unwrap();
    assert_eq!(automatic["available_revisions"], json!([2, 10, 11]));
    assert_eq!(automatic["current_revisions"], json!([10]));
    assert_eq!(automatic["candidate_revision"], 11);
    assert_eq!(automatic["instances"][0]["reference"], "J2");
    assert_eq!(automatic["instances"][0]["current_revision"], 10);
    let explicit = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade","revision":1,
        "footprint_upgrade_preview":{"part":part,"candidate_revision":2}}),
        )
        .unwrap();
    assert_eq!(explicit["candidate_revision"], 2);
    assert_eq!(explicit["instances"][0]["current_revision"], 10);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_numeric_upgrade_inspection_explains_selection_and_measured_pad_change() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("numeric-explanation.etch");
    let part = library_numeric_upgrade_fixture(&path, true);
    let before = std::fs::read(&path).unwrap();
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"footprint_upgrade","revision":1,
        "footprint_upgrade_preview":{"part":part}}),
        )
        .unwrap();
    assert_eq!(
        report["selection"],
        json!({
            "rule":"greatest_numeric_revision_above_all_placed_revisions",
            "project_revision":1,"part":part,"current_revisions":[10],"candidate_revision":11
        })
    );
    let pads = report["instances"][0]["changed_geometry"]
        .as_array()
        .unwrap();
    let tx = pads.iter().find(|row| row["pad"] == "J2.TX").unwrap();
    assert_eq!(tx["current"]["diameter_um"], 1600);
    assert_eq!(tx["candidate"]["diameter_um"], 1700);
    assert_eq!(tx["current"]["a"], json!([5000, 8000]));
    assert_eq!(tx["candidate"]["a"], tx["current"]["a"]);
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_numeric_upgrade_without_revision_eleven_never_selects_older_revision_two() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("numeric-no-newer.etch");
    let part = library_numeric_upgrade_fixture(&path, false);
    let before = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let preview = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade","revision":1,
        "footprint_upgrade_preview":{"part":part}}),
        )
        .unwrap();
    assert_eq!(preview["available_revisions"], json!([2, 10]));
    assert_eq!(preview["current_revisions"], json!([10]));
    assert!(preview["candidate_revision"].is_null());
    assert_eq!(preview["instances"], json!([]));
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_numeric_revision_evidence_replays_the_same_saved_candidate_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let source = workspace.join("footprint-upgrade-evidence.etch");
    let part = library_numeric_upgrade_fixture(&source, true);
    let engine = Engine::new(&source, None);
    let report = engine
        .call(
            "inspect",
            json!({
                "view":"footprint_upgrade","revision":1,
                "footprint_upgrade_preview":{"part":part},"footprint_upgrade_evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("portable-footprint-upgrade.zip");
    std::fs::copy(
        report["footprint_upgrade_evidence"].as_str().unwrap(),
        &copied,
    )
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["footprint_upgrade_preview"]["part"], part);
    assert!(request.get("footprint_upgrade_evidence").is_none());
    let project = offline.join("project.etch");
    std::fs::write(&project, member("project.etch")).unwrap();
    let replay = Engine::new(&project, None)
        .call("inspect", request)
        .unwrap();
    assert_eq!(original["candidate_revision"], 11);
    assert_eq!(replay["candidate_revision"], 11);
    assert_eq!(replay["available_revisions"], json!([2, 10, 11]));
    assert_eq!(replay["instance_count"], original["instance_count"]);
    for field in [
        "reference",
        "current_revision",
        "candidate_revision",
        "candidate_contacts",
        "changed_geometry",
    ] {
        assert_eq!(
            replay["instances"][0][field],
            original["instances"][0][field]
        );
    }
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_scoped_upgrade_fixture(path: &std::path::Path) -> serde_json::Value {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_02.json")).unwrap();
    let result = Engine::new(path, None)
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    assert_eq!(result["revision"], 1);
    fixture
}

#[test]
fn library_variant_upgrade_fixture_round_trips_qfn_pads_and_both_population_options() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("variant-upgrade-fixture.etch");
    let fixture = library_scoped_upgrade_fixture(&path);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    for id in ["U1", "U2", "U3"] {
        let component = &board.components[id];
        assert_eq!(json!(component.part), expected["part"]);
        assert_eq!(
            json!(component.library_revision),
            expected["current_revision"]
        );
        assert_eq!(json!(component.at), expected["origins_um"][id]);
        assert_eq!(
            component.pads.len(),
            expected["pad_count"].as_u64().unwrap() as usize
        );
        assert_eq!(
            json!(component.pads["1"].diameter),
            expected["installed_pad_diameter_um"]
        );
    }
    let engine = Engine::new(&path, None);
    let inspected = engine
        .call("inspect", json!({"view":"assembly","revision":1}))
        .unwrap();
    assert_eq!(inspected["variants"]["prototype"], json!({"U2":false}));
    assert_eq!(inspected["variants"]["production"], json!({"U2":true}));
    let upgraded = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade","revision":1,
        "footprint_upgrade_preview":{"part":"QFN-32","candidate_revision":4}}),
        )
        .unwrap();
    assert_eq!(
        upgraded["candidate_revision"],
        expected["candidate_revision"]
    );
    assert_eq!(
        upgraded["instances"][0]["candidate_contacts"]["1"]["diameter_um"],
        expected["candidate_pad_diameter_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_upgrade_preview_limits_impacts_to_populated_instances_of_the_selected_variant() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("scoped-upgrade.etch");
    library_scoped_upgrade_fixture(&path);
    let report=Engine::new(&path,None).call("inspect",json!({"view":"footprint_upgrade","revision":1,
        "variant":"prototype","footprint_upgrade_preview":{"part":"QFN-32","candidate_revision":4}})).unwrap();
    assert_eq!(report["variant"], "prototype");
    let instances = report["instances"].as_array().unwrap();
    let affected: Vec<_> = instances
        .iter()
        .map(|row| row["reference"].as_str().unwrap())
        .collect();
    assert_eq!(affected, ["U1", "U3"]);
    let excluded = &report["excluded_instances"][0];
    assert_eq!(excluded["reference"], "U2");
    assert_eq!(excluded["decision"], "dnp_in_selected_variant");
    assert_eq!(excluded["current_revision"], 3);
    assert_eq!(report["candidate_revision"], 4);
    assert_eq!(report["project_modified"], false);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_scoped_upgrade_inspection_explains_variant_eligibility_and_measured_contacts() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("scoped-explanation.etch");
    let fixture = library_scoped_upgrade_fixture(&path);
    let report=Engine::new(&path,None).call("inspect",json!({"view":"footprint_upgrade","revision":1,
        "variant":"prototype","footprint_upgrade_preview":{"part":"QFN-32","candidate_revision":4}})).unwrap();
    for instance in report["instances"].as_array().unwrap() {
        assert_eq!(
            instance["eligibility"],
            json!({"eligible":true,"source_revision":1,"rule":"populated_in_selected_variant"})
        );
        let reference = instance["reference"].as_str().unwrap();
        assert_eq!(
            instance["origin_um"],
            fixture["expected"]["origins_um"][reference]
        );
        assert_eq!(instance["changed_contacts"], json!(["1"]));
        let changed = &instance["changed_geometry"][0];
        assert_eq!(changed["pad"], format!("{reference}.1"));
        assert_eq!(changed["current"]["diameter_um"], 300);
        assert_eq!(changed["candidate"]["diameter_um"], 340);
    }
    let excluded = &report["excluded_instances"][0];
    assert_eq!(excluded["reference"], "U2");
    assert_eq!(excluded["source_revision"], 1);
    assert_eq!(excluded["eligible"], false);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_scoped_upgrade_only_changes_u2_eligibility_between_saved_variants() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("variant-scope-boundary.etch");
    library_scoped_upgrade_fixture(&path);
    let saved = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let inspect = |variant| {
        engine
            .call(
                "inspect",
                json!({"view":"footprint_upgrade","revision":1,
        "variant":variant,"footprint_upgrade_preview":{"part":"QFN-32","candidate_revision":4}}),
            )
            .unwrap()
    };
    let prototype = inspect("prototype");
    let production = inspect("production");
    assert_eq!(prototype["excluded_instances"][0]["reference"], "U2");
    assert_eq!(production["excluded_instances"], json!([]));
    let all = production["instances"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[1]["reference"], "U2");
    assert_eq!(all[1]["eligibility"]["eligible"], true);
    assert_eq!(all[1]["changed_geometry"][0]["pad"], "U2.1");
    assert_eq!(prototype["instances"][0], all[0]);
    assert_eq!(prototype["instances"][1], all[2]);
    assert_eq!(inspect("prototype"), prototype);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_scoped_upgrade_evidence_replays_variant_and_exact_local_inputs_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("scoped-upgrade-evidence.etch");
    library_scoped_upgrade_fixture(&path);
    let report=Engine::new(&path,None).call("inspect",json!({
        "view":"footprint_upgrade","revision":1,"variant":"prototype",
        "footprint_upgrade_preview":{"part":"QFN-32","candidate_revision":4},"footprint_upgrade_evidence":true
    })).unwrap();
    let copied = offline.join("variant-upgrade-proof.zip");
    std::fs::copy(
        report["footprint_upgrade_evidence"].as_str().unwrap(),
        &copied,
    )
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["variant"], "prototype");
    assert_eq!(
        request["footprint_upgrade_preview"],
        json!({"part":"QFN-32","candidate_revision":4})
    );
    let relocated = offline.join("project.etch");
    std::fs::write(&relocated, member("project.etch")).unwrap();
    let replayed = Engine::new(relocated, None)
        .call("inspect", request)
        .unwrap();
    assert_eq!(replayed["available_revisions"], json!([3, 4]));
    assert_eq!(replayed["current_revisions"], json!([3]));
    assert_eq!(replayed["excluded_instances"][0]["reference"], "U2");
    assert_eq!(
        replayed["excluded_instances"][0]["decision"],
        "dnp_in_selected_variant"
    );
    assert_eq!(
        replayed["excluded_instances"][0]["source_revision"],
        manifest["replay_revision"]
    );
    assert_eq!(replayed["instance_count"], 2);
    for index in 0..2 {
        for field in ["reference", "candidate_revision", "changed_geometry"] {
            assert_eq!(
                replayed["instances"][index][field],
                recorded["instances"][index][field]
            );
        }
        assert_eq!(
            replayed["instances"][index]["eligibility"]["source_revision"],
            manifest["replay_revision"]
        );
    }
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_package_fork_fixture(
    workspace: &std::path::Path,
) -> (serde_json::Value, std::path::PathBuf) {
    use serde_json::{Value, json};

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_05.json")).unwrap();
    let catalog_path = workspace.join("library-05.catalog.json");
    for revision in fixture["revisions"].as_array().unwrap() {
        let number = revision["key"]["revision"].as_u64().unwrap();
        let path = workspace.join(format!("library-05-source-{number}.etch"));
        let engine = Engine::new(&path, None)
            .with_catalogs(vec![catalog_path.clone()])
            .unwrap();
        engine
            .call("apply", json!({"revision":0,"edits":revision["edits"]}))
            .unwrap();
        let mut metadata = fixture["metadata"].clone();
        if number == 1 {
            metadata["sources"] = json!([{"document":"original-package.pdf","revision":"A"}]);
        }
        engine
            .call(
                "library",
                json!({"action":"publish","catalog":0,"revision":1,
            "component":"J1","key":revision["key"],"metadata":metadata}),
            )
            .unwrap();
    }

    (fixture, catalog_path)
}

#[test]
fn library_package_fork_fixture_round_trips_keys_provenance_and_measured_geometry() {
    use etchline::library::{Catalog, Key};
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, catalog_path) = library_package_fork_fixture(&workspace);
    let catalog = Catalog::open(&catalog_path).unwrap();
    for revision in fixture["revisions"].as_array().unwrap() {
        let key: Key = serde_json::from_value(revision["key"].clone()).unwrap();
        let part = catalog.get(&key).unwrap();
        let side = if key.revision == 1 { "source" } else { "fork" };
        assert_eq!(part.key, key);
        assert_eq!(part.metadata.package, fixture["package"].as_str().unwrap());
        if key.revision == 1 {
            assert_eq!(part.metadata.sources[0].document, "original-package.pdf");
            assert_eq!(part.metadata.sources[0].revision.as_deref(), Some("A"));
        } else {
            assert_eq!(
                part.metadata.sources[0].document,
                "library:etchline-ref:USB-C-16P"
            );
            assert_eq!(part.metadata.sources[0].revision.as_deref(), Some("1"));
        }
        assert_eq!(part.footprint.pads.len(), 16);
        assert_eq!(
            part.footprint.pads.keys().cloned().collect::<Vec<_>>(),
            fixture["expected"]["pad_ids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        );
        let pitch = fixture["expected"][side]["pitch_um"].as_i64().unwrap() as i32;
        let row = fixture["expected"][side]["row_spacing_um"]
            .as_i64()
            .unwrap() as i32;
        for index in 0..8 {
            for (prefix, y) in [("A", 0), ("B", row)] {
                let pad = &part.footprint.pads[&format!("{prefix}{}", index + 1)];
                assert_eq!(pad.a, [index * pitch, y]);
                assert_eq!(
                    pad.diameter,
                    fixture["expected"]["pad_diameter_um"].as_i64().unwrap() as i32
                );
                assert_eq!(
                    pad.drill,
                    Some(fixture["expected"]["drill_um"].as_i64().unwrap() as i32)
                );
            }
        }
        let encoded = serde_json::to_value(part).unwrap();
        assert_eq!(encoded["key"], fixture["expected"][side]["key"]);
    }

    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(workspace.join("library-05-source-2.etch")).unwrap())
            .unwrap();
    let outline = project
        .board(project.head())
        .unwrap()
        .outline
        .as_ref()
        .unwrap();
    assert_eq!(
        json!([outline.min, outline.max]),
        fixture["expected"]["outline_fork_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pin_alias_fixture_round_trips_native_dimensions_labels_and_pad_ids() {
    use etchline::library::{Catalog, Key};
    use serde_json::{Value, json};

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_03.json")).unwrap();
    let workspace = cli_path_workspace();
    let mut published = Vec::new();
    for revision in fixture["revisions"].as_array().unwrap() {
        let path = workspace.join(format!(
            "library-03-source-{}.etch",
            revision["key"]["revision"]
        ));
        let catalog_path = workspace.join("library-03-catalog.json");
        let engine = Engine::new(&path, None)
            .with_catalogs(vec![catalog_path.clone()])
            .unwrap();
        engine
            .call("apply", json!({"revision":0,"edits":revision["edits"]}))
            .unwrap();
        engine
            .call(
                "library",
                json!({
                    "action":"publish", "catalog":0, "revision":1, "component":"J2",
                    "key":revision["key"], "metadata":fixture["metadata"]
                }),
            )
            .unwrap();
        published.push(catalog_path);
    }
    let catalog = Catalog::open(&published[0]).unwrap();
    for revision in fixture["revisions"].as_array().unwrap() {
        let key: Key = serde_json::from_value(revision["key"].clone()).unwrap();
        let part = catalog.get(&key).unwrap();
        let expected = &fixture["expected"];
        assert_eq!(part.footprint.id, "LIBRARY-03");
        assert_eq!(part.footprint.revision, key.revision);
        assert_eq!(
            part.footprint.pads.keys().cloned().collect::<Vec<_>>(),
            if key.revision == 1 {
                vec!["GND".to_owned(), "VCC".to_owned()]
            } else {
                vec!["GND".to_owned(), "VDD".to_owned()]
            }
        );
        for pad_id in part.footprint.pads.keys() {
            let pad = &part.footprint.pads[pad_id];
            assert_eq!(json!(pad.a), expected["terminals"][pad_id]["center_um"]);
            assert_eq!(
                pad.diameter,
                expected["pad_diameter_um"].as_i64().unwrap() as i32
            );
            assert_eq!(
                pad.drill,
                Some(expected["drill_um"].as_i64().unwrap() as i32)
            );
        }
        let encoded = serde_json::to_value(part).unwrap();
        let mut labels: Vec<_> = encoded["symbol"]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pin| pin["label"].as_str().unwrap())
            .collect();
        labels.sort_unstable();
        assert_eq!(
            labels,
            if key.revision == 1 {
                vec!["GND", "VCC"]
            } else {
                vec!["GND", "VDD"]
            }
        );
    }
    let source: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(workspace.join("library-03-source-1.etch")).unwrap())
            .unwrap();
    let outline = source
        .board(source.head())
        .unwrap()
        .outline
        .as_ref()
        .unwrap();
    assert_eq!(
        json!([outline.min, outline.max]),
        fixture["expected"]["outline_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

fn library_pin_alias_fixture(
    workspace: &std::path::Path,
    ambiguous: bool,
) -> (serde_json::Value, std::path::PathBuf, std::path::PathBuf) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_03.json")).unwrap();
    let catalog = workspace.join("pin-alias.catalog.json");
    for source in fixture["revisions"].as_array().unwrap() {
        let revision = source["key"]["revision"].as_u64().unwrap();
        let mut edits = source["edits"].as_array().unwrap().clone();
        if ambiguous && revision == 2 {
            edits[1]["pads"]["VDD_AUX"] = json!({"at":[0,5.08],"diameter":1.6,"drill":0.9});
            edits[3]["pins"].as_array_mut().unwrap().push(json!({
                "number":"VDD_AUX","label":"VDD","pad":"VDD_AUX","at":[-48,48],"kind":"passive"
            }));
        }
        let source_project = workspace.join(format!("alias-source-{revision}.etch"));
        let publisher = Engine::new(source_project, None)
            .with_catalogs(vec![catalog.clone()])
            .unwrap();
        publisher
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap();
        publisher
            .call(
                "library",
                json!({"action":"publish","catalog":0,"revision":1,
            "component":"J2","key":source["key"],"metadata":fixture["metadata"]}),
            )
            .unwrap();
    }
    let project = workspace.join("alias-design.etch");
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[30,20]},
                {"op":"use_part","part":"etchline-ref:LIBRARY-03","library_revision":1,"catalog":0},
                {"op":"use_part","part":"etchline-ref:LIBRARY-03","library_revision":2,"catalog":0},
                {"op":"place","id":"J2","part":"etchline-ref:LIBRARY-03","library_revision":1,
                    "at":[5,8],"rotation":0,"side":"top"},
                {"op":"connect","net":"VCC_RAIL","pads":["J2.VCC"]},
                {"op":"connect","net":"RETURN","pads":["J2.GND"]}
            ]}),
        )
        .unwrap();
    (fixture, project, catalog)
}

#[test]
fn library_pin_alias_upgrade_preserves_two_net_memberships_and_pad_ids() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, catalog) = library_pin_alias_fixture(&workspace, false);
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![catalog])
        .unwrap();
    let result = engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{
                "op":"upgrade_part","reference":"J2","from":fixture["revisions"][0]["key"],
                "target":fixture["revisions"][1]["key"],"pin_map":fixture["expected"]["mapping"]
            }]}),
        )
        .unwrap();
    assert_eq!(result["revision"], 2);
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    let after = saved.board(2).unwrap();
    assert_eq!(after.components["J2"].library_revision, 2);
    assert_eq!(
        after.components["J2"]
            .pads
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["GND", "VDD"]
    );
    assert_eq!(json!(after.nets["VCC_RAIL"]), json!(["J2.VDD"]));
    assert_eq!(json!(after.nets["RETURN"]), json!(["J2.GND"]));
    assert_eq!(
        saved.board(1).unwrap().pad("J2.VCC").unwrap().a,
        after.pad("J2.VDD").unwrap().a
    );
    assert_eq!(after.pad("J2.GND").unwrap().diameter, 1600);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pin_alias_inspection_explains_both_native_ids_and_the_preserved_nets() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (_, project, _) = library_pin_alias_fixture(&workspace, false);
    let saved = std::fs::read(&project).unwrap();
    let report = Engine::new(&project, None)
        .call(
            "inspect",
            json!({
                "view":"pin_remap","revision":1,"pin_remap_preview":{"reference":"J2",
                    "candidate_revision":2,"pad_remap":{"VCC":"VDD","GND":"GND"}}
            }),
        )
        .unwrap();
    let rows = report["mappings"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["current_pad_id"], "J2.GND");
    assert_eq!(rows[0]["candidate_pad_id"], "J2.GND");
    assert_eq!(rows[0]["nets"], json!(["RETURN"]));
    assert_eq!(rows[1]["current_pad_id"], "J2.VCC");
    assert_eq!(rows[1]["candidate_pad_id"], "J2.VDD");
    assert_eq!(rows[1]["nets"], json!(["VCC_RAIL"]));
    assert_eq!(rows[1]["current_um"], rows[1]["candidate_um"]);
    assert_eq!(
        rows[1]["rule"],
        "mapped_target_cannot_combine_distinct_nets"
    );
    assert_eq!(rows[1]["candidate_diameter_um"], 1600);
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pin_alias_with_two_vdd_contacts_requires_explicit_selection_without_mutation() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (_, project, _) = library_pin_alias_fixture(&workspace, true);
    let saved = std::fs::read(&project).unwrap();
    let engine = Engine::new(&project, None);
    let request = json!({"view":"pin_remap","revision":1,"pin_remap_preview":{
        "reference":"J2","candidate_revision":2,"pin_aliases":{"VCC":"VDD","GND":"GND"}
    }});
    let error = engine
        .call("inspect", request.clone())
        .unwrap_err()
        .to_string();
    assert!(error.contains("VCC -> VDD"), "{error}");
    assert!(error.contains("VDD, VDD_AUX"), "{error}");
    let mut resolved = request;
    resolved["pin_remap_preview"]["pad_remap"] = json!({"VCC":"VDD"});
    let report = engine.call("inspect", resolved).unwrap();
    assert_eq!(report["mappings"][1]["candidate_pad_id"], "J2.VDD");
    assert_eq!(report["mappings"][1]["nets"], json!(["VCC_RAIL"]));
    assert_eq!(report["preserved_net_assignments"], true);
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pin_alias_evidence_replays_saved_net_memberships_without_the_catalog_file() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let (_, project, _) = library_pin_alias_fixture(&workspace, false);
    let report = Engine::new(&project, None)
        .call(
            "inspect",
            json!({
                "view":"pin_remap","revision":1,"pin_remap_preview":{
                    "reference":"J2","candidate_revision":2,"pin_aliases":{"VCC":"VDD","GND":"GND"}
                },"pin_remap_evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("pin-alias-proof.zip");
    std::fs::copy(report["pin_remap_evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(
        request["pin_remap_preview"]["pin_aliases"],
        json!({"VCC":"VDD","GND":"GND"})
    );
    let replay = offline.join("project.etch");
    std::fs::write(&replay, member("project.etch")).unwrap();
    let inspected = Engine::new(replay, None).call("inspect", request).unwrap();
    assert_eq!(inspected["mappings"], recorded["mappings"]);
    assert_eq!(inspected["mappings"][1]["candidate_pad_id"], "J2.VDD");
    assert_eq!(inspected["mappings"][1]["nets"], json!(["VCC_RAIL"]));
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_pack_conflict_fixture(
    workspace: &std::path::Path,
) -> (
    serde_json::Value,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_04.json")).unwrap();
    let source = |name: &str| {
        let project = workspace.join(format!("{name}.etch"));
        let catalog = workspace.join(format!("{name}.catalog.json"));
        let engine = Engine::new(&project, None)
            .with_catalogs(vec![catalog.clone()])
            .unwrap();
        let record = &fixture[name];
        engine
            .call("apply", json!({"revision":0,"edits":record["initial"]}))
            .unwrap();
        engine
            .call(
                "library",
                json!({"action":"publish","catalog":0,"revision":1,
            "component":"J1","key":fixture["key"],"metadata":{"package":"Connector",
                "sources":[record["source"]],"verification":"source_checked"}}),
            )
            .unwrap();
        (engine, project, catalog)
    };
    let (_, local_project, local_catalog) = source("local");
    let (incoming, _, _) = source("incoming");
    let pack = workspace.join("incoming.pack.zip");
    incoming
        .call(
            "library",
            json!({"action":"export_pack","catalog":0,
        "path":pack,"parts":[fixture["key"]]}),
        )
        .unwrap();
    (fixture, local_project, local_catalog, pack)
}

#[test]
fn library_duplicate_part_fixture_round_trips_two_sources_under_one_immutable_key() {
    use etchline::library::Catalog;
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, local, pack) = library_pack_conflict_fixture(&workspace);
    let local_catalog = Catalog::open(&local).unwrap();
    let incoming = Catalog::read_pack(&pack).unwrap();
    for (role, catalog) in [("local", &local_catalog), ("incoming", &incoming)] {
        let record = &catalog.parts()[0];
        assert_eq!(json!(record.key), fixture["key"]);
        assert_eq!(
            record.footprint.pads.len(),
            fixture[role]["expected_pads"].as_u64().unwrap() as usize
        );
        assert_eq!(json!(record.metadata.sources[0]), fixture[role]["source"]);
        assert_eq!(record.footprint.pads["1"].diameter, 1100);
        assert_eq!(record.footprint.pads["1"].drill, Some(500));
    }
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    assert_eq!(project.board(1).unwrap().components["J1"].pads.len(), 2);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_duplicate_part_import_reports_both_source_records_and_refuses_overwrite() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, local, incoming) = library_pack_conflict_fixture(&workspace);
    let saved = std::fs::read(&project).unwrap();
    let stored = std::fs::read(&local).unwrap();
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![local.clone()])
        .unwrap();
    let review = engine
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":incoming,"preview":true}),
        )
        .unwrap();
    assert_eq!(review["added"], 0);
    assert_eq!(review["plan"]["part_conflicts"], json!([fixture["key"]]));
    let conflict = &review["part_conflict_details"][0];
    assert_eq!(conflict["key"], fixture["key"]);
    for source in ["local", "incoming"] {
        assert_eq!(
            conflict[source]["sources"],
            json!([fixture[source]["source"]])
        );
        assert_eq!(
            conflict[source]["pad_count"],
            fixture[source]["expected_pads"]
        );
    }
    let rejected = engine
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":incoming}),
        )
        .unwrap_err();
    assert!(rejected.to_string().contains("revision conflict"));
    assert_eq!(std::fs::read(local).unwrap(), stored);
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_duplicate_part_import_inspection_explains_key_and_measured_contact_difference() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, local, incoming) = library_pack_conflict_fixture(&workspace);
    let engine = Engine::new(project, None)
        .with_catalogs(vec![local])
        .unwrap();
    let review = engine
        .call(
            "library",
            json!({"action":"import_pack","catalog":0,"path":incoming,"preview":true}),
        )
        .unwrap();
    let conflict = &review["part_conflict_details"][0];
    assert_eq!(conflict["key"], fixture["key"]);
    assert_eq!(conflict["rule"], "immutable_key_requires_identical_content");
    assert_eq!(conflict["local"]["pad_count"], 2);
    assert_eq!(conflict["incoming"]["pad_count"], 3);
    assert!(conflict["local"]["pads"].get("3").is_none());
    assert_eq!(
        conflict["incoming"]["pads"]["3"],
        json!({"at_um":[4000,0],"diameter_um":1100,"drill_um":500})
    );
    assert_ne!(
        conflict["local"]["record_sha256"],
        conflict["incoming"]["record_sha256"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_duplicate_part_review_keeps_local_and_preserves_incoming_evidence_and_saved_bytes() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, local, incoming) = library_pack_conflict_fixture(&workspace);
    let saved_project = std::fs::read(&project).unwrap();
    let saved_library = std::fs::read(&local).unwrap();
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![local.clone()])
        .unwrap();
    let mut request = json!({"action":"import_pack","catalog":0,"path":incoming,"preview":true});
    let original = engine.call("library", request.clone()).unwrap();
    let conflict = &original["part_conflict_details"][0];
    let choice = json!({"key":fixture["key"],"local_sha256":conflict["local"]["record_sha256"],
        "incoming_sha256":conflict["incoming"]["record_sha256"]});
    request["keep_local"] = choice.clone();
    let reviewed = engine.call("library", request.clone()).unwrap();
    assert_eq!(
        reviewed["decision"],
        json!({"selected":"local","retained":choice})
    );
    assert_eq!(
        reviewed["part_conflict_details"],
        original["part_conflict_details"]
    );
    assert_eq!(
        reviewed["part_conflict_details"][0]["incoming"]["pad_count"],
        3
    );
    request["keep_local"]["incoming_sha256"] = json!(conflict["local"]["record_sha256"]);
    let stale = engine.call("library", request).unwrap_err();
    assert!(
        stale
            .to_string()
            .contains("current reviewed record identities")
    );
    assert_eq!(std::fs::read(project).unwrap(), saved_project);
    assert_eq!(std::fs::read(local).unwrap(), saved_library);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_duplicate_part_evidence_replays_both_source_records_and_local_choice_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let (fixture, project, local, incoming) = library_pack_conflict_fixture(&workspace);
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![local])
        .unwrap();
    let mut request = json!({"action":"import_pack","catalog":0,"path":incoming,"preview":true});
    let baseline = engine.call("library", request.clone()).unwrap();
    let conflict = &baseline["part_conflict_details"][0];
    request["keep_local"] = json!({"key":fixture["key"],"local_sha256": conflict["local"]["record_sha256"],
        "incoming_sha256":conflict["incoming"]["record_sha256"]});
    request["review_evidence"] = json!(true);
    let evidence = engine.call("library", request).unwrap();
    let copied = offline.join("portable-library-import.zip");
    std::fs::copy(evidence["review_evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    let project = offline.join("project.etch");
    std::fs::write(&project, member("project.etch")).unwrap();
    let catalog = offline.join("local.catalog.json");
    let catalog_bytes = member("local.catalog.json");
    assert_eq!(
        manifest["catalog_sha256"],
        format!("{:x}", Sha256::digest(&catalog_bytes))
    );
    std::fs::write(&catalog, &catalog_bytes).unwrap();
    let incoming = offline.join("incoming.zip");
    let pack_bytes = member("incoming.zip");
    assert_eq!(
        manifest["pack_sha256"],
        format!("{:x}", Sha256::digest(&pack_bytes))
    );
    std::fs::write(&incoming, pack_bytes).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    assert_eq!(request["path"], manifest["pack"]);
    request["path"] = json!(incoming);
    let source_catalog = Engine::new(project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    let replay = source_catalog.call("library", request).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(replay, recorded);
    assert_eq!(replay["decision"]["selected"], "local");
    assert_eq!(
        replay["part_conflict_details"][0]["incoming"]["pad_count"],
        3
    );
    assert_eq!(std::fs::read(catalog).unwrap(), catalog_bytes);
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn library_package_fork_evaluation_resolves_persisted_source_and_geometry_identity_offline() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, catalog) = library_package_fork_fixture(&workspace);
    let offline = cli_path_workspace();
    let relocated = offline.join("fork-catalog.json");
    std::fs::rename(catalog, &relocated).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let engine = Engine::new(offline.join("unused-project.etch"), None)
        .with_catalogs(vec![relocated])
        .unwrap();
    let report = engine
        .call(
            "library",
            json!({"action":"evaluate_fork","catalog":0,"key":fixture["fork_key"]}),
        )
        .unwrap();
    assert_eq!(report["key"], fixture["fork_key"]);
    assert_eq!(report["source_key"], fixture["source_key"]);
    assert_eq!(report["source_revision"], 1);
    assert_eq!(report["package"], fixture["package"]);
    assert_eq!(report["geometry_changed"], true);
    assert_eq!(report["geometry_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["source_geometry_sha256"].as_str().unwrap().len(), 64);
    assert_ne!(report["geometry_sha256"], report["source_geometry_sha256"]);
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn library_package_fork_inspection_names_authored_source_and_measures_both_pad_layouts() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, catalog) = library_package_fork_fixture(&workspace);
    let project = workspace.join("library-05-source-2.etch");
    let before = std::fs::read(&project).unwrap();
    let report = Engine::new(&project, None)
        .with_catalogs(vec![catalog])
        .unwrap()
        .call(
            "library",
            json!({"action":"evaluate_fork","catalog":0,"key":fixture["fork_key"]}),
        )
        .unwrap();
    assert_eq!(report["lineage_rule"], "saved_library_source_key");
    assert_eq!(
        report["source_reference"],
        json!({"document":"library:etchline-ref:USB-C-16P","revision":"1"})
    );
    assert_eq!(report["source_lifecycle"], "active");
    let changes = report["pad_changes"].as_array().unwrap();
    assert!(changes.iter().all(|row| row["pad"] != "A1"));
    let a2 = changes.iter().find(|row| row["pad"] == "A2").unwrap();
    assert_eq!(a2["source"]["at_um"], json!([500, 0]));
    assert_eq!(a2["fork"]["at_um"], json!([550, 0]));
    let b1 = changes.iter().find(|row| row["pad"] == "B1").unwrap();
    assert_eq!(b1["source"]["at_um"], json!([0, 1000]));
    assert_eq!(b1["fork"]["at_um"], json!([0, 1100]));
    assert_eq!(std::fs::read(project).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_package_fork_lineage_survives_unpublishing_the_source_package() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let archived = cli_path_workspace();
    let (fixture, catalog) = library_package_fork_fixture(&workspace);
    let project = workspace.join("library-05-source-2.etch");
    let before = std::fs::read(&project).unwrap();
    let archived_catalog = archived.join("saved-fork-catalog.json");
    std::fs::copy(&catalog, &archived_catalog).unwrap();
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![catalog])
        .unwrap();
    let search = json!({"queries":["etchline-ref:USB-C-16P"],"exact":true,"active_only":true});
    let old_search = engine.call("find", search.clone()).unwrap();
    assert_eq!(
        old_search["results"][0]["parts"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        engine
            .call(
                "library",
                json!({"action":"unpublish","catalog":0,
        "key":fixture["source_key"]})
            )
            .unwrap()["unpublished"],
        true
    );
    let new_search = engine.call("find", search).unwrap();
    assert_eq!(new_search["results"][0]["parts"], json!([]));
    let request = json!({"action":"evaluate_fork","catalog":0,"key":fixture["fork_key"]});
    let report = engine.call("library", request.clone()).unwrap();
    assert_eq!(report["source_lifecycle"], "obsolete");
    assert_eq!(report["source_key"], fixture["source_key"]);
    let recorded = Engine::new(archived.join("unused.etch"), None)
        .with_catalogs(vec![archived_catalog])
        .unwrap()
        .call("library", request)
        .unwrap();
    assert_eq!(recorded["source_lifecycle"], "active");
    for field in [
        "source_key",
        "source_revision",
        "source_geometry_sha256",
        "geometry_sha256",
        "pad_changes",
    ] {
        assert_eq!(recorded[field], report[field]);
    }
    assert_eq!(std::fs::read(project).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
    std::fs::remove_dir_all(archived).unwrap();
}

#[test]
fn library_package_fork_evidence_replays_source_identity_and_modified_geometry_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let (fixture, catalog) = library_package_fork_fixture(&workspace);
    let path = workspace.join("library-05-source-2.etch");
    let original = Engine::new(path, None)
        .with_catalogs(vec![catalog])
        .unwrap()
        .call(
            "library",
            json!({
                "action":"evaluate_fork","catalog":0,"key":fixture["fork_key"],"evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("fork-lineage-proof.zip");
    std::fs::copy(original["evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut data = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        data
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(manifest["source_key"], fixture["source_key"]);
    assert_eq!(manifest["fork_key"], fixture["fork_key"]);
    let catalog_bytes = member("fork.catalog.json");
    assert_eq!(
        manifest["catalog_sha256"],
        format!("{:x}", Sha256::digest(&catalog_bytes))
    );
    let local_catalog = offline.join("fork.catalog.json");
    let local_project = offline.join("project.etch");
    std::fs::write(&local_catalog, catalog_bytes).unwrap();
    std::fs::write(&local_project, member("project.etch")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let expected: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let replayed = Engine::new(local_project, None)
        .with_catalogs(vec![local_catalog])
        .unwrap()
        .call("library", request)
        .unwrap();
    assert_eq!(replayed, expected);
    assert_ne!(
        replayed["geometry_sha256"],
        replayed["source_geometry_sha256"]
    );
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_footprint_review_fixture(path: &std::path::Path) -> serde_json::Value {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_06.json")).unwrap();
    assert_eq!(
        Engine::new(path, None)
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    fixture
}

#[test]
fn library_profile_fixture_round_trips_authored_courtyard_and_pin_names() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("footprint-review-fixture.etch");
    let fixture = library_footprint_review_fixture(&path);
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = reopened.board(1).unwrap();
    let complete = &board.custom["review-complete"][&1];
    let incomplete = &board.custom["review-incomplete"][&1];
    let courtyard = complete.geometry.courtyard.as_ref().unwrap();
    assert_eq!(
        json!(courtyard.min),
        fixture["expected"]["courtyard_min_um"]
    );
    assert_eq!(
        json!(courtyard.max),
        fixture["expected"]["courtyard_max_um"]
    );
    assert!(incomplete.geometry.courtyard.is_none());
    assert_eq!(
        json!(board.pad("A1.1").unwrap().diameter),
        fixture["expected"]["pad_diameter_um"]
    );
    assert_eq!(
        json!(board.pad("B1.1").unwrap().diameter),
        fixture["expected"]["pad_diameter_um"]
    );
    let encoded = serde_json::to_value(board).unwrap();
    assert_eq!(
        encoded["schematic"]["custom"]["A1"]["pins"][0]["label"],
        "SIGNAL"
    );
    assert!(encoded["schematic"]["custom"].get("B1").is_none());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_footprint_review_profile_distinguishes_complete_and_incomplete_footprints() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("footprint-review.etch");
    let fixture = library_footprint_review_fixture(&path);
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"footprint_review","revision":1,
        "footprint_review_profile":fixture["profile"]}),
        )
        .unwrap();
    assert_eq!(report["passes"], false);
    assert_eq!(report["finding_count"], 2);
    assert_eq!(report["footprints"]["A1"]["passes"], true);
    assert_eq!(report["footprints"]["A1"]["findings"], json!([]));
    let incomplete = &report["footprints"]["B1"];
    assert_eq!(incomplete["part"], "review-incomplete");
    assert_eq!(incomplete["passes"], false);
    let failures = incomplete["findings"].as_array().unwrap();
    assert_eq!(failures[0]["code"], "missing_courtyard");
    assert_eq!(failures[1]["code"], "missing_pin_names");
    assert_eq!(failures[1]["pads"], json!(["1"]));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_profile_footprint_inspection_names_failed_checks_and_measured_inputs() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("footprint-profile-provenance.etch");
    let fixture = library_footprint_review_fixture(&path);
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"footprint_review","revision":1,
        "footprint_review_profile":fixture["profile"]}),
        )
        .unwrap();
    let good = &report["footprints"]["A1"];
    assert_eq!(
        good["measurements"]["courtyard"]["bounds_um"],
        json!({"min":[-1000,-1000],"max":[1000,1000]})
    );
    assert_eq!(good["measurements"]["pin_names"]["1"], json!(["SIGNAL"]));
    let bad = &report["footprints"]["B1"];
    assert_eq!(bad["source"]["project_revision"], 1);
    assert_eq!(bad["library_revision"], 1);
    assert_eq!(bad["measurements"]["pad_diameters_um"]["1"], 600);
    assert_eq!(bad["findings"][0]["path"], "footprints/B1/courtyard");
    assert_eq!(bad["findings"][0]["rule"], "require_courtyard");
    assert_eq!(bad["findings"][1]["path"], "footprints/B1/pin_names");
    assert_eq!(bad["findings"][1]["rule"], "require_pin_names");
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_disabling_courtyard_review_leaves_the_pin_name_finding_and_project_intact() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("footprint-profile-boundary.etch");
    let fixture = library_footprint_review_fixture(&path);
    let before = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let mut request = json!({"view":"footprint_review","revision":1,"footprint_review_profile":fixture["profile"]});
    let all = engine.call("inspect", request.clone()).unwrap();
    request["footprint_review_profile"]["require_courtyard"] = json!(false);
    let reduced = engine.call("inspect", request).unwrap();
    assert_eq!(all["finding_count"], 2);
    assert_eq!(reduced["finding_count"], 1);
    assert_eq!(
        reduced["footprints"]["B1"]["findings"],
        json!([all["footprints"]["B1"]["findings"][1]])
    );
    assert_eq!(
        reduced["footprints"]["B1"]["measurements"],
        all["footprints"]["B1"]["measurements"]
    );
    assert_eq!(reduced["footprints"]["A1"], all["footprints"]["A1"]);
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_footprint_review_evidence_replays_both_named_checks_and_native_measurements() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("footprint-review-evidence.etch");
    let fixture = library_footprint_review_fixture(&path);
    let report=Engine::new(&path,None).call("inspect",json!({
        "view":"footprint_review","revision":1,"footprint_review_profile":fixture["profile"],
        "footprint_review_evidence":true
    })).unwrap();
    let copied = offline.join("footprint-review-proof.zip");
    std::fs::copy(
        report["footprint_review_evidence"].as_str().unwrap(),
        &copied,
    )
    .unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut evidence = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        evidence
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(request["footprint_review_profile"], fixture["profile"]);
    let replay = offline.join("project.etch");
    std::fs::write(&replay, member("project.etch")).unwrap();
    let reviewed = Engine::new(replay, None).call("inspect", request).unwrap();
    assert_eq!(reviewed["finding_count"], 2);
    for reference in ["A1", "B1"] {
        let row = &reviewed["footprints"][reference];
        assert_eq!(
            row["source"]["project_revision"],
            manifest["replay_revision"]
        );
        for field in ["part", "library_revision", "measurements", "findings"] {
            assert_eq!(row[field], original["footprints"][reference][field]);
        }
    }
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_pack_sync_fixture(
    workspace: &std::path::Path,
) -> (
    serde_json::Value,
    std::path::PathBuf,
    [std::path::PathBuf; 2],
) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_07.json")).unwrap();
    let packs = ["before", "after"].map(|side| workspace.join(format!("{side}.zip")));
    for (index, side) in ["before", "after"].into_iter().enumerate() {
        let catalog = workspace.join(format!("{side}.json"));
        let mut keys = Vec::new();
        for record in fixture[side]["records"].as_array().unwrap() {
            let key = &record["key"];
            let source = workspace.join(format!("{side}-{}.etch", key["part"].as_str().unwrap()));
            let engine = Engine::new(source, None)
                .with_catalogs(vec![catalog.clone()])
                .unwrap();
            engine
                .call("apply", json!({"revision":0,"edits":record["edits"]}))
                .unwrap();
            engine
                .call(
                    "library",
                    json!({"action":"publish","catalog":0,"revision":1,
                "component":"U1","key":key,"metadata":{"package":key["part"]}}),
                )
                .unwrap();
            keys.push(key);
        }
        let engine = Engine::new(workspace.join("unused.etch"), None)
            .with_catalogs(vec![catalog])
            .unwrap();
        engine
            .call(
                "library",
                json!({"action":"export_pack","catalog":0,"path":packs[index],"parts":keys}),
            )
            .unwrap();
    }
    let project = workspace.join("sync-project.etch");
    Engine::new(&project, None)
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]}
            ]}),
        )
        .unwrap();
    (fixture, project, packs)
}

#[test]
fn library_pack_sync_fixture_round_trips_native_pack_revisions_keys_and_dimensions() {
    use etchline::library::{Catalog, Key};
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, _, packs) = library_pack_sync_fixture(&workspace);
    for (index, side) in ["before", "after"].into_iter().enumerate() {
        let opened = Catalog::read_pack(&packs[index]).unwrap();
        assert_eq!(opened.parts().len(), 2);
        for record in fixture[side]["records"].as_array().unwrap() {
            let key: Key = serde_json::from_value(record["key"].clone()).unwrap();
            let part = opened.get(&key).unwrap();
            assert_eq!(json!(part.key.revision), fixture[side]["revision"]);
            assert_eq!(part.footprint.pads.len(), 1);
            assert_eq!(part.footprint.pads["1"].a, [0, 0]);
            assert_eq!(
                json!(part.footprint.pads["1"].diameter),
                record["diameter_um"]
            );
        }
    }
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pack_sync_preview_reports_one_add_remove_and_geometry_change_by_package() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (_, project, [before, after]) = library_pack_sync_fixture(&workspace);
    let report=Engine::new(project,None).call("library",json!({
        "action":"preview_pack_sync","before":before,"after":after,"before_revision":4,"after_revision":6
    })).unwrap();
    assert_eq!(report["before_revision"], 4);
    assert_eq!(report["after_revision"], 6);
    let rows = report["differences"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let actual: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row["package"].as_str().unwrap(),
                row["change"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            ("sync:added", "add"),
            ("sync:changed", "geometry_change"),
            ("sync:removed", "remove")
        ]
    );
    assert_eq!(rows[1]["before"]["revision"], 4);
    assert_eq!(rows[1]["after"]["revision"], 6);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pack_sync_inspection_identifies_measured_geometry_and_both_package_revisions() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (_, project, [before, after]) = library_pack_sync_fixture(&workspace);
    let report=Engine::new(project,None).call("library",json!({
        "action":"preview_pack_sync","before":before,"after":after,"before_revision":4,"after_revision":6
    })).unwrap();
    let difference = &report["differences"][1];
    assert_eq!(difference["package"], "sync:changed");
    assert_eq!(
        difference["rule"],
        "compare_latest_numeric_revision_per_qualified_package"
    );
    assert_eq!(
        difference["before"],
        json!({"namespace":"sync","part":"changed","revision":4})
    );
    assert_eq!(
        difference["after"],
        json!({"namespace":"sync","part":"changed","revision":6})
    );
    assert_eq!(difference["before_inputs"]["pads"]["1"]["diameter_um"], 600);
    assert_eq!(difference["after_inputs"]["pads"]["1"]["diameter_um"], 900);
    assert_ne!(
        difference["before_inputs"]["geometry_sha256"],
        difference["after_inputs"]["geometry_sha256"]
    );
    assert!(report["differences"][0]["before_inputs"].is_null());
    assert!(report["differences"][2]["after_inputs"].is_null());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pack_sync_pinned_geometry_stays_out_of_the_apply_set_without_mutation() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (_, project, [before, after]) = library_pack_sync_fixture(&workspace);
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![workspace.join("before.json")])
        .unwrap();
    engine.call("apply",json!({"revision":1,"edits":[
        {"op":"use_part","part":"sync:changed","library_revision":4,"catalog":0},
        {"op":"place","id":"U9","part":"sync:changed","library_revision":4,"at":[7,9],"rotation":0,"side":"top"}
    ]})).unwrap();
    let saved = std::fs::read(&project).unwrap();
    let report = engine
        .call(
            "library",
            json!({"action":"preview_pack_sync","before":before,"after":after,
        "before_revision":4,"after_revision":6,"project_revision":2}),
        )
        .unwrap();
    assert_eq!(report["project_revision"], 2);
    assert_eq!(report["apply_set"], json!(["sync:added", "sync:removed"]));
    let changed = &report["differences"][1];
    assert_eq!(changed["package"], "sync:changed");
    assert_eq!(changed["eligible"], false);
    assert_eq!(changed["pinned_consumers"][0]["reference"], "U9");
    assert_eq!(changed["before"]["revision"], 4);
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_pack_sync_evidence_replays_both_exact_pack_inputs_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let (_, project, [before, after]) = library_pack_sync_fixture(&workspace);
    let report = Engine::new(project, None)
        .call(
            "library",
            json!({
                "action":"preview_pack_sync","before":before,"after":after,
                "before_revision":4,"after_revision":6,"project_revision":1,"evidence":true
            }),
        )
        .unwrap();
    let copied = offline.join("pack-sync-proof.zip");
    std::fs::copy(report["evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut result = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut result).unwrap();
        result
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["project_revision"], 0);
    for input in ["before", "after"] {
        let name = request[input].as_str().unwrap().to_owned();
        let path = offline.join(&name);
        let bytes = member(&name);
        assert_eq!(
            manifest["members"][&name],
            format!("{:x}", Sha256::digest(&bytes))
        );
        std::fs::write(&path, bytes).unwrap();
        request[input] = json!(path);
    }
    let project = offline.join("project.etch");
    std::fs::write(&project, member("project.etch")).unwrap();
    let replay = Engine::new(project, None).call("library", request).unwrap();
    for field in [
        "before_revision",
        "after_revision",
        "apply_set",
        "differences",
    ] {
        assert_eq!(replay[field], original[field]);
    }
    std::fs::remove_dir_all(offline).unwrap();
}

fn library_rollback_fixture(
    workspace: &std::path::Path,
) -> (serde_json::Value, std::path::PathBuf, std::path::PathBuf) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/library/library_08.json")).unwrap();
    let catalog = workspace.join("rollback-catalog.json");
    for entry in fixture["parts"].as_array().unwrap() {
        let key = &entry["key"];
        let project = workspace.join(format!(
            "{}-{}.etch",
            key["part"].as_str().unwrap(),
            key["revision"]
        ));
        let publisher = Engine::new(project, None)
            .with_catalogs(vec![catalog.clone()])
            .unwrap();
        publisher
            .call("apply", json!({"revision":0,"edits":entry["edits"]}))
            .unwrap();
        publisher
            .call(
                "library",
                json!({"action":"publish","catalog":0,"revision":1,
            "component":"J1","key":key,"metadata":{"package":"Rollback witness"}}),
            )
            .unwrap();
    }
    let project = workspace.join("rollback-design.etch");
    let design = Engine::new(&project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    design.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"use_part","part":"rollback:first","library_revision":1,"catalog":0},
        {"op":"use_part","part":"rollback:second","library_revision":1,"catalog":0},
        {"op":"use_part","part":"rollback:first","library_revision":2,"catalog":0},
        {"op":"use_part","part":"rollback:second","library_revision":2,"catalog":0},
        {"op":"place","id":"J2","part":"rollback:first","library_revision":1,"at":[5,6],"side":"top","rotation":0},
        {"op":"place","id":"J3","part":"rollback:second","library_revision":1,"at":[12,6],"side":"top","rotation":0},
        {"op":"set_component_lock","id":"J3","locked":true}
    ]})).unwrap();
    (fixture, project, catalog)
}

#[test]
fn library_rollback_fixture_round_trips_both_pins_and_the_second_component_lock() {
    use etchline::library::{Catalog, Key};
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, path, catalog) = library_rollback_fixture(&workspace);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    assert_eq!(project.head(), 1);
    assert_eq!(board.components["J2"].library_revision, 1);
    assert_eq!(board.components["J3"].library_revision, 1);
    assert_eq!(board.pad("J2.1").unwrap().diameter, 600);
    assert_eq!(board.pad("J3.1").unwrap().diameter, 600);
    let opened = Catalog::open(&catalog).unwrap();
    assert_eq!(opened.parts().len(), 4);
    for entry in fixture["parts"].as_array().unwrap() {
        let key: Key = serde_json::from_value(entry["key"].clone()).unwrap();
        let part = opened.get(&key).unwrap();
        assert_eq!(
            json!(part.footprint.pads["1"].diameter),
            entry["diameter_um"]
        );
        assert_eq!(part.footprint.pads["1"].a, [0, 0]);
    }
    assert!(board.locked_components.contains("J3"));
    assert!(!board.locked_components.contains("J2"));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_rollback_receipt_reports_the_first_upgrade_as_unapplied_when_the_second_fails() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let (fixture, project, catalog) = library_rollback_fixture(&workspace);
    let saved_board = std::fs::read(&project).unwrap();
    let saved_catalog = std::fs::read(&catalog).unwrap();
    let error = Engine::new(&project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap()
        .call("apply", json!({"revision":1,"edits":[fixture["edit"]]}))
        .unwrap_err();
    let problem: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert!(
        problem["message"]
            .as_str()
            .unwrap()
            .contains("unlock component J3")
    );
    let batch = &problem["details"]["library_batch"];
    assert_eq!(batch["outcome"], "rolled_back");
    assert_eq!(batch["unapplied"].as_array().unwrap().len(), 1);
    assert_eq!(batch["unapplied"][0]["reference"], "J2");
    assert_eq!(batch["rejected"]["reference"], "J3");
    assert_eq!(std::fs::read(&project).unwrap(), saved_board);
    assert_eq!(std::fs::read(&catalog).unwrap(), saved_catalog);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_batch_dry_run_explains_both_package_keys_and_the_blocking_component_lock() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let (fixture, project, catalog) = library_rollback_fixture(&workspace);
    let before = std::fs::read(&project).unwrap();
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![catalog])
        .unwrap();
    let error = engine
        .call(
            "apply",
            json!({"revision":1,"dry_run":true,"edits":[fixture["edit"]]}),
        )
        .unwrap_err();
    let report: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(report["current_revision"], 1);
    assert_eq!(report["edit_index"], 0);
    let receipt = &report["details"]["library_batch"];
    assert_eq!(receipt["rule"], "all_batch_upgrades_must_succeed");
    assert!(
        receipt["reason"]
            .as_str()
            .unwrap()
            .contains("unlock component J3")
    );
    let first = &fixture["edit"]["upgrades"][0];
    let second = &fixture["edit"]["upgrades"][1];
    assert_eq!(receipt["unapplied"][0], *first);
    assert_eq!(receipt["rejected"], *second);
    assert_eq!(std::fs::read(project).unwrap(), before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_rollback_recovery_applies_both_parts_in_one_revision_after_unlock() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (fixture, project, catalog) = library_rollback_fixture(&workspace);
    let before = std::fs::read(&project).unwrap();
    let catalog_before = std::fs::read(&catalog).unwrap();
    let engine = Engine::new(&project, None)
        .with_catalogs(vec![catalog.clone()])
        .unwrap();
    let request = json!({"revision":1,"edits":[{"op":"set_component_lock","id":"J3","locked":false},fixture["edit"]]});
    let mut preview = request.clone();
    preview["dry_run"] = json!(true);
    engine.call("apply", preview).unwrap();
    assert_eq!(std::fs::read(&project).unwrap(), before);
    assert_eq!(engine.call("apply", request).unwrap()["revision"], 2);
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    for reference in ["J2", "J3"] {
        assert_eq!(
            saved.board(1).unwrap().components[reference].library_revision,
            1
        );
        assert_eq!(
            saved.board(2).unwrap().components[reference].library_revision,
            2
        );
        let pad = format!("{reference}.1");
        assert_eq!(saved.board(1).unwrap().pad(&pad).unwrap().diameter, 600);
        assert_eq!(saved.board(2).unwrap().pad(&pad).unwrap().diameter, 700);
    }
    assert_eq!(std::fs::read(catalog).unwrap(), catalog_before);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn library_batch_rollback_evidence_replays_rejection_and_unapplied_first_upgrade_offline() {
    use serde_json::{Value, json};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let (fixture, project, _) = library_rollback_fixture(&workspace);
    let saved = std::fs::read(&project).unwrap();
    let report = Engine::new(&project, None)
        .call(
            "library",
            json!({
                "action":"review_upgrade_batch","revision":1,"upgrades":fixture["edit"]["upgrades"],
                "evidence":true
            }),
        )
        .unwrap();
    assert_eq!(std::fs::read(project).unwrap(), saved);
    let copied = offline.join("library-batch-proof.zip");
    std::fs::copy(report["evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name| {
        let mut bytes = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["revision"], manifest["replay_revision"]);
    let replay = offline.join("project.etch");
    let replay_bytes = member("project.etch");
    std::fs::write(&replay, &replay_bytes).unwrap();
    let rerun = Engine::new(&replay, None).call("library", request).unwrap();
    assert_eq!(rerun["decision"], recorded["decision"]);
    assert_eq!(rerun["decision"]["outcome"], "rolled_back");
    assert_eq!(rerun["decision"]["unapplied"][0]["reference"], "J2");
    assert_eq!(rerun["decision"]["rejected"]["reference"], "J3");
    assert_eq!(std::fs::read(replay).unwrap(), replay_bytes);
    std::fs::remove_dir_all(offline).unwrap();
}

fn interchange_capability_fixture(
    root: &std::path::Path,
) -> (serde_json::Value, std::path::PathBuf, std::path::PathBuf) {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/interchange/interchange_01.json")).unwrap();
    let path = root.join("interchange.etch");
    let source = root.join("unsupported-union.kicad_mod");
    std::fs::write(&source, fixture["union_source"].as_str().unwrap()).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    (fixture, path, source)
}

#[test]
fn interchange_capability_fixture_round_trips_supported_native_geometry_and_records_unsupported_union()
 {
    use serde_json::{Value, json};
    let root = cli_path_workspace();
    let (fixture, path, source) = interchange_capability_fixture(&root);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let expected = &fixture["expected"];
    let arc = &board.tracks["curve"];
    assert_eq!(json!(arc.arc.as_ref().unwrap().mid), expected["arc_mid_um"]);
    assert_eq!(json!(arc.width), expected["width_um"]);
    let slot = board.holes["fixture-slot"].slot.unwrap();
    assert_eq!(json!(slot.length), expected["slot_length_um"]);
    assert_eq!(json!(slot.width), expected["slot_width_um"]);
    let ground = &board.pours["ground"];
    assert_eq!(ground.net, "GND");
    assert_eq!(json!(ground.bounds.min), expected["zone_min_um"]);
    assert_eq!(json!(ground.bounds.max), expected["zone_max_um"]);
    let preview = Engine::new(path, None)
        .call(
            "import",
            json!({"format":"kicad","revision":1,
        "path":source,"preview":true}),
        )
        .unwrap();
    let full = if let Some(report) = preview["report"].as_str() {
        serde_json::from_slice::<Value>(&std::fs::read(report).unwrap()).unwrap()
    } else {
        preview
    };
    assert_eq!(full["ready"], false);
    assert!(
        full["preview"]["unsupported_geometry"]
            .to_string()
            .contains("unions and other primitive types are unsupported")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_capability_evaluation_reports_supported_and_unsupported_geometry_for_board_profile()
{
    use serde_json::json;
    let root = cli_path_workspace();
    let (_, path, source) = interchange_capability_fixture(&root);
    let report = Engine::new(path, None)
        .call(
            "inspect",
            json!({
                "view":"interchange_capabilities","revision":1,
                "interchange_capabilities":{"profile":"whole_board","local_footprint":source}
            }),
        )
        .unwrap();
    assert_eq!(report["revision"], 1);
    assert_eq!(report["profile"], "whole_board");
    assert_eq!(report["supported"], json!(["arc", "slot", "zone"]));
    assert_eq!(
        report["unsupported"][0]["feature"],
        "custom_pad_anchor_union"
    );
    assert_eq!(report["unsupported"][0]["decision"], "unsupported");
    assert!(
        report["unsupported"][0]["inputs"]
            .to_string()
            .contains("unions and other primitive types are unsupported")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_capability_inspection_explains_native_ids_dimensions_and_union_rule() {
    use serde_json::json;
    let root = cli_path_workspace();
    let (fixture, path, source) = interchange_capability_fixture(&root);
    let report = Engine::new(&path, None)
        .call(
            "inspect",
            json!({"view":"interchange_capabilities","revision":1,
        "interchange_capabilities":{"profile":"whole_board","local_footprint":source}}),
        )
        .unwrap();
    let expected = &fixture["expected"];
    assert_eq!(
        report["objects"]["arcs"]["curve"]["mid_um"],
        expected["arc_mid_um"]
    );
    assert_eq!(
        report["objects"]["arcs"]["curve"]["width_um"],
        expected["width_um"]
    );
    assert_eq!(
        report["objects"]["slots"]["fixture-slot"]["width"],
        expected["slot_width_um"]
    );
    assert_eq!(
        report["objects"]["slots"]["fixture-slot"]["length"],
        expected["slot_length_um"]
    );
    assert_eq!(
        report["objects"]["zones"]["ground"]["bounds_um"]["min"],
        expected["zone_min_um"]
    );
    assert_eq!(report["objects"]["zones"]["ground"]["net"], "GND");
    assert_eq!(
        report["rules"]["custom_pad_anchor_union"],
        "only_single_polygon_pad_primitive"
    );
    assert_eq!(
        report["unsupported"][0]["source_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_footprint_only_profile_lists_board_zones_outside_scope_without_mutation() {
    use serde_json::json;
    let root = cli_path_workspace();
    let (_, path, source) = interchange_capability_fixture(&root);
    let saved = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let mut input = json!({"view":"interchange_capabilities","revision":1,
        "interchange_capabilities":{"profile":"whole_board","local_footprint":source}});
    let board = engine.call("inspect", input.clone()).unwrap();
    input["interchange_capabilities"]["profile"] = json!("footprint_only");
    let footprint = engine.call("inspect", input).unwrap();
    assert_eq!(footprint["profile"], "footprint_only");
    assert_eq!(footprint["outside_scope"], json!(["zone"]));
    assert_eq!(footprint["supported"], json!(["arc", "slot"]));
    assert!(footprint.get("objects").is_none());
    assert_eq!(footprint["unsupported"], board["unsupported"]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_capability_evidence_replays_supported_native_geometry_and_the_local_union_input() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let (_, path, source) = interchange_capability_fixture(&root);
    let preview=Engine::new(path,None).call("inspect",json!({
        "view":"interchange_capabilities","revision":1,
        "interchange_capabilities":{"profile":"whole_board","local_footprint":source,"evidence":true}
    })).unwrap();
    let copied = offline.join("interchange-capability-proof.zip");
    std::fs::copy(preview["evidence"].as_str().unwrap(), &copied).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copied).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut result = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut result).unwrap();
        result
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    let name = manifest["local_input"]["member"].as_str().unwrap();
    assert_eq!(request["interchange_capabilities"]["local_footprint"], name);
    let relocated = offline.join(name);
    let source = member(name);
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&source))
    );
    std::fs::write(&relocated, source).unwrap();
    request["interchange_capabilities"]["local_footprint"] = json!(relocated);
    let project = offline.join("project.etch");
    std::fs::write(&project, member("project.etch")).unwrap();
    let rerun = Engine::new(project, None).call("inspect", request).unwrap();
    for key in [
        "supported",
        "outside_scope",
        "unsupported",
        "rules",
        "objects",
    ] {
        assert_eq!(rerun[key], recorded[key]);
    }
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_SOURCE_LOCATION: &str =
    include_str!("fixtures/interchange/interchange_02.kicad_mod");

#[test]
fn interchange_source_location_fixture_round_trips_the_supported_footprint_dimensions() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("round-trip-location.etch");
    let valid = workspace.join("supported-controls.kicad_mod");
    assert_eq!(
        INTERCHANGE_SOURCE_LOCATION
            .lines()
            .position(|line| line.contains("fp_vendor_curve")),
        Some(17)
    );
    let supported: Vec<_> = INTERCHANGE_SOURCE_LOCATION
        .lines()
        .filter(|line| !line.contains("fp_vendor_curve"))
        .collect();
    std::fs::write(&valid, supported.join("\n")).unwrap();
    let engine = Engine::new(&project, None);
    let result = engine
        .call(
            "import",
            json!({"format":"kicad","revision":0,"path":valid,
        "options":{"source":"interchange_02.kicad_mod"}}),
        )
        .unwrap();
    assert_eq!(result["revision"], 1);
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    let shape = &reopened.board(1).unwrap().custom["Source-Loc-Connector"][&1];
    assert_eq!(
        shape.pads.keys().map(String::as_str).collect::<Vec<_>>(),
        ["1", "2"]
    );
    assert_eq!(shape.pads["1"].a, [0, 0]);
    assert_eq!(shape.pads["2"].a, [2540, 0]);
    assert_eq!(shape.pads["2"].diameter, 1500);
    assert_eq!(shape.pads["2"].drill, Some(800));
    assert_eq!(shape.source, "interchange_02.kicad_mod");
    std::fs::remove_dir_all(workspace).unwrap();
}

fn interchange_primitive_preview(
    engine: &Engine,
    path: &std::path::Path,
    revision: u64,
) -> serde_json::Value {
    use serde_json::json;
    let summary = engine
        .call(
            "import",
            json!({"format":"kicad","revision":revision,"path":path,
        "options":{"source":"interchange_02.kicad_mod"},"preview":true}),
        )
        .unwrap();
    if let Some(report) = summary["report"].as_str() {
        serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap()
    } else {
        summary
    }
}

#[test]
fn interchange_unknown_footprint_primitive_reports_its_exact_parent_line_and_column() {
    let workspace = cli_path_workspace();
    let source = workspace.join("interchange_02.kicad_mod");
    std::fs::write(&source, INTERCHANGE_SOURCE_LOCATION).unwrap();
    let engine = Engine::new(workspace.join("location.etch"), None);
    let report = interchange_primitive_preview(&engine, &source, 0);
    assert_eq!(report["ready"], false);
    let diagnostic = &report["preview"]["unsupported_primitives"][0];
    assert_eq!(diagnostic["parent_footprint"], "Source-Loc-Connector");
    assert_eq!(diagnostic["primitive"], "fp_vendor_curve");
    assert_eq!(diagnostic["source_line"], 18);
    assert_eq!(diagnostic["source_column"], 3);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_unsupported_primitive_inspection_explains_the_file_layer_rule_and_supported_pads() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let source = workspace.join("interchange_02.kicad_mod");
    std::fs::write(&source, INTERCHANGE_SOURCE_LOCATION).unwrap();
    let engine = Engine::new(workspace.join("location-explanation.etch"), None);
    let report = interchange_primitive_preview(&engine, &source, 0);
    let preview = &report["preview"];
    assert_eq!(
        preview["unsupported_primitive_source"],
        "interchange_02.kicad_mod"
    );
    let diagnostic = &preview["unsupported_primitives"][0];
    assert_eq!(diagnostic["layer"], "F.SilkS");
    assert_eq!(
        diagnostic["reason"],
        "unsupported_footprint_legend_primitive"
    );
    let bytes = diagnostic["source_byte_range"].as_array().unwrap();
    let start = bytes[0].as_u64().unwrap() as usize;
    let end = bytes[1].as_u64().unwrap() as usize;
    assert!(INTERCHANGE_SOURCE_LOCATION[start..end].starts_with("(fp_vendor_curve"));
    let rows = preview["objects"].as_array().unwrap();
    let second = rows
        .iter()
        .find(|row| row["kind"] == "pad" && row["pin"] == "2")
        .unwrap();
    assert_eq!(second["geometry_um"]["a"], json!([2540, 0]));
    assert_eq!(second["geometry_um"]["diameter"], 1500);
    assert_eq!(second["geometry_um"]["drill"], 800);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_moving_the_unsupported_primitive_changes_only_its_location_and_asset_digest() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let project = workspace.join("source-location-boundary.etch");
    let source = workspace.join("interchange_02.kicad_mod");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[25,15]}]}),
        )
        .unwrap();
    let saved = std::fs::read(&project).unwrap();
    std::fs::write(&source, INTERCHANGE_SOURCE_LOCATION).unwrap();
    let mut before = interchange_primitive_preview(&engine, &source, 1);
    let shifted = INTERCHANGE_SOURCE_LOCATION.replacen(
        "\n  (fp_vendor_curve",
        "\n\n\n\n  (fp_vendor_curve",
        1,
    );
    std::fs::write(&source, &shifted).unwrap();
    let mut after = interchange_primitive_preview(&engine, &source, 1);
    assert_ne!(
        before["preview"]["source_sha256"],
        after["preview"]["source_sha256"]
    );
    let old = &before["preview"]["unsupported_primitives"][0];
    let new = &after["preview"]["unsupported_primitives"][0];
    assert_eq!(old["source_line"], 18);
    assert_eq!(new["source_line"], 21);
    for index in 0..2 {
        assert_eq!(
            new["source_byte_range"][index].as_u64().unwrap(),
            old["source_byte_range"][index].as_u64().unwrap() + 3
        );
    }
    for report in [&mut before, &mut after] {
        report["preview"]
            .as_object_mut()
            .unwrap()
            .remove("source_sha256");
        let diagnostic = report["preview"]["unsupported_primitives"][0]
            .as_object_mut()
            .unwrap();
        diagnostic.remove("source_line");
        diagnostic.remove("source_byte_range");
    }
    assert_eq!(before, after);
    assert_eq!(std::fs::read(project).unwrap(), saved);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_source_location_evidence_replays_the_original_unsupported_primitive_after_relocation()
 {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let project = workspace.join("source-location-evidence.etch");
    let source = workspace.join("asset.kicad_mod");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
        )
        .unwrap();
    std::fs::write(&source, INTERCHANGE_SOURCE_LOCATION).unwrap();
    let saved = std::fs::read(&project).unwrap();
    let preview = engine
        .call(
            "import",
            json!({"format":"kicad","revision":1,
        "preview":true,"evidence":true,"path":source}),
        )
        .unwrap();
    assert_eq!(std::fs::read(&project).unwrap(), saved);
    let copy = offline.join("source-location-proof.zip");
    std::fs::copy(preview["evidence"].as_str().unwrap(), &copy).unwrap();
    std::fs::remove_dir_all(workspace).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(copy).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(manifest["local_input"]["member"], request["path"]);
    let asset = member("asset.kicad_mod");
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&asset))
    );
    let relocated_source = offline.join("asset.kicad_mod");
    let relocated_project = offline.join("project.etch");
    std::fs::write(&relocated_source, asset).unwrap();
    std::fs::write(&relocated_project, member("project.etch")).unwrap();
    request["path"] = json!(relocated_source);
    let rerun = Engine::new(relocated_project, None)
        .call("import", request)
        .unwrap();
    let replayed: Value = if let Some(path) = rerun["report"].as_str() {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    } else {
        rerun
    };
    assert_eq!(
        replayed["preview"]["unsupported_primitives"],
        recorded["preview"]["unsupported_primitives"]
    );
    assert_eq!(
        replayed["preview"]["unsupported_primitives"][0]["source_line"],
        18
    );
    assert_eq!(
        replayed["preview"]["unsupported_primitives"][0]["parent_footprint"],
        "Source-Loc-Connector"
    );
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_PROPERTY_SOURCE: &str =
    include_str!("fixtures/interchange/interchange_03.kicad_mod");

fn interchange_retention_round_trip(
    root: &std::path::Path,
    source: &str,
) -> (std::path::PathBuf, String) {
    use serde_json::json;
    use std::io::Read;
    let path = root.join("property-retention.etch");
    let input = root.join("interchange_03.kicad_mod");
    std::fs::write(&input, source).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad","revision":0,"path":input,
        "options":{"source":"interchange_03.kicad_mod"}})
            )
            .unwrap()["revision"],
        1
    );
    let exported = engine
        .call("export", json!({"format":"kicad_footprints","revision":1}))
        .unwrap();
    let mut archive =
        zip::ZipArchive::new(std::fs::File::open(exported["zip"].as_str().unwrap()).unwrap())
            .unwrap();
    let name = archive
        .file_names()
        .find(|name| name.ends_with(".kicad_mod"))
        .unwrap()
        .to_owned();
    let mut text = String::new();
    archive
        .by_name(&name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    (path, text)
}

#[test]
fn interchange_property_fixture_round_trips_pad_numbers_courtyard_and_text_style_control() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let (project, exported) =
        interchange_retention_round_trip(&workspace, INTERCHANGE_PROPERTY_SOURCE);
    let target = workspace.join("round-trip.kicad_mod");
    let reopened = workspace.join("round-trip.etch");
    std::fs::write(&target, &exported).unwrap();
    let engine = Engine::new(&reopened, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad","revision":0,"path":target})
            )
            .unwrap()["revision"],
        1
    );
    for saved in [project, reopened] {
        let parsed: etchline::project::Project =
            serde_json::from_slice(&std::fs::read(saved).unwrap()).unwrap();
        let board = parsed.board(1).unwrap();
        let footprint = board.custom.values().next().unwrap().get(&1).unwrap();
        assert_eq!(
            json!(footprint.geometry.pad_numbers),
            json!({"1":"1","2":"2"})
        );
        assert_eq!(footprint.pads["1"].a, [-1000, 0]);
        assert_eq!(footprint.pads["2"].a, [1000, 0]);
        let courtyard = &footprint.geometry.courtyards[&etchline::model::Side::Top];
        let corners: std::collections::BTreeSet<_> = courtyard.iter().flatten().copied().collect();
        assert_eq!(
            corners,
            [[-2000, -1000], [-2000, 1000], [2000, -1000], [2000, 1000]].into()
        );
    }
    assert!(INTERCHANGE_PROPERTY_SOURCE.contains("(size 1.1 1.1)"));
    assert!(exported.contains("(size 1 1) (thickness 0.15)"));
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_footprint_property_retention_ledger_matches_the_native_export() {
    use serde_json::{Value, json};
    let workspace = cli_path_workspace();
    let (path, rendered) =
        interchange_retention_round_trip(&workspace, INTERCHANGE_PROPERTY_SOURCE);
    assert!(rendered.contains("fp_text reference \"R17\""));
    assert!(rendered.contains("fp_text value \"47k RETENTION\""));
    let source = workspace.join("interchange_03.kicad_mod");
    let result = Engine::new(&path, None)
        .call(
            "import",
            json!({"format":"kicad","revision":0,"path":source,"preview":true}),
        )
        .unwrap();
    let report: Value = if let Some(report) = result["report"].as_str() {
        serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap()
    } else {
        result
    };
    let ledger = &report["preview"]["property_retention"];
    for property in ["reference", "value", "pad_numbers", "courtyard"] {
        assert_eq!(ledger[property]["status"], "preserved");
    }
    assert_eq!(ledger["reference"]["value"], "R17");
    assert_eq!(ledger["value"]["value"], "47k RETENTION");
    assert_eq!(ledger["text_style"]["status"], "normalized");
    assert_eq!(ledger["text_style"]["canonical_stroke_mm"], 0.15);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_property_ledger_inspection_explains_the_source_footprint_and_measured_text_style() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_03.kicad_mod");
    std::fs::write(&source, INTERCHANGE_PROPERTY_SOURCE).unwrap();
    let engine = Engine::new(root.join("property-source.etch"), None);
    let report = interchange_primitive_preview(&engine, &source, 0);
    let retention = &report["preview"]["property_retention"];
    assert_eq!(retention["reference"]["footprint"], "interchange_03");
    assert_eq!(retention["reference"]["rule"], "keep_library_property_text");
    let span = retention["reference"]["source_byte_range"]
        .as_array()
        .unwrap();
    let start = span[0].as_u64().unwrap() as usize;
    let stop = span[1].as_u64().unwrap() as usize;
    assert!(INTERCHANGE_PROPERTY_SOURCE[start..stop].starts_with("(fp_text reference"));
    let style = &retention["text_style"];
    assert_eq!(
        style["rule"],
        "canonical_kicad_footprint_property_typography"
    );
    assert_eq!(
        style["source_styles"]["reference"]["size_mm"],
        json!([1.1, 1.1])
    );
    assert_eq!(style["source_styles"]["reference"]["stroke_mm"], 0.18);
    assert_eq!(style["source_styles"]["reference"]["layer"], "F.SilkS");
    assert_eq!(style["canonical_size_mm"], json!([1.0, 1.0]));
    assert_eq!(style["canonical_stroke_mm"], 0.15);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_property_ledger_reports_an_unsupported_style_as_lost_and_preserves_saved_bytes() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("retention-boundary.etch");
    let input = root.join("interchange_03.kicad_mod");
    let engine = Engine::new(&path, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
        )
        .unwrap();
    let saved = std::fs::read(&path).unwrap();
    std::fs::write(&input, INTERCHANGE_PROPERTY_SOURCE).unwrap();
    let original = interchange_primitive_preview(&engine, &input, 1);
    let changed = INTERCHANGE_PROPERTY_SOURCE.replacen(
        "(font (size 1.1 1.1)",
        "(font (face \"Custom Fixture Face\") (size 1.1 1.1)",
        1,
    );
    std::fs::write(&input, &changed).unwrap();
    let next = interchange_primitive_preview(&engine, &input, 1);
    let before = &original["preview"]["property_retention"];
    let after = &next["preview"]["property_retention"];
    assert_eq!(before["text_style"]["status"], "normalized");
    assert_eq!(after["text_style"]["status"], "lost");
    assert_eq!(
        after["text_style"]["unsupported_font_faces"]["reference"],
        "Custom Fixture Face"
    );
    assert_eq!(after["reference"]["value"], before["reference"]["value"]);
    assert_eq!(after["value"]["value"], before["value"]["value"]);
    assert_eq!(after["pad_numbers"], before["pad_numbers"]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_property_retention_evidence_replays_all_property_rows_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let source = cli_path_workspace();
    let offline = cli_path_workspace();
    let (path, _) = interchange_retention_round_trip(&source, INTERCHANGE_PROPERTY_SOURCE);
    let input = source.join("interchange_03.kicad_mod");
    let engine = Engine::new(&path, None);
    let evidence = engine
        .call(
            "import",
            json!({"format":"kicad","revision":1,"path":input,"preview":true,
        "options":{"id":"property-retention-replay"},"evidence":true}),
        )
        .unwrap();
    let zip = offline.join("property-retention-proof.zip");
    std::fs::copy(evidence["evidence"].as_str().unwrap(), &zip).unwrap();
    std::fs::remove_dir_all(source).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut output = Vec::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_end(&mut output)
            .unwrap();
        output
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let local_source = offline.join("asset.kicad_mod");
    let local_project = offline.join("project.etch");
    let native_asset = member("asset.kicad_mod");
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&native_asset))
    );
    std::fs::write(&local_source, native_asset).unwrap();
    std::fs::write(&local_project, member("project.etch")).unwrap();
    request["path"] = json!(local_source);
    let rerun = Engine::new(local_project, None)
        .call("import", request)
        .unwrap();
    let replayed: Value = if let Some(path) = rerun["report"].as_str() {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    } else {
        rerun
    };
    let ledger = &replayed["preview"]["property_retention"];
    assert_eq!(ledger, &original["preview"]["property_retention"]);
    assert_eq!(ledger["reference"]["value"], "R17");
    assert_eq!(ledger["value"]["status"], "preserved");
    assert_eq!(ledger["text_style"]["status"], "normalized");
    std::fs::remove_dir_all(offline).unwrap();
}

fn interchange_local_frame_fixture(path: &std::path::Path) -> serde_json::Value {
    use serde_json::{Value, json};
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/interchange/interchange_04.json")).unwrap();
    assert_eq!(
        Engine::new(path, None)
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    fixture
}

#[test]
fn interchange_local_frame_fixture_round_trips_asymmetric_contacts_and_placement_controls() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("local-frame-fixture.etch");
    let fixture = interchange_local_frame_fixture(&path);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    let family = &board.custom["local-frame-asymmetric"];
    let expected = &fixture["expected"];
    for id in ["1", "2"] {
        assert_eq!(json!(family[&1].pads[id].a), expected["local_um"][id]);
        assert_eq!(
            json!(family[&1].pads[id].diameter),
            expected["pad_diameter_um"]
        );
    }
    assert_eq!(json!(family[&2].pads["2"].a), expected["changed_pad_2_um"]);
    assert_eq!(board.components["U1"].library_revision, 1);
    assert_eq!(board.components["U2"].rotation, 90);
    assert_eq!(board.components["U3"].library_revision, 2);
    assert_eq!(board.components["U4"].side, etchline::model::Side::Bottom);
    assert_ne!(board.pad("U1.2").unwrap().a, board.pad("U2.2").unwrap().a);
    assert_eq!(family[&2].pads["2"].a[0] - family[&1].pads["2"].a[0], 250);
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_local_geometry_normalizes_a_quarter_turn_and_measures_one_250_um_pad_move() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("local-frame-compare.etch");
    let fixture = interchange_local_frame_fixture(&path);
    let engine = Engine::new(path, None);
    let compare = |target| {
        engine
            .call(
                "inspect",
                json!({"view":"interchange_local_geometry","revision":1,
        "interchange_local_geometry":{"before":"U1","after":target}}),
            )
            .unwrap()
    };
    let rotated = compare("U2");
    let moved = compare("U3");
    assert_eq!(rotated["outcome"], "equal");
    assert_eq!(
        rotated["pads"][1]["before_um"],
        fixture["expected"]["local_um"]["2"]
    );
    assert_eq!(
        rotated["pads"][1]["before_um"],
        rotated["pads"][1]["after_um"]
    );
    assert_eq!(moved["outcome"], "changed");
    assert_eq!(moved["pads"][0]["changed"], false);
    assert_eq!(moved["pads"][1]["pad"], "2");
    assert_eq!(moved["pads"][1]["delta_um"], json!([250, 0]));
    assert_eq!(
        moved["pads"][1]["displacement_um"],
        fixture["expected"]["displacement_um"]
    );
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn interchange_local_geometry_inspection_explains_exact_pad_ids_and_inverse_placement() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("local-frame-source.etch");
    let fixture = interchange_local_frame_fixture(&path);
    let engine = Engine::new(path, None);
    let report = engine
        .call(
            "inspect",
            json!({"view":"interchange_local_geometry","revision":1,
        "interchange_local_geometry":{"before":"U1","after":"U3"}}),
        )
        .unwrap();
    assert_eq!(report["rule"], "inverse_native_component_transform");
    assert_eq!(report["source_poses"]["before"]["rotation_mdeg"], 0);
    assert_eq!(report["source_poses"]["after"]["rotation_mdeg"], 90000);
    assert_eq!(report["source_poses"]["after"]["library_revision"], 2);
    let pad = &report["pads"][1];
    assert_eq!(pad["before_pad"]["id"], "U1.2");
    assert_eq!(pad["after_pad"]["id"], "U3.2");
    assert_ne!(pad["before_pad"]["board_um"], pad["after_pad"]["board_um"]);
    assert_eq!(pad["before_um"], fixture["expected"]["local_um"]["2"]);
    assert_eq!(pad["after_um"], fixture["expected"]["changed_pad_2_um"]);
    assert_eq!(pad["displacement_um"], 250);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_local_geometry_reports_mirrored_handedness_even_when_local_contacts_match() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("local-frame-mirror.etch");
    interchange_local_frame_fixture(&path);
    let before = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let report = engine
        .call(
            "inspect",
            json!({"view":"interchange_local_geometry","revision":1,
        "interchange_local_geometry":{"before":"U1","after":"U4"}}),
        )
        .unwrap();
    assert_eq!(report["handedness"], "mirrored");
    assert_eq!(report["outcome"], "changed");
    assert_eq!(
        report["findings"],
        json!([{"code":"footprint_handedness_changed",
        "before_side":"top","after_side":"bottom"}])
    );
    assert!(
        report["pads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["changed"] == false)
    );
    assert_eq!(std::fs::read(path).unwrap(), before);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_local_geometry_evidence_replays_rotation_displacement_and_handedness() {
    use serde_json::{Value, json};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = root.join("local-frame-evidence.etch");
    interchange_local_frame_fixture(&path);
    let engine = Engine::new(path, None);
    let targets = ["U2", "U3", "U4"];
    for target in targets {
        let report = engine
            .call(
                "inspect",
                json!({"view":"interchange_local_geometry","revision":1,
            "interchange_local_geometry":{"before":"U1","after":target,"evidence":true}}),
            )
            .unwrap();
        std::fs::copy(
            report["evidence"].as_str().unwrap(),
            offline.join(format!("{target}.zip")),
        )
        .unwrap();
    }
    std::fs::remove_dir_all(root).unwrap();
    for target in targets {
        let mut zip = zip::ZipArchive::new(
            std::fs::File::open(offline.join(format!("{target}.zip"))).unwrap(),
        )
        .unwrap();
        let mut member = |name: &str| {
            let mut bytes = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
            bytes
        };
        let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
        let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
        let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
        assert_eq!(manifest["source"]["revision"], 1);
        assert_eq!(request["revision"], manifest["replay_revision"]);
        assert_eq!(request["interchange_local_geometry"]["after"], target);
        let replay = offline.join(format!("{target}.etch"));
        std::fs::write(&replay, member("project.etch")).unwrap();
        let output = Engine::new(replay, None).call("inspect", request).unwrap();
        for field in ["outcome", "handedness", "findings", "pads", "source_poses"] {
            assert_eq!(output[field], original[field]);
        }
        match target {
            "U2" => assert_eq!(output["outcome"], "equal"),
            "U3" => assert_eq!(output["pads"][1]["displacement_um"], 250),
            "U4" => assert_eq!(output["handedness"], "mirrored"),
            _ => unreachable!(),
        }
    }
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_IDENTITY_SOURCE: &str =
    include_str!("fixtures/interchange/interchange_05.kicad_pcb");

#[test]
fn interchange_identity_fixture_round_trips_native_copper_dimensions_and_limits() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_05.kicad_pcb");
    let project = root.join("interchange-identity.etch");
    std::fs::write(&source, INTERCHANGE_IDENTITY_SOURCE).unwrap();
    let imported = Engine::new(&project, None)
        .call(
            "import",
            json!({"format":"kicad_pcb",
        "revision":0,"path":source}),
        )
        .unwrap();
    assert_eq!(imported["revision"], 1);
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    let board = reopened.board(1).unwrap();
    assert_eq!(board.outline.unwrap().max, [30000, 20000]);
    assert_eq!(board.thickness_um(), 1600);
    let mut tracks: Vec<_> = board.tracks.iter().collect();
    tracks.sort_by_key(|(_, track)| track.a);
    assert_eq!(tracks.len(), 2);
    for ((id, track), (width, a, b)) in tracks.into_iter().zip([
        (250, [3000, 4000], [10000, 4000]),
        (300, [10000, 4000], [16000, 4000]),
    ]) {
        assert!(id.starts_with("KiCadCopper"));
        assert_eq!((track.width, track.a, track.b), (width, a, b));
        assert_eq!(track.net, "LINE");
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn interchange_identity_preview(
    engine: &Engine,
    source: &std::path::Path,
    revision: u64,
) -> serde_json::Value {
    use serde_json::json;
    let result = engine
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":revision,
        "path":source,"preview":true}),
        )
        .unwrap();
    if let Some(report) = result["report"].as_str() {
        serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap()
    } else {
        result
    }
}

#[test]
fn interchange_identity_evaluation_keeps_both_native_ids_after_source_reordering() {
    use serde_json::json;
    let root = cli_path_workspace();
    let project = root.join("interchange-reordered.etch");
    let source = root.join("interchange_05.kicad_pcb");
    let engine = Engine::new(&project, None);
    std::fs::write(&source, INTERCHANGE_IDENTITY_SOURCE).unwrap();
    let preview = interchange_identity_preview(&engine, &source, 0);
    assert_eq!(preview["ready"], true);
    let mapping = &preview["preview"]["source_identities"];
    assert_eq!(mapping.as_array().unwrap().len(), 2);
    assert_ne!(mapping[0]["local_id"], mapping[1]["local_id"]);
    let mut reordered: Vec<_> = INTERCHANGE_IDENTITY_SOURCE.lines().collect();
    let first = reordered
        .iter()
        .position(|line| line.contains("(segment "))
        .unwrap();
    reordered.swap(first, first + 1);
    std::fs::write(&source, reordered.join("\n")).unwrap();
    let second = interchange_identity_preview(&engine, &source, 0);
    assert_eq!(second["ready"], true);
    assert_ne!(
        preview["preview"]["source_sha256"],
        second["preview"]["source_sha256"]
    );
    assert_eq!(second["preview"]["source_identities"], *mapping);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .unwrap()["revision"],
        1
    );
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(project).unwrap()).unwrap();
    for row in mapping.as_array().unwrap() {
        let id = row["local_id"]
            .as_str()
            .unwrap()
            .strip_prefix("track/")
            .unwrap();
        assert!(reopened.board(1).unwrap().tracks.contains_key(id));
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_identity_inspection_traces_source_uuid_to_native_route_measurement() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_05.kicad_pcb");
    let path = root.join("identity-inspection.etch");
    std::fs::write(&source, INTERCHANGE_IDENTITY_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .unwrap()["revision"],
        1
    );
    let preview = engine
        .call(
            "inspect",
            json!({"view":"interchange_board_import","revision":0,
        "interchange_board_import":{"path":source}}),
        )
        .unwrap();
    let preview = if let Some(report) = preview["report"].as_str() {
        serde_json::from_slice(&std::fs::read(report).unwrap()).unwrap()
    } else {
        preview
    };
    let expected = interchange_identity_preview(&engine, &source, 0);
    assert_eq!(
        preview["preview"]["source_identities"],
        expected["preview"]["source_identities"]
    );
    let row = &preview["preview"]["source_identities"][0];
    assert_eq!(row["source_file"], "interchange_05.kicad_pcb");
    assert_eq!(row["source_uuid"], "02000000-0000-4000-8000-000000000001");
    assert_eq!(row["rule"], "source_file_and_uuid");
    assert_eq!(row["geometry"]["width_um"], 250);
    assert_eq!(row["geometry"]["length_um"].as_f64(), Some(7000.0));
    assert_eq!(row["geometry"]["start_um"], json!([3000, 4000]));
    let local = row["local_id"]
        .as_str()
        .unwrap()
        .strip_prefix("track/")
        .unwrap();
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(project.board(1).unwrap().tracks[local].a, [3000, 4000]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_identity_distinguishes_the_same_uuid_in_two_local_sources_without_saved_changes() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_05.kicad_pcb");
    let path = root.join("identity-collision.etch");
    std::fs::write(&source, INTERCHANGE_IDENTITY_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .unwrap()["revision"],
        1
    );
    let saved = std::fs::read(&path).unwrap();
    let mut ids = Vec::new();
    for role in ["original", "alternate"] {
        let directory = root.join(role);
        std::fs::create_dir(&directory).unwrap();
        let file = directory.join("interchange_05.kicad_pcb");
        std::fs::write(&file, INTERCHANGE_IDENTITY_SOURCE).unwrap();
        let identity = format!("{role}/interchange_05.kicad_pcb");
        let preview = engine
            .call(
                "inspect",
                json!({"view":"interchange_board_import","revision":0,
            "interchange_board_import":{"path":file,"options":{"identity_source":identity}}}),
            )
            .unwrap();
        let preview = if let Some(report) = preview["report"].as_str() {
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(report).unwrap()).unwrap()
        } else {
            preview
        };
        assert_eq!(preview["ready"], true);
        let row = &preview["preview"]["source_identities"][0];
        assert_eq!(row["source_uuid"], "02000000-0000-4000-8000-000000000001");
        assert_eq!(row["source_file"], identity);
        ids.push(row["local_id"].clone());
    }
    assert_ne!(ids[0], ids[1]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_identity_evidence_replays_same_uuid_map_from_relocated_board_inputs() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let workspace = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = workspace.join("identity-proof.etch");
    let source = workspace.join("interchange_05.kicad_pcb");
    let engine = Engine::new(&path, None);
    std::fs::write(&source, INTERCHANGE_IDENTITY_SOURCE).unwrap();
    engine
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":0,"path":source}),
        )
        .unwrap();
    let mut reordered: Vec<_> = INTERCHANGE_IDENTITY_SOURCE.lines().collect();
    let first = reordered
        .iter()
        .position(|line| line.contains("(segment "))
        .unwrap();
    for pass in 0..2 {
        let preview = engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source,
            "preview":true,"evidence":true}),
            )
            .unwrap();
        assert_eq!(preview["ready"], true);
        std::fs::copy(
            preview["evidence"].as_str().unwrap(),
            offline.join(format!("{pass}.zip")),
        )
        .unwrap();
        reordered.swap(first, first + 1);
        std::fs::write(&source, reordered.join("\n")).unwrap();
    }
    std::fs::remove_dir_all(workspace).unwrap();
    let mut maps = Vec::new();
    let mut digests = Vec::new();
    for pass in 0..2 {
        let mut zip =
            zip::ZipArchive::new(std::fs::File::open(offline.join(format!("{pass}.zip"))).unwrap())
                .unwrap();
        let mut member = |name: &str| {
            let mut bytes = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
            bytes
        };
        let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
        let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
        let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
        let input = member("asset.kicad_pcb");
        assert_eq!(manifest["source"]["revision"], 0);
        assert_eq!(
            manifest["local_input"]["sha256"],
            format!("{:x}", Sha256::digest(&input))
        );
        assert_eq!(
            request["options"]["identity_source"],
            "interchange_05.kicad_pcb"
        );
        let source = offline.join("replayed.kicad_pcb");
        std::fs::write(&source, input).unwrap();
        request["path"] = json!(source);
        let replay = offline.join("replay.etch");
        std::fs::write(&replay, member("project.etch")).unwrap();
        let rerun = Engine::new(replay, None).call("import", request).unwrap();
        let rerun = if let Some(file) = rerun["report"].as_str() {
            serde_json::from_slice::<Value>(&std::fs::read(file).unwrap()).unwrap()
        } else {
            rerun
        };
        assert_eq!(rerun["ready"], true);
        assert_eq!(rerun["preview"], original["preview"]);
        maps.push(rerun["preview"]["source_identities"].clone());
        digests.push(manifest["local_input"]["sha256"].clone());
    }
    assert_eq!(maps[0], maps[1]);
    assert_ne!(digests[0], digests[1]);
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_REMAP_SOURCE: &str =
    include_str!("fixtures/interchange/interchange_06.kicad_pcb");

#[test]
fn interchange_remap_fixture_round_trips_native_pad_ids_dimensions_and_two_net_groups() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_06.kicad_pcb");
    let path = root.join("remap-native.etch");
    std::fs::write(&source, INTERCHANGE_REMAP_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .unwrap()["revision"],
        1
    );
    let saved: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = saved.board(1).unwrap();
    assert_eq!(board.outline.unwrap().max, [30000, 20000]);
    assert_eq!(board.thickness_um(), 1600);
    assert_eq!(board.pad("U1.1").unwrap().a, [6000, 6000]);
    assert_eq!(board.pad("U2.2").unwrap().a, [9000, 12000]);
    assert_eq!(board.pad("U1.1").unwrap().diameter, 1200);
    assert_eq!(board.pad("U2.2").unwrap().diameter, 800);
    assert_eq!(json!(board.nets["DATA_A"]), json!(["U1.1", "U2.1"]));
    assert_eq!(json!(board.nets["DATA_B"]), json!(["U1.2", "U2.2"]));
    std::fs::remove_dir_all(root).unwrap();
}

fn interchange_read_import_report(reply: serde_json::Value) -> serde_json::Value {
    if let Some(file) = reply["report"].as_str() {
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    } else {
        reply
    }
}

#[test]
fn interchange_net_remap_evaluation_reports_both_sources_and_stable_pad_groups() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_06.kicad_pcb");
    let path = root.join("net-remap.etch");
    std::fs::write(&source, INTERCHANGE_REMAP_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    let request = json!({"format":"kicad_pcb","revision":0,"path":source,
        "options":{"net_aliases":{"DATA_A":"SHARED","DATA_B":"SHARED"}}});
    let mut preview = request.clone();
    preview["preview"] = json!(true);
    let report = interchange_read_import_report(engine.call("import", preview).unwrap());
    assert_eq!(report["ready"], false);
    let conflicts = report["preview"]["net_alias_conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["destination_net"], "SHARED");
    assert_eq!(
        conflicts[0]["sources"],
        json!([
            {"source_net":"DATA_A","stable_pad_ids":["U1.1","U2.1"]},
            {"source_net":"DATA_B","stable_pad_ids":["U1.2","U2.2"]}
        ])
    );
    let error = engine.call("import", request).unwrap_err();
    assert!(error.to_string().contains("both resolve to") && error.to_string().contains("SHARED"));
    assert!(!path.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_net_remap_inspection_explains_source_geometry_and_blocking_decision() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_06.kicad_pcb");
    let path = root.join("net-remap-review.etch");
    std::fs::write(&source, INTERCHANGE_REMAP_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":0,"path":source}),
        )
        .unwrap();
    let report=interchange_read_import_report(engine.call("inspect",json!({
        "view":"interchange_board_import","revision":0,"interchange_board_import":{"path":source,
        "options":{"net_aliases":{"DATA_A":"SHARED","DATA_B":"SHARED"}}}
    })).unwrap());
    assert_eq!(report["ready"], false);
    let conflict = &report["preview"]["net_alias_conflicts"][0];
    assert_eq!(conflict["source_file"], "interchange_06.kicad_pcb");
    assert_eq!(
        conflict["rule"],
        "distinct_source_nets_require_distinct_destinations"
    );
    assert_eq!(conflict["decision"], "blocked");
    assert_eq!(
        conflict["pads"],
        json!([
            {"pad_id":"U1.1","center_um":[6000,6000],"diameter_um":1200},
            {"pad_id":"U2.1","center_um":[6000,12000],"diameter_um":1200},
            {"pad_id":"U1.2","center_um":[9000,6000],"diameter_um":800},
            {"pad_id":"U2.2","center_um":[9000,12000],"diameter_um":800}
        ])
    );
    assert_eq!(report["preview"]["connectivity"]["matches"], true);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_separate_remap_destinations_preserve_both_source_terminal_groups_and_saved_bytes() {
    use serde_json::json;
    let root = cli_path_workspace();
    let source = root.join("interchange_06.kicad_pcb");
    let path = root.join("remap-separate.etch");
    std::fs::write(&source, INTERCHANGE_REMAP_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":0,"path":source}),
        )
        .unwrap();
    let saved = std::fs::read(&path).unwrap();
    let options = json!({"net_aliases":{"DATA_A":"LOCAL_A","DATA_B":"LOCAL_B"}});
    let report=interchange_read_import_report(engine.call("inspect",json!({
        "view":"interchange_board_import","revision":0,"interchange_board_import":{"path":source,"options":options}
    })).unwrap());
    assert_eq!(report["ready"], true);
    assert!(report["preview"]["net_alias_conflicts"].is_null());
    assert_eq!(report["preview"]["connectivity"]["matches"], true);
    assert_eq!(
        report["preview"]["conversion_manifest"]["nets"],
        json!([
            {"logical_label":"DATA_A","native_id":"LOCAL_A","contacts":["U1.1","U2.1"]},
            {"logical_label":"DATA_B","native_id":"LOCAL_B","contacts":["U1.2","U2.2"]}
        ])
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    let applied = root.join("clean-remap.etch");
    assert_eq!(
        Engine::new(&applied, None)
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,
        "path":source,"options":options})
            )
            .unwrap()["revision"],
        1
    );
    let imported: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(applied).unwrap()).unwrap();
    let board = imported.board(1).unwrap();
    assert_eq!(json!(board.nets["LOCAL_A"]), json!(["U1.1", "U2.1"]));
    assert_eq!(json!(board.nets["LOCAL_B"]), json!(["U1.2", "U2.2"]));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_net_remap_evidence_replays_conflict_and_terminal_groups_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let source = root.join("interchange_06.kicad_pcb");
    let path = root.join("remap-proof.etch");
    std::fs::write(&source, INTERCHANGE_REMAP_SOURCE).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":0,"path":source}),
        )
        .unwrap();
    let saved = std::fs::read(&path).unwrap();
    let proof=engine.call("import",json!({"format":"kicad_pcb","revision":0,"path":source,
        "preview":true,"evidence":true,"options":{"net_aliases":{"DATA_A":"SHARED","DATA_B":"SHARED"}}})).unwrap();
    assert_eq!(proof["ready"], false);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    let relocated = offline.join("remap-review.zip");
    std::fs::copy(proof["evidence"].as_str().unwrap(), &relocated).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(relocated).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let input = member("asset.kicad_pcb");
    assert_eq!(manifest["source"]["revision"], 0);
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&input))
    );
    assert_eq!(
        request["options"]["net_aliases"],
        json!({"DATA_A":"SHARED","DATA_B":"SHARED"})
    );
    let source = offline.join("asset.kicad_pcb");
    let replay = offline.join("replay.etch");
    std::fs::write(&source, input).unwrap();
    std::fs::write(&replay, member("project.etch")).unwrap();
    request["path"] = json!(source);
    let output =
        interchange_read_import_report(Engine::new(replay, None).call("import", request).unwrap());
    assert_eq!(output["ready"], false);
    assert_eq!(
        output["preview"]["net_alias_conflicts"],
        original["preview"]["net_alias_conflicts"]
    );
    assert_eq!(
        output["preview"]["conversion_manifest"],
        original["preview"]["conversion_manifest"]
    );
    assert_eq!(
        output["preview"]["net_alias_conflicts"][0]["sources"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_CROSSCHECK_SOURCE: &str = include_str!("fixtures/interchange/interchange_07.net");

fn interchange_crosscheck_fixture(path: &std::path::Path, source: &std::path::Path) {
    use serde_json::{Value, json};
    let edits: Value =
        serde_json::from_str(include_str!("fixtures/interchange/interchange_07.json")).unwrap();
    std::fs::write(source, INTERCHANGE_CROSSCHECK_SOURCE).unwrap();
    assert_eq!(
        Engine::new(path, None)
            .call("apply", json!({"revision":0,"edits":edits}))
            .unwrap()["revision"],
        1
    );
}

#[test]
fn interchange_board_netlist_fixture_round_trips_three_pads_and_two_declared_terminals() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("board-netlist.etch");
    let source = root.join("interchange_07.net");
    interchange_crosscheck_fixture(&path, &source);
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = project.board(1).unwrap();
    assert_eq!(board.outline.unwrap().max, [30000, 20000]);
    for (id, x, net) in [
        ("1", 6000, "DATA"),
        ("2", 8000, "GND"),
        ("3", 10000, "RESET_N"),
    ] {
        let endpoint = format!("U1.{id}");
        let pad = board.pad(&endpoint).unwrap();
        assert_eq!(pad.a, [x, 8000]);
        assert_eq!(pad.diameter, 800);
        assert!(board.nets[net].contains(&endpoint));
    }
    let report = interchange_read_import_report(
        Engine::new(path, None)
            .call(
                "import",
                json!({
                    "format":"kicad_netlist","revision":1,"path":source,"preview":true
                }),
            )
            .unwrap(),
    );
    let nets = report["preview"]["objects"].as_array().unwrap();
    assert_eq!(nets.len(), 2);
    assert_eq!(nets[0]["pins"], json!(["U1.1"]));
    assert_eq!(nets[1]["pins"], json!(["U1.2"]));
    std::fs::remove_dir_all(root).unwrap();
}

fn interchange_netlist_crosscheck(engine: &Engine, path: &std::path::Path) -> serde_json::Value {
    use serde_json::json;
    engine
        .call(
            "inspect",
            json!({"view":"interchange_netlist_crosscheck","revision":1,
        "interchange_netlist_crosscheck":{"path":path}}),
        )
        .unwrap()
}

#[test]
fn interchange_board_netlist_crosscheck_evaluates_only_the_missing_u1_pin() {
    let root = cli_path_workspace();
    let path = root.join("board-netlist-crosscheck.etch");
    let source = root.join("interchange_07.net");
    interchange_crosscheck_fixture(&path, &source);
    let report = interchange_netlist_crosscheck(&Engine::new(path, None), &source);
    assert_eq!(report["matches"], false);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["endpoint"], "U1.3");
    assert_eq!(findings[0]["kind"], "missing");
    assert_eq!(findings[0]["physical"]["net"], "RESET_N");
    assert_eq!(findings[0]["physical"]["pad"], "U1.3");
    assert!(findings[0]["declared"]["net"].is_null());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_board_netlist_inspection_traces_physical_measurement_source_file_and_rule() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let root = cli_path_workspace();
    let path = root.join("board-netlist-review.etch");
    let source = root.join("interchange_07.net");
    interchange_crosscheck_fixture(&path, &source);
    let report = interchange_netlist_crosscheck(&Engine::new(path, None), &source);
    assert_eq!(report["board_source"]["revision"], 1);
    assert_eq!(
        report["board_source"]["snapshot_id"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    let row = &report["findings"][0];
    assert_eq!(row["rule"], "physical_and_declared_pad_net_membership");
    assert_eq!(
        row["physical"],
        json!({"pad":"U1.3","net":"RESET_N","center_um":[10000,8000],"diameter_um":800})
    );
    assert_eq!(row["declared"]["source_file"], "interchange_07.net");
    assert_eq!(
        row["declared"]["source_sha256"],
        format!("{:x}", Sha256::digest(INTERCHANGE_CROSSCHECK_SOURCE))
    );
    assert_eq!(row["declared"]["source_nets"], json!([]));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_declaring_the_missing_contact_on_another_net_changes_only_its_finding() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("board-netlist-mismatch.etch");
    let source = root.join("interchange_07.net");
    interchange_crosscheck_fixture(&path, &source);
    let saved = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let before = interchange_netlist_crosscheck(&engine, &source);
    assert_eq!(before["findings"][0]["kind"], "missing");
    let changed = INTERCHANGE_CROSSCHECK_SOURCE.replace(
        "(node (ref \"U1\") (pin \"1\"))",
        "(node (ref \"U1\") (pin \"1\")) (node (ref \"U1\") (pin \"3\"))",
    );
    assert_ne!(changed, INTERCHANGE_CROSSCHECK_SOURCE);
    std::fs::write(&source, changed).unwrap();
    let after = interchange_netlist_crosscheck(&engine, &source);
    assert_eq!(after["findings"].as_array().unwrap().len(), 1);
    let row = &after["findings"][0];
    assert_eq!(row["kind"], "mismatched");
    assert_eq!(row["endpoint"], "U1.3");
    assert_eq!(row["physical"], before["findings"][0]["physical"]);
    assert_eq!(row["declared"]["net"], "DATA");
    assert_eq!(row["declared"]["source_nets"], json!(["DATA"]));
    assert_eq!(before["board_source"], after["board_source"]);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_board_netlist_evidence_replays_both_inputs_and_the_missing_member() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = root.join("board-netlist-proof.etch");
    let source = root.join("interchange_07.net");
    interchange_crosscheck_fixture(&path, &source);
    let engine = Engine::new(&path, None);
    let proof = engine
        .call(
            "inspect",
            json!({"view":"interchange_netlist_crosscheck","revision":1,
        "interchange_netlist_crosscheck":{"path":source,"evidence":true}}),
        )
        .unwrap();
    let moved = offline.join("netlist-proof.zip");
    std::fs::copy(proof["evidence"].as_str().unwrap(), &moved).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(moved).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let original: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let input = member("declared.net");
    assert_eq!(manifest["source"], proof["board_source"]);
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&input))
    );
    assert_eq!(
        request["interchange_netlist_crosscheck"]["source_file"],
        "interchange_07.net"
    );
    let source = offline.join("declaration.net");
    std::fs::write(&source, input).unwrap();
    let replay = offline.join("board.etch");
    std::fs::write(&replay, member("project.etch")).unwrap();
    request["interchange_netlist_crosscheck"]["path"] = json!(source);
    let replay_bytes = std::fs::read(&replay).unwrap();
    let result = Engine::new(&replay, None).call("inspect", request).unwrap();
    assert_eq!(
        result["board_source"]["snapshot_id"],
        proof["board_source"]["snapshot_id"]
    );
    assert_eq!(result["findings"], original["findings"]);
    assert_eq!(result["findings"][0]["endpoint"], "U1.3");
    assert_eq!(std::fs::read(replay).unwrap(), replay_bytes);
    std::fs::remove_dir_all(offline).unwrap();
}

const INTERCHANGE_RECOVERY_SOURCE: &str =
    include_str!("fixtures/interchange/interchange_08.kicad_pcb");

fn interchange_recovery_fixture(
    path: &std::path::Path,
    source: &std::path::Path,
) -> serde_json::Value {
    std::fs::write(
        path,
        serde_json::to_vec(&etchline::project::Project::default()).unwrap(),
    )
    .unwrap();
    std::fs::write(source, INTERCHANGE_RECOVERY_SOURCE).unwrap();
    serde_json::from_str(include_str!("fixtures/interchange/interchange_08.json")).unwrap()
}

#[test]
fn interchange_import_recovery_fixture_retains_native_repair_geometry_and_exact_input_byte() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("repaired-import.etch");
    let source = root.join("interchange_08.kicad_pcb");
    let expected = interchange_recovery_fixture(&path, &source);
    let mut corrected = std::fs::read(&source).unwrap();
    let offset = expected["byte_offset"].as_u64().unwrap() as usize;
    assert_eq!(corrected.remove(offset), b')');
    assert!(offset > INTERCHANGE_RECOVERY_SOURCE.chars().count() - 2);
    std::fs::write(&source, corrected).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .unwrap()["revision"],
        1
    );
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = reopened.board(1).unwrap();
    let track = &board.tracks[expected["track_id"].as_str().unwrap()];
    assert_eq!(
        json!(board.outline.unwrap().max),
        expected["outline_max_um"]
    );
    assert_eq!(json!(board.thickness_um()), expected["thickness_um"]);
    assert_eq!(json!(track.a), expected["track_start_um"]);
    assert_eq!(json!(track.b), expected["track_end_um"]);
    assert_eq!(json!(track.width), expected["width_um"]);
    assert_eq!(track.net, "SIGNAL");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_failed_import_reports_the_original_utf8_byte_offset_and_preserves_project() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("malformed-import.etch");
    let source = root.join("interchange_08.kicad_pcb");
    let expected = interchange_recovery_fixture(&path, &source);
    let original = std::fs::read(&path).unwrap();
    let engine = Engine::new(&path, None);
    let request = json!({"format":"kicad_pcb","revision":0,"path":source});
    let error = engine.call("import", request).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unexpected closing KiCad parenthesis")
    );
    let typed =
        serde_json::to_value(error.downcast_ref::<etchline::error::CallError>().unwrap()).unwrap();
    assert_eq!(typed["code"], "invalid_import");
    assert_eq!(typed["current_revision"], 0);
    let syntax = &typed["details"]["syntax_error"];
    assert_eq!(syntax["byte_offset"], expected["byte_offset"]);
    assert_eq!(syntax["line"], expected["line"]);
    assert_eq!(syntax["column"], expected["column"]);
    let report = interchange_identity_preview(&engine, &source, 0);
    assert_eq!(report["ready"], false);
    assert_eq!(report["preview"]["syntax_error"], *syntax);
    assert_eq!(std::fs::read(path).unwrap(), original);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_import_recovery_inspection_explains_offending_token_source_and_rule() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let root = cli_path_workspace();
    let path = root.join("failed-import-review.etch");
    let source = root.join("interchange_08.kicad_pcb");
    let expected = interchange_recovery_fixture(&path, &source);
    let engine = Engine::new(&path, None);
    let report = interchange_read_import_report(
        engine
            .call(
                "inspect",
                json!({"view":"interchange_board_import",
        "revision":0,"interchange_board_import":{"path":source}}),
            )
            .unwrap(),
    );
    assert_eq!(report["ready"], false);
    let diagnostic = &report["preview"]["syntax_error"];
    let offset = expected["byte_offset"].as_u64().unwrap();
    assert_eq!(diagnostic["source_file"], "interchange_08.kicad_pcb");
    assert_eq!(
        diagnostic["source_sha256"],
        format!("{:x}", Sha256::digest(INTERCHANGE_RECOVERY_SOURCE))
    );
    assert_eq!(
        diagnostic["source_bytes"],
        INTERCHANGE_RECOVERY_SOURCE.len()
    );
    assert_eq!(diagnostic["source_byte_range"], json!([offset, offset + 1]));
    assert_eq!(diagnostic["token"], ")");
    assert_eq!(diagnostic["rule"], "one_complete_kicad_sexpression");
    assert_eq!(diagnostic["decision"], "blocked_before_revision_publish");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_repair_at_reported_byte_preserves_failed_input_and_publishes_one_new_revision() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("failed-import-retry.etch");
    let source = root.join("interchange_08.kicad_pcb");
    interchange_recovery_fixture(&path, &source);
    let original = std::fs::read(&path).unwrap();
    let malformed = std::fs::read(&source).unwrap();
    let engine = Engine::new(&path, None);
    assert!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":source})
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let report = interchange_identity_preview(&engine, &source, 0);
    let range = report["preview"]["syntax_error"]["source_byte_range"]
        .as_array()
        .unwrap();
    let start = range[0].as_u64().unwrap() as usize;
    let end = range[1].as_u64().unwrap() as usize;
    assert_eq!(&malformed[start..end], b")");
    let mut corrected = malformed.clone();
    corrected.drain(start..end);
    let repair = root.join("interchange_08-corrected.kicad_pcb");
    std::fs::write(&repair, corrected).unwrap();
    assert_eq!(
        interchange_identity_preview(&engine, &repair, 0)["ready"],
        true
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(
        engine
            .call(
                "import",
                json!({"format":"kicad_pcb","revision":0,"path":repair})
            )
            .unwrap()["revision"],
        1
    );
    let project: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(project.head(), 1);
    assert_eq!(
        project.board(0).unwrap(),
        &etchline::model::Board::default()
    );
    assert!(
        project
            .board(1)
            .unwrap()
            .tracks
            .contains_key("KiCadCopper1")
    );
    assert_eq!(std::fs::read(source).unwrap(), malformed);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interchange_failed_import_evidence_replays_the_same_source_error_and_repair_after_relocation() {
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = root.join("failed-import-evidence.etch");
    let source = root.join("interchange_08.kicad_pcb");
    interchange_recovery_fixture(&path, &source);
    let saved = std::fs::read(&path).unwrap();
    let proof = Engine::new(&path, None)
        .call(
            "import",
            json!({"format":"kicad_pcb","revision":0,
        "path":source,"preview":true,"evidence":true}),
        )
        .unwrap();
    assert_eq!(proof["ready"], false);
    assert_eq!(std::fs::read(path).unwrap(), saved);
    let moved = offline.join("recovery.zip");
    std::fs::copy(proof["evidence"].as_str().unwrap(), &moved).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(moved).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let old: Value = serde_json::from_slice(&member("review.json")).unwrap();
    let mut request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let input = member("asset.kicad_pcb");
    assert_eq!(manifest["source"]["revision"], 0);
    assert_eq!(
        manifest["local_input"]["sha256"],
        format!("{:x}", Sha256::digest(&input))
    );
    assert_eq!(
        request["options"]["identity_source"],
        "interchange_08.kicad_pcb"
    );
    let source = offline.join("bad-board.kicad_pcb");
    let path = offline.join("native.etch");
    std::fs::write(&source, &input).unwrap();
    std::fs::write(&path, member("project.etch")).unwrap();
    request["path"] = json!(source);
    let engine = Engine::new(&path, None);
    let reopened = std::fs::read(&path).unwrap();
    let replay = interchange_read_import_report(engine.call("import", request.clone()).unwrap());
    assert_eq!(replay["ready"], false);
    let syntax = &replay["preview"]["syntax_error"];
    assert_eq!(*syntax, old["preview"]["syntax_error"]);
    request["preview"] = json!(false);
    assert!(engine.call("import", request.clone()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), reopened);
    let mut repaired = input;
    assert_eq!(
        repaired.remove(syntax["byte_offset"].as_u64().unwrap() as usize),
        b')'
    );
    let corrected = offline.join("corrected-board.kicad_pcb");
    std::fs::write(&corrected, repaired).unwrap();
    request["path"] = json!(corrected);
    assert_eq!(engine.call("import", request).unwrap()["revision"], 1);
    std::fs::remove_dir_all(offline).unwrap();
}

#[test]
fn mechanical_mating_sweep_fixture_round_trips_boxes_limits_and_native_paths() {
    use serde_json::{Value, json};

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/mechanical/mechanical_01.json")).unwrap();
    let workspace = cli_path_workspace();
    let path = workspace.join("mechanical.etch");
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();

    // Read the serialized public project representation, so this also catches
    // loss or unit conversion errors across the native project round trip.
    let persisted: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let board = serde_json::to_value(persisted.board(1).unwrap()).unwrap();
    let mechanical = &board["mechanical"];
    let expected = &fixture["expected"];
    assert_eq!(
        mechanical["mating_clearances"]["plug"]["min_um"],
        expected["clearance_min_um"]
    );
    assert_eq!(
        mechanical["mating_clearances"]["plug"]["max_um"],
        expected["clearance_max_um"]
    );
    assert_eq!(
        mechanical["enclosure_envelopes"]["C2"]["min_um"],
        expected["enclosure_min_um"]
    );
    assert_eq!(
        mechanical["enclosure_envelopes"]["C2"]["max_um"],
        expected["enclosure_max_um"]
    );
    assert_eq!(mechanical["enclosure_envelopes"]["C2"]["enabled"], true);
    assert_eq!(
        mechanical["mating_approaches"]["x-forward"]["offsets_um"],
        json!([[0, 0, 0], [8000, 0, 0]])
    );
    assert_eq!(
        mechanical["mating_approaches"]["y-clear"]["offsets_um"],
        json!([[0, 0, 0], [0, 8000, 0]])
    );

    assert_eq!(mechanical["mating_clearances"]["plug"]["component"], "J1");
    assert_eq!(mechanical["enclosure_envelopes"]["C2"]["datum"], "origin");
    assert_eq!(board["assembly_datums"]["origin"], json!([0, 0]));
    std::fs::remove_dir_all(workspace).unwrap();
}

fn inspect_mechanical_cases(engine: &Engine, revision: u64) -> serde_json::Value {
    use serde_json::json;
    let result = engine
        .call("inspect", json!({"view":"mechanical","revision":revision}))
        .unwrap();
    serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap()).unwrap()
}

#[test]
fn connector_sweep_checks_the_continuous_motion_and_finds_the_first_wall_contact() {
    use serde_json::json;
    let workspace = cli_path_workspace();
    let path = workspace.join("connector-sweep.etch");
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/mechanical/mechanical_01.json")).unwrap();
    let engine = Engine::new(&path, None);
    assert_eq!(
        engine
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    let report = inspect_mechanical_cases(&engine, 1);
    let paths = report["connector_sweeps"].as_array().unwrap();
    assert_eq!(paths.len(), 2);
    let blocked = paths.iter().find(|row| row["status"] == "blocked").unwrap();
    let clear = paths.iter().find(|row| row["status"] == "clear").unwrap();
    assert_eq!(blocked["travel_um"].as_f64(), Some(8000.0));
    assert_eq!(blocked["hit"]["obstacle"], "C2");
    assert_eq!(blocked["hit"]["travel_um"].as_f64(), Some(5000.0));
    assert_eq!(blocked["hit"]["segment_index"], 0);
    assert_eq!(clear["travel_um"].as_f64(), Some(8000.0));
    assert!(clear["hit"].is_null());
    std::fs::remove_dir_all(workspace).unwrap();
}

#[test]
fn connector_sweep_inspection_traces_physical_boxes_path_and_contact_coordinate() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("connector-witness.etch");
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/mechanical/mechanical_01.json")).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    let report = inspect_mechanical_cases(&engine, 1);
    let forward = &report["connector_sweeps"][0];
    assert_eq!(forward["path"], "x-forward");
    assert_eq!(forward["component"], "J1");
    assert_eq!(forward["clearance"], "plug");
    assert_eq!(forward["rule"], "continuous_axis_aligned_envelope_contact");
    assert_eq!(
        forward["local_offsets_um"],
        json!([[0, 0, 0], [8000, 0, 0]])
    );
    assert_eq!(
        forward["hit"]["wall_board_bounds"]["min_um"],
        json!([5500.0, -2000.0, 0.0])
    );
    assert_eq!(forward["hit"]["offset_um"], json!([5000.0, 0.0, 0.0]));
    assert_eq!(forward["hit"]["witness_um"], json!([5500.0, -500.0, 800.0]));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn connector_sweep_reverse_preserves_saved_state_changes_witness_and_keeps_selected_path() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("reverse-witness.etch");
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/mechanical/mechanical_01.json")).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    let saved = std::fs::read(&path).unwrap();
    let pre = inspect_mechanical_cases(&engine, 1);
    let result = engine
        .call(
            "inspect",
            json!({"view":"mechanical","revision":1,
        "connector_sweep":{"path":"x-forward","reverse":true}}),
        )
        .unwrap();
    let post: serde_json::Value =
        serde_json::from_slice(&std::fs::read(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let paths = post["connector_sweeps"].as_array().unwrap();
    assert_eq!(paths.len(), 1);
    let reverse = &paths[0];
    assert_eq!(reverse["direction"], "reverse");
    assert_eq!(reverse["path"], pre["connector_sweeps"][0]["path"]);
    assert_eq!(
        reverse["board_offsets_um"],
        json!([[8000.0, 0.0, 0.0], [0.0, 0.0, 0.0]])
    );
    assert_eq!(reverse["hit"]["obstacle"], "C2");
    assert_eq!(reverse["hit"]["travel_um"].as_f64(), Some(2000.0));
    assert_eq!(reverse["hit"]["witness_um"], json!([6000.0, -500.0, 800.0]));
    assert_ne!(
        reverse["hit"]["witness_um"],
        pre["connector_sweeps"][0]["hit"]["witness_um"]
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn connector_sweep_evidence_reopens_with_the_same_wall_witness_after_relocation() {
    use serde_json::{Value, json};
    use std::io::Read;
    let root = cli_path_workspace();
    let offline = cli_path_workspace();
    let path = root.join("connector-evidence.etch");
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/mechanical/mechanical_01.json")).unwrap();
    let engine = Engine::new(&path, None);
    engine
        .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
        .unwrap();
    let receipt = engine
        .call(
            "inspect",
            json!({"view":"mechanical","revision":1,
        "connector_sweep":{"path":"x-forward","evidence":true}}),
        )
        .unwrap();
    let proof = offline.join("connector-review.zip");
    std::fs::copy(receipt["evidence"].as_str().unwrap(), &proof).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(proof).unwrap()).unwrap();
    let mut member = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let manifest: Value = serde_json::from_slice(&member("manifest.json")).unwrap();
    let request: Value = serde_json::from_slice(&member("request.json")).unwrap();
    let recorded: Value = serde_json::from_slice(&member("review.json")).unwrap();
    assert_eq!(manifest["source"]["revision"], 1);
    assert_eq!(request["connector_sweep"]["path"], "x-forward");
    assert_eq!(request["revision"], manifest["replay_revision"]);
    assert_eq!(recorded[0]["component"], "J1");
    assert_eq!(recorded[0]["hit"]["obstacle"], "C2");
    assert_eq!(recorded[0]["hit"]["travel_um"].as_f64(), Some(5000.0));
    let replay = offline.join("connector.etch");
    std::fs::write(&replay, member("project.etch")).unwrap();
    let replay = Engine::new(replay, None).call("inspect", request).unwrap();
    let replay: Value =
        serde_json::from_slice(&std::fs::read(replay["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(replay["connector_sweeps"], recorded);
    std::fs::remove_dir_all(offline).unwrap();
}

const FASTENER_SWEEP_FIXTURE: &str = include_str!("fixtures/mechanical/mechanical_02.json");

fn fastener_sweep_fixture(path: &std::path::Path) -> serde_json::Value {
    use serde_json::json;
    let fixture: serde_json::Value = serde_json::from_str(FASTENER_SWEEP_FIXTURE).unwrap();
    assert_eq!(
        Engine::new(path, None)
            .call("apply", json!({"revision":0,"edits":fixture["initial"]}))
            .unwrap()["revision"],
        1
    );
    fixture
}

#[test]
fn mechanical_02_fastener_access_native_inputs_survive_public_save_and_reopen() {
    use serde_json::json;
    let root = cli_path_workspace();
    let path = root.join("fastener-assembly.etch");
    let fixture = fastener_sweep_fixture(&path);
    let reopened: etchline::project::Project =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let board = reopened.board(1).unwrap();
    let native = serde_json::to_value(board).unwrap();
    let case = &fixture["access_case"];
    assert_eq!(board.outline.unwrap().max, [24000, 18000]);
    assert_eq!(native["assembly_datums"]["board"], json!([0, 0]));
    assert_eq!(
        native["mechanical"]["mounting_features"]["M2"],
        json!({"datum":"board",
        "kind":"screw_head","at_um":[10000,10000,1400],"diameter_um":4000,"height_um":800})
    );
    assert_eq!(board.components["C7"].at, [13450, 10000]);
    assert_eq!(board.components["C7"].part, "C-0805");
    assert_eq!(board.components["C7"].library_revision, 1);
    assert_eq!(case["driver_length_mm"], 8);
    assert_eq!(case["driver_width_mm"], 3);
    assert_eq!(case["narrow_driver_width_mm"], 1);
    assert_eq!(case["poses"][0]["axis_end_board_mm"], json!([10, 10, 1.4]));
    assert_eq!(
        case["poses"][1]["axis_origin_board_mm"],
        json!([11.7, 10, 9.4])
    );
    std::fs::remove_dir_all(root).unwrap();
}
