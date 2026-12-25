//! Board-local assembly line setup inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    feeder_slots: BTreeMap<String, FeederSlotAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FeederSlotAssignment {
    reels: BTreeMap<String, String>,
}

impl FeederSlotAssignment {
    fn validate(&self) -> Result<()> {
        if !(1..=32).contains(&self.reels.len()) {
            return Err("a feeder slot assignment requires 1 to 32 reels".into());
        }
        for (reel, slot) in &self.reels {
            id(reel)?;
            id(slot)?;
        }
        Ok(())
    }
}

impl LineFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_feeder_slots()
    }

    pub(crate) fn has_feeder_slots(&self) -> bool {
        !self.feeder_slots.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, assignment) in &self.feeder_slots {
            id(name)?;
            assignment.validate()?;
        }
        Ok(())
    }
}

/// Assign reels to feeder slots for an assembly line fixture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFeederSlotAssignment {
    id: String,
    assignment: FeederSlotAssignment,
}

impl SetFeederSlotAssignment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.assignment.validate()?;
        board
            .line_fixture
            .feeder_slots
            .insert(self.id, self.assignment);
        Ok(())
    }
}
