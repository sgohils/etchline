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
