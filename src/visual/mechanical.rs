use crate::library::Catalog;
use crate::model::{Board, Result, Side};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(super) struct Bounds {
    pub min_um: [f64; 3],
    pub max_um: [f64; 3],
}

impl Bounds {
    fn at(point: [f64; 3]) -> Self {
        Self {
            min_um: point,
            max_um: point,
        }
    }

    fn include(&mut self, point: [f64; 3]) {
        for (axis, value) in point.into_iter().enumerate() {
            self.min_um[axis] = self.min_um[axis].min(value);
            self.max_um[axis] = self.max_um[axis].max(value);
        }
    }
}

#[derive(Serialize)]
pub(super) struct ComponentEnvelope {
    pub side: Side,
    pub geometry: &'static str,
    pub bounds: Option<Bounds>,
    pub height_above_face_um: Option<f64>,
}

pub(super) fn component_envelopes(
    board: &Board,
    catalogs: &[Catalog],
) -> Result<BTreeMap<String, ComponentEnvelope>> {
    if board.components.is_empty() {
        return Ok(BTreeMap::new());
    }
    let (scene, frame) = super::scene::build(board, false, true, catalogs)?;
    let mut bounds = BTreeMap::<_, Bounds>::new();
    for mesh in scene.meshes {
        let Some((_, part)) = mesh.name.split_once("/body/") else {
            continue;
        };
        let reference = part.split('/').next().expect("body reference");
        for [x, height, y] in mesh.triangles.into_iter().flatten() {
            let origin = frame.outline.min;
            let point = [
                f64::from(x) * 1e6 + f64::from(origin[0]),
                f64::from(y) * 1e6 + f64::from(origin[1]),
                f64::from(height) * 1e6,
            ]
            .map(|value| (value * 1000.0).round() / 1000.0);
            bounds
                .entry(reference.to_owned())
                .or_insert_with(|| Bounds::at(point))
                .include(point);
        }
    }
    let half = f64::from(board.thickness_um()) / 2.0;
    Ok(board
        .components
        .iter()
        .map(|(reference, component)| {
            let bounds = bounds.remove(reference);
            let height_above_face_um = bounds.map(|bounds| match component.side {
                Side::Top => (bounds.max_um[2] - half).max(0.0),
                Side::Bottom => (-bounds.min_um[2] - half).max(0.0),
            });
            let geometry = if scene.exact.contains(reference) {
                "exact_model"
            } else if bounds.is_some() {
                "nominal_envelope"
            } else {
                "unavailable"
            };
            (
                reference.clone(),
                ComponentEnvelope {
                    side: component.side,
                    geometry,
                    bounds,
                    height_above_face_um,
                },
            )
        })
        .collect())
}

fn height_issues(board: &Board, components: &BTreeMap<String, ComponentEnvelope>) -> Vec<Value> {
    let mut issues = Vec::new();
    for (name, region) in &board.mechanical.height_regions {
        for (reference, component) in components {
            if component.side != region.side {
                continue;
            }
            let Some(bounds) = component.bounds else {
                continue;
            };
            let height = component.height_above_face_um.expect("bounded height");
            if (0..2).all(|axis| {
                bounds.min_um[axis] < f64::from(region.bounds.max[axis])
                    && bounds.max_um[axis] > f64::from(region.bounds.min[axis])
            }) && height > f64::from(region.max_height_um)
            {
                issues.push(json!({"id":format!("height_region/{name}/{reference}"),
                    "code":"height_region_exceeded","region":name,"reference":reference,
                    "side":component.side,"height_um":height,"allowed_um":region.max_height_um,
                    "excess_um":height-f64::from(region.max_height_um)}));
            }
        }
    }
    issues
}

pub(crate) fn report(board: &Board, catalogs: &[Catalog]) -> Result<Value> {
    let half = f64::from(board.thickness_um()) / 2.0;
    let components = component_envelopes(board, catalogs)?;
    Ok(json!({
        "board_thickness_um":board.thickness_um(),
        "face_elevations_um":{"top":half,"bottom":-half},
        "components":components,
        "issues":height_issues(board,&components),
        "height_regions":board.mechanical.height_regions,
    }))
}
