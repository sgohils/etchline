//! Review requirements for common fabrication workflows.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workflow {
    BareBoard,
    AssembledBoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewPolicy {
    pub workflow: Workflow,
    pub required_outputs: &'static [&'static str],
}

impl Workflow {
    pub fn review_policy(self) -> ReviewPolicy {
        let required_outputs = match self {
            Self::BareBoard => &[
                "copper-top.gbr",
                "copper-bottom.gbr",
                "mask-top.gbr",
                "mask-bottom.gbr",
                "outline.gbr",
                "plated.drl",
                "non-plated.drl",
            ][..],
            Self::AssembledBoard => &[
                "copper-top.gbr",
                "copper-bottom.gbr",
                "mask-top.gbr",
                "mask-bottom.gbr",
                "outline.gbr",
                "plated.drl",
                "non-plated.drl",
                "bom.csv",
                "placement.csv",
            ][..],
        };
        ReviewPolicy {
            workflow: self,
            required_outputs,
        }
    }
}
