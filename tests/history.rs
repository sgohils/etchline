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
