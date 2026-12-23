//! Authored steady-state thermal estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThermalEstimates {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    component_losses: BTreeMap<String, ComponentLoss>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ambient_scenarios: BTreeMap<String, AmbientScenario>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    resistance_chains: BTreeMap<String, ResistanceChain>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    shared_heatsinks: BTreeMap<String, SharedHeatsink>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    temperature_margins: BTreeMap<String, TemperatureMargin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentLoss {
    component: String,
    input_uw: u64,
    output_uw: u64,
}

impl ComponentLoss {
    fn dissipated_uw(&self) -> u64 {
        self.input_uw - self.output_uw
    }

    fn validate(&self) -> Result<()> {
        id(&self.component)?;
        if self.output_uw > self.input_uw {
            return Err("thermal loss output power exceeds input power".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AmbientScenario {
    loss_id: String,
    ambient_millic: i32,
    junction_to_ambient_mk_per_w: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ThermalSegment {
    id: String,
    resistance_mk_per_w: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResistanceChain {
    segments: Vec<ThermalSegment>,
}

impl ResistanceChain {
    fn validate(&self) -> Result<()> {
        if self.segments.is_empty() {
            return Err("thermal resistance chain needs at least one segment".into());
        }
        let mut segments = BTreeSet::new();
        for segment in &self.segments {
            id(&segment.id)?;
            if !segments.insert(&segment.id) {
                return Err(format!("duplicate thermal segment {:?}", segment.id).into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SharedHeatsink {
    loss_ids: BTreeSet<String>,
    ambient_millic: i32,
    sink_to_ambient_mk_per_w: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TemperatureMargin {
    scenario_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maximum_millic: Option<i32>,
}

fn temperature_rise_mk(power_uw: u64, resistance_mk_per_w: u64) -> Result<i64> {
    let product = u128::from(power_uw) * u128::from(resistance_mk_per_w);
    Ok(i64::try_from(product.div_ceil(1_000_000))?)
}

impl AmbientScenario {
    fn junction_estimate(&self, dissipated_uw: u64) -> Result<(i64, i64)> {
        let rise_mk =
            temperature_rise_mk(dissipated_uw, u64::from(self.junction_to_ambient_mk_per_w))?;
        let junction_millic = i64::from(self.ambient_millic)
            .checked_add(rise_mk)
            .ok_or("thermal junction temperature overflow")?;
        Ok((rise_mk, junction_millic))
    }
}

impl ThermalEstimates {
    fn component_loss(&self, id: &str) -> Result<&ComponentLoss> {
        self.component_losses
            .get(id)
            .ok_or_else(|| format!("unknown component loss {id:?}").into())
    }

    pub(crate) fn component_loss_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        let loss = self.component_loss(id)?;
        Ok(serde_json::json!({
            "revision":revision,"loss_id":id,"loss":loss,"dissipated_uw":loss.dissipated_uw(),
            "outcome":"calculated",
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_component_losses() && !self.has_resistance_chains()
    }

    pub(crate) fn has_component_losses(&self) -> bool {
        !self.component_losses.is_empty()
    }

    pub(crate) fn ambient_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        let scenario = self.ambient_scenario(id)?;
        let loss_uw = self.component_loss(&scenario.loss_id)?.dissipated_uw();
        let (rise_mk, junction_millic) = scenario.junction_estimate(loss_uw)?;
        Ok(serde_json::json!({
            "revision":revision,"scenario_id":id,"scenario":scenario,
            "dissipated_uw":loss_uw,"rise_mk":rise_mk,"junction_millic":junction_millic,
        }))
    }

    pub(crate) fn has_ambient_scenarios(&self) -> bool {
        !self.ambient_scenarios.is_empty()
    }

    pub(crate) fn resistance_chain_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        let chain = self
            .resistance_chains
            .get(id)
            .ok_or_else(|| format!("unknown thermal resistance chain {id:?}"))?;
        let total = chain.segments.iter().try_fold(0u64, |total, segment| {
            total
                .checked_add(u64::from(segment.resistance_mk_per_w))
                .ok_or("thermal resistance total overflow")
        })?;
        Ok(serde_json::json!({
            "revision":revision,"chain_id":id,"segments":chain.segments,"total_mk_per_w":total,
        }))
    }

    pub(crate) fn has_resistance_chains(&self) -> bool {
        !self.resistance_chains.is_empty()
    }

    pub(crate) fn shared_heatsink_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let sink = self
            .shared_heatsinks
            .get(id)
            .ok_or_else(|| format!("unknown heatsink {id:?}"))?;
        let mut total_uw = 0u64;
        let mut loads = Vec::new();
        for loss_id in &sink.loss_ids {
            let loss = self.component_loss(loss_id)?;
            let dissipated_uw = loss.dissipated_uw();
            total_uw = total_uw
                .checked_add(dissipated_uw)
                .ok_or("heatsink loss arithmetic overflow")?;
            loads.push(
                json!({"loss_id":loss_id,"component":loss.component,"dissipated_uw":dissipated_uw}),
            );
        }
        let rise_mk = temperature_rise_mk(total_uw, u64::from(sink.sink_to_ambient_mk_per_w))?;
        let sink_millic = i64::from(sink.ambient_millic)
            .checked_add(rise_mk)
            .ok_or("estimated heatsink temperature overflow")?;
        Ok(json!({
            "revision":revision,"sink_id":id,"heatsink":sink,"loads":loads,
            "total_uw":total_uw,"rise_mk":rise_mk,"sink_millic":sink_millic,
        }))
    }

    pub(crate) fn shared_heatsink_review(&self, revision: u64) -> Result<serde_json::Value> {
        use serde_json::json;
        let mut heatsinks = Vec::new();
        let mut findings = Vec::new();
        for (id, sink) in &self.shared_heatsinks {
            heatsinks.push(self.shared_heatsink_report(revision, id)?);
            if sink.loss_ids.len() > 1 {
                findings.push(json!({
                    "sink_id":id,"loss_ids":sink.loss_ids,"code":"shared_heatsink_load",
                    "explanation":"All assigned component losses contribute to the common heatsink temperature.",
                }));
            }
        }
        Ok(json!({"revision":revision,"heatsinks":heatsinks,"findings":findings}))
    }

    pub(crate) fn has_shared_heatsinks(&self) -> bool {
        !self.shared_heatsinks.is_empty()
    }

    fn validate_heatsink(&self, heatsink: &SharedHeatsink) -> Result<()> {
        if heatsink.loss_ids.is_empty() {
            return Err("shared heatsink needs at least one component loss".into());
        }
        let mut components = BTreeSet::new();
        for loss_id in &heatsink.loss_ids {
            let loss = self.component_loss(loss_id)?;
            if !components.insert(&loss.component) {
                return Err(format!(
                    "heatsink has multiple losses from component {:?}",
                    loss.component
                )
                .into());
            }
        }
        Ok(())
    }

    pub(crate) fn temperature_margin_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let margin = self
            .temperature_margins
            .get(id)
            .ok_or_else(|| format!("unknown temperature margin {id:?}"))?;
        let scenario = self.ambient_scenario(&margin.scenario_id)?;
        let loss = self.component_loss(&scenario.loss_id)?;
        let (_, junction) = scenario.junction_estimate(loss.dissipated_uw())?;
        let margin_mk = margin
            .maximum_millic
            .map(|maximum| {
                i64::from(maximum)
                    .checked_sub(junction)
                    .ok_or("thermal margin arithmetic overflow")
            })
            .transpose()?;
        let outcome = match margin_mk {
            None => "unknown_margin",
            Some(value) if value < 0 => "above_maximum",
            Some(_) => "within_maximum",
        };
        Ok(json!({
            "revision":revision,"margin_id":id,"scenario_id":margin.scenario_id,"component":loss.component,
            "junction_millic":junction,"maximum_millic":margin.maximum_millic,
            "margin_mk":margin_mk,"outcome":outcome,
        }))
    }

    pub(crate) fn has_temperature_margins(&self) -> bool {
        !self.temperature_margins.is_empty()
    }

    fn ambient_scenario(&self, id: &str) -> Result<&AmbientScenario> {
        self.ambient_scenarios
            .get(id)
            .ok_or_else(|| format!("unknown thermal ambient scenario {id:?}").into())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, loss) in &self.component_losses {
            id(name)?;
            loss.validate()?;
        }
        for (name, scenario) in &self.ambient_scenarios {
            id(name)?;
            self.component_loss(&scenario.loss_id)?;
        }
        for (chain_id, chain) in &self.resistance_chains {
            id(chain_id)?;
            chain.validate()?;
        }
        for (sink_id, heatsink) in &self.shared_heatsinks {
            id(sink_id)?;
            self.validate_heatsink(heatsink)?;
        }
        for (name, margin) in &self.temperature_margins {
            id(name)?;
            self.ambient_scenario(&margin.scenario_id)?;
        }
        Ok(())
    }
}

/// Record the input and output power of one component in microwatts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermalComponentLoss {
    id: String,
    loss: ComponentLoss,
}

impl SetThermalComponentLoss {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.loss.validate()?;
        board
            .thermal_estimates
            .component_losses
            .insert(self.id, self.loss);
        Ok(())
    }
}

/// Set ambient temperature and junction-to-ambient resistance for one component loss.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermalAmbientScenario {
    id: String,
    scenario: AmbientScenario,
}

impl SetThermalAmbientScenario {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.thermal_estimates;
        estimates.component_loss(&self.scenario.loss_id)?;
        estimates.ambient_scenarios.insert(self.id, self.scenario);
        Ok(())
    }
}

/// Record the ordered segments of a series thermal resistance chain.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermalResistanceChain {
    id: String,
    chain: ResistanceChain,
}

impl SetThermalResistanceChain {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.chain.validate()?;
        board
            .thermal_estimates
            .resistance_chains
            .insert(self.id, self.chain);
        Ok(())
    }
}

/// Associate one heatsink and its thermal resistance with several component loss records.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermalSharedHeatsink {
    id: String,
    heatsink: SharedHeatsink,
}

impl SetThermalSharedHeatsink {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.thermal_estimates;
        estimates.validate_heatsink(&self.heatsink)?;
        estimates.shared_heatsinks.insert(self.id, self.heatsink);
        Ok(())
    }
}

/// Attach an optional maximum junction temperature to a saved scenario.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetThermalTemperatureMargin {
    id: String,
    margin: TemperatureMargin,
}

impl SetThermalTemperatureMargin {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let estimates = &mut board.thermal_estimates;
        estimates.ambient_scenario(&self.margin.scenario_id)?;
        estimates.temperature_margins.insert(self.id, self.margin);
        Ok(())
    }
}
