//! Project-local planning inputs for programmable device pins.

use crate::model::{Board, Footprint, PartRef, Result, id};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU16};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PinPlan {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    voltage_banks: BTreeMap<String, BTreeMap<String, BankVoltage>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    configuration_pins: BTreeMap<String, BTreeMap<String, ConfigurationPin>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    clock_inputs: BTreeMap<String, BTreeMap<String, ClockInput>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pin_pairs: BTreeMap<String, BTreeMap<String, PinPair>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    package_migrations: BTreeMap<String, BTreeMap<String, PackageMigration>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BankVoltage {
    supply_mv: NonZeroU16,
    requests_mv: BTreeMap<String, NonZeroU16>,
}

impl BankVoltage {
    fn validate(&self) -> Result<()> {
        for pin in self.requests_mv.keys() {
            id(pin)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationPin {
    reserved_for: String,
    requested_use: PinUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PinUse {
    Configuration,
    Gpio,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClockInput {
    clock_capable: bool,
    requested_signal: InputSignal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum InputSignal {
    Clock,
    Data,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PinPair {
    positive: String,
    negative: String,
}

impl PinPair {
    fn validate(&self) -> Result<()> {
        id(&self.positive)?;
        id(&self.negative)?;
        if self.positive == self.negative {
            return Err("pair endpoints require two distinct pins".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageMigration {
    source: PartRef,
    target: PartRef,
    balls: BTreeMap<String, String>,
}

impl PackageMigration {
    fn validate(&self) -> Result<()> {
        id(&self.source.part)?;
        id(&self.target.part)?;
        if self.balls.is_empty() {
            return Err("package migration needs at least one ball proposal".into());
        }
        for (from, to) in &self.balls {
            id(from)?;
            id(to)?;
        }
        Ok(())
    }
}

impl PinPlan {
    pub(crate) fn bank_voltage_report(
        &self,
        revision: u64,
        device: &str,
        bank: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let voltage = self
            .voltage_banks
            .get(device)
            .and_then(|banks| banks.get(bank))
            .ok_or_else(|| format!("unknown voltage bank {bank:?} on device {device:?}"))?;
        let mut mismatch = false;
        let pins: Vec<_> = voltage
            .requests_mv
            .iter()
            .map(|(pin, requested_mv)| {
                let outcome = if *requested_mv == voltage.supply_mv {
                    "matches_supply"
                } else {
                    mismatch = true;
                    "voltage_mismatch"
                };
                json!({"pin":pin,"requested_mv":requested_mv,"outcome":outcome})
            })
            .collect();
        Ok(json!({
            "revision":revision,
            "device":device,
            "bank":bank,
            "supply_mv":voltage.supply_mv,
            "outcome":if mismatch {"voltage_mismatch"} else {"matches_supply"},
            "pins":pins,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_voltage_banks()
            && !self.has_configuration_pins()
            && !self.has_clock_inputs()
            && !self.has_pin_pairs()
            && !self.has_package_migrations()
    }

    pub(crate) fn has_voltage_banks(&self) -> bool {
        !self.voltage_banks.is_empty()
    }

    pub(crate) fn configuration_pin_report(
        &self,
        revision: u64,
        device: &str,
        pin: &str,
    ) -> Result<serde_json::Value> {
        let reservation = self
            .configuration_pins
            .get(device)
            .and_then(|pins| pins.get(pin))
            .ok_or_else(|| format!("no reservation for pin {pin:?} on device {device:?}"))?;
        let outcome = match reservation.requested_use {
            PinUse::Configuration => "configuration_use",
            PinUse::Gpio => "reserved_pin",
        };
        Ok(serde_json::json!({
            "revision":revision,"device":device,"pin":pin,"reservation":reservation,"outcome":outcome,
        }))
    }

    pub(crate) fn has_configuration_pins(&self) -> bool {
        !self.configuration_pins.is_empty()
    }

    pub(crate) fn pin_clock_input_report(
        &self,
        revision: u64,
        device: &str,
        pin: &str,
    ) -> Result<serde_json::Value> {
        let input = self
            .clock_inputs
            .get(device)
            .and_then(|inputs| inputs.get(pin))
            .ok_or_else(|| format!("no clock input record for pin {pin:?} on device {device:?}"))?;
        let outcome = if input.requested_signal == InputSignal::Clock && !input.clock_capable {
            "clock_on_data_only_pin"
        } else {
            "compatible"
        };
        Ok(serde_json::json!({
            "revision":revision,"device":device,"pin":pin,"input":input,"outcome":outcome,
        }))
    }

    pub(crate) fn has_clock_inputs(&self) -> bool {
        !self.clock_inputs.is_empty()
    }

    pub(crate) fn planned_pin_pair_report(
        &self,
        revision: u64,
        device: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let pair = self
            .pin_pairs
            .get(device)
            .and_then(|pairs| pairs.get(id))
            .ok_or_else(|| format!("unknown pin pair {id:?} on device {device:?}"))?;
        let banks_for = |pin: &str| -> Vec<&str> {
            self.voltage_banks
                .get(device)
                .into_iter()
                .flat_map(|banks| banks.iter())
                .filter(|(_, voltage)| voltage.requests_mv.contains_key(pin))
                .map(|(bank, _)| bank.as_str())
                .collect()
        };
        let positive = banks_for(&pair.positive);
        let negative = banks_for(&pair.negative);
        let (outcome, explanation) = match (positive.as_slice(), negative.as_slice()) {
            ([], _) | (_, []) => (
                "unassigned_pin",
                "Assign both pins to banks before reviewing the pair.",
            ),
            ([a], [b]) if a == b => ("same_bank", "Both pins belong to the same bank."),
            ([_], [_]) => (
                "cross_bank",
                "Both pins in a pair must belong to the same bank.",
            ),
            _ => (
                "ambiguous_bank",
                "An endpoint appears in multiple bank assignments.",
            ),
        };
        let mut report = json!({
            "revision":revision,"device":device,"pair_id":id,"pair":pair,
            "banks":{"positive":positive,"negative":negative},"outcome":outcome,
        });
        if outcome != "same_bank" {
            report["finding"] = json!({"pair_id":id,"code":outcome,"explanation":explanation});
        }
        Ok(report)
    }

    pub(crate) fn planned_pin_pair_review(
        &self,
        revision: u64,
        device: &str,
    ) -> Result<serde_json::Value> {
        let pairs = self
            .pin_pairs
            .get(device)
            .ok_or_else(|| format!("device {device:?} has no planned pin pairs"))?;
        let reports = pairs
            .keys()
            .map(|id| self.planned_pin_pair_report(revision, device, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"device":device,"pairs":reports}))
    }

    pub(crate) fn has_pin_pairs(&self) -> bool {
        !self.pin_pairs.is_empty()
    }

    pub(crate) fn pin_package_migration_report(
        &self,
        board: &Board,
        revision: u64,
        device: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let migration = self
            .package_migrations
            .get(device)
            .and_then(|migrations| migrations.get(id))
            .ok_or_else(|| format!("unknown package migration {id:?} on device {device:?}"))?;
        let source = &migration.source;
        let target = &migration.target;
        let source_footprint =
            board.footprint(&source.part, source.library_revision, crate::parts::get)?;
        let target_footprint =
            board.footprint(&target.part, target.library_revision, crate::parts::get)?;
        let electrical_ball = |footprint: &Footprint, ball: &str| {
            footprint.pads.contains_key(ball) && !footprint.geometry.mechanical_pads.contains(ball)
        };
        let mut target_counts = BTreeMap::new();
        for target_ball in migration.balls.values() {
            *target_counts.entry(target_ball).or_insert(0usize) += 1;
        }
        let mut needs_reassignment = false;
        let mappings: Vec<_> = migration
            .balls
            .iter()
            .map(|(from, to)| {
                let outcome = if !electrical_ball(&source_footprint, from) {
                    "missing_source_ball"
                } else if !electrical_ball(&target_footprint, to) {
                    "missing_target_ball"
                } else if target_counts[to] > 1 {
                    "target_ball_reused"
                } else {
                    "mapped"
                };
                needs_reassignment |= outcome != "mapped";
                json!({"source_ball":from,"target_ball":to,"outcome":outcome})
            })
            .collect();
        Ok(json!({
            "revision":revision,"device":device,"migration_id":id,
            "source":source,"target":target,"mappings":mappings,
            "outcome":if needs_reassignment {"reassignment_required"} else {"mapped"},
        }))
    }

    pub(crate) fn has_package_migrations(&self) -> bool {
        !self.package_migrations.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (device, banks) in &self.voltage_banks {
            id(device)?;
            for (bank, voltage) in banks {
                id(bank)?;
                voltage.validate()?;
            }
        }
        for (device, pins) in &self.configuration_pins {
            id(device)?;
            for (pin, reservation) in pins {
                id(pin)?;
                id(&reservation.reserved_for)?;
            }
        }
        for (device, inputs) in &self.clock_inputs {
            id(device)?;
            for pin in inputs.keys() {
                id(pin)?;
            }
        }
        for (device, pairs) in &self.pin_pairs {
            id(device)?;
            for (pair_id, pair) in pairs {
                id(pair_id)?;
                pair.validate()?;
            }
        }
        for (device, migrations) in &self.package_migrations {
            id(device)?;
            for (migration_id, migration) in migrations {
                id(migration_id)?;
                migration.validate()?;
            }
        }
        Ok(())
    }
}

/// Define one device bank's nominal supply and the requested voltage of each pin.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPinBankVoltage {
    device: String,
    bank: String,
    voltage: BankVoltage,
}

impl SetPinBankVoltage {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.device)?;
        id(&self.bank)?;
        self.voltage.validate()?;
        board
            .pin_plan
            .voltage_banks
            .entry(self.device)
            .or_default()
            .insert(self.bank, self.voltage);
        Ok(())
    }
}

/// Record a device configuration pin reservation and its proposed use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetConfigurationPin {
    device: String,
    pin: String,
    reservation: ConfigurationPin,
}

impl SetConfigurationPin {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.device)?;
        id(&self.pin)?;
        id(&self.reservation.reserved_for)?;
        board
            .pin_plan
            .configuration_pins
            .entry(self.device)
            .or_default()
            .insert(self.pin, self.reservation);
        Ok(())
    }
}

/// Record clock capability and the proposed signal for one device pin.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPinClockInput {
    device: String,
    pin: String,
    input: ClockInput,
}

impl SetPinClockInput {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.device)?;
        id(&self.pin)?;
        board
            .pin_plan
            .clock_inputs
            .entry(self.device)
            .or_default()
            .insert(self.pin, self.input);
        Ok(())
    }
}

/// Store a proposed positive and negative package-pin pair on one device.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPlannedPinPair {
    device: String,
    id: String,
    pair: PinPair,
}

impl SetPlannedPinPair {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.device)?;
        id(&self.id)?;
        self.pair.validate()?;
        board
            .pin_plan
            .pin_pairs
            .entry(self.device)
            .or_default()
            .insert(self.id, self.pair);
        Ok(())
    }
}

/// Record proposed ball mappings between two immutable footprint revisions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPinPackageMigration {
    device: String,
    id: String,
    migration: PackageMigration,
}

impl SetPinPackageMigration {
    pub(crate) fn put(
        self,
        board: &mut Board,
        catalog: fn(&str, u32) -> Option<Footprint>,
    ) -> Result<()> {
        id(&self.device)?;
        id(&self.id)?;
        self.migration.validate()?;
        let source = &self.migration.source;
        let target = &self.migration.target;
        let from = board.footprint(&source.part, source.library_revision, catalog)?;
        board.footprint(&target.part, target.library_revision, catalog)?;
        for ball in self.migration.balls.keys() {
            if !from.pads.contains_key(ball) || from.geometry.mechanical_pads.contains(ball) {
                return Err(format!("source footprint has no electrical ball {ball:?}").into());
            }
        }
        board
            .pin_plan
            .package_migrations
            .entry(self.device)
            .or_default()
            .insert(self.id, self.migration);
        Ok(())
    }
}
