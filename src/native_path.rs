use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) fn encode(path: &Path) -> Value {
    if let Some(path) = path.to_str() {
        return json!(path);
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        json!({"encoding":"unix-bytes","units":path.as_os_str().as_bytes()})
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        json!({"encoding":"windows-wide","units":path.as_os_str().encode_wide().collect::<Vec<_>>()})
    }
    #[cfg(not(any(unix, windows)))]
    json!(path.to_string_lossy())
}

pub(crate) fn decode(value: &Value) -> Option<PathBuf> {
    if let Some(path) = value.as_str() {
        return Some(PathBuf::from(path));
    }
    #[cfg(unix)]
    if value["encoding"] == "unix-bytes" {
        use std::os::unix::ffi::OsStringExt;
        let units = serde_json::from_value(value["units"].clone()).ok()?;
        return Some(std::ffi::OsString::from_vec(units).into());
    }
    #[cfg(windows)]
    if value["encoding"] == "windows-wide" {
        use std::os::windows::ffi::OsStringExt;
        let units: Vec<_> = serde_json::from_value(value["units"].clone()).ok()?;
        return Some(std::ffi::OsString::from_wide(&units).into());
    }
    None
}

pub(crate) fn rewrite(value: &mut Value, replace: impl Fn(&Path) -> Option<Value>) {
    fn walk(value: &mut Value, replace: &impl Fn(&Path) -> Option<Value>) {
        if let Some(path) = decode(value) {
            if let Some(updated) = replace(&path) {
                *value = updated;
            }
            return;
        }
        match value {
            Value::Array(values) => values.iter_mut().for_each(|item| walk(item, replace)),
            Value::Object(values) => values.values_mut().for_each(|item| walk(item, replace)),
            _ => {}
        }
    }
    walk(value, &replace);
}
