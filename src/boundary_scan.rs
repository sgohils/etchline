//! Authored boundary scan metadata for board manufacturing review.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoundaryScan {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    package_maps: BTreeMap<String, PackageMap>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    scan_chains: BTreeMap<String, ScanChain>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    instruction_lengths: BTreeMap<String, InstructionLengths>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bypass_plans: BTreeMap<String, BypassPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    output_states: BTreeMap<String, OutputStates>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackagePin {
    pad: String,
    cell: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageMap {
    component: String,
    package: String,
    pins: BTreeMap<String, PackagePin>,
}

impl PackageMap {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown boundary scan component {:?}", self.component).into());
        }
        id(&self.package)?;
        if !(1..=1000).contains(&self.pins.len()) {
            return Err("a BSDL package map requires 1 to 1000 pin records".into());
        }
        for (pin, mapping) in &self.pins {
            id(pin)?;
            id(&mapping.pad)?;
        }
        Ok(())
    }
}

impl BoundaryScan {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_package_maps()
            && !self.has_scan_chains()
            && !self.has_instruction_lengths()
            && !self.has_bypass_plans()
            && !self.has_output_states()
    }

    pub(crate) fn package_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let map = self
            .package_maps
            .get(name)
            .ok_or_else(|| format!("unknown BSDL package map {name:?}"))?;
        let mut missing = Vec::new();
        let mut resolved = Vec::new();
        for (package_pin, pin) in &map.pins {
            let endpoint = format!("{}.{}", map.component, pin.pad);
            let entry = serde_json::json!({
                "package_pin":package_pin,"pad":pin.pad,"endpoint":endpoint,"cell":pin.cell,
            });
            if board.pad(&endpoint).is_ok() {
                resolved.push(entry);
            } else {
                missing.push(entry);
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"map_id":name,"component":map.component,"package":map.package,
            "resolved_pins":resolved,"missing_pins":missing,
            "outcome":if missing.is_empty() { "mapped" } else { "missing_package_pins" },
        }))
    }

    pub(crate) fn has_package_maps(&self) -> bool {
        !self.package_maps.is_empty()
    }

    pub(crate) fn chain_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let chain = self
            .scan_chains
            .get(name)
            .ok_or_else(|| format!("unknown boundary scan chain {name:?}"))?;
        let nets = board.resolved_nets();
        let resolved_net = |pad: &str| {
            nets.iter()
                .find_map(|(net, pads)| pads.contains(pad).then_some(net))
        };
        let mut links = Vec::with_capacity(chain.devices.len().saturating_sub(1));
        let mut open_links = 0;
        for adjacent in chain.devices.windows(2) {
            let from = adjacent[0].output();
            let to = adjacent[1].input();
            let from_net = resolved_net(&from);
            let to_net = resolved_net(&to);
            let connected = from_net.is_some() && from_net == to_net;
            open_links += usize::from(!connected);
            links.push(serde_json::json!({
                "tdo":from,"tdi":to,"tdo_net":from_net,"tdi_net":to_net,"connected":connected,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"chain_id":name,"devices":chain.devices,"links":links,"open_links":open_links,
            "outcome":if open_links == 0 { "connected_in_order" } else { "open_chain_links" },
        }))
    }

    pub(crate) fn has_scan_chains(&self) -> bool {
        !self.scan_chains.is_empty()
    }

    pub(crate) fn instruction_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let lengths = self
            .instruction_lengths
            .get(name)
            .ok_or_else(|| format!("unknown boundary scan instruction lengths {name:?}"))?;
        let chain = &self.scan_chains[&lengths.chain_id];
        let mut total = 0_u64;
        let mut devices = Vec::with_capacity(chain.devices.len());
        for device in &chain.devices {
            let bits = lengths.bits_by_device[&device.component];
            devices.push(
                serde_json::json!({"component":device.component,"bits":bits,"offset_bits":total}),
            );
            total += u64::from(bits);
        }
        Ok(serde_json::json!({
            "revision":revision,"lengths_id":name,"chain_id":lengths.chain_id,
            "devices":devices,"total_bits":total,"outcome":"instruction_length_resolved",
        }))
    }

    pub(crate) fn has_instruction_lengths(&self) -> bool {
        !self.instruction_lengths.is_empty()
    }

    pub(crate) fn bypass_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .bypass_plans
            .get(name)
            .ok_or_else(|| format!("unknown boundary scan bypass plan {name:?}"))?;
        let chain = &self.scan_chains[&plan.chain_id];
        let mut total = 0_u64;
        let mut bypass_bits = 0_u64;
        let mut devices = Vec::with_capacity(chain.devices.len());
        for device in &chain.devices {
            let (mode, bits) = match plan.by_device[&device.component] {
                DataRegister::Bypass => {
                    bypass_bits += 1;
                    ("bypass", 1)
                }
                DataRegister::Register { bits } => ("register", bits),
            };
            devices.push(serde_json::json!({
                "component":device.component,"mode":mode,"data_bits":bits,"offset_bits":total,
            }));
            total += u64::from(bits);
        }
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"chain_id":plan.chain_id,
            "devices":devices,"total_data_bits":total,"bypass_bits":bypass_bits,"outcome":"data_length_resolved",
        }))
    }

    pub(crate) fn bypass_review(&self, revision: u64) -> Result<serde_json::Value> {
        let mut plans = Vec::with_capacity(self.bypass_plans.len());
        let mut findings = Vec::new();
        for (name, plan) in &self.bypass_plans {
            let report = self.bypass_report(revision, name)?;
            for (component, register) in &plan.by_device {
                if matches!(register, DataRegister::Bypass) {
                    findings.push(serde_json::json!({
                        "plan_id":name,"component":component,"code":"bypass_cell_accounted",
                        "explanation":"A bypassed boundary scan device contributes one data bit to the chain data register.",
                    }));
                }
            }
            plans.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"plans":plans,"findings":findings,
        }))
    }

    pub(crate) fn has_bypass_plans(&self) -> bool {
        !self.bypass_plans.is_empty()
    }

    pub(crate) fn output_states_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let states = self
            .output_states
            .get(name)
            .ok_or_else(|| format!("unknown boundary scan output states {name:?}"))?;
        let nets = board.resolved_nets();
        let resolved_net = |pad: &str| {
            nets.iter()
                .find_map(|(net, pads)| pads.contains(pad).then_some(net))
                .cloned()
        };
        let mut entries = Vec::with_capacity(states.by_pad.len());
        let mut controlled = Vec::new();
        let mut uncontrolled = Vec::new();
        let mut driven_nets: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (pad, state) in &states.by_pad {
            let component = pad.split('.').next().unwrap_or(pad).to_string();
            let net = resolved_net(pad);
            let (label, driven) = match state {
                OutputState::High => ("high", true),
                OutputState::Low => ("low", true),
                OutputState::Uncontrolled => ("uncontrolled", false),
            };
            entries.push(serde_json::json!({
                "component":&component,"pad":pad,"net":&net,"state":label,
            }));
            if driven {
                controlled.push(serde_json::json!({"pad":pad,"net":&net,"level":label}));
                if let Some(net) = net {
                    driven_nets.entry(net).or_default().push(pad.clone());
                }
            } else {
                uncontrolled.push(pad.clone());
            }
        }
        let mut unsafe_reasons = Vec::new();
        if !uncontrolled.is_empty() {
            unsafe_reasons.push("uncontrolled_output");
        }
        if driven_nets.values().any(|pads| pads.len() > 1) {
            unsafe_reasons.push("drive_contention");
        }
        let safe = unsafe_reasons.is_empty();
        Ok(serde_json::json!({
            "revision":revision,"states_id":name,"chain_id":states.chain_id,
            "states":entries,"uncontrolled_pads":uncontrolled,
            "drive_vector":if safe { serde_json::json!(controlled) } else { serde_json::Value::Null },
            "unsafe_reasons":unsafe_reasons,
            "outcome":if safe { "drive_vector_resolved" } else { "unsafe_drive_withheld" },
        }))
    }

    pub(crate) fn has_output_states(&self) -> bool {
        !self.output_states.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, map) in &self.package_maps {
            id(name)?;
            map.validate(board)?;
        }
        for (name, chain) in &self.scan_chains {
            id(name)?;
            chain.validate(board)?;
        }
        for (name, lengths) in &self.instruction_lengths {
            id(name)?;
            lengths.validate(self)?;
        }
        for (name, plan) in &self.bypass_plans {
            id(name)?;
            plan.validate(self)?;
        }
        for (name, states) in &self.output_states {
            id(name)?;
            states.validate(self, board)?;
        }
        Ok(())
    }
}

