use crate::error::CallError;
use crate::model::{BOARD_THICKNESS_UM_RANGE, Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

mod ancestry;

pub(crate) use ancestry::audit_reader;

const TWO_LAYER_FORMAT: u32 = 1;
const MULTILAYER_FORMAT: u32 = 2;
const NATIVE_ARC_TRACK_FORMAT: u32 = 3;
const INNER_COPPER_POUR_FORMAT: u32 = 4;
const POLYGONAL_POUR_CUTOUT_FORMAT: u32 = 5;
const PASTE_APERTURE_WEB_FORMAT: u32 = 6;
const HIERARCHICAL_NET_BINDING_FORMAT: u32 = 7;
const SCOPED_KEEPOUT_FORMAT: u32 = 8;

fn format_features(board: &Board) -> [(u32, &'static str, bool); 7] {
    let mut pours = board.pour.iter().chain(board.pours.values());
    [
        (
            MULTILAYER_FORMAT,
            "inner_copper_layers",
            !board.inner_copper_layers.is_empty(),
        ),
        (
            NATIVE_ARC_TRACK_FORMAT,
            "native_arc_tracks",
            board.tracks.values().any(|track| track.arc.is_some()),
        ),
        (
            INNER_COPPER_POUR_FORMAT,
            "inner_layer_pours",
            pours.clone().any(|pour| pour.inner_layer_name.is_some()),
        ),
        (
            POLYGONAL_POUR_CUTOUT_FORMAT,
            "pour_cutouts",
            pours.any(|pour| !pour.cutouts.is_empty()),
        ),
        (
            PASTE_APERTURE_WEB_FORMAT,
            "minimum_paste_web",
            board.dfm_rules.minimum_paste_web_um.is_some(),
        ),
        (
            HIERARCHICAL_NET_BINDING_FORMAT,
            "hierarchical_net_bindings",
            board.schematic.has_bindings(),
        ),
        (
            SCOPED_KEEPOUT_FORMAT,
            "scoped_keepouts",
            board
                .keepouts
                .values()
                .any(|keepout| !keepout.restrictions().is_default()),
        ),
    ]
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Revision {
    parent: Option<u64>,
    board: Board,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Project {
    format: u32,
    head: u64,
    revisions: Vec<Revision>,
    checkpoints: BTreeMap<String, u64>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            format: TWO_LAYER_FORMAT,
            head: 0,
            revisions: vec![Revision {
                parent: None,
                board: Board::default(),
            }],
            checkpoints: BTreeMap::new(),
        }
    }
}

impl Project {
    pub fn head(&self) -> u64 {
        self.head
    }

    pub fn board(&self, revision: u64) -> Result<&Board> {
        Ok(&self.entry(revision)?.board)
    }

    fn entry(&self, revision: u64) -> Result<&Revision> {
        usize::try_from(revision)
            .ok()
            .and_then(|index| self.revisions.get(index))
            .ok_or_else(|| format!("unknown revision {revision}").into())
    }

    pub fn check_head(&self, expected: u64) -> Result<()> {
        if expected != self.head {
            let mut error = CallError::new("stale_revision", "Retry with the current revision.")
                .at("revision")
                .at_revision(self.head);
            error.expected_revision = Some(expected);
            return Err(error.into());
        }
        Ok(())
    }

    pub fn apply<T>(
        &mut self,
        expected: u64,
        change: impl FnOnce(&mut Board) -> Result<T>,
    ) -> Result<T> {
        self.check_head(expected)?;
        let mut board = self.board(self.head)?.clone();
        let result = change(&mut board)?;
        board.schematic.validate(&board)?;
        self.append(board, Some(self.head));
        Ok(result)
    }

    fn append(&mut self, board: Board, parent: Option<u64>) {
        for (format, _, enabled) in format_features(&board) {
            if enabled {
                self.format = self.format.max(format);
            }
        }
        self.head = self.revisions.len() as u64;
        self.revisions.push(Revision { parent, board });
    }

    pub fn checkpoint(&mut self, expected: u64, name: String) -> Result<()> {
        self.check_head(expected)?;
        id(&name)?;
        self.checkpoints.insert(name, self.head);
        Ok(())
    }

    pub fn restore(&mut self, expected: u64, name: &str) -> Result<()> {
        self.check_head(expected)?;
        let revision = *self.checkpoints.get(name).ok_or("unknown checkpoint")?;
        self.append(self.board(revision)?.clone(), Some(self.head));
        Ok(())
    }

    pub fn undo(&mut self, expected: u64) -> Result<()> {
        self.check_head(expected)?;
        let target = self.entry(self.head)?.parent.ok_or("nothing to undo")?;
        let entry = self.entry(target)?;
        self.append(entry.board.clone(), entry.parent);
        Ok(())
    }

    pub fn checkpoints(&self) -> &BTreeMap<String, u64> {
        &self.checkpoints
    }

    pub(crate) fn history_report(&self) -> serde_json::Value {
        use serde_json::json;
        let mut children = vec![Vec::new(); self.revisions.len()];
        for (revision, entry) in self.revisions.iter().enumerate() {
            if let Some(parent) = entry.parent {
                children[parent as usize].push(revision);
            }
        }
        let revisions: Vec<_> = self.revisions.iter().zip(children).enumerate()
            .map(|(revision, (entry, children))| {
                json!({"revision": revision, "parent": entry.parent, "children": children})
            })
            .collect();
        json!({
            "revision": self.head,
            "revisions": revisions,
            "checkpoints": self.checkpoints,
        })
    }

    pub fn selected(&self, revision: u64) -> Result<Self> {
        self.entry(revision)?;
        let mut selected = self.clone();
        selected.head = revision;
        selected.revisions.truncate(revision as usize + 1);
        selected.checkpoints.retain(|_, saved| *saved <= revision);
        selected.format = selected
            .format_requirements()
            .last_key_value()
            .map_or(TWO_LAYER_FORMAT, |(format, _)| *format);
        Ok(selected)
    }

    fn format_requirements(&self) -> BTreeMap<u32, (&'static str, usize)> {
        let mut required = BTreeMap::new();
        for (revision, entry) in self.revisions.iter().enumerate() {
            for (format, feature, enabled) in format_features(&entry.board) {
                if enabled {
                    required.entry(format).or_insert((feature, revision));
                }
            }
        }
        required
    }

    pub(crate) fn format_report(&self) -> serde_json::Value {
        use serde_json::json;
        let required = self.format_requirements();
        let minimum_format = required
            .last_key_value()
            .map_or(TWO_LAYER_FORMAT, |(format, _)| *format);
        let features: Vec<_> = required
            .into_iter()
            .map(|(format, (feature, first_revision))| {
                json!({"format": format, "feature": feature, "first_revision": first_revision})
            })
            .collect();
        json!({
            "revision": self.head,
            "format": self.format,
            "minimum_format": minimum_format,
            "features": features,
        })
    }

    fn read(path: &Path) -> Result<Self> {
        let mut project: Self = serde_json::from_reader(File::open(path)?)?;
        for entry in &mut project.revisions {
            if entry
                .board
                .pour
                .as_ref()
                .is_some_and(|pour| pour.id.is_some())
            {
                if !entry.board.pours.is_empty() {
                    return Err("saved project mixes legacy and named copper pour storage".into());
                }
                let pour = entry.board.pour.take().expect("checked legacy pour");
                let id = pour.id.clone().expect("checked named pour");
                if entry.board.pours.insert(id.clone(), pour).is_some() {
                    return Err(format!("duplicate migrated copper pour id {id}").into());
                }
            }
        }
        if !matches!(
            project.format,
            TWO_LAYER_FORMAT
                | MULTILAYER_FORMAT
                | NATIVE_ARC_TRACK_FORMAT
                | INNER_COPPER_POUR_FORMAT
                | POLYGONAL_POUR_CUTOUT_FORMAT
                | PASTE_APERTURE_WEB_FORMAT
                | HIERARCHICAL_NET_BINDING_FORMAT
                | SCOPED_KEEPOUT_FORMAT
        ) || project.revisions.len().checked_sub(1).map(|i| i as u64) != Some(project.head)
            || project
                .revisions
                .iter()
                .enumerate()
                .any(|(index, entry)| entry.parent.is_some_and(|p| p >= index as u64))
            || project
                .checkpoints
                .values()
                .any(|revision| *revision > project.head)
        {
            return Err("invalid or unsupported Etchline project".into());
        }
        if project.format < INNER_COPPER_POUR_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| pour.inner_layer_name.is_some())
            })
        {
            return Err("inner-layer copper pours require Etchline project format 4".into());
        }
        if project.format < POLYGONAL_POUR_CUTOUT_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| !pour.cutouts.is_empty())
            })
        {
            return Err("polygonal copper pour cutouts require Etchline project format 5".into());
        }
        if project.format < PASTE_APERTURE_WEB_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dfm_rules.minimum_paste_web_um.is_some())
        {
            return Err("minimum paste aperture web requires Etchline project format 6".into());
        }
        if project.format < HIERARCHICAL_NET_BINDING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_bindings())
        {
            return Err("saved project format does not support hierarchical net bindings".into());
        }
        if project.format < SCOPED_KEEPOUT_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .keepouts
                    .values()
                    .any(|keepout| !keepout.restrictions().is_default())
            })
        {
            return Err("scoped keepout restrictions require Etchline project format 8".into());
        }
        for entry in &project.revisions {
            if project.format < NATIVE_ARC_TRACK_FORMAT
                && entry.board.tracks.values().any(|track| track.arc.is_some())
            {
                return Err(
                    "native circular copper tracks require Etchline project format 3".into(),
                );
            }
            if project.format == TWO_LAYER_FORMAT && !entry.board.inner_copper_layers.is_empty() {
                return Err(
                    "configured inner copper layers require Etchline project format 2".into(),
                );
            }
            if !BOARD_THICKNESS_UM_RANGE.contains(&entry.board.thickness_um()) {
                return Err("invalid board thickness in saved Etchline project".into());
            }
            entry.board.dfm_rules.validate()?;
            entry.board.schematic.validate(&entry.board)?;
            Board::validate_copper_layers(&entry.board.inner_copper_layers)?;
            entry
                .board
                .check_track_layers(&entry.board.inner_copper_layers)?;
            entry
                .board
                .check_via_spans(&entry.board.inner_copper_layers)?;
            entry
                .board
                .check_routing_via_spans(&entry.board.inner_copper_layers)?;
            for component in entry.board.components.values() {
                component.check_rotation()?;
                for pad in component.pads.values() {
                    pad.validate_drill_offset()?;
                    crate::apertures::validate_land_settings(
                        pad.shape.as_ref(),
                        pad.aperture_overrides.over(pad.aperture_defaults),
                        "saved component pad",
                    )?;
                }
                if let Some(local) = &component.local_geometry {
                    for pad in local.pads.values() {
                        pad.validate_drill_offset()?;
                        crate::apertures::validate_land_settings(
                            pad.shape.as_ref(),
                            pad.aperture_overrides.over(pad.aperture_defaults),
                            "saved local component pad",
                        )?;
                    }
                }
            }
            for (id, via) in &entry.board.vias {
                via.tenting.validate(via, id)?;
            }
            for net in entry.board.net_via_tenting.keys() {
                entry.board.require_net(net)?;
            }
            entry.board.validate_pairs()?;
            if let Some(id) = entry
                .board
                .locked_components
                .iter()
                .find(|id| !entry.board.components.contains_key(*id))
            {
                return Err(format!("unknown locked component {id} in saved project").into());
            }
            for hole in entry.board.holes.values() {
                hole.validate_slot()?;
            }
            if let Some(profile) = &entry.board.profile {
                profile.check_saved(entry.board.outline)?;
            }
            if let Some(pour) = &entry.board.pour {
                if !entry.board.pours.is_empty() {
                    return Err("saved project mixes named and legacy copper pours".into());
                }
                pour.check_saved(&entry.board)?;
            }
            for (id, pour) in &entry.board.pours {
                pour.check_saved(&entry.board)?;
                if pour.id.as_deref() != Some(id.as_str()) {
                    return Err(format!("saved copper pour key {id} does not match its id").into());
                }
            }
        }
        Ok(project)
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    let pending = sibling(path, ".pending");
    let file = File::create(&pending)?;
    finish_atomic(path, &pending, file, write)
}

