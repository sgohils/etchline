use super::container::ShadedTriangle;
use crate::library::{Model, ModelTransform};
use crate::model::{Component, Result};
use crate::visual::{Frame, scene::metres};

pub(super) fn parts(
    scene: &mut super::container::Scene,
    default_material: usize,
    model: &Model,
    text: &str,
) -> Result<Vec<(usize, Vec<ShadedTriangle>)>> {
    let position = |[x, y, z]: [i32; 3]| [x, z, y].map(|value| metres(f64::from(value)) as f32);
    if model.format == crate::library::ModelFormat::EtchlineMeshV2 {
        let mesh = model.render_model(text)?;
        let mut parts: Vec<_> = mesh
            .materials
            .iter()
            .map(|material| {
                (
                    scene.material(
                        &material.name,
                        material.color,
                        material.metallic,
                        material.roughness,
                    ),
                    Vec::new(),
                )
            })
            .collect();
        for face in mesh.faces {
            let [a, b, c] = face.points;
            let points = [a, c, b].map(position);
            let normals = face
                .normals
                .map(|[a, b, c]| [a, c, b].map(|[x, y, z]| [x, z, y]));
            parts[face.material]
                .1
                .push(ShadedTriangle { points, normals });
        }
        return Ok(parts);
    }
    let triangles = model
        .decode(text)?
        .into_iter()
        .map(|[a, b, c]| [a, c, b].map(position).into())
        .collect();
    Ok(vec![(default_material, triangles)])
}

pub(super) fn matrix(
    transform: ModelTransform,
    component: &Component,
    frame: &Frame,
    thickness_um: i32,
) -> [f32; 16] {
    let point = |native| {
        transform.board_point(
            native,
            component.at,
            component.pose_rotation_mdeg(),
            component.side,
            thickness_um,
        )
    };
    let origin = point([0; 3]);
    let [x, z] = frame.precise_position([origin[0], origin[1]]);
    let mut matrix = [0.0; 16];
    // GLB changes the native [x,y,height] axes to [x,height,y].
    for (column, basis) in [[1000, 0, 0], [0, 0, 1000], [0, 1000, 0]]
        .into_iter()
        .enumerate()
    {
        let target = point(basis);
        for (row, native) in [0, 2, 1].into_iter().enumerate() {
            matrix[4 * column + row] = ((target[native] - origin[native]) / 1000.0) as f32;
        }
    }
    matrix[12..15].copy_from_slice(&[x, origin[2], z].map(|axis| metres(axis) as f32));
    matrix[15] = 1.0;
    matrix
}
