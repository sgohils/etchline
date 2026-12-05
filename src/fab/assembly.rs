use super::{Frame, mm};
use crate::model::{Assembly, Board, Side};
use crate::parts;
use std::collections::BTreeMap;

pub struct Tables<'a> {
    pub bom: String,
    pub placement: String,
    pub omitted: BTreeMap<&'a str, &'static str>,
}

pub fn tables(board: &Board, frame: Frame) -> Tables<'_> {
    let mut output = Tables {
        bom: "part,library_revision,package,mounting,quantity,references\r\n".into(),
        placement: "reference,part,library_revision,package,x_mm,y_mm,side,rotation_ccw_deg\r\n"
            .into(),
        omitted: BTreeMap::new(),
    };
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (reference, component) in &board.components {
        let part = component.part.as_str();
        let revision = component.library_revision;
        let (mounting, package) = if let Some(footprint) = board
            .custom
            .get(part)
            .and_then(|revisions| revisions.get(&revision))
        {
            (footprint.assembly, part)
        } else if let Some((mounting, package)) = parts::assembly(part, revision) {
            (Some(mounting), package)
        } else {
            (None, part)
        };
        let mounting = match mounting {
            Some(Assembly::Smd) => "smd",
            Some(Assembly::ThroughHole) => "through_hole",
            excluded => {
                let reason = match excluded {
                    Some(Assembly::BareLand) => "bare_land",
                    Some(Assembly::WireTermination) => "wire_termination",
                    _ => "unspecified_mounting",
                };
                output.omitted.insert(reference.as_str(), reason);
                continue;
            }
        };
        groups
            .entry((part, revision, package, mounting))
            .or_default()
            .push(reference.as_str());
        if mounting == "smd" {
            let [x, y] = frame.point(component.at).map(mm);
            let side = match component.side {
                Side::Top => "top",
                Side::Bottom => "bottom",
            };
            let rotation = (-i32::from(component.rotation)).rem_euclid(360);
            row(
                &mut output.placement,
                [
                    reference,
                    part,
                    &revision.to_string(),
                    package,
                    &x,
                    &y,
                    side,
                    &rotation.to_string(),
                ],
            );
        }
    }
    for ((part, revision, package, mounting), references) in groups {
        row(
            &mut output.bom,
            [
                part,
                &revision.to_string(),
                package,
                mounting,
                &references.len().to_string(),
                &references.join(" "),
            ],
        );
    }
    output
}

fn row<const N: usize>(output: &mut String, fields: [&str; N]) {
    for (index, field) in fields.into_iter().enumerate() {
        if index != 0 {
            output.push(',');
        }
        if field.contains([',', '"', '\r', '\n']) {
            output.push('"');
            output.push_str(&field.replace('"', "\"\""));
            output.push('"');
        } else {
            output.push_str(field);
        }
    }
    output.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};

    #[test]
    fn groups_purchasable_parts_and_places_only_smd() {
        let mut board = Board::default();
        let fixture = include_str!("../../fixtures/fab-edge-cases.json");
        for change in serde_json::from_str::<Vec<Edit>>(fixture).unwrap() {
            edit(&mut board, change, parts::get).unwrap();
        }
        let result = tables(&board, Frame::new(board.outline));
        assert_eq!(
            result.bom.lines().skip(1).collect::<Vec<_>>(),
            [
                "C-0805,1,0805,smd,1,C1",
                "LED-5MM,1,LED-5MM,through_hole,1,D1",
                "R-0805,1,0805,smd,2,R1 R2",
            ]
        );
        assert_eq!(
            result.placement.lines().skip(1).collect::<Vec<_>>(),
            [
                "C1,C-0805,1,0805,19.000,14.000,top,270",
                "R1,R-0805,1,0805,7.000,14.000,bottom,270",
                "R2,R-0805,1,0805,13.000,14.000,bottom,90",
            ]
        );
        assert_eq!(
            result.omitted,
            BTreeMap::from([("TP1", "bare_land"), ("W1", "wire_termination")])
        );
        assert_eq!(board.pad("R2.1").unwrap().a, [8000, 5050]);
        assert!(crate::geometry::check(&board).is_empty());
    }
}
