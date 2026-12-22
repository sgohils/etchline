#[path = "support/mcp.rs"]
mod mcp;
#[path = "support/report.rs"]
mod report;

use etchline::engine::Engine;
use serde_json::{Value, json};
use std::fs;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_etchline");

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "etchline-dfm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

fn edits(preset: &str) -> Value {
    json!([
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"dfm_preset","preset":preset},
        {"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.25,"minimum_copper_edge_clearance_mm":0.4,"minimum_mask_web_mm":0.1,"stencil_thickness_mm":0.15,"minimum_paste_area_ratio":1.0,"trace_current_copper_thickness_mm":0.035,"trace_current_temperature_rise_c":10,"microstrip_reference_plane_distance_mm":0.18,"microstrip_relative_permittivity":4.2,"stripline_plane_separation_mm":1.0,"stripline_relative_permittivity":5.6,"maximum_drill_aspect_ratio":4.0}}
    ])
}

fn cli(args: &[&str]) -> Value {
    let output = Command::new(BIN).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fab_manifest(reply: &Value) -> Value {
    let mut archive = zip::ZipArchive::new(Cursor::new(
        fs::read(reply["zip"].as_str().unwrap()).unwrap(),
    ))
    .unwrap();
    let mut manifest = archive.by_name("manifest.json").unwrap();
    let mut contents = String::new();
    manifest.read_to_string(&mut contents).unwrap();
    serde_json::from_str(&contents).unwrap()
}

#[test]
fn fab_manifest_includes_opt_in_dfm_findings_without_changing_check_status() {
    let workspace = Workspace::new();
    let project = workspace.path("fab-dfm.etch");
    let mut session = mcp::Session::spawn(BIN, &project, &workspace.path("fab-artifacts"), None);
    let (legacy, _) = session.tool("export", json!({"revision":0,"format":"fab"}));
    assert!(fab_manifest(&legacy).get("dfm").is_none());

    let edits = json!([
        {"op":"outline","min":[0,0],"max":[10,8]},
        {"op":"dfm_preset","preset":"jlcpcb_standard"},
        {"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.25}},
        {"op":"footprint","id":"LAND","revision":1,"description":"Fab DFM test","source":"Etchline test","assembly":"smd","pads":{"1":{"at":[0,0],"diameter":0.5}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,4],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[6,4],"rotation":0,"side":"top"},
        {"op":"connect","net":"N","pads":["A.1","B.1"]},
        {"op":"track","id":"thin","net":"N","side":"top","from":[2,4],"to":[6,4],"width":0.2}
    ]);
    session.tool("apply", json!({"revision":0,"edits":edits}));
    let (exported, _) = session.tool("export", json!({"revision":1,"format":"fab"}));
    let manifest = fab_manifest(&exported);
    assert_eq!(
        manifest["checks"]["status"], "pass",
        "{}",
        manifest["checks"]["issues"]
    );
    assert_eq!(manifest["dfm"]["informational"], true);
    assert_eq!(manifest["dfm"]["preset"], "jlcpcb_standard");
    assert!(
        manifest["dfm"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "trace_width" && issue["items"] == json!(["track/thin"])
            })
    );
    session.close();
}

#[test]
fn dfm_profile_selection_and_report_match_across_mcp_and_cli() {
    let workspace = Workspace::new();
    let mcp_project = workspace.path("mcp.etch");
    let mut session =
        mcp::Session::spawn(BIN, &mcp_project, &workspace.path("mcp-artifacts"), None);
    let (schema, _) = session.tool("inspect", json!({"topic":"edit:dfm_preset"}));
    assert_eq!(
        schema["help"]["schema"]["properties"]["preset"]["enum"],
        json!([
            "etchline",
            "jlcpcb_standard",
            "pcbway_standard",
            "oshpark_two_layer"
        ]),
        "{schema}"
    );
    let rules_schema = session.tool("inspect", json!({"topic":"edit:dfm_rules"})).0;
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["minimum_trace_width_mm"]
            ["type"],
        "number"
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["minimum_mask_web_mm"]
            ["type"],
        "number"
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["minimum_copper_web_mm"]
            ["type"],
        "number"
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["minimum_paste_area_ratio"]
            ["exclusiveMinimum"],
        0
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["trace_current_temperature_rise_c"]
            ["exclusiveMinimum"],
        0
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["microstrip_relative_permittivity"]
            ["maximum"],
        128
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["stripline_relative_permittivity"]
            ["maximum"],
        128
    );
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["maximum_drill_aspect_ratio"]
            ["exclusiveMinimum"],
        0
    );
    let cli_rules_schema = cli(&[
        "inspect",
        mcp_project.to_str().unwrap(),
        "--help-topic",
        "edit:dfm_rules",
    ]);
    assert_eq!(
        cli_rules_schema["help"]["schema"],
        rules_schema["help"]["schema"]
    );
    session.tool(
        "apply",
        json!({"revision":0,"edits":edits("jlcpcb_standard")}),
    );
    let mcp_report = session
        .tool("inspect", json!({"revision":1,"view":"dfm"}))
        .0;
    assert_eq!(mcp_report["stencil_area_ratio"]["thickness_um"], 150);
    assert_eq!(
        mcp_report["trace_current_estimates"]["temperature_rise_milli_c"],
        10000
    );
    assert_eq!(mcp_report["trace_current_estimates"]["track_count"], 0);
    assert_eq!(
        mcp_report["microstrip_impedance_estimates"]["track_count"],
        0
    );
    assert_eq!(
        mcp_report["stripline_impedance_estimates"]["track_count"],
        0
    );
    assert_eq!(mcp_report["drill_aspect_ratio"]["issue_count"], 0);
    assert_eq!(mcp_report["preset"], "jlcpcb_standard");
    assert_eq!(mcp_report["rules_um"]["minimum_trace_width_um"], 250);
    assert_eq!(
        mcp_report["rules_um"]["minimum_copper_edge_clearance_um"],
        400
    );
    assert_eq!(mcp_report["overrides_um"]["minimum_trace_width_um"], 250);
    assert!(
        mcp_report["overrides_um"]
            .get("minimum_trace_spacing_um")
            .is_none()
    );

    let before = fs::read(&mcp_project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"dfm_preset","preset":"made_up"}
        ]}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before);
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"dfm_rules","rules":{"minimum_paste_area_ratio":0.66}}
        ]}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before);
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"dfm_rules","rules":{"minimum_drill_mm":0}}
        ]}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before);
    session.close();
    let mut malformed: Value = serde_json::from_slice(&fs::read(&mcp_project).unwrap()).unwrap();
    malformed["revisions"][1]["board"]["dfm_rules"]["minimum_drill_um"] = json!(-1);
    fs::write(&mcp_project, serde_json::to_vec(&malformed).unwrap()).unwrap();
    assert!(
        Engine::new(&mcp_project, None)
            .call("inspect", json!({"revision":1,"view":"dfm"}))
            .is_err()
    );

    let cli_project = workspace.path("cli.etch");
    let edit_file = workspace.path("edits.json");
    fs::write(
        &edit_file,
        serde_json::to_vec(&edits("jlcpcb_standard")).unwrap(),
    )
    .unwrap();
    cli(&[
        "apply",
        cli_project.to_str().unwrap(),
        "0",
        edit_file.to_str().unwrap(),
    ]);
    let inspected = cli(&["inspect", cli_project.to_str().unwrap(), "1", "--dfm"]);
    assert_eq!(inspected["preset"], mcp_report["preset"]);
    assert_eq!(inspected["rules_um"], mcp_report["rules_um"]);
    assert_eq!(inspected["overrides_um"], mcp_report["overrides_um"]);
    assert_eq!(
        inspected["stencil_area_ratio"],
        mcp_report["stencil_area_ratio"]
    );
    assert_eq!(
        inspected["trace_current_estimates"],
        mcp_report["trace_current_estimates"]
    );
    assert_eq!(
        inspected["microstrip_impedance_estimates"],
        mcp_report["microstrip_impedance_estimates"]
    );
    assert_eq!(
        inspected["stripline_impedance_estimates"],
        mcp_report["stripline_impedance_estimates"]
    );
}

#[test]
fn dfm_findings_match_across_mcp_and_cli() {
    let workspace = Workspace::new();
    let profile_edits = json!([
        {"op":"outline","min":[0,0],"max":[10,10]},
        {"op":"dfm_preset","preset":"jlcpcb_standard"},
        {"op":"dfm_rules","rules":{"minimum_trace_width_mm":0.25,"minimum_mask_web_mm":0.1,"minimum_copper_web_mm":1.2,"stencil_thickness_mm":0.15,"minimum_paste_area_ratio":1.0,"trace_current_copper_thickness_mm":0.035,"trace_current_temperature_rise_c":10,"microstrip_reference_plane_distance_mm":0.18,"microstrip_relative_permittivity":4.2,"stripline_plane_separation_mm":1.0,"stripline_relative_permittivity":5.6,"maximum_drill_aspect_ratio":4.0}},
        {"op":"footprint","id":"LAND","revision":1,"description":"DFM test land","source":"Etchline test","assembly":"smd","pads":{"1":{"at":[0,0],"diameter":0.1}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[1,1],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[1,1.1],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"LAND","library_revision":1,"at":[1,0.2],"rotation":0,"side":"top"},
        {"op":"place","id":"D","part":"LAND","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"E","part":"LAND","library_revision":1,"at":[8,8],"rotation":0,"side":"top"},
        {"op":"place","id":"F","part":"LAND","library_revision":1,"at":[8.15,8],"rotation":0,"side":"top"},
        {"op":"place","id":"G-anchor","part":"LAND","library_revision":1,"at":[2,2],"rotation":0,"side":"bottom"},
        {"op":"connect","net":"A","pads":["A.1"]},
        {"op":"connect","net":"B","pads":["B.1"]},
        {"op":"connect","net":"C","pads":["C.1"]},
        {"op":"connect","net":"D","pads":["D.1"]},
        {"op":"connect","net":"G","pads":["F.1"]},
        {"op":"connect","net":"G","pads":["G-anchor.1"]},
        {"op":"copper_pour","id":"narrow","net":"G","layer":"bottom","polygon":[[0,0],[4,0],[4,1.5],[6,1.5],[6,0],[10,0],[10,4],[6,4],[6,2.5],[4,2.5],[4,4],[0,4]],"connection":"solid"},
        {"op":"pad_apertures","pad":"E.1","settings":{"mask_expansion":0.05}},
        {"op":"pad_apertures","pad":"F.1","settings":{"mask_expansion":0.05}},
        {"op":"track","id":"thin-a","net":"A","side":"top","from":[1,1],"to":[9,1],"width":0.1},
        {"op":"track","id":"thin-b","net":"B","side":"top","from":[1,1.1],"to":[9,1.1],"width":0.1},
        {"op":"track","id":"edge","net":"C","side":"top","from":[1,0.2],"to":[9,0.2],"width":0.1},
        {"op":"via","id":"small-ring","net":"D","at":[5,5],"diameter":0.3,"drill":0.15},
        {"op":"hole","id":"small-drill","at":[7,7],"diameter":0.1}
    ]);

    let mcp_project = workspace.path("mcp-findings.etch");
    let mut session = mcp::Session::spawn(
        BIN,
        &mcp_project,
        &workspace.path("mcp-findings-artifacts"),
        None,
    );
    session.tool("apply", json!({"revision":0,"edits":profile_edits}));
    let mcp_report = session
        .tool("inspect", json!({"revision":1,"view":"dfm"}))
        .0;
    assert_eq!(mcp_report["stencil_area_ratio"]["thickness_um"], 150);
    assert!(
        mcp_report["drill_aspect_ratio"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["id"] == "via/small-ring" && issue["actual_ratio_milli"] == 10667)
    );
    assert!(
        mcp_report["microstrip_impedance_estimates"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|track| track["track"] == "thin-a"
                && track["characteristic_impedance_milli_ohm"] == 93603)
    );
    assert_eq!(
        mcp_report["stripline_impedance_estimates"]["track_count"],
        0
    );
    assert!(
        !mcp_report["stripline_impedance_estimates"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        mcp_report["trace_current_estimates"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|track| track["track"] == "thin-a" && track["estimated_current_a_milli"] == 450)
    );
    assert!(
        mcp_report["stencil_area_ratio"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "paste_area_ratio"
                && issue["actual_ratio_milli"].as_i64().unwrap() < 1000)
    );
    session.close();

    let cli_project = workspace.path("cli-findings.etch");
    let edit_file = workspace.path("findings.json");
    fs::write(&edit_file, serde_json::to_vec(&profile_edits).unwrap()).unwrap();
    cli(&[
        "apply",
        cli_project.to_str().unwrap(),
        "0",
        edit_file.to_str().unwrap(),
    ]);
    let cli_report = cli(&["inspect", cli_project.to_str().unwrap(), "1", "--dfm"]);

    assert_eq!(cli_report["issues"], mcp_report["issues"]);
    assert!(
        cli_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["code"] == "trace_width" && issue["minimum_um"] == 250 })
    );
    let codes: Vec<_> = cli_report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["code"].as_str().unwrap())
        .collect();
    for expected in [
        "trace_width",
        "trace_spacing",
        "copper_to_edge",
        "annular_ring",
        "drill_size",
        "mask_web",
        "copper_web",
    ] {
        assert!(codes.contains(&expected), "missing {expected}: {codes:?}");
    }
    assert!(
        cli_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "mask_web"
                    && issue["items"] == json!(["E.1", "F.1"])
                    && issue["actual_um"] == -50
                    && issue["minimum_um"] == 100
            }),
        "{}",
        cli_report["issues"]
    );
    assert!(
        cli_report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["code"] == "copper_web"
                    && issue["items"] == json!(["pour/narrow/region/0"])
                    && issue["actual_um"].as_i64().unwrap() < 1200
                    && issue["minimum_um"] == 1200
            }),
        "{}",
        cli_report["issues"]
    );
}

#[test]
fn paste_aperture_web_is_opt_in_side_aware_and_variant_aware() {
    let workspace = Workspace::new();
    let edits = json!([
        {"op":"outline","min":[0,0],"max":[10,5]},
        {"op":"footprint","id":"LAND","revision":1,"description":"Paste web test","source":"Etchline test","assembly":"smd","pads":{"1":{"at":[0,0],"diameter":0.6}}},
        {"op":"place","id":"A","part":"LAND","library_revision":1,"at":[2,2],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"LAND","library_revision":1,"at":[2.55,2],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"LAND","library_revision":1,"at":[4,2],"rotation":0,"side":"top"},
        {"op":"place","id":"D","part":"LAND","library_revision":1,"at":[4.7,2],"rotation":0,"side":"top"},
        {"op":"place","id":"E","part":"LAND","library_revision":1,"at":[2.55,2],"rotation":0,"side":"bottom"},
        {"op":"place","id":"F","part":"LAND","library_revision":1,"at":[4.5,2],"rotation":0,"side":"top"},
        {"op":"pad_apertures","pad":"F.1","settings":{"paste_enabled":false}},
        {"op":"assembly_variant","name":"without-a","populate":{"A":false}},
        {"op":"dfm_rules","rules":{"minimum_paste_web_mm":0.2}}
    ]);

    let mcp_project = workspace.path("mcp-paste-web.etch");
    let mut session = mcp::Session::spawn(
        BIN,
        &mcp_project,
        &workspace.path("mcp-paste-web-artifacts"),
        None,
    );
    let no_rule = session
        .tool("inspect", json!({"revision":0,"view":"dfm"}))
        .0;
    assert!(no_rule.get("paste_aperture_web").is_none());
    let rules_schema = session.tool("inspect", json!({"topic":"edit:dfm_rules"})).0;
    assert_eq!(
        rules_schema["help"]["schema"]["properties"]["rules"]["properties"]["minimum_paste_web_mm"]
            ["type"],
        "number"
    );
    session.tool("apply", json!({"revision":0,"edits":edits}));
    let mcp_report = session
        .tool("inspect", json!({"revision":1,"view":"dfm"}))
        .0;
    let archive: Value = serde_json::from_slice(&fs::read(&mcp_project).unwrap()).unwrap();
    assert_eq!(archive["format"], 6);
    let old_format_project = workspace.path("old-paste-web-format.etch");
    let mut old_format_archive = archive;
    old_format_archive["format"] = json!(5);
    fs::write(
        &old_format_project,
        serde_json::to_vec(&old_format_archive).unwrap(),
    )
    .unwrap();
    let old_format_error = Engine::new(&old_format_project, None)
        .call("inspect", json!({"revision":1,"view":"dfm"}))
        .unwrap_err()
        .to_string();
    assert!(
        old_format_error.contains("minimum paste aperture web requires Etchline project format 6")
    );
    let issues = mcp_report["paste_aperture_web"]["issues"]
        .as_array()
        .unwrap();
    assert_eq!(issues.len(), 2, "{mcp_report}");
    assert!(
        issues
            .iter()
            .any(|issue| { issue["items"] == json!(["A.1", "B.1"]) && issue["actual_um"] == -50 })
    );
    assert!(
        issues
            .iter()
            .any(|issue| { issue["items"] == json!(["C.1", "D.1"]) && issue["actual_um"] == 100 })
    );
    assert!(issues.iter().all(|issue| issue["side"] == "top"));
    let without_a = &mcp_report["paste_aperture_web_variants"]["without-a"];
    assert_eq!(without_a["issue_count"], 1);
    assert_eq!(without_a["issues"][0]["items"], json!(["C.1", "D.1"]));

    let before_invalid_edit = fs::read(&mcp_project).unwrap();
    let (rejected, _) = session.request(
        "tools/call",
        json!({"name":"apply","arguments":{"revision":1,"edits":[
            {"op":"dfm_rules","rules":{"minimum_paste_web_mm":0}}
        ]}}),
    );
    assert_eq!(rejected["isError"], true);
    assert_eq!(fs::read(&mcp_project).unwrap(), before_invalid_edit);

    session.close();
    let cli_project = workspace.path("cli-paste-web.etch");
    let edit_file = workspace.path("paste-web-edits.json");
    fs::write(&edit_file, serde_json::to_vec(&edits).unwrap()).unwrap();
    cli(&[
        "apply",
        cli_project.to_str().unwrap(),
        "0",
        edit_file.to_str().unwrap(),
    ]);
    let cli_report = cli(&["inspect", cli_project.to_str().unwrap(), "1", "--dfm"]);
    assert_eq!(
        cli_report["paste_aperture_web"],
        mcp_report["paste_aperture_web"]
    );
    assert_eq!(
        cli_report["paste_aperture_web_variants"],
        mcp_report["paste_aperture_web_variants"]
    );
}

