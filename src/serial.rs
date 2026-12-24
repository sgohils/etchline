//! Project-local manufacturing serial ranges.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoardSerials {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    batches: BTreeMap<String, SerialBatch>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    panel_mappings: BTreeMap<String, PanelSerialMapping>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    legends: BTreeMap<String, SerialLegend>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    matrix_marks: BTreeMap<String, MatrixMark>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    retirements: BTreeMap<String, RetiredSerial>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SerialBatch {
    prefix: String,
    first: u64,
    count: u32,
    minimum_width: u8,
}

impl SerialBatch {
    fn format_number(&self, number: u64) -> String {
        format!(
            "{}-{number:0width$}",
            self.prefix,
            width = usize::from(self.minimum_width)
        )
    }

    fn last(&self) -> Result<u64> {
        let additional = self
            .count
            .checked_sub(1)
            .ok_or("a serial batch must reserve at least one number")?;
        self.first
            .checked_add(u64::from(additional))
            .ok_or_else(|| "serial batch exceeds u64 numbering".into())
    }

    fn validate(&self) -> Result<()> {
        id(&self.prefix)?;
        if !(1..=20).contains(&self.minimum_width) {
            return Err("serial minimum_width must be from 1 to 20 digits".into());
        }
        self.last()?;
        Ok(())
    }
}

