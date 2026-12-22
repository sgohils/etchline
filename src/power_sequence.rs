//! Persisted rail dependency plans for power sequencing review.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerSequencing {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rail_sequences: BTreeMap<String, RailSequence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RailSequence {
    enable_dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl RailSequence {
    fn validate(&self) -> Result<()> {
        if self.enable_dependencies.is_empty() {
            return Err("power sequence needs at least one rail".into());
        }
        for (rail, prerequisites) in &self.enable_dependencies {
            id(rail)?;
            for prerequisite in prerequisites {
                if !self.enable_dependencies.contains_key(prerequisite) {
                    return Err(
                        format!("rail {rail:?} has unknown prerequisite {prerequisite:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

impl PowerSequencing {
    pub(crate) fn is_empty(&self) -> bool {
        self.rail_sequences.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, sequence) in &self.rail_sequences {
            id(name)?;
            sequence.validate()?;
        }
        Ok(())
    }
}

/// Save an authored enable dependency graph, including cycles for review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRailEnableDependencies {
    id: String,
    enable_dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl SetRailEnableDependencies {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let sequence = RailSequence {
            enable_dependencies: self.enable_dependencies,
        };
        sequence.validate()?;
        board
            .power_sequencing
            .rail_sequences
            .insert(self.id, sequence);
        Ok(())
    }
}
