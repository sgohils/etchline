use crate::model::{self, Board, Point, Result};
use crate::profile::Segment;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    edge_id: String,
    from_um: Point,
    to_um: Point,
    instruction: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstructionEdit {
    id: String,
    edge_id: String,
    from: [f64; 2],
    to: [f64; 2],
    instruction: String,
}

impl InstructionEdit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        let record = Instruction {
            edge_id: self.edge_id,
            from_um: model::point(self.from)?,
            to_um: model::point(self.to)?,
            instruction: self.instruction,
        };
        record.validate(&self.id)?;
        if outer_edge(board, &record).is_none() {
            return Err(format!(
                "fabrication instruction {} references no matching outline edge",
                self.id
            )
            .into());
        }
        board.fabrication_instructions.insert(self.id, record);
        Ok(())
    }
}

impl Instruction {
    fn validate(&self, id: &str) -> Result<()> {
        model::id(id)?;
        model::id(&self.edge_id)?;
        if self.from_um == self.to_um
            || self
                .from_um
                .iter()
                .chain(&self.to_um)
                .any(|coordinate| !(-model::LIMIT..=model::LIMIT).contains(coordinate))
        {
            return Err(format!(
                "fabrication instruction {id} needs two distinct native edge points"
            )
            .into());
        }
        if self.instruction.trim().is_empty() || self.instruction.len() > 2000 {
            return Err(format!(
                "fabrication instruction {id} requires 1 to 2000 bytes of instruction text"
            )
            .into());
        }
        Ok(())
    }
}

pub(crate) fn validate_saved(board: &Board) -> Result<()> {
    for (id, note) in &board.fabrication_instructions {
        note.validate(id)?;
    }
    Ok(())
}

fn outer_edge<'a>(board: &'a Board, note: &Instruction) -> Option<&'a str> {
    let matches = |start, end| {
        [start, end] == [note.from_um, note.to_um] || [end, start] == [note.from_um, note.to_um]
    };
    if let Some(profile) = &board.profile {
        let found = profile.outer_segments.as_ref().map_or_else(
            || {
                profile
                    .outer
                    .windows(2)
                    .any(|edge| matches(edge[0], edge[1]))
            },
            |segments| {
                segments.iter().any(
                    |segment| matches!(segment,Segment::Line{start,end} if matches(*start,*end)),
                )
            },
        );
        return found.then_some(profile.outer_id.as_str());
    }
    let corners = crate::pour::polygon::corners(board.outline?);
    (0..corners.len())
        .any(|index| matches(corners[index], corners[(index + 1) % corners.len()]))
        .then_some("outer")
}

pub(crate) fn review(board: &Board, revision: u64) -> Value {
    let instructions = board
        .fabrication_instructions
        .iter()
        .map(|(id, note)| {
            let edge=outer_edge(board,note);
            let resolved=edge.map(|contour|{
                let dx=f64::from(note.to_um[0]-note.from_um[0]);
                let dy=f64::from(note.to_um[1]-note.from_um[1]);
                json!({"contour":contour,"revision":revision,"from_um":note.from_um,"to_um":note.to_um,
                    "length_um":dx.hypot(dy)})
            });
            (id,json!({"edge_id":note.edge_id,"instruction":note.instruction,
                "status":if edge.is_some() {"resolved"} else {"unresolved"},"edge":resolved,
                "target":{"from_um":note.from_um,"to_um":note.to_um,
                    "match_rule":"exact_native_outer_line"}}))
        })
        .collect::<BTreeMap<_, _>>();
    json!({"revision":revision,"instructions":instructions})
}
