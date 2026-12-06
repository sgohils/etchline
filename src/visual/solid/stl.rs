use super::checked_normal;
use crate::model::Result;
use crate::visual::scene::Scene;

pub(super) fn encode(scene: &Scene) -> Result<Vec<u8>> {
    let count: u32 = scene
        .meshes
        .iter()
        .map(|mesh| mesh.triangles.len())
        .sum::<usize>()
        .try_into()?;
    let mut result = vec![0; 80];
    let title = b"Etchline binary STL (millimeters, Z up)";
    result[..title.len()].copy_from_slice(title);
    result.extend(count.to_le_bytes());
    for mesh in &scene.meshes {
        for &triangle in &mesh.triangles {
            result.extend(
                checked_normal(triangle)?
                    .into_iter()
                    .chain(triangle.into_iter().flatten())
                    .flat_map(f32::to_le_bytes),
            );
            result.extend([0, 0]);
        }
    }
    Ok(result)
}
