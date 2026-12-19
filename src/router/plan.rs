use super::{
    Budget, RETRY_LIMIT, RETRY_NETS, RETRY_NODES, RETRY_TRIAL_NODES, SEARCH_LIMIT, SEARCH_PAIRS,
};
use crate::geometry::items;
use crate::model::{Board, Point, Rect, Result};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::diagnostics::{Unresolved, unresolved};

#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub nodes: usize,
    pub retry: bool,
    pub manual: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            nodes: SEARCH_LIMIT,
            retry: true,
            manual: false,
        }
    }
}

impl Options {
    pub(crate) fn parse(command: &str) -> Result<(String, Self)> {
        let mut options = Self::default();
        let mut selector = Vec::new();
        let mut words = command.split_whitespace();
        while let Some(word) = words.next() {
            match word {
                "--no-retry" => options.retry = false,
                "--allow-manual" => options.manual = true,
                "--search-nodes" => {
                    options.nodes = words.next().ok_or("expected --search-nodes N")?.parse()?;
                    if !(1..=SEARCH_LIMIT).contains(&options.nodes) {
                        return Err(
                            format!("search nodes must be between 1 and {SEARCH_LIMIT}").into()
                        );
                    }
                }
                _ => selector.push(word),
            }
        }
        Ok((selector.join(" "), options))
    }

    pub(crate) fn limits(self) -> serde_json::Value {
        serde_json::json!({"nodes_per_search":self.nodes,
            "searched_pairs_per_connection":SEARCH_PAIRS,
            "retry_trials":if self.retry { RETRY_LIMIT } else { 0 },
            "retry_nodes_per_trial":if self.retry { RETRY_TRIAL_NODES } else { 0 },
            "retry_total_nodes":if self.retry { RETRY_NODES } else { 0 }})
    }
}

#[derive(Default, Serialize)]
pub(crate) struct RetryStats {
    pub attempted: usize,
    accepted: usize,
    exhausted: bool,
    nodes_visited: usize,
    #[serde(skip)]
    pub trials: Vec<Trial>,
}

#[derive(Serialize)]
pub(crate) struct Trial {
    net: String,
    ripped_up: Vec<String>,
    nodes_visited: usize,
    remaining_before: usize,
    remaining_after: Option<usize>,
    outcome: &'static str,
}

type Run = (
    Vec<Unresolved>,
    Vec<crate::copper_lock::ClearReport>,
    RetryStats,
);

