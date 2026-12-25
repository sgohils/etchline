//! Board-local production test result inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestResults {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    station_identities: BTreeMap<String, StationIdentity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StationIdentity {
    stations: BTreeMap<String, String>,
}

impl StationIdentity {
    fn validate(&self) -> Result<()> {
        if !(1..=32).contains(&self.stations.len()) {
            return Err("a station identity record requires 1 to 32 stations".into());
        }
        for (station, identifier) in &self.stations {
            id(station)?;
            id(identifier)?;
        }
        Ok(())
    }
}

impl TestResults {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_station_identities()
    }

    pub(crate) fn station_identity_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .station_identities
            .get(name)
            .ok_or_else(|| format!("unknown station identity record {name:?}"))?;
        let mut by_identifier: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (station, identifier) in &record.stations {
            by_identifier.entry(identifier).or_default().push(station);
        }
        let duplicate_identifiers: Vec<_> = by_identifier
            .iter()
            .filter(|(_, stations)| stations.len() > 1)
            .map(|(identifier, _)| *identifier)
            .collect();
        let stations: Vec<_> = record
            .stations
            .iter()
            .map(|(station, identifier)| {
                serde_json::json!({"station":station,"identifier":identifier})
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"stations":stations,
            "duplicate_identifiers":duplicate_identifiers,
            "outcome":if duplicate_identifiers.is_empty() { "identifiers_distinct" } else { "identifier_conflict" },
        }))
    }

    pub(crate) fn has_station_identities(&self) -> bool {
        !self.station_identities.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.station_identities {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record the station identifiers used by a production test result fixture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetStationIdentity {
    id: String,
    record: StationIdentity,
}

impl SetStationIdentity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .test_results
            .station_identities
            .insert(self.id, self.record);
        Ok(())
    }
}
