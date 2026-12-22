//! Explicit schematic bus declarations and ordered member expansion.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};

const MAX_RANGE_WIDTH: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BusRange {
    prefix: String,
    first: u16,
    last: u16,
}

impl BusRange {
    fn validate(&self) -> Result<()> {
        id(&self.prefix)?;
        let largest = self.first.max(self.last);
        id(&format!("{}{largest}", self.prefix))?;
        if usize::from(self.first.abs_diff(self.last)) + 1 > MAX_RANGE_WIDTH {
            return Err("schematic bus range exceeds 4096 members".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineBusRange {
    id: String,
    prefix: String,
    first: u16,
    last: u16,
}

impl DefineBusRange {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let range = BusRange {
            prefix: self.prefix,
            first: self.first,
            last: self.last,
        };
        range.validate()?;
        board.schematic.bus_ranges.insert(self.id, range);
        Ok(())
    }
}

impl super::Schematic {
    pub(crate) fn has_bus_ranges(&self) -> bool {
        !self.bus_ranges.is_empty()
    }

    pub(super) fn validate_bus_ranges(&self) -> Result<()> {
        for (name, range) in &self.bus_ranges {
            id(name)?;
            range.validate()?;
        }
        Ok(())
    }
}
