use crate::model::Result;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceLinks {
    ids: Vec<String>,
}

impl SourceLinks {
    pub(crate) fn resolve(
        &self,
        project: &crate::project::Project,
        revision: u64,
    ) -> Result<Value> {
        if !(1..=64).contains(&self.ids.len()) {
            return Err("source links require 1 to 64 object IDs".into());
        }
        let board = project.board(revision)?;
        let source = project.snapshot_identity(revision)?;
        let mut links = std::collections::BTreeMap::new();
        for name in &self.ids {
            let kind = match (
                board.components.contains_key(name),
                board.nets.contains_key(name),
            ) {
                (true, false) => "component",
                (false, true) => "net",
                (true, true) => return Err(format!("ambiguous source object {name:?}").into()),
                _ => {
                    return Err(crate::error::CallError::new(
                        "not_found",
                        format!("unknown source object {name:?}"),
                    )
                    .at("source_links")
                    .into());
                }
            };
            links.insert(
                name,
                json!({"object_id":name,"kind":kind,"revision":revision,
                "snapshot_id":&source["snapshot_id"]}),
            );
        }
        Ok(json!({"source":source,"links":links}))
    }
}
