use crate::geometry::{self, CopperLayer, Item};
use crate::model::Board;
use crate::pour::{
    FillSnapshot,
    polygon::{Path, Shape, boolean, corners, shape_area2},
};
use i_overlay::core::overlay_rule::OverlayRule::{Difference, Intersect, Subject};
use serde_json::{Value, json};

pub(super) struct Coverage<'a> {
    board: Vec<Shape>,
    layers: Vec<(&'a str, Vec<Shape>)>,
}

fn normalized(mut path: Path, positive: bool) -> Path {
    if (crate::profile::area2(&path) > 0) != positive {
        path.reverse();
    }
    path
}

pub(super) fn coverage<'a>(
    board: &'a Board,
    items: &[Item<'_>],
    fills: Option<&FillSnapshot>,
) -> Option<Coverage<'a>> {
    let outline = board.outline?;
    let material: Shape = board.profile.as_ref().map_or_else(
        || vec![corners(outline).to_vec()],
        |profile| {
            profile
                .contours()
                .enumerate()
                .map(|(index, contour)| normalized(contour.to_vec(), index == 0))
                .collect()
        },
    );
    let material = boolean(&material, [], Subject);
    let count = board.inner_copper_layers.len() + 2;
    let holes: Vec<_> = board
        .holes
        .values()
        .map(|hole| normalized(geometry::hole_extent(hole).polygon_path(), true))
        .collect();
    let layers = board
        .copper_layer_names()
        .enumerate()
        .map(|(index, name)| {
            let layer = CopperLayer::at(index, count);
            let lands: Vec<_> = items
                .iter()
                .filter_map(|item| item.copper_on_layer(layer))
                .map(|land| normalized(land.polygon_path(), true))
                .collect();
            let fills = fills
                .and_then(|snapshot| snapshot.on_copper_layer(layer))
                .into_iter()
                .flat_map(|fill| fill.regions.iter().flat_map(|region| &region.contours_um));
            let united = boolean(lands.iter().chain(fills), [], Subject);
            let copper = boolean(
                united.iter().flatten(),
                material.iter().flatten(),
                Intersect,
            );
            let bores: Vec<_> = items
                .iter()
                .filter_map(Item::bore)
                .filter(|bore| bore.layers.includes(layer))
                .map(|bore| normalized(bore.polygon_path(), true))
                .collect();
            let copper = boolean(
                copper.iter().flatten(),
                holes.iter().chain(&bores),
                Difference,
            );
            (name, copper)
        })
        .collect();
    Some(Coverage {
        board: material,
        layers,
    })
}

fn area(shapes: &[Shape]) -> f64 {
    shapes.iter().map(shape_area2).sum::<i64>() as f64 / 2.0
}

fn density_ppm(copper: f64, board: f64) -> Option<i64> {
    (board > 0.0).then(|| (1_000_000.0 * copper / board).round() as i64)
}

