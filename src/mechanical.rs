use crate::model::{Board, Rect, Result, Side, id, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) height_regions: BTreeMap<String, HeightRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) mating_clearances: BTreeMap<String, MatingClearance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HeightRegion {
    pub side: Side,
    pub bounds: Rect,
    pub max_height_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightRegionEdit {
    id: String,
    side: Side,
    min: [f64; 2],
    max: [f64; 2],
    max_height_mm: f64,
}

impl HeightRegionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let region = HeightRegion {
            side: self.side,
            bounds: Rect::from_mm(self.min, self.max)?,
            max_height_um: size(self.max_height_mm)?,
        };
        let mut rules = board.mechanical.clone();
        rules.height_regions.insert(self.id, region);
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}

impl Rules {
    pub(crate) fn is_empty(&self) -> bool {
        self.height_regions.is_empty() && self.mating_clearances.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.height_regions.len() > 128 {
            return Err("a board supports at most 128 height regions".into());
        }
        for (name, region) in &self.height_regions {
            id(name)?;
            if !(1..=crate::model::LIMIT).contains(&region.max_height_um)
                || (0..2).any(|axis| {
                    region.bounds.min[axis] >= region.bounds.max[axis]
                        || !(-crate::model::LIMIT..=crate::model::LIMIT)
                            .contains(&region.bounds.min[axis])
                        || !(-crate::model::LIMIT..=crate::model::LIMIT)
                            .contains(&region.bounds.max[axis])
                })
            {
                return Err(format!("invalid height region {name}").into());
            }
            for (other, existing) in self
                .height_regions
                .range::<String, _>((std::ops::Bound::Excluded(name), std::ops::Bound::Unbounded))
            {
                if existing.side == region.side
                    && existing.max_height_um != region.max_height_um
                    && (0..2).all(|axis| {
                        region.bounds.min[axis] < existing.bounds.max[axis]
                            && existing.bounds.min[axis] < region.bounds.max[axis]
                    })
                {
                    return Err(format!(
                        "height regions {name} and {other} overlap with different limits"
                    )
                    .into());
                }
            }
        }
        if self.mating_clearances.len() > 128 {
            return Err("a board supports at most 128 mating clearances".into());
        }
        for (name, clearance) in &self.mating_clearances {
            id(name)?;
            id(&clearance.component)?;
            if (0..3).any(|axis| {
                clearance.min_um[axis] >= clearance.max_um[axis]
                    || !(-crate::model::LIMIT..=crate::model::LIMIT)
                        .contains(&clearance.min_um[axis])
                    || !(-crate::model::LIMIT..=crate::model::LIMIT)
                        .contains(&clearance.max_um[axis])
            }) {
                return Err(format!("invalid mating clearance {name}").into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MatingClearance {
    pub component: String,
    pub min_um: [i32; 3],
    pub max_um: [i32; 3],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatingClearanceEdit {
    id: String,
    component: String,
    min: [f64; 3],
    max: [f64; 3],
}

impl MatingClearanceEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown mating clearance component {}", self.component).into());
        }
        let native = |[x, y, z]: [f64; 3]| -> Result<[i32; 3]> {
            Ok([
                crate::model::um(x)?,
                crate::model::um(y)?,
                crate::model::um(z)?,
            ])
        };
        let mut rules = board.mechanical.clone();
        rules.mating_clearances.insert(
            self.id,
            MatingClearance {
                component: self.component,
                min_um: native(self.min)?,
                max_um: native(self.max)?,
            },
        );
        rules.validate()?;
        board.mechanical = rules;
        Ok(())
    }
}
