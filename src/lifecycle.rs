//! Revision-owned inputs for synthetic design lifecycle rehearsals.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LifecycleRehearsals {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    controller_changes: BTreeMap<String, ControllerChange>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    power_redesigns: BTreeMap<String, PowerRedesign>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    flex_assemblies: BTreeMap<String, FlexAssembly>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pilot_lots: BTreeMap<String, PilotLot>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    field_recalls: BTreeMap<String, FieldRecall>,
}

impl LifecycleRehearsals {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_controller_changes()
            && !self.has_power_redesigns()
            && !self.has_flex_assemblies()
            && !self.has_pilot_lots()
            && !self.has_field_recalls()
    }

    pub(crate) fn has_controller_changes(&self) -> bool {
        !self.controller_changes.is_empty()
    }

    pub(crate) fn controller_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let record = self
            .controller_changes
            .get(name)
            .ok_or_else(|| format!("unknown controller rehearsal {name:?}"))?;
        let gpio = board
            .firmware_interface
            .gpio_map_report(revision, &record.firmware_map_id)?;
        if gpio["outcome"] != "resolved" {
            return Err("controller rehearsal requires an unambiguous GPIO map".into());
        }
        let pin = |signal: &str| -> Result<&str> {
            gpio["bindings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["signal"] == signal)
                .and_then(|entry| entry["pin"].as_str())
                .ok_or_else(|| format!("signal {signal:?} is missing from the firmware map").into())
        };
        let firmware_pins = [pin(&record.signals[0])?, pin(&record.signals[1])?];
        if firmware_pins[0] == firmware_pins[1] {
            return Err("firmware assignments for the swap must use distinct pins".into());
        }
        let [first, second] = &record.signals;
        let [fixture_first, fixture_second] = &record.fixture_pins;
        Ok(json!({
            "revision":revision,"rehearsal_id":name,"owner_id":record.owner_id,
            "firmware_map_id":record.firmware_map_id,"fixture_map_id":record.fixture_map_id,
            "firmware_before":{first:firmware_pins[0],second:firmware_pins[1]},
            "firmware_after":{first:firmware_pins[1],second:firmware_pins[0]},
            "fixture_before":{first:fixture_first,second:fixture_second},
            "fixture_after":{first:fixture_second,second:fixture_first},
            "outcome":"swap_rehearsed",
        }))
    }

    pub(crate) fn has_power_redesigns(&self) -> bool {
        !self.power_redesigns.is_empty()
    }

    pub(crate) fn power_redesign_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .power_redesigns
            .get(name)
            .ok_or_else(|| format!("unknown power redesign rehearsal {name:?}"))?;
        let capacity = board
            .battery_estimates
            .capacity_report(revision, &record.battery_id)?;
        let energy = capacity["derated"]["available_energy_uwh"]
            .as_u64()
            .ok_or("battery capacity report is missing available energy")?;
        let load_uw = u64::from(record.load_mw) * 1000;
        let input_uw = (load_uw * 1_000_000).div_ceil(u64::from(record.efficiency_ppm));
        let runtime_ms = u64::try_from(u128::from(energy) * 3_600_000 / u128::from(input_uw))?;
        Ok(serde_json::json!({
            "revision":revision,"rehearsal_id":name,"owner_id":record.owner_id,
            "regulator_id":record.regulator_id,"battery_id":record.battery_id,
            "load_uw":load_uw,"efficiency_ppm":record.efficiency_ppm,"available_energy_uwh":energy,
            "input_uw":input_uw,"loss_uw":input_uw-load_uw,"runtime_ms":runtime_ms,
            "outcome":"estimated",
        }))
    }

    pub(crate) fn flex_assembly(&self, name: &str) -> Result<&FlexAssembly> {
        self.flex_assemblies
            .get(name)
            .ok_or_else(|| format!("unknown flex assembly rehearsal {name:?}").into())
    }

    pub(crate) fn has_flex_assemblies(&self) -> bool {
        !self.flex_assemblies.is_empty()
    }

    pub(crate) fn pilot_lot_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .pilot_lots
            .get(name)
            .ok_or_else(|| format!("unknown pilot lot rehearsal {name:?}"))?;
        let hold = board
            .lots_fixture
            .quarantine_report(revision, &record.quarantine_id)?;
        let mut isolated = BTreeMap::<String, Vec<&str>>::new();
        for genealogy in &record.genealogy_ids {
            let trace = board.lots_fixture.genealogy_report(revision, genealogy)?;
            if hold["blocked"] == true
                && trace["reels"]
                    .as_array()
                    .ok_or("missing trace reels")?
                    .contains(&hold["reel"])
            {
                let serial = trace["unit"].as_str().ok_or("missing trace unit")?;
                isolated
                    .entry(serial.to_owned())
                    .or_default()
                    .push(genealogy);
            }
        }
        let matches: Vec<_> = isolated
            .iter()
            .map(|(serial, ids)| {
                serde_json::json!({
                    "serial":serial,"genealogy_ids":ids,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"rehearsal_id":name,"owner_id":record.owner_id,
            "quarantine_id":record.quarantine_id,"reel":hold["reel"],
            "isolated":matches,"outcome":if matches.is_empty() {"no_affected_serials"} else {"affected_serials_isolated"},
        }))
    }

    pub(crate) fn pilot_lot_review(
        &self,
        board: &Board,
        revision: u64,
    ) -> Result<serde_json::Value> {
        let mut findings = Vec::new();
        for name in self.pilot_lots.keys() {
            let report = self.pilot_lot_report(board, revision, name)?;
            for item in report["isolated"]
                .as_array()
                .ok_or("missing pilot lot isolation result")?
            {
                let serial = item["serial"].as_str().ok_or("missing isolated serial")?;
                let reel = report["reel"].as_str().ok_or("missing quarantined reel")?;
                findings.push(serde_json::json!({
                    "rehearsal_id":name,"owner_id":report["owner_id"],"quarantine_id":report["quarantine_id"],
                    "serial":serial,"genealogy_ids":item["genealogy_ids"],
                    "explanation":format!("Serial {serial} has a placement from quarantined reel {reel}."),
                }));
            }
        }
        Ok(serde_json::json!({"revision":revision,"findings":findings}))
    }

    pub(crate) fn has_pilot_lots(&self) -> bool {
        !self.pilot_lots.is_empty()
    }

    pub(crate) fn field_recall(&self, name: &str) -> Result<&FieldRecall> {
        self.field_recalls
            .get(name)
            .ok_or_else(|| format!("unknown field recall rehearsal {name:?}").into())
    }

    pub(crate) fn has_field_recalls(&self) -> bool {
        !self.field_recalls.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, record) in &self.power_redesigns {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.flex_assemblies {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.pilot_lots {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.field_recalls {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.controller_changes {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ControllerChange {
    owner_id: String,
    firmware_map_id: String,
    fixture_map_id: String,
    signals: [String; 2],
    fixture_pins: [String; 2],
}

impl ControllerChange {
    fn validate(&self) -> Result<()> {
        for value in [&self.owner_id, &self.firmware_map_id, &self.fixture_map_id]
            .into_iter()
            .chain(&self.signals)
            .chain(&self.fixture_pins)
        {
            id(value)?;
        }
        if self.signals[0] == self.signals[1] || self.fixture_pins[0] == self.fixture_pins[1] {
            return Err(
                "a controller swap requires distinct signals and fixture pin assignments".into(),
            );
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetControllerChangeRehearsal {
    id: String,
    controller_changes: ControllerChange,
}

impl SetControllerChangeRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.controller_changes.validate()?;
        board
            .lifecycle
            .controller_changes
            .insert(self.id, self.controller_changes);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PowerRedesign {
    owner_id: String,
    battery_id: String,
    regulator_id: String,
    load_mw: u32,
    efficiency_ppm: u32,
}

impl PowerRedesign {
    fn validate(&self) -> Result<()> {
        for value in [&self.owner_id, &self.battery_id, &self.regulator_id] {
            id(value)?;
        }
        if self.load_mw == 0 || !(1..=1_000_000).contains(&self.efficiency_ppm) {
            return Err("a power rehearsal requires positive load and regulator efficiency between one ppm and 100 percent".into());
        }
        Ok(())
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPowerRedesignRehearsal {
    id: String,
    power_redesigns: PowerRedesign,
}

impl SetPowerRedesignRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.power_redesigns.validate()?;
        board
            .lifecycle
            .power_redesigns
            .insert(self.id, self.power_redesigns);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FlexAssembly {
    pub(crate) owner_id: String,
    pub(crate) sequence_id: String,
    pub(crate) fixture_envelope_id: String,
}

impl FlexAssembly {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.sequence_id)?;
        id(&self.fixture_envelope_id)
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlexAssemblyRehearsal {
    id: String,
    flex_assemblies: FlexAssembly,
}

impl SetFlexAssemblyRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.flex_assemblies.validate()?;
        board
            .lifecycle
            .flex_assemblies
            .insert(self.id, self.flex_assemblies);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PilotLot {
    owner_id: String,
    quarantine_id: String,
    genealogy_ids: std::collections::BTreeSet<String>,
}

impl PilotLot {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.quarantine_id)?;
        if self.genealogy_ids.is_empty() {
            return Err("pilot lot rehearsal requires at least one genealogy".into());
        }
        self.genealogy_ids.iter().try_for_each(|name| id(name))
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPilotLotRehearsal {
    id: String,
    pilot_lots: PilotLot,
}

impl SetPilotLotRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.pilot_lots.validate()?;
        board.lifecycle.pilot_lots.insert(self.id, self.pilot_lots);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FieldRecall {
    pub(crate) owner_id: String,
    pub(crate) scope_id: String,
    pub(crate) returned_unit: String,
    pub(crate) corrective_change_id: String,
}

impl FieldRecall {
    fn validate(&self) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.scope_id)?;
        id(&self.returned_unit)?;
        id(&self.corrective_change_id)
    }
}

/// Store the authored inputs for a project-local rehearsal.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFieldRecallRehearsal {
    id: String,
    field_recalls: FieldRecall,
}

impl SetFieldRecallRehearsal {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.field_recalls.validate()?;
        board
            .lifecycle
            .field_recalls
            .insert(self.id, self.field_recalls);
        Ok(())
    }
}
