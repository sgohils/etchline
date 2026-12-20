use crate::model::{Board, Result, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stackup {
    pub(crate) copper_um: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) dielectrics: Vec<Dielectric>,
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
        dielectrics: board
            .physical_stackup
            .as_ref()
            .map_or_else(Vec::new, |stack| stack.dielectrics.clone()),
    };
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}

impl Stackup {
    pub(crate) fn validate_total(&self, requested: i32) -> Result<()> {
        if self.dielectrics.is_empty() {
            return Ok(());
        }
        let total = self
            .copper_um
            .values()
            .map(|&value| i64::from(value))
            .chain(
                self.dielectrics
                    .iter()
                    .map(|interval| i64::from(interval.thickness_um)),
            )
            .sum::<i64>();
        if total != i64::from(requested) {
            return Err(format!("physical stackup totals {total} um against board thickness {requested} um (difference {:+} um)",
                total-i64::from(requested)).into());
        }
        Ok(())
    }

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
        if !self.dielectrics.is_empty() {
            validate_intervals(&expected, &self.dielectrics)?;
            self.validate_total(board.thickness_um())?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dielectric {
    pub(crate) upper: String,
    pub(crate) lower: String,
    pub(crate) thickness_um: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) material: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DielectricInput {
    upper: String,
    lower: String,
    thickness_mm: f64,
    material: Option<String>,
}

fn native_intervals(intervals: Vec<DielectricInput>) -> Result<Vec<Dielectric>> {
    intervals
        .into_iter()
        .map(|input| {
            Ok(Dielectric {
                upper: input.upper,
                lower: input.lower,
                thickness_um: size(input.thickness_mm)?,
                material: input.material,
            })
        })
        .collect()
}

fn validate_intervals(layers: &[&str], dielectrics: &[Dielectric]) -> Result<()> {
    if dielectrics.len() + 1 != layers.len() {
        return Err(format!(
            "stackup needs exactly {} dielectric intervals",
            layers.len() - 1
        )
        .into());
    }
    for (adjacent, interval) in layers.windows(2).zip(dielectrics) {
        if (interval.upper.as_str(), interval.lower.as_str()) != (adjacent[0], adjacent[1]) {
            return Err(format!(
                "expected dielectric interval from {} to {}",
                adjacent[0], adjacent[1]
            )
            .into());
        }
        if let Some(material) = &interval.material
            && (material.trim().is_empty()
                || material.len() > 128
                || material.chars().any(char::is_control))
        {
            return Err("dielectric material must contain printable text up to 128 bytes".into());
        }
        if !(1..=crate::model::LIMIT).contains(&interval.thickness_um) {
            return Err(format!(
                "invalid dielectric thickness from {} to {}",
                interval.upper, interval.lower
            )
            .into());
        }
    }
    Ok(())
}

pub(crate) fn set_dielectrics(board: &mut Board, intervals: Vec<DielectricInput>) -> Result<()> {
    let mut next = board
        .physical_stackup
        .clone()
        .ok_or("define copper thicknesses before dielectric intervals")?;
    next.dielectrics = native_intervals(intervals)?;
    let layers: Vec<_> = board.copper_layer_names().collect();
    validate_intervals(&layers, &next.dielectrics)?;
    next.validate(board)?;
    board.physical_stackup = Some(next);
    Ok(())
}
