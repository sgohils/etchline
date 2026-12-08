use crate::copper_lock::DetachedPad;
use crate::geometry::Issue;
use crate::model::{Board, Component, Point, Rect, Result, Side, placed_point, point};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub(crate) id: String,
    at: [f64; 2],
    rotation: i16,
    side: Side,
}

#[derive(Debug, Serialize)]
pub(crate) struct LockedMove(pub Vec<DetachedPad>);

impl std::fmt::Display for LockedMove {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(
            "move would detach pads from locked copper; unlock the affected objects before moving",
        )
    }
}

impl std::error::Error for LockedMove {}

pub(crate) fn candidate(
    board: &Board,
    movement: &Move,
) -> Result<(Board, BTreeSet<String>, Vec<DetachedPad>)> {
    let old = board
        .components
        .get(&movement.id)
        .ok_or_else(|| format!("unknown placed component {}", movement.id))?;
    let at = point(movement.at)?;
    let rotation = movement.rotation;
    let side = movement.side;
    if ![0, 90, 180, 270].contains(&rotation) {
        return Err("rotation must be 0, 90, 180 or 270 degrees".into());
    }
    let mut after = board.clone();
    let component = after
        .components
        .get_mut(&movement.id)
        .expect("component cloned");
    let transform = |p: Point| {
        let delta = [p[0] - old.at[0], p[1] - old.at[1]];
        let mut local = placed_point(delta, [0, 0], (360 - old.rotation) % 360, Side::Top);
        if old.side == Side::Bottom {
            local[0] = -local[0];
        }
        placed_point(local, at, rotation, side)
    };
    let transform_side = |item: Side| if old.side == side { item } else { item.other() };
    component.at = at;
    component.rotation = rotation;
    component.side = side;
    for pad in component.pads.values_mut() {
        pad.a = transform(pad.a);
        pad.b = transform(pad.b);
        pad.side = transform_side(pad.side);
        if let Some(slot) = &mut pad.slot {
            slot.center = transform(slot.center);
            slot.rotation_mdeg = crate::pad_geometry::moved_angle(
                slot.rotation_mdeg,
                old.rotation,
                old.side,
                rotation,
                side,
            );
        }
        if let Some(shape) = &mut pad.shape {
            shape.rotation_mdeg = crate::pad_geometry::moved_angle(
                shape.rotation_mdeg,
                old.rotation,
                old.side,
                rotation,
                side,
            );
        }
    }
    let hole_prefix = format!("{}.hole.", movement.id);
    for (id, hole) in &mut after.holes {
        if id.starts_with(&hole_prefix) {
            hole.at = transform(hole.at);
        }
    }
    let silk_prefix = format!("{}.silk.", movement.id);
    for (id, line) in &mut after.silk {
        if id.starts_with(&silk_prefix) {
            line.a = transform(line.a);
            line.b = transform(line.b);
            line.side = transform_side(line.side);
        }
    }
    let affected: BTreeSet<_> = board
        .nets
        .iter()
        .filter_map(|(net, pads)| {
            pads.iter()
                .any(|pad| {
                    pad.split_once('.').is_some_and(|(id, pin)| {
                        id == movement.id && old.pads.get(pin) != component.pads.get(pin)
                    })
                })
                .then_some(net.clone())
        })
        .collect();
    for net in &affected {
        after.mark_route_stale(net);
    }
    let detached = crate::copper_lock::detached(board, &after);
    Ok((after, affected, detached))
}

pub(crate) fn apply(board: &mut Board, movement: &Move) -> Result<()> {
    let (after, _, detached) = candidate(board, movement)?;
    if !detached.is_empty() {
        return Err(LockedMove(detached).into());
    }
    *board = after;
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct Courtyards<'a> {
    pub bounds: BTreeMap<&'a str, Rect>,
    pub missing: Vec<&'a str>,
    pub issues: Vec<Issue>,
}

pub(crate) fn courtyards(board: &Board) -> Courtyards<'_> {
    let mut result = Courtyards {
        bounds: BTreeMap::new(),
        missing: Vec::new(),
        issues: Vec::new(),
    };
    for (id, component) in &board.components {
        let rect = board
            .footprint(
                &component.part,
                component.library_revision,
                crate::parts::get,
            )
            .ok()
            .and_then(|part| part.geometry.courtyard);
        let Some(rect) = rect else {
            result.missing.push(id);
            continue;
        };
        let rect = transform_rect(rect, component);
        let outside_profile = board.profile.as_ref().is_some_and(|profile| {
            let [x, y] = rect.min;
            let [right, bottom] = rect.max;
            let corners = [rect.min, [right, y], rect.max, [x, bottom]];
            !profile.contains(rect.min)
                || profile
                    .contours()
                    .flat_map(crate::profile::edges)
                    .any(|(a, b)| {
                        (0..2).all(|i| (rect.min[i]..=rect.max[i]).contains(&a[i]))
                            || crate::profile::edges(&corners)
                                .any(|(c, d)| crate::profile::intersects(a, b, c, d))
                    })
        });
        if board.outline.is_some_and(|outline| {
            (0..2).any(|axis| {
                rect.min[axis] < outline.min[axis] || rect.max[axis] > outline.max[axis]
            })
        }) || outside_profile
        {
            result.issues.push(issue(
                "courtyard_board_edge",
                vec![id.clone()],
                component.side,
            ));
        }
        for (&other, previous) in &result.bounds {
            if board.components[other].side == component.side
                && (0..2).all(|axis| {
                    rect.min[axis] < previous.max[axis] && previous.min[axis] < rect.max[axis]
                })
            {
                result.issues.push(issue(
                    "courtyard_overlap",
                    vec![other.into(), id.clone()],
                    component.side,
                ));
            }
        }
        result.bounds.insert(id, rect);
    }
    result
}

