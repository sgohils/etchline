use crate::error::CallError;
use crate::export;
use crate::fab::{Bundle, Snapshot};
use crate::model::{Board, Edit, Result, edit};
use crate::project::{read_snapshot, with_project};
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
    #[serde(default)]
    revision: Value,
    #[serde(default = "empty_edits")]
    edits: Value,
    #[serde(default)]
    route: Value,
}

fn empty_edits() -> Value {
    json!([])
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Import {
    Native(NativeImport),
    Asset(AssetImport),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetImport {
    revision: u64,
    format: crate::import::Format,
    path: PathBuf,
    options: Option<Value>,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeImport {
    revision: u64,
    footprint: Edit,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    revision: Option<u64>,
    view: Option<InspectView>,
    topic: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum InspectView {
    Board,
    Schematic,
    Erc,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExportFormat {
    Preview,
    Fab,
    Svg,
    Schematic,
    Glb,
    Stl,
    Obj,
    #[serde(rename = "3mf")]
    ThreeMf,
    Step,
    Blend,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    revision: Option<u64>,
    format: Option<ExportFormat>,
    #[serde(default)]
    board_only: bool,
    #[serde(default)]
    experimental: bool,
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
                if input.get("queries").is_some() {
                    let batch: parts::Batch = args(input)?;
                    with_project(&self.project, false, |p| batch.search(p.board(p.head())?))
                } else {
                    let Find { query } = args(input)?;
                    with_project(&self.project, false, |p| {
                        Ok(json!({"parts": parts::find(p.board(p.head())?, &query)}))
                    })
                }
            }
            "apply" => {
                let Apply {
                    revision,
                    edits,
                    route,
                } = args(input)
                    .map_err(|error| CallError::new("invalid_arguments", error).at("arguments"))?;
                let revision = revision.as_u64().ok_or_else(|| {
                    CallError::new("invalid_arguments", "Expected a nonnegative integer.")
                        .at("revision")
                })?;
                self.apply(revision, edits, route)
            }
            "import" => match args(input)? {
                Import::Native(NativeImport {
                    revision,
                    footprint,
                    preview,
                }) => self.import(revision, preview, || crate::import::Plan::native(footprint)),
                Import::Asset(AssetImport {
                    revision,
                    format,
                    path,
                    options,
                    preview,
                }) => self.import(revision, preview, || format.prepare(&path, options)),
            },
            "inspect" => {
                let Selected {
                    revision,
                    view,
                    topic,
                } = args(input)?;
                if let Some(topic) = topic {
                    if revision.is_some() || view.is_some() {
                        return Err("topic cannot be combined with revision or view".into());
                    }
                    return crate::mcp::help(&topic);
                }
                with_project(&self.project, false, |project| {
                    let revision = revision.unwrap_or_else(|| project.head());
                    let board = project.board(revision)?;
                    let view = match view {
                        Some(InspectView::Schematic) => Some("schematic"),
                        Some(InspectView::Erc) => Some("erc"),
                        None | Some(InspectView::Board) => None,
                    };
                    if let Some(view) = view {
                        let path = self.output_path(&format!("{view}-r{revision}.json"))?;
                        let (count, unknown) =
                            crate::schematic::report(board, revision, view, &path)?;
                        return Ok(
                            json!({"revision":revision,"ok":count == 0,"issue_count":count,
                            "missing_pin_types":unknown,"report":path}),
                        );
                    }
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
                let Export {
                    revision,
                    format,
                    board_only,
                    experimental,
                } = args(input)?;
                if matches!(format, Some(ExportFormat::Step | ExportFormat::Blend)) != experimental
                {
                    return Err("STEP and BLEND require experimental opt-in".into());
                }
                let solid = match format {
                    Some(ExportFormat::Stl) => Some(crate::visual::solid::Format::Stl),
                    Some(ExportFormat::Obj) => Some(crate::visual::solid::Format::Obj),
                    Some(ExportFormat::ThreeMf) => Some(crate::visual::solid::Format::ThreeMf),
                    Some(ExportFormat::Step) => Some(crate::visual::solid::Format::Step),
                    Some(ExportFormat::Blend) => Some(crate::visual::solid::Format::Blend),
                    _ => None,
                };
                if board_only && solid.is_none() {
                    return Err("board_only requires a mesh export format".into());
                }
                with_project(&self.project, false, |project| {
                    if matches!(format, Some(ExportFormat::Fab)) {
                        let bundle = Bundle::build(Snapshot::select(project, revision)?)?;
                        return bundle.publish(&self.output_path(&bundle.filename())?);
                    }
                    let revision = revision.unwrap_or_else(|| project.head());
                    if matches!(format, Some(ExportFormat::Schematic)) {
                        let path = self.output_path(&format!("schematic-r{revision}.svg"))?;
                        crate::schematic::save(project.board(revision)?, &path)?;
                        return Ok(json!({"revision":revision,"svg":path}));
                    }
                    if let Some(solid) = solid {
                        let path = self.output_path(&solid.filename(revision, board_only))?;
                        return solid.save(project.board(revision)?, revision, board_only, &path);
                    }
                    if matches!(format, Some(ExportFormat::Svg)) {
                        let board = project.board(revision)?;
                        let path = self.output_path(&format!("board-r{revision}.svg"))?;
                        crate::visual::svg::save(board, &path)?;
                        return Ok(json!({"revision":revision,"svg":path}));
                    }
                    if matches!(format, Some(ExportFormat::Glb)) {
                        let board = project.board(revision)?;
                        let path = self.output_path(&format!("board-r{revision}.glb"))?;
                        let report = self.output_path(&format!("board-r{revision}-glb.json"))?;
                        crate::visual::glb::save(board, revision, &path, &report)?;
                        return Ok(json!({"revision":revision,"glb":path,"report":report}));
                    }
                    let png = self.output_path(&format!("board-r{revision}.png"))?;
                    let native = self.output_path(&format!("board-r{revision}.etch"))?;
                    export::save(project, revision, &png, &native)
                })
            }
            _ => Err(format!("unknown tool {name}").into()),
        }
    }

    fn import(
        &self,
        revision: u64,
        preview: bool,
        prepare: impl FnOnce() -> Result<crate::import::Plan>,
    ) -> Result<Value> {
        if !preview {
            return with_project(&self.project, true, |project| {
                let omissions = project.apply(revision, |board| {
                    let mut plan = prepare()?;
                    plan.check_mappings(board);
                    if !plan.preview.ready() {
                        return Err(format!(
                            "import blocked: {}",
                            serde_json::to_string(&plan.preview)?
                        )
                        .into());
                    }
                    let omissions = std::mem::take(&mut plan.preview.omissions);
                    plan.execute(board)?;
                    Ok(omissions)
                })?;
                let mut result = json!({"revision":project.head()});
                if !omissions.is_empty() {
                    result["omissions"] = json!(omissions);
                }
                board_sync_summary(project.board(project.head())?, &mut result);
                Ok(result)
            });
        }
        let mut board = read_snapshot(&self.project)?.board(revision)?.clone();
        let plan = prepare();
        let (mut report, validation) = match plan {
            Ok(mut plan) => {
                plan.check_mappings(&board);
                let report = std::mem::take(&mut plan.preview);
                let validation = if report.ready() {
                    plan.execute(&mut board)
                } else {
                    Ok(())
                };
                (report, validation)
            }
            Err(error) => (crate::import::Preview::default(), Err(error)),
        };
        if let Err(error) = validation {
            report.errors.push(error.to_string());
        }
        let ready = report.ready();
        Ok(json!({"revision":revision,"ready":ready,"preview":report}))
    }

    fn apply(&self, revision: u64, edits: Value, command: Value) -> Result<Value> {
        with_project(&self.project, true, |p| {
            let unresolved = p.apply(revision, |board| {
                let edits: Vec<Value> = args(edits).map_err(|error| {
                    CallError::new("invalid_batch", error)
                        .at("edits")
                        .at_revision(revision)
                })?;
                let route_error = |error: &dyn std::fmt::Display| {
                    CallError::new("invalid_route", error)
                        .at("route")
                        .at_revision(revision)
                };
                let command: Option<String> = args(command).map_err(|error| route_error(&error))?;
                if edits.is_empty() && command.is_none() {
                    return Err(CallError::new(
                        "invalid_batch",
                        "Provide edits or a route command.",
                    )
                    .at("edits")
                    .at_revision(revision)
                    .into());
                }
                for (index, change) in edits.into_iter().enumerate() {
                    args(change)
                        .and_then(|change| edit(board, change, parts::get))
                        .map_err(|error| {
                            let mut error = CallError::new("invalid_edit", error)
                                .at("edits")
                                .at_revision(revision);
                            error.edit_index = Some(index);
                            error
                        })?;
                }
                Ok(command
                    .as_deref()
                    .map(|cmd| router::route(board, cmd))
                    .transpose()
                    .map_err(|error| route_error(&error))?)
            })?;
            let mut result = json!({"revision":p.head()});
            if let Some(unresolved) = unresolved {
                result["unresolved"] = json!(unresolved);
            }
            board_sync_summary(p.board(p.head())?, &mut result);
            Ok(result)
        })
    }
}

fn board_sync_summary(board: &Board, result: &mut Value) {
    if let Some(summary) = bounded_nets(board.stale_routes.iter()) {
        result["stale_nets"] = summary;
    }
    let missing = board
        .nets
        .iter()
        .filter_map(|(net, pads)| board.unavailable_pads(pads).next().map(|_| net));
    if let Some(summary) = bounded_nets(missing) {
        result["nets_missing_board_pads"] = summary;
    }
}

fn bounded_nets<'a>(nets: impl Iterator<Item = &'a String>) -> Option<Value> {
    let mut names = Vec::new();
    let mut count = 0;
    for net in nets {
        if count < 8 {
            names.push(net);
        }
        count += 1;
    }
    (count > 0).then(|| json!({"count":count,"nets":names}))
}

pub fn read_json(path: impl AsRef<Path>) -> Result<Value> {
    Ok(serde_json::from_reader(std::fs::File::open(path)?)?)
}
