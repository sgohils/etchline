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
    pub(crate) fn gpio_map_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        use serde_json::json;
        let map = self
            .gpio_maps
            .get(id)
            .ok_or_else(|| format!("unknown GPIO map {id:?}"))?;
        let mut names: BTreeMap<String, Vec<(&String, &String)>> = BTreeMap::new();
        for (signal, pin) in &map.signals {
            let name = format!("GPIO_{}", signal.replace('-', "_").to_ascii_uppercase());
            names.entry(name).or_default().push((signal, pin));
        }
        let mut collisions = Vec::new();
        let mut bindings = Vec::new();
        for (name, sources) in names {
            match sources.as_slice() {
                [(signal, pin)] => bindings.push(json!({"name":name,"signal":signal,"pin":pin})),
                _ => {
                    let candidates: Vec<_> = sources
                        .into_iter()
                        .map(|(signal, pin)| json!({"signal":signal,"pin":pin}))
                        .collect();
                    collisions.push(json!({"name":name,"candidates":candidates}));
                }
            }
        }
        Ok(json!({
            "revision":revision,"map_id":id,"device":map.device,
            "outcome":if collisions.is_empty() {"resolved"} else {"name_collision"},
            "bindings":bindings,"collisions":collisions,
        }))
    }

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
