use super::{Budget, RETRY_LIMIT, RETRY_NETS, RETRY_TRIAL_NODES, SEARCH_LIMIT, SEARCH_PAIRS};
use crate::geometry::items;
use crate::model::{Board, Point, Rect, Result};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::diagnostics::{Unresolved, unresolved};

#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub nodes: usize,
    pub corridor_probes: usize,
    pub checkpoint: bool,
    pub cleanup_window: Option<Rect>,
    pub rip_up_attempts: Option<usize>,
    pub retry: bool,
    pub manual: bool,
    pub transcript_seed: Option<u64>,
    pub trace_bytes: Option<usize>,
    pub search_stats: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            nodes: SEARCH_LIMIT,
            corridor_probes: SEARCH_LIMIT,
            checkpoint: false,
            cleanup_window: None,
            rip_up_attempts: None,
            retry: true,
            manual: false,
            transcript_seed: None,
            trace_bytes: None,
            search_stats: false,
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
                "--rip-up-attempts" => {
                    let attempts = words
                        .next()
                        .ok_or("expected --rip-up-attempts N")?
                        .parse()?;
                    if attempts > RETRY_LIMIT {
                        return Err(format!("rip-up attempts must be at most {RETRY_LIMIT}").into());
                    }
                    options.rip_up_attempts = Some(attempts);
                }
                "--no-retry" => options.retry = false,
                "--search-stats" => options.search_stats = true,
                "--checkpoint" => options.checkpoint = true,
                "--cleanup-window" => {
                    let value = |words: &mut std::str::SplitWhitespace<'_>| -> Result<f64> {
                        words
                            .next()
                            .ok_or("expected --cleanup-window X1 Y1 X2 Y2")?
                            .parse::<f64>()
                            .map_err(Into::into)
                    };
                    options.cleanup_window = Some(Rect::from_mm(
                        [value(&mut words)?, value(&mut words)?],
                        [value(&mut words)?, value(&mut words)?],
                    )?);
                }
                "--allow-manual" => options.manual = true,
                "--transcript-seed" => {
                    options.transcript_seed = Some(
                        words
                            .next()
                            .ok_or("expected --transcript-seed N")?
                            .parse()?,
                    );
                }
                "--trace-bytes" => {
                    let limit = words.next().ok_or("expected --trace-bytes N")?.parse()?;
                    if !(2..=super::trace::MAX_BYTES).contains(&limit) {
                        return Err(format!(
                            "trace bytes must be between 2 and {}",
                            super::trace::MAX_BYTES
                        )
                        .into());
                    }
                    options.trace_bytes = Some(limit);
                }
                "--search-nodes" => {
                    options.nodes = words.next().ok_or("expected --search-nodes N")?.parse()?;
                    if !(1..=SEARCH_LIMIT).contains(&options.nodes) {
                        return Err(
                            format!("search nodes must be between 1 and {SEARCH_LIMIT}").into()
                        );
                    }
                }
                "--corridor-probes" => {
                    options.corridor_probes = words
                        .next()
                        .ok_or("expected --corridor-probes N")?
                        .parse()?;
                    if !(1..=SEARCH_LIMIT).contains(&options.corridor_probes) {
                        return Err(format!(
                            "corridor probes must be between 1 and {SEARCH_LIMIT}"
                        )
                        .into());
                    }
                }
                _ => selector.push(word),
            }
        }

        if options.transcript_seed.is_some() && options.trace_bytes.is_none() {
            return Err("--transcript-seed requires --trace-bytes".into());
        }
        Ok((selector.join(" "), options))
    }

    fn effective_retry_attempts(self) -> usize {
        if self.retry {
            self.rip_up_attempts.unwrap_or(RETRY_LIMIT)
        } else {
            0
        }
    }

    pub(crate) fn limits(self) -> serde_json::Value {
        let attempts = self.effective_retry_attempts();
        let mut limits = serde_json::json!({"nodes_per_search":self.nodes,
            "searched_pairs_per_connection":SEARCH_PAIRS,
            "retry_trials":attempts,
            "retry_nodes_per_trial":if attempts>0 { RETRY_TRIAL_NODES } else { 0 },
            "retry_total_nodes":attempts*RETRY_TRIAL_NODES});
        if let Some(seed) = self.transcript_seed {
            limits["transcript_seed"] = serde_json::json!(seed);
        }
        limits
    }
}

