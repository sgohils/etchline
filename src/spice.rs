//! Project-local inputs for SPICE netlist generation.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpiceNetlists {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    ground_aliases: BTreeMap<String, GroundAliases>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct GroundAliases {
    nets: BTreeSet<String>,
}

impl GroundAliases {
    fn validate(&self, board: &Board) -> Result<()> {
        if self.nets.is_empty() {
            return Err("SPICE ground aliases need at least one return net".into());
        }
        for net in &self.nets {
            board.require_net(net)?;
        }
        Ok(())
    }
}

impl SpiceNetlists {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_ground_aliases()
    }

    pub(crate) fn has_ground_aliases(&self) -> bool {
        !self.ground_aliases.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, aliases) in &self.ground_aliases {
            id(name)?;
            aliases.validate(board)?;
        }
        Ok(())
    }
}

/// Store the return nets that a simulation maps to SPICE node zero.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSpiceGroundAliases {
    id: String,
    aliases: GroundAliases,
}

impl SetSpiceGroundAliases {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.aliases.validate(board)?;
        board
            .spice_netlists
            .ground_aliases
            .insert(self.id, self.aliases);
        Ok(())
    }
}
