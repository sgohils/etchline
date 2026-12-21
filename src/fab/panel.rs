use crate::model::{Board, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    rows: u16,
    columns: u16,
}

impl Input {
    fn copy_count(&self) -> Result<usize> {
        const MAX_COPIES: usize = 100;
        let count = usize::from(self.rows)
            .checked_mul(usize::from(self.columns))
            .ok_or("panel copy count overflows")?;
        if !(1..=32).contains(&self.rows) || !(1..=32).contains(&self.columns) || count > MAX_COPIES
        {
            return Err("panel rows and columns must be 1 to 32 with at most 100 copies".into());
        }
        Ok(count)
    }

    pub(crate) fn inspect(&self, revision: u64, _board: &Board) -> Result<Value> {
        Ok(
            json!({"revision":revision,"rows":self.rows,"columns":self.columns,"copy_count":self.copy_count()?}),
        )
    }
}
