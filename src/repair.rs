//! Board-local repair sequence plans.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RepairFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sequences: BTreeMap<String, RemovalSequence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RemovalSequence {
    requires_removed: BTreeMap<String, BTreeSet<String>>,
}

impl RemovalSequence {
    fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.requires_removed.len()) {
            return Err("a repair sequence requires 1 to 128 targets".into());
        }
        for (target, prerequisites) in &self.requires_removed {
            id(target)?;
            for needed in prerequisites {
                if needed == target || !self.requires_removed.contains_key(needed) {
                    return Err(
                        format!("invalid removal prerequisite {needed:?} for {target:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

impl RepairFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_sequences()
    }

    pub(crate) fn removal_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .sequences
            .get(name)
            .ok_or_else(|| format!("unknown repair sequence {name:?}"))?;
        let mut pending: BTreeSet<_> = plan.requires_removed.keys().cloned().collect();
        let mut order = Vec::with_capacity(pending.len());
        while let Some(next) = pending
            .iter()
            .find(|target| plan.requires_removed[*target].is_disjoint(&pending))
            .cloned()
        {
            pending.remove(&next);
            order.push(next);
        }
        Ok(serde_json::json!({
            "revision":revision,"sequence_id":name,"inputs":plan,"removal_order":order,
            "blocked_targets":pending,
            "outcome":if pending.is_empty() { "ordered" } else { "blocked_by_cycle" },
        }))
    }

    pub(crate) fn has_sequences(&self) -> bool {
        !self.sequences.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.sequences {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Store targets and the required removals before each target.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRemovalSequence {
    id: String,
    record: RemovalSequence,
}

impl SetRemovalSequence {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.repair_fixture.sequences.insert(self.id, self.record);
        Ok(())
    }
}