#[derive(Serialize)]
pub(crate) struct RipUpAccounting {
    budget: usize,
    considered: usize,
    accepted: usize,
    rejected: usize,
    exhausted: bool,
}

#[derive(Serialize)]
pub(crate) struct CheckpointRollback {
    failed_nets: BTreeSet<String>,
    rolled_back: BTreeMap<String, BTreeSet<String>>,
}

impl CheckpointRollback {
    fn between(before: &Board, after: &Board, failures: &[Unresolved]) -> Self {
        let failed_nets = failures
            .iter()
            .map(|failure| failure.net.clone())
            .collect::<BTreeSet<_>>();
        let mut rolled_back = BTreeMap::<String, BTreeSet<String>>::new();
        for (source, other) in [(before, after), (after, before)] {
            for (id, track) in &source.tracks {
                if !failed_nets.contains(&track.net) && other.tracks.get(id) != Some(track) {
                    rolled_back
                        .entry(track.net.clone())
                        .or_default()
                        .insert(format!("track/{id}"));
                }
            }
            for (id, via) in &source.vias {
                if !failed_nets.contains(&via.net) && other.vias.get(id) != Some(via) {
                    rolled_back
                        .entry(via.net.clone())
                        .or_default()
                        .insert(format!("via/{id}"));
                }
            }
        }
        Self {
            failed_nets,
            rolled_back,
        }
    }
}

#[derive(Default, Serialize)]
pub(crate) struct RetryStats {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rip_up: Option<RipUpAccounting>,
    #[serde(skip)]
    pub(crate) checkpoint_rollback: Option<CheckpointRollback>,
    pub attempted: usize,
    accepted: usize,
    exhausted: bool,
    nodes_visited: usize,
    #[serde(skip)]
    pub trials: Vec<Trial>,
    #[serde(skip)]
    initial_expansions: BTreeMap<String, usize>,
    #[serde(skip)]
    retry_expansions: BTreeMap<String, usize>,
    #[serde(skip)]
    rejections: BTreeMap<String, super::RejectionCounts>,
    #[serde(skip)]
    frontiers: BTreeMap<String, super::Frontier>,
    #[serde(skip)]
    chosen_paths: BTreeMap<String, Vec<super::ChosenPath>>,
    #[serde(skip)]
    pub(crate) trace: Option<super::trace::Capture>,
    #[serde(skip)]
    pub(crate) show_search_stats: bool,
    #[serde(skip)]
    pub(crate) coupled: Option<serde_json::Value>,
    #[serde(skip)]
    terminations: BTreeMap<String, &'static str>,
    #[serde(skip)]
    checkpoint: bool,
    #[serde(skip)]
    corridor_choices: Vec<serde_json::Value>,
    #[serde(skip)]
    geometry_index_reuse: Option<serde_json::Value>,
}

impl RetryStats {
    pub(crate) fn search_stats(&self) -> serde_json::Value {
        if let Some(coupled) = &self.coupled {
            return serde_json::json!({
                "expanded_states": coupled["expanded_states"],
                "by_net": {},
                "coupled": coupled
            });
        }
        let nets: BTreeSet<_> = self
            .initial_expansions
            .keys()
            .chain(self.retry_expansions.keys())
            .collect();
        let by_net: BTreeMap<_,_> = nets.into_iter().map(|net| {
            let initial = self.initial_expansions.get(net).copied().unwrap_or(0);
            let retry = self.retry_expansions.get(net).copied().unwrap_or(0);
                            let counts = self.rejections.get(net).copied().unwrap_or_default();
                let rejected_probes: BTreeMap<_,_> = super::REJECTION_NAMES.into_iter().zip(counts).collect();
                                let mut entry = serde_json::json!({
                    "initial":initial,"retry":retry,"expanded_states":initial+retry,"rejected_probes":rejected_probes
                });
                if let Some(paths) = self.chosen_paths.get(net).filter(|paths| !paths.is_empty()) {
                    entry["paths"] = serde_json::json!(paths);
                }
                if let Some(frontier) = self.frontiers.get(net) {
                    entry["frontier"] = serde_json::json!(frontier);
                }
                if let Some(reason) = self.terminations.get(net) {
                    entry["termination"] = serde_json::json!({
                        "class": if *reason == "search_limit" { "budget" } else { "geometry" },
                        "reason": reason
                    });
                }
                (net, entry)
        }).collect();
        let mut report = serde_json::json!({
            "expanded_states":self.initial_expansions.values().chain(self.retry_expansions.values()).sum::<usize>(),
            "checkpoint":self.checkpoint,
            "corridor_choices":self.corridor_choices,
            "by_net":by_net
        });
        if let Some(index) = &self.geometry_index_reuse {
            report["geometry_index_reuse"] = index.clone();
        }
        report
    }
}

