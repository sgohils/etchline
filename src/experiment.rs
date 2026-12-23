//! Project-local inputs for reproducible simulation experiments.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Experiments {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    dc_sweeps: BTreeMap<String, DcSweep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DcSweep {
    source: String,
    start_uv: i64,
    stop_uv: i64,
    step_uv: i64,
}

impl DcSweep {
    fn validate(&self) -> Result<()> {
        id(&self.source)?;
        if self.step_uv == 0 {
            return Err("DC sweep step_uv must be nonzero".into());
        }
        Ok(())
    }
}

impl Experiments {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_dc_sweeps()
    }

    pub(crate) fn has_dc_sweeps(&self) -> bool {
        !self.dc_sweeps.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, grid) in &self.dc_sweeps {
            id(name)?;
            grid.validate()?;
        }
        Ok(())
    }
}

/// Save a uniform voltage sweep in integer microvolts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcSweep {
    id: String,
    sweep: DcSweep,
}

impl SetDcSweep {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.sweep.validate()?;
        board.experiments.dc_sweeps.insert(self.id, self.sweep);
        Ok(())
    }
}
