//! Board-local paste printing study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintingFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    squeegee_limits: BTreeMap<String, SqueegeeTravelLimit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SqueegeeTravelLimit {
    frame: String,
    start_mm: u32,
    stroke_mm: u32,
    frame_edge_mm: u32,
}

impl SqueegeeTravelLimit {
    fn validate(&self) -> Result<()> {
        id(&self.frame)?;
        if !(1..=1000).contains(&self.frame_edge_mm) {
            return Err("squeegee frame edge must be 1 to 1000 millimetres".into());
        }
        if self.start_mm >= self.frame_edge_mm {
            return Err("squeegee start must lie inside the frame".into());
        }
        if !(1..=1000).contains(&self.stroke_mm) {
            return Err("squeegee stroke must be 1 to 1000 millimetres".into());
        }
        Ok(())
    }
}

impl PrintingFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_squeegee_limits()
    }

    pub(crate) fn has_squeegee_limits(&self) -> bool {
        !self.squeegee_limits.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.squeegee_limits {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a squeegee travel request inside its printing frame.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSqueegeeTravelLimit {
    id: String,
    record: SqueegeeTravelLimit,
}

impl SetSqueegeeTravelLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .printing_fixture
            .squeegee_limits
            .insert(self.id, self.record);
        Ok(())
    }
}
