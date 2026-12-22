use super::{Frame, mm};
use crate::model::{Board, Point};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

type Hits = BTreeMap<i32, BTreeSet<[Point; 2]>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct DrillHitExtent {
    pub ends_um: [Point; 2],
    pub diameter_um: i32,
    pub bounds_um: crate::model::Rect,
}

/// Return sorted unique tool diameters referenced by hits but absent from the
/// declared tool table, so malformed inputs fail before geometry comparison.
pub fn unmatched_tool_references(declared_um: &[i32], hit_tools_um: &[i32]) -> Vec<i32> {
    let declared = declared_um
        .iter()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    hit_tools_um
        .iter()
        .copied()
        .filter(|tool| !declared.contains(tool))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub fn reconstruct_hit_extent(
    ends_um: [Point; 2],
    diameter_um: i32,
) -> crate::model::Result<DrillHitExtent> {
    if diameter_um <= 0 {
        return Err("drill diameter must be positive".into());
    }
    let radius = diameter_um / 2;
    let outer_radius = diameter_um - radius;
    let min_x = i64::from(ends_um[0][0].min(ends_um[1][0])) - i64::from(radius);
    let min_y = i64::from(ends_um[0][1].min(ends_um[1][1])) - i64::from(radius);
    let max_x = i64::from(ends_um[0][0].max(ends_um[1][0])) + i64::from(outer_radius);
    let max_y = i64::from(ends_um[0][1].max(ends_um[1][1])) + i64::from(outer_radius);
    let min_x = i32::try_from(min_x).map_err(|_| "drill extent exceeds native range")?;
    let min_y = i32::try_from(min_y).map_err(|_| "drill extent exceeds native range")?;
    let max_x = i32::try_from(max_x).map_err(|_| "drill extent exceeds native range")?;
    let max_y = i32::try_from(max_y).map_err(|_| "drill extent exceeds native range")?;
    let bounds_um = crate::model::Rect {
        min: [min_x, min_y],
        max: [max_x, max_y],
    };
    Ok(DrillHitExtent {
        ends_um,
        diameter_um,
        bounds_um,
    })
}

pub(super) struct PartialProgram {
    pub layers: [usize; 2],
    pub kind: &'static str,
    pub filename: String,
    pub contents: String,
}

#[derive(Default)]
pub struct Drills {
    plated: Hits,
    non_plated: Hits,
    partial: BTreeMap<(usize, usize), Hits>,
    pub unsupported: Vec<String>,
}

impl Drills {
    pub fn from_board(board: &Board) -> Self {
        let mut drills = Self::default();
        for (reference, component) in &board.components {
            for (pin, pad) in &component.pads {
                if let Some(slot) = pad.slot {
                    let mut ends = slot.ends();
                    ends.sort_unstable();
                    drills.plated.entry(slot.width).or_default().insert(ends);
                } else if let Some(diameter) = pad.drill {
                    if pad.a == pad.b {
                        drills.plated.entry(diameter).or_default().insert(
                            [pad.drill_offset.map_or(pad.a, |offset| {
                                [pad.a[0] + offset[0], pad.a[1] + offset[1]]
                            }); 2],
                        );
                    } else {
                        drills.unsupported.push(format!("{reference}.{pin}"));
                    }
                }
            }
        }
        for via in board.vias.values() {
            let hits = if let Some(span) = &via.span {
                let (from, to) = span
                    .indices(&board.inner_copper_layers)
                    .expect("validated via span");
                drills.partial.entry((from + 1, to + 1)).or_default()
            } else {
                &mut drills.plated
            };
            hits.entry(via.drill).or_default().insert([via.at; 2]);
        }
        for hole in board.holes.values() {
            let mut ends = hole.slot.map_or([hole.center(); 2], |slot| slot.ends());
            ends.sort_unstable();
            drills
                .non_plated
                .entry(hole.diameter)
                .or_default()
                .insert(ends);
        }
        drills
    }

    pub(crate) fn tool_hit_report(
        &self,
        maximum: usize,
        copper_layers: usize,
    ) -> serde_json::Value {
        use serde_json::json;
        let through = [1, copper_layers];
        let programs = [
            ("plated", through, &self.plated),
            ("mechanical", through, &self.non_plated),
        ];
        let partial = self
            .partial
            .iter()
            .map(|(&(from, to), hits)| ("restricted", [from, to], hits));
        let tools: Vec<_> = programs
            .into_iter()
            .chain(partial)
            .flat_map(|(kind, layers, tools)| {
                tools.iter().map(move |(&diameter, hits)| {
                    json!({
                        "kind":kind,"layers":layers,"diameter_um":diameter,
                        "count":hits.len(),"exceeds_maximum":hits.len()>maximum
                    })
                })
            })
            .collect();
        let issue_count = tools
            .iter()
            .filter(|row| row["exceeds_maximum"] == true)
            .count();
        json!({"maximum":maximum,"issue_count":issue_count,"tools":tools})
    }

    /// Return drill tools grouped by their plated or mechanical role.
    pub fn role_report(&self, copper_layers: usize) -> serde_json::Value {
        self.tool_hit_report(usize::MAX, copper_layers)
    }

    pub(super) fn add_tooling_hit(&mut self, position: Point, diameter: i32) {
        self.non_plated
            .entry(diameter)
            .or_default()
            .insert([position; 2]);
    }

    pub(super) fn add_transformed_copy(
        &mut self,
        source: &Self,
        source_frame: super::Frame,
        assembly_frame: super::panel::AssemblyFrame,
    ) -> crate::model::Result<()> {
        fn add(
            target: &mut Hits,
            source: &Hits,
            source_frame: super::Frame,
            assembly_frame: super::panel::AssemblyFrame,
        ) -> crate::model::Result<()> {
            for (&diameter, points) in source {
                let tool = target.entry(diameter).or_default();
                for points in points {
                    let move_point = |point: Point| -> crate::model::Result<Point> {
                        let panel = assembly_frame.plot_point_um(source_frame.point(point));
                        Ok([i32::try_from(panel[0])?, i32::try_from(-panel[1])?])
                    };
                    tool.insert([move_point(points[0])?, move_point(points[1])?]);
                }
            }
            Ok(())
        }
        add(
            &mut self.plated,
            &source.plated,
            source_frame,
            assembly_frame,
        )?;
        add(
            &mut self.non_plated,
            &source.non_plated,
            source_frame,
            assembly_frame,
        )?;
        for (span, program) in &source.partial {
            add(
                self.partial.entry(*span).or_default(),
                program,
                source_frame,
                assembly_frame,
            )?;
        }
        Ok(())
    }

    pub fn files(
        &self,
        frame: Frame,
        copper_layers: usize,
    ) -> impl Iterator<Item = (&'static str, Vec<(String, String)>)> {
        [
            (
                "plated",
                &self.plated,
                "PLATED",
                format!("Plated,1,{copper_layers},PTH"),
            ),
            (
                "non-plated",
                &self.non_plated,
                "NON_PLATED",
                format!("NonPlated,1,{copper_layers},NPTH"),
            ),
        ]
        .into_iter()
        .map(move |(name, hits, plating, function)| {
            (name, programs(frame, name, hits, plating, &function))
        })
    }

    pub(super) fn partial_programs(
        &self,
        frame: Frame,
        copper_layers: usize,
    ) -> impl Iterator<Item = PartialProgram> {
        self.partial.iter().flat_map(move |(&(from, to), hits)| {
            let kind = if from == 1 || to == copper_layers {
                "Blind"
            } else {
                "Buried"
            };
            let name = format!("plated-L{from}-L{to}");
            let function = format!("Plated,{from},{to},{kind}");
            programs(frame, &name, hits, "PLATED", &function)
                .into_iter()
                .map(move |(filename, contents)| PartialProgram {
                    layers: [from, to],
                    kind,
                    filename,
                    contents,
                })
        })
    }
}

fn programs(
    frame: Frame,
    name: &str,
    hits: &Hits,
    plating: &str,
    function: &str,
) -> Vec<(String, String)> {
    let tools: Vec<_> = hits.iter().collect();
    tools
        .chunks(99)
        .enumerate()
        .map(|(index, batch)| {
            let filename = if index == 0 {
                format!("{name}.drl")
            } else {
                format!("{name}-{}.drl", index + 1)
            };
            (filename, write(frame, batch, plating, function))
        })
        .collect()
}

fn write(
    frame: Frame,
    hits: &[(&i32, &BTreeSet<[Point; 2]>)],
    plating: &str,
    function: &str,
) -> String {
    let mut output = format!("M48\n; #@! TF.FileFunction,{function}\nMETRIC\n");
    for (index, (diameter, _)) in hits.iter().enumerate() {
        writeln!(
            output,
            ";TYPE={plating}\nT{:02}C{}",
            index + 1,
            mm(i64::from(**diameter))
        )
        .unwrap();
    }
    output.push_str("%\nG05\n");
    for (index, &(_, points)) in hits.iter().enumerate() {
        writeln!(output, "T{:02}", index + 1).unwrap();
        for &[a, b] in points {
            let [x, y] = frame.point(a).map(mm);
            if a == b {
                writeln!(output, "X{x}Y{y}").unwrap();
            } else {
                let [end_x, end_y] = frame.point(b).map(mm);
                writeln!(output, "X{x}Y{y}G85X{end_x}Y{end_y}\nG05").unwrap();
            }
        }
    }
    output.push_str("M30\n");
    output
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
        let groups: BTreeMap<_, _> = drills.files(frame, 2).collect();
        let (name, plated) = &groups["plated"][0];
        assert_eq!(name, "plated.drl");
        assert!(plated.starts_with("M48\n; #@! TF.FileFunction,Plated,1,2,PTH\nMETRIC\n"));
        assert!(plated.contains(";TYPE=PLATED\nT01C0.300\n;TYPE=PLATED\nT02C0.900"));
        assert!(plated.ends_with("T01\nX10.000Y9.000\nT02\nX6.000Y9.000\nX8.540Y9.000\nM30\n"));
        let (name, non_plated) = &groups["non-plated"][0];
        assert_eq!(name, "non-plated.drl");
        assert!(non_plated.contains(";TYPE=NON_PLATED\nT01C0.800\n;TYPE=NON_PLATED\nT02C1.200"));
        assert!(non_plated.ends_with("T01\nX8.000Y6.000\nT02\nX4.000Y4.000\nM30\n"));
        assert!(
            Drills::default()
                .files(frame, 2)
                .all(|(_, programs)| programs.is_empty())
        );
    }

    #[test]
    fn continues_with_a_fresh_tool_table_after_tool_99() {
        let drills = Drills {
            plated: (250..351)
                .map(|diameter| (diameter, BTreeSet::from([[[diameter, 0]; 2]])))
                .collect(),
            ..Drills::default()
        };
        let groups: BTreeMap<_, _> = drills.files(Frame::new(None), 2).collect();
        let programs = &groups["plated"];
        assert_eq!(programs.len(), 2);
        assert!(programs[0].1.contains("T99C0.348"));
        assert_eq!(programs[1].0, "plated-2.drl");
        assert!(programs[1].1.contains("T01C0.349"));
        assert!(programs[1].1.contains("T02C0.350"));
    }
}
