use crate::error::{CallError, tool_codes};
use crate::model::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(rename = "view")]
    _view: String,
    before: Map<String, Value>,
    after: Map<String, Value>,
}

#[derive(Serialize)]
struct Entry<'a> {
    path: String,
    value: &'a Value,
}

#[derive(Serialize)]
struct Change<'a> {
    path: String,
    before: &'a Value,
    after: &'a Value,
}

#[derive(Default, Serialize)]
struct Difference<'a> {
    added: Vec<Entry<'a>>,
    retired: Vec<Entry<'a>>,
    changed: Vec<Change<'a>>,
}

impl<'a> Difference<'a> {
    fn compare(
        &mut self,
        path: &str,
        before: &'a Map<String, Value>,
        after: &'a Map<String, Value>,
    ) {
        for (name, old) in before {
            let path = super::diagnostics::child(path, name);
            match after.get(name) {
                None => self.retired.push(Entry { path, value: old }),
                Some(new) => match (old.as_object(), new.as_object()) {
                    (Some(old), Some(new)) => self.compare(&path, old, new),
                    _ if old != new => self.changed.push(Change {
                        path,
                        before: old,
                        after: new,
                    }),
                    _ => {}
                },
            }
        }
        for (name, value) in after {
            if !before.contains_key(name) {
                self.added.push(Entry {
                    path: super::diagnostics::child(path, name),
                    value,
                });
            }
        }
    }
}

pub(crate) fn inspect(arguments: Value) -> Result<Value> {
    let request: Request = serde_json::from_value(arguments)
        .map_err(|cause| CallError::new(tool_codes::INVALID_ARGUMENTS, cause).at("arguments"))?;
    let mut difference = Difference::default();
    difference.compare("", &request.before, &request.after);
    difference.added.sort_by(|a, b| a.path.cmp(&b.path));
    difference.retired.sort_by(|a, b| a.path.cmp(&b.path));
    difference.changed.sort_by(|a, b| a.path.cmp(&b.path));
    let mut report = serde_json::to_value(difference)?;
    report["schema_version"] = 1.into();
    Ok(report)
}

#[derive(Deserialize)]
struct RecordedToolCatalog {
    #[serde(alias = "operations")]
    tools: Vec<RecordedTool>,
}

#[derive(Deserialize)]
struct RecordedTool {
    name: String,
    #[serde(rename = "inputSchema")]
    input_schema: Value,
    #[serde(default, rename = "responseSchemas")]
    response_schemas: std::collections::BTreeMap<String, Value>,
}

pub(crate) fn schema_change_summary(arguments: Value) -> Result<Value> {
    let request: Request = serde_json::from_value(arguments)
        .map_err(|cause| CallError::new(tool_codes::INVALID_ARGUMENTS, cause).at("arguments"))?;
    let before: RecordedToolCatalog = serde_json::from_value(Value::Object(request.before))?;
    let after: RecordedToolCatalog = serde_json::from_value(Value::Object(request.after))?;
    let previous: std::collections::BTreeMap<_, _> = before
        .tools
        .iter()
        .map(|tool| (tool.name.as_str(), tool))
        .collect();
    let mut additive = Vec::new();
    let mut incompatible = Vec::new();
    for tool in after.tools {
        let Some(old) = previous.get(tool.name.as_str()) else {
            continue;
        };
        let required = |schema: &Value| {
            schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<std::collections::BTreeSet<_>>()
        };
        for field in required(&tool.input_schema).difference(&required(&old.input_schema)) {
            incompatible.push(
                serde_json::json!({"tool":tool.name,"kind":"required_input_added","field":field}),
            );
        }
        for (response, after) in &tool.response_schemas {
            if let Some(before) = old.response_schemas.get(response)
                && let Some(properties) = after["properties"].as_object()
            {
                for field in properties
                    .keys()
                    .filter(|field| before["properties"].get(*field).is_none())
                {
                    additive.push(
                        serde_json::json!({"tool":tool.name,"kind":"response_field_added",
                        "response":response,"field":field}),
                    );
                }
            }
        }
    }
    for changes in [&mut additive, &mut incompatible] {
        changes.sort_by_key(|change| change.to_string());
    }
    Ok(serde_json::json!({"schema_version":1,"additive":additive,"incompatible":incompatible}))
}
