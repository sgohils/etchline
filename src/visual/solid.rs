use super::{
    mesh::{Triangle, Vertex},
    publish, scene,
};
use crate::library::Catalog;
use crate::model::{Board, ComponentTransform, Result, Side};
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
        let mut reply =
            json!({"revision":revision, self.extension():crate::native_path::encode(path)});
        if matches!(self, Self::Step)
            && let Some(profile) = &board.profile
            && profile.has_arcs()
        {
            reply["tessellated_board_arcs"] = json!({
                "count": profile.arc_count(),
                "tolerance_um": crate::profile::ARC_TOLERANCE_UM,
            });
        }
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
        if !board_only && !board.imported_models.omissions.is_empty() {
            reply["imported_model_omissions"] = json!(board.imported_models.omissions);
        }
        if !scene.imported_models.is_empty() {
            reply["imported_component_models"] = json!(scene.imported_models);
        }
        match self {
            Self::Stl => publish(path, &stl::encode(&scene)?)?,
            Self::ThreeMf => publish(path, &three_mf::encode(&scene)?)?,
            Self::Blend => publish(path, &blend::encode(&scene)?)?,
            Self::Step => {
                let size = frame.size().map(|um| f64::from(um) / 1000.0);
                let bores: Vec<_> = scene
                    .accepted_drills
                    .iter()
                    .map(|&([ax, az], [bx, bz], r)| {
                        (
                            [
                                [ax * 1000.0, size[1] - az * 1000.0],
                                [bx * 1000.0, size[1] - bz * 1000.0],
                            ],
                            r * 1000.0,
                        )
                    })
                    .collect();
                let holes: Vec<_> = bores
                    .iter()
                    .filter(|(ends, _)| ends[0] == ends[1])
                    .map(|(ends, radius)| (ends[0], *radius))
                    .collect();
                let mut contours = board
                    .profile
                    .as_ref()
                    .map(|profile| {
                        profile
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
                            .collect::<Vec<Vec<[f64; 2]>>>()
                    })
                    .unwrap_or_default();
                for (ends, radius) in &bores {
                    if ends[0] != ends[1] {
                        contours.push(slot_contour(*ends, *radius));
                    }
                }
                let components = if board_only {
                    Vec::new()
                } else {
                    component_envelopes(board, &frame, size)
                };
                let envelope_refs: std::collections::BTreeSet<_> = components
                    .iter()
                    .filter_map(|component| component.name.strip_prefix("Component "))
                    .collect();
                let height = f64::from(board.thickness_um()) / 1000.0;
                let mut models = Vec::new();
                let mut diagnostics = std::collections::BTreeMap::new();
                let mut omitted = std::collections::BTreeSet::new();
                for mesh in &scene.meshes {
                    let Some(reference) = mesh.name.split_once("/body/").map(|(_, name)| name)
                    else {
                        continue;
                    };
                    let (component, ordinal) = reference
                        .split_once('/')
                        .map_or((reference, None), |(first, index)| (first, Some(index)));
                    if !scene.exact.iter().any(|name| name == component) {
                        continue;
                    }
                    let name = ordinal.map_or_else(
                        || format!("Model {component}"),
                        |index| format!("Model {component} {index}"),
                    );
                    match step::FacetedBody::closed(name, &mesh.triangles) {
                        Ok(model) => models.push(model),
                        Err(reason) => {
                            omitted.insert(component);
                            diagnostics.insert(reference, reason);
                        }
                    }
                }
                if !models.is_empty() {
                    reply["step_model_bounds_mm"] = json!(
                        models
                            .iter()
                            .map(|model| (&model.name, model.bounds()))
                            .collect::<std::collections::BTreeMap<_, _>>()
                    );
                }
                let data = if !contours.is_empty() {
                    if board.profile.is_none() {
                        contours.insert(
                            0,
                            vec![
                                [0.0, 0.0],
                                [size[0], 0.0],
                                [size[0], size[1]],
                                [0.0, size[1]],
                            ],
                        );
                    }
                    step::encode_profile(height, &contours, &holes, &components, &models)
                } else {
                    step::encode(size, height, &holes, &components, &models)
                };
                if !board_only {
                    let approximate: Vec<_> = envelope_refs.iter().copied().collect();
                    if !approximate.is_empty() {
                        reply["step_component_envelopes"] = json!(approximate);
                    }
                    if !omitted.is_empty() {
                        reply["step_model_diagnostics"] = json!(diagnostics);
                        reply["omitted_step_component_models"] = json!(omitted);
                    }
                }
                publish(path, data.as_bytes())?;
            }
            Self::Obj => {
                let (obj, mtl) = obj::encode(&scene, "board.mtl")?;
                artifacts::publish_directory(
                    path,
                    &[("board.obj", obj.as_bytes()), ("board.mtl", mtl.as_bytes())],
                )?;
                reply["obj"] = crate::native_path::encode(&path.join("board.obj"));
                reply["mtl"] = crate::native_path::encode(&path.join("board.mtl"));
            }
        }
        Ok(reply)
    }
}

