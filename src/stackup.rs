use crate::model::{Board, Result, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stackup {
    pub(crate) copper_um: BTreeMap<String, i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopperInput {
    layer: String,
    thickness_mm: f64,
}

fn native_copper(layers: Vec<CopperInput>) -> Result<BTreeMap<String, i32>> {
    let mut copper = BTreeMap::new();
    for layer in layers {
        let amount = size(layer.thickness_mm)?;
        if copper.insert(layer.layer.clone(), amount).is_some() {
            return Err(format!("duplicate copper thickness for {}", layer.layer).into());
        }
    }
    Ok(copper)
}

pub(crate) fn set_copper(board: &mut Board, layers: Vec<CopperInput>) -> Result<()> {
    let next = Stackup {
        copper_um: native_copper(layers)?,
    };
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}

impl Stackup {
    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        let expected: Vec<_> = board.copper_layer_names().collect();
        for layer in &expected {
            let thickness = self
                .copper_um
                .get(*layer)
                .ok_or_else(|| format!("missing copper thickness for {layer}"))?;
            if !(1..=crate::model::LIMIT).contains(thickness) {
                return Err(format!("invalid copper thickness for {layer}").into());
            }
        }
        if let Some(name) = self
            .copper_um
            .keys()
            .find(|name| !expected.contains(&name.as_str()))
        {
            return Err(format!("unknown copper thickness layer {name}").into());
        }
        Ok(())
    }
}