pub(crate) fn run(board: &mut Board, command: &str, options: Options) -> Result<Run> {
    if !board.inner_copper_layers.is_empty() {
        return Err("automatic routing does not support configured inner copper layers".into());
    }
    let outline = board.outline.ok_or("routing requires an outline")?;
    let mut words = command.split_whitespace();
    let rerouting = words.next() == Some("reroute");
    let (nets, waypoint): (BTreeSet<_>, _) = if rerouting {
        let nets = words.collect::<BTreeSet<_>>();
        if nets.is_empty() {
            return Err("expected reroute NET [NET ...] or reroute --all".into());
        }
        if nets == BTreeSet::from(["--all"]) {
            (board.nets.keys().cloned().collect(), None)
        } else {
            for net in &nets {
                board.require_net(net)?;
            }
            (nets.into_iter().map(str::to_owned).collect(), None)
        }
    } else {
        let (net, waypoint) = super::parse(command)?;
        let nets = match net {
            Some(net) => {
                if !board.stale_routes.contains(net) {
                    board.require_net(net)?;
                }
                BTreeSet::from([net.to_owned()])
            }
            None => board
                .nets
                .keys()
                .chain(&board.stale_routes)
                .cloned()
                .collect(),
        };
        (nets, waypoint)
    };
    let dense = nets.len() > 24;
    let budget = Budget::new(options.nodes, usize::MAX, dense);
    let order = if dense {
        dense_order(board, &nets)
    } else {
        nets.iter().collect()
    };
    let mut reasons = route_selected(board, outline, order, waypoint, rerouting, &budget);
    let mut cleared = Vec::new();
    if rerouting {
        for net in &nets {
            if board.stale_routes.contains(net) {
                let mut trial = board.clone();
                let report =
                    crate::copper_lock::clear_for_route(&mut trial, net.clone(), options.manual)?;
                let tried = route_selected(&mut trial, outline, [net], None, true, &budget);
                let (links, complete) = quality(board);
                let (trial_links, trial_complete) = quality(&trial);
                if tried.is_empty()
                    && trial_complete.contains(net)
                    && trial_links <= links
                    && complete.is_subset(&trial_complete)
                    && physical_issues(&trial).is_subset(&physical_issues(board))
                {
                    *board = trial;
                    reasons.remove(net);
                    cleared.push(report);
                    continue;
                }
                reasons.extend(tried);
            }
            cleared.push(crate::copper_lock::ClearReport {
                net: net.clone(),
                retained: board
                    .tracks
                    .iter()
                    .filter(|(_, track)| &track.net == net)
                    .map(|(id, _)| format!("track/{id}"))
                    .chain(
                        board
                            .vias
                            .iter()
                            .filter(|(_, via)| &via.net == net)
                            .map(|(id, _)| format!("via/{id}")),
                    )
                    .collect(),
            });
        }
    }
    let mut failures = unresolved(board, &nets, &reasons);
    let mut stats = RetryStats::default();
    if options.retry && waypoint.is_none() && !failures.is_empty() {
        let mut stable = quality(board);
        let mut targets: Vec<_> = failures
            .iter()
            .filter(|failure| {
                matches!(
                    failure.reason,
                    "search_limit" | "no_path" | "pad_access_blocked" | "pour_changed"
                )
            })
            .map(|failure| (failure.connections.len(), failure.net.clone()))
            .collect();
        targets.sort_unstable();
        let mut stable_issues = physical_issues(board);
        for (_, net) in targets.iter().take(RETRY_LIMIT) {
            let Some(failure) = failures.iter().find(|failure| failure.net == *net) else {
                continue;
            };
            let neighbors = retry_neighbors(board, failure, options.manual);
            let mut trial = board.clone();
            for affected in &neighbors {
                crate::copper_lock::clear_for_route(&mut trial, affected.clone(), options.manual)?;
            }
            stats.attempted += 1;
            let retry_budget = Budget::new(options.nodes, RETRY_TRIAL_NODES, dense);
            let order = std::iter::once(net).chain(&neighbors);
            let tried = route_selected(&mut trial, outline, order, None, true, &retry_budget);
            let visited = RETRY_TRIAL_NODES - retry_budget.remaining.get();
            stats.nodes_visited += visited;
            let mut record = Trial {
                net: net.clone(),
                ripped_up: neighbors.clone(),
                nodes_visited: visited,
                remaining_before: stable.0,
                remaining_after: None,
                outcome: "budget_exhausted",
            };
            if retry_budget.remaining.get() == 0 {
                stats.exhausted = true;
                stats.trials.push(record);
                continue;
            }
            let score = quality(&trial);
            let trial_issues = physical_issues(&trial);
            record.remaining_after = Some(score.0);
            record.outcome = if !stable.1.is_subset(&score.1) {
                "disconnects_complete_net"
            } else if !trial_issues.is_subset(&stable_issues) {
                "new_drc_findings"
            } else if score.0 >= stable.0 {
                "no_connectivity_gain"
            } else {
                "accepted"
            };
            let accepted = record.outcome == "accepted";
            stats.trials.push(record);
            if accepted {
                *board = trial;
                stable = score;
                stable_issues = trial_issues;
                stats.accepted += 1;
                for affected in std::iter::once(net).chain(&neighbors) {
                    reasons.remove(affected);
                }
                reasons.extend(tried);
                failures = unresolved(board, &nets, &reasons);
            }
        }
    }
    Ok((failures, cleared, stats))
}

