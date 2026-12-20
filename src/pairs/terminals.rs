use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PairEnd {
    pub positive: String,
    pub negative: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PairTerminals {
    pub start: PairEnd,
    pub goal: PairEnd,
}

impl PairTerminals {
    pub fn validate_membership(&self, board: &Board, nets: &[String; 2]) -> Result<()> {
        for net in nets {
            board.require_net(net)?;
        }
        if board.same_electrical_net(&nets[0], &nets[1]) {
            return Err("matched differential pair nets resolve to the same net".into());
        }
        let members = nets.each_ref().map(|net| board.resolved_net_endpoints(net));
        for (end, pair) in [("start", &self.start), ("goal", &self.goal)] {
            for (leg, (polarity, pad)) in
                [("positive", &pair.positive), ("negative", &pair.negative)]
                    .into_iter()
                    .enumerate()
            {
                if !members[leg].contains(pad) {
                    return Err(format!(
                        "pair {end} {polarity} pad {pad} does not belong to resolved net {}",
                        nets[leg]
                    )
                    .into());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Edit, edit};
    use serde_json::json;

    pub(super) fn board() -> Board {
        let mut board = Board::default();
        let edits = json!([
            {"op":"add_component","id":"C1","part":"C-0805","library_revision":1},
            {"op":"add_component","id":"C2","part":"C-0805","library_revision":1},
            {"op":"connect_pins","net":"DP","pins":["C1.1"]},
            {"op":"connect_pins","net":"DP_ALIAS","pins":["C2.1"]},
            {"op":"connect_pins","net":"DM","pins":["C1.2","C2.2"]},
            {"op":"add_schematic_sheet","id":"child","name":"Child"},
            {"op":"schematic_port","sheet":"root","name":"DATA","net":"DP","direction":"output"},
            {"op":"schematic_port","sheet":"child","name":"DATA","net":"DP_ALIAS","direction":"input"},
            {"op":"bind_schematic_port","child_sheet":"child","port_name":"DATA"}
        ]);
        for change in serde_json::from_value::<Vec<Edit>>(edits).unwrap() {
            edit(&mut board, change, crate::parts::get).unwrap();
        }
        board
    }

    pub(super) fn terminals() -> PairTerminals {
        PairTerminals {
            start: PairEnd {
                positive: "C1.1".into(),
                negative: "C1.2".into(),
            },
            goal: PairEnd {
                positive: "C2.1".into(),
                negative: "C2.2".into(),
            },
        }
    }

    #[test]
    fn matched_terminal_polarity_uses_resolved_schematic_nets() {
        let board = board();
        let nets = ["DP".into(), "DM".into()];
        let mut binding = terminals();
        binding.validate_membership(&board, &nets).unwrap();
        std::mem::swap(&mut binding.goal.positive, &mut binding.goal.negative);
        let error = binding.validate_membership(&board, &nets).unwrap_err();
        assert!(
            error.to_string().contains("goal positive pad C2.2"),
            "{error}"
        );
        let error = terminals()
            .validate_membership(&board, &["DP".into(), "DP_ALIAS".into()])
            .unwrap_err();
        assert!(error.to_string().contains("same net"), "{error}");
    }
}
