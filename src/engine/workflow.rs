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

fn read_receipt(directory: &Path) -> Result<Value> {
    let manifest = publication::verify_manifest(directory)?;
    let receipt: Value = serde_json::from_reader(fs::File::open(directory.join(RECEIPT))?)?;
    if receipt["revision"].as_u64() != manifest.source_revision
        || receipt["source_hash"].as_str() != manifest.board_sha256.as_deref()
    {
        return Err("Workflow receipt disagrees with its publication manifest".into());
    }
    Ok(receipt)
}

impl Engine {
    pub fn resume_workflow(&self, revision: u64, directory: &Path) -> Result<Value> {
        let directory = self.publication_destination(directory)?;
        let project = read_snapshot(&self.project)?;
        if project.head() != revision {
            return Err(crate::error::CallError::stale_revision(revision, project.head()).into());
        }
        let board = project.board(revision)?;
        let source = snapshot_digest(board)?;
        let receipt = read_receipt(&directory)?;
        if receipt["status"] == "complete"
            && receipt["revision"] == revision
            && receipt["source_hash"] == source
        {
            return Ok(receipt);
        }
        let base = receipt["base_revision"]
            .as_u64()
            .ok_or("Workflow has no base revision")?;
        let identity = project.snapshot_identity(revision)?;
        let step = &receipt["steps"][0];
        if receipt["status"] != "incomplete"
            || identity["parent"] != base
            || step["id"] != "inspect"
            || step["state"] != "passed"
            || step["source_revision"] != base
            || step["source_hash"] != snapshot_digest(project.board(base)?)?
        {
            return Err("Workflow inspection does not match the parent snapshot".into());
        }
        let blockers = unresolved(board);
        if !blockers.is_empty() {
            return Err(
                format!("Workflow export is blocked by unresolved nets: {blockers:?}").into(),
            );
        }
        publication::publish(&directory, &[], true, |stage| {
            if read_receipt(&directory)? != receipt {
                return Err("Workflow changed during resume".into());
            }
            let report = format!("drc-r{base}.json");
            if step["member"] != report {
                return Err("Workflow inspection names an unexpected artifact".into());
            }
            fs::copy(directory.join(&report), stage.join(report))?;
            let exported = export_step(self, revision, &source, stage)?;
            record(
                stage,
                json!({"status":"complete","base_revision":base,"revision":revision,
                "source_hash":source,"publication_board_sha256":source,"unresolved_nets":[],
                "steps":[step,exported]}),
            )
        })
    }
}

fn export_step(engine: &Engine, revision: u64, source: &str, stage: &Path) -> Result<Value> {
    let mut engine = engine.clone();
    engine.artifacts = stage.to_owned();
    engine.call(
        "export",
        json!({"revision":revision,"format":"fab","release":true,"member_digests":true}),
    )?;
    engine.call("export", json!({"revision":revision,"format":"svg"}))?;
    let mut exported = json!({"id":"export","state":"passed","source_revision":revision,
                "source_hash":source,"artifact_kind":"fab-zip","member":format!("board-r{revision}-fab.zip"),
                "preview":format!("board-r{revision}.svg")});
    exported["receipt_id"] = json!(step_id(&exported)?);
    Ok(exported)
}

impl Engine {
    pub fn verify_workflow(directory: &Path) -> Result<Value> {
        let receipt = read_receipt(directory)?;
        let manifest = publication::verify_manifest(directory)?;
        if receipt["status"] != "complete" {
            return Err("Workflow is incomplete".into());
        }
        let steps = receipt["steps"].as_array().ok_or("Workflow has no steps")?;
        let files = manifest.files();
        for step in steps {
            let mut bound = step.clone();
            let id = bound
                .as_object_mut()
                .and_then(|step| step.remove("receipt_id"));
            if id != Some(json!(step_id(&bound)?)) || step["state"] != "passed" {
                return Err("Workflow step receipt is invalid".into());
            }
            for field in ["member", "preview"] {
                if let Some(member) = step[field].as_str()
                    && !files.contains(&member)
                {
                    return Err(format!("Workflow artifact is missing: {member}").into());
                }
            }
        }
        let step_ids: Vec<_> = steps.iter().map(|step| step["id"].as_str()).collect();
        if !matches!(
            step_ids.as_slice(),
            [Some("inspect"), Some("export")] | [Some("status"), Some("inspect")]
        ) || steps[1]["source_revision"] != receipt["revision"]
            || steps[1]["source_hash"] != receipt["source_hash"]
        {
            return Err("Workflow receipt has inconsistent evidence or source identity".into());
        }
        Ok(receipt)
    }
}

impl Engine {
    pub(super) fn complete_workflow(&self, revision: u64, directory: &Path) -> Result<Value> {
        let directory = self.publication_destination(directory)?;
        let project = read_snapshot(&self.project)?;
        let source = snapshot_digest(project.board(revision)?)?;
        publication::publish(&directory, &[], false, |stage| {
            let inspected = inspection(self, revision, &source, stage)?;
            let exported = export_step(self, revision, &source, stage)?;
            record(
                stage,
                json!({"status":"complete","base_revision":revision,"revision":revision,
                "source_hash":source,"publication_board_sha256":source,"unresolved_nets":[],
                "steps":[inspected,exported]}),
            )
        })
    }
}

impl Engine {
    pub fn status_workflow(&self, revision: u64, directory: &Path) -> Result<Value> {
        let directory = self.publication_destination(directory)?;
        let project = read_snapshot(&self.project)?;
        let source = snapshot_digest(project.board(revision)?)?;
        publication::publish(&directory, &[], false, |stage| {
            let status = self.call("tx", json!({"action":"status"}))?;
            if status["revision"] != revision || read_snapshot(&self.project)?.head() != revision {
                return Err("Workflow status requires the current project revision".into());
            }
            let member = format!("status-r{revision}.json");
            fs::write(stage.join(&member), serde_json::to_vec_pretty(&status)?)?;
            let mut opened = json!({"id":"status","state":"passed","source_revision":revision,
                "source_hash":source,"artifact_kind":"status-json","member":member});
            opened["receipt_id"] = json!(step_id(&opened)?);
            let inspected = inspection(self, revision, &source, stage)?;
            record(
                stage,
                json!({"status":"complete","base_revision":revision,"revision":revision,
                "source_hash":source,"publication_board_sha256":source,"steps":[opened,inspected]}),
            )
        })
    }
}
