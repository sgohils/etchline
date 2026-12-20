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
    pub(super) fn stale_issues(
        &self,
        board: &Board,
        id: &str,
        nets: &[String; 2],
    ) -> Vec<crate::geometry::Issue> {
        let issue = |net: Option<String>, pad: Option<&str>, reason| crate::geometry::Issue {
            code: "differential_pair_terminal_stale",
            net,
            items: std::iter::once(format!("pair/{id}"))
                .chain(pad.map(str::to_owned))
                .collect(),
            at_um: None,
            side: None,
            layer: None,
            reason: Some(reason),
            actual_um: None,
            limit_um: None,
        };
        if board.same_electrical_net(&nets[0], &nets[1]) {
            return vec![issue(None, None, "resolved_nets_merge")];
        }
        let members = nets.each_ref().map(|net| board.resolved_net_endpoints(net));
        let mut issues = Vec::new();
        for pair in [&self.start, &self.goal] {
            for (leg, pad) in [&pair.positive, &pair.negative].into_iter().enumerate() {
                let reason = if board.require_endpoint(pad, crate::parts::get).is_err() {
                    "missing_pad"
                } else if members[leg].contains(pad) {
                    continue;
                } else if board.nets.values().any(|endpoints| endpoints.contains(pad)) {
                    "reassigned_pad"
                } else {
                    "unassigned_pad"
                };
                issues.push(issue(Some(nets[leg].clone()), Some(pad), reason));
            }
        }
        issues
    }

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

    pub fn validate(&self, board: &Board, nets: &[String; 2]) -> Result<()> {
        self.validate_membership(board, nets)?;
        for (leg, (start, goal)) in [
            (&self.start.positive, &self.goal.positive),
            (&self.start.negative, &self.goal.negative),
        ]
        .into_iter()
        .enumerate()
        {
            if start == goal {
                return Err(format!("pair pad {start} is assigned to both start and goal").into());
            }
            let members = board.resolved_net_endpoints(&nets[leg]);
            if members.len() != 2 {
                let unmatched = members
                    .iter()
                    .filter(|pad| *pad != start && *pad != goal)
                    .cloned()
                    .collect::<Vec<_>>();
                return Err(format!(
                    "pair net {} requires two terminals; unmatched pads [{}]",
                    nets[leg],
                    unmatched.join(", ")
                )
                .into());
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

    #[test]
    fn matched_terminals_reject_duplicate_pads_and_unmatched_branches() {
        let mut board = board();
        let nets = ["DP".into(), "DM".into()];
        let mut mapping = terminals();
        mapping.validate(&board, &nets).unwrap();

        mapping.goal.positive = mapping.start.positive.clone();
        let error = mapping.validate(&board, &nets).unwrap_err();
        assert!(
            error.to_string().contains("C1.1 is assigned to both"),
            "{error}"
        );

        for change in [
            json!({"op":"add_component","id":"C3","part":"C-0805","library_revision":1}),
            json!({"op":"connect_pins","net":"DP_ALIAS","pins":["C3.1"]}),
        ] {
            edit(
                &mut board,
                serde_json::from_value(change).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        let error = terminals().validate(&board, &nets).unwrap_err();
        assert!(
            error.to_string().contains("unmatched pads [C3.1]"),
            "{error}"
        );
    }

    #[test]
    fn stale_diagnostics_distinguish_missing_pads_from_alias_changes() {
        let mut board = board();
        let nets = ["DP".into(), "DM".into()];
        assert!(terminals().stale_issues(&board, "USB", &nets).is_empty());
        let change = serde_json::from_value(json!({
            "op":"unbind_schematic_port","child_sheet":"child","port_name":"DATA"
        }))
        .unwrap();
        edit(&mut board, change, crate::parts::get).unwrap();
        let issues = terminals().stale_issues(&board, "USB", &nets);
        assert_eq!(issues[0].items, ["pair/USB", "C2.1"]);
        assert_eq!(issues[0].reason, Some("reassigned_pad"));
        board.unplaced.remove("C2");
        let issues = terminals().stale_issues(&board, "USB", &nets);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].items, ["pair/USB", "C2.1"]);
        assert_eq!(issues[0].reason, Some("missing_pad"));
        assert_eq!(issues[1].items, ["pair/USB", "C2.2"]);
        assert_eq!(issues[1].reason, Some("missing_pad"));
    }
}
