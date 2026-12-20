use crate::geometry::{Copper, CopperLayer, Item, LayerSet};
use crate::model::{Board, Point, Rect, Side};
use crate::silk::{self, Marking};

pub(crate) type Color = [u8; 3];
pub(crate) const SURROUND: Color = [18, 24, 31];
pub(crate) const BOARD: Color = [26, 52, 51];
pub(crate) const EDGE: Color = [111, 150, 140];
pub(crate) const TOP: Color = [225, 161, 83];
pub(crate) const BOTTOM: Color = [107, 175, 224];
pub(crate) const PAD: Color = [247, 216, 151];
pub(crate) const VIA: Color = [210, 185, 122];
pub(crate) const DRILL: Color = [10, 15, 21];
pub(crate) const NON_PLATED: Color = [139, 161, 157];
pub(crate) const SILK: Color = [218, 231, 222];
pub(crate) const BOTTOM_SILK: Color = [141, 184, 207];
pub(crate) const REFERENCE: Color = [159, 185, 174];

#[derive(Clone, Copy)]
pub(crate) struct View {
    pub outline: Rect,
    pub side: Option<Side>,
    pub inner: Option<usize>,
}

impl View {
    pub(crate) fn position(self, mut point: Point) -> Point {
        if self.side == Some(Side::Bottom) {
            point[0] = self.outline.min[0] + self.outline.max[0] - point[0];
        }
        point
    }

    pub(crate) fn includes(self, side: Side) -> bool {
        self.inner.is_none() && self.side.is_none_or(|selected| selected == side)
    }

    pub(crate) fn layer_name(self, inner_names: &[String]) -> Option<&str> {
        if let Some(index) = self.inner {
            return inner_names.get(index).map(String::as_str);
        }
        self.side.map(|side| match side {
            Side::Top => "top",
            Side::Bottom => "bottom",
        })
    }

    pub(crate) fn includes_layers(self, layers: LayerSet) -> bool {
        if let Some(index) = self.inner {
            return layers.includes(CopperLayer::Inner(index));
        }
        [Side::Top, Side::Bottom]
            .into_iter()
            .any(|side| self.includes(side) && layers.includes_face(side))
    }

    pub(crate) fn silk_color(self, side: Side) -> Color {
        if self.side.is_some() || side == Side::Top {
            SILK
        } else {
            BOTTOM_SILK
        }
    }
}

pub(crate) fn hex([r, g, b]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(crate) fn copper(item: &Item<'_>, side: Side) -> Color {
    match (side, item.id.split_once('/').map(|(kind, _)| kind)) {
        (_, Some("via")) => VIA,
        (Side::Bottom, Some("track")) => BOTTOM,
        (Side::Bottom, _) if item.drill.is_none() && item.slot.is_none() => [163, 212, 241],
        (Side::Top, Some("track")) => TOP,
        _ => PAD,
    }
}

pub(crate) fn pour_color(side: Side) -> Color {
    match side {
        Side::Top => TOP,
        Side::Bottom => BOTTOM,
    }
}

pub(crate) fn reference_color(side: Side) -> Color {
    match side {
        Side::Top => REFERENCE,
        Side::Bottom => [123, 167, 193],
    }
}

pub(crate) struct Reference<'a> {
    pub text: &'a str,
    pub at: Point,
    pub side: Side,
    pub height: i32,
}

fn overlaps(a: Rect, b: Rect) -> bool {
    (0..2).all(|axis| a.min[axis] < b.max[axis] && b.min[axis] < a.max[axis])
}

fn extent(copper: Copper, margin: i32) -> Rect {
    let radius = copper.radius.ceil() as i32 + margin;
    let (min, max) = copper.core_bounds();
    Rect {
        min: min.map(|v| v.floor() as i32 - radius),
        max: max.map(|v| v.ceil() as i32 + radius),
    }
}

pub(crate) fn references<'a>(
    board: &'a Board,
    view: View,
    items: &[Item<'_>],
    artwork: &[Marking<'_>],
) -> Vec<Reference<'a>> {
    let outline = view.outline;
    let span = (outline.max[0] - outline.min[0]).max(outline.max[1] - outline.min[1]);
    let height = (span / 72).max(350);
    let margin = height / 3;
    let mut obstacles: Vec<_> = items
        .iter()
        .filter(|item| {
            [Side::Top, Side::Bottom]
                .into_iter()
                .any(|side| view.includes(side) && item.copper.layers.includes_face(side))
        })
        .map(|item| extent(item.copper.clone(), margin))
        .collect();
    for line in artwork
        .iter()
        .flat_map(|mark| &mark.lines)
        .filter(|line| view.includes(line.side))
    {
        obstacles.push(extent(
            Copper {
                land: None,
                a: line.a,
                b: line.b,
                radius: f64::from(line.width) / 2.0,
                layers: crate::geometry::LayerSet::on_face(line.side),
            },
            margin,
        ));
    }
    for hole in board.holes.values() {
        obstacles.push(extent(crate::geometry::hole_extent(hole), margin));
    }
    let mut labels = Vec::new();
    for (id, component) in &board.components {
        if !view.includes(component.side) || silk::has_reference(board, id, component.side) {
            continue;
        }
        let mut area = Rect {
            min: component.at,
            max: component.at,
        };
        for pad in component.pads.values() {
            let bounds = extent(crate::geometry::pad_copper(pad), 0);
            for i in 0..2 {
                area.min[i] = area.min[i].min(bounds.min[i]);
                area.max[i] = area.max[i].max(bounds.max[i]);
            }
        }
        let [cx, cy] = std::array::from_fn(|i| (area.min[i] + area.max[i]) / 2);
        let width = (id.len() as i32 + 1) * height;
        let at = [0, height, 2 * height]
            .into_iter()
            .flat_map(|offset| {
                let gap = 2 * margin + offset;
                [
                    [cx - width / 2, area.min[1] - height - gap],
                    [cx - width / 2, area.max[1] + gap],
                    [area.max[0] + gap, cy - height / 2],
                    [area.min[0] - width - gap, cy - height / 2],
                ]
            })
            .chain([[cx - width / 2, cy - height / 2]]);
        for point in at {
            let bounds = Rect {
                min: point,
                max: [point[0] + width, point[1] + height],
            };
            if (0..2).all(|i| {
                bounds.min[i] >= outline.min[i] + margin && bounds.max[i] <= outline.max[i] - margin
            }) && !obstacles.iter().any(|&area| overlaps(area, bounds))
            {
                obstacles.push(bounds);
                labels.push(Reference {
                    text: id,
                    at: if view.side == Some(Side::Bottom) {
                        [bounds.max[0], point[1]]
                    } else {
                        point
                    },
                    side: component.side,
                    height,
                });
                break;
            }
        }
    }
    labels
}