pub(crate) fn publish_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let pending = sibling(path, &format!(".pending-{}-{id}", std::process::id()));
        match File::create_new(&pending) {
            Ok(file) => return finish_atomic(path, &pending, file, write),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

fn finish_atomic(
    path: &Path,
    pending: &Path,
    file: File,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    finish_atomic_with(path, pending, file, write, |_| Ok(()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveStep {
    Flush,
    Sync,
    Replace,
}

fn finish_atomic_with(
    path: &Path,
    pending: &Path,
    file: File,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
    mut before: impl FnMut(SaveStep) -> Result<()>,
) -> Result<()> {
    let result = (|| {
        let mut writer = BufWriter::new(file);
        write(&mut writer)?;
        before(SaveStep::Flush)?;
        writer.flush()?;
        before(SaveStep::Sync)?;
        writer.get_ref().sync_all()?;
        drop(writer);
        before(SaveStep::Replace)?;
        fs::rename(pending, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

pub fn with_project<T>(
    path: &Path,
    save: bool,
    action: impl FnOnce(&mut Project) -> Result<T>,
) -> Result<T> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(sibling(path, ".lock"))?;
    lock.lock()?;
    let mut project = read_snapshot(path)?;
    let result = action(&mut project)?;
    if save {
        write_atomic(path, |out| {
            serde_json::to_writer(out, &project)?;
            Ok(())
        })?;
    }
    Ok(result)
}

pub(crate) fn read_snapshot(path: &Path) -> Result<Project> {
    match Project::read(path) {
        Ok(project) => Ok(project),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(Project::default())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_reports_branches_created_after_undo() {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |_| Ok(())).unwrap();
        project.checkpoint(1, "base".into()).unwrap();
        project.apply(1, |_| Ok(())).unwrap();
        project.undo(2).unwrap();
        project.apply(3, |_| Ok(())).unwrap();
        assert_eq!(
            project.history_report(),
            json!({
                "revision": 4,
                "checkpoints": {"base": 1},
                "revisions": [
                    {"revision": 0, "parent": null, "children": [1, 3]},
                    {"revision": 1, "parent": 0, "children": [2]},
                    {"revision": 2, "parent": 1, "children": []},
                    {"revision": 3, "parent": 0, "children": [4]},
                    {"revision": 4, "parent": 3, "children": []}
                ]
            })
        );
    }

    #[test]
    fn interrupted_replacements_keep_the_previous_project() {
        let dir =
            std::env::temp_dir().join(format!("etchline-interrupted-save-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("board.etch");
        let pending = sibling(&path, ".pending");
        with_project(&path, true, |_| Ok(())).unwrap();
        let original = fs::read(&path).unwrap();

        let mut updated = Project::default();
        updated.apply(0, |_| Ok(())).unwrap();
        for interrupt in [
            None,
            Some(SaveStep::Flush),
            Some(SaveStep::Sync),
            Some(SaveStep::Replace),
        ] {
            let error = finish_atomic_with(
                &path,
                &pending,
                File::create(&pending).unwrap(),
                |out| {
                    serde_json::to_writer(out, &updated)?;
                    if interrupt.is_none() {
                        return Err("injected write failure".into());
                    }
                    Ok(())
                },
                |step| {
                    if Some(step) == interrupt {
                        return Err("injected save failure".into());
                    }
                    Ok(())
                },
            )
            .unwrap_err();
            assert!(error.to_string().starts_with("injected"));
            assert_eq!(fs::read(&path).unwrap(), original, "{interrupt:?}");
            assert_eq!(Project::read(&path).unwrap().head(), 0);
            assert!(!pending.exists(), "{interrupt:?}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn opens_minimal_projects_from_every_supported_format() {
        let path = std::env::temp_dir().join(format!(
            "etchline-format-baseline-{}.etch",
            std::process::id()
        ));
        let project = Project::default();
        let mut saved: serde_json::Value = serde_json::to_value(project).unwrap();
        for format in TWO_LAYER_FORMAT..=SCOPED_KEEPOUT_FORMAT {
            saved["format"] = serde_json::json!(format);
            fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
            let opened = Project::read(&path).unwrap();
            assert_eq!(opened.format, format);
            assert_eq!(opened.head(), 0);
            assert_eq!(opened.board(0).unwrap(), &Board::default());
        }
        fs::remove_file(path).unwrap();
    }
    use crate::model::{Keepout, KeepoutRestrictions, Rect};

    #[test]
    fn selected_revision_uses_its_paste_web_project_format() {
        let mut project = Project::default();
        let mut board = Board::default();
        board.dfm_rules.minimum_paste_web_um = Some(100);
        project.append(board, Some(0));

        assert_eq!(project.format, PASTE_APERTURE_WEB_FORMAT);
        assert_eq!(
            project.selected(1).unwrap().format,
            PASTE_APERTURE_WEB_FORMAT
        );
        assert_eq!(project.selected(0).unwrap().format, TWO_LAYER_FORMAT);
    }

    #[test]
    fn scoped_keepouts_require_format_eight_and_history_selects_compatible_format() {
        let mut project = Project::default();
        let mut legacy_board = Board::default();
        legacy_board.keepouts.insert(
            "legacy".into(),
            Keepout::Rectangle(Rect {
                min: [1000, 1000],
                max: [3000, 3000],
            }),
        );
        project.append(legacy_board, Some(0));
        assert_eq!(project.format, TWO_LAYER_FORMAT);

        let mut scoped_board = project.board(1).unwrap().clone();
        scoped_board.keepouts.insert(
            "tracks_only".into(),
            Keepout::RestrictedRectangle {
                rect: Rect {
                    min: [5000, 5000],
                    max: [7000, 7000],
                },
                restrictions: KeepoutRestrictions {
                    tracks: true,
                    vias: false,
                    pads: false,
                    pours: false,
                    components: false,
                },
            },
        );
        project.append(scoped_board, Some(1));
        assert_eq!(project.format, SCOPED_KEEPOUT_FORMAT);
        assert_eq!(project.selected(2).unwrap().format, SCOPED_KEEPOUT_FORMAT);
        assert_eq!(project.selected(1).unwrap().format, TWO_LAYER_FORMAT);

        let path = std::env::temp_dir().join(format!(
            "etchline-scoped-keepout-format-{}.etch",
            std::process::id()
        ));
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        assert_eq!(Project::read(&path).unwrap().format, SCOPED_KEEPOUT_FORMAT);

        let mut old_format: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        old_format["format"] = serde_json::json!(HIERARCHICAL_NET_BINDING_FORMAT);
        fs::write(&path, serde_json::to_vec(&old_format).unwrap()).unwrap();
        assert!(
            Project::read(&path)
                .unwrap_err()
                .to_string()
                .contains("scoped keepout restrictions require Etchline project format 8")
        );

        let mut legacy_format: serde_json::Value =
            serde_json::from_slice(&serde_json::to_vec(&project.selected(1).unwrap()).unwrap())
                .unwrap();
        legacy_format["format"] = serde_json::json!(HIERARCHICAL_NET_BINDING_FORMAT);
        fs::write(&path, serde_json::to_vec(&legacy_format).unwrap()).unwrap();
        assert_eq!(
            Project::read(&path).unwrap().format,
            HIERARCHICAL_NET_BINDING_FORMAT
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hierarchical_binding_format_is_gated_and_selected_history_downgrades() {
        use crate::model::edit;
        let mut project = Project::default();
        let mut board = Board::default();
        for value in [
            serde_json::json!({"op":"add_component","id":"C1","part":"C-0805","library_revision":1}),
            serde_json::json!({"op":"connect_pins","net":"A","pins":["C1.1"]}),
            serde_json::json!({"op":"connect_pins","net":"B","pins":["C1.2"]}),
            serde_json::json!({"op":"add_schematic_sheet","id":"child","name":"Child"}),
            serde_json::json!({"op":"schematic_port","sheet":"root","name":"P","net":"A","direction":"output"}),
            serde_json::json!({"op":"schematic_port","sheet":"child","name":"P","net":"B","direction":"input"}),
        ] {
            edit(
                &mut board,
                serde_json::from_value(value).unwrap(),
                crate::parts::get,
            )
            .unwrap();
        }
        project.append(board.clone(), Some(0));
        board.dfm_rules.minimum_paste_web_um = Some(100);
        project.append(board, Some(1));
        let mut bound = project.board(2).unwrap().clone();
        edit(
            &mut bound,
            serde_json::from_value(serde_json::json!({"op":"bind_schematic_port","child_sheet":"child","port_name":"P"})).unwrap(),
            crate::parts::get,
        ).unwrap();
        project.append(bound, Some(2));
        assert_eq!(project.format, HIERARCHICAL_NET_BINDING_FORMAT);
        assert_eq!(
            project.selected(2).unwrap().format,
            PASTE_APERTURE_WEB_FORMAT
        );

        let path =
            std::env::temp_dir().join(format!("etchline-format-gate-{}.etch", std::process::id()));
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        assert!(Project::read(&path).is_ok());
        let mut invalid: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        invalid["format"] = serde_json::json!(PASTE_APERTURE_WEB_FORMAT);
        fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
        assert!(
            Project::read(&path)
                .unwrap_err()
                .to_string()
                .contains("does not support hierarchical net bindings")
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn mixed_format_history_can_undo_and_reopen_divergent_heads() {
        let dir = std::env::temp_dir().join(format!(
            "etchline-mixed-history-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("project.etch");

        let mut project = Project::default();
        let mut gated = project.board(0).unwrap().clone();
        gated.keepouts.insert(
            "scoped".into(),
            Keepout::RestrictedRectangle {
                rect: Rect {
                    min: [1000, 1000],
                    max: [3000, 3000],
                },
                restrictions: KeepoutRestrictions {
                    tracks: true,
                    vias: false,
                    pads: false,
                    pours: false,
                    components: false,
                },
            },
        );
        project.append(gated, Some(0));
        assert_eq!(project.format, SCOPED_KEEPOUT_FORMAT);

        project.undo(project.head()).unwrap();
        let legacy_head = project.head();
        assert_eq!(project.board(legacy_head).unwrap(), &Board::default());
        assert_eq!(project.format, SCOPED_KEEPOUT_FORMAT);

        let mut divergent = project.board(legacy_head).unwrap().clone();
        divergent.outline = Some(Rect {
            min: [0, 0],
            max: [12_000, 12_000],
        });
        project.append(divergent, Some(legacy_head));
        let divergent_head = project.head();
        assert_ne!(legacy_head, divergent_head);

        for head in [1, divergent_head] {
            let selected = project.selected(head).unwrap();
            write_atomic(&path, |out| {
                serde_json::to_writer(out, &selected)?;
                Ok(())
            })
            .unwrap();
            let reopened = Project::read(&path).unwrap();
            assert_eq!(reopened.head(), head);
            assert_eq!(reopened.board(head).unwrap(), selected.board(head).unwrap());
            assert_eq!(reopened.format, SCOPED_KEEPOUT_FORMAT);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_archive_write_leaves_existing_final_file_intact() {
        let dir = std::env::temp_dir().join(format!(
            "etchline-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("bundle.zip");
        for existing in [None, Some(b"existing archive")] {
            if let Some(bytes) = existing {
                fs::write(&path, bytes).unwrap();
            }
            let result = publish_atomic(&path, |out| {
                out.write_all(b"partial archive")?;
                Err("injected write failure".into())
            });
            assert!(result.is_err());
            assert_eq!(
                fs::read(&path).ok().as_deref(),
                existing.map(|bytes| bytes.as_slice())
            );
            assert_eq!(
                fs::read_dir(&dir).unwrap().count(),
                usize::from(existing.is_some())
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
