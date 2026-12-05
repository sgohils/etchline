//! Fabrication exports use a single immutable board and a shared coordinate frame.

use crate::model::{Board, Point, Rect, Result};
use crate::project::Project;

pub struct Snapshot<'a> {
    pub revision: u64,
    pub board: &'a Board,
}

impl<'a> Snapshot<'a> {
    pub fn select(project: &'a Project, revision: Option<u64>) -> Result<Self> {
        let revision = revision.unwrap_or_else(|| project.head());
        Ok(Self {
            revision,
            board: project.board(revision)?,
        })
    }
}

/// Lower-left outline origin, X right and Y up as viewed from the top.
#[derive(Clone, Copy)]
pub struct Frame {
    pub origin: Point,
}

impl Frame {
    pub fn new(outline: Option<Rect>) -> Self {
        Self {
            origin: outline.map_or([0, 0], |rect| [rect.min[0], rect.max[1]]),
        }
    }

    pub fn point(self, native: Point) -> [i64; 2] {
        [
            i64::from(native[0]) - i64::from(self.origin[0]),
            i64::from(self.origin[1]) - i64::from(native[1]),
        ]
    }
}

/// Format micrometers as exact decimal millimeters.
pub fn mm(um: i64) -> String {
    let sign = if um < 0 { "-" } else { "" };
    let magnitude = um.unsigned_abs();
    format!("{sign}{}.{:03}", magnitude / 1000, magnitude % 1000)
}
