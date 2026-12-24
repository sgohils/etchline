//! Authored sequential lamination data for high-density interconnect review.

use crate::model::{Board, LIMIT, Point, Result, ViaSpan, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct HdiConstruction {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lamination_plans: BTreeMap<String, LaminationPlan>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    laser_drills: BTreeMap<String, LaserDrill>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    capture_stacks: BTreeMap<String, CaptureStack>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    stagger_checks: BTreeMap<String, StaggerCheck>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    via_fill_requirements: BTreeMap<String, ViaFillRequirement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaminationPlan {
    stages: Vec<LaminationStage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaminationStage {
    id: String,
    present_layers: BTreeSet<String>,
    buried_spans: BTreeMap<String, ViaSpan>,
}

impl LaminationPlan {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=64).contains(&self.stages.len()) {
            return Err("a lamination plan requires 1 to 64 ordered stages".into());
        }
        let layers: BTreeSet<_> = board.copper_layer_names().collect();
        let mut ids = BTreeSet::new();
        let mut previous: Option<&LaminationStage> = None;
        for stage in &self.stages {
            id(&stage.id)?;
            if !ids.insert(&stage.id) || stage.present_layers.is_empty() {
                return Err("lamination stages require unique IDs and at least one layer".into());
            }
            if previous
                .is_some_and(|earlier| !earlier.present_layers.is_subset(&stage.present_layers))
            {
                return Err(format!(
                    "lamination stage {:?} removes a previously present layer",
                    stage.id
                )
                .into());
            }
            for layer in &stage.present_layers {
                if !layers.contains(layer.as_str()) {
                    return Err(format!("unknown lamination layer {layer:?}").into());
                }
            }
            for (name, span) in &stage.buried_spans {
                id(name)?;
                span.indices(&board.inner_copper_layers)?;
                if !stage.present_layers.contains(&span.from)
                    || !stage.present_layers.contains(&span.to)
                {
                    return Err(format!(
                        "buried span {name:?} uses a layer absent from stage {:?}",
                        stage.id
                    )
                    .into());
                }
            }
            previous = Some(stage);
        }
        Ok(())
    }
}

impl HdiConstruction {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_lamination_plans()
            && !self.has_laser_drills()
            && !self.has_capture_stacks()
            && !self.has_stagger_checks()
            && !self.has_fill_requirements()
    }

    fn plan(&self, name: &str) -> Result<&LaminationPlan> {
        self.lamination_plans
            .get(name)
            .ok_or_else(|| format!("unknown lamination plan {name:?}").into())
    }

    fn drill(&self, name: &str) -> Result<&LaserDrill> {
        self.laser_drills
            .get(name)
            .ok_or_else(|| format!("unknown HDI laser drill {name:?}").into())
    }

    pub(crate) fn via_fill_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let requirement = self
            .via_fill_requirements
            .get(name)
            .ok_or_else(|| format!("unknown HDI fill requirement {name:?}"))?;
        let via = board
            .vias
            .get(&requirement.via_id)
            .ok_or("missing HDI via")?;
        let pad = board.pad(&requirement.ball_pad)?;
        let under_ball = via.reaches(pad.side)
            && crate::geometry::pad_copper(pad).signed_distance(via.at) <= 0.0;
        let outcome = match (under_ball, requirement.fill) {
            (false, _) => "not_under_declared_ball",
            (true, ViaFillState::Filled) => "filled_as_declared",
            (true, ViaFillState::Open | ViaFillState::Unspecified) => "needs_review",
        };
        Ok(serde_json::json!({
            "revision":revision,"requirement_id":name,"inputs":requirement,"via_center_um":via.at,
            "ball_face":pad.side,"under_ball":under_ball,"outcome":outcome,
        }))
    }

    pub(crate) fn stagger_reports(&self, revision: u64) -> Vec<serde_json::Value> {
        self.stagger_checks.iter().map(|(name,check)| {
            let [first,second] = check.centers_um;
            let distance_squared: u64 = (0..2).map(|axis| u64::from(first[axis].abs_diff(second[axis])).pow(2)).sum();
            let minimum_squared = u64::from(check.minimum_um).pow(2);
            serde_json::json!({
                "revision":revision,"check_id":name,"inputs":check,"distance_squared_um2":distance_squared,
                "coincident":distance_squared == 0,
                "outcome":if distance_squared < minimum_squared { "below_minimum" } else { "within_limit" },
            })
        }).collect()
    }

    pub(crate) fn capture_stack_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let stack = self
            .capture_stacks
            .get(name)
            .ok_or_else(|| format!("unknown HDI capture stack {name:?}"))?;
        let drills = stack
            .drill_ids
            .iter()
            .map(|id| self.drill(id))
            .collect::<Result<Vec<_>>>()?;
        let required: BTreeSet<_> = drills
            .iter()
            .flat_map(|drill| [drill.span.from.as_str(), drill.span.to.as_str()])
            .collect();
        let required_layers: Vec<_> = board
            .copper_layer_names()
            .filter(|layer| required.contains(layer))
            .collect();
        let missing: Vec<_> = required_layers
            .iter()
            .copied()
            .filter(|layer| !stack.land_layers.contains(*layer))
            .collect();
        let gaps: Vec<_> = drills
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0].span.to != pair[1].span.from)
            .map(|(index, pair)| {
                serde_json::json!({
                    "first":stack.drill_ids[index],"second":stack.drill_ids[index+1],
                    "first_end":pair[0].span.to,"second_start":pair[1].span.from,
                })
            })
            .collect();
        let blocked = !missing.is_empty() || !gaps.is_empty();
        Ok(serde_json::json!({
            "revision":revision,"stack_id":name,"inputs":stack,"required_layers":required_layers,
            "missing_lands":missing,"span_gaps":gaps,
            "outcome":if blocked { "blocked" } else { "lands_present" },
        }))
    }

    pub(crate) fn laser_drill_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let drill = self.drill(name)?;
        let stage = self.plan(&drill.plan_id)?.stage(&drill.stage_id)?;
        let layers: Vec<_> = board
            .copper_layer_names()
            .filter(|layer| stage.present_layers.contains(*layer))
            .collect();
        let first = layers.first().ok_or("laser drill stage has no layers")?;
        let last = layers.last().ok_or("laser drill stage has no layers")?;
        let target = if drill.entry_layer == drill.span.from {
            &drill.span.to
        } else {
            &drill.span.from
        };
        let outcome = if drill.entry_layer != *first && drill.entry_layer != *last {
            "entry_not_exposed"
        } else if target.as_str() == *first || target.as_str() == *last {
            "through_span"
        } else {
            "blind_entry_exposed"
        };
        Ok(serde_json::json!({
            "revision":revision,"drill_id":name,"inputs":drill,"exposed_layers":[first,last],
            "target_layer":target,"outcome":outcome,
        }))
    }

    pub(crate) fn lamination_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let plan = self.plan(name)?;
        let first_outer_stage = plan.stages.iter().position(|stage| {
            stage.present_layers.contains("top") || stage.present_layers.contains("bottom")
        });
        let stages: Vec<_> = plan
            .stages
            .iter()
            .enumerate()
            .map(|(index, stage)| {
                let layers: Vec<_> = board
                    .copper_layer_names()
                    .filter(|layer| stage.present_layers.contains(*layer))
                    .collect();
                serde_json::json!({
                    "stage_id":stage.id,"layers":layers,"buried_spans":stage.buried_spans,
                    "before_outer_buildup":first_outer_stage.is_some_and(|outer| index < outer),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"plan_id":name,"stages":stages,"outcome":"resolved",
            "first_outer_stage":first_outer_stage.map(|index| &plan.stages[index].id),
        }))
    }

    pub(crate) fn has_fill_requirements(&self) -> bool {
        !self.via_fill_requirements.is_empty()
    }

    pub(crate) fn has_stagger_checks(&self) -> bool {
        !self.stagger_checks.is_empty()
    }

    pub(crate) fn has_capture_stacks(&self) -> bool {
        !self.capture_stacks.is_empty()
    }

    pub(crate) fn has_laser_drills(&self) -> bool {
        !self.laser_drills.is_empty()
    }

    pub(crate) fn has_lamination_plans(&self) -> bool {
        !self.lamination_plans.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, plan) in &self.lamination_plans {
            id(name)?;
            plan.validate(board)?;
        }
        for (name, drill) in &self.laser_drills {
            id(name)?;
            drill.validate(board)?;
        }
        for (name, stack) in &self.capture_stacks {
            id(name)?;
            stack.validate(board)?;
        }
        for (name, check) in &self.stagger_checks {
            id(name)?;
            check.validate(self)?;
        }
        for (name, requirement) in &self.via_fill_requirements {
            id(name)?;
            requirement.validate(board)?;
        }
        Ok(())
    }
}