#[derive(Serialize)]
pub(crate) struct Trial {
    net: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    removed_objects: Vec<String>,
    ripped_up: Vec<String>,
    nodes_visited: usize,
    remaining_before: usize,
    remaining_after: Option<usize>,
    copper_before: usize,
    copper_after: Option<usize>,
    vias_before: usize,
    vias_after: Option<usize>,
    new_physical_findings: Option<usize>,
    outcome: &'static str,
}

type Run = (
    Vec<Unresolved>,
    Vec<crate::copper_lock::ClearReport>,
    RetryStats,
);

pub(crate) fn run(board: &mut Board, command: &str, options: Options) -> Result<Run> {
    if options.checkpoint {
        let mut candidate = board.clone();
        let mut route_options = options;
        route_options.checkpoint = false;
        route_options.search_stats = true;
        let (failures, cleared, mut stats) = run_inner(&mut candidate, command, route_options)?;
        if failures.is_empty() {
            *board = candidate;
        } else {
            stats.checkpoint_rollback =
                Some(CheckpointRollback::between(board, &candidate, &failures));
        }
        stats.checkpoint = true;
        return Ok((failures, cleared, stats));
    }
    run_inner(board, command, options)
}

fn run_inner(board: &mut Board, command: &str, options: Options) -> Result<Run> {
    let outline = board.outline.ok_or("routing requires an outline")?;
    let mut words = command.split_whitespace();
    let rerouting = words.next() == Some("reroute");
    if !rerouting {
        let pair_command = command.split_whitespace().collect::<Vec<_>>();
        match pair_command.as_slice() {
            ["route", "pair", pair_id, "--coupled"] => {
                return route_coupled_pair(board, pair_id, options);
            }
            ["route", "pair", pair_id] => return route_pair(board, outline, pair_id, options),
            _ => {}
        }
    }
    let (requested_nets, waypoint): (BTreeSet<_>, _) = if rerouting {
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
    let resolved_names = board.resolved_net_names();
    let nets: BTreeSet<_> = requested_nets
        .into_iter()
        .map(|net| resolved_names.get(&net).cloned().unwrap_or(net))
        .collect();
    let dense = nets.len() > 24;
    let budget = Budget::new(options.nodes, usize::MAX, dense)
        .with_transcript_seed(options.transcript_seed)
        .with_trace(options.trace_bytes.map(super::trace::Trace::capture))
        .with_cleanup_window(options.cleanup_window);
    let obstacle_index = budget.obstacle_index.clone();
    let (order, _, corridor_choices) = pressure_order(board, &nets, options.corridor_probes);
    let mut reasons = route_selected(board, outline, order, waypoint, rerouting, &budget);
    let mut cleared = Vec::new();
    if rerouting {
        for net in &nets {
            if board.stale_routes.contains(net) {
                let mut trial = board.clone();
                let report =
                    crate::copper_lock::clear_for_route(&mut trial, net.clone(), options.manual)?;
                let previous_paths = budget.chosen_paths.borrow().get(net).map_or(0, Vec::len);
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
                if let Some(paths) = budget.chosen_paths.borrow_mut().get_mut(net) {
                    paths.truncate(previous_paths);
                }
                reasons.extend(tried);
            }
            let group = board.resolved_net_group(net);
            cleared.push(crate::copper_lock::ClearReport {
                net: net.clone(),
                retained: board
                    .tracks
                    .iter()
                    .filter(|(_, track)| group.contains(&track.net))
                    .map(|(id, _)| format!("track/{id}"))
                    .chain(
                        board
                            .vias
                            .iter()
                            .filter(|(_, via)| group.contains(&via.net))
                            .map(|(id, _)| format!("via/{id}")),
                    )
                    .collect(),
            });
        }
    }
    let attempt_limit = options.effective_retry_attempts();
    let mut attempt_budget_exhausted = false;
    let mut failures = unresolved(board, &nets, waypoint, &reasons);
    let mut stats = RetryStats {
        initial_expansions: budget.per_net.into_inner(),
        rejections: budget.per_net_rejections.into_inner(),
        frontiers: budget.frontiers.into_inner(),
        chosen_paths: budget.chosen_paths.into_inner(),
        trace: budget.trace,
        show_search_stats: options.search_stats || options.trace_bytes.is_some(),
        corridor_choices,
        ..RetryStats::default()
    };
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
        for (_, net) in &targets {
            let Some(failure) = failures.iter().find(|failure| failure.net == *net) else {
                continue;
            };
            if stats.attempted == attempt_limit {
                attempt_budget_exhausted = true;
                break;
            }
            let neighbors = retry_neighbors(board, failure, options.manual);
            let copper_before = board.tracks.len() + board.vias.len();
            let vias_before = board.vias.len();
            let mut trial = board.clone();
            for affected in &neighbors {
                crate::copper_lock::clear_for_route(&mut trial, affected.clone(), options.manual)?;
            }
            let removed_objects = if options.rip_up_attempts.is_some() {
                board
                    .tracks
                    .keys()
                    .filter(|id| !trial.tracks.contains_key(*id))
                    .map(|id| format!("track/{id}"))
                    .chain(
                        board
                            .vias
                            .keys()
                            .filter(|id| !trial.vias.contains_key(*id))
                            .map(|id| format!("via/{id}")),
                    )
                    .collect()
            } else {
                Vec::new()
            };
            stats.attempted += 1;
            let retry_budget = Budget::new(options.nodes, RETRY_TRIAL_NODES, dense)
                .with_transcript_seed(options.transcript_seed)
                .with_trace(stats.trace.clone())
                .with_obstacle_index(obstacle_index.clone())
                .with_cleanup_window(options.cleanup_window);
            let order = std::iter::once(net).chain(&neighbors);
            let tried = route_selected(&mut trial, outline, order, None, true, &retry_budget);
            let visited = RETRY_TRIAL_NODES - retry_budget.remaining.get();
            stats.nodes_visited += visited;
            for (affected, frontier) in retry_budget.frontiers.borrow().iter() {
                if stats
                    .frontiers
                    .get(affected)
                    .is_none_or(|before| frontier.rank() < before.rank())
                {
                    stats.frontiers.insert(affected.clone(), frontier.clone());
                }
            }
            for (affected, counts) in retry_budget.per_net_rejections.borrow().iter() {
                let total = stats.rejections.entry(affected.clone()).or_default();
                for (slot, value) in total.iter_mut().zip(counts) {
                    *slot += value;
                }
            }
            for (affected, count) in retry_budget.per_net.borrow().iter() {
                *stats.retry_expansions.entry(affected.clone()).or_default() += count;
            }
            let mut record = Trial {
                net: net.clone(),
                removed_objects,
                ripped_up: neighbors.clone(),
                nodes_visited: visited,
                remaining_before: stable.0,
                remaining_after: None,
                copper_before,
                copper_after: None,
                vias_before,
                vias_after: None,
                new_physical_findings: None,
                outcome: "budget_exhausted",
            };
            if retry_budget.remaining.get() == 0 {
                record.copper_after = Some(trial.tracks.len() + trial.vias.len());
                record.vias_after = Some(trial.vias.len());
                record.new_physical_findings =
                    Some(physical_issues(&trial).difference(&stable_issues).count());
                stats.exhausted = true;
                stats.trials.push(record);
                continue;
            }
            let score = quality(&trial);
            let trial_issues = physical_issues(&trial);
            record.remaining_after = Some(score.0);
            record.copper_after = Some(trial.tracks.len() + trial.vias.len());
            record.vias_after = Some(trial.vias.len());
            record.new_physical_findings = Some(trial_issues.difference(&stable_issues).count());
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
                for (affected, mut paths) in retry_budget.chosen_paths.into_inner() {
                    stats
                        .chosen_paths
                        .entry(affected)
                        .or_default()
                        .append(&mut paths);
                }
                *board = trial;
                stable = score;
                stable_issues = trial_issues;
                stats.accepted += 1;
                for affected in std::iter::once(net).chain(&neighbors) {
                    reasons.remove(affected);
                }
                reasons.extend(tried);
                failures = unresolved(board, &nets, None, &reasons);
            }
        }
    }
    if options.rip_up_attempts.is_some() {
        stats.rip_up = Some(RipUpAccounting {
            budget: attempt_limit,
            considered: stats.attempted,
            accepted: stats.accepted,
            rejected: stats.attempted - stats.accepted,
            exhausted: attempt_budget_exhausted,
        });
    }
    stats
        .frontiers
        .retain(|net, _| failures.iter().any(|failure| failure.net == *net));
    stats.terminations = failures
        .iter()
        .map(|failure| (failure.net.clone(), failure.reason))
        .collect();
    stats.geometry_index_reuse = Some(obstacle_index.borrow().reuse_stats());
    Ok((failures, cleared, stats))
}