fn transform_rect(rect: Rect, component: &Component) -> Rect {
    let transform = |p| placed_point(p, component.at, component.rotation, component.side);
    let (a, b) = (transform(rect.min), transform(rect.max));
    Rect {
        min: std::array::from_fn(|axis| a[axis].min(b[axis])),
        max: std::array::from_fn(|axis| a[axis].max(b[axis])),
    }
}

fn issue(code: &'static str, items: Vec<String>, side: Side) -> Issue {
    Issue {
        code,
        net: None,
        items,
        at_um: None,
        side: Some(side),
        reason: None,
    }
}

#[derive(Eq, PartialEq, Serialize)]
struct Position<'a> {
    part: &'a str,
    library_revision: u32,
    at_um: Point,
    rotation: i16,
    side: Side,
}

impl<'a> From<&'a Component> for Position<'a> {
    fn from(component: &'a Component) -> Self {
        Self {
            part: &component.part,
            library_revision: component.library_revision,
            at_um: component.at,
            rotation: component.rotation,
            side: component.side,
        }
    }
}

pub(crate) fn moves<'a>(
    before: &'a Board,
    after: &'a Board,
) -> BTreeMap<&'a str, serde_json::Value> {
    let ids: BTreeSet<_> = before
        .components
        .keys()
        .chain(after.components.keys())
        .collect();
    ids.into_iter()
        .filter_map(|id| {
            let from = before.components.get(id).map(Position::from);
            let to = after.components.get(id).map(Position::from);
            (from != to).then(|| (id.as_str(), serde_json::json!({"before":from,"after":to})))
        })
        .collect()
}

pub(crate) fn estimate_delta(
    before: &BTreeMap<&str, crate::ratsnest::Net<'_>>,
    after: &BTreeMap<&str, crate::ratsnest::Net<'_>>,
) -> BTreeMap<String, serde_json::Value> {
    let ids: BTreeSet<_> = before.keys().chain(after.keys()).copied().collect();
    ids.into_iter()
        .map(|id| {
            let summary = |net: Option<&crate::ratsnest::Net<'_>>| {
                net.map(|net| {
                    serde_json::json!({
                        "connections":net.links.len(), "missing_pads":net.missing_pads.len(),
                        "estimated_placement_um":net.estimated_placement_um,
                        "estimated_remaining_um":net.estimated_remaining_um
                    })
                })
            };
            let old = before.get(id);
            let new = after.get(id);
            let delta = |measure: fn(&crate::ratsnest::Net<'_>) -> u64| {
                new.zip(old)
                    .map(|(b, a)| measure(b) as i64 - measure(a) as i64)
            };
            (
                id.into(),
                serde_json::json!({
                    "before":summary(old),"after":summary(new),
                    "placement_delta_um":delta(|net| net.estimated_placement_um),
                    "remaining_delta_um":delta(|net| net.estimated_remaining_um)
                }),
            )
        })
        .collect()
}

pub(crate) fn trial(board: &Board) -> Result<serde_json::Value> {
    let mut copy = board.clone();
    let nets: BTreeSet<_> = copy.nets.keys().cloned().collect();
    let (unresolved, _) = crate::router::reroute(&mut copy, nets)?;
    let remaining = crate::ratsnest::Ratsnest::new(&copy);
    let net_details = remaining.nets();
    let mut added = BTreeMap::<&str, (usize, usize)>::new();
    for (id, track) in &copy.tracks {
        if !copy.locked_copper.contains(&format!("track/{id}"))
            && copy.nets.contains_key(&track.net)
        {
            added.entry(&track.net).or_default().0 += 1;
        }
    }
    for (id, via) in &copy.vias {
        if !copy.locked_copper.contains(&format!("via/{id}")) && copy.nets.contains_key(&via.net) {
            added.entry(&via.net).or_default().1 += 1;
        }
    }
    let routed: Vec<_> = added
        .keys()
        .copied()
        .filter(|net| {
            net_details[*net].links.is_empty() && net_details[*net].missing_pads.is_empty()
        })
        .collect();
    let via_count: usize = added.values().map(|(_, vias)| vias).sum();
    Ok(serde_json::json!({
        "routed_nets":routed,"added_vias":via_count,"unresolved":unresolved,
        "remaining":crate::ratsnest::metrics(&net_details),
        "added_by_net":added.into_iter().map(|(id,(tracks,vias))|
            (id,serde_json::json!({"tracks":tracks,"vias":vias}))).collect::<BTreeMap<_,_>>()
    }))
}
