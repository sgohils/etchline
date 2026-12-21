use super::{IMPORTED_MODELS_FORMAT, Project, format_features, supported_format_range};
use crate::error::{CallError, tool_codes};
use crate::model::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
        let mut features: BTreeMap<_, (&str, Vec<u64>)> = BTreeMap::new();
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
                            .entry(format)
                            .or_insert_with(|| (feature, Vec::new()))
                            .1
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
        let features: Vec<_> = features.into_iter().map(|(format, (feature, revisions))| {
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
            |pending| Self::read(pending).map(|_| ()),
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
