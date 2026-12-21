use serde_json::Value;
use std::fmt;

#[derive(Debug)]
pub(crate) struct InputError {
    source: serde_json::Error,
    pub(crate) path: Option<String>,
}

impl InputError {
    pub(crate) fn for_edit(value: &Value, index: usize, source: serde_json::Error) -> Self {
        let path = value["op"]
            .as_str()
            .and_then(super::edit_schema)
            .and_then(|schema| mismatch(value, schema, &format!("/edits/{index}"), 0));
        Self { source, path }
    }
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}

impl std::error::Error for InputError {}

fn child(path: &str, name: &str) -> String {
    format!("{path}/{}", name.replace('~', "~0").replace('/', "~1"))
}

fn mismatch(value: &Value, schema: &Value, path: &str, depth: usize) -> Option<String> {
    if depth >= 32 {
        return None;
    }
    if schema
        .get("const")
        .is_some_and(|required| required != value)
    {
        return Some(path.to_owned());
    }
    for keyword in ["oneOf", "anyOf"] {
        if let Some(branches) = schema[keyword].as_array() {
            let mut closest = None;
            let mut matched = false;
            for branch in branches {
                let Some(problem) = mismatch(value, branch, path, depth + 1) else {
                    matched = true;
                    break;
                };
                if closest
                    .as_ref()
                    .is_none_or(|prior: &String| problem.len() > prior.len())
                {
                    closest = Some(problem);
                }
            }
            if !matched {
                return closest;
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
            return Some(path.to_owned());
        }
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        return Some(path.to_owned());
    }
    if let Some(values) = value.as_object() {
        if let Some(required) = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find(|field| !values.contains_key(*field))
        {
            return Some(child(path, required));
        }
        for (key, value) in values {
            let next = schema["properties"]
                .get(key)
                .unwrap_or(&schema["additionalProperties"]);
            if next == &Value::Bool(false) {
                return Some(child(path, key));
            }
            if let Some(problem) = mismatch(value, next, &child(path, key), depth + 1) {
                return Some(problem);
            }
        }
    } else if let Some(array) = value.as_array()
        && let Some(schema) = schema.get("items")
    {
        for (i, value) in array.iter().enumerate() {
            if let Some(problem) = mismatch(value, schema, &child(path, &i.to_string()), depth + 1)
            {
                return Some(problem);
            }
        }
    }
    None
}