impl Coverage<'_> {
    pub(super) fn balance(&self) -> Value {
        let board_area = area(&self.board);
        let layers:Vec<_>=self.layers.iter().map(|(layer,shapes)|{
        let copper=area(shapes);
        json!({"layer":layer,"copper_area_um2":copper,"density_ppm":density_ppm(copper,board_area)})
    }).collect();
        json!({"board_area_um2":board_area,"layers":layers,
        "basis":"union of copper artwork clipped to the routed board, with drills removed from copper"})
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowInput {
    size_mm: [f64; 2],
    step_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowSettings {
    size_um: [i32; 2],
    step_um: [i32; 2],
}

impl WindowInput {
    pub(super) fn native(self) -> crate::model::Result<WindowSettings> {
        let [width, height] = self.size_mm;
        let [step_x, step_y] = self.step_mm;
        Ok(WindowSettings {
            size_um: [crate::model::size(width)?, crate::model::size(height)?],
            step_um: [crate::model::size(step_x)?, crate::model::size(step_y)?],
        })
    }
}

impl WindowSettings {
    pub(super) fn validate(&self) -> crate::model::Result<()> {
        if self
            .size_um
            .iter()
            .chain(&self.step_um)
            .any(|v| !(1..=crate::model::LIMIT).contains(v))
        {
            return Err("copper density window dimensions and steps must be positive".into());
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
struct Cell<'a> {
    index: [usize; 2],
    min_um: [i32; 2],
    max_um: [i32; 2],
    board_area_um2: f64,
    layers: Vec<Density<'a>>,
}

#[derive(serde::Serialize)]
struct Density<'a> {
    layer: &'a str,
    copper_area_um2: f64,
    density_ppm: Option<i64>,
}

impl Coverage<'_> {
    pub(super) fn density(
        &self,
        bounds: crate::model::Rect,
        settings: &WindowSettings,
        maximum_gradient: Option<i64>,
    ) -> Value {
        let extent: [i32; 2] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i]);
        let count: [usize; 2] = std::array::from_fn(|i| {
            ((i64::from(extent[i]) + i64::from(settings.step_um[i]) - 1)
                / i64::from(settings.step_um[i])) as usize
        });
        const SAMPLE_LIMIT: usize = 4096;
        if count[0]
            .saturating_mul(count[1])
            .saturating_mul(self.layers.len())
            > SAMPLE_LIMIT
        {
            return json!({"settings":settings,"diagnostic":"copper density grid exceeds 4096 layer samples"});
        }
        let mut cells = Vec::new();
        for row in 0..count[1] {
            for column in 0..count[0] {
                let indices = [column, row];
                let min = std::array::from_fn(|i| {
                    bounds.min[i] + indices[i] as i32 * settings.step_um[i]
                });
                let max = std::array::from_fn(|i| {
                    min[i]
                        .saturating_add(settings.size_um[i])
                        .min(bounds.max[i])
                });
                let window = corners(crate::model::Rect { min, max }).to_vec();
                let board_area = area(&boolean(self.board.iter().flatten(), [&window], Intersect));
                let layers: Vec<_> = self
                    .layers
                    .iter()
                    .map(|(layer, shapes)| {
                        let copper = area(&boolean(shapes.iter().flatten(), [&window], Intersect));
                        Density {
                            layer,
                            copper_area_um2: copper,
                            density_ppm: density_ppm(copper, board_area),
                        }
                    })
                    .collect();
                cells.push(Cell {
                    index: indices,
                    min_um: min,
                    max_um: max,
                    board_area_um2: board_area,
                    layers,
                });
            }
        }
        let mut result = json!({"settings":settings,"grid":count,"cells":cells});
        if let Some(maximum) = maximum_gradient {
            result["gradients"] = adjacent_gradients(&cells, count, maximum);
        }
        result
    }
}

pub(super) fn gradient_threshold(fraction: f64) -> crate::model::Result<i64> {
    if !(0.0..=1.0).contains(&fraction) {
        return Err("copper density gradient must be a fraction from zero to one".into());
    }
    Ok((fraction * 1_000_000.0).round() as i64)
}

fn adjacent_gradients(cells: &[Cell<'_>], count: [usize; 2], maximum: i64) -> Value {
    let mut issues = Vec::new();
    for (index, cell) in cells.iter().enumerate() {
        let [column, row] = cell.index;
        let neighbors = [
            (column + 1 < count[0]).then_some(index + 1),
            (row + 1 < count[1]).then_some(index + count[0]),
        ];
        for peer in neighbors.into_iter().flatten() {
            let neighbor = &cells[peer];
            for (a, b) in cell.layers.iter().zip(&neighbor.layers) {
                let Some((left, right)) = a.density_ppm.zip(b.density_ppm) else {
                    continue;
                };
                let delta = (left - right).abs();
                if delta > maximum {
                    issues.push(
                        json!({"layer":a.layer,"first":cell.index,"second":neighbor.index,
                        "difference_ppm":delta}),
                    );
                }
            }
        }
    }
    json!({"maximum_ppm":maximum,"issue_count":issues.len(),"issues":issues})
}
