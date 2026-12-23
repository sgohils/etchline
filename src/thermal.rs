//! Authored steady-state thermal estimates.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThermalEstimates {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    component_losses: BTreeMap<String, ComponentLoss>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentLoss {
    component: String,
    input_uw: u64,
    output_uw: u64,
}

impl ComponentLoss {
    fn validate(&self) -> Result<()> {
        id(&self.component)?;
        if self.output_uw > self.input_uw {
            return Err("thermal loss output power exceeds input power".into());
        }
        Ok(())
    }
}

impl ThermalEstimates {
    pub(crate) fn is_empty(&self) -> bool {
        self.component_losses.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, loss) in &self.component_losses {
            id(name)?;
            loss.validate()?;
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
