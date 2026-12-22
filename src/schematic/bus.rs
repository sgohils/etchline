//! Explicit schematic bus declarations and ordered member expansion.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

const MAX_RANGE_WIDTH: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BusRange {
    prefix: String,
    first: u16,
    last: u16,
}

impl BusRange {
    fn indices(&self) -> Vec<u16> {
        let mut indices: Vec<_> = (self.first.min(self.last)..=self.first.max(self.last)).collect();
        if self.first > self.last {
            indices.reverse();
        }
        indices
    }

    fn validate(&self) -> Result<()> {
        id(&self.prefix)?;
        let largest = self.first.max(self.last);
        id(&format!("{}{largest}", self.prefix))?;
        if usize::from(self.first.abs_diff(self.last)) + 1 > MAX_RANGE_WIDTH {
            return Err("schematic bus range exceeds 4096 members".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineBusRange {
    id: String,
    prefix: String,
    first: u16,
    last: u16,
}

impl DefineBusRange {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let range = BusRange {
            prefix: self.prefix,
            first: self.first,
            last: self.last,
        };
        range.validate()?;
        if let Some(members) = board.schematic.sparse_bus_members.get(&self.id) {
            members.validate(&range)?;
        }
        board.schematic.bus_ranges.insert(self.id, range);
        Ok(())
    }
}

fn deserialize_sparse_indices<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<u16, String>, D::Error>
where
    D: Deserializer<'de>,
{
    BTreeMap::<String, String>::deserialize(deserializer)?
        .into_iter()
        .map(|(key, member)| {
            let index = key.parse::<u16>().map_err(serde::de::Error::custom)?;
            if key != index.to_string() {
                return Err(serde::de::Error::custom(format!(
                    "non-canonical sparse bus index {key:?}"
                )));
            }
            Ok((index, member))
        })
        .collect()
}

/// Explicit populated members of a range. Indices not present are holes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SparseBusMembers {
    #[serde(deserialize_with = "deserialize_sparse_indices")]
    members: BTreeMap<u16, String>,
}

impl SparseBusMembers {
    fn validate(&self, range: &BusRange) -> Result<()> {
        let bounds = range.first.min(range.last)..=range.first.max(range.last);
        for (&index, net) in &self.members {
            if !bounds.contains(&index) {
                return Err(format!("sparse bus index {index} is outside its range").into());
            }
            id(net)?;
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSparseBusMembers {
    id: String,
    #[serde(deserialize_with = "deserialize_sparse_indices")]
    members: BTreeMap<u16, String>,
}

impl SetSparseBusMembers {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let range = board
            .schematic
            .bus_ranges
            .get(&self.id)
            .ok_or_else(|| format!("unknown bus range {:?}", self.id))?;
        let members = SparseBusMembers {
            members: self.members,
        };
        members.validate(range)?;
        board.schematic.sparse_bus_members.insert(self.id, members);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BusConcatenation {
    sources: Vec<String>,
}

impl BusConcatenation {
    fn validate(&self, ranges: &BTreeMap<String, BusRange>) -> Result<()> {
        if self.sources.is_empty() {
            return Err("bus concatenation needs at least one source range".into());
        }
        let mut width = 0;
        for source in &self.sources {
            let range = ranges
                .get(source)
                .ok_or_else(|| format!("unknown bus source range {source:?}"))?;
            width += usize::from(range.first.abs_diff(range.last)) + 1;
            if width > MAX_RANGE_WIDTH {
                return Err("bus concatenation exceeds 4096 members".into());
            }
        }
        Ok(())
    }
}

/// Save an ordered list of source ranges under a project-local ID.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineBusConcatenation {
    id: String,
    sources: Vec<String>,
}

impl DefineBusConcatenation {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        let concatenation = BusConcatenation {
            sources: self.sources,
        };
        concatenation.validate(&board.schematic.bus_ranges)?;
        board
            .schematic
            .bus_concatenations
            .insert(self.id, concatenation);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BusSliceConnection {
    source: String,
    first: u16,
    last: u16,
    destinations: Vec<String>,
}

impl BusSliceConnection {
    fn validate(&self, ranges: &BTreeMap<String, BusRange>) -> Result<()> {
        let range = ranges
            .get(&self.source)
            .ok_or_else(|| format!("unknown bus source range {:?}", self.source))?;
        let bounds = range.first.min(range.last)..=range.first.max(range.last);
        if !bounds.contains(&self.first) || !bounds.contains(&self.last) {
            return Err(format!("slice endpoints must lie inside {:?}", self.source).into());
        }
        if self.destinations.is_empty() || self.destinations.len() > MAX_RANGE_WIDTH {
            return Err("bus slice needs between 1 and 4096 destinations".into());
        }
        for destination in &self.destinations {
            id(destination)?;
        }
        Ok(())
    }
}

/// Save a proposed range-to-destinations connection for width review.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineBusSliceConnection {
    id: String,
    slice: BusSliceConnection,
}

impl DefineBusSliceConnection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.slice.validate(&board.schematic.bus_ranges)?;
        board
            .schematic
            .bus_slice_connections
            .insert(self.id, self.slice);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BusBitAlias {
    range: String,
    index: u16,
}

impl BusBitAlias {
    fn validate(&self, ranges: &BTreeMap<String, BusRange>) -> Result<()> {
        let range = ranges
            .get(&self.range)
            .ok_or_else(|| format!("unknown bus source range {:?}", self.range))?;
        if !(range.first.min(range.last)..=range.first.max(range.last)).contains(&self.index) {
            return Err(
                format!("alias index {} is outside bus {:?}", self.index, self.range).into(),
            );
        }
        Ok(())
    }
}

/// Give a project-local name to a bit of an existing bus range.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineBusBitAlias {
    id: String,
    target: BusBitAlias,
}

impl DefineBusBitAlias {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.target.validate(&board.schematic.bus_ranges)?;
        board.schematic.bus_bit_aliases.insert(self.id, self.target);
        Ok(())
    }
}

impl super::Schematic {
    pub(crate) fn bus_range_report(
        &self,
        revision: u64,
        bus_id: &str,
    ) -> Result<serde_json::Value> {
        let range = self
            .bus_ranges
            .get(bus_id)
            .ok_or_else(|| format!("unknown bus range {bus_id:?}"))?;
        range.validate()?;
        let descending = range.first > range.last;
        let indices = range.indices();
        let members: Vec<_> = indices
            .iter()
            .map(|index| format!("{}{index}", range.prefix))
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"bus_id":bus_id,"range":range,
            "direction":if descending { "descending" } else { "ascending" },
            "indices":indices,"members":members,
        }))
    }

