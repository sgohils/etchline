use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grid {
    pub(crate) rows: u8,
    pub(crate) columns: u8,
    pub(crate) web_um: i32,
}

impl Grid {
    fn validate(&self) -> Result<()> {
        if !(1..=16).contains(&self.rows)
            || !(1..=16).contains(&self.columns)
            || u16::from(self.rows) * u16::from(self.columns) > 64
            || (self.rows == 1 && self.columns == 1)
            || !(1..=crate::model::LIMIT).contains(&self.web_um)
        {
            return Err(
                "paste grids require 2 to 64 panes, 1 to 16 per axis, and a positive web".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridInput {
    rows: u8,
    columns: u8,
    web_mm: f64,
}

pub(crate) fn set(board: &mut Board, pad: String, input: Option<GridInput>) -> Result<()> {
    let land = board.pad(&pad)?;
    let Some(input) = input else {
        board.stencil_grids.remove(&pad);
        return Ok(());
    };
    let (reference, pin) = pad.rsplit_once('.').ok_or("expected COMPONENT.PAD")?;
    let component = &board.components[reference];
    let (mounting, _) = super::classification(board, component);
    if !super::paste_candidate(mounting, land, component.mechanical_pads.contains(pin))
        || land.side != component.side
    {
        return Err("paste window grids require a stencil-eligible surface mount pad".into());
    }
    let grid = Grid {
        rows: input.rows,
        columns: input.columns,
        web_um: crate::model::size(input.web_mm)?,
    };
    grid.validate()?;
    board.stencil_grids.insert(pad, grid);
    Ok(())
}

pub(crate) fn validate_board(board: &Board) -> Result<()> {
    for (pad, grid) in &board.stencil_grids {
        board.pad(pad)?;
        grid.validate()?;
    }
    Ok(())
}
