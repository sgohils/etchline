//! Project-local battery runtime inputs and estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU32, NonZeroU64},
};

const ONE_MILLION: u32 = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BatteryEstimates {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    capacities: BTreeMap<String, BatteryCapacity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BatteryCapacity {
    nominal_capacity_uah: NonZeroU64,
    nominal_voltage_mv: NonZeroU32,
    derating_ppm: u32,
}

#[derive(Serialize)]
struct DeratedCapacity {
    available_capacity_uah: u64,
    available_energy_uwh: u64,
}

impl BatteryCapacity {
    fn derated(&self) -> Result<DeratedCapacity> {
        let nominal = u128::from(self.nominal_capacity_uah.get());
        let weighted_capacity = nominal * u128::from(self.derating_ppm);
        let energy = weighted_capacity * u128::from(self.nominal_voltage_mv.get());
        Ok(DeratedCapacity {
            available_capacity_uah: u64::try_from(weighted_capacity / u128::from(ONE_MILLION))?,
            available_energy_uwh: u64::try_from(energy / (u128::from(ONE_MILLION) * 1000))?,
        })
    }

    fn validate(&self) -> Result<()> {
        if self.derating_ppm > ONE_MILLION {
            return Err("battery capacity derating exceeds 100 percent".into());
        }
        Ok(())
    }
}

impl BatteryEstimates {
    fn capacity(&self, id: &str) -> Result<&BatteryCapacity> {
        self.capacities
            .get(id)
            .ok_or_else(|| format!("unknown battery {id:?}").into())
    }

    pub(crate) fn capacity_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        let capacity = self.capacity(id)?;
        Ok(serde_json::json!({
            "revision":revision,"battery_id":id,"capacity":capacity,
            "outcome":"calculated","derated":capacity.derated()?,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.capacities.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (battery, capacity) in &self.capacities {
            id(battery)?;
            capacity.validate()?;
        }
        Ok(())
    }
}

/// Record a battery's nominal capacity, voltage and usable fraction.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBatteryCapacity {
    id: String,
    capacity: BatteryCapacity,
}

impl SetBatteryCapacity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.capacity.validate()?;
        board
            .battery_estimates
            .capacities
            .insert(self.id, self.capacity);
        Ok(())
    }
}
