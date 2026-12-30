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

impl super::Engine {
    pub fn design_guide(&self, revision: u64, component: &str, net: &str) -> Result<Value> {
        let project = crate::project::read_snapshot(self.project_path())?;
        let board = project.board(revision)?;
        let links = SourceLinks {
            ids: vec![component.to_owned(), net.to_owned()],
        }
        .resolve(&project, revision)?;
        if !board.components.contains_key(component)
            || !board.nets.get(net).is_some_and(|pins| {
                pins.iter().any(|pin| {
                    pin.split_once('.')
                        .is_some_and(|(reference, _)| reference == component)
                })
            })
        {
            return Err("Design guide requires a component and one of its connected nets".into());
        }
        Ok(json!({"revision":revision,"selection":component,"net":net,
            "source":links["source"],"links":links["links"],
            "guide":"docs/accessible-review.md","next_action":"inspect"}))
    }
}