    pub(crate) fn has_bus_ranges(&self) -> bool {
        !self.bus_ranges.is_empty()
    }

    pub(crate) fn sparse_bus_report(
        &self,
        revision: u64,
        bus_id: &str,
    ) -> Result<serde_json::Value> {
        let range = self
            .bus_ranges
            .get(bus_id)
            .ok_or_else(|| format!("unknown bus range {bus_id:?}"))?;
        let sparse = self
            .sparse_bus_members
            .get(bus_id)
            .ok_or_else(|| format!("bus {bus_id:?} has no sparse member declaration"))?;
        range.validate()?;
        sparse.validate(range)?;
        let indices = range.indices();
        let members: Vec<_> = indices
            .iter()
            .map(|index| sparse.members.get(index))
            .collect();
        let holes: Vec<_> = indices
            .iter()
            .zip(&members)
            .filter_map(|(index, member)| member.is_none().then_some(index))
            .collect();
        Ok(
            serde_json::json!({"revision":revision,"bus_id":bus_id,"indices":indices,"members":members,"holes":holes}),
        )
    }

    pub(crate) fn has_sparse_bus_members(&self) -> bool {
        !self.sparse_bus_members.is_empty()
    }

    pub(crate) fn bus_concatenation_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        let concatenation = self
            .bus_concatenations
            .get(id)
            .ok_or_else(|| format!("unknown bus concatenation {id:?}"))?;
        concatenation.validate(&self.bus_ranges)?;
        let mut members = Vec::new();
        for source in &concatenation.sources {
            let range = &self.bus_ranges[source];
            let explicit = self.sparse_bus_members.get(source);
            members.extend(range.indices().into_iter().map(|index| match explicit {
                Some(sparse) => sparse.members.get(&index).cloned(),
                None => Some(format!("{}{index}", range.prefix)),
            }));
        }
        Ok(serde_json::json!({
            "revision": revision,
            "concatenation_id": id,
            "sources": concatenation.sources,
            "width": members.len(),
            "members": members,
        }))
    }

    pub(crate) fn has_bus_concatenations(&self) -> bool {
        !self.bus_concatenations.is_empty()
    }

    pub(crate) fn bus_slice_connection_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;

        let slice = self
            .bus_slice_connections
            .get(id)
            .ok_or_else(|| format!("unknown bus slice connection {id:?}"))?;
        slice.validate(&self.bus_ranges)?;
        let width = usize::from(slice.first.abs_diff(slice.last)) + 1;
        let destination_count = slice.destinations.len();
        let mut report = json!({
            "revision": revision,
            "connection_id": id,
            "slice": slice,
            "source_width": width,
            "destination_count": destination_count,
        });
        if width != destination_count {
            report["outcome"] = json!("rejected");
            report["finding"] = json!({
                "connection_id": id,
                "code": "bus_slice_width_mismatch",
                "explanation": format!("The slice has {width} bits but {destination_count} destinations were supplied."),
            });
            return Ok(report);
        }

        let range = &self.bus_ranges[&slice.source];
        let sparse = self.sparse_bus_members.get(&slice.source);
        let mut indices: Vec<_> =
            (slice.first.min(slice.last)..=slice.first.max(slice.last)).collect();
        if slice.first > slice.last {
            indices.reverse();
        }
        let connections: Vec<_> = indices
            .into_iter()
            .zip(&slice.destinations)
            .map(|(index, destination)| {
                let member = match sparse {
                    Some(explicit) => explicit.members.get(&index).cloned(),
                    None => Some(format!("{}{index}", range.prefix)),
                };
                json!({"index": index, "member": member, "destination": destination})
            })
            .collect();
        report["outcome"] = json!("matched");
        report["connections"] = json!(connections);
        Ok(report)
    }

    pub(crate) fn bus_slice_connection_review(&self, revision: u64) -> Result<serde_json::Value> {
        let results = self
            .bus_slice_connections
            .keys()
            .map(|id| self.bus_slice_connection_report(revision, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"connections":results}))
    }

    pub(crate) fn has_bus_slice_connections(&self) -> bool {
        !self.bus_slice_connections.is_empty()
    }

    pub(crate) fn bus_bit_alias_report(&self, revision: u64) -> Result<serde_json::Value> {
        use serde_json::json;

        let mut groups: BTreeMap<(&str, u16), Vec<&str>> = BTreeMap::new();
        for (alias, target) in &self.bus_bit_aliases {
            target.validate(&self.bus_ranges)?;
            groups
                .entry((&target.range, target.index))
                .or_default()
                .push(alias);
        }
        let bits: Vec<_> = groups.into_iter().map(|((range, index), aliases)| {
            let member = match self.sparse_bus_members.get(range) {
                Some(sparse) => sparse.members.get(&index).cloned(),
                None => Some(format!("{}{index}", self.bus_ranges[range].prefix)),
            };
            let outcome = if member.is_some() { "resolved" } else { "unpopulated" };
            json!({"range":range,"index":index,"member":member,"aliases":aliases,"outcome":outcome})
        }).collect();
        Ok(json!({"revision":revision,"bits":bits}))
    }

    pub(crate) fn has_bus_bit_aliases(&self) -> bool {
        !self.bus_bit_aliases.is_empty()
    }

    pub(super) fn validate_bus_ranges(&self) -> Result<()> {
        for (name, range) in &self.bus_ranges {
            id(name)?;
            range.validate()?;
        }
        for (name, members) in &self.sparse_bus_members {
            let range = self
                .bus_ranges
                .get(name)
                .ok_or_else(|| format!("sparse bus {name:?} has no range"))?;
            members.validate(range)?;
        }
        for (name, concatenation) in &self.bus_concatenations {
            id(name)?;
            concatenation.validate(&self.bus_ranges)?;
        }
        for (name, slice) in &self.bus_slice_connections {
            id(name)?;
            slice.validate(&self.bus_ranges)?;
        }
        for (name, target) in &self.bus_bit_aliases {
            id(name)?;
            target.validate(&self.bus_ranges)?;
        }
        Ok(())
    }
}