/// Save sequential stages of present copper layers and named buried spans.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiLaminationPlan {
    id: String,
    plan: LaminationPlan,
}

impl SetHdiLaminationPlan {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.plan.validate(board)?;
        board
            .hdi_construction
            .lamination_plans
            .insert(self.id, self.plan);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LaserDrill {
    plan_id: String,
    stage_id: String,
    entry_layer: String,
    span: ViaSpan,
}

impl LaminationPlan {
    fn stage(&self, name: &str) -> Result<&LaminationStage> {
        self.stages
            .iter()
            .find(|stage| stage.id == name)
            .ok_or_else(|| format!("unknown lamination stage {name:?}").into())
    }
}

impl LaserDrill {
    fn validate(&self, board: &Board) -> Result<()> {
        let stage = board
            .hdi_construction
            .plan(&self.plan_id)?
            .stage(&self.stage_id)?;
        self.span.indices(&board.inner_copper_layers)?;
        if !stage.present_layers.contains(&self.span.from)
            || !stage.present_layers.contains(&self.span.to)
        {
            return Err(
                "laser drill endpoints must be present in the selected lamination stage".into(),
            );
        }
        if self.entry_layer != self.span.from && self.entry_layer != self.span.to {
            return Err("laser drill entry_layer must name one end of its span".into());
        }
        Ok(())
    }
}

/// Record the intended entry face and via span for a staged laser drill.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiLaserDrill {
    id: String,
    drill: LaserDrill,
}