impl BoardSerials {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_batches()
            && !self.has_panel_mappings()
            && !self.has_legends()
            && !self.has_matrix_marks()
            && !self.has_retirements()
    }

    fn batch(&self, name: &str) -> Result<&SerialBatch> {
        self.batches
            .get(name)
            .ok_or_else(|| format!("unknown serial batch {name:?}").into())
    }

    fn panel(&self, name: &str) -> Result<&PanelSerialMapping> {
        self.panel_mappings
            .get(name)
            .ok_or_else(|| format!("unknown panel serial mapping {name:?}").into())
    }

    pub(crate) fn matrix_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        use datamatrix::{DataMatrix, SymbolList};

        self.matrix_marks.iter().map(|(name,mark)| {
            let serial = self.serial_for_cell(&mark.panel_id,&mark.cell_id)?;
            let symbol = DataMatrix::encode(serial.as_bytes(),SymbolList::default())
                .map_err(|error| format!("could not encode Data Matrix mark {name:?}: {error:?}"))?;
            let bitmap = symbol.bitmap();
            let decoded = DataMatrix::decode(bitmap.bits(),bitmap.width())
                .map_err(|error| format!("could not decode Data Matrix mark {name:?}: {error:?}"))?;
            let payload = String::from_utf8(decoded)?;
            if payload != serial {
                return Err(format!("Data Matrix mark {name:?} decoded a different serial").into());
            }
            Ok(serde_json::json!({
                "revision":revision,"mark_id":name,"inputs":mark,"serial":serial,"decoded":payload,
                "width":bitmap.width(),"height":bitmap.height(),"modules":bitmap.bits(),
            }))
        }).collect()
    }

    pub(crate) fn legend_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let legend = self
            .legends
            .get(name)
            .ok_or_else(|| format!("unknown serial legend {name:?}"))?;
        let serial = self.serial_for_cell(&legend.panel_id, &legend.cell_id)?;
        let text = format!("{}{serial}", legend.label_prefix);
        let escaped = crate::visual::svg::escape(&text);
        let h = legend.height_um;
        let width = text.len() as u64 * u64::from(h);
        let height = h * 2;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}"><text x="0" y="{h}" font-family="monospace" font-size="{h}">{escaped}</text></svg>"#
        );
        Ok(serde_json::json!({
            "revision":revision,"legend_id":name,"inputs":legend,"serial":serial,"text":text,"svg":svg,
        }))
    }

    pub(crate) fn panel_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let panel = self.panel(name)?;
        let batch = self.batch(&panel.batch_id)?;
        let cells: Vec<_> = panel
            .cells(board)?
            .into_iter()
            .filter_map(|cell| {
                let slot = *panel.slots.get(&cell.id)?;
                let number = batch.first + u64::from(slot);
                Some(serde_json::json!({
                    "cell_id":cell.id,"rotation_deg":cell.rotation_deg,"offset_um":cell.offset_um,
                    "slot":slot,"number":number,"serial":batch.format_number(number),
                "retired":self.is_retired(&batch.prefix,number),
                }))
            })
            .collect();
        Ok(serde_json::json!({
            "revision":revision,"mapping_id":name,"batch_id":panel.batch_id,"cells":cells,
        }))
    }

    pub(crate) fn batch_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let batch = self.batch(name)?;
        let last = batch.last()?;
        Ok(serde_json::json!({
            "revision":revision,"batch_id":name,"inputs":batch,"last":last,
            "first_serial":batch.format_number(batch.first),"last_serial":batch.format_number(last),
            "outcome":"reserved",
        }))
    }

    fn is_retired(&self, prefix: &str, number: u64) -> bool {
        self.retirements
            .values()
            .any(|entry| entry.prefix == prefix && entry.number == number)
    }

    pub(crate) fn preserve_retirements_from(&mut self, previous: &Self) {
        self.retirements.extend(previous.retirements.clone());
    }

    pub(crate) fn retirement_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let entry = self
            .retirements
            .get(name)
            .ok_or_else(|| format!("unknown serial retirement {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"retirement_id":name,"record":entry,
            "outcome":"retired","reentry_blocked":true,
        }))
    }

    pub(crate) fn has_retirements(&self) -> bool {
        !self.retirements.is_empty()
    }

    pub(crate) fn has_matrix_marks(&self) -> bool {
        !self.matrix_marks.is_empty()
    }

    pub(crate) fn has_legends(&self) -> bool {
        !self.legends.is_empty()
    }

    fn serial_for_cell(&self, panel_id: &str, cell_id: &str) -> Result<String> {
        let panel = self.panel(panel_id)?;
        let slot = panel
            .slots
            .get(cell_id)
            .ok_or_else(|| format!("unassigned serial panel cell {cell_id:?}"))?;
        let batch = self.batch(&panel.batch_id)?;
        Ok(batch.format_number(batch.first + u64::from(*slot)))
    }

    pub(crate) fn has_panel_mappings(&self) -> bool {
        !self.panel_mappings.is_empty()
    }

    pub(crate) fn has_batches(&self) -> bool {
        !self.batches.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        let mut ordered = Vec::with_capacity(self.batches.len());
        for (name, batch) in &self.batches {
            id(name)?;
            batch.validate()?;
            ordered.push((&batch.prefix, batch.first, name, batch.last()?));
        }
        for (name, panel) in &self.panel_mappings {
            id(name)?;
            panel.validate(board)?;
        }
        for (name, legend) in &self.legends {
            id(name)?;
            legend.validate(self)?;
        }
        for (name, mark) in &self.matrix_marks {
            id(name)?;
            mark.validate(self)?;
        }
        let mut retired = BTreeSet::new();
        for (name, entry) in &self.retirements {
            id(name)?;
            id(&entry.batch_id)?;
            id(&entry.prefix)?;
            if entry.reason.trim().is_empty() || !retired.insert((&entry.prefix, entry.number)) {
                return Err("retired serials need a reason and unique prefix and number".into());
            }
        }
        ordered.sort();
        for pair in ordered.windows(2) {
            let [(prefix, _, earlier, last), (next_prefix, first, later, _)] = pair else {
                unreachable!("a pair window contains two batches")
            };
            if prefix == next_prefix && first <= last {
                return Err(format!("serial batches {earlier:?} and {later:?} overlap").into());
            }
        }
        Ok(())
    }
}

/// Reserve an inclusive manufacturing serial batch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetBoardSerialBatch {
    id: String,
    batch: SerialBatch,
}

impl SetBoardSerialBatch {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.batch.validate()?;
        let serials = &mut board.board_serials;
        let last = self.batch.last()?;
        if serials.batches.get(&self.id) != Some(&self.batch)
            && serials.retirements.values().any(|entry| {
                entry.prefix == self.batch.prefix
                    && (self.batch.first..=last).contains(&entry.number)
            })
        {
            return Err("a retired serial cannot reenter batch allocation".into());
        }
        let batches = &mut serials.batches;
        for (name, batch) in batches.iter() {
            if name != &self.id
                && batch.prefix == self.batch.prefix
                && batch.first <= last
                && self.batch.first <= batch.last()?
            {
                return Err(format!("serial batches {name:?} and {:?} overlap", self.id).into());
            }
        }
        batches.insert(self.id, self.batch);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PanelSerialMapping {
    batch_id: String,
    rows: u16,
    columns: u16,
    rotations_deg: BTreeMap<String, u16>,
    slots: BTreeMap<String, u32>,
}

impl PanelSerialMapping {
    fn cells(&self, board: &Board) -> Result<Vec<crate::fab::panel::SerialCell>> {
        crate::fab::panel::serial_cells(board, self.rows, self.columns, &self.rotations_deg)
    }

