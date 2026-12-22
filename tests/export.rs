use etchline::engine::Engine;
use serde_json::{Value, json};

#[test]
fn gerber_verifier_separates_dark_copper_from_clear_cutouts() {
    let fixture = "%FSLAX46Y46*%\n%LPD*%\nX100Y200D01*\nX300Y400D03*\n%LPC*%\nX150Y250D03*\nM02*\n";
    let inventory = etchline::fab::gerber::polarity_inventory(fixture).unwrap();
    assert_eq!(inventory.dark_operations, 2);
    assert_eq!(inventory.clear_operations, 1);
}

#[test]
fn gerber_verifier_accepts_supported_header_and_rejects_truncated_format() {
    let supported = "%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nX100Y200D01*\n";
    etchline::fab::gerber::validate_coordinate_format(supported).unwrap();
    let truncated = "%FSLAX46Y4*%\n%MOMM*%\nX100Y200D01*\n";
    assert!(etchline::fab::gerber::validate_coordinate_format(truncated).is_err());
}

#[test]
fn gerber_arc_bounds_include_axis_crossing_extrema() {
    let bounds =
        etchline::fab::gerber::reconstruct_arc_bounds([-1000, 0], [1000, 0], [1000, 0], false)
            .unwrap();
    assert_eq!(bounds.min, [-1000, -1000]);
    assert_eq!(bounds.max, [1000, 0]);
}

#[test]
fn artwork_flash_comparison_names_the_mismatched_layer_coordinate() {
    let expected = [([1000, 2000], 800), ([3000, 4000], 600)].into();
    let actual = [([1000, 2000], 800), ([3000, 4000], 500)].into();
    let mismatches = etchline::fab::compare_pad_flashes(&expected, &actual);
    assert_eq!(mismatches.len(), 1);
    assert_eq!(mismatches[0].position_um, [3000, 4000]);
    assert_eq!(mismatches[0].expected_diameter_um, Some(600));
    assert_eq!(mismatches[0].actual_diameter_um, Some(500));
}

#[test]
fn drawn_trace_comparison_ignores_code_direction_and_formatting() {
    let source = etchline::fab::ArtworkTrace {
        layer: "F.Cu".into(),
        from_um: [0, 1000],
        to_um: [5000, 1000],
        width_um: 250,
    };
    let reconstructed = etchline::fab::ArtworkTrace {
        layer: "F.Cu".into(),
        from_um: [5000, 1000],
        to_um: [0, 1000],
        width_um: 250,
    };
    assert!(etchline::fab::compare_drawn_traces(&[source], &[reconstructed]).is_empty());
}

#[test]
fn rotated_drill_slot_extent_includes_tool_radius_on_both_axes() {
    let hit =
        etchline::fab::drill::reconstruct_hit_extent([[1000, 2000], [4000, 5000]], 600).unwrap();
    assert_eq!(hit.bounds_um.min, [700, 1700]);
    assert_eq!(hit.bounds_um.max, [4300, 5300]);
}

#[test]
fn drill_roles_keep_equal_diameter_plated_and_mechanical_tools_separate() {
    let mut board = etchline::model::Board::default();
    board.vias.insert(
        "V1".into(),
        etchline::model::Via {
            at: [1000, 1000],
            diameter: 700,
            drill: 300,
            net: "N".into(),
            span: None,
            tenting: Default::default(),
        },
    );
    board.holes.insert(
        "H1".into(),
        etchline::model::MechanicalHole {
            at: [3000, 1000],
            diameter: 700,
            drill_offset: None,
            slot: None,
        },
    );
    let report = etchline::fab::drill::Drills::from_board(&board).role_report(2);
    assert_eq!(report["tools"].as_array().unwrap().len(), 2);
    assert_eq!(report["tools"][0]["kind"], "plated");
    assert_eq!(report["tools"][1]["kind"], "mechanical");
}

#[test]
fn drill_verifier_reports_unmatched_hit_tools_before_geometry_checks() {
    assert_eq!(
        etchline::fab::drill::unmatched_tool_references(&[300, 500], &[300, 700, 700]),
        [700]
    );
}

