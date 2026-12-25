//! Board-local paste printing study inputs.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintingFixture {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    squeegee_limits: BTreeMap<String, SqueegeeTravelLimit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    paste_volumes: BTreeMap<String, PasteVolumeEstimate>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    transfer_efficiencies: BTreeMap<String, TransferEfficiency>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    deposit_imbalances: BTreeMap<String, DepositImbalance>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    print_inspections: BTreeMap<String, PrintInspection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SqueegeeTravelLimit {
    frame: String,
    start_mm: u32,
    stroke_mm: u32,
    frame_edge_mm: u32,
}

impl SqueegeeTravelLimit {
    fn validate(&self) -> Result<()> {
        id(&self.frame)?;
        if !(1..=1000).contains(&self.frame_edge_mm) {
            return Err("squeegee frame edge must be 1 to 1000 millimetres".into());
        }
        if self.start_mm >= self.frame_edge_mm {
            return Err("squeegee start must lie inside the frame".into());
        }
        if !(1..=1000).contains(&self.stroke_mm) {
            return Err("squeegee stroke must be 1 to 1000 millimetres".into());
        }
        Ok(())
    }
}

impl PrintingFixture {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_squeegee_limits()
            && !self.has_paste_volumes()
            && !self.has_transfer_efficiencies()
            && !self.has_deposit_imbalances()
            && !self.has_print_inspections()
    }

    pub(crate) fn squeegee_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .squeegee_limits
            .get(name)
            .ok_or_else(|| format!("unknown squeegee travel limit {name:?}"))?;
        let requested_end = record.start_mm.saturating_add(record.stroke_mm);
        let bounded = requested_end > record.frame_edge_mm;
        let bounded_stroke_mm = if bounded {
            record.frame_edge_mm - record.start_mm
        } else {
            record.stroke_mm
        };
        Ok(serde_json::json!({
            "revision":revision,"limit_id":name,"inputs":record,"frame":record.frame,
            "start_mm":record.start_mm,"stroke_mm":record.stroke_mm,
            "frame_edge_mm":record.frame_edge_mm,
            "bounded_stroke_mm":bounded_stroke_mm,
            "end_mm":record.start_mm + bounded_stroke_mm,
            "outcome":if bounded { "stroke_bounded" } else { "stroke_within_frame" },
        }))
    }

    pub(crate) fn has_squeegee_limits(&self) -> bool {
        !self.squeegee_limits.is_empty()
    }

    pub(crate) fn paste_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .paste_volumes
            .get(name)
            .ok_or_else(|| format!("unknown paste volume estimate {name:?}"))?;
        let ideal_volume_nl =
            u64::from(record.aperture_area_mm2) * u64::from(record.stencil_thickness_um);
        Ok(serde_json::json!({
            "revision":revision,"estimate_id":name,"inputs":record,
            "aperture":record.aperture,"aperture_area_mm2":record.aperture_area_mm2,
            "stencil_thickness_um":record.stencil_thickness_um,
            "ideal_volume_nl":ideal_volume_nl,
            "outcome":"volume_estimated",
        }))
    }

    pub(crate) fn has_paste_volumes(&self) -> bool {
        !self.paste_volumes.is_empty()
    }

    pub(crate) fn transfer_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .transfer_efficiencies
            .get(name)
            .ok_or_else(|| format!("unknown transfer efficiency {name:?}"))?;
        let deposited_volume_nl =
            u64::from(record.ideal_volume_nl) * u64::from(record.transfer_percent) / 100;
        Ok(serde_json::json!({
            "revision":revision,"efficiency_id":name,"inputs":record,
            "aperture":record.aperture,"ideal_volume_nl":record.ideal_volume_nl,
            "transfer_percent":record.transfer_percent,
            "deposited_volume_nl":deposited_volume_nl,
            "outcome":"deposit_resolved",
        }))
    }

    pub(crate) fn has_transfer_efficiencies(&self) -> bool {
        !self.transfer_efficiencies.is_empty()
    }

    pub(crate) fn deposit_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .deposit_imbalances
            .get(name)
            .ok_or_else(|| format!("unknown deposit imbalance record {name:?}"))?;
        let flagged_pad = if record.deposit_nl < record.paired_deposit_nl {
            Some(&record.pad)
        } else if record.paired_deposit_nl < record.deposit_nl {
            Some(&record.paired_pad)
        } else {
            None
        };
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "pad":record.pad,"paired_pad":record.paired_pad,
            "flagged_pad":flagged_pad,
            "outcome":if flagged_pad.is_some() { "under_deposit" } else { "deposits_balanced" },
        }))
    }

    pub(crate) fn deposit_imbalance_ids(&self) -> impl Iterator<Item = &str> {
        self.deposit_imbalances.keys().map(String::as_str)
    }

    pub(crate) fn has_deposit_imbalances(&self) -> bool {
        !self.deposit_imbalances.is_empty()
    }

    pub(crate) fn inspection_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let record = self
            .print_inspections
            .get(name)
            .ok_or_else(|| format!("unknown print inspection record {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"record_id":name,"inputs":record,
            "pad":record.pad,"aperture":record.aperture,
            "measured_deposit_nl":record.measured_deposit_nl,
            "outcome":"aperture_resolved",
        }))
    }

    pub(crate) fn has_print_inspections(&self) -> bool {
        !self.print_inspections.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, record) in &self.squeegee_limits {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.paste_volumes {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.transfer_efficiencies {
            id(name)?;
            record.validate()?;
        }
        for (name, record) in &self.deposit_imbalances {
            id(name)?;
            record.validate(board)?;
        }
        for (name, record) in &self.print_inspections {
            id(name)?;
            record.validate(board)?;
        }
        Ok(())
    }
}

