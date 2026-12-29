//! Relative model file references for project-local SPICE bindings.

mod declarations;

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpiceModels {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    local_files: BTreeMap<String, LocalModelFile>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    subcircuit_bindings: BTreeMap<String, SubcircuitBinding>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    corner_selections: BTreeMap<String, CornerSelection>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    include_graphs: BTreeMap<String, IncludeGraph>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    redistribution: BTreeMap<String, Redistribution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LocalModelFile {
    relative_path: String,
}

impl LocalModelFile {
    fn validate(&self) -> Result<()> {
        if self
            .relative_path
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '\\' | '"'))
            || !crate::workspace::is_relative_file(Path::new(&self.relative_path))
        {
            return Err(
                "SPICE model file needs a portable path relative to the project directory".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SubcircuitBinding {
    pub(crate) model_id: String,
    pub(crate) subcircuit: String,
    pub(crate) terminals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CornerSelection {
    model_id: String,
    corner: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IncludeGraph {
    includes: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Redistribution {
    Shareable,
    Restricted,
}

fn validate_spice_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_+-.!#:%".contains(&byte))
    {
        return Err(format!("invalid SPICE name {name:?}").into());
    }
    Ok(())
}

impl SubcircuitBinding {
    fn validate(&self) -> Result<()> {
        validate_spice_name(&self.subcircuit)?;
        let mut terminals = BTreeSet::new();
        for terminal in &self.terminals {
            validate_spice_name(terminal)?;
            if !terminals.insert(terminal.to_ascii_lowercase()) {
                return Err(format!("duplicate subcircuit terminal {terminal:?}").into());
            }
        }
        Ok(())
    }
}

struct SharedModelPlan {
    report: serde_json::Value,
    members: BTreeMap<String, PathBuf>,
}

impl SharedModelPlan {
    fn into_parts(self) -> (serde_json::Value, BTreeMap<String, PathBuf>) {
        let mut report = self.report;
        report["archive_entries"] = serde_json::json!(self.members.keys().collect::<Vec<_>>());
        (report, self.members)
    }
}

impl SpiceModels {
    fn local_file(&self, id: &str) -> Result<&LocalModelFile> {
        self.local_files
            .get(id)
            .ok_or_else(|| format!("unknown local SPICE model {id:?}").into())
    }

    pub(crate) fn local_source(&self, project: &Path, id: &str) -> Result<(&str, Vec<u8>)> {
        let model = self.local_file(id)?;
        let path = declarations::model_path(project, &model.relative_path)?
            .ok_or_else(|| format!("local SPICE source {:?} is missing", model.relative_path))?;
        Ok((&model.relative_path, declarations::read_model_bytes(&path)?))
    }

    pub(crate) fn local_file_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let model = self.local_file(id)?;
        let resolved = crate::workspace::resolve_report(
            project_path,
            &json!({
                "base":"project_directory","path":model.relative_path,
            }),
        )?;
        let outcome = if resolved["exists"] == true {
            "resolved"
        } else {
            "missing"
        };
        Ok(json!({
            "revision":revision,"model_id":id,"relative_path":model.relative_path,
            "resolved_path":resolved["path"],"outcome":outcome,
        }))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.local_files.is_empty()
    }

    pub(crate) fn subcircuit_binding(&self, id: &str) -> Result<&SubcircuitBinding> {
        self.subcircuit_bindings
            .get(id)
            .ok_or_else(|| format!("unknown SPICE subcircuit binding {id:?}").into())
    }

    pub(crate) fn subcircuit_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let binding = self.subcircuit_binding(id)?;
        let model = self.local_file(&binding.model_id)?;
        let content = declarations::read_model(project_path, &model.relative_path)?;
        let declared = content
            .as_deref()
            .map(|text| declarations::subcircuit_terminals(text, &binding.subcircuit))
            .transpose()?
            .flatten();
        let outcome = match &declared {
            None if content.is_none() => "model_file_missing",
            None => "subcircuit_missing",
            Some(terminals) => {
                let expected: Vec<_> = binding
                    .terminals
                    .iter()
                    .map(|pin| pin.to_ascii_lowercase())
                    .collect();
                let actual: Vec<_> = terminals
                    .iter()
                    .map(|pin| pin.to_ascii_lowercase())
                    .collect();
                if expected == actual {
                    "matches"
                } else if expected.iter().collect::<BTreeSet<_>>() == actual.iter().collect()
                    && expected.len() == actual.len()
                {
                    "terminal_order_mismatch"
                } else {
                    "terminal_mismatch"
                }
            }
        };
        Ok(json!({
            "revision":revision,"binding_id":id,"binding":binding,"relative_path":model.relative_path,
            "declared_terminals":declared,"outcome":outcome,
        }))
    }

    pub(crate) fn has_subcircuit_bindings(&self) -> bool {
        !self.subcircuit_bindings.is_empty()
    }

    pub(crate) fn corner_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let selection = self
            .corner_selections
            .get(id)
            .ok_or_else(|| format!("unknown SPICE corner selection {id:?}"))?;
        let model = self.local_file(&selection.model_id)?;
        let model_text = declarations::read_model(project_path, &model.relative_path)?;
        let available = model_text
            .as_deref()
            .map(declarations::library_corners)
            .unwrap_or_default();
        let matched = available.contains(&selection.corner.to_ascii_lowercase());
        let outcome = if model_text.is_none() {
            "model_file_missing"
        } else if matched {
            "resolved"
        } else {
            "unresolved_corner"
        };
        Ok(json!({
            "revision":revision,"selection_id":id,"selection":selection,
            "relative_path":model.relative_path,"available_corners":available,
            "resolved_corner":matched.then_some(&selection.corner),"outcome":outcome,
        }))
    }

    pub(crate) fn has_corner_selections(&self) -> bool {
        !self.corner_selections.is_empty()
    }

    pub(crate) fn include_graph_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let graph = self
            .include_graphs
            .get(id)
            .ok_or_else(|| format!("unknown SPICE include graph {id:?}"))?;
        let order = crate::dependency_order::dependency_order(&graph.includes)?;
        let mut models = BTreeMap::new();
        for name in graph.includes.keys() {
            models.insert(name, &self.local_file(name)?.relative_path);
        }
        Ok(json!({
            "revision":revision,"graph_id":id,"models":models,"includes":graph.includes,
            "include_order":order.ready_order,"blocked_models":order.blocked,"cycle_models":order.cycle,
            "outcome":if order.cycle.is_empty() {"ordered"} else {"recursive_include"},
        }))
    }

    pub(crate) fn include_graph_review(&self, revision: u64) -> Result<serde_json::Value> {
        use serde_json::json;
        let mut graphs = Vec::new();
        let mut findings = Vec::new();
        for id in self.include_graphs.keys() {
            let report = self.include_graph_report(revision, id)?;
            if report["outcome"] == "recursive_include" {
                findings.push(json!({
                    "graph_id":id,"cycle_models":report["cycle_models"],"code":"recursive_include",
                    "explanation":"These local model dependencies form a recursive include cycle.",
                }));
            }
            graphs.push(report);
        }
        Ok(json!({"revision":revision,"graphs":graphs,"findings":findings}))
    }

    pub(crate) fn has_include_graphs(&self) -> bool {
        !self.include_graphs.is_empty()
    }

    fn validate_include_graph(&self, graph: &IncludeGraph) -> Result<()> {
        if graph.includes.is_empty() {
            return Err("SPICE include graph needs at least one model".into());
        }
        for (parent, includes) in &graph.includes {
            self.local_file(parent)?;
            for included in includes {
                if !graph.includes.contains_key(included) {
                    return Err(format!(
                        "model {parent:?} includes undeclared graph member {included:?}"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    fn shared_model_plan(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<SharedModelPlan> {
        use serde_json::json;
        use std::path::Component;

        let graph = self
            .include_graphs
            .get(id)
            .ok_or_else(|| format!("unknown SPICE include graph {id:?}"))?;
        let order = crate::dependency_order::dependency_order(&graph.includes)?;
        let mut restricted_paths = BTreeSet::new();
        for (model_id, flag) in &self.redistribution {
            if *flag == Redistribution::Restricted
                && let Some(path) = declarations::model_path(
                    project_path,
                    &self.local_file(model_id)?.relative_path,
                )?
            {
                restricted_paths.insert(path);
            }
        }

        let mut exported = BTreeSet::new();
        let mut members = BTreeMap::new();
        let mut results = BTreeMap::new();
        for &name in order.ready_order.iter().chain(&order.blocked) {
            let model = self.local_file(name)?;
            let mut archive_path = None;
            let outcome = match self.redistribution.get(name) {
                None => "permission_missing",
                Some(Redistribution::Restricted) => "restricted",
                Some(Redistribution::Shareable) if order.blocked.contains(name) => {
                    "recursive_include"
                }
                Some(Redistribution::Shareable)
                    if graph.includes[name]
                        .iter()
                        .any(|other| !exported.contains(other)) =>
                {
                    "dependency_unavailable"
                }
                Some(Redistribution::Shareable) => {
                    match declarations::model_path(project_path, &model.relative_path)? {
                        None => "model_file_missing",
                        Some(path) if restricted_paths.contains(&path) => "restricted_file_alias",
                        Some(path) => {
                            let parts = Path::new(&model.relative_path)
                                .components()
                                .filter_map(|component| match component {
                                    Component::Normal(part) => part.to_str(),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("/");
                            let entry = format!("model-files/{parts}");
                            members.insert(entry.clone(), path);
                            exported.insert(name.to_owned());
                            archive_path = Some(entry);
                            "included"
                        }
                    }
                }
            };
            results.insert(name, json!({
                "relative_path":model.relative_path,"outcome":outcome,"archive_path":archive_path,
            }));
        }
        Ok(SharedModelPlan {
            report: json!({"revision":revision,"graph_id":id,"models":results,"included_models":exported}),
            members,
        })
    }

    pub(crate) fn shared_model_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        Ok(self
            .shared_model_plan(revision, project_path, id)?
            .into_parts()
            .0)
    }

    pub(crate) fn export_shared_models(
        &self,
        revision: u64,
        project_path: &Path,
        graph: &str,
        source: &serde_json::Value,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let (report, members) = self
            .shared_model_plan(revision, project_path, graph)?
            .into_parts();
        let mut files = BTreeMap::from([
            (
                "spice-model-source.json".into(),
                serde_json::to_vec_pretty(source)?,
            ),
            (
                "spice-model-outcome.json".into(),
                serde_json::to_vec_pretty(&report)?,
            ),
        ]);
        let mut model_bytes = 0usize;
        for (entry, path) in members {
            let bytes = declarations::read_model_bytes(&path)?;
            model_bytes += bytes.len();
            if model_bytes > 128 * 1024 * 1024 {
                return Err("shared SPICE model files exceed the archive size limit".into());
            }
            files.insert(entry, bytes);
        }
        crate::fab::publish_fresh_binary_archive(destination, &files)?;
        Ok(report)
    }

    pub(crate) fn has_redistribution_flags(&self) -> bool {
        !self.redistribution.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, model) in &self.local_files {
            id(name)?;
            model.validate()?;
        }
        for (name, binding) in &self.subcircuit_bindings {
            id(name)?;
            self.local_file(&binding.model_id)?;
            binding.validate()?;
        }
        for (name, selection) in &self.corner_selections {
            id(name)?;
            self.local_file(&selection.model_id)?;
            validate_spice_name(&selection.corner)?;
        }
        for (name, graph) in &self.include_graphs {
            id(name)?;
            self.validate_include_graph(graph)?;
        }
        for model in self.redistribution.keys() {
            self.local_file(model)?;
        }
        Ok(())
    }
}

/// Refer to a local SPICE model file using its project-relative path.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceLocalModelFile {
    id: String,
    model: LocalModelFile,
}

impl SetSpiceLocalModelFile {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.model.validate()?;
        board.spice_models.local_files.insert(self.id, self.model);
        Ok(())
    }
}

/// Declare the terminal order expected from one local subcircuit model.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceSubcircuitBinding {
    id: String,
    binding: SubcircuitBinding,
}

impl SetSpiceSubcircuitBinding {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let models = &mut board.spice_models;
        models.local_file(&self.binding.model_id)?;
        self.binding.validate()?;
        models.subcircuit_bindings.insert(self.id, self.binding);
        Ok(())
    }
}

/// Choose a named library section for a local SPICE model.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceCornerSelection {
    id: String,
    selection: CornerSelection,
}

impl SetSpiceCornerSelection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        validate_spice_name(&self.selection.corner)?;
        let models = &mut board.spice_models;
        models.local_file(&self.selection.model_id)?;
        models.corner_selections.insert(self.id, self.selection);
        Ok(())
    }
}

/// Record explicit include dependencies between named local models.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceIncludeGraph {
    id: String,
    graph: IncludeGraph,
}

impl SetSpiceIncludeGraph {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let models = &mut board.spice_models;
        models.validate_include_graph(&self.graph)?;
        models.include_graphs.insert(self.id, self.graph);
        Ok(())
    }
}

/// Record whether the author permits a local model file in a shared export.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceModelRedistribution {
    model_id: String,
    redistribution: Redistribution,
}

impl SetSpiceModelRedistribution {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let models = &mut board.spice_models;
        models.local_file(&self.model_id)?;
        models
            .redistribution
            .insert(self.model_id, self.redistribution);
        Ok(())
    }
}
