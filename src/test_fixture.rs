//! Board-local production test fixture inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TestFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    datum_sets: BTreeMap<String, DatumSet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DatumSet {
    origin_hole: String,
    x_axis_hole: String,
    orientation_hole: String,
}

impl DatumSet {
    fn hole_ids(&self) -> [&str; 3] {
        [&self.origin_hole, &self.x_axis_hole, &self.orientation_hole]
    }

    fn validate(&self, board: &Board) -> Result<()> {
        let holes = self.hole_ids();
        if holes.into_iter().collect::<BTreeSet<_>>().len() != 3 {
            return Err("a fixture datum set requires three distinct tooling holes".into());
        }
        for name in holes {
            if board.holes.get(name).is_none_or(|hole| hole.slot.is_some()) {
                return Err(format!("datum {name:?} must name a round mechanical hole").into());
            }
        }
        Ok(())
    }
}

impl TestFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_datums()
    }

    pub(crate) fn has_datums(&self) -> bool {
        !self.datum_sets.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, datums) in &self.datum_sets {
            id(name)?;
            datums.validate(board)?;
        }
        Ok(())
    }
}

/// Assign round mechanical holes as the origin, X axis and orientation references.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFixtureDatums {
    id: String,
    datums: DatumSet,
}

impl SetFixtureDatums {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.datums.validate(board)?;
        board.test_fixture.datum_sets.insert(self.id, self.datums);
        Ok(())
    }
}
