//! Fabrication exports use a single immutable board and a shared coordinate frame.

use crate::model::{Board, Point, Rect, Result};
use crate::project::Project;

pub mod assembly;
pub mod drill;
pub mod gerber;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_existing_revision_and_rejects_unknown_revision() {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.outline = Some(Rect::from_mm([-3.0, 2.0], [4.0, 7.0])?);
                Ok(())
            })
            .unwrap();
        assert!(
            Snapshot::select(&project, Some(0))
                .unwrap()
                .board
                .outline
                .is_none()
        );
        assert_eq!(Snapshot::select(&project, None).unwrap().revision, 1);
        assert!(Snapshot::select(&project, Some(2)).is_err());
    }

    #[test]
    fn converts_signed_coordinates_without_rounding() {
        let frame = Frame::new(Some(Rect {
            min: [-3000, 2000],
            max: [4000, 7000],
        }));
        assert_eq!(frame.point([-3000, 7000]), [0, 0]);
        assert_eq!(frame.point([4000, 2000]), [7000, 5000]);
        assert_eq!(frame.point([-3001, 7001]).map(mm), ["-0.001", "-0.001"]);
    }
}
