//! Project-local component tolerance studies in explicit electrical units.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const PARTS_PER_MILLION: u32 = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToleranceStudies {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ranges: BTreeMap<String, ComponentRange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentRange {
    unit: ElectricalUnit,
    nominal: u64,
    tolerance_ppm: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ElectricalUnit {
    Microohm,
    Femtofarad,
    Picohenry,
}

impl ComponentRange {
    fn validate(&self) -> Result<()> {
        if self.nominal == 0 || self.nominal > u64::MAX / 2 {
            return Err("component nominal must be positive and at most half the u64 range".into());
        }
        if self.tolerance_ppm > PARTS_PER_MILLION {
            return Err("component tolerance_ppm cannot exceed 1000000".into());
        }
        Ok(())
    }
}

impl ToleranceStudies {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_ranges()
    }

    pub(crate) fn has_ranges(&self) -> bool {
        !self.ranges.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (component, range) in &self.ranges {
            id(component)?;
            range.validate()?;
        }
        Ok(())
    }
}

/// Store a nominal electrical value and a symmetric tolerance in parts per million.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetComponentTolerance {
    component: String,
    range: ComponentRange,
}

impl SetComponentTolerance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.component)?;
        self.range.validate()?;
        board
            .tolerance_studies
            .ranges
            .insert(self.component, self.range);
        Ok(())
    }
}
