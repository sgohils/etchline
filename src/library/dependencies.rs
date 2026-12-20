use super::{Catalog, Key, Part, model::digest};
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

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct DependencyAudit {
    pub key: Key,
    pub part: Drift,
    pub model: Option<Drift>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Drift {
    Match,
    Missing,
    DigestMismatch,
}

impl DependencyManifest {
    pub fn audit(&self, catalog: &Catalog) -> Result<Vec<DependencyAudit>> {
        self.dependencies
            .iter()
            .map(|dependency| {
                let part = match catalog.get(&dependency.key) {
                    None => Drift::Missing,
                    Some(part) if part_digest(part)? != dependency.part_sha256 => {
                        Drift::DigestMismatch
                    }
                    Some(_) => Drift::Match,
                };
                let model = dependency.model_sha256.as_ref().map(|expected| {
                    match catalog.models.get(expected) {
                        None => Drift::Missing,
                        Some(text) if digest(text.as_bytes()) != *expected => Drift::DigestMismatch,
                        Some(_) => Drift::Match,
                    }
                });
                Ok(DependencyAudit {
                    key: dependency.key.clone(),
                    part,
                    model,
                })
            })
            .collect()
    }
}

impl Catalog {
    pub fn export_project_pack<'a>(
        board: &Board,
        catalogs: impl Iterator<Item = &'a Catalog>,
        path: &std::path::Path,
        preview: bool,
    ) -> Result<(usize, usize)> {
        let manifest = DependencyManifest::new(board)?;
        let catalogs: Vec<_> = catalogs.collect();
        let mut pack = Catalog::default();
        let mut keys = Vec::new();
        for dependency in manifest.dependencies {
            let part = board
                .library_part(&dependency.key.qualified(), dependency.key.revision)
                .ok_or_else(|| format!("project dependency {} is missing", dependency.key))?;
            if let Some(model) = &part.model
                && !pack.models.contains_key(&model.sha256)
            {
                let text = catalogs
                    .iter()
                    .find_map(|source| {
                        let text = source.models.get(&model.sha256)?;
                        (digest(text.as_bytes()) == model.sha256 && text.len() == model.bytes)
                            .then_some(text)
                    })
                    .ok_or_else(|| {
                        format!(
                            "no matching model bytes for {} ({})",
                            part.key, model.sha256
                        )
                    })?;
                pack.models.insert(model.sha256.clone(), text.clone());
            }
            keys.push(dependency.key);
            pack.parts.push(part.clone());
        }
        Ok((keys.len(), pack.export_pack(&keys, path, preview)?))
    }
}
