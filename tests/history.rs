use etchline::engine::Engine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn workspace() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "etchline-history-{}-{nonce}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&directory).unwrap();
    directory
}

fn dense_series(project: &Path) -> Engine {
    let engine = Engine::new(project, None);
    let edits: Value = serde_json::from_str(include_str!("../fixtures/dense-render.json")).unwrap();
    let outcome = engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let mut head = outcome["revision"].as_u64().unwrap();
    let thickness = |head, mm| {
        engine
            .call(
                "apply",
                json!({"revision":head,"edits":[
                    {"op":"set_board_thickness","thickness_mm":mm}
                ]}),
            )
            .unwrap()["revision"]
            .as_u64()
            .unwrap()
    };
    head = thickness(head, 1.6);
    engine
        .call(
            "tx",
            json!({"action":"checkpoint","revision":head,"name":"baseline"}),
        )
        .unwrap();
    for _ in 0..4 {
        head = thickness(head, 1.6);
    }
    head = thickness(head, 1.8);
    head = engine
        .call("tx", json!({"action":"undo","revision":head}))
        .unwrap()["revision"]
        .as_u64()
        .unwrap();
    head = thickness(head, 2.0);
    head = engine
        .call(
            "tx",
            json!({"action":"restore","revision":head,"name":"baseline"}),
        )
        .unwrap()["revision"]
        .as_u64()
        .unwrap();
    for _ in 0..4 {
        head = thickness(head, 1.6);
    }
    assert_eq!(head, 14);
    engine
}