#[test]
fn finished_hole_web_measures_separation_of_unequal_tool_radii() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, change| {
        edit(
            board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    apply(
        &mut board,
        json!({"op":"hole","id":"wide","at":[3,3],"diameter":0.8}),
    );
    apply(
        &mut board,
        json!({"op":"hole","id":"narrow","at":[4,3],"diameter":0.4}),
    );
    let findings = |board: &Board| etchline::dfm::evaluate(board, etchline::dfm::Preset::Etchline);
    assert!(
        findings(&board)
            .iter()
            .all(|issue| issue.code != "hole_web")
    );
    apply(
        &mut board,
        json!({"op":"dfm_rules","rules":{"minimum_hole_web_mm":0.4}}),
    );
    assert!(
        findings(&board)
            .iter()
            .all(|issue| issue.code != "hole_web")
    );
    apply(
        &mut board,
        json!({"op":"dfm_rules","rules":{"minimum_hole_web_mm":0.401}}),
    );
    let found = findings(&board)
        .into_iter()
        .find(|issue| issue.code == "hole_web")
        .unwrap();
    assert_eq!(found.actual_um, 400);
    assert_eq!(found.items, ["hole/narrow", "hole/wide"]);
}

#[test]
fn slot_web_uses_the_near_endcap_instead_of_the_slot_center() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_slot","id":"channel","slot":{"center":[5,5],"width":0.6,"length":4,"rotation":0}}),
        json!({"op":"hole","id":"round","at":[7.5,5],"diameter":0.4}),
        json!({"op":"dfm_rules","rules":{"minimum_slot_to_hole_web_mm":0.31}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let web = issues
        .iter()
        .find(|issue| issue.code == "slot_to_hole_web")
        .unwrap();
    assert_eq!(web.actual_um, 300);
    assert_eq!(web.items, ["hole/channel", "hole/round"]);
}

#[test]
fn adjacent_slots_find_crossing_and_parallel_centerlines() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_slot","id":"horizontal","slot":{"center":[5,5],"width":0.6,"length":4,"rotation":0}}),
        json!({"op":"board_slot","id":"parallel","slot":{"center":[5,6],"width":0.6,"length":4,"rotation":0}}),
        json!({"op":"board_slot","id":"crossing","slot":{"center":[5,5],"width":0.6,"length":4,"rotation":90}}),
        json!({"op":"dfm_rules","rules":{"minimum_slot_web_mm":0.41}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let web = |second| {
        issues
            .iter()
            .find(|issue| issue.code == "slot_web" && issue.items == second)
            .unwrap()
            .actual_um
    };
    assert_eq!(
        web(["crossing", "horizontal"].map(|id| format!("hole/{id}"))),
        -600
    );
    assert_eq!(
        web(["horizontal", "parallel"].map(|id| format!("hole/{id}"))),
        400
    );
}

#[test]
fn drill_profile_setback_includes_concave_edges_and_curved_cutouts() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_profile","outer":[[0,0],[12,0],[12,12],[7,12],[7,8],[5,8],[5,12],[0,12],[0,0]]}),
        json!({"op":"add_rounded_cutout","center":[3,3],"width":2}),
        json!({"op":"hole","id":"near-notch","at":[4.65,10],"diameter":0.4}),
        json!({"op":"hole","id":"near-curve","at":[4.35,3],"diameter":0.4}),
        json!({"op":"hole","id":"far","at":[10,4],"diameter":0.4}),
        json!({"op":"dfm_rules","rules":{"minimum_drill_profile_setback_mm":0.2}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let edges: Vec<_> = issues
        .iter()
        .filter(|issue| issue.code == "drill_to_profile")
        .collect();
    assert_eq!(edges.len(), 2);
    assert_eq!(edges[0].items, ["hole/near-curve"]);
    assert_eq!(edges[1].items, ["hole/near-notch"]);
    assert!(
        edges
            .iter()
            .all(|issue| (137..=150).contains(&issue.actual_um))
    );
}

#[test]
fn drill_tool_lists_distinguish_plated_and_mechanical_programs() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
        json!({"op":"hole","id":"round","at":[9,6],"diameter":0.9}),
        json!({"op":"dfm_rules","rules":{"plated_drill_tools_mm":[0.9],"mechanical_drill_tools_mm":[0.8]}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(
        report["drill_tools"]["issues"],
        json!([
            {"id":"hole/round","kind":"mechanical","tool_um":900,"slotted":false}
        ])
    );
    assert!(
        edit(
            &mut board,
            serde_json::from_value(json!({
                "op":"dfm_rules","rules":{"plated_drill_tools_mm":[0.9,0.9001]}
            }))
            .unwrap(),
            etchline::parts::get
        )
        .is_err()
    );
}

#[test]
fn inside_route_radius_identifies_sharp_notches_and_tight_cutout_arcs() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_profile","outer":[[0,0],[12,0],[12,12],[7,12],[7,8],[5,8],[5,12],[0,12],[0,0]]}),
        json!({"op":"add_rounded_cutout","center":[3,3],"width":1}),
        json!({"op":"dfm_rules","rules":{"minimum_inside_route_radius_mm":0.6}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let corners: Vec<_> = issues
        .iter()
        .filter(|issue| issue.code == "inside_route_radius")
        .collect();
    assert_eq!(
        corners.iter().filter(|issue| issue.actual_um == 0).count(),
        2
    );
    assert!(
        corners
            .iter()
            .any(|issue| issue.items[0].starts_with("profile/outer/corner/"))
    );
    assert!(
        corners
            .iter()
            .any(|issue| issue.actual_um == 500
                && issue.items[0].starts_with("profile/cutout/1/arc/"))
    );
}

#[test]
fn board_ligament_measures_the_material_between_neighboring_cutouts() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_profile","outer":[[0,0],[14,0],[14,11],[0,11],[0,0]],"cutouts":[
            [[2,2],[5,2],[5,7],[2,7],[2,2]],
            [[5.35,3],[8,3],[8,6],[5.35,6],[5.35,3]]
        ]}),
        json!({"op":"dfm_rules","rules":{"minimum_board_ligament_mm":0.36}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let ligaments: Vec<_> = issues
        .iter()
        .filter(|issue| issue.code == "board_ligament")
        .collect();
    assert_eq!(ligaments.len(), 1);
    assert_eq!(ligaments[0].items, ["profile/cutout/1", "profile/cutout/2"]);
    assert_eq!(ligaments[0].actual_um, 350);
}

#[test]
fn panel_limits_consider_rotation_only_when_enabled() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, change| {
        edit(
            board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    apply(
        &mut board,
        json!({"op":"outline","min":[-1,2],"max":[9,22]}),
    );
    let panel = |allow| json!({"op":"dfm_rules","rules":{"panel_limit":{"width_mm":21,"height_mm":11,"allow_rotation":allow}}});
    apply(&mut board, panel(false));
    let rejected = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(rejected["panel_fit"]["fits"], false);
    apply(&mut board, panel(true));
    let fitted = etchline::dfm::Preset::Etchline.report(2, &board);
    assert_eq!(fitted["panel_fit"]["board_um"], json!([10000, 20000]));
    assert_eq!(fitted["panel_fit"]["rotation_deg"], 90);
}

#[test]
fn drill_hit_limits_group_equal_tools_across_placed_references() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
        json!({"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
        json!({"op":"hole","id":"drill","at":[1,1],"diameter":0.9}),
        json!({"op":"dfm_rules","rules":{"maximum_drill_hits_per_tool":3}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    let tools = &report["drill_hits_per_tool"];
    assert_eq!(tools["issue_count"], 1);
    assert_eq!(tools["tools"][0]["kind"], "plated");
    assert_eq!(tools["tools"][0]["count"], 4);
    assert_eq!(tools["tools"][1]["count"], 1);
}

#[test]
fn via_near_exposed_smd_respects_only_explicit_same_net_allowances() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, change| {
        edit(
            board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    for change in [
        json!({"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"N","pads":["R.1"]}),
        json!({"op":"via","id":"via-on-pad","net":"N","at":[4.05,5],"diameter":0.6,"drill":0.3}),
        json!({"op":"dfm_rules","rules":{"minimum_via_to_smd_clearance_mm":0.12}}),
    ] {
        apply(&mut board, change);
    }
    let has_finding = |board: &Board| {
        etchline::dfm::evaluate(board, etchline::dfm::Preset::Etchline)
            .iter()
            .any(|issue| {
                issue.code == "via_to_exposed_smd" && issue.items == ["via/via-on-pad", "pad/R.1"]
            })
    };
    assert!(has_finding(&board));
    apply(
        &mut board,
        json!({"op":"dfm_rules","rules":{
            "minimum_via_to_smd_clearance_mm":0.12,"via_in_pad_allowances":{"via-on-pad":["R.1"]}
        }}),
    );
    assert!(!has_finding(&board));
}

#[test]
fn mask_expansion_limits_use_placement_resolved_margins_on_each_face() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
        json!({"op":"pad_apertures","pad":"P.POS","settings":{"mask_expansion_top":0.23,"mask_expansion_bottom":-0.11}}),
        json!({"op":"dfm_rules","rules":{"maximum_mask_expansion_mm":0.2,"maximum_mask_contraction_mm":0.1}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(
        report["mask_expansions"]["issues"],
        json!([
            {"pad":"P.POS","side":"top","margin_um":230},
            {"pad":"P.POS","side":"bottom","margin_um":-110}
        ])
    );
}

#[test]
fn enlarged_pad_opening_can_expose_adjacent_foreign_copper_without_a_short() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"outline","min":[0,0],"max":[20,15]}),
        json!({"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"A","pads":["R.1"]}),
        json!({"op":"connect","net":"B","pads":["R.2"]}),
        json!({"op":"pad_apertures","pad":"R.1","settings":{"mask_expansion":0.4}}),
        json!({"op":"track","id":"crosses-window","net":"B","side":"top","from":[3,5.85],"to":[5,5.85],"width":0.2}),
        json!({"op":"dfm_rules","rules":{"check_foreign_mask_copper":true}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(
        report["foreign_mask_copper"]["issues"],
        json!([
            {"opening":"R.1","side":"top","foreign_copper":"track/crosses-window"}
        ])
    );
}

#[test]
fn tenting_eligibility_applies_only_to_the_faces_that_are_tented() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"N","pads":["R.1"]}),
        json!({"op":"via","id":"V","net":"N","at":[8,7],"diameter":0.8,"drill":0.4}),
        json!({"op":"via_tenting","id":"V","tenting":{"top":false,"bottom":true}}),
        json!({"op":"dfm_rules","rules":{"maximum_tented_via_drill_mm":0.35}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(
        report["via_tenting_eligibility"]["issues"],
        json!([
            {"via":"V","side":"bottom","drill_um":400}
        ])
    );
}

#[test]
fn silk_stroke_limits_include_placed_footprint_legend_widths() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    let settings: Value =
        serde_json::from_str(include_str!("../fixtures/imports/uart-test-options.json")).unwrap();
    engine
        .call(
            "import",
            json!({"revision":0,"format":"kicad","preview":false,
        "path":"fixtures/imports/uart-test.kicad_mod","options":settings}),
        )
        .unwrap();
    engine.call("apply",json!({"revision":1,"edits":[
        {"op":"outline","min":[0,0],"max":[20,15]},
        {"op":"place","id":"J","part":"UART-TEST-3","library_revision":1,"at":[9,8],"rotation":90,"side":"bottom"},
        {"op":"dfm_rules","rules":{"minimum_silk_stroke_mm":0.16}}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"dfm"})).unwrap();
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "silk_stroke_width"
                && issue["items"][0] == "silk/J.silk.1/stroke/0"
                && issue["actual_um"] == 150)
    );
}

#[test]
fn parallel_manufacturing_checks_keep_the_same_diagnostic_order() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[20,15]},
                {"op":"dfm_rules","rules":{"minimum_copper_edge_clearance_mm":0.4,
                    "minimum_trace_width_mm":0.25,"minimum_mask_web_mm":0.1}}
            ]}),
        )
        .unwrap();
    let expected = engine
        .call("inspect", json!({"revision":1,"view":"dfm"}))
        .unwrap();
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let engine = engine.clone();
            std::thread::spawn(move || {
                engine
                    .call("inspect", json!({"revision":1,"view":"dfm"}))
                    .unwrap()
            })
        })
        .collect();
    for worker in workers {
        let actual = worker.join().unwrap();
        assert_eq!(actual["issues"], expected["issues"]);
        assert_eq!(actual["issue_count"], expected["issue_count"]);
    }
}

#[test]
fn silk_profile_setback_measures_the_stroke_edge_near_a_routed_curve() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"outline","min":[0,0],"max":[16,13]}),
        json!({"op":"add_rounded_cutout","center":[4,4],"width":2}),
        json!({"op":"silk_line","id":"near-arc","side":"top","from":[5.15,4],"to":[8,4],"width":0.15}),
        json!({"op":"dfm_rules","rules":{"minimum_silk_profile_setback_mm":0.1}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let issues = etchline::dfm::evaluate(&board, etchline::dfm::Preset::Etchline);
    let issue = issues
        .iter()
        .find(|issue| issue.code == "silk_to_profile")
        .unwrap();
    assert_eq!(issue.items, ["silk/near-arc/stroke/0"]);
    assert!((63..=75).contains(&issue.actual_um));
}

#[test]
fn copper_balance_clips_routed_voids_and_unions_overlapping_copper() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"board_profile","outer":[[0,0],[10,0],[10,10],[0,10],[0,0]],
            "cutouts":[[[4,4],[6,4],[6,6],[4,6],[4,4]]]}),
        json!({"op":"footprint","id":"square","revision":1,"description":"Test geometry","source":"test",
            "pads":{"1":{"at":[0,0],"shape":{"size":[2,2]}}}}),
        json!({"op":"place","id":"L","part":"square","library_revision":1,"at":[3,5],"rotation":0,"side":"top"}),
        json!({"op":"connect","net":"A","pads":["L.1"]}),
        json!({"op":"track","id":"first","net":"A","side":"top","from":[2.8,5],"to":[3.2,5],"width":0.2}),
        json!({"op":"track","id":"duplicate","net":"A","side":"top","from":[2.8,5],"to":[3.2,5],"width":0.2}),
        json!({"op":"dfm_rules","rules":{"report_copper_balance":true}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(report["copper_balance"]["board_area_um2"], 96_000_000.0);
    assert_eq!(
        report["copper_balance"]["layers"][0]["copper_area_um2"],
        4_000_000.0
    );
    assert_eq!(
        report["copper_balance"]["layers"][1]["copper_area_um2"],
        0.0
    );
}

#[test]
fn copper_density_normalizes_partial_edge_windows_by_clipped_board_area() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"outline","min":[0,0],"max":[10,7]}),
        json!({"op":"footprint","id":"square","revision":1,"description":"Test geometry","source":"test",
            "pads":{"1":{"at":[0,0],"shape":{"size":[2,2]}}}}),
        json!({"op":"place","id":"R","part":"square","library_revision":1,"at":[9,6],"rotation":0,"side":"top"}),
        json!({"op":"dfm_rules","rules":{"copper_density_windows":{"size_mm":[4,4],"step_mm":[4,4]}}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    let density = &report["copper_density"];
    assert_eq!(density["grid"], json!([3, 2]));
    let edge = &density["cells"][5];
    assert_eq!(edge["min_um"], json!([8000, 4000]));
    assert_eq!(edge["board_area_um2"], 6_000_000.0);
    assert_eq!(edge["layers"][0]["copper_area_um2"], 4_000_000.0);
    assert_eq!(edge["layers"][0]["density_ppm"], 666667);
}

#[test]
fn copper_density_gradient_localizes_adjacent_windows_by_layer() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"outline","min":[0,0],"max":[8,4]}),
        json!({"op":"footprint","id":"square","revision":1,"description":"Test geometry","source":"test",
            "pads":{"1":{"at":[0,0],"shape":{"size":[2,2]}}}}),
        json!({"op":"place","id":"R","part":"square","library_revision":1,"at":[2,2],"rotation":0,"side":"top"}),
        json!({"op":"dfm_rules","rules":{"copper_density_windows":{"size_mm":[4,4],"step_mm":[4,4]},
            "maximum_copper_density_gradient":0.2}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(
        report["copper_density"]["gradients"]["issues"],
        json!([
            {"layer":"top","first":[0,0],"second":[1,0],"difference_ppm":250000}
        ])
    );
}

#[test]
fn preset_comparison_displays_threshold_changes_without_editing_the_revision() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[10,10]},
                {"op":"hole","id":"small","at":[5,5],"diameter":0.2}
            ]}),
        )
        .unwrap();
    let bytes = fs::read(&project).unwrap();
    let result = engine
        .call("inspect", json!({"view":"dfm_compare"}))
        .unwrap();
    assert_eq!(
        result,
        cli(&["inspect", project.to_str().unwrap(), "--dfm-compare"])
    );
    assert_eq!(result["geometry"]["holes"], 1);
    assert_eq!(
        result["presets"][1]["threshold_changes"]["minimum_drill_um"],
        json!({"selected":250,"comparison":150})
    );
    assert_eq!(
        result["presets"][1]["removed_findings"],
        json!([["drill_size", ["hole/small"]]])
    );
    assert_eq!(fs::read(&project).unwrap(), bytes);
}

