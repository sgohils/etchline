use serde::{Serialize, Serializer};
use std::fmt::{self, Display};
use std::path::PathBuf;

pub(crate) mod tool_codes {
    macro_rules! declare {
        ($($name:ident = $value:literal),+ $(,)?) => {
            $(pub(crate) const $name: &str = $value;)+
            pub(crate) const ALL: &[&str] = &[$($name),+];
        };
    }

    declare! {
        ANNOTATION_CONFLICT = "annotation_conflict",
        IMPORT_BLOCKED = "import_blocked",
        INVALID_ARGUMENTS = "invalid_arguments",
        INVALID_BATCH = "invalid_batch",
        INVALID_EDIT = "invalid_edit",
        INVALID_IMPORT = "invalid_import",
        INVALID_ROUTE = "invalid_route",
        MISSING_ARTIFACT = "missing_artifact",
        OUTPUT_FILE = "output_file",
        PUBLICATION_CONFLICT = "publication_conflict",
        PUBLICATION_VERIFICATION = "publication_verification",
        STALE_CURSOR = "stale_cursor",
        STALE_FINGERPRINT = "stale_fingerprint",
        STALE_REVISION = "stale_revision",
    }

    pub(crate) fn recovery(code: &str) -> Option<&'static str> {
        Some(match code {
            ANNOTATION_CONFLICT => "refresh_annotation",
            STALE_REVISION => "refresh_revision",
            INVALID_ARGUMENTS | INVALID_BATCH | INVALID_EDIT | INVALID_IMPORT | INVALID_ROUTE => {
                "correct_input"
            }
            MISSING_ARTIFACT => "provide_artifact",
            STALE_CURSOR => "restart_inspection",
            STALE_FINGERPRINT => "repeat_preview",
            IMPORT_BLOCKED => "review_report",
            OUTPUT_FILE => "choose_writable_output",
            PUBLICATION_CONFLICT => "choose_fresh_destination",
            PUBLICATION_VERIFICATION => "regenerate_export",
            _ => return None,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct CallError {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) edit_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) current_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) expected_revision: Option<u64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_report"
    )]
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
            paths: Vec::new(),
            edit_index: None,
            current_revision: None,
            expected_revision: None,
            report: None,
            details: None,
        }
    }

    pub(crate) fn code(&self) -> &'static str {
        self.code
    }

    pub(crate) fn recovery(&self) -> Option<&'static str> {
        tool_codes::recovery(self.code)
    }

    pub fn at(mut self, field: &'static str) -> Self {
        self.field = Some(field);
        self
    }

    pub(crate) fn stale_revision(expected: u64, current: u64) -> Self {
        let mut error = Self::new(
            tool_codes::STALE_REVISION,
            "Retry with the current revision.",
        )
        .at("revision")
        .at_revision(current);
        error.expected_revision = Some(expected);
        error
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

fn serialize_report<S: Serializer>(
    report: &Option<PathBuf>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    report
        .as_deref()
        .map(crate::native_path::encode)
        .serialize(serializer)
}
