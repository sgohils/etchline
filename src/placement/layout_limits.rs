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
struct LengthGroup {
    id: String,
    members: Vec<String>,
    maximum_spread: measured::Length,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlacementLimits {
    edge_clearance: Option<measured::Length>,
    length_group: Option<LengthGroup>,
    differential_pair: Option<String>,
    spacing: Option<ComponentSpacing>,
    region: Option<AllowedRegion>,
}

impl PlacementLimits {
    pub(crate) fn check(
        &self,
        before: &crate::model::Board,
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
                    "measurement":{"source":"same_side_footprint_courtyards","units":"um","tolerance_um":0.0},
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
            let applied_minimum = profile.with_tessellation_margin(f64::from(minimum));
            checks.insert(
                "edge_clearance",
                json!({"component":component,"edge":edge,"minimum_um":minimum,
                "gap_um":gap,"inside":inside,"passed":inside && gap >= applied_minimum,
                "measurement":{"source":"footprint_courtyard_to_board_profile","units":"um",
                    "tolerance_um":applied_minimum-f64::from(minimum)}}),
            );
        }
        if self.differential_pair.is_some() || self.length_group.is_some() {
            let routed = super::routed_move::routed_preview(before, board, component)?;
            if let Some(id) = &self.differential_pair {
                checks.insert("differential_pair", pair_preview(before, &routed, id)?);
            }
            if let Some(group) = &self.length_group {
                checks.insert("length_group", group.review(&routed)?);
            }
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

pub(super) fn board_edge_gap(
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

fn pair_preview(
    before: &crate::model::Board,
    after: &crate::model::Board,
    id: &str,
) -> Result<Value> {
    let pair = before
        .differential_pairs
        .get(id)
        .ok_or_else(|| format!("unknown differential pair {id}"))?;
    let measure = |board: &crate::model::Board| {
        let connected = crate::ratsnest::Ratsnest::new(board);
        let complete = pair.nets.iter().all(|net| {
            let net = connected.net(net);
            net.groups.len() == 1 && net.missing_pads.is_empty()
        });
        let copper = crate::geometry::items(board);
        let member = |leg: usize| {
            copper.iter().filter(move |item| {
                item.id.starts_with("track/")
                    && item
                        .net
                        .is_some_and(|net| board.same_electrical_net(net, &pair.nets[leg]))
            })
        };
        let mut gap: Option<f64> = None;
        for first in member(0) {
            for second in member(1) {
                if first.copper.layers_overlap(&second.copper) {
                    let measured = first.copper.gap(&second.copper);
                    gap = Some(gap.map_or(measured, |prior| prior.min(measured)));
                }
            }
        }
        let lengths =
            crate::router::pair_member_lengths_um(board, pair).map(|value| value.round() as i64);
        let skew = lengths[0].abs_diff(lengths[1]);
        let passed = complete
            && gap.is_some_and(|value| value >= f64::from(pair.spacing_um) - 1e-7)
            && pair
                .max_skew_um
                .is_none_or(|limit| skew <= limit.unsigned_abs() as u64)
            && pair
                .max_length_um
                .is_none_or(|limit| lengths.into_iter().all(|length| length <= i64::from(limit)));
        json!({"lengths_um":lengths,"gap_um":gap,"skew_um":skew,"connected":complete,"passed":passed})
    };
    let baseline = measure(before);
    let candidate = measure(after);
    Ok(
        json!({"id":id,"nets":pair.nets,"before":baseline,"after":candidate,"minimum_gap_um":pair.spacing_um,
        "maximum_skew_um":pair.max_skew_um,"passed":candidate["passed"]}),
    )
}

impl LengthGroup {
    fn review(&self, board: &crate::model::Board) -> Result<Value> {
        id(&self.id)?;
        if !(2..=128).contains(&self.members.len()) {
            return Err("length group requires two to 128 routed nets".into());
        }
        let limit = self.maximum_spread.size()?;
        let resolve = board.resolved_net_names();
        let ratsnest = crate::ratsnest::Ratsnest::new(board);
        let lengths = crate::route_edit::centerline_lengths(board);
        let mut members = BTreeMap::new();
        for requested in &self.members {
            let canonical = resolve
                .get(requested)
                .ok_or_else(|| format!("unknown length group net {requested}"))?;
            if members.contains_key(canonical) {
                return Err(format!("length group already contains net {canonical}").into());
            }
            let connection = ratsnest.net(canonical);
            let mut segments = lengths
                .iter()
                .filter_map(|(net, length)| {
                    (resolve.get(*net) == Some(canonical)).then_some(*length)
                })
                .peekable();
            let length = if connection.groups.len() == 1
                && connection.missing_pads.is_empty()
                && segments.peek().is_some()
            {
                Some(segments.sum::<f64>().round() as i64)
            } else {
                None
            };
            members.insert(canonical.clone(), length);
        }
        let spread = if members.values().all(Option::is_some) {
            let mut lengths = members.values().copied().flatten();
            let first = lengths.next().expect("checked group size");
            let (low, high) = lengths.fold((first, first), |(low, high), next| {
                (low.min(next), high.max(next))
            });
            Some(high - low)
        } else {
            None
        };
        Ok(
            json!({"id":self.id,"members_um":members,"maximum_spread_um":limit,
            "spread_um":spread,"passed":spread.is_some_and(|value| value <= i64::from(limit))}),
        )
    }
}
