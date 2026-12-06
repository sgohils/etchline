use std::collections::BTreeMap;
use std::path::Path;

type Point = [f32; 3];

pub struct Glb {
    meshes: BTreeMap<String, Vec<Point>>,
}

impl Glb {
    pub fn open(path: &Path) -> Self {
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
            bytes.len()
        );
        let gltf = gltf::Gltf::from_slice(&bytes).unwrap();
        let blob = gltf.blob.as_ref().unwrap();
        assert_eq!(gltf.document.buffers().len(), 1);
        assert!(gltf.document.images().next().is_none());
        assert_eq!(gltf.document.scenes().len(), 1);
        let mut meshes = BTreeMap::new();
        for node in gltf.document.default_scene().unwrap().nodes() {
            let Some(mesh) = node.mesh() else {
                assert!(node.camera().is_some());
                continue;
            };
            let name = node.name().unwrap();
            assert_eq!(
                node.transform().decomposed(),
                ([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3])
            );
            let mut vertices = Vec::new();
            for primitive in mesh.primitives() {
                assert_eq!(primitive.mode(), gltf::mesh::Mode::Triangles);
                assert!(primitive.material().name().is_some());
                let reader = primitive.reader(|buffer| {
                    assert!(matches!(buffer.source(), gltf::buffer::Source::Bin));
                    assert_eq!(buffer.length(), blob.len());
                    Some(blob)
                });
                let positions: Vec<_> = reader.read_positions().unwrap().collect();
                let normals: Vec<_> = reader.read_normals().unwrap().collect();
                assert_eq!(positions.len() % 3, 0);
                assert_eq!(positions.len(), normals.len());
                for (triangle, normals) in positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(normals.as_chunks::<3>().0)
                {
                    assert!(triangle.iter().flatten().all(|v| v.is_finite()));
                    let [x, y, z]: Point = std::array::from_fn(|i| triangle[1][i] - triangle[0][i]);
                    let [a, b, c]: Point = std::array::from_fn(|i| triangle[2][i] - triangle[0][i]);
                    let winding = [y * c - z * b, z * a - x * c, x * b - y * a];
                    for normal in normals {
                        assert!((normal.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5);
                        assert!((0..3).map(|i| normal[i] * winding[i]).sum::<f32>() > 0.0);
                    }
                }
                vertices.extend(positions);
            }
            assert!(meshes.insert(name.to_owned(), vertices).is_none());
        }
        Self { meshes }
    }

    pub fn bounds_mm(&self, name: &str, min: Point, max: Point) {
        let vertices = &self.meshes[name];
        for axis in 0..3 {
            let low = vertices
                .iter()
                .map(|point| point[axis])
                .reduce(f32::min)
                .unwrap()
                * 1000.0;
            let high = vertices
                .iter()
                .map(|point| point[axis])
                .reduce(f32::max)
                .unwrap()
                * 1000.0;
            // A sampled capsule may miss an extremum between neighboring vertices.
            assert!(
                (low - min[axis]).abs() < 0.005,
                "{name} min axis {axis}: {low} != {}",
                min[axis]
            );
            assert!(
                (high - max[axis]).abs() < 0.005,
                "{name} max axis {axis}: {high} != {}",
                max[axis]
            );
        }
    }

    pub fn solid_face_at_mm(&self, mesh: &str, [x, y, z]: Point) -> bool {
        let (x, y, z) = (x / 1000.0, y / 1000.0, z / 1000.0);
        self.meshes[mesh].as_chunks::<3>().0.iter().any(|p| {
            if !p.iter().all(|v| (v[1] - y).abs() < 1e-8) {
                return false;
            }
            let cross =
                |a: Point, b: Point| (b[0] - a[0]) * (z - a[2]) - (b[2] - a[2]) * (x - a[0]);
            let signs = [cross(p[0], p[1]), cross(p[1], p[2]), cross(p[2], p[0])];
            signs.iter().all(|v| *v >= -1e-13) || signs.iter().all(|v| *v <= 1e-13)
        })
    }
}
