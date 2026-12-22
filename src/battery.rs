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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reserves_ppm: BTreeMap<String, BTreeMap<String, u32>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    runtime_scenarios: BTreeMap<String, BTreeMap<String, RuntimeScenario>>,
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

impl DeratedCapacity {
    fn with_reserve(&self, reserve_ppm: u32) -> Result<Self> {
        validate_reserve(reserve_ppm)?;
        let keep = u128::from(ONE_MILLION - reserve_ppm);
        let scale = |value| u64::try_from(u128::from(value) * keep / u128::from(ONE_MILLION));
        Ok(Self {
            available_capacity_uah: scale(self.available_capacity_uah)?,
            available_energy_uwh: scale(self.available_energy_uwh)?,
        })
    }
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

const MS_PER_HOUR: u128 = 3_600_000;

fn mission_energy_uwh(charge_ua_ms: u128, voltage_mv: u32) -> Result<u64> {
    let nano_watt_ms = charge_ua_ms
        .checked_mul(u128::from(voltage_mv))
        .ok_or("battery mission energy overflow")?;
    Ok(u64::try_from(nano_watt_ms.div_ceil(MS_PER_HOUR * 1000))?)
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

fn validate_reserve(reserve_ppm: u32) -> Result<()> {
    if reserve_ppm > ONE_MILLION {
        return Err("battery reserve exceeds 100 percent".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RuntimeScenario {
    baseline_idle_ua: NonZeroU64,
    comparison_idle_ua: NonZeroU64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reserve_id: Option<String>,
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

    fn standby_total_ua(&self, battery: &str) -> Result<u64> {
        self.standby_loads
            .get(battery)
            .into_iter()
            .flat_map(|loads| loads.values())
            .try_fold(0u64, |total, load| {
                total
                    .checked_add(load.input_ua())
                    .ok_or_else(|| "battery standby current overflow".into())
            })
    }

    pub(crate) fn standby_report(&self, revision: u64, battery: &str) -> Result<serde_json::Value> {
        use serde_json::json;
        self.capacity(battery)?;
        let total_ua = self.standby_total_ua(battery)?;
        let mut loads = Vec::new();
        for (id, load) in self.standby_loads.get(battery).into_iter().flatten() {
            let input_ua = load.input_ua();
            loads.push(json!({"load_id":id,"load":load,"input_ua":input_ua}));
        }
        Ok(json!({"revision":revision,"battery_id":battery,"loads":loads,"total_ua":total_ua}))
    }

    pub(crate) fn has_standby_loads(&self) -> bool {
        !self.standby_loads.is_empty()
    }

    pub(crate) fn mission_report(
        &self,
        revision: u64,
        battery: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let voltage = self.capacity(battery)?.nominal_voltage_mv.get();
        let mission = self
            .missions
            .get(battery)
            .and_then(|missions| missions.get(id))
            .ok_or_else(|| format!("unknown battery mission {id:?} for {battery:?}"))?;
        let mut total_charge_ua_ms = 0u128;
        let mut rows = Vec::new();
        for phase in &mission.phases {
            let charge_ua_ms = u128::from(phase.current_ua) * u128::from(phase.duration_ms.get());
            total_charge_ua_ms = total_charge_ua_ms
                .checked_add(charge_ua_ms)
                .ok_or("battery mission charge overflow")?;
            rows.push(json!({
                "phase":phase,"energy_uwh":mission_energy_uwh(charge_ua_ms, voltage)?,
            }));
        }
        Ok(json!({
            "revision":revision,"battery_id":battery,"mission_id":id,"phases":rows,
            "total_charge_uah":u64::try_from(total_charge_ua_ms.div_ceil(MS_PER_HOUR))?,
            "total_energy_uwh":mission_energy_uwh(total_charge_ua_ms, voltage)?,
        }))
    }

    pub(crate) fn has_missions(&self) -> bool {
        !self.missions.is_empty()
    }

    fn reserve(&self, battery: &str, id: &str) -> Result<u32> {
        self.reserves_ppm
            .get(battery)
            .and_then(|reserves| reserves.get(id))
            .copied()
            .ok_or_else(|| format!("unknown reserve {id:?} for battery {battery:?}").into())
    }

    pub(crate) fn reserve_report(
        &self,
        revision: u64,
        battery: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        let reserve_ppm = self.reserve(battery, id)?;
        let before = self.capacity(battery)?.derated()?;
        let after = before.with_reserve(reserve_ppm)?;
        Ok(serde_json::json!({
            "revision":revision,"battery_id":battery,"reserve_id":id,"reserve_ppm":reserve_ppm,
            "derated":before,"usable":after,
            "reserved_energy_uwh":before.available_energy_uwh-after.available_energy_uwh,
        }))
    }

    pub(crate) fn reserve_review(&self, revision: u64, battery: &str) -> Result<serde_json::Value> {
        use serde_json::json;
        self.capacity(battery)?;
        let mut reserves = Vec::new();
        let mut findings = Vec::new();
        for (id, &ppm) in self.reserves_ppm.get(battery).into_iter().flatten() {
            reserves.push(self.reserve_report(revision, battery, id)?);
            if ppm != 0 {
                findings.push(json!({
                    "reserve_id":id,"code":"reserve_reduces_usable_energy",
                    "explanation":"The reserve is withheld from derated battery capacity and energy.",
                }));
            }
        }
        Ok(
            json!({"revision":revision,"battery_id":battery,"reserves":reserves,"findings":findings}),
        )
    }

    pub(crate) fn has_reserves(&self) -> bool {
        !self.reserves_ppm.is_empty()
    }

    pub(crate) fn runtime_sensitivity_report(
        &self,
        revision: u64,
        battery: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        use std::cmp::Ordering;

        let scenario = self
            .runtime_scenarios
            .get(battery)
            .and_then(|scenarios| scenarios.get(id))
            .ok_or_else(|| format!("unknown runtime scenario {id:?} for battery {battery:?}"))?;
        let reserve_ppm = scenario
            .reserve_id
            .as_deref()
            .map(|reserve| self.reserve(battery, reserve))
            .transpose()?
            .unwrap_or(0);
        let charge = self
            .capacity(battery)?
            .derated()?
            .with_reserve(reserve_ppm)?
            .available_capacity_uah;
        let standby = self.standby_total_ua(battery)?;
        let estimate = |idle_ua: NonZeroU64| -> Result<(u64, u64)> {
            let total_ua = idle_ua
                .get()
                .checked_add(standby)
                .ok_or("runtime idle current overflow")?;
            let full_seconds = u64::try_from(u128::from(charge) * 3600 / u128::from(total_ua))?;
            Ok((total_ua, full_seconds))
        };
        let (base_draw, base_runtime) = estimate(scenario.baseline_idle_ua)?;
        let (comparison_draw, comparison_runtime) = estimate(scenario.comparison_idle_ua)?;
        let outcome = match comparison_runtime.cmp(&base_runtime) {
            Ordering::Less => "shorter",
            Ordering::Equal => "unchanged",
            Ordering::Greater => "longer",
        };
        Ok(json!({
            "revision":revision,"battery_id":battery,"scenario_id":id,"scenario":scenario,
            "usable_capacity_uah":charge,"reserve_ppm":reserve_ppm,"standby_ua":standby,
            "baseline":{"total_idle_ua":base_draw,"runtime_seconds":base_runtime},
            "comparison":{"total_idle_ua":comparison_draw,"runtime_seconds":comparison_runtime},
            "outcome":outcome,
        }))
    }

    pub(crate) fn has_runtime_scenarios(&self) -> bool {
        !self.runtime_scenarios.is_empty()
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
        for (battery, reserves) in &self.reserves_ppm {
            self.capacity(battery)?;
            for (reserve_id, &reserve) in reserves {
                id(reserve_id)?;
                validate_reserve(reserve)?;
            }
        }
        for (battery, scenarios) in &self.runtime_scenarios {
            self.capacity(battery)?;
            for (scenario_id, scenario) in scenarios {
                id(scenario_id)?;
                if let Some(reserve) = &scenario.reserve_id {
                    self.reserve(battery, reserve)?;
                }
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

/// Reserve a fraction of the already derated capacity for one battery.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBatteryReserve {
    battery_id: String,
    id: String,
    reserve_ppm: u32,
}

impl SetBatteryReserve {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        validate_reserve(self.reserve_ppm)?;
        let estimates = &mut board.battery_estimates;
        estimates.capacity(&self.battery_id)?;
        estimates
            .reserves_ppm
            .entry(self.battery_id)
            .or_default()
            .insert(self.id, self.reserve_ppm);
        Ok(())
    }
}

/// Compare two constant idle draws using one battery and optional reserve.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBatteryRuntimeScenario {
    battery_id: String,
    id: String,
    scenario: RuntimeScenario,
}

impl SetBatteryRuntimeScenario {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.battery_estimates;
        estimates.capacity(&self.battery_id)?;
        if let Some(reserve) = &self.scenario.reserve_id {
            estimates.reserve(&self.battery_id, reserve)?;
        }
        estimates
            .runtime_scenarios
            .entry(self.battery_id)
            .or_default()
            .insert(self.id, self.scenario);
        Ok(())
    }
}