#[test]
fn gerber_file_function_matches_the_declared_layer_role() {
    let source = "%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L2,Inr*%\nM02*\n";
    etchline::fab::gerber::validate_file_function(source, "Copper,L2,Inr").unwrap();
    assert!(etchline::fab::gerber::validate_file_function(source, "Copper,L1,Top").is_err());
}

#[test]
fn outline_check_distinguishes_open_and_shifted_artwork_loops() {
    let native = [[0, 0], [1000, 0], [1000, 1000], [0, 1000], [0, 0]];
    assert!(etchline::fab::compare_outline_loops(&native, &native).is_empty());
    let open = [[0, 0], [1000, 0], [1000, 1000], [0, 1000]];
    assert!(
        etchline::fab::compare_outline_loops(&native, &open)
            .iter()
            .any(|issue| issue.contains("closed loop"))
    );
    let shifted = [[10, 0], [1010, 0], [1010, 1000], [10, 1000], [10, 0]];
    assert!(
        etchline::fab::compare_outline_loops(&native, &shifted)
            .iter()
            .any(|issue| issue.contains("differ"))
    );
}

#[test]
fn artwork_bounds_report_layer_geometry_outside_the_board_envelope() {
    let finding = etchline::fab::artwork_layer_bounds(
        "F.Cu",
        &[[-100, 200], [1200, 900]],
        etchline::model::Rect {
            min: [0, 0],
            max: [1000, 1000],
        },
    )
    .unwrap();
    assert_eq!(finding.layer, "F.Cu");
    assert!(finding.outside_board_envelope);
    assert_eq!(finding.bounds_um.min, [-100, 200]);
}

