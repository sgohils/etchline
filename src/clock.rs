//! Project-local clock distribution declarations.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockDistribution {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    sources: BTreeMap<String, ClockSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClockSource {
    oscillator: String,
    frequency_hz: u64,
    buffers: BTreeSet<String>,
}

impl ClockSource {
    fn validate(&self) -> Result<()> {
        id(&self.oscillator)?;
        if self.frequency_hz == 0 {
            return Err("clock frequency_hz must be positive".into());
        }
        if self.buffers.len() > 1000 {
            return Err("a clock source supports at most 1000 buffers".into());
        }
        for buffer in &self.buffers {
            id(buffer)?;
            if buffer == &self.oscillator {
                return Err("a clock source cannot feed itself as a buffer".into());
            }
        }
        Ok(())
    }
}

impl ClockDistribution {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_sources()
    }

    fn source(&self, name: &str) -> Result<&ClockSource> {
        self.sources
            .get(name)
            .ok_or_else(|| format!("unknown clock source {name:?}").into())
    }

    pub(crate) fn source_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let source = self.source(name)?;
        let edges: Vec<_> = source
            .buffers
            .iter()
            .map(|buffer| {
                serde_json::json!({
                    "from":source.oscillator,"to":buffer,"frequency_hz":source.frequency_hz,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"source_id":name,"inputs":source,"edges":edges,"outcome":"resolved",
        }))
    }

    pub(crate) fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (name, source) in &self.sources {
            id(name)?;
            source.validate()?;
        }
        Ok(())
    }
}

/// Save an oscillator's nominal frequency and direct buffer recipients.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetClockSource {
    id: String,
    source: ClockSource,
}

impl SetClockSource {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.source.validate()?;
        board
            .clock_distribution
            .sources
            .insert(self.id, self.source);
        Ok(())
    }
}
