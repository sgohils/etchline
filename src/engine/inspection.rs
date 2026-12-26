use super::Engine;
use crate::error::{CallError, tool_codes};
use crate::model::Result;
use crate::project::with_project;
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_PAGE: usize = 200;
const DEFAULT_PAGE: usize = 50;
const REQUEST_SCHEMA_VERSION: u64 = 2;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    view: String,
    revision: Option<u64>,
    fields: Option<Vec<String>>,
    #[serde(default)]
    estimate_bytes: bool,
    inline_bytes: Option<usize>,
    #[serde(default)]
    page: Page,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    limit: Option<usize>,
    cursor: Option<String>,
}

struct Window {
    revision: u64,
    start: usize,
    end: usize,
    total: usize,
}

impl Page {
    fn window(&self, view: &str, revision: u64, total: usize) -> Result<Window> {
        let limit = self.limit.unwrap_or(DEFAULT_PAGE);
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(CallError::new(
                tool_codes::INVALID_ARGUMENTS,
                "Page limit must be in 1..=200",
            )
            .at("page")
            .into());
        }
        let start = if let Some(cursor) = &self.cursor {
            let mut fields = cursor.split(':');
            let versions_match = [REQUEST_SCHEMA_VERSION, crate::mcp::TOOL_RESPONSE_VERSION]
                .into_iter()
                .all(|version| fields.next().and_then(|field| field.parse().ok()) == Some(version));
            let kind = fields.next();
            let cursor_revision = fields.next().and_then(|field| field.parse::<u64>().ok());
            let valid = match (kind, fields.next(), fields.next()) {
                (Some(kind), Some(offset), None)
                    if versions_match && kind == view && cursor_revision == Some(revision) =>
                {
                    offset.parse::<usize>().ok().filter(|start| *start < total)
                }
                _ => None,
            };
            valid.ok_or_else(|| {
                let mut error = CallError::new(
                    tool_codes::STALE_CURSOR,
                    "Cursor does not match the inspection schema or revision. Restart without a cursor.",
                )
                .at("page")
                .at_revision(revision);
                error.path = Some("/page/cursor".into());
                error.details = Some(json!({
                    "request_schema_version":REQUEST_SCHEMA_VERSION,
                    "tool_response_version":crate::mcp::TOOL_RESPONSE_VERSION,
                    "cursor_revision":cursor_revision,
                    "requested_revision":revision,
                }));
                error
            })?
        } else {
            0
        };
        Ok(Window {
            revision,
            start,
            end: start.saturating_add(limit).min(total),
            total,
        })
    }
}

#[derive(Default)]
struct ByteCount(usize);

impl std::io::Write for ByteCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn serialized_bytes(value: &Value) -> Result<usize> {
    let mut count = ByteCount::default();
    serde_json::to_writer(&mut count, value)?;
    Ok(count.0)
}

impl Window {
    fn response(&self, view: &str, rows: Vec<Value>) -> Value {
        let next = (self.end < self.total).then(|| {
            format!(
                "{REQUEST_SCHEMA_VERSION}:{}:{view}:{}:{}",
                crate::mcp::TOOL_RESPONSE_VERSION,
                self.revision,
                self.end
            )
        });
        json!({"revision":self.revision,"view":view,"total":self.total,"rows":rows,"next_cursor":next,
            "schema_version":crate::mcp::TOOL_RESPONSE_VERSION,"transport":"inline"})
    }
}

