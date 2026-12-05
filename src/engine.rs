use crate::export;
use crate::fab::{Bundle, Snapshot};
use crate::model::{Edit, Result, edit};
use crate::project::with_project;
use crate::{parts, router};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Engine {
    project: PathBuf,
    artifacts: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Find {
    #[serde(default)]
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    revision: u64,
    #[serde(default)]
    edits: Vec<Edit>,
    route: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    revision: u64,
    footprint: Edit,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    revision: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExportFormat {
    Preview,
    Fab,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    revision: Option<u64>,
    format: Option<ExportFormat>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Transaction {
    Status,
    Checkpoint { revision: u64, name: String },
    Restore { revision: u64, name: String },
    Undo { revision: u64 },
}

fn args<T: DeserializeOwned>(value: Value) -> Result<T> {
    Ok(serde_json::from_value(value)?)
}

impl Engine {
    pub fn new(project: impl Into<PathBuf>, artifacts: Option<PathBuf>) -> Self {
        let project = project.into();
        let artifacts = artifacts.unwrap_or_else(|| {
            let mut path = project.as_os_str().to_owned();
            path.push(".artifacts");
            PathBuf::from(path)
        });
        Self { project, artifacts }
    }

    fn output_path(&self, name: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.artifacts)?;
        let path = std::path::absolute(self.artifacts.join(name))?;
        if let (Ok(project), Ok(output)) = (self.project.canonicalize(), path.canonicalize())
            && project == output
        {
            return Err("artifact path overlaps the active project".into());
        }
        Ok(path)
    }

    pub fn call(&self, name: &str, input: Value) -> Result<Value> {
        match name {
            "find" => {
                let Find { query } = args(input)?;
                with_project(&self.project, false, |p| {
                    Ok(json!({"parts": parts::find(p.board(p.head())?, &query)}))
                })
            }
            "apply" => {
                let Apply {
                    revision,
                    edits,
                    route,
                } = args(input)?;
                self.apply(revision, edits, route.as_deref())
            }
            "import" => {
                let Import {
                    revision,
                    footprint,
                } = args(input)?;
                if !matches!(footprint, Edit::Footprint { .. }) {
                    return Err("import expects an Etchline footprint edit".into());
                }
                self.apply(revision, vec![footprint], None)
            }
            "inspect" => {
                let Selected { revision } = args(input)?;
                with_project(&self.project, false, |project| {
                    let revision = revision.unwrap_or_else(|| project.head());
                    let board = project.board(revision)?;
                    let path = self.output_path(&format!("drc-r{revision}.json"))?;
                    let count = export::report(board, revision, &path)?;
                    Ok(
                        json!({"revision":revision,"ok":count == 0,"issue_count":count,"report":path,
                        "components":board.components.len(),"nets":board.nets.len(),
                        "tracks":board.tracks.len(),"vias":board.vias.len()}),
                    )
                })
            }
            "tx" => {
                let transaction: Transaction = args(input)?;
                with_project(
                    &self.project,
                    !matches!(transaction, Transaction::Status),
                    |p| {
                        match transaction {
                            Transaction::Status => {}
                            Transaction::Checkpoint { revision, name } => {
                                p.checkpoint(revision, name)?
                            }
                            Transaction::Restore { revision, name } => {
                                p.restore(revision, &name)?
                            }
                            Transaction::Undo { revision } => p.undo(revision)?,
                        }
                        Ok(json!({"revision":p.head(),"checkpoints":p.checkpoints()}))
                    },
                )
            }
            "export" => {
                let Export { revision, format } = args(input)?;
                with_project(&self.project, false, |project| {
                    if matches!(format, Some(ExportFormat::Fab)) {
                        let bundle = Bundle::build(Snapshot::select(project, revision)?)?;
                        return bundle.publish(&self.output_path(&bundle.filename())?);
                    }
                    let revision = revision.unwrap_or_else(|| project.head());
                    let png = self.output_path(&format!("board-r{revision}.png"))?;
                    let native = self.output_path(&format!("board-r{revision}.etch"))?;
                    export::save(project, revision, &png, &native)
                })
            }
            _ => Err(format!("unknown tool {name}").into()),
        }
    }

    fn apply(&self, revision: u64, edits: Vec<Edit>, command: Option<&str>) -> Result<Value> {
        if edits.is_empty() && command.is_none() {
            return Err("apply requires edits or a route command".into());
        }
        with_project(&self.project, true, |p| {
            let unresolved = p.apply(revision, |board| {
                for change in edits {
                    edit(board, change, parts::get)?;
                }
                command.map(|cmd| router::route(board, cmd)).transpose()
            })?;
            let mut result = json!({"revision":p.head()});
            if let Some(unresolved) = unresolved {
                result["unresolved"] = json!(unresolved);
            }
            Ok(result)
        })
    }
}

pub fn read_json(path: impl AsRef<Path>) -> Result<Value> {
    Ok(serde_json::from_reader(std::fs::File::open(path)?)?)
}
