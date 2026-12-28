use super::{Expr, atom};
use crate::model::{Result, id};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Nets {
    ids: BTreeMap<u32, String>,
    aliases: BTreeMap<String, String>,
    conflicts: BTreeMap<String, Vec<String>>,
}

impl Nets {
    pub(crate) fn read(
        nodes: &[Expr],
        requested_aliases: &BTreeMap<String, String>,
    ) -> Result<Self> {
        let mut ids = BTreeMap::new();
        let mut names = BTreeSet::new();
        for node in nodes {
            if node.tag() == Some("net") {
                let entry = node.list()?;
                let number = atom(entry, 1)?.parse::<u32>()?;
                let name = atom(entry, 2)?;
                if number != 0 && name.is_empty() || number == 0 && !name.is_empty() {
                    return Err("invalid KiCad net declaration".into());
                }
                if ids.insert(number, name.into()).is_some() {
                    return Err(format!("duplicate KiCad net number {number}").into());
                }
                if !name.is_empty() {
                    names.insert(name.to_owned());
                }
            }
            let objects: Vec<_> = if node.tag() == Some("footprint") {
                node.list()?
                    .iter()
                    .filter(|child| child.tag() == Some("pad"))
                    .collect()
            } else {
                vec![node]
            };
            for object in objects {
                if let Some(entry) = object.field("net") {
                    if let Some(name) = entry.get(2) {
                        names.insert(name.atom()?.to_owned());
                    } else if let Some(name) = entry.get(1).map(Expr::atom).transpose()?
                        && name.parse::<u32>().is_err()
                        && !name.is_empty()
                    {
                        names.insert(name.to_owned());
                    }
                }
            }
        }
        names.remove("");
        let original = native_names(names, BTreeSet::new());
        let mut aliases = original.clone();
        for (source, native) in requested_aliases {
            if !aliases.contains_key(source) {
                return Err(format!("net alias names unknown source net {source:?}").into());
            }
            id(native).map_err(|error| format!("net alias for {source:?}: {error}"))?;
            aliases.insert(source.clone(), native.clone());
        }
        let mut native_sources = BTreeMap::<String, Vec<String>>::new();
        for (source, native) in &aliases {
            native_sources
                .entry(native.clone())
                .or_default()
                .push(source.clone());
        }
        native_sources.retain(|_, sources| sources.len() > 1);
        if !native_sources.is_empty() {
            aliases = original;
        }
        Ok(Self {
            ids,
            aliases,
            conflicts: native_sources,
        })
    }

    pub(super) fn conflicts(&self) -> &BTreeMap<String, Vec<String>> {
        &self.conflicts
    }

    pub(super) fn get(&self, node: &Expr) -> Result<Option<&str>> {
        let Some(entry) = node.field("net") else {
            return Ok(None);
        };
        let value = atom(entry, 1)?;
        let name = if let Ok(index) = value.parse::<u32>() {
            if index == 0 {
                if entry
                    .get(2)
                    .is_some_and(|name| name.atom().ok() != Some(""))
                {
                    return Err("unassigned KiCad pad has a net name".into());
                }
                return Ok(None);
            }
            let declared = self
                .ids
                .get(&index)
                .ok_or_else(|| format!("undeclared KiCad net {index}"))?;
            if entry
                .get(2)
                .is_some_and(|name| name.atom().ok() != Some(declared))
            {
                return Err(format!("KiCad net {index} conflicts with its declaration").into());
            }
            declared
        } else {
            value
        };
        if name.is_empty() {
            return Ok(None);
        }
        self.aliases
            .get(name)
            .map(|value| Some(value.as_str()))
            .ok_or_else(|| format!("undeclared KiCad net {name}").into())
    }

    pub(super) fn mapping(&self) -> impl Iterator<Item = (&str, &str)> {
        self.aliases
            .iter()
            .map(|(name, alias)| (name.as_str(), alias.as_str()))
    }
}

pub(super) fn native_names(
    names: BTreeSet<String>,
    mut used: BTreeSet<String>,
) -> BTreeMap<String, String> {
    let mut aliases = BTreeMap::new();
    used.extend(names.iter().filter(|name| id(name).is_ok()).cloned());
    let mut next = 1;
    for name in names {
        let alias = if id(&name).is_ok() {
            name.clone()
        } else {
            loop {
                let candidate = format!("KiCadNet{next}");
                next += 1;
                if used.insert(candidate.clone()) {
                    break candidate;
                }
            }
        };
        aliases.insert(name, alias);
    }
    aliases
}

#[cfg(test)]
#[test]
fn generated_net_aliases_skip_native_and_reserved_identifiers() {
    let aliases = native_names(
        BTreeSet::from(["/long/net".into(), "KiCadNet1".into()]),
        BTreeSet::from(["KiCadNet2".into()]),
    );
    assert_eq!(aliases["KiCadNet1"], "KiCadNet1");
    assert_eq!(aliases["/long/net"], "KiCadNet3");
    let reverse = aliases
        .iter()
        .map(|(source, native)| (native, source))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(reverse.len(), aliases.len());
}