#[test]
fn clearing_new_dfm_options_restores_legacy_findings_and_fabrication_status() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    let apply = |revision, edits| {
        engine
            .call("apply", json!({"revision":revision,"edits":edits}))
            .unwrap()
    };
    apply(
        0,
        json!([
            {"op":"outline","min":[0,0],"max":[10,8]},
            {"op":"hole","id":"drill","at":[5,5],"diameter":0.4},
            {"op":"hole","id":"neighbor","at":[5.8,5],"diameter":0.6}
        ]),
    );
    let report = || engine.call("inspect", json!({"view":"dfm"})).unwrap();
    let fabrication = || engine.call("export", json!({"format":"fab"})).unwrap();
    let legacy = report();
    let legacy_fabrication = fabrication();
    apply(
        1,
        json!([{"op":"dfm_rules","rules":{
            "minimum_hole_web_mm":0.4,"minimum_slot_to_hole_web_mm":0.2,"minimum_slot_web_mm":0.2,
            "minimum_drill_profile_setback_mm":0.2,"plated_drill_tools_mm":[0.3],"mechanical_drill_tools_mm":[0.4],
            "minimum_inside_route_radius_mm":0.3,"minimum_board_ligament_mm":0.5,
            "panel_limit":{"width_mm":12,"height_mm":8},"maximum_drill_hits_per_tool":1,
            "minimum_via_to_smd_clearance_mm":0.2,"maximum_mask_expansion_mm":0.2,"maximum_mask_contraction_mm":0.15,
            "check_foreign_mask_copper":true,"maximum_tented_via_drill_mm":0.3,
            "minimum_silk_stroke_mm":0.15,"minimum_silk_profile_setback_mm":0.2,
            "report_copper_balance":true,"copper_density_windows":{"size_mm":[4,4],"step_mm":[4,4]},
            "maximum_copper_density_gradient":0.2
        }}]),
    );
    let opt_in = report();
    for section in [
        "drill_tools",
        "panel_fit",
        "drill_hits_per_tool",
        "mask_expansions",
        "foreign_mask_copper",
        "via_tenting_eligibility",
        "copper_balance",
        "copper_density",
    ] {
        assert!(legacy.get(section).is_none(), "legacy {section}");
        assert!(opt_in.get(section).is_some(), "enabled {section}");
    }
    assert!(
        opt_in["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "hole_web")
    );
    assert_eq!(
        legacy_fabrication["check_status"],
        fabrication()["check_status"]
    );
    apply(2, json!([{"op":"dfm_rules","rules":{}}]));
    let mut restored = report();
    restored["revision"] = legacy["revision"].clone();
    assert_eq!(legacy, restored);
    assert_eq!(
        legacy_fabrication["check_status"],
        fabrication()["check_status"]
    );
}

#[test]
fn stencil_inspection_resolves_enabled_lands_and_keeps_disabled_pads_out_of_coverage() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[15,10]},
        {"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"polygon":[[-2,-1],[2,-1],[2,1],[0,1],[0,0],[-2,0]]}},
                    "2":{"at":[4,0],"diameter":1}}},
        {"op":"place","id":"R","part":"plate","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"pad_apertures","pad":"R.2","settings":{"paste_enabled":false}}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"stencil"})).unwrap();
    assert_eq!(
        report,
        cli(&["inspect", project.to_str().unwrap(), "--stencil"])
    );
    let stencil = &report["stencil"];
    assert_eq!(stencil["lands"]["R.1"]["paste_area_um2"], 6_000_000.0);
    assert_eq!(stencil["lands"]["R.1"]["coverage_ppm"], 1_000_000);
    assert!(stencil["lands"].get("R.2").is_none());
    assert_eq!(stencil["disabled_pads"], json!(["R.2"]));
}

#[test]
fn stencil_minimum_width_catches_a_narrow_connection_between_wide_sections() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let land = json!([
        [-4, -2],
        [-1, -2],
        [-1, -0.15],
        [1, -0.15],
        [1, -2],
        [4, -2],
        [4, 2],
        [1, 2],
        [1, 0.15],
        [-1, 0.15],
        [-1, 2],
        [-4, 2]
    ]);
    for change in [
        json!({"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"polygon":land}}}}),
        json!({"op":"place","id":"P","part":"plate","library_revision":1,"at":[8,6],"rotation":0,"side":"top"}),
        json!({"op":"dfm_rules","rules":{"minimum_paste_aperture_width_mm":0.35,
            "stencil_thickness_mm":0.12,"minimum_paste_area_ratio":0.66}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(report["stencil_area_ratio"]["issue_count"], 0);
    assert_eq!(report["paste_aperture_width"]["issues"][0]["pad"], "P.1");
    assert!(
        (295..=305).contains(
            &report["paste_aperture_width"]["issues"][0]["actual_um"]
                .as_i64()
                .unwrap()
        )
    );
}

#[test]
fn paste_hole_clearance_measures_slot_endcaps_near_an_aperture_corner() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"size":[2,2]}}}}),
        json!({"op":"place","id":"P","part":"plate","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
        json!({"op":"board_slot","id":"slot","slot":{"center":[7.7,6.3],"width":0.4,"length":3,"rotation":0}}),
        json!({"op":"dfm_rules","rules":{"minimum_paste_hole_clearance_mm":0.35}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(report["paste_hole_clearance"]["issues"][0]["pad"], "P.1");
    assert_eq!(
        report["paste_hole_clearance"]["issues"][0]["drill"],
        "hole/slot"
    );
    assert_eq!(
        report["paste_hole_clearance"]["issues"][0]["actual_um"],
        300
    );
}

#[test]
fn stencil_grid_rejects_invalid_dimensions_and_persists_valid_configuration() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}
    ]})).unwrap();
    let grid = |rows, columns, web| {
        json!({"revision":1,"edits":[
            {"op":"set_paste_window_grid","pad":"R.1","grid":{"rows":rows,"columns":columns,"web_mm":web}}
        ]})
    };
    for invalid in [
        grid(0, 4, 0.2),
        grid(9, 9, 0.2),
        grid(2, 2, 0.0),
        grid(1, 1, 0.2),
    ] {
        assert!(engine.call("apply", invalid).is_err());
    }
    engine.call("apply", grid(2, 2, 0.2)).unwrap();
    let result = engine.call("inspect", json!({"view":"stencil"})).unwrap();
    assert_eq!(
        result["stencil"]["window_grids"]["R.1"],
        json!({"rows":2,"columns":2,"web_um":200})
    );
}

#[test]
fn stencil_window_grid_clips_each_pane_to_a_concave_land() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pad_numbers":{"1":"THERMAL-LAND"},
            "pads":{"1":{"at":[0,0],"shape":{"polygon":[[-2,-2],[2,-2],[2,2],[0,2],[0,0],[-2,0]]}}}},
        {"op":"place","id":"P","part":"plate","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"set_paste_window_grid","pad":"P.1","grid":{"rows":2,"columns":2,"web_mm":0.2}}
    ]})).unwrap();
    let inspected = engine.call("inspect", json!({"view":"stencil"})).unwrap();
    let land = &inspected["stencil"]["lands"]["P.1"];
    assert_eq!(land["contours_um"].as_array().unwrap().len(), 3);
    assert_eq!(
        land["window_ids"],
        json!(["P.1/window-001", "P.1/window-002", "P.1/window-003"])
    );
    assert_eq!(land["paste_area_um2"], 10_830_000.0);
    let fab = engine
        .call("export", json!({"format":"fab","stencil":true}))
        .unwrap();
    assert!(fab["zip"].as_str().is_some());
}

#[test]
fn stencil_windows_reject_a_pad_without_supporting_outer_copper() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("unsupported-stencil.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[16,12]},
                {"op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top"}
            ]}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"set_pad_stack","pad":"R1.1","overrides":[
                    {"layer":"top","land":{"mode":"replace","geometry":
                        {"a":[4.05,5.0],"b":[4.05,5.0],"diameter":0.4}}}
                ]},
                {"op":"pad_apertures","pad":"R1.1","settings":{"paste_expansion":0.2}},
                {"op":"set_paste_window_grid","pad":"R1.1","grid":{"rows":2,"columns":2,"web_mm":0.1}}
            ]}),
        )
        .unwrap();
    let error = engine
        .call("inspect", json!({"revision":2,"view":"stencil"}))
        .unwrap_err();
    assert!(error.to_string().contains("R1.1"));
    assert!(
        error
            .to_string()
            .contains("extends beyond supporting copper on top")
    );
}

#[test]
fn footprint_testability_hints_are_per_contact_and_do_not_change_placement() {
    let make = |with_hints: bool| {
        let dir = Workspace::new();
        let engine = Engine::new(dir.path("testability.etch"), None);
        let hints = if with_hints {
            json!({"testability":{"1":"probeable","2":"inaccessible"}})
        } else {
            json!({})
        };
        let mut edit = json!({"op":"footprint","id":"probe-fixture","revision":1,
            "description":"Probe fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[-1,0],"diameter":1},"2":{"at":[1,0],"diameter":1}}});
        edit.as_object_mut()
            .unwrap()
            .extend(hints.as_object().unwrap().clone());
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[
                    {"op":"outline","min":[0,0],"max":[16,12]},edit,
                    {"op":"place","id":"P","part":"probe-fixture","library_revision":1,
                        "at":[6,6],"rotation":0,"side":"top"}
                ]}),
            )
            .unwrap();
        engine.call("inspect", json!({"view":"placement"})).unwrap()
    };
    let without_hints = make(false);
    let with_hints = make(true);
    for key in [
        "issue_count",
        "missing_courtyards",
        "outline_present",
        "revision",
    ] {
        assert_eq!(without_hints[key], with_hints[key]);
    }
}

#[test]
fn courtyard_review_note_is_metadata_and_never_changes_the_clearance_geometry() {
    let placement = |note: Option<&str>| {
        let dir = Workspace::new();
        let engine = Engine::new(dir.path("courtyard-note.etch"), None);
        let mut footprint = json!({"op":"footprint","id":"courtyard-note","revision":1,
            "description":"Courtyard note fixture","source":"test","assembly":"smd",
            "courtyard":{"min":[-2,-2],"max":[2,2]},
            "pads":{"1":{"at":[0,0],"diameter":1}}});
        if let Some(note) = note {
            footprint["courtyard_review_note"] = json!(note);
        }
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[
                    {"op":"outline","min":[0,0],"max":[16,12]},footprint,
                    {"op":"place","id":"P","part":"courtyard-note","library_revision":1,
                        "at":[6,6],"rotation":0,"side":"top"}
                ]}),
            )
            .unwrap();
        engine.call("inspect", json!({"view":"placement"})).unwrap()
    };
    let measured = placement(Some(
        "Measured from the package datum; 0.20 mm nominal gap.",
    ));
    let undocumented = placement(None);
    for key in [
        "issue_count",
        "missing_courtyards",
        "outline_present",
        "revision",
    ] {
        assert_eq!(measured[key], undocumented[key]);
    }
}

#[test]
fn footprint_pin_one_marker_inside_a_solderable_contact_is_rejected() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("pin-one-marker.etch"), None);
    let error = engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[16,12]},
                {"op":"footprint","id":"marker-fixture","revision":1,
                    "description":"Marker fixture","source":"test","assembly":"smd",
                    "pin_one_marker":[0,0],"pads":{"1":{"at":[0,0],"diameter":1}}}
            ]}),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("pin-one marker is inside solderable area of contact 1"));
}

#[test]
fn footprint_upgrade_preview_compares_top_bottom_and_rotated_instances() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("upgrade-preview.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"footprint","id":"upgrade-preview","revision":1,
            "description":"Original package","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"diameter":1},"2":{"at":[2,0],"diameter":1}}},
        {"op":"footprint","id":"upgrade-preview","revision":2,
            "description":"Candidate package","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"diameter":1},"2":{"at":[3,0],"diameter":1}}},
        {"op":"place","id":"U1","part":"upgrade-preview","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"U2","part":"upgrade-preview","library_revision":1,"at":[10,8],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    let preview = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade",
        "footprint_upgrade_preview":{"part":"upgrade-preview","candidate_revision":2}}),
        )
        .unwrap();
    assert_eq!(preview["instance_count"], 2);
    assert_eq!(preview["project_modified"], false);
    let instances = preview["instances"].as_array().unwrap();
    assert_eq!(instances[0]["rotation_mdeg"], 0);
    assert_eq!(instances[1]["rotation_mdeg"], 90_000);
    assert!(
        instances
            .iter()
            .all(|instance| instance["changed_contacts"] == json!(["2"]))
    );
    assert!(instances.iter().any(|instance| instance["side"] == "top"));
    assert!(
        instances
            .iter()
            .any(|instance| instance["side"] == "bottom")
    );
}

#[test]
fn footprint_paint_comparison_uses_stable_contact_ids_for_layer_changes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("paint-comparison.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"paint-comparison","revision":1,
            "description":"Base paint","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"diameter":1,"apertures":{"mask_expansion":0.05,"paste_expansion":0.0}}}},
        {"op":"footprint","id":"paint-comparison","revision":2,
            "description":"Updated paint","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"diameter":1.2,"apertures":{"mask_expansion":0.1,"paste_expansion":0.05}}}}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"footprint_paint_compare",
        "footprint_paint_comparison":{"part":"paint-comparison","base_revision":1,"candidate_revision":2}})).unwrap();
    let change = &report["pad_changes"][0];
    assert_eq!(change["pad_id"], "1");
    assert_eq!(change["changed"], json!(["copper", "mask", "paste"]));
    assert_eq!(report["legend_changed"], false);
}

#[test]
fn footprint_pin_remap_preview_preserves_distinct_nets_and_rejects_shorting_them() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("pin-remap.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"pin-remap","revision":1,"description":"Base","source":"test",
            "pads":{"1":{"at":[-1,0],"diameter":1},"2":{"at":[1,0],"diameter":1}}},
        {"op":"footprint","id":"pin-remap","revision":2,"description":"Candidate","source":"test",
            "pads":{"A":{"at":[-1,0],"diameter":1},"B":{"at":[1,0],"diameter":1},"X":{"at":[0,0],"diameter":1}}},
        {"op":"place","id":"U1","part":"pin-remap","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"VCC","pads":["U1.1"]},
        {"op":"connect","net":"GND","pads":["U1.2"]}
    ]})).unwrap();
    let valid = engine
        .call(
            "inspect",
            json!({"view":"pin_remap","pin_remap_preview":{
        "reference":"U1","candidate_revision":2,"pad_remap":{"1":"A","2":"B"}}}),
        )
        .unwrap();
    assert_eq!(valid["preserved_net_assignments"], true);
    assert_eq!(valid["project_modified"], false);
    assert_eq!(valid["mappings"][0]["nets"], json!(["VCC"]));
    assert_eq!(valid["mappings"][1]["nets"], json!(["GND"]));
    let error = engine
        .call(
            "inspect",
            json!({"view":"pin_remap","pin_remap_preview":{
        "reference":"U1","candidate_revision":2,"pad_remap":{"1":"X","2":"X"}}}),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("would combine distinct nets"));
}

#[test]
fn footprint_upgrade_preview_keeps_equivalent_contact_assignments_and_route_items() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("equivalent-upgrade.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"equivalent-upgrade","revision":1,"description":"Base","source":"test",
            "logical_pins":{"VDD":["1","2"]},
            "pads":{"1":{"at":[-1,0],"diameter":1},"2":{"at":[1,0],"diameter":1}}},
        {"op":"footprint","id":"equivalent-upgrade","revision":2,"description":"Candidate","source":"test",
            "logical_pins":{"VDD":["1","2"]},
            "pads":{"1":{"at":[-1,0],"diameter":1},"2":{"at":[1.2,0],"diameter":1}}},
        {"op":"place","id":"U1","part":"equivalent-upgrade","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"VDD","pads":["U1.1","U1.2"]},
        {"op":"track","id":"T1","net":"VDD","side":"top","from":[6,6],"to":[8,6],"width":0.2}
    ]})).unwrap();
    let preview = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade",
        "footprint_upgrade_preview":{"part":"equivalent-upgrade","candidate_revision":2}}),
        )
        .unwrap();
    let instance = &preview["instances"][0];
    assert_eq!(instance["equivalent_assignments"][0]["logical_pin"], "VDD");
    assert_eq!(
        instance["equivalent_assignments"][0]["contacts"][0]["nets"],
        json!(["VDD"])
    );
    assert_eq!(
        instance["equivalent_assignments"][0]["contacts"][1]["nets"],
        json!(["VDD"])
    );
    assert_eq!(instance["retained_route_item_count"], 1);
    assert_eq!(preview["project_modified"], false);
}

