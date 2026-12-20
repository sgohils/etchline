use crate::geometry::Item;
use crate::model::{Board, Point, Rect, Result};
use crate::project::publish_atomic;
use std::io::Write;
use std::path::Path;

pub(crate) mod glb;
pub(crate) mod mechanical;
mod mesh;
pub(crate) mod preview;
mod scene;
pub(crate) mod solid;
pub(crate) mod svg;

pub(super) struct Frame {
    outline: Rect,
}

impl Frame {
    fn new(board: &Board) -> Result<Self> {
        let outline = board.outline.ok_or("visual export requires an outline")?;
        if (0..2).any(|axis| {
            outline.max[axis]
                .checked_sub(outline.min[axis])
                .is_none_or(|extent| extent <= 0)
        }) {
            return Err("invalid outline for visual export".into());
        }
        Ok(Self { outline })
    }

    fn size(&self) -> Point {
        [
            self.outline.max[0] - self.outline.min[0],
            self.outline.max[1] - self.outline.min[1],
        ]
    }

    fn position(&self, point: Point) -> [f64; 2] {
        self.precise_position(point.map(f64::from))
    }

    fn precise_position(&self, point: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|axis| point[axis] - f64::from(self.outline.min[axis]))
    }
}

pub(super) struct Drill {
    id: String,
    shape: crate::geometry::Copper,
    diameter: i32,
    plated: bool,
}

fn drills(board: &Board, items: &[Item<'_>]) -> Vec<Drill> {
    items
        .iter()
        .filter_map(|item| {
            item.bore().map(|shape| Drill {
                id: item.id.clone(),
                shape: shape.clone(),
                diameter: (shape.radius * 2.0) as i32,
                plated: true,
            })
        })
        .chain(board.holes.iter().map(|(id, hole)| Drill {
            id: id.clone(),
            shape: crate::geometry::hole_extent(hole),
            diameter: hole.diameter,
            plated: false,
        }))
        .collect()
}

pub(super) fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    publish_atomic(path, |out| {
        out.write_all(bytes)?;
        Ok(())
    })
}