/// Save package pins and cell indices transcribed from a BSDL source.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBsdlPackageMap {
    id: String,
    map: PackageMap,
}

impl SetBsdlPackageMap {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.map.validate(board)?;
        board.boundary_scan.package_maps.insert(self.id, self.map);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ScanDevice {
    component: String,
    tdi_pad: String,
    tdo_pad: String,
}

impl ScanDevice {
    fn input(&self) -> String {
        format!("{}.{}", self.component, self.tdi_pad)
    }

    fn output(&self) -> String {
        format!("{}.{}", self.component, self.tdo_pad)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ScanChain {
    devices: Vec<ScanDevice>,
}

impl ScanChain {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=128).contains(&self.devices.len()) {
            return Err("a boundary scan chain requires 1 to 128 ordered devices".into());
        }
        let mut components = BTreeSet::new();
        for device in &self.devices {
            if !components.insert(&device.component) || device.tdi_pad == device.tdo_pad {
                return Err(format!(
                    "scan device {:?} is duplicated or has identical TDI and TDO pads",
                    device.component
                )
                .into());
            }
            board.pad(&device.input())?;
            board.pad(&device.output())?;
        }
        Ok(())
    }
}

/// Save the intended device order and each device's TDI and TDO pad names.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoundaryScanChain {
    id: String,
    chain: ScanChain,
}

