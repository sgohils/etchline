use serde_json::Value;
use std::fmt;

#[derive(Debug)]
pub(crate) struct InputError {
    source: serde_json::Error,
    edit_index: usize,
    pub(crate) paths: Vec<String>,
}

impl InputError {
    pub(crate) fn details(&self) -> Option<Value> {
        details(&self.source)
    }

    pub(crate) fn for_measurement_conflict(value: &Value, index: usize) -> Option<Self> {
        let pair = match value["op"].as_str() {
            Some("set_placement_pad_distance")
                if value.get("maximum_mm").is_some() && value.get("maximum").is_some() =>
            {
                ("maximum", "maximum_mm")
            }
            Some("move_component")
                if value["at"].get("value").is_some() && value["at"].get("offset").is_some() =>
            {
                ("at/offset", "at/value")
            }
            _ => return None,
        };
        Some(Self {
            source: <serde_json::Error as serde::de::Error>::custom(format!(
                "conflicting measurement declarations in {} and {}",
                pair.0, pair.1
            )),
            edit_index: index,
            paths: vec![
                format!("/edits/{index}/{}", pair.0),
                format!("/edits/{index}/{}", pair.1),
            ],
        })
    }

    pub(crate) fn for_edit(value: &Value, index: usize, source: serde_json::Error) -> Self {
        Self {
            source,
            edit_index: index,
            paths: edit_paths(value, index),
        }
    }
}

fn edit_paths(value: &Value, index: usize) -> Vec<String> {
    let mut paths = Vec::new();
    let prefix = format!("/edits/{index}");
    match value["op"].as_str() {
        Some(op) => {
            if let Some(schema) = super::edit_schema(op) {
                mismatches(value, schema, &prefix, 0, &mut paths);
            }
        }
        None => paths.push(child(&prefix, "op")),
    }
    paths
}

pub(crate) fn bounded_batch_findings(
    first: &InputError,
    remaining: impl Iterator<Item = (usize, Value)>,
) -> Value {
    const MAX_DETAILS: usize = 8;
    let rows = std::iter::once((first.edit_index, first.paths.clone())).chain(
        remaining
            .map(|(index, value)| (index, edit_paths(&value, index)))
            .filter(|(_, paths)| !paths.is_empty()),
    );
    let mut count = 0;
    let mut details = Vec::new();
    for (index, paths) in rows {
        count += 1;
        if details.len() < MAX_DETAILS {
            details.push(serde_json::json!({"edit_index":index,"path":paths.first()}));
        }
    }
    serde_json::json!({"finding_count":count,"findings":details,"omitted_findings":count-details.len()})
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "edits[{}]", self.edit_index)?;
        if let Some(path) = self.paths.first() {
            write!(f, " at {path}")?;
        }
        write!(f, ": {}", self.source)
    }
}

impl std::error::Error for InputError {}

pub(super) fn child(path: &str, name: &str) -> String {
    format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"))
}

const MAX_POINTERS: usize = 8;

fn mismatches(value: &Value, schema: &Value, path: &str, depth: usize, paths: &mut Vec<String>) {
    if depth >= 32 || paths.len() == MAX_POINTERS {
        return;
    }
    if schema
        .get("const")
        .is_some_and(|required| required != value)
    {
        paths.push(path.to_owned());
        return;
    }
    for keyword in ["oneOf", "anyOf"] {
        if let Some(branches) = schema[keyword].as_array() {
            let mut closest: Vec<String> = Vec::new();
            for branch in branches {
                let mut problems = Vec::new();
                mismatches(value, branch, path, depth + 1, &mut problems);
                if problems.is_empty() {
                    closest.clear();
                    break;
                }
                if closest
                    .first()
                    .is_none_or(|prior| problems[0].len() > prior.len())
                {
                    closest = problems;
                }
            }
            if !closest.is_empty() {
                paths.extend(closest.into_iter().take(MAX_POINTERS - paths.len()));
                return;
            }
        }
    }
    if let Some(kind) = schema["type"].as_str() {
        let correct = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => true,
        };
        if !correct {
            paths.push(path.to_owned());
            return;
        }
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        paths.push(path.to_owned());
        return;
    }
    if let Some(values) = value.as_object() {
        paths.extend(
            schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|field| !values.contains_key(*field))
                .take(MAX_POINTERS - paths.len())
                .map(|field| child(path, field)),
        );
        for (key, value) in values {
            if paths.len() == MAX_POINTERS {
                break;
            }
            let next = schema["properties"]
                .get(key)
                .unwrap_or(&schema["additionalProperties"]);
            let at = child(path, key);
            if next == &Value::Bool(false) {
                paths.push(at);
            } else {
                mismatches(value, next, &at, depth + 1, paths);
            }
        }
    } else if let Some(array) = value.as_array()
        && let Some(schema) = schema.get("items")
    {
        for (i, value) in array.iter().enumerate() {
            if paths.len() == MAX_POINTERS {
                break;
            }
            mismatches(
                value,
                schema,
                &child(path, &i.to_string()),
                depth + 1,
                paths,
            );
        }
    }
    paths.dedup();
}

pub(crate) fn details(source: &serde_json::Error) -> Option<Value> {
    let message = source.to_string();
    if let Some(invalid) = message.strip_prefix("unknown variant `") {
        let (_, expected) = invalid.split_once("`")?;
        let values = expected
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|value| value.len() <= 128);
        let total = values.clone().count();
        if total > 0 {
            return Some(
                serde_json::json!({"supported_values":values.take(32).collect::<Vec<_>>(),
                "supported_count":total}),
            );
        }
    }
    let unknown = message.strip_prefix("unknown field `")?;
    let (field, expected) = unknown.split_once("`")?;
    if field.len() > 64 {
        return None;
    }
    let mut suggestions = expected
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| name.len() <= 64)
        .filter_map(|name| {
            let distance = edit_distance(field.as_bytes(), name.as_bytes());
            (distance <= 3).then_some((distance, name))
        })
        .collect::<Vec<_>>();
    suggestions.sort_unstable();
    suggestions.dedup();
    if suggestions.is_empty() {
        return None;
    }
    Some(
        serde_json::json!({"suggested_fields":suggestions.into_iter().take(3)
        .map(|(_,name)|name).collect::<Vec<_>>()}),
    )
}

fn edit_distance(first: &[u8], second: &[u8]) -> usize {
    let mut row: Vec<_> = (0..=second.len()).collect();
    for (i, a) in first.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in second.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(a != b));
            diagonal = above;
        }
    }
    row[second.len()]
}