impl SetHdiLaserDrill {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.drill.validate(board)?;
        board
            .hdi_construction
            .laser_drills
            .insert(self.id, self.drill);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CaptureStack {
    drill_ids: Vec<String>,
    land_layers: BTreeSet<String>,
}

impl CaptureStack {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=64).contains(&self.drill_ids.len()) {
            return Err("a capture stack needs 1 to 64 staged drills".into());
        }
        let mut seen = BTreeSet::new();
        for name in &self.drill_ids {
            board.hdi_construction.drill(name)?;
            if !seen.insert(name) {
                return Err(format!("duplicate capture stack drill {name:?}").into());
            }
        }
        for layer in &self.land_layers {
            if !board
                .copper_layer_names()
                .any(|candidate| candidate == layer)
            {
                return Err(format!("unknown capture land layer {layer:?}").into());
            }
        }
        Ok(())
    }
}

/// Save the declared microvia stack and the layers with capture lands.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiCaptureStack {
    id: String,
    stack: CaptureStack,
}

impl SetHdiCaptureStack {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.stack.validate(board)?;
        board
            .hdi_construction
            .capture_stacks
            .insert(self.id, self.stack);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StaggerCheck {
    drills: [String; 2],
    centers_um: [Point; 2],
    minimum_um: u32,
}

impl StaggerCheck {
    fn validate(&self, construction: &HdiConstruction) -> Result<()> {
        if self.drills[0] == self.drills[1] || self.minimum_um == 0 {
            return Err(
                "HDI stagger checks need two distinct drills and a positive minimum".into(),
            );
        }
        for drill in &self.drills {
            construction.drill(drill)?;
        }
        if self
            .centers_um
            .iter()
            .flatten()
            .any(|value| !(-LIMIT..=LIMIT).contains(value))
        {
            return Err("HDI stagger centers exceed the board coordinate range".into());
        }
        Ok(())
    }
}

/// Store the drill centers and the specified minimum planar stagger.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiStaggerCheck {
    id: String,
    check: StaggerCheck,
}

impl SetHdiStaggerCheck {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.check.validate(&board.hdi_construction)?;
        board
            .hdi_construction
            .stagger_checks
            .insert(self.id, self.check);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ViaFillRequirement {
    via_id: String,
    ball_pad: String,
    fill: ViaFillState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ViaFillState {
    Open,
    Filled,
    Unspecified,
}

impl ViaFillRequirement {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.vias.contains_key(&self.via_id) {
            return Err(format!("unknown via fill requirement target {:?}", self.via_id).into());
        }
        board.pad(&self.ball_pad)?;
        Ok(())
    }
}

/// Record the fill state of a via at a declared solder ball land.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetHdiViaFillRequirement {
    id: String,
    requirement: ViaFillRequirement,
}

impl SetHdiViaFillRequirement {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.requirement.validate(board)?;
        board
            .hdi_construction
            .via_fill_requirements
            .insert(self.id, self.requirement);
        Ok(())
    }
}
