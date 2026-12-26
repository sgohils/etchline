use super::{IMPORTED_MODELS_FORMAT, Project, format_features, supported_format_range};
use crate::error::{CallError, tool_codes};
use crate::model::Result;
use crate::workspace::publication;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

impl Project {
    /// Report blockers before writing any converted project.
    pub(crate) fn conversion_preview(&self, target: u32) -> Result<Value> {
        let [minimum, maximum] = supported_format_range();
        if !(minimum..=maximum).contains(&target) {
            return Err(CallError::new(
                tool_codes::INVALID_ARGUMENTS,
                format!("Target project format must be between {minimum} and {maximum}."),
            )
            .at("format")
            .into());
        }
        let mut features: BTreeMap<(u32, &str), Vec<u64>> = BTreeMap::new();
        let mut assets: BTreeMap<_, Vec<u64>> = BTreeMap::new();
        let mut incompatible = BTreeSet::new();
        let mut required = minimum;
        for (revision, entry) in self.revisions.iter().enumerate() {
            let revision = revision as u64;
            for (format, feature, enabled) in format_features(&entry.board) {
                if enabled {
                    required = required.max(format);
                    if format > target {
                        incompatible.insert(revision);
                        features
                            .entry((format, feature))
                            .or_default()
                            .push(revision);
                    }
                }
            }
            if target < IMPORTED_MODELS_FORMAT {
                for digest in entry.board.imported_models.asset_ids() {
                    assets.entry(digest).or_default().push(revision);
                }
            }
        }
        let features: Vec<_> = features.into_iter().map(|((format, feature), revisions)| {
            json!({"format":format,"feature":feature,"revisions":revisions})
        }).collect();
        let assets: Vec<_> = assets.into_iter().map(|(digest, revisions)| {
            json!({"kind":"imported_model","digest":digest,"format":IMPORTED_MODELS_FORMAT,"revisions":revisions})
        }).collect();
        let mut checkpoints = Vec::new();
        for (name, &revision) in &self.checkpoints {
            let mut lineage = BTreeSet::new();
            self.include_ancestry(revision, &mut lineage)?;
            let blocking_revisions: Vec<_> = lineage.intersection(&incompatible).copied().collect();
            if !blocking_revisions.is_empty() {
                checkpoints.push(json!({"name":name,"revision":revision,"blocking_revisions":blocking_revisions}));
            }
        }
        Ok(json!({
            "revision":self.head,"source_format":self.format,"target_format":target,
            "minimum_format":required,"compatible":incompatible.is_empty(),
            "blocking_features":features,"blocking_assets":assets,"blocking_checkpoints":checkpoints
        }))
    }
}

impl Project {
    pub(crate) fn save_minimum_copy(mut self, path: &Path) -> Result<Value> {
        let source_format = self.format;
        self.format = self
            .format_requirements()
            .last_key_value()
            .map_or(super::TWO_LAYER_FORMAT, |(format, _)| *format);
        super::publish_fresh_checked(
            path,
            |writer| {
                serde_json::to_writer(writer, &self)?;
                Ok(())
            },
            |pending| {
                self.verify_converted_copy(
                    &Self::read(pending)?,
                    &(0..=self.head)
                        .map(|revision| (revision, revision))
                        .collect(),
                )
            },
        )?;
        let revision_map: BTreeMap<_, _> = (0..=self.head)
            .map(|revision| (revision, revision))
            .collect();
        Ok(
            json!({"revision":self.head,"source_format":source_format,"format":self.format,
            "native":crate::native_path::encode(path),"revision_map":revision_map}),
        )
    }
}

struct RetainedPublication {
    source: PathBuf,
    revision: u64,
    directory: String,
    manifest: publication::Manifest,
}

struct Retention {
    revisions: BTreeSet<u64>,
    groups: Vec<RetainedPublication>,
}

impl Retention {
    fn report(&self, source: &Project) -> Value {
        let removed: Vec<_> = (0..=source.head)
            .filter(|revision| !self.revisions.contains(revision))
            .collect();
        let groups: Vec<_> = self.groups.iter().map(|group| json!({
            "source":crate::native_path::encode(&group.source),
            "source_revision":group.revision,"directory":group.directory,"files":group.manifest.files()
        })).collect();
        json!({"source_revision":source.head,"retained_revisions":self.revisions,
            "removed_revisions":removed,"publications":groups})
    }
}

