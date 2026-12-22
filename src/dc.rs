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
    fn resistance_nano_ohms(&self) -> Result<u64> {
        let area_um2 = u128::from(self.width_um.get()) * u128::from(self.thickness_um.get());
        // Length divided by section area gives inverse micrometers, which scale by 10^6 to inverse meters.
        let numerator = u128::from(self.resistivity_nano_ohm_m.get())
            * u128::from(self.length_um.get())
            * 1_000_000;
        Ok(u64::try_from(numerator.div_ceil(area_um2))?)
    }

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
    fn copper_branch(&self, network: &str, branch_id: &str) -> Result<&CopperBranch> {
        self.copper_branches
            .get(network)
            .and_then(|branches| branches.get(branch_id))
            .ok_or_else(|| {
                format!("unknown copper branch {branch_id:?} in network {network:?}").into()
            })
    }

    pub(crate) fn copper_branch_report(
        &self,
        revision: u64,
        network: &str,
        branch_id: &str,
    ) -> Result<serde_json::Value> {
        let branch = self.copper_branch(network, branch_id)?;
        Ok(serde_json::json!({
            "revision":revision,"network_id":network,"branch_id":branch_id,"branch":branch,
            "resistance_nano_ohms":branch.resistance_nano_ohms()?,"outcome":"calculated",
        }))
    }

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
