//! Project-local inputs for release qualification.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct QualificationEvidence {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    historical_replays: BTreeMap<String, HistoricalReplay>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    native_runs: BTreeMap<String, NativeRun>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    solver_comparisons: BTreeMap<String, SolverComparison>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    factory_handoffs: BTreeMap<String, FactoryHandoff>,
}

impl QualificationEvidence {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_historical_replays()
            && !self.has_native_runs()
            && !self.has_solver_comparisons()
            && !self.has_factory_handoffs()
    }

    pub(crate) fn native_run(&self, id: &str) -> Option<&NativeRun> {
        self.native_runs.get(id)
    }

    pub(crate) fn has_native_runs(&self) -> bool {
        !self.native_runs.is_empty()
    }

    pub(crate) fn has_historical_replays(&self) -> bool {
        !self.historical_replays.is_empty()
    }

    pub(crate) fn historical_replay(&self, id: &str) -> Result<&HistoricalReplay> {
        self.historical_replays
            .get(id)
            .ok_or_else(|| format!("unknown historical replay {id:?}").into())
    }

    pub(crate) fn solver_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .solver_comparisons
            .get(name)
            .ok_or_else(|| format!("unknown solver comparison {name:?}"))?;
        let bottom = u128::from(record.bottom_milliohms.get());
        let total = u128::from(record.top_milliohms.get()) + bottom;
        let expected = u128::from(record.supply_uv) * bottom;
        let deviation = expected.abs_diff(u128::from(record.observed_uv) * total);
        let agrees = deviation <= u128::from(record.tolerance_uv) * total;
        Ok(serde_json::json!({
            "revision":revision,"comparison_id":name,"inputs":record,
            "expected_uv_floor":u64::try_from(expected/total)?,
            "absolute_deviation_uv_ceil":u64::try_from(deviation.div_ceil(total))?,
            "within_tolerance":agrees,
            "outcome":if agrees {"agreement"} else {"deviation_exceeds_tolerance"},
        }))
    }

    pub(crate) fn has_solver_comparisons(&self) -> bool {
        !self.solver_comparisons.is_empty()
    }

    pub(crate) fn factory_handoff_report(
        &self,
        revision: u64,
        name: &str,
        root: &std::path::Path,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        use std::{fs, io::ErrorKind};
        let record = self
            .factory_handoffs
            .get(name)
            .ok_or_else(|| format!("unknown factory handoff {name:?}"))?;
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err("factory handoff workspace must be a directory".into());
        }
        let mut files = Vec::new();
        let mut complete = true;
        for (relative, expected_size) in &record.required_files {
            let (actual_size, outcome) = match fs::canonicalize(root.join(relative)) {
                Ok(path) if !path.starts_with(&root) => (None, "outside_workspace"),
                Ok(path) => {
                    let metadata = fs::metadata(path)?;
                    if !metadata.is_file() {
                        (None, "not_regular_file")
                    } else if metadata.len() != *expected_size {
                        (Some(metadata.len()), "size_mismatch")
                    } else {
                        (Some(metadata.len()), "resolved")
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => (None, "missing"),
                Err(error) => return Err(error.into()),
            };
            complete &= outcome == "resolved";
            files.push(json!({"path":relative,"expected_size":expected_size,"actual_size":actual_size,"outcome":outcome}));
        }
        Ok(json!({
            "revision":revision,"handoff_id":name,"owner_id":record.owner_id,"files":files,
            "outcome":if complete {"station_inputs_resolved"} else {"station_inputs_incomplete"},
        }))
    }

    pub(crate) fn factory_handoff_review(
        &self,
        revision: u64,
        root: &std::path::Path,
    ) -> Result<serde_json::Value> {
        let mut findings = Vec::new();
        for name in self.factory_handoffs.keys() {
            let report = self.factory_handoff_report(revision, name, root)?;
            for entry in report["files"]
                .as_array()
                .ok_or("missing handoff file results")?
            {
                let outcome = entry["outcome"]
                    .as_str()
                    .ok_or("missing handoff file outcome")?;
                if outcome == "resolved" {
                    continue;
                }
                let path = entry["path"]
                    .as_str()
                    .ok_or("missing handoff finding path")?;
                let reason = match outcome {
                    "missing" => "is missing",
                    "size_mismatch" => "has a different size than the manifest",
                    "outside_workspace" => "resolves outside the detached workspace",
                    _ => "is not a regular file",
                };
                findings.push(serde_json::json!({
                    "handoff_id":name,"owner_id":report["owner_id"],"path":path,
                    "explanation":format!("Required factory input {path} {reason}."),
                }));
            }
        }
        Ok(serde_json::json!({"revision":revision,"findings":findings}))
    }

    pub(crate) fn has_factory_handoffs(&self) -> bool {
        !self.factory_handoffs.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, record) in &self.native_runs {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.solver_comparisons {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.factory_handoffs {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.historical_replays {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoricalReplay {
    pub(crate) owner_id: String,
    pub(crate) source_id: String,
    pub(crate) expected_format: u32,
    pub(crate) expected_revision: u64,
}

impl HistoricalReplay {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.source_id)?;
        if self.expected_format == 0 {
            return Err("historical replay requires a positive project format".into());
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local qualification record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHistoricalReplay {
    id: String,
    historical_replays: HistoricalReplay,
}

impl SetHistoricalReplay {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.historical_replays.validate()?;
        board
            .qualification
            .historical_replays
            .insert(self.id, self.historical_replays);
        Ok(())
    }
}

/// Recorded target logs attached to an evidence ID; these records do not assert a physical run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeRun {
    pub(crate) source_id: String,
    pub(crate) logs: BTreeMap<String, String>,
}

impl NativeRun {
    fn validate(&self) -> Result<()> {
        id(&self.source_id)?;
        for (target, log) in &self.logs {
            id(target)?;
            if log.trim().is_empty() {
                return Err("a recorded native target log must not be empty".into());
            }
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local qualification record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetNativeRun {
    id: String,
    native_runs: NativeRun,
}

impl SetNativeRun {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.native_runs.validate()?;
        board
            .qualification
            .native_runs
            .insert(self.id, self.native_runs);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SolverComparison {
    owner_id: String,
    solver_id: String,
    supply_uv: u32,
    top_milliohms: std::num::NonZeroU32,
    bottom_milliohms: std::num::NonZeroU32,
    observed_uv: u32,
    tolerance_uv: u32,
}

impl SolverComparison {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.solver_id)?;
        if self.supply_uv == 0 {
            return Err("solver comparison requires a positive supply_uv".into());
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local qualification record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSolverComparison {
    id: String,
    solver_comparisons: SolverComparison,
}

impl SetSolverComparison {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.solver_comparisons.validate()?;
        board
            .qualification
            .solver_comparisons
            .insert(self.id, self.solver_comparisons);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FactoryHandoff {
    owner_id: String,
    required_files: BTreeMap<String, u64>,
}

impl FactoryHandoff {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        if self.required_files.is_empty() {
            return Err("factory handoff requires at least one manifest file".into());
        }
        for path in self.required_files.keys() {
            for segment in path.split('/') {
                if segment == "."
                    || segment == ".."
                    || segment.is_empty()
                    || segment.bytes().any(|byte| {
                        !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
                    })
                {
                    return Err(format!("invalid portable factory handoff path {path:?}").into());
                }
            }
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local qualification record.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFactoryHandoff {
    id: String,
    factory_handoffs: FactoryHandoff,
}

impl SetFactoryHandoff {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.factory_handoffs.validate()?;
        board
            .qualification
            .factory_handoffs
            .insert(self.id, self.factory_handoffs);
        Ok(())
    }
}
