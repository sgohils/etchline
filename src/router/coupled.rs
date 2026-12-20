use super::{items, pad_access};
use crate::geometry::CopperLayer;
use crate::model::{Board, Point, Result};
use crate::pairs::{DifferentialPair, PairEnd};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairPadAccess {
    pub layer: CopperLayer,
    pub points_um: [Vec<Point>; 2],
    pub centers_um: [Point; 2],
}

pub fn pair_pad_accesses(
    board: &Board,
    pair: &DifferentialPair,
) -> Result<[Vec<PairPadAccess>; 2]> {
    let terminals = pair
        .terminals
        .as_ref()
        .ok_or("coupled routing requires explicit pair terminals")?;
    terminals.validate(board, &pair.nets)?;
    let copper = items(board);
    let widths = pair
        .nets
        .each_ref()
        .map(|net| board.net_rules(net).trace_width.max(pair.width_um));
    let end_accesses = |end: &PairEnd| -> Result<Vec<PairPadAccess>> {
        let mut layers = BTreeMap::<_, [Vec<_>; 2]>::new();
        let mut centers_um = [[0; 2]; 2];
        for (leg, name) in [&end.positive, &end.negative].into_iter().enumerate() {
            let pad = board
                .pad(name)
                .map_err(|_| format!("place matched pad {name} before routing the pair"))?;
            let item = copper
                .iter()
                .find(|item| &item.id == name)
                .expect("placed pad is a copper item");
            centers_um[leg] = std::array::from_fn(|axis| (pad.a[axis] + pad.b[axis]) / 2);
            for (point, layer) in
                pad_access(pad, item, widths[leg], board.inner_copper_layers.len())
            {
                layers.entry(layer).or_default()[leg].push(point);
            }
        }
        Ok(layers
            .into_iter()
            .filter_map(|(layer, points_um)| {
                points_um
                    .iter()
                    .all(|points| !points.is_empty())
                    .then_some(PairPadAccess {
                        layer,
                        points_um,
                        centers_um,
                    })
            })
            .collect())
    };
    Ok([
        end_accesses(&terminals.start)?,
        end_accesses(&terminals.goal)?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};
    use serde_json::json;

    pub(super) fn board() -> Board {
        let edits = json!([
            {"op":"outline","min":[0,0],"max":[30,20]},
            {"op":"footprint","id":"EDGE","revision":1,"description":"Pair terminal","source":"test",
                "pads":{"P":{"at":[0,0],"diameter":0.6},"N":{"at":[0,1],"diameter":0.6}}},
            {"op":"place","id":"J1","part":"EDGE","library_revision":1,"at":[4,4],"rotation":0,"side":"top"},
            {"op":"place","id":"J2","part":"EDGE","library_revision":1,"at":[24,4],"rotation":0,"side":"top"},
            {"op":"connect","net":"DP","pads":["J1.P","J2.P"]},
            {"op":"connect","net":"DM","pads":["J1.N","J2.N"]},
            {"op":"differential_pair","id":"BUS","nets":["DP","DM"],"width_mm":0.25,"spacing_mm":0.25,
                "terminals":{"start":{"positive":"J1.P","negative":"J1.N"},
                             "goal":{"positive":"J2.P","negative":"J2.N"}}}
        ]);
        let mut board = Board::default();
        for change in serde_json::from_value::<Vec<Edit>>(edits).unwrap() {
            edit(&mut board, change, crate::parts::get).unwrap();
        }
        board
    }

    #[test]
    fn paired_access_uses_existing_pad_access_and_preserves_each_polarity() {
        let board = board();
        let ends = pair_pad_accesses(&board, &board.differential_pairs["BUS"]).unwrap();
        for (x, layers) in [4000, 24000].into_iter().zip(ends) {
            assert_eq!(
                layers,
                [PairPadAccess {
                    layer: CopperLayer::Top,
                    points_um: [vec![[x, 4000]], vec![[x, 5000]]],
                    centers_um: [[x, 4000], [x, 5000]],
                }]
            );
        }
        assert!(board.tracks.is_empty());
    }
}
