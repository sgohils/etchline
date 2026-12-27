use super::{Fill, Pour, polygon::bounds, pour_layer};
use crate::fab::{Frame, gerber};
use crate::model::{Board, Point, Rect, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(super) pour: String,
    gerber: Option<String>,
}

pub(super) fn report(board: &Board, config: &Pour, fill: &Fill, request: Request) -> Result<Value> {
    let frame = Frame::new(board.outline);
    let layer = pour_layer::resolved(config, board).ok_or("pour has no configured copper layer")?;
    let native = fill
        .regions
        .iter()
        .flat_map(|row| row.gerber_regions.iter().map(Vec::as_slice));
    let normalized_native = normalize(native);
    let artwork = request
        .gerber
        .unwrap_or_else(|| gerber::filled_region_artwork(board, frame, layer, fill));
    let reconstructed = gerber::read_filled_regions(&artwork, frame)?;
    let normalized_reconstructed = normalize(reconstructed.iter().map(Vec::as_slice));
    let native_bounds =
        shape_bounds(&normalized_native).ok_or("selected pour has no native filled region")?;
    let reader_bounds = shape_bounds(&normalized_reconstructed)
        .ok_or("Gerber reconstruction has no filled region")?;
    let extent = |rect: Rect| {
        std::array::from_fn::<_, 2, _>(|axis| i64::from(rect.max[axis]) - i64::from(rect.min[axis]))
    };

    let difference = first_difference(&normalized_native, &normalized_reconstructed);
    let region_ids = fill
        .regions
        .iter()
        .map(|region| &region.id)
        .collect::<Vec<_>>();
    Ok(json!({"pour":request.pour,"frame_origin_um":frame.origin,
        "net":config.net,"region_ids":region_ids,"reader":{
            "coordinate_format":"4.6 absolute","units":"mm","region_interpolation":"linear",
            "coordinate_grid_um":1,"native_regions":normalized_native.len(),
            "reconstructed_regions":normalized_reconstructed.len()
        },
        "native_bounds_um":native_bounds,"reader_bounds_um":reader_bounds,
        "native_extent_um":extent(native_bounds),"reader_extent_um":extent(reader_bounds),
        "matches":difference.is_none(),"first_different_coordinate":difference,"gerber":artwork}))
}

fn first_difference(native: &[Vec<Point>], reader: &[Vec<Point>]) -> Option<Value> {
    for region in 0..native.len().max(reader.len()) {
        let before = native.get(region).map_or(&[][..], Vec::as_slice);
        let after = reader.get(region).map_or(&[][..], Vec::as_slice);
        if let Some(index) =
            (0..before.len().max(after.len())).find(|&index| before.get(index) != after.get(index))
        {
            return Some(json!({"region_index":region,"vertex_index":index,
                "native_um":before.get(index),"reader_um":after.get(index)}));
        }
    }
    None
}

fn shape_bounds(contours: &[Vec<Point>]) -> Option<Rect> {
    let all = contours.iter().flatten().copied().collect::<Vec<_>>();
    (!all.is_empty()).then(|| bounds(&all))
}

fn normalize<'a>(contours: impl IntoIterator<Item = &'a [Point]>) -> Vec<Vec<Point>> {
    let mut contours = contours
        .into_iter()
        .filter_map(|points| {
            let start = points.iter().enumerate().min_by_key(|(_, point)| *point)?.0;
            let forward = points[start..]
                .iter()
                .chain(&points[..start])
                .copied()
                .collect::<Vec<_>>();
            let reverse = std::iter::once(forward[0])
                .chain(forward[1..].iter().rev().copied())
                .collect::<Vec<_>>();
            Some(forward.min(reverse))
        })
        .collect::<Vec<_>>();
    contours.sort_unstable();
    contours
}
