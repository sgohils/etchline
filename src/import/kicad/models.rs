use crate::model::{Result, id};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    model_roots: Vec<Root>,
    identity_source: Option<String>,
    net_aliases: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    alias: String,
    path: PathBuf,
}

#[derive(Default)]
pub(super) struct ModelRoots {
    directories: BTreeMap<String, PathBuf>,
    identity_source: Option<String>,
    net_aliases: BTreeMap<String, String>,
    cache: RefCell<ModelCache>,
}

#[derive(Default)]
struct ModelCache {
    paths: BTreeMap<PathBuf, crate::library::Model>,
    assets: BTreeMap<String, String>,
    bytes: usize,
}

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
        Ok(Self {
            directories: roots,
            identity_source: options
                .identity_source
                .map(|source| -> Result<String> {
                    if source.len() > 240
                        || source.split('/').any(|piece| {
                            piece.is_empty()
                                || matches!(piece, "." | "..")
                                || piece
                                    .chars()
                                    .any(|c| c.is_control() || matches!(c, ':' | '\\'))
                        })
                    {
                        return Err(
                            "KiCad identity source must be a portable relative filename".into()
                        );
                    }
                    Ok(source)
                })
                .transpose()?,
            net_aliases: options.net_aliases,
            cache: RefCell::default(),
        })
    }
}

impl ModelRoots {
    pub(super) fn identity_source(&self) -> Option<&str> {
        self.identity_source.as_deref()
    }

    pub(super) fn net_aliases(&self) -> &BTreeMap<String, String> {
        &self.net_aliases
    }

    pub(super) fn enabled(&self) -> bool {
        !self.directories.is_empty()
    }

    pub(super) fn probe(&self, source: &str) -> Option<Result<crate::library::Model>> {
        if !self.enabled() {
            return None;
        }
        if remote(source) {
            return Some(Err("remote model reference is not supported".into()));
        }
        let result = reference(source)
            .and_then(|(alias, file)| {
                normalized(file).and_then(|file| self.contained(alias, &file))
            })
            .and_then(|path| self.load(path));
        Some(result)
    }

    pub(super) fn text(&self, digest: &str) -> String {
        self.cache.borrow().assets[digest].clone()
    }

    fn load(&self, path: PathBuf) -> Result<crate::library::Model> {
        const MAX_ASSETS: usize = 128;
        const MAX_BYTES: usize = 16 * 1024 * 1024;
        let mut cache = self.cache.borrow_mut();
        if let Some(model) = cache.paths.get(&path) {
            return Ok(model.clone());
        }
        if cache.paths.len() >= MAX_ASSETS {
            return Err("KiCad model import exceeds 128 distinct source files".into());
        }
        let text = checked_text(&path)?;
        let (model, _) = crate::library::Model::from_text(&text)?;
        if !cache.assets.contains_key(&model.sha256) {
            let total = cache.bytes + text.len();
            if total > MAX_BYTES {
                return Err("KiCad model import exceeds the 16 MiB aggregate asset budget".into());
            }
            cache.assets.insert(model.sha256.clone(), text);
            cache.bytes = total;
        }
        cache.paths.insert(path, model.clone());
        Ok(model)
    }

    fn contained(&self, alias: &str, relative: &std::path::Path) -> Result<PathBuf> {
        let root = self
            .directories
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

pub(super) fn attachment_transform(node: &super::Expr) -> Result<crate::library::ModelTransform> {
    let mut offset = None;
    let mut rotation = None;
    let mut factors = None;
    for child in node.list()? {
        let scale = match child.tag() {
            Some("offset") => 1000.0,
            Some("at") => 25_400.0,
            Some("scale") => {
                if factors.is_some() {
                    return Err("model has duplicate scale entries".into());
                }
                let values = triple(child)?;
                if values
                    .into_iter()
                    .any(|value| !(0.000001..=1000.0).contains(&value))
                {
                    return Err("model scale must be positive from one part per million through 1000; reflected models are unsupported".into());
                }
                factors = Some(values.map(|value| (value * 1_000_000.0).round() as u32));
                continue;
            }
            Some("rotate") => {
                if rotation.is_some() {
                    return Err("model has duplicate rotation entries".into());
                }
                let values = triple(child)?;
                if values
                    .into_iter()
                    .any(|value| !(-360.0..=360.0).contains(&value))
                {
                    return Err("model rotation must be between -360 and 360 degrees".into());
                }
                rotation = Some(values.map(|value| (value * 1000.0).round() as i32));
                continue;
            }

            _ => continue,
        };
        if offset.is_some() {
            return Err("model has duplicate offset or at entries".into());
        }
        let [x, y, z] = triple(child)?;
        let native = [x, -y, z].map(|coordinate| (coordinate * scale).round());
        if native
            .into_iter()
            .any(|value| value.abs() > f64::from(crate::model::LIMIT) || !value.is_finite())
        {
            return Err("model offset is outside the native micrometer range".into());
        }
        offset = Some(native.map(|value| value as i32));
    }
    Ok(crate::library::ModelTransform {
        offset_um: offset.unwrap_or_default(),
        rotation_mdeg: rotation.unwrap_or_default(),
        scale_ppm: factors.unwrap_or([1_000_000; 3]),
    })
}

fn triple(node: &super::Expr) -> Result<[f64; 3]> {
    let values = super::field(node, "xyz")?;
    if values.len() != 4 || node.list()?.len() != 2 {
        return Err("model transform requires exactly three xyz coordinates".into());
    }
    Ok([
        super::number(values, 1)?,
        super::number(values, 2)?,
        super::number(values, 3)?,
    ])
}
