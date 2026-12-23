//! Relative model file references for project-local SPICE bindings.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpiceModels {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    local_files: BTreeMap<String, LocalModelFile>,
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

impl SpiceModels {
    fn local_file(&self, id: &str) -> Result<&LocalModelFile> {
        self.local_files
            .get(id)
            .ok_or_else(|| format!("unknown local SPICE model {id:?}").into())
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

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, model) in &self.local_files {
            id(name)?;
            model.validate()?;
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
