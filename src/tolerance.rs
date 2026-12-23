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
    fn bounds(&self) -> Result<(u64, u64)> {
        let nominal = u128::from(self.nominal);
        let ppm = u128::from(PARTS_PER_MILLION);
        let tolerance = u128::from(self.tolerance_ppm);
        // The integer endpoints enclose the exact fractional interval.
        let lower = nominal * (ppm - tolerance) / ppm;
        let upper = (nominal * (ppm + tolerance)).div_ceil(ppm);
        Ok((u64::try_from(lower)?, u64::try_from(upper)?))
    }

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

    fn range(&self, name: &str) -> Result<&ComponentRange> {
        self.ranges
            .get(name)
            .ok_or_else(|| format!("unknown component tolerance {name:?}").into())
    }

    pub(crate) fn component_range_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let range = self.range(name)?;
        let (lower, upper) = range.bounds()?;
        Ok(serde_json::json!({
            "revision":revision,"component":name,"inputs":range,
            "unit":range.unit,"lower":lower,"upper":upper,"outcome":"bounded",
        }))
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
