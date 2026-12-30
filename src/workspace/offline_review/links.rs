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
        for (name, link) in &self.links {
            id(name)?;
            id(&link.role)?;
            super::validate_relative_path(&link.source_member)?;
            super::validate_relative_path(&link.relative_target)?;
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
