//! Flying probe program inputs and revision-local feasibility reports.

use crate::model::{Board, LIMIT, Point, Rect, Result, Side, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlyingProbe {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reach_plans: BTreeMap<String, ReachPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lift_plans: BTreeMap<String, LiftPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    visit_plans: BTreeMap<String, VisitPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    continuity_checks: BTreeMap<String, ContinuityCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    isolation_checks: BTreeMap<String, IsolationCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HeadEnvelope {
    side: Side,
    bounds_um: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReachTarget {
    side: Side,
    at_um: Point,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReachPlan {
    heads: BTreeMap<String, HeadEnvelope>,
    targets: BTreeMap<String, ReachTarget>,
}

fn within_coordinate_limit(point: Point) -> bool {
    point
        .into_iter()
        .all(|coordinate| (-LIMIT..=LIMIT).contains(&coordinate))
}

impl ReachPlan {
    fn validate(&self) -> Result<()> {
        if !(1..=32).contains(&self.heads.len()) || !(1..=1000).contains(&self.targets.len()) {
            return Err("flying probe reach requires 1 to 32 heads and 1 to 1000 targets".into());
        }
        for (name, head) in &self.heads {
            id(name)?;
            let bounds = head.bounds_um;
            if !within_coordinate_limit(bounds.min)
                || !within_coordinate_limit(bounds.max)
                || (0..2).any(|axis| bounds.min[axis] >= bounds.max[axis])
            {
                return Err(format!("head {name:?} has invalid reach bounds_um").into());
            }
        }
        for (name, target) in &self.targets {
            id(name)?;
            if !within_coordinate_limit(target.at_um) {
                return Err(
                    format!("target {name:?} lies outside the board coordinate limit").into(),
                );
            }
        }
        Ok(())
    }
}

impl FlyingProbe {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_reach_plans()
            && !self.has_lift_plans()
            && !self.has_visit_plans()
            && !self.has_continuity_checks()
            && !self.has_isolation_checks()
    }

    pub(crate) fn reach_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .reach_plans
            .get(name)
            .ok_or_else(|| format!("unknown flying probe reach plan {name:?}"))?;
        let mut targets = Vec::with_capacity(plan.targets.len());
        let mut unreachable = Vec::new();
        for (target_id, target) in &plan.targets {
            let reachable: Vec<_> = plan
                .heads
                .iter()
                .filter_map(|(head_id, head)| {
                    (head.side == target.side
                        && (0..2).all(|axis| {
                            (head.bounds_um.min[axis]..=head.bounds_um.max[axis])
                                .contains(&target.at_um[axis])
                        }))
                    .then_some(head_id)
                })
                .collect();
            if reachable.is_empty() {
                unreachable.push(target_id);
            }
            targets.push(serde_json::json!({
                "target_id":target_id,"at_um":target.at_um,"side":target.side,"reachable_heads":reachable,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"heads":plan.heads,"targets":targets,"unreachable_targets":unreachable,
            "outcome":if unreachable.is_empty() { "reachable" } else { "unreachable_targets" },
        }))
    }

    pub(crate) fn has_reach_plans(&self) -> bool {
        !self.reach_plans.is_empty()
    }

    pub(crate) fn lift_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let plan = self
            .lift_plans
            .get(name)
            .ok_or_else(|| format!("unknown flying probe lift plan {name:?}"))?;
        let mut heights = BTreeMap::new();
        let mut missing = Vec::new();
        for (id, component) in &board.components {
            if component.side != plan.side {
                continue;
            }
            let footprint = board.footprint(
                &component.part,
                component.library_revision,
                crate::parts::get,
            )?;
            if let Some(body) = footprint.geometry.body {
                heights.insert(id, body.height);
            } else {
                missing.push(id);
            }
        }
        let maximum = heights.values().copied().max().unwrap_or_default();
        let limiting: Vec<_> = heights
            .iter()
            .filter_map(|(id, height)| (*height == maximum).then_some(*id))
            .collect();
        let lift = missing.is_empty().then(|| {
            (i64::from(maximum) + i64::from(plan.clearance_um)).max(i64::from(plan.minimum_lift_um))
        });
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"inputs":plan,"component_heights_um":heights,
            "tallest_components":limiting,"missing_body_heights":missing,"modeled_lift_um":lift,
            "outcome":if lift.is_some() { "modeled_clearance" } else { "incomplete_body_heights" },
        }))
    }

    pub(crate) fn has_lift_plans(&self) -> bool {
        !self.lift_plans.is_empty()
    }

    pub(crate) fn visit_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .visit_plans
            .get(name)
            .ok_or_else(|| format!("unknown flying probe visit plan {name:?}"))?;
        let reach = &self.reach_plans[&plan.reach_plan];
        let mut seen = std::collections::BTreeSet::new();
        let mut visits = Vec::new();
        for target in &plan.targets {
            if seen.insert(target) {
                let point = &reach.targets[target];
                visits.push(serde_json::json!({
                    "target_id":target,"at_um":point.at_um,"side":point.side,
                }));
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"inputs":plan,"duplicate_count":plan.targets.len() - visits.len(),
            "visits":visits,"outcome":"visit_order_resolved",
        }))
    }

    pub(crate) fn has_visit_plans(&self) -> bool {
        !self.visit_plans.is_empty()
    }

    pub(crate) fn continuity_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let check = self
            .continuity_checks
            .get(name)
            .ok_or_else(|| format!("unknown flying probe continuity check {name:?}"))?;
        let aliases = board.resolved_net_names();
        let net = aliases.get(&check.net).unwrap_or(&check.net);
        let all = board.resolved_nets();
        let endpoints = all
            .get(net)
            .ok_or_else(|| format!("unknown resolved net {net:?}"))?;
        let mut pairs = Vec::new();
        let outcome = if !endpoints.contains(&check.anchor_pad) {
            "anchor_not_on_net"
        } else if endpoints.len() < 2 {
            "no_peer_endpoint"
        } else {
            pairs.extend(
                endpoints
                    .iter()
                    .filter(|pad| **pad != check.anchor_pad)
                    .map(|pad| [&check.anchor_pad, pad]),
            );
            "pairs_planned"
        };
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,"resolved_net":net,
            "endpoints":endpoints,"pairs":pairs,"outcome":outcome,
        }))
    }

    pub(crate) fn continuity_ids(&self) -> impl Iterator<Item = &str> {
        self.continuity_checks.keys().map(String::as_str)
    }

    pub(crate) fn has_continuity_checks(&self) -> bool {
        !self.continuity_checks.is_empty()
    }

    pub(crate) fn isolation_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let check = self
            .isolation_checks
            .get(name)
            .ok_or_else(|| format!("unknown flying probe isolation check {name:?}"))?;
        let nets = board.resolved_nets();
        let net_for = |pad: &str| {
            nets.iter()
                .find_map(|(net, endpoints)| endpoints.contains(pad).then_some(net))
        };
        let first = net_for(&check.first_pad);
        let second = net_for(&check.second_pad);
        let outcome = match (first, second) {
            (Some(a), Some(b)) if a != b => "isolation_pair_planned",
            (Some(_), Some(_)) => "same_resolved_net",
            _ => "unassigned_endpoint",
        };
        let measurement = (outcome == "isolation_pair_planned").then(|| {
            serde_json::json!({
                "kind":"isolation","pads":[check.first_pad,check.second_pad],"nets":[first,second],
            })
        });
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,"resolved_nets":[first,second],
            "measurement":measurement,"outcome":outcome,
        }))
    }

    pub(crate) fn has_isolation_checks(&self) -> bool {
        !self.isolation_checks.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, plan) in &self.reach_plans {
            id(name)?;
            plan.validate()?;
        }
        for (name, plan) in &self.lift_plans {
            id(name)?;
            plan.validate()?;
        }
        for (name, plan) in &self.visit_plans {
            id(name)?;
            plan.validate(self)?;
        }
        for (name, check) in &self.continuity_checks {
            id(name)?;
            check.validate(board)?;
        }
        for (name, check) in &self.isolation_checks {
            id(name)?;
            check.validate(board)?;
        }
        Ok(())
    }
}

