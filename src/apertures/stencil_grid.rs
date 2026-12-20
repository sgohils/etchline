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
    for (id, exclusions) in &board.paste_exclusions {
        validate_exclusions(board, id, exclusions)?;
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
        let mut output = Vec::new();
        for y in 0..count[1] {
            for x in 0..count[0] {
                let indices = [x, y];
                let edge = |axis: usize, step: i32| {
                    let free = i64::from(available[axis]);
                    let panes = i64::from(count[axis]);
                    let offset = ((i64::from(step) * free + panes / 2) / panes) as i32;
                    extent.min[axis] + indices[axis] * self.web_um + offset
                };
                let min = std::array::from_fn(|i| edge(i, indices[i]));
                let max = std::array::from_fn(|i| edge(i, indices[i] + 1));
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Exclusion {
    offset_um: [i32; 2],
    diameter_um: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExclusionInput {
    offset_mm: [f64; 2],
    diameter_mm: f64,
}

pub(super) fn exclusion_paths(
    component: &crate::model::Component,
    pad: &crate::model::Pad,
    exclusions: &[Exclusion],
) -> Result<Vec<crate::pour::polygon::Path>> {
    let transform = crate::model::ComponentTransform::from_mdeg(
        pad.a,
        component.pose_rotation_mdeg(),
        component.side,
    );
    exclusions
        .iter()
        .map(|exclusion| {
            if !(1..=crate::model::LIMIT).contains(&exclusion.diameter_um)
                || exclusion
                    .offset_um
                    .iter()
                    .any(|value| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(value))
            {
                return Err("paste exclusion has invalid dimensions or offset".into());
            }
            let center = transform.checked_point(exclusion.offset_um)?;
            Ok(crate::geometry::Copper {
                land: None,
                a: center,
                b: center,
                radius: f64::from(exclusion.diameter_um) / 2.0,
                layers: crate::geometry::LayerSet::on_face(pad.side),
            }
            .polygon_path())
        })
        .collect()
}

fn validate_exclusions(board: &Board, id: &str, exclusions: &[Exclusion]) -> Result<()> {
    use crate::pour::polygon::boolean;
    use i_overlay::core::overlay_rule::OverlayRule::Difference;
    let pad = board.pad(id)?;
    let (reference, pin) = id.split_once('.').ok_or("expected COMPONENT.PAD")?;
    let component = &board.components[reference];
    let (mounting, _) = super::classification(board, component);
    if !super::paste_candidate(mounting, pad, component.mechanical_pads.contains(pin))
        || pad.side != component.side
        || exclusions.is_empty()
        || exclusions.len() > 32
    {
        return Err("paste exclusions require 1 to 32 circles on a stencil-eligible pad".into());
    }
    let face = super::face_pad(pad, pad.side);
    let land = crate::geometry::pad_copper(&face).polygon_path();
    for circle in exclusion_paths(component, &face, exclusions)? {
        if !boolean([&circle], [&land], Difference).is_empty() {
            return Err(format!("paste exclusion extends outside pad {id}").into());
        }
    }
    Ok(())
}

pub(crate) fn set_exclusions(
    board: &mut Board,
    id: String,
    input: Vec<ExclusionInput>,
) -> Result<()> {
    if input.is_empty() {
        board.pad(&id)?;
        board.paste_exclusions.remove(&id);
        return Ok(());
    }
    let next = input
        .into_iter()
        .map(|circle| {
            Ok(Exclusion {
                offset_um: crate::model::point(circle.offset_mm)?,
                diameter_um: crate::model::size(circle.diameter_mm)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    validate_exclusions(board, &id, &next)?;
    board.paste_exclusions.insert(id, next);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn residual_width_is_distributed_without_leaving_an_unequal_extra_edge_margin() {
        let grid = super::Grid {
            rows: 1,
            columns: 3,
            web_um: 4,
        };
        let shape = crate::geometry::Copper {
            land: None,
            a: [0, 0],
            b: [101, 0],
            radius: 25.0,
            layers: crate::geometry::LayerSet::All,
        };
        let panes = grid.clip(&shape, 0).unwrap();
        let widths: Vec<_> = panes
            .iter()
            .map(|pane| crate::pour::polygon::bounds(&pane[0]))
            .collect();
        assert_eq!(widths[0].min[0], -25);
        assert_eq!(widths[2].max[0], 126);
        assert_eq!(widths[1].min[0] - widths[0].max[0], 4);
        assert_eq!(widths[2].min[0] - widths[1].max[0], 4);
        let breadth: Vec<_> = widths
            .iter()
            .map(|pane| pane.max[0] - pane.min[0])
            .collect();
        let shortest = breadth.iter().min().unwrap();
        let longest = breadth.iter().max().unwrap();
        assert!(longest - shortest <= 1);
    }
}
