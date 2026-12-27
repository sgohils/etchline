use super::pad_access;
use crate::geometry::{
    Copper, Item, KeepoutClass, LayerSet, hole_extent, intersects_keepout_class, items,
};
use crate::model::{Board, CLEARANCE, Keepout};
use crate::ratsnest::{Net, Ratsnest};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Unresolved {
    pub net: String,
    pub reason: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub locked_waypoint_blockers: Vec<LockedWaypointBlocker>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<BlockedConnection>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LockedWaypointBlocker {
    object: String,
    net: String,
    layer: String,
    waypoint_um: crate::model::Point,
    segment_um: [crate::model::Point; 2],
    minimum_clearance_um: i32,
    signed_copper_gap_nm: i64,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct BlockedConnection {
    pub groups: [Vec<String>; 2],
    pub reason: &'static str,
    pub nearby_objects: Vec<String>,
}

pub(super) fn unresolved(
    board: &Board,
    nets: &BTreeSet<String>,
    waypoint: Option<crate::model::Point>,
    reasons: &BTreeMap<String, &'static str>,
) -> Vec<Unresolved> {
    let nest = Ratsnest::new(board);
    let copper = items(board);
    let resolved_names = board.resolved_net_names();
    nets.iter()
        .filter_map(|net| {
            if !board.nets.contains_key(net) {
                return Some(Unresolved {
                    net: net.clone(),
                    reason: "stale_route",
                    locked_waypoint_blockers: Vec::new(),
                    connections: Vec::new(),
                });
            }
            let identity = resolved_names.get(net).map(String::as_str).unwrap_or(net);
            let detail = nest.net(net);
            let reason = reasons.get(net).copied().unwrap_or("pour_changed");
            let incomplete = !detail.links.is_empty()
                || !detail.missing_pads.is_empty()
                || board.stale_routes.contains(net);
            incomplete.then(|| {
                let mut finding = diagnose(board, net, identity, reason, detail, &copper);
                if let Some(point) = waypoint
                    && matches!(reason, "waypoint_blocked" | "search_limit" | "no_path")
                {
                    finding.locked_waypoint_blockers =
                        locked_waypoint_blockers(board, net, identity, point, &copper);
                }
                finding
            })
        })
        .collect()
}

fn locked_waypoint_blockers(
    board: &Board,
    net: &str,
    identity: &str,
    point: crate::model::Point,
    copper: &[Item<'_>],
) -> Vec<LockedWaypointBlocker> {
    let rules = board.net_rules(net);
    let mut unique = BTreeMap::<&str, LockedWaypointBlocker>::new();
    for item in copper {
        let Some(id) = item
            .id
            .strip_prefix("track/")
            .filter(|_| board.locked_copper.contains(&item.id))
        else {
            continue;
        };
        let (Some(track), LayerSet::Single(layer)) = (board.tracks.get(id), item.copper.layers)
        else {
            continue;
        };
        if item.net_identity.as_deref() == Some(identity)
            || rules.trace_profile.as_ref().is_some_and(|profile| {
                profile.permissible_layers
                    & crate::rules::layer_bit(layer, board.inner_copper_layers.len())
                    == 0
            })
        {
            continue;
        }
        let probe = Copper {
            a: point,
            b: point,
            land: None,
            layers: item.copper.layers,
            radius: f64::from(rules.trace_width) / 2.0,
        };
        let clearance = board.copper_clearance(Some(net), item.net);
        if !item.blocks_copper(&probe, clearance) {
            continue;
        }
        let gap_nm = (probe.gap(&item.copper) * 1000.0).round() as i64;
        let segment = [item.copper.a, item.copper.b];
        if unique
            .get(id)
            .is_none_or(|best| (gap_nm, segment) < (best.signed_copper_gap_nm, best.segment_um))
        {
            unique.insert(
                id,
                LockedWaypointBlocker {
                    object: item.id.clone(),
                    net: track.net.clone(),
                    layer: track.layer.conductor_name().into(),
                    waypoint_um: point,
                    segment_um: segment,
                    minimum_clearance_um: clearance as i32,
                    signed_copper_gap_nm: gap_nm,
                },
            );
        }
    }
    unique.into_values().collect()
}

fn diagnose(
    board: &Board,
    net: &str,
    identity: &str,
    reason: &'static str,
    detail: Net<'_>,
    copper: &[Item<'_>],
) -> Unresolved {
    let mut failure = Unresolved {
        net: net.into(),
        reason,
        locked_waypoint_blockers: Vec::new(),
        connections: Vec::new(),
    };
    let group = |pad| {
        detail
            .groups
            .iter()
            .find(|group| group.contains(&pad))
            .expect("ratsnest link has a group")
            .iter()
            .map(|&id| id.to_owned())
            .collect()
    };
    let trace_width = board.net_rules(net).trace_width;
    let access_block = |pads: &[String]| {
        let points: Vec<_> = pads
            .iter()
            .filter_map(|id| {
                Some((
                    board.pad(id).ok()?,
                    copper.iter().find(|item| item.id == *id)?,
                ))
            })
            .flat_map(|(pad, item)| {
                pad_access(pad, item, trace_width, board.inner_copper_layers.len())
            })
            .collect();
        let local = |point, side| Copper {
            a: point,
            b: point,
            land: None,
            layers: LayerSet::Single(side),
            radius: f64::from(trace_width) / 2.0,
        };
        let mut blockers = BTreeSet::new();
        let mut all_locked = !points.is_empty();
        let mut all_keepout = !points.is_empty();
        for (point, side) in points {
            let probe = local(point, side);
            let locked: Vec<_> = copper
                .iter()
                .filter(|item| {
                    board.locked_copper.contains(&item.id)
                        && item.net_identity.as_deref() != Some(identity)
                        && probe.layers_overlap(&item.copper)
                        && probe.gap(&item.copper)
                            < board.copper_clearance(Some(net), item.net) - 1e-7
                })
                .map(|item| item.id.clone())
                .collect();
            let keepouts: Vec<_> = board
                .keepouts
                .iter()
                .filter(|(_, keepout)| {
                    intersects_keepout_class(&probe, keepout, KeepoutClass::Track)
                })
                .map(|(id, _)| format!("keepout/{id}"))
                .collect();
            all_locked &= !locked.is_empty();
            all_keepout &= !keepouts.is_empty();
            blockers.extend(locked.into_iter().chain(keepouts));
        }
        let reason = if all_locked {
            "locked_copper"
        } else if all_keepout {
            "keepout"
        } else {
            "pad_access_blocked"
        };
        (reason, blockers.into_iter().collect::<Vec<_>>())
    };
    for link in detail.links {
        let corridor = Copper {
            a: link.from_um,
            b: link.to_um,
            layers: crate::geometry::LayerSet::All,
            land: None,
            radius: f64::from(board.net_rules(net).trace_width) / 2.0,
        };
        let margins =
            |keepout: &Keepout| intersects_keepout_class(&corridor, keepout, KeepoutClass::Track);
        let keepouts: Vec<_> = board
            .keepouts
            .iter()
            .filter(|(_, keepout)| margins(keepout))
            .collect();
        let barrier = board.outline.is_some_and(|outline| {
            keepouts.iter().any(|(_, keepout)| {
                let Some(rect) = keepout.rectangle() else {
                    return false;
                };
                (0..2).any(|axis| {
                    let across = 1 - axis;
                    rect.min[across] <= outline.min[across]
                        && rect.max[across] >= outline.max[across]
                        && corridor.a[axis].min(corridor.b[axis]) < rect.min[axis]
                        && corridor.a[axis].max(corridor.b[axis]) > rect.max[axis]
                })
            })
        });
        let mut nearby_objects: Vec<_> = keepouts
            .into_iter()
            .map(|(id, _)| format!("keepout/{id}"))
            .collect();
        nearby_objects.extend(
            board
                .holes
                .iter()
                .filter(|(_, hole)| corridor.gap(&hole_extent(hole)) < CLEARANCE)
                .map(|(id, _)| format!("hole/{id}")),
        );
        nearby_objects.extend(
            copper
                .iter()
                .filter(|item| {
                    item.net_identity.as_deref() != Some(identity)
                        && corridor.gap(&item.copper) < board.copper_clearance(Some(net), item.net)
                })
                .map(|item| item.id.clone()),
        );
        let groups: [Vec<String>; 2] = [group(link.from), group(link.to)];
        let reason = if barrier && matches!(reason, "search_limit" | "no_path") {
            "keepout"
        } else if reason == "pad_access_blocked" {
            let (first, a) = access_block(&groups[0]);
            let (second, b) = access_block(&groups[1]);
            nearby_objects.extend(a.into_iter().chain(b));
            if first == "locked_copper" || second == "locked_copper" {
                "locked_copper"
            } else if first == "keepout" || second == "keepout" {
                "keepout"
            } else {
                reason
            }
        } else {
            reason
        };
        nearby_objects.sort_unstable();
        nearby_objects.dedup();
        failure.connections.push(BlockedConnection {
            groups,
            reason,
            nearby_objects,
        });
    }
    for missing in detail.missing_pads {
        failure.connections.push(BlockedConnection {
            groups: [
                vec![missing.to_owned()],
                detail
                    .groups
                    .iter()
                    .flatten()
                    .map(|&pad| pad.to_owned())
                    .collect(),
            ],
            reason: "missing_board_pad",
            nearby_objects: Vec::new(),
        });
    }
    if let Some(first) = failure.connections.first()
        && failure
            .connections
            .iter()
            .all(|connection| connection.reason == first.reason)
    {
        failure.reason = first.reason;
    }
    failure
}
