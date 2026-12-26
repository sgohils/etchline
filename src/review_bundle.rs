//! Board-local approval profiles for external review drawings.

use crate::model::{Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReviewBundle {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    profiles: BTreeMap<String, DisclosureProfile>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pseudonym_maps: BTreeMap<String, PseudonymMap>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    disclosure_audits: BTreeMap<String, DisclosureAudit>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    attachment_redactions: BTreeMap<String, AttachmentRedaction>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    returned_comments: BTreeMap<String, ReturnedComment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DisclosureProfile {
    recipient: String,
    approved_layers: BTreeSet<String>,
}

impl DisclosureProfile {
    fn validate(&self, board: &Board) -> Result<()> {
        id(&self.recipient)?;
        if self.approved_layers.is_empty() {
            return Err(
                "a disclosure profile requires at least one approved copper drawing layer".into(),
            );
        }
        for layer in &self.approved_layers {
            if !board
                .copper_layer_names()
                .any(|available| available == layer)
            {
                return Err(format!("unknown approved copper layer {layer:?}").into());
            }
        }
        Ok(())
    }
}

impl ReviewBundle {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_profiles()
            && !self.has_pseudonym_maps()
            && !self.has_attachment_redactions()
            && !self.has_return_maps()
            && !self.has_disclosure_audits()
    }

    pub(crate) fn pseudonym_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let map = self
            .pseudonym_maps
            .get(name)
            .ok_or_else(|| format!("unknown review pseudonym map {name:?}"))?;
        let (drawings, _) = self.drawing_bundle(board, revision, &map.profile_id)?;
        Ok(serde_json::json!({
            "revision":revision,"map_id":name,"profile_id":map.profile_id,
            "drawings":drawings["drawings"],"outcome":"drawing_aliases_resolved",
        }))
    }

    pub(crate) fn drawing_bundle(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<(serde_json::Value, BTreeMap<String, String>)> {
        let profile = self
            .profiles
            .get(name)
            .ok_or_else(|| format!("unknown selective disclosure profile {name:?}"))?;
        let items = crate::geometry::items(board);
        let fills = crate::pour::FillSnapshot::evaluate(board, &items);
        let frame = crate::fab::Frame::new(board.outline);
        let count = board.copper_layer_names().count();
        let map = self
            .pseudonym_maps
            .values()
            .find(|map| map.profile_id == name);
        let net_names = board.resolved_net_names();
        let mut drawings = Vec::new();
        let mut files = BTreeMap::new();
        for (index, layer_name) in board.copper_layer_names().enumerate() {
            if !profile.approved_layers.contains(layer_name) {
                continue;
            }
            let ordinal = index + 1;
            let layer = crate::geometry::CopperLayer::at(index, count);
            let file = format!("drawing-L{ordinal}.gbr");
            let mut drawing = crate::fab::gerber::copper_layer(
                board,
                &items,
                frame,
                layer,
                ordinal,
                fills.on_copper_layer(layer),
            )?;
            let mut entry = serde_json::json!({"layer":layer_name,"file":file});
            if let Some(map) = map {
                let aliases: BTreeSet<_> = map
                    .aliases
                    .iter()
                    .filter_map(|(net, alias)| {
                        let identity = net_names.get(net).unwrap_or(net);
                        items
                            .iter()
                            .any(|item| {
                                item.net_identity.as_ref() == Some(identity)
                                    && item.copper_on_layer(layer).is_some()
                            })
                            .then_some(alias)
                    })
                    .collect();
                let mut comments = String::new();
                for alias in &aliases {
                    use std::fmt::Write as _;
                    writeln!(comments, "G04 NET-ALIAS {alias}*")?;
                }
                let end = drawing
                    .strip_suffix("M02*\n")
                    .ok_or("drawing is missing Gerber end marker")?
                    .len();
                drawing.insert_str(end, &comments);
                entry["aliases"] = serde_json::json!(aliases);
            }
            files.insert(file, drawing);
            drawings.push(entry);
        }
        let report = serde_json::json!({
            "revision":revision,"profile_id":name,"recipient":profile.recipient,
            "drawings":drawings,"outcome":"approved_drawings_resolved",
        });
        Ok((report, files))
    }

    pub(crate) fn has_profiles(&self) -> bool {
        !self.profiles.is_empty()
    }

    pub(crate) fn has_pseudonym_maps(&self) -> bool {
        !self.pseudonym_maps.is_empty()
    }

    pub(crate) fn redacted_attachment_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let redaction = self
            .attachment_redactions
            .get(name)
            .ok_or_else(|| format!("unknown attachment redaction {name:?}"))?;
        Ok(serde_json::json!({
            "revision":revision,"redaction_id":name,"public_label":redaction.public_label,
            "outcome":"public_metadata_only",
        }))
    }

    pub(crate) fn has_attachment_redactions(&self) -> bool {
        !self.attachment_redactions.is_empty()
    }

    pub(crate) fn returned_comment_report(&self, revision: u64) -> Result<serde_json::Value> {
        let findings = self.returned_comments.iter().map(|(name,record)| {
            let net = self.returned_alias(name)?;
            Ok(serde_json::json!({
                "record_id":name,"owner_id":record.owner_id,"map_id":record.map_id,
                "alias":record.alias,"comment":record.comment,"affected_net":net,
                "explanation":format!("Alias {:?} from map {:?} refers to board net {net:?}.",record.alias,record.map_id),
            }))
        }).collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"scope":"internal_review","findings":findings}))
    }

    pub(crate) fn returned_alias(&self, name: &str) -> Result<&str> {
        let comment = self
            .returned_comments
            .get(name)
            .ok_or_else(|| format!("unknown returned review comment {name:?}"))?;
        let map = self.pseudonym_maps.get(&comment.map_id).ok_or_else(|| {
            format!(
                "unknown returned-comment pseudonym map {:?}",
                comment.map_id
            )
        })?;
        map.aliases
            .iter()
            .find_map(|(net, alias)| (alias == &comment.alias).then_some(net.as_str()))
            .ok_or_else(|| {
                format!(
                    "returned alias {:?} is missing from map {:?}",
                    comment.alias, comment.map_id
                )
                .into()
            })
    }

    pub(crate) fn has_return_maps(&self) -> bool {
        !self.returned_comments.is_empty()
    }

    pub(crate) fn disclosure_audit_report(
        &self,
        board: &Board,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let audit = self
            .disclosure_audits
            .get(name)
            .ok_or_else(|| format!("unknown disclosure audit {name:?}"))?;
        let (_, files) = self.drawing_bundle(board, revision, &audit.profile_id)?;
        let expected: BTreeSet<_> = files.keys().collect();
        let mut observed = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for member in &audit.observed_members {
            if !observed.insert(member) {
                duplicates.insert(member);
            }
        }
        let unexpected: Vec<_> = observed.difference(&expected).collect();
        let missing: Vec<_> = expected.difference(&observed).collect();
        let blocked = !(unexpected.is_empty() && missing.is_empty() && duplicates.is_empty());
        Ok(serde_json::json!({
            "revision":revision,"audit_id":name,"inputs":audit,"expected_members":expected,
            "unexpected_members":unexpected,"missing_members":missing,"duplicate_members":duplicates,
            "outcome":if blocked { "distribution_blocked" } else { "matches_approved_drawings" },
        }))
    }

    pub(crate) fn has_disclosure_audits(&self) -> bool {
        !self.disclosure_audits.is_empty()
    }

    pub(crate) fn validate(&self, board: &Board) -> Result<()> {
        for (name, map) in &self.pseudonym_maps {
            id(name)?;
            map.validate(board, name)?;
        }
        for (name, record) in &self.returned_comments {
            id(name)?;
            record.validate(self)?;
        }
        for (name, redaction) in &self.attachment_redactions {
            id(name)?;
            redaction.validate()?;
        }
        for (name, audit) in &self.disclosure_audits {
            id(name)?;
            audit.validate(self)?;
        }
        for (name, record) in &self.profiles {
            id(name)?;
            record.validate(board)?;
        }
        Ok(())
    }
}

