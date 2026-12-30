use super::Engine;
use crate::model::{Board, Result};
use crate::project::{read_snapshot, snapshot_digest};
use crate::workspace::publication;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const RECEIPT: &str = "workflow.json";

fn unresolved(board: &Board) -> BTreeSet<String> {
    let ratsnest = crate::ratsnest::Ratsnest::new(board);
    let metrics = crate::ratsnest::metrics(&ratsnest.nets());
    metrics
        .affected_nets
        .into_iter()
        .chain(metrics.missing_pad_nets)
        .collect()
}

fn step_id(step: &Value) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(step)?)))
}

fn inspection(engine: &Engine, revision: u64, source: &str, stage: &Path) -> Result<Value> {
    let member = format!("drc-r{revision}.json");
    let artifact = engine.inspect_to_file(revision, &stage.join(&member))?;
    let mut step = json!({"id":"inspect","state":"passed","source_revision":revision,
        "source_hash":source,"artifact_kind":"drc-json","member":member,"issue_count":artifact["issue_count"]});
    step["receipt_id"] = json!(step_id(&step)?);
    Ok(step)
}

fn record(stage: &Path, report: Value) -> Result<Value> {
    fs::write(stage.join(RECEIPT), serde_json::to_vec_pretty(&report)?)?;
    Ok(report)
}

impl Engine {
    pub fn start_workflow(&self, revision: u64, directory: &Path) -> Result<Value> {
        let directory = self.publication_destination(directory)?;
        let project = read_snapshot(&self.project)?;
        let board = project.board(revision)?;
        let source = snapshot_digest(board)?;
        let blockers = unresolved(board);
        let state = if blockers.is_empty() {
            "pending"
        } else {
            "blocked"
        };
        publication::publish(&directory, &[], false, |stage| {
            let report = json!({"status":"incomplete","base_revision":revision,"revision":revision,
                "source_hash":source,"publication_board_sha256":source,"unresolved_nets":blockers,
                "steps":[inspection(self,revision,&source,stage)?,{"id":"export","state":state}]});
            record(stage, report)
        })
    }
}
