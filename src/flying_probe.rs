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
        !self.has_reach_plans() && !self.has_lift_plans()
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

    pub(crate) fn has_lift_plans(&self) -> bool {
        !self.lift_plans.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, plan) in &self.reach_plans {
            id(name)?;
            plan.validate()?;
        }
        for (name, plan) in &self.lift_plans {
            id(name)?;
            plan.validate()?;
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
