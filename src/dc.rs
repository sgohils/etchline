//! Authored DC conductor models stored alongside the board.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DcNetworks {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    copper_branches: BTreeMap<String, BTreeMap<String, CopperBranch>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CopperBranch {
    from: String,
    to: String,
    length_um: NonZeroU32,
    width_um: NonZeroU32,
    thickness_um: NonZeroU32,
    resistivity_nano_ohm_m: NonZeroU32,
}

impl CopperBranch {
    fn validate(&self) -> Result<()> {
        id(&self.from)?;
        id(&self.to)?;
        if self.from == self.to {
            return Err("copper branch requires two distinct nodes".into());
        }
        Ok(())
    }
}

impl DcNetworks {
    pub(crate) fn is_empty(&self) -> bool {
        self.copper_branches.is_empty()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        for (network, branches) in &self.copper_branches {
            id(network)?;
            for (branch_id, branch) in branches {
                id(branch_id)?;
                branch.validate()?;
            }
        }
        Ok(())
    }
}

/// Save conductor dimensions and material resistivity for a uniform copper branch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDcCopperBranch {
    network_id: String,
    id: String,
    branch: CopperBranch,
}

impl SetDcCopperBranch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.network_id)?;
        id(&self.id)?;
        self.branch.validate()?;
        board
            .dc_networks
            .copper_branches
            .entry(self.network_id)
            .or_default()
            .insert(self.id, self.branch);
        Ok(())
    }
}