#[test]
fn footprint_upgrade_preview_lists_clearance_courtyard_and_assembly_impact() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("upgrade-impact.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"upgrade-impact","revision":1,"description":"Base","source":"test","assembly":"smd",
            "courtyard":{"min":[-1,-1],"max":[1,1]},"metadata":{"manufacturer":"A Corp","manufacturer_part_number":"A-1"},
            "pads":{"1":{"at":[0,0],"diameter":1}}},
        {"op":"footprint","id":"upgrade-impact","revision":2,"description":"Candidate","source":"test","assembly":"through_hole",
            "courtyard":{"min":[-1.5,-1.5],"max":[1.5,1.5]},"metadata":{"manufacturer":"B Corp","manufacturer_part_number":"B-2"},
            "pads":{"1":{"at":[0,0],"diameter":1.2}}},
        {"op":"place","id":"U1","part":"upgrade-impact","library_revision":1,"at":[6,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let preview = engine
        .call(
            "inspect",
            json!({"view":"footprint_upgrade",
        "footprint_upgrade_preview":{"part":"upgrade-impact","candidate_revision":2}}),
        )
        .unwrap();
    let instance = &preview["instances"][0];
    assert_eq!(
        instance["drc_impact"]["clearance_review_contacts"],
        json!(["1"])
    );
    assert_eq!(instance["drc_impact"]["courtyard_changed"], true);
    assert_eq!(instance["assembly_impact"]["changed"], true);
    assert_eq!(
        instance["assembly_impact"]["candidate"]["assembly"],
        "through_hole"
    );
    assert_eq!(preview["project_modified"], false);
}

#[test]
fn footprint_dimensional_drawing_renders_named_dimensions_and_mechanical_datum() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("footprint-drawing.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"drawing-fixture","revision":1,"description":"Drawing fixture","source":"test",
            "mechanical_datum":[0,0],
            "certificate_evidence":{"manufacturer_drawing":"documents/package-rev-e.pdf#page=4","inspection":"https://example.invalid/certificates/PKG-1"},
            "review_dimensions":{"lead_pitch":{"from":[-1,0],"to":[1,0],"label":"2.00 mm"}},
            "pads":{"1":{"at":[-1,0],"diameter":0.8},"2":{"at":[1,0],"diameter":0.8}}}
    ]})).unwrap();
    let drawing = engine
        .call(
            "inspect",
            json!({"view":"footprint_drawing",
        "footprint_drawing":{"part":"drawing-fixture","revision":1}}),
        )
        .unwrap();
    let svg = drawing["drawing_svg"].as_str().unwrap();
    assert!(svg.contains("data-dimension=\"lead_pitch\""));
    assert!(svg.contains("lead_pitch: 2.00 mm"));
    assert!(svg.contains("data-mechanical-datum=\"origin\""));
    assert_eq!(drawing["named_dimensions"], json!(["lead_pitch"]));
    assert_eq!(
        drawing["certificate_evidence"]["manufacturer_drawing"],
        "documents/package-rev-e.pdf#page=4"
    );
    assert_eq!(drawing["part"], "drawing-fixture");
    assert_eq!(drawing["footprint_revision"], 1);
}

#[test]
fn footprint_pin_map_replays_from_authoring_through_connectivity_and_fabrication() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("footprint-replay.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"pin-map-replay","revision":1,"description":"Replay fixture","source":"reviewed fixture","assembly":"smd",
            "pad_numbers":{"A":"1","B":"2"},"logical_pins":{"VDD":["A","B"]},
            "pads":{"A":{"at":[-1,0],"diameter":1,"apertures":{"paste_expansion":0.05}},
                "B":{"at":[1,0],"diameter":1,"apertures":{"paste_expansion":0.05}}}},
        {"op":"place","id":"U1","part":"pin-map-replay","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"VDD","pads":["U1.A","U1.B"]}
    ]})).unwrap();
    let pad_report = engine.call("inspect", json!({"view":"pads"})).unwrap();
    let pads: Value =
        serde_json::from_slice(&fs::read(pad_report["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(pads.to_string().contains("U1.A"));
    let assembly = engine.call("inspect", json!({"view":"assembly"})).unwrap();
    assert!(assembly.get("reconciliation").is_some());
    let connectivity = engine
        .call("inspect", json!({"view":"ratsnest","net":"VDD"}))
        .unwrap();
    assert_eq!(connectivity["missing_pad_nets"], json!([]));
    let exported = engine
        .call("export", json!({"format":"fab","stencil":true}))
        .unwrap();
    let bytes = fs::read(exported["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert!(archive.by_name("manifest.json").is_ok());
    assert!(archive.by_name("paste-top.gbr").is_ok());
    let mut bom = String::new();
    archive
        .by_name("bom.csv")
        .unwrap()
        .read_to_string(&mut bom)
        .unwrap();
    assert!(bom.contains("U1"));
}

#[test]
fn circular_paste_exclusions_are_bounded_by_the_selected_pad_and_subtract_area() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"size":[4,4]}}}},
        {"op":"place","id":"P","part":"plate","library_revision":1,"at":[6,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let exclude = |x| {
        json!({"revision":1,"edits":[{"op":"set_paste_exclusions","pad":"P.1","exclusions":[
            {"offset_mm":[x,0],"diameter_mm":1.0}
        ]}]})
    };
    assert!(engine.call("apply", exclude(1.7)).is_err());
    engine.call("apply", exclude(0.0)).unwrap();
    let result = engine.call("inspect", json!({"view":"stencil"})).unwrap();
    let pad = &result["stencil"]["lands"]["P.1"];
    assert_eq!(pad["contours_um"][0].as_array().unwrap().len(), 2);
    assert!((15_210_000.0..15_230_000.0).contains(&pad["paste_area_um2"].as_f64().unwrap()));
    assert!(
        engine
            .call("export", json!({"format":"fab","stencil":true}))
            .is_ok()
    );
}

#[test]
fn stencil_ratio_flags_only_the_window_weakened_by_an_exclusion() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for change in [
        json!({"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"size":[4,2]}}}}),
        json!({"op":"place","id":"P","part":"plate","library_revision":1,"at":[6,6],"rotation":0,"side":"top"}),
        json!({"op":"set_paste_window_grid","pad":"P.1","grid":{"rows":1,"columns":2,"web_mm":0.2}}),
        json!({"op":"set_paste_exclusions","pad":"P.1","exclusions":[{"offset_mm":[-1,0],"diameter_mm":1.2}]}),
        json!({"op":"dfm_rules","rules":{"stencil_thickness_mm":0.2,"minimum_paste_area_ratio":1.8}}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(change).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    let report = etchline::dfm::Preset::Etchline.report(1, &board);
    assert_eq!(report["stencil_area_ratio"]["issue_count"], 1);
    assert_eq!(
        report["stencil_area_ratio"]["issues"][0]["items"],
        json!(["P.1"])
    );
    assert!(
        report["stencil_area_ratio"]["issues"][0]["aperture"]
            .as_u64()
            .is_some()
    );
}

#[test]
fn windowed_stencil_preview_uses_the_resolved_region_count_and_board_coordinates() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"size":[4,2]}}}},
        {"op":"place","id":"P","part":"plate","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"set_paste_window_grid","pad":"P.1","grid":{"rows":1,"columns":2,"web_mm":0.2}}
    ]})).unwrap();
    let inspection = engine.call("inspect", json!({"view":"stencil"})).unwrap();
    let regions = inspection["stencil"]["lands"]["P.1"]["contours_um"]
        .as_array()
        .unwrap();
    let response = engine
        .call("export", json!({"format":"paste","side":"top"}))
        .unwrap();
    let svg = fs::read_to_string(response["svg"].as_str().unwrap()).unwrap();
    assert_eq!(
        svg.matches("data-item=\"P.1\" data-aperture=").count(),
        regions.len()
    );
    assert!(svg.contains("5.9"));
    assert!(svg.contains("6.1"));
}

#[test]
fn paste_volume_uses_foil_thickness_and_the_selected_variant_population() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"footprint","id":"plate","revision":1,"description":"Stencil fixture","source":"test","assembly":"smd",
            "pads":{"1":{"at":[0,0],"shape":{"size":[4,2]}}}},
        {"op":"place","id":"P","part":"plate","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"place","id":"Q","part":"plate","library_revision":1,"at":[13,6],"rotation":0,"side":"top"},
        {"op":"set_paste_window_grid","pad":"P.1","grid":{"rows":1,"columns":2,"web_mm":0.2}},
        {"op":"assembly_variant","name":"lite","populate":{"Q":false}},
        {"op":"dfm_rules","rules":{"stencil_thickness_mm":0.12,"minimum_paste_area_ratio":0.66}}
    ]})).unwrap();
    let report = engine
        .call("inspect", json!({"view":"stencil","variant":"lite"}))
        .unwrap();
    assert_eq!(
        report["paste_volume"]["volume_um3"],
        json!({"P":912_000_000.0})
    );
    assert_eq!(report["paste_volume"]["foil_thickness_um"], 120);
}

#[test]
fn variant_value_overrides_split_the_bom_without_changing_board_copper() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"low","populate":{}},
        {"op":"set_assembly_variant_value","variant":"low","component":"R1","value":"5.1 kΩ"}
    ]})).unwrap();
    let file = |variant: Option<&str>, member| {
        let args = variant.map_or(
            json!({"format":"fab"}),
            |variant| json!({"format":"fab","variant":variant}),
        );
        let response = engine.call("export", args).unwrap();
        let contents = fs::read(response["zip"].as_str().unwrap()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(contents)).unwrap();
        let mut data = String::new();
        archive
            .by_name(member)
            .unwrap()
            .read_to_string(&mut data)
            .unwrap();
        data
    };
    let default = file(None, "bom.csv");
    let chosen = file(Some("low"), "bom.csv");
    assert!(default.contains("2,R1 R2"));
    assert!(chosen.contains("1,R1,5.1 kΩ"));
    assert!(chosen.contains("1,R2,"));
    assert_eq!(
        file(None, "copper-top.gbr"),
        file(Some("low"), "copper-top.gbr")
    );
}

#[test]
fn an_approved_variant_alternate_keeps_the_installed_footprint_compatibility() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    let define = |name, width| {
        json!({"op":"footprint","id":name,"revision":1,"description":"Compatible test part","source":"test",
        "assembly":"smd","pads":{"1":{"at":[0,0],"shape":{"size":[width,1]}}}})
    };
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        define("primary",2),define("approved",2),define("incompatible",3),
        {"op":"place","id":"P","part":"primary","library_revision":1,"at":[6,6],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"source-b","populate":{}},
        {"op":"assembly_variant","name":"source-c","populate":{"P":false}}
    ]})).unwrap();
    let set = |revision, variant, part| {
        json!({"revision":revision,"edits":[{"op":"set_assembly_variant_alternate","variant":variant,"component":"P",
        "alternate":{"part":part,"library_revision":1}}]})
    };
    assert!(
        engine
            .call("apply", set(1, "source-b", "incompatible"))
            .is_err()
    );
    engine
        .call("apply", set(1, "source-b", "approved"))
        .unwrap();
    engine
        .call("apply", set(2, "source-c", "approved"))
        .unwrap();
    let export = engine
        .call("export", json!({"format":"fab","variant":"source-b"}))
        .unwrap();
    let bytes = fs::read(export["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut bom = String::new();
    zip.by_name("bom.csv")
        .unwrap()
        .read_to_string(&mut bom)
        .unwrap();
    assert!(bom.lines().any(|line| line.starts_with("approved,1,")));
    let mut notes = String::new();
    zip.by_name("procurement-notes.csv")
        .unwrap()
        .read_to_string(&mut notes)
        .unwrap();
    assert!(notes.contains("source-b,P,approved,1,yes,selected,,"));

    let blocked_export = engine
        .call("export", json!({"format":"fab","variant":"source-c"}))
        .unwrap();
    let bytes = fs::read(blocked_export["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut blocked = String::new();
    zip.by_name("procurement-notes.csv")
        .unwrap()
        .read_to_string(&mut blocked)
        .unwrap();
    assert!(blocked.contains("source-c,P,approved,1,yes,blocked,not_populated_by_variant"));

    let default = engine.call("export", json!({"format":"fab"})).unwrap();
    let bytes = fs::read(default["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert!(zip.by_name("procurement-notes.csv").is_err());
}

#[test]
fn assembly_population_matrix_groups_references_with_the_same_inclusion_pattern() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[9,5],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"R-0805","library_revision":1,"at":[14,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"full","populate":{}},
        {"op":"assembly_variant","name":"lite","populate":{"B":false,"C":false}}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"assembly"})).unwrap();
    assert_eq!(
        report["population_matrix"]["groups"],
        json!([
            {"included_in":["full"],"references":["B","C"]},
            {"included_in":["full","lite"],"references":["A"]}
        ])
    );
}

#[test]
fn stencil_comparison_groups_variants_that_can_share_a_foil() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"red","populate":{}},
        {"op":"assembly_variant","name":"blue","populate":{"B":false}}
    ]})).unwrap();
    let compared = engine
        .call("inspect", json!({"view":"stencil_compare"}))
        .unwrap();
    let groups = compared["foils"].as_array().unwrap();
    assert!(
        groups
            .iter()
            .any(|group| group["variants"] == json!([null, "red"])
                && group["regions_by_face"]["top"] == 4)
    );
    assert!(
        groups
            .iter()
            .any(|group| group["variants"] == json!(["blue"])
                && group["regions_by_face"]["top"] == 2)
    );
    assert_eq!(
        compared,
        cli(&["inspect", project.to_str().unwrap(), "--stencil-compare"])
    );
}

#[test]
fn placement_uses_the_named_fixture_datum_and_keeps_fabrication_origin() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[2,3],"max":[20,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[8,7],"rotation":0,"side":"top"},
        {"op":"set_assembly_datum","name":"jig","at":[4,2]}
    ]})).unwrap();
    let result = engine.call("export", json!({"format":"fab"})).unwrap();
    let data = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut placement = String::new();
    zip.by_name("placement.csv")
        .unwrap()
        .read_to_string(&mut placement)
        .unwrap();
    assert!(placement.contains(",4.000,-5.000,top,"));
    let manifest: Value = serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(
        manifest["assembly"]["placement_datum"],
        json!({"name":"jig","native_um":[4000,2000]})
    );
    assert_eq!(
        manifest["coordinates"]["origin_native_mm"],
        json!([2.0, 12.0])
    );
}

#[test]
fn named_assembly_datum_axes_round_trip_and_transform_placement_exactly() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[2,3],"max":[20,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[8,7],"rotation":0,"side":"top"},
        {"op":"set_assembly_datum","name":"jig","at":[4,2],"x_axis_deg":90}
    ]})).unwrap();
    let reopened = Engine::new(&project, None);
    let inspected = reopened
        .call("inspect", json!({"view":"assembly"}))
        .unwrap();
    assert_eq!(inspected["assembly_datums"]["jig"], json!([4000, 2000]));
    assert_eq!(
        inspected["assembly_datum_frames"],
        json!([
            {"name":"jig","origin_um":[4000,2000],"x_axis":[0,1],"y_axis":[-1,0]}
        ])
    );
    let result = reopened.call("export", json!({"format":"fab"})).unwrap();
    let data = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut placement = String::new();
    zip.by_name("placement.csv")
        .unwrap()
        .read_to_string(&mut placement)
        .unwrap();
    assert!(placement.contains(",5.000,4.000,top,90"), "{placement}");
    assert!(
        reopened
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"set_assembly_datum","name":"bad","at":[0,0],"x_axis_deg":45}
                ]})
            )
            .is_err()
    );
}

#[test]
fn bottom_placement_mirrors_fixture_coordinates_before_converting_rotation_direction() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[10,6],"rotation":30,"side":"bottom"},
        {"op":"set_assembly_datum","name":"fixture","at":[1,2]},
        {"op":"set_bottom_placement","convention":{"mirror":"x","clockwise":true}}
    ]})).unwrap();
    let result = engine.call("export", json!({"format":"fab"})).unwrap();
    let data = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut placement = String::new();
    zip.by_name("placement.csv")
        .unwrap()
        .read_to_string(&mut placement)
        .unwrap();
    assert!(placement.contains("rotation_deg"));
    assert!(placement.contains(",-9.000,-4.000,bottom,150"));
}

#[test]
fn through_hole_insertions_omit_dnp_parts_and_mechanical_holes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,18]},
        {"op":"place","id":"D1","part":"LED-5MM","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"place","id":"D2","part":"LED-5MM","library_revision":1,"at":[10,6],"rotation":0,"side":"top"},
        {"op":"hole","id":"fixture","at":[15,9],"diameter":2},
        {"op":"assembly_variant","name":"lite","populate":{"D2":false}}
    ]})).unwrap();
    let result = engine
        .call("export", json!({"format":"insertion","variant":"lite"}))
        .unwrap();
    let csv = fs::read_to_string(result["csv"].as_str().unwrap()).unwrap();
    let rows: Vec<_> = csv.lines().skip(1).collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].starts_with("D1,LED-5MM,1,"));
}

#[test]
fn polarity_marks_the_rotated_bottom_pin_one_in_board_coordinates() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,18]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,6],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    let result = cli(&["export", project.to_str().unwrap(), "--polarity"]);
    let svg = fs::read_to_string(result["svg"].as_str().unwrap()).unwrap();
    let [x, y] = etchline::project::with_project(&project, false, |saved| {
        Ok(saved
            .board(1)?
            .pad("R.1")?
            .a
            .map(|value| f64::from(value) / 1000.0))
    })
    .unwrap();
    assert!(svg.contains("data-reference=\"R\" data-pin=\"1\" data-side=\"bottom\""));
    assert!(svg.contains(&format!("cx=\"{x:.3}\" cy=\"{:.3}\"", 18.0 - y)));
}

#[test]
fn assembly_quantity_reconciles_manual_insertion_and_machine_placement() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"place","id":"D","part":"LED-5MM","library_revision":1,"at":[10,6],"rotation":0,"side":"top"},
        {"op":"place","id":"P","part":"POWER-2","library_revision":1,"at":[15,6],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"full","populate":{}}
    ]})).unwrap();
    let result = engine
        .call("inspect", json!({"view":"assembly","variant":"full"}))
        .unwrap();
    let numbers = &result["reconciliation"];
    assert_eq!(numbers["purchasable_quantity"], 2);
    assert_eq!(numbers["machine_placement_quantity"], 1);
    assert_eq!(numbers["manual_insertion_quantity"], 1);
    assert_eq!(numbers["omitted"]["P"], "wire_termination");
    assert_eq!(numbers["reconciled"], true);
}

