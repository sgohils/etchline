//! Persisted bindings used for firmware interface handoff.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FirmwareInterface {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    gpio_maps: BTreeMap<String, GpioMap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GpioMap {
    device: String,
    signals: BTreeMap<String, String>,
}

impl GpioMap {
    fn validate(&self) -> Result<()> {
        id(&self.device)?;
        for (signal, pin) in &self.signals {
            id(signal)?;
            id(pin)?;
        }
        Ok(())
    }
}

impl FirmwareInterface {
    pub(crate) fn is_empty(&self) -> bool {
        self.gpio_maps.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, map) in &self.gpio_maps {
            id(name)?;
            map.validate()?;
        }
        Ok(())
    }
}

/// Store authored GPIO signal names and package-pin bindings for a device.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFirmwareGpioMap {
    id: String,
    map: GpioMap,
}

impl SetFirmwareGpioMap {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.map.validate()?;
        board.firmware_interface.gpio_maps.insert(self.id, self.map);
        Ok(())
    }
}
