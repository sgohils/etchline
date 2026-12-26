//! Saved rigid-flex hinge graphs for folded board review.

use crate::model::{Board, LIMIT, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct FoldInspection {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    hinge_graphs: BTreeMap<String, HingeGraph>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    poses: BTreeMap<String, FoldPose>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    component_poses: BTreeMap<String, ComponentFold>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sequences: BTreeMap<String, FoldSequence>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    flat_recoveries: BTreeMap<String, FlatRecovery>,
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
    fn ensure_acyclic(&self) -> Result<()> {
        let dependencies = self.dependencies();
        let order = crate::dependency_order::dependency_order(&dependencies)?;
        if !order.blocked.is_empty() {
            return Err(format!("cannot evaluate cyclic fold hinges {:?}", order.cycle).into());
        }
        Ok(())
    }

    fn transform_flat(
        &self,
        board: &Board,
        angles: &BTreeMap<String, i32>,
        hinge_id: &str,
        flat: [f64; 3],
    ) -> Result<[f64; 3]> {
        let mut location = flat;
        let mut current = Some(hinge_id);
        while let Some(name) = current {
            let hinge = self.hinge(name)?;
            if let Some(&angle) = angles.get(name)
                && angle != 0
            {
                let mut axis = board
                    .flex_construction
                    .axis_endpoints(&hinge.bend_axis_id)?;
                axis.sort();
                location = rotate_about_axis(location, axis, angle);
            }
            current = hinge.parent.as_deref();
        }
        Ok(location)
    }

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
        !self.has_hinge_graphs()
            && !self.has_poses()
            && !self.has_component_poses()
            && !self.has_sequences()
            && !self.has_flat_recoveries()
    }

    fn graph(&self, name: &str) -> Result<&HingeGraph> {
        self.hinge_graphs
            .get(name)
            .ok_or_else(|| format!("unknown fold hinge graph {name:?}").into())
    }

    fn pose(&self, name: &str) -> Result<&FoldPose> {
        self.poses
            .get(name)
            .ok_or_else(|| format!("unknown fold pose {name:?}").into())
    }

    pub(crate) fn flat_recovery_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let recovery = self
            .flat_recoveries
            .get(name)
            .ok_or_else(|| format!("unknown flat pattern recovery {name:?}"))?;
        let pose = self.pose(&recovery.pose_id)?;
        let graph = self.graph(&pose.graph_id)?;
        graph.ensure_acyclic()?;
        let reset_angles = BTreeMap::new();
        let mut restored_all = true;
        let markers = recovery
            .marker_ids
            .iter()
            .map(|id| {
                let marker = pose.markers.get(id).ok_or("missing saved fold marker")?;
                let origin = marker.flat_um.map(f64::from);
                let point = |angles: &BTreeMap<String, i32>| {
                    graph
                        .transform_flat(board, angles, &marker.hinge_id, origin)
                        .map(|position| position.map(|coordinate| coordinate.round() as i64))
                };
                let folded = point(&pose.angles_mdeg)?;
                let restored = point(&reset_angles)?;
                let matched = marker.flat_um.map(i64::from) == restored;
                restored_all &= matched;
                Ok(serde_json::json!({
                    "marker_id":id,"hinge_id":marker.hinge_id,"flat_um":marker.flat_um,
                    "folded_um":folded,"restored_um":restored,"matches_flat":matched,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({
            "revision":revision,"recovery_id":name,"pose_id":recovery.pose_id,"graph_id":pose.graph_id,
            "markers":markers,"outcome":if restored_all { "restored" } else { "coordinate_mismatch" },
        }))
    }

    pub(crate) fn has_sequence_envelope(&self, sequence: &str, envelope: &str) -> bool {
        self.sequences
            .get(sequence)
            .is_some_and(|record| record.envelopes.contains_key(envelope))
    }

    pub(crate) fn sequence_reports(
        &self,
        board: &Board,
        revision: u64,
    ) -> Result<Vec<serde_json::Value>> {
        self.sequences
            .iter()
            .map(|(name, sequence)| {
                let first = self.pose(&sequence.stages[0])?;
                let graph = self.graph(&first.graph_id)?;
                graph.ensure_acyclic()?;
                let mut stages = Vec::with_capacity(sequence.stages.len());
                for pose_id in &sequence.stages {
                    let pose = self.pose(pose_id)?;
                    let envelopes = sequence
                        .envelopes
                        .iter()
                        .map(|(id, envelope)| {
                            envelope
                                .folded_bounds(board, graph, &pose.angles_mdeg)
                                .map(|bounds| (id, bounds))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let mut collisions = Vec::new();
                    for (index, (first, a)) in envelopes.iter().enumerate() {
                        for (second, b) in &envelopes[index + 1..] {
                            if (0..3)
                                .all(|axis| a.max[axis] > b.min[axis] && b.max[axis] > a.min[axis])
                            {
                                collisions.push(serde_json::json!({"envelopes":[first,second]}));
                            }
                        }
                    }
                    stages.push(serde_json::json!({
                        "pose_id":pose_id,"collisions":collisions,
                    }));
                }
                Ok(serde_json::json!({
                    "revision":revision,"sequence_id":name,"graph_id":first.graph_id,
                    "method":"folded_aabb_at_named_poses","stages":stages,
                }))
            })
            .collect()
    }

    pub(crate) fn component_pose_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let record = self
            .component_poses
            .get(name)
            .ok_or_else(|| format!("unknown fold component pose {name:?}"))?;
        let component = board
            .components
            .get(&record.component)
            .ok_or("missing placed fold component")?;
        let pose = self.pose(&record.pose_id)?;
        let graph = self.graph(&pose.graph_id)?;
        graph.ensure_acyclic()?;
        let flat = crate::model::ComponentTransform::from_component(component);
        let folded = |local| {
            let [x, y] = flat.checked_point(local)?;
            graph
                .transform_flat(
                    board,
                    &pose.angles_mdeg,
                    &record.hinge_id,
                    [f64::from(x), f64::from(y), 0.0],
                )
                .map(|point| point.map(|coordinate| coordinate.round() as i64))
        };
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,"side":component.side,
            "flat_origin_um":[component.at[0],component.at[1],0],
            "folded_origin_um":folded([0,0])?,
            "folded_local_x_probe_um":folded([1000,0])?,
            "folded_local_y_probe_um":folded([0,1000])?,
            "probe_offset_um":1000,
        }))
    }

    pub(crate) fn pose_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let pose = self.pose(name)?;
        let graph = self.graph(&pose.graph_id)?;
        graph.ensure_acyclic()?;
        let markers = pose.markers.iter().map(|(id,marker)| {
            let folded = graph.transform_flat(board,&pose.angles_mdeg,&marker.hinge_id,marker.flat_um.map(f64::from))?;
            let folded_um = folded.map(|coordinate| coordinate.round() as i64);
            Ok(serde_json::json!({
                "marker_id":id,"hinge_id":marker.hinge_id,"flat_um":marker.flat_um,"folded_um":folded_um,
            }))
        }).collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({
            "revision":revision,"pose_id":name,"graph_id":pose.graph_id,
            "angles_mdeg":pose.angles_mdeg,"markers":markers,
        }))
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

    pub(crate) fn has_flat_recoveries(&self) -> bool {
        !self.flat_recoveries.is_empty()
    }

    pub(crate) fn has_sequences(&self) -> bool {
        !self.sequences.is_empty()
    }

    pub(crate) fn has_component_poses(&self) -> bool {
        !self.component_poses.is_empty()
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
        for (name, component) in &self.component_poses {
            id(name)?;
            component.validate(board)?;
        }
        for (name, sequence) in &self.sequences {
            id(name)?;
            sequence.validate(self)?;
        }
        for (name, recovery) in &self.flat_recoveries {
            id(name)?;
            recovery.validate(self)?;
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

fn rotate_about_axis(point: [f64; 3], axis: [[i32; 2]; 2], angle_mdeg: i32) -> [f64; 3] {
    let origin = [f64::from(axis[0][0]), f64::from(axis[0][1]), 0.0];
    let dx = f64::from(axis[1][0] - axis[0][0]);
    let dy = f64::from(axis[1][1] - axis[0][1]);
    let length = dx.hypot(dy);
    let ux = dx / length;
    let uy = dy / length;
    let [x, y, z] = std::array::from_fn(|axis| point[axis] - origin[axis]);
    let vector = [x, y, z];
    let cross = [uy * z, -ux * z, ux * y - uy * x];
    let direction = [ux, uy, 0.0];
    let projection = ux * x + uy * y;
    let (sine, cosine) = (f64::from(angle_mdeg) / 1000.0).to_radians().sin_cos();
    // Rotate in flat coordinates. Applying parents afterward carries each child with its island.
    std::array::from_fn(|axis| {
        origin[axis]
            + vector[axis] * cosine
            + cross[axis] * sine
            + direction[axis] * projection * (1.0 - cosine)
    })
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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ComponentFold {
    pose_id: String,
    component: String,
    hinge_id: String,
}

impl ComponentFold {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown placed component {:?}", self.component).into());
        }
        let inspection = &board.fold_inspection;
        let pose = inspection.pose(&self.pose_id)?;
        inspection.graph(&pose.graph_id)?.hinge(&self.hinge_id)?;
        Ok(())
    }
}

/// Associate a placed component with its island hinge in a saved fold pose.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFoldComponentPose {
    id: String,
    component_pose: ComponentFold,
}

impl SetFoldComponentPose {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.component_pose.validate(board)?;
        board
            .fold_inspection
            .component_poses
            .insert(self.id, self.component_pose);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FoldSequence {
    stages: Vec<String>,
    envelopes: BTreeMap<String, FoldEnvelope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FoldEnvelope {
    hinge_id: Option<String>,
    min_um: [i32; 3],
    max_um: [i32; 3],
}

struct EnvelopeBounds {
    min: [i64; 3],
    max: [i64; 3],
}

impl FoldEnvelope {
    fn folded_bounds(
        &self,
        board: &Board,
        graph: &HingeGraph,
        angles: &BTreeMap<String, i32>,
    ) -> Result<EnvelopeBounds> {
        let Some(hinge) = &self.hinge_id else {
            return Ok(EnvelopeBounds {
                min: self.min_um.map(i64::from),
                max: self.max_um.map(i64::from),
            });
        };
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for corner in 0..8 {
            let flat = std::array::from_fn(|axis| {
                f64::from(if corner & (1 << axis) == 0 {
                    self.min_um[axis]
                } else {
                    self.max_um[axis]
                })
            });
            let point = graph.transform_flat(board, angles, hinge, flat)?;
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        Ok(EnvelopeBounds {
            min: min.map(|value| value.floor() as i64),
            max: max.map(|value| value.ceil() as i64),
        })
    }
}

impl FoldSequence {
    fn validate(&self, inspection: &FoldInspection) -> Result<()> {
        if !(2..=32).contains(&self.stages.len()) || !(2..=64).contains(&self.envelopes.len()) {
            return Err("a fold sequence needs 2 to 32 stages and 2 to 64 envelopes".into());
        }
        let first = inspection.pose(&self.stages[0])?;
        let graph = inspection.graph(&first.graph_id)?;
        let mut stages = BTreeSet::new();
        for stage in &self.stages {
            let pose = inspection.pose(stage)?;
            if !stages.insert(stage) || pose.graph_id != first.graph_id {
                return Err(
                    "fold sequence stages need distinct pose IDs from the same hinge graph".into(),
                );
            }
        }
        for (name, envelope) in &self.envelopes {
            id(name)?;
            if let Some(hinge) = &envelope.hinge_id {
                graph.hinge(hinge)?;
            }
            if (0..3).any(|axis| {
                envelope.min_um[axis] < -LIMIT
                    || envelope.max_um[axis] > LIMIT
                    || envelope.min_um[axis] >= envelope.max_um[axis]
            }) {
                return Err(format!(
                    "fold envelope {name:?} needs ordered bounds within the coordinate range"
                )
                .into());
            }
        }
        Ok(())
    }
}

/// Store a finite ordered set of poses and the envelopes to review at each pose.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFoldSequence {
    id: String,
    sequence: FoldSequence,
}

impl SetFoldSequence {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.sequence.validate(&board.fold_inspection)?;
        board
            .fold_inspection
            .sequences
            .insert(self.id, self.sequence);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FlatRecovery {
    pose_id: String,
    marker_ids: BTreeSet<String>,
}

impl FlatRecovery {
    fn validate(&self, inspection: &FoldInspection) -> Result<()> {
        let pose = inspection.pose(&self.pose_id)?;
        if self.marker_ids.is_empty() {
            return Err("a flat pattern recovery needs at least one marker".into());
        }
        for name in &self.marker_ids {
            if !pose.markers.contains_key(name) {
                return Err(format!("unknown flat pattern marker {name:?}").into());
            }
        }
        Ok(())
    }
}

/// Select a saved pose and the markers to inspect with all hinges reset to zero.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFoldFlatRecovery {
    id: String,
    recovery: FlatRecovery,
}

impl SetFoldFlatRecovery {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.recovery.validate(&board.fold_inspection)?;
        board
            .fold_inspection
            .flat_recoveries
            .insert(self.id, self.recovery);
        Ok(())
    }
}
