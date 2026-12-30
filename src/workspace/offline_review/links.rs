use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PortableLinks {
    relative_root: String,
    links: BTreeMap<String, LocalLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LocalLink {
    source_member: String,
    relative_target: String,
    role: String,
}

impl PortableLinks {
    pub(super) fn validate(&self) -> Result<()> {
        super::validate_relative_path(&self.relative_root)?;
        if !(1..=128).contains(&self.links.len()) {
            return Err("offline portable link records require 1 to 128 links".into());
        }
        let mut paths = BTreeMap::new();
        for (name, link) in &self.links {
            id(name)?;
            id(&link.role)?;
            for path in [&link.source_member, &link.relative_target] {
                super::validate_relative_path(path)?;
                if let Some(other) = paths.insert(path.to_lowercase(), path)
                    && other != path
                {
                    return Err(
                        format!("portable link path {path:?} conflicts with {other:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}

/// Save named links to files under a shared local workspace root.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetOfflinePortableLinks {
    id: String,
    record: PortableLinks,
}

impl SetOfflinePortableLinks {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .offline_review
            .portable_links
            .insert(self.id, self.record);
        Ok(())
    }
}

impl PortableLinks {
    pub(super) fn report(
        &self,
        revision: u64,
        record_id: &str,
        project: &std::path::Path,
        mut captured: Option<&mut super::CapturedFiles>,
    ) -> Result<serde_json::Value> {
        let directory = super::super::project_directory(project)?;
        let root = super::rooted_path(&directory, &self.relative_root)?;
        let mut links = BTreeMap::new();
        for (name, link) in &self.links {
            let mut read_length = |relative: &str| -> Result<Option<u64>> {
                let Some(path) = super::observed_path(root.as_deref(), relative)? else {
                    return Ok(None);
                };
                if let Some(captured) = captured.as_deref_mut() {
                    return Ok(Some(
                        captured
                            .add(format!("{}/{relative}", self.relative_root), path)?
                            .len() as u64,
                    ));
                }
                Ok(Some(path.metadata()?.len()))
            };
            let source_bytes = read_length(&link.source_member)?;
            let target_bytes = read_length(&link.relative_target)?;
            let status = match (source_bytes, target_bytes) {
                (Some(_), Some(_)) => "resolved",
                (None, Some(_)) => "missing_source",
                (Some(_), None) => "missing_target",
                (None, None) => "missing_source_and_target",
            };
            links.insert(name,serde_json::json!({"status":status,"source_bytes":source_bytes,"target_bytes":target_bytes,
                    "input_source":{"link_id":name,"source_member":link.source_member,
                        "relative_target":link.relative_target,"role":link.role}}));
        }
        Ok(
            serde_json::json!({"revision":revision,"record_id":record_id,"relative_root":self.relative_root,"links":links}),
        )
    }
}