fn component_envelopes(board: &Board, frame: &super::Frame, size: [f64; 2]) -> Vec<step::Envelope> {
    board
        .components
        .iter()
        .filter_map(|(reference, component)| {
            let body = board
                .local_footprint(&component.part, component.library_revision)
                .and_then(|footprint| footprint.geometry.body.clone())
                .or_else(|| crate::parts::body(&component.part, component.library_revision))?;
            let rect = body.profile;
            let local = [
                rect.min,
                [rect.max[0], rect.min[1]],
                rect.max,
                [rect.min[0], rect.max[1]],
            ];
            let transform = ComponentTransform::from_component(component);
            let mut corners = local.map(|point| {
                let [x, y] = frame.position(transform.point(point));
                [x / 1000.0, size[1] - y / 1000.0]
            });
            let area = (0..4)
                .map(|index| {
                    let [x, y] = corners[index];
                    let [next_x, next_y] = corners[(index + 1) % 4];
                    x * next_y - next_x * y
                })
                .sum::<f64>();
            if area < 0.0 {
                corners.reverse();
            }
            let height = f64::from(body.height) / 1000.0;
            let thickness = f64::from(board.thickness_um()) / 1000.0;
            let (low, high) = if component.side == Side::Top {
                (thickness, thickness + height)
            } else {
                (-height, 0.0)
            };
            Some(step::Envelope {
                name: format!("Component {reference}"),
                corners,
                low,
                high,
            })
        })
        .collect()
}

fn slot_contour([[ax, ay], [bx, by]]: [[f64; 2]; 2], radius: f64) -> Vec<[f64; 2]> {
    const ARC_STEPS: usize = 64;
    let [dx, dy] = [bx - ax, by - ay];
    let length = dx.hypot(dy);
    let [ux, uy] = [dx / length, dy / length];
    let [nx, ny] = [-uy, ux];
    let mut points = vec![[ax + nx * radius, ay + ny * radius]];
    for index in 1..=ARC_STEPS {
        let angle =
            std::f64::consts::FRAC_PI_2 - std::f64::consts::PI * index as f64 / ARC_STEPS as f64;
        points.push([
            bx + radius * (ux * angle.cos() + nx * angle.sin()),
            by + radius * (uy * angle.cos() + ny * angle.sin()),
        ]);
    }
    for index in 1..=ARC_STEPS {
        let angle =
            -std::f64::consts::FRAC_PI_2 - std::f64::consts::PI * index as f64 / ARC_STEPS as f64;
        points.push([
            ax + radius * (ux * angle.cos() + nx * angle.sin()),
            ay + radius * (uy * angle.cos() + ny * angle.sin()),
        ]);
    }
    points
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