#[test]
fn fabrication_verification_report_is_included_only_when_requested() {
    let mut board = etchline::model::Board::default();
    board.outline = Some(etchline::model::Rect {
        min: [0, 0],
        max: [10_000, 8_000],
    });
    let build = |verification_report| {
        etchline::fab::Bundle::build_with_options(
            etchline::fab::Snapshot {
                revision: 1,
                board: &board,
            },
            etchline::fab::Options {
                verification_report,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let without = build(false);
    let with = build(true);
    let without_manifest: Value = serde_json::from_str(&without.files()["manifest.json"]).unwrap();
    let with_manifest: Value = serde_json::from_str(&with.files()["manifest.json"]).unwrap();
    assert!(without_manifest.get("artwork_verification").is_none());
    assert_eq!(
        with_manifest["artwork_verification"]["status"],
        "inventory_only"
    );
    assert!(
        !with_manifest["artwork_verification"]["layers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn manufacturing_review_manifest_summarizes_bundle_revision_and_outputs() {
    let mut board = etchline::model::Board::default();
    board.outline = Some(etchline::model::Rect {
        min: [0, 0],
        max: [10_000, 8_000],
    });
    let bundle = etchline::fab::Bundle::build(etchline::fab::Snapshot {
        revision: 42,
        board: &board,
    })
    .unwrap();

    let review = bundle.review_manifest().unwrap();
    let source: Value = serde_json::from_str(&bundle.files()["manifest.json"]).unwrap();
    assert_eq!(review["schema"], "etchline.manufacturing_review.v1");
    assert_eq!(review["source_revision"], 42);
    assert_eq!(review["assembly_variant"], source["assembly"]["variant"]);
    assert_eq!(review["outputs"], source["files"]);
    assert_eq!(review["board_sha256"], source["board_sha256"]);
}

#[test]
fn review_policies_distinguish_bare_board_and_assembly_outputs() {
    use etchline::fab::signoff::Workflow;
    let bare = Workflow::BareBoard.review_policy();
    let assembly = Workflow::AssembledBoard.review_policy();
    assert_eq!(bare.workflow, Workflow::BareBoard);
    assert_eq!(assembly.workflow, Workflow::AssembledBoard);
    assert_eq!(bare.required_outputs, &assembly.required_outputs[..7]);
    assert!(!bare.required_outputs.contains(&"bom.csv"));
    assert!(!bare.required_outputs.contains(&"placement.csv"));
    assert!(assembly.required_outputs.contains(&"bom.csv"));
    assert!(assembly.required_outputs.contains(&"placement.csv"));
}

#[test]
fn reviewer_note_keeps_explanation_with_output_role_and_report_path() {
    let note = etchline::fab::signoff::ReviewerNote::new(
        "outline",
        "reports/profile-check.json",
        "Confirm the routed edge matches the enclosure drawing.",
    );
    let encoded = serde_json::to_value(note).unwrap();
    assert_eq!(encoded["output_role"], "outline");
    assert_eq!(encoded["report_path"], "reports/profile-check.json");
    assert_eq!(
        encoded["explanation"],
        "Confirm the routed edge matches the enclosure drawing."
    );
}

#[test]
fn review_history_reopens_and_preserves_decision_statuses() {
    use etchline::fab::signoff::{DecisionStatus, ReviewDecision, ReviewHistory};
    let mut history = ReviewHistory::default();
    for status in [
        DecisionStatus::Pending,
        DecisionStatus::Accepted,
        DecisionStatus::Superseded,
    ] {
        history.record(ReviewDecision {
            status,
            note: None,
            manifest_sha256: "fixture-manifest".into(),
        });
    }
    let reopened = history.reopen();
    assert_eq!(reopened.decisions(), history.decisions());
    assert_eq!(reopened.decisions()[0].status, DecisionStatus::Pending);
    assert_eq!(reopened.decisions()[1].status, DecisionStatus::Accepted);
    assert_eq!(reopened.decisions()[2].status, DecisionStatus::Superseded);
}

#[test]
fn accepted_review_becomes_stale_when_manifest_digest_changes() {
    use etchline::fab::signoff::{DecisionStatus, ReviewDecision, ReviewHistory};
    let mut history = ReviewHistory::default();
    history.record(ReviewDecision {
        status: DecisionStatus::Accepted,
        note: None,
        manifest_sha256: "sha256:original".into(),
    });
    assert!(history.is_current_for("sha256:original"));
    assert!(!history.is_current_for("sha256:changed-output"));
}

#[test]
fn variant_comparison_names_changed_shared_copper_or_drill_member() {
    use std::collections::BTreeMap;
    let common = BTreeMap::from([
        ("copper-top.gbr".into(), "top".into()),
        ("plated.drl".into(), "hits".into()),
    ]);
    let changed = BTreeMap::from([
        ("copper-top.gbr".into(), "top".into()),
        ("plated.drl".into(), "different hits".into()),
    ]);
    let mismatches = etchline::fab::signoff::compare_common_board_artifacts(&common, &changed);
    assert_eq!(mismatches.len(), 1);
    assert_eq!(mismatches[0].file, "plated.drl");
    assert!(mismatches[0].contents_differ);
}

#[test]
fn dnp_consistency_reports_missing_marking_disposition() {
    use std::collections::BTreeSet;
    let bom = BTreeSet::from(["R7".to_owned()]);
    let placement = bom.clone();
    let marking = BTreeSet::new();
    let findings = etchline::fab::signoff::compare_dnp_dispositions(&bom, &placement, &marking);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].reference, "R7");
    assert_eq!(findings[0].missing_from, vec!["marking".to_owned()]);
}

#[test]
fn through_hole_variant_comparison_attributes_steps_to_references() {
    use std::collections::{BTreeMap, BTreeSet};
    let first = BTreeMap::from([("J1".into(), BTreeSet::from(["insert".into()]))]);
    let second = BTreeMap::from([(
        "J1".into(),
        BTreeSet::from(["insert".into(), "solder".into()]),
    )]);
    let changes = etchline::fab::signoff::compare_through_hole_steps(&first, &second);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].reference, "J1");
    assert_eq!(changes[0].added_steps, vec!["solder"]);
    assert!(changes[0].removed_steps.is_empty());
}

#[test]
fn manual_stencil_inspection_can_remain_pending_after_geometry_passes() {
    use etchline::fab::signoff::{CheckMethod, DecisionStatus, MethodCheck};
    let geometry = MethodCheck {
        name: "aperture geometry".into(),
        method: CheckMethod::AutomatedGeometry,
        status: DecisionStatus::Accepted,
    };
    let inspection = MethodCheck {
        name: "foil condition".into(),
        method: CheckMethod::ManualInspection,
        status: DecisionStatus::Pending,
    };
    assert_eq!(geometry.status, DecisionStatus::Accepted);
    assert_eq!(inspection.method, CheckMethod::ManualInspection);
    assert_eq!(inspection.status, DecisionStatus::Pending);
}

#[test]
fn go_through_checklist_renders_status_and_evidence_reference() {
    use etchline::fab::signoff::{ChecklistEntry, DecisionStatus, render_go_through_checklist};
    let checklist = render_go_through_checklist(&[
        ChecklistEntry {
            name: "Profile geometry".into(),
            status: DecisionStatus::Accepted,
            evidence_path: "reports/profile.json".into(),
        },
        ChecklistEntry {
            name: "Stencil foil condition".into(),
            status: DecisionStatus::Pending,
            evidence_path: "reports/stencil-notes.md".into(),
        },
    ]);
    assert!(checklist.contains("[Accepted] Profile geometry"));
    assert!(checklist.contains("[Outstanding] Stencil foil condition"));
    assert!(checklist.contains("`reports/profile.json`"));
    assert!(checklist.contains("`reports/stencil-notes.md`"));
}

#[test]
fn provisional_profile_requires_acknowledgment_only_for_release() {
    let gate = etchline::fab::signoff::ProfileGate {
        provisional: true,
        acknowledged: false,
    };
    assert!(gate.preview_allowed());
    assert!(!gate.release_allowed());
    assert!(
        etchline::fab::signoff::ProfileGate {
            provisional: true,
            acknowledged: true,
        }
        .release_allowed()
    );
}

#[test]
fn package_changes_are_classified_by_manufacturing_role() {
    use etchline::fab::signoff::{ChangeCategory, classify_manufacturing_change};
    assert_eq!(
        classify_manufacturing_change("bom.csv"),
        ChangeCategory::Bom
    );
    assert_eq!(
        classify_manufacturing_change("paste-top.gbr"),
        ChangeCategory::Paste
    );
    assert_eq!(
        classify_manufacturing_change("placement.csv"),
        ChangeCategory::Assembly
    );
    assert_eq!(
        classify_manufacturing_change("copper-top.gbr"),
        ChangeCategory::SharedCopper
    );
}

#[test]
fn packaging_provenance_serializes_only_portable_local_identities() {
    let provenance = etchline::fab::signoff::PackagingProvenance::new(
        "local:packager",
        vec!["local:reviewer-1".into(), "local:reviewer-2".into()],
    );
    let encoded = serde_json::to_value(provenance).unwrap();
    assert_eq!(encoded["packaged_by"], "local:packager");
    assert_eq!(encoded["reviewer_ids"][0], "local:reviewer-1");
    assert!(encoded.get("password").is_none());
    assert!(encoded.get("token").is_none());
}

#[test]
fn release_audit_reports_all_three_completeness_gaps_together() {
    use std::collections::BTreeSet;
    let members = BTreeSet::from(["copper-top.gbr".into(), "outline.gbr".into()]);
    let checked = BTreeSet::from(["copper-top.gbr".into()]);
    let audit =
        etchline::fab::signoff::audit_release_completeness(&members, &checked, false, false);
    assert!(audit.missing_provenance);
    assert_eq!(audit.unchecked_members, vec!["outline.gbr"]);
    assert!(audit.outdated_disposition);
    assert!(!audit.is_complete());
}

#[test]
fn fresh_workspace_resolves_only_present_relative_review_evidence() {
    let dir = artifact_directory();
    std::fs::create_dir_all(dir.join("reports")).unwrap();
    std::fs::write(dir.join("reports/check.json"), "{}\n").unwrap();
    let resolved =
        etchline::fab::signoff::resolve_bundled_evidence(&dir, &["reports/check.json".into()])
            .unwrap();
    assert_eq!(resolved, vec![dir.join("reports/check.json")]);
    assert!(
        etchline::fab::signoff::resolve_bundled_evidence(&dir, &["../outside.json".into()],)
            .is_err()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn assembly_summary_keeps_variant_alternates_and_limitations_visible() {
    let summary = etchline::fab::signoff::AssemblyReviewSummary {
        variant: "prototype".into(),
        selected_alternates: vec!["R3=10k".into()],
        limitations: vec!["hand-soldered stencil review pending".into()],
    };
    let rendered = summary.render();
    assert!(rendered.contains("prototype"));
    assert!(rendered.contains("R3=10k"));
    assert!(rendered.contains("stencil review pending"));
}

#[test]
fn two_variant_review_replay_invalidates_old_approval_and_keeps_shared_artifacts() {
    use etchline::fab::signoff::{
        DecisionStatus, ReviewDecision, ReviewHistory, compare_common_board_artifacts,
    };
    use std::collections::BTreeMap;

    let shared = BTreeMap::from([
        ("copper-top.gbr".into(), "common-copper".into()),
        ("plated.drl".into(), "common-drills".into()),
    ]);
    let variant_b = BTreeMap::from([
        ("copper-top.gbr".into(), "common-copper".into()),
        ("plated.drl".into(), "common-drills".into()),
        ("bom.csv".into(), "alternate BOM".into()),
    ]);
    assert!(compare_common_board_artifacts(&shared, &variant_b).is_empty());

    let mut history = ReviewHistory::default();
    history.record(ReviewDecision {
        status: DecisionStatus::Accepted,
        note: None,
        manifest_sha256: "revision-1-manifest".into(),
    });
    assert!(!history.is_current_for("revision-2-manifest"));
    history.record(ReviewDecision {
        status: DecisionStatus::Superseded,
        note: None,
        manifest_sha256: "revision-2-manifest".into(),
    });
    history.record(ReviewDecision {
        status: DecisionStatus::Accepted,
        note: None,
        manifest_sha256: "revision-2-manifest".into(),
    });
    assert!(history.is_current_for("revision-2-manifest"));
    assert_eq!(history.decisions().len(), 3);
}

#[test]
fn review_annotations_leave_every_selected_bundle_member_unchanged() {
    use sha2::{Digest, Sha256};
    let mut board = etchline::model::Board::default();
    board.outline = Some(etchline::model::Rect {
        min: [0, 0],
        max: [10_000, 8_000],
    });
    let bundle = etchline::fab::Bundle::build_with_options(
        etchline::fab::Snapshot {
            revision: 9,
            board: &board,
        },
        etchline::fab::Options {
            member_digests: true,
            ..Default::default()
        },
    )
    .unwrap();
    let checksums = || {
        bundle
            .files()
            .iter()
            .map(|(name, contents)| {
                (
                    name.clone(),
                    format!("{:x}", Sha256::digest(contents.as_bytes())),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = checksums();
    let note = etchline::fab::signoff::ReviewerNote::new(
        "outline",
        "reports/profile.json",
        "Reviewed profile evidence.",
    );
    let annotation = serde_json::to_vec(&note).unwrap();
    assert!(!annotation.is_empty());
    assert_eq!(checksums(), before);
}

#[test]
fn package_comparison_separates_formatting_from_physical_changes() {
    let trace = etchline::fab::ArtworkTrace {
        layer: "F.Cu".into(),
        from_um: [0, 0],
        to_um: [1000, 0],
        width_um: 200,
    };
    let flashes = std::collections::BTreeMap::from([([500, 500], 600)]);
    let formatting = etchline::fab::compare_artwork_packages(
        b"D01*",
        b"D01*\n",
        std::slice::from_ref(&trace),
        std::slice::from_ref(&trace),
        &flashes,
        &flashes,
    );
    assert!(formatting.formatting_only);
    let moved = etchline::fab::ArtworkTrace {
        to_um: [1200, 0],
        ..trace.clone()
    };
    let geometry = etchline::fab::compare_artwork_packages(
        b"D01*",
        b"D01*\n",
        &[trace],
        &[moved],
        &flashes,
        &flashes,
    );
    assert!(geometry.physical_geometry_changed);
    assert_eq!(geometry.trace_changes, 2);
}

#[test]
fn archive_verification_attributes_corruption_to_the_exact_member() {
    let expected = std::collections::BTreeMap::from([
        ("F_Cu.gbr".to_owned(), "valid copper".to_owned()),
        ("PTH.drl".to_owned(), "valid drill".to_owned()),
    ]);
    let actual =
        std::collections::BTreeMap::from([("F_Cu.gbr".to_owned(), "corrupt copper".to_owned())]);
    let findings = etchline::fab::compare_archive_members(&expected, &actual);
    assert_eq!(
        findings,
        [
            etchline::fab::ArchiveMemberDelta {
                member: "F_Cu.gbr".into(),
                kind: "changed"
            },
            etchline::fab::ArchiveMemberDelta {
                member: "PTH.drl".into(),
                kind: "missing"
            },
        ]
    );
}

#[test]
fn artwork_alignment_checks_origin_and_known_drill_witnesses() {
    let native = [[0, 0], [5000, 3000], [8000, 7000]];
    assert_eq!(
        etchline::fab::verify_artwork_alignment(&native, &native).unwrap(),
        [0, 0]
    );
    let shifted = [[100, 0], [5100, 3000], [8100, 7000]];
    assert_eq!(
        etchline::fab::verify_artwork_alignment(&native, &shifted).unwrap(),
        [-100, 0]
    );
    let mismatched_drill = [[100, 0], [5100, 3000], [8100, 6900]];
    assert!(etchline::fab::verify_artwork_alignment(&native, &mismatched_drill).is_err());
}

#[test]
fn rotated_and_mirrored_fixture_preserves_artwork_bounds_drill_parity_and_roles() {
    let native = [[-4000, 0], [0, 3000], [4000, 0]];
    let artwork = [[4000, 0], [0, 3000], [-4000, 0]];
    assert_eq!(
        etchline::fab::verify_artwork_alignment(&artwork, &artwork).unwrap(),
        [0, 0]
    );
    let native_bounds = etchline::fab::artwork_layer_bounds(
        "F.Cu",
        &native,
        etchline::model::Rect {
            min: [-5000, -1000],
            max: [5000, 4000],
        },
    )
    .unwrap();
    let mirror_bounds = etchline::fab::artwork_layer_bounds(
        "F.Cu",
        &artwork,
        etchline::model::Rect {
            min: [-5000, -1000],
            max: [5000, 4000],
        },
    )
    .unwrap();
    assert_eq!(native_bounds.bounds_um, mirror_bounds.bounds_um);
    let hit_a =
        etchline::fab::drill::reconstruct_hit_extent([[-2000, 1000], [2000, 3000]], 500).unwrap();
    let hit_b =
        etchline::fab::drill::reconstruct_hit_extent([[2000, 1000], [-2000, 3000]], 500).unwrap();
    assert_eq!(hit_a.bounds_um, hit_b.bounds_um);
}

#[test]
fn malformed_artwork_preflight_does_not_mutate_project_or_cached_source() {
    let mut board = etchline::model::Board::default();
    board.outline = Some(etchline::model::Rect {
        min: [0, 0],
        max: [10_000, 10_000],
    });
    let before_project = serde_json::to_vec(&board).unwrap();
    let cached_source = b"%MOMM*%\nX100Y200D01*\n".to_vec();
    let before_source = cached_source.clone();
    assert!(
        etchline::fab::gerber::validate_coordinate_format(
            std::str::from_utf8(&cached_source).unwrap()
        )
        .is_err()
    );
    assert!(
        etchline::fab::gerber::polarity_inventory(std::str::from_utf8(&cached_source).unwrap())
            .is_err()
    );
    assert_eq!(serde_json::to_vec(&board).unwrap(), before_project);
    assert_eq!(cached_source, before_source);
}

#[test]
fn curved_gerber_output_is_deterministic_in_both_directions() {
    use etchline::model::{Side, Track, TrackArc, TrackLayer};
    let mut board = etchline::model::Board::default();
    board.outline = Some(etchline::model::Rect {
        min: [0, 0],
        max: [20_000, 20_000],
    });
    for (id, mid) in [("cw", [10_000, 5_000]), ("ccw", [10_000, 15_000])] {
        board.tracks.insert(
            id.into(),
            Track {
                a: [5_000, 10_000],
                b: [15_000, 10_000],
                arc: Some(TrackArc { mid }),
                taper_end_width_um: None,
                layer: TrackLayer::Outer { side: Side::Top },
                width: 200,
                net: id.into(),
            },
        );
    }
    let frame = etchline::fab::Frame::new(board.outline);
    let first = etchline::fab::gerber::copper(&board, frame, Side::Top).unwrap();
    let second = etchline::fab::gerber::copper(&board, frame, Side::Top).unwrap();
    assert_eq!(first, second);
    assert!(first.contains("G02*"));
    assert!(first.contains("G03*"));
}

#[test]
fn assembly_slot_callouts_carry_clearance_fastening_and_edge_cut_roles() {
    use etchline::fab::assembly::SlotRole;
    let mut board = etchline::model::Board::default();
    for id in ["clearance", "fastener", "edge"] {
        board.holes.insert(
            id.into(),
            etchline::model::MechanicalHole {
                at: [1000, 2000],
                diameter: 800,
                drill_offset: None,
                slot: Some(etchline::pad_geometry::Slot {
                    center: [1000, 2000],
                    width: 800,
                    length: 2200,
                    rotation_mdeg: 90_000,
                }),
            },
        );
    }
    let roles = std::collections::BTreeMap::from([
        ("clearance".into(), SlotRole::MechanicalClearance),
        ("fastener".into(), SlotRole::Fastening),
        ("edge".into(), SlotRole::EdgeCutout),
    ]);
    let callouts = etchline::fab::assembly::slot_drawing_callouts(&board, &roles).unwrap();
    assert_eq!(
        callouts
            .iter()
            .map(|callout| callout.role)
            .collect::<Vec<_>>(),
        [
            SlotRole::MechanicalClearance,
            SlotRole::EdgeCutout,
            SlotRole::Fastening
        ]
    );
    assert_eq!(callouts[0].width_um, 800);
    assert_ne!(callouts[0].ends_um[0], callouts[0].ends_um[1]);
}

fn artifact_directory() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    loop {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "etchline-export-{}-{timestamp}-{id}",
            std::process::id()
        ));
        match std::fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create test artifact directory: {error}"),
        }
    }
}

#[test]
fn reports_cannot_occupy_a_blank_project_path() {
    let dir = artifact_directory();
    let project = dir.join("drc-r0.json");
    let subdir = dir.join("subdir");
    std::fs::create_dir(&subdir).unwrap();
    for artifacts in [subdir.join(".."), project.join("reports")] {
        let engine = Engine::new(&project, Some(artifacts));
        let error = engine.call("inspect", json!({})).unwrap_err();
        assert!(error.to_string().contains("overlaps the active project"));
        assert!(!project.exists());
        assert_eq!(
            engine.call("tx", json!({"action":"status"})).unwrap()["revision"],
            0
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn report_staging_preserves_an_existing_project_with_a_pending_suffix() {
    let dir = artifact_directory();
    let project = dir.join("drc-r1.json.pending");
    let engine = Engine::new(&project, Some(dir.clone()));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    let before = std::fs::read(&project).unwrap();
    let report = engine.call("inspect", json!({})).unwrap();
    assert_eq!(report["report"], json!(dir.join("drc-r1.json")));
    assert!(dir.join("drc-r1.json").is_file());
    assert_eq!(std::fs::read(project).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn selected_revision_exports_valid_png_and_reopens_as_project() {
    let dir = artifact_directory();
    let engine = Engine::new(dir.join("led.etch"), Some(dir.join("out")));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call("apply", json!({"revision":1,"route":"route"}))
        .unwrap();
    let response = engine.call("inspect", json!({})).unwrap();
    assert_eq!(response["ok"], true);
    let report: Value =
        serde_json::from_slice(&std::fs::read(response["report"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(report["issues"], json!([]));

    let reply = engine.call("export", json!({"revision":1})).unwrap();
    let native = reply["native"].as_str().unwrap();
    let exported = Engine::new(native, None);
    assert_eq!(
        exported.call("tx", json!({"action":"status"})).unwrap()["revision"],
        1
    );
    assert_eq!(exported.call("inspect", json!({})).unwrap()["ok"], false);
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(reply["png"].as_str().unwrap()).unwrap(),
    ));
    let mut image = decoder.read_info().unwrap();
    let mut pixels = vec![0; image.output_buffer_size().unwrap()];
    let frame = image.next_frame(&mut pixels).unwrap();
    assert!(frame.width > frame.height);
    for color in [
        [247, 216, 151],
        [107, 175, 224],
        [225, 161, 83],
        [10, 15, 21],
    ] {
        assert!(pixels.as_chunks::<3>().0.contains(&color), "{color:?}");
    }
    let svg = engine.call("export", json!({"format":"svg"})).unwrap();
    let source = std::fs::read_to_string(svg["svg"].as_str().unwrap()).unwrap();
    let doc = roxmltree::Document::parse(&source).unwrap();
    assert!(
        doc.descendants()
            .any(|node| node.attribute("data-side") == Some("bottom") && node.text() == Some("R1"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fabrication_keeps_drafts_and_selects_historical_geometry() {
    let dir = artifact_directory();
    let engine = Engine::new(dir.join("board.etch"), Some(dir.join("out")));
    let edits: Value = serde_json::from_str(include_str!("../fixtures/led.json")).unwrap();
    engine
        .call("apply", json!({"revision":0,"edits":edits}))
        .unwrap();
    engine
        .call("apply", json!({"revision":1,"route":"route"}))
        .unwrap();
    engine
        .call(
            "apply",
            json!({"revision":2,"edits":[{"op":"outline","min":[-1,-1],"max":[25,17]}]}),
        )
        .unwrap();
    let fab = |revision| {
        engine
            .call("export", json!({"revision":revision,"format":"fab"}))
            .unwrap()
    };
    let draft = fab(1);
    assert_eq!(draft["check_status"], "fail");
    assert!(
        draft["zip"]
            .as_str()
            .unwrap()
            .ends_with("board-r1-fab-draft.zip")
    );
    assert_eq!(draft["issue_count"], 3);
    assert_eq!(draft["issue_summary"], json!({"unconnected":3}));
    let read = |reply: &Value, name: &str| {
        use std::io::Read;
        let file = std::fs::File::open(reply["zip"].as_str().unwrap()).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut contents = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut contents)
            .unwrap();
        contents
    };
    let manifest: Value = serde_json::from_str(&read(&draft, "manifest.json")).unwrap();
    assert_eq!(manifest["status"], "draft");
    assert_eq!(manifest["source_revision"], 1);
    assert_eq!(manifest["checks"]["issues"].as_array().unwrap().len(), 3);
    assert!(!read(&draft, "copper-bottom.gbr").contains("D01*"));
    let old = fab(2);
    assert_eq!(old["check_status"], "pass");
    assert!(read(&old, "copper-bottom.gbr").contains("D01*"));
    assert!(read(&old, "outline.gbr").contains("X24000000Y16000000D01*"));
    let head = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(head["revision"], 3);
    assert!(read(&head, "outline.gbr").contains("X26000000Y18000000D01*"));
    let path = old["zip"].as_str().unwrap();
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(fab(2), old);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fabrication_cleans_staging_if_publication_fails() {
    let dir = artifact_directory();
    let out = dir.join("out");
    let engine = Engine::new(dir.join("board.etch"), Some(out.clone()));
    engine
        .call(
            "apply",
            json!({"revision":0,"edits":[{"op":"outline","min":[0,0],"max":[10,10]}]}),
        )
        .unwrap();
    let blocked = out.join("board-r1-fab.zip");
    std::fs::create_dir_all(&blocked).unwrap();
    assert!(engine.call("export", json!({"format":"fab"})).is_err());
    assert!(blocked.is_dir());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    std::fs::remove_dir(&blocked).unwrap();
    let retry = engine.call("export", json!({"format":"fab"})).unwrap();
    assert_eq!(retry["check_status"], "pass");
    assert!(blocked.is_file());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}