#[test]
fn dense_revision_series_records_deterministic_storage_and_replay_work() {
    let directory = workspace();
    let project = directory.join("dense.etch");
    let engine = dense_series(&project);
    let baseline: Value =
        serde_json::from_str(include_str!("../fixtures/dense-history-baseline.json")).unwrap();
    let history = engine.call("tx", json!({"action":"history"})).unwrap();
    let rows = history["revisions"].as_array().unwrap();
    let branch_points = rows
        .iter()
        .filter(|row| row["children"].as_array().unwrap().len() > 1)
        .count();
    let mut revision = history["revision"].as_u64();
    let mut lineage = 0;
    while let Some(head) = revision {
        lineage += 1;
        revision = rows[head as usize]["parent"].as_u64();
    }
    assert_eq!(
        baseline["history"],
        json!({
            "head":history["revision"],"branch_points":branch_points,
            "head_lineage_length":lineage,"native_bytes":std::fs::metadata(&project).unwrap().len()
        })
    );
    let measured = engine.call("tx", json!({"action":"storage"})).unwrap();
    assert_eq!(measured, baseline["storage"]);
    let reopened = Engine::new(&project, None)
        .call("tx", json!({"action":"storage"}))
        .unwrap();
    assert_eq!(reopened, measured);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn lightweight_revision_metadata_matches_full_history_across_branches() {
    let directory = workspace();
    let project = directory.join("history.etch");
    let engine = dense_series(&project);
    let full = engine.call("tx", json!({"action":"history"})).unwrap();
    let format = engine.call("tx", json!({"action":"format"})).unwrap();
    let payload = std::fs::read(&project).unwrap();
    std::fs::remove_file(directory.join("history.etch.lock")).unwrap();
    let metadata = engine.call("tx", json!({"action":"metadata"})).unwrap();
    assert_eq!(metadata["format"], format["format"]);
    assert_eq!(metadata["revision"], full["revision"]);
    assert_eq!(metadata["checkpoints"], full["checkpoints"]);
    let expected: Vec<_> = full["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| json!({"revision":entry["revision"],"parent":entry["parent"]}))
        .collect();
    assert_eq!(metadata["revisions"], json!(expected));
    assert!(!directory.join("history.etch.lock").exists());
    assert_eq!(std::fs::read(&project).unwrap(), payload);

    let metadata_only = directory.join("metadata.etch");
    let mut raw: Value = serde_json::from_slice(&payload).unwrap();
    raw["revisions"][3]["board"] = json!("this payload is not a board");
    std::fs::write(&metadata_only, raw.to_string()).unwrap();
    let reader = Engine::new(&metadata_only, None);
    assert_eq!(
        reader.call("tx", json!({"action":"metadata"})).unwrap(),
        metadata
    );
    assert!(reader.call("tx", json!({"action":"history"})).is_err());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn direct_descendant_index_stays_current_after_undo_checkpoints_and_reopening() {
    use etchline::project::with_project;

    let directory = workspace();
    let project = directory.join("branches.etch");
    with_project(&project, true, |history| {
        history.apply(0, |board| {
            board.thickness_um = Some(1600);
            Ok(())
        })?;
        history.checkpoint(1, "base".into())?;
        assert_eq!(history.direct_descendants(0)?, &[1]);
        assert!(history.direct_descendants(1)?.is_empty());
        history.apply(1, |board| {
            board.thickness_um = Some(1800);
            Ok(())
        })?;
        history.undo(2)?;
        assert_eq!(history.direct_descendants(0)?, &[1, 3]);
        assert_eq!(history.direct_descendants(1)?, &[2]);
        history.apply(3, |board| {
            board.thickness_um = Some(2000);
            Ok(())
        })?;
        history.checkpoint(4, "fork".into())?;
        history.restore(4, "base")?;
        assert_eq!(history.direct_descendants(3)?, &[4]);
        assert_eq!(history.direct_descendants(4)?, &[5]);
        assert!(history.selected(4)?.direct_descendants(4)?.is_empty());
        assert_eq!(history.checkpoints()["fork"], 4);
        assert!(history.direct_descendants(999).is_err());
        Ok(())
    })
    .unwrap();
    let engine = Engine::new(&project, None);
    for (revision, children) in [
        (0, json!([1, 3])),
        (1, json!([2])),
        (3, json!([4])),
        (4, json!([5])),
    ] {
        let response = engine
            .call("tx", json!({"action":"descendants","revision":revision}))
            .unwrap();
        assert_eq!(response, json!({"revision":revision,"children":children}));
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn cached_metadata_rebuilds_for_an_old_index_version_corruption_and_new_revision() {
    let directory = workspace();
    let project = directory.join("topology.etch");
    let engine = dense_series(&project);
    let plain = engine.call("tx", json!({"action":"metadata"})).unwrap();
    let index_path = directory.join("topology.etch.etchline-topology-index.json");
    let cached = || {
        engine
            .call("tx", json!({"action":"metadata","cache":true}))
            .unwrap()
    };
    let check = |mut report: Value, status| {
        let cache = report.as_object_mut().unwrap().remove("cache").unwrap();
        assert_eq!(cache["status"], status);
        assert_eq!(report, plain);
    };
    check(cached(), "rebuilt");
    check(cached(), "hit");
    let mut index: Value = serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    index["version"] = json!(0);
    std::fs::write(&index_path, index.to_string()).unwrap();
    check(cached(), "rebuilt");
    let mut index: Value = serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    index["report"]["revisions"][8]["parent"] = json!(6);
    std::fs::write(&index_path, index.to_string()).unwrap();
    check(cached(), "rebuilt");
    assert_eq!(cached()["cache"]["status"], "hit");

    engine
        .call(
            "apply",
            json!({"revision":14,"edits":[{"op":"set_board_thickness","thickness_mm":2.1}]}),
        )
        .unwrap();
    let updated = cached();
    assert_eq!(updated["cache"]["status"], "rebuilt");
    assert_eq!(updated["revision"], 15);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn snapshot_identity_matches_equal_boards_across_distinct_parent_histories() {
    let directory = workspace();
    let project = directory.join("snapshots.etch");
    let engine = dense_series(&project);
    let identity = |revision| {
        engine
            .call(
                "tx",
                json!({"action":"snapshot_identity","revision":revision}),
            )
            .unwrap()
    };
    let early = identity(2);
    let undone = identity(8);
    assert_ne!(early["revision"], undone["revision"]);
    assert_ne!(early["parent"], undone["parent"]);
    assert_eq!(early["snapshot_id"], undone["snapshot_id"]);
    assert_ne!(early["snapshot_id"], identity(7)["snapshot_id"]);
    assert_eq!(early["snapshot_id"].as_str().unwrap().len(), 64);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn opt_in_deduplicated_format_saves_equal_boards_once_and_reopens_the_same_history() {
    let directory = workspace();
    let original = directory.join("original.etch");
    let detached = directory.join("deduplicated.etch");
    let engine = dense_series(&original);
    let source = std::fs::read(&original).unwrap();
    let outcome = engine
        .call("tx", json!({"action":"deduplicate","path":detached}))
        .unwrap();
    assert_eq!(outcome["revision"], 14);
    let copied = std::fs::read(&detached).unwrap();
    assert!(copied.len() < source.len());
    let saved: Value = serde_json::from_slice(&copied).unwrap();
    assert_eq!(saved["format"], 40);
    assert_eq!(saved["revisions"].as_array().unwrap().len(), 15);
    assert_eq!(saved["snapshots"].as_object().unwrap().len(), 4);
    assert_eq!(
        saved["revisions"][2]["snapshot_id"],
        saved["revisions"][8]["snapshot_id"]
    );
    assert_ne!(
        saved["revisions"][2]["parent"],
        saved["revisions"][8]["parent"]
    );
    let legacy: etchline::project::Project = serde_json::from_slice(&source).unwrap();
    let reopened: etchline::project::Project = serde_json::from_slice(&copied).unwrap();
    for revision in 0..=legacy.head() {
        assert_eq!(
            legacy.board(revision).unwrap(),
            reopened.board(revision).unwrap()
        );
    }

    let copy = Engine::new(&detached, None);
    assert_eq!(
        copy.call("tx", json!({"action":"history"})).unwrap(),
        engine.call("tx", json!({"action":"history"})).unwrap()
    );
    assert_eq!(
        copy.call("tx", json!({"action":"format"})).unwrap()["snapshot_storage"],
        "deduplicated"
    );
    assert_eq!(
        copy.call("tx", json!({"action":"metadata"})).unwrap()["revisions"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
    assert_eq!(
        copy.call("tx", json!({"action":"audit"})).unwrap()["issues"],
        json!([])
    );
    copy.call(
        "apply",
        json!({"revision":14,"edits":[{"op":"set_board_thickness","thickness_mm":2.1}]}),
    )
    .unwrap();
    let updated: Value = serde_json::from_slice(&std::fs::read(&detached).unwrap()).unwrap();
    assert_eq!(updated["format"], 40);
    assert_eq!(updated["snapshots"].as_object().unwrap().len(), 5);
    assert_eq!(std::fs::read(&original).unwrap(), source);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn selected_audit_checks_only_the_requested_board_in_both_storage_formats() {
    let directory = workspace();
    let original = directory.join("series.etch");
    let unique = directory.join("unique.etch");
    let engine = dense_series(&original);
    engine
        .call("tx", json!({"action":"deduplicate","path":unique}))
        .unwrap();
    for (path, deduplicated) in [(&original, false), (&unique, true)] {
        let mut document: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        if deduplicated {
            let id = document["revisions"][7]["snapshot_id"]
                .as_str()
                .unwrap()
                .to_owned();
            document["snapshots"][id] = json!(false);
        } else {
            document["revisions"][7]["board"] = json!(false);
        }
        std::fs::write(path, document.to_string()).unwrap();
        let auditor = Engine::new(path, None);
        let selected = auditor
            .call("tx", json!({"action":"audit","revision":2}))
            .unwrap();
        assert_eq!(selected["issues"], json!([]));
        let invalid = auditor
            .call("tx", json!({"action":"audit","revision":7}))
            .unwrap();
        assert_eq!(invalid["issues"].as_array().unwrap().len(), 1);
        assert_eq!(invalid["issues"][0]["kind"], "invalid_board");
        assert_eq!(invalid["issues"][0]["revision"], 7);
        let full = auditor.call("tx", json!({"action":"audit"})).unwrap();
        assert!(
            full["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["revision"] == 7)
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn minimum_conversion_keeps_projection_and_revision_mapping_on_a_detached_copy() {
    let directory = workspace();
    let original = directory.join("history.etch");
    let deduplicated = directory.join("storage.etch");
    let converted = directory.join("minimum.etch");
    let engine = dense_series(&original);
    engine
        .call("tx", json!({"action":"deduplicate","path":deduplicated}))
        .unwrap();
    let before = std::fs::read(&deduplicated).unwrap();
    let storage = Engine::new(&deduplicated, Some(directory.join("storage-artifacts")));
    let format = storage.call("tx", json!({"action":"format"})).unwrap();
    let copy = storage
        .call("tx", json!({"action":"convert_minimum","path":converted}))
        .unwrap();
    assert_eq!(copy["source_format"], 40);
    assert_eq!(copy["format"], format["minimum_format"]);
    assert_eq!(copy["revision_map"].as_object().unwrap().len(), 15);
    for revision in 0..=14 {
        assert_eq!(copy["revision_map"][revision.to_string()], revision);
    }
    let converted_engine = Engine::new(&converted, Some(directory.join("converted-artifacts")));
    assert_eq!(
        converted_engine
            .call("tx", json!({"action":"history"}))
            .unwrap(),
        storage.call("tx", json!({"action":"history"})).unwrap()
    );
    let svg = |engine: &Engine| {
        let report = engine
            .call("export", json!({"revision":14,"format":"svg"}))
            .unwrap();
        std::fs::read(report["svg"].as_str().unwrap()).unwrap()
    };
    assert_eq!(svg(&storage), svg(&converted_engine));
    assert_eq!(std::fs::read(&deduplicated).unwrap(), before);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn compact_copy_keeps_exactly_the_previewed_boards_and_publications() {
    let directory = workspace();
    let original = directory.join("history.etch");
    let selected = directory.join("selected");
    let omitted = directory.join("omitted");
    let destination = directory.join("compact");
    let engine = dense_series(&original);
    for (revision, group) in [(6, &selected), (7, &omitted)] {
        engine
            .publish_export(json!({"revision":revision,"format":"svg"}), group)
            .unwrap();
    }
    let baseline = engine
        .call("tx", json!({"action":"retention_preview"}))
        .unwrap();
    assert_eq!(baseline["removed_revisions"], json!([6, 7]));
    let plan = engine
        .call(
            "tx",
            json!({"action":"retention_preview","publications":[selected]}),
        )
        .unwrap();
    assert_eq!(plan["removed_revisions"], json!([7]));
    assert_eq!(plan["publications"].as_array().unwrap().len(), 1);
    assert_eq!(plan["publications"][0]["source_revision"], 6);
    let copy = engine
        .call(
            "tx",
            json!({"action":"compact_copy","path":destination,"publications":[selected]}),
        )
        .unwrap();
    assert!(copy["revision_map"].get("7").is_none());
    let saved: Value =
        serde_json::from_slice(&std::fs::read(destination.join("retention.json")).unwrap())
            .unwrap();
    assert_eq!(saved["plan"], plan);
    assert_eq!(saved["revision_map"], copy["revision_map"]);
    let files = &plan["publications"][0]["files"];
    for file in files.as_array().unwrap() {
        let name = file.as_str().unwrap();
        assert_eq!(
            std::fs::read(selected.join(name)).unwrap(),
            std::fs::read(destination.join("publications/0").join(name)).unwrap()
        );
    }
    assert_eq!(
        std::fs::read_dir(destination.join("publications"))
            .unwrap()
            .count(),
        1
    );
    assert!(omitted.join("board-r7.svg").is_file());
    let copied = Engine::new(destination.join("board.etch"), None);
    assert_eq!(
        copied.call("tx", json!({"action":"history"})).unwrap()["revisions"]
            .as_array()
            .unwrap()
            .len(),
        14
    );
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        14
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn portable_history_bundle_exposes_checkpoint_and_board_data_without_a_lock() {
    let directory = workspace();
    let project = directory.join("history.etch");
    let bundle = directory.join("portable.zip");
    let engine = dense_series(&project);
    let report = engine
        .call("tx", json!({"action":"history_bundle","path":bundle}))
        .unwrap();
    assert_eq!(report["revision"], 14);
    let old = std::fs::read(&bundle).unwrap();
    let known = engine
        .call("tx", json!({"action":"snapshot_identity","revision":2}))
        .unwrap();
    let relocated_dir = directory.join("relocated");
    std::fs::create_dir(&relocated_dir).unwrap();
    let relocated = relocated_dir.join("portable.zip");
    std::fs::rename(bundle, &relocated).unwrap();
    let inspected = std::process::Command::new(env!("CARGO_BIN_EXE_etchline"))
        .arg("tx")
        .arg(&relocated)
        .args(["bundle-history", "2"])
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let inspected: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(inspected["checkpoints"]["baseline"], 2);
    assert_eq!(inspected["selected"]["revision"], 2);
    assert_eq!(inspected["selected"]["snapshot_id"], known["snapshot_id"]);
    assert!(inspected["selected"]["board"]["components"].is_object());
    assert_eq!(std::fs::read(&relocated).unwrap(), old);
    assert_eq!(std::fs::read_dir(&relocated_dir).unwrap().count(), 1);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn archived_history_comparison_separates_topology_board_checkpoint_and_feature_changes() {
    let directory = workspace();
    let left_path = directory.join("left.etch");
    let right_path = directory.join("right.etch");
    let left_zip = directory.join("left.zip");
    let right_zip = directory.join("right.zip");
    let left = Engine::new(&left_path, None);
    left.call(
        "apply",
        json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
    )
    .unwrap();
    left.call(
        "tx",
        json!({"action":"checkpoint","revision":1,"name":"release"}),
    )
    .unwrap();
    std::fs::copy(&left_path, &right_path).unwrap();
    let right = Engine::new(&right_path, None);
    left.call(
        "apply",
        json!({"revision":1,"edits":[{"op":"set_board_thickness","thickness_mm":1.8}]}),
    )
    .unwrap();
    left.call(
        "apply",
        json!({"revision":2,"edits":[{"op":"set_board_thickness","thickness_mm":1.9}]}),
    )
    .unwrap();
    right
        .call(
            "apply",
            json!({"revision":1,"edits":[{"op":"set_copper_layers","inner":["power"]}]}),
        )
        .unwrap();
    right
        .call("tx", json!({"action":"undo","revision":2}))
        .unwrap();
    right
        .call(
            "tx",
            json!({"action":"checkpoint","revision":3,"name":"release"}),
        )
        .unwrap();
    left.call("tx", json!({"action":"history_bundle","path":left_zip}))
        .unwrap();
    right
        .call("tx", json!({"action":"history_bundle","path":right_zip}))
        .unwrap();
    let result = Engine::new(&left_zip, None)
        .call("tx", json!({"action":"compare_history","other":right_zip}))
        .unwrap();
    assert_eq!(
        result["changed_parents"],
        json!([{"revision":3,"before":2,"after":0}])
    );
    assert_eq!(
        result["changed_checkpoints"],
        json!([{"name":"release","before":1,"after":3}])
    );
    assert_eq!(
        result["changed_features"],
        json!([{"feature":"inner_copper_layers","before":null,
        "after":{"format":2,"first_revision":2}}])
    );
    let boards: Vec<_> = result["changed_boards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["revision"].as_u64().unwrap())
        .collect();
    assert_eq!(boards, [2, 3]);
    assert_eq!(result["added_revisions"], json!([]));
    assert_eq!(result["retired_revisions"], json!([]));
    assert!(!directory.join("left.zip.lock").exists());
    assert!(!directory.join("right.zip.lock").exists());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn revision_annotations_leave_board_identity_topology_and_fabrication_bytes_intact() {
    let directory = workspace();
    let project = directory.join("history.etch");
    let engine = Engine::new(&project, Some(directory.join("artifacts")));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[20,15]}]}),
        )
        .unwrap();
    let identity = engine
        .call("tx", json!({"action":"snapshot_identity","revision":1}))
        .unwrap();
    let history = engine.call("tx", json!({"action":"history"})).unwrap();
    let manufactured = engine
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    let manufactured_bytes = std::fs::read(manufactured["zip"].as_str().unwrap()).unwrap();
    let annotation = json!({"title":"Design review","note":"Confirm the enclosure datum.","tags":["review","assembly"]});
    let report = engine
        .call(
            "tx",
            json!({"action":"annotate","revision":1,"annotation":annotation}),
        )
        .unwrap();
    assert_eq!(report["revision"], 1);
    assert_eq!(report["annotation"]["tags"], json!(["assembly", "review"]));
    let reopened = Engine::new(&project, None);
    assert_eq!(
        reopened
            .call("tx", json!({"action":"annotation","revision":1}))
            .unwrap(),
        report
    );
    assert_eq!(
        reopened
            .call("tx", json!({"action":"snapshot_identity","revision":1}))
            .unwrap(),
        identity
    );
    assert_eq!(
        reopened.call("tx", json!({"action":"history"})).unwrap(),
        history
    );
    let reopened_fab = reopened
        .call("export", json!({"format":"fab","revision":1}))
        .unwrap();
    assert_eq!(
        std::fs::read(reopened_fab["zip"].as_str().unwrap()).unwrap(),
        manufactured_bytes
    );
    let cleared = reopened
        .call(
            "tx",
            json!({"action":"annotate","revision":1,"annotation":{}}),
        )
        .unwrap();
    assert!(cleared["annotation"].is_null());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn annotation_merge_accepts_disjoint_fields_and_reports_concurrent_conflicts() {
    let directory = workspace();
    let project = directory.join("notes.etch");
    let engine = Engine::new(&project, None);
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,10]}]}),
        )
        .unwrap();
    let base = json!({"title":"Draft","note":"Initial note","tags":["review"]});
    engine
        .call(
            "tx",
            json!({"action":"annotate","revision":1,"annotation":base}),
        )
        .unwrap();
    let first = json!({"title":"Assembly review","note":"Initial note","tags":["review"]});
    engine
        .call(
            "tx",
            json!({"action":"merge_annotation","revision":1,"base":base,"annotation":first}),
        )
        .unwrap();
    let second = json!({"title":"Draft","note":"Check the enclosure.","tags":["review"]});
    let merged = engine
        .call(
            "tx",
            json!({"action":"merge_annotation","revision":1,"base":base,"annotation":second}),
        )
        .unwrap();
    assert_eq!(
        merged["annotation"],
        json!({"title":"Assembly review","note":"Check the enclosure.","tags":["review"]})
    );
    let stale = json!({"title":"Another title","note":"Check the enclosure.","tags":["review"]});
    let error = engine
        .call(
            "tx",
            json!({"action":"merge_annotation","revision":1,"base":base,"annotation":stale}),
        )
        .unwrap_err();
    let error: Value = serde_json::from_str(&error.to_string()).unwrap();
    assert_eq!(error["code"], "annotation_conflict");
    assert_eq!(error["paths"], json!(["/annotation/title"]));
    assert_eq!(
        engine
            .call("tx", json!({"action":"annotation","revision":1}))
            .unwrap(),
        merged
    );
    assert_eq!(
        engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
    std::fs::remove_dir_all(directory).unwrap();
}
