//! Board-local saved search scopes.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectSearch {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    indexes: BTreeMap<String, ReferenceIndex>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) resistance_queries: BTreeMap<String, ResistanceQuery>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) provenance: BTreeMap<String, SearchProvenance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    connectivity_queries: BTreeMap<String, ConnectivityQuery>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    saved_queries: BTreeMap<String, SavedQuery>,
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
            && !self.has_resistance_queries()
            && !self.has_connectivity_queries()
            && !self.has_saved_queries()
            && !self.has_provenance()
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

    pub(crate) fn resistance_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let query = self
            .resistance_queries
            .get(name)
            .ok_or_else(|| format!("unknown resistance query {name:?}"))?;
        let milliohms = |reading: Resistance| {
            u64::from(reading.value)
                * match reading.unit {
                    ResistanceUnit::Milliohm => 1,
                    ResistanceUnit::Ohm => 1000,
                    ResistanceUnit::Kiloohm => 1000000,
                }
        };
        let expected = milliohms(query.expected);
        let hits: Vec<_> = query
            .candidates
            .iter()
            .filter(|(_, reading)| milliohms(**reading) == expected)
            .map(|(id, reading)| serde_json::json!({"reference":id,"property":reading}))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"query_id":name,"inputs":query,"expected_milliohms":expected,
            "hits":hits,"outcome":"search_resolved",
        }))
    }

    pub(crate) fn archive_provenance(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let provenance = self
            .provenance
            .get(name)
            .ok_or_else(|| format!("unknown search provenance {name:?}"))?;
        Ok(
            serde_json::json!({"provenance_id":name,"input_revision":revision,
            "source_revision":provenance.source_revision,"owner_ids":provenance.owner_ids,
            "query_id":provenance.query_id,"query":provenance.query}),
        )
    }

    pub(crate) fn has_provenance(&self) -> bool {
        !self.provenance.is_empty()
    }

    pub(crate) fn has_resistance_queries(&self) -> bool {
        !self.resistance_queries.is_empty()
    }

    pub(crate) fn connectivity_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let query = self
            .connectivity_queries
            .get(name)
            .ok_or_else(|| format!("unknown connectivity query {name:?}"))?;
        let aliases = board.resolved_net_names();
        let rails: BTreeSet<_> = query
            .rails
            .iter()
            .map(|rail| aliases.get(rail).unwrap_or(rail))
            .collect();
        if rails.len() != 2 {
            return Err("query rail aliases resolve to one electrical net".into());
        }
        let nets = board.resolved_nets();
        let mut matches = Vec::new();
        for part in board.components.keys() {
            let matching_pads: BTreeMap<_, Vec<_>> = rails
                .iter()
                .map(|rail| {
                    let endpoints: Vec<_> = nets
                        .get(*rail)
                        .into_iter()
                        .flatten()
                        .filter(|endpoint| {
                            endpoint
                                .split_once('.')
                                .is_some_and(|(owner, _)| owner == part)
                                && board.pad(endpoint).is_ok()
                        })
                        .collect();
                    (*rail, endpoints)
                })
                .collect();
            if matching_pads.values().all(|pads| !pads.is_empty()) {
                matches.push(serde_json::json!({"component":part,"matching_pads":matching_pads}));
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"query_id":name,"inputs":query,"resolved_rails":rails,
            "matches":matches,"outcome":"search_resolved",
        }))
    }

    pub(crate) fn has_connectivity_queries(&self) -> bool {
        !self.connectivity_queries.is_empty()
    }

    pub(crate) fn saved_query_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let query = self
            .saved_queries
            .get(name)
            .ok_or_else(|| format!("unknown saved reference query {name:?}"))?;
        let index = &self.indexes[&query.index_id];
        let (outcome, hits) = if let Some(board) = &query.board_id {
            if let Some(references) = index
                .projects
                .get(&query.project_id)
                .and_then(|boards| boards.get(board))
            {
                let hits: Vec<_> = references.get(&index.reference).into_iter().map(|reference|
                    serde_json::json!({"project_id":query.project_id,"board_id":board,"reference":reference})
                ).collect();
                ("executed", Some(hits))
            } else {
                ("unknown_board_binding", None)
            }
        } else {
            ("missing_board_binding", None)
        };
        Ok(serde_json::json!({
            "revision":revision,"query_id":name,"inputs":query,"hits":hits,"outcome":outcome,
        }))
    }

    pub(crate) fn saved_query_review(&self, revision: u64) -> Result<serde_json::Value> {
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in self.saved_queries.keys() {
            let report = self.saved_query_report(revision, name)?;
            let explanation = match report["outcome"].as_str() {
                Some("missing_board_binding") => {
                    Some("Bind a board before this saved query can run.")
                }
                Some("unknown_board_binding") => {
                    Some("The saved board scope is absent from the selected reference index.")
                }
                _ => None,
            };
            if let Some(explanation) = explanation {
                findings.push(serde_json::json!({
                    "query_id":name,"index_id":report["inputs"]["index_id"],
                    "outcome":report["outcome"],"explanation":explanation,
                }));
            }
            reports.push(report);
        }
        Ok(serde_json::json!({"revision":revision,"reports":reports,"findings":findings}))
    }

    pub(crate) fn has_saved_queries(&self) -> bool {
        !self.saved_queries.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, provenance) in &self.provenance {
            id(name)?;
            provenance.validate()?;
        }
        for (name, query) in &self.resistance_queries {
            id(name)?;
            query.validate()?;
        }
        for (name, query) in &self.connectivity_queries {
            id(name)?;
            query.validate(board)?;
        }
        for (name, query) in &self.saved_queries {
            id(name)?;
            query.validate(self)?;
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ResistanceUnit {
    Milliohm,
    Ohm,
    Kiloohm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Resistance {
    value: u32,
    unit: ResistanceUnit,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResistanceQuery {
    expected: Resistance,
    candidates: BTreeMap<String, Resistance>,
}

impl ResistanceQuery {
    fn validate(&self) -> Result<()> {
        if !(1..=10_000).contains(&self.candidates.len()) {
            return Err("resistance search requires 1 to 10000 candidate properties".into());
        }
        for candidate in self.candidates.keys() {
            id(candidate)?;
        }
        Ok(())
    }
}

/// Provenance recorded beside a saved project-local search.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchProvenance {
    pub(crate) source_revision: u64,
    pub(crate) owner_ids: BTreeSet<String>,
    pub(crate) query_id: String,
    pub(crate) query: serde_json::Value,
}

impl SearchProvenance {
    fn validate(&self) -> Result<()> {
        id(&self.query_id)?;
        if self.owner_ids.is_empty() || self.owner_ids.len() > 64 {
            return Err("search provenance requires 1 to 64 owner IDs".into());
        }
        for owner in &self.owner_ids {
            id(owner)?;
        }
        if !self.query.is_object() {
            return Err("search provenance query must be an object".into());
        }
        Ok(())
    }
}

/// Save the complete provenance for a query in this local project.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSearchProvenance {
    id: String,
    provenance: SearchProvenance,
}

impl SetSearchProvenance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.provenance.validate()?;
        board
            .project_search
            .provenance
            .insert(self.id, self.provenance);
        Ok(())
    }
}

