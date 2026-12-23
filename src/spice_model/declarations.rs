//! Read .SUBCKT terminal declarations from a local model file.

use crate::model::Result;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_MODEL_BYTES: u64 = 32 * 1024 * 1024;

pub(super) fn model_path(project: &Path, relative_path: &str) -> Result<Option<PathBuf>> {
    let directory = crate::workspace::project_directory(project)?;
    let path = match directory.join(relative_path).canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !path.starts_with(&directory) {
        return Err("SPICE model path resolves outside the project directory".into());
    }
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(path))
}

pub(super) fn read_model(project: &Path, relative_path: &str) -> Result<Option<String>> {
    let Some(path) = model_path(project, relative_path)? else {
        return Ok(None);
    };
    let data = read_model_bytes(&path)?;
    Ok(Some(String::from_utf8_lossy(&data).into_owned()))
}

pub(super) fn read_model_bytes(path: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_MODEL_BYTES {
        return Err("SPICE model exceeds the model file size limit".into());
    }
    Ok(data)
}

fn declaration_text(line: &str) -> &str {
    line.split([';', '$'])
        .next()
        .unwrap_or_default()
        .split("//")
        .next()
        .unwrap_or_default()
        .trim()
}

// Ngspice user manual, chapters 2.3 and 2.8: continued lines and .SUBCKT declarations.
pub(super) fn subcircuit_terminals(text: &str, target: &str) -> Result<Option<Vec<String>>> {
    let mut lines = text.lines().peekable();
    let mut declaration = None;
    while let Some(line) = lines.next() {
        let line = declaration_text(line);
        let mut fields = line.split_whitespace();
        if !fields
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case(".subckt"))
            || !fields
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(target))
        {
            continue;
        }
        if declaration.is_some() {
            return Err(format!("multiple SPICE subcircuit declarations named {target:?}").into());
        }
        let mut trailing = fields.collect::<Vec<_>>().join(" ");
        while let Some(line) = lines.peek() {
            let continued = declaration_text(line);
            if continued.is_empty() || continued.starts_with('*') {
                lines.next();
                continue;
            }
            let Some(continued) = continued.strip_prefix('+') else {
                break;
            };
            lines.next();
            trailing.push(' ');
            trailing.push_str(continued);
        }
        let mut tokens = trailing.split_whitespace().peekable();
        let mut terminals = Vec::new();
        while let Some(token) = tokens.next() {
            if token.eq_ignore_ascii_case("params:")
                || token.contains('=')
                || tokens.peek().is_some_and(|next| next.starts_with('='))
            {
                break;
            }
            terminals.push(token.to_owned());
        }
        declaration = Some(terminals);
    }
    Ok(declaration)
}

// Ngspice user manual, .LIB section: local section declarations are enclosed by .LIB and .ENDL.
pub(super) fn library_corners(text: &str) -> std::collections::BTreeSet<String> {
    let mut section: Option<&str> = None;
    let mut corners = std::collections::BTreeSet::new();
    for line in text.lines() {
        let mut fields = declaration_text(line).split_whitespace();
        let Some(directive) = fields.next() else {
            continue;
        };
        let name = fields.next();
        if directive.eq_ignore_ascii_case(".lib") && fields.next().is_none() {
            section = name;
        } else if directive.eq_ignore_ascii_case(".endl")
            && let Some(opened) = section.take()
            && name.is_none_or(|closed| opened.eq_ignore_ascii_case(closed))
        {
            corners.insert(opened.to_ascii_lowercase());
        }
    }
    corners
}
