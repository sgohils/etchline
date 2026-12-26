//! Board-local saved search scopes.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectSearch {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    indexes: BTreeMap<String, ReferenceIndex>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReferenceIndex {
    reference: String,
    projects: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

impl ReferenceIndex {
    fn validate(&self) -> Result<()> {
        id(&self.reference)?;
        if !(1..=64).contains(&self.projects.len()) {
            return Err("a reference index requires 1 to 64 projects".into());
        }
        for (project, boards) in &self.projects {
            id(project)?;
            if !(1..=64).contains(&boards.len()) {
                return Err(format!("index project {project:?} requires 1 to 64 boards").into());
            }
            for (board, references) in boards {
                id(board)?;
                if references.len() > 10_000 {
                    return Err(
                        format!("index board {board:?} has more than 10000 references").into(),
                    );
                }
                for reference in references {
                    id(reference)?;
                }
            }
        }
        Ok(())
    }
}

impl ProjectSearch {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_indexes()
    }

    pub(crate) fn reference_index_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let index = self
            .indexes
            .get(name)
            .ok_or_else(|| format!("unknown cross-project reference index {name:?}"))?;
        let mut hits = Vec::new();
        for (project, boards) in &index.projects {
            for (board, references) in boards {
                if references.contains(&index.reference) {
                    hits.push(serde_json::json!({"project_id":project,"board_id":board,"reference":index.reference}));
                }
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"index_id":name,"query":index.reference,
            "hit_count":hits.len(),"hits":hits,"outcome":"search_resolved",
        }))
    }

    pub(crate) fn has_indexes(&self) -> bool {
        !self.indexes.is_empty()
    }

    pub(crate) fn validate(&self, _board: &Board) -> Result<()> {
        for (name, record) in &self.indexes {
            id(name)?;
            record.validate()?;
        }
        Ok(())
    }
}

/// Store explicit reference scopes for a cross-project search.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReferenceIndex {
    id: String,
    record: ReferenceIndex,
}

impl SetReferenceIndex {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board.project_search.indexes.insert(self.id, self.record);
        Ok(())
    }
}
