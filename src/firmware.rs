//! Persisted bindings used for firmware interface handoff.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FirmwareInterface {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    gpio_maps: BTreeMap<String, GpioMap>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    signal_polarities: BTreeMap<String, BTreeMap<String, SignalPolarity>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    startup_modes: BTreeMap<String, BTreeMap<String, StartupMode>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    mux_tables: BTreeMap<String, PeripheralMuxTable>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    map_comparisons: BTreeMap<String, MapComparison>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SignalPolarity {
    ActiveLow,
    ActiveHigh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum StartupMode {
    HighImpedance,
    DriveLow,
    DriveHigh,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PeripheralMuxTable {
    device: String,
    functions: BTreeMap<String, String>,
}

impl PeripheralMuxTable {
    fn validate(&self) -> Result<()> {
        id(&self.device)?;
        for (function, pad) in &self.functions {
            id(function)?;
            id(pad)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapComparison {
    pub(crate) map_id: String,
    pub(crate) from_revision: u64,
    pub(crate) to_revision: u64,
}

fn gpio_identifier(signal: &str) -> String {
    format!("GPIO_{}", signal.replace('-', "_").to_ascii_uppercase())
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
            let name = gpio_identifier(signal);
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

    fn require_gpio_signal(&self, map_id: &str, signal: &str) -> Result<()> {
        let gpio = self
            .gpio_maps
            .get(map_id)
            .ok_or_else(|| format!("unknown GPIO map {map_id:?}"))?;
        if !gpio.signals.contains_key(signal) {
            return Err(format!("unknown signal {signal:?} in GPIO map {map_id:?}").into());
        }
        Ok(())
    }

    pub(crate) fn signal_polarity_report(
        &self,
        revision: u64,
        map_id: &str,
        signal: &str,
    ) -> Result<serde_json::Value> {
        self.require_gpio_signal(map_id, signal)?;
        let polarity = self
            .signal_polarities
            .get(map_id)
            .and_then(|signals| signals.get(signal))
            .ok_or_else(|| format!("signal {signal:?} has no declared polarity in {map_id:?}"))?;
        let map = &self.gpio_maps[map_id];
        let name = gpio_identifier(signal);
        if map
            .signals
            .keys()
            .any(|other| other != signal && gpio_identifier(other) == name)
        {
            return Err(format!("GPIO identifier {name:?} is ambiguous in {map_id:?}").into());
        }
        let (assert_level, deassert_level) = match polarity {
            SignalPolarity::ActiveLow => (0, 1),
            SignalPolarity::ActiveHigh => (1, 0),
        };
        Ok(serde_json::json!({
            "revision":revision,"map_id":map_id,"device":map.device,"signal":signal,
            "pin":map.signals[signal],"polarity":polarity,
            "assert_level":assert_level,"deassert_level":deassert_level,
            "macros":[
                format!("#define {name}_ASSERT_LEVEL {assert_level}"),
                format!("#define {name}_DEASSERT_LEVEL {deassert_level}"),
            ],
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_gpio_maps()
            && !self.has_signal_polarities()
            && !self.has_startup_modes()
            && !self.has_mux_tables()
            && !self.has_map_comparisons()
    }

    pub(crate) fn has_gpio_maps(&self) -> bool {
        !self.gpio_maps.is_empty()
    }

    pub(crate) fn has_signal_polarities(&self) -> bool {
        !self.signal_polarities.is_empty()
    }

    pub(crate) fn startup_direction_report(
        &self,
        revision: u64,
        map_id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let gpio = self
            .gpio_maps
            .get(map_id)
            .ok_or_else(|| format!("unknown GPIO map {map_id:?}"))?;
        let modes = self
            .startup_modes
            .get(map_id)
            .ok_or_else(|| format!("GPIO map {map_id:?} has no startup modes"))?;
        let rows = modes.iter().map(|(signal, mode)| {
            let (direction, output_level) = match mode {
                StartupMode::HighImpedance => ("input", None),
                StartupMode::DriveLow => ("output", Some(0)),
                StartupMode::DriveHigh => ("output", Some(1)),
            };
            let pin = gpio.signals.get(signal)
                .ok_or_else(|| format!("unknown startup signal {signal:?} in {map_id:?}"))?;
            Ok(json!({
                "signal":signal,"pin":pin,"mode":mode,"direction":direction,"output_level":output_level,
            }))
        }).collect::<Result<Vec<_>>>()?;
        Ok(json!({"revision":revision,"map_id":map_id,"device":gpio.device,"rows":rows}))
    }

    pub(crate) fn has_startup_modes(&self) -> bool {
        !self.startup_modes.is_empty()
    }

    pub(crate) fn mux_table_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        use serde_json::json;
        let table = self
            .mux_tables
            .get(id)
            .ok_or_else(|| format!("unknown peripheral mux table {id:?}"))?;
        let mut pads: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (function, pad) in &table.functions {
            pads.entry(pad).or_default().push(function);
        }
        let mut bindings = Vec::new();
        let mut findings = Vec::new();
        for (pad, functions) in pads {
            match functions.as_slice() {
                [function] => bindings.push(json!({"pad":pad,"function":function})),
                _ => findings.push(json!({
                    "table_id":id,"pad":pad,"functions":functions,"code":"pad_contention",
                    "explanation":format!("Pad {pad} is assigned to more than one peripheral function."),
                })),
            }
        }
        Ok(json!({
            "revision":revision,"table_id":id,"device":table.device,"table":table,
            "outcome":if findings.is_empty() {"resolved"} else {"pad_contention"},
            "bindings":bindings,"findings":findings,
        }))
    }

    pub(crate) fn mux_table_review(
        &self,
        revision: u64,
        device: &str,
    ) -> Result<serde_json::Value> {
        let tables = self
            .mux_tables
            .iter()
            .filter(|(_, table)| table.device == device)
            .map(|(id, _)| self.mux_table_report(revision, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"device":device,"tables":tables}))
    }

    pub(crate) fn has_mux_tables(&self) -> bool {
        !self.mux_tables.is_empty()
    }

    pub(crate) fn map_comparison(&self, id: &str) -> Result<&MapComparison> {
        self.map_comparisons
            .get(id)
            .ok_or_else(|| format!("unknown firmware map comparison {id:?}").into())
    }

    pub(crate) fn gpio_bindings(&self, id: &str) -> Result<(&str, &BTreeMap<String, String>)> {
        let gpio = self
            .gpio_maps
            .get(id)
            .ok_or_else(|| format!("unknown GPIO map {id:?}"))?;
        Ok((&gpio.device, &gpio.signals))
    }

    pub(crate) fn has_map_comparisons(&self) -> bool {
        !self.map_comparisons.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, map) in &self.gpio_maps {
            id(name)?;
            map.validate()?;
        }
        for (name, table) in &self.mux_tables {
            id(name)?;
            table.validate()?;
        }
        for (name, comparison) in &self.map_comparisons {
            id(name)?;
            id(&comparison.map_id)?;
        }
        for (map_id, signals) in &self.startup_modes {
            for signal in signals.keys() {
                self.require_gpio_signal(map_id, signal)?;
            }
        }
        for (map_id, signals) in &self.signal_polarities {
            for signal in signals.keys() {
                self.require_gpio_signal(map_id, signal)?;
            }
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

/// Assign logical polarity to a GPIO signal already bound in a named map.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFirmwareSignalPolarity {
    map_id: String,
    signal: String,
    polarity: SignalPolarity,
}

impl SetFirmwareSignalPolarity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let interface = &mut board.firmware_interface;
        interface.require_gpio_signal(&self.map_id, &self.signal)?;
        interface
            .signal_polarities
            .entry(self.map_id)
            .or_default()
            .insert(self.signal, self.polarity);
        Ok(())
    }
}

/// Record a GPIO signal's desired electrical state before application firmware runs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFirmwareStartupMode {
    map_id: String,
    signal: String,
    mode: StartupMode,
}

impl SetFirmwareStartupMode {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let interface = &mut board.firmware_interface;
        interface.require_gpio_signal(&self.map_id, &self.signal)?;
        interface
            .startup_modes
            .entry(self.map_id)
            .or_default()
            .insert(self.signal, self.mode);
        Ok(())
    }
}

/// Store a proposed map of peripheral functions to pads on a device.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFirmwareMuxTable {
    id: String,
    table: PeripheralMuxTable,
}

impl SetFirmwareMuxTable {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.table.validate()?;
        board
            .firmware_interface
            .mux_tables
            .insert(self.id, self.table);
        Ok(())
    }
}

/// Name an ordered pair of revisions to compare for one logical GPIO map.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFirmwareMapComparison {
    id: String,
    comparison: MapComparison,
}

impl SetFirmwareMapComparison {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        id(&self.comparison.map_id)?;
        board
            .firmware_interface
            .map_comparisons
            .insert(self.id, self.comparison);
        Ok(())
    }
}
