use super::{Courtyards, measured};
use crate::model::{Rect, Result, id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowedRegion {
    id: String,
    min: measured::PointInput,
    max: measured::PointInput,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlacementLimits {
    region: Option<AllowedRegion>,
}

impl PlacementLimits {
    pub(crate) fn check(&self, courtyards: &Courtyards<'_>, component: &str) -> Result<Value> {
        let mut checks = BTreeMap::new();
        if let Some(region) = &self.region {
            id(&region.id)?;
            let (min, max) = (region.min.canonical()?, region.max.canonical()?);
            if min[0] >= max[0] || min[1] >= max[1] {
                return Err("placement region min must be below max on each axis".into());
            }
            let allowed = Rect { min, max };
            let bounds = *courtyards
                .bounds
                .get(component)
                .ok_or("placement region requires a resolved footprint courtyard")?;
            let region_check = super::preview_group_bounds(
                &BTreeMap::from([(component.to_owned(), bounds)]),
                [0, 0],
                allowed,
            )?;
            checks.insert(
                "region",
                json!({"id":region.id,"component":component,"bounds_um":allowed,
                "footprint_bounds_um":bounds,"passed":region_check.outside_region.is_empty()}),
            );
        }
        Ok(json!(checks))
    }
}
