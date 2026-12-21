use serde::Serialize;
use std::fmt::{self, Display};
use std::path::PathBuf;

#[derive(Debug, Serialize)]
pub struct CallError {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) edit_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) current_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) report: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) details: Option<serde_json::Value>,
}

impl CallError {
    pub fn new(code: &'static str, message: impl Display) -> Self {
        let mut message = message.to_string();
        if let Some((end, _)) = message.char_indices().nth(240) {
            message.truncate(end);
            message.push('…');
        }
        Self {
            code,
            message,
            field: None,
            path: None,
            edit_index: None,
            current_revision: None,
            expected_revision: None,
            report: None,
            details: None,
        }
    }

    pub fn at(mut self, field: &'static str) -> Self {
        self.field = Some(field);
        self
    }

    pub(crate) fn at_revision(mut self, revision: u64) -> Self {
        self.current_revision = Some(revision);
        self
    }
}

impl Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&serde_json::to_string(self).map_err(|_| fmt::Error)?)
    }
}

impl std::error::Error for CallError {}