/// Store a resistance query and its explicitly supplied named properties.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetResistanceQuery {
    id: String,
    query: ResistanceQuery,
}

impl SetResistanceQuery {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.query.validate()?;
        board
            .project_search
            .resistance_queries
            .insert(self.id, self.query);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConnectivityQuery {
    rails: BTreeSet<String>,
}

impl ConnectivityQuery {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.rails.len() != 2 {
            return Err("a connectivity query requires two distinct rail names".into());
        }
        for rail in &self.rails {
            board.require_net(rail)?;
        }
        Ok(())
    }
}

/// Save a predicate requiring placed parts to connect to both declared rails.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSearchConnectivity {
    id: String,
    query: ConnectivityQuery,
}

impl SetSearchConnectivity {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.query.validate(board)?;
        board
            .project_search
            .connectivity_queries
            .insert(self.id, self.query);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SavedQuery {
    index_id: String,
    project_id: String,
    board_id: Option<String>,
}

impl SavedQuery {
    fn validate(&self, search: &ProjectSearch) -> Result<()> {
        if !search.indexes.contains_key(&self.index_id) {
            return Err(format!("unknown saved query index {:?}", self.index_id).into());
        }
        id(&self.project_id)?;
        if let Some(board) = &self.board_id {
            id(board)?;
        }
        Ok(())
    }
}

/// Persist a project scope and an optional board parameter for a saved reference query.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSavedReferenceQuery {
    id: String,
    query: SavedQuery,
}

impl SetSavedReferenceQuery {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.query.validate(&board.project_search)?;
        board
            .project_search
            .saved_queries
            .insert(self.id, self.query);
        Ok(())
    }
}