/// Record machine head reach envelopes and target points on their board faces.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlyingProbeReach {
    id: String,
    plan: ReachPlan,
}

impl SetFlyingProbeReach {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate()?;
        board.flying_probe.reach_plans.insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LiftPlan {
    side: Side,
    clearance_um: u32,
    minimum_lift_um: u32,
}

impl LiftPlan {
    fn validate(&self) -> Result<()> {
        if !(1..=100_000).contains(&self.clearance_um) || self.minimum_lift_um > 100_000 {
            return Err("flying probe clearance must be 1 to 100000 micrometers and minimum lift may not exceed 100000 micrometers".into());
        }
        Ok(())
    }
}

/// Store the board face, vertical clearance allowance, and lift floor.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlyingProbeLift {
    id: String,
    plan: LiftPlan,
}

impl SetFlyingProbeLift {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate()?;
        board.flying_probe.lift_plans.insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VisitPlan {
    reach_plan: String,
    targets: Vec<String>,
}

impl VisitPlan {
    fn validate(&self, flying: &FlyingProbe) -> Result<()> {
        let reach = flying
            .reach_plans
            .get(&self.reach_plan)
            .ok_or_else(|| format!("unknown flying probe reach plan {:?}", self.reach_plan))?;
        if !(1..=1000).contains(&self.targets.len()) {
            return Err("a flying probe visit plan requires 1 to 1000 target entries".into());
        }
        for target in &self.targets {
            if !reach.targets.contains_key(target) {
                return Err(format!("unknown flying probe visit target {target:?}").into());
            }
        }
        Ok(())
    }
}

/// Store the authored visit order against a particular reach plan.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlyingProbeVisits {
    id: String,
    plan: VisitPlan,
}

impl SetFlyingProbeVisits {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(&board.flying_probe)?;
        board.flying_probe.visit_plans.insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ContinuityCheck {
    net: String,
    anchor_pad: String,
}

impl ContinuityCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        board.require_net(&self.net)?;
        board.pad(&self.anchor_pad)?;
        Ok(())
    }
}

/// Record the net and the anchored pad for a continuity measurement plan.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlyingProbeContinuity {
    id: String,
    check: ContinuityCheck,
}

impl SetFlyingProbeContinuity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board
            .flying_probe
            .continuity_checks
            .insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IsolationCheck {
    first_pad: String,
    second_pad: String,
}

impl IsolationCheck {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.first_pad == self.second_pad {
            return Err("flying probe isolation requires two distinct pad endpoints".into());
        }
        board.pad(&self.first_pad)?;
        board.pad(&self.second_pad)?;
        Ok(())
    }
}

/// Record the two pad endpoints nominated for an isolation measurement.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFlyingProbeIsolation {
    id: String,
    check: IsolationCheck,
}

impl SetFlyingProbeIsolation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(board)?;
        board
            .flying_probe
            .isolation_checks
            .insert(self.id, self.check);
        Ok(())
    }
}