    fn validate(&self, board: &Board) -> Result<()> {
        let batch = board.board_serials.batch(&self.batch_id)?;
        let cells: BTreeSet<_> = self.cells(board)?.into_iter().map(|cell| cell.id).collect();
        let mut slots = BTreeSet::new();
        if self.slots.is_empty() {
            return Err("a panel serial mapping needs at least one cell assignment".into());
        }
        for (cell, slot) in &self.slots {
            if !cells.contains(cell) {
                return Err(format!("unknown panel serial cell {cell:?}").into());
            }
            if *slot >= batch.count || !slots.insert(slot) {
                return Err(
                    "panel serial slots must be unique offsets within the selected batch".into(),
                );
            }
        }
        Ok(())
    }
}

/// Bind stable native panel cell IDs to offsets within a serial batch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPanelSerialMapping {
    id: String,
    panel: PanelSerialMapping,
}

impl SetPanelSerialMapping {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.panel.validate(board)?;
        let serials = &board.board_serials;
        let batch = serials.batch(&self.panel.batch_id)?;
        if self
            .panel
            .slots
            .values()
            .any(|slot| serials.is_retired(&batch.prefix, batch.first + u64::from(*slot)))
        {
            return Err("a retired serial cannot reenter panel allocation".into());
        }
        board
            .board_serials
            .panel_mappings
            .insert(self.id, self.panel);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SerialLegend {
    panel_id: String,
    cell_id: String,
    label_prefix: String,
    height_um: u32,
}

impl SerialLegend {
    fn validate(&self, serials: &BoardSerials) -> Result<()> {
        serials.serial_for_cell(&self.panel_id, &self.cell_id)?;
        if self.label_prefix.len() > 64
            || self
                .label_prefix
                .bytes()
                .any(|byte| !(b' '..=b'~').contains(&byte))
        {
            return Err(
                "serial legend prefix must contain at most 64 printable ASCII characters".into(),
            );
        }
        if !(1..=200_000).contains(&self.height_um) {
            return Err("serial legend height_um must be from 1 to 200000".into());
        }
        Ok(())
    }
}

/// Attach a human-readable legend and font height to an assigned panel cell.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSerialLegend {
    id: String,
    legend: SerialLegend,
}

impl SetSerialLegend {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.legend.validate(&board.board_serials)?;
        board.board_serials.legends.insert(self.id, self.legend);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MatrixMark {
    panel_id: String,
    cell_id: String,
    module_um: u32,
}

impl MatrixMark {
    fn validate(&self, serials: &BoardSerials) -> Result<()> {
        serials.serial_for_cell(&self.panel_id, &self.cell_id)?;
        if !(1..=10_000).contains(&self.module_um) {
            return Err("Data Matrix module_um must be from 1 to 10000".into());
        }
        Ok(())
    }
}

/// Declare a Data Matrix mark sourced from one panel cell's serial.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSerialDataMatrix {
    id: String,
    mark: MatrixMark,
}

impl SetSerialDataMatrix {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.mark.validate(&board.board_serials)?;
        board.board_serials.matrix_marks.insert(self.id, self.mark);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RetiredSerial {
    batch_id: String,
    prefix: String,
    number: u64,
    serial: String,
    reason: String,
}

/// Record the retirement of one reserved serial number.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetireBoardSerial {
    id: String,
    batch_id: String,
    slot: u32,
    reason: String,
}

impl RetireBoardSerial {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        if self.reason.trim().is_empty() {
            return Err("serial retirement requires a reason".into());
        }
        let batch = board.board_serials.batch(&self.batch_id)?;
        if self.slot >= batch.count {
            return Err("retired serial slot must lie within the selected batch".into());
        }
        let number = batch.first + u64::from(self.slot);
        let retired = RetiredSerial {
            batch_id: self.batch_id,
            number,
            serial: batch.format_number(number),
            prefix: batch.prefix.clone(),
            reason: self.reason,
        };
        let records = &mut board.board_serials.retirements;
        if let Some(existing) = records.get(&self.id) {
            return if existing == &retired {
                Ok(())
            } else {
                Err("serial retirement IDs are immutable".into())
            };
        }
        if records
            .values()
            .any(|entry| entry.prefix == retired.prefix && entry.number == number)
        {
            return Err("serial number is already retired".into());
        }
        records.insert(self.id, retired);
        Ok(())
    }
}