/// Record the approved drawing layers for a review recipient.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDisclosureProfile {
    id: String,
    record: DisclosureProfile,
}

impl SetDisclosureProfile {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(board)?;
        board.review_bundle.profiles.insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PseudonymMap {
    profile_id: String,
    aliases: BTreeMap<String, String>,
}

impl PseudonymMap {
    fn validate(&self, board: &Board, name: &str) -> Result<()> {
        let bundle = &board.review_bundle;
        if !bundle.profiles.contains_key(&self.profile_id) {
            return Err(
                format!("unknown pseudonym disclosure profile {:?}", self.profile_id).into(),
            );
        }
        if bundle
            .pseudonym_maps
            .iter()
            .any(|(id, map)| id != name && map.profile_id == self.profile_id)
        {
            return Err("each disclosure profile may have only one pseudonym map".into());
        }
        if !(1..=1000).contains(&self.aliases.len()) {
            return Err("a pseudonym map requires 1 to 1000 net aliases".into());
        }
        let net_names = board.resolved_net_names();
        let mut seen_aliases = BTreeSet::new();
        let mut seen_nets = BTreeSet::new();
        for (net, alias) in &self.aliases {
            board.require_net(net)?;
            id(alias)?;
            if !seen_aliases.insert(alias) || !seen_nets.insert(net_names.get(net).unwrap_or(net)) {
                return Err("each pseudonym and resolved net must be unique in a profile".into());
            }
        }
        Ok(())
    }
}

/// Record a profile-specific alias for each nominated electrical net.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReviewPseudonyms {
    id: String,
    map: PseudonymMap,
}

