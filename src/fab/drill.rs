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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};
    use crate::parts;

    #[test]
    fn drills_split_by_plating_and_sort_tools_by_diameter() {
        let mut board = Board::default();
        for input in [
            r#"{"op":"outline","min":[-3,2],"max":[13,14]}"#,
            r#"{"op":"hole","id":"a","at":[1,10],"diameter":1.2}"#,
            r#"{"op":"hole","id":"z","at":[5,8],"diameter":0.8}"#,
            r#"{"op":"place","id":"D1","part":"LED-5MM","library_revision":1,"at":[3,5],"rotation":0,"side":"top"}"#,
            r#"{"op":"connect","net":"GND","pads":["D1.K"]}"#,
            r#"{"op":"via","id":"v","net":"GND","at":[7,5],"diameter":0.6,"drill":0.3}"#,
        ] {
            edit(
                &mut board,
                serde_json::from_str::<Edit>(input).unwrap(),
                parts::get,
            )
            .unwrap();
        }
        let frame = Frame::new(board.outline);
        let drills = Drills::from_board(&board);
        assert!(drills.unsupported.is_empty());
        let plated = drills.plated(frame).unwrap();
        assert!(plated.contains(";TYPE=PLATED\nT01C0.300\n;TYPE=PLATED\nT02C0.900"));
        assert!(plated.ends_with("T01\nX10.000Y9.000\nT02\nX6.000Y9.000\nX8.540Y9.000\nM30\n"));
        let non_plated = drills.non_plated(frame).unwrap();
        assert!(non_plated.contains(";TYPE=NON_PLATED\nT01C0.800\n;TYPE=NON_PLATED\nT02C1.200"));
        assert!(non_plated.ends_with("T01\nX8.000Y6.000\nT02\nX4.000Y4.000\nM30\n"));
        assert!(Drills::default().plated(frame).is_none());
    }
}
