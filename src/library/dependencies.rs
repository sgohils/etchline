use super::{Key, Part, model::digest};
use crate::model::{Board, Result};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Dependency {
    pub key: Key,
    pub part_sha256: String,
    pub model_sha256: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DependencyManifest {
    pub version: u32,
    pub dependencies: Vec<Dependency>,
}

fn part_digest(part: &Part) -> Result<String> {
    Ok(digest(&serde_json::to_vec(part)?))
}

impl Board {
    pub(super) fn external_part_revisions(&self) -> Result<BTreeSet<Key>> {
        self.components
            .values()
            .map(|component| (component.part.as_str(), component.library_revision))
            .chain(
                self.unplaced
                    .values()
                    .map(|component| (component.part.as_str(), component.library_revision)),
            )
            .chain(self.schematic.template_part_revisions())
            .filter(|(name, _)| name.contains(':'))
            .map(|(name, revision)| Key::parse(name, revision))
            .collect()
    }
}

impl DependencyManifest {
    pub fn new(board: &Board) -> Result<Self> {
        let dependencies = board
            .external_part_revisions()?
            .into_iter()
            .map(|key| {
                let part = board
                    .library_part(&key.qualified(), key.revision)
                    .ok_or_else(|| format!("project dependency {key} is missing"))?;
                Ok(Dependency {
                    key,
                    part_sha256: part_digest(part)?,
                    model_sha256: part.model.as_ref().map(|model| model.sha256.clone()),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            version: 1,
            dependencies,
        })
    }
}
