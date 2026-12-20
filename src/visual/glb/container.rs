use super::super::mesh::{Triangle, Vertex, normal};
use crate::model::Result;
use serde_json::{Value, json};
use std::collections::HashMap;

const FLOAT: u32 = 5126;
const ARRAY_BUFFER: u32 = 34962;

#[derive(Default)]
pub(super) struct Scene {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    materials: Vec<Value>,
    cameras: Vec<Value>,
    pub vertices: usize,
    pub triangles: usize,
    extensions: Vec<&'static str>,
}

impl Scene {
    pub fn material(
        &mut self,
        name: &str,
        color: [f32; 4],
        metallic: f32,
        roughness: f32,
    ) -> usize {
        let index = self.materials.len();
        self.materials
            .push(json!({"name":name,"pbrMetallicRoughness":{
                "baseColorFactor":color,"metallicFactor":metallic,"roughnessFactor":roughness
            }}));
        index
    }

    pub fn mesh(&mut self, name: &str, material: usize, triangles: Vec<Triangle>) -> Result<()> {
        self.mesh_parts(name, [(material, triangles)])
    }

    pub fn mesh_parts(
        &mut self,
        name: &str,
        parts: impl IntoIterator<Item = (usize, Vec<Triangle>)>,
    ) -> Result<()> {
        let primitives = parts
            .into_iter()
            .filter(|(_, triangles)| !triangles.is_empty())
            .map(|(material, triangles)| self.primitive(material, triangles))
            .collect::<Result<Vec<_>>>()?;
        let mesh = self.meshes.len();
        self.meshes.push(json!({"primitives":primitives}));
        self.nodes.push(json!({"name":name,"mesh":mesh}));
        Ok(())
    }