#[test]
fn two_variant_fabrication_archives_share_copper_and_keep_distinct_assembly_outputs() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[12,5],"rotation":0,"side":"top"},
        {"op":"place","id":"D1","part":"LED-5MM","library_revision":1,"at":[18,9],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"full","populate":{}},
        {"op":"assembly_variant","name":"sensor","populate":{"R2":false,"D1":false}},
        {"op":"set_assembly_variant_value","variant":"full","component":"R1","value":"1 kΩ"},
        {"op":"set_assembly_variant_value","variant":"sensor","component":"R1","value":"2 kΩ"}
    ]})).unwrap();
    let read = |variant: &str| {
        let result = engine
            .call(
                "export",
                json!({"format":"fab","variant":variant,"stencil":true}),
            )
            .unwrap();
        let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        [
            "copper-top.gbr",
            "copper-bottom.gbr",
            "bom.csv",
            "placement.csv",
            "paste-top.gbr",
        ]
        .into_iter()
        .map(|name| {
            let mut data = String::new();
            archive
                .by_name(name)
                .unwrap()
                .read_to_string(&mut data)
                .unwrap();
            (name, data)
        })
        .collect::<std::collections::BTreeMap<_, _>>()
    };
    let full = read("full");
    let sensor = read("sensor");
    for layer in ["copper-top.gbr", "copper-bottom.gbr"] {
        assert_eq!(full[layer], sensor[layer]);
    }
    for artefact in ["bom.csv", "placement.csv", "paste-top.gbr"] {
        assert_ne!(full[artefact], sensor[artefact]);
    }
    assert!(full["bom.csv"].contains("1 kΩ"));
    assert!(sensor["bom.csv"].contains("2 kΩ"));
}

#[test]
fn fabrication_inspection_reads_an_archived_board_without_its_source_project() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[14,12]},
                {"op":"hole","id":"fixture","at":[6,6],"diameter":0.9}
            ]}),
        )
        .unwrap();
    let result = engine.call("export", json!({"format":"fab"})).unwrap();
    let bundle = result["zip"].as_str().unwrap();
    let report = cli(&["fab-inspect", bundle]);
    assert_eq!(report["source_revision"], 1);
    assert_eq!(report["status"], "ready");
    assert!(
        report["layers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["function"] == "Copper,L1,Top")
    );
    assert_eq!(report["drills"][0]["tools"][0]["diameter_mm"], 0.9);
}

#[test]
fn fabrication_inspection_rejects_case_folded_archive_members_without_extracting() {
    use std::io::Write;
    let dir = Workspace::new();
    let path = dir.path("duplicate.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for name in ["manifest.json", "copper-top.gbr", "COPPER-TOP.GBR"] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"{}").unwrap();
    }
    writer.finish().unwrap();
    let engine = Engine::new(dir.path("unused.etch"), None);
    let failure = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":path}),
        )
        .unwrap_err();
    assert!(failure.to_string().contains("case-folded"));
    assert!(!dir.path("copper-top.gbr").exists());
}

#[test]
fn fabrication_inspection_limits_repeated_expansion_before_reading_members() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = Workspace::new();
    let path = dir.path("oversize.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    writer
        .start_file("manifest.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"{}").unwrap();
    writer.finish().unwrap();
    let data = fs::read(&path).unwrap();
    let directory = data
        .windows(4)
        .position(|marker| marker == b"PK\x01\x02")
        .unwrap();
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start((directory + 24) as u64)).unwrap();
    file.write_all(&(33_u32 * 1024 * 1024).to_le_bytes())
        .unwrap();
    drop(file);
    let engine = Engine::new(dir.path("unused.etch"), None);
    let failure = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":path}),
        )
        .unwrap_err();
    assert!(
        failure.to_string().contains("expanded fabrication archive")
            || failure.to_string().contains("invalid Zip")
    );
}

#[test]
fn fabrication_inventory_reports_both_missing_and_unexpected_members() {
    use std::io::Write;
    let dir = Workspace::new();
    let bundle = dir.path("inventory.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&bundle).unwrap());
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(
        br#"{"status":"draft","files":["manifest.json","copper-top.gbr","outline.gbr"]}"#,
    )
    .unwrap();
    zip.start_file("extra.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"unexpected").unwrap();
    zip.finish().unwrap();
    let report = cli(&["fab-inspect", bundle.to_str().unwrap()]);
    assert_eq!(
        report["inventory"]["missing"],
        json!(["copper-top.gbr", "outline.gbr"])
    );
    assert_eq!(report["inventory"]["unexpected"], json!(["extra.txt"]));
    assert_eq!(report["inventory"]["matches"], false);
}

#[test]
fn fabrication_digest_check_detects_a_modified_drill_and_accepts_legacy_bundles() {
    use std::io::Write;
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[14,12]},
                {"op":"hole","id":"fixture","at":[6,6],"diameter":0.9}
            ]}),
        )
        .unwrap();
    let legacy = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(
        cli(&["fab-inspect", legacy["zip"].as_str().unwrap()])["digests"]["present"],
        false
    );
    let sealed = cli(&[
        "export",
        project.to_str().unwrap(),
        "--fab",
        "--member-digests",
    ]);
    let bytes = fs::read(sealed["zip"].as_str().unwrap()).unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let changed = dir.path("changed.zip");
    let mut output = zip::ZipWriter::new(fs::File::create(&changed).unwrap());
    for index in 0..input.len() {
        let mut member = input.by_index(index).unwrap();
        let name = member.name().to_owned();
        let mut text = String::new();
        member.read_to_string(&mut text).unwrap();
        if name == "non-plated.drl" {
            text = text.replace("C0.900", "C0.800");
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(text.as_bytes()).unwrap();
    }
    output.finish().unwrap();
    let report = cli(&["fab-inspect", changed.to_str().unwrap()]);
    assert_eq!(report["digests"]["mismatches"], json!(["non-plated.drl"]));
}

#[test]
fn fabrication_gerber_metadata_detects_swapped_copper_faces() {
    use std::io::Write;
    let dir = Workspace::new();
    let path = dir.path("swapped.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, body) in [
        (
            "manifest.json",
            r#"{"status":"ready","files":["manifest.json","copper-top.gbr","copper-bottom.gbr"]}"#,
        ),
        ("copper-top.gbr", "%TF.FileFunction,Copper,L2,Bot*%\n"),
        ("copper-bottom.gbr", "%TF.FileFunction,Copper,L1,Top*%\n"),
    ] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let report = cli(&["fab-inspect", path.to_str().unwrap()]);
    let checks = &report["gerber_functions"];
    assert_eq!(checks["matches"], false);
    assert_eq!(checks["issues"].as_array().unwrap().len(), 2);
}

fn mutate_fabrication_zip(
    source: &str,
    target: &std::path::Path,
    member_name: &str,
    mut replace: impl FnMut(&str) -> String,
) {
    use std::io::Write;
    let bytes = fs::read(source).unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(fs::File::create(target).unwrap());
    for index in 0..input.len() {
        let mut member = input.by_index(index).unwrap();
        let name = member.name().to_owned();
        let mut text = String::new();
        member.read_to_string(&mut text).unwrap();
        if name == member_name {
            text = replace(&text);
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(text.as_bytes()).unwrap();
    }
    output.finish().unwrap();
}

#[test]
fn fabrication_comparison_locates_a_shifted_mask_frame() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let source = engine.call("export", json!({"format":"fab"})).unwrap();
    let changed = dir.path("shifted.zip");
    mutate_fabrication_zip(
        source["zip"].as_str().unwrap(),
        &changed,
        "mask-top.gbr",
        |text| {
            text.lines()
                .map(|line| {
                    if let Some((x, tail)) =
                        line.strip_prefix('X').and_then(|line| line.split_once('Y'))
                    {
                        format!("X{}Y{tail}", x.parse::<i64>().unwrap() + 100_000)
                    } else {
                        line.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":changed,"revision":1}),
        )
        .unwrap();
    let issue = &report["coordinate_frames"]["issues"][0];
    assert_eq!(issue["file"], "mask-top.gbr");
    assert_eq!(issue["code"], "shifted_origin");
    assert_eq!(issue["offset_plot_units"], json!([100000, 0]));
}

#[test]
fn fabrication_report_separates_designed_outline_from_observed_profile_extents() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[14,12]}
            ]}),
        )
        .unwrap();
    let source = engine.call("export", json!({"format":"fab"})).unwrap();
    let changed = dir.path("observed-profile.zip");
    mutate_fabrication_zip(
        source["zip"].as_str().unwrap(),
        &changed,
        "outline.gbr",
        |text| text.replace("X14000000Y", "X15000000Y"),
    );
    let report = engine
        .call(
            "inspect",
            json!({
                "view":"fabrication_bundle","bundle":changed,"revision":1
            }),
        )
        .unwrap();
    assert_eq!(report["board_dimensions"]["units"], "um");
    assert_eq!(
        report["board_dimensions"]["designed_outline"]["size_um"],
        json!([14000, 12000])
    );
    assert_eq!(
        report["board_dimensions"]["observed_profile_file"]["size_um"][0].as_f64(),
        Some(15000.0)
    );
    assert_eq!(
        report["board_dimensions"]["observed_profile_file"]["size_um"][1].as_f64(),
        Some(12000.0)
    );
    assert_ne!(
        report["board_dimensions"]["designed_outline"],
        report["board_dimensions"]["observed_profile_file"]
    );
}

#[test]
fn fabrication_comparison_reports_missing_restricted_via_hits_by_drill_program() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[18,12]},
        {"op":"set_copper_layers","inner":["plane"]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"G","pads":["R.1"]},
        {"op":"via","id":"A","net":"G","at":[6,7],"diameter":0.6,"drill":0.3,"span":{"from":"top","to":"plane"}}
    ]})).unwrap();
    let result = engine.call("export", json!({"format":"fab"})).unwrap();
    let modified = dir.path("missing-hit.zip");
    mutate_fabrication_zip(
        result["zip"].as_str().unwrap(),
        &modified,
        "plated-L1-L2.drl",
        |text| {
            text.lines()
                .filter(|line| !line.starts_with('X'))
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":modified,"revision":1}),
        )
        .unwrap();
    let issue = &report["plated_drill_counts"]["issues"][0];
    assert_eq!(issue["file"], "plated-L1-L2.drl");
    assert_eq!(issue["expected"]["300"], 1);
    assert_eq!(issue["actual"]["300"], 0);
}

#[test]
fn fabrication_slot_comparison_rejects_transposed_axes_on_an_offset_slot() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"board_slot","id":"offset","slot":{"center":[8,5],"length":4,"width":0.6,"rotation":0}}
    ]})).unwrap();
    let result = engine.call("export", json!({"format":"fab"})).unwrap();
    let shifted = dir.path("wrong-slot.zip");
    mutate_fabrication_zip(
        result["zip"].as_str().unwrap(),
        &shifted,
        "non-plated.drl",
        |text| {
            text.replace(
                "X6.300Y11.000G85X9.700Y11.000",
                "X5.000Y6.300G85X5.000Y9.700",
            )
        },
    );
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":shifted,"revision":1}),
        )
        .unwrap();
    assert_eq!(report["slot_endpoints"]["matches"], false);
    assert_eq!(
        report["slot_endpoints"]["issues"][0]["missing"],
        json!([[[6300, 11000], [9700, 11000]]])
    );
}

#[test]
fn fabrication_profile_reader_reports_a_gap_where_an_arc_meets_a_line() {
    use std::io::Write;
    let dir = Workspace::new();
    let path = dir.path("profile.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, body) in [
        (
            "manifest.json",
            r#"{"status":"ready","files":["manifest.json","outline.gbr"]}"#,
        ),
        (
            "outline.gbr",
            "%TF.FileFunction,Profile,NP*%\nX1000000Y0D02*\nG03*\nX-1000000Y0I-1000000J0D01*\nG01*\nX-990000Y0D02*\nX1000000Y0D01*\n",
        ),
    ] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let report = cli(&["fab-inspect", path.to_str().unwrap()]);
    assert_eq!(report["profile_closure"]["closed"], false);
    assert!(
        report["profile_closure"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "open_profile_endpoint"
                && issue["at"] == json!([-1000000, 0]))
    );
}

#[test]
fn fabrication_stencil_check_identifies_paste_on_an_excluded_reference() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[18,12]},
        {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R2","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"lite","populate":{"R2":false}}
    ]})).unwrap();
    let export = |variant: Option<&str>| {
        engine
            .call(
                "export",
                variant.map_or(
                    json!({"format":"fab","stencil":true}),
                    |variant| json!({"format":"fab","stencil":true,"variant":variant}),
                ),
            )
            .unwrap()
    };
    let complete = export(None);
    let selected = export(Some("lite"));
    let data = fs::read(complete["zip"].as_str().unwrap()).unwrap();
    let mut full = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut paste = String::new();
    full.by_name("paste-top.gbr")
        .unwrap()
        .read_to_string(&mut paste)
        .unwrap();
    let mutated = dir.path("unpopulated-paste.zip");
    mutate_fabrication_zip(
        selected["zip"].as_str().unwrap(),
        &mutated,
        "paste-top.gbr",
        |_| paste.clone(),
    );
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":mutated,"revision":1}),
        )
        .unwrap();
    assert_eq!(
        report["stencil_population"]["issues"][0]["dnp_references"],
        json!(["R2"])
    );
}

#[test]
fn fabrication_provenance_distinguishes_different_boards_with_equal_revision_numbers() {
    let dir = Workspace::new();
    let first = Engine::new(dir.path("first.etch"), None);
    let second = Engine::new(dir.path("second.etch"), None);
    for (engine, diameter) in [(&first, 0.8), (&second, 0.9)] {
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[
                    {"op":"outline","min":[0,0],"max":[16,12]},
                    {"op":"hole","id":"tooling","at":[5,5],"diameter":diameter}
                ]}),
            )
            .unwrap();
    }
    let result = first.call("export", json!({"format":"fab"})).unwrap();
    let request = json!({"view":"fabrication_bundle","bundle":result["zip"],"revision":1});
    assert_eq!(
        first.call("inspect", request.clone()).unwrap()["board_provenance"]["matches"],
        true
    );
    assert_eq!(
        second.call("inspect", request).unwrap()["board_provenance"]["matches"],
        false
    );
}

#[test]
fn fabrication_comparison_ignores_zip_order_and_gerber_member_renames() {
    use std::io::Write;
    let dir = Workspace::new();
    let original = dir.path("left.zip");
    let renamed = dir.path("right.zip");
    let archive = |path: &std::path::Path, name: &str, reversed: bool| {
        let manifest = json!({"files":["manifest.json",name]});
        let mut entries = [
            ("manifest.json", manifest.to_string()),
            (name, "%TF.FileFunction,Copper,L1,Top*%\n".into()),
        ];
        if reversed {
            entries.reverse();
        }
        let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, text) in entries {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    };
    archive(&original, "copper-top.gbr", false);
    archive(&renamed, "top-renamed.gbr", true);
    let report = cli(&[
        "fab-compare",
        original.to_str().unwrap(),
        renamed.to_str().unwrap(),
    ]);
    assert_eq!(report["matches"], true);
}

