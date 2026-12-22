//! Project-local planning inputs for programmable device pins.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU16};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PinPlan {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    voltage_banks: BTreeMap<String, BTreeMap<String, BankVoltage>>,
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

impl PinPlan {
    pub(crate) fn is_empty(&self) -> bool {
        self.voltage_banks.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (device, banks) in &self.voltage_banks {
            id(device)?;
            for (bank, voltage) in banks {
                id(bank)?;
                voltage.validate()?;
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
