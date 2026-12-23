//! Project-local differential channel timing inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelBudgets {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    connector_delays: BTreeMap<String, ConnectorDelays>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConnectorDelays {
    pair_id: String,
    delays_fs: BTreeMap<String, u64>,
}

fn validate_pair(board: &Board, name: &str) -> Result<()> {
    if !board.differential_pairs.contains_key(name) {
        return Err(format!("unknown differential pair {name:?}").into());
    }
    Ok(())
}

impl ConnectorDelays {
    fn total_delay(&self) -> Result<u64> {
        self.delays_fs.values().try_fold(0_u64, |sum, delay| {
            sum.checked_add(*delay)
                .ok_or_else(|| "connector delay total exceeds u64 femtoseconds".into())
        })
    }

    fn validate(&self, board: &Board) -> Result<()> {
        validate_pair(board, &self.pair_id)?;
        if !(1..=1000).contains(&self.delays_fs.len()) {
            return Err("a channel connector record requires 1 to 1000 delay terms".into());
        }
        for connector in self.delays_fs.keys() {
            id(connector)?;
        }
        self.total_delay()?;
        Ok(())
    }
}

impl ChannelBudgets {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_connector_delays()
    }

    pub(crate) fn connector_delay_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .connector_delays
            .get(name)
            .ok_or_else(|| format!("unknown channel connector delay {name:?}"))?;
        let terms: Vec<_> = record
            .delays_fs
            .iter()
            .map(|(connector, delay)| {
                serde_json::json!({
                    "connector":connector,"delay_fs":delay,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"pair_id":record.pair_id,
            "terms":terms,"total_fs":record.total_delay()?,"outcome":"resolved",
        }))
    }

    pub(crate) fn has_connector_delays(&self) -> bool {
        !self.connector_delays.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, delays) in &self.connector_delays {
            id(name)?;
            delays.validate(board)?;
        }
        Ok(())
    }
}

/// Record named connector propagation delay contributions for a differential pair.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetChannelConnectorDelays {
    id: String,
    connectors: ConnectorDelays,
}

impl SetChannelConnectorDelays {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.connectors.validate(board)?;
        board
            .channel_budgets
            .connector_delays
            .insert(self.id, self.connectors);
        Ok(())
    }
}
