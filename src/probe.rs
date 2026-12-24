//! Board-local test point planning and probe review inputs.

use crate::model::{Board, Result, Side, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProbePlanning {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    coverage_objectives: BTreeMap<String, CoverageObjective>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    tip_checks: BTreeMap<String, TipCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    approach_checks: BTreeMap<String, ApproachCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    spacing_checks: BTreeMap<String, SpacingCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    selection_plans: BTreeMap<String, SelectionPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CoverageObjective {
    nets: BTreeSet<String>,
    targets: BTreeSet<String>,
}

impl CoverageObjective {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=1000).contains(&self.nets.len()) || self.targets.len() > 4000 {
            return Err(
                "a probe coverage objective requires 1 to 1000 nets and at most 4000 target pads"
                    .into(),
            );
        }
        for net in &self.nets {
            board.require_net(net)?;
        }
        for target in &self.targets {
            board.pad(target)?;
        }
        Ok(())
    }
}

impl ProbePlanning {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_coverage_objectives()
            && !self.has_tip_checks()
            && !self.has_approach_checks()
            && !self.has_spacing_checks()
            && !self.has_selection_plans()
    }

    pub(crate) fn coverage_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let objective = self
            .coverage_objectives
            .get(name)
            .ok_or_else(|| format!("unknown probe coverage objective {name:?}"))?;
        let aliases = board.resolved_net_names();
        let requested: BTreeSet<_> = objective
            .nets
            .iter()
            .map(|net| aliases.get(net).unwrap_or(net))
            .collect();
        let mut matched = BTreeSet::new();
        let mut covered = Vec::new();
        let mut missing = Vec::new();
        let nets = board.resolved_nets();
        for net in &requested {
            let pads: Vec<_> = nets
                .get(*net)
                .into_iter()
                .flat_map(|pads| pads.intersection(&objective.targets))
                .collect();
            if pads.is_empty() {
                missing.push(*net);
            } else {
                matched.extend(pads.iter().copied());
                covered.push(serde_json::json!({"net":net,"targets":pads}));
            }
        }
        let other_targets: Vec<_> = objective
            .targets
            .iter()
            .filter(|target| !matched.contains(*target))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"objective_id":name,"inputs":objective,
            "requested_net_count":requested.len(),"covered_net_count":covered.len(),"covered":covered,
            "missing_nets":missing,"other_targets":other_targets,
            "outcome":if missing.is_empty() { "covered" } else { "incomplete" },
        }))
    }

    pub(crate) fn has_coverage_objectives(&self) -> bool {
        !self.coverage_objectives.is_empty()
    }

    pub(crate) fn tip_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::geometry::{Copper, CopperLayer, LayerSet};
        use crate::model::Side;
        let check = self
            .tip_checks
            .get(name)
            .ok_or_else(|| format!("unknown probe tip check {name:?}"))?;
        let pad = board.pad(&check.pad)?;
        let layer = match check.side {
            Side::Top => CopperLayer::Top,
            Side::Bottom => CopperLayer::Bottom,
        };
        let center = std::array::from_fn(|axis| (pad.a[axis] + pad.b[axis]) / 2);
        let tip = Copper {
            land: None,
            a: center,
            b: center,
            radius: f64::from(check.diameter_um) / 2.0,
            layers: LayerSet::Single(layer),
        };
        let pads = crate::geometry::pad_items(board);
        let target_present = pads
            .iter()
            .any(|item| item.id == check.pad && item.copper_on_layer(layer).is_some());
        let neighbors: Vec<_> = pads
            .iter()
            .filter(|item| item.id != check.pad)
            .filter(|item| {
                item.copper_on_layer(layer)
                    .is_some_and(|land| tip.near(land, 0.0) && tip.gap(land) <= 0.0)
            })
            .map(|item| item.id.as_str())
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,"center_um":center,
            "neighbor_pads":neighbors,
            "outcome":if !target_present { "target_unavailable" } else if neighbors.is_empty() { "clear" } else { "overlap" },
        }))
    }

    pub(crate) fn has_tip_checks(&self) -> bool {
        !self.tip_checks.is_empty()
    }

    pub(crate) fn approach_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::geometry::CopperLayer;
        let check = self
            .approach_checks
            .get(name)
            .ok_or_else(|| format!("unknown probe approach check {name:?}"))?;
        let pads = crate::geometry::pad_items(board);
        let item = pads
            .iter()
            .find(|pad| pad.id == check.pad)
            .ok_or_else(|| format!("unknown pad {:?}", check.pad))?;
        let (available, excluded): (Vec<_>, Vec<_>) =
            check.approach_sides.iter().copied().partition(|side| {
                let layer = match side {
                    Side::Top => CopperLayer::Top,
                    Side::Bottom => CopperLayer::Bottom,
                };
                item.copper_on_layer(layer).is_some()
            });
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,"available_sides":available,"excluded_sides":excluded,
            "outcome":if available.is_empty() { "blocked" } else { "accessible" },
        }))
    }

    pub(crate) fn has_approach_checks(&self) -> bool {
        !self.approach_checks.is_empty()
    }

    pub(crate) fn spacing_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::geometry::CopperLayer;
        let check = self
            .spacing_checks
            .get(name)
            .ok_or_else(|| format!("unknown probe spacing check {name:?}"))?;
        let pads = crate::geometry::pad_items(board);
        let layer = match check.side {
            Side::Top => CopperLayer::Top,
            Side::Bottom => CopperLayer::Bottom,
        };
        let candidates = |target: &SpacingTarget| -> Result<_> {
            let pad = board.pad(&target.pad)?;
            let center: crate::model::Point =
                std::array::from_fn(|axis| i32::midpoint(pad.a[axis], pad.b[axis]));
            let land = pads
                .iter()
                .find(|item| item.id == target.pad)
                .and_then(|item| item.copper_on_layer(layer));
            let points: Vec<_> = std::iter::once([0, 0])
                .chain(target.alternate_offsets_um.iter().copied())
                .enumerate()
                .filter_map(|(index, offset)| {
                    let point = [
                        center[0].checked_add(offset[0])?,
                        center[1].checked_add(offset[1])?,
                    ];
                    land.is_some_and(|land| land.signed_distance(point) <= 0.0)
                        .then_some((index, point))
                })
                .collect();
            Ok((center, points))
        };
        let (first_center, first) = candidates(&check.targets[0])?;
        let (second_center, second) = candidates(&check.targets[1])?;
        let distance_squared = |a: crate::model::Point, b: crate::model::Point| {
            a.into_iter()
                .zip(b)
                .map(|(a, b)| (i128::from(a) - i128::from(b)).pow(2))
                .sum::<i128>()
        };
        let required = i128::from(check.minimum_um).pow(2);
        let selected = first
            .iter()
            .flat_map(|a| second.iter().map(move |b| (a, b)))
            .filter(|(a, b)| distance_squared(a.1, b.1) >= required)
            .min_by_key(|(a, b)| (usize::from(a.0 > 0) + usize::from(b.0 > 0), a.0, b.0));
        let outcome = match selected {
            None => "blocked",
            Some(((0, _), (0, _))) => "original_locations",
            Some(_) => "alternate_locations",
        };
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,
            "preferred_um":[first_center,second_center],
            "selected_um":selected.map(|(a,b)| [a.1,b.1]),"outcome":outcome,
        }))
    }

    pub(crate) fn spacing_ids(&self) -> impl Iterator<Item = &str> {
        self.spacing_checks.keys().map(String::as_str)
    }

    pub(crate) fn has_spacing_checks(&self) -> bool {
        !self.spacing_checks.is_empty()
    }

    pub(crate) fn selection_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .selection_plans
            .get(name)
            .ok_or_else(|| format!("unknown probe selection plan {name:?}"))?;
        let required: Vec<_> = plan.required_pads.iter().collect();
        let mut best = vec![None; 1 << required.len()];
        best[0] = Some((0_u64, Vec::<&str>::new()));
        for (setup_id, setup) in &plan.setups {
            let cover = required.iter().enumerate().fold(0, |mask, (index, pad)| {
                mask | (usize::from(setup.pads.contains(*pad)) << index)
            });
            for (covered, solution) in best.clone().into_iter().enumerate() {
                let Some((cost, mut ids)) = solution else {
                    continue;
                };
                let combined = covered | cover;
                if combined == covered {
                    continue;
                }
                ids.push(setup_id);
                let cost = cost + u64::from(setup.cost_units);
                if best[combined]
                    .as_ref()
                    .is_none_or(|(current_cost, current_ids)| {
                        (cost, ids.len(), &ids) < (*current_cost, current_ids.len(), current_ids)
                    })
                {
                    best[combined] = Some((cost, ids));
                }
            }
        }
        let uncovered: Vec<_> = required
            .into_iter()
            .filter(|pad| !plan.setups.values().any(|setup| setup.pads.contains(*pad)))
            .collect();
        let result = best.last().and_then(Option::as_ref);
        let selected: Vec<_> = result
            .iter()
            .flat_map(|(_, ids)| ids.iter())
            .map(|id| {
                let setup = &plan.setups[*id];
                serde_json::json!({"setup_id":id,"cost_units":setup.cost_units,"pads":setup.pads})
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"inputs":plan,"selected_setups":selected,
            "total_cost_units":result.map(|(cost,_)| cost),"uncovered_pads":uncovered,
            "outcome":if result.is_some() { "covered" } else { "blocked" },
        }))
    }

    pub(crate) fn has_selection_plans(&self) -> bool {
        !self.selection_plans.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, objective) in &self.coverage_objectives {
            id(name)?;
            objective.validate(board)?;
        }
        for (name, check) in &self.tip_checks {
            id(name)?;
            check.validate(board)?;
        }
        for (name, check) in &self.approach_checks {
            id(name)?;
            check.validate(board)?;
        }
        for (name, check) in &self.spacing_checks {
            id(name)?;
            check.validate(board)?;
        }
        for (name, plan) in &self.selection_plans {
            id(name)?;
            plan.validate(board)?;
        }
        Ok(())
    }
}

