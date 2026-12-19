use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    #[default]
    Etchline,
    JlcpcbStandard,
    PcbwayStandard,
    OshparkTwoLayer,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Rules {
    pub minimum_trace_width_um: i32,
    pub minimum_trace_spacing_um: i32,
    pub minimum_drill_um: i32,
    pub minimum_annular_ring_um: i32,
    pub minimum_copper_edge_clearance_um: Option<i32>,
}

impl Preset {
    pub fn sources(self) -> &'static [&'static str] {
        match self {
            Self::Etchline => &[],
            Self::JlcpcbStandard => &["https://jlcpcb.com/capabilities/pcb-ca-"],
            Self::PcbwayStandard => &["https://www.pcbway.com/capabilities.html"],
            Self::OshparkTwoLayer => &[
                "https://docs.oshpark.com/services/two-layer/",
                "https://docs.oshpark.com/submitting-orders/drill-specs/",
            ],
        }
    }

    pub fn rules(self) -> Rules {
        match self {
            Self::Etchline => Rules {
                minimum_trace_width_um: 150,
                minimum_trace_spacing_um: 250,
                minimum_drill_um: 250,
                minimum_annular_ring_um: 125,
                minimum_copper_edge_clearance_um: Some(250),
            },
            Self::JlcpcbStandard => Rules {
                minimum_trace_width_um: 127,
                minimum_trace_spacing_um: 127,
                minimum_drill_um: 150,
                minimum_annular_ring_um: 130,
                minimum_copper_edge_clearance_um: Some(200),
            },
            Self::PcbwayStandard => Rules {
                minimum_trace_width_um: 100,
                minimum_trace_spacing_um: 100,
                minimum_drill_um: 150,
                minimum_annular_ring_um: 150,
                minimum_copper_edge_clearance_um: None,
            },
            Self::OshparkTwoLayer => Rules {
                minimum_trace_width_um: 153,
                minimum_trace_spacing_um: 153,
                minimum_drill_um: 254,
                minimum_annular_ring_um: 127,
                minimum_copper_edge_clearance_um: Some(381),
            },
        }
    }

    pub fn report(self, revision: u64) -> Value {
        json!({
            "revision":revision,
            "preset":self,
            "informational":true,
            "rules_um":self.rules(),
            "sources":self.sources(),
            "limitations":[
                "Preset values cover only listed dimensions.",
                "Check selected vendor process, stackup, board thickness, and order options before fabrication.",
                "This report does not certify manufacturability."
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_report_only_published_dimensions_and_sources() {
        let report = Preset::JlcpcbStandard.report(4);
        assert_eq!(report["revision"], 4);
        assert_eq!(report["informational"], true);
        assert_eq!(report["rules_um"]["minimum_trace_width_um"], 127);
        assert_eq!(report["rules_um"]["minimum_drill_um"], 150);
        assert_eq!(report["sources"].as_array().unwrap().len(), 1);
        assert_eq!(
            Preset::PcbwayStandard
                .rules()
                .minimum_copper_edge_clearance_um,
            None
        );
        assert_eq!(
            Preset::OshparkTwoLayer.rules().minimum_trace_spacing_um,
            153
        );
    }

    #[test]
    fn default_profile_remains_absent_from_legacy_board_serialization() {
        let board = crate::model::Board::default();
        let value = serde_json::to_value(&board).unwrap();
        assert!(value.get("dfm_preset").is_none());
        assert_eq!(
            serde_json::from_value::<crate::model::Board>(value).unwrap(),
            board
        );
    }
}
