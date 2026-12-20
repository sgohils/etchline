use crate::library::{Part, Verification};
use crate::model::Footprint;
use serde_json::{Value, json};

pub(super) fn add_to(reply: &mut Value, footprint: &Footprint, part: Option<&Part>) {
    let (kind, pin_reference, land_reference) = match part {
        Some(part) => match part.metadata.verification {
            Verification::SourceChecked => (
                "sourced_revision",
                part.metadata
                    .sources
                    .first()
                    .map(|source| source.document.as_str()),
                Some(footprint.source.as_str()),
            ),
            Verification::Unverified => (
                "unverified_revision",
                part.metadata
                    .sources
                    .first()
                    .map(|source| source.document.as_str()),
                Some(footprint.source.as_str()),
            ),
        },
        None if footprint.revision == 1 => match footprint.id.as_str() {
            "FT232RL" => ("sourced_revision", Some(super::FTDI), Some(super::FTDI)),
            "LED-5MM" => ("sourced_revision", Some(super::LED), Some(super::LED)),
            id if super::sourced::spec(id).is_some() => {
                let spec = super::sourced::spec(id).expect("known sourced part");
                (
                    "sourced_revision",
                    Some(spec.source),
                    Some(spec.land_reference),
                )
            }
            id if super::BUILTINS.contains(&id) => (
                "nominal_pattern",
                Some("Etchline built-in symbol definition"),
                Some(footprint.source.as_str()),
            ),
            _ => ("project_definition", None, Some(footprint.source.as_str())),
        },
        None => ("project_definition", None, Some(footprint.source.as_str())),
    };
    reply["evidence_kind"] = json!(kind);
    reply["evidence"] = json!({"pin_reference":pin_reference,"land_reference":land_reference});
}
