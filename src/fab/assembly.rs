use super::{Frame, mm};
use crate::model::{Assembly, Board, Component, Result, Side, id};
use crate::parts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Variant(BTreeMap<String, bool>);

impl Variant {
    pub(crate) fn put(
        board: &mut Board,
        name: String,
        populate: BTreeMap<String, bool>,
    ) -> Result<()> {
        id(&name)?;
        if board
            .assembly_variants
            .keys()
            .any(|key| key != &name && key.eq_ignore_ascii_case(&name))
        {
            return Err(format!("assembly variant {name} conflicts with an existing name").into());
        }
        let variant = Self(populate);
        variant.validate(board, &name)?;
        board.assembly_variants.insert(name, variant);
        Ok(())
    }

    pub(crate) fn select<'a>(board: &'a Board, name: Option<&str>) -> Result<Option<&'a Self>> {
        name.map(|name| {
            id(name)?;
            let variant = board
                .assembly_variants
                .get(name)
                .ok_or_else(|| format!("unknown assembly variant {name}"))?;
            variant.validate(board, name)?;
            Ok(variant)
        })
        .transpose()
    }

    fn validate(&self, board: &Board, name: &str) -> Result<()> {
        for reference in self.0.keys() {
            if !board.components.contains_key(reference) && !board.unplaced.contains_key(reference)
            {
                return Err(
                    format!("unknown component {reference} in assembly variant {name}").into(),
                );
            }
        }
        Ok(())
    }

    pub(crate) fn populated(variant: Option<&Self>, reference: &str) -> bool {
        variant
            .and_then(|selected| selected.0.get(reference))
            .copied()
            .unwrap_or(true)
    }

    pub(crate) fn dnp(&self) -> impl Iterator<Item = &str> {
        self.0
            .iter()
            .filter_map(|(reference, &populate)| (!populate).then_some(reference.as_str()))
    }
}

pub(crate) fn classification<'a>(
    board: &'a Board,
    component: &'a Component,
) -> (Option<Assembly>, &'a str) {
    let part = component.part.as_str();
    let revision = component.library_revision;
    if let Some(saved) = board.library_part(part, revision) {
        (saved.footprint.assembly, &saved.metadata.package)
    } else if let Some(footprint) = board.local_footprint(part, revision) {
        (footprint.assembly, part)
    } else if let Some((mounting, package)) = parts::assembly(part, revision) {
        (Some(mounting), package)
    } else {
        (None, part)
    }
}

pub struct Tables<'a> {
    pub bom: String,
    pub placement: String,
    pub omitted: BTreeMap<&'a str, &'static str>,
}

pub fn tables(board: &Board, frame: Frame) -> Tables<'_> {
    variant_tables(board, frame, None)
}

pub(super) fn variant_tables<'a>(
    board: &'a Board,
    frame: Frame,
    variant: Option<&Variant>,
) -> Tables<'a> {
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
        let (mounting, package) = classification(board, component);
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
        if !Variant::populated(variant, reference) {
            continue;
        }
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
            let rotation = if let Some(rotation) = component.rotation_mdeg {
                format!("{:.3}", f64::from(-rotation).rem_euclid(360_000.0) / 1000.0)
            } else {
                (-i32::from(component.rotation)).rem_euclid(360).to_string()
            };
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
                    &rotation,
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
