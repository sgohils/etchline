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
struct ComponentSpacing {
    other: String,
    minimum: measured::Length,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlacementLimits {
    edge_clearance: Option<measured::Length>,
    spacing: Option<ComponentSpacing>,
    region: Option<AllowedRegion>,
}

impl PlacementLimits {
    pub(crate) fn check(
        &self,
        board: &crate::model::Board,
        courtyards: &Courtyards<'_>,
        component: &str,
    ) -> Result<Value> {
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
        if let Some(spacing) = &self.spacing {
            if spacing.other == component {
                return Err("component spacing requires two distinct footprints".into());
            }
            let minimum = spacing.minimum.size()?;
            let first = courtyards
                .outlines
                .get(component)
                .ok_or("moved footprint has no courtyard")?;
            let second = courtyards
                .outlines
                .get(spacing.other.as_str())
                .ok_or("spacing reference has no courtyard")?;
            let mut gap: Option<f64> = None;
            for (side, contours) in first {
                let Some(other) = second.get(side) else {
                    continue;
                };
                for a in contours {
                    for b in other {
                        let distance = contour_gap(a, b);
                        gap = Some(gap.map_or(distance, |previous| previous.min(distance)));
                    }
                }
            }
            checks.insert(
                "spacing",
                json!({
                    "component":component,"other":spacing.other,"minimum_um":minimum,
                    "gap_um":gap,"passed":gap.is_none_or(|value| value >= f64::from(minimum))
                }),
            );
        }
        if let Some(clearance) = self.edge_clearance {
            let minimum = clearance.size()?;
            let profile = super::courtyard_board_profile(board)
                .ok_or("edge clearance requires a board outline")?;
            let subject = courtyards
                .outlines
                .get(component)
                .ok_or("edge clearance requires a footprint courtyard")?;
            let (inside, gap, edge) = board_edge_gap(&profile, subject)?;
            checks.insert("edge_clearance",json!({"component":component,"edge":edge,"minimum_um":minimum,
                "gap_um":gap,"inside":inside,"passed":inside && gap >= profile.with_tessellation_margin(f64::from(minimum))}));
        }
        Ok(json!(checks))
    }
}

fn contour_gap(first: &[crate::model::Point], second: &[crate::model::Point]) -> f64 {
    use crate::profile::{contains, edges};
    if contains(first, second[0]) || contains(second, first[0]) {
        return 0.0;
    }
    edges(first)
        .flat_map(|(a, b)| {
            edges(second).map(move |(c, d)| crate::geometry::segment_distance(a, b, c, d))
        })
        .fold(f64::INFINITY, f64::min)
}

fn board_edge_gap(
    profile: &crate::profile::Profile,
    subject: &BTreeMap<crate::model::Side, Vec<Vec<crate::model::Point>>>,
) -> Result<(bool, f64, String)> {
    use crate::profile::{contains, edges};
    let boundaries = std::iter::once((profile.outer_id.clone(), &profile.outer)).chain(
        profile.cutouts.iter().enumerate().map(|(index, contour)| {
            (
                profile
                    .cutout_ids
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("cutout/{}", index + 1)),
                contour,
            )
        }),
    );

    let mut result: Option<(f64, String)> = None;
    let mut inside = true;
    for (edge, contour) in boundaries {
        let outer = edge == profile.outer_id;
        for shape in subject.values().flatten() {
            let distance = edges(shape)
                .flat_map(|(a, b)| {
                    edges(contour).map(move |(c, d)| crate::geometry::segment_distance(a, b, c, d))
                })
                .fold(f64::INFINITY, f64::min);
            inside &= distance > 0.0
                && if outer {
                    shape.iter().all(|point| contains(contour, *point))
                } else {
                    !shape.iter().any(|point| contains(contour, *point))
                        && !contains(shape, contour[0])
                };
            if result.as_ref().is_none_or(|(gap, _)| distance < *gap) {
                result = Some((distance, edge.clone()));
            }
        }
    }
    let (distance, edge) = result.ok_or("edge clearance requires a footprint contour")?;
    Ok((inside, distance, edge))
}