#[test]
fn copper_geometry_summary_distinguishes_an_aperture_rename_from_a_moved_flash() {
    use std::io::Write;
    let dir = Workspace::new();
    let archive = |filename: &str, aperture: u32, x: i32| {
        let path = dir.path(filename);
        let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        writer
            .start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer
            .write_all(br#"{"files":["manifest.json","copper-top.gbr"]}"#)
            .unwrap();
        writer
            .start_file("copper-top.gbr", zip::write::SimpleFileOptions::default())
            .unwrap();
        write!(writer,"%TF.FileFunction,Copper,L1,Top*%\n%ADD{aperture}C,0.900*%\nD{aperture}*\nX{x}Y5000D03*\n").unwrap();
        writer.finish().unwrap();
        path
    };
    let original = archive("source.zip", 10, 5000);
    let rename = archive("rename.zip", 12, 5000);
    let moved = archive("moved.zip", 12, 6000);
    let compare = |right: &std::path::Path| {
        cli(&[
            "fab-compare",
            original.to_str().unwrap(),
            right.to_str().unwrap(),
        ])
    };
    assert_eq!(
        compare(&rename)["copper_geometry"][0]["geometry_changed"],
        false
    );
    let changes = compare(&moved);
    assert_eq!(changes["copper_geometry"][0]["geometry_changed"], true);
    assert_eq!(
        changes["copper_geometry"][0]["added"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn fabrication_bundle_diff_reports_drill_diameter_substitutions() {
    let dir = Workspace::new();
    let build = |name, diameter| {
        let engine = Engine::new(dir.path(name), None);
        engine
            .call(
                "apply",
                json!({"revision":0,"edits":[
                    {"op":"outline","min":[0,0],"max":[12,12]},
                    {"op":"hole","id":"H","at":[5,5],"diameter":diameter}
                ]}),
            )
            .unwrap();
        engine.call("export", json!({"format":"fab"})).unwrap()
    };
    let first = build("first.etch", 0.8);
    let second = build("second.etch", 0.9);
    let result = cli(&[
        "fab-compare",
        first["zip"].as_str().unwrap(),
        second["zip"].as_str().unwrap(),
    ]);
    assert_eq!(
        result["drill_tools"][0]["changes"],
        json!([
            {"diameter_um":800,"before":1,"after":0,"delta":-1},
            {"diameter_um":900,"before":0,"after":1,"delta":1}
        ])
    );
}

#[test]
fn candidate_comparison_separates_physical_geometry_from_manifest_checksums() {
    use std::io::Write;

    let dir = Workspace::new();
    let bundle = |filename: &str, candidate: &str| {
        let path = dir.path(filename);
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        archive
            .start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        write!(
            archive,
            "{{\"candidate\":\"{candidate}\",\"files\":[\"manifest.json\",\"copper-top.gbr\"]}}"
        )
        .unwrap();
        archive
            .start_file("copper-top.gbr", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(b"%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,0.900*%\nD10*\nX5000Y5000D03*\n")
            .unwrap();
        archive.finish().unwrap();
        path
    };
    let first = bundle("candidate-a.zip", "candidate-a");
    let second = bundle("candidate-b.zip", "candidate-b");
    let comparison = cli(&[
        "fab-compare",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
    ]);
    assert_eq!(comparison["physical_matches"], true);
    assert_eq!(comparison["copper_geometry"], json!([]));
    assert_eq!(comparison["manifest_checksums"]["changed"], true);
    assert!(
        comparison["member_checksums"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["member"] == "manifest.json" && entry["changed"] == true)
    );
    assert!(
        comparison["member_checksums"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["member"] == "copper-top.gbr" && entry["changed"] == false)
    );
}

#[test]
fn fabrication_draft_issue_ledger_groups_blocking_codes_with_object_identifiers() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,12]},
        {"op":"place","id":"L","part":"R-0805","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"open","pads":["L.1","R.1"]}
    ]})).unwrap();
    let response = cli(&[
        "export",
        project.to_str().unwrap(),
        "--fab",
        "--issue-ledger",
    ]);
    let bytes = fs::read(response["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let ledger: Value =
        serde_json::from_reader(archive.by_name("draft-issues.json").unwrap()).unwrap();
    assert_eq!(ledger["status"], "draft");
    let groups = ledger["groups"].as_object().unwrap();
    assert!(
        groups
            .values()
            .flat_map(|value| value.as_array().unwrap())
            .any(|row| row["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item == "L.1" || item == "R.1"))
    );
}

#[test]
fn explicit_fabrication_release_requires_a_clean_board_without_changing_draft_exports() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,12]},
        {"op":"place","id":"L","part":"R-0805","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"open","pads":["L.1","R.1"]}
    ]})).unwrap();
    let failure = engine
        .call("export", json!({"format":"fab","release":true}))
        .unwrap_err();
    assert!(failure.to_string().contains("blocking board findings"));
    let draft = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(draft["check_status"], "fail");
    let clean_project = dir.path("clean.etch");
    Engine::new(&clean_project, None)
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[14,10]}
            ]}),
        )
        .unwrap();
    let clean = cli(&[
        "export",
        clean_project.to_str().unwrap(),
        "1",
        "--fab",
        "--release",
    ]);
    assert_eq!(clean["check_status"], "pass");
}

#[test]
fn fabrication_parser_flags_a_missing_flash_and_incorrect_mask_polarity() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[5,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let source = engine.call("export", json!({"format":"fab"})).unwrap();
    let changed = dir.path("bad-mask.zip");
    mutate_fabrication_zip(
        source["zip"].as_str().unwrap(),
        &changed,
        "mask-top.gbr",
        |text| {
            text.lines()
                .filter(|line| !line.ends_with("D03*"))
                .map(|line| line.replace("FilePolarity,Negative", "FilePolarity,Positive"))
                .collect::<Vec<_>>()
                .join("\n")
        },
    );
    let report = engine
        .call(
            "inspect",
            json!({"view":"fabrication_bundle","bundle":changed,"revision":1}),
        )
        .unwrap();
    assert_eq!(
        report["gerber_functions"]["issues"][0]["code"],
        "gerber_file_polarity"
    );
    assert_eq!(
        report["coordinate_frames"]["issues"][0]["file"],
        "mask-top.gbr"
    );
    assert_eq!(report["coordinate_frames"]["issues"][0]["actual_points"], 0);
}

#[test]
fn panel_grid_checks_dimension_and_total_copy_limits() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[8,6]}]}),
        )
        .unwrap();
    let inspect = |rows, columns| {
        engine.call(
            "inspect",
            json!({"view":"panel","panel":{"rows":rows,"columns":columns}}),
        )
    };
    for size in [(0, 2), (32, 32), (65535, 65535), (33, 1)] {
        assert!(inspect(size.0, size.1).is_err());
    }
    assert_eq!(inspect(2, 3).unwrap()["copy_count"], 6);
}

#[test]
fn panel_placement_translates_a_nonzero_source_origin_with_unequal_gutters() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[2,3],"max":[10,9]}]}),
        )
        .unwrap();
    let info = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":2,"columns":2,"gap_mm":[1,2]}}),
        )
        .unwrap();
    assert_eq!(info["size_um"], json!([17000, 14000]));
    assert_eq!(info["instances"][3]["offset_um"], json!([9000, 8000]));
    assert_eq!(
        info["instances"][3]["native_translation_um"],
        json!([7000, -17000])
    );
}

#[test]
fn panel_rejects_oversize_arrays_before_plotting() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let error = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":2,"columns":3,
        "gap_mm":[1,0.5],"maximum_size_mm":[31,18]}}),
        )
        .unwrap_err();
    assert!(error.to_string().contains("panel extent 32000 × 16500 µm"));
}

#[test]
fn panel_instance_names_are_stable_and_unique_for_each_row_and_column() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[8,6]}]}),
        )
        .unwrap();
    let info = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":2,"columns":3}}),
        )
        .unwrap();
    let names: Vec<_> = info["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|instance| instance["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["R01C01", "R01C02", "R01C03", "R02C01", "R02C02", "R02C03"]
    );
    assert_eq!(info["instances"][0]["assembly_frame"]["rotation_deg"], 0);
    assert_eq!(
        info["instances"][0]["assembly_frame"]["origin_um"],
        json!([0, 0])
    );
    assert_eq!(
        info["instances"][5]["assembly_frame"]["origin_um"],
        json!([16000, 6000])
    );
}

#[test]
fn reordered_panel_instances_keep_geometry_and_tab_references_by_identity() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let info = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":2,"gap_mm":[2,0],"rail_mm":3,"route_width_mm":1,
                "instance_order":["R01C02","R01C01"],
                "tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}],
                "tooling_holes":[{"at_mm":[1.5,1.5],"diameter_mm":2}]
            }}),
        )
        .unwrap();
    assert_eq!(info["instances"][0]["id"], "R01C02");
    assert_eq!(info["instances"][0]["offset_um"], json!([15000, 3000]));
    assert_eq!(info["instances"][1]["id"], "R01C01");
    assert_eq!(info["instances"][1]["offset_um"], json!([3000, 3000]));
    assert_eq!(info["channels"]["tabs"][0]["instance"], "R01C01");
    assert_eq!(info["tooling_holes"][0]["at_um"], json!([1500, 1500]));
}

#[test]
fn named_panel_datums_remain_panel_local_with_a_translated_board_origin() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[20,30],"max":[30,38]}]}),
        )
        .unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"datums":[{"name":"A","at_mm":[3,4]}]
            }}),
        )
        .unwrap();
    assert_eq!(panel["datums"], json!([{"name":"A","at_um":[3000,4000]}]));
}

#[test]
fn panel_rail_fixture_envelope_rejects_intersecting_tooling_feature() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let result = engine.call(
        "inspect",
        json!({"view":"panel","panel":{
            "rows":1,"columns":1,"rail_mm":3,
            "tooling_holes":[{"at_mm":[1.5,1.5],"diameter_mm":2}],
            "fixture_envelopes":[{"name":"clamp-body","min_mm":[1,1],"max_mm":[2,2]}]
        }}),
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("fixture envelope clamp-body")
    );
}

#[test]
fn panel_fiducial_population_follows_top_and_bottom_assembly_faces() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let package = engine
        .call(
            "export",
            json!({"format":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":3,
                "fiducials":[
                    {"at_mm":[1.5,1.5],"diameter_mm":1,"side":"top"},
                    {"at_mm":[14.5,12.5],"diameter_mm":1,"side":"bottom"}
                ]
            }}),
        )
        .unwrap();
    let bytes = fs::read(package["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut read = |name: &str| {
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    };
    let top = read("copper-top.gbr");
    let bottom = read("copper-bottom.gbr");
    let top_mask = read("mask-top.gbr");
    let bottom_mask = read("mask-bottom.gbr");
    assert!(top.contains("X1500000Y1500000D03*"));
    assert!(!top.contains("X14500000Y12500000D03*"));
    assert!(bottom.contains("X14500000Y12500000D03*"));
    assert!(!bottom.contains("X1500000Y1500000D03*"));
    assert!(top_mask.contains("X1500000Y1500000D03*"));
    assert!(bottom_mask.contains("X14500000Y12500000D03*"));
}

#[test]
fn panel_keepaway_reports_derived_instance_conflict_without_board_edit() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let before = engine.call("tx", json!({"action":"status"})).unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":3,
                "keepaway_regions":[{"name":"clamp-sweep","min_mm":[3.5,3.5],"max_mm":[4,4]}]
            }}),
        )
        .unwrap();
    assert_eq!(panel["keepaway_findings"][0]["region"], "clamp-sweep");
    assert_eq!(panel["keepaway_findings"][0]["feature"], "board_instance");
    assert_eq!(panel["keepaway_findings"][0]["role"], "assembly");
    assert_eq!(panel["keepaway_findings"][0]["instance"], "R01C01");
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap(),
        before
    );
}

#[test]
fn panel_handling_zones_keep_outline_copper_and_assembly_roles() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":3,
                "keepaway_regions":[
                    {"name":"edge-profile","role":"outline","min_mm":[3.5,3.5],"max_mm":[4,4]},
                    {"name":"copper-no-touch","role":"copper","min_mm":[4,4],"max_mm":[4.5,4.5]},
                    {"name":"hand-clearance","role":"assembly","min_mm":[5,5],"max_mm":[5.5,5.5]}
                ]
            }}),
        )
        .unwrap();
    let roles = panel["keepaway_findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["role"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        roles,
        std::collections::BTreeSet::from(["assembly", "copper", "outline"])
    );
}

#[test]
fn panel_tabs_keep_generic_routed_and_scoring_process_categories() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[12,8]}]}),
        )
        .unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":1,"route_width_mm":1,
                "tabs":[
                    {"instance":"R01C01","edge":"top","center_mm":3,"width_mm":2,"process":"routed_tab"},
                    {"instance":"R01C01","edge":"top","center_mm":8,"width_mm":2,"process":"scoring"}
                ]
            }}),
        )
        .unwrap();
    assert_eq!(panel["channels"]["tabs"][0]["process"], "routed_tab");
    assert_eq!(panel["channels"]["tabs"][1]["process"], "scoring");
}

#[test]
fn panel_separation_rejects_disconnected_tabs_and_insufficient_joint_coverage() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[12,8]}]}),
        )
        .unwrap();
    let inspect = |center_mm, minimum_joint_coverage_mm| {
        engine.call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":1,"route_width_mm":1,
                "minimum_joint_coverage_mm":minimum_joint_coverage_mm,
                "tabs":[{"instance":"R01C01","edge":"top","center_mm":center_mm,"width_mm":2}]
            }}),
        )
    };
    let disconnected = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":1,"rail_mm":1,"route_width_mm":1,
                "tabs":[{"instance":"R02C01","edge":"top","center_mm":5,"width_mm":2}]
            }}),
        )
        .unwrap_err();
    assert!(
        disconnected
            .to_string()
            .contains("unknown panel tab instance")
    );
    assert!(
        inspect(5, 3.0)
            .unwrap_err()
            .to_string()
            .contains("required joint coverage")
    );
}

#[test]
fn panel_recipe_comparison_attributes_changes_by_manufacturing_category() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[12,8]}]}),
        )
        .unwrap();
    let first = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":1,"columns":2}}),
        )
        .unwrap();
    let second = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":2,"rail_mm":2,"gap_mm":[1,0],
                "instance_offsets_mm":{"R01C02":[0,1]},
                "fiducials":[{"at_mm":[1,1],"diameter_mm":0.5}],
                "route_width_mm":1,
                "tabs":[{"instance":"R01C01","edge":"top","center_mm":4,"width_mm":2}]
            }}),
        )
        .unwrap();
    let changes = etchline::fab::panel::compare_recipe_records(&first, &second);
    assert!(changes.placement_changed);
    assert!(changes.rails_changed);
    assert!(changes.reference_marks_changed);
    assert!(changes.separation_changed);
}

#[test]
fn panel_coordinate_lookup_round_trips_native_point_and_reference() {
    let frame = etchline::fab::panel::AssemblyFrame {
        origin_um: [5000, 7000],
        rotation_deg: 90,
        source_origin_um: [2000, 3000],
        source_size_um: [10_000, 8_000],
    };
    let lookup =
        etchline::fab::panel::lookup_instance_coordinate("R02C03", "U7", frame, [3000, 4000])
            .unwrap();
    assert_eq!(lookup.panel_at_um, [12_000, 8000]);
    assert_eq!(lookup.reference, "U7");
    assert_eq!(lookup.instance, "R02C03");
    assert_eq!(
        frame.panel_to_board(lookup.panel_at_um),
        Some(lookup.board_at_um)
    );
}

#[test]
fn panel_finding_provenance_recovers_board_object_and_instance() {
    let frame = etchline::fab::panel::AssemblyFrame {
        origin_um: [20_000, 10_000],
        rotation_deg: 0,
        source_origin_um: [1000, 2000],
        source_size_um: [8000, 6000],
    };
    let provenance = etchline::fab::panel::trace_finding_provenance(
        "R01C02",
        "track:CLK:3",
        "U4",
        frame,
        [22_500, 13_500],
    )
    .unwrap();
    assert_eq!(provenance.instance, "R01C02");
    assert_eq!(provenance.board_object_id, "track:CLK:3");
    assert_eq!(provenance.reference, "U4");
    assert_eq!(provenance.board_at_um, [3500, 5500]);
}

#[test]
fn panel_manifest_identity_ignores_instance_display_order_and_tracks_profile() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let first = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"panel","panel":{"rows":1,"columns":2}}),
        )
        .unwrap();
    let reordered = engine
        .call(
            "inspect",
            json!({"revision":1,"view":"panel","panel":{
                "rows":1,"columns":2,"instance_order":["R01C02","R01C01"]
            }}),
        )
        .unwrap();
    assert_eq!(first["recipe_sha256"], reordered["recipe_sha256"]);

    let old = engine
        .call(
            "export",
            json!({"revision":1,"format":"panel","panel":{"rows":1,"columns":2}}),
        )
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"outline","min":[0,0],"max":[11,8]}]}),
        )
        .unwrap();
    let new = engine
        .call(
            "export",
            json!({"revision":2,"format":"panel","panel":{"rows":1,"columns":2}}),
        )
        .unwrap();
    let manifest = |path: &str| {
        let bytes = fs::read(path).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut contents = String::new();
        archive
            .by_name("manifest.json")
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        serde_json::from_str::<Value>(&contents).unwrap()
    };
    let old_manifest = manifest(old["zip"].as_str().unwrap());
    let new_manifest = manifest(new["zip"].as_str().unwrap());
    assert_eq!(old_manifest["recipe_sha256"], first["recipe_sha256"]);
    assert_eq!(
        old_manifest["source_profile_sha256"],
        first["source_profile_sha256"]
    );
    assert_ne!(
        old_manifest["source_profile_sha256"],
        new_manifest["source_profile_sha256"]
    );
    assert_ne!(old_manifest["recipe_sha256"], new_manifest["recipe_sha256"]);
}

#[test]
fn rotated_panel_package_links_fiducials_drills_and_assembly_placement() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[
                {"op":"outline","min":[0,0],"max":[10,8]},
                {"op":"place","id":"R1","part":"R-0805","library_revision":1,"at":[2,3],"rotation":0,"side":"top"},
                {"op":"board_slot","id":"fixture-slot","slot":{"center":[2,3],"length":1.5,"width":0.6,"rotation":0}}
            ]}),
        )
        .unwrap();
    let package = engine
        .call(
            "export",
            json!({"format":"panel","panel":{
                "rows":1,"columns":2,
                "instance_rotations":{"R01C02":90},
                "rail_mm":2,
                "fiducials":[{"at_mm":[1,1],"diameter_mm":0.5,"side":"top"}]
            }}),
        )
        .unwrap();
    let bytes = fs::read(package["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut placement = String::new();
    archive
        .by_name("panel-placement.csv")
        .unwrap()
        .read_to_string(&mut placement)
        .unwrap();
    assert!(placement.contains("R01C01/R1,R01C01,R1,R-0805,1,0805,4.000,7.000,top,0"));
    assert!(placement.contains("R01C02/R1,R01C02,R1,R-0805,1,0805,15.000,4.000,top,90"));
    let mut drill = String::new();
    archive
        .by_name("non-plated.drl")
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert!(drill.contains("X15.000Y3.550G85X15.000Y4.450"), "{drill}");
    let mut top_copper = String::new();
    archive
        .by_name("copper-top.gbr")
        .unwrap()
        .read_to_string(&mut top_copper)
        .unwrap();
    assert!(top_copper.contains("X1000000Y1000000D03*"));
    let mut manifest = String::new();
    archive
        .by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    let manifest: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(
        manifest["instances"][1]["assembly_frame"]["rotation_deg"],
        90
    );
    assert_eq!(manifest["fiducials"][0]["side"], "top");
}

#[test]
fn rejected_panel_recipes_preserve_project_and_previous_publication_bytes() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let published = engine
        .call(
            "export",
            json!({"format":"panel","panel":{"rows":1,"columns":1,"rail_mm":2}}),
        )
        .unwrap();
    let project_before = fs::read(&project).unwrap();
    let archive_path = PathBuf::from(published["zip"].as_str().unwrap());
    let archive_before = fs::read(&archive_path).unwrap();

    let oversized = engine.call(
        "export",
        json!({"format":"panel","panel":{
            "rows":2,"columns":2,"maximum_size_mm":[12,10]
        }}),
    );
    assert!(oversized.is_err());
    let fixture_conflict = engine.call(
        "export",
        json!({"format":"panel","panel":{
            "rows":1,"columns":1,"rail_mm":2,
            "tooling_holes":[{"at_mm":[1,1],"diameter_mm":1}],
            "fixture_envelopes":[{"name":"clamp","min_mm":[0.5,0.5],"max_mm":[1.5,1.5]}]
        }}),
    );
    assert!(fixture_conflict.is_err());
    assert_eq!(fs::read(&project).unwrap(), project_before);
    assert_eq!(fs::read(&archive_path).unwrap(), archive_before);
}

