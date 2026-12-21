use crate::error::{CallError, tool_codes};
use crate::model::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;

const HISTORY_LIMIT: usize = 64;

pub(super) struct Ticket {
    pub(super) id: String,
    request_id: Value,
    tool: &'static str,
}

struct Waiting {
    id: String,
    request_id: Value,
    cancelled: bool,
}

#[derive(Serialize)]
struct Record {
    operation_id: String,
    request_id: Value,
    tool: &'static str,
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Operations {
    waiting: Mutex<Vec<Waiting>>,
    recent: Mutex<VecDeque<Record>>,
}

impl Operations {
    pub(super) fn accept(&self, request: &Value) -> Option<Ticket> {
        if request["jsonrpc"] != "2.0" {
            return None;
        }
        if request["method"] == "notifications/cancelled" && request.get("id").is_none() {
            if let Some(request_id) = request["params"].get("requestId")
                && let Some(waiting) = self
                    .waiting
                    .lock()
                    .expect("waiting operations")
                    .iter_mut()
                    .find(|waiting| &waiting.request_id == request_id)
            {
                waiting.cancelled = true;
            }
            return None;
        }
        if request["method"] != "tools/call" {
            return None;
        }
        let request_id = request.get("id")?;
        if !super::valid_request_id(request_id) {
            return None;
        }
        let tool = match request["params"]["name"].as_str()? {
            "apply" => "apply",
            "import" => "import",
            "export" => "export",
            _ => return None,
        };
        let id = super::new_operation_id();
        self.waiting
            .lock()
            .expect("waiting operations")
            .push(Waiting {
                id: id.clone(),
                request_id: request_id.clone(),
                cancelled: false,
            });
        Some(Ticket {
            id,
            request_id: request_id.clone(),
            tool,
        })
    }

    /// Claim a queued operation atomically with respect to cancellation.
    pub(super) fn begin(&self, ticket: &Ticket) -> bool {
        let mut waiting = self.waiting.lock().expect("waiting operations");
        let index = waiting
            .iter()
            .position(|waiting| waiting.id == ticket.id)
            .expect("queued operation");
        !waiting.remove(index).cancelled
    }

    pub(super) fn finish(&self, ticket: Ticket, outcome: &'static str, code: Option<&'static str>) {
        let mut recent = self.recent.lock().expect("recent operations");
        if recent.len() == HISTORY_LIMIT {
            recent.pop_back();
        }
        recent.push_front(Record {
            operation_id: ticket.id,
            request_id: ticket.request_id,
            tool: ticket.tool,
            outcome,
            code,
        });
    }

    pub(super) fn inspect(&self, arguments: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Query {
            #[serde(rename = "view")]
            _view: String,
            operation_id: Option<String>,
        }
        let query: Query = serde_json::from_value(arguments).map_err(|cause| {
            CallError::new(tool_codes::INVALID_ARGUMENTS, cause).at("arguments")
        })?;
        let recent = self.recent.lock().expect("recent operations");
        let operations: Vec<_> = recent
            .iter()
            .filter(|record| {
                query
                    .operation_id
                    .as_ref()
                    .is_none_or(|id| &record.operation_id == id)
            })
            .collect();
        Ok(json!({"history_limit":HISTORY_LIMIT,"operations":operations}))
    }
}
