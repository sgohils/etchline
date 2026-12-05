use super::{Frame, mm};
use crate::model::{Board, Point};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

type Hits = BTreeMap<i32, BTreeSet<Point>>;

#[derive(Default)]
pub struct Drills {
    plated: Hits,
    non_plated: Hits,
    pub unsupported: Vec<String>,
}

impl Drills {
    pub fn from_board(board: &Board) -> Self {
        let mut drills = Self::default();
        for (reference, component) in &board.components {
            for (pin, pad) in &component.pads {
                if let Some(diameter) = pad.drill {
                    if pad.a == pad.b {
                        drills.plated.entry(diameter).or_default().insert(pad.a);
                    } else {
                        drills.unsupported.push(format!("{reference}.{pin}"));
                    }
                }
            }
        }
        for via in board.vias.values() {
            drills.plated.entry(via.drill).or_default().insert(via.at);
        }
        for hole in board.holes.values() {
            drills
                .non_plated
                .entry(hole.diameter)
                .or_default()
                .insert(hole.at);
        }
        drills
    }

    pub fn plated(&self, frame: Frame) -> Option<String> {
        write(frame, &self.plated, "PLATED", "Plated,1,2,PTH")
    }

    pub fn non_plated(&self, frame: Frame) -> Option<String> {
        write(frame, &self.non_plated, "NON_PLATED", "NonPlated,1,2,NPTH")
    }
}

fn write(frame: Frame, hits: &Hits, plating: &str, function: &str) -> Option<String> {
    if hits.is_empty() {
        return None;
    }
    let mut output = format!("M48\n; #@! TF.FileFunction,{function}\nMETRIC\n");
    for (index, diameter) in hits.keys().enumerate() {
        writeln!(
            output,
            ";TYPE={plating}\nT{:02}C{}",
            index + 1,
            mm(i64::from(*diameter))
        )
        .unwrap();
    }
    output.push_str("%\nG90\nG05\n");
    for (index, points) in hits.values().enumerate() {
        writeln!(output, "T{:02}", index + 1).unwrap();
        for point in points {
            let [x, y] = frame.point(*point).map(mm);
            writeln!(output, "X{x}Y{y}").unwrap();
        }
    }
    output.push_str("M30\n");
    Some(output)
}