impl Request {
    fn response(&self, engine: &Engine, window: &Window, rows: Vec<Value>) -> Result<Value> {
        let mut result = window.response(&self.view, self.project_rows(rows)?);
        if self.estimate_bytes || self.inline_bytes.is_some() {
            let bytes = serialized_bytes(&result)?;
            if let Some(limit) = self.inline_bytes {
                if !(256..=1_048_576).contains(&limit) {
                    return Err(CallError::new(
                        tool_codes::INVALID_ARGUMENTS,
                        "Inline budget must be in 256..=1048576 bytes",
                    )
                    .at("inline_bytes")
                    .into());
                }
                if bytes > limit {
                    let payload = serde_json::to_vec(&result)?;
                    let report = engine.write_report(
                        &format!("{}-page", self.view),
                        window.revision,
                        &payload,
                    )?;
                    return Ok(
                        json!({"revision":window.revision,"view":self.view,"total":window.total,
                        "serialized_bytes":bytes,"report":crate::native_path::encode(&report),"next_cursor":result["next_cursor"],
                        "schema_version":crate::mcp::TOOL_RESPONSE_VERSION,"transport":"file"}),
                    );
                }
            }
            if self.estimate_bytes {
                result["serialized_bytes"] = json!(bytes);
            }
        }
        Ok(result)
    }

    fn project_rows(&self, mut rows: Vec<Value>) -> Result<Vec<Value>> {
        let Some(fields) = &self.fields else {
            return Ok(rows);
        };
        let supported: &[&str] = match self.view.as_str() {
            "components" => &[
                "reference",
                "part",
                "library_revision",
                "at_um",
                "side",
                "rotation_mdeg",
            ],
            "drc_findings" => &[
                "code",
                "net",
                "items",
                "at_um",
                "side",
                "layer",
                "reason",
                "finding_id",
                "actual_um",
                "limit_um",
            ],
            _ => &[],
        };
        if fields.is_empty()
            || fields.len() > supported.len()
            || fields
                .iter()
                .any(|field| !supported.contains(&field.as_str()))
        {
            return Err(CallError::new(
                tool_codes::INVALID_ARGUMENTS,
                "Unknown or empty inspection field selection",
            )
            .at("fields")
            .into());
        }
        for row in &mut rows {
            if let Some(record) = row.as_object_mut() {
                record.retain(|key, _| fields.contains(key));
            }
        }
        Ok(rows)
    }
}

pub(crate) const MAX_BATCH_INSPECTIONS: usize = 32;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BatchRequest {
    #[serde(rename = "view")]
    _view: String,
    revision: u64,
    requests: Vec<BatchInspection>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "view", rename_all = "snake_case", deny_unknown_fields)]
enum BatchInspection {
    Stackup { key: Option<String> },
    NetMembership { net: String, key: Option<String> },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NetMembershipRequest {
    #[serde(rename = "view")]
    _view: String,
    revision: u64,
    net: String,
}

pub(super) fn stackup_inventory(board: &crate::model::Board, revision: u64) -> Value {
    let mut stackup = json!({"revision":revision,"thickness_um":board.thickness_um(),
        "copper_layers":board.copper_layer_names().collect::<Vec<_>>()});
    if !board.via_spans.is_empty() {
        stackup["routing_via_spans"] = json!(board.via_spans);
    }
    if let Some(physical) = &board.physical_stackup {
        stackup["physical_stackup"] = json!({
            "fabrication_profile":physical.fabrication_profile,
            "fabrication_profile_version":physical.fabrication_profile_version,
            "fabrication_profile_layers":physical.fabrication_profile_layers,
            "via_capability_um":physical.via_capability_um,
            "copper_um":physical.copper_um,
            "thickness_tolerance_um":physical.total_tolerance_um,
            "foil_um":physical.foil_um,
            "materials":physical.materials,
            "dielectrics":physical.dielectrics,
            "conductors":physical.conductors(board),
            "reference_planes":physical.reference_planes,
        });
        stackup["physical_stackup"]["missing_material_facts"] =
            json!(crate::stackup::missing_material_facts(physical));
    }
    stackup
}

fn net_membership(board: &crate::model::Board, revision: u64, net: &str) -> Result<Value> {
    board.require_net(net)?;
    Ok(json!({"revision":revision,"net":net,"members":board.resolved_net_endpoints(net)}))
}

impl Engine {
    pub(super) fn inspect_net_membership(&self, request: NetMembershipRequest) -> Result<Value> {
        let project = super::read_snapshot(&self.project)?;
        net_membership(
            project.board(request.revision)?,
            request.revision,
            &request.net,
        )
    }