impl Project {
    fn retention(&self, publications: &[PathBuf]) -> Result<Retention> {
        let (_, mut revisions) = self.pruning_roots()?;
        let mut resolved = BTreeSet::new();
        let mut groups = Vec::new();
        for (index, folder) in publications.iter().enumerate() {
            let source = folder.canonicalize()?;
            let invalid =
                |message| CallError::new(tool_codes::INVALID_ARGUMENTS, message).at("publications");
            if !resolved.insert(source.clone()) {
                return Err(invalid(format!(
                    "Publication {} is listed more than once.",
                    source.display()
                ))
                .into());
            }
            let manifest = publication::verify_manifest(&source)?;
            let revision = manifest.source_revision.ok_or_else(|| {
                invalid(format!(
                    "Publication {} is missing its source revision.",
                    source.display()
                ))
            })?;
            let identity = super::snapshot_digest(self.board(revision)?)?;
            if manifest.board_sha256.as_deref() != Some(identity.as_str()) {
                return Err(invalid(format!(
                    "Publication {} does not identify board revision {revision}.",
                    source.display()
                ))
                .into());
            }
            self.include_ancestry(revision, &mut revisions)?;
            groups.push(RetainedPublication {
                source,
                revision,
                directory: format!("publications/{index}"),
                manifest,
            });
        }
        Ok(Retention { revisions, groups })
    }

    pub(crate) fn retention_preview(&self, publications: &[PathBuf]) -> Result<Value> {
        Ok(self.retention(publications)?.report(self))
    }

    pub(crate) fn save_retained_copy(
        &self,
        path: &Path,
        publications: &[PathBuf],
    ) -> Result<Value> {
        let retention = self.retention(publications)?;
        let report = retention.report(self);
        let (copy, mapping) = self.retained_copy(self.head, &retention.revisions)?;
        publication::publish_fresh_directory(path, |stage| {
            let native = stage.join("board.etch");
            std::fs::write(&native, serde_json::to_vec(&copy)?)?;
            Self::read(&native)?;
            if !retention.groups.is_empty() {
                std::fs::create_dir(stage.join("publications"))?;
            }
            for group in &retention.groups {
                publication::copy_verified_group(
                    &group.source,
                    &stage.join(&group.directory),
                    &group.manifest,
                )?;
            }
            std::fs::write(
                stage.join("retention.json"),
                serde_json::to_vec_pretty(&json!({
                    "plan":report,"revision_map":mapping
                }))?,
            )?;
            Ok(())
        })?;
        Ok(json!({"revision":copy.head,"source_revision":self.head,
            "native":crate::native_path::encode(&path.join("board.etch")),
            "retention_manifest":crate::native_path::encode(&path.join("retention.json")),
            "revision_map":mapping}))
    }
}

impl Project {
    pub(super) fn verify_converted_annotations(
        &self,
        copy: &Self,
        mapping: &BTreeMap<u64, u64>,
    ) -> Result<()> {
        let annotations: BTreeMap<_, _> = self
            .annotations
            .iter()
            .filter_map(|(revision, note)| mapping.get(revision).map(|new| (*new, note.clone())))
            .collect();
        if copy.annotations != annotations {
            return Err("Converted copy changed revision annotations".into());
        }
        Ok(())
    }

    fn verify_converted_copy(&self, copy: &Self, mapping: &BTreeMap<u64, u64>) -> Result<()> {
        if mapping.get(&self.head) != Some(&copy.head) || mapping.len() != copy.revisions.len() {
            return Err("Converted copy does not preserve revision identities".into());
        }
        for (&old, &new) in mapping {
            let source = self.entry(old)?;
            let target = copy.entry(new)?;
            let parent = source
                .parent
                .map(|revision| {
                    mapping
                        .get(&revision)
                        .copied()
                        .ok_or("Converted copy lost a parent")
                })
                .transpose()?;
            if target.parent != parent || target.board != source.board {
                return Err(format!("Converted copy changed revision {old}").into());
            }
        }
        let checkpoints: BTreeMap<_, _> = self
            .checkpoints
            .iter()
            .filter_map(|(name, revision)| {
                mapping.get(revision).map(|mapped| (name.clone(), *mapped))
            })
            .collect();
        self.verify_converted_annotations(copy, mapping)?;
        if copy.checkpoints != checkpoints {
            return Err("Converted copy changed checkpoint identities".into());
        }
        Ok(())
    }
}
