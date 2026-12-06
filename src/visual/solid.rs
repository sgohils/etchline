use super::{mesh::Triangle, publish, scene};
use crate::model::{Board, Result};
use serde_json::{Value, json};
use std::path::Path;

mod stl;

pub(crate) enum Format {
    Stl,
}

impl Format {
    pub(crate) fn extension(&self) -> &'static str {
        match self {
            Self::Stl => "stl",
        }
    }

    pub(crate) fn save(
        self,
        board: &Board,
        revision: u64,
        board_only: bool,
        path: &Path,
    ) -> Result<Value> {
        let (mut scene, frame) = scene::build(board, board_only)?;
        let depth = frame.size()[1] as f32 / 1000.0;
        for mesh in &mut scene.meshes {
            for vertex in mesh.triangles.iter_mut().flatten() {
                let [x, y, z] = vertex.map(|value| value * 1000.0);
                *vertex = [x, depth - z, y + scene::BOARD_HALF as f32 * 1000.0];
            }
        }
        let mut reply = json!({"revision":revision, self.extension():path});
        for (key, entries) in [
            ("approximate_component_bodies", &scene.approximate),
            ("missing_component_models", &scene.missing),
            ("omitted_board_drills", &scene.omitted_drills),
            ("omitted_copper", &scene.omitted_copper),
        ] {
            if !entries.is_empty() {
                reply[key] = json!(entries);
            }
        }
        match self {
            Self::Stl => publish(path, &stl::encode(&scene)?)?,
        }
        Ok(reply)
    }
}

fn checked_normal(triangle: Triangle) -> Result<[f32; 3]> {
    if !triangle
        .iter()
        .flatten()
        .all(|coordinate| coordinate.is_finite())
    {
        return Err("non-finite mesh coordinate".into());
    }
    super::mesh::normal(triangle)
        .filter(|normal| normal.iter().all(|coordinate| coordinate.is_finite()))
        .ok_or_else(|| "degenerate mesh triangle".into())
}