    fn primitive(&mut self, material: usize, triangles: Vec<Triangle>) -> Result<Value> {
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let start = self.bin.len();
        let mut count = 0;
        for triangle in triangles {
            let Some(normal) = normal(triangle) else {
                continue;
            };
            for point in triangle {
                for (axis, value) in point.into_iter().enumerate() {
                    min[axis] = min[axis].min(value);
                    max[axis] = max[axis].max(value);
                }
                self.bin
                    .extend(point.into_iter().chain(normal).flat_map(f32::to_le_bytes));
                count += 1;
            }
        }
        if count == 0 {
            return Err("visual mesh has no nondegenerate triangles".into());
        }
        let view = self.views.len();
        self.views.push(
            json!({"buffer":0,"byteOffset":start,"byteLength":self.bin.len()-start,
            "byteStride":24,"target":ARRAY_BUFFER}),
        );
        let accessor = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"byteOffset":0,"componentType":FLOAT,"count":count,
            "type":"VEC3","min":min,"max":max}),
        );
        self.accessors.push(
            json!({"bufferView":view,"byteOffset":12,"componentType":FLOAT,"count":count,
            "type":"VEC3"}),
        );
        Ok(
            json!({"attributes":{"POSITION":accessor,"NORMAL":accessor+1},
            "material":material,"mode":4}),
        )
    }

    pub(super) fn blend_material(&mut self, material: usize) {
        self.materials[material]["alphaMode"] = json!("BLEND");
    }

    pub fn transmissive(&mut self, material: usize, transmission: f32) {
        if !self.extensions.contains(&"KHR_materials_transmission") {
            self.extensions.push("KHR_materials_transmission");
        }
        self.materials[material]["extensions"] =
            json!({"KHR_materials_transmission":{"transmissionFactor":transmission}});
    }

    pub fn indexed_mesh(
        &mut self,
        name: &str,
        parts: impl IntoIterator<Item = (usize, Vec<ShadedTriangle>)>,
    ) -> Result<Option<usize>> {
        let mut primitives = Vec::new();
        for (material, triangles) in parts {
            if !triangles.is_empty() {
                primitives.push(self.indexed_primitive(material, triangles)?);
            }
        }
        if primitives.is_empty() {
            return Ok(None);
        }
        let mesh = self.meshes.len();
        self.meshes
            .push(json!({"name":name,"primitives":primitives}));
        Ok(Some(mesh))
    }

    pub fn instance(&mut self, name: &str, mesh: usize, matrix: Option<[f32; 16]>) {
        let mut node = json!({"name":name,"mesh":mesh});
        if let Some(matrix) = matrix {
            node["matrix"] = json!(matrix);
        }
        self.nodes.push(node);
    }

    fn indexed_primitive(
        &mut self,
        material: usize,
        triangles: Vec<ShadedTriangle>,
    ) -> Result<Value> {
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut lookup = HashMap::new();
        let mut indices = Vec::with_capacity(triangles.len() * 3);
        let start = self.bin.len();
        for ShadedTriangle { points, normals } in triangles {
            let Some(face) = normal(points) else {
                return Err("degenerate render triangle".into());
            };
            for (point, normal) in points.into_iter().zip(normals.unwrap_or([face; 3])) {
                if point
                    .into_iter()
                    .chain(normal)
                    .any(|value| !value.is_finite())
                {
                    return Err("non-finite render vertex".into());
                }
                let key =
                    [point, normal].map(|v| v.map(|x| if x == 0.0 { 0 } else { x.to_bits() }));
                let next = lookup.len() as u32;
                let index = *lookup.entry(key).or_insert_with(|| {
                    for (axis, value) in point.into_iter().enumerate() {
                        min[axis] = min[axis].min(value);
                        max[axis] = max[axis].max(value);
                    }
                    self.bin
                        .extend(point.into_iter().chain(normal).flat_map(f32::to_le_bytes));
                    next
                });
                indices.push(index);
            }
        }
        let view = self.views.len();
        let count = lookup.len();
        self.vertices += count;
        self.triangles += indices.len() / 3;
        self.views.push(
            json!({"buffer":0,"byteOffset":start,"byteLength":self.bin.len()-start,
            "byteStride":24,"target":ARRAY_BUFFER}),
        );
        let accessor = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"byteOffset":0,"componentType":FLOAT,
            "count":count,"type":"VEC3","min":min,"max":max}),
        );
        self.accessors.push(
            json!({"bufferView":view,"byteOffset":12,"componentType":FLOAT,
            "count":count,"type":"VEC3"}),
        );
        let start = self.bin.len();
        let component_type = if count <= 65535 {
            self.bin
                .extend(indices.iter().flat_map(|&i| (i as u16).to_le_bytes()));
            5123
        } else {
            self.bin
                .extend(indices.iter().flat_map(|i| i.to_le_bytes()));
            5125
        };
        self.views.push(
            json!({"buffer":0,"byteOffset":start,"byteLength":self.bin.len()-start,
            "target":34963}),
        );
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.accessors
            .push(json!({"bufferView":view+1,"componentType":component_type,
            "count":indices.len(),"type":"SCALAR"}));
        Ok(
            json!({"attributes":{"POSITION":accessor,"NORMAL":accessor+1},
            "indices":accessor+2,"material":material,"mode":4}),
        )
    }

    pub fn camera(&mut self, name: &str, matrix: [f32; 16], half_width: f32, far: f32) {
        let index = self.cameras.len();
        self.cameras
            .push(json!({"name":name,"type":"orthographic","orthographic":{
                "xmag":half_width,"ymag":half_width * 0.75,"znear":0.0,"zfar":far
            }}));
        self.nodes
            .push(json!({"name":name,"camera":index,"matrix":matrix}));
    }

    pub fn encode(self) -> Result<Vec<u8>> {
        let mut document = json!({
            "asset":{"version":"2.0","generator":"Etchline"},
            "scene":0,"scenes":[{"nodes":(0..self.nodes.len()).collect::<Vec<_>>()}],
            "nodes":self.nodes,"meshes":self.meshes,"materials":self.materials,"cameras":self.cameras,
            "buffers":[{"byteLength":self.bin.len()}],"bufferViews":self.views,"accessors":self.accessors,
        });
        if !self.extensions.is_empty() {
            document["extensionsUsed"] = json!(self.extensions);
        }
        let mut json = serde_json::to_vec(&document)?;
        json.resize(json.len().next_multiple_of(4), b' ');
        let total: u32 = (12 + 8 + json.len() + 8 + self.bin.len()).try_into()?;
        let mut glb = Vec::with_capacity(total as usize);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&total.to_le_bytes());
        for (tag, chunk) in [(b"JSON", json), (b"BIN\0", self.bin)] {
            glb.extend_from_slice(&u32::try_from(chunk.len())?.to_le_bytes());
            glb.extend_from_slice(tag);
            glb.extend(chunk);
        }
        Ok(glb)
    }
}

pub(super) struct ShadedTriangle {
    pub points: Triangle,
    pub normals: Option<[Vertex; 3]>,
}

impl From<Triangle> for ShadedTriangle {
    fn from(points: Triangle) -> Self {
        Self {
            points,
            normals: None,
        }
    }
}
