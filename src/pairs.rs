use crate::model::{Board, LIMIT, Result, id, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DifferentialPair {
    pub nets: [String; 2],
    pub spacing_um: i32,
    pub width_um: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_skew_um: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferentialPairEdit {
    id: String,
    nets: [String; 2],
    spacing_mm: f64,
    width_mm: f64,
    max_length_mm: Option<f64>,
    max_skew_mm: Option<f64>,
}

impl DifferentialPairEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if board.differential_pairs.contains_key(&self.id) {
            return Err(format!("duplicate differential pair {}", self.id).into());
        }
        let pair = DifferentialPair {
            nets: self.nets,
            spacing_um: size(self.spacing_mm)?,
            width_um: size(self.width_mm)?,
            max_length_um: self.max_length_mm.map(route_length).transpose()?,
            max_skew_um: self.max_skew_mm.map(route_length).transpose()?,
        };
        let mut assigned = board
            .differential_pairs
            .values()
            .flat_map(|pair| pair.nets.iter().map(String::as_str))
            .collect();
        pair.validate(board, &mut assigned)?;
        board.differential_pairs.insert(self.id, pair);
        Ok(())
    }
}

fn route_length(mm: f64) -> Result<i32> {
    let um = mm * 1000.0;
    if !(0.0..=f64::from(i32::MAX)).contains(&um) || (um - um.round()).abs() > 1e-7 {
        return Err(
            "use a nonnegative differential-pair length in mm with micrometer precision".into(),
        );
    }
    Ok(um.round() as i32)
}

impl DifferentialPair {
    fn validate<'a>(&'a self, board: &Board, assigned: &mut BTreeSet<&'a str>) -> Result<()> {
        if !(1..=LIMIT).contains(&self.spacing_um)
            || !(1..=LIMIT).contains(&self.width_um)
            || self.max_length_um.is_some_and(|length| length <= 0)
            || self.max_skew_um.is_some_and(|skew| skew < 0)
        {
            return Err("invalid differential-pair dimensions".into());
        }
        if self.nets[0] == self.nets[1] {
            return Err("differential pair nets must be different".into());
        }
        for net in &self.nets {
            board.require_net(net)?;
            if !assigned.insert(net) {
                return Err(format!("net {net} already belongs to a differential pair").into());
            }
        }
        Ok(())
    }
}

pub(crate) fn remove(board: &mut Board, pair_id: &str) -> Result<()> {
    if board.differential_pairs.remove(pair_id).is_none() {
        return Err(format!("unknown differential pair {pair_id}").into());
    }
    Ok(())
}

impl Board {
    pub(crate) fn validate_pairs(&self) -> Result<()> {
        let mut assigned = BTreeSet::new();
        for (name, pair) in &self.differential_pairs {
            id(name)?;
            pair.validate(self, &mut assigned)
                .map_err(|error| format!("differential pair {name}: {error}"))?;
        }
        Ok(())
    }
}
