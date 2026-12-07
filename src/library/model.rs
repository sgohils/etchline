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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mesh {
    units: Units,
    triangles: Vec<ModelTriangle>,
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
    pub(super) fn from_text(text: &str) -> Result<(Self, Body)> {
        let mesh = triangles(text.as_bytes())?;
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
            format: ModelFormat::EtchlineMeshV1,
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

    pub(super) fn decode(&self, text: &str) -> Result<Vec<ModelTriangle>> {
        if text.len() != self.bytes || digest(text.as_bytes()) != self.sha256 {
            return Err("model size or SHA-256 does not match revision metadata".into());
        }
        triangles(text.as_bytes())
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
    if !(1..=20_000).contains(&triangles.len()) {
        return Err("model requires 1 to 20,000 triangles".into());
    }
    for &[a, b, c] in &triangles {
        if [a, b, c].into_iter().any(|[x, y, height]| {
            !(-LIMIT..=LIMIT).contains(&x)
                || !(-LIMIT..=LIMIT).contains(&y)
                || !(0..=LIMIT).contains(&height)
        }) {
            return Err("model vertex is outside the local micrometer coordinate bounds".into());
        }
        let u: [i64; 3] = std::array::from_fn(|i| i64::from(b[i] - a[i]));
        let v: [i64; 3] = std::array::from_fn(|i| i64::from(c[i] - a[i]));
        if (0..3).all(|i| {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            u[j] * v[k] == u[k] * v[j]
        }) {
            return Err("model contains a degenerate triangle".into());
        }
    }
    Ok(triangles)
}
