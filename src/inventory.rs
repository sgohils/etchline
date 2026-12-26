//! Board-local inventory planning study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct InventoryFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    conversions: BTreeMap<String, UnitConversion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct UnitConversion {
    item: String,
    trays: u32,
    per_tray: u32,
}

impl UnitConversion {
    fn validate(&self) -> Result<()> {
        id(&self.item)?;
        if !(1..=10_000).contains(&self.trays) {
            return Err("unit conversion tray count must be 1 to 10000".into());
        }
        if !(1..=10_000).contains(&self.per_tray) {
            return Err("unit conversion per-tray quantity must be 1 to 10000".into());
        }
        Ok(())
    }
}

impl InventoryFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_conversions()
    }

    pub(crate) fn conversion_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .conversions
            .get(name)
            .ok_or_else(|| format!("unknown unit conversion {name:?}"))?;
        let device_total = u64::from(record.trays) * u64::from(record.per_tray);
        Ok(serde_json::json!({
            "revision":revision,"conversion_id":name,"inputs":record,
            "item":record.item,"trays":record.trays,"per_tray":record.per_tray,
            "device_total":device_total,"outcome":"converted_to_devices",
        }))
    }

    pub(crate) fn has_conversions(&self) -> bool {
        !self.conversions.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.conversions {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Record a tray-to-device unit conversion for inventory planning.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetUnitConversion {
    id: String,
    record: UnitConversion,
}

impl SetUnitConversion {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .inventory_fixture
            .conversions
            .insert(self.id, self.record);
        Ok(())
    }
}
