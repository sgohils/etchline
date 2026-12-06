use super::super::mesh::{Triangle, normal};
use crate::model::Result;
use serde_json::{Value, json};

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
}

impl Scene {
    pub fn material(&mut self, name: &str, color: [f32; 4], metallic: f32) -> usize {
        let index = self.materials.len();
        self.materials
            .push(json!({"name":name,"pbrMetallicRoughness":{
                "baseColorFactor":color,"metallicFactor":metallic,"roughnessFactor":0.65
            }}));
        index
    }

    pub fn mesh(&mut self, name: &str, material: usize, triangles: Vec<Triangle>) -> Result<()> {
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
        let mesh = self.meshes.len();
        self.meshes.push(
            json!({"primitives":[{"attributes":{"POSITION":accessor,"NORMAL":accessor+1},
            "material":material,"mode":4}]}),
        );
        self.nodes.push(json!({"name":name,"mesh":mesh}));
        Ok(())
    }

    pub fn encode(self) -> Result<Vec<u8>> {
        let mut json = serde_json::to_vec(&json!({
            "asset":{"version":"2.0","generator":"Etchline"},
            "scene":0,"scenes":[{"nodes":(0..self.nodes.len()).collect::<Vec<_>>()}],
            "nodes":self.nodes,"meshes":self.meshes,"materials":self.materials,
            "buffers":[{"byteLength":self.bin.len()}],"bufferViews":self.views,"accessors":self.accessors,
        }))?;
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
