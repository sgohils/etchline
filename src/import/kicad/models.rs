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

pub(super) fn validate_options(options: Option<Value>) -> Result<()> {
    roots(options).map(drop)
}

fn roots(options: Option<Value>) -> Result<BTreeMap<String, PathBuf>> {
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
    Ok(roots)
}