fn dense_order<'a>(board: &Board, nets: &'a BTreeSet<String>) -> Vec<&'a String> {
    let copper = items(board);
    let pads: Vec<_> = copper
        .iter()
        .filter(|item| !item.id.contains('/'))
        .collect();
    let mut access = BTreeMap::new();
    for pad in &pads {
        let Some(net) = pad.net else { continue };
        let clearance = pads
            .iter()
            .filter(|other| {
                other.net != Some(net)
                    && pad.copper.layers_overlap(other.copper)
                    && pad.copper.near(other.copper, 1000.0)
            })
            .map(|other| pad.copper.gap(other.copper).round() as i32)
            .min()
            .unwrap_or(1000);
        let min = access.entry(net).or_insert(1000);
        *min = (*min).min(clearance);
    }
    let mut order: Vec<_> = nets.iter().collect();
    order.sort_by_key(|net| {
        let count = board.nets.get(*net).map_or(0, BTreeSet::len);
        // A wide distribution tree needs room before short fanouts consume it.
        let pressure = if count > 8 {
            0
        } else {
            access.get(net.as_str()).copied().unwrap_or(1000)
        };
        (count <= 8, pressure, *net)
    });
    order
}

fn quality(board: &Board) -> (usize, BTreeSet<String>) {
    let nest = crate::ratsnest::Ratsnest::new(board);
    let mut remaining = 0;
    let mut complete = BTreeSet::new();
    for (id, net) in nest.nets() {
        remaining += net.links.len();
        if net.links.is_empty() && net.missing_pads.is_empty() && !board.stale_routes.contains(id) {
            complete.insert(id.to_owned());
        }
    }
    (remaining, complete)
}

fn physical_issues(board: &Board) -> BTreeSet<String> {
    crate::geometry::check(board)
        .into_iter()
        .filter(|issue| !matches!(issue.code, "unconnected" | "stale_route" | "unplaced_pad"))
        .map(|issue| serde_json::to_string(&issue).expect("issue is serializable"))
        .collect()
}

fn retry_neighbors(board: &Board, failure: &Unresolved, manual: bool) -> Vec<String> {
    let mut ranked = BTreeMap::new();
    for id in failure
        .connections
        .iter()
        .flat_map(|link| &link.nearby_objects)
    {
        if board.locked_copper.contains(id) || (!manual && !board.automatic_copper.contains(id)) {
            continue;
        }
        let net = id
            .strip_prefix("track/")
            .and_then(|id| board.tracks.get(id).map(|track| &track.net))
            .or_else(|| {
                id.strip_prefix("via/")
                    .and_then(|id| board.vias.get(id).map(|via| &via.net))
            });
        if let Some(net) = net
            && net != &failure.net
            && !board.stale_routes.contains(net)
        {
            *ranked.entry(net.clone()).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<_> = ranked
        .into_iter()
        .map(|(net, count)| (Reverse(count), net))
        .collect();
    ranked.sort_unstable();
    ranked
        .into_iter()
        .take(RETRY_NETS)
        .map(|(_, net)| net)
        .collect()
}

fn route_selected<'a>(
    board: &mut Board,
    outline: Rect,
    nets: impl IntoIterator<Item = &'a String>,
    waypoint: Option<Point>,
    rerouting: bool,
    budget: &Budget,
) -> BTreeMap<String, &'static str> {
    let mut unresolved = BTreeMap::new();
    for net in nets {
        let reason = if board.stale_routes.contains(net) {
            Some("stale_route")
        } else if board.unavailable_pads(&board.nets[net]).next().is_some() {
            Some("missing_board_pad")
        } else {
            super::route_net(board, outline, net, waypoint, rerouting, budget)
        };
        if let Some(reason) = reason {
            unresolved.insert(net.clone(), reason);
        }
    }
    unresolved
}
