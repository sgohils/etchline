use crate::model::{Board, Rect, Result, Side, id, size};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) height_regions: BTreeMap<String, HeightRegion>,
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
        self.height_regions.is_empty()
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
        Ok(())
    }
}
