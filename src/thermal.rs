//! Authored steady-state thermal estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThermalEstimates {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    component_losses: BTreeMap<String, ComponentLoss>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ambient_scenarios: BTreeMap<String, AmbientScenario>,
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
        self.component_losses.is_empty()
    }

    pub(crate) fn has_ambient_scenarios(&self) -> bool {
        !self.ambient_scenarios.is_empty()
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
