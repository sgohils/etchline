//! Board-local test point planning and probe review inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProbePlanning {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    coverage_objectives: BTreeMap<String, CoverageObjective>,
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

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, objective) in &self.coverage_objectives {
            id(name)?;
            objective.validate(board)?;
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
