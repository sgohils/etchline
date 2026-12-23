//! Saved rigid-flex hinge graphs for folded board review.

use crate::model::{Board, LIMIT, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FoldInspection {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hinge_graphs: BTreeMap<String, HingeGraph>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    poses: BTreeMap<String, FoldPose>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HingeGraph {
    hinges: BTreeMap<String, Hinge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Hinge {
    bend_axis_id: String,
    parent: Option<String>,
}

impl HingeGraph {
    fn dependencies(&self) -> BTreeMap<String, std::collections::BTreeSet<String>> {
        self.hinges
            .iter()
            .map(|(name, hinge)| (name.clone(), hinge.parent.iter().cloned().collect()))
            .collect()
    }
}

impl HingeGraph {
    fn validate(&self, board: &Board) -> Result<()> {
        if !(1..=256).contains(&self.hinges.len()) {
            return Err("a fold graph requires 1 to 256 hinges".into());
        }
        for (name, hinge) in &self.hinges {
            id(name)?;
            board
                .flex_construction
                .axis_endpoints(&hinge.bend_axis_id)?;
            if let Some(parent) = &hinge.parent
                && !self.hinges.contains_key(parent)
            {
                return Err(format!("unknown parent hinge {parent:?} for {name:?}").into());
            }
        }
        Ok(())
    }
}

impl FoldInspection {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_hinge_graphs() && !self.has_poses()
    }

    fn graph(&self, name: &str) -> Result<&HingeGraph> {
        self.hinge_graphs
            .get(name)
            .ok_or_else(|| format!("unknown fold hinge graph {name:?}").into())
    }

    pub(crate) fn hinge_graph_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let graph = self.graph(name)?;
        let dependencies = graph.dependencies();
        let order = crate::dependency_order::dependency_order(&dependencies)?;
        let can_fold = order.blocked.is_empty();
        Ok(serde_json::json!({
            "revision":revision,"graph_id":name,"hinges":graph.hinges,"can_fold":can_fold,
            "fold_order":can_fold.then_some(order.ready_order),"cycle":order.cycle,
            "outcome":if can_fold { "acyclic" } else { "cyclic" },
        }))
    }

    pub(crate) fn has_poses(&self) -> bool {
        !self.poses.is_empty()
    }

    pub(crate) fn has_hinge_graphs(&self) -> bool {
        !self.hinge_graphs.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, graph) in &self.hinge_graphs {
            id(name)?;
            graph.validate(board)?;
        }
        for (name, pose) in &self.poses {
            id(name)?;
            pose.validate(self)?;
        }
        Ok(())
    }
}

/// Record hinge axes and their parent relationships in the same fold graph.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFoldHingeGraph {
    id: String,
    graph: HingeGraph,
}

impl SetFoldHingeGraph {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.graph.validate(board)?;
        board
            .fold_inspection
            .hinge_graphs
            .insert(self.id, self.graph);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FoldPose {
    graph_id: String,
    angles_mdeg: BTreeMap<String, i32>,
    markers: BTreeMap<String, FoldMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FoldMarker {
    hinge_id: String,
    flat_um: [i32; 3],
}

impl HingeGraph {
    fn hinge(&self, name: &str) -> Result<&Hinge> {
        self.hinges
            .get(name)
            .ok_or_else(|| format!("unknown fold hinge {name:?}").into())
    }
}

impl FoldPose {
    fn validate(&self, inspection: &FoldInspection) -> Result<()> {
        let graph = inspection.graph(&self.graph_id)?;
        if self.markers.len() > 1000 {
            return Err("a fold pose supports at most 1000 markers".into());
        }
        for (hinge, angle) in &self.angles_mdeg {
            graph.hinge(hinge)?;
            if !(-180_000..=180_000).contains(angle) {
                return Err("fold angles must be from -180000 to 180000 millidegrees".into());
            }
        }
        for (name, marker) in &self.markers {
            id(name)?;
            graph.hinge(&marker.hinge_id)?;
            if marker
                .flat_um
                .iter()
                .any(|value| !(-LIMIT..=LIMIT).contains(value))
            {
                return Err("fold marker outside the authored coordinate range".into());
            }
        }
        Ok(())
    }
}

/// Save the signed hinge angles and flat reference points for a fold pose.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFoldPose {
    id: String,
    pose: FoldPose,
}

impl SetFoldPose {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.pose.validate(&board.fold_inspection)?;
        board.fold_inspection.poses.insert(self.id, self.pose);
        Ok(())
    }
}