/// Record a squeegee travel request inside its printing frame.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSqueegeeTravelLimit {
    id: String,
    record: SqueegeeTravelLimit,
}

impl SetSqueegeeTravelLimit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .printing_fixture
            .squeegee_limits
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PasteVolumeEstimate {
    aperture: String,
    aperture_area_mm2: u32,
    stencil_thickness_um: u32,
}

impl PasteVolumeEstimate {
    fn validate(&self) -> Result<()> {
        id(&self.aperture)?;
        if !(1..=1000).contains(&self.aperture_area_mm2) {
            return Err("paste aperture area must be 1 to 1000 square millimetres".into());
        }
        if !(1..=1000).contains(&self.stencil_thickness_um) {
            return Err("stencil thickness must be 1 to 1000 micrometres".into());
        }
        Ok(())
    }
}

/// Record the aperture area and stencil thickness for an ideal paste volume.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPasteVolumeEstimate {
    id: String,
    record: PasteVolumeEstimate,
}

impl SetPasteVolumeEstimate {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .printing_fixture
            .paste_volumes
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TransferEfficiency {
    aperture: String,
    ideal_volume_nl: u32,
    transfer_percent: u32,
}

impl TransferEfficiency {
    fn validate(&self) -> Result<()> {
        id(&self.aperture)?;
        if self.ideal_volume_nl == 0 || self.ideal_volume_nl > 1_000_000 {
            return Err("ideal paste volume must be 1 to 1000000 nanolitres".into());
        }
        if !(1..=100).contains(&self.transfer_percent) {
            return Err("paste transfer percent must be 1 to 100".into());
        }
        Ok(())
    }
}

/// Record the ideal paste volume and transfer efficiency for an aperture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetTransferEfficiency {
    id: String,
    record: TransferEfficiency,
}

impl SetTransferEfficiency {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate()?;
        board
            .printing_fixture
            .transfer_efficiencies
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DepositImbalance {
    pad: String,
    paired_pad: String,
    deposit_nl: u32,
    paired_deposit_nl: u32,
}

impl DepositImbalance {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        board.pad(&self.paired_pad)?;
        if self.deposit_nl == 0 || self.deposit_nl > 1_000_000 {
            return Err("paste deposit must be 1 to 1000000 nanolitres".into());
        }
        if self.paired_deposit_nl == 0 || self.paired_deposit_nl > 1_000_000 {
            return Err("paired paste deposit must be 1 to 1000000 nanolitres".into());
        }
        Ok(())
    }
}

/// Compare deposited paste volumes between a pair of pads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDepositImbalance {
    id: String,
    record: DepositImbalance,
}

impl SetDepositImbalance {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .printing_fixture
            .deposit_imbalances
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PrintInspection {
    pad: String,
    aperture: String,
    measured_deposit_nl: u32,
}

impl PrintInspection {
    fn validate(&self, board: &Board) -> Result<()> {
        board.pad(&self.pad)?;
        id(&self.aperture)?;
        if self.measured_deposit_nl == 0 || self.measured_deposit_nl > 1_000_000 {
            return Err("measured paste deposit must be 1 to 1000000 nanolitres".into());
        }
        Ok(())
    }
}

/// Record a measured paste deposit for correlation with its aperture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPrintInspection {
    id: String,
    record: PrintInspection,
}

impl SetPrintInspection {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board
            .printing_fixture
            .print_inspections
            .insert(self.id, self.record);
        Ok(())
    }
}
