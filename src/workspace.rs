use crate::error::CallError;
use crate::model::{Result, id};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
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
    #[serde(default)]
    catalogs: Vec<CatalogRegistration>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRegistration {
    pub name: String,
    pub path: PathBuf,
}

/// A local descriptor with a project path resolved from its own directory.
pub struct Descriptor {
    source: PathBuf,
    project: PathBuf,
    artifacts: Option<PathBuf>,
    catalogs: Vec<CatalogRegistration>,
}

impl Descriptor {
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let source = std::path::absolute(path).map_err(|error| descriptor_error(path, error))?;
        let file = File::open(&source).map_err(|error| descriptor_error(&source, error))?;
        let mut document: Document = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| descriptor_error(&source, error))?;
        if document.version != DESCRIPTOR_VERSION {
            return Err(descriptor_error(
                &source,
                format!(
                    "Unsupported workspace descriptor version {}",
                    document.version
                ),
            )
            .into());
        }
        if document.project.as_os_str().is_empty() {
            return Err(descriptor_error(&source, "Workspace project path cannot be empty").into());
        }
        let directory = source.parent().ok_or_else(|| {
            descriptor_error(&source, "Workspace descriptor must have a parent directory")
        })?;
        let project = directory.join(document.project);
        if document
            .artifacts
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty())
        {
            return Err(
                descriptor_error(&source, "Workspace artifact path cannot be empty").into(),
            );
        }
        let artifacts = document
            .artifacts
            .map(|path| project.parent().unwrap_or(directory).join(path));
        let mut names = BTreeMap::new();
        for (index, registration) in document.catalogs.iter_mut().enumerate() {
            id(&registration.name).map_err(|error| {
                descriptor_error(
                    &source,
                    format!("Invalid catalog name in registration {index}. {error}"),
                )
            })?;
            if let Some(prior) = names.insert(registration.name.clone(), index) {
                let mut error = CallError::new(
                    "conflicting_options",
                    format!(
                        "Catalog name {} is registered more than once.",
                        registration.name
                    ),
                )
                .at("workspace");
                error.paths = vec![
                    format!("/catalogs/{prior}/name"),
                    format!("/catalogs/{index}/name"),
                ];
                error.path = error.paths.last().cloned();
                error.details = Some(json!({"descriptor":crate::native_path::encode(&source),
                    "name":registration.name,"entries":[prior,index]}));
                return Err(error.into());
            }
            if registration.path.as_os_str().is_empty() {
                return Err(descriptor_error(
                    &source,
                    format!("Catalog {} needs a file path.", registration.name),
                )
                .into());
            }
            registration.path = directory.join(&registration.path);
        }
        Ok(Self {
            source,
            project,
            artifacts,
            catalogs: document.catalogs,
        })
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    /// The descriptor's optional artifact directory, relative to the project.
    pub fn artifacts(&self) -> Option<&Path> {
        self.artifacts.as_deref()
    }

    pub fn catalogs(&self) -> &[CatalogRegistration] {
        &self.catalogs
    }
}

fn descriptor_error(path: &Path, error: impl std::fmt::Display) -> CallError {
    CallError::new(
        "input_file",
        format!("Could not read workspace {}. {error}", path.display()),
    )
    .at("workspace")
}

pub fn default_artifacts(project: &Path) -> PathBuf {
    let mut path = project.as_os_str().to_owned();
    path.push(".artifacts");
    PathBuf::from(path)
}

pub fn configuration(
    project: &Path,
    descriptor: Option<&Descriptor>,
    explicit_artifacts: Option<&Path>,
    explicit_catalogs: &[PathBuf],
) -> Result<serde_json::Value> {
    let project = std::path::absolute(project)?;
    let (artifacts, artifact_source) = if let Some(path) = explicit_artifacts {
        (std::path::absolute(path)?, "flag")
    } else if let Some(path) = descriptor.and_then(Descriptor::artifacts) {
        (path.to_owned(), "descriptor")
    } else {
        (default_artifacts(&project), "built_in")
    };
    let (catalogs, catalog_source) = if !explicit_catalogs.is_empty() {
        let entries = explicit_catalogs
            .iter()
            .map(|path| Ok(json!({"path":crate::native_path::encode(&std::path::absolute(path)?)})))
            .collect::<std::io::Result<Vec<_>>>()?;
        (entries, "flag")
    } else if let Some(descriptor) =
        descriptor.filter(|descriptor| !descriptor.catalogs().is_empty())
    {
        let entries = descriptor.catalogs().iter().map(|catalog| {
            json!({"name":catalog.name,"path":crate::native_path::encode(&catalog.path)})
        }).collect();
        (entries, "descriptor")
    } else {
        (Vec::new(), "built_in")
    };
    Ok(json!({
        "descriptor":descriptor.map(|descriptor| crate::native_path::encode(descriptor.source())),
        "project":{"path":crate::native_path::encode(&project),
            "source":if descriptor.is_some() { "descriptor" } else { "argument" }},
        "artifacts":{"path":crate::native_path::encode(&artifacts),"source":artifact_source},
        "catalogs":{"entries":catalogs,"source":catalog_source}
    }))
}
