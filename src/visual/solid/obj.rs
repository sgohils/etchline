use super::indexed;
use crate::model::Result;
use crate::visual::scene::Scene;
use std::fmt::Write;

pub(super) fn encode(scene: &Scene, sidecar: &str) -> Result<(String, String)> {
    let mut obj = String::from("# Etchline OBJ (millimeters, Z up)\n");
    writeln!(obj, "mtllib {sidecar}")?;
    let mut mtl = String::from("# Etchline materials\n");
    for (index, material) in scene.materials.iter().enumerate() {
        let [r, g, b, a] = material.color;
        writeln!(
            mtl,
            "# {}\nnewmtl material_{index}\nKd {r} {g} {b}\nd {a}\nillum 1\n",
            material.name
        )?;
    }
    let mut base = 1;
    for mesh in &scene.meshes {
        let name = mesh.name.chars().fold(String::new(), |mut name, ch| {
            if ch.is_whitespace() || ch.is_control() || matches!(ch, '%' | '#' | '\\') {
                write!(name, "%{:06X}", u32::from(ch)).expect("writing to String");
            } else {
                name.push(ch);
            }
            name
        });
        writeln!(obj, "o {name}\nusemtl material_{}", mesh.material)?;
        let (vertices, faces) = indexed(&mesh.triangles)?;
        for [x, y, z] in &vertices {
            writeln!(obj, "v {x} {y} {z}")?;
        }
        for face in faces {
            let [a, b, c] = face.map(|index| base + index);
            writeln!(obj, "f {a} {b} {c}")?;
        }
        base += vertices.len();
    }
    Ok((obj, mtl))
}
