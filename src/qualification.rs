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
}

impl QualificationEvidence {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_historical_replays() && !self.has_native_runs() && !self.has_solver_comparisons()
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

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, record) in &self.native_runs {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.solver_comparisons {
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
