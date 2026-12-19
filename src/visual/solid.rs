use super::{
    mesh::{Triangle, Vertex},
    publish, scene,
};
use crate::library::Catalog;
use crate::model::{Board, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

mod artifacts;
mod blend;
mod obj;
mod step;
mod stl;
mod three_mf;

pub(crate) enum Format {
    Stl,
    Obj,
    ThreeMf,
    Step,
    Blend,
}

impl Format {
    pub(crate) fn extension(&self) -> &'static str {
        match self {
            Self::Stl => "stl",
            Self::Obj => "obj",
            Self::ThreeMf => "3mf",
            Self::Step => "step",
            Self::Blend => "blend",
        }
    }

    pub(crate) fn filename(&self, revision: u64, board_only: bool) -> String {
        let suffix = if board_only { "-bare" } else { "" };
        let separator = if matches!(self, Self::Obj) { '-' } else { '.' };
        format!("board-r{revision}{suffix}{separator}{}", self.extension())
    }

    pub(crate) fn save(
        self,
        board: &Board,
        revision: u64,
        board_only: bool,
        path: &Path,
        catalogs: &[Catalog],
    ) -> Result<Value> {
        if matches!(self, Self::Step) && !board_only {
            return Err("experimental STEP requires board-only output".into());
        }
        if matches!(self, Self::Step)
            && board
                .profile
                .as_ref()
                .is_some_and(crate::profile::Profile::has_arcs)
        {
            return Err("experimental STEP does not support native board-edge arcs".into());
        }
        if matches!(self, Self::Step)
            && board
                .components
                .values()
                .any(|c| c.pads.values().any(|p| p.slot.is_some()))
        {
            return Err(
                "experimental STEP supports circular holes only; plated slots are unsupported"
                    .into(),
            );
        }
        if matches!(self, Self::Step) && board.holes.values().any(|hole| hole.slot.is_some()) {
            return Err("experimental STEP does not support non-plated board slots".into());
        }
        let (mut scene, frame) = scene::build(board, board_only, false, catalogs)?;
        let depth = frame.size()[1] as f32 / 1000.0;
        let half = scene::board_half_m(board);
        for mesh in &mut scene.meshes {
            for vertex in mesh.triangles.iter_mut().flatten() {
                let [x, y, z] = vertex.map(|value| value * 1000.0);
                *vertex = [x, depth - z, y + half as f32 * 1000.0];
            }
        }
        validate_board(&scene.meshes[0].triangles)?;
        let mut reply = json!({"revision":revision, self.extension():path});
        for (key, entries) in [
            ("approximate_component_bodies", &scene.approximate),
            ("exact_component_models", &scene.exact),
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
            Self::ThreeMf => publish(path, &three_mf::encode(&scene)?)?,
            Self::Blend => publish(path, &blend::encode(&scene)?)?,
            Self::Step => {
                let size = frame.size().map(|um| f64::from(um) / 1000.0);
                let holes: Vec<_> = scene
                    .accepted_drills
                    .iter()
                    .map(|&([x, z], r)| ([x * 1000.0, size[1] - z * 1000.0], r * 1000.0))
                    .collect();
                let height = f64::from(board.thickness_um()) / 1000.0;
                let data = if let Some(profile) = &board.profile {
                    let contours: Vec<_> = profile
                        .contours()
                        .map(|contour| {
                            contour
                                .iter()
                                .map(|&point| {
                                    let [x, y] = frame.position(point);
                                    [x / 1000.0, size[1] - y / 1000.0]
                                })
                                .collect()
                        })
                        .collect();
                    step::encode_profile(height, &contours, &holes)
                } else {
                    step::encode(size, height, &holes)
                };
                publish(path, data.as_bytes())?;
            }
            Self::Obj => {
                let (obj, mtl) = obj::encode(&scene, "board.mtl")?;
                artifacts::publish_directory(
                    path,
                    &[("board.obj", obj.as_bytes()), ("board.mtl", mtl.as_bytes())],
                )?;
                reply["obj"] = json!(path.join("board.obj"));
                reply["mtl"] = json!(path.join("board.mtl"));
            }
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

type Indexed = (Vec<Vertex>, Vec<[usize; 3]>);

fn indexed(triangles: &[Triangle]) -> Result<Indexed> {
    let mut lookup = BTreeMap::new();
    let mut vertices = Vec::new();
    let mut faces = Vec::with_capacity(triangles.len());
    for &triangle in triangles {
        checked_normal(triangle)?;
        faces.push(triangle.map(|point| {
            let key = point.map(|value| if value == 0.0 { 0 } else { value.to_bits() });
            *lookup.entry(key).or_insert_with(|| {
                let index = vertices.len();
                vertices.push(point);
                index
            })
        }));
    }
    Ok((vertices, faces))
}

pub(super) fn validate_board(triangles: &[Triangle]) -> Result<()> {
    let (_, faces) = indexed(triangles)?;
    let mut edges = BTreeMap::new();
    let mut signed_volume = 0.0;
    for ([a, b, c], triangle) in faces.into_iter().zip(triangles) {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            let directions = edges.entry((a.min(b), a.max(b))).or_insert([0, 0]);
            directions[usize::from(a > b)] += 1;
        }
        let [[a, b, c], [d, e, f], [g, h, i]] = triangle.map(|point| point.map(f64::from));
        signed_volume += a * (e * i - f * h) + b * (f * g - d * i) + c * (d * h - e * g);
    }
    if signed_volume <= 0.0 || edges.values().any(|directions| *directions != [1, 1]) {
        return Err("board mesh is open or has inconsistent winding".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_degenerate_nonfinite_and_open_meshes() {
        let good = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(checked_normal(good).is_ok());
        assert!(validate_board(&[good]).is_err());
        assert!(indexed(&[[[1.0; 3]; 3]]).is_err());
        assert!(indexed(&[[[f32::NAN; 3], good[1], good[2]]]).is_err());
    }
}
