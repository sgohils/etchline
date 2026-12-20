use super::container::ShadedTriangle;
use crate::library::{Model, ModelTransform};
use crate::model::{Component, Result};
use crate::visual::{Frame, scene::metres};

pub(super) fn geometry(model: &Model, text: &str) -> Result<Vec<ShadedTriangle>> {
    Ok(model
        .decode(text)?
        .into_iter()
        .map(|[a, b, c]| {
            [a, c, b]
                .map(|[x, y, z]| [x, z, y].map(|axis| metres(f64::from(axis)) as f32))
                .into()
        })
        .collect())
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
