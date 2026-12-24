//! Authored boundary scan metadata for board manufacturing review.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoundaryScan {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    package_maps: BTreeMap<String, PackageMap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackagePin {
    pad: String,
    cell: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageMap {
    component: String,
    package: String,
    pins: BTreeMap<String, PackagePin>,
}

impl PackageMap {
    fn validate(&self, board: &Board) -> Result<()> {
        if !board.components.contains_key(&self.component) {
            return Err(format!("unknown boundary scan component {:?}", self.component).into());
        }
        id(&self.package)?;
        if !(1..=1000).contains(&self.pins.len()) {
            return Err("a BSDL package map requires 1 to 1000 pin records".into());
        }
        for (pin, mapping) in &self.pins {
            id(pin)?;
            id(&mapping.pad)?;
        }
        Ok(())
    }
}

impl BoundaryScan {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_package_maps()
    }

    pub(crate) fn package_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let map = self
            .package_maps
            .get(name)
            .ok_or_else(|| format!("unknown BSDL package map {name:?}"))?;
        let mut missing = Vec::new();
        let mut resolved = Vec::new();
        for (package_pin, pin) in &map.pins {
            let endpoint = format!("{}.{}", map.component, pin.pad);
            let entry = serde_json::json!({
                "package_pin":package_pin,"pad":pin.pad,"endpoint":endpoint,"cell":pin.cell,
            });
            if board.pad(&endpoint).is_ok() {
                resolved.push(entry);
            } else {
                missing.push(entry);
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"map_id":name,"component":map.component,"package":map.package,
            "resolved_pins":resolved,"missing_pins":missing,
            "outcome":if missing.is_empty() { "mapped" } else { "missing_package_pins" },
        }))
    }

    pub(crate) fn has_package_maps(&self) -> bool {
        !self.package_maps.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, map) in &self.package_maps {
            id(name)?;
            map.validate(board)?;
        }
        Ok(())
    }
}

/// Save package pins and cell indices transcribed from a BSDL source.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBsdlPackageMap {
    id: String,
    map: PackageMap,
}

impl SetBsdlPackageMap {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.map.validate(board)?;
        board.boundary_scan.package_maps.insert(self.id, self.map);
        Ok(())
    }
}
