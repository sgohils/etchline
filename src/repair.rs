//! Board-local repair sequence plans.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RepairFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sequences: BTreeMap<String, RemovalSequence>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    access_regions: BTreeMap<String, ToolAccessRegion>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    orientations: BTreeMap<String, ReplacementOrientation>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    heat_exposures: BTreeMap<String, HeatExposure>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    post_repair_checks: BTreeMap<String, PostRepairCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RemovalSequence {
    requires_removed: BTreeMap<String, BTreeSet<String>>,
}

impl RemovalSequence {
    fn cycle_participants(&self) -> Vec<&str> {
        self.requires_removed
            .iter()
            .filter_map(|(root, prerequisites)| {
                let mut unseen = prerequisites.iter().collect::<Vec<_>>();
                let mut visited = BTreeSet::new();
                while let Some(id) = unseen.pop() {
                    if id == root {
                        return Some(root.as_str());
                    }
                    if visited.insert(id) {
                        unseen.extend(&self.requires_removed[id]);
                    }
                }
                None
            })
            .collect()
    }

    fn validate(&self) -> Result<()> {
        if !(1..=128).contains(&self.requires_removed.len()) {
            return Err("a repair sequence requires 1 to 128 targets".into());
        }
        for (target, prerequisites) in &self.requires_removed {
            id(target)?;
            for needed in prerequisites {
                if needed == target || !self.requires_removed.contains_key(needed) {
                    return Err(
                        format!("invalid removal prerequisite {needed:?} for {target:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemovalOrderRequest {
    pub(crate) sequence: String,
    pub(crate) order: Vec<String>,
    #[serde(default)]
    pub(crate) evidence: bool,
}

impl RepairFixture {
    pub(crate) fn removal_order_review(
        &self,
        board: &Board,
        revision: u64,
        request: &RemovalOrderRequest,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let plan = self
            .sequences
            .get(&request.sequence)
            .ok_or_else(|| format!("unknown repair sequence {:?}", request.sequence))?;
        let targets = request.order.iter().collect::<BTreeSet<_>>();
        if request.order.len() != plan.requires_removed.len()
            || targets.len() != request.order.len()
            || !plan.requires_removed.keys().all(|id| targets.contains(id))
        {
            return Err("removal review requires each stored target exactly once".into());
        }
        let mut removed = BTreeSet::new();
        let mut steps = Vec::new();
        let mut blocked = None;
        for (index, target) in request.order.iter().enumerate() {
            let waiting = plan.requires_removed[target]
                .difference(&removed)
                .collect::<Vec<_>>();
            let row = json!({"target":target,"index":index,"missing_prerequisites":waiting});
            if !waiting.is_empty() {
                blocked = Some(row);
                break;
            }
            steps.push(row);
            removed.insert(target.clone());
        }
        let cycle = plan.cycle_participants();
        let status = if !cycle.is_empty() {
            "blocked_by_cycle"
        } else if blocked.is_some() {
            "blocked"
        } else {
            "satisfied"
        };
        let objects = plan
            .requires_removed
            .keys()
            .map(|id| {
                let component = board.components.get(id);
                (
                    id,
                    json!({"reference":id,"part":component.map(|item|&item.part),
                "position_um":component.map(|item|item.at),"placed":component.is_some()}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        Ok(
            json!({"revision":revision,"sequence_id":request.sequence,"order":request.order,
            "steps":steps,"status":status,"blocked_step":blocked,"cycle_participants":cycle,
            "objects":objects,"requires_removed":plan.requires_removed,
            "rule":"prerequisites_must_precede_the_dependent_step"}),
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.has_sequences()
            && !self.has_access_regions()
            && !self.has_orientations()
            && !self.has_heat_exposures()
            && !self.has_post_repair_checks()
    }

    pub(crate) fn removal_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let plan = self
            .sequences
            .get(name)
            .ok_or_else(|| format!("unknown repair sequence {name:?}"))?;
        let mut pending: BTreeSet<_> = plan.requires_removed.keys().cloned().collect();
        let mut order = Vec::with_capacity(pending.len());
        while let Some(next) = pending
            .iter()
            .find(|target| plan.requires_removed[*target].is_disjoint(&pending))
            .cloned()
        {
            pending.remove(&next);
            order.push(next);
        }
        Ok(serde_json::json!({
            "revision":revision,"sequence_id":name,"inputs":plan,"removal_order":order,
            "blocked_targets":pending,
            "outcome":if pending.is_empty() { "ordered" } else { "blocked_by_cycle" },
        }))
    }

    pub(crate) fn has_sequences(&self) -> bool {
        !self.sequences.is_empty()
    }

    pub(crate) fn tool_access_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::pour::polygon::{boolean, corners};
        use i_overlay::core::overlay_rule::OverlayRule;
        let region = self
            .access_regions
            .get(name)
            .ok_or_else(|| format!("unknown repair tool access {name:?}"))?;
        let sweep = corners(region.bounds_um).to_vec();
        let courtyards = crate::placement::courtyards(board);
        let obstacles: Vec<_> = courtyards
            .outlines
            .iter()
            .filter_map(|(component, faces)| {
                let contours = faces.get(&region.face)?;
                (*component != region.target
                    && contours.iter().any(|contour| {
                        !boolean([&sweep], [contour], OverlayRule::Intersect).is_empty()
                    }))
                .then_some(*component)
            })
            .collect();
        let missing: Vec<_> = courtyards
            .missing
            .into_iter()
            .filter(|component| {
                *component != region.target && board.components[*component].side == region.face
            })
            .collect();
        let outcome = if !obstacles.is_empty() {
            "approach_blocked"
        } else if !missing.is_empty() {
            "incomplete_courtyard_data"
        } else {
            "approach_clear"
        };
        Ok(serde_json::json!({
            "revision":revision,"region_id":name,"inputs":region,
            "blocking_components":obstacles,"components_missing_courtyards":missing,"outcome":outcome,
        }))
    }

    pub(crate) fn has_access_regions(&self) -> bool {
        !self.access_regions.is_empty()
    }

    pub(crate) fn orientation_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        use crate::model::{ComponentTransform, Point};
        let orientation = self
            .orientations
            .get(name)
            .ok_or_else(|| format!("unknown replacement orientation {name:?}"))?;
        let component = &board.components[&orientation.target];
        let footprint = board.footprint(
            &component.part,
            component.library_revision,
            crate::parts::get,
        )?;
        let ends = match &component.local_geometry {
            Some(geometry) => geometry
                .pads
                .get(&orientation.pin_one_pad)
                .map(|pad| (pad.a, pad.b)),
            None => footprint
                .pads
                .get(&orientation.pin_one_pad)
                .map(|pad| (pad.a, pad.b)),
        };
        let (a, b) =
            ends.ok_or_else(|| format!("missing local pin-one pad {:?}", orientation.pin_one_pad))?;
        let center: Point = std::array::from_fn(|axis| i32::midpoint(a[axis], b[axis]));
        let old = ComponentTransform::from_component(component).checked_point(center)?;
        let replacement =
            ComponentTransform::from_mdeg(component.at, orientation.rotation_mdeg, component.side)
                .checked_point(center)?;
        Ok(serde_json::json!({
            "revision":revision,"orientation_id":name,"inputs":orientation,"side":component.side,
            "pin_one_endpoint":format!("{}.{}",orientation.target,orientation.pin_one_pad),
            "original_pin_one_um":old,"replacement_pin_one_um":replacement,
            "outcome":"pin_one_located",
        }))
    }

    pub(crate) fn has_orientations(&self) -> bool {
        !self.orientations.is_empty()
    }

    pub(crate) fn heat_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .heat_exposures
            .get(name)
            .ok_or_else(|| format!("unknown heat exposure record {name:?}"))?;
        let total = u64::from(record.prior_cycles) + record.completed_repairs.len() as u64;
        Ok(serde_json::json!({
            "revision":revision,"exposure_id":name,"inputs":record,
            "total_cycles":total,"outcome":"cycles_counted",
        }))
    }

    pub(crate) fn heat_ids(&self) -> impl Iterator<Item = &str> {
        self.heat_exposures.keys().map(String::as_str)
    }

    pub(crate) fn post_repair_report(
        &self,
        revision: u64,
        name: &str,
        current_installation: &str,
    ) -> Result<serde_json::Value> {
        let check = self
            .post_repair_checks
            .get(name)
            .ok_or_else(|| format!("unknown post-repair check {name:?}"))?;
        if current_installation.trim().is_empty() {
            return Err("current installation identity cannot be empty".into());
        }
        let same_installation = check.installation == current_installation;
        Ok(serde_json::json!({
            "revision":revision,"check_id":name,"inputs":check,
            "current_installation":current_installation,
            "continuity_result":check.continuity_result,
            "continuity_pending":!same_installation,
            "outcome":if same_installation {"recorded_check_current"} else {"replacement_requires_recheck"},
        }))
    }

    pub(crate) fn has_post_repair_checks(&self) -> bool {
        !self.post_repair_checks.is_empty()
    }

    pub(crate) fn has_heat_exposures(&self) -> bool {
        !self.heat_exposures.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, region) in &self.access_regions {
            id(name)?;
            region.validate(board)?;
        }
        for (name, region) in &self.orientations {
            id(name)?;
            region.validate(board)?;
        }
        for (name, check) in &self.post_repair_checks {
            id(name)?;
            check.validate()?;
        }
        for (name, region) in &self.heat_exposures {
            id(name)?;
            region.validate(board)?;
        }
        for (name, record) in &self.sequences {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Store targets and the required removals before each target.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRemovalSequence {
    id: String,
    record: RemovalSequence,
}

impl SetRemovalSequence {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.repair_fixture.sequences.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ToolAccessRegion {
    target: String,
    face: crate::model::Side,
    bounds_um: crate::model::Rect,
}

impl ToolAccessRegion {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.target) {
            return Err(format!("unknown repair target {:?}", self.target).into());
        }
        let bounds = self.bounds_um;
        let range = -crate::model::LIMIT..=crate::model::LIMIT;
        if (0..2).any(|axis| {
            bounds.min[axis] >= bounds.max[axis]
                || !range.contains(&bounds.min[axis])
                || !range.contains(&bounds.max[axis])
        }) {
            return Err("tool access bounds_um must form a valid board rectangle".into());
        }
        Ok(())
    }
}

/// Save the planar sweep of a repair tool on the selected board face.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetRepairToolAccess {
    id: String,
    region: ToolAccessRegion,
}

impl SetRepairToolAccess {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.region.validate(board)?;
        board
            .repair_fixture
            .access_regions
            .insert(self.id, self.region);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReplacementOrientation {
    target: String,
    rotation_mdeg: i32,
    pin_one_pad: String,
}

impl ReplacementOrientation {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(0..360_000).contains(&self.rotation_mdeg) {
            return Err("replacement rotation_mdeg must be in 0 through 359999".into());
        }
        board.pad(&format!("{}.{}", self.target, self.pin_one_pad))?;
        Ok(())
    }
}

/// Save the replacement rotation and explicitly nominated pin-one pad.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReplacementOrientation {
    id: String,
    orientation: ReplacementOrientation,
}

impl SetReplacementOrientation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.orientation.validate(board)?;
        board
            .repair_fixture
            .orientations
            .insert(self.id, self.orientation);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HeatExposure {
    target: String,
    completed_repairs: BTreeSet<String>,
    prior_cycles: u32,
}

impl HeatExposure {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.target) {
            return Err(format!("unknown heat exposure target {:?}", self.target).into());
        }
        if self.completed_repairs.len() > 1000 {
            return Err("heat exposure allows up to 1000 recorded repairs".into());
        }
        for event in &self.completed_repairs {
            id(event)?;
        }
        Ok(())
    }
}

/// Save a recorded set of local repair heat cycles.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHeatExposure {
    id: String,
    exposure: HeatExposure,
}

impl SetHeatExposure {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.exposure.validate(board)?;
        board
            .repair_fixture
            .heat_exposures
            .insert(self.id, self.exposure);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PostRepairCheck {
    installation: String,
    continuity_result: String,
}

impl PostRepairCheck {
    fn validate(&self) -> Result<()> {
        id(&self.installation)?;
        if self.continuity_result.trim().is_empty() || self.continuity_result.len() > 4096 {
            return Err("continuity_result must contain 1 to 4096 bytes".into());
        }
        Ok(())
    }
}

/// Save a named installation and its recorded continuity check result.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPostRepairCheck {
    id: String,
    check: PostRepairCheck,
}

impl SetPostRepairCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate()?;
        board
            .repair_fixture
            .post_repair_checks
            .insert(self.id, self.check);
        Ok(())
    }
}