impl SetBoundaryScanChain {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.chain.validate(board)?;
        board.boundary_scan.scan_chains.insert(self.id, self.chain);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct InstructionLengths {
    chain_id: String,
    bits_by_device: BTreeMap<String, u16>,
}

impl InstructionLengths {
    fn validate(&self, scan: &BoundaryScan) -> Result<()> {
        let chain = scan
            .scan_chains
            .get(&self.chain_id)
            .ok_or_else(|| format!("unknown boundary scan chain {:?}", self.chain_id))?;
        for device in &chain.devices {
            let bits = self.bits_by_device.get(&device.component).ok_or_else(|| {
                format!(
                    "bits_by_device is missing scan device {:?}",
                    device.component
                )
            })?;
            if !(1..=1024).contains(bits) {
                return Err(format!(
                    "instruction length for {:?} must be 1 to 1024 bits",
                    device.component
                )
                .into());
            }
        }
        if self.bits_by_device.len() != chain.devices.len() {
            return Err("bits_by_device includes a component outside the named chain".into());
        }
        Ok(())
    }
}

/// Save the author supplied instruction register widths for one scan chain.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoundaryScanInstructionLengths {
    id: String,
    lengths: InstructionLengths,
}

impl SetBoundaryScanInstructionLengths {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.lengths.validate(&board.boundary_scan)?;
        board
            .boundary_scan
            .instruction_lengths
            .insert(self.id, self.lengths);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum DataRegister {
    Bypass,
    Register { bits: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BypassPlan {
    chain_id: String,
    by_device: BTreeMap<String, DataRegister>,
}

impl BypassPlan {
    fn validate(&self, scan: &BoundaryScan) -> Result<()> {
        let chain = scan
            .scan_chains
            .get(&self.chain_id)
            .ok_or_else(|| format!("unknown boundary scan chain {:?}", self.chain_id))?;
        for device in &chain.devices {
            let register = self.by_device.get(&device.component).ok_or_else(|| {
                format!("by_device is missing scan device {:?}", device.component)
            })?;
            if matches!(register, DataRegister::Register { bits: 0 }) {
                return Err(format!(
                    "data register for {:?} must have a positive width",
                    device.component
                )
                .into());
            }
        }
        if self.by_device.len() != chain.devices.len() {
            return Err("by_device includes a component outside the named chain".into());
        }
        Ok(())
    }
}

/// Record the data register or BYPASS selection for each device in a chain.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoundaryScanBypassPlan {
    id: String,
    plan: BypassPlan,
}

impl SetBoundaryScanBypassPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(&board.boundary_scan)?;
        board.boundary_scan.bypass_plans.insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum OutputState {
    High,
    Low,
    Uncontrolled,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OutputStates {
    chain_id: String,
    by_pad: BTreeMap<String, OutputState>,
}

impl OutputStates {
    fn validate(&self, scan: &BoundaryScan, board: &Board) -> Result<()> {
        let chain = scan
            .scan_chains
            .get(&self.chain_id)
            .ok_or_else(|| format!("unknown boundary scan chain {:?}", self.chain_id))?;
        if !(1..=1024).contains(&self.by_pad.len()) {
            return Err("boundary scan output states require 1 to 1024 pad states".into());
        }
        for pad in self.by_pad.keys() {
            if !chain
                .devices
                .iter()
                .any(|device| pad.starts_with(&format!("{}.", device.component)))
            {
                return Err(
                    format!("output state pad {pad:?} is outside the named scan chain").into(),
                );
            }
            board.pad(pad)?;
        }
        Ok(())
    }
}

/// Record the requested drive state or uncontrolled state of scan output pads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoundaryScanOutputStates {
    id: String,
    states: OutputStates,
}

impl SetBoundaryScanOutputStates {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.states.validate(&board.boundary_scan, board)?;
        board
            .boundary_scan
            .output_states
            .insert(self.id, self.states);
        Ok(())
    }
}
