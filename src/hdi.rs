//! Authored sequential lamination data for high-density interconnect review.

use crate::model::{Board, Result, ViaSpan, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct HdiConstruction {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lamination_plans: BTreeMap<String, LaminationPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaminationPlan {
    stages: Vec<LaminationStage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaminationStage {
    id: String,
    present_layers: BTreeSet<String>,
    buried_spans: BTreeMap<String, ViaSpan>,
}

impl LaminationPlan {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=64).contains(&self.stages.len()) {
            return Err("a lamination plan requires 1 to 64 ordered stages".into());
        }
        let layers: BTreeSet<_> = board.copper_layer_names().collect();
        let mut ids = BTreeSet::new();
        let mut previous: Option<&LaminationStage> = None;
        for stage in &self.stages {
            id(&stage.id)?;
            if !ids.insert(&stage.id) || stage.present_layers.is_empty() {
                return Err("lamination stages require unique IDs and at least one layer".into());
            }
            if previous
                .is_some_and(|earlier| !earlier.present_layers.is_subset(&stage.present_layers))
            {
                return Err(format!(
                    "lamination stage {:?} removes a previously present layer",
                    stage.id
                )
                .into());
            }
            for layer in &stage.present_layers {
                if !layers.contains(layer.as_str()) {
                    return Err(format!("unknown lamination layer {layer:?}").into());
                }
            }
            for (name, span) in &stage.buried_spans {
                id(name)?;
                span.indices(&board.inner_copper_layers)?;
                if !stage.present_layers.contains(&span.from)
                    || !stage.present_layers.contains(&span.to)
                {
                    return Err(format!(
                        "buried span {name:?} uses a layer absent from stage {:?}",
                        stage.id
                    )
                    .into());
                }
            }
            previous = Some(stage);
        }
        Ok(())
    }
}

impl HdiConstruction {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_lamination_plans()
    }

    pub(crate) fn has_lamination_plans(&self) -> bool {
        !self.lamination_plans.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, plan) in &self.lamination_plans {
            id(name)?;
            plan.validate(board)?;
        }
        Ok(())
    }
}

/// Save sequential stages of present copper layers and named buried spans.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiLaminationPlan {
    id: String,
    plan: LaminationPlan,
}

impl SetHdiLaminationPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(board)?;
        board
            .hdi_construction
            .lamination_plans
            .insert(self.id, self.plan);
        Ok(())
    }
}
