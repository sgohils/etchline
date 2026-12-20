use crate::model::{Body, LIMIT, Rect, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) const MAX_MODEL_BYTES: usize = 2 * 1024 * 1024;
pub(crate) type ModelTriangle = [[i32; 3]; 3];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub sha256: String,
    pub bytes: usize,
    pub format: ModelFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFormat {
    EtchlineMeshV1,
    EtchlineMeshV2,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mesh {
    units: Units,
    triangles: Vec<ModelTriangle>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RenderModel {
    version: u32,
    units: Units,
    pub source: String,
    pub license: String,
    origin_um: [i32; 3],
    rotation_deg: [f32; 3],
    pub materials: Vec<ModelMaterial>,
    pub faces: Vec<Face>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelMaterial {
    pub name: String,
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Face {
    pub points: ModelTriangle,
    pub material: usize,
    pub normals: Option<[[f32; 3]; 3]>,
}

#[derive(Deserialize)]
enum Units {
    #[serde(rename = "um")]
    Micrometers,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Model {
    pub(crate) fn from_text(text: &str) -> Result<(Self, Body)> {
        let format = if serde_json::from_str::<Version>(text)?.version.is_some() {
            ModelFormat::EtchlineMeshV2
        } else {
            ModelFormat::EtchlineMeshV1
        };
        let mesh = match format {
            ModelFormat::EtchlineMeshV1 => triangles(text.as_bytes())?,
            ModelFormat::EtchlineMeshV2 => rendered(text.as_bytes())?
                .faces
                .into_iter()
                .map(|face| face.points)
                .collect(),
        };
        let (mut min, mut max) = ([LIMIT; 2], [-LIMIT; 2]);
        let mut height = 1;
        for &[x, y, z] in mesh.iter().flatten() {
            for (axis, value) in [x, y].into_iter().enumerate() {
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
            height = height.max(z);
        }
        for axis in 0..2 {
            if min[axis] == max[axis] {
                min[axis] = (min[axis] - 1).max(-LIMIT);
                max[axis] = (max[axis] + 1).min(LIMIT);
            }
        }
        let model = Self {
            sha256: digest(text.as_bytes()),
            bytes: text.len(),
            format,
        };
        Ok((
            model,
            Body {
                profile: Rect { min, max },
                height,
            },
        ))
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !(1..=MAX_MODEL_BYTES).contains(&self.bytes)
        {
            return Err("invalid model size or SHA-256".into());
        }
        Ok(())
    }

    pub(crate) fn decode(&self, text: &str) -> Result<Vec<ModelTriangle>> {
        if text.len() != self.bytes || digest(text.as_bytes()) != self.sha256 {
            return Err("model size or SHA-256 does not match revision metadata".into());
        }
        match self.format {
            ModelFormat::EtchlineMeshV1 => triangles(text.as_bytes()),
            ModelFormat::EtchlineMeshV2 => Ok(rendered(text.as_bytes())?
                .faces
                .into_iter()
                .map(|face| face.points)
                .collect()),
        }
    }

    pub(crate) fn render_model(&self, text: &str) -> Result<RenderModel> {
        if self.format != ModelFormat::EtchlineMeshV2
            || text.len() != self.bytes
            || digest(text.as_bytes()) != self.sha256
        {
            return Err("invalid render model metadata or SHA-256".into());
        }
        rendered(text.as_bytes())
    }
}

fn triangles(bytes: &[u8]) -> Result<Vec<ModelTriangle>> {
    if bytes.len() > MAX_MODEL_BYTES {
        return Err("model exceeds 2 MiB".into());
    }
    let Mesh {
        units: Units::Micrometers,
        triangles,
    } = serde_json::from_slice(bytes)?;
    validate_faces(triangles.len(), triangles.iter().copied())?;
    Ok(triangles)
}

#[derive(Deserialize)]
struct Version {
    version: Option<u32>,
}

fn rendered(bytes: &[u8]) -> Result<RenderModel> {
    if bytes.len() > MAX_MODEL_BYTES {
        return Err("model exceeds 2 MiB".into());
    }
    let model: RenderModel = serde_json::from_slice(bytes)?;
    let Units::Micrometers = model.units;
    if model.version != 2
        || model.source.trim().is_empty()
        || model.source.len() > 1024
        || model.license.trim().is_empty()
        || model.license.len() > 256
        || model
            .origin_um
            .into_iter()
            .any(|v| !(-LIMIT..=LIMIT).contains(&v))
        || model
            .rotation_deg
            .into_iter()
            .any(|v| !(-360.0..=360.0).contains(&v))
        || !(1..=32).contains(&model.materials.len())
    {
        return Err("invalid V2 model version, provenance, transform, or material count".into());
    }
    for material in &model.materials {
        if material.name.trim().is_empty()
            || material.name.len() > 80
            || material
                .color
                .into_iter()
                .chain([material.metallic, material.roughness])
                .any(|v| !(0.0..=1.0).contains(&v))
        {
            return Err("invalid V2 model material".into());
        }
    }
    validate_faces(
        model.faces.len(),
        model.faces.iter().map(|face| face.points),
    )?;
    for (index, face) in model.faces.iter().enumerate() {
        if face.material >= model.materials.len() {
            return Err(format!(
                "V2 model face {} references an invalid material index",
                index + 1
            )
            .into());
        }
        if let Some(normals) = face.normals {
            let [a, b, c] = face.points.map(|point| point.map(f64::from));
            let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
            let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
            let winding: [f64; 3] = std::array::from_fn(|i| {
                u[(i + 1) % 3] * v[(i + 2) % 3] - v[(i + 1) % 3] * u[(i + 2) % 3]
            });
            if normals.into_iter().any(|n| {
                let squared = n.iter().map(|v| v * v).sum::<f32>();
                !(0.998..=1.002).contains(&squared)
                    || n.into_iter()
                        .zip(winding)
                        .map(|(a, b)| f64::from(a) * b)
                        .sum::<f64>()
                        <= 0.0
            }) {
                return Err(
                    format!("V2 model face {} has an invalid corner normal", index + 1).into(),
                );
            }
        }
    }
    Ok(model)
}

fn validate_faces(len: usize, triangles: impl IntoIterator<Item = ModelTriangle>) -> Result<()> {
    if !(1..=20_000).contains(&len) {
        return Err("model requires 1 to 20,000 triangles".into());
    }
    for (index, [a, b, c]) in triangles.into_iter().enumerate() {
        if [a, b, c].into_iter().any(|[x, y, height]| {
            !(-LIMIT..=LIMIT).contains(&x)
                || !(-LIMIT..=LIMIT).contains(&y)
                || !(0..=LIMIT).contains(&height)
        }) {
            return Err(format!(
                "triangle {} has a vertex outside the local micrometer coordinate bounds",
                index + 1
            )
            .into());
        }
        let u: [i64; 3] = std::array::from_fn(|i| i64::from(b[i] - a[i]));
        let v: [i64; 3] = std::array::from_fn(|i| i64::from(c[i] - a[i]));
        if (0..3).all(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            u[j] * v[k] == u[k] * v[j]
        }) {
            return Err(format!("model triangle {}: degenerate triangle", index + 1).into());
        }
    }
    Ok(())
}

pub(crate) fn read_model_text(path: &std::path::Path) -> Result<String> {
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err("model path does not name a regular file".into());
    }
    if metadata.len() > MAX_MODEL_BYTES as u64 {
        return Err("model exceeds 2 MiB".into());
    }
    Ok(String::from_utf8(super::catalog::read_limited(
        file,
        MAX_MODEL_BYTES,
    )?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn v2_requires_provenance_and_validates_normals_and_integrity() {
        let manifest = json!({
            "version":2,"units":"um","source":"Locally drawn verification fixture","license":"CC0-1.0",
            "origin_um":[0,0,0],"rotation_deg":[0,0,0],
            "materials":[{"name":"Tin","color":[0.6,0.6,0.6,1],"metallic":1,"roughness":0.4}],
            "faces":[{"points":[[0,0,0],[1000,0,0],[0,1000,0]],"material":0,
                      "normals":[[0,0,1],[0,0,1],[0,0,1]]}]
        });
        let text = manifest.to_string();
        let (record, bounds) = Model::from_text(&text).unwrap();
        assert_eq!(record.format, ModelFormat::EtchlineMeshV2);
        assert_eq!(bounds.profile.max, [1000, 1000]);
        assert_eq!(record.render_model(&text).unwrap().materials[0].name, "Tin");
        assert!(record.render_model(&text.replace("Tin", "Gold")).is_err());
        for (field, bad) in [
            ("material", json!(1)),
            ("normals", json!([[0, 0, -1], [0, 0, 1], [0, 0, 1]])),
            ("points", json!([[0, 0, 0], [0, 0, 0], [0, 1000, 0]])),
        ] {
            let mut invalid = manifest.clone();
            invalid["faces"][0][field] = bad;
            assert!(Model::from_text(&invalid.to_string()).is_err());
        }
        let mut invalid = manifest;
        invalid["license"] = json!(" ");
        assert!(Model::from_text(&invalid.to_string()).is_err());
    }
}
