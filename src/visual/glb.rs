mod container;

use super::{
    publish,
    scene::{self, BOARD_HALF, COPPER},
};
use crate::model::{Board, Result};
use serde_json::json;
use std::path::Path;

pub(crate) fn save(board: &Board, revision: u64, path: &Path, report: &Path) -> Result<()> {
    let (geometry, frame) = scene::build(board, false)?;
    let mut scene = container::Scene::default();
    for material in geometry.materials {
        scene.material(&material.name, material.color, material.metallic);
    }
    for mesh in geometry.meshes {
        scene.mesh(&mesh.name, mesh.material, mesh.triangles)?;
    }
    let report_json = json!({
        "revision":revision,
        "frame":{
            "unit":"m","x":"native +X","y":"toward top","z":"native +Y",
            "origin_native_um":[frame.outline.min[0],frame.outline.min[1]],
            "y_zero":"board midplane"
        },
        "thickness_m":{"board":2.0*BOARD_HALF,"copper":COPPER},
        "approximations":["1.6 mm board and 35 um copper thickness are nominal",
            "circular copper and bores are tessellated; drill plating, mask, and legend are omitted",
            "component envelopes and orientation marks are schematic"],
        "approximate_component_bodies":geometry.approximate,
        "missing_component_models":geometry.missing,
        "omitted_board_drills":geometry.omitted_drills,
        "omitted_copper":geometry.omitted_copper
    });
    let bytes = scene.encode()?;
    publish(path, &bytes)?;
    publish(report, &serde_json::to_vec_pretty(&report_json)?)
}
