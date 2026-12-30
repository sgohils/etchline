use crate::model::{Board, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectReads {
    ids: Vec<String>,
    maximum_reads: usize,
}

impl ObjectReads {
    pub(crate) fn evaluate(&self, board: &Board, revision: u64) -> Result<Value> {
        if !(1..=4096).contains(&self.ids.len()) || !(1..=4096).contains(&self.maximum_reads) {
            return Err("scale object read qualification requires 1 to 4096 IDs and a positive bounded budget".into());
        }
        let mut reads = 0;
        for id in &self.ids {
            board
                .components
                .get(id)
                .ok_or_else(|| format!("unknown scale component {id:?}"))?;
            reads += 1;
            if reads > self.maximum_reads {
                break;
            }
        }
        Ok(
            json!({"revision":revision,"requested":self.ids.len(),"object_reads":reads,
            "maximum_reads":self.maximum_reads,"passed":reads<=self.maximum_reads}),
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HistoryReplay {
    pub(crate) maximum_revision_records: usize,
    pub(crate) maximum_object_records: usize,
}
