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

impl Grid {
    pub(super) fn clip(
        &self,
        shape: &crate::geometry::Copper,
        rotation: i32,
    ) -> Result<Vec<crate::pour::polygon::Shape>> {
        use crate::model::Rect;
        use crate::pour::polygon::{boolean, bounds, corners};
        use i_overlay::core::overlay_rule::OverlayRule::Intersect;
        let anchor = shape.a;
        let local = |point: [i32; 2]| {
            crate::pad_geometry::rotated(
                std::array::from_fn(|i| f64::from(point[i] - anchor[i])),
                -rotation,
            )
            .map(|value| value.round() as i32)
        };
        let world = |point: [i32; 2]| {
            let rotated = crate::pad_geometry::rotated(point.map(f64::from), rotation);
            std::array::from_fn(|i| anchor[i] + rotated[i].round() as i32)
        };
        let land = shape.polygon_path();
        let local_land = land.iter().copied().map(local).collect::<Vec<_>>();
        let extent = bounds(&local_land);
        let count = [i32::from(self.columns), i32::from(self.rows)];
        let available: [i32; 2] =
            std::array::from_fn(|i| extent.max[i] - extent.min[i] - self.web_um * (count[i] - 1));
        if (0..2).any(|i| available[i] < count[i]) {
            return Err(
                "paste window grid leaves no room for the configured panes and webs".into(),
            );
        }
        let width: [i32; 2] = std::array::from_fn(|i| available[i] / count[i]);
        let mut output = Vec::new();
        for y in 0..count[1] {
            for x in 0..count[0] {
                let indices = [x, y];
                let min =
                    std::array::from_fn(|i| extent.min[i] + indices[i] * (width[i] + self.web_um));
                let max = std::array::from_fn(|i| min[i] + width[i]);
                let cell = corners(Rect { min, max }).map(world).to_vec();
                output.extend(boolean([&land], [&cell], Intersect));
            }
        }
        if output.is_empty() {
            return Err("paste window grid leaves no aperture on the selected land".into());
        }
        Ok(output)
    }
}