#[derive(Debug, Serialize)]
pub(crate) struct CoupledRouteBlocked {
    pair: String,
    stop: super::PairSearchStop,
    expanded_states: usize,
    via_candidates_considered: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    nearest_remaining_um: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocker: Option<super::PairBlocker>,
}

impl std::fmt::Display for CoupledRouteBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "coupled pair {} stopped after {} expansions ({:?})",
            self.pair, self.expanded_states, self.stop
        )
    }
}

impl std::error::Error for CoupledRouteBlocked {}

fn route_coupled_pair(board: &mut Board, id: &str, options: Options) -> Result<Run> {
    let pair = board
        .differential_pairs
        .get(id)
        .ok_or_else(|| format!("unknown differential pair {id}"))?;
    if options.trace_bytes.is_some() {
        return Err(
            "coupled routing supports search statistics but not search trace artifacts".into(),
        );
    }
    let search = super::search_coupled_pair(board, pair, options.nodes)?;
    let Some(plan) = search.plan else {
        return Err(CoupledRouteBlocked {
            pair: id.to_owned(),
            stop: search
                .stop
                .expect("failed coupled search has a stop reason"),
            expanded_states: search.expanded_states,
            via_candidates_considered: search.via_candidates_considered,
            nearest_remaining_um: search.nearest_remaining_um,
            blocker: search.blocker,
        }
        .into());
    };
    super::apply_coupled_plan(board, id, &plan)?;
    Ok((
        Vec::new(),
        Vec::new(),
        RetryStats {
            show_search_stats: options.search_stats,
            coupled: Some(serde_json::json!({
                "pair":id,"expanded_states":search.expanded_states,
                "layer":super::layer_name(plan.layer,&board.inner_copper_layers),"paired_transitions":plan.via_moves.len(),"via_candidates_considered":search.via_candidates_considered
            })),
            ..RetryStats::default()
        },
    ))
}

