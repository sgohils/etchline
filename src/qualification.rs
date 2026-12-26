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
}

impl QualificationEvidence {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_historical_replays() && !self.has_native_runs()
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

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, record) in &self.native_runs {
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
