use crate::geometry::{self, CopperLayer, Item};
use crate::model::Board;
use crate::pour::{
    FillSnapshot,
    polygon::{Path, Shape, boolean, corners, shape_area2},
};
use i_overlay::core::overlay_rule::OverlayRule::{Difference, Intersect, Subject};
use serde_json::{Value, json};

struct Coverage<'a> {
    board: Vec<Shape>,
    layers: Vec<(&'a str, Vec<Shape>)>,
}

fn normalized(mut path: Path, positive: bool) -> Path {
    if (crate::profile::area2(&path) > 0) != positive {
        path.reverse();
    }
    path
}

fn coverage<'a>(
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

pub(super) fn balance(board: &Board, items: &[Item<'_>], fills: Option<&FillSnapshot>) -> Value {
    let Some(coverage) = coverage(board, items, fills) else {
        return json!({"diagnostic":"copper balance requires a board outline"});
    };
    let board_area = area(&coverage.board);
    let layers:Vec<_>=coverage.layers.iter().map(|(layer,shapes)|{
        let copper=area(shapes);
        json!({"layer":layer,"copper_area_um2":copper,"density_ppm":density_ppm(copper,board_area)})
    }).collect();
    json!({"board_area_um2":board_area,"layers":layers,
        "basis":"union of copper artwork clipped to the routed board, with drills removed from copper"})
}