    pub(super) fn inspect_batch(&self, request: BatchRequest) -> Result<Value> {
        if !(1..=MAX_BATCH_INSPECTIONS).contains(&request.requests.len()) {
            let mut error = CallError::new(
                tool_codes::INVALID_ARGUMENTS,
                format!("Supply between 1 and {MAX_BATCH_INSPECTIONS} inspection requests"),
            )
            .at("requests");
            error.path = Some("/requests".into());
            error.details =
                Some(json!({"maximum":MAX_BATCH_INSPECTIONS,"provided":request.requests.len()}));
            return Err(error.into());
        }
        let mut keys = std::collections::BTreeSet::new();
        for (index, request) in request.requests.iter().enumerate() {
            let key = match request {
                BatchInspection::Stackup { key } | BatchInspection::NetMembership { key, .. } => {
                    key
                }
            };
            if let Some(key) = key
                && !keys.insert(key)
            {
                let mut error = CallError::new(
                    tool_codes::INVALID_ARGUMENTS,
                    format!("Duplicate inspection key {key:?}"),
                )
                .at("requests");
                error.path = Some(format!("/requests/{index}/key"));
                error.details = Some(json!({"key":key}));
                return Err(error.into());
            }
        }
        let project = super::read_snapshot(&self.project)?;
        let board = project.board(request.revision)?;
        let results = request
            .requests
            .into_iter()
            .map(|query| {
                let (key, result) = match query {
                    BatchInspection::Stackup { key } => {
                        (key, Ok(stackup_inventory(board, request.revision)))
                    }
                    BatchInspection::NetMembership { net, key } => {
                        (key, net_membership(board, request.revision, &net))
                    }
                };
                let mut reply = result.unwrap_or_else(|error| {
                    json!({"error":CallError::new(tool_codes::INVALID_ARGUMENTS,error).at("net")})
                });
                if let Some(key) = key {
                    reply["key"] = json!(key);
                }
                reply
            })
            .collect::<Vec<_>>();
        Ok(json!({"revision": request.revision, "results":results}))
    }
}

impl Engine {
    pub(super) fn inspect_page(&self, request: Request) -> Result<Value> {
        with_project(&self.project, false, |project| {
            let revision = request.revision.unwrap_or_else(|| project.head());
            let board = project.board(revision)?;
            let view = request.view.as_str();
            if view == "drc_findings" {
                use sha2::{Digest, Sha256};
                let findings = crate::geometry::check(board);
                let mut identities = findings
                    .iter()
                    .map(|finding| {
                        let bytes = serde_json::to_vec(finding)?;
                        Ok((format!("{:x}", Sha256::digest(&bytes)), finding))
                    })
                    .collect::<Result<Vec<_>>>()?;
                identities.sort_by(|a, b| a.0.cmp(&b.0));
                let window = request.page.window(view, revision, identities.len())?;
                let rows = identities[window.start..window.end]
                    .iter()
                    .enumerate()
                    .map(|(index, (digest, finding))| {
                        let mut row = serde_json::to_value(finding)?;
                        let first = identities.partition_point(|(other, _)| other < digest);
                        let occurrence = window.start + index - first;
                        row["finding_id"] = json!(format!("{digest}/{occurrence:08}"));
                        Ok(row)
                    })
                    .collect::<Result<Vec<_>>>()?;
                let mut page = request.response(self, &window, rows)?;
                page["snapshot_id"] = project.snapshot_identity(revision)?["snapshot_id"].clone();
                return Ok(page);
            }
            let window = request
                .page
                .window(view, revision, board.components.len())?;
            let rows=board.components.iter().skip(window.start).take(window.end-window.start)
                .map(|(reference,component)|json!({"reference":reference,"part":component.part,
                    "library_revision":component.library_revision,"at_um":component.at,
                    "side":component.side,"rotation_mdeg":component.rotation_mdeg.unwrap_or(i32::from(component.rotation)*1000)})).collect();
            request.response(self, &window, rows)
        })
    }
}
