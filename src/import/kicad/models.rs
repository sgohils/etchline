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
            let path = root
                .path
                .canonicalize()
                .map_err(|error| format!("model root {}: {error}", root.alias))?;
            if !path.is_dir() {
                return Err(format!("model root {} is not a directory", root.alias).into());
            }
            if roots.insert(root.alias.clone(), path).is_some() {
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
        if remote(source) {
            return Some(format!(
                "remote model reference {source:?} is not supported"
            ));
        }
        let result = reference(source).and_then(|(alias, file)| {
            normalized(file).and_then(|file| self.contained(alias, &file))
        });
        match result
            .and_then(|path| checked_text(&path))
            .and_then(|text| crate::library::Model::from_text(&text).map(|(model, _)| model))
        {
            Ok(model) => Some(format!(
                "local model reference {source:?} contains a valid {} byte native mesh; model bytes are not embedded",
                model.bytes
            )),
            Err(error) => Some(format!("invalid model reference {source:?}: {error}")),
        }
    }

    fn contained(&self, alias: &str, relative: &std::path::Path) -> Result<PathBuf> {
        let root = self
            .0
            .get(alias)
            .ok_or_else(|| format!("no configured model root {alias}"))?;
        let candidate = root.join(relative).canonicalize()?;
        if !candidate.starts_with(root) {
            return Err("model file is outside its configured directory".into());
        }
        if !candidate.is_file() {
            return Err("model path does not name a regular file".into());
        }
        Ok(candidate)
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

fn remote(source: &str) -> bool {
    if source.starts_with("//") || source.starts_with("\\\\") {
        return true;
    }
    source.split_once(':').is_some_and(|(prefix, _)| {
        prefix.len() > 1
            && prefix.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
    })
}

fn reference(source: &str) -> Result<(&str, &str)> {
    let Some(rest) = source.strip_prefix("${") else {
        return Ok(("PROJECT", source));
    };
    let (alias, rest) = rest
        .split_once('}')
        .ok_or("unterminated KiCad model variable")?;
    id(alias)?;
    let file = rest
        .strip_prefix('/')
        .or_else(|| rest.strip_prefix('\\'))
        .ok_or("model variable must be followed by a directory separator")?;
    Ok((alias, file))
}

fn checked_text(path: &std::path::Path) -> Result<String> {
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        return Err(
            "unsupported model file type; importer accepts Etchline native mesh JSON".into(),
        );
    }
    crate::library::read_model_text(path)
}