fn route_pair(board: &mut Board, outline: Rect, pair_id: &str, options: Options) -> Result<Run> {
    let pair = board
        .differential_pairs
        .get(pair_id)
        .cloned()
        .ok_or_else(|| format!("unknown differential pair {pair_id}"))?;
    let nets = pair.nets.iter().cloned().collect::<BTreeSet<_>>();
    let mut candidate = board.clone();
    let budget = Budget::new(options.nodes, usize::MAX, false)
        .with_transcript_seed(options.transcript_seed)
        .with_trace(options.trace_bytes.map(super::trace::Trace::capture));
    let mut reasons = route_selected(
        &mut candidate,
        outline,
        pair.nets.iter(),
        None,
        false,
        &budget,
    );
    let ratsnest = crate::ratsnest::Ratsnest::new(&candidate);
    for net in &pair.nets {
        let detail = ratsnest.net(net);
        if !detail.links.is_empty() || !detail.missing_pads.is_empty() {
            reasons.entry(net.clone()).or_insert("pair_incomplete");
        }
    }
    let layers = pair.nets.each_ref().map(|net| {
        candidate
            .tracks
            .values()
            .filter(|track| &track.net == net)
            .map(|track| match &track.layer {
                crate::model::TrackLayer::Outer {
                    side: crate::model::Side::Top,
                } => "top".into(),
                crate::model::TrackLayer::Outer {
                    side: crate::model::Side::Bottom,
                } => "bottom".into(),
                crate::model::TrackLayer::Inner { layer } => layer.clone(),
            })
            .collect::<BTreeSet<String>>()
    });
    if !layers[0].is_empty() && !layers[1].is_empty() && layers[0].is_disjoint(&layers[1]) {
        reasons.insert(pair.nets[0].clone(), "pair_layer_mismatch");
        reasons.insert(pair.nets[1].clone(), "pair_layer_mismatch");
    }
    let mut stats = RetryStats {
        initial_expansions: budget.per_net.into_inner(),
        rejections: budget.per_net_rejections.into_inner(),
        frontiers: budget.frontiers.into_inner(),
        chosen_paths: budget.chosen_paths.into_inner(),
        trace: budget.trace,
        show_search_stats: options.search_stats || options.trace_bytes.is_some(),
        ..RetryStats::default()
    };
    stats.frontiers.retain(|net, _| reasons.contains_key(net));
    if !reasons.is_empty() {
        stats.chosen_paths.clear();
        return Ok((
            super::diagnostics::unresolved(board, &nets, None, &reasons),
            Vec::new(),
            stats,
        ));
    }
    *board = candidate;
    Ok((Vec::new(), Vec::new(), stats))
}