#[test]
fn panel_preview_flags_a_disallowed_instance_orientation() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":2,"preview":true,
                "instance_rotations":{"R01C02":90},
                "allowed_assembly_rotations_deg":[0]
            }}),
        )
        .unwrap();
    assert_eq!(panel["instances"][1]["assembly_frame"]["rotation_deg"], 90);
    assert_eq!(
        panel["assembly_orientation_findings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        panel["assembly_orientation_findings"][0]["instance"],
        "R01C02"
    );
    let svg = fs::read_to_string(panel["svg"].as_str().unwrap()).unwrap();
    assert!(svg.contains("data-instance=\"R01C02\" data-rotation-deg=\"90\""));
}

#[test]
fn panel_inspection_detects_partial_edge_adjacency() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let panel = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{
                "rows":1,"columns":2,"instance_offsets_mm":{"R01C02":[0,6]}
            }}),
        )
        .unwrap();
    assert_eq!(panel["adjacency_findings"].as_array().unwrap().len(), 1);
    assert_eq!(panel["adjacency_findings"][0]["first"], "R01C01");
    assert_eq!(panel["adjacency_findings"][0]["second"], "R01C02");
    assert_eq!(panel["adjacency_findings"][0]["axis"], "vertical_edge");
    assert_eq!(panel["adjacency_findings"][0]["overlap_um"], 2000);
    assert_eq!(panel["adjacency_findings"][0]["full_edge_um"], 8000);
}

#[test]
fn panel_copper_reuses_apertures_and_translates_each_flash() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[2,3],"max":[12,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[6,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"panel","panel":{"rows":1,"columns":2,"gap_mm":[1,0]}}),
        )
        .unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut copper = String::new();
    archive
        .by_name("copper-top.gbr")
        .unwrap()
        .read_to_string(&mut copper)
        .unwrap();
    assert_eq!(copper.matches("%TF.FileFunction").count(), 1);
    assert_eq!(copper.matches("D03*").count(), 4);
    assert!(copper.contains("X3050000Y6000000D03*"));
    assert!(copper.contains("X14050000Y6000000D03*"));
}

#[test]
fn panel_paste_preserves_variant_omissions_on_every_copy() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"lite","populate":{"B":false}}
    ]})).unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"panel","variant":"lite","stencil":true,
        "panel":{"rows":1,"columns":2,"gap_mm":[1,0]}}),
        )
        .unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("paste-top.gbr")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text.matches("D03*").count(), 4);
    assert!(archive.by_name("mask-top.gbr").is_ok());
}

#[test]
fn panel_adds_stable_silk_labels_in_a_clear_interboard_gutter() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let result=engine.call("export",json!({"format":"panel","panel":{"rows":2,"columns":1,"gap_mm":[0,2],"silk_labels":true}})).unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let report: Value = serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(report["silk_labels"], json!(["R01C01", "R02C01"]));
    let mut silk = String::new();
    archive
        .by_name("silk-top.gbr")
        .unwrap()
        .read_to_string(&mut silk)
        .unwrap();
    assert!(silk.contains("%TF.FileFunction,Legend,Top*%"));
    assert!(silk.contains("Y8650000"));
}

#[test]
fn panel_drill_slots_are_repeated_with_their_original_tool() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[2,3],"max":[12,12]},
        {"op":"board_slot","id":"slot","slot":{"center":[6,6],"length":3,"width":0.6,"rotation":0}}
    ]})).unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"panel","panel":{"rows":1,"columns":2,"gap_mm":[1,0]}}),
        )
        .unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut drill = String::new();
    archive
        .by_name("non-plated.drl")
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert_eq!(drill.matches("T01C0.600").count(), 1);
    assert!(drill.contains("X2.800Y6.000G85X5.200Y6.000"));
    assert!(drill.contains("X13.800Y6.000G85X16.200Y6.000"));
}

#[test]
fn panel_rails_expand_the_outer_envelope_and_offset_board_copies() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":2,"columns":1,"gap_mm":[0,2],"rail_mm":3}}),
        )
        .unwrap();
    assert_eq!(result["size_um"], json!([16000, 24000]));
    assert_eq!(result["rail_um"], 3000);
    assert_eq!(result["instances"][1]["offset_um"], json!([3000, 13000]));
}

#[test]
fn panel_tooling_holes_respect_unit_and_panel_edges() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let panel = |location| {
        json!({"format":"panel","panel":{"rows":1,"columns":1,"rail_mm":3,
        "tooling_holes":[{"at_mm":location,"diameter_mm":1.5}]}})
    };
    assert!(
        engine
            .call("export", panel([3.0, 4.0]))
            .unwrap_err()
            .to_string()
            .contains("cut path")
    );
    let exported = engine.call("export", panel([1.5, 1.5])).unwrap();
    let data = fs::read(exported["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut drill = String::new();
    archive
        .by_name("non-plated.drl")
        .unwrap()
        .read_to_string(&mut drill)
        .unwrap();
    assert!(drill.contains("C1.500"));
    assert!(drill.contains("X1.500Y1.500"));
}

#[test]
fn panel_fiducial_requires_copper_isolation_and_an_enlarged_mask_opening() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let panel = |x| {
        json!({"format":"panel","panel":{"rows":1,"columns":1,"rail_mm":3,
        "fiducials":[{"at_mm":[x,1.5],"diameter_mm":1.0}]}})
    };
    assert!(engine.call("export", panel(0.5)).is_err());
    let result = engine.call("export", panel(1.5)).unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    for (member, diameter) in [("copper-top.gbr", "1.000"), ("mask-top.gbr", "1.400")] {
        let mut plot = String::new();
        archive
            .by_name(member)
            .unwrap()
            .read_to_string(&mut plot)
            .unwrap();
        assert!(plot.contains(&format!("C,{diameter}*%")));
        assert!(plot.contains("X1500000Y1500000D03*"));
    }
}

#[test]
fn routed_panel_requires_clearance_for_the_selected_cutter() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let inspect = |gap| {
        engine.call(
            "inspect",
            json!({"view":"panel","panel":{"rows":1,"columns":2,
        "gap_mm":[gap,0],"rail_mm":3,"route_width_mm":1.2}}),
        )
    };
    assert!(
        inspect(1)
            .unwrap_err()
            .to_string()
            .contains("routing cutter")
    );
    let routed = inspect(2).unwrap();
    assert_eq!(routed["channels"]["width_um"], 1200);
    assert_eq!(routed["channels"]["paths"].as_array().unwrap().len(), 8);
}

#[test]
fn panel_routes_leave_a_breakaway_bridge_between_each_named_tab_boundary() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let result=engine.call("inspect",json!({"view":"panel","panel":{"rows":1,"columns":1,"rail_mm":3,
        "route_width_mm":1,"tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}]
    }})).unwrap();
    let paths = result["channels"]["paths"].as_array().unwrap();
    assert!(paths.contains(&json!([[3000, 11000], [6500, 11000]])));
    assert!(paths.contains(&json!([[9500, 11000], [13000, 11000]])));
    assert!(!paths.contains(&json!([[6500, 11000], [9500, 11000]])));
}

#[test]
fn mouse_bites_require_drill_web_and_leave_material_at_each_tab_end() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let inspect = |pitch| {
        engine.call("inspect",json!({"view":"panel","panel":{"rows":1,"columns":1,"rail_mm":3,
        "route_width_mm":1,"tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}],
        "mouse_bites":{"diameter_mm":0.3,"pitch_mm":pitch,"minimum_web_mm":0.15,"end_margin_mm":0.2}
    }}))
    };
    assert!(inspect(0.4).unwrap_err().to_string().contains("drill web"));
    let accepted = inspect(0.5).unwrap();
    let holes = accepted["mouse_bite_holes"].as_array().unwrap();
    assert_eq!(holes.len(), 3);
    assert_eq!(holes[0]["at_um"], json!([7500, 11000]));
    assert_eq!(holes[2]["at_um"], json!([8500, 11000]));
}

#[test]
fn panel_placement_names_and_translates_each_smd_reference() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[2,3],"max":[12,12]},
        {"op":"place","id":"R","part":"R-0805","library_revision":1,"at":[6,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"panel","panel":{"rows":1,"columns":2,"gap_mm":[1,0]}}),
        )
        .unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut placement = String::new();
    archive
        .by_name("panel-placement.csv")
        .unwrap()
        .read_to_string(&mut placement)
        .unwrap();
    assert!(placement.contains("R01C01/R,R01C01,R,R-0805,1,0805,4.000,6.000,top,0"));
    assert!(placement.contains("R01C02/R,R01C02,R,R-0805,1,0805,15.000,6.000,top,0"));
}

#[test]
fn panel_bom_multiplies_the_fitted_unit_population() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"assembly_variant","name":"lite","populate":{"B":false}}
    ]})).unwrap();
    let result = engine
        .call(
            "export",
            json!({"format":"panel","variant":"lite","panel":{"rows":2,"columns":3}}),
        )
        .unwrap();
    let bytes = fs::read(result["zip"].as_str().unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut unit = String::new();
    archive
        .by_name("unit-bom.csv")
        .unwrap()
        .read_to_string(&mut unit)
        .unwrap();
    assert!(unit.contains("R-0805,1,0805,smd,1,A"));
    let mut panel = String::new();
    archive
        .by_name("panel-bom.csv")
        .unwrap()
        .read_to_string(&mut panel)
        .unwrap();
    assert!(panel.contains("R-0805,1,1,6,"));
    let mut disposition = String::new();
    archive
        .by_name("panel-disposition.csv")
        .unwrap()
        .read_to_string(&mut disposition)
        .unwrap();
    assert!(disposition.contains("R01C01/A,R01C01,A,populate,top,0805,R-0805,1"));
    assert!(disposition.contains("R01C01/B,R01C01,B,dnp,top,0805,R-0805,1"));
    assert!(disposition.contains("R02C03/B,R02C03,B,dnp,top,0805,R-0805,1"));
}

#[test]
fn panel_svg_annotates_unit_bounds_channels_tabs_and_rail_tooling() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,8]}]}),
        )
        .unwrap();
    let result = engine
        .call(
            "inspect",
            json!({"view":"panel","panel":{"rows":1,"columns":1,"preview":true,
        "rail_mm":3,"route_width_mm":1,"tooling_holes":[{"at_mm":[1.5,1.5],"diameter_mm":1}],
        "tabs":[{"instance":"R01C01","edge":"top","center_mm":5,"width_mm":2}]}}),
        )
        .unwrap();
    let text = fs::read_to_string(result["svg"].as_str().unwrap()).unwrap();
    for marker in [
        "data-instance=\"R01C01\"",
        "data-feature=\"channel\"",
        "data-feature=\"tab\"",
        "data-feature=\"tooling\"",
    ] {
        assert!(text.contains(marker), "{marker}");
    }
}

#[test]
fn panel_zip_inherits_draft_status_and_does_not_modify_the_source_project() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"open","pads":["A.1","B.1"]}
    ]})).unwrap();
    let before = fs::read(&project).unwrap();
    let request = dir.path("panel.json");
    fs::write(
        &request,
        br#"{"revision":1,"panel":{"rows":2,"columns":2,"gap_mm":[1,1],"rail_mm":2}}"#,
    )
    .unwrap();
    let response = cli(&[
        "export",
        project.to_str().unwrap(),
        "--panel",
        request.to_str().unwrap(),
    ]);
    assert_eq!(response["status"], "draft");
    let path = response["zip"].as_str().unwrap();
    let bytes = fs::read(path).unwrap();
    assert_eq!(fs::read(&project).unwrap(), before);
    let repeat = cli(&[
        "export",
        project.to_str().unwrap(),
        "--panel",
        request.to_str().unwrap(),
    ]);
    assert_eq!(fs::read(repeat["zip"].as_str().unwrap()).unwrap(), bytes);
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let manifest: Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["kind"], "derived_panel");
    assert_eq!(manifest["instances"].as_array().unwrap().len(), 4);
    assert_eq!(manifest["source_revision"], 1);
    assert_eq!(manifest["checks"]["status"], "fail");
}

#[test]
fn placement_review_points_to_the_nearest_outline_segment_and_courtyard_point() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[14,12]},
        {"op":"footprint","id":"case","revision":1,"description":"Fixture","source":"test",
            "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}},
        {"op":"place","id":"P","part":"case","library_revision":1,"at":[2,6],"rotation":0,"side":"top"}
    ]})).unwrap();
    let result = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let report: Value =
        serde_json::from_slice(&fs::read(result["report"].as_str().unwrap()).unwrap()).unwrap();
    let distance = &report["edge_distances"]["P"];
    assert_eq!(distance["distance_um"], 1000);
    assert_eq!(distance["profile_segment"], 3);
    assert_eq!(distance["courtyard_point_um"][0], 1000.0);
    assert_eq!(distance["profile_point_um"][0], 0.0);
}

#[test]
fn placement_per_net_costs_reconcile_to_the_reported_total() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"one","pads":["A.1","B.1"]},
        {"op":"connect","net":"two","pads":["A.2","B.2"]}
    ]})).unwrap();
    let result = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let report: Value =
        serde_json::from_reader(fs::File::open(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let costs = &report["placement_cost"];
    assert_eq!(costs["nets"]["one"]["cost_um"], 6000);
    assert_eq!(costs["nets"]["two"]["cost_um"], 6000);
    assert_eq!(costs["total_um"], 12000);
}

#[test]
fn placement_groups_reject_unknown_and_multiply_owned_references() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, value| {
        edit(
            board,
            serde_json::from_value(value).unwrap(),
            etchline::parts::get,
        )
    };
    for (component, x) in [("A", 4), ("B", 8), ("C", 12)] {
        apply(&mut board,json!({"op":"place","id":component,"part":"R-0805","library_revision":1,"at":[x,5],"rotation":0,"side":"top"})).unwrap();
    }
    assert!(
        apply(
            &mut board,
            json!({"op":"set_placement_group","id":"one","members":["A","unknown"]})
        )
        .is_err()
    );
    apply(
        &mut board,
        json!({"op":"set_placement_group","id":"one","members":["A","B"]}),
    )
    .unwrap();
    assert!(
        apply(
            &mut board,
            json!({"op":"set_placement_group","id":"two","members":["B","C"]})
        )
        .is_err()
    );
    assert_eq!(
        serde_json::to_value(&board).unwrap()["placement_groups"],
        json!({"one":["A","B"]})
    );
}

#[test]
fn a_locked_group_member_rolls_back_the_entire_translation() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, value| {
        edit(
            board,
            serde_json::from_value(value).unwrap(),
            etchline::parts::get,
        )
    };
    for (id, x) in [("A", 4), ("B", 8)] {
        apply(&mut board,json!({"op":"place","id":id,"part":"R-0805","library_revision":1,"at":[x,5],"rotation":0,"side":"top"})).unwrap();
    }
    apply(
        &mut board,
        json!({"op":"set_placement_group","id":"channel","members":["A","B"]}),
    )
    .unwrap();
    apply(
        &mut board,
        json!({"op":"set_component_lock","id":"B","locked":true}),
    )
    .unwrap();
    let before = board.clone();
    let motion = json!({"op":"translate_placement_group","id":"channel","delta":[1,2]});
    assert!(apply(&mut board, motion.clone()).is_err());
    assert_eq!(board, before);
    apply(
        &mut board,
        json!({"op":"set_component_lock","id":"B","locked":false}),
    )
    .unwrap();
    apply(&mut board, motion).unwrap();
    assert_eq!(board.components["A"].at, [5000, 7000]);
    assert_eq!(board.components["B"].at, [9000, 7000]);
}

