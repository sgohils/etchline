mod terminals;

pub use terminals::{PairEnd, PairTerminals};

use crate::model::{Board, LIMIT, Result, id, size};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DifferentialPair {
    pub nets: [String; 2],
    pub spacing_um: i32,
    pub width_um: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_widths_um: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_clearances_um: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_skew_um: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminals: Option<PairTerminals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_breakout_um: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferentialPairEdit {
    id: String,
    nets: [String; 2],
    spacing_mm: f64,
    width_mm: f64,
    member_widths_mm: Option<[f64; 2]>,
    member_clearances_mm: Option<[f64; 2]>,
    max_length_mm: Option<f64>,
    max_skew_mm: Option<f64>,
    terminals: Option<PairTerminals>,
    max_breakout_mm: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairTerminalConflict {
    pub first_pair_id: String,
    pub second_pair_id: String,
    pub shared_contact: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairSpacingMeasurement {
    pub expected_um: f64,
    pub measured_um: f64,
    pub tolerance_um: f64,
}

impl PairSpacingMeasurement {
    pub fn validate(self) -> Result<f64> {
        if !self.expected_um.is_finite()
            || !self.measured_um.is_finite()
            || !self.tolerance_um.is_finite()
            || self.expected_um < 0.0
            || self.measured_um < 0.0
            || self.tolerance_um < 0.0
        {
            return Err("pair spacing measurement values must be finite and nonnegative".into());
        }
        let deviation = (self.measured_um - self.expected_um).abs();
        if deviation > self.tolerance_um + 1e-9 {
            return Err(format!(
                "pair spacing deviation {deviation:.3} um exceeds tolerance {:.3} um",
                self.tolerance_um
            )
            .into());
        }
        Ok(deviation)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairReferenceSample {
    pub position_um: f64,
    pub supported: [bool; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairReferenceGap {
    pub leg: usize,
    pub start_um: f64,
    pub end_um: f64,
}

pub fn pair_reference_gaps(samples: &[PairReferenceSample]) -> Result<Vec<PairReferenceGap>> {
    if samples.len() < 2
        || samples.iter().any(|sample| !sample.position_um.is_finite())
        || samples
            .windows(2)
            .any(|window| window[0].position_um >= window[1].position_um)
    {
        return Err(
            "pair reference samples must have finite, strictly increasing positions".into(),
        );
    }
    let mut gaps = Vec::new();
    for leg in 0..2 {
        let mut start = None;
        for window in samples.windows(2) {
            let unsupported = !window[0].supported[leg];
            match (start, unsupported) {
                (None, true) => start = Some(window[0].position_um),
                (Some(from), false) => {
                    gaps.push(PairReferenceGap {
                        leg,
                        start_um: from,
                        end_um: window[0].position_um,
                    });
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(start_um) = start {
            gaps.push(PairReferenceGap {
                leg,
                start_um,
                end_um: samples.last().expect("nonempty samples").position_um,
            });
        }
    }
    Ok(gaps)
}

pub fn terminal_conflicts(pairs: &BTreeMap<String, DifferentialPair>) -> Vec<PairTerminalConflict> {
    let entries = pairs.iter().collect::<Vec<_>>();
    let mut conflicts = Vec::new();
    for (index, (first_id, first)) in entries.iter().enumerate() {
        let Some(first_terminals) = &first.terminals else {
            continue;
        };
        let first_contacts = [
            &first_terminals.start.positive,
            &first_terminals.start.negative,
            &first_terminals.goal.positive,
            &first_terminals.goal.negative,
        ];
        for (second_id, second) in entries.iter().skip(index + 1) {
            let Some(second_terminals) = &second.terminals else {
                continue;
            };
            let second_contacts = [
                &second_terminals.start.positive,
                &second_terminals.start.negative,
                &second_terminals.goal.positive,
                &second_terminals.goal.negative,
            ];
            for contact in first_contacts {
                if second_contacts.contains(&contact) {
                    conflicts.push(PairTerminalConflict {
                        first_pair_id: (*first_id).clone(),
                        second_pair_id: (*second_id).clone(),
                        shared_contact: (*contact).clone(),
                    });
                }
            }
        }
    }
    conflicts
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
            member_widths_um: self
                .member_widths_mm
                .map(|values| {
                    values
                        .map(size)
                        .into_iter()
                        .collect::<Result<Vec<_>>>()
                        .map(|values| [values[0], values[1]])
                })
                .transpose()?,
            member_clearances_um: self
                .member_clearances_mm
                .map(|values| {
                    values
                        .map(|value| if value == 0.0 { Ok(0) } else { size(value) })
                        .into_iter()
                        .collect::<Result<Vec<_>>>()
                        .map(|values| [values[0], values[1]])
                })
                .transpose()?,
            max_length_um: self.max_length_mm.map(route_length).transpose()?,
            max_skew_um: self.max_skew_mm.map(route_length).transpose()?,
            terminals: self.terminals,
            max_breakout_um: self.max_breakout_mm.map(route_length).transpose()?,
        };
        let mut assigned = board
            .differential_pairs
            .values()
            .flat_map(|pair| pair.nets.iter().map(String::as_str))
            .collect();
        pair.validate(board, &mut assigned)?;
        if let Some(terminals) = &pair.terminals {
            terminals.validate(board, &pair.nets)?;
        }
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
    pub const DEFAULT_MAX_BREAKOUT_UM: i32 = 500;

    pub fn max_breakout_um(&self) -> i32 {
        self.max_breakout_um
            .unwrap_or(Self::DEFAULT_MAX_BREAKOUT_UM)
    }

    fn validate<'a>(&'a self, board: &Board, assigned: &mut BTreeSet<&'a str>) -> Result<()> {
        if !(1..=LIMIT).contains(&self.spacing_um)
            || !(1..=LIMIT).contains(&self.width_um)
            || self
                .member_widths_um
                .is_some_and(|widths| widths.iter().any(|width| !(1..=LIMIT).contains(width)))
            || self.member_clearances_um.is_some_and(|clearances| {
                clearances
                    .iter()
                    .any(|clearance| !(0..=LIMIT).contains(clearance))
            })
            || self.max_length_um.is_some_and(|length| length <= 0)
            || self.max_skew_um.is_some_and(|skew| skew < 0)
        {
            return Err("invalid differential-pair dimensions".into());
        }
        if self.max_breakout_um.is_some_and(|limit| limit < 0)
            || (self.max_breakout_um.is_some() && self.terminals.is_none())
        {
            return Err("a nonnegative breakout limit requires explicit pair terminals".into());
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
    pub(crate) fn paired_member_rule(&self, net: &str) -> Option<(i32, i32)> {
        let resolved = self.resolved_net_names();
        self.differential_pairs.values().find_map(|pair| {
            pair.nets
                .iter()
                .position(|member| {
                    if self.schematic.has_bindings() {
                        resolved.get(member) == resolved.get(net)
                    } else {
                        member == net
                    }
                })
                .map(|index| {
                    (
                        pair.member_widths_um
                            .map_or(pair.width_um, |widths| widths[index]),
                        pair.member_clearances_um
                            .map_or(0, |clearances| clearances[index]),
                    )
                })
        })
    }

    pub(crate) fn paired_width(&self, net: &str) -> Option<i32> {
        if !self.schematic.has_bindings() {
            return self
                .differential_pairs
                .values()
                .find(|pair| pair.nets.iter().any(|member| member == net))
                .map(|pair| {
                    pair.nets
                        .iter()
                        .position(|member| member == net)
                        .and_then(|index| pair.member_widths_um.map(|widths| widths[index]))
                        .unwrap_or(pair.width_um)
                });
        }
        self.paired_width_resolved(net, &self.resolved_net_names())
    }

    pub(crate) fn paired_width_resolved(
        &self,
        net: &str,
        resolved: &std::collections::BTreeMap<String, String>,
    ) -> Option<i32> {
        self.differential_pairs
            .values()
            .find(|pair| {
                pair.nets
                    .iter()
                    .any(|member| resolved.get(member) == resolved.get(net))
            })
            .map(|pair| {
                pair.nets
                    .iter()
                    .position(|member| resolved.get(member) == resolved.get(net))
                    .and_then(|index| pair.member_widths_um.map(|widths| widths[index]))
                    .unwrap_or(pair.width_um)
            })
    }

    pub(crate) fn paired_spacing(&self, first: &str, second: &str) -> Option<(&str, i32)> {
        if !self.schematic.has_bindings() {
            return self.differential_pairs.iter().find_map(|(id, pair)| {
                ((pair.nets[0] == first && pair.nets[1] == second)
                    || (pair.nets[0] == second && pair.nets[1] == first))
                    .then_some((id.as_str(), pair.spacing_um))
            });
        }
        self.paired_spacing_resolved(first, second, &self.resolved_net_names())
    }

    pub(crate) fn paired_spacing_resolved(
        &self,
        first: &str,
        second: &str,
        resolved: &std::collections::BTreeMap<String, String>,
    ) -> Option<(&str, i32)> {
        self.differential_pairs.iter().find_map(|(id, pair)| {
            ((resolved.get(&pair.nets[0]) == resolved.get(first)
                && resolved.get(&pair.nets[1]) == resolved.get(second))
                || (resolved.get(&pair.nets[0]) == resolved.get(second)
                    && resolved.get(&pair.nets[1]) == resolved.get(first)))
            .then_some((id.as_str(), pair.spacing_um))
        })
    }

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

pub(crate) fn length_breakdown(board: &Board) -> serde_json::Value {
    use serde_json::json;
    use std::collections::BTreeMap;

    let resolved = board.resolved_net_names();
    let thickness = f64::from(board.thickness_um());
    let count = board.inner_copper_layers.len() + 2;
    let breakdown: BTreeMap<_, _> = board
        .differential_pairs
        .iter()
        .map(|(id, pair)| {
            let result: BTreeMap<_, _> = pair
                .nets
                .iter()
                .map(|net| {
                    let planar = board
                        .tracks
                        .values()
                        .filter(|track| resolved.get(&track.net) == resolved.get(net))
                        .map(crate::model::Track::centerline_length_um)
                        .sum::<f64>();
                    let vias: BTreeMap<_, _> = board
                        .vias
                        .iter()
                        .filter(|(_, via)| resolved.get(&via.net) == resolved.get(net))
                        .map(|(via_id, via)| {
                            let depth = board.via_barrel_depth_um(via.span.as_ref()).map_or_else(
                                || {
                                    via.span
                                        .as_ref()
                                        .and_then(|span| {
                                            span.indices(&board.inner_copper_layers).ok()
                                        })
                                        .map_or(thickness, |(lo, hi)| {
                                            thickness * (hi - lo) as f64 / (count - 1) as f64
                                        })
                                        .round() as i64
                                },
                                i64::from,
                            );
                            (format!("via/{via_id}"), depth)
                        })
                        .collect();
                    (
                        net,
                        json!({
                            "planar_track_length_um":planar.round() as i64,
                            "estimated_via_barrel_depth_um":vias.values().sum::<i64>(),
                            "via_barrel_depths_um":vias,
                        }),
                    )
                })
                .collect();
            (id, result)
        })
        .collect();
    json!(breakdown)
}

pub(crate) fn drc_issues(
    board: &Board,
    items: &[crate::geometry::Item<'_>],
    connectivity: &crate::geometry::Connectivity,
) -> Vec<crate::geometry::Issue> {
    let resolved_names = board.resolved_net_names();
    let mut track_items = std::collections::BTreeMap::<&str, Vec<usize>>::new();
    for (index, item) in items.iter().enumerate() {
        if let Some(track_id) = item.id.strip_prefix("track/") {
            track_items.entry(track_id).or_default().push(index);
        }
    }
    let mut issues = Vec::new();
    for (id, pair) in &board.differential_pairs {
        if let Some(terminals) = &pair.terminals {
            issues.extend(terminals.stale_issues(board, id, &pair.nets));
        }
        for net in &pair.nets {
            for (track_id, track) in board
                .tracks
                .iter()
                .filter(|(_, track)| resolved_names.get(&track.net) == resolved_names.get(net))
            {
                if track.minimum_width() < pair.width_um {
                    issues.push(crate::geometry::Issue {
                        code: "differential_pair_width",
                        net: Some(net.clone()),
                        items: vec![format!("pair/{id}"), format!("track/{track_id}")],
                        at_um: None,
                        side: track.layer.face(),
                        layer: match &track.layer {
                            crate::model::TrackLayer::Inner { layer } => Some(layer.clone()),
                            crate::model::TrackLayer::Outer { .. } => None,
                        },
                        reason: None,
                        actual_um: Some(i64::from(track.minimum_width())),
                        limit_um: Some(i64::from(pair.width_um)),
                    });
                }
            }
        }
        if pair.nets.iter().any(|net| board.stale_routes.contains(net)) {
            continue;
        }
        let mut lengths = [0.0f64; 2];
        let mut tracks = [Vec::new(), Vec::new()];
        let mut endpoint_degrees = [
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::new(),
        ];
        let mut detached_tracks = [Vec::new(), Vec::new()];
        let mut junction_tracks = [BTreeSet::new(), BTreeSet::new()];
        let mut complete = true;
        for (leg, net) in pair.nets.iter().enumerate() {
            let pads = board.resolved_net_endpoints(net);
            if pads.is_empty() {
                complete = false;
                break;
            }
            if board.unavailable_pads(&pads).next().is_some() {
                complete = false;
                break;
            }
            let pad_groups = connectivity.pad_groups(items, &pads);
            if pad_groups.len() != 1 {
                complete = false;
                break;
            }
            let connected_root = *pad_groups.keys().next().expect("one pad group");
            let leg_tracks: Vec<_> = board
                .tracks
                .iter()
                .filter(|(_, track)| resolved_names.get(&track.net) == resolved_names.get(net))
                .collect();
            for (track_index, (track_id, track)) in leg_tracks.iter().enumerate() {
                let item_id = format!("track/{track_id}");
                if track_items.get(track_id.as_str()).is_some_and(|indices| {
                    indices
                        .iter()
                        .any(|&index| connectivity.root(index) != connected_root)
                }) {
                    detached_tracks[leg].push(item_id.clone());
                }
                let layer = match &track.layer {
                    crate::model::TrackLayer::Outer {
                        side: crate::model::Side::Top,
                    } => 0,
                    crate::model::TrackLayer::Outer {
                        side: crate::model::Side::Bottom,
                    } => board.inner_copper_layers.len() + 1,
                    crate::model::TrackLayer::Inner { layer } => board
                        .inner_copper_layers
                        .iter()
                        .position(|name| name == layer)
                        .map_or(0, |index| index + 1),
                };
                for point in [track.a, track.b] {
                    *endpoint_degrees[leg]
                        .entry((layer, point))
                        .or_insert(0usize) += 1;
                    for (other_index, (other_id, other)) in leg_tracks.iter().enumerate() {
                        if track_index != other_index
                            && track.layer == other.layer
                            && track_has_interior_point(other, point)
                        {
                            junction_tracks[leg].insert(item_id.clone());
                            junction_tracks[leg].insert(format!("track/{other_id}"));
                        }
                    }
                }
                lengths[leg] += track.centerline_length_um();
                tracks[leg].push(item_id);
            }
            if tracks[leg].is_empty() {
                complete = false;
                break;
            }
        }
        let ambiguous: Vec<_> = pair
            .nets
            .iter()
            .enumerate()
            .filter_map(|(leg, net)| {
                let branched = !junction_tracks[leg].is_empty()
                    || endpoint_degrees[leg].values().any(|degree| *degree > 2);
                let via_branch = board
                    .vias
                    .values()
                    .filter(|via| resolved_names.get(&via.net) == resolved_names.get(net))
                    .any(|via| {
                        let Some((from, to)) = via.span.as_ref().map_or_else(
                            || Some((0, board.inner_copper_layers.len() + 1)),
                            |span| span.indices(&board.inner_copper_layers).ok(),
                        ) else {
                            return false;
                        };
                        endpoint_degrees[leg]
                            .iter()
                            .filter(|((layer, endpoint), _)| {
                                *endpoint == via.at && (from..=to).contains(layer)
                            })
                            .map(|(_, degree)| degree)
                            .sum::<usize>()
                            > 2
                    });
                if !detached_tracks[leg].is_empty() {
                    Some((leg, net, "detached_track_graph"))
                } else if branched || via_branch {
                    Some((leg, net, "branched_track_graph"))
                } else {
                    None
                }
            })
            .collect();
        if !ambiguous.is_empty() {
            for (leg, net, reason) in ambiguous {
                issues.push(crate::geometry::Issue {
                    code: "differential_pair_route_ambiguous",
                    net: Some(net.clone()),
                    items: std::iter::once(format!("pair/{id}"))
                        .chain(if reason == "detached_track_graph" {
                            detached_tracks[leg].clone()
                        } else {
                            tracks[leg].clone()
                        })
                        .collect(),
                    at_um: None,
                    side: None,
                    layer: None,
                    reason: Some(reason),
                    actual_um: None,
                    limit_um: None,
                });
            }
            continue;
        }
        if !complete {
            continue;
        }
        let lengths = [lengths[0].round() as i64, lengths[1].round() as i64];
        let all_tracks: Vec<_> = tracks.into_iter().flatten().collect();
        for (code, actual, limit) in [
            (
                "differential_pair_max_length",
                lengths[0].max(lengths[1]),
                pair.max_length_um.map(i64::from),
            ),
            (
                "differential_pair_skew",
                (lengths[0] - lengths[1]).abs(),
                pair.max_skew_um.map(i64::from),
            ),
        ] {
            if let Some(limit) = limit.filter(|limit| actual > *limit) {
                issues.push(crate::geometry::Issue {
                    code,
                    net: None,
                    items: std::iter::once(format!("pair/{id}"))
                        .chain(all_tracks.iter().cloned())
                        .collect(),
                    at_um: None,
                    side: None,
                    layer: None,
                    reason: None,
                    actual_um: Some(actual),
                    limit_um: Some(limit),
                });
            }
        }
    }
    issues
}

fn track_has_interior_point(track: &crate::model::Track, point: crate::model::Point) -> bool {
    if point == track.a || point == track.b {
        return false;
    }
    if let Some(arc) = &track.arc {
        return crate::profile::circular_arc(track.a, arc.mid, track.b)
            .is_ok_and(|circle| circle.contains_interior_point(point));
    }
    let [ax, ay] = track.a;
    let [bx, by] = track.b;
    let [px, py] = point;
    let ab = [
        i128::from(bx) - i128::from(ax),
        i128::from(by) - i128::from(ay),
    ];
    let ap = [
        i128::from(px) - i128::from(ax),
        i128::from(py) - i128::from(ay),
    ];
    let cross = ab[0] * ap[1] - ab[1] * ap[0];
    let projection = ab[0] * ap[0] + ab[1] * ap[1];
    let length_squared = ab[0] * ab[0] + ab[1] * ab[1];
    cross == 0 && projection > 0 && projection < length_squared
}
