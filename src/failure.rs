//! Board-local failure analysis cases.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FailureFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    incidents: BTreeMap<String, IncidentIntake>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IncidentIntake {
    source: String,
    summary: String,
}

impl IncidentIntake {
    fn validate(&self) -> Result<()> {
        id(&self.source)?;
        if !(1..=256).contains(&self.summary.trim().len())
            || self.summary.chars().any(char::is_control)
        {
            return Err("incident summary must contain 1 to 256 printable bytes".into());
        }
        Ok(())
    }
}

impl FailureFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_incidents()
    }

    pub(crate) fn incident_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .incidents
            .get(name)
            .ok_or_else(|| format!("unknown incident {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"incident_id":name,"case_count":self.incidents.len(),
            "inputs":record,"outcome":"case_recorded",
        }))
    }

    pub(crate) fn has_incidents(&self) -> bool {
        !self.incidents.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.incidents {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a project-local incident under its stable case identifier.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetIncidentIntake {
    id: String,
    record: IncidentIntake,
}

impl SetIncidentIntake {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.failure_fixture.incidents.insert(self.id, self.record);
        Ok(())
    }
}
