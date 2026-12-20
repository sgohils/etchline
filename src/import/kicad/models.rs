use crate::model::{Result, id};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    model_roots: Vec<Root>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    alias: String,
    path: PathBuf,
}

#[derive(Default)]
pub(super) struct ModelRoots(BTreeMap<String, PathBuf>);

impl ModelRoots {
    pub(super) fn new(options: Option<Value>) -> Result<Self> {
        let options: Options = options
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        if options.model_roots.len() > 16 {
            return Err("KiCad import supports at most 16 named model roots".into());
        }
        let mut roots = BTreeMap::new();
        for root in options.model_roots {
            id(&root.alias)?;
            if root.path.as_os_str().is_empty() {
                return Err(format!("model root {} needs a directory path", root.alias).into());
            }
            if roots.insert(root.alias.clone(), root.path).is_some() {
                return Err(format!("duplicate model root alias {:?}", root.alias).into());
            }
        }
        Ok(Self(roots))
    }
}

impl ModelRoots {
    pub(super) fn diagnostic(&self, source: &str) -> Option<String> {
        if self.0.is_empty() {
            return None;
        }
        let tail = source
            .strip_prefix("${")
            .and_then(|value| value.split_once('}'))
            .and_then(|(_, rest)| rest.strip_prefix('/').or_else(|| rest.strip_prefix('\\')))
            .unwrap_or(source);
        normalized(tail)
            .err()
            .map(|error| format!("invalid model reference {source:?}: {error}"))
    }
}

fn normalized(source: &str) -> Result<PathBuf> {
    if source.is_empty() || source.len() > 4096 || source.chars().any(char::is_control) {
        return Err("invalid model path length or characters".into());
    }
    if source.contains('/') && source.contains('\\') {
        return Err("mixed model path separators".into());
    }
    let mut path = PathBuf::new();
    for component in source.split(['/', '\\']) {
        match component {
            "" | ".." => return Err("empty or parent model path component".into()),
            "." => {}
            value if value.contains([':', '$', '{', '}']) => {
                return Err("malformed model path component".into());
            }
            name => path.push(name),
        }
    }
    if path.as_os_str().is_empty() {
        return Err("model path must name a file".into());
    }
    Ok(path)
}
