//! Project-local battery runtime inputs and estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::{NonZeroU32, NonZeroU64},
};

const ONE_MILLION: u32 = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BatteryEstimates {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    capacities: BTreeMap<String, BatteryCapacity>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    standby_loads: BTreeMap<String, BTreeMap<String, StandbyLoad>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    missions: BTreeMap<String, BTreeMap<String, MissionProfile>>,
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StandbyLoad {
    enabled: bool,
    enabled_input_ua: u64,
    disabled_quiescent_ua: u64,
}

impl StandbyLoad {
    fn input_ua(&self) -> u64 {
        if self.enabled {
            self.enabled_input_ua
        } else {
            self.disabled_quiescent_ua
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MissionPhase {
    id: String,
    duration_ms: NonZeroU64,
    current_ua: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MissionProfile {
    phases: Vec<MissionPhase>,
}

impl MissionProfile {
    fn validate(&self) -> Result<()> {
        if self.phases.is_empty() {
            return Err("battery mission needs at least one phase".into());
        }
        let mut ids = BTreeSet::new();
        for phase in &self.phases {
            id(&phase.id)?;
            if !ids.insert(&phase.id) {
                return Err(format!("duplicate battery mission phase {:?}", phase.id).into());
            }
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

    pub(crate) fn standby_report(&self, revision: u64, battery: &str) -> Result<serde_json::Value> {
        use serde_json::json;
        self.capacity(battery)?;
        let mut total_ua = 0u64;
        let mut loads = Vec::new();
        for (id, load) in self.standby_loads.get(battery).into_iter().flatten() {
            let input_ua = load.input_ua();
            total_ua = total_ua
                .checked_add(input_ua)
                .ok_or("battery standby current overflow")?;
            loads.push(json!({"load_id":id,"load":load,"input_ua":input_ua}));
        }
        Ok(json!({"revision":revision,"battery_id":battery,"loads":loads,"total_ua":total_ua}))
    }

    pub(crate) fn has_standby_loads(&self) -> bool {
        !self.standby_loads.is_empty()
    }

    pub(crate) fn has_missions(&self) -> bool {
        !self.missions.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (battery, capacity) in &self.capacities {
            id(battery)?;
            capacity.validate()?;
        }
        for (battery, loads) in &self.standby_loads {
            self.capacity(battery)?;
            for load in loads.keys() {
                id(load)?;
            }
        }
        for (battery, missions) in &self.missions {
            self.capacity(battery)?;
            for (mission_id, mission) in missions {
                id(mission_id)?;
                mission.validate()?;
            }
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

/// Record a component's battery-side draw in enabled and disabled standby states.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBatteryStandbyLoad {
    battery_id: String,
    id: String,
    load: StandbyLoad,
}

impl SetBatteryStandbyLoad {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.battery_estimates;
        estimates.capacity(&self.battery_id)?;
        estimates
            .standby_loads
            .entry(self.battery_id)
            .or_default()
            .insert(self.id, self.load);
        Ok(())
    }
}

/// Save the ordered, battery-side current and duration of each mission phase.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBatteryMission {
    battery_id: String,
    id: String,
    mission: MissionProfile,
}

impl SetBatteryMission {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.battery_estimates;
        estimates.capacity(&self.battery_id)?;
        self.mission.validate()?;
        estimates
            .missions
            .entry(self.battery_id)
            .or_default()
            .insert(self.id, self.mission);
        Ok(())
    }
}
