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
    pub(crate) fn bus_range_report(
        &self,
        revision: u64,
        bus_id: &str,
    ) -> Result<serde_json::Value> {
        let range = self
            .bus_ranges
            .get(bus_id)
            .ok_or_else(|| format!("unknown bus range {bus_id:?}"))?;
        range.validate()?;
        let descending = range.first > range.last;
        let mut indices: Vec<_> =
            (range.first.min(range.last)..=range.first.max(range.last)).collect();
        if descending {
            indices.reverse();
        }
        let members: Vec<_> = indices
            .iter()
            .map(|index| format!("{}{index}", range.prefix))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"bus_id":bus_id,"range":range,
            "direction":if descending { "descending" } else { "ascending" },
            "indices":indices,"members":members,
        }))
    }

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
