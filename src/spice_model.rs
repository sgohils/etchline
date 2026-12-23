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