/// Save the requested nets and the nominated physical probe pads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProbeCoverage {
    id: String,
    objective: CoverageObjective,
}

impl SetProbeCoverage {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.objective.validate(board)?;
        board
            .probe_planning
            .coverage_objectives
            .insert(self.id, self.objective);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TipCheck {
    pad: String,
    side: crate::model::Side,
    diameter_um: u32,
}

impl TipCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        if !(1..=25_000).contains(&self.diameter_um) {
            return Err("probe tip diameter must be between 1 and 25000 micrometers".into());
        }
        Ok(())
    }
}

/// Record the pad, accessible face, and circular tip diameter for a clearance check.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProbeTipCheck {
    id: String,
    check: TipCheck,
}

impl SetProbeTipCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board.probe_planning.tip_checks.insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ApproachCheck {
    pad: String,
    approach_sides: BTreeSet<Side>,
}

impl ApproachCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        if self.approach_sides.is_empty() {
            return Err("approach_sides must include at least one board face".into());
        }
        Ok(())
    }
}

/// Store the approach sides supported by this fixture for a particular pad.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProbeApproach {
    id: String,
    check: ApproachCheck,
}

impl SetProbeApproach {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board
            .probe_planning
            .approach_checks
            .insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SpacingTarget {
    pad: String,
    alternate_offsets_um: Vec<crate::model::Point>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SpacingCheck {
    side: Side,
    minimum_um: u32,
    targets: [SpacingTarget; 2],
}

impl SpacingCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.targets[0].pad == self.targets[1].pad {
            return Err("probe spacing requires two distinct pads".into());
        }
        if !(1..=100_000).contains(&self.minimum_um) {
            return Err("probe spacing minimum must be between 1 and 100000 micrometers".into());
        }
        for target in &self.targets {
            board.pad(&target.pad)?;
            if target.alternate_offsets_um.len() > 8
                || target
                    .alternate_offsets_um
                    .iter()
                    .flatten()
                    .any(|offset| offset.unsigned_abs() > 25_000)
            {
                return Err("each probe pad allows up to eight alternate offsets within 25000 micrometers per axis".into());
            }
        }
        Ok(())
    }
}

/// Save a minimum center-to-center distance and allowable pad offsets for two probes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProbeSpacing {
    id: String,
    check: SpacingCheck,
}

impl SetProbeSpacing {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board
            .probe_planning
            .spacing_checks
            .insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProbeSetup {
    cost_units: u32,
    pads: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SelectionPlan {
    required_pads: BTreeSet<String>,
    setups: BTreeMap<String, ProbeSetup>,
}

impl SelectionPlan {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=12).contains(&self.required_pads.len()) || !(1..=16).contains(&self.setups.len()) {
            return Err(
                "probe selection needs 1 to 12 required pads and 1 to 16 candidate setups".into(),
            );
        }
        for pad in &self.required_pads {
            board.pad(pad)?;
        }
        for (name, setup) in &self.setups {
            id(name)?;
            if setup.pads.is_empty() || !setup.pads.is_subset(&self.required_pads) {
                return Err(format!(
                    "setup {name:?} must cover a nonempty subset of required_pads"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store the setup candidates and their costs for a set of required pads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetProbeSelection {
    id: String,
    plan: SelectionPlan,
}

impl SetProbeSelection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(board)?;
        board
            .probe_planning
            .selection_plans
            .insert(self.id, self.plan);
        Ok(())
    }
}