impl SetReviewPseudonyms {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.map.validate(board, &self.id)?;
        board.review_bundle.pseudonym_maps.insert(self.id, self.map);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttachmentRedaction {
    owner: String,
    public_label: String,
    private_model_path: String,
}

impl AttachmentRedaction {
    fn validate(&self) -> Result<()> {
        id(&self.owner)?;
        id(&self.public_label)?;
        if !(1..=512).contains(&self.private_model_path.len())
            || self.private_model_path.chars().any(char::is_control)
        {
            return Err("private model path must contain 1 to 512 printable bytes".into());
        }
        Ok(())
    }
}

/// Record the public label and private source path of an attachment.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAttachmentRedaction {
    id: String,
    redaction: AttachmentRedaction,
}

impl SetAttachmentRedaction {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.redaction.validate()?;
        board
            .review_bundle
            .attachment_redactions
            .insert(self.id, self.redaction);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReturnedComment {
    map_id: String,
    owner_id: String,
    alias: String,
    comment: String,
}

impl ReturnedComment {
    fn validate(&self, bundle: &ReviewBundle) -> Result<()> {
        id(&self.owner_id)?;
        id(&self.alias)?;
        if !bundle.pseudonym_maps.contains_key(&self.map_id) {
            return Err(format!("unknown returned-comment pseudonym map {:?}", self.map_id).into());
        }
        if !(1..=2000).contains(&self.comment.len()) || self.comment.chars().any(char::is_control) {
            return Err("returned comment must contain 1 to 2000 printable bytes".into());
        }
        Ok(())
    }
}

/// Record an offline review comment and the exact map used by its author.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetReturnedReviewComment {
    id: String,
    record: ReturnedComment,
}

impl SetReturnedReviewComment {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.record.validate(&board.review_bundle)?;
        board
            .review_bundle
            .returned_comments
            .insert(self.id, self.record);
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DisclosureAudit {
    profile_id: String,
    observed_members: Vec<String>,
}

impl DisclosureAudit {
    fn validate(&self, bundle: &ReviewBundle) -> Result<()> {
        if !bundle.profiles.contains_key(&self.profile_id) {
            return Err(format!("unknown audit disclosure profile {:?}", self.profile_id).into());
        }
        if self.observed_members.len() > 1000 {
            return Err("disclosure audit accepts at most 1000 reported archive members".into());
        }
        for member in &self.observed_members {
            if !(1..=512).contains(&member.len()) || member.chars().any(char::is_control) {
                return Err(
                    "disclosure audit member names must contain 1 to 512 printable bytes".into(),
                );
            }
        }
        Ok(())
    }
}

/// Record observed archive member names for a local disclosure audit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDisclosureAudit {
    id: String,
    audit: DisclosureAudit,
}

impl SetDisclosureAudit {
    pub(crate) fn put(self, board: &mut Board) -> Result<()> {
        id(&self.id)?;
        self.audit.validate(&board.review_bundle)?;
        board
            .review_bundle
            .disclosure_audits
            .insert(self.id, self.audit);
        Ok(())
    }
}
