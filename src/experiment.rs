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

    pub(crate) fn dc_sweep_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let sweep = self
            .dc_sweeps
            .get(name)
            .ok_or_else(|| format!("unknown DC sweep {name:?}"))?;
        let start = i128::from(sweep.start_uv);
        let span = i128::from(sweep.stop_uv) - start;
        let step = i128::from(sweep.step_uv);
        if span != 0 && span.signum() != step.signum() {
            return Err("DC sweep step_uv must point toward stop_uv".into());
        }
        if span % step != 0 {
            return Err("DC sweep stop_uv must align with step_uv".into());
        }
        let steps = span / step;
        if steps >= 10_001 {
            return Err("DC sweep is limited to 10001 points".into());
        }
        let points = (0..=steps)
            .map(|index| i64::try_from(start + index * step))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(serde_json::json!({
            "revision":revision,"sweep_id":name,"source":sweep.source,
            "inputs":sweep,"outcome":"resolved","points_uv":points,
        }))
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
