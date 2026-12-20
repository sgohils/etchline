#[path = "support/mcp.rs"]
mod mcp;

use etchline::{
    geometry,
    model::{Board, Rect},
    project::{Project, with_project},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

const BIN: &str = env!("CARGO_BIN_EXE_etchline");
const START: u64 = 32;
const LOCK: &str = "track/manual-3v3";

fn env_path(key: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(key).unwrap_or_else(|| panic!("set {key}")))
}

fn output_path<'a>(reply: &'a Value, key: &str) -> &'a Path {
    Path::new(reply[key].as_str().unwrap())
}

fn detail(reply: &Value) -> Value {
    serde_json::from_reader(File::open(output_path(reply, "report")).unwrap()).unwrap()
}

fn cli(bin: &Path, project: &Path, command: &str, args: &[&str]) -> Value {
    let output = Command::new(bin)
        .arg(command)
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn read(project: &Path) -> Project {
    serde_json::from_reader(File::open(project).unwrap()).unwrap()
}

fn physical(board: &Board) -> BTreeSet<String> {
    geometry::check(board)
        .into_iter()
        .filter(|finding| finding.code != "unconnected")
        .map(|finding| serde_json::to_string(&finding).unwrap())
        .collect()
}

fn measure(project: &Path, initial_links: u64, base_issues: &BTreeSet<String>) -> Value {
    let saved = read(project);
    let revision = saved.head();
    let board = saved.board(revision).unwrap();
    let nest = cli(
        Path::new(BIN),
        project,
        "inspect",
        &[&revision.to_string(), "--ratsnest"],
    );
    let physical = physical(board);
    let links = nest["connections"].as_u64().unwrap();
    json!({
        "revision":revision,"connected_groups":initial_links-links,"remaining_connections":links,
        "unresolved_nets":nest["affected_nets"],"via_count":board.vias.len(),
        "physical_drc":physical.len(),"total_drc":geometry::check(board).len(),
        "new_physical_drc":physical.difference(base_issues).collect::<Vec<_>>()
    })
}

fn mcp(bin: &Path, project: &Path, directory: &Path) -> mcp::Session {
    mcp::Session::spawn(
        bin,
        project,
        &directory.join("artifacts"),
        Some(File::create(directory.join("mcp.jsonl")).unwrap()),
    )
}

fn copy(root: &Path, name: &str, bytes: &[u8]) -> (PathBuf, PathBuf) {
    let directory = root.join(name);
    fs::create_dir(&directory).unwrap();
    let project = directory.join("sensor-logger.etch");
    fs::write(&project, bytes).unwrap();
    (directory, project)
}

fn courtyard_data(board: &mut Board) -> etchline::model::Result<()> {
    // KiCad nominal 2012-metric courtyard coordinates. Verify each native land
    // retains at least 0.15 mm to all four sides of the reference boundary.
    for (id, revisions) in &mut board.custom {
        let limits = if id.starts_with("R0805-") {
            [1680, 950]
        } else if id.starts_with("C0805-") {
            [1700, 980]
        } else {
            continue;
        };
        for footprint in revisions.values_mut() {
            assert_eq!(footprint.pads.len(), 2, "{id}");
            for pad in footprint.pads.values() {
                assert!(
                    pad.shape.is_none() && pad.drill.is_none() && pad.slot.is_none(),
                    "{id}"
                );
                assert!(
                    (0..2).all(|axis| pad.a[axis].abs().max(pad.b[axis].abs())
                        + pad.diameter / 2
                        + 150
                        <= limits[axis]),
                    "{id}"
                );
            }
            footprint.geometry.courtyard = Some(Rect {
                min: limits.map(|v| -v),
                max: limits,
            });
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the editable sensor revision and the broader-geometry release binary"]
fn sensor_logger_dense_board() {
    let source = env_path("ETCHLINE_SENSOR_PROJECT");
    let baseline = env_path("ETCHLINE_SENSOR_BASELINE");
    let root = env_path("ETCHLINE_SENSOR_DEMO");
    fs::create_dir(&root).unwrap();
    let source_bytes = fs::read(&source).unwrap();
    let hash = format!("{:x}", Sha256::digest(&source_bytes));
    let input: Project = serde_json::from_slice(&source_bytes).unwrap();
    assert_eq!(input.head(), START);
    let base_issues = physical(input.board(START).unwrap());
    let source_nest = cli(
        Path::new(BIN),
        &copy(&root, "starting-revision", &source_bytes).1,
        "inspect",
        &["32", "--ratsnest"],
    );
    let initial_links = source_nest["connections"].as_u64().unwrap();

    let mut same_placement = serde_json::Map::new();
    for (name, bin, flags) in [
        ("baseline", baseline.as_path(), &[][..]),
        (
            "new-same-budget",
            Path::new(BIN),
            &["--search-nodes", "12000", "--no-retry"][..],
        ),
        (
            "new-with-retry",
            Path::new(BIN),
            &["--search-nodes", "12000"][..],
        ),
    ] {
        let (_, project) = copy(&root, name, &source_bytes);
        let started = Instant::now();
        let args: Vec<_> = ["32"].into_iter().chain(flags.iter().copied()).collect();
        let routed = cli(bin, &project, "route", &args);
        let elapsed = started.elapsed().as_millis();
        let mut row = measure(&project, initial_links, &base_issues);
        row["runtime_ms"] = json!(elapsed);
        row["route"] = routed;
        println!("{name}: {row}");
        same_placement.insert(name.into(), row);
    }
    assert!(
        same_placement["new-same-budget"]["remaining_connections"]
            .as_u64()
            .unwrap()
            < same_placement["baseline"]["remaining_connections"]
                .as_u64()
                .unwrap()
    );
    let baseline_result = &same_placement["new-with-retry"];
    assert_eq!(baseline_result["new_physical_drc"], json!([]));

    let (directory, repeat) = copy(&root, "mcp-repeat", &source_bytes);
    let mut session = mcp(Path::new(BIN), &repeat, &directory);
    let routed = session
        .tool(
            "apply",
            json!({"revision":START,"route":"route --search-nodes 12000"}),
        )
        .0;
    let cli_project = root.join("new-with-retry/sensor-logger.etch");
    assert_eq!(fs::read(&repeat).unwrap(), fs::read(cli_project).unwrap());
    for key in ["unresolved", "unresolved_count", "search_budget", "retry"] {
        assert_eq!(routed[key], baseline_result["route"][key]);
    }
    if routed["report"].is_string() {
        assert_eq!(detail(&routed), detail(&baseline_result["route"]));
    }
    session.close();

    let (directory, final_project) = copy(&root, "placement", &source_bytes);
    with_project(&final_project, true, |project| {
        project.apply(START, courtyard_data)
    })
    .unwrap();
    let mut session = mcp(Path::new(BIN), &final_project, &directory);
    let coverage = session
        .tool("inspect", json!({"revision":33,"view":"placement"}))
        .0;
    let locked = session.tool("apply", json!({"revision":33,"edits":[
        {"op":"track","id":"manual-3v3","net":"3V3","from":[9.08,20.275],"to":[11.62,20.275],"side":"top","width":0.28},
        {"op":"lock_copper","objects":[LOCK]}
    ]})).0;
    assert_eq!(locked["revision"], 34);
    let reference = read(&final_project);
    let mut spacing = Vec::new();
    let mut spacing_previews = Vec::new();
    for (index, x) in [75.04, 77.58, 80.12, 82.66].into_iter().enumerate() {
        let mut movement = json!({"id":format!("R{}",20+index),"at":[x,67.5],
            "rotation":270,"side":"top"});
        let preview = session
            .tool(
                "inspect",
                json!({"revision":34,"view":"placement",
            "movement":movement}),
            )
            .0;
        assert_eq!(preview["lock_conflicts"], 0);
        assert_eq!(preview["copper_edge_issues"], 0);
        assert_eq!(preview["issue_count"], 3);
        spacing_previews.push(preview);
        movement["op"] = json!("move_component");
        spacing.push(movement);
    }
    let moved = session
        .tool("apply", json!({"revision":34,"edits":spacing}))
        .0;
    assert_eq!(moved["revision"], 35);
    let mut candidates = Vec::new();
    for movement in [
        json!({"id":"U2","at":[47.5,54.5],"rotation":0,"side":"top"}),
        json!({"id":"TP1","at":[36.5,66],"rotation":0,"side":"top"}),
        json!({"id":"U3","at":[77,58],"rotation":90,"side":"top"}),
    ] {
        let preview = session
            .tool(
                "inspect",
                json!({"revision":35,"view":"placement",
            "trial_route":true,"search_nodes":12000,"movement":movement}),
            )
            .0;
        let stats = detail(&preview);
        println!("candidate {movement}: {}", preview["trial"]);
        let after = stats["trial"]["after"]["remaining"]["connections"]
            .as_u64()
            .unwrap();
        let before = stats["trial"]["before"]["remaining"]["connections"]
            .as_u64()
            .unwrap();
        let eligible = preview["lock_conflicts"] == 0
            && preview["copper_edge_issues"] == 0
            && preview["issue_count"] == 0
            && stats["trial"]["after"]["physical_drc_count"]
                .as_u64()
                .unwrap_or_default()
                == 0
            && after <= before;
        candidates.push((eligible, after, movement, preview));
    }
    candidates.sort_by_key(|(eligible, links, _, _)| (!eligible, *links));
    let movement = candidates
        .iter()
        .find(|(eligible, ..)| *eligible)
        .map(|entry| &entry.2);
    let placed = if let Some(movement) = movement {
        let mut edit = movement.clone();
        edit["op"] = json!("move_component");
        session
            .tool("apply", json!({"revision":35,"edits":[edit]}))
            .0["revision"]
            .as_u64()
            .unwrap()
    } else {
        35
    };
    let comparison_request = json!({"view":"compare","against":34,"revision":placed,"trial_route":true,"search_nodes":12000});
    let comparison = session.tool("inspect", comparison_request.clone()).0;
    let request_file = directory.join("compare.json");
    fs::write(
        &request_file,
        serde_json::to_vec_pretty(&comparison_request).unwrap(),
    )
    .unwrap();
    assert_eq!(
        comparison,
        cli(
            Path::new(BIN),
            &final_project,
            "inspect",
            &[
                "--request",
                request_file.to_str().unwrap(),
                directory.join("artifacts").to_str().unwrap()
            ]
        )
    );
    let positioned = fs::read(&final_project).unwrap();
    let started = Instant::now();
    let final_route = session
        .tool(
            "apply",
            json!({"revision":placed,"route":"reroute --all --search-nodes 12000"}),
        )
        .0;
    let elapsed = started.elapsed().as_millis();
    let mut final_metrics = measure(&final_project, initial_links, &base_issues);
    final_metrics["runtime_ms"] = json!(elapsed);
    let mut variants =
        vec![json!({"strategy":"default","metrics":final_metrics,"route":final_route})];
    let mut best = (final_project.clone(), final_metrics, final_route);
    session.close();
    for (name, priority) in [
        ("run-first", "route RUN --no-retry"),
        ("control-first", "reroute RUN SDA_UP --no-retry"),
        (
            "test-header-first",
            "reroute RUN SPI_MISO SPI_SCK --no-retry",
        ),
    ] {
        if best.1["remaining_connections"] == 0 {
            break;
        }
        let (trial_dir, trial_project) = copy(&root, name, &positioned);
        let mut trial_session = mcp(Path::new(BIN), &trial_project, &trial_dir);
        let start = Instant::now();
        let first = trial_session
            .tool("apply", json!({"revision":placed,"route":priority}))
            .0;
        let routed = trial_session
            .tool(
                "apply",
                json!({"revision":first["revision"],
            "route":"reroute --all --search-nodes 12000"}),
            )
            .0;
        let elapsed = start.elapsed().as_millis();
        trial_session.close();
        let mut metrics = measure(&trial_project, initial_links, &base_issues);
        metrics["runtime_ms"] = json!(elapsed);
        println!("{name}: {metrics}");
        variants.push(json!({"strategy":name,"priority":first,"metrics":metrics,"route":routed}));
        if candidate_score(&metrics) < candidate_score(&best.1) {
            best = (trial_project, metrics, routed);
        }
    }
    let (final_project, final_metrics, final_route) = best;
    let final_saved = read(&final_project);
    let final_revision = final_saved.head();
    let board = final_saved.board(final_revision).unwrap();
    assert!(board.locked_copper.contains(LOCK));
    assert_eq!(
        board.tracks["manual-3v3"],
        reference.board(34).unwrap().tracks["manual-3v3"]
    );
    assert_eq!(final_metrics["new_physical_drc"], json!([]));
    let export_dir = root.join("final");
    fs::create_dir(&export_dir).unwrap();
    let mut session = mcp(Path::new(BIN), &final_project, &export_dir);
    let copper = session.tool("export", json!({"revision":final_revision})).0;
    let ratsnest = session
        .tool(
            "export",
            json!({"revision":final_revision,"format":"svg","ratsnest":true}),
        )
        .0;
    let fab = session
        .tool("export", json!({"revision":final_revision,"format":"fab"}))
        .0;
    for (reply, key) in [
        (&copper, "png"),
        (&copper, "native"),
        (&ratsnest, "svg"),
        (&fab, "zip"),
    ] {
        assert!(output_path(reply, key).is_file());
    }
    let cli_fab = cli(
        Path::new(BIN),
        &final_project,
        "export",
        &[
            &final_revision.to_string(),
            export_dir.join("cli-fab").to_str().unwrap(),
            "--fab",
        ],
    );
    assert_eq!(
        fs::read(output_path(&fab, "zip")).unwrap(),
        fs::read(output_path(&cli_fab, "zip")).unwrap()
    );
    session.close();
    let source_hash_after = format!("{:x}", Sha256::digest(fs::read(&source).unwrap()));
    assert_eq!(hash, source_hash_after);
    let summary = json!({"source":source,"revision":START,"source_sha256_before":hash,
        "source_sha256_after":source_hash_after,"initial_connections":initial_links,
        "identical_placement":same_placement,"courtyard_coverage":coverage,"move_candidates":candidates,
        "courtyard_spacing_moves":spacing,"courtyard_spacing_previews":spacing_previews,
        "selected_move":movement,"comparison":comparison,"final_metrics":final_metrics,"final_route":final_route,
        "route_strategies":variants,"final_project":final_project,
        "exports":{"copper":copper,"ratsnest":ratsnest,"fab":fab},"deterministic_cli_mcp":true});
    fs::write(
        root.join("summary.json"),
        serde_json::to_vec_pretty(&summary).unwrap(),
    )
    .unwrap();
    println!("final metrics: {final_metrics}");
}

fn candidate_score(metrics: &Value) -> (usize, u64, usize, u64) {
    (
        metrics["new_physical_drc"].as_array().unwrap().len(),
        metrics["remaining_connections"].as_u64().unwrap(),
        metrics["unresolved_nets"].as_array().unwrap().len(),
        metrics["via_count"].as_u64().unwrap(),
    )
}

#[test]
fn portable_congested_replay_preserves_locked_copper_and_open_links() {
    use etchline::model::{Edit, edit};
    use etchline::{parts, router};

    let edits: Vec<Edit> =
        serde_json::from_str(include_str!("../fixtures/congested-routing.json")).unwrap();
    let mut start = Board::default();
    for change in edits {
        edit(&mut start, change, parts::get).unwrap();
    }
    let physical_before = physical(&start);
    assert!(physical_before.is_empty(), "{physical_before:?}");

    let mut replays = Vec::new();
    for _ in 0..2 {
        let mut board = start.clone();
        let unresolved = router::route(&mut board, "route --no-retry").unwrap();
        assert_eq!(unresolved.len(), 1, "{unresolved:?}");
        assert_eq!(unresolved[0].net, "CROSS");
        assert_eq!(unresolved[0].connections[0].groups, [["C1.1"], ["C2.1"]]);
        assert_eq!(board.tracks["manual-left"], start.tracks["manual-left"]);
        assert_eq!(board.locked_copper, start.locked_copper);
        assert_eq!(physical(&board), physical_before);
        assert!(board.tracks.values().any(|track| track.net == "RIGHT"));
        assert!(
            board
                .tracks
                .iter()
                .any(|(id, track)| id != "manual-left" && track.net == "LEFT")
        );
        replays.push(board);
    }
    assert_eq!(replays[0], replays[1]);
}

#[test]
fn route_expansion_totals_reconcile_across_nets_and_budget_phases() {
    let directory =
        std::env::temp_dir().join(format!("etchline-route-stats-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let engine =
        etchline::engine::Engine::new(directory.join("board.etch"), Some(directory.join("out")));
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/congested-routing.json")).unwrap();
    let result = engine
        .call(
            "apply",
            json!({
                "revision":0,"edits":edits,"route":"route --search-nodes 80 --search-stats"
            }),
        )
        .unwrap();
    let stats = if result["search_stats"]["by_net"].is_object() {
        result["search_stats"].clone()
    } else {
        detail(&result)["search_stats"].clone()
    };
    let by_net = stats["by_net"].as_object().unwrap();
    assert!(by_net.keys().any(|net| net == "LEFT"));
    assert!(by_net.keys().any(|net| net == "RIGHT"));
    let mut expanded = 0;
    let mut retry = 0;
    for net in by_net.values() {
        let initial_count = net["initial"].as_u64().unwrap();
        let retry_count = net["retry"].as_u64().unwrap();
        assert_eq!(net["expanded_states"], initial_count + retry_count);
        expanded += initial_count + retry_count;
        retry += retry_count;
    }
    assert!(expanded > 0, "{result}");
    assert_eq!(stats["expanded_states"], expanded);
    assert_eq!(result["search_budget"]["nodes_per_search"], 80);
    assert_eq!(result["retry"]["nodes_visited"], retry);
    let frontier = &by_net["CROSS"]["frontier"];
    assert_eq!(frontier["stop_reason"], "search_limit", "{frontier}");
    let at = frontier["at_um"].as_array().unwrap();
    assert!(at[0].as_i64().unwrap() > 13000, "{frontier}");
    assert_eq!(frontier["nearest_target_um"], json!([4000, 9000]));
    assert!(frontier["distance_um"].as_i64().unwrap() > 0, "{frontier}");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn bounded_route_trace_keeps_a_valid_json_prefix_and_counts_omissions() {
    let directory = std::env::temp_dir().join(format!("etchline-trace-cap-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let engine =
        etchline::engine::Engine::new(directory.join("board.etch"), Some(directory.join("out")));
    let edits: Value =
        serde_json::from_str(include_str!("../fixtures/congested-routing.json")).unwrap();
    let reply = engine
        .call(
            "apply",
            json!({"revision":0,"edits":edits,
                 "route":"route CROSS --search-nodes 80 --no-retry --trace-bytes 256"
            }),
        )
        .unwrap();
    let trace = &reply["trace"];
    let bytes = fs::read(trace["path"].as_str().unwrap()).unwrap();
    assert_eq!(trace["bytes"], bytes.len());
    assert!(bytes.len() <= 256);
    let events: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(trace["retained_events"], events.len());
    assert!(!events.is_empty());
    assert_eq!(events[0]["net"], "CROSS");
    let svg = fs::read_to_string(trace["density_svg"].as_str().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let visible = doc
        .descendants()
        .filter_map(|node| node.attribute("data-visits"))
        .map(|visits| visits.parse::<usize>().unwrap())
        .sum::<usize>();
    assert_eq!(visible, events.len());
    let omitted = trace["omitted_events"].as_u64().unwrap();
    assert!(omitted > 0);
    assert_eq!(
        reply["search_stats"]["expanded_states"],
        events.len() as u64 + omitted
    );
    fs::remove_dir_all(directory).unwrap();
}