#[test]
fn four_group_quarter_turns_restore_positions_and_oriented_pads() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, value| {
        edit(
            board,
            serde_json::from_value(value).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    for (id, x) in [("A", 4), ("B", 8)] {
        apply(
            &mut board,
            json!({"op":"place","id":id,"part":"R-0805","library_revision":1,"at":[x,5],"rotation":90,"side":"bottom"}),
        );
    }
    apply(
        &mut board,
        json!({"op":"set_placement_group","id":"channel","members":["A","B"]}),
    );
    let before = board.clone();
    for _ in 0..4 {
        apply(
            &mut board,
            json!({"op":"rotate_placement_group","id":"channel","pivot":[6,5],"rotation":90}),
        );
    }
    for reference in ["A", "B"] {
        assert_eq!(
            board.components[reference].at,
            before.components[reference].at
        );
        assert_eq!(
            board.components[reference].rotation,
            before.components[reference].rotation
        );
        assert_eq!(
            board.components[reference].pads,
            before.components[reference].pads
        );
    }
}

#[test]
fn mirroring_a_group_flips_pin_geometry_and_outer_copper_ownership() {
    use etchline::model::{Board, Side, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, value| {
        edit(
            board,
            serde_json::from_value(value).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    for (id, x) in [("A", 4), ("B", 9)] {
        apply(
            &mut board,
            json!({"op":"place","id":id,"part":"R-0805","library_revision":1,"at":[x,5],"rotation":30,"side":"top"}),
        );
    }
    let original = board.pad("A.1").unwrap().a;
    apply(
        &mut board,
        json!({"op":"set_placement_group","id":"channel","members":["A","B"]}),
    );
    apply(
        &mut board,
        json!({"op":"flip_placement_group","id":"channel","pivot_x_mm":6}),
    );
    let pad = board.pad("A.1").unwrap();
    assert_eq!(pad.side, Side::Bottom);
    assert_eq!(pad.a, [12000 - original[0], original[1]]);
}

#[test]
fn aligning_courtyards_measures_the_rotated_edges_not_component_centers() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    for operation in [
        json!({"op":"footprint","id":"case","revision":1,"description":"Fixture","source":"test",
            "courtyard":{"min":[-2,-1],"max":[2,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}}),
        json!({"op":"place","id":"A","part":"case","library_revision":1,"at":[5,4],"rotation":0,"side":"top"}),
        json!({"op":"place","id":"B","part":"case","library_revision":1,"at":[10,9],"rotation":90,"side":"top"}),
        json!({"op":"align_courtyard_edge","members":["A","B"],"anchor":"A","edge":"left"}),
    ] {
        edit(
            &mut board,
            serde_json::from_value(operation).unwrap(),
            etchline::parts::get,
        )
        .unwrap();
    }
    assert_eq!(board.components["A"].at, [5000, 4000]);
    assert_eq!(board.components["B"].at, [4000, 9000]);
}

#[test]
fn clear_gap_distribution_retains_both_outer_anchors() {
    use etchline::model::{Board, edit};
    let mut board = Board::default();
    let apply = |board: &mut Board, value| {
        edit(
            board,
            serde_json::from_value(value).unwrap(),
            etchline::parts::get,
        )
        .unwrap()
    };
    apply(
        &mut board,
        json!({"op":"footprint","id":"case","revision":1,"description":"Fixture","source":"test",
        "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}}),
    );
    for (name, x) in [("A", 4), ("B", 7), ("C", 16)] {
        apply(
            &mut board,
            json!({"op":"place","id":name,"part":"case","library_revision":1,"at":[x,4],"rotation":0,"side":"top"}),
        );
    }
    apply(
        &mut board,
        json!({"op":"distribute_courtyards","members":["A","B","C"],"axis":"x"}),
    );
    assert_eq!(board.components["A"].at, [4000, 4000]);
    assert_eq!(board.components["B"].at, [10000, 4000]);
    assert_eq!(board.components["C"].at, [16000, 4000]);
}

#[test]
fn connector_constraints_check_overhang_and_the_local_facing_axis() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"port","revision":1,"description":"Fixture","source":"test",
            "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}},
        {"op":"place","id":"J","part":"port","library_revision":1,"at":[7,0.8],"rotation":0,"side":"top"},
        {"op":"set_connector_placement","component":"J","segment":0,"facing":"top","maximum_setback_mm":0.2,"maximum_overhang_mm":0.3}
    ]})).unwrap();
    let state = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let report: Value =
        serde_json::from_slice(&fs::read(state["report"].as_str().unwrap()).unwrap()).unwrap();
    assert!(
        !report["courtyards"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"]
                .as_str()
                .unwrap()
                .starts_with("placement_connector_"))
    );
    let move_to = |y, rotation| {
        engine.call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"move_component","id":"J","at":[7,y],"rotation":rotation,"side":"top"}
            ]}),
        )
    };
    assert!(move_to(0.3, 0).is_err());
    assert!(move_to(0.8, 180).is_err());
}

#[test]
fn package_insertion_vector_transforms_through_a_rotated_bottom_component_frame() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"footprint","id":"socket","revision":1,"description":"Right-angle socket","source":"synthetic fixture",
         "pads":{"1":{"at":[0,0],"diameter":0.6}},"assembly":"through_hole","insertion_vector":[1,0]},
        {"op":"place","id":"J1","part":"socket","library_revision":1,"at":[8,6],"rotation":90,"side":"bottom"}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"assembly"})).unwrap();
    assert_eq!(
        report["components"]["J1"]["insertion_vector_native"],
        json!([0, -1])
    );
}

#[test]
fn enclosure_envelope_resolves_local_bounds_through_named_datum_axes() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_assembly_datum","name":"fixture","at":[4,2],"x_axis_deg":90},
        {"op":"set_enclosure_envelope","id":"shell","datum":"fixture","min":[1,2,0],"max":[5,6,4]},
        {"op":"set_mounting_feature","id":"standoff-a","datum":"fixture","kind":"standoff","at":[3,4,2],"diameter_mm":2,"height_mm":5},
        {"op":"set_mounting_feature","id":"insert-a","datum":"fixture","kind":"threaded_insert","at":[1,2,0],"diameter_mm":1.5,"height_mm":3}
    ]})).unwrap();
    let report = engine.call("inspect", json!({"view":"assembly"})).unwrap();
    assert_eq!(
        report["enclosure_envelopes"],
        json!([
            {"id":"shell","datum":"fixture","enabled":true,"local_min_um":[1000,2000,0],"local_max_um":[5000,6000,4000],
             "board_min_um":[-2000,3000,0],"board_max_um":[2000,7000,4000]}
        ])
    );
    assert_eq!(
        report["mounting_features"],
        json!([
            {"id":"insert-a","datum":"fixture","kind":"threaded_insert","local_at_um":[1000,2000,0],"board_at_um":[2000,3000,0],"diameter_um":1500,"height_um":3000},
            {"id":"standoff-a","datum":"fixture","kind":"standoff","local_at_um":[3000,4000,2000],"board_at_um":[0,5000,2000],"diameter_um":2000,"height_um":5000}
        ])
    );
    assert!(engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_enclosure_envelope","id":"bad","datum":"fixture","min":[1,2,3],"max":[1,4,5]}
    ]})).is_err());
    for invalid in [
        json!({"op":"set_enclosure_envelope","id":"bad","datum":"fixture","min":[0,0,0],"max":[-1,1,1]}),
        json!({"op":"set_enclosure_envelope","id":"bad","datum":"fixture","min":[-201,0,0],"max":[0,1,1]}),
        json!({"op":"set_enclosure_envelope","id":"bad","datum":"fixture","min":[0,0,0],"max":[1,1,1],"mesh":"opaque"}),
    ] {
        assert!(
            engine
                .call("apply", json!({"revision":1,"edits":[invalid]}))
                .is_err()
        );
    }
    let unchanged = engine.call("inspect", json!({"view":"assembly"})).unwrap();
    assert_eq!(unchanged["revision"], 1);
    assert_eq!(
        unchanged["enclosure_envelopes"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn removable_enclosure_envelope_can_be_disabled_in_a_later_revision() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_assembly_datum","name":"case","at":[2,3]},
        {"op":"set_enclosure_envelope","id":"cover","datum":"case","min":[0,0,0],"max":[20,12,8]}
    ]})).unwrap();
    let mounted = engine
        .call("inspect", json!({"revision":1,"view":"assembly"}))
        .unwrap();
    engine.call("apply", json!({"revision":1,"edits":[
        {"op":"set_enclosure_envelope","id":"cover","datum":"case","min":[0,0,0],"max":[20,12,8],"enabled":false}
    ]})).unwrap();
    let removed = engine
        .call("inspect", json!({"revision":2,"view":"assembly"}))
        .unwrap();
    assert_eq!(mounted["enclosure_envelopes"][0]["enabled"], true);
    assert_eq!(removed["enclosure_envelopes"][0]["enabled"], false);
    assert_eq!(
        mounted["enclosure_envelopes"][0]["board_min_um"],
        removed["enclosure_envelopes"][0]["board_min_um"]
    );
}

#[test]
fn datum_and_enclosure_reports_survive_workspace_relocation() {
    let dir = Workspace::new();
    let original_path = dir.path("board.etch");
    let engine = Engine::new(&original_path, None);
    engine.call("apply", json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"set_assembly_datum","name":"fixture","at":[4,2],"x_axis_deg":90},
        {"op":"set_enclosure_envelope","id":"shell","datum":"fixture","min":[1,2,0],"max":[5,6,4]}
    ]})).unwrap();
    let assembly_before = engine
        .call("inspect", json!({"revision":1,"view":"assembly"}))
        .unwrap();
    let mechanical_before = report::read(
        engine
            .call("inspect", json!({"revision":1,"view":"mechanical"}))
            .unwrap(),
    );

    let relocated_path = dir.path("relocated.etch");
    std::fs::rename(&original_path, &relocated_path).unwrap();
    let relocated = Engine::new(&relocated_path, None);
    let assembly_after = relocated
        .call("inspect", json!({"revision":1,"view":"assembly"}))
        .unwrap();
    let mechanical_after = report::read(
        relocated
            .call("inspect", json!({"revision":1,"view":"mechanical"}))
            .unwrap(),
    );
    assert_eq!(
        assembly_before["assembly_datums"],
        assembly_after["assembly_datums"]
    );
    assert_eq!(
        assembly_before["enclosure_envelopes"],
        assembly_after["enclosure_envelopes"]
    );
    assert_eq!(
        assembly_after["enclosure_envelopes"][0]["board_min_um"],
        json!([-2000, 3000, 0])
    );
    assert_eq!(mechanical_before, mechanical_after);
}

#[test]
fn placement_maximum_distance_uses_the_selected_transformed_pads() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":180,"side":"top"},
        {"op":"set_placement_pad_distance","id":"near","pads":["A.2","B.2"],"maximum_mm":3.2}
    ]})).unwrap();
    let failed = engine.call(
        "apply",
        json!({"revision":1,"edits":[
            {"op":"move_component","id":"B","at":[10,5],"rotation":0,"side":"top"}
        ]}),
    );
    assert!(failed.is_err());
}

#[test]
fn placement_corridor_admits_only_named_endpoint_components() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"footprint","id":"box","revision":1,"description":"Fixture","source":"test",
            "courtyard":{"min":[-1,-1],"max":[1,1]},"pads":{"1":{"at":[0,0],"diameter":0.6}}},
        {"op":"place","id":"A","part":"box","library_revision":1,"at":[5,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"box","library_revision":1,"at":[11,8],"rotation":0,"side":"top"},
        {"op":"connect","net":"critical","pads":["A.1","B.1"]},
        {"op":"set_placement_corridor","id":"spine","net":"critical","min":[3,3],"max":[13,7],"allow":["A"]}
    ]})).unwrap();
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"move_component","id":"B","at":[11,5],"rotation":0,"side":"top"}
                ]})
            )
            .is_err()
    );
    assert!(
        engine
            .call(
                "apply",
                json!({"revision":1,"edits":[
                    {"op":"move_component","id":"A","at":[6,5],"rotation":0,"side":"top"}
                ]})
            )
            .is_ok()
    );
}

#[test]
fn decoupling_proximity_scores_only_the_explicit_supply_pad_pair() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[16,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"C-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"connect","net":"VCC","pads":["A.2","C.1"]},
        {"op":"set_decoupling_proximity","id":"rail","supply_pad":"A.2","capacitor_pad":"C.1","target_mm":2.1}
    ]})).unwrap();
    let result = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let report: Value =
        serde_json::from_reader(fs::File::open(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["decoupling"]["pairs"]["rail"]["actual_um"], 4100);
    assert_eq!(report["decoupling"]["penalty_um"], 2000);
}

#[test]
fn competing_placement_limits_report_the_smallest_violation_without_moving_the_board() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,16]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,5],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[10,5],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"R-0805","library_revision":1,"at":[14,5],"rotation":0,"side":"top"},
        {"op":"set_placement_pad_distance","id":"tight","pads":["A.1","B.1"],"maximum_mm":5.8},
        {"op":"set_placement_pad_distance","id":"wide","pads":["A.1","C.1"],"maximum_mm":9}
    ]})).unwrap();
    let before = fs::read(&project).unwrap();
    let result = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let report: Value =
        serde_json::from_reader(fs::File::open(result["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        report["constraint_conflicts"]["smallest_conflict"]["constraint"],
        "distance/tight"
    );
    assert_eq!(
        report["constraint_conflicts"]["smallest_conflict"]["excess_um"],
        200
    );
    assert_eq!(fs::read(&project).unwrap(), before);
}

#[test]
fn repeated_template_placement_seeds_a_peer_by_local_symbol_identity() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[24,16]},
        {"op":"define_sheet_template","id":"channel","name":"Channel"},
        {"op":"set_sheet_template_symbols","id":"channel","symbols":[{"local_ref":"R1","part":"R-0805","library_revision":1}]},
        {"op":"instantiate_sheet_template","path":"root/a","template":"channel"},
        {"op":"instantiate_sheet_template","path":"root/b","template":"channel"},
        {"op":"project_sheet_templates"}
    ]})).unwrap();
    let pair = etchline::project::with_project(&project, false, |saved| {
        let board = saved.board(1)?;
        Ok(["root/a", "root/b"].map(|path| {
            board
                .schematic
                .template_reference(path, "R1")
                .unwrap()
                .to_owned()
        }))
    })
    .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":1,"edits":[
                {"op":"place_component","id":pair[0],"at":[5,6],"rotation":90,"side":"bottom"},
                {"op":"seed_template_placement","source":"root/a","target":"root/b","delta":[9,0]}
            ]}),
        )
        .unwrap();
    etchline::project::with_project(&project, false, |saved| {
        let board = saved.board(2)?;
        let peer = &board.components[&pair[1]];
        assert_eq!(peer.at, [14000, 6000]);
        assert_eq!(peer.rotation, 90);
        assert_eq!(peer.side, etchline::model::Side::Bottom);
        Ok(())
    })
    .unwrap();
}

#[test]
fn placement_trials_translate_a_rigid_group_as_one_search_unit() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[8,6],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"R-0805","library_revision":1,"at":[15,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"bus","pads":["A.1","B.1","C.1"]},
        {"op":"set_placement_group","id":"ports","members":["A","B"]}
    ]})).unwrap();
    let report = engine
        .call(
            "inspect",
            json!({"view":"placement_trials","placement_trials":{
        "group":"ports","step_mm":1,"radius_steps":2}}),
        )
        .unwrap();
    assert_eq!(report["candidate_limit"], 25);
    assert_eq!(report["trials"][0]["delta_um"], json!([2000, 0]));
}

#[test]
fn placement_trial_apply_checks_both_request_revision_and_trial_identity() {
    let dir = Workspace::new();
    let project = dir.path("board.etch");
    let engine = Engine::new(&project, None);
    engine.call("apply",json!({"revision":0,"edits":[
        {"op":"outline","min":[0,0],"max":[20,12]},
        {"op":"place","id":"A","part":"R-0805","library_revision":1,"at":[4,6],"rotation":0,"side":"top"},
        {"op":"place","id":"B","part":"R-0805","library_revision":1,"at":[8,6],"rotation":0,"side":"top"},
        {"op":"place","id":"C","part":"R-0805","library_revision":1,"at":[15,6],"rotation":0,"side":"top"},
        {"op":"connect","net":"bus","pads":["A.1","B.1","C.1"]},
        {"op":"set_placement_group","id":"ports","members":["A","B"]}
    ]})).unwrap();
    let options = json!({"group":"ports","step_mm":1,"radius_steps":2});
    let report = engine
        .call(
            "inspect",
            json!({"view":"placement_trials","placement_trials":options}),
        )
        .unwrap();
    let chosen = &report["trials"][0];
    let mut edit = json!({"op":"apply_placement_trial","source_revision":1,"options":options,
        "plan_id":chosen["plan_id"],"delta_um":chosen["delta_um"]});
    let mut changed = edit.clone();
    changed["options"]["step_mm"] = json!(2);
    assert!(
        engine
            .call("apply", json!({"revision":1,"edits":[changed]}))
            .is_err()
    );
    engine
        .call("apply", json!({"revision":1,"edits":[edit.clone()]}))
        .unwrap();
    edit["source_revision"] = json!(2);
    assert!(
        engine
            .call("apply", json!({"revision":2,"edits":[edit]}))
            .is_err()
    );
}

#[test]
fn portable_hub_compares_fixed_and_cost_ranked_placement() {
    let dir = Workspace::new();
    let engine = Engine::new(dir.path("board.etch"), None);
    let mut edits: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/hub-render.json")).unwrap();
    edits.extend([
        json!({"op":"connect","net":"supply","pads":["R1.1","R2.1","J1.1"]}),
        json!({"op":"set_placement_group","id":"channel","members":["R1","R2"]}),
    ]);
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let fixed = engine.call("inspect", json!({"view":"placement"})).unwrap();
    let fixed_report: Value =
        serde_json::from_reader(fs::File::open(fixed["report"].as_str().unwrap()).unwrap())
            .unwrap();
    let rats = engine
        .call("inspect", json!({"view":"ratsnest","net":"supply"}))
        .unwrap();
    let trial = engine
        .call(
            "inspect",
            json!({"view":"placement_trials","placement_trials":{
        "group":"channel","step_mm":1,"radius_steps":2}}),
        )
        .unwrap();
    let best = &trial["trials"][0];
    assert!(
        best["wirelength_um"].as_u64().unwrap()
            <= fixed_report["placement_cost"]["total_um"].as_u64().unwrap()
    );
    assert_eq!(trial["candidate_limit"], 25);
    assert_eq!(rats["connections"], 2);
    let overlaps = fixed_report["courtyards"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|issue| issue["code"] == "courtyard_overlap")
        .count();
    println!(
        "{}",
        json!({"baseline_overlaps":overlaps,"baseline_unrouted_links":rats["connections"],
        "baseline_wirelength_um":fixed_report["placement_cost"]["total_um"],"ranked_wirelength_um":best["wirelength_um"],
        "search_candidate_limit":trial["candidate_limit"]})
    );
}
