use crate::model::Result;
use serde::Deserialize;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

const DESCRIPTOR_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    project: PathBuf,
    artifacts: Option<PathBuf>,
}

/// A local descriptor with a project path resolved from its own directory.
pub struct Descriptor {
    project: PathBuf,
    artifacts: Option<PathBuf>,
}

impl Descriptor {
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let input = BufReader::new(File::open(&path)?);
        let document: Document = serde_json::from_reader(input)?;
        if document.version != DESCRIPTOR_VERSION {
            return Err(format!(
                "Unsupported workspace descriptor version {}",
                document.version
            )
            .into());
        }
        if document.project.as_os_str().is_empty() {
            return Err("Workspace project path cannot be empty".into());
        }
        let directory = path
            .parent()
            .ok_or("Workspace descriptor must have a parent directory")?;
        let project = directory.join(document.project);
        if document
            .artifacts
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty())
        {
            return Err("Workspace artifact path cannot be empty".into());
        }
        let artifacts = document
            .artifacts
            .map(|path| project.parent().unwrap_or(directory).join(path));
        Ok(Self { project, artifacts })
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The descriptor's optional artifact directory, relative to the project.
    pub fn artifacts(&self) -> Option<&Path> {
        self.artifacts.as_deref()
    }
}
