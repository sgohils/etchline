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
}

/// A local descriptor with a project path resolved from its own directory.
pub struct Descriptor {
    project: PathBuf,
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
        Ok(Self {
            project: directory.join(document.project),
        })
    }

    pub fn project(&self) -> &Path {
        &self.project
    }
}