fn pressure_order<'a>(
    board: &Board,
    nets: &'a BTreeSet<String>,
    max_probes: usize,
) -> (Vec<&'a String>, usize, Vec<serde_json::Value>) {
    let copper = items(board);
    let pads: Vec<_> = copper
        .iter()
        .filter(|item| !item.id.contains('/'))
        .collect();
    let mut access = BTreeMap::new();
    let mut probes = 0;
    'pads: for pad in &pads {
        let Some(net) = pad.net else { continue };
        for other in &pads {
            if probes == max_probes {
                break 'pads;
            }
            probes += 1;
            if other.net != Some(net)
                && pad.copper.layers_overlap(&other.copper)
                && pad.copper.near(&other.copper, 1000.0)
            {
                let clearance = pad.copper.gap(&other.copper).round() as i32;
                let min = access.entry(net).or_insert(1000);
                *min = (*min).min(clearance);
            }
        }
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
    let corridor_choices = order
        .iter()
        .enumerate()
        .map(|(rank, net)| {
            let estimated_pressure = access.get(net.as_str()).copied().unwrap_or(1000);
            let effective_region = board.nets.get(*net).and_then(|pads| {
                pads.iter().find_map(|pad_id| {
                    let pad = board.pad(pad_id).ok()?;
                    crate::rules::regional_clearance(
                        board,
                        [(pad.a[0] + pad.b[0]) / 2, (pad.a[1] + pad.b[1]) / 2],
                        Some("top"),
                        Some(board.class_name(net)),
                        Some(net),
                    )
                    .selected_region
                })
            });
            serde_json::json!({
                "net":net,
                "order":rank,
                "discarded_pressure_estimate_um":estimated_pressure,
                "effective_region":effective_region
            })
        })
        .collect();
    (order, probes, corridor_choices)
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

pub(super) fn physical_issues(board: &Board) -> BTreeSet<String> {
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
        let before = budget.remaining.get();
        let previous_rejections = budget.rejections.get();
        let reason = if board.stale_routes.contains(net) {
            Some("stale_route")
        } else if board
            .unavailable_pads(&board.resolved_net_endpoints(net))
            .next()
            .is_some()
        {
            Some("missing_board_pad")
        } else {
            super::route_net(board, outline, net, waypoint, rerouting, budget)
        };
        let expanded = before - budget.remaining.get();
        let mut rejections = budget.per_net_rejections.borrow_mut();
        let total = rejections.entry(net.clone()).or_default();
        for ((total, now), before) in total
            .iter_mut()
            .zip(budget.rejections.get())
            .zip(previous_rejections)
        {
            *total += now - before;
        }
        *budget.per_net.borrow_mut().entry(net.clone()).or_default() += expanded;
        if let Some(reason) = reason {
            unresolved.insert(net.clone(), reason);
        }
    }
    unresolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::edit, parts};

    fn fixture() -> Board {
        let mut board = Board::default();
        let changes: Vec<crate::model::Edit> =
            serde_json::from_str(include_str!("../../fixtures/usb-uart.json")).unwrap();
        for change in changes {
            edit(&mut board, change, parts::get).unwrap();
        }
        board
    }

    #[test]
    fn pressure_order_is_deterministic_and_keeps_links_within_the_search_budget() {
        let original = fixture();
        let nets: BTreeSet<_> = original.nets.keys().cloned().collect();
        let (pressure, _, _) = pressure_order(&original, &nets, SEARCH_LIMIT);
        assert_eq!(pressure, pressure_order(&original, &nets, SEARCH_LIMIT).0);

        let mut by_name: Vec<_> = nets.iter().collect();
        let mut pressured = original.clone();
        let mut named = original;
        let outline = pressured.outline.unwrap();
        let pressured_budget = Budget::new(SEARCH_LIMIT, usize::MAX, false);
        let named_budget = Budget::new(SEARCH_LIMIT, usize::MAX, false);
        let pressured_failures = route_selected(
            &mut pressured,
            outline,
            pressure,
            None,
            false,
            &pressured_budget,
        );
        by_name.sort();
        let named_failures =
            route_selected(&mut named, outline, by_name, None, false, &named_budget);
        assert_eq!(pressured_failures, named_failures);
        assert_eq!(quality(&pressured), quality(&named));
        let pressured_work: usize = pressured_budget.per_net.borrow().values().sum();
        let named_work: usize = named_budget.per_net.borrow().values().sum();
        assert!(pressured_work > 0 && named_work > 0);
        assert_eq!(
            pressured_work, named_work,
            "both orderings should report the same bounded work on this fixture"
        );
        assert!(Options::parse("route --corridor-probes nope").is_err());
        assert!(Options::parse("route --corridor-probes 0").is_err());
        assert!(Options::parse("route --cleanup-window 0 0 1").is_err());
        assert!(Options::parse("route --cleanup-window 2 2 1 1").is_err());
        let (_, bounded, _) = pressure_order(&fixture(), &nets, 7);
        assert_eq!(bounded, 7);
    }

    #[test]
    fn search_stats_distinguish_budget_exhaustion_from_geometric_blocking() {
        let stats = RetryStats {
            initial_expansions: BTreeMap::from([("BUDGET".into(), 8), ("WALL".into(), 8)]),
            terminations: BTreeMap::from([
                ("BUDGET".into(), "search_limit"),
                ("WALL".into(), "no_path"),
            ]),
            ..RetryStats::default()
        };
        let report = stats.search_stats();
        assert_eq!(report["by_net"]["BUDGET"]["expanded_states"], 8);
        assert_eq!(report["by_net"]["WALL"]["expanded_states"], 8);
        assert_eq!(
            report["by_net"]["BUDGET"]["termination"],
            serde_json::json!({"class":"budget","reason":"search_limit"})
        );
        assert_eq!(
            report["by_net"]["WALL"]["termination"],
            serde_json::json!({"class":"geometry","reason":"no_path"})
        );
    }

    #[test]
    fn checkpoint_reports_search_progress_without_committing_incomplete_copper() {
        let mut board = Board::default();
        let changes: Vec<crate::model::Edit> = serde_json::from_str(
            r#"[
                {"op":"outline","min":[0,0],"max":[20,10]},
                {"op":"footprint","id":"TH","revision":1,"description":"Through land","source":"test","pads":{"1":{"at":[0,0],"diameter":1,"drill":0.5}}},
                {"op":"footprint","id":"SM","revision":1,"description":"Surface land","source":"test","pads":{"1":{"at":[0,0],"diameter":1}}},
                {"op":"place","id":"A1","part":"TH","library_revision":1,"at":[10,0.8],"rotation":0,"side":"top"},
                {"op":"place","id":"A2","part":"TH","library_revision":1,"at":[10,9.2],"rotation":0,"side":"top"},
                {"op":"place","id":"B1","part":"SM","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
                {"op":"place","id":"B2","part":"SM","library_revision":1,"at":[17,5],"rotation":0,"side":"top"},
                {"op":"connect","net":"A","pads":["A1.1","A2.1"]},
                {"op":"connect","net":"B","pads":["B1.1","B2.1"]},
                {"op":"net_class","name":"wide-via","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":10,"via_drill":0.3},
                {"op":"assign_net_class","net":"B","class":"wide-via"},
                {"op":"place","id":"F1","part":"TH","library_revision":1,"at":[2,2],"rotation":0,"side":"bottom"},
                {"op":"connect","net":"FIXED","pads":["F1.1"]},
                {"op":"track","id":"fixed","net":"FIXED","side":"bottom","from":[2,2],"to":[4,2],"width":0.2},
                {"op":"via","id":"fixed","net":"FIXED","at":[4,2],"diameter":0.6,"drill":0.3},
                {"op":"lock_copper","objects":["track/fixed","via/fixed"]}
            ]"#,
        )
        .unwrap();
        for change in changes {
            edit(&mut board, change, parts::get).unwrap();
        }
        let before = board.clone();
        let (command, options) =
            Options::parse("route --checkpoint --search-stats --search-nodes 100 --no-retry")
                .unwrap();
        let (failures, _, stats) = run(&mut board, &command, options).unwrap();
        assert!(!failures.is_empty());
        assert_eq!(board, before);
        let report = stats.search_stats();
        assert_eq!(report["checkpoint"], true);
        assert!(
            report["by_net"]
                .as_object()
                .is_some_and(|nets| { nets.values().any(|net| net.get("frontier").is_some()) }),
            "{report}"
        );
    }

    #[test]
    fn retry_trial_table_reports_copper_clearance_and_search_work() {
        let mut board = Board::default();
        let changes: Vec<crate::model::Edit> = serde_json::from_str(
            r#"[
                {"op":"outline","min":[0,0],"max":[20,10]},
                {"op":"footprint","id":"TH","revision":1,"description":"Through land","source":"test","pads":{"1":{"at":[0,0],"diameter":1,"drill":0.5}}},
                {"op":"footprint","id":"SM","revision":1,"description":"Surface land","source":"test","pads":{"1":{"at":[0,0],"diameter":1}}},
                {"op":"place","id":"A1","part":"TH","library_revision":1,"at":[10,0.8],"rotation":0,"side":"top"},
                {"op":"place","id":"A2","part":"TH","library_revision":1,"at":[10,9.2],"rotation":0,"side":"top"},
                {"op":"place","id":"B1","part":"SM","library_revision":1,"at":[3,5],"rotation":0,"side":"top"},
                {"op":"place","id":"B2","part":"SM","library_revision":1,"at":[17,5],"rotation":0,"side":"top"},
                {"op":"connect","net":"A","pads":["A1.1","A2.1"]},
                {"op":"connect","net":"B","pads":["B1.1","B2.1"]},
                {"op":"net_class","name":"wide-via","revision":1,"trace_width":0.2,"clearance":0.15,"via_land":10,"via_drill":0.3},
                {"op":"assign_net_class","net":"B","class":"wide-via"},
                {"op":"place","id":"F1","part":"TH","library_revision":1,"at":[2,2],"rotation":0,"side":"bottom"},
                {"op":"connect","net":"FIXED","pads":["F1.1"]},
                {"op":"track","id":"fixed","net":"FIXED","side":"bottom","from":[2,2],"to":[4,2],"width":0.2},
                {"op":"via","id":"fixed","net":"FIXED","at":[4,2],"diameter":0.6,"drill":0.3},
                {"op":"lock_copper","objects":["track/fixed","via/fixed"]}
            ]"#,
        )
        .unwrap();
        for change in changes {
            edit(&mut board, change, parts::get).unwrap();
        }
        assert!(
            run(&mut board, "route A", Options::default())
                .unwrap()
                .0
                .is_empty()
        );
        let (_, _, stats) = run(&mut board, "route B", Options::default()).unwrap();
        assert!(!stats.trials.is_empty());
        let table = serde_json::to_value(&stats.trials).unwrap();
        let trial = &table[0];
        assert!(trial["nodes_visited"].as_u64().is_some());
        assert!(trial["copper_before"].as_u64().is_some());
        assert!(trial["copper_after"].as_u64().is_some());
        assert!(trial["vias_before"].as_u64().is_some());
        assert!(trial["vias_after"].as_u64().is_some());
        assert!(trial["new_physical_findings"].as_u64().is_some());
    }
}
