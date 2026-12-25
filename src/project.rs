use crate::error::{CallError, tool_codes};
use crate::model::{BOARD_THICKNESS_UM_RANGE, Board, Result, id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

mod ancestry;
pub(crate) mod annotations;
pub(crate) mod backup;
mod conversion;
mod history_bundle;
pub(crate) mod metadata;
pub(crate) mod recovery;
mod storage;

pub(crate) use ancestry::{audit_reader, audit_selected};

const TWO_LAYER_FORMAT: u32 = 1;
const MULTILAYER_FORMAT: u32 = 2;
const NATIVE_ARC_TRACK_FORMAT: u32 = 3;
const INNER_COPPER_POUR_FORMAT: u32 = 4;
const POLYGONAL_POUR_CUTOUT_FORMAT: u32 = 5;
const PASTE_APERTURE_WEB_FORMAT: u32 = 6;
const HIERARCHICAL_NET_BINDING_FORMAT: u32 = 7;
const SCOPED_KEEPOUT_FORMAT: u32 = 8;
const PER_LAYER_PAD_FORMAT: u32 = 9;
const FACE_MASK_FORMAT: u32 = 10;
const FACE_PASTE_FORMAT: u32 = 11;
const FACE_MASK_PRESENCE_FORMAT: u32 = 12;
const LAYER_SCOPED_KEEPOUT_FORMAT: u32 = 13;
const CONNECTED_POUR_AREA_FORMAT: u32 = 14;
const POUR_OPENING_FORMAT: u32 = 15;
const MINIMUM_THERMAL_SPOKES_FORMAT: u32 = 16;
const PAD_RELATIVE_THERMAL_FORMAT: u32 = 17;
const PAD_POUR_OVERRIDE_FORMAT: u32 = 18;
const VIA_POUR_RELIEF_FORMAT: u32 = 19;
const TRACK_TAPER_FORMAT: u32 = 20;
const PAIR_TERMINALS_FORMAT: u32 = 21;
const SHEET_TEMPLATE_FORMAT: u32 = 22;
const TEMPLATE_INSTANCE_FORMAT: u32 = 23;
const TEMPLATE_REFERENCE_FORMAT: u32 = 24;
const TEMPLATE_PROJECTION_FORMAT: u32 = 25;
const IMPORTED_MODELS_FORMAT: u32 = 26;
const MECHANICAL_REGIONS_FORMAT: u32 = 27;
const MATING_CLEARANCES_FORMAT: u32 = 28;
const PHYSICAL_STACKUP_FORMAT: u32 = 29;
const STACKUP_REFERENCES_FORMAT: u32 = 30;
const FABRICATION_RULES_FORMAT: u32 = 31;
const STENCIL_GRID_FORMAT: u32 = 32;
const PASTE_EXCLUSIONS_FORMAT: u32 = 33;
const ASSEMBLY_VARIANT_VALUE_FORMAT: u32 = 34;
const ASSEMBLY_VARIANT_ALTERNATE_FORMAT: u32 = 35;
const ASSEMBLY_DATUM_FORMAT: u32 = 36;
const BOTTOM_PLACEMENT_FORMAT: u32 = 37;
const PLACEMENT_GROUP_FORMAT: u32 = 38;
const PLACEMENT_CONSTRAINT_FORMAT: u32 = 39;
const DEDUPLICATED_SNAPSHOT_FORMAT: u32 = 40;
const ENCLOSURE_ENVELOPE_FORMAT: u32 = 41;
const MATING_APPROACH_FORMAT: u32 = 42;
const OPTIONAL_ENCLOSURE_FORMAT: u32 = 43;
const DATUM_MOUNTING_FEATURE_FORMAT: u32 = 44;
const CABLE_APPROACH_FORMAT: u32 = 45;
const CHANGE_REQUEST_IDENTITY_FORMAT: u32 = 46;
const CHANGE_REQUEST_OBJECTS_FORMAT: u32 = 47;
const CHANGE_REQUEST_RATIONALE_FORMAT: u32 = 48;
const CHANGE_REQUEST_DEADLINE_FORMAT: u32 = 49;
const CHANGE_REQUEST_DEPENDENCIES_FORMAT: u32 = 50;
const FROZEN_ASSEMBLY_SNAPSHOT_FORMAT: u32 = 51;
const BRANCH_ORIGIN_FORMAT: u32 = 52;
const BASELINE_LABEL_FORMAT: u32 = 53;
const BASELINE_EXCLUSION_FORMAT: u32 = 54;
const BASELINE_RETIREMENT_FORMAT: u32 = 55;
const SYMBOL_RENAME_MATCH_FORMAT: u32 = 56;
const PIN_RECONNECT_MATCH_FORMAT: u32 = 57;
const SHEET_DELETION_MATCH_FORMAT: u32 = 58;
const PARALLEL_PROPERTY_MATCH_FORMAT: u32 = 59;
const SYMBOL_RESOLUTION_REPLAY_FORMAT: u32 = 60;
const FOOTPRINT_MOVE_MATCH_FORMAT: u32 = 61;
const TRACE_REPLACEMENT_MATCH_FORMAT: u32 = 62;
const VIA_DELETION_MATCH_FORMAT: u32 = 63;
const OUTLINE_BOUNDARY_MATCH_FORMAT: u32 = 64;
const LAYOUT_LOCK_MATCH_FORMAT: u32 = 65;
const REVIEWER_ASSIGNMENT_FORMAT: u32 = 66;
const APPROVAL_QUORUM_FORMAT: u32 = 67;
const CONDITIONAL_APPROVAL_FORMAT: u32 = 68;
const REJECTION_HISTORY_FORMAT: u32 = 69;
const APPROVAL_TRANSFER_FORMAT: u32 = 70;
const TEMPLATE_SUPPLY_PORT_FORMAT: u32 = 71;
const TEMPLATE_PARAMETER_FORMAT: u32 = 72;
const NESTED_BLOCK_SELECTION_FORMAT: u32 = 73;
const BLOCK_ISOLATION_POLICY_FORMAT: u32 = 74;
const BLOCK_VERSION_PIN_FORMAT: u32 = 75;
const BLOCK_PORT_MIGRATION_FORMAT: u32 = 76;
const BLOCK_PARAMETER_MIGRATION_FORMAT: u32 = 77;
const BLOCK_INSTANCE_EXCEPTION_FORMAT: u32 = 78;
const NESTED_UPGRADE_PLAN_FORMAT: u32 = 79;
const BLOCK_UPGRADE_BATCH_FORMAT: u32 = 80;
const BUS_RANGE_FORMAT: u32 = 81;
const SPARSE_BUS_FORMAT: u32 = 82;
const BUS_CONCATENATION_FORMAT: u32 = 83;
const BUS_SLICE_CONNECTION_FORMAT: u32 = 84;
const BUS_BIT_ALIAS_FORMAT: u32 = 85;
const PIN_BANK_VOLTAGE_FORMAT: u32 = 86;
const PIN_CONFIGURATION_FORMAT: u32 = 87;
const PIN_CLOCK_INPUT_FORMAT: u32 = 88;
const PIN_PAIR_ALLOCATION_FORMAT: u32 = 89;
const PIN_PACKAGE_MIGRATION_FORMAT: u32 = 90;
const FIRMWARE_GPIO_MAP_FORMAT: u32 = 91;
const FIRMWARE_SIGNAL_POLARITY_FORMAT: u32 = 92;
const FIRMWARE_STARTUP_MODE_FORMAT: u32 = 93;
const FIRMWARE_MUX_TABLE_FORMAT: u32 = 94;
const FIRMWARE_MAP_COMPARISON_FORMAT: u32 = 95;
const RAIL_ENABLE_DEPENDENCY_FORMAT: u32 = 96;
const RAIL_SETTLING_INTERVAL_FORMAT: u32 = 97;
const RESET_RELEASE_FORMAT: u32 = 98;
const RAIL_SHUTDOWN_FORMAT: u32 = 99;
const POWER_BROWNOUT_FORMAT: u32 = 100;
const POWER_OPERATING_MODE_FORMAT: u32 = 101;
const POWER_DUTY_PROFILE_FORMAT: u32 = 102;
const POWER_CONVERTER_STAGE_FORMAT: u32 = 103;
const POWER_LOAD_GROUP_FORMAT: u32 = 104;
const POWER_SUPPLY_LIMIT_FORMAT: u32 = 105;
const BATTERY_CAPACITY_FORMAT: u32 = 106;
const BATTERY_STANDBY_LOAD_FORMAT: u32 = 107;
const BATTERY_MISSION_FORMAT: u32 = 108;
const BATTERY_RESERVE_FORMAT: u32 = 109;
const BATTERY_RUNTIME_SCENARIO_FORMAT: u32 = 110;
const DC_COPPER_BRANCH_FORMAT: u32 = 111;
const DC_PARALLEL_GROUP_FORMAT: u32 = 112;
const DC_CONTACT_RESISTANCE_FORMAT: u32 = 113;
const DC_TEMPERATURE_MODEL_FORMAT: u32 = 114;
const DC_ISLAND_STUDY_FORMAT: u32 = 115;
const DC_REFERENCE_SELECTION_FORMAT: u32 = 116;
const DC_FIXED_CURRENT_FORMAT: u32 = 117;
const DC_SOURCE_SHARING_FORMAT: u32 = 118;
const DC_VOLTAGE_LIMIT_FORMAT: u32 = 119;
const DC_CURRENT_BALANCE_FORMAT: u32 = 120;
const THERMAL_COMPONENT_LOSS_FORMAT: u32 = 121;
const THERMAL_AMBIENT_SCENARIO_FORMAT: u32 = 122;
const THERMAL_RESISTANCE_CHAIN_FORMAT: u32 = 123;
const THERMAL_SHARED_HEATSINK_FORMAT: u32 = 124;
const THERMAL_TEMPERATURE_MARGIN_FORMAT: u32 = 125;
const SPICE_LOCAL_MODEL_FILE_FORMAT: u32 = 126;
const SPICE_SUBCIRCUIT_BINDING_FORMAT: u32 = 127;
const SPICE_CORNER_SELECTION_FORMAT: u32 = 128;
const SPICE_INCLUDE_GRAPH_FORMAT: u32 = 129;
const SPICE_REDISTRIBUTION_FORMAT: u32 = 130;
const SPICE_GROUND_ALIASES_FORMAT: u32 = 131;
const SPICE_PASSIVE_VALUE_FORMAT: u32 = 132;
const SPICE_CONTROLLED_SOURCE_FORMAT: u32 = 133;
const SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT: u32 = 134;
const SPICE_SIMULATION_EXCLUSION_FORMAT: u32 = 135;
const EXPERIMENT_DC_SWEEP_FORMAT: u32 = 136;
const EXPERIMENT_AC_DECADES_FORMAT: u32 = 137;
const EXPERIMENT_TRANSIENT_SAMPLING_FORMAT: u32 = 138;
const EXPERIMENT_PARAMETER_PLAN_FORMAT: u32 = 139;
const EXPERIMENT_RUN_FORMAT: u32 = 140;
const VOLTAGE_TRACE_FORMAT: u32 = 141;
const WAVEFORM_CROSSING_FORMAT: u32 = 142;
const WAVEFORM_PULSE_WIDTH_FORMAT: u32 = 143;
const WAVEFORM_SETTLING_FORMAT: u32 = 144;
const WAVEFORM_ALIGNMENT_FORMAT: u32 = 145;
const COMPONENT_TOLERANCE_FORMAT: u32 = 146;
const CORRELATED_TOLERANCE_FORMAT: u32 = 147;
const TOLERANCE_SAMPLE_SET_FORMAT: u32 = 148;
const TOLERANCE_CORNER_PLAN_FORMAT: u32 = 149;
const TOLERANCE_YIELD_STUDY_FORMAT: u32 = 150;
const CLOCK_SOURCE_FORMAT: u32 = 151;
const CLOCK_DIVIDER_CHAIN_FORMAT: u32 = 152;
const CLOCK_FANOUT_LIMIT_FORMAT: u32 = 153;
const CLOCK_JITTER_BUDGET_FORMAT: u32 = 154;
const CLOCK_DOMAIN_CROSSING_FORMAT: u32 = 155;
const CHANNEL_CONNECTOR_DELAY_FORMAT: u32 = 156;
const CHANNEL_PACKAGE_SKEW_FORMAT: u32 = 157;
const CHANNEL_CABLE_DELAY_FORMAT: u32 = 158;
const CHANNEL_DESKEW_WINDOW_FORMAT: u32 = 159;
const CHANNEL_UNCERTAINTY_FORMAT: u32 = 160;
const FLEX_REGION_FORMAT: u32 = 161;
const FLEX_LAYER_AVAILABILITY_FORMAT: u32 = 162;
const FLEX_BEND_AXIS_FORMAT: u32 = 163;
const FLEX_BEND_RADIUS_FORMAT: u32 = 164;
const FLEX_STIFFENER_FORMAT: u32 = 165;
const FOLD_HINGE_GRAPH_FORMAT: u32 = 166;
const FOLD_POSE_FORMAT: u32 = 167;
const FOLD_COMPONENT_POSE_FORMAT: u32 = 168;
const FOLD_SEQUENCE_FORMAT: u32 = 169;
const FOLD_FLAT_RECOVERY_FORMAT: u32 = 170;
const HDI_LAMINATION_PLAN_FORMAT: u32 = 171;
const HDI_LASER_DRILL_FORMAT: u32 = 172;
const HDI_CAPTURE_STACK_FORMAT: u32 = 173;
const HDI_STAGGER_CHECK_FORMAT: u32 = 174;
const HDI_VIA_FILL_FORMAT: u32 = 175;
const COUPON_RAIL_FORMAT: u32 = 176;
const COUPON_IMPEDANCE_WITNESS_FORMAT: u32 = 177;
const COUPON_VIA_CHAIN_FORMAT: u32 = 178;
const COUPON_REGISTRATION_FORMAT: u32 = 179;
const COUPON_REMOVAL_FORMAT: u32 = 180;
const BOARD_SERIAL_BATCH_FORMAT: u32 = 181;
const PANEL_SERIAL_MAPPING_FORMAT: u32 = 182;
const SERIAL_LEGEND_FORMAT: u32 = 183;
const SERIAL_DATA_MATRIX_FORMAT: u32 = 184;
const SERIAL_RETIREMENT_FORMAT: u32 = 185;
const PROBE_COVERAGE_FORMAT: u32 = 186;
const PROBE_TIP_FORMAT: u32 = 187;
const PROBE_APPROACH_FORMAT: u32 = 188;
const PROBE_SPACING_FORMAT: u32 = 189;
const PROBE_SELECTION_FORMAT: u32 = 190;
const FIXTURE_DATUM_FORMAT: u32 = 191;
const FIXTURE_SPRING_FORMAT: u32 = 192;
const FIXTURE_SUPPORT_FORMAT: u32 = 193;
const FIXTURE_FORCE_FORMAT: u32 = 194;
const FIXTURE_DRILL_FORMAT: u32 = 195;
const FLYING_PROBE_REACH_FORMAT: u32 = 196;
const FLYING_PROBE_LIFT_FORMAT: u32 = 197;
const FLYING_PROBE_VISIT_FORMAT: u32 = 198;
const FLYING_PROBE_CONTINUITY_FORMAT: u32 = 199;
const FLYING_PROBE_ISOLATION_FORMAT: u32 = 200;
const BSDL_PACKAGE_MAP_FORMAT: u32 = 201;
const BOUNDARY_SCAN_CHAIN_FORMAT: u32 = 202;
const BOUNDARY_SCAN_INSTRUCTION_FORMAT: u32 = 203;
const BOUNDARY_SCAN_BYPASS_FORMAT: u32 = 204;
const BOUNDARY_SCAN_OUTPUT_STATES_FORMAT: u32 = 205;
const FUNCTIONAL_RESOURCE_FORMAT: u32 = 206;
const FUNCTIONAL_STIMULUS_FORMAT: u32 = 207;
const FUNCTIONAL_WINDOW_FORMAT: u32 = 208;
const FUNCTIONAL_RETRY_FORMAT: u32 = 209;
const FUNCTIONAL_CLEANUP_FORMAT: u32 = 210;
const TEST_RESULT_STATION_FORMAT: u32 = 211;
const TEST_RESULT_CALIBRATION_FORMAT: u32 = 212;
const TEST_RESULT_INGESTION_FORMAT: u32 = 213;
const TEST_RESULT_FAILURE_FORMAT: u32 = 214;
const TEST_RESULT_RETEST_FORMAT: u32 = 215;
const LINE_FEEDER_FORMAT: u32 = 216;
const LINE_NOZZLE_FORMAT: u32 = 217;
const LINE_REEL_FORMAT: u32 = 218;
const LINE_TRAY_FORMAT: u32 = 219;
const LINE_CHANGEOVER_FORMAT: u32 = 220;
const PRINTING_SQUEEGEE_FORMAT: u32 = 221;
const PRINTING_VOLUME_FORMAT: u32 = 222;
const PRINTING_TRANSFER_FORMAT: u32 = 223;
const PRINTING_IMBALANCE_FORMAT: u32 = 224;
const PRINTING_INSPECTION_FORMAT: u32 = 225;

fn has_pad_layer_overrides(board: &Board) -> bool {
    if board
        .saved_footprints()
        .any(|fp| fp.pads.values().any(|pad| !pad.layer_overrides.is_empty()))
    {
        return true;
    }
    board.components.values().any(|component| {
        let stacked = |pad: &crate::model::Pad| !pad.layer_overrides.is_empty();
        component.pads.values().any(stacked)
            || component
                .local_geometry
                .as_ref()
                .is_some_and(|local| local.pads.values().any(stacked))
    })
}

fn has_face_apertures(board: &Board, uses: fn(crate::apertures::Settings) -> bool) -> bool {
    let has_face =
        |pad: &crate::model::Pad| uses(pad.aperture_defaults) || uses(pad.aperture_overrides);
    board
        .saved_footprints()
        .any(|fp| fp.pads.values().any(|pad| uses(pad.apertures)))
        || board.components.values().any(|component| {
            component.pads.values().any(has_face)
                || component
                    .local_geometry
                    .as_ref()
                    .is_some_and(|local| local.pads.values().any(has_face))
        })
}

pub(crate) fn supported_format_range() -> [u32; 2] {
    let maximum = format_features(&Board::default())
        .into_iter()
        .map(|(format, _, _)| format)
        .max()
        .unwrap_or(TWO_LAYER_FORMAT);
    [TWO_LAYER_FORMAT, maximum.max(DEDUPLICATED_SNAPSHOT_FORMAT)]
}

/// Inspect only a project's version header so a newer unsupported history can receive guidance
/// without loading it or creating a downgraded copy.
pub(crate) fn compatibility_preview(path: &std::path::Path) -> Result<serde_json::Value> {
    let document: serde_json::Value =
        serde_json::from_reader(std::io::BufReader::new(File::open(path)?))?;
    let format = document
        .get("format")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or("project format header is invalid")?;
    let [minimum, maximum] = supported_format_range();
    let supported = matches!(
        format,
        TWO_LAYER_FORMAT
            | MULTILAYER_FORMAT
            | NATIVE_ARC_TRACK_FORMAT
            | INNER_COPPER_POUR_FORMAT
            | POLYGONAL_POUR_CUTOUT_FORMAT
            | PASTE_APERTURE_WEB_FORMAT
            | HIERARCHICAL_NET_BINDING_FORMAT
            | SCOPED_KEEPOUT_FORMAT
            | PER_LAYER_PAD_FORMAT
            | FACE_MASK_FORMAT
            | FACE_PASTE_FORMAT
            | FACE_MASK_PRESENCE_FORMAT
            | LAYER_SCOPED_KEEPOUT_FORMAT
            | CONNECTED_POUR_AREA_FORMAT
            | POUR_OPENING_FORMAT
            | MINIMUM_THERMAL_SPOKES_FORMAT
            | PAD_RELATIVE_THERMAL_FORMAT
            | PAD_POUR_OVERRIDE_FORMAT
            | VIA_POUR_RELIEF_FORMAT
            | TRACK_TAPER_FORMAT
            | SHEET_TEMPLATE_FORMAT
            | TEMPLATE_INSTANCE_FORMAT
            | TEMPLATE_REFERENCE_FORMAT
            | TEMPLATE_PROJECTION_FORMAT
            | IMPORTED_MODELS_FORMAT
            | MECHANICAL_REGIONS_FORMAT
            | MATING_CLEARANCES_FORMAT
            | PHYSICAL_STACKUP_FORMAT
            | STACKUP_REFERENCES_FORMAT
            | FABRICATION_RULES_FORMAT
            | STENCIL_GRID_FORMAT
            | PASTE_EXCLUSIONS_FORMAT
            | ASSEMBLY_VARIANT_VALUE_FORMAT
            | ASSEMBLY_VARIANT_ALTERNATE_FORMAT
            | ASSEMBLY_DATUM_FORMAT
            | BOTTOM_PLACEMENT_FORMAT
            | PLACEMENT_GROUP_FORMAT
            | PLACEMENT_CONSTRAINT_FORMAT
            | PAIR_TERMINALS_FORMAT
            | DEDUPLICATED_SNAPSHOT_FORMAT
            | ENCLOSURE_ENVELOPE_FORMAT
            | MATING_APPROACH_FORMAT
            | OPTIONAL_ENCLOSURE_FORMAT
            | DATUM_MOUNTING_FEATURE_FORMAT
            | CABLE_APPROACH_FORMAT
            | CHANGE_REQUEST_IDENTITY_FORMAT
            | CHANGE_REQUEST_OBJECTS_FORMAT
            | CHANGE_REQUEST_RATIONALE_FORMAT
            | CHANGE_REQUEST_DEADLINE_FORMAT
            | CHANGE_REQUEST_DEPENDENCIES_FORMAT
            | FROZEN_ASSEMBLY_SNAPSHOT_FORMAT
            | BRANCH_ORIGIN_FORMAT
            | BASELINE_LABEL_FORMAT
            | BASELINE_EXCLUSION_FORMAT
            | BASELINE_RETIREMENT_FORMAT
            | SYMBOL_RENAME_MATCH_FORMAT
            | PIN_RECONNECT_MATCH_FORMAT
            | SHEET_DELETION_MATCH_FORMAT
            | PARALLEL_PROPERTY_MATCH_FORMAT
            | SYMBOL_RESOLUTION_REPLAY_FORMAT
            | FOOTPRINT_MOVE_MATCH_FORMAT
            | TRACE_REPLACEMENT_MATCH_FORMAT
            | VIA_DELETION_MATCH_FORMAT
            | OUTLINE_BOUNDARY_MATCH_FORMAT
            | LAYOUT_LOCK_MATCH_FORMAT
            | REVIEWER_ASSIGNMENT_FORMAT
            | APPROVAL_QUORUM_FORMAT
            | CONDITIONAL_APPROVAL_FORMAT
            | REJECTION_HISTORY_FORMAT
            | APPROVAL_TRANSFER_FORMAT
            | TEMPLATE_SUPPLY_PORT_FORMAT
            | TEMPLATE_PARAMETER_FORMAT
            | NESTED_BLOCK_SELECTION_FORMAT
            | BLOCK_ISOLATION_POLICY_FORMAT
            | BLOCK_VERSION_PIN_FORMAT
            | BLOCK_PORT_MIGRATION_FORMAT
            | BLOCK_PARAMETER_MIGRATION_FORMAT
            | BLOCK_INSTANCE_EXCEPTION_FORMAT
            | NESTED_UPGRADE_PLAN_FORMAT
            | BLOCK_UPGRADE_BATCH_FORMAT
            | BUS_RANGE_FORMAT
            | SPARSE_BUS_FORMAT
            | BUS_CONCATENATION_FORMAT
            | BUS_SLICE_CONNECTION_FORMAT
            | BUS_BIT_ALIAS_FORMAT
            | PIN_BANK_VOLTAGE_FORMAT
            | PIN_CONFIGURATION_FORMAT
            | PIN_CLOCK_INPUT_FORMAT
            | PIN_PAIR_ALLOCATION_FORMAT
            | PIN_PACKAGE_MIGRATION_FORMAT
            | FIRMWARE_GPIO_MAP_FORMAT
            | FIRMWARE_SIGNAL_POLARITY_FORMAT
            | FIRMWARE_STARTUP_MODE_FORMAT
            | FIRMWARE_MUX_TABLE_FORMAT
            | FIRMWARE_MAP_COMPARISON_FORMAT
            | RAIL_ENABLE_DEPENDENCY_FORMAT
            | RAIL_SETTLING_INTERVAL_FORMAT
            | RESET_RELEASE_FORMAT
            | RAIL_SHUTDOWN_FORMAT
            | POWER_BROWNOUT_FORMAT
            | POWER_OPERATING_MODE_FORMAT
            | POWER_DUTY_PROFILE_FORMAT
            | POWER_CONVERTER_STAGE_FORMAT
            | POWER_LOAD_GROUP_FORMAT
            | POWER_SUPPLY_LIMIT_FORMAT
            | BATTERY_CAPACITY_FORMAT
            | BATTERY_STANDBY_LOAD_FORMAT
            | BATTERY_MISSION_FORMAT
            | BATTERY_RESERVE_FORMAT
            | BATTERY_RUNTIME_SCENARIO_FORMAT
            | DC_COPPER_BRANCH_FORMAT
            | DC_PARALLEL_GROUP_FORMAT
            | DC_CONTACT_RESISTANCE_FORMAT
            | DC_TEMPERATURE_MODEL_FORMAT
            | DC_ISLAND_STUDY_FORMAT
            | DC_REFERENCE_SELECTION_FORMAT
            | DC_FIXED_CURRENT_FORMAT
            | DC_SOURCE_SHARING_FORMAT
            | DC_VOLTAGE_LIMIT_FORMAT
            | DC_CURRENT_BALANCE_FORMAT
            | THERMAL_COMPONENT_LOSS_FORMAT
            | THERMAL_AMBIENT_SCENARIO_FORMAT
            | THERMAL_RESISTANCE_CHAIN_FORMAT
            | THERMAL_SHARED_HEATSINK_FORMAT
            | THERMAL_TEMPERATURE_MARGIN_FORMAT
            | SPICE_LOCAL_MODEL_FILE_FORMAT
            | SPICE_SUBCIRCUIT_BINDING_FORMAT
            | SPICE_CORNER_SELECTION_FORMAT
            | SPICE_INCLUDE_GRAPH_FORMAT
            | SPICE_REDISTRIBUTION_FORMAT
            | SPICE_GROUND_ALIASES_FORMAT
            | SPICE_PASSIVE_VALUE_FORMAT
            | SPICE_CONTROLLED_SOURCE_FORMAT
            | SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT
            | SPICE_SIMULATION_EXCLUSION_FORMAT
            | EXPERIMENT_DC_SWEEP_FORMAT
            | EXPERIMENT_AC_DECADES_FORMAT
            | EXPERIMENT_TRANSIENT_SAMPLING_FORMAT
            | EXPERIMENT_PARAMETER_PLAN_FORMAT
            | EXPERIMENT_RUN_FORMAT
            | VOLTAGE_TRACE_FORMAT
            | WAVEFORM_CROSSING_FORMAT
            | WAVEFORM_PULSE_WIDTH_FORMAT
            | WAVEFORM_SETTLING_FORMAT
            | WAVEFORM_ALIGNMENT_FORMAT
            | COMPONENT_TOLERANCE_FORMAT
            | CORRELATED_TOLERANCE_FORMAT
            | TOLERANCE_SAMPLE_SET_FORMAT
            | TOLERANCE_CORNER_PLAN_FORMAT
            | TOLERANCE_YIELD_STUDY_FORMAT
            | CLOCK_SOURCE_FORMAT
            | CLOCK_DIVIDER_CHAIN_FORMAT
            | CLOCK_FANOUT_LIMIT_FORMAT
            | CLOCK_JITTER_BUDGET_FORMAT
            | CLOCK_DOMAIN_CROSSING_FORMAT
            | CHANNEL_CONNECTOR_DELAY_FORMAT
            | CHANNEL_PACKAGE_SKEW_FORMAT
            | CHANNEL_CABLE_DELAY_FORMAT
            | CHANNEL_DESKEW_WINDOW_FORMAT
            | CHANNEL_UNCERTAINTY_FORMAT
            | FLEX_REGION_FORMAT
            | FLEX_LAYER_AVAILABILITY_FORMAT
            | FLEX_BEND_AXIS_FORMAT
            | FLEX_BEND_RADIUS_FORMAT
            | FLEX_STIFFENER_FORMAT
            | FOLD_HINGE_GRAPH_FORMAT
            | FOLD_POSE_FORMAT
            | FOLD_COMPONENT_POSE_FORMAT
            | FOLD_SEQUENCE_FORMAT
            | FOLD_FLAT_RECOVERY_FORMAT
            | HDI_LAMINATION_PLAN_FORMAT
            | HDI_LASER_DRILL_FORMAT
            | HDI_CAPTURE_STACK_FORMAT
            | HDI_STAGGER_CHECK_FORMAT
            | HDI_VIA_FILL_FORMAT
            | COUPON_RAIL_FORMAT
            | COUPON_IMPEDANCE_WITNESS_FORMAT
            | COUPON_VIA_CHAIN_FORMAT
            | COUPON_REGISTRATION_FORMAT
            | COUPON_REMOVAL_FORMAT
            | BOARD_SERIAL_BATCH_FORMAT
            | PANEL_SERIAL_MAPPING_FORMAT
            | SERIAL_LEGEND_FORMAT
            | SERIAL_DATA_MATRIX_FORMAT
            | SERIAL_RETIREMENT_FORMAT
            | PROBE_COVERAGE_FORMAT
            | PROBE_TIP_FORMAT
            | PROBE_APPROACH_FORMAT
            | PROBE_SPACING_FORMAT
            | PROBE_SELECTION_FORMAT
            | FIXTURE_DATUM_FORMAT
            | FIXTURE_SPRING_FORMAT
            | FIXTURE_SUPPORT_FORMAT
            | FIXTURE_FORCE_FORMAT
            | FIXTURE_DRILL_FORMAT
            | FLYING_PROBE_REACH_FORMAT
            | FLYING_PROBE_LIFT_FORMAT
            | FLYING_PROBE_VISIT_FORMAT
            | FLYING_PROBE_CONTINUITY_FORMAT
            | FLYING_PROBE_ISOLATION_FORMAT
            | BSDL_PACKAGE_MAP_FORMAT
            | BOUNDARY_SCAN_CHAIN_FORMAT
            | BOUNDARY_SCAN_INSTRUCTION_FORMAT
            | BOUNDARY_SCAN_BYPASS_FORMAT
            | BOUNDARY_SCAN_OUTPUT_STATES_FORMAT
            | FUNCTIONAL_RESOURCE_FORMAT
            | FUNCTIONAL_STIMULUS_FORMAT
            | FUNCTIONAL_WINDOW_FORMAT
            | FUNCTIONAL_RETRY_FORMAT
            | FUNCTIONAL_CLEANUP_FORMAT
            | TEST_RESULT_STATION_FORMAT
            | TEST_RESULT_CALIBRATION_FORMAT
            | TEST_RESULT_INGESTION_FORMAT
            | TEST_RESULT_FAILURE_FORMAT
            | TEST_RESULT_RETEST_FORMAT
            | LINE_FEEDER_FORMAT
            | LINE_NOZZLE_FORMAT
            | LINE_REEL_FORMAT
            | LINE_TRAY_FORMAT
            | LINE_CHANGEOVER_FORMAT
            | PRINTING_SQUEEGEE_FORMAT
            | PRINTING_VOLUME_FORMAT
            | PRINTING_TRANSFER_FORMAT
            | PRINTING_IMBALANCE_FORMAT
            | PRINTING_INSPECTION_FORMAT
    );
    let compatible = format >= minimum && format <= maximum && supported;
    Ok(serde_json::json!({
        "source_format": format,
        "supported_format_range": [minimum, maximum],
        "compatible": compatible,
        "format_gap": format.saturating_sub(maximum),
        "reader_version": env!("CARGO_PKG_VERSION"),
        "guidance": if compatible { "This project format is supported by the current reader." }
            else if format > maximum { "Use an Etchline reader that supports this project format; do not rewrite the source history." }
            else { "This project format is not recognized by the current reader." },
        "creates_output": false
    }))
}

pub(crate) fn snapshot_digest(board: &Board) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, board)?;
    Ok(format!("{:x}", digest.finalize()))
}

fn format_features(board: &Board) -> [(u32, &'static str, bool); 223] {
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
        (
            PER_LAYER_PAD_FORMAT,
            "per_layer_pad_lands",
            has_pad_layer_overrides(board),
        ),
        (
            FACE_MASK_FORMAT,
            "face_mask_margins",
            has_face_apertures(board, crate::apertures::Settings::has_face_mask),
        ),
        (
            FACE_PASTE_FORMAT,
            "face_paste_margins",
            has_face_apertures(board, crate::apertures::Settings::has_face_paste),
        ),
        (
            FACE_MASK_PRESENCE_FORMAT,
            "face_mask_presence",
            has_face_apertures(board, crate::apertures::Settings::has_face_mask_presence),
        ),
        (
            LAYER_SCOPED_KEEPOUT_FORMAT,
            "layer_scoped_keepouts",
            board
                .keepouts
                .values()
                .any(|keepout| keepout.layer_names().is_some()),
        ),
        (
            CONNECTED_POUR_AREA_FORMAT,
            "minimum_connected_pour_area",
            board.dfm_rules.minimum_connected_pour_area_um2.is_some(),
        ),
        (
            POUR_OPENING_FORMAT,
            "minimum_pour_width",
            board
                .pour
                .iter()
                .chain(board.pours.values())
                .any(|pour| pour.minimum_width_um.is_some()),
        ),
        (
            MINIMUM_THERMAL_SPOKES_FORMAT,
            "minimum_thermal_spokes",
            board.dfm_rules.minimum_thermal_spokes.is_some(),
        ),
        (
            PAD_RELATIVE_THERMAL_FORMAT,
            "pad_relative_thermal_spokes",
            board
                .pour
                .iter()
                .chain(board.pours.values())
                .any(|pour| pour.thermal_spokes == Some(crate::pour::ThermalSpokes::PadRelative)),
        ),
        (
            PAD_POUR_OVERRIDE_FORMAT,
            "pour_pad_connection_overrides",
            board
                .pour
                .iter()
                .chain(board.pours.values())
                .any(|pour| !pour.pad_overrides.is_empty()),
        ),
        (
            VIA_POUR_RELIEF_FORMAT,
            "pour_via_connection",
            board
                .pour
                .iter()
                .chain(board.pours.values())
                .any(|pour| pour.via_connection.is_some()),
        ),
        (
            TRACK_TAPER_FORMAT,
            "tapered_tracks",
            board
                .tracks
                .values()
                .any(|track| track.taper_end_width_um.is_some()),
        ),
        (
            PAIR_TERMINALS_FORMAT,
            "differential_pair_terminals",
            board
                .differential_pairs
                .values()
                .any(|pair| pair.terminals.is_some()),
        ),
        (
            SHEET_TEMPLATE_FORMAT,
            "schematic_templates",
            board.schematic.has_templates(),
        ),
        (
            TEMPLATE_INSTANCE_FORMAT,
            "schematic_template_instances",
            board.schematic.has_template_instances(),
        ),
        (
            TEMPLATE_REFERENCE_FORMAT,
            "schematic_template_references",
            board.schematic.has_template_references(),
        ),
        (
            TEMPLATE_PROJECTION_FORMAT,
            "schematic_template_projection",
            board.schematic.has_template_projection(),
        ),
        (
            IMPORTED_MODELS_FORMAT,
            "imported_models",
            !board.imported_models.is_empty(),
        ),
        (
            MECHANICAL_REGIONS_FORMAT,
            "mechanical_regions",
            !board.mechanical.is_empty(),
        ),
        (
            MATING_CLEARANCES_FORMAT,
            "mating_clearances",
            !board.mechanical.mating_clearances.is_empty(),
        ),
        (
            ENCLOSURE_ENVELOPE_FORMAT,
            "enclosure_envelopes",
            !board.mechanical.enclosure_envelopes.is_empty(),
        ),
        (
            OPTIONAL_ENCLOSURE_FORMAT,
            "optional_enclosure_parts",
            board
                .mechanical
                .enclosure_envelopes
                .values()
                .any(|envelope| !envelope.enabled),
        ),
        (
            DATUM_MOUNTING_FEATURE_FORMAT,
            "datum_local_mounting_features",
            !board.mechanical.mounting_features.is_empty(),
        ),
        (
            PRINTING_INSPECTION_FORMAT,
            "printing_inspection_correlation",
            board.printing_fixture.has_print_inspections(),
        ),
        (
            PRINTING_IMBALANCE_FORMAT,
            "printing_deposit_imbalance",
            board.printing_fixture.has_deposit_imbalances(),
        ),
        (
            PRINTING_TRANSFER_FORMAT,
            "printing_transfer_efficiency",
            board.printing_fixture.has_transfer_efficiencies(),
        ),
        (
            PRINTING_VOLUME_FORMAT,
            "printing_paste_volume_estimates",
            board.printing_fixture.has_paste_volumes(),
        ),
        (
            PRINTING_SQUEEGEE_FORMAT,
            "printing_squeegee_travel_limits",
            board.printing_fixture.has_squeegee_limits(),
        ),
        (
            LINE_CHANGEOVER_FORMAT,
            "line_changeover_counts",
            board.line_fixture.has_changeovers(),
        ),
        (
            LINE_TRAY_FORMAT,
            "line_tray_pocket_indexing",
            board.line_fixture.has_tray_pockets(),
        ),
        (
            LINE_REEL_FORMAT,
            "line_reel_orientation_offsets",
            board.line_fixture.has_reel_offsets(),
        ),
        (
            LINE_NOZZLE_FORMAT,
            "line_nozzle_compatibility",
            board.line_fixture.has_nozzles(),
        ),
        (
            LINE_FEEDER_FORMAT,
            "line_feeder_slots",
            board.line_fixture.has_feeder_slots(),
        ),
        (
            TEST_RESULT_RETEST_FORMAT,
            "test_result_retest_lineages",
            board.test_results.has_retest_lineages(),
        ),
        (
            TEST_RESULT_FAILURE_FORMAT,
            "test_result_failure_localizations",
            board.test_results.has_failure_localizations(),
        ),
        (
            TEST_RESULT_INGESTION_FORMAT,
            "test_result_unit_ingestion",
            board.test_results.has_unit_results(),
        ),
        (
            TEST_RESULT_CALIBRATION_FORMAT,
            "test_result_calibration_expiries",
            board.test_results.has_calibration_expiries(),
        ),
        (
            TEST_RESULT_STATION_FORMAT,
            "test_result_station_identities",
            board.test_results.has_station_identities(),
        ),
        (
            FUNCTIONAL_CLEANUP_FORMAT,
            "functional_cleanup_steps",
            board.functional_fixture.has_cleanup_steps(),
        ),
        (
            FUNCTIONAL_RETRY_FORMAT,
            "functional_retry_rules",
            board.functional_fixture.has_retry_rules(),
        ),
        (
            FUNCTIONAL_WINDOW_FORMAT,
            "functional_measurement_windows",
            board.functional_fixture.has_measurement_windows(),
        ),
        (
            FUNCTIONAL_STIMULUS_FORMAT,
            "functional_stimulus_limits",
            board.functional_fixture.has_stimulus_limits(),
        ),
        (
            FUNCTIONAL_RESOURCE_FORMAT,
            "functional_resource_bindings",
            board.functional_fixture.has_resource_bindings(),
        ),
        (
            BOUNDARY_SCAN_OUTPUT_STATES_FORMAT,
            "boundary_scan_output_states",
            board.boundary_scan.has_output_states(),
        ),
        (
            BOUNDARY_SCAN_BYPASS_FORMAT,
            "boundary_scan_bypass_plans",
            board.boundary_scan.has_bypass_plans(),
        ),
        (
            BOUNDARY_SCAN_INSTRUCTION_FORMAT,
            "boundary_scan_instruction_lengths",
            board.boundary_scan.has_instruction_lengths(),
        ),
        (
            BOUNDARY_SCAN_CHAIN_FORMAT,
            "boundary_scan_chains",
            board.boundary_scan.has_scan_chains(),
        ),
        (
            BSDL_PACKAGE_MAP_FORMAT,
            "bsdl_package_maps",
            board.boundary_scan.has_package_maps(),
        ),
        (
            FLYING_PROBE_ISOLATION_FORMAT,
            "flying_probe_isolation",
            board.flying_probe.has_isolation_checks(),
        ),
        (
            FLYING_PROBE_CONTINUITY_FORMAT,
            "flying_probe_continuity",
            board.flying_probe.has_continuity_checks(),
        ),
        (
            FLYING_PROBE_VISIT_FORMAT,
            "flying_probe_visit_order",
            board.flying_probe.has_visit_plans(),
        ),
        (
            FLYING_PROBE_LIFT_FORMAT,
            "flying_probe_lift_heights",
            board.flying_probe.has_lift_plans(),
        ),
        (
            FLYING_PROBE_REACH_FORMAT,
            "flying_probe_head_reach",
            board.flying_probe.has_reach_plans(),
        ),
        (
            FIXTURE_DRILL_FORMAT,
            "fixture_drill_charts",
            board.test_fixture.has_drill_charts(),
        ),
        (
            FIXTURE_FORCE_FORMAT,
            "fixture_probe_force",
            board.test_fixture.has_force_budgets(),
        ),
        (
            FIXTURE_SUPPORT_FORMAT,
            "fixture_support_posts",
            board.test_fixture.has_support_posts(),
        ),
        (
            FIXTURE_SPRING_FORMAT,
            "fixture_spring_travel",
            board.test_fixture.has_spring_checks(),
        ),
        (
            FIXTURE_DATUM_FORMAT,
            "fixture_plate_datums",
            board.test_fixture.has_datums(),
        ),
        (
            PROBE_SELECTION_FORMAT,
            "probe_setup_selection",
            board.probe_planning.has_selection_plans(),
        ),
        (
            PROBE_SPACING_FORMAT,
            "probe_spacing_checks",
            board.probe_planning.has_spacing_checks(),
        ),
        (
            PROBE_APPROACH_FORMAT,
            "probe_approach_sides",
            board.probe_planning.has_approach_checks(),
        ),
        (
            PROBE_TIP_FORMAT,
            "probe_tip_clearance",
            board.probe_planning.has_tip_checks(),
        ),
        (
            PROBE_COVERAGE_FORMAT,
            "probe_coverage_objectives",
            board.probe_planning.has_coverage_objectives(),
        ),
        (
            SERIAL_RETIREMENT_FORMAT,
            "serial_retirements",
            board.board_serials.has_retirements(),
        ),
        (
            SERIAL_DATA_MATRIX_FORMAT,
            "serial_data_matrix_marks",
            board.board_serials.has_matrix_marks(),
        ),
        (
            SERIAL_LEGEND_FORMAT,
            "serial_legends",
            board.board_serials.has_legends(),
        ),
        (
            PANEL_SERIAL_MAPPING_FORMAT,
            "panel_serial_mappings",
            board.board_serials.has_panel_mappings(),
        ),
        (
            BOARD_SERIAL_BATCH_FORMAT,
            "board_serial_batches",
            board.board_serials.has_batches(),
        ),
        (
            COUPON_REMOVAL_FORMAT,
            "coupon_removal_boundaries",
            board.fabrication_coupons.has_removal_boundaries(),
        ),
        (
            COUPON_REGISTRATION_FORMAT,
            "coupon_registration_patterns",
            board.fabrication_coupons.has_registration_patterns(),
        ),
        (
            COUPON_VIA_CHAIN_FORMAT,
            "coupon_via_chains",
            board.fabrication_coupons.has_via_chains(),
        ),
        (
            COUPON_IMPEDANCE_WITNESS_FORMAT,
            "coupon_impedance_witnesses",
            board.fabrication_coupons.has_impedance_witnesses(),
        ),
        (
            COUPON_RAIL_FORMAT,
            "coupon_rails",
            board.fabrication_coupons.has_rails(),
        ),
        (
            HDI_VIA_FILL_FORMAT,
            "hdi_via_fill_requirements",
            board.hdi_construction.has_fill_requirements(),
        ),
        (
            HDI_STAGGER_CHECK_FORMAT,
            "hdi_stagger_checks",
            board.hdi_construction.has_stagger_checks(),
        ),
        (
            HDI_CAPTURE_STACK_FORMAT,
            "hdi_capture_stacks",
            board.hdi_construction.has_capture_stacks(),
        ),
        (
            HDI_LASER_DRILL_FORMAT,
            "hdi_laser_drills",
            board.hdi_construction.has_laser_drills(),
        ),
        (
            HDI_LAMINATION_PLAN_FORMAT,
            "hdi_lamination_plans",
            board.hdi_construction.has_lamination_plans(),
        ),
        (
            FOLD_FLAT_RECOVERY_FORMAT,
            "fold_flat_recoveries",
            board.fold_inspection.has_flat_recoveries(),
        ),
        (
            FOLD_SEQUENCE_FORMAT,
            "fold_sequences",
            board.fold_inspection.has_sequences(),
        ),
        (
            FOLD_COMPONENT_POSE_FORMAT,
            "fold_component_poses",
            board.fold_inspection.has_component_poses(),
        ),
        (
            FOLD_POSE_FORMAT,
            "fold_poses",
            board.fold_inspection.has_poses(),
        ),
        (
            FOLD_HINGE_GRAPH_FORMAT,
            "fold_hinge_graphs",
            board.fold_inspection.has_hinge_graphs(),
        ),
        (
            FLEX_STIFFENER_FORMAT,
            "flex_stiffeners",
            board.flex_construction.has_stiffeners(),
        ),
        (
            FLEX_BEND_RADIUS_FORMAT,
            "flex_bend_radii",
            board.flex_construction.has_bend_radii(),
        ),
        (
            FLEX_BEND_AXIS_FORMAT,
            "flex_bend_axes",
            board.flex_construction.has_bend_axes(),
        ),
        (
            FLEX_LAYER_AVAILABILITY_FORMAT,
            "flex_layer_availability",
            board.flex_construction.has_layer_availability(),
        ),
        (
            FLEX_REGION_FORMAT,
            "flex_regions",
            board.flex_construction.has_regions(),
        ),
        (
            CHANNEL_UNCERTAINTY_FORMAT,
            "channel_uncertainty_bounds",
            board.channel_budgets.has_uncertainty_bounds(),
        ),
        (
            CHANNEL_DESKEW_WINDOW_FORMAT,
            "channel_deskew_windows",
            board.channel_budgets.has_deskew_windows(),
        ),
        (
            CHANNEL_CABLE_DELAY_FORMAT,
            "channel_cable_delays",
            board.channel_budgets.has_cable_delays(),
        ),
        (
            CHANNEL_PACKAGE_SKEW_FORMAT,
            "channel_package_skews",
            board.channel_budgets.has_package_skews(),
        ),
        (
            CHANNEL_CONNECTOR_DELAY_FORMAT,
            "channel_connector_delays",
            board.channel_budgets.has_connector_delays(),
        ),
        (
            CLOCK_DOMAIN_CROSSING_FORMAT,
            "clock_domain_crossings",
            board.clock_distribution.has_domain_crossings(),
        ),
        (
            CLOCK_JITTER_BUDGET_FORMAT,
            "clock_jitter_budgets",
            board.clock_distribution.has_jitter_budgets(),
        ),
        (
            CLOCK_FANOUT_LIMIT_FORMAT,
            "clock_fanout_limits",
            board.clock_distribution.has_fanout_limits(),
        ),
        (
            CLOCK_DIVIDER_CHAIN_FORMAT,
            "clock_divider_chains",
            board.clock_distribution.has_divider_chains(),
        ),
        (
            CLOCK_SOURCE_FORMAT,
            "clock_sources",
            board.clock_distribution.has_sources(),
        ),
        (
            TOLERANCE_YIELD_STUDY_FORMAT,
            "tolerance_yield_studies",
            board.tolerance_studies.has_yield_studies(),
        ),
        (
            TOLERANCE_CORNER_PLAN_FORMAT,
            "tolerance_corner_plans",
            board.tolerance_studies.has_corner_plans(),
        ),
        (
            TOLERANCE_SAMPLE_SET_FORMAT,
            "tolerance_sample_sets",
            board.tolerance_studies.has_sample_sets(),
        ),
        (
            CORRELATED_TOLERANCE_FORMAT,
            "correlated_tolerances",
            board.tolerance_studies.has_correlations(),
        ),
        (
            COMPONENT_TOLERANCE_FORMAT,
            "component_tolerance_ranges",
            board.tolerance_studies.has_ranges(),
        ),
        (
            WAVEFORM_ALIGNMENT_FORMAT,
            "waveform_alignments",
            board.waveforms.has_alignments(),
        ),
        (
            WAVEFORM_SETTLING_FORMAT,
            "waveform_settling_checks",
            board.waveforms.has_settling_checks(),
        ),
        (
            WAVEFORM_PULSE_WIDTH_FORMAT,
            "waveform_pulse_widths",
            board.waveforms.has_pulse_widths(),
        ),
        (
            WAVEFORM_CROSSING_FORMAT,
            "waveform_crossings",
            board.waveforms.has_crossings(),
        ),
        (
            VOLTAGE_TRACE_FORMAT,
            "voltage_traces",
            board.waveforms.has_traces(),
        ),
        (
            EXPERIMENT_RUN_FORMAT,
            "experiment_runs",
            board.experiments.has_runs(),
        ),
        (
            EXPERIMENT_PARAMETER_PLAN_FORMAT,
            "experiment_parameter_plans",
            board.experiments.has_parameter_plans(),
        ),
        (
            EXPERIMENT_TRANSIENT_SAMPLING_FORMAT,
            "experiment_transient_sampling",
            board.experiments.has_transient_samples(),
        ),
        (
            EXPERIMENT_AC_DECADES_FORMAT,
            "experiment_ac_decades",
            board.experiments.has_ac_decades(),
        ),
        (
            EXPERIMENT_DC_SWEEP_FORMAT,
            "experiment_dc_sweeps",
            board.experiments.has_dc_sweeps(),
        ),
        (
            SPICE_SIMULATION_EXCLUSION_FORMAT,
            "spice_simulation_exclusions",
            board.spice_netlists.has_simulation_exclusions(),
        ),
        (
            SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT,
            "spice_hierarchical_subcircuits",
            board.spice_netlists.has_hierarchical_subcircuits(),
        ),
        (
            SPICE_CONTROLLED_SOURCE_FORMAT,
            "spice_controlled_sources",
            board.spice_netlists.has_controlled_sources(),
        ),
        (
            SPICE_PASSIVE_VALUE_FORMAT,
            "spice_passive_values",
            board.spice_netlists.has_passive_values(),
        ),
        (
            SPICE_GROUND_ALIASES_FORMAT,
            "spice_ground_aliases",
            board.spice_netlists.has_ground_aliases(),
        ),
        (
            SPICE_REDISTRIBUTION_FORMAT,
            "spice_model_redistribution",
            board.spice_models.has_redistribution_flags(),
        ),
        (
            SPICE_INCLUDE_GRAPH_FORMAT,
            "spice_include_graphs",
            board.spice_models.has_include_graphs(),
        ),
        (
            SPICE_CORNER_SELECTION_FORMAT,
            "spice_corner_selections",
            board.spice_models.has_corner_selections(),
        ),
        (
            SPICE_SUBCIRCUIT_BINDING_FORMAT,
            "spice_subcircuit_bindings",
            board.spice_models.has_subcircuit_bindings(),
        ),
        (
            SPICE_LOCAL_MODEL_FILE_FORMAT,
            "spice_local_model_files",
            !board.spice_models.is_empty(),
        ),
        (
            THERMAL_TEMPERATURE_MARGIN_FORMAT,
            "thermal_temperature_margins",
            board.thermal_estimates.has_temperature_margins(),
        ),
        (
            THERMAL_SHARED_HEATSINK_FORMAT,
            "thermal_shared_heatsinks",
            board.thermal_estimates.has_shared_heatsinks(),
        ),
        (
            THERMAL_RESISTANCE_CHAIN_FORMAT,
            "thermal_resistance_chains",
            board.thermal_estimates.has_resistance_chains(),
        ),
        (
            THERMAL_AMBIENT_SCENARIO_FORMAT,
            "thermal_ambient_scenarios",
            board.thermal_estimates.has_ambient_scenarios(),
        ),
        (
            THERMAL_COMPONENT_LOSS_FORMAT,
            "thermal_component_losses",
            board.thermal_estimates.has_component_losses(),
        ),
        (
            DC_CURRENT_BALANCE_FORMAT,
            "dc_current_balance_checks",
            board.dc_networks.has_current_balance_checks(),
        ),
        (
            DC_VOLTAGE_LIMIT_FORMAT,
            "dc_voltage_limits",
            board.dc_networks.has_voltage_limits(),
        ),
        (
            DC_SOURCE_SHARING_FORMAT,
            "dc_source_sharing",
            board.dc_networks.has_source_sharing(),
        ),
        (
            DC_FIXED_CURRENT_FORMAT,
            "dc_fixed_current_studies",
            board.dc_networks.has_fixed_current_studies(),
        ),
        (
            DC_REFERENCE_SELECTION_FORMAT,
            "dc_voltage_reference_selections",
            board.dc_networks.has_reference_selections(),
        ),
        (
            DC_ISLAND_STUDY_FORMAT,
            "dc_island_studies",
            board.dc_networks.has_island_studies(),
        ),
        (
            DC_TEMPERATURE_MODEL_FORMAT,
            "dc_temperature_models",
            board.dc_networks.has_temperature_models(),
        ),
        (
            DC_CONTACT_RESISTANCE_FORMAT,
            "dc_contact_resistances",
            board.dc_networks.has_contacts(),
        ),
        (
            DC_PARALLEL_GROUP_FORMAT,
            "dc_parallel_groups",
            board.dc_networks.has_parallel_groups(),
        ),
        (
            DC_COPPER_BRANCH_FORMAT,
            "dc_copper_branches",
            !board.dc_networks.is_empty(),
        ),
        (
            BATTERY_RUNTIME_SCENARIO_FORMAT,
            "battery_runtime_scenarios",
            board.battery_estimates.has_runtime_scenarios(),
        ),
        (
            BATTERY_RESERVE_FORMAT,
            "battery_reserve_thresholds",
            board.battery_estimates.has_reserves(),
        ),
        (
            BATTERY_MISSION_FORMAT,
            "battery_mission_profiles",
            board.battery_estimates.has_missions(),
        ),
        (
            BATTERY_STANDBY_LOAD_FORMAT,
            "battery_standby_loads",
            board.battery_estimates.has_standby_loads(),
        ),
        (
            BATTERY_CAPACITY_FORMAT,
            "battery_capacities",
            !board.battery_estimates.is_empty(),
        ),
        (
            POWER_SUPPLY_LIMIT_FORMAT,
            "power_budget_supply_limits",
            board.power_budgets.has_supply_limits(),
        ),
        (
            POWER_LOAD_GROUP_FORMAT,
            "power_budget_load_groups",
            board.power_budgets.has_load_groups(),
        ),
        (
            POWER_CONVERTER_STAGE_FORMAT,
            "power_budget_converter_stages",
            board.power_budgets.has_converter_stages(),
        ),
        (
            POWER_DUTY_PROFILE_FORMAT,
            "power_budget_duty_profiles",
            board.power_budgets.has_duty_profiles(),
        ),
        (
            POWER_OPERATING_MODE_FORMAT,
            "power_budget_operating_modes",
            !board.power_budgets.is_empty(),
        ),
        (
            POWER_BROWNOUT_FORMAT,
            "power_brownout_cases",
            board.power_sequencing.has_brownout_cases(),
        ),
        (
            RAIL_SHUTDOWN_FORMAT,
            "power_rail_shutdown_constraints",
            board.power_sequencing.has_shutdown_constraints(),
        ),
        (
            RESET_RELEASE_FORMAT,
            "power_reset_releases",
            board.power_sequencing.has_reset_releases(),
        ),
        (
            RAIL_SETTLING_INTERVAL_FORMAT,
            "power_rail_settling_intervals",
            board.power_sequencing.has_settling_intervals(),
        ),
        (
            RAIL_ENABLE_DEPENDENCY_FORMAT,
            "power_rail_enable_dependencies",
            !board.power_sequencing.is_empty(),
        ),
        (
            FIRMWARE_MAP_COMPARISON_FORMAT,
            "firmware_map_comparisons",
            board.firmware_interface.has_map_comparisons(),
        ),
        (
            FIRMWARE_MUX_TABLE_FORMAT,
            "firmware_mux_tables",
            board.firmware_interface.has_mux_tables(),
        ),
        (
            FIRMWARE_STARTUP_MODE_FORMAT,
            "firmware_startup_modes",
            board.firmware_interface.has_startup_modes(),
        ),
        (
            FIRMWARE_SIGNAL_POLARITY_FORMAT,
            "firmware_signal_polarities",
            board.firmware_interface.has_signal_polarities(),
        ),
        (
            FIRMWARE_GPIO_MAP_FORMAT,
            "firmware_gpio_maps",
            board.firmware_interface.has_gpio_maps(),
        ),
        (
            PIN_PACKAGE_MIGRATION_FORMAT,
            "pin_package_migrations",
            board.pin_plan.has_package_migrations(),
        ),
        (
            PIN_PAIR_ALLOCATION_FORMAT,
            "pin_pair_allocations",
            board.pin_plan.has_pin_pairs(),
        ),
        (
            PIN_CLOCK_INPUT_FORMAT,
            "pin_clock_inputs",
            board.pin_plan.has_clock_inputs(),
        ),
        (
            PIN_CONFIGURATION_FORMAT,
            "pin_configuration_reservations",
            board.pin_plan.has_configuration_pins(),
        ),
        (
            PIN_BANK_VOLTAGE_FORMAT,
            "pin_bank_voltages",
            board.pin_plan.has_voltage_banks(),
        ),
        (
            BUS_BIT_ALIAS_FORMAT,
            "schematic_bus_bit_aliases",
            board.schematic.has_bus_bit_aliases(),
        ),
        (
            BUS_SLICE_CONNECTION_FORMAT,
            "schematic_bus_slice_connections",
            board.schematic.has_bus_slice_connections(),
        ),
        (
            BUS_CONCATENATION_FORMAT,
            "schematic_bus_concatenations",
            board.schematic.has_bus_concatenations(),
        ),
        (
            SPARSE_BUS_FORMAT,
            "schematic_sparse_bus_members",
            board.schematic.has_sparse_bus_members(),
        ),
        (
            BUS_RANGE_FORMAT,
            "schematic_bus_ranges",
            board.schematic.has_bus_ranges(),
        ),
        (
            BLOCK_UPGRADE_BATCH_FORMAT,
            "block_upgrade_batches",
            board.schematic.has_block_upgrade_batches(),
        ),
        (
            NESTED_UPGRADE_PLAN_FORMAT,
            "nested_upgrade_plans",
            board.schematic.has_nested_upgrade_plans(),
        ),
        (
            BLOCK_INSTANCE_EXCEPTION_FORMAT,
            "block_instance_exceptions",
            board.schematic.has_block_instance_exceptions(),
        ),
        (
            BLOCK_PARAMETER_MIGRATION_FORMAT,
            "block_parameter_migrations",
            board.schematic.has_block_parameter_migrations(),
        ),
        (
            BLOCK_PORT_MIGRATION_FORMAT,
            "block_port_migrations",
            board.schematic.has_block_port_migrations(),
        ),
        (
            BLOCK_VERSION_PIN_FORMAT,
            "block_version_pins",
            board.schematic.has_block_version_pins(),
        ),
        (
            BLOCK_ISOLATION_POLICY_FORMAT,
            "block_isolation_policies",
            board.schematic.has_block_isolation_policies(),
        ),
        (
            NESTED_BLOCK_SELECTION_FORMAT,
            "nested_block_selections",
            board.schematic.has_nested_block_selections(),
        ),
        (
            TEMPLATE_PARAMETER_FORMAT,
            "template_parameters",
            board.schematic.has_template_parameters(),
        ),
        (
            TEMPLATE_SUPPLY_PORT_FORMAT,
            "template_supply_ports",
            board.schematic.has_template_supply_ports(),
        ),
        (
            APPROVAL_TRANSFER_FORMAT,
            "approval_transfers",
            !board.approval_transfers.is_empty(),
        ),
        (
            REJECTION_HISTORY_FORMAT,
            "rejection_history",
            !board.rejection_votes.is_empty(),
        ),
        (
            CONDITIONAL_APPROVAL_FORMAT,
            "conditional_approvals",
            !board.conditional_approvals.is_empty(),
        ),
        (
            APPROVAL_QUORUM_FORMAT,
            "approval_quorums",
            !board.approval_quorums.is_empty(),
        ),
        (
            REVIEWER_ASSIGNMENT_FORMAT,
            "reviewer_assignments",
            !board.reviewer_assignments.is_empty(),
        ),
        (
            LAYOUT_LOCK_MATCH_FORMAT,
            "layout_lock_matches",
            !board.layout_lock_matches.is_empty(),
        ),
        (
            OUTLINE_BOUNDARY_MATCH_FORMAT,
            "outline_boundary_matches",
            !board.outline_boundary_matches.is_empty(),
        ),
        (
            VIA_DELETION_MATCH_FORMAT,
            "via_deletion_matches",
            !board.via_deletion_matches.is_empty(),
        ),
        (
            TRACE_REPLACEMENT_MATCH_FORMAT,
            "trace_replacement_matches",
            !board.trace_replacement_matches.is_empty(),
        ),
        (
            FOOTPRINT_MOVE_MATCH_FORMAT,
            "footprint_move_matches",
            !board.footprint_move_matches.is_empty(),
        ),
        (
            SYMBOL_RESOLUTION_REPLAY_FORMAT,
            "symbol_resolution_replays",
            !board.symbol_resolution_replays.is_empty(),
        ),
        (
            PARALLEL_PROPERTY_MATCH_FORMAT,
            "parallel_property_matches",
            !board.parallel_property_matches.is_empty(),
        ),
        (
            SHEET_DELETION_MATCH_FORMAT,
            "sheet_deletion_matches",
            !board.sheet_deletion_matches.is_empty(),
        ),
        (
            PIN_RECONNECT_MATCH_FORMAT,
            "pin_reconnect_matches",
            !board.pin_reconnect_matches.is_empty(),
        ),
        (
            SYMBOL_RENAME_MATCH_FORMAT,
            "symbol_rename_matches",
            !board.symbol_rename_matches.is_empty(),
        ),
        (
            BASELINE_RETIREMENT_FORMAT,
            "baseline_retirements",
            !board.baseline_retirements.is_empty(),
        ),
        (
            BASELINE_EXCLUSION_FORMAT,
            "baseline_exclusions",
            !board.baseline_exclusions.is_empty(),
        ),
        (
            BASELINE_LABEL_FORMAT,
            "baseline_labels",
            !board.baseline_labels.is_empty(),
        ),
        (
            BRANCH_ORIGIN_FORMAT,
            "branch_origins",
            !board.branch_origins.is_empty(),
        ),
        (
            FROZEN_ASSEMBLY_SNAPSHOT_FORMAT,
            "frozen_assembly_snapshots",
            !board.frozen_assembly_snapshots.is_empty(),
        ),
        (
            CHANGE_REQUEST_DEPENDENCIES_FORMAT,
            "change_request_dependencies",
            !board.change_request_dependencies.is_empty(),
        ),
        (
            CHANGE_REQUEST_DEADLINE_FORMAT,
            "change_request_review_deadlines",
            !board.change_request_review_deadlines.is_empty(),
        ),
        (
            CHANGE_REQUEST_RATIONALE_FORMAT,
            "change_request_rationales",
            !board.change_request_rationales.is_empty(),
        ),
        (
            CHANGE_REQUEST_OBJECTS_FORMAT,
            "change_request_affected_objects",
            !board.change_request_affected_objects.is_empty(),
        ),
        (
            CHANGE_REQUEST_IDENTITY_FORMAT,
            "change_request_identities",
            !board.change_request_identities.is_empty(),
        ),
        (
            CABLE_APPROACH_FORMAT,
            "datum_local_cable_approaches",
            !board.mechanical.cable_approaches.is_empty(),
        ),
        (
            MATING_APPROACH_FORMAT,
            "mating_approaches",
            !board.mechanical.mating_approaches.is_empty(),
        ),
        (
            PHYSICAL_STACKUP_FORMAT,
            "physical_stackup",
            board.physical_stackup.is_some(),
        ),
        (
            STACKUP_REFERENCES_FORMAT,
            "stackup_reference_planes",
            board
                .physical_stackup
                .as_ref()
                .is_some_and(|stack| !stack.reference_planes.is_empty()),
        ),
        (
            FABRICATION_RULES_FORMAT,
            "fabrication_geometry_rules",
            board.dfm_rules.has_fabrication_rules(),
        ),
        (
            STENCIL_GRID_FORMAT,
            "stencil_grids",
            !board.stencil_grids.is_empty(),
        ),
        (
            PASTE_EXCLUSIONS_FORMAT,
            "paste_exclusions",
            !board.paste_exclusions.is_empty(),
        ),
        (
            ASSEMBLY_VARIANT_VALUE_FORMAT,
            "assembly_variant_values",
            !board.assembly_variant_values.is_empty(),
        ),
        (
            ASSEMBLY_VARIANT_ALTERNATE_FORMAT,
            "assembly_variant_alternates",
            !board.assembly_variant_alternates.is_empty(),
        ),
        (
            ASSEMBLY_DATUM_FORMAT,
            "assembly_datums",
            !board.assembly_datums.is_empty() || board.assembly_datum.is_some(),
        ),
        (
            BOTTOM_PLACEMENT_FORMAT,
            "bottom_placement",
            board.bottom_placement.is_some(),
        ),
        (
            PLACEMENT_GROUP_FORMAT,
            "placement_groups",
            !board.placement_groups.is_empty(),
        ),
        (
            PLACEMENT_CONSTRAINT_FORMAT,
            "placement_constraints",
            !board.placement_constraints.is_empty(),
        ),
    ]
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Revision {
    parent: Option<u64>,
    board: Arc<Board>,
}

#[derive(Debug, Clone)]
pub struct Project {
    format: u32,
    head: u64,
    revisions: Vec<Revision>,
    checkpoints: BTreeMap<String, u64>,
    descendants: OnceLock<Vec<Vec<u64>>>,
    annotations: BTreeMap<u64, annotations::Annotation>,
}

fn valid_topology(
    head: u64,
    parents: impl ExactSizeIterator<Item = Option<u64>>,
    checkpoints: &BTreeMap<String, u64>,
) -> bool {
    parents.len().checked_sub(1).map(|index| index as u64) == Some(head)
        && parents
            .enumerate()
            .all(|(index, parent)| parent.is_none_or(|parent| parent < index as u64))
        && checkpoints.values().all(|revision| *revision <= head)
}

impl Default for Project {
    fn default() -> Self {
        Self {
            format: TWO_LAYER_FORMAT,
            head: 0,
            revisions: vec![Revision {
                parent: None,
                board: Arc::new(Board::default()),
            }],
            checkpoints: BTreeMap::new(),
            descendants: OnceLock::new(),
            annotations: BTreeMap::new(),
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

    /// Resolve a request within one project revision and one board.
    pub fn change_request_identity(
        &self,
        revision: u64,
        board_id: &str,
        request_key: &str,
    ) -> Result<Option<&crate::model::ChangeRequestIdentity>> {
        let mut matches = self
            .board(revision)?
            .change_request_identities
            .iter()
            .filter(|identity| {
                identity.board_id == board_id && identity.request_key == request_key
            });
        let result = matches.next();
        if matches.next().is_some() {
            return Err("duplicate change request key on the selected board".into());
        }
        Ok(result)
    }

    /// Find the affected object set owned by the request at this revision.
    pub fn change_request_affected_objects(
        &self,
        revision: u64,
        board_id: &str,
        request_key: &str,
    ) -> Result<Option<&BTreeSet<crate::model::ChangeRequestObject>>> {
        let Some(owner) = self.change_request_identity(revision, board_id, request_key)? else {
            return Ok(None);
        };
        let mut sets = self
            .board(revision)?
            .change_request_affected_objects
            .iter()
            .filter(|set| &set.owner == owner);
        let result = sets.next().map(|set| &set.objects);
        if sets.next().is_some() {
            return Err("duplicate affected object set for the selected change request".into());
        }
        Ok(result)
    }

    /// Read the authored rationale history for a request at a revision.
    pub fn change_request_rationale(
        &self,
        revision: u64,
        board_id: &str,
        request_key: &str,
    ) -> Result<Option<&[crate::model::ChangeRationaleEntry]>> {
        let Some(owner) = self.change_request_identity(revision, board_id, request_key)? else {
            return Ok(None);
        };
        let mut histories = self
            .board(revision)?
            .change_request_rationales
            .iter()
            .filter(|rationale| &rationale.owner == owner);
        let result = histories
            .next()
            .map(|rationale| rationale.entries.as_slice());
        if histories.next().is_some() {
            return Err("duplicate rationale history for the selected change request".into());
        }
        Ok(result)
    }

    /// Compare the authored rationale between two selected project revisions.
    pub fn compare_change_request_rationale(
        &self,
        from: u64,
        to: u64,
        board_id: &str,
        request_key: &str,
    ) -> Result<serde_json::Value> {
        let old = self.change_request_rationale(from, board_id, request_key)?;
        let new = self.change_request_rationale(to, board_id, request_key)?;
        Ok(serde_json::json!({
            "from_revision": from,
            "to_revision": to,
            "board_id": board_id,
            "request_key": request_key,
            "old": old,
            "new": new,
            "changed": old != new,
        }))
    }

    /// Read the configured review date for a request. An undated request has no deadline.
    pub fn change_request_review_deadline(
        &self,
        revision: u64,
        board_id: &str,
        request_key: &str,
    ) -> Result<Option<&crate::model::ReviewDate>> {
        let Some(owner) = self.change_request_identity(revision, board_id, request_key)? else {
            return Ok(None);
        };
        let mut deadlines = self
            .board(revision)?
            .change_request_review_deadlines
            .iter()
            .filter(|deadline| &deadline.owner == owner);
        let result = deadlines.next().map(|deadline| &deadline.due_on);
        if deadlines.next().is_some() {
            return Err("duplicate review deadline for the selected change request".into());
        }
        Ok(result)
    }

    /// Produce a standalone review report with identifiers for locating each request.
    pub fn change_request_review_report(&self, revision: u64) -> Result<serde_json::Value> {
        let requests = &self.board(revision)?.change_request_identities;
        let mut identities: Vec<_> = requests.iter().collect();
        identities.sort_by_key(|identity| (&identity.board_id, &identity.request_key));
        let findings = identities
            .into_iter()
            .map(|identity| {
                let due_on = self.change_request_review_deadline(
                    revision,
                    &identity.board_id,
                    &identity.request_key,
                )?;
                let (status, explanation) = if due_on.is_some() {
                    (
                        "scheduled",
                        "A review deadline is configured for this request.",
                    )
                } else {
                    (
                        "unscheduled",
                        "No review deadline is configured for this request.",
                    )
                };
                Ok(serde_json::json!({
                    "request": identity,
                    "status": status,
                    "due_on": due_on,
                    "explanation": explanation,
                }))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision": revision, "findings": findings}))
    }

    /// Evaluate prerequisite order before allowing a request approval to proceed.
    pub fn change_request_dependency_report(&self, revision: u64) -> Result<serde_json::Value> {
        use crate::model::ChangeRequestIdentity;

        let board = self.board(revision)?;
        let mut pending: BTreeMap<&ChangeRequestIdentity, usize> = board
            .change_request_identities
            .iter()
            .map(|identity| (identity, 0))
            .collect();
        if pending.len() != board.change_request_identities.len() {
            return Err("duplicate change request identity in dependency graph".into());
        }
        let mut dependents: BTreeMap<&ChangeRequestIdentity, Vec<&ChangeRequestIdentity>> =
            BTreeMap::new();
        let mut owners = BTreeSet::new();
        for record in &board.change_request_dependencies {
            if !owners.insert(&record.owner) {
                return Err("duplicate dependency record for a change request".into());
            }
            for prerequisite in &record.prerequisites {
                if !pending.contains_key(prerequisite) {
                    return Err(format!(
                        "unknown prerequisite {}/{}",
                        prerequisite.board_id, prerequisite.request_key
                    )
                    .into());
                }
                dependents
                    .entry(prerequisite)
                    .or_default()
                    .push(&record.owner);
            }
            let Some(count) = pending.get_mut(&record.owner) else {
                return Err(format!(
                    "unknown dependency owner {}/{}",
                    record.owner.board_id, record.owner.request_key
                )
                .into());
            };
            *count = record.prerequisites.len();
        }
        let mut ready: BTreeSet<_> = pending
            .iter()
            .filter_map(|(&request, &count)| (count == 0).then_some(request))
            .collect();
        let mut order = Vec::new();
        while let Some(request) = ready.pop_first() {
            order.push(request);
            for &dependent in dependents.get(request).into_iter().flatten() {
                let count = pending
                    .get_mut(dependent)
                    .expect("dependency owner was validated");
                *count -= 1;
                if *count == 0 {
                    ready.insert(dependent);
                }
            }
        }
        let blocked: Vec<_> = pending
            .into_iter()
            .filter_map(|(request, count)| (count != 0).then_some(request))
            .collect();
        let approval_allowed = blocked.is_empty();
        Ok(serde_json::json!({
            "revision": revision,
            "approval_allowed": approval_allowed,
            "prerequisite_order": order,
            "blocked_requests": blocked,
            "explanation": if approval_allowed {
                "The dependency graph is acyclic."
            } else {
                "Approval is blocked by a dependency cycle. Requests in or depending on the cycle remain blocked."
            },
        }))
    }

    /// Export the selected revision's dependency inputs and its approval outcome.
    pub fn export_change_request_dependency_evidence(
        &self,
        revision: u64,
        path: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.change_request_dependency_report(revision)?;
        let board = self.board(revision)?;
        let mut requests: Vec<_> = board.change_request_identities.iter().collect();
        requests.sort_unstable();
        let mut dependencies: Vec<_> = board.change_request_dependencies.iter().collect();
        dependencies.sort_by_key(|record| &record.owner);
        let inputs = serde_json::json!({
            "revision": revision,
            "snapshot_sha256": snapshot_digest(board)?,
            "requests": requests,
            "dependencies": dependencies,
        });
        crate::fab::publish_fresh_archive(
            path,
            &BTreeMap::from([
                (
                    "dependency-inputs.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "approval-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Store the base assembly BOM from one source revision in a new revision.
    pub fn freeze_assembly_snapshot(
        &mut self,
        expected_head: u64,
        source_revision: u64,
        baseline_id: &str,
    ) -> Result<u64> {
        self.check_head(expected_head)?;
        id(baseline_id)?;
        if self
            .frozen_assembly_snapshot(expected_head, baseline_id)?
            .is_some()
        {
            return Err(format!("assembly baseline {baseline_id:?} already exists").into());
        }
        let source = self.board(source_revision)?;
        let recorded = crate::model::FrozenAssemblySnapshot {
            baseline_id: baseline_id.into(),
            source_revision,
            source_snapshot_sha256: snapshot_digest(source)?,
            bom_csv: crate::fab::assembly::tables(source, crate::fab::Frame::new(source.outline))
                .bom,
        };
        self.apply(expected_head, |board| {
            board.frozen_assembly_snapshots.push(recorded);
            Ok(())
        })?;
        Ok(self.head())
    }

    /// Read the stored baseline without rendering a new BOM.
    pub fn frozen_assembly_snapshot(
        &self,
        revision: u64,
        baseline_id: &str,
    ) -> Result<Option<&crate::model::FrozenAssemblySnapshot>> {
        let mut snapshots = self
            .board(revision)?
            .frozen_assembly_snapshots
            .iter()
            .filter(|snapshot| snapshot.baseline_id == baseline_id);
        let found = snapshots.next();
        if snapshots.next().is_some() {
            return Err(format!("duplicate assembly baseline {baseline_id:?}").into());
        }
        Ok(found)
    }

    /// Find the nearest shared ancestor by following the stored revision links.
    pub fn common_ancestor(&self, mut left: u64, mut right: u64) -> Result<Option<u64>> {
        self.entry(left)?;
        self.entry(right)?;
        while left != right {
            let higher = if left > right { &mut left } else { &mut right };
            let Some(parent) = self.entry(*higher)?.parent else {
                return Ok(None);
            };
            *higher = parent;
        }
        Ok(Some(left))
    }

    /// Resolve branch-origin records for one revision, with their provenance status.
    pub fn branch_origin_report(&self, revision: u64) -> Result<serde_json::Value> {
        let origins = &self.board(revision)?.branch_origins;
        let mut ordered: Vec<_> = origins.iter().collect();
        ordered.sort_by_key(|origin| &origin.branch_id);
        if ordered
            .windows(2)
            .any(|pair| pair[0].branch_id == pair[1].branch_id)
        {
            return Err("duplicate branch origin ID at the selected revision".into());
        }
        let rows = ordered
            .into_iter()
            .map(|origin| {
                let verified = if let Ok(source) = self.entry(origin.origin_revision) {
                    self.common_ancestor(revision, origin.origin_revision)?
                        == Some(origin.origin_revision)
                        && snapshot_digest(&source.board)? == origin.origin_snapshot_sha256
                } else {
                    false
                };
                Ok(serde_json::json!({"origin":origin,"verified":verified}))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"branch_origins":rows}))
    }

    /// Resolve a label to its frozen baseline in the selected revision.
    pub fn resolve_baseline_label(
        &self,
        revision: u64,
        label: &str,
    ) -> Result<Option<&crate::model::FrozenAssemblySnapshot>> {
        let mut labels = self
            .board(revision)?
            .baseline_labels
            .iter()
            .filter(|entry| entry.label == label);
        let Some(binding) = labels.next() else {
            return Ok(None);
        };
        if labels.next().is_some() {
            return Err(format!("duplicate baseline label {label:?}").into());
        }
        let baseline = self
            .frozen_assembly_snapshot(revision, &binding.baseline_id)?
            .ok_or_else(|| format!("baseline label {label:?} targets an unknown baseline"))?;
        Ok(Some(baseline))
    }

    /// Assign a new label. An identical retry keeps the current revision.
    pub fn assign_baseline_label(
        &mut self,
        expected: u64,
        label: &str,
        baseline_id: &str,
    ) -> Result<u64> {
        self.check_head(expected)?;
        id(label)?;
        if let Some(existing) = self.resolve_baseline_label(expected, label)? {
            if existing.baseline_id != baseline_id {
                return Err(format!(
                    "baseline label {label:?} already points to {:?}",
                    existing.baseline_id
                )
                .into());
            }
            return Ok(expected);
        }
        if self
            .frozen_assembly_snapshot(expected, baseline_id)?
            .is_none()
        {
            return Err(format!("unknown assembly baseline {baseline_id:?}").into());
        }
        self.apply(expected, |board| {
            board.baseline_labels.push(crate::model::BaselineLabel {
                label: label.into(),
                baseline_id: baseline_id.into(),
            });
            Ok(())
        })?;
        Ok(self.head())
    }

    /// Compare label bindings between two revisions of this project.
    pub fn compare_baseline_labels(&self, from: u64, to: u64) -> Result<serde_json::Value> {
        let collect = |revision| -> Result<BTreeMap<&str, &str>> {
            let labels = &self.board(revision)?.baseline_labels;
            let mut bindings = BTreeMap::new();
            for label in labels {
                let baseline = self
                    .resolve_baseline_label(revision, &label.label)?
                    .ok_or("baseline label is missing")?;
                bindings.insert(label.label.as_str(), baseline.baseline_id.as_str());
            }
            Ok(bindings)
        };
        let old = collect(from)?;
        let new = collect(to)?;
        let names: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
        let changes: Vec<_> = names
            .into_iter()
            .filter_map(|label| {
                let before = old.get(label).copied();
                let after = new.get(label).copied();
                (before != after)
                    .then(|| serde_json::json!({"label":label,"old":before,"new":after}))
            })
            .collect();
        Ok(serde_json::json!({"from_revision":from,"to_revision":to,"changes":changes}))
    }

    /// Resolve explicit omissions for one frozen baseline at a selected revision.
    pub fn baseline_exclusions(
        &self,
        revision: u64,
        baseline_id: &str,
    ) -> Result<Vec<&crate::model::BaselineExclusion>> {
        if self
            .frozen_assembly_snapshot(revision, baseline_id)?
            .is_none()
        {
            return Err(format!("unknown assembly baseline {baseline_id:?}").into());
        }
        let mut exclusions: Vec<_> = self
            .board(revision)?
            .baseline_exclusions
            .iter()
            .filter(|entry| entry.baseline_id == baseline_id)
            .collect();
        exclusions.sort_by_key(|&entry| &entry.artifact_id);
        if exclusions
            .windows(2)
            .any(|entries| entries[0].artifact_id == entries[1].artifact_id)
        {
            return Err("duplicate artifact exclusion for the selected baseline".into());
        }
        Ok(exclusions)
    }

    /// Summarize one baseline and the reasons for its explicit artifact omissions.
    pub fn baseline_review_report(
        &self,
        revision: u64,
        baseline_id: &str,
    ) -> Result<serde_json::Value> {
        let baseline = self
            .frozen_assembly_snapshot(revision, baseline_id)?
            .ok_or_else(|| format!("unknown assembly baseline {baseline_id:?}"))?;
        let findings: Vec<_> = self
            .baseline_exclusions(revision, baseline_id)?
            .into_iter()
            .map(|record| {
                serde_json::json!({
                    "code": "baseline_artifact_excluded",
                    "record": {"baseline_id":record.baseline_id,"artifact_id":record.artifact_id},
                    "explanation": record.reason,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "revision": revision,
            "baseline_id": baseline_id,
            "source_revision": baseline.source_revision,
            "source_snapshot_sha256": baseline.source_snapshot_sha256,
            "findings": findings,
        }))
    }

    fn baseline_retirement(
        &self,
        revision: u64,
        baseline_id: &str,
    ) -> Result<Option<&crate::model::BaselineRetirement>> {
        let mut retirements = self
            .board(revision)?
            .baseline_retirements
            .iter()
            .filter(|record| record.baseline_id == baseline_id);
        let record = retirements.next();
        if retirements.next().is_some() {
            return Err(format!("duplicate retirement record for baseline {baseline_id:?}").into());
        }
        Ok(record)
    }

    /// Report whether a requested retirement can proceed. Historical BOM data is retained.
    pub fn baseline_retirement_report(
        &self,
        revision: u64,
        baseline_id: &str,
    ) -> Result<serde_json::Value> {
        let baseline = self
            .frozen_assembly_snapshot(revision, baseline_id)?
            .ok_or_else(|| format!("unknown assembly baseline {baseline_id:?}"))?;
        let retirement = self.baseline_retirement(revision, baseline_id)?;
        let (status, explanation) = match retirement {
            None => (
                "not_requested",
                "No retirement is requested for this baseline.",
            ),
            Some(record) if record.active_requests.is_empty() => (
                "retirement_allowed",
                "No active change request requires this baseline. Its historical BOM remains readable.",
            ),
            Some(record) => {
                for request in &record.active_requests {
                    if self
                        .change_request_identity(revision, &request.board_id, &request.request_key)?
                        .is_none()
                    {
                        return Err(format!(
                            "retirement for {baseline_id:?} references unknown request {}/{}",
                            request.board_id, request.request_key
                        )
                        .into());
                    }
                }
                (
                    "retained_for_active_requests",
                    "Active change requests still depend on this baseline, so retirement is blocked.",
                )
            }
        };
        Ok(serde_json::json!({
            "revision": revision,
            "baseline_id": baseline_id,
            "source_revision": baseline.source_revision,
            "source_snapshot_sha256": baseline.source_snapshot_sha256,
            "status": status,
            "explanation": explanation,
            "retirement": retirement,
        }))
    }

    /// Package the retirement inputs, decision, and original BOM without replacing a file.
    pub fn export_baseline_retirement_evidence(
        &self,
        revision: u64,
        baseline_id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.baseline_retirement_report(revision, baseline_id)?;
        let baseline = self
            .frozen_assembly_snapshot(revision, baseline_id)?
            .ok_or_else(|| format!("unknown assembly baseline {baseline_id:?}"))?;
        let inputs = serde_json::json!({
            "revision": revision,
            "snapshot_sha256": snapshot_digest(self.board(revision)?)?,
            "baseline_id": baseline_id,
            "source_revision": baseline.source_revision,
            "source_snapshot_sha256": baseline.source_snapshot_sha256,
            "retirement": self.baseline_retirement(revision, baseline_id)?,
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "retirement-inputs.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "retirement-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
                ("bom.csv".into(), baseline.bom_csv.clone()),
            ]),
        )?;
        Ok(report)
    }

    /// Check a declared symbol correspondence against the recorded branch snapshots.
    pub fn symbol_rename_match_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut inputs = self
            .board(revision)?
            .symbol_rename_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = inputs
            .next()
            .ok_or_else(|| format!("unknown symbol rename match {match_id:?}"))?;
        if inputs.next().is_some() {
            return Err(format!("duplicate symbol rename match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("symbol rename match no longer has the recorded common ancestor".into());
        }
        let exists = |board: &Board, reference: &str| {
            board.components.contains_key(reference) || board.unplaced.contains_key(reference)
        };
        let base = record.ancestor_reference.as_str();
        if !exists(self.board(record.ancestor_revision)?, base) {
            return Err(format!("ancestor symbol {base:?} is missing").into());
        }
        let left = record.left_reference.as_str();
        let right = record.right_reference.as_str();
        for (branch, source_revision, reference) in [
            ("left", record.left_revision, left),
            ("right", record.right_revision, right),
        ] {
            let board = self.board(source_revision)?;
            if !exists(board, reference) {
                return Err(format!("{branch} branch symbol {reference:?} is missing").into());
            }
            if reference != base && exists(board, base) {
                return Err(format!(
                    "{branch} branch still contains ancestor symbol {base:?}; rename is ambiguous"
                )
                .into());
            }
        }
        let (outcome, proposed_reference) = match (left == base, right == base, left == right) {
            (true, true, _) => ("unchanged", Some(base)),
            (false, true, _) => ("renamed_left", Some(left)),
            (true, false, _) => ("renamed_right", Some(right)),
            (false, false, true) => ("renamed_both", Some(left)),
            (false, false, false) => ("conflicting_renames", None),
        };
        Ok(serde_json::json!({
            "revision":revision,
            "match":record,
            "outcome":outcome,
            "proposed_reference": proposed_reference,
        }))
    }

    /// Compare one schematic pin's electrical net across the ancestor and branches.
    pub fn pin_reconnect_report(&self, revision: u64, match_id: &str) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .pin_reconnect_matches
            .iter()
            .filter(|entry| entry.match_id == match_id);
        let inputs = matches
            .next()
            .ok_or_else(|| format!("unknown pin reconnect match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate pin reconnect match {match_id:?}").into());
        }
        if self.common_ancestor(inputs.left_revision, inputs.right_revision)?
            != Some(inputs.ancestor_revision)
        {
            return Err("pin reconnect match no longer has the recorded common ancestor".into());
        }

        let net = |revision, pin: &str| -> Result<Option<String>> {
            let board = self.board(revision)?;
            let pads = crate::schematic::pad_endpoints(board, vec![pin.into()])?;
            let [pad] = pads.as_slice() else {
                return Err(format!("pin {pin:?} has no unique electrical pad").into());
            };
            let mut groups = board
                .resolved_nets()
                .into_iter()
                .filter_map(|(name, endpoints)| endpoints.contains(pad).then_some(name));
            let name = groups.next();
            if groups.next().is_some() {
                return Err(format!("pin {pin:?} belongs to multiple net groups").into());
            }
            Ok(name)
        };
        let ancestor = net(inputs.ancestor_revision, &inputs.ancestor_pin)?;
        let left = net(inputs.left_revision, &inputs.left_pin)?;
        let right = net(inputs.right_revision, &inputs.right_pin)?;
        let (outcome, proposal) = if left == right {
            (
                if left == ancestor {
                    "unchanged"
                } else {
                    "same_reconnect"
                },
                left.as_ref(),
            )
        } else if left == ancestor {
            ("reconnected_right", right.as_ref())
        } else if right == ancestor {
            ("reconnected_left", left.as_ref())
        } else {
            ("conflicting_reconnects", None)
        };
        Ok(serde_json::json!({
            "revision":revision,
            "match":inputs,
            "ancestor_net":ancestor,
            "left_net":left,
            "right_net":right,
            "outcome":outcome,
            "proposed_net":proposal,
        }))
    }

    /// Compare sheet presence and label placements in the selected reconciliation input.
    pub fn sheet_deletion_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .sheet_deletion_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown sheet deletion match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate sheet deletion match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("sheet deletion match no longer has the recorded common ancestor".into());
        }
        let labels = |source_revision| -> Result<_> {
            Ok(crate::schematic::sheet_subtree_labels(
                self.board(source_revision)?,
                &record.sheet_id,
            ))
        };
        let ancestor = labels(record.ancestor_revision)?
            .ok_or_else(|| format!("ancestor sheet {:?} is missing", record.sheet_id))?;
        let left = labels(record.left_revision)?;
        let right = labels(record.right_revision)?;
        let differences = |remaining: &BTreeMap<String, crate::model::Point>| {
            remaining
                .iter()
                .filter_map(|(pin, at)| {
                    let previous = ancestor.get(pin);
                    (previous != Some(at))
                        .then(|| serde_json::json!({"pin":pin,"old_at":previous,"new_at":at}))
                })
                .collect::<Vec<_>>()
        };
        let (outcome, label_changes) = match (&left, &right) {
            (None, Some(remaining)) => {
                let edits = differences(remaining);
                (
                    if edits.is_empty() {
                        "left_deleted_no_label_conflict"
                    } else {
                        "left_deleted_with_label_edits"
                    },
                    edits,
                )
            }
            (Some(remaining), None) => {
                let edits = differences(remaining);
                (
                    if edits.is_empty() {
                        "right_deleted_no_label_conflict"
                    } else {
                        "right_deleted_with_label_edits"
                    },
                    edits,
                )
            }
            (None, None) => ("deleted_both", Vec::new()),
            (Some(_), Some(_)) => ("retained_both", Vec::new()),
        };
        Ok(serde_json::json!({
            "revision":revision,
            "match":record,
            "outcome":outcome,
            "label_changes":label_changes,
        }))
    }

    /// Compare the sheet deletion reports selected by two input revisions.
    pub fn compare_sheet_deletion_reports(
        &self,
        from: u64,
        to: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let old = self.sheet_deletion_report(from, match_id)?;
        let new = self.sheet_deletion_report(to, match_id)?;
        Ok(serde_json::json!({
            "from_revision":from, "to_revision":to,
            "match_id":match_id, "old":old, "new":new,
        }))
    }

    /// Propose the compatible changes and identify conflicting edits to the same field.
    pub fn parallel_property_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .parallel_property_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown parallel property match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate parallel property match {match_id:?}").into());
        }
        let properties: BTreeSet<_> = record
            .ancestor
            .keys()
            .chain(record.left.keys())
            .chain(record.right.keys())
            .collect();
        let mut merged = BTreeMap::new();
        let mut findings = Vec::new();
        for property in properties {
            let ancestor = record.ancestor.get(property);
            let left = record.left.get(property);
            let right = record.right.get(property);
            let (outcome, value, explanation) = if left == right {
                if left == ancestor {
                    ("unchanged", left, "Neither branch changed this property.")
                } else {
                    (
                        "agreed",
                        left,
                        "Both branches selected the same property value.",
                    )
                }
            } else if left == ancestor {
                (
                    "use_right",
                    right,
                    "Only the right branch changed this property.",
                )
            } else if right == ancestor {
                (
                    "use_left",
                    left,
                    "Only the left branch changed this property.",
                )
            } else {
                (
                    "conflict",
                    None,
                    "The branches selected different values for this property.",
                )
            };
            if let Some(value) = value {
                merged.insert(property, value);
            }
            findings.push(serde_json::json!({
                "property":property,"ancestor":ancestor,"left":left,"right":right,
                "outcome":outcome,"value":value,"explanation":explanation,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"match_id":record.match_id,"symbol_reference":record.symbol_reference,
            "merged":merged,"findings":findings,
        }))
    }

    /// Produce a standalone review report for all property matches in a revision.
    pub fn parallel_property_review(&self, revision: u64) -> Result<serde_json::Value> {
        let match_ids: BTreeSet<_> = self
            .board(revision)?
            .parallel_property_matches
            .iter()
            .map(|record| record.match_id.as_str())
            .collect();
        let matches = match_ids
            .into_iter()
            .map(|match_id| self.parallel_property_report(revision, match_id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"matches":matches}))
    }

    fn symbol_resolution_replay(
        &self,
        revision: u64,
        decision_id: &str,
    ) -> Result<&crate::model::SymbolResolutionReplay> {
        let mut decisions = self
            .board(revision)?
            .symbol_resolution_replays
            .iter()
            .filter(|decision| decision.decision_id == decision_id);
        let decision = decisions
            .next()
            .ok_or_else(|| format!("unknown symbol resolution {decision_id:?}"))?;
        if decisions.next().is_some() {
            return Err(format!("duplicate symbol resolution {decision_id:?}").into());
        }
        Ok(decision)
    }

    /// Preview a recorded decision and reject it if the ancestor changed.
    pub fn symbol_resolution_replay_report(
        &self,
        revision: u64,
        decision_id: &str,
        candidate_ancestor: u64,
    ) -> Result<serde_json::Value> {
        let decision = self.symbol_resolution_replay(revision, decision_id)?;
        let digest = snapshot_digest(self.board(candidate_ancestor)?)?;
        let (status, explanation, replay_reference) = if candidate_ancestor
            != decision.ancestor_revision
            || digest != decision.ancestor_snapshot_sha256
        {
            (
                "stale_ancestor",
                "The selected ancestor differs from the reviewed revision or its contents.",
                None,
            )
        } else {
            self.symbol_rename_match_report(revision, &decision.match_id)?;
            let record = self
                .board(revision)?
                .symbol_rename_matches
                .iter()
                .find(|record| record.match_id == decision.match_id)
                .ok_or("symbol resolution match is missing")?;
            if record.ancestor_revision != candidate_ancestor {
                (
                    "stale_ancestor",
                    "The symbol match now refers to a different ancestor.",
                    None,
                )
            } else if decision.selected_reference != record.left_reference
                && decision.selected_reference != record.right_reference
            {
                (
                    "selection_unavailable",
                    "The reviewed reference is absent from both branch selections.",
                    None,
                )
            } else {
                (
                    "replayable",
                    "The ancestor and selected reference still match the reviewed decision.",
                    Some(decision.selected_reference.as_str()),
                )
            }
        };
        Ok(serde_json::json!({
            "revision":revision,
            "decision":decision,
            "candidate_ancestor_revision":candidate_ancestor,
            "candidate_ancestor_snapshot_sha256":digest,
            "status":status,
            "explanation":explanation,
            "replay_reference":replay_reference,
        }))
    }

    /// Preserve the saved decision, candidate identity, and replay outcome in a fresh archive.
    pub fn export_symbol_resolution_replay(
        &self,
        revision: u64,
        decision_id: &str,
        candidate_ancestor: u64,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report =
            self.symbol_resolution_replay_report(revision, decision_id, candidate_ancestor)?;
        let inputs = serde_json::json!({
            "revision":revision,
            "snapshot_sha256":snapshot_digest(self.board(revision)?)?,
            "decision":self.symbol_resolution_replay(revision, decision_id)?,
            "candidate_ancestor_revision":candidate_ancestor,
            "candidate_ancestor_snapshot_sha256":report["candidate_ancestor_snapshot_sha256"],
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "replay-inputs.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "replay-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Reconcile footprint poses per reference without changing the board.
    pub fn footprint_move_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .footprint_move_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown footprint move match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate footprint move match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("footprint move match no longer has the recorded common ancestor".into());
        }

        let ancestor = self.board(record.ancestor_revision)?;
        let left = self.board(record.left_revision)?;
        let right = self.board(record.right_revision)?;
        let mut moves = Vec::new();
        let mut conflicts = Vec::new();
        let pose = |component: &crate::model::Component| {
            (component.at, component.pose_rotation_mdeg(), component.side)
        };
        let fields = |(at_um, rotation_mdeg, side)| serde_json::json!({"at_um":at_um,"rotation_mdeg":rotation_mdeg,"side":side});
        for reference in &record.references {
            let (Some(base), Some(a), Some(b)) = (
                ancestor.components.get(reference),
                left.components.get(reference),
                right.components.get(reference),
            ) else {
                conflicts
                    .push(serde_json::json!({"reference":reference,"reason":"footprint_missing"}));
                continue;
            };
            if [a, b].into_iter().any(|part| {
                part.part != base.part || part.library_revision != base.library_revision
            }) {
                conflicts.push(serde_json::json!({"reference":reference,"reason":"footprint_identity_changed"}));
                continue;
            }
            let (base, a, b) = (pose(base), pose(a), pose(b));
            let (branch, target) = if a == b {
                if a == base {
                    continue;
                }
                ("both", a)
            } else if a == base {
                ("right", b)
            } else if b == base {
                ("left", a)
            } else {
                conflicts.push(serde_json::json!({
                    "reference":reference,"reason":"different_poses",
                    "ancestor":fields(base),"left":fields(a),"right":fields(b),
                }));
                continue;
            };
            moves.push(serde_json::json!({
                "reference":reference,"from":fields(base),"to":fields(target),"branch":branch,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"match":record,"proposed_moves":moves,"conflicts":conflicts,
        }))
    }

    /// Compare branch replacements of a single ancestor segment.
    pub fn trace_replacement_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .trace_replacement_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown trace replacement match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate trace replacement match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err(
                "trace replacement match no longer has the recorded common ancestor".into(),
            );
        }
        let ancestor = self
            .board(record.ancestor_revision)?
            .tracks
            .get(&record.ancestor_segment)
            .ok_or("ancestor trace segment is missing")?;
        let lookup = |source_revision,
                      segment: Option<&str>|
         -> Result<Option<&crate::model::Track>> {
            let board = self.board(source_revision)?;
            if segment != Some(record.ancestor_segment.as_str())
                && board.tracks.contains_key(&record.ancestor_segment)
            {
                return Err("the source segment is still present alongside its claimed replacement or deletion".into());
            }
            segment
                .map(|id| {
                    board
                        .tracks
                        .get(id)
                        .ok_or_else(|| format!("branch trace segment {id:?} is missing").into())
                })
                .transpose()
        };
        let left = lookup(record.left_revision, record.left_segment.as_deref())?;
        let right = lookup(record.right_revision, record.right_segment.as_deref())?;
        let base = Some(ancestor);
        let (outcome, proposal) = if left == right {
            (
                if left == base {
                    "unchanged"
                } else {
                    "matching_replacements"
                },
                left,
            )
        } else if left == base {
            ("replace_from_right", right)
        } else if right == base {
            ("replace_from_left", left)
        } else {
            ("conflicting_replacements", None)
        };
        Ok(serde_json::json!({
            "revision":revision,"match":record,"ancestor_track":ancestor,
            "left_track":left,"right_track":right,"outcome":outcome,"proposed_track":proposal,
        }))
    }

    /// Detect a deleted via that the other branch newly connects to electrical copper.
    pub fn via_deletion_report(&self, revision: u64, match_id: &str) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .via_deletion_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown via deletion match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate via deletion match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("via deletion match no longer has the recorded common ancestor".into());
        }
        let ancestor = self.board(record.ancestor_revision)?;
        let base = ancestor
            .vias
            .get(&record.via_id)
            .ok_or("ancestor via is missing")?;
        let left = self.board(record.left_revision)?;
        let right = self.board(record.right_revision)?;
        let before = crate::route_edit::via_contacts(ancestor, &record.via_id);
        let left_present = left.vias.contains_key(&record.via_id);
        let right_present = right.vias.contains_key(&record.via_id);
        let (deleted_side, retained) = match (left_present, right_present) {
            (false, true) => (Some("left"), Some(right)),
            (true, false) => (Some("right"), Some(left)),
            _ => (None, None),
        };
        let added: BTreeSet<_> = retained.map_or_else(BTreeSet::new, |board| {
            crate::route_edit::via_contacts(board, &record.via_id)
                .difference(&before)
                .cloned()
                .collect()
        });
        let outcome = if !added.is_empty() {
            "deletion_conflicts_with_new_contacts"
        } else if retained.is_some_and(|board| board.vias.get(&record.via_id) != Some(base)) {
            "deletion_conflicts_with_via_edit"
        } else if deleted_side.is_some() {
            "deleted_on_one_branch_without_new_contacts"
        } else if left_present {
            "retained_on_both_branches"
        } else {
            "deleted_on_both_branches"
        };
        Ok(serde_json::json!({
            "revision":revision,
            "match":record,
            "deleted_side":deleted_side,
            "ancestor_contacts":before,
            "added_contacts":added,
            "outcome":outcome,
        }))
    }

    /// Compare the selected via deletion findings in two report revisions.
    pub fn compare_via_deletion_reports(
        &self,
        from: u64,
        to: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,
            "to_revision":to,
            "match_id":match_id,
            "old":self.via_deletion_report(from, match_id)?,
            "new":self.via_deletion_report(to, match_id)?,
        }))
    }

    /// Compare matched outline corners and flag overlapping edits for review.
    pub fn outline_boundary_report(
        &self,
        revision: u64,
        match_id: &str,
    ) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .outline_boundary_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown outline boundary match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate outline boundary match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("outline boundary match no longer has the recorded common ancestor".into());
        }
        let vertices = |revision| -> Result<Vec<crate::model::Point>> {
            let board = self.board(revision)?;
            if let Some(profile) = &board.profile {
                return Ok(profile
                    .segments()
                    .into_iter()
                    .map(crate::profile::Segment::start)
                    .collect());
            }
            let rect = board.outline.ok_or("outer outline is missing")?;
            Ok(vec![
                rect.min,
                [rect.max[0], rect.min[1]],
                rect.max,
                [rect.min[0], rect.max[1]],
            ])
        };
        let ancestor = vertices(record.ancestor_revision)?;
        let left = vertices(record.left_revision)?;
        let right = vertices(record.right_revision)?;
        let corner = |vertices: &[crate::model::Point], index: usize| {
            vertices
                .get(index)
                .copied()
                .ok_or("outline corner index is out of bounds")
        };
        let mut findings = Vec::new();
        let mut seen = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
        for (id, indices) in &record.corners {
            for (slot, index) in seen.iter_mut().zip([
                indices.ancestor_index,
                indices.left_index,
                indices.right_index,
            ]) {
                if !slot.insert(index) {
                    return Err(
                        "an outline corner is matched more than once on one revision".into(),
                    );
                }
            }
            let base = corner(&ancestor, indices.ancestor_index)?;
            let a = corner(&left, indices.left_index)?;
            let b = corner(&right, indices.right_index)?;
            let (outcome, proposal, explanation) = if a == b {
                if a == base {
                    ("unchanged", Some(base), "Neither branch moved this corner.")
                } else {
                    (
                        "moved_together",
                        Some(a),
                        "Both branches moved this corner to the same point.",
                    )
                }
            } else if a == base {
                (
                    "moved_right",
                    Some(b),
                    "Only the right branch moved this corner.",
                )
            } else if b == base {
                (
                    "moved_left",
                    Some(a),
                    "Only the left branch moved this corner.",
                )
            } else {
                (
                    "requires_review",
                    None,
                    "Both branches moved this corner to different points.",
                )
            };
            findings.push(serde_json::json!({
                "corner_id":id,
                "indices":indices,
                "ancestor_at_um":base,
                "left_at_um":a,
                "right_at_um":b,
                "outcome":outcome,
                "proposed_at_um":proposal,
                "explanation":explanation,
            }));
        }
        Ok(serde_json::json!({"revision":revision,"match":record,"findings":findings}))
    }

    /// Collect outer-boundary findings in a portable review report.
    pub fn outline_boundary_review(&self, revision: u64) -> Result<serde_json::Value> {
        let ids: BTreeSet<_> = self
            .board(revision)?
            .outline_boundary_matches
            .iter()
            .map(|record| record.match_id.as_str())
            .collect();
        let boundaries = ids
            .into_iter()
            .map(|id| self.outline_boundary_report(revision, id))
            .collect::<Result<Vec<_>>>()?;
        Ok(serde_json::json!({"revision":revision,"boundaries":boundaries}))
    }

    /// Evaluate a placement lock added on the branch opposite a rotation.
    pub fn layout_lock_report(&self, revision: u64, match_id: &str) -> Result<serde_json::Value> {
        let mut matches = self
            .board(revision)?
            .layout_lock_matches
            .iter()
            .filter(|record| record.match_id == match_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown layout lock match {match_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate layout lock match {match_id:?}").into());
        }
        if self.common_ancestor(record.left_revision, record.right_revision)?
            != Some(record.ancestor_revision)
        {
            return Err("layout lock match no longer has the recorded common ancestor".into());
        }

        let state = |revision| -> Result<(bool, i32)> {
            let board = self.board(revision)?;
            let component = board.components.get(&record.reference).ok_or_else(|| {
                format!(
                    "placed component {:?} is missing at revision {revision}",
                    record.reference
                )
            })?;
            Ok((
                board.locked_components.contains(&record.reference),
                component.pose_rotation_mdeg(),
            ))
        };
        let (ancestor_lock, ancestor_rotation) = state(record.ancestor_revision)?;
        let (left_lock, left_rotation) = state(record.left_revision)?;
        let (right_lock, right_rotation) = state(record.right_revision)?;
        let mut blockers = Vec::new();
        if !ancestor_lock && left_lock && right_rotation != ancestor_rotation {
            blockers.push(serde_json::json!({"lock_branch":"left","rotation_branch":"right"}));
        }
        if !ancestor_lock && right_lock && left_rotation != ancestor_rotation {
            blockers.push(serde_json::json!({"lock_branch":"right","rotation_branch":"left"}));
        }
        Ok(serde_json::json!({
            "revision":revision,"match":record,
            "ancestor":{"locked":ancestor_lock,"rotation_mdeg":ancestor_rotation},
            "left":{"locked":left_lock,"rotation_mdeg":left_rotation},
            "right":{"locked":right_lock,"rotation_mdeg":right_rotation},
            "outcome":if blockers.is_empty() { "no_new_lock_conflict" } else { "rotation_blocked_by_lock" },
            "blocking_changes":blockers,
        }))
    }

    /// Export the lock comparison inputs and outcome as standalone evidence.
    pub fn export_layout_lock_evidence(
        &self,
        revision: u64,
        match_id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.layout_lock_report(revision, match_id)?;
        let input = serde_json::json!({
            "revision":revision,
            "snapshot_sha256":snapshot_digest(self.board(revision)?)?,
            "match":report["match"],
            "ancestor":report["ancestor"],
            "left":report["left"],
            "right":report["right"],
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "lock-inputs.json".into(),
                    serde_json::to_string_pretty(&input)?,
                ),
                (
                    "lock-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Resolve an approval package's current discipline assignments by reviewer.
    pub fn reviewer_assignments(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<BTreeMap<String, BTreeSet<String>>> {
        id(package_id)?;
        let mut assignments = BTreeMap::new();
        for record in self
            .board(revision)?
            .reviewer_assignments
            .iter()
            .filter(|record| record.package_id == package_id)
        {
            id(&record.reviewer_id)?;
            if record.disciplines.is_empty() {
                return Err(format!(
                    "reviewer {:?} has no assigned disciplines",
                    record.reviewer_id
                )
                .into());
            }
            for discipline in &record.disciplines {
                id(discipline)?;
            }
            if assignments
                .insert(record.reviewer_id.clone(), record.disciplines.clone())
                .is_some()
            {
                return Err(format!(
                    "duplicate reviewer {:?} in package {package_id:?}",
                    record.reviewer_id
                )
                .into());
            }
        }
        Ok(assignments)
    }

    /// Evaluate independently required approvals for the selected package and revision.
    pub fn approval_quorum_report(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<serde_json::Value> {
        let assignments = self.reviewer_assignments(revision, package_id)?;
        let mut policies = self
            .board(revision)?
            .approval_quorums
            .iter()
            .filter(|policy| policy.package_id == package_id);
        let policy = policies
            .next()
            .ok_or_else(|| format!("unknown quorum policy for {package_id:?}"))?;
        if policies.next().is_some() {
            return Err(format!("duplicate quorum policy for {package_id:?}").into());
        }
        if policy.required.is_empty() || policy.required.values().any(|&threshold| threshold == 0) {
            return Err(
                "quorum policy requires at least one discipline with a positive approval threshold"
                    .into(),
            );
        }
        let mut votes = BTreeMap::<&str, Vec<&str>>::new();
        let conditions = self.conditional_approval_inputs(revision, package_id)?;
        let current_bom = if conditions.is_empty() {
            None
        } else {
            Some(self.base_assembly_bom_digest(revision)?)
        };
        for approval in &policy.approvals {
            if !policy.required.contains_key(&approval.discipline)
                || !assignments
                    .get(&approval.reviewer_id)
                    .is_some_and(|disciplines| disciplines.contains(&approval.discipline))
            {
                return Err(format!(
                    "reviewer {:?} cannot approve discipline {:?} for this policy",
                    approval.reviewer_id, approval.discipline
                )
                .into());
            }
            let key = (approval.discipline.as_str(), approval.reviewer_id.as_str());
            if conditions.get(&key).is_some_and(|record| {
                current_bom.as_deref() != Some(record.approved_bom_sha256.as_str())
            }) {
                continue;
            }
            votes
                .entry(&approval.discipline)
                .or_default()
                .push(&approval.reviewer_id);
        }
        let mut pending = Vec::new();
        let mut reviews = Vec::new();
        for (discipline, &required) in &policy.required {
            id(discipline)?;
            let reviewers = votes.remove(discipline.as_str()).unwrap_or_default();
            let approved = reviewers.len();
            let missing = usize::from(required).saturating_sub(approved);
            if missing > 0 {
                pending.push(discipline);
            }
            reviews.push(serde_json::json!({
                "discipline":discipline,"required":required,"approved":approved,"pending":missing,"reviewers":reviewers,
            }));
        }
        Ok(serde_json::json!({
            "revision":revision,"package_id":package_id,"satisfied":pending.is_empty(),
            "pending_disciplines":pending,"reviews":reviews,
        }))
    }

    fn base_assembly_bom_digest(&self, revision: u64) -> Result<String> {
        use sha2::{Digest, Sha256};

        let board = self.board(revision)?;
        let bom = crate::fab::assembly::tables(board, crate::fab::Frame::new(board.outline)).bom;
        Ok(format!("{:x}", Sha256::digest(bom.as_bytes())))
    }

    fn conditional_approval_inputs(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<BTreeMap<(&str, &str), &crate::model::ConditionalApproval>> {
        let assignments = self.reviewer_assignments(revision, package_id)?;
        let mut records = BTreeMap::new();
        for record in self
            .board(revision)?
            .conditional_approvals
            .iter()
            .filter(|record| record.package_id == package_id)
        {
            if !assignments
                .get(&record.reviewer_id)
                .is_some_and(|disciplines| disciplines.contains(&record.discipline))
            {
                return Err(format!(
                    "conditional approval for {:?} has no matching reviewer assignment",
                    record.discipline
                )
                .into());
            }
            if record.approved_bom_sha256.len() != 64
                || !record
                    .approved_bom_sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err("conditional approval requires a lowercase BOM SHA-256 digest".into());
            }
            let key = (record.discipline.as_str(), record.reviewer_id.as_str());
            if records.insert(key, record).is_some() {
                return Err(
                    "duplicate conditional approval for one reviewer and discipline".into(),
                );
            }
        }
        Ok(records)
    }

    /// Evaluate approvals against the current base assembly BOM.
    pub fn conditional_approval_report(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<serde_json::Value> {
        let current = self.base_assembly_bom_digest(revision)?;
        let records = self.conditional_approval_inputs(revision, package_id)?;
        let checks: Vec<_> = records.into_values().map(|record| serde_json::json!({
            "reviewer_id":record.reviewer_id,
            "discipline":record.discipline,
            "approved_bom_sha256":record.approved_bom_sha256,
            "outcome":if record.approved_bom_sha256 == current { "still_approved" } else { "reopened_bom_changed" },
        })).collect();
        Ok(
            serde_json::json!({"revision":revision,"package_id":package_id,"current_bom_sha256":current,"checks":checks}),
        )
    }

    /// Compare conditional approval evidence at two project revisions.
    pub fn compare_conditional_approvals(
        &self,
        from: u64,
        to: u64,
        package_id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,
            "to_revision":to,
            "package_id":package_id,
            "old":self.conditional_approval_report(from, package_id)?,
            "new":self.conditional_approval_report(to, package_id)?,
        }))
    }

    /// Read rejection votes ordered by discipline, reviewer, and actual vote number.
    pub fn rejection_history(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<Vec<&crate::model::RejectionVote>> {
        id(package_id)?;
        let mut votes = BTreeMap::new();
        let mut events = BTreeSet::new();
        for vote in self
            .board(revision)?
            .rejection_votes
            .iter()
            .filter(|vote| vote.package_id == package_id)
        {
            id(&vote.event_id)?;
            id(&vote.reviewer_id)?;
            id(&vote.discipline)?;
            let key = (
                vote.discipline.as_str(),
                vote.reviewer_id.as_str(),
                vote.vote_number,
            );
            if vote.vote_number == 0 || vote.reason.trim().is_empty() {
                return Err("rejection vote requires a positive vote number and a reason".into());
            }
            if !events.insert(&vote.event_id) || votes.insert(key, vote).is_some() {
                return Err("duplicate rejection event or vote number".into());
            }
        }
        Ok(votes.into_values().collect())
    }

    /// Append a new reason while retaining earlier votes from the same reviewer.
    pub fn record_rejection(
        &mut self,
        expected: u64,
        mut vote: crate::model::RejectionVote,
    ) -> Result<u64> {
        self.check_head(expected)?;
        id(&vote.event_id)?;
        if vote.reason.trim().is_empty() {
            return Err("rejection vote requires a reason".into());
        }
        let history = self.rejection_history(expected, &vote.package_id)?;
        if let Some(existing) = history.iter().find(|entry| entry.event_id == vote.event_id) {
            vote.vote_number = existing.vote_number;
            if **existing == vote {
                return Ok(expected);
            }
            return Err("rejection event ID already has different recorded contents".into());
        }
        let assignments = self.reviewer_assignments(expected, &vote.package_id)?;
        if !assignments
            .get(&vote.reviewer_id)
            .is_some_and(|disciplines| disciplines.contains(&vote.discipline))
        {
            return Err("rejection vote requires an assigned reviewer for that discipline".into());
        }
        vote.vote_number = history
            .iter()
            .filter(|entry| {
                entry.discipline == vote.discipline && entry.reviewer_id == vote.reviewer_id
            })
            .map(|entry| entry.vote_number)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("rejection vote number exhausted")?;
        self.apply(expected, |board| {
            board.rejection_votes.push(vote);
            Ok(())
        })?;
        Ok(self.head())
    }

    /// Build an offline rejection report with stable links to the recorded votes.
    pub fn rejection_review_report(
        &self,
        revision: u64,
        package_id: &str,
    ) -> Result<serde_json::Value> {
        let findings: Vec<_> = self
            .rejection_history(revision, package_id)?
            .into_iter()
            .map(|vote| {
                serde_json::json!({
                    "code":"review_rejected",
                    "record":{"package_id":vote.package_id,"event_id":vote.event_id},
                    "reviewer_id":vote.reviewer_id,
                    "discipline":vote.discipline,
                    "vote_number":vote.vote_number,
                    "explanation":vote.reason,
                })
            })
            .collect();
        Ok(serde_json::json!({"revision":revision,"package_id":package_id,"findings":findings}))
    }

    fn approval_transfer(
        &self,
        revision: u64,
        transfer_id: &str,
    ) -> Result<&crate::model::ApprovalTransfer> {
        id(transfer_id)?;
        let mut matches = self
            .board(revision)?
            .approval_transfers
            .iter()
            .filter(|record| record.transfer_id == transfer_id);
        let record = matches
            .next()
            .ok_or_else(|| format!("unknown approval transfer {transfer_id:?}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate approval transfer {transfer_id:?}").into());
        }
        Ok(record)
    }

    /// Copy the selected design snapshot into a fresh project without approval decisions.
    pub fn copy_for_approval_transfer(&self, revision: u64, transfer_id: &str) -> Result<Self> {
        let record = self.approval_transfer(revision, transfer_id)?;
        if record.source_revision > revision {
            return Err("approval transfer refers to a future source revision".into());
        }
        let source = self.board(record.source_revision)?;
        if snapshot_digest(source)? != record.source_snapshot_sha256 {
            return Err("approval transfer source snapshot no longer matches".into());
        }
        self.approval_quorum_report(record.source_revision, &record.package_id)?;
        let mut board = source.clone();
        for policy in &mut board.approval_quorums {
            policy.approvals.clear();
        }
        board.conditional_approvals.clear();
        board.rejection_votes.clear();
        board.approval_transfers = vec![record.clone()];

        let format = format_features(&board)
            .into_iter()
            .filter_map(|(format, _, enabled)| enabled.then_some(format))
            .max()
            .unwrap_or(TWO_LAYER_FORMAT);
        Ok(Self {
            format,
            revisions: vec![Revision {
                parent: None,
                board: Arc::new(board),
            }],
            ..Self::default()
        })
    }

    /// Export the fresh design copy and its before-and-after approval evidence.
    pub fn export_approval_transfer(
        &self,
        revision: u64,
        transfer_id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let copied = self.copy_for_approval_transfer(revision, transfer_id)?;
        let record = self.approval_transfer(revision, transfer_id)?;
        let report = serde_json::json!({
            "revision":revision,
            "transfer":record,
            "outcome":"fresh_approval_required",
            "source":self.approval_quorum_report(record.source_revision, &record.package_id)?,
            "copied":copied.approval_quorum_report(0, &record.package_id)?,
            "copied_project":"design.etch",
            "copied_snapshot_sha256":snapshot_digest(copied.board(0)?)?,
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "transfer-evidence.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
                ("design.etch".into(), serde_json::to_string(&copied)?),
            ]),
        )?;
        Ok(report)
    }

    /// Report all block ports, including supply ports without a parent binding.
    pub fn block_port_report(&self, revision: u64, instance: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_port_report(revision, instance)
    }

    /// Report declared defaults with their original integer units.
    pub fn block_parameter_report(
        &self,
        revision: u64,
        template_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_parameter_report(revision, template_id)
    }

    /// Resolve qualified symbol references for a saved nested block selection.
    pub fn nested_block_report(
        &self,
        revision: u64,
        selection_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .nested_block_report(revision, selection_id)
    }

    /// Compare qualified nested instances selected in two revisions.
    pub fn compare_nested_block_reports(
        &self,
        from: u64,
        to: u64,
        selection_id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,"selection_id":selection_id,
            "old":self.nested_block_report(from, selection_id)?,
            "new":self.nested_block_report(to, selection_id)?,
        }))
    }

    /// Check two block copies against their declared shared-port policy.
    pub fn block_isolation_report(
        &self,
        revision: u64,
        policy_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_isolation_report(revision, policy_id)
    }

    /// Produce an offline report for each named block-isolation policy.
    pub fn block_isolation_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_isolation_review(revision)
    }

    /// Identify the captured definition graph for a pinned block.
    pub fn block_version_report(&self, revision: u64, pin_id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_version_report(revision, pin_id)
    }

    /// Preserve captured block definitions and source revision identity in a fresh ZIP.
    pub fn export_block_version_evidence(
        &self,
        revision: u64,
        pin_id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.block_version_report(revision, pin_id)?;
        let inputs = serde_json::json!({
            "revision":revision,"snapshot_sha256":snapshot_digest(self.board(revision)?)?,
            "pin_id":pin_id,"pin":report["pin"],
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "pin-inputs.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "captured-definitions.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Inspect a port migration's source, target, and selected connections.
    pub fn block_port_migration_report(
        &self,
        revision: u64,
        migration_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_port_migration_report(revision, migration_id)
    }

    /// Identify overrides that can move to a target template and those requiring review.
    pub fn block_parameter_migration_report(
        &self,
        revision: u64,
        migration_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_parameter_migration_report(revision, migration_id)
    }

    /// Resolve a scoped local value against the selected instance after an upgrade.
    pub fn block_instance_exception_report(
        &self,
        revision: u64,
        exception_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .block_instance_exception_report(revision, exception_id)
    }

    /// Compare the authored and effective values of a scoped exception.
    pub fn compare_block_instance_exceptions(
        &self,
        from: u64,
        to: u64,
        exception_id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,"exception_id":exception_id,
            "old":self.block_instance_exception_report(from, exception_id)?,
            "new":self.block_instance_exception_report(to, exception_id)?,
        }))
    }

    /// Review the upgrade order with descendants ahead of their parents.
    pub fn nested_upgrade_report(&self, revision: u64, plan_id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .nested_upgrade_report(revision, plan_id)
    }

    /// Exportable report of all named nested upgrade plans in one revision.
    pub fn nested_upgrade_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .nested_upgrade_review(revision)
    }

    /// Evaluate an upgrade batch against an isolated copy of the selected revision.
    pub fn block_upgrade_batch_report(
        &self,
        revision: u64,
        batch_id: &str,
    ) -> Result<serde_json::Value> {
        crate::schematic::block_upgrade_batch_report(self.board(revision)?, revision, batch_id)
    }

    /// Record an isolated upgrade simulation and its input revision in an evidence ZIP.
    pub fn export_block_upgrade_evidence(
        &self,
        revision: u64,
        batch_id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.block_upgrade_batch_report(revision, batch_id)?;
        let inputs = serde_json::json!({
            "revision":revision,"snapshot_sha256":snapshot_digest(self.board(revision)?)?,
            "batch_id":batch_id,"migrations":report["migrations"],
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "upgrade-inputs.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "upgrade-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Expand a declared bus range in its stored direction.
    pub fn bus_range_report(&self, revision: u64, bus_id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .bus_range_report(revision, bus_id)
    }

    /// Resolve a sparse bus without changing the position of absent bits.
    pub fn sparse_bus_report(&self, revision: u64, bus_id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .sparse_bus_report(revision, bus_id)
    }

    /// Expand source ranges in the concatenation's authored order.
    pub fn bus_concatenation_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .bus_concatenation_report(revision, id)
    }

    /// Compare the concatenation's source order and expanded members across revisions.
    pub fn compare_bus_concatenation(
        &self,
        from: u64,
        to: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision": from,
            "to_revision": to,
            "old": self.bus_concatenation_report(from, id)?,
            "new": self.bus_concatenation_report(to, id)?,
        }))
    }

    /// Resolve a proposed slice connection and report a width rejection without mapping any bits.
    pub fn bus_slice_connection_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .bus_slice_connection_report(revision, id)
    }

    /// Review all stored slice connections, sorted by their project-local IDs.
    pub fn bus_slice_connection_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .bus_slice_connection_review(revision)
    }

    /// Group aliases by their physical bit in a selected revision.
    pub fn bus_bit_alias_report(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .schematic
            .bus_bit_alias_report(revision)
    }

    /// Save the source identity and resolved bus aliases in a fresh evidence ZIP.
    pub fn export_bus_bit_alias_evidence(
        &self,
        revision: u64,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.bus_bit_alias_report(revision)?;
        let inputs = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "bus-alias-source.json".into(),
                    serde_json::to_string_pretty(&inputs)?,
                ),
                (
                    "bus-alias-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Compare the requested signal voltages to one bank's nominal supply.
    pub fn pin_bank_voltage_report(
        &self,
        revision: u64,
        device: &str,
        bank: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .pin_plan
            .bank_voltage_report(revision, device, bank)
    }

    /// Check whether a proposed use conflicts with a stored configuration reservation.
    pub fn configuration_pin_report(
        &self,
        revision: u64,
        device: &str,
        pin: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .pin_plan
            .configuration_pin_report(revision, device, pin)
    }

    /// Check whether a stored pin can receive its proposed signal.
    pub fn pin_clock_input_report(
        &self,
        revision: u64,
        device: &str,
        pin: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .pin_plan
            .pin_clock_input_report(revision, device, pin)
    }

    /// Compare a pin's clock capability and assignment at two revisions.
    pub fn compare_pin_clock_input(
        &self,
        from: u64,
        to: u64,
        device: &str,
        pin: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.pin_clock_input_report(from, device, pin)?,
            "new":self.pin_clock_input_report(to, device, pin)?,
        }))
    }

    /// Check both endpoints of a proposed pin pair against the device's bank assignments.
    pub fn planned_pin_pair_report(
        &self,
        revision: u64,
        device: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .pin_plan
            .planned_pin_pair_report(revision, device, id)
    }

    /// List planned pin pairs and their findings in pair ID order.
    pub fn planned_pin_pair_review(
        &self,
        revision: u64,
        device: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .pin_plan
            .planned_pin_pair_review(revision, device)
    }

    /// Validate a package migration against both actual footprint revisions.
    pub fn pin_package_migration_report(
        &self,
        revision: u64,
        device: &str,
        id: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .pin_plan
            .pin_package_migration_report(board, revision, device, id)
    }

    /// Publish the source snapshot identity and package migration review.
    pub fn export_pin_package_migration_evidence(
        &self,
        revision: u64,
        device: &str,
        id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let outcome = self.pin_package_migration_report(revision, device, id)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "pinplan-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "pinplan-outcome.json".into(),
                    serde_json::to_string_pretty(&outcome)?,
                ),
            ]),
        )?;
        Ok(outcome)
    }

    /// Resolve GPIO identifiers and retain the original pins in collision findings.
    pub fn firmware_gpio_map_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .firmware_interface
            .gpio_map_report(revision, id)
    }

    /// Resolve the logic levels used to assert and deassert a GPIO signal.
    pub fn firmware_signal_polarity_report(
        &self,
        revision: u64,
        map_id: &str,
        signal: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .firmware_interface
            .signal_polarity_report(revision, map_id, signal)
    }

    /// Resolve initial pin directions and driven levels for one GPIO map.
    pub fn firmware_startup_direction_report(
        &self,
        revision: u64,
        map_id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .firmware_interface
            .startup_direction_report(revision, map_id)
    }

    /// Compare startup directions and output levels between revisions.
    pub fn compare_firmware_startup_directions(
        &self,
        from: u64,
        to: u64,
        map_id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.firmware_startup_direction_report(from, map_id)?,
            "new":self.firmware_startup_direction_report(to, map_id)?,
        }))
    }

    /// Resolve proposed peripheral functions and flag pads with multiple claimants.
    pub fn firmware_mux_table_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .firmware_interface
            .mux_table_report(revision, id)
    }

    /// Produce a revision-scoped review of the proposed mux tables for a device.
    pub fn firmware_mux_table_review(
        &self,
        revision: u64,
        device: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .firmware_interface
            .mux_table_review(revision, device)
    }

    /// Compare the authored signal-to-pin bindings at the saved revisions.
    pub fn firmware_map_comparison_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        use std::collections::BTreeSet;

        let comparison = self
            .board(revision)?
            .firmware_interface
            .map_comparison(id)?;
        if comparison.from_revision > revision || comparison.to_revision > revision {
            return Err("firmware map comparison refers to a future revision".into());
        }
        let (old_device, old) = self
            .board(comparison.from_revision)?
            .firmware_interface
            .gpio_bindings(&comparison.map_id)?;
        let (new_device, new) = self
            .board(comparison.to_revision)?
            .firmware_interface
            .gpio_bindings(&comparison.map_id)?;
        if old_device != new_device {
            return Err("firmware map changed device identity between revisions".into());
        }
        let signals: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        let mut changes = Vec::new();
        for signal in signals {
            let old_pin = old.get(signal);
            let new_pin = new.get(signal);
            if old_pin != new_pin {
                changes.push(json!({"signal":signal,"old_pin":old_pin,"new_pin":new_pin}));
            }
        }
        Ok(json!({
            "revision":revision,"comparison_id":id,"comparison":comparison,"device":old_device,
            "outcome":if changes.is_empty() {"unchanged"} else {"changed"},
            "changes":changes,
        }))
    }

    /// Save the comparison, input snapshots, and change report in a new archive.
    pub fn export_firmware_map_comparison(
        &self,
        revision: u64,
        id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.firmware_map_comparison_report(revision, id)?;
        let comparison = self
            .board(revision)?
            .firmware_interface
            .map_comparison(id)?;
        let sources = serde_json::json!({
            "comparison":self.snapshot_identity(revision)?,
            "from":self.snapshot_identity(comparison.from_revision)?,
            "to":self.snapshot_identity(comparison.to_revision)?,
            "map_id":comparison.map_id,
        });
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "firmware-inputs.json".into(),
                    serde_json::to_string_pretty(&sources)?,
                ),
                (
                    "firmware-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Resolve the enable order and identify an actual dependency cycle, if present.
    pub fn rail_enable_dependency_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_sequencing
            .enable_dependency_report(revision, id)
    }

    /// Compute earliest rail enable times after all prerequisites are stable.
    pub fn rail_settling_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_sequencing
            .rail_settling_report(revision, id)
    }

    /// Check requested reset release against the first stable tick of the controlling rail.
    pub fn reset_release_report(
        &self,
        revision: u64,
        sequence: &str,
        reset: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_sequencing
            .reset_release_report(revision, sequence, reset)
    }

    /// Compare the requested and earliest allowed reset release in two revisions.
    pub fn compare_reset_release(
        &self,
        from: u64,
        to: u64,
        sequence: &str,
        reset: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.reset_release_report(from, sequence, reset)?,
            "new":self.reset_release_report(to, sequence, reset)?,
        }))
    }

    /// Resolve shutdown order using reverse enable dependencies and explicit constraints.
    pub fn rail_shutdown_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_sequencing
            .shutdown_report(revision, id)
    }

    /// Resolve the reset transitions of an authored below-threshold dip and recovery.
    pub fn power_brownout_report(
        &self,
        revision: u64,
        sequence: &str,
        case: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_sequencing
            .brownout_report(revision, sequence, case)
    }

    /// Publish the source snapshot identity and the recorded brownout result.
    pub fn export_power_brownout_evidence(
        &self,
        revision: u64,
        sequence: &str,
        case: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.power_brownout_report(revision, sequence, case)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "brownout-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "brownout-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Report each operating mode's separately calculated current draw.
    pub fn power_operating_mode_report(
        &self,
        revision: u64,
        budget: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .operating_mode_report(revision, budget)
    }

    /// Calculate the duty-weighted average, rounding up to a whole microamp.
    pub fn power_duty_profile_report(
        &self,
        revision: u64,
        budget: &str,
        profile: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .duty_profile_report(revision, budget, profile)
    }

    /// Calculate output, required input, and loss using the stored converter efficiency.
    pub fn power_converter_stage_report(
        &self,
        revision: u64,
        budget: &str,
        stage: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .converter_stage_report(revision, budget, stage)
    }

    /// Compare converter inputs and calculated powers between revisions.
    pub fn compare_power_converter_stage(
        &self,
        from: u64,
        to: u64,
        budget: &str,
        stage: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.power_converter_stage_report(from, budget, stage)?,
            "new":self.power_converter_stage_report(to, budget, stage)?,
        }))
    }

    /// Sum simultaneous mode draws together with the largest exclusive draw.
    pub fn power_load_group_report(
        &self,
        revision: u64,
        budget: &str,
        group: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .load_group_report(revision, budget, group)
    }

    /// Export a review of each load group's peak and exclusive mode selection.
    pub fn power_load_group_review(
        &self,
        revision: u64,
        budget: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .load_group_review(revision, budget)
    }

    /// Compare a supply's saved current rating with the load group's peak.
    pub fn power_supply_headroom_report(
        &self,
        revision: u64,
        budget: &str,
        source: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .power_budgets
            .supply_headroom_report(revision, budget, source)
    }

    /// Publish the selected source snapshot identity and supply headroom report.
    pub fn export_power_supply_headroom(
        &self,
        revision: u64,
        budget: &str,
        supply: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.power_supply_headroom_report(revision, budget, supply)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "power-budget-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "power-budget-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Estimate usable charge and energy from an authored battery derating factor.
    pub fn battery_capacity_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .capacity_report(revision, id)
    }

    /// Report the battery-side standby total including off-state quiescent draw.
    pub fn battery_standby_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .standby_report(revision, id)
    }

    /// Calculate mission consumption, rounding each reported charge or energy up.
    pub fn battery_mission_report(
        &self,
        revision: u64,
        battery: &str,
        mission: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .mission_report(revision, battery, mission)
    }

    /// Compare an authored mission profile and its consumption across revisions.
    pub fn compare_battery_mission(
        &self,
        from: u64,
        to: u64,
        battery: &str,
        mission: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.battery_mission_report(from, battery, mission)?,
            "new":self.battery_mission_report(to, battery, mission)?,
        }))
    }

    /// Report battery energy before and after a saved reserve, rounding usable values down.
    pub fn battery_reserve_report(
        &self,
        revision: u64,
        battery: &str,
        reserve: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .reserve_report(revision, battery, reserve)
    }

    /// Explain how each reserved fraction changes the battery's usable energy.
    pub fn battery_reserve_review(
        &self,
        revision: u64,
        battery: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .reserve_review(revision, battery)
    }

    /// Compare full seconds of runtime at two constant battery-side idle draws.
    pub fn battery_runtime_sensitivity_report(
        &self,
        revision: u64,
        battery: &str,
        scenario: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .battery_estimates
            .runtime_sensitivity_report(revision, battery, scenario)
    }

    /// Publish runtime scenario evidence with the saved input snapshot identity.
    pub fn export_battery_runtime_sensitivity(
        &self,
        revision: u64,
        battery: &str,
        scenario: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.battery_runtime_sensitivity_report(revision, battery, scenario)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "battery-runtime-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "battery-runtime-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Compute uniform copper branch resistance, rounded up to a whole nanoohm.
    pub fn dc_copper_branch_report(
        &self,
        revision: u64,
        network: &str,
        branch: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .copper_branch_report(revision, network, branch)
    }

    /// Combine unrounded copper resistances by adding the corresponding conductances.
    pub fn dc_parallel_group_report(
        &self,
        revision: u64,
        network: &str,
        group: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .parallel_group_report(revision, network, group)
    }

    /// Sum copper and contact resistance for the branch carrying a selected contact.
    pub fn dc_contact_report(
        &self,
        revision: u64,
        network: &str,
        contact: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .contact_report(revision, network, contact)
    }

    /// Compare contact and branch resistance at a pair of stored revisions.
    pub fn compare_dc_contact(
        &self,
        from: u64,
        to: u64,
        network: &str,
        contact: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.dc_contact_report(from, network, contact)?,
            "new":self.dc_contact_report(to, network, contact)?,
        }))
    }

    /// Evaluate the branch's linear resistance correction at an authored temperature.
    pub fn dc_temperature_report(
        &self,
        revision: u64,
        network: &str,
        model: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .temperature_report(revision, network, model)
    }

    /// Explain the authored linear temperature model for each branch in a network.
    pub fn dc_temperature_review(&self, revision: u64, network: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .temperature_review(revision, network)
    }

    /// Identify which connected branch components have prescribed source potentials.
    pub fn dc_island_study_report(
        &self,
        revision: u64,
        network: &str,
        study: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .island_study_report(revision, network, study)
    }

    /// Publish floating island evidence with its source snapshot identity.
    pub fn export_dc_island_study(
        &self,
        revision: u64,
        network: &str,
        study: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.dc_island_study_report(revision, network, study)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "dc-island-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "dc-island-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Check whether each source-bearing component has a voltage reference.
    pub fn dc_reference_report(
        &self,
        revision: u64,
        network: &str,
        selection: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .reference_report(revision, network, selection)
    }

    /// Solve the authored resistive network with prescribed voltages and fixed current sinks.
    pub fn dc_fixed_current_report(
        &self,
        revision: u64,
        network: &str,
        study: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .fixed_current_report(revision, network, study)
    }

    /// Compare solved branch currents oriented away from their common source.
    pub fn dc_source_sharing_report(
        &self,
        revision: u64,
        network: &str,
        sharing: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .source_sharing_report(revision, network, sharing)
    }

    /// Compare source-sharing selections and their solved branch currents.
    pub fn compare_dc_source_sharing(
        &self,
        from: u64,
        to: u64,
        network: &str,
        sharing: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.dc_source_sharing_report(from, network, sharing)?,
            "new":self.dc_source_sharing_report(to, network, sharing)?,
        }))
    }

    /// Compare a DC node's solved voltage with its stored minimum.
    pub fn dc_voltage_margin_report(
        &self,
        revision: u64,
        network: &str,
        limit: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .voltage_margin_report(revision, network, limit)
    }

    /// Produce offline voltage margin findings ordered by the authored check ID.
    pub fn dc_voltage_margin_review(
        &self,
        revision: u64,
        network: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .voltage_margin_review(revision, network)
    }

    /// Compare a prescribed source current with the signed sum of the solved branch currents and local sink.
    pub fn dc_current_balance_report(
        &self,
        revision: u64,
        network: &str,
        check: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .dc_networks
            .current_balance_report(revision, network, check)
    }

    /// Publish current balance evidence and its source snapshot identity.
    pub fn export_dc_current_balance(
        &self,
        revision: u64,
        network: &str,
        check: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let report = self.dc_current_balance_report(revision, network, check)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "dc-balance-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "dc-balance-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Report component power dissipated as the difference between input and output.
    pub fn thermal_component_loss_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .component_loss_report(revision, id)
    }

    /// Estimate the junction temperature for a saved ambient condition.
    pub fn thermal_ambient_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .ambient_report(revision, id)
    }

    /// Report the sum of the named chain's series thermal resistances.
    pub fn thermal_resistance_chain_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .resistance_chain_report(revision, id)
    }

    /// Compare a thermal resistance chain's segment values and totals across revisions.
    pub fn compare_thermal_resistance_chain(
        &self,
        from: u64,
        to: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.thermal_resistance_chain_report(from, id)?,
            "new":self.thermal_resistance_chain_report(to, id)?,
        }))
    }

    /// Estimate a shared heatsink's temperature from all assigned component losses.
    pub fn thermal_shared_heatsink_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .shared_heatsink_report(revision, id)
    }

    /// Explain the source records contributing to each shared heatsink.
    pub fn thermal_shared_heatsink_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .shared_heatsink_review(revision)
    }

    /// Report the margin to a declared maximum junction temperature when available.
    pub fn thermal_temperature_margin_report(
        &self,
        revision: u64,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .thermal_estimates
            .temperature_margin_report(revision, id)
    }

    /// Publish the thermal margin result with the source snapshot identity.
    pub fn export_thermal_temperature_margin(
        &self,
        revision: u64,
        id: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let result = self.thermal_temperature_margin_report(revision, id)?;
        let source = self.snapshot_identity(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "thermal-margin-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "thermal-margin-outcome.json".into(),
                    serde_json::to_string_pretty(&result)?,
                ),
            ]),
        )?;
        Ok(result)
    }

    /// Resolve an authored SPICE model file relative to the current project location.
    pub fn spice_local_model_file_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .local_file_report(revision, project_path, id)
    }

    /// Compare expected terminal order with the local model's subcircuit declaration.
    pub fn spice_subcircuit_report(
        &self,
        revision: u64,
        project_path: &Path,
        binding: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .subcircuit_report(revision, project_path, binding)
    }

    /// Check a selected SPICE library section against the current local model file.
    pub fn spice_model_corner_report(
        &self,
        revision: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .corner_report(revision, project_path, id)
    }

    /// Compare two saved SPICE corner choices against their referenced local files.
    pub fn compare_spice_model_corners(
        &self,
        from: u64,
        to: u64,
        project_path: &Path,
        id: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "from_revision":from,"to_revision":to,
            "old":self.spice_model_corner_report(from, project_path, id)?,
            "new":self.spice_model_corner_report(to, project_path, id)?,
        }))
    }

    /// Resolve the authored include order or report a concrete cycle in the local model graph.
    pub fn spice_include_graph_report(&self, revision: u64, id: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .include_graph_report(revision, id)
    }

    /// Review local model graph records and link recursive include findings to their owners.
    /// Compare the authored inputs and rendered source across two revisions.
    pub fn compare_spice_controlled_source_reports(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "source_id":name,
            "old":self.spice_controlled_source_report(old, name, None)?,
            "new":self.spice_controlled_source_report(new, name, None)?,
        }))
    }

    /// Publish independently readable simulation exclusion evidence for a revision.
    pub fn export_spice_simulation_exclusions(
        &self,
        revision: u64,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.spice_simulation_exclusion_report(revision)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "spice-exclusions-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "spice-exclusions-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Compare the functional measurement window and its judgement across two revisions.
    pub fn compare_functional_windows(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "window_id":name,"old":self.functional_window_report(old,name)?,"new":self.functional_window_report(new,name)?,
        }))
    }

    /// Collect retry results and explain rules that retained a failed attempt.
    pub fn functional_retry_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.functional_fixture.retry_rule_ids() {
            let report = board.functional_fixture.retry_report(revision, name)?;
            if !report["first_failure"].is_null() {
                findings.push(serde_json::json!({
                    "rule_id":name,"failed_attempt":report["first_failure"]["attempt"],
                    "first_failure":report["first_failure"],
                    "message":"A functional retry recorded a failed attempt that remains part of the run history.",
                }));
            }
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Resolve cleanup steps that must run after the recorded functional result.
    pub fn functional_cleanup_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .functional_fixture
            .cleanup_report(revision, name)
    }

    /// Publish cleanup steps and the source snapshot identity together.
    pub fn export_functional_cleanup(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.functional_cleanup_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "functional-cleanup-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "functional-cleanup-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Report each retry attempt and retain the first recorded failure.
    pub fn functional_retry_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .functional_fixture
            .retry_report(revision, name)
    }

    /// Judge a functional reading against its declared measurement window.
    pub fn functional_window_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .functional_fixture
            .window_report(revision, name)
    }

    /// Compare the requested stimulus level with the declared ceiling.
    pub fn functional_stimulus_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .functional_fixture
            .stimulus_report(revision, name)
    }

    /// Resolve the station identifiers recorded for a production test result.
    pub fn station_identity_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_results
            .station_identity_report(revision, name)
    }

    /// Compare a calibration measurement day with the validity period.
    pub fn calibration_expiry_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_results
            .calibration_expiry_report(revision, name)
    }

    /// Resolve unit result receipts, ignoring repeated copies of a receipt.
    pub fn unit_result_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_results
            .unit_result_report(revision, name)
    }

    /// Compare unit result ingestion across two revisions.
    pub fn compare_unit_result_ingestion(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "record_id":name,"old":self.unit_result_report(old,name)?,"new":self.unit_result_report(new,name)?,
        }))
    }

    /// Localize a failed production probe to its declared pad.
    pub fn failure_localization_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_results
            .failure_report(revision, name)
    }

    /// Collect failure localizations and explain each failed probe's pad.
    pub fn test_result_failure_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.test_results.failure_localization_ids() {
            let report = board.test_results.failure_report(revision, name)?;
            findings.push(serde_json::json!({
                "record_id":name,"pad":report["pad"],
                "message":"A failed production probe is localized to the reported pad.",
            }));
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Link the original and retest runs for a repaired unit.
    pub fn retest_lineage_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_results
            .retest_report(revision, name)
    }

    /// Publish a retest lineage report with the source snapshot identity.
    pub fn export_retest_lineage(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.retest_lineage_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "test-results-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "test-results-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Resolve which reels claim each feeder slot.
    pub fn feeder_slot_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .line_fixture
            .feeder_report(revision, name)
    }

    /// Compare a package size with the nozzle capacity assigned to it.
    pub fn nozzle_compatibility_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .line_fixture
            .nozzle_report(revision, name)
    }

    /// Resolve the pickup angle of a reel after applying its quarter-turn offset.
    pub fn reel_offset_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .line_fixture
            .reel_offset_report(revision, name)
    }

    /// Compare a reel orientation offset and its pickup angle across two revisions.
    pub fn compare_reel_orientation_offsets(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "offset_id":name,"old":self.reel_offset_report(old,name)?,"new":self.reel_offset_report(new,name)?,
        }))
    }

    /// Resolve the pickup pocket after skipping a tray position.
    pub fn tray_pocket_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .line_fixture
            .tray_report(revision, name)
    }

    /// Collect tray pocket indexing results and annotate advanced pickups.
    pub fn line_tray_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.line_fixture.tray_pocket_ids() {
            let report = board.line_fixture.tray_report(revision, name)?;
            findings.push(serde_json::json!({
                "record_id":name,"pickup_index":report["pickup_index"],
                "skipped_index":report["skipped_index"],
                "message":"A skipped tray pocket advances the pickup location.",
            }));
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Report the feeders retained, added and removed between two jobs.
    pub fn changeover_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .line_fixture
            .changeover_report(revision, name)
    }

    /// Publish the changeover report with the source snapshot identity.
    pub fn export_changeover_count(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.changeover_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "line-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "line-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Bound a squeegee stroke by the printing frame edge.
    pub fn squeegee_travel_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .printing_fixture
            .squeegee_report(revision, name)
    }

    /// Estimate the ideal paste volume for a stencil aperture.
    pub fn paste_volume_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .printing_fixture
            .paste_report(revision, name)
    }

    /// Resolve the deposited paste volume from transfer efficiency.
    pub fn transfer_efficiency_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .printing_fixture
            .transfer_report(revision, name)
    }

    /// Compare transfer efficiency and deposited volume across two revisions.
    pub fn compare_transfer_efficiency(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "efficiency_id":name,"old":self.transfer_efficiency_report(old,name)?,"new":self.transfer_efficiency_report(new,name)?,
        }))
    }

    /// Flag a pad whose deposit is smaller than its paired pad.
    pub fn deposit_imbalance_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .printing_fixture
            .deposit_report(revision, name)
    }

    /// Collect deposit imbalance reports and flag undersized pads.
    pub fn printing_deposit_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.printing_fixture.deposit_imbalance_ids() {
            let report = board.printing_fixture.deposit_report(revision, name)?;
            if report["outcome"] == "under_deposit" {
                findings.push(serde_json::json!({
                    "record_id":name,"flagged_pad":report["flagged_pad"],
                    "message":"An undersized printing deposit flags the paired pad.",
                }));
            }
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Resolve the meter claimed by each simultaneous functional step.
    pub fn functional_resource_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .functional_fixture
            .resource_report(revision, name)
    }

    /// Resolve scan output states into a safe drive vector or withhold it.
    pub fn boundary_scan_output_states_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .boundary_scan
            .output_states_report(board, revision, name)
    }

    /// Explain each bypassed device contributing one data bit to its chain.
    pub fn boundary_scan_bypass_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?.boundary_scan.bypass_review(revision)
    }

    /// Publish the resolved or withheld output vector with the source snapshot.
    pub fn export_boundary_scan_output_states(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.boundary_scan_output_states_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "boundary-output-states-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "boundary-output-states-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Calculate the data length including one bit for each bypassed device.
    pub fn boundary_scan_bypass_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .boundary_scan
            .bypass_report(revision, name)
    }

    /// Compare instruction register widths and totals across two saved revisions.
    pub fn compare_boundary_scan_instruction_lengths(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "lengths_id":name,"old":self.boundary_scan_instruction_report(old,name)?,
            "new":self.boundary_scan_instruction_report(new,name)?,
        }))
    }

    /// Compute the aggregate instruction register length in recorded chain order.
    pub fn boundary_scan_instruction_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .boundary_scan
            .instruction_report(revision, name)
    }

    /// Check that each device's TDO shares a resolved net with the next device's TDI.
    pub fn boundary_scan_chain_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.boundary_scan.chain_report(board, revision, name)
    }

    /// Resolve the authored BSDL package map against its owning component's placed pads.
    pub fn bsdl_package_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.boundary_scan.package_report(board, revision, name)
    }

    /// Archive the nominated isolation pair and its source snapshot identity.
    pub fn export_flying_probe_isolation(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.flying_probe_isolation_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "flying-isolation-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "flying-isolation-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Plan an isolation check only when the two pad endpoints belong to different nets.
    pub fn flying_probe_isolation_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.flying_probe.isolation_report(board, revision, name)
    }

    /// Record the reason for each continuity plan outcome and link it to its source check.
    pub fn flying_probe_continuity_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.flying_probe.continuity_ids() {
            let report = board
                .flying_probe
                .continuity_report(board, revision, name)?;
            let message = match report["outcome"].as_str() {
                Some("anchor_not_on_net") => {
                    "The nominated anchor pad is outside the resolved net."
                }
                Some("no_peer_endpoint") => "The anchor has no other endpoint on its resolved net.",
                _ => "The plan pairs its anchor with every other endpoint on the resolved net.",
            };
            findings.push(serde_json::json!({
                "check_id":name,"net":report["resolved_net"],"anchor_pad":report["inputs"]["anchor_pad"],
                "outcome":report["outcome"],"message":message,
            }));
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,"reports":reports,"findings":findings,
        }))
    }

    /// Plan a continuity measurement from the anchor to each other endpoint on the net.
    pub fn flying_probe_continuity_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.flying_probe.continuity_report(board, revision, name)
    }

    /// Compare resolved visit order across two saved project revisions.
    pub fn compare_flying_probe_visits(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "plan_id":name,"old":self.flying_probe_visit_report(old,name)?,"new":self.flying_probe_visit_report(new,name)?,
        }))
    }

    /// Resolve the authored visit order, keeping the first occurrence of each target.
    pub fn flying_probe_visit_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .flying_probe
            .visit_report(revision, name)
    }

    /// Estimate the required lift from the tallest modeled body on the requested face.
    pub fn flying_probe_lift_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.flying_probe.lift_report(board, revision, name)
    }

    /// Report the heads that can reach each nominated point on the same board face.
    pub fn flying_probe_reach_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .flying_probe
            .reach_report(revision, name)
    }

    /// Publish a chart and the source snapshot identity together.
    pub fn export_fixture_drill_chart(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.fixture_drill_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "fixture-drill-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "fixture-drill-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Number one hole at the selected pad center for every nominated probe.
    pub fn fixture_drill_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.test_fixture.drill_report(board, revision, name)
    }

    /// Collect per-spring contributions and explain budgets that exceed the force limit.
    pub fn fixture_force_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.test_fixture.force_budget_ids() {
            let report = board.test_fixture.force_report(revision, name)?;
            if report["outcome"] == "over_limit" {
                findings.push(serde_json::json!({
                    "budget_id":name,"total_force_mn":report["total_force_mn"],"limit_mn":report["limit_mn"],
                    "excess_mn":report["excess_mn"],
                    "message":"The combined spring forces at operating travel exceed the fixture force limit.",
                }));
            }
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,"reports":reports,"findings":findings,
        }))
    }

    /// Sum the configured spring forces and compare them with the fixture limit.
    pub fn fixture_force_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_fixture
            .force_report(revision, name)
    }

    /// Compare the support post and its courtyard findings across two revisions.
    pub fn compare_fixture_support(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "post_id":name,"old":self.fixture_support_report(old,name)?,"new":self.fixture_support_report(new,name)?,
        }))
    }

    /// Check the post's underside footprint against placed component courtyards.
    pub fn fixture_support_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.test_fixture.support_report(board, revision, name)
    }

    /// Compare the available spring travel with the declared compression range.
    pub fn fixture_spring_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .test_fixture
            .spring_report(revision, name)
    }

    /// Resolve the frame from the datum hole centers at the requested revision.
    pub fn fixture_datum_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.test_fixture.datum_report(board, revision, name)
    }

    /// Archive the selected setup report and the identity of the source snapshot.
    pub fn export_probe_selection(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.probe_selection_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "probe-selection-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "probe-selection-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Minimize the total candidate setup cost needed to reach every required pad.
    pub fn probe_selection_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .probe_planning
            .selection_report(revision, name)
    }

    /// Generate a portable review with spacing findings linked to the input checks.
    pub fn probe_spacing_review(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        let mut reports = Vec::new();
        let mut findings = Vec::new();
        for name in board.probe_planning.spacing_ids() {
            let report = board.probe_planning.spacing_report(board, revision, name)?;
            let message = match report["outcome"].as_str() {
                Some("blocked") => Some(
                    "The nominated pad lands and alternate offsets offer no pair at the minimum spacing.",
                ),
                Some("alternate_locations") => Some(
                    "The pad centers are too close. The selected alternate locations meet the minimum spacing.",
                ),
                _ => None,
            };
            if let Some(message) = message {
                findings.push(serde_json::json!({
                    "check_id":name,"outcome":report["outcome"],"minimum_um":report["inputs"]["minimum_um"],
                    "target_pads":[report["inputs"]["targets"][0]["pad"],report["inputs"]["targets"][1]["pad"]],
                    "message":message,
                }));
            }
            reports.push(report);
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(board)?,"reports":reports,"findings":findings,
        }))
    }

    /// Select a feasible pair of probe contact points, preferring the pad centers.
    pub fn probe_spacing_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.probe_planning.spacing_report(board, revision, name)
    }

    /// Compare fixture access for the same check at two saved revisions.
    pub fn compare_probe_approaches(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "check_id":name,"old":self.probe_approach_report(old,name)?,"new":self.probe_approach_report(new,name)?,
        }))
    }

    /// Report which fixture approach sides reach the nominated pad's copper land.
    pub fn probe_approach_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.probe_planning.approach_report(board, revision, name)
    }

    /// Check a circular tip against neighboring pad lands on the selected face.
    pub fn probe_tip_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.probe_planning.tip_report(board, revision, name)
    }

    /// Resolve nominated probe pads against requested electrical net identities.
    pub fn probe_coverage_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.probe_planning.coverage_report(board, revision, name)
    }

    /// Publish the serial retirement and the selected source snapshot.
    pub fn export_serial_retirement(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.serial_retirement_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "serial-retirement-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "serial-retirement-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Inspect an immutable serial retirement at a chosen revision.
    pub fn serial_retirement_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .board_serials
            .retirement_report(revision, name)
    }

    /// Attach the verified payload and originating cell to each Data Matrix finding.
    pub fn serial_data_matrix_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.serial_data_matrix_reports(revision)?;
        let findings: Vec<_> = reports.iter().map(|report| serde_json::json!({
            "kind":"serial_payload_verified","mark_id":report["mark_id"],
            "panel_id":report["inputs"]["panel_id"],"cell_id":report["inputs"]["cell_id"],
            "decoded":report["decoded"],
            "message":"Decoding the generated modules reproduced the serial assigned to this panel cell.",
        })).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Encode panel serials as Data Matrix symbols and decode the produced modules.
    pub fn serial_data_matrix_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.board(revision)?.board_serials.matrix_reports(revision)
    }

    /// Compare two revision-local renderings of the same human-readable legend.
    pub fn compare_serial_legends(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "legend_id":name,"old":self.serial_legend_report(old,name)?,"new":self.serial_legend_report(new,name)?,
        }))
    }

    /// Render the original formatted serial as escaped human-readable SVG text.
    pub fn serial_legend_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .board_serials
            .legend_report(revision, name)
    }

    /// Resolve serial assignments against the native panel layout for one revision.
    pub fn panel_serial_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.board_serials.panel_report(board, revision, name)
    }

    /// Report the inclusive number range reserved for a manufacturing batch.
    pub fn board_serial_batch_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .board_serials
            .batch_report(revision, name)
    }

    /// Export the coupon removal preview and the source revision identity.
    pub fn export_coupon_removal(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.coupon_removal_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "coupon-removal-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "coupon-removal-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Resolve coupon isolation using a conservative check against the product outline bounds.
    pub fn coupon_removal_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .fabrication_coupons
            .removal_report(board, revision, name)
    }

    /// Explain registration marker assignments and identify any unmarked copper layers.
    pub fn coupon_registration_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.coupon_registration_reports(revision)?;
        let mut findings = Vec::new();
        for report in &reports {
            for marker in report["markers"]
                .as_array()
                .ok_or("missing registration report markers")?
            {
                findings.push(serde_json::json!({
                    "kind":"layer_registration_marker","pattern_id":report["pattern_id"],
                    "marker_id":marker["marker_id"],"layer":marker["layer"],
                    "message":"This marker is assigned to the declared copper layer in the coupon pattern.",
                }));
            }
            for layer in report["missing_layers"]
                .as_array()
                .ok_or("missing registration layer list")?
            {
                findings.push(serde_json::json!({
                    "kind":"missing_registration_marker","pattern_id":report["pattern_id"],"layer":layer,
                    "message":"The coupon pattern has no recorded marker on this copper layer.",
                }));
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Resolve one marker per copper layer in stack order.
    pub fn coupon_registration_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        let board = self.board(revision)?;
        Ok(board
            .fabrication_coupons
            .registration_reports(board, revision))
    }

    /// Compare the same coupon via chain across two saved revisions.
    pub fn compare_coupon_via_chains(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "chain_id":name,
            "old":self.coupon_via_chain_report(old,name)?,
            "new":self.coupon_via_chain_report(new,name)?,
        }))
    }

    /// Verify continuity of the authored coupon transition and link sequence.
    pub fn coupon_via_chain_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .fabrication_coupons
            .via_chain_report(revision, name)
    }

    /// Translate the selected track into the coupon witness without changing its layer or geometry.
    pub fn coupon_impedance_witness_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .fabrication_coupons
            .impedance_witness_report(board, revision, name)
    }

    /// Inspect the number and containment of coupons on a reserved rail.
    pub fn coupon_rail_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .fabrication_coupons
            .rail_report(revision, name)
    }

    /// Publish the result of the via fill inspection with its selected input revision.
    pub fn export_hdi_via_fill(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.hdi_via_fill_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "hdi-via-fill-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "hdi-via-fill-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Check whether a declared ball land covers a via that still needs fill review.
    pub fn hdi_via_fill_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .hdi_construction
            .via_fill_report(board, revision, name)
    }

    /// Explain stagger findings and identify the specific drills and policies involved.
    pub fn hdi_stagger_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.hdi_stagger_reports(revision)?;
        let findings: Vec<_> = reports.iter().filter(|report| report["outcome"] == "below_minimum")
            .map(|report| serde_json::json!({
                "kind":"insufficient_stagger","check_id":report["check_id"],"drills":report["inputs"]["drills"],
                "minimum_um":report["inputs"]["minimum_um"],"distance_squared_um2":report["distance_squared_um2"],
                "message":"The saved drill centers are closer than the required stagger distance.",
            })).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Compare authored drill-center separation against the local stagger policy.
    pub fn hdi_stagger_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        Ok(self
            .board(revision)?
            .hdi_construction
            .stagger_reports(revision))
    }

    /// Compare capture land availability across two saved revisions.
    pub fn compare_hdi_capture_stacks(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "stack_id":name,
            "old":self.hdi_capture_stack_report(old,name)?,
            "new":self.hdi_capture_stack_report(new,name)?,
        }))
    }

    /// Resolve whether a declared microvia stack has capture lands at its endpoints and joins.
    pub fn hdi_capture_stack_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .hdi_construction
            .capture_stack_report(board, revision, name)
    }

    /// Resolve the drill entry against the outer faces of its recorded stage.
    pub fn hdi_laser_drill_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .hdi_construction
            .laser_drill_report(board, revision, name)
    }

    /// Inspect copper availability and buried via spans across lamination stages.
    pub fn hdi_lamination_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .hdi_construction
            .lamination_report(board, revision, name)
    }

    /// Publish the flat recovery result with the revision that supplied its geometry.
    pub fn export_fold_flat_recovery(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.fold_flat_recovery_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "fold-flat-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "fold-flat-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Re-evaluate the saved markers with every hinge reset to zero.
    pub fn fold_flat_recovery_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .fold_inspection
            .flat_recovery_report(board, revision, name)
    }

    /// Link clearance findings to the sequence, stage and overlapping envelopes.
    pub fn fold_sequence_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.fold_sequence_reports(revision)?;
        let mut findings = Vec::new();
        for report in &reports {
            for stage in report["stages"]
                .as_array()
                .ok_or("missing fold report stages")?
            {
                for collision in stage["collisions"]
                    .as_array()
                    .ok_or("missing fold stage collisions")?
                {
                    findings.push(serde_json::json!({
                        "kind":"fold_envelope_overlap","sequence_id":report["sequence_id"],
                        "pose_id":stage["pose_id"],"envelopes":collision["envelopes"],
                        "message":"The two folded bounding boxes overlap at this saved pose.",
                    }));
                }
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Review conservative envelope overlaps at each of the saved fold stages.
    pub fn fold_sequence_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        let board = self.board(revision)?;
        board.fold_inspection.sequence_reports(board, revision)
    }

    /// Compare a placed component's folded pose across two saved revisions.
    pub fn compare_fold_component_poses(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "record_id":name,
            "old":self.fold_component_pose_report(old,name)?,
            "new":self.fold_component_pose_report(new,name)?,
        }))
    }

    /// Report the folded origin and orientation probes for a placed component.
    pub fn fold_component_pose_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .fold_inspection
            .component_pose_report(board, revision, name)
    }

    /// Fold saved marker coordinates around the authored hinge graph.
    pub fn fold_pose_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board.fold_inspection.pose_report(board, revision, name)
    }

    /// Determine whether an authored hinge parent graph admits a fold order.
    pub fn fold_hinge_graph_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .fold_inspection
            .hinge_graph_report(revision, name)
    }

    /// Publish stiffener overlap evidence with its saved source revision.
    pub fn export_flex_stiffener(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.flex_stiffener_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "flex-stiffener-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "flex-stiffener-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Report the positive-area overlap between a stiffener and its bend zone.
    pub fn flex_stiffener_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .flex_construction
            .stiffener_report(revision, name)
    }

    /// Explain bend-radius findings alongside their axis, region and radius records.
    pub fn flex_bend_radius_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.flex_bend_radius_reports(revision)?;
        let findings: Vec<_> = reports.iter().filter(|report| report["outcome"] == "below_minimum")
            .map(|report| serde_json::json!({
                "kind":"bend_radius_below_minimum","radius_id":report["radius_id"],
                "axis_id":report["axis_id"],"region_id":report["region_id"],
                "shortfall_um":report["shortfall_um"],
                "message":"The proposed bend radius is smaller than the saved minimum for this axis.",
            })).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Compare each proposed radius with its explicitly specified minimum.
    pub fn flex_bend_radius_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.board(revision)?
            .flex_construction
            .bend_radius_reports(revision)
    }

    /// Compare the saved bend axis locations at two revisions.
    pub fn compare_flex_bend_axes(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "axis_id":name,
            "old":self.flex_bend_axis_report(old,name)?,
            "new":self.flex_bend_axis_report(new,name)?,
        }))
    }

    /// Resolve a bend axis location independent of the authored endpoint order.
    pub fn flex_bend_axis_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .flex_construction
            .bend_axis_report(revision, name)
    }

    /// Resolve the extent of each copper layer at a named flex seam.
    pub fn flex_layer_availability_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .flex_construction
            .layer_availability_report(board, revision, name)
    }

    /// Check that the authored bend zone stays inside its flexible region.
    pub fn flex_region_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .flex_construction
            .region_report(revision, name)
    }

    /// Publish a channel uncertainty result with its source snapshot identity.
    pub fn export_channel_uncertainty(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.channel_uncertainty_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "channel-uncertainty-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "channel-uncertainty-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Evaluate conservative delay bounds and list unavailable inputs.
    pub fn channel_uncertainty_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .channel_budgets
            .uncertainty_report(revision, name)
    }

    /// Link failed receiver window checks to the saved window and affected lane.
    pub fn channel_deskew_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.channel_deskew_reports(revision)?;
        let mut findings = Vec::new();
        for report in &reports {
            let lanes = report["lanes"]
                .as_array()
                .ok_or("missing deskew report lanes")?;
            for lane in lanes.iter().filter(|lane| lane["outside_window"] == true) {
                findings.push(serde_json::json!({
                    "kind":"receiver_window_exceeded","window_id":report["window_id"],
                    "lane_id":lane["lane_id"],"reference_lane":report["reference_lane"],
                    "window_fs":report["window_fs"],"skew_fs":lane["skew_fs"],
                    "message":"The lane arrival differs from the reference by more than the receiver window.",
                }));
            }
        }
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Check each differential lane against its declared receiver window.
    pub fn channel_deskew_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.board(revision)?
            .channel_budgets
            .deskew_reports(revision)
    }

    /// Compare recorded cable delay across two revisions.
    pub fn compare_channel_cable_delays(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "record_id":name,
            "old":self.channel_cable_delay_report(old,name)?,
            "new":self.channel_cable_delay_report(new,name)?,
        }))
    }

    /// Resolve cable delay from length and propagation rate at a saved revision.
    pub fn channel_cable_delay_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .channel_budgets
            .cable_delay_report(revision, name)
    }

    /// Sum signed package offsets using the pair's stored leg order.
    pub fn channel_package_skew_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .channel_budgets
            .package_skew_report(board, revision, name)
    }

    /// Resolve the authored connector delay terms for a project revision.
    pub fn channel_connector_delay_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .channel_budgets
            .connector_delay_report(revision, name)
    }

    /// Publish the inspected domain crossing with its source revision.
    pub fn export_clock_domain_crossing(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.clock_domain_crossing_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "clock-crossing-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "clock-crossing-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Inspect the two domains and synchronizer declaration of a named crossing.
    pub fn clock_domain_crossing_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .clock_distribution
            .domain_crossing_report(revision, name)
    }

    /// Annotate unknown and over-limit jitter budgets by input record.
    pub fn clock_jitter_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.clock_jitter_reports(revision)?;
        let findings: Vec<_> = reports.iter().filter_map(|report| {
            let (kind,message) = match report["outcome"].as_str()? {
                "unknown_total" => ("unspecified_jitter","At least one contribution is unspecified, so the sum remains unknown."),
                "over_limit" => ("excess_jitter","The additive total exceeds the saved jitter limit."),
                _ => return None,
            };
            Some(serde_json::json!({
                "kind":kind,"budget_id":report["budget_id"],"source_id":report["inputs"]["source_id"],
                "contributors":report["missing_contributions"],"message":message,
            }))
        }).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Evaluate additive jitter budgets while preserving unknown contributions.
    pub fn clock_jitter_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.board(revision)?
            .clock_distribution
            .jitter_reports(revision)
    }

    /// Compare the same fanout limit across two saved revisions.
    pub fn compare_clock_fanout_reports(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "limit_id":name,
            "old":self.clock_fanout_limit_report(old,name)?,
            "new":self.clock_fanout_limit_report(new,name)?,
        }))
    }

    /// Count direct buffer loads against the selected source limit.
    pub fn clock_fanout_limit_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .clock_distribution
            .fanout_limit_report(revision, name)
    }

    /// Resolve each divider output using the selected revision's source frequency.
    pub fn clock_divider_chain_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .clock_distribution
            .divider_chain_report(revision, name)
    }

    /// Inspect a saved oscillator and its direct buffer connections.
    pub fn clock_source_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .clock_distribution
            .source_report(revision, name)
    }

    /// Publish a yield result and its input revision as portable evidence.
    pub fn export_tolerance_yield(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.tolerance_yield_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "tolerance-yield-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "tolerance-yield-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Count recorded tolerance study outcomes at the selected revision.
    pub fn tolerance_yield_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .tolerance_studies
            .yield_report(revision, name)
    }

    /// Explain merged corners and retain every source corner identifier.
    pub fn tolerance_corner_review(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        let report = self.tolerance_corner_plan_report(revision, name)?;
        let runs = report["runs"].as_array().ok_or("missing tolerance runs")?;
        let findings: Vec<_> = runs.iter().filter(|run|
            run["source_corner_ids"].as_array().is_some_and(|ids| ids.len() > 1)
        ).map(|run| serde_json::json!({
            "kind":"duplicate_corner","plan_id":name,"values":run["values"],
            "source_corner_ids":run["source_corner_ids"],
            "message":"These corners share one run because each component endpoint is identical.",
        })).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "report":report,"findings":findings,
        }))
    }

    /// Group identical component endpoint assignments into the same run.
    pub fn tolerance_corner_plan_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .tolerance_studies
            .corner_plan_report(revision, name)
    }

    /// Compare saved tolerance draws from two project revisions.
    pub fn compare_tolerance_sample_sets(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "sample_set_id":name,
            "old":self.tolerance_sample_set_report(old,name)?,
            "new":self.tolerance_sample_set_report(new,name)?,
        }))
    }

    /// Generate the reproducible position and matched values for each requested draw.
    pub fn tolerance_sample_set_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .tolerance_studies
            .sample_set_report(revision, name)
    }

    /// Apply one common tolerance position to the selected matched components.
    pub fn correlated_tolerance_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .tolerance_studies
            .correlation_report(revision, name)
    }

    /// Calculate the outward-rounded component value bounds.
    pub fn component_tolerance_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .tolerance_studies
            .component_range_report(revision, name)
    }

    /// Publish a trace alignment result with the source snapshot identity.
    pub fn export_waveform_alignment(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.waveform_alignment_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "waveform-alignment-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "waveform-alignment-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Translate the reference trace so its first selected trigger meets the observed trigger.
    pub fn waveform_alignment_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .waveforms
            .alignment_report(revision, name)
    }

    /// Explain each final settling window with a reference to its authored check.
    pub fn waveform_settling_review(&self, revision: u64) -> Result<serde_json::Value> {
        let reports = self.waveform_settling_reports(revision)?;
        let findings: Vec<_> = reports.iter().map(|report| serde_json::json!({
            "kind":"settling_time","check_id":report["check_id"],"trace_id":report["inputs"]["trace_id"],
            "outcome":report["outcome"],"last_excursion_ns":report["last_excursion_ns"],
            "message":if report["outcome"] == "settled" {
                "The final in-band window meets the dwell requirement."
            } else {
                "The final in-band window has insufficient observed time after the last excursion."
            },
        })).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "reports":reports,"findings":findings,
        }))
    }

    /// Measure the final observed in-band interval for every settling check.
    pub fn waveform_settling_reports(&self, revision: u64) -> Result<Vec<serde_json::Value>> {
        self.board(revision)?.waveforms.settling_reports(revision)
    }

    /// Compare the same pulse measurement across two project revisions.
    pub fn compare_waveform_pulse_width_reports(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "pulse_id":name,
            "old":self.waveform_pulse_width_report(old,name)?,
            "new":self.waveform_pulse_width_report(new,name)?,
        }))
    }

    /// Measure complete and open high pulses for one waveform revision.
    pub fn waveform_pulse_width_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .waveforms
            .pulse_width_report(revision, name)
    }

    /// Measure the chosen edge crossings for a saved voltage trace.
    pub fn waveform_crossing_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .waveforms
            .crossing_report(revision, name)
    }

    /// Normalize the trace to exact decimal volts for a saved revision.
    pub fn voltage_trace_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?.waveforms.trace_report(revision, name)
    }

    /// Publish the run state together with its selected revision identity.
    pub fn export_experiment_run(
        &self,
        revision: u64,
        name: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        let report = self.experiment_run_report(revision, name)?;
        crate::fab::publish_fresh_archive(
            destination,
            &BTreeMap::from([
                (
                    "experiment-run-source.json".into(),
                    serde_json::to_string_pretty(&source)?,
                ),
                (
                    "experiment-run-outcome.json".into(),
                    serde_json::to_string_pretty(&report)?,
                ),
            ]),
        )?;
        Ok(report)
    }

    /// Report captured jobs and the cancellation state at a chosen revision.
    pub fn experiment_run_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?.experiments.run_report(revision, name)
    }

    /// Return the jobs and an explanation linked to the source parameter plan.
    pub fn experiment_parameter_plan_review(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let report = self.experiment_parameter_plan_report(revision, name)?;
        Ok(serde_json::json!({
            "revision":revision,"snapshot_id":snapshot_digest(self.board(revision)?)?,
            "report":report,"findings":[{
                "kind":"parameter_plan_expansion","plan_id":name,
                "job_count":report["job_count"],
                "message":"The plan assigns one value per parameter to each job and repeats the assignments for every selected corner.",
            }],
        }))
    }

    /// Enumerate the selected experiment parameter and corner combinations.
    pub fn experiment_parameter_plan_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .experiments
            .parameter_plan_report(revision, name)
    }

    /// Compare the sampling inputs and times from two chosen revisions.
    pub fn compare_transient_sampling_reports(
        &self,
        old: u64,
        new: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        Ok(serde_json::json!({
            "sampling_id":name,
            "old":self.transient_sampling_report(old,name)?,
            "new":self.transient_sampling_report(new,name)?,
        }))
    }

    /// Evaluate the sampling times for a saved transient experiment.
    pub fn transient_sampling_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .experiments
            .transient_sampling_report(revision, name)
    }

    /// Evaluate the saved logarithmic frequency grid for one revision.
    pub fn ac_decades_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .experiments
            .ac_decades_report(revision, name)
    }

    /// Evaluate the saved voltage grid at the selected project revision.
    pub fn dc_sweep_report(&self, revision: u64, name: &str) -> Result<serde_json::Value> {
        self.board(revision)?
            .experiments
            .dc_sweep_report(revision, name)
    }

    /// Resolve authored exclusions alongside the electrical device lines.
    pub fn spice_simulation_exclusion_report(&self, revision: u64) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .spice_netlists
            .simulation_exclusion_report(board, revision)
    }

    /// Annotate subcircuit lines with their hierarchical source and terminal binding.
    pub fn spice_hierarchical_subcircuit_review(&self, revision: u64) -> Result<serde_json::Value> {
        let report = self.spice_hierarchical_subcircuit_report(revision, None)?;
        let findings: Vec<_> = report["instances"].as_array().into_iter().flatten().map(|instance| {
            serde_json::json!({
                "kind":"hierarchical_instance",
                "record_id":instance["id"],"source_path":instance["path"],
                "binding_id":instance["binding_id"],"instance":instance["instance"],
                "message":format!(
                    "SPICE instance {} uses the full sheet path {} and the terminal order from binding {}.",
                    instance["instance"].as_str().unwrap_or_default(),
                    instance["path"].as_str().unwrap_or_default(),
                    instance["binding_id"].as_str().unwrap_or_default(),
                ),
            })
        }).collect();
        Ok(serde_json::json!({
            "revision":revision,"snapshot_sha256":snapshot_digest(self.board(revision)?)?,
            "report":report,"findings":findings,
        }))
    }

    /// Render every selected hierarchical subcircuit for one revision.
    pub fn spice_hierarchical_subcircuit_report(
        &self,
        revision: u64,
        ground_alias_id: Option<&str>,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .spice_netlists
            .hierarchical_subcircuit_report(board, revision, ground_alias_id)
    }

    /// Render one voltage-controlled source in positive/negative terminal order.
    pub fn spice_controlled_source_report(
        &self,
        revision: u64,
        name: &str,
        ground_alias_id: Option<&str>,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .spice_netlists
            .controlled_source_report(board, revision, name, ground_alias_id)
    }

    /// Encode the authored passive component value for one revision.
    pub fn spice_passive_value_report(
        &self,
        revision: u64,
        component: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_netlists
            .passive_value_report(revision, component)
    }

    /// Resolve the declared return nets for one revision to SPICE node zero.
    pub fn spice_ground_alias_report(
        &self,
        revision: u64,
        name: &str,
    ) -> Result<serde_json::Value> {
        let board = self.board(revision)?;
        board
            .spice_netlists
            .ground_alias_report(board, revision, name)
    }

    pub fn spice_include_graph_review(&self, revision: u64) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .include_graph_review(revision)
    }

    /// Preview local SPICE model files eligible for a shared export.
    pub fn spice_shared_model_report(
        &self,
        revision: u64,
        project_path: &Path,
        graph: &str,
    ) -> Result<serde_json::Value> {
        self.board(revision)?
            .spice_models
            .shared_model_report(revision, project_path, graph)
    }

    /// Publish only shareable SPICE models and the evidence identifying the input snapshot.
    pub fn export_spice_shared_models(
        &self,
        revision: u64,
        project_path: &Path,
        graph: &str,
        destination: &Path,
    ) -> Result<serde_json::Value> {
        let source = self.snapshot_identity(revision)?;
        self.board(revision)?.spice_models.export_shared_models(
            revision,
            project_path,
            graph,
            &source,
            destination,
        )
    }

    fn entry(&self, revision: u64) -> Result<&Revision> {
        usize::try_from(revision)
            .ok()
            .and_then(|index| self.revisions.get(index))
            .ok_or_else(|| format!("unknown revision {revision}").into())
    }

    pub fn check_head(&self, expected: u64) -> Result<()> {
        if expected != self.head {
            let mut error = CallError::new(
                tool_codes::STALE_REVISION,
                "Retry with the current revision.",
            )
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
        board.pin_plan.validate()?;
        board.firmware_interface.validate()?;
        board.power_sequencing.validate()?;
        board.power_budgets.validate()?;
        board.battery_estimates.validate()?;
        board.dc_networks.validate()?;
        board.thermal_estimates.validate()?;
        board.spice_models.validate()?;
        board.spice_netlists.validate(&board)?;
        board.experiments.validate()?;
        board.waveforms.validate()?;
        board.tolerance_studies.validate()?;
        board.clock_distribution.validate()?;
        board.channel_budgets.validate(&board)?;
        board.flex_construction.validate(&board)?;
        board.fold_inspection.validate(&board)?;
        board.hdi_construction.validate(&board)?;
        board.fabrication_coupons.validate(&board)?;
        board.board_serials.validate(&board)?;
        board.probe_planning.validate(&board)?;
        board.test_fixture.validate(&board)?;
        board.functional_fixture.validate(&board)?;
        board.test_results.validate(&board)?;
        board.line_fixture.validate(&board)?;
        board.printing_fixture.validate(&board)?;
        board.flying_probe.validate(&board)?;
        board.boundary_scan.validate(&board)?;
        self.append(board, Some(self.head));
        Ok(result)
    }

    fn append(&mut self, board: Board, parent: Option<u64>) {
        self.append_snapshot(Arc::new(board), parent);
    }

    fn append_snapshot(&mut self, board: Arc<Board>, parent: Option<u64>) {
        for (format, _, enabled) in format_features(&board) {
            if enabled {
                self.format = self.format.max(format);
            }
        }
        self.head = self.revisions.len() as u64;
        self.revisions.push(Revision { parent, board });
        if let Some(index) = self.descendants.get_mut() {
            index.push(Vec::new());
            if let Some(parent) = parent
                && let Some(children) = index.get_mut(parent as usize)
            {
                children.push(self.head);
            }
        }
    }

    pub fn checkpoint(&mut self, expected: u64, name: String) -> Result<()> {
        self.check_head(expected)?;
        id(&name)?;
        self.checkpoints.insert(name, self.head);
        Ok(())
    }

    fn snapshot_with_serial_retirements(&self, mut snapshot: Arc<Board>) -> Result<Arc<Board>> {
        let current = &self.board(self.head)?.board_serials;
        if current.has_retirements() {
            Arc::make_mut(&mut snapshot)
                .board_serials
                .preserve_retirements_from(current);
        }
        Ok(snapshot)
    }

    pub fn restore(&mut self, expected: u64, name: &str) -> Result<()> {
        self.check_head(expected)?;
        let revision = *self.checkpoints.get(name).ok_or("unknown checkpoint")?;
        let snapshot =
            self.snapshot_with_serial_retirements(self.entry(revision)?.board.clone())?;
        self.append_snapshot(snapshot, Some(self.head));
        Ok(())
    }

    pub fn undo(&mut self, expected: u64) -> Result<()> {
        self.check_head(expected)?;
        let target = self.entry(self.head)?.parent.ok_or("nothing to undo")?;
        let entry = self.entry(target)?;
        let snapshot = self.snapshot_with_serial_retirements(entry.board.clone())?;
        self.append_snapshot(snapshot, entry.parent);
        Ok(())
    }

    pub fn checkpoints(&self) -> &BTreeMap<String, u64> {
        &self.checkpoints
    }

    fn descendants_index(&self) -> &[Vec<u64>] {
        self.descendants.get_or_init(|| {
            let mut index = vec![Vec::new(); self.revisions.len()];
            for (revision, entry) in self.revisions.iter().enumerate() {
                if let Some(parent) = entry.parent.and_then(|parent| usize::try_from(parent).ok())
                    && let Some(children) = index.get_mut(parent)
                {
                    children.push(revision as u64);
                }
            }
            index
        })
    }

    pub(crate) fn snapshot_identity(&self, revision: u64) -> Result<serde_json::Value> {
        let entry = self.entry(revision)?;
        Ok(
            serde_json::json!({"revision":revision,"parent":entry.parent,
            "snapshot_id":snapshot_digest(&entry.board)?}),
        )
    }

    /// Direct children ordered by revision number.
    pub fn direct_descendants(&self, revision: u64) -> Result<&[u64]> {
        self.entry(revision)?;
        Ok(&self.descendants_index()[revision as usize])
    }

    pub(crate) fn history_report(&self) -> serde_json::Value {
        use serde_json::json;
        let children = self.descendants_index();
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

    /// Build a standalone project containing only the requested revision.
    ///
    /// The board is cloned so exporting a snapshot never changes project history.
    pub(crate) fn single_revision_snapshot(&self, revision: u64) -> Result<Self> {
        let board = self.entry(revision)?.board.clone();
        let format = format_features(&board)
            .into_iter()
            .filter_map(|(format, _, enabled)| enabled.then_some(format))
            .max()
            .unwrap_or(TWO_LAYER_FORMAT);
        Ok(Self {
            format,
            head: 0,
            revisions: vec![Revision {
                parent: None,
                board,
            }],
            checkpoints: BTreeMap::new(),
            descendants: OnceLock::new(),
            annotations: BTreeMap::new(),
        })
    }

    fn include_ancestry(&self, mut revision: u64, retained: &mut BTreeSet<u64>) -> Result<()> {
        while retained.insert(revision) {
            let Some(parent) = self.entry(revision)?.parent else {
                break;
            };
            revision = parent;
        }
        Ok(())
    }

    fn retained_copy(
        &self,
        head: u64,
        retained: &BTreeSet<u64>,
    ) -> Result<(Self, BTreeMap<u64, u64>)> {
        let revision_map: BTreeMap<_, _> = retained
            .iter()
            .enumerate()
            .map(|(new, old)| (*old, new as u64))
            .collect();
        let revisions = retained
            .iter()
            .map(|&old| {
                let entry = self.entry(old)?;
                let parent = entry.parent.map(|parent| revision_map[&parent]);
                Ok(Revision {
                    parent,
                    board: entry.board.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let checkpoints = self
            .checkpoints
            .iter()
            .filter_map(|(name, old)| revision_map.get(old).map(|new| (name.clone(), *new)))
            .collect();
        let annotations = self
            .annotations
            .iter()
            .filter_map(|(revision, value)| {
                revision_map
                    .get(revision)
                    .map(|mapped| (*mapped, value.clone()))
            })
            .collect();
        let mut copy = Self {
            format: TWO_LAYER_FORMAT,
            head: revision_map[&head],
            revisions,
            checkpoints,
            descendants: OnceLock::new(),
            annotations,
        };
        copy.format = copy
            .format_requirements()
            .last_key_value()
            .map_or(TWO_LAYER_FORMAT, |(format, _)| *format);
        Ok((copy, revision_map))
    }

    pub(crate) fn checkpoint_lineage_snapshot(
        &self,
        name: &str,
    ) -> Result<(Self, BTreeMap<u64, u64>)> {
        let checkpoint = *self.checkpoints.get(name).ok_or("unknown checkpoint")?;
        let mut retained = BTreeSet::new();
        self.include_ancestry(checkpoint, &mut retained)?;
        self.retained_copy(checkpoint, &retained)
    }

    fn pruning_roots(&self) -> Result<(BTreeSet<u64>, BTreeSet<u64>)> {
        let mut head_lineage = BTreeSet::new();
        self.include_ancestry(self.head, &mut head_lineage)?;
        let mut retained = head_lineage.clone();
        for &revision in self.checkpoints.values() {
            self.include_ancestry(revision, &mut retained)?;
        }
        Ok((head_lineage, retained))
    }

    pub(crate) fn pruning_preview(&self) -> Result<serde_json::Value> {
        let (head_lineage, retained) = self.pruning_roots()?;
        let removed: Vec<_> = (0..self.revisions.len() as u64)
            .filter(|revision| !retained.contains(revision))
            .collect();
        let checkpoint_only: Vec<_> = retained.difference(&head_lineage).copied().collect();
        Ok(serde_json::json!({
            "revision": self.head,
            "retained_revision_count": retained.len(),
            "removed_revision_count": removed.len(),
            "checkpoint_only_revision_count": checkpoint_only.len(),
            "retained_revision_ids": retained,
            "removed_revision_ids": removed,
            "checkpoint_only_revision_ids": checkpoint_only
        }))
    }

    pub(crate) fn compacted_copy(&self) -> Result<(Self, BTreeMap<u64, u64>)> {
        let (_, retained) = self.pruning_roots()?;
        self.retained_copy(self.head, &retained)
    }

    pub fn selected(&self, revision: u64) -> Result<Self> {
        self.entry(revision)?;
        let mut selected = self.clone();
        selected.head = revision;
        selected.revisions.truncate(revision as usize + 1);
        selected.descendants = OnceLock::new();
        selected.checkpoints.retain(|_, saved| *saved <= revision);
        selected.annotations.retain(|saved, _| *saved <= revision);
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
        let mut report = json!({
            "revision": self.head,
            "format": self.format,
            "minimum_format": minimum_format,
            "features": features,
        });
        if self.format == DEDUPLICATED_SNAPSHOT_FORMAT {
            report["snapshot_storage"] = json!("deduplicated");
        }
        report
    }

    fn read(path: &Path) -> Result<Self> {
        Self::from_reader(std::io::BufReader::new(File::open(path)?))
    }

    fn from_reader(reader: impl std::io::Read) -> Result<Self> {
        let mut project: Self = serde_json::from_reader(reader)?;
        if project.format != DEDUPLICATED_SNAPSHOT_FORMAT {
            for entry in &mut project.revisions {
                normalize_legacy_pour(Arc::make_mut(&mut entry.board))?;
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
                | PER_LAYER_PAD_FORMAT
                | FACE_MASK_FORMAT
                | FACE_PASTE_FORMAT
                | FACE_MASK_PRESENCE_FORMAT
                | LAYER_SCOPED_KEEPOUT_FORMAT
                | CONNECTED_POUR_AREA_FORMAT
                | POUR_OPENING_FORMAT
                | MINIMUM_THERMAL_SPOKES_FORMAT
                | PAD_RELATIVE_THERMAL_FORMAT
                | PAD_POUR_OVERRIDE_FORMAT
                | VIA_POUR_RELIEF_FORMAT
                | TRACK_TAPER_FORMAT
                | SHEET_TEMPLATE_FORMAT
                | TEMPLATE_INSTANCE_FORMAT
                | TEMPLATE_REFERENCE_FORMAT
                | TEMPLATE_PROJECTION_FORMAT
                | IMPORTED_MODELS_FORMAT
                | MECHANICAL_REGIONS_FORMAT
                | MATING_CLEARANCES_FORMAT
                | PHYSICAL_STACKUP_FORMAT
                | STACKUP_REFERENCES_FORMAT
                | FABRICATION_RULES_FORMAT
                | STENCIL_GRID_FORMAT
                | PASTE_EXCLUSIONS_FORMAT
                | ASSEMBLY_VARIANT_VALUE_FORMAT
                | ASSEMBLY_VARIANT_ALTERNATE_FORMAT
                | ASSEMBLY_DATUM_FORMAT
                | BOTTOM_PLACEMENT_FORMAT
                | PLACEMENT_GROUP_FORMAT
                | PLACEMENT_CONSTRAINT_FORMAT
                | PAIR_TERMINALS_FORMAT
                | DEDUPLICATED_SNAPSHOT_FORMAT
                | ENCLOSURE_ENVELOPE_FORMAT
                | MATING_APPROACH_FORMAT
                | OPTIONAL_ENCLOSURE_FORMAT
                | DATUM_MOUNTING_FEATURE_FORMAT
                | CABLE_APPROACH_FORMAT
                | CHANGE_REQUEST_IDENTITY_FORMAT
                | CHANGE_REQUEST_OBJECTS_FORMAT
                | CHANGE_REQUEST_RATIONALE_FORMAT
                | CHANGE_REQUEST_DEADLINE_FORMAT
                | CHANGE_REQUEST_DEPENDENCIES_FORMAT
                | FROZEN_ASSEMBLY_SNAPSHOT_FORMAT
                | BRANCH_ORIGIN_FORMAT
                | BASELINE_LABEL_FORMAT
                | BASELINE_EXCLUSION_FORMAT
                | BASELINE_RETIREMENT_FORMAT
                | SYMBOL_RENAME_MATCH_FORMAT
                | PIN_RECONNECT_MATCH_FORMAT
                | SHEET_DELETION_MATCH_FORMAT
                | PARALLEL_PROPERTY_MATCH_FORMAT
                | SYMBOL_RESOLUTION_REPLAY_FORMAT
                | FOOTPRINT_MOVE_MATCH_FORMAT
                | TRACE_REPLACEMENT_MATCH_FORMAT
                | VIA_DELETION_MATCH_FORMAT
                | OUTLINE_BOUNDARY_MATCH_FORMAT
                | LAYOUT_LOCK_MATCH_FORMAT
                | REVIEWER_ASSIGNMENT_FORMAT
                | APPROVAL_QUORUM_FORMAT
                | CONDITIONAL_APPROVAL_FORMAT
                | REJECTION_HISTORY_FORMAT
                | APPROVAL_TRANSFER_FORMAT
                | TEMPLATE_SUPPLY_PORT_FORMAT
                | TEMPLATE_PARAMETER_FORMAT
                | NESTED_BLOCK_SELECTION_FORMAT
                | BLOCK_ISOLATION_POLICY_FORMAT
                | BLOCK_VERSION_PIN_FORMAT
                | BLOCK_PORT_MIGRATION_FORMAT
                | BLOCK_PARAMETER_MIGRATION_FORMAT
                | BLOCK_INSTANCE_EXCEPTION_FORMAT
                | NESTED_UPGRADE_PLAN_FORMAT
                | BLOCK_UPGRADE_BATCH_FORMAT
                | BUS_RANGE_FORMAT
                | SPARSE_BUS_FORMAT
                | BUS_CONCATENATION_FORMAT
                | BUS_SLICE_CONNECTION_FORMAT
                | BUS_BIT_ALIAS_FORMAT
                | PIN_BANK_VOLTAGE_FORMAT
                | PIN_CONFIGURATION_FORMAT
                | PIN_CLOCK_INPUT_FORMAT
                | PIN_PAIR_ALLOCATION_FORMAT
                | PIN_PACKAGE_MIGRATION_FORMAT
                | FIRMWARE_GPIO_MAP_FORMAT
                | FIRMWARE_SIGNAL_POLARITY_FORMAT
                | FIRMWARE_STARTUP_MODE_FORMAT
                | FIRMWARE_MUX_TABLE_FORMAT
                | FIRMWARE_MAP_COMPARISON_FORMAT
                | RAIL_ENABLE_DEPENDENCY_FORMAT
                | RAIL_SETTLING_INTERVAL_FORMAT
                | RESET_RELEASE_FORMAT
                | RAIL_SHUTDOWN_FORMAT
                | POWER_BROWNOUT_FORMAT
                | POWER_OPERATING_MODE_FORMAT
                | POWER_DUTY_PROFILE_FORMAT
                | POWER_CONVERTER_STAGE_FORMAT
                | POWER_LOAD_GROUP_FORMAT
                | POWER_SUPPLY_LIMIT_FORMAT
                | BATTERY_CAPACITY_FORMAT
                | BATTERY_STANDBY_LOAD_FORMAT
                | BATTERY_MISSION_FORMAT
                | BATTERY_RESERVE_FORMAT
                | BATTERY_RUNTIME_SCENARIO_FORMAT
                | DC_COPPER_BRANCH_FORMAT
                | DC_PARALLEL_GROUP_FORMAT
                | DC_CONTACT_RESISTANCE_FORMAT
                | DC_TEMPERATURE_MODEL_FORMAT
                | DC_ISLAND_STUDY_FORMAT
                | DC_REFERENCE_SELECTION_FORMAT
                | DC_FIXED_CURRENT_FORMAT
                | DC_SOURCE_SHARING_FORMAT
                | DC_VOLTAGE_LIMIT_FORMAT
                | DC_CURRENT_BALANCE_FORMAT
                | THERMAL_COMPONENT_LOSS_FORMAT
                | THERMAL_AMBIENT_SCENARIO_FORMAT
                | THERMAL_RESISTANCE_CHAIN_FORMAT
                | THERMAL_SHARED_HEATSINK_FORMAT
                | THERMAL_TEMPERATURE_MARGIN_FORMAT
                | SPICE_LOCAL_MODEL_FILE_FORMAT
                | SPICE_SUBCIRCUIT_BINDING_FORMAT
                | SPICE_CORNER_SELECTION_FORMAT
                | SPICE_INCLUDE_GRAPH_FORMAT
                | SPICE_REDISTRIBUTION_FORMAT
                | SPICE_GROUND_ALIASES_FORMAT
                | SPICE_PASSIVE_VALUE_FORMAT
                | SPICE_CONTROLLED_SOURCE_FORMAT
                | SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT
                | SPICE_SIMULATION_EXCLUSION_FORMAT
                | EXPERIMENT_DC_SWEEP_FORMAT
                | EXPERIMENT_AC_DECADES_FORMAT
                | EXPERIMENT_TRANSIENT_SAMPLING_FORMAT
                | EXPERIMENT_PARAMETER_PLAN_FORMAT
                | EXPERIMENT_RUN_FORMAT
                | VOLTAGE_TRACE_FORMAT
                | WAVEFORM_CROSSING_FORMAT
                | WAVEFORM_PULSE_WIDTH_FORMAT
                | WAVEFORM_SETTLING_FORMAT
                | WAVEFORM_ALIGNMENT_FORMAT
                | COMPONENT_TOLERANCE_FORMAT
                | CORRELATED_TOLERANCE_FORMAT
                | TOLERANCE_SAMPLE_SET_FORMAT
                | TOLERANCE_CORNER_PLAN_FORMAT
                | TOLERANCE_YIELD_STUDY_FORMAT
                | CLOCK_SOURCE_FORMAT
                | CLOCK_DIVIDER_CHAIN_FORMAT
                | CLOCK_FANOUT_LIMIT_FORMAT
                | CLOCK_JITTER_BUDGET_FORMAT
                | CLOCK_DOMAIN_CROSSING_FORMAT
                | CHANNEL_CONNECTOR_DELAY_FORMAT
                | CHANNEL_PACKAGE_SKEW_FORMAT
                | CHANNEL_CABLE_DELAY_FORMAT
                | CHANNEL_DESKEW_WINDOW_FORMAT
                | CHANNEL_UNCERTAINTY_FORMAT
                | FLEX_REGION_FORMAT
                | FLEX_LAYER_AVAILABILITY_FORMAT
                | FLEX_BEND_AXIS_FORMAT
                | FLEX_BEND_RADIUS_FORMAT
                | FLEX_STIFFENER_FORMAT
                | FOLD_HINGE_GRAPH_FORMAT
                | FOLD_POSE_FORMAT
                | FOLD_COMPONENT_POSE_FORMAT
                | FOLD_SEQUENCE_FORMAT
                | FOLD_FLAT_RECOVERY_FORMAT
                | HDI_LAMINATION_PLAN_FORMAT
                | HDI_LASER_DRILL_FORMAT
                | HDI_CAPTURE_STACK_FORMAT
                | HDI_STAGGER_CHECK_FORMAT
                | HDI_VIA_FILL_FORMAT
                | COUPON_RAIL_FORMAT
                | COUPON_IMPEDANCE_WITNESS_FORMAT
                | COUPON_VIA_CHAIN_FORMAT
                | COUPON_REGISTRATION_FORMAT
                | COUPON_REMOVAL_FORMAT
                | BOARD_SERIAL_BATCH_FORMAT
                | PANEL_SERIAL_MAPPING_FORMAT
                | SERIAL_LEGEND_FORMAT
                | SERIAL_DATA_MATRIX_FORMAT
                | SERIAL_RETIREMENT_FORMAT
                | PROBE_COVERAGE_FORMAT
                | PROBE_TIP_FORMAT
                | PROBE_APPROACH_FORMAT
                | PROBE_SPACING_FORMAT
                | PROBE_SELECTION_FORMAT
                | FIXTURE_DATUM_FORMAT
                | FIXTURE_SPRING_FORMAT
                | FIXTURE_SUPPORT_FORMAT
                | FIXTURE_FORCE_FORMAT
                | FIXTURE_DRILL_FORMAT
                | FLYING_PROBE_REACH_FORMAT
                | FLYING_PROBE_LIFT_FORMAT
                | FLYING_PROBE_VISIT_FORMAT
                | FLYING_PROBE_CONTINUITY_FORMAT
                | FLYING_PROBE_ISOLATION_FORMAT
                | BSDL_PACKAGE_MAP_FORMAT
                | BOUNDARY_SCAN_CHAIN_FORMAT
                | BOUNDARY_SCAN_INSTRUCTION_FORMAT
                | BOUNDARY_SCAN_BYPASS_FORMAT
                | BOUNDARY_SCAN_OUTPUT_STATES_FORMAT
                | FUNCTIONAL_RESOURCE_FORMAT
                | FUNCTIONAL_STIMULUS_FORMAT
                | FUNCTIONAL_WINDOW_FORMAT
                | FUNCTIONAL_RETRY_FORMAT
                | FUNCTIONAL_CLEANUP_FORMAT
                | TEST_RESULT_STATION_FORMAT
                | TEST_RESULT_CALIBRATION_FORMAT
                | TEST_RESULT_INGESTION_FORMAT
                | TEST_RESULT_FAILURE_FORMAT
                | TEST_RESULT_RETEST_FORMAT
                | LINE_FEEDER_FORMAT
                | LINE_NOZZLE_FORMAT
                | LINE_REEL_FORMAT
                | LINE_TRAY_FORMAT
                | LINE_CHANGEOVER_FORMAT
                | PRINTING_SQUEEGEE_FORMAT
                | PRINTING_VOLUME_FORMAT
                | PRINTING_TRANSFER_FORMAT
                | PRINTING_IMBALANCE_FORMAT
                | PRINTING_INSPECTION_FORMAT
        ) || !valid_topology(
            project.head,
            project.revisions.iter().map(|entry| entry.parent),
            &project.checkpoints,
        ) {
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
        if project.format < PER_LAYER_PAD_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| has_pad_layer_overrides(&entry.board))
        {
            return Err("per-layer pad lands require Etchline project format 9".into());
        }
        if project.format < FACE_MASK_FORMAT
            && project.revisions.iter().any(|entry| {
                has_face_apertures(&entry.board, crate::apertures::Settings::has_face_mask)
            })
        {
            return Err(
                "face-specific solder-mask margins require Etchline project format 10".into(),
            );
        }
        if project.format < FACE_PASTE_FORMAT
            && project.revisions.iter().any(|entry| {
                has_face_apertures(&entry.board, crate::apertures::Settings::has_face_paste)
            })
        {
            return Err(
                "face-specific solder-paste margins require Etchline project format 11".into(),
            );
        }
        if project.format < FACE_MASK_PRESENCE_FORMAT
            && project.revisions.iter().any(|entry| {
                has_face_apertures(
                    &entry.board,
                    crate::apertures::Settings::has_face_mask_presence,
                )
            })
        {
            return Err(
                "face-specific mask layer presence requires Etchline project format 12".into(),
            );
        }
        if project.format < LAYER_SCOPED_KEEPOUT_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .keepouts
                    .values()
                    .any(|keepout| keepout.layer_names().is_some())
            })
        {
            return Err("named keepout layer sets require Etchline project format 13".into());
        }
        if project.format < CONNECTED_POUR_AREA_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .dfm_rules
                    .minimum_connected_pour_area_um2
                    .is_some()
            })
        {
            return Err("minimum connected pour area requires Etchline project format 14".into());
        }
        if project.format < POUR_OPENING_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| pour.minimum_width_um.is_some())
            })
        {
            return Err("minimum pour width requires Etchline project format 15".into());
        }
        if project.format < MINIMUM_THERMAL_SPOKES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dfm_rules.minimum_thermal_spokes.is_some())
        {
            return Err("minimum thermal spokes requires Etchline project format 16".into());
        }
        if project.format < PAD_RELATIVE_THERMAL_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| {
                        pour.thermal_spokes == Some(crate::pour::ThermalSpokes::PadRelative)
                    })
            })
        {
            return Err("pad-relative thermal spokes require Etchline project format 17".into());
        }
        if project.format < PAD_POUR_OVERRIDE_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| !pour.pad_overrides.is_empty())
            })
        {
            return Err(
                "per-pad copper pour connections requires Etchline project format 18".into(),
            );
        }
        if project.format < VIA_POUR_RELIEF_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .pour
                    .iter()
                    .chain(entry.board.pours.values())
                    .any(|pour| pour.via_connection.is_some())
            })
        {
            return Err("explicit via relief requires Etchline project format 19".into());
        }
        if project.format < TRACK_TAPER_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .tracks
                    .values()
                    .any(|track| track.taper_end_width_um.is_some())
            })
        {
            return Err("tapered tracks require Etchline project format 20".into());
        }
        if project.format < PAIR_TERMINALS_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .differential_pairs
                    .values()
                    .any(|pair| pair.terminals.is_some())
            })
        {
            return Err("explicit pair terminals require Etchline project format 21".into());
        }
        if project.format < SHEET_TEMPLATE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_templates())
        {
            return Err("sheet templates require Etchline project format 22".into());
        }
        if project.format < TEMPLATE_INSTANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_template_instances())
        {
            return Err("template instances require Etchline project format 23".into());
        }
        if project.format < TEMPLATE_REFERENCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_template_references())
        {
            return Err("template references require Etchline project format 24".into());
        }
        if project.format < TEMPLATE_PROJECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_template_projection())
        {
            return Err("projected templates require Etchline project format 25".into());
        }
        if project.format < IMPORTED_MODELS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.imported_models.is_empty())
        {
            return Err("imported models require Etchline project format 26".into());
        }
        if project.format < MECHANICAL_REGIONS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.is_empty())
        {
            return Err("mechanical regions require Etchline project format 27".into());
        }
        if project.format < MATING_CLEARANCES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.mating_clearances.is_empty())
        {
            return Err("mating clearances require Etchline project format 28".into());
        }
        if project.format < ENCLOSURE_ENVELOPE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.enclosure_envelopes.is_empty())
        {
            return Err("enclosure envelopes require Etchline project format 41".into());
        }
        if project.format < MATING_APPROACH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.mating_approaches.is_empty())
        {
            return Err("mating approaches require Etchline project format 42".into());
        }
        if project.format < OPTIONAL_ENCLOSURE_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .mechanical
                    .enclosure_envelopes
                    .values()
                    .any(|envelope| !envelope.enabled)
            })
        {
            return Err("optional enclosure parts require Etchline project format 43".into());
        }
        if project.format < DATUM_MOUNTING_FEATURE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.mounting_features.is_empty())
        {
            return Err("datum-local mounting features require Etchline project format 44".into());
        }
        if project.format < PRINTING_INSPECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.printing_fixture.has_print_inspections())
        {
            return Err(
                "printing inspection correlation requires Etchline project format 225".into(),
            );
        }
        if project.format < PRINTING_IMBALANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.printing_fixture.has_deposit_imbalances())
        {
            return Err("printing deposit imbalance requires Etchline project format 224".into());
        }
        if project.format < PRINTING_TRANSFER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.printing_fixture.has_transfer_efficiencies())
        {
            return Err("printing transfer efficiency requires Etchline project format 223".into());
        }
        if project.format < PRINTING_VOLUME_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.printing_fixture.has_paste_volumes())
        {
            return Err(
                "printing paste volume estimates require Etchline project format 222".into(),
            );
        }
        if project.format < PRINTING_SQUEEGEE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.printing_fixture.has_squeegee_limits())
        {
            return Err(
                "printing squeegee travel limits require Etchline project format 221".into(),
            );
        }
        if project.format < LINE_CHANGEOVER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.line_fixture.has_changeovers())
        {
            return Err("line changeover counts require Etchline project format 220".into());
        }
        if project.format < LINE_TRAY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.line_fixture.has_tray_pockets())
        {
            return Err("line tray pocket indexing requires Etchline project format 219".into());
        }
        if project.format < LINE_REEL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.line_fixture.has_reel_offsets())
        {
            return Err("line reel orientation offsets require Etchline project format 218".into());
        }
        if project.format < LINE_NOZZLE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.line_fixture.has_nozzles())
        {
            return Err("line nozzle compatibility requires Etchline project format 217".into());
        }
        if project.format < LINE_FEEDER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.line_fixture.has_feeder_slots())
        {
            return Err("line feeder slot assignments require Etchline project format 216".into());
        }
        if project.format < TEST_RESULT_RETEST_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_results.has_retest_lineages())
        {
            return Err("test result retest lineages require Etchline project format 215".into());
        }
        if project.format < TEST_RESULT_FAILURE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_results.has_failure_localizations())
        {
            return Err(
                "test result failure localizations require Etchline project format 214".into(),
            );
        }
        if project.format < TEST_RESULT_INGESTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_results.has_unit_results())
        {
            return Err("test result unit ingestion requires Etchline project format 213".into());
        }
        if project.format < TEST_RESULT_CALIBRATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_results.has_calibration_expiries())
        {
            return Err(
                "test result calibration expiry requires Etchline project format 212".into(),
            );
        }
        if project.format < TEST_RESULT_STATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_results.has_station_identities())
        {
            return Err(
                "test result station identities require Etchline project format 211".into(),
            );
        }
        if project.format < FUNCTIONAL_CLEANUP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.functional_fixture.has_cleanup_steps())
        {
            return Err("functional cleanup steps require Etchline project format 210".into());
        }
        if project.format < FUNCTIONAL_RETRY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.functional_fixture.has_retry_rules())
        {
            return Err("functional retry rules require Etchline project format 209".into());
        }
        if project.format < FUNCTIONAL_WINDOW_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.functional_fixture.has_measurement_windows())
        {
            return Err(
                "functional measurement windows require Etchline project format 208".into(),
            );
        }
        if project.format < FUNCTIONAL_STIMULUS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.functional_fixture.has_stimulus_limits())
        {
            return Err("functional stimulus limits require Etchline project format 207".into());
        }
        if project.format < FUNCTIONAL_RESOURCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.functional_fixture.has_resource_bindings())
        {
            return Err("functional resource bindings require Etchline project format 206".into());
        }
        if project.format < BOUNDARY_SCAN_OUTPUT_STATES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.boundary_scan.has_output_states())
        {
            return Err("boundary scan output states require Etchline project format 205".into());
        }
        if project.format < BOUNDARY_SCAN_BYPASS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.boundary_scan.has_bypass_plans())
        {
            return Err("boundary scan bypass plans require Etchline project format 204".into());
        }
        if project.format < BOUNDARY_SCAN_INSTRUCTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.boundary_scan.has_instruction_lengths())
        {
            return Err(
                "boundary scan instruction lengths require Etchline project format 203".into(),
            );
        }
        if project.format < BOUNDARY_SCAN_CHAIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.boundary_scan.has_scan_chains())
        {
            return Err("boundary scan chains require Etchline project format 202".into());
        }
        if project.format < BSDL_PACKAGE_MAP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.boundary_scan.has_package_maps())
        {
            return Err("BSDL package maps require Etchline project format 201".into());
        }
        if project.format < FLYING_PROBE_ISOLATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flying_probe.has_isolation_checks())
        {
            return Err("flying probe isolation requires Etchline project format 200".into());
        }
        if project.format < FLYING_PROBE_CONTINUITY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flying_probe.has_continuity_checks())
        {
            return Err("flying probe continuity requires Etchline project format 199".into());
        }
        if project.format < FLYING_PROBE_VISIT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flying_probe.has_visit_plans())
        {
            return Err("flying probe visit order requires Etchline project format 198".into());
        }
        if project.format < FLYING_PROBE_LIFT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flying_probe.has_lift_plans())
        {
            return Err("flying probe lift heights require Etchline project format 197".into());
        }
        if project.format < FLYING_PROBE_REACH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flying_probe.has_reach_plans())
        {
            return Err("flying probe head reach requires Etchline project format 196".into());
        }
        if project.format < FIXTURE_DRILL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_fixture.has_drill_charts())
        {
            return Err("fixture drill charts require Etchline project format 195".into());
        }
        if project.format < FIXTURE_FORCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_fixture.has_force_budgets())
        {
            return Err("fixture probe force budgets require Etchline project format 194".into());
        }
        if project.format < FIXTURE_SUPPORT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_fixture.has_support_posts())
        {
            return Err("fixture support posts require Etchline project format 193".into());
        }
        if project.format < FIXTURE_SPRING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_fixture.has_spring_checks())
        {
            return Err("fixture spring travel requires Etchline project format 192".into());
        }
        if project.format < FIXTURE_DATUM_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.test_fixture.has_datums())
        {
            return Err("fixture plate datums require Etchline project format 191".into());
        }
        if project.format < PROBE_SELECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.probe_planning.has_selection_plans())
        {
            return Err("probe setup selection requires Etchline project format 190".into());
        }
        if project.format < PROBE_SPACING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.probe_planning.has_spacing_checks())
        {
            return Err("probe spacing checks require Etchline project format 189".into());
        }
        if project.format < PROBE_APPROACH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.probe_planning.has_approach_checks())
        {
            return Err("probe approach sides require Etchline project format 188".into());
        }
        if project.format < PROBE_TIP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.probe_planning.has_tip_checks())
        {
            return Err("probe tip clearance requires Etchline project format 187".into());
        }
        if project.format < PROBE_COVERAGE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.probe_planning.has_coverage_objectives())
        {
            return Err("probe coverage objectives require Etchline project format 186".into());
        }
        if project.format < SERIAL_RETIREMENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.board_serials.has_retirements())
        {
            return Err("serial retirements require Etchline project format 185".into());
        }
        if project.format < SERIAL_DATA_MATRIX_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.board_serials.has_matrix_marks())
        {
            return Err("serial Data Matrix marks require Etchline project format 184".into());
        }
        if project.format < SERIAL_LEGEND_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.board_serials.has_legends())
        {
            return Err("serial legends require Etchline project format 183".into());
        }
        if project.format < PANEL_SERIAL_MAPPING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.board_serials.has_panel_mappings())
        {
            return Err("panel serial mappings require Etchline project format 182".into());
        }
        if project.format < BOARD_SERIAL_BATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.board_serials.has_batches())
        {
            return Err("serial batches require Etchline project format 181".into());
        }
        if project.format < COUPON_REMOVAL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fabrication_coupons.has_removal_boundaries())
        {
            return Err("coupon removal boundaries require Etchline project format 180".into());
        }
        if project.format < COUPON_REGISTRATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fabrication_coupons.has_registration_patterns())
        {
            return Err("coupon registration patterns require Etchline project format 179".into());
        }
        if project.format < COUPON_VIA_CHAIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fabrication_coupons.has_via_chains())
        {
            return Err("coupon via chains require Etchline project format 178".into());
        }
        if project.format < COUPON_IMPEDANCE_WITNESS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fabrication_coupons.has_impedance_witnesses())
        {
            return Err("coupon impedance witnesses require Etchline project format 177".into());
        }
        if project.format < COUPON_RAIL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fabrication_coupons.has_rails())
        {
            return Err("coupon rails require Etchline project format 176".into());
        }
        if project.format < HDI_VIA_FILL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.hdi_construction.has_fill_requirements())
        {
            return Err("HDI via fill requirements require Etchline project format 175".into());
        }
        if project.format < HDI_STAGGER_CHECK_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.hdi_construction.has_stagger_checks())
        {
            return Err("HDI stagger checks require Etchline project format 174".into());
        }
        if project.format < HDI_CAPTURE_STACK_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.hdi_construction.has_capture_stacks())
        {
            return Err("HDI capture stacks require Etchline project format 173".into());
        }
        if project.format < HDI_LASER_DRILL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.hdi_construction.has_laser_drills())
        {
            return Err("HDI laser drills require Etchline project format 172".into());
        }
        if project.format < HDI_LAMINATION_PLAN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.hdi_construction.has_lamination_plans())
        {
            return Err("HDI lamination plans require Etchline project format 171".into());
        }
        if project.format < FOLD_FLAT_RECOVERY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fold_inspection.has_flat_recoveries())
        {
            return Err("fold flat recoveries require Etchline project format 170".into());
        }
        if project.format < FOLD_SEQUENCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fold_inspection.has_sequences())
        {
            return Err("fold sequences require Etchline project format 169".into());
        }
        if project.format < FOLD_COMPONENT_POSE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fold_inspection.has_component_poses())
        {
            return Err("fold component poses require Etchline project format 168".into());
        }
        if project.format < FOLD_POSE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fold_inspection.has_poses())
        {
            return Err("fold poses require Etchline project format 167".into());
        }
        if project.format < FOLD_HINGE_GRAPH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.fold_inspection.has_hinge_graphs())
        {
            return Err("fold hinge graphs require Etchline project format 166".into());
        }
        if project.format < FLEX_STIFFENER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flex_construction.has_stiffeners())
        {
            return Err("flex stiffeners require Etchline project format 165".into());
        }
        if project.format < FLEX_BEND_RADIUS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flex_construction.has_bend_radii())
        {
            return Err("flex bend radius checks require Etchline project format 164".into());
        }
        if project.format < FLEX_BEND_AXIS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flex_construction.has_bend_axes())
        {
            return Err("flex bend axes require Etchline project format 163".into());
        }
        if project.format < FLEX_LAYER_AVAILABILITY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flex_construction.has_layer_availability())
        {
            return Err(
                "local flex layer availability requires Etchline project format 162".into(),
            );
        }
        if project.format < FLEX_REGION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.flex_construction.has_regions())
        {
            return Err("flex regions require Etchline project format 161".into());
        }
        if project.format < CHANNEL_UNCERTAINTY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.channel_budgets.has_uncertainty_bounds())
        {
            return Err("channel uncertainty bounds require Etchline project format 160".into());
        }
        if project.format < CHANNEL_DESKEW_WINDOW_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.channel_budgets.has_deskew_windows())
        {
            return Err("channel deskew windows require Etchline project format 159".into());
        }
        if project.format < CHANNEL_CABLE_DELAY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.channel_budgets.has_cable_delays())
        {
            return Err("channel cable delays require Etchline project format 158".into());
        }
        if project.format < CHANNEL_PACKAGE_SKEW_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.channel_budgets.has_package_skews())
        {
            return Err("channel package skews require Etchline project format 157".into());
        }
        if project.format < CHANNEL_CONNECTOR_DELAY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.channel_budgets.has_connector_delays())
        {
            return Err("channel connector delays require Etchline project format 156".into());
        }
        if project.format < CLOCK_DOMAIN_CROSSING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.clock_distribution.has_domain_crossings())
        {
            return Err("clock domain crossings require Etchline project format 155".into());
        }
        if project.format < CLOCK_JITTER_BUDGET_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.clock_distribution.has_jitter_budgets())
        {
            return Err("clock jitter budgets require Etchline project format 154".into());
        }
        if project.format < CLOCK_FANOUT_LIMIT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.clock_distribution.has_fanout_limits())
        {
            return Err("clock fanout limits require Etchline project format 153".into());
        }
        if project.format < CLOCK_DIVIDER_CHAIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.clock_distribution.has_divider_chains())
        {
            return Err("clock divider chains require Etchline project format 152".into());
        }
        if project.format < CLOCK_SOURCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.clock_distribution.has_sources())
        {
            return Err("clock sources require Etchline project format 151".into());
        }
        if project.format < TOLERANCE_YIELD_STUDY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.tolerance_studies.has_yield_studies())
        {
            return Err("tolerance yield studies require Etchline project format 150".into());
        }
        if project.format < TOLERANCE_CORNER_PLAN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.tolerance_studies.has_corner_plans())
        {
            return Err("tolerance corner plans require Etchline project format 149".into());
        }
        if project.format < TOLERANCE_SAMPLE_SET_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.tolerance_studies.has_sample_sets())
        {
            return Err("tolerance sample sets require Etchline project format 148".into());
        }
        if project.format < CORRELATED_TOLERANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.tolerance_studies.has_correlations())
        {
            return Err("correlated tolerances require Etchline project format 147".into());
        }
        if project.format < COMPONENT_TOLERANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.tolerance_studies.has_ranges())
        {
            return Err("component tolerance ranges require Etchline project format 146".into());
        }
        if project.format < WAVEFORM_ALIGNMENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.waveforms.has_alignments())
        {
            return Err("waveform alignments require Etchline project format 145".into());
        }
        if project.format < WAVEFORM_SETTLING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.waveforms.has_settling_checks())
        {
            return Err("waveform settling checks require Etchline project format 144".into());
        }
        if project.format < WAVEFORM_PULSE_WIDTH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.waveforms.has_pulse_widths())
        {
            return Err("waveform pulse widths require Etchline project format 143".into());
        }
        if project.format < WAVEFORM_CROSSING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.waveforms.has_crossings())
        {
            return Err("waveform crossings require Etchline project format 142".into());
        }
        if project.format < VOLTAGE_TRACE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.waveforms.has_traces())
        {
            return Err("voltage traces require Etchline project format 141".into());
        }
        if project.format < EXPERIMENT_RUN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.experiments.has_runs())
        {
            return Err("experiment runs require Etchline project format 140".into());
        }
        if project.format < EXPERIMENT_PARAMETER_PLAN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.experiments.has_parameter_plans())
        {
            return Err("experiment parameter plans require Etchline project format 139".into());
        }
        if project.format < EXPERIMENT_TRANSIENT_SAMPLING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.experiments.has_transient_samples())
        {
            return Err("transient sampling requires Etchline project format 138".into());
        }
        if project.format < EXPERIMENT_AC_DECADES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.experiments.has_ac_decades())
        {
            return Err("AC decade grids require Etchline project format 137".into());
        }
        if project.format < EXPERIMENT_DC_SWEEP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.experiments.has_dc_sweeps())
        {
            return Err("DC sweep grids require Etchline project format 136".into());
        }
        if project.format < SPICE_SIMULATION_EXCLUSION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_netlists.has_simulation_exclusions())
        {
            return Err("SPICE simulation exclusions require Etchline project format 135".into());
        }
        if project.format < SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_netlists.has_hierarchical_subcircuits())
        {
            return Err(
                "SPICE hierarchical subcircuits require Etchline project format 134".into(),
            );
        }
        if project.format < SPICE_CONTROLLED_SOURCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_netlists.has_controlled_sources())
        {
            return Err("SPICE controlled sources require Etchline project format 133".into());
        }
        if project.format < SPICE_PASSIVE_VALUE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_netlists.has_passive_values())
        {
            return Err("SPICE passive values require Etchline project format 132".into());
        }
        if project.format < SPICE_GROUND_ALIASES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_netlists.has_ground_aliases())
        {
            return Err("SPICE ground aliases require Etchline project format 131".into());
        }
        if project.format < SPICE_REDISTRIBUTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_models.has_redistribution_flags())
        {
            return Err(
                "SPICE model redistribution flags require Etchline project format 130".into(),
            );
        }
        if project.format < SPICE_INCLUDE_GRAPH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_models.has_include_graphs())
        {
            return Err("SPICE include graphs require Etchline project format 129".into());
        }
        if project.format < SPICE_CORNER_SELECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_models.has_corner_selections())
        {
            return Err("SPICE corner selections require Etchline project format 128".into());
        }
        if project.format < SPICE_SUBCIRCUIT_BINDING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.spice_models.has_subcircuit_bindings())
        {
            return Err("SPICE subcircuit bindings require Etchline project format 127".into());
        }
        if project.format < SPICE_LOCAL_MODEL_FILE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.spice_models.is_empty())
        {
            return Err("SPICE local model files require Etchline project format 126".into());
        }
        if project.format < THERMAL_TEMPERATURE_MARGIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.thermal_estimates.has_temperature_margins())
        {
            return Err("thermal temperature margins require Etchline project format 125".into());
        }
        if project.format < THERMAL_SHARED_HEATSINK_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.thermal_estimates.has_shared_heatsinks())
        {
            return Err("thermal shared heatsinks require Etchline project format 124".into());
        }
        if project.format < THERMAL_RESISTANCE_CHAIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.thermal_estimates.has_resistance_chains())
        {
            return Err("thermal resistance chains require Etchline project format 123".into());
        }
        if project.format < THERMAL_AMBIENT_SCENARIO_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.thermal_estimates.has_ambient_scenarios())
        {
            return Err("thermal ambient scenarios require Etchline project format 122".into());
        }
        if project.format < THERMAL_COMPONENT_LOSS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.thermal_estimates.has_component_losses())
        {
            return Err("thermal component losses require Etchline project format 121".into());
        }
        if project.format < DC_CURRENT_BALANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_current_balance_checks())
        {
            return Err("DC current balance checks require Etchline project format 120".into());
        }
        if project.format < DC_VOLTAGE_LIMIT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_voltage_limits())
        {
            return Err("DC voltage limits require Etchline project format 119".into());
        }
        if project.format < DC_SOURCE_SHARING_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_source_sharing())
        {
            return Err("DC source sharing requires Etchline project format 118".into());
        }
        if project.format < DC_FIXED_CURRENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_fixed_current_studies())
        {
            return Err("DC fixed current studies require Etchline project format 117".into());
        }
        if project.format < DC_REFERENCE_SELECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_reference_selections())
        {
            return Err(
                "DC voltage reference selections require Etchline project format 116".into(),
            );
        }
        if project.format < DC_ISLAND_STUDY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_island_studies())
        {
            return Err("DC island studies require Etchline project format 115".into());
        }
        if project.format < DC_TEMPERATURE_MODEL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_temperature_models())
        {
            return Err("DC temperature models require Etchline project format 114".into());
        }
        if project.format < DC_CONTACT_RESISTANCE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_contacts())
        {
            return Err("DC contact resistances require Etchline project format 113".into());
        }
        if project.format < DC_PARALLEL_GROUP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dc_networks.has_parallel_groups())
        {
            return Err("DC parallel groups require Etchline project format 112".into());
        }
        if project.format < DC_COPPER_BRANCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.dc_networks.is_empty())
        {
            return Err("DC copper branches require Etchline project format 111".into());
        }
        if project.format < BATTERY_RUNTIME_SCENARIO_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.battery_estimates.has_runtime_scenarios())
        {
            return Err("battery runtime scenarios require Etchline project format 110".into());
        }
        if project.format < BATTERY_RESERVE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.battery_estimates.has_reserves())
        {
            return Err("battery reserve thresholds require Etchline project format 109".into());
        }
        if project.format < BATTERY_MISSION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.battery_estimates.has_missions())
        {
            return Err("battery missions require Etchline project format 108".into());
        }
        if project.format < BATTERY_STANDBY_LOAD_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.battery_estimates.has_standby_loads())
        {
            return Err("battery standby loads require Etchline project format 107".into());
        }
        if project.format < BATTERY_CAPACITY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.battery_estimates.is_empty())
        {
            return Err("battery capacities require Etchline project format 106".into());
        }
        if project.format < POWER_SUPPLY_LIMIT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_budgets.has_supply_limits())
        {
            return Err("power supply limits require Etchline project format 105".into());
        }
        if project.format < POWER_LOAD_GROUP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_budgets.has_load_groups())
        {
            return Err("power load groups require Etchline project format 104".into());
        }
        if project.format < POWER_CONVERTER_STAGE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_budgets.has_converter_stages())
        {
            return Err("power converter stages require Etchline project format 103".into());
        }
        if project.format < POWER_DUTY_PROFILE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_budgets.has_duty_profiles())
        {
            return Err("power duty profiles require Etchline project format 102".into());
        }
        if project.format < POWER_OPERATING_MODE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.power_budgets.is_empty())
        {
            return Err("power operating modes require Etchline project format 101".into());
        }
        if project.format < POWER_BROWNOUT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_sequencing.has_brownout_cases())
        {
            return Err("power brownout cases require Etchline project format 100".into());
        }
        if project.format < RAIL_SHUTDOWN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_sequencing.has_shutdown_constraints())
        {
            return Err("rail shutdown constraints require Etchline project format 99".into());
        }
        if project.format < RESET_RELEASE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_sequencing.has_reset_releases())
        {
            return Err("reset release records require Etchline project format 98".into());
        }
        if project.format < RAIL_SETTLING_INTERVAL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.power_sequencing.has_settling_intervals())
        {
            return Err("rail settling intervals require Etchline project format 97".into());
        }
        if project.format < RAIL_ENABLE_DEPENDENCY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.power_sequencing.is_empty())
        {
            return Err("rail enable dependencies require Etchline project format 96".into());
        }
        if project.format < FIRMWARE_MAP_COMPARISON_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.firmware_interface.has_map_comparisons())
        {
            return Err("firmware map comparisons require Etchline project format 95".into());
        }
        if project.format < FIRMWARE_MUX_TABLE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.firmware_interface.has_mux_tables())
        {
            return Err("firmware peripheral mux tables require Etchline project format 94".into());
        }
        if project.format < FIRMWARE_STARTUP_MODE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.firmware_interface.has_startup_modes())
        {
            return Err("firmware startup modes require Etchline project format 93".into());
        }
        if project.format < FIRMWARE_SIGNAL_POLARITY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.firmware_interface.has_signal_polarities())
        {
            return Err("firmware signal polarities require Etchline project format 92".into());
        }
        if project.format < FIRMWARE_GPIO_MAP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.firmware_interface.has_gpio_maps())
        {
            return Err("firmware GPIO maps require Etchline project format 91".into());
        }
        if project.format < PIN_PACKAGE_MIGRATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.pin_plan.has_package_migrations())
        {
            return Err("pin package migrations require Etchline project format 90".into());
        }
        if project.format < PIN_PAIR_ALLOCATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.pin_plan.has_pin_pairs())
        {
            return Err("planned pin pairs require Etchline project format 89".into());
        }
        if project.format < PIN_CLOCK_INPUT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.pin_plan.has_clock_inputs())
        {
            return Err("pin clock inputs require Etchline project format 88".into());
        }
        if project.format < PIN_CONFIGURATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.pin_plan.has_configuration_pins())
        {
            return Err("configuration pin reservations require Etchline project format 87".into());
        }
        if project.format < PIN_BANK_VOLTAGE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.pin_plan.has_voltage_banks())
        {
            return Err("pin bank voltages require Etchline project format 86".into());
        }
        if project.format < BUS_BIT_ALIAS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_bus_bit_aliases())
        {
            return Err("schematic bus bit aliases require Etchline project format 85".into());
        }
        if project.format < BUS_SLICE_CONNECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_bus_slice_connections())
        {
            return Err(
                "schematic bus slice connections require Etchline project format 84".into(),
            );
        }
        if project.format < BUS_CONCATENATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_bus_concatenations())
        {
            return Err("schematic bus concatenation requires Etchline project format 83".into());
        }
        if project.format < SPARSE_BUS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_sparse_bus_members())
        {
            return Err("sparse schematic bus members require Etchline project format 82".into());
        }
        if project.format < BUS_RANGE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_bus_ranges())
        {
            return Err("schematic bus ranges require Etchline project format 81".into());
        }
        if project.format < BLOCK_UPGRADE_BATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_upgrade_batches())
        {
            return Err("block upgrade batches require Etchline project format 80".into());
        }
        if project.format < NESTED_UPGRADE_PLAN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_nested_upgrade_plans())
        {
            return Err("nested upgrade plans require Etchline project format 79".into());
        }
        if project.format < BLOCK_INSTANCE_EXCEPTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_instance_exceptions())
        {
            return Err("block instance exceptions require Etchline project format 78".into());
        }
        if project.format < BLOCK_PARAMETER_MIGRATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_parameter_migrations())
        {
            return Err("block parameter migrations require Etchline project format 77".into());
        }
        if project.format < BLOCK_PORT_MIGRATION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_port_migrations())
        {
            return Err("block port migrations require Etchline project format 76".into());
        }
        if project.format < BLOCK_VERSION_PIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_version_pins())
        {
            return Err("block version pins require Etchline project format 75".into());
        }
        if project.format < BLOCK_ISOLATION_POLICY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_block_isolation_policies())
        {
            return Err("block isolation policies require Etchline project format 74".into());
        }
        if project.format < NESTED_BLOCK_SELECTION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_nested_block_selections())
        {
            return Err("nested block selections require Etchline project format 73".into());
        }
        if project.format < TEMPLATE_PARAMETER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_template_parameters())
        {
            return Err("template parameters require Etchline project format 72".into());
        }
        if project.format < TEMPLATE_SUPPLY_PORT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.schematic.has_template_supply_ports())
        {
            return Err("template supply ports require Etchline project format 71".into());
        }
        if project.format < APPROVAL_TRANSFER_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.approval_transfers.is_empty())
        {
            return Err("approval transfers require Etchline project format 70".into());
        }
        if project.format < REJECTION_HISTORY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.rejection_votes.is_empty())
        {
            return Err("rejection history requires Etchline project format 69".into());
        }
        if project.format < CONDITIONAL_APPROVAL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.conditional_approvals.is_empty())
        {
            return Err("conditional approvals require Etchline project format 68".into());
        }
        if project.format < APPROVAL_QUORUM_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.approval_quorums.is_empty())
        {
            return Err("approval quorums require Etchline project format 67".into());
        }
        if project.format < REVIEWER_ASSIGNMENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.reviewer_assignments.is_empty())
        {
            return Err("reviewer assignments require Etchline project format 66".into());
        }
        if project.format < LAYOUT_LOCK_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.layout_lock_matches.is_empty())
        {
            return Err("layout lock matches require Etchline project format 65".into());
        }
        if project.format < OUTLINE_BOUNDARY_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.outline_boundary_matches.is_empty())
        {
            return Err("outline boundary matches require Etchline project format 64".into());
        }
        if project.format < VIA_DELETION_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.via_deletion_matches.is_empty())
        {
            return Err("via deletion matches require Etchline project format 63".into());
        }
        if project.format < TRACE_REPLACEMENT_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.trace_replacement_matches.is_empty())
        {
            return Err("trace replacement matches require Etchline project format 62".into());
        }
        if project.format < FOOTPRINT_MOVE_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.footprint_move_matches.is_empty())
        {
            return Err("footprint move matches require Etchline project format 61".into());
        }
        if project.format < SYMBOL_RESOLUTION_REPLAY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.symbol_resolution_replays.is_empty())
        {
            return Err("symbol resolution replays require Etchline project format 60".into());
        }
        if project.format < PARALLEL_PROPERTY_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.parallel_property_matches.is_empty())
        {
            return Err("parallel property matches require Etchline project format 59".into());
        }
        if project.format < SHEET_DELETION_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.sheet_deletion_matches.is_empty())
        {
            return Err("sheet deletion matches require Etchline project format 58".into());
        }
        if project.format < PIN_RECONNECT_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.pin_reconnect_matches.is_empty())
        {
            return Err("pin reconnect matches require Etchline project format 57".into());
        }
        if project.format < SYMBOL_RENAME_MATCH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.symbol_rename_matches.is_empty())
        {
            return Err("symbol rename matches require Etchline project format 56".into());
        }
        if project.format < BASELINE_RETIREMENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.baseline_retirements.is_empty())
        {
            return Err("baseline retirement requires Etchline project format 55".into());
        }
        if project.format < BASELINE_EXCLUSION_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.baseline_exclusions.is_empty())
        {
            return Err("baseline exclusions require Etchline project format 54".into());
        }
        if project.format < BASELINE_LABEL_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.baseline_labels.is_empty())
        {
            return Err("baseline labels require Etchline project format 53".into());
        }
        if project.format < BRANCH_ORIGIN_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.branch_origins.is_empty())
        {
            return Err("branch origins require Etchline project format 52".into());
        }
        if project.format < FROZEN_ASSEMBLY_SNAPSHOT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.frozen_assembly_snapshots.is_empty())
        {
            return Err("frozen assembly snapshots require Etchline project format 51".into());
        }
        if project.format < CHANGE_REQUEST_DEPENDENCIES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.change_request_dependencies.is_empty())
        {
            return Err("change request dependencies require Etchline project format 50".into());
        }
        if project.format < CHANGE_REQUEST_DEADLINE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.change_request_review_deadlines.is_empty())
        {
            return Err(
                "change request review deadlines require Etchline project format 49".into(),
            );
        }
        if project.format < CHANGE_REQUEST_RATIONALE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.change_request_rationales.is_empty())
        {
            return Err("change request rationales require Etchline project format 48".into());
        }
        if project.format < CHANGE_REQUEST_OBJECTS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.change_request_affected_objects.is_empty())
        {
            return Err(
                "change request affected objects require Etchline project format 47".into(),
            );
        }
        if project.format < CHANGE_REQUEST_IDENTITY_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.change_request_identities.is_empty())
        {
            return Err("change request identities require Etchline project format 46".into());
        }
        if project.format < CABLE_APPROACH_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.mechanical.cable_approaches.is_empty())
        {
            return Err("datum-local cable approaches require Etchline project format 45".into());
        }
        if project.format < PHYSICAL_STACKUP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.physical_stackup.is_some())
        {
            return Err("physical stackup requires Etchline project format 29".into());
        }
        if project.format < STACKUP_REFERENCES_FORMAT
            && project.revisions.iter().any(|entry| {
                entry
                    .board
                    .physical_stackup
                    .as_ref()
                    .is_some_and(|stack| !stack.reference_planes.is_empty())
            })
        {
            return Err("stackup reference planes require Etchline project format 30".into());
        }
        if project.format < FABRICATION_RULES_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.dfm_rules.has_fabrication_rules())
        {
            return Err("fabrication geometry rules require Etchline project format 31".into());
        }
        if project.format < STENCIL_GRID_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.stencil_grids.is_empty())
        {
            return Err("stencil grids require Etchline project format 32".into());
        }
        if project.format < PASTE_EXCLUSIONS_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.paste_exclusions.is_empty())
        {
            return Err("paste exclusions require Etchline project format 33".into());
        }
        if project.format < ASSEMBLY_VARIANT_VALUE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.assembly_variant_values.is_empty())
        {
            return Err("assembly variant values require Etchline project format 34".into());
        }
        if project.format < ASSEMBLY_VARIANT_ALTERNATE_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.assembly_variant_alternates.is_empty())
        {
            return Err("assembly variant alternates require Etchline project format 35".into());
        }
        if project.format < ASSEMBLY_DATUM_FORMAT
            && project.revisions.iter().any(|entry| {
                !entry.board.assembly_datums.is_empty() || entry.board.assembly_datum.is_some()
            })
        {
            return Err("an assembly datum requires Etchline project format 36".into());
        }
        if project.format < BOTTOM_PLACEMENT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| entry.board.bottom_placement.is_some())
        {
            return Err("a bottom placement convention requires Etchline project format 37".into());
        }
        if project.format < PLACEMENT_GROUP_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.placement_groups.is_empty())
        {
            return Err("placement grouping requires Etchline project format 38".into());
        }
        if project.format < PLACEMENT_CONSTRAINT_FORMAT
            && project
                .revisions
                .iter()
                .any(|entry| !entry.board.placement_constraints.is_empty())
        {
            return Err("placement constraints requires Etchline project format 39".into());
        }
        let mut validated = BTreeSet::new();
        for entry in &project.revisions {
            if !validated.insert(Arc::as_ptr(&entry.board)) {
                continue;
            }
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
            validate_saved_board(&entry.board)?;
        }
        Ok(project)
    }
}

fn normalize_legacy_pour(board: &mut Board) -> Result<()> {
    if board.pour.as_ref().is_some_and(|pour| pour.id.is_some()) {
        if !board.pours.is_empty() {
            return Err("saved project mixes legacy and named copper pours".into());
        }
        let pour = board.pour.take().expect("checked legacy pour");
        let id = pour.id.clone().expect("checked named pour");
        if board.pours.insert(id.clone(), pour).is_some() {
            return Err(format!("duplicate migrated copper pour id {id}").into());
        }
    }
    Ok(())
}

/// Validate the persisted invariants of a single board revision.
pub(crate) fn validate_saved_board(board: &Board) -> Result<()> {
    if !BOARD_THICKNESS_UM_RANGE.contains(&board.thickness_um()) {
        return Err("invalid board thickness in saved Etchline project".into());
    }
    if let Some(stackup) = &board.physical_stackup {
        stackup.validate(board)?;
    }
    board.imported_models.validate(board)?;
    board.mechanical.validate()?;
    for approach in board.mechanical.mating_approaches.values() {
        if !board
            .mechanical
            .mating_clearances
            .contains_key(&approach.clearance)
        {
            return Err(format!("unknown saved mating clearance {}", approach.clearance).into());
        }
    }
    for envelope in board.mechanical.enclosure_envelopes.values() {
        if !board.assembly_datums.contains_key(&envelope.datum) {
            return Err(format!("unknown saved enclosure datum {}", envelope.datum).into());
        }
    }
    for feature in board.mechanical.mounting_features.values() {
        if !board.assembly_datums.contains_key(&feature.datum) {
            return Err(format!("unknown saved mounting datum {}", feature.datum).into());
        }
    }
    for approach in board.mechanical.cable_approaches.values() {
        if !board.assembly_datums.contains_key(&approach.datum) {
            return Err(format!("unknown saved cable approach datum {}", approach.datum).into());
        }
    }
    for (name, region) in &board.rule_regions {
        crate::model::id(name)?;
        region.validate()?;
        if region.layers.iter().any(|layer| {
            layer != "top" && layer != "bottom" && !board.inner_copper_layers.contains(layer)
        }) {
            return Err(format!("rule region {name} names an unknown copper layer").into());
        }
        if region.net_class.as_ref().is_some_and(|class| {
            class != crate::rules::DEFAULT && !board.net_classes.contains_key(class)
        }) {
            return Err(format!("rule region {name} names an unknown net class").into());
        }
    }
    crate::rules::validate_via_capture_regions(board)?;
    for clearance in board.mechanical.mating_clearances.values() {
        if !board.components.contains_key(&clearance.component) {
            return Err(
                format!("unknown mating clearance component {}", clearance.component).into(),
            );
        }
    }
    crate::apertures::stencil_grid::validate_board(board)?;
    crate::fab::assembly::validate_variant_values(board)?;
    crate::fab::assembly::validate_variant_alternates(board)?;
    for (name, at) in &board.assembly_datums {
        crate::model::id(name)?;
        if at
            .iter()
            .any(|v| !(-crate::model::LIMIT..=crate::model::LIMIT).contains(v))
        {
            return Err("assembly datum is outside the native coordinate range".into());
        }
    }
    for (name, axis) in &board.assembly_datum_x_axes_deg {
        if !board.assembly_datums.contains_key(name) || !matches!(axis, 90 | 180 | 270) {
            return Err(
                "assembly datum axes must reference a named datum and use a cardinal direction"
                    .into(),
            );
        }
    }
    if let Some(name) = &board.assembly_datum
        && !board.assembly_datums.contains_key(name)
    {
        return Err(format!("unknown saved assembly datum {name}").into());
    }
    crate::placement::groups::validate(board)?;
    board.placement_constraints.validate(board)?;
    board.dfm_rules.validate()?;
    board.schematic.validate(board)?;
    board.pin_plan.validate()?;
    board.firmware_interface.validate()?;
    board.power_sequencing.validate()?;
    board.power_budgets.validate()?;
    board.battery_estimates.validate()?;
    board.dc_networks.validate()?;
    board.thermal_estimates.validate()?;
    board.spice_models.validate()?;
    board.spice_netlists.validate(board)?;
    board.experiments.validate()?;
    board.waveforms.validate()?;
    board.tolerance_studies.validate()?;
    board.clock_distribution.validate()?;
    board.channel_budgets.validate(board)?;
    board.flex_construction.validate(board)?;
    board.fold_inspection.validate(board)?;
    board.hdi_construction.validate(board)?;
    board.fabrication_coupons.validate(board)?;
    board.board_serials.validate(board)?;
    board.probe_planning.validate(board)?;
    board.test_fixture.validate(board)?;
    board.functional_fixture.validate(board)?;
    board.test_results.validate(board)?;
    board.line_fixture.validate(board)?;
    board.printing_fixture.validate(board)?;
    board.flying_probe.validate(board)?;
    board.boundary_scan.validate(board)?;
    Board::validate_copper_layers(&board.inner_copper_layers)?;
    board.check_track_layers(&board.inner_copper_layers)?;
    board.check_keepout_layers(&board.inner_copper_layers)?;
    board.check_via_spans(&board.inner_copper_layers)?;
    board.check_routing_via_spans(&board.inner_copper_layers)?;
    for footprint in board.saved_footprints() {
        crate::pad_geometry::validate_footprint_stack(footprint, Some(board))?;
        if footprint
            .geometry
            .insertion_vector
            .is_some_and(|vector| !matches!(vector, [1, 0] | [-1, 0] | [0, 1] | [0, -1]))
        {
            return Err(format!("invalid insertion vector in footprint {}", footprint.id).into());
        }
    }
    for (component_id, component) in &board.components {
        component.check_rotation()?;
        for (pad_id, pad) in &component.pads {
            crate::pad_geometry::validate_saved_overrides(
                board,
                pad,
                &format!("{component_id}.{pad_id}"),
            )?;
            pad.validate_drill_offset()
                .map_err(|error| format!("invalid pad {component_id}/{pad_id}: {error}"))?;
            crate::apertures::validate_land_settings(
                pad.shape.as_ref(),
                pad.aperture_overrides.over(pad.aperture_defaults),
                &format!("component {component_id} pad {pad_id}"),
            )?;
        }
        if let Some(local) = &component.local_geometry {
            for (pad_id, pad) in &local.pads {
                crate::pad_geometry::validate_saved_overrides(
                    board,
                    pad,
                    &format!("{component_id}.{pad_id}"),
                )?;
                pad.validate_drill_offset().map_err(|error| {
                    format!("invalid local pad {component_id}/{pad_id}: {error}")
                })?;
                crate::apertures::validate_land_settings(
                    pad.shape.as_ref(),
                    pad.aperture_overrides.over(pad.aperture_defaults),
                    &format!("local component {component_id} pad {pad_id}"),
                )?;
            }
        }
    }
    for (id, via) in &board.vias {
        via.tenting.validate(via, id)?;
    }
    for net in board.net_via_tenting.keys() {
        board.require_net(net)?;
    }
    board.validate_pairs()?;
    if let Some(id) = board
        .locked_components
        .iter()
        .find(|id| !board.components.contains_key(*id))
    {
        return Err(format!("unknown locked component {id} in saved project").into());
    }
    for hole in board.holes.values() {
        hole.validate_slot()?;
    }
    if let Some(profile) = &board.profile {
        profile.check_saved(board.outline)?;
    }
    if let Some(pour) = &board.pour {
        if !board.pours.is_empty() {
            return Err("saved project mixes named and legacy copper pours".into());
        }
        pour.check_saved(board)?;
    }
    for (id, pour) in &board.pours {
        pour.check_saved(board)?;
        if pour.id.as_deref() != Some(id.as_str()) {
            return Err(format!("saved copper pour key {id} does not match its id").into());
        }
    }
    Ok(())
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
    write_atomic_checked(path, write, |_| Ok(()))
}

fn write_atomic_checked(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let pending = sibling(path, ".pending");
    let file = File::create(&pending)?;
    let mut validate = Some(validate);
    finish_atomic_with(path, &pending, file, write, |step| {
        if step == SaveStep::Replace {
            validate.take().expect("publication validation")(&pending)?;
        }
        Ok(())
    })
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

pub(crate) fn publish_fresh(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    publish_fresh_checked(path, write, |_| Ok(()))
}

fn publish_fresh_checked(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let pending = sibling(path, &format!(".pending-fresh-{}-{id}", std::process::id()));
        let file = match File::create_new(&pending) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };
        let result = (|| {
            let mut writer = BufWriter::new(file);
            write(&mut writer)?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
            drop(writer);
            validate(&pending)?;
            // Hard-link publication is atomic and fails if path already exists.
            fs::hard_link(&pending, path)?;
            Ok(())
        })();
        let _ = fs::remove_file(&pending);
        return result;
    }
}

fn lock_project(path: &Path) -> Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(sibling(path, ".lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub fn with_project<T>(
    path: &Path,
    save: bool,
    action: impl FnOnce(&mut Project) -> Result<T>,
) -> Result<T> {
    let _lock = lock_project(path)?;
    let mut project = read_snapshot(path)?;
    let result = action(&mut project)?;
    if save {
        write_atomic_checked(
            path,
            |out| {
                serde_json::to_writer(out, &project)?;
                Ok(())
            },
            |pending| {
                if project.format == DEDUPLICATED_SNAPSHOT_FORMAT {
                    Project::read(pending)?;
                }
                Ok(())
            },
        )?;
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
    fn nonuniform_pad_history_requires_format_nine_and_preserves_uniform_encoding() {
        use crate::pad_geometry::LayerLandOverride;
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.inner_copper_layers = vec!["plane".into()];
                crate::model::edit(
                    board,
                    serde_json::from_value(json!({
                        "op":"place","id":"J1","part":"POWER-2","library_revision":1,
                        "at":[10,10],"rotation":0,"side":"top"
                    }))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        let uniform = serde_json::to_string(&project).unwrap();
        assert_eq!(project.format, MULTILAYER_FORMAT);
        assert!(!uniform.contains(r#""layer_overrides""#));
        project
            .apply(1, |board| {
                board
                    .components
                    .get_mut("J1")
                    .unwrap()
                    .pads
                    .get_mut("POS")
                    .unwrap()
                    .layer_overrides
                    .insert("plane".into(), LayerLandOverride::Suppress);
                Ok(())
            })
            .unwrap();
        project.undo(2).unwrap();
        assert_eq!(project.format, PER_LAYER_PAD_FORMAT);
        assert_eq!(project.selected(1).unwrap().format, MULTILAYER_FORMAT);
        let bytes = serde_json::to_vec(&project).unwrap();
        let reopened = Project::from_reader(bytes.as_slice()).unwrap();
        assert_eq!(reopened.board(2).unwrap(), project.board(2).unwrap());
        let mut old: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        old["format"] = json!(8);
        let downgraded = serde_json::to_vec(&old).unwrap();
        assert!(
            Project::from_reader(downgraded.as_slice())
                .unwrap_err()
                .to_string()
                .contains("format 9")
        );
    }

    #[test]
    fn compacted_copy_preserves_checkpoint_branches_and_retained_boards() {
        let dir = std::env::temp_dir().join(format!("etchline-compaction-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("original.etch");
        let target = dir.join("compacted.etch");
        with_project(&source, true, |p| {
            p.apply(0, |board| {
                board.thickness_um = Some(1300);
                Ok(())
            })?;
            p.checkpoint(1, "protected".into())?;
            p.apply(1, |board| {
                board.thickness_um = Some(1400);
                Ok(())
            })?;
            p.undo(2)?;
            p.apply(3, |board| {
                board.thickness_um = Some(1500);
                Ok(())
            })
        })
        .unwrap();
        let original = fs::read(&source).unwrap();
        let project = Project::read(&source).unwrap();
        let (copy, mapping) = project.compacted_copy().unwrap();
        write_atomic(&target, |out| {
            serde_json::to_writer(out, &copy)?;
            Ok(())
        })
        .unwrap();
        let reopened = Project::read(&target).unwrap();
        assert_eq!(mapping, BTreeMap::from([(0, 0), (1, 1), (3, 2), (4, 3)]));
        assert_eq!(reopened.head(), 3);
        assert_eq!(
            reopened.checkpoints(),
            &BTreeMap::from([("protected".into(), 1)])
        );
        assert_eq!(reopened.revisions[3].parent, Some(2));
        for (old, new) in mapping {
            assert_eq!(reopened.board(new).unwrap(), project.board(old).unwrap());
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pruning_preview_protects_checkpoint_ancestry_without_saving() {
        let mut project = Project::default();
        project.apply(0, |_| Ok(())).unwrap();
        project.checkpoint(1, "protected".into()).unwrap();
        project.undo(1).unwrap();
        project.apply(2, |_| Ok(())).unwrap();
        project.undo(3).unwrap();
        project.apply(4, |_| Ok(())).unwrap();
        let before = serde_json::to_vec(&project).unwrap();
        assert_eq!(
            project.pruning_preview().unwrap(),
            serde_json::json!({
                "revision": 5,
                "retained_revision_count": 4,
                "removed_revision_count": 2,
                "checkpoint_only_revision_count": 2,
                "retained_revision_ids": [0, 1, 4, 5],
                "removed_revision_ids": [2, 3],
                "checkpoint_only_revision_ids": [0, 1]
            })
        );
        assert_eq!(serde_json::to_vec(&project).unwrap(), before);
    }

    #[test]
    fn checkpoint_lineage_renumbers_and_excludes_other_branches() {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.inner_copper_layers.push("plane".into());
                Ok(())
            })
            .unwrap();
        project.checkpoint(1, "first".into()).unwrap();
        project.undo(1).unwrap();
        project.apply(2, |_| Ok(())).unwrap();
        project.checkpoint(3, "current".into()).unwrap();
        let (lineage, mapping) = project.checkpoint_lineage_snapshot("current").unwrap();
        assert_eq!(mapping, BTreeMap::from([(2, 0), (3, 1)]));
        assert_eq!(lineage.format, TWO_LAYER_FORMAT);
        assert_eq!(lineage.head(), 1);
        assert_eq!(lineage.revisions[0].parent, None);
        assert_eq!(lineage.revisions[1].parent, Some(0));
        assert_eq!(lineage.board(1).unwrap(), project.board(3).unwrap());
        assert_eq!(
            lineage.checkpoints(),
            &BTreeMap::from([("current".into(), 1)])
        );
        assert_eq!(project.checkpoints().len(), 2);
    }

    #[test]
    fn snapshots_reopen_with_only_the_selected_board() {
        use crate::model::{Track, TrackLayer};
        let dir = std::env::temp_dir().join(format!("etchline-snapshot-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.etch");
        let target = dir.join("snapshot.etch");
        with_project(&source, true, |p| {
            p.checkpoint(0, "base".into())?;
            p.apply(0, |board| {
                board.inner_copper_layers.push("plane".into());
                board.nets.insert("GND".into(), Default::default());
                board.tracks.insert(
                    "T1".into(),
                    Track {
                        taper_end_width_um: None,
                        a: [1000, 1000],
                        b: [2000, 1000],
                        arc: None,
                        layer: TrackLayer::Inner {
                            layer: "plane".into(),
                        },
                        width: 200,
                        net: "GND".into(),
                    },
                );
                Ok(())
            })?;
            p.undo(1)
        })
        .unwrap();
        let original = fs::read(&source).unwrap();
        let project = Project::read(&source).unwrap();
        let snapshot = project.single_revision_snapshot(1).unwrap();
        write_atomic(&target, |out| {
            serde_json::to_writer(out, &snapshot)?;
            Ok(())
        })
        .unwrap();
        let reopened = Project::read(&target).unwrap();
        assert_eq!(reopened.format, MULTILAYER_FORMAT);
        assert_eq!(reopened.head(), 0);
        assert_eq!(reopened.revisions.len(), 1);
        assert_eq!(reopened.revisions[0].parent, None);
        assert!(reopened.checkpoints().is_empty());
        assert_eq!(reopened.board(0).unwrap(), project.board(1).unwrap());
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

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
    fn change_request_identity_lookup_is_scoped_to_board_and_revision() {
        use crate::model::ChangeRequestIdentity;

        let mut project = Project::default();
        let controller = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let power = ChangeRequestIdentity {
            board_id: "power".into(),
            request_key: "R7".into(),
        };
        project
            .apply(0, |board| {
                board.change_request_identities = vec![controller.clone(), power.clone()];
                Ok(())
            })
            .unwrap();

        assert_eq!(
            project
                .change_request_identity(1, "controller", "R7")
                .unwrap(),
            Some(&controller)
        );
        assert_eq!(
            project.change_request_identity(1, "power", "R7").unwrap(),
            Some(&power)
        );
        assert_eq!(
            project.change_request_identity(1, "missing", "R7").unwrap(),
            None
        );
        assert_eq!(
            project
                .change_request_identity(0, "controller", "R7")
                .unwrap(),
            None
        );

        project
            .apply(1, |board| {
                board.change_request_identities.push(controller.clone());
                Ok(())
            })
            .unwrap();
        assert!(
            project
                .change_request_identity(2, "controller", "R7")
                .is_err()
        );
    }

    #[test]
    fn undo_and_checkpoint_redo_restore_change_request_affected_objects() {
        use crate::model::{
            ChangeRequestAffectedObjects, ChangeRequestIdentity, ChangeRequestObject,
        };

        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let mut project = Project::default();
        let initial = BTreeSet::from([ChangeRequestObject::Net("RESET".into())]);
        let updated = BTreeSet::from([ChangeRequestObject::Net("CLK".into())]);
        project
            .apply(0, |board| {
                board.change_request_identities.push(owner.clone());
                board
                    .change_request_affected_objects
                    .push(ChangeRequestAffectedObjects {
                        owner,
                        objects: initial.clone(),
                    });
                Ok(())
            })
            .unwrap();
        project
            .apply(1, |board| {
                board.change_request_affected_objects[0].objects = updated.clone();
                Ok(())
            })
            .unwrap();
        project.checkpoint(2, "eco-updated".into()).unwrap();

        project.undo(2).unwrap();
        let undone = project.head();
        assert_eq!(
            project
                .change_request_affected_objects(undone, "controller", "R7")
                .unwrap(),
            Some(&initial)
        );
        assert_eq!(project.board(undone).unwrap(), project.board(1).unwrap());

        // Restoring the saved edited state is the project history's redo operation.
        project.restore(undone, "eco-updated").unwrap();
        let redone = project.head();
        assert_eq!(
            project
                .change_request_affected_objects(redone, "controller", "R7")
                .unwrap(),
            Some(&updated)
        );
        assert_eq!(project.board(redone).unwrap(), project.board(2).unwrap());
    }

    #[test]
    fn resolves_three_nets_for_the_selected_change_request() {
        use crate::model::{
            ChangeRequestAffectedObjects, ChangeRequestIdentity, ChangeRequestObject,
        };

        let controller = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let power = ChangeRequestIdentity {
            board_id: "power".into(),
            request_key: "R7".into(),
        };
        let objects = BTreeSet::from([
            ChangeRequestObject::Net("CLK".into()),
            ChangeRequestObject::Net("RESET".into()),
            ChangeRequestObject::Net("DATA".into()),
        ]);
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities = vec![controller.clone(), power.clone()];
                board.change_request_affected_objects = vec![
                    ChangeRequestAffectedObjects {
                        owner: controller,
                        objects: objects.clone(),
                    },
                    ChangeRequestAffectedObjects {
                        owner: power,
                        objects: BTreeSet::new(),
                    },
                ];
                Ok(())
            })
            .unwrap();

        assert_eq!(
            project
                .change_request_affected_objects(1, "controller", "R7")
                .unwrap(),
            Some(&objects)
        );
        assert_eq!(
            project
                .change_request_affected_objects(1, "power", "R7")
                .unwrap(),
            Some(&BTreeSet::new())
        );
        assert_eq!(
            project
                .change_request_affected_objects(0, "controller", "R7")
                .unwrap(),
            None
        );
    }

    #[test]
    fn change_request_affected_objects_survive_project_round_trip() {
        use crate::model::{
            ChangeRequestAffectedObjects, ChangeRequestIdentity, ChangeRequestObject,
        };

        let path =
            std::env::temp_dir().join(format!("etchline-eco-objects-{}.etch", std::process::id()));
        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let affected = ChangeRequestAffectedObjects {
            owner: owner.clone(),
            objects: BTreeSet::from([
                ChangeRequestObject::Net("RESET".into()),
                ChangeRequestObject::Component("U1".into()),
                ChangeRequestObject::Track("T1".into()),
                ChangeRequestObject::Via("V1".into()),
            ]),
        };
        with_project(&path, true, |project| {
            project.apply(0, |board| {
                board.change_request_identities.push(owner);
                board.change_request_affected_objects.push(affected.clone());
                Ok(())
            })
        })
        .unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANGE_REQUEST_OBJECTS_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .change_request_affected_objects
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().change_request_affected_objects,
            [affected]
        );
        fs::remove_file(sibling(&path, ".lock")).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn superseded_change_rationale_retains_its_author() {
        use crate::model::{ChangeRationaleEntry, ChangeRequestIdentity, ChangeRequestRationale};

        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let original = ChangeRationaleEntry {
            author: "Jo".into(),
            reason: "Allow a larger connector.".into(),
        };
        let replacement = ChangeRationaleEntry {
            author: "Sam".into(),
            reason: "Keep the original connector and move it.".into(),
        };
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities.push(owner.clone());
                board
                    .change_request_rationales
                    .push(ChangeRequestRationale {
                        owner,
                        entries: vec![original.clone()],
                    });
                Ok(())
            })
            .unwrap();
        project
            .apply(1, |board| {
                board.change_request_rationales[0]
                    .entries
                    .push(replacement.clone());
                Ok(())
            })
            .unwrap();

        let earlier = [original.clone()];
        let later = [original, replacement];
        assert_eq!(
            project
                .change_request_rationale(1, "controller", "R7")
                .unwrap(),
            Some(earlier.as_slice())
        );
        assert_eq!(
            project
                .change_request_rationale(2, "controller", "R7")
                .unwrap(),
            Some(later.as_slice())
        );
    }

    #[test]
    fn rationale_comparison_reverses_old_and_new_revisions() {
        use crate::model::{ChangeRationaleEntry, ChangeRequestIdentity, ChangeRequestRationale};
        use serde_json::json;

        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities.push(owner.clone());
                board
                    .change_request_rationales
                    .push(ChangeRequestRationale {
                        owner,
                        entries: vec![ChangeRationaleEntry {
                            author: "Jo".into(),
                            reason: "First explanation".into(),
                        }],
                    });
                Ok(())
            })
            .unwrap();
        project
            .apply(1, |board| {
                board.change_request_rationales[0]
                    .entries
                    .push(ChangeRationaleEntry {
                        author: "Sam".into(),
                        reason: "Updated explanation".into(),
                    });
                Ok(())
            })
            .unwrap();

        let forward = project
            .compare_change_request_rationale(1, 2, "controller", "R7")
            .unwrap();
        let reverse = project
            .compare_change_request_rationale(2, 1, "controller", "R7")
            .unwrap();
        assert_eq!(forward["changed"], true);
        assert_eq!(reverse["changed"], true);
        assert_eq!(
            forward["old"],
            json!([{"author":"Jo","reason":"First explanation"}])
        );
        assert_eq!(
            forward["new"][1],
            json!({"author":"Sam","reason":"Updated explanation"})
        );
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["from_revision"], reverse["to_revision"]);
        assert_eq!(forward["to_revision"], reverse["from_revision"]);
        let unchanged = project
            .compare_change_request_rationale(2, 2, "controller", "R7")
            .unwrap();
        assert_eq!(unchanged["changed"], false);
    }

    #[test]
    fn project_rejects_change_rationale_without_required_fields() {
        use crate::model::{ChangeRationaleEntry, ChangeRequestIdentity, ChangeRequestRationale};

        let path = std::env::temp_dir().join(format!(
            "etchline-eco-incomplete-{}.etch",
            std::process::id()
        ));
        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities.push(owner.clone());
                board
                    .change_request_rationales
                    .push(ChangeRequestRationale {
                        owner,
                        entries: vec![ChangeRationaleEntry {
                            author: "Jo".into(),
                            reason: "Move the connector.".into(),
                        }],
                    });
                Ok(())
            })
            .unwrap();
        let complete = serde_json::to_value(&project).unwrap();
        for field in ["author", "reason"] {
            let mut incomplete = complete.clone();
            assert!(
                incomplete["revisions"][1]["board"]["change_request_rationales"][0]["entries"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .is_some()
            );
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn change_request_rationale_survives_project_round_trip() {
        use crate::model::{ChangeRationaleEntry, ChangeRequestIdentity, ChangeRequestRationale};

        let path = std::env::temp_dir().join(format!(
            "etchline-eco-rationale-{}.etch",
            std::process::id()
        ));
        let requested = ChangeRequestRationale {
            owner: ChangeRequestIdentity {
                board_id: "controller".into(),
                request_key: "R7".into(),
            },
            entries: vec![ChangeRationaleEntry {
                author: "Jo".into(),
                reason: "Move the debug connector away from the case wall.".into(),
            }],
        };
        with_project(&path, true, |project| {
            project.apply(0, |board| {
                board
                    .change_request_identities
                    .push(requested.owner.clone());
                board.change_request_rationales.push(requested.clone());
                Ok(())
            })
        })
        .unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANGE_REQUEST_RATIONALE_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .change_request_rationales
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().change_request_rationales,
            [requested]
        );
        fs::remove_file(sibling(&path, ".lock")).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn undated_change_request_remains_unscheduled() {
        use crate::model::{ChangeRequestIdentity, ChangeRequestReviewDeadline, ReviewDate};

        let owner = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let other = ChangeRequestIdentity {
            board_id: "power".into(),
            request_key: "R7".into(),
        };
        let date = ReviewDate::try_from("2028-08-10".to_owned()).unwrap();
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities = vec![owner, other.clone()];
                board
                    .change_request_review_deadlines
                    .push(ChangeRequestReviewDeadline {
                        owner: other,
                        due_on: date.clone(),
                    });
                Ok(())
            })
            .unwrap();
        assert_eq!(
            project
                .change_request_review_deadline(1, "controller", "R7")
                .unwrap(),
            None
        );
        assert_eq!(
            project
                .change_request_review_deadline(1, "power", "R7")
                .unwrap(),
            Some(&date)
        );
    }

    #[test]
    fn review_report_bytes_are_stable_when_independent_inputs_are_reversed() {
        use crate::model::{ChangeRequestIdentity, ChangeRequestReviewDeadline, ReviewDate};

        let identity = |board_id: &str| ChangeRequestIdentity {
            board_id: board_id.into(),
            request_key: "R7".into(),
        };
        let owners = [identity("power"), identity("controller"), identity("spare")];
        let deadlines = [
            ChangeRequestReviewDeadline {
                owner: owners[0].clone(),
                due_on: ReviewDate::try_from("2028-09-01".to_owned()).unwrap(),
            },
            ChangeRequestReviewDeadline {
                owner: owners[1].clone(),
                due_on: ReviewDate::try_from("2028-08-10".to_owned()).unwrap(),
            },
        ];
        let produce = |reverse| {
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    board.change_request_identities = owners.to_vec();
                    board.change_request_review_deadlines = deadlines.to_vec();
                    if reverse {
                        board.change_request_identities.reverse();
                        board.change_request_review_deadlines.reverse();
                    }
                    Ok(())
                })
                .unwrap();
            project.change_request_review_report(1).unwrap()
        };
        let forward = produce(false);
        let reverse = produce(true);
        assert_eq!(
            serde_json::to_vec(&forward).unwrap(),
            serde_json::to_vec(&reverse).unwrap()
        );
        assert_eq!(forward["findings"][0]["request"]["board_id"], "controller");
        assert_eq!(forward["findings"][0]["due_on"], "2028-08-10");
        assert_eq!(forward["findings"][1]["due_on"], "2028-09-01");
        assert_eq!(forward["findings"][2]["status"], "unscheduled");
        assert!(forward["findings"][2]["due_on"].is_null());
    }

    #[test]
    fn change_request_review_deadline_survives_project_round_trip() {
        use crate::model::{ChangeRequestIdentity, ChangeRequestReviewDeadline, ReviewDate};

        let path = std::env::temp_dir().join(format!(
            "etchline-eco-review-date-{}.etch",
            std::process::id()
        ));
        let deadline = ChangeRequestReviewDeadline {
            owner: ChangeRequestIdentity {
                board_id: "controller".into(),
                request_key: "R7".into(),
            },
            due_on: ReviewDate::try_from("2028-02-29".to_owned()).unwrap(),
        };
        assert!(ReviewDate::try_from("2100-02-29".to_owned()).is_err());
        assert!(ReviewDate::try_from("2028-04-31".to_owned()).is_err());
        assert!(ReviewDate::try_from("2028-2-09".to_owned()).is_err());
        with_project(&path, true, |project| {
            project.apply(0, |board| {
                board.change_request_identities.push(deadline.owner.clone());
                board.change_request_review_deadlines.push(deadline.clone());
                Ok(())
            })
        })
        .unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANGE_REQUEST_DEADLINE_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .change_request_review_deadlines
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().change_request_review_deadlines,
            [deadline]
        );
        fs::remove_file(sibling(&path, ".lock")).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn three_change_request_dependency_cycle_blocks_approval() {
        use crate::model::{ChangeRequestDependencies, ChangeRequestIdentity};

        let identity = |key: &str| ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: key.into(),
        };
        let requests = [identity("A"), identity("B"), identity("C")];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.change_request_identities = requests.to_vec();
                for (owner, prerequisite) in [(0, 1), (1, 2), (2, 0)] {
                    board
                        .change_request_dependencies
                        .push(ChangeRequestDependencies {
                            owner: requests[owner].clone(),
                            prerequisites: BTreeSet::from([requests[prerequisite].clone()]),
                        });
                }
                Ok(())
            })
            .unwrap();
        let blocked = project.change_request_dependency_report(1).unwrap();
        assert_eq!(blocked["revision"], 1);
        assert_eq!(blocked["approval_allowed"], false);
        assert_eq!(blocked["blocked_requests"], serde_json::json!(requests));
        assert!(blocked["explanation"].as_str().unwrap().contains("cycle"));

        project
            .apply(1, |board| {
                board.change_request_dependencies.pop();
                Ok(())
            })
            .unwrap();
        let allowed = project.change_request_dependency_report(2).unwrap();
        assert_eq!(allowed["approval_allowed"], true);
        assert_eq!(
            allowed["prerequisite_order"],
            serde_json::json!([&requests[2], &requests[1], &requests[0]])
        );
    }

    #[test]
    fn change_request_dependencies_survive_project_round_trip() {
        use crate::model::{ChangeRequestDependencies, ChangeRequestIdentity};

        let path = std::env::temp_dir().join(format!(
            "etchline-eco-dependencies-{}.etch",
            std::process::id()
        ));
        let identity = |board_id: &str, request_key: &str| ChangeRequestIdentity {
            board_id: board_id.into(),
            request_key: request_key.into(),
        };
        let record = ChangeRequestDependencies {
            owner: identity("controller", "R7"),
            prerequisites: BTreeSet::from([identity("controller", "R6"), identity("power", "R7")]),
        };
        with_project(&path, true, |project| {
            project.apply(0, |board| {
                board.change_request_identities.push(record.owner.clone());
                board
                    .change_request_identities
                    .extend(record.prerequisites.iter().cloned());
                board.change_request_dependencies.push(record.clone());
                Ok(())
            })
        })
        .unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANGE_REQUEST_DEPENDENCIES_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .change_request_dependencies
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().change_request_dependencies,
            [record]
        );
        fs::remove_file(sibling(&path, ".lock")).unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn later_component_edit_does_not_change_frozen_assembly_bom() {
        let mut project = Project::default();
        let place = |board: &mut Board, reference: &str, x: i32| {
            let operation = serde_json::from_value(serde_json::json!({
                "op":"place", "id":reference, "part":"R-0805", "library_revision":1,
                "at":[x, 2], "rotation":0, "side":"top",
            }))?;
            crate::model::edit(board, operation, crate::parts::get)
        };
        project.apply(0, |board| place(board, "R1", 2)).unwrap();
        let frozen_revision = project.freeze_assembly_snapshot(1, 1, "pilot").unwrap();
        let frozen = project
            .frozen_assembly_snapshot(frozen_revision, "pilot")
            .unwrap()
            .unwrap()
            .clone();
        assert!(frozen.bom_csv.contains("R1"));
        assert_eq!(frozen.source_revision, 1);
        assert_eq!(
            frozen.source_snapshot_sha256,
            snapshot_digest(project.board(1).unwrap()).unwrap()
        );
        assert!(
            project
                .freeze_assembly_snapshot(frozen_revision, 1, "pilot")
                .is_err()
        );
        project
            .apply(frozen_revision, |board| place(board, "R2", 10))
            .unwrap();

        let edited = project.board(project.head()).unwrap();
        let live_bom =
            crate::fab::assembly::tables(edited, crate::fab::Frame::new(edited.outline)).bom;
        assert!(live_bom.contains("R2"));
        assert!(!frozen.bom_csv.contains("R2"));
        assert_eq!(
            project
                .frozen_assembly_snapshot(project.head(), "pilot")
                .unwrap(),
            Some(&frozen)
        );
    }

    #[test]
    fn frozen_assembly_snapshot_survives_project_round_trip() {
        use crate::model::FrozenAssemblySnapshot;

        let path =
            std::env::temp_dir().join(format!("etchline-baseline-{}.etch", std::process::id()));
        let mut project = Project::default();
        let board = project.board(0).unwrap();
        let recorded = FrozenAssemblySnapshot {
            baseline_id: "pilot".into(),
            source_revision: 0,
            source_snapshot_sha256: snapshot_digest(board).unwrap(),
            bom_csv: crate::fab::assembly::tables(board, crate::fab::Frame::new(board.outline)).bom,
        };
        project
            .apply(0, |board| {
                board.frozen_assembly_snapshots.push(recorded.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FROZEN_ASSEMBLY_SNAPSHOT_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .frozen_assembly_snapshots
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().frozen_assembly_snapshots,
            [recorded]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn branch_origin_reports_confirm_one_shared_ancestor() {
        use crate::model::BranchOrigin;

        let mut project = Project::default();
        project.append(Board::default(), Some(0));
        let shared = 1;
        let digest = snapshot_digest(project.board(shared).unwrap()).unwrap();
        for branch_id in ["controller-left", "controller-right"] {
            let mut board = project.board(shared).unwrap().clone();
            board.branch_origins.push(BranchOrigin {
                branch_id: branch_id.into(),
                origin_revision: shared,
                origin_snapshot_sha256: digest.clone(),
            });
            project.append(board, Some(shared));
        }

        assert_eq!(project.common_ancestor(2, 3).unwrap(), Some(shared));
        assert_eq!(project.common_ancestor(3, 2).unwrap(), Some(shared));
        for (revision, name) in [(2, "controller-left"), (3, "controller-right")] {
            let report = project.branch_origin_report(revision).unwrap();
            assert_eq!(report["revision"], revision);
            assert_eq!(report["branch_origins"][0]["origin"]["branch_id"], name);
            assert_eq!(
                report["branch_origins"][0]["origin"]["origin_revision"],
                shared
            );
            assert_eq!(report["branch_origins"][0]["verified"], true);
        }
        assert!(project.common_ancestor(2, 999).is_err());
    }

    #[test]
    fn undo_and_checkpoint_redo_restore_branch_origin_reports() {
        use crate::model::BranchOrigin;

        let mut project = Project::default();
        let original = BranchOrigin {
            branch_id: "mechanical".into(),
            origin_revision: 0,
            origin_snapshot_sha256: snapshot_digest(project.board(0).unwrap()).unwrap(),
        };
        project
            .apply(0, |board| {
                board.branch_origins.push(original);
                Ok(())
            })
            .unwrap();
        project
            .apply(1, |board| {
                board.branch_origins[0].branch_id = "mechanical-updated".into();
                Ok(())
            })
            .unwrap();
        let first = project.branch_origin_report(1).unwrap();
        let edited = project.branch_origin_report(2).unwrap();
        assert_ne!(first["branch_origins"], edited["branch_origins"]);
        project.checkpoint(2, "with-origin-edit".into()).unwrap();

        project.undo(2).unwrap();
        let undone = project.branch_origin_report(project.head()).unwrap();
        assert_eq!(undone["branch_origins"], first["branch_origins"]);
        project.restore(project.head(), "with-origin-edit").unwrap();
        let redone = project.branch_origin_report(project.head()).unwrap();
        assert_eq!(redone["branch_origins"], edited["branch_origins"]);
        assert_eq!(redone["branch_origins"][0]["verified"], true);
    }

    #[test]
    fn branch_origin_records_survive_project_round_trip() {
        use crate::model::BranchOrigin;

        let path = std::env::temp_dir().join(format!(
            "etchline-branch-origin-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let origin = BranchOrigin {
            branch_id: "controller-revision-b".into(),
            origin_revision: 0,
            origin_snapshot_sha256: snapshot_digest(project.board(0).unwrap()).unwrap(),
        };
        project
            .apply(0, |board| {
                board.branch_origins.push(origin.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BRANCH_ORIGIN_FORMAT);
        assert!(reopened.board(0).unwrap().branch_origins.is_empty());
        assert_eq!(reopened.board(1).unwrap().branch_origins, [origin]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn baseline_label_cannot_be_silently_reassigned() {
        let mut project = Project::default();
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .freeze_assembly_snapshot(1, 1, "production")
            .unwrap();
        let labeled = project
            .assign_baseline_label(2, "approved", "pilot")
            .unwrap();
        assert_eq!(
            project
                .assign_baseline_label(labeled, "approved", "pilot")
                .unwrap(),
            labeled
        );
        let rejection = project
            .assign_baseline_label(labeled, "approved", "production")
            .unwrap_err();
        assert!(rejection.to_string().contains("already points"));
        assert_eq!(project.head(), labeled);
        assert_eq!(
            project
                .resolve_baseline_label(labeled, "approved")
                .unwrap()
                .unwrap()
                .baseline_id,
            "pilot"
        );
        assert!(
            project
                .resolve_baseline_label(2, "approved")
                .unwrap()
                .is_none()
        );
        assert!(
            project
                .assign_baseline_label(labeled, "missing", "unknown")
                .is_err()
        );
    }

    #[test]
    fn baseline_label_comparison_is_reversible() {
        let mut project = Project::default();
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .freeze_assembly_snapshot(1, 1, "production")
            .unwrap();
        let first = project
            .assign_baseline_label(2, "unchanged", "pilot")
            .unwrap();
        let second = project
            .assign_baseline_label(first, "ready", "production")
            .unwrap();
        assert_eq!(
            project.board(first).unwrap().frozen_assembly_snapshots,
            project.board(second).unwrap().frozen_assembly_snapshots
        );

        let forward = project.compare_baseline_labels(first, second).unwrap();
        let reverse = project.compare_baseline_labels(second, first).unwrap();
        assert_eq!(
            forward["changes"],
            serde_json::json!([{"label":"ready","old":null,"new":"production"}])
        );
        assert_eq!(
            reverse["changes"],
            serde_json::json!([{"label":"ready","old":"production","new":null}])
        );
        assert_eq!(forward["from_revision"], reverse["to_revision"]);
        assert_eq!(forward["to_revision"], reverse["from_revision"]);
        assert_eq!(
            project.compare_baseline_labels(second, second).unwrap()["changes"],
            serde_json::json!([])
        );
    }

    #[test]
    fn malformed_baseline_label_identifies_missing_field() {
        let path = std::env::temp_dir().join(format!(
            "etchline-missing-label-field-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .assign_baseline_label(1, "approved", "pilot")
            .unwrap();
        let complete = serde_json::to_value(&project).unwrap();
        for field in ["label", "baseline_id"] {
            let mut incomplete = complete.clone();
            assert!(
                incomplete["revisions"][2]["board"]["baseline_labels"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .is_some()
            );
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn baseline_label_survives_project_round_trip() {
        use crate::model::BaselineLabel;

        let path = std::env::temp_dir().join(format!(
            "etchline-baseline-label-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let label = BaselineLabel {
            label: "pilot-approved".into(),
            baseline_id: "pilot".into(),
        };
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .apply(1, |board| {
                board.baseline_labels.push(label.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BASELINE_LABEL_FORMAT);
        assert!(reopened.board(1).unwrap().baseline_labels.is_empty());
        assert_eq!(reopened.board(2).unwrap().baseline_labels, [label]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn baseline_resolver_lists_the_omitted_drawing_explicitly() {
        use crate::model::BaselineExclusion;

        let mut project = Project::default();
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .freeze_assembly_snapshot(1, 1, "production")
            .unwrap();
        let drawing = BaselineExclusion {
            baseline_id: "pilot".into(),
            artifact_id: "assembly-drawing".into(),
            reason: "Mechanical dimensions are still under review.".into(),
        };
        project
            .apply(2, |board| {
                board.baseline_exclusions.push(drawing.clone());
                board.baseline_exclusions.push(BaselineExclusion {
                    baseline_id: "production".into(),
                    artifact_id: "procurement-notes".into(),
                    reason: "Procurement is tracked separately.".into(),
                });
                Ok(())
            })
            .unwrap();
        assert_eq!(project.baseline_exclusions(3, "pilot").unwrap(), [&drawing]);
        assert!(project.baseline_exclusions(2, "pilot").unwrap().is_empty());
        assert!(project.baseline_exclusions(3, "unknown").is_err());
    }

    #[test]
    fn baseline_exclusion_report_bytes_do_not_depend_on_input_order() {
        use crate::model::BaselineExclusion;
        let report = |reversed| {
            let mut project = Project::default();
            project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
            project
                .apply(1, |board| {
                    board.baseline_exclusions = vec![
                        BaselineExclusion {
                            baseline_id: "pilot".into(),
                            artifact_id: "wiring-drawing".into(),
                            reason: "The harness supplier maintains this drawing.".into(),
                        },
                        BaselineExclusion {
                            baseline_id: "pilot".into(),
                            artifact_id: "assembly-drawing".into(),
                            reason: "Mechanical review is pending.".into(),
                        },
                    ];
                    if reversed {
                        board.baseline_exclusions.reverse();
                    }
                    Ok(())
                })
                .unwrap();
            project.baseline_review_report(2, "pilot").unwrap()
        };
        let original = report(false);
        let reversed = report(true);
        assert_eq!(
            serde_json::to_vec(&original).unwrap(),
            serde_json::to_vec(&reversed).unwrap()
        );
        assert_eq!(
            original["findings"][0]["record"]["artifact_id"],
            "assembly-drawing"
        );
        assert_eq!(
            original["findings"][1]["record"]["artifact_id"],
            "wiring-drawing"
        );
    }

    #[test]
    fn baseline_exclusions_survive_project_round_trip() {
        use crate::model::BaselineExclusion;

        let path = std::env::temp_dir().join(format!(
            "etchline-baseline-exclusion-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let excluded = BaselineExclusion {
            baseline_id: "pilot".into(),
            artifact_id: "assembly-drawing".into(),
            reason: "The pilot review does not include mechanical drawings.".into(),
        };
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .apply(1, |board| {
                board.baseline_exclusions.push(excluded.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BASELINE_EXCLUSION_FORMAT);
        assert!(reopened.board(1).unwrap().baseline_exclusions.is_empty());
        assert_eq!(reopened.board(2).unwrap().baseline_exclusions, [excluded]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn active_change_request_blocks_retirement_and_preserves_frozen_bom() {
        use crate::model::{BaselineRetirement, ChangeRequestIdentity};

        let mut project = Project::default();
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        let original = project
            .frozen_assembly_snapshot(1, "pilot")
            .unwrap()
            .unwrap()
            .clone();
        let request = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        project
            .apply(1, |board| {
                board.change_request_identities.push(request.clone());
                board.baseline_retirements.push(BaselineRetirement {
                    baseline_id: "pilot".into(),
                    reason: "The production assembly baseline is available.".into(),
                    active_requests: BTreeSet::from([request]),
                });
                Ok(())
            })
            .unwrap();
        let protected = project.baseline_retirement_report(2, "pilot").unwrap();
        assert_eq!(protected["status"], "retained_for_active_requests");
        assert_eq!(
            project.frozen_assembly_snapshot(2, "pilot").unwrap(),
            Some(&original)
        );

        project
            .apply(2, |board| {
                board.baseline_retirements[0].active_requests.clear();
                Ok(())
            })
            .unwrap();
        assert_eq!(
            project.baseline_retirement_report(3, "pilot").unwrap()["status"],
            "retirement_allowed"
        );
        assert_eq!(
            project.frozen_assembly_snapshot(3, "pilot").unwrap(),
            Some(&original)
        );
        assert_eq!(
            project.baseline_retirement_report(2, "pilot").unwrap(),
            protected
        );
    }

    #[test]
    fn baseline_retirement_survives_project_round_trip() {
        use crate::model::{BaselineRetirement, ChangeRequestIdentity};

        let path =
            std::env::temp_dir().join(format!("etchline-retirement-{}.etch", std::process::id()));
        let mut project = Project::default();
        let request = ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        let retirement = BaselineRetirement {
            baseline_id: "pilot".into(),
            reason: "The production assembly baseline is available.".into(),
            active_requests: BTreeSet::from([request.clone()]),
        };
        project.freeze_assembly_snapshot(0, 0, "pilot").unwrap();
        project
            .apply(1, |board| {
                board.change_request_identities.push(request);
                board.baseline_retirements.push(retirement.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BASELINE_RETIREMENT_FORMAT);
        assert!(reopened.board(1).unwrap().baseline_retirements.is_empty());
        assert_eq!(
            reopened.board(2).unwrap().baseline_retirements,
            [retirement]
        );
        fs::remove_file(path).unwrap();
    }

    fn symbol_rename_fixture() -> (Project, crate::model::SymbolRenameMatch) {
        use crate::model::SymbolRenameMatch;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                let place = serde_json::from_value(serde_json::json!({
                    "op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top",
                }))?;
                crate::model::edit(board, place, crate::parts::get)
            })
            .unwrap();
        let original = project.board(1).unwrap().clone();
        let mut renamed = original.clone();
        crate::schematic::rename_component_reference(&mut renamed, "R1", "R9").unwrap();
        project.append(renamed, Some(1));
        project.append(original, Some(1));
        let record = SymbolRenameMatch {
            match_id: "resistor".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
            ancestor_reference: "R1".into(),
            left_reference: "R9".into(),
            right_reference: "R1".into(),
        };
        project
            .apply(3, |board| {
                board.symbol_rename_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn symbol_rename_is_matched_on_only_one_branch() {
        let (mut project, record) = symbol_rename_fixture();
        let report = project.symbol_rename_match_report(4, "resistor").unwrap();
        assert_eq!(report["revision"], 4);
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["outcome"], "renamed_left");
        assert_eq!(report["proposed_reference"], "R9");
        assert!(project.board(2).unwrap().components.contains_key("R9"));
        assert!(!project.board(2).unwrap().components.contains_key("R1"));
        assert!(project.board(3).unwrap().components.contains_key("R1"));

        project
            .apply(4, |board| {
                board.symbol_rename_matches[0].left_reference = "R99".into();
                Ok(())
            })
            .unwrap();
        assert!(
            project
                .symbol_rename_match_report(5, "resistor")
                .unwrap_err()
                .to_string()
                .contains("missing")
        );
    }

    #[test]
    fn symbol_rename_matching_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-symbol-rename-{}.etch",
            std::process::id()
        ));
        let (project, record) = symbol_rename_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SYMBOL_RENAME_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().symbol_rename_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().symbol_rename_matches, [record]);
        fs::remove_file(path).unwrap();
    }

    fn pin_reconnect_fixture() -> (Project, crate::model::PinReconnectMatch) {
        use crate::model::{Edit, PinReconnectMatch, edit};

        let mut project = Project::default();
        project.apply(0, |board| {
            for operation in [
                serde_json::json!({"op":"footprint","id":"TEST-PIN4","revision":1,
                    "description":"Pin reconnect fixture","source":"Test",
                    "pads":{"4":{"at":[0,0],"diameter":1}}}),
                serde_json::json!({"op":"place","id":"U1","part":"TEST-PIN4","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top"}),
                serde_json::json!({"op":"connect_pins","net":"ORIGINAL","pins":["U1.4"]}),
            ] {
                edit(board, serde_json::from_value(operation)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        for net in ["LEFT", "RIGHT"] {
            let mut board = project.board(1).unwrap().clone();
            edit(
                &mut board,
                Edit::DisconnectPins {
                    net: "ORIGINAL".into(),
                    pins: vec!["U1.4".into()],
                },
                crate::parts::get,
            )
            .unwrap();
            edit(
                &mut board,
                Edit::ConnectPins {
                    net: net.into(),
                    pins: vec!["U1.4".into()],
                },
                crate::parts::get,
            )
            .unwrap();
            project.append(board, Some(1));
        }
        let record = PinReconnectMatch {
            match_id: "input-four".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
            ancestor_pin: "U1.4".into(),
            left_pin: "U1.4".into(),
            right_pin: "U1.4".into(),
        };
        project
            .apply(3, |board| {
                board.pin_reconnect_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn distinct_branch_nets_on_pin_four_are_a_reconnect_conflict() {
        let (project, record) = pin_reconnect_fixture();
        let report = project.pin_reconnect_report(4, "input-four").unwrap();
        assert_eq!(report["revision"], 4);
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["ancestor_net"], "ORIGINAL");
        assert_eq!(report["left_net"], "LEFT");
        assert_eq!(report["right_net"], "RIGHT");
        assert_eq!(report["outcome"], "conflicting_reconnects");
        assert!(report["proposed_net"].is_null());
    }

    #[test]
    fn pin_reconnect_inputs_follow_undo_and_checkpoint_redo() {
        let (mut project, _) = pin_reconnect_fixture();
        let before = project.pin_reconnect_report(4, "input-four").unwrap();
        project
            .apply(4, |board| {
                board.pin_reconnect_matches[0].right_revision = 1;
                Ok(())
            })
            .unwrap();
        let after = project.pin_reconnect_report(5, "input-four").unwrap();
        assert_eq!(before["outcome"], "conflicting_reconnects");
        assert_eq!(after["outcome"], "reconnected_left");
        project.checkpoint(5, "updated-reconnect".into()).unwrap();

        project.undo(5).unwrap();
        let undone = project
            .pin_reconnect_report(project.head(), "input-four")
            .unwrap();
        assert_eq!(undone["match"], before["match"]);
        assert_eq!(undone["outcome"], before["outcome"]);
        assert_eq!(undone["right_net"], before["right_net"]);

        project
            .restore(project.head(), "updated-reconnect")
            .unwrap();
        let redone = project
            .pin_reconnect_report(project.head(), "input-four")
            .unwrap();
        assert_eq!(redone["match"], after["match"]);
        assert_eq!(redone["outcome"], after["outcome"]);
        assert_eq!(redone["right_net"], after["right_net"]);
        assert_eq!(redone["proposed_net"], "LEFT");
    }

    #[test]
    fn pin_reconnect_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-pin-reconnect-{}.etch",
            std::process::id()
        ));
        let (project, record) = pin_reconnect_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_RECONNECT_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().pin_reconnect_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().pin_reconnect_matches, [record]);
        fs::remove_file(path).unwrap();
    }

    fn sheet_deletion_fixture() -> (Project, crate::model::SheetDeletionMatch) {
        use crate::model::SheetDeletionMatch;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                crate::schematic::add_sheet(board, "interface".into(), "Interface".into())?;
                let placement = serde_json::from_value(serde_json::json!({
                    "op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top",
                }))?;
                crate::model::edit(board, placement, crate::parts::get)
            })
            .unwrap();
        let original = project.board(1).unwrap().clone();
        let mut deleted = original.clone();
        crate::schematic::delete_sheet(&mut deleted, "interface").unwrap();
        project.append(deleted, Some(1));

        let mut edited = original;
        crate::schematic::assign_symbol_sheet(&mut edited, "R1", "interface").unwrap();
        crate::schematic::move_label(&mut edited, "R1.1".into(), Some([120, 80])).unwrap();
        project.append(edited, Some(1));

        let record = SheetDeletionMatch {
            match_id: "interface-review".into(),
            sheet_id: "interface".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
        };
        project
            .apply(3, |board| {
                board.sheet_deletion_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn a_deleted_sheet_conflicts_with_a_label_added_on_the_other_branch() {
        let (project, record) = sheet_deletion_fixture();
        let report = project
            .sheet_deletion_report(4, "interface-review")
            .unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["outcome"], "left_deleted_with_label_edits");
        assert_eq!(
            report["label_changes"],
            serde_json::json!([
                {"pin":"R1.1","old_at":null,"new_at":[120,80]},
            ])
        );
    }

    #[test]
    fn sheet_deletion_report_comparison_reverses_its_findings() {
        let (mut project, _) = sheet_deletion_fixture();
        project
            .apply(4, |board| {
                let record = &mut board.sheet_deletion_matches[0];
                std::mem::swap(&mut record.left_revision, &mut record.right_revision);
                Ok(())
            })
            .unwrap();

        let forward = project
            .compare_sheet_deletion_reports(4, 5, "interface-review")
            .unwrap();
        let backward = project
            .compare_sheet_deletion_reports(5, 4, "interface-review")
            .unwrap();
        assert_eq!(forward["old"]["outcome"], "left_deleted_with_label_edits");
        assert_eq!(forward["new"]["outcome"], "right_deleted_with_label_edits");
        assert_eq!(forward["old"], backward["new"]);
        assert_eq!(forward["new"], backward["old"]);
        assert_eq!(
            forward["old"]["label_changes"],
            forward["new"]["label_changes"]
        );
    }

    #[test]
    fn project_rejects_incomplete_sheet_deletion_inputs() {
        let path = std::env::temp_dir().join(format!(
            "etchline-sheet-incomplete-{}.etch",
            std::process::id()
        ));
        let (project, _) = sheet_deletion_fixture();
        let original = serde_json::to_value(project).unwrap();
        for field in [
            "match_id",
            "sheet_id",
            "ancestor_revision",
            "left_revision",
            "right_revision",
        ] {
            let mut incomplete = original.clone();
            assert!(
                incomplete["revisions"][4]["board"]["sheet_deletion_matches"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .is_some()
            );
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn sheet_deletion_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-sheet-deletion-{}.etch",
            std::process::id()
        ));
        let (project, record) = sheet_deletion_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SHEET_DELETION_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().sheet_deletion_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().sheet_deletion_matches, [record]);
        fs::remove_file(path).unwrap();
    }

    fn parallel_property_fixture() -> crate::model::ParallelPropertyMatch {
        let ancestor = BTreeMap::from([
            ("voltage".into(), "16 V".into()),
            ("tolerance".into(), "5%".into()),
        ]);
        let mut left = ancestor.clone();
        let mut right = ancestor.clone();
        left.insert("voltage".into(), "25 V".into());
        right.insert("tolerance".into(), "1%".into());
        crate::model::ParallelPropertyMatch {
            match_id: "capacitor".into(),
            symbol_reference: "C1".into(),
            ancestor,
            left,
            right,
        }
    }

    #[test]
    fn parallel_voltage_and_tolerance_edits_survive_reconciliation() {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                board
                    .parallel_property_matches
                    .push(parallel_property_fixture());
                Ok(())
            })
            .unwrap();
        let merged = project.parallel_property_report(1, "capacitor").unwrap();
        assert_eq!(
            merged["merged"],
            serde_json::json!({"voltage":"25 V","tolerance":"1%"})
        );
        assert_eq!(merged["findings"][0]["outcome"], "use_right");
        assert_eq!(merged["findings"][1]["outcome"], "use_left");

        project
            .apply(1, |board| {
                board.parallel_property_matches[0]
                    .right
                    .insert("voltage".into(), "50 V".into());
                Ok(())
            })
            .unwrap();
        let conflicted = project.parallel_property_report(2, "capacitor").unwrap();
        assert_eq!(conflicted["merged"], serde_json::json!({"tolerance":"1%"}));
        assert_eq!(conflicted["findings"][1]["outcome"], "conflict");
        assert_eq!(conflicted["findings"][1]["left"], "25 V");
        assert_eq!(conflicted["findings"][1]["right"], "50 V");
    }

    #[test]
    fn property_review_bytes_are_independent_of_input_record_order() {
        let report = |reversed| {
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    let a = parallel_property_fixture();
                    let mut b = a.clone();
                    b.match_id = "alternate-capacitor".into();
                    b.symbol_reference = "C2".into();
                    b.right.insert("voltage".into(), "50 V".into());
                    board.parallel_property_matches = vec![a, b];
                    if reversed {
                        board.parallel_property_matches.reverse();
                    }
                    Ok(())
                })
                .unwrap();
            project.parallel_property_review(1).unwrap()
        };
        let original = report(false);
        let reverse = report(true);
        assert_eq!(
            serde_json::to_vec(&original).unwrap(),
            serde_json::to_vec(&reverse).unwrap()
        );
        assert_eq!(original["matches"][0]["match_id"], "alternate-capacitor");
        assert_eq!(original["matches"][0]["findings"][1]["outcome"], "conflict");
        assert_eq!(
            original["matches"][1]["merged"],
            serde_json::json!({"voltage":"25 V","tolerance":"1%"})
        );
    }

    #[test]
    fn parallel_property_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-parallel-properties-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let inputs = parallel_property_fixture();
        project
            .apply(0, |board| {
                board.parallel_property_matches.push(inputs.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PARALLEL_PROPERTY_MATCH_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .parallel_property_matches
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().parallel_property_matches,
            [inputs]
        );
        fs::remove_file(path).unwrap();
    }

    fn symbol_resolution_replay_fixture() -> (Project, crate::model::SymbolResolutionReplay) {
        use crate::model::SymbolResolutionReplay;

        let (mut project, record) = symbol_rename_fixture();
        let decision = SymbolResolutionReplay {
            decision_id: "approved-rename".into(),
            match_id: record.match_id,
            ancestor_revision: record.ancestor_revision,
            ancestor_snapshot_sha256: snapshot_digest(
                project.board(record.ancestor_revision).unwrap(),
            )
            .unwrap(),
            selected_reference: record.left_reference,
            reviewer: "Jo".into(),
        };
        project
            .apply(4, |board| {
                board.symbol_resolution_replays.push(decision.clone());
                Ok(())
            })
            .unwrap();
        (project, decision)
    }

    #[test]
    fn resolution_replay_rejects_a_revised_or_modified_ancestor() {
        let (mut project, decision) = symbol_resolution_replay_fixture();
        let replay = project
            .symbol_resolution_replay_report(5, "approved-rename", 1)
            .unwrap();
        assert_eq!(replay["status"], "replayable");
        assert_eq!(replay["decision"], serde_json::json!(decision));
        assert_eq!(replay["replay_reference"], "R9");
        let changed_revision = project
            .symbol_resolution_replay_report(5, "approved-rename", 0)
            .unwrap();
        assert_eq!(changed_revision["status"], "stale_ancestor");
        assert!(changed_revision["replay_reference"].is_null());

        Arc::make_mut(&mut project.revisions[1].board).thickness_um = Some(2000);
        let changed_content = project
            .symbol_resolution_replay_report(5, "approved-rename", 1)
            .unwrap();
        assert_eq!(changed_content["status"], "stale_ancestor");
        assert_ne!(
            changed_content["candidate_ancestor_snapshot_sha256"],
            decision.ancestor_snapshot_sha256
        );
        assert!(changed_content["replay_reference"].is_null());
    }

    #[test]
    fn symbol_resolution_replay_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-symbol-replay-{}.etch",
            std::process::id()
        ));
        let (project, decision) = symbol_resolution_replay_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SYMBOL_RESOLUTION_REPLAY_FORMAT);
        assert!(
            reopened
                .board(4)
                .unwrap()
                .symbol_resolution_replays
                .is_empty()
        );
        assert_eq!(
            reopened.board(5).unwrap().symbol_resolution_replays,
            [decision]
        );
        fs::remove_file(path).unwrap();
    }

    fn footprint_move_fixture() -> (Project, crate::model::FootprintMoveMatch) {
        use crate::model::{FootprintMoveMatch, edit};

        let mut project = Project::default();
        project
            .apply(0, |board| {
                for (reference, x) in [("R1", 10), ("R2", 70)] {
                    let operation = serde_json::from_value(serde_json::json!({
                        "op":"place","id":reference,"part":"R-0805","library_revision":1,
                        "at":[x,10],"rotation":0,"side":"top",
                    }))?;
                    edit(board, operation, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        for (reference, x) in [("R1", 17), ("R2", 77)] {
            let mut board = project.board(1).unwrap().clone();
            let operation = serde_json::from_value(serde_json::json!({
                "op":"move_component","id":reference,"at":[x,10],"rotation":0,"side":"top",
            }))
            .unwrap();
            edit(&mut board, operation, crate::parts::get).unwrap();
            project.append(board, Some(1));
        }
        let inputs = FootprintMoveMatch {
            match_id: "placement".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
            references: BTreeSet::from(["R1".into(), "R2".into()]),
        };
        project
            .apply(3, |board| {
                board.footprint_move_matches.push(inputs.clone());
                Ok(())
            })
            .unwrap();
        (project, inputs)
    }

    #[test]
    fn disjoint_footprint_moves_survive_both_branches() {
        let (project, record) = footprint_move_fixture();
        let report = project.footprint_move_report(4, "placement").unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["conflicts"], serde_json::json!([]));
        assert_eq!(
            report["proposed_moves"],
            serde_json::json!([
                {"reference":"R1","branch":"left","from":{"at_um":[10000,10000],"rotation_mdeg":0,"side":"top"},"to":{"at_um":[17000,10000],"rotation_mdeg":0,"side":"top"}},
                {"reference":"R2","branch":"right","from":{"at_um":[70000,10000],"rotation_mdeg":0,"side":"top"},"to":{"at_um":[77000,10000],"rotation_mdeg":0,"side":"top"}},
            ])
        );
        assert_eq!(
            project.board(1).unwrap().components["R1"].at,
            [10000, 10000]
        );
    }

    #[test]
    fn footprint_move_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-footprint-moves-{}.etch",
            std::process::id()
        ));
        let (project, inputs) = footprint_move_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOOTPRINT_MOVE_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().footprint_move_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().footprint_move_matches, [inputs]);
        fs::remove_file(path).unwrap();
    }

    fn trace_replacement_fixture() -> (Project, crate::model::TraceReplacementMatch) {
        use crate::model::{Side, TraceReplacementMatch, Track, TrackLayer};

        let mut project = Project::default();
        let trace = Track {
            a: [1000, 1000],
            b: [6000, 1000],
            arc: None,
            taper_end_width_um: None,
            layer: TrackLayer::Outer { side: Side::Top },
            width: 200,
            net: "SIGNAL".into(),
        };
        project
            .apply(0, |board| {
                board.nets.insert("SIGNAL".into(), BTreeSet::new());
                board.tracks.insert("original".into(), trace.clone());
                Ok(())
            })
            .unwrap();
        for (segment, end) in [
            ("replacement-left", [6000, 1200]),
            ("replacement-right", [6000, 800]),
        ] {
            let mut board = project.board(1).unwrap().clone();
            board.tracks.remove("original");
            let mut changed = trace.clone();
            changed.b = end;
            board.tracks.insert(segment.into(), changed);
            project.append(board, Some(1));
        }
        let record = TraceReplacementMatch {
            match_id: "signal-edit".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
            ancestor_segment: "original".into(),
            left_segment: Some("replacement-left".into()),
            right_segment: Some("replacement-right".into()),
        };
        project
            .apply(3, |board| {
                board.trace_replacement_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn different_replacements_of_one_trace_segment_conflict() {
        let (project, record) = trace_replacement_fixture();
        let report = project.trace_replacement_report(4, "signal-edit").unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["match"]["ancestor_segment"], "original");
        assert_eq!(report["left_track"]["b"], serde_json::json!([6000, 1200]));
        assert_eq!(report["right_track"]["b"], serde_json::json!([6000, 800]));
        assert_eq!(report["outcome"], "conflicting_replacements");
        assert!(report["proposed_track"].is_null());
    }

    #[test]
    fn trace_replacement_reports_follow_undo_and_checkpoint_redo() {
        let (mut project, _) = trace_replacement_fixture();
        let original = project.trace_replacement_report(4, "signal-edit").unwrap();
        project
            .apply(4, |board| {
                let record = &mut board.trace_replacement_matches[0];
                record.right_revision = 1;
                record.right_segment = Some("original".into());
                Ok(())
            })
            .unwrap();
        let edited = project.trace_replacement_report(5, "signal-edit").unwrap();
        assert_eq!(original["outcome"], "conflicting_replacements");
        assert_eq!(edited["outcome"], "replace_from_left");
        project
            .checkpoint(5, "trace-replacement-edited".into())
            .unwrap();

        project.undo(5).unwrap();
        let undone = project
            .trace_replacement_report(project.head(), "signal-edit")
            .unwrap();
        assert_eq!(undone["match"], original["match"]);
        assert_eq!(undone["outcome"], original["outcome"]);
        assert_eq!(undone["right_track"], original["right_track"]);

        project
            .restore(project.head(), "trace-replacement-edited")
            .unwrap();
        let redone = project
            .trace_replacement_report(project.head(), "signal-edit")
            .unwrap();
        assert_eq!(redone["match"], edited["match"]);
        assert_eq!(redone["outcome"], edited["outcome"]);
        assert_eq!(redone["proposed_track"], edited["proposed_track"]);
    }

    #[test]
    fn trace_replacement_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-trace-replacement-{}.etch",
            std::process::id()
        ));
        let (project, record) = trace_replacement_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TRACE_REPLACEMENT_MATCH_FORMAT);
        assert!(
            reopened
                .board(3)
                .unwrap()
                .trace_replacement_matches
                .is_empty()
        );
        assert_eq!(
            reopened.board(4).unwrap().trace_replacement_matches,
            [record]
        );
        fs::remove_file(path).unwrap();
    }

    fn via_deletion_fixture() -> (Project, crate::model::ViaDeletionMatch) {
        use crate::model::{Side, Track, TrackLayer, Via, ViaDeletionMatch};

        let mut project = Project::default();
        let track = |side, a, b| Track {
            a,
            b,
            arc: None,
            taper_end_width_um: None,
            layer: TrackLayer::Outer { side },
            width: 200,
            net: "SIGNAL".into(),
        };
        project
            .apply(0, |board| {
                board.nets.insert("SIGNAL".into(), BTreeSet::new());
                board.vias.insert(
                    "V1".into(),
                    Via {
                        at: [5000, 5000],
                        diameter: 600,
                        drill: 300,
                        net: "SIGNAL".into(),
                        span: None,
                        tenting: Default::default(),
                    },
                );
                board.tracks.insert(
                    "existing".into(),
                    track(Side::Top, [1000, 5000], [5000, 5000]),
                );
                Ok(())
            })
            .unwrap();

        let mut deleted = project.board(1).unwrap().clone();
        deleted.vias.remove("V1");
        project.append(deleted, Some(1));
        let mut connected = project.board(1).unwrap().clone();
        connected.tracks.insert(
            "new-connection".into(),
            track(Side::Bottom, [5000, 5000], [9000, 5000]),
        );
        project.append(connected, Some(1));
        let record = ViaDeletionMatch {
            match_id: "signal-via".into(),
            via_id: "V1".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
        };
        project
            .apply(3, |board| {
                board.via_deletion_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn via_deletion_conflicts_with_a_new_electrical_contact() {
        let (project, record) = via_deletion_fixture();
        let report = project.via_deletion_report(4, "signal-via").unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(report["deleted_side"], "left");
        assert_eq!(
            report["ancestor_contacts"],
            serde_json::json!(["track/existing"])
        );
        assert_eq!(
            report["added_contacts"],
            serde_json::json!(["track/new-connection"])
        );
        assert_eq!(report["outcome"], "deletion_conflicts_with_new_contacts");
    }

    #[test]
    fn via_deletion_comparison_swaps_the_recorded_findings() {
        let (mut project, _) = via_deletion_fixture();
        project
            .apply(4, |board| {
                let record = &mut board.via_deletion_matches[0];
                std::mem::swap(&mut record.left_revision, &mut record.right_revision);
                Ok(())
            })
            .unwrap();
        let forward = project
            .compare_via_deletion_reports(4, 5, "signal-via")
            .unwrap();
        let reverse = project
            .compare_via_deletion_reports(5, 4, "signal-via")
            .unwrap();
        assert_eq!(forward["old"]["deleted_side"], "left");
        assert_eq!(forward["new"]["deleted_side"], "right");
        assert_eq!(
            forward["old"]["added_contacts"],
            forward["new"]["added_contacts"]
        );
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn project_rejects_incomplete_via_deletion_inputs() {
        let path = std::env::temp_dir().join(format!(
            "etchline-via-incomplete-{}.etch",
            std::process::id()
        ));
        let (project, _) = via_deletion_fixture();
        let original = serde_json::to_value(project).unwrap();
        for field in [
            "match_id",
            "via_id",
            "ancestor_revision",
            "left_revision",
            "right_revision",
        ] {
            let mut incomplete = original.clone();
            assert!(
                incomplete["revisions"][4]["board"]["via_deletion_matches"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .is_some()
            );
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn via_deletion_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-via-deletion-{}.etch", std::process::id()));
        let (project, record) = via_deletion_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, VIA_DELETION_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().via_deletion_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().via_deletion_matches, [record]);
        fs::remove_file(path).unwrap();
    }

    fn outline_boundary_fixture() -> (Project, crate::model::OutlineBoundaryMatch) {
        use crate::model::{OutlineBoundaryMatch, OutlineCornerMatch, Rect};

        let mut project = Project::default();
        for max in [[20000, 20000], [30000, 20000], [20000, 31000]] {
            let board = Board {
                outline: Some(Rect { min: [0, 0], max }),
                ..Board::default()
            };
            let parent = if project.head() == 0 { 0 } else { 1 };
            project.append(board, Some(parent));
        }
        let match_record = OutlineBoundaryMatch {
            match_id: "outer".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
            corners: BTreeMap::from([(
                "far-corner".into(),
                OutlineCornerMatch {
                    ancestor_index: 2,
                    left_index: 2,
                    right_index: 2,
                },
            )]),
        };
        project
            .apply(3, |board| {
                board.outline_boundary_matches.push(match_record.clone());
                Ok(())
            })
            .unwrap();
        (project, match_record)
    }

    #[test]
    fn overlapping_outline_corner_edits_require_review() {
        let (project, record) = outline_boundary_fixture();
        let report = project.outline_boundary_report(4, "outer").unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        let finding = &report["findings"][0];
        assert_eq!(finding["corner_id"], "far-corner");
        assert_eq!(finding["ancestor_at_um"], serde_json::json!([20000, 20000]));
        assert_eq!(finding["left_at_um"], serde_json::json!([30000, 20000]));
        assert_eq!(finding["right_at_um"], serde_json::json!([20000, 31000]));
        assert_eq!(finding["outcome"], "requires_review");
        assert!(finding["proposed_at_um"].is_null());
    }

    #[test]
    fn outline_review_order_is_stable_when_boundary_records_are_reversed() {
        let report = |reverse| {
            let (mut project, _) = outline_boundary_fixture();
            project
                .apply(4, |board| {
                    let mut near = board.outline_boundary_matches[0].clone();
                    near.match_id = "near".into();
                    near.corners = [(
                        "origin".into(),
                        crate::model::OutlineCornerMatch {
                            ancestor_index: 0,
                            left_index: 0,
                            right_index: 0,
                        },
                    )]
                    .into();
                    board.outline_boundary_matches.push(near);
                    if reverse {
                        board.outline_boundary_matches.reverse();
                    }
                    Ok(())
                })
                .unwrap();
            project.outline_boundary_review(5).unwrap()
        };
        let original = report(false);
        assert_eq!(
            serde_json::to_vec(&original).unwrap(),
            serde_json::to_vec(&report(true)).unwrap()
        );
        assert_eq!(original["boundaries"][0]["match"]["match_id"], "near");
        assert_eq!(
            original["boundaries"][0]["findings"][0]["outcome"],
            "unchanged"
        );
        assert_eq!(
            original["boundaries"][1]["findings"][0]["outcome"],
            "requires_review"
        );
    }

    #[test]
    fn outline_boundary_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-outline-boundaries-{}.etch",
            std::process::id()
        ));
        let (project, record) = outline_boundary_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, OUTLINE_BOUNDARY_MATCH_FORMAT);
        assert!(
            reopened
                .board(3)
                .unwrap()
                .outline_boundary_matches
                .is_empty()
        );
        assert_eq!(
            reopened.board(4).unwrap().outline_boundary_matches,
            [record]
        );
        fs::remove_file(path).unwrap();
    }

    fn layout_lock_fixture() -> (Project, crate::model::LayoutLockMatch) {
        use crate::model::{Edit, LayoutLockMatch, edit};

        let mut project = Project::default();
        project
            .apply(0, |board| {
                let operation = serde_json::from_value(serde_json::json!({
                    "op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top",
                }))?;
                edit(board, operation, crate::parts::get)
            })
            .unwrap();
        let mut locked = project.board(1).unwrap().clone();
        edit(
            &mut locked,
            Edit::SetComponentLock {
                id: "R1".into(),
                locked: true,
            },
            crate::parts::get,
        )
        .unwrap();
        project.append(locked, Some(1));
        let mut rotated = project.board(1).unwrap().clone();
        let operation = serde_json::from_value(serde_json::json!({
            "op":"move_component","id":"R1","at":[5,5],"rotation":90,"side":"top",
        }))
        .unwrap();
        edit(&mut rotated, operation, crate::parts::get).unwrap();
        project.append(rotated, Some(1));
        let record = LayoutLockMatch {
            match_id: "rotation-review".into(),
            reference: "R1".into(),
            ancestor_revision: 1,
            left_revision: 2,
            right_revision: 3,
        };
        project
            .apply(3, |board| {
                board.layout_lock_matches.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn a_new_layout_lock_blocks_rotation_on_the_other_branch() {
        let (project, record) = layout_lock_fixture();
        let report = project.layout_lock_report(4, "rotation-review").unwrap();
        assert_eq!(report["match"], serde_json::json!(record));
        assert_eq!(
            report["ancestor"],
            serde_json::json!({"locked":false,"rotation_mdeg":0})
        );
        assert_eq!(
            report["left"],
            serde_json::json!({"locked":true,"rotation_mdeg":0})
        );
        assert_eq!(
            report["right"],
            serde_json::json!({"locked":false,"rotation_mdeg":90000})
        );
        assert_eq!(report["outcome"], "rotation_blocked_by_lock");
        assert_eq!(
            report["blocking_changes"],
            serde_json::json!([{"lock_branch":"left","rotation_branch":"right"}])
        );
    }

    #[test]
    fn layout_lock_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-layout-lock-{}.etch", std::process::id()));
        let (project, record) = layout_lock_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LAYOUT_LOCK_MATCH_FORMAT);
        assert!(reopened.board(3).unwrap().layout_lock_matches.is_empty());
        assert_eq!(reopened.board(4).unwrap().layout_lock_matches, [record]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn one_reviewer_can_own_two_disciplines_in_one_package() {
        use crate::model::ReviewerAssignment;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                for (package, disciplines) in [
                    ("pilot", &["electrical", "manufacturing"][..]),
                    ("production", &["purchasing"][..]),
                ] {
                    board.reviewer_assignments.push(ReviewerAssignment {
                        package_id: package.into(),
                        reviewer_id: "jo".into(),
                        disciplines: disciplines.iter().map(|name| (*name).into()).collect(),
                    });
                }
                Ok(())
            })
            .unwrap();
        let pilot = project.reviewer_assignments(1, "pilot").unwrap();
        assert_eq!(pilot.len(), 1);
        assert_eq!(
            pilot["jo"],
            BTreeSet::from(["electrical".into(), "manufacturing".into()])
        );
        assert_eq!(
            project.reviewer_assignments(1, "production").unwrap()["jo"],
            BTreeSet::from(["purchasing".into()])
        );
        assert!(project.reviewer_assignments(0, "pilot").unwrap().is_empty());
        project
            .apply(1, |board| {
                board
                    .reviewer_assignments
                    .push(board.reviewer_assignments[0].clone());
                Ok(())
            })
            .unwrap();
        assert!(
            project
                .reviewer_assignments(2, "pilot")
                .unwrap_err()
                .to_string()
                .contains("duplicate reviewer")
        );
    }

    #[test]
    fn reviewer_assignments_survive_project_round_trip() {
        use crate::model::ReviewerAssignment;

        let path = std::env::temp_dir().join(format!(
            "etchline-reviewer-assignment-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let record = ReviewerAssignment {
            package_id: "pilot".into(),
            reviewer_id: "jo".into(),
            disciplines: BTreeSet::from(["electrical".into(), "manufacturing".into()]),
        };
        project
            .apply(0, |board| {
                board.reviewer_assignments.push(record.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, REVIEWER_ASSIGNMENT_FORMAT);
        assert!(reopened.board(0).unwrap().reviewer_assignments.is_empty());
        assert_eq!(reopened.board(1).unwrap().reviewer_assignments, [record]);
        fs::remove_file(path).unwrap();
    }

    fn approval_quorum_fixture() -> (Project, crate::model::ApprovalQuorum) {
        use crate::model::{ApprovalQuorum, DisciplineApproval, ReviewerAssignment};

        let mut project = Project::default();
        let policy = ApprovalQuorum {
            package_id: "pilot".into(),
            required: BTreeMap::from([("electrical".into(), 1), ("manufacturing".into(), 1)]),
            approvals: BTreeSet::from([DisciplineApproval {
                discipline: "electrical".into(),
                reviewer_id: "jo".into(),
            }]),
        };
        project
            .apply(0, |board| {
                board.reviewer_assignments.push(ReviewerAssignment {
                    package_id: "pilot".into(),
                    reviewer_id: "jo".into(),
                    disciplines: BTreeSet::from(["electrical".into(), "manufacturing".into()]),
                });
                board.approval_quorums.push(policy.clone());
                Ok(())
            })
            .unwrap();
        (project, policy)
    }

    #[test]
    fn quorum_reports_one_of_two_required_disciplines_pending() {
        use crate::model::DisciplineApproval;

        let (mut project, _) = approval_quorum_fixture();
        let report = project.approval_quorum_report(1, "pilot").unwrap();
        assert_eq!(report["revision"], 1);
        assert_eq!(report["satisfied"], false);
        assert_eq!(
            report["pending_disciplines"],
            serde_json::json!(["manufacturing"])
        );
        assert_eq!(report["reviews"][0]["approved"], 1);
        assert_eq!(report["reviews"][1]["pending"], 1);

        project
            .apply(1, |board| {
                board.approval_quorums[0]
                    .approvals
                    .insert(DisciplineApproval {
                        discipline: "manufacturing".into(),
                        reviewer_id: "jo".into(),
                    });
                Ok(())
            })
            .unwrap();
        let complete = project.approval_quorum_report(2, "pilot").unwrap();
        assert_eq!(complete["satisfied"], true);
        assert_eq!(complete["pending_disciplines"], serde_json::json!([]));
    }

    #[test]
    fn approval_quorum_follows_undo_and_checkpoint_redo() {
        let (mut project, _) = approval_quorum_fixture();
        let before = project.approval_quorum_report(1, "pilot").unwrap();
        project
            .apply(1, |board| {
                board.approval_quorums[0]
                    .required
                    .insert("manufacturing".into(), 2);
                Ok(())
            })
            .unwrap();
        project.checkpoint(2, "new-quorum".into()).unwrap();
        let after = project.approval_quorum_report(2, "pilot").unwrap();
        assert_eq!(before["reviews"][1]["pending"], 1);
        assert_eq!(after["reviews"][1]["pending"], 2);

        project.undo(2).unwrap();
        let undone = project
            .approval_quorum_report(project.head(), "pilot")
            .unwrap();
        assert_eq!(undone["reviews"], before["reviews"]);
        assert_eq!(undone["pending_disciplines"], before["pending_disciplines"]);
        project.restore(project.head(), "new-quorum").unwrap();
        let redone = project
            .approval_quorum_report(project.head(), "pilot")
            .unwrap();
        assert_eq!(redone["reviews"], after["reviews"]);
        assert_eq!(redone["pending_disciplines"], after["pending_disciplines"]);
    }

    #[test]
    fn approval_quorum_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-approval-quorum-{}.etch",
            std::process::id()
        ));
        let (project, policy) = approval_quorum_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, APPROVAL_QUORUM_FORMAT);
        assert!(reopened.board(0).unwrap().approval_quorums.is_empty());
        assert_eq!(reopened.board(1).unwrap().approval_quorums, [policy]);
        fs::remove_file(path).unwrap();
    }

    fn conditional_approval_fixture() -> (Project, crate::model::ConditionalApproval) {
        use crate::model::{
            ApprovalQuorum, ConditionalApproval, DisciplineApproval, ReviewerAssignment,
        };
        use sha2::{Digest, Sha256};

        let mut project = Project::default();
        let source = project.board(0).unwrap();
        let bom = crate::fab::assembly::tables(source, crate::fab::Frame::new(source.outline)).bom;
        let record = ConditionalApproval {
            package_id: "pilot".into(),
            reviewer_id: "jo".into(),
            discipline: "purchasing".into(),
            approved_bom_sha256: format!("{:x}", Sha256::digest(bom.as_bytes())),
        };
        project
            .apply(0, |board| {
                board.reviewer_assignments.push(ReviewerAssignment {
                    package_id: "pilot".into(),
                    reviewer_id: "jo".into(),
                    disciplines: BTreeSet::from(["purchasing".into()]),
                });
                board.approval_quorums.push(ApprovalQuorum {
                    package_id: "pilot".into(),
                    required: BTreeMap::from([("purchasing".into(), 1)]),
                    approvals: BTreeSet::from([DisciplineApproval {
                        reviewer_id: "jo".into(),
                        discipline: "purchasing".into(),
                    }]),
                });
                board.conditional_approvals.push(record.clone());
                Ok(())
            })
            .unwrap();
        (project, record)
    }

    #[test]
    fn changed_assembly_bom_reopens_purchasing_review_and_quorum() {
        let (mut project, record) = conditional_approval_fixture();
        let approved = project.conditional_approval_report(1, "pilot").unwrap();
        assert_eq!(approved["current_bom_sha256"], record.approved_bom_sha256);
        assert_eq!(approved["checks"][0]["outcome"], "still_approved");
        assert_eq!(
            project.approval_quorum_report(1, "pilot").unwrap()["satisfied"],
            true
        );

        project
            .apply(1, |board| {
                let operation = serde_json::from_value(serde_json::json!({
                    "op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[5,5],"rotation":0,"side":"top",
                }))?;
                crate::model::edit(board, operation, crate::parts::get)
            })
            .unwrap();
        let reopened = project.conditional_approval_report(2, "pilot").unwrap();
        assert_eq!(reopened["checks"][0]["discipline"], "purchasing");
        assert_eq!(reopened["checks"][0]["outcome"], "reopened_bom_changed");
        assert_ne!(reopened["current_bom_sha256"], record.approved_bom_sha256);
        let quorum = project.approval_quorum_report(2, "pilot").unwrap();
        assert_eq!(quorum["satisfied"], false);
        assert_eq!(
            quorum["pending_disciplines"],
            serde_json::json!(["purchasing"])
        );
    }

    #[test]
    fn conditional_approval_comparison_swaps_old_and_new_checks() {
        let (mut project, _) = conditional_approval_fixture();
        project
            .apply(1, |board| {
                board.conditional_approvals[0].approved_bom_sha256 = "f".repeat(64);
                Ok(())
            })
            .unwrap();
        let forward = project
            .compare_conditional_approvals(1, 2, "pilot")
            .unwrap();
        let reverse = project
            .compare_conditional_approvals(2, 1, "pilot")
            .unwrap();
        assert_eq!(
            forward["old"]["current_bom_sha256"],
            forward["new"]["current_bom_sha256"]
        );
        assert_eq!(forward["old"]["checks"][0]["outcome"], "still_approved");
        assert_eq!(
            forward["new"]["checks"][0]["outcome"],
            "reopened_bom_changed"
        );
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_conditional_approval_names_the_missing_input() {
        let path = std::env::temp_dir().join(format!(
            "etchline-approval-incomplete-{}.etch",
            std::process::id()
        ));
        let (project, _) = conditional_approval_fixture();
        let original = serde_json::to_value(project).unwrap();
        for field in [
            "package_id",
            "reviewer_id",
            "discipline",
            "approved_bom_sha256",
        ] {
            let mut incomplete = original.clone();
            assert!(
                incomplete["revisions"][1]["board"]["conditional_approvals"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove(field)
                    .is_some()
            );
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn conditional_approval_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-conditional-approval-{}.etch",
            std::process::id()
        ));
        let (project, record) = conditional_approval_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CONDITIONAL_APPROVAL_FORMAT);
        assert!(reopened.board(0).unwrap().conditional_approvals.is_empty());
        assert_eq!(reopened.board(1).unwrap().conditional_approvals, [record]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_second_rejection_preserves_the_first_reason() {
        use crate::model::{RejectionVote, ReviewerAssignment};

        let mut project = Project::default();
        project
            .apply(0, |board| {
                board.reviewer_assignments.push(ReviewerAssignment {
                    package_id: "pilot".into(),
                    reviewer_id: "jo".into(),
                    disciplines: BTreeSet::from(["electrical".into()]),
                });
                Ok(())
            })
            .unwrap();
        let vote = |event: &str, reason: &str| RejectionVote {
            package_id: "pilot".into(),
            event_id: event.into(),
            reviewer_id: "jo".into(),
            discipline: "electrical".into(),
            vote_number: 0,
            reason: reason.into(),
        };
        let first = vote("electrical-1", "Check the reset polarity.");
        let second = vote("electrical-2", "Add a pull-up tolerance.");
        assert_eq!(project.record_rejection(1, first.clone()).unwrap(), 2);
        assert_eq!(project.record_rejection(2, second.clone()).unwrap(), 3);
        assert_eq!(project.record_rejection(3, second).unwrap(), 3);
        assert!(
            project
                .record_rejection(3, vote("electrical-1", "Overwrite the reason."))
                .is_err()
        );

        let history = project.rejection_history(3, "pilot").unwrap();
        assert_eq!(
            history
                .iter()
                .map(|vote| vote.vote_number)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(history[0].reason, first.reason);
        assert_eq!(history[1].reason, "Add a pull-up tolerance.");
        assert_eq!(project.rejection_history(2, "pilot").unwrap().len(), 1);
    }

    #[test]
    fn rejection_report_bytes_are_stable_across_independent_vote_order() {
        use crate::model::RejectionVote;

        let report = |reverse| {
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    let vote = |discipline: &str, event_id: &str, vote_number, reason: &str| {
                        RejectionVote {
                            package_id: "pilot".into(),
                            event_id: event_id.into(),
                            reviewer_id: "jo".into(),
                            discipline: discipline.into(),
                            vote_number,
                            reason: reason.into(),
                        }
                    };
                    board.rejection_votes = vec![
                        vote("electrical", "electrical-1", 1, "Check reset polarity."),
                        vote("manufacturing", "process-1", 1, "Review assembly order."),
                        vote("electrical", "electrical-2", 2, "Check resistor tolerance."),
                    ];
                    if reverse {
                        board.rejection_votes.reverse();
                    }
                    Ok(())
                })
                .unwrap();
            project.rejection_review_report(1, "pilot").unwrap()
        };
        let original = report(false);
        assert_eq!(
            serde_json::to_vec(&original).unwrap(),
            serde_json::to_vec(&report(true)).unwrap()
        );
        assert_eq!(
            original["findings"][0]["record"]["event_id"],
            "electrical-1"
        );
        assert_eq!(
            original["findings"][1]["record"]["event_id"],
            "electrical-2"
        );
        assert_eq!(original["findings"][2]["record"]["event_id"], "process-1");
    }

    #[test]
    fn rejection_history_survives_project_round_trip() {
        use crate::model::RejectionVote;

        let path = std::env::temp_dir().join(format!(
            "etchline-rejection-history-{}.etch",
            std::process::id()
        ));
        let mut project = Project::default();
        let record = RejectionVote {
            package_id: "pilot".into(),
            event_id: "review-1".into(),
            reviewer_id: "jo".into(),
            discipline: "electrical".into(),
            vote_number: 1,
            reason: "Confirm the reset polarity.".into(),
        };
        project
            .apply(0, |board| {
                board.rejection_votes.push(record.clone());
                Ok(())
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, REJECTION_HISTORY_FORMAT);
        assert!(reopened.board(0).unwrap().rejection_votes.is_empty());
        assert_eq!(reopened.board(1).unwrap().rejection_votes, [record]);
        fs::remove_file(path).unwrap();
    }

    fn approval_transfer_fixture() -> (Project, crate::model::ApprovalTransfer) {
        use crate::model::ApprovalTransfer;

        let (mut project, _) = conditional_approval_fixture();
        let transfer = ApprovalTransfer {
            transfer_id: "pilot-copy".into(),
            package_id: "pilot".into(),
            source_revision: 1,
            source_snapshot_sha256: snapshot_digest(project.board(1).unwrap()).unwrap(),
        };
        project
            .apply(1, |board| {
                board.approval_transfers.push(transfer.clone());
                Ok(())
            })
            .unwrap();
        (project, transfer)
    }

    #[test]
    fn copied_design_has_no_inherited_approval() {
        let (project, _) = approval_transfer_fixture();
        let copy = project.copy_for_approval_transfer(2, "pilot-copy").unwrap();
        assert_eq!(copy.head(), 0);
        assert_eq!(
            copy.approval_quorum_report(0, "pilot").unwrap()["satisfied"],
            false
        );
        assert_eq!(
            copy.approval_quorum_report(0, "pilot").unwrap()["pending_disciplines"],
            serde_json::json!(["purchasing"])
        );
        assert_eq!(
            copy.reviewer_assignments(0, "pilot").unwrap(),
            project.reviewer_assignments(1, "pilot").unwrap()
        );
        assert_eq!(
            copy.base_assembly_bom_digest(0).unwrap(),
            project.base_assembly_bom_digest(1).unwrap()
        );
        assert!(copy.board(0).unwrap().conditional_approvals.is_empty());
        assert_eq!(
            project.approval_quorum_report(1, "pilot").unwrap()["satisfied"],
            true
        );
    }

    #[test]
    fn approval_transfer_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-approval-transfer-{}.etch",
            std::process::id()
        ));
        let (project, record) = approval_transfer_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, APPROVAL_TRANSFER_FORMAT);
        assert!(reopened.board(1).unwrap().approval_transfers.is_empty());
        assert_eq!(reopened.board(2).unwrap().approval_transfers, [record]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn unbound_block_supply_port_is_visible_in_the_instance_report() {
        use serde_json::json;

        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"wrapper","name":"Wrapper",
                    "ports":[{"name":"INPUT","net":"feed","direction":"input"}]}),
                json!({"op":"define_sheet_template","id":"power","name":"Power",
                    "ports":[{"name":"VIN","net":"input","direction":"input","supply":true}]}),
                json!({"op":"set_sheet_template_children","id":"wrapper","children":[{"name":"stage","template":"power"}]}),
                json!({"op":"set_sheet_template_bindings","id":"wrapper",
                    "bindings":[{"child":"stage","port":"VIN","parent_net":"feed"}]}),
                json!({"op":"instantiate_sheet_template","path":"root/standalone","template":"power"}),
                json!({"op":"instantiate_sheet_template","path":"root/system","template":"wrapper"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        let unbound = project.block_port_report(1, "root/standalone").unwrap();
        assert_eq!(unbound["template_id"], "power");
        assert_eq!(unbound["ports"][0]["port"], "VIN");
        assert_eq!(unbound["ports"][0]["status"], "unbound_supply");
        assert!(unbound["ports"][0]["parent_net"].is_null());
        let bound = project.block_port_report(1, "root/system/stage").unwrap();
        assert_eq!(bound["ports"][0]["status"], "bound");
        assert_eq!(bound["ports"][0]["parent_net"], "feed");
    }

    #[test]
    fn reusable_block_supply_port_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-block-port-{}.etch", std::process::id()));
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"define_sheet_template","id":"power","name":"Power stage","ports":[
                        {"name":"VIN","net":"local-in","direction":"input","supply":true},
                        {"name":"EN","net":"enable","direction":"input"},
                    ],
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEMPLATE_SUPPLY_PORT_FORMAT);
        assert!(
            !reopened
                .board(0)
                .unwrap()
                .schematic
                .has_template_supply_ports()
        );
        let encoded = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        let owner = &encoded["schematic"]["templates"]["power"];
        assert_eq!(owner["name"], "Power stage");
        assert_eq!(owner["supply_ports"], serde_json::json!(["VIN"]));
        assert_eq!(owner["ports"]["VIN"]["net"], "local-in");
        assert_eq!(owner["ports"]["VIN"]["direction"], "input");
        assert_eq!(owner["ports"]["EN"]["net"], "enable");
        fs::remove_file(path).unwrap();
    }

    fn block_parameter_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                serde_json::json!({"op":"define_sheet_template","id":"divider","name":"Divider"}),
                serde_json::json!({"op":"set_sheet_template_parameters","id":"divider",
                    "parameters":{"resistance":{"unit":"ohm","default":10000}}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn resistor_parameter_default_is_reported_in_ohms() {
        let mut project = block_parameter_fixture();
        let report = project.block_parameter_report(1, "divider").unwrap();
        assert_eq!(report["template_id"], "divider");
        assert_eq!(
            report["parameters"]["resistance"],
            serde_json::json!({"unit":"ohm","default":10000})
        );
        assert!(project.block_parameter_report(0, "divider").is_err());
        let invalid = serde_json::from_value(serde_json::json!({
            "op":"set_sheet_template_parameters","id":"divider",
            "parameters":{"resistance":{"unit":"ohm","default":-1}},
        }))
        .unwrap();
        assert!(
            project
                .apply(1, |board| crate::model::edit(
                    board,
                    invalid,
                    crate::parts::get
                ))
                .is_err()
        );
        assert_eq!(project.head(), 1);
        assert_eq!(
            project.block_parameter_report(1, "divider").unwrap(),
            report
        );
    }

    #[test]
    fn block_parameter_defaults_follow_undo_and_checkpoint_redo() {
        let mut project = block_parameter_fixture();
        let original = project.block_parameter_report(1, "divider").unwrap();
        project
            .apply(1, |board| {
                let operation = serde_json::from_value(serde_json::json!({
                    "op":"set_sheet_template_parameters","id":"divider",
                    "parameters":{"resistance":{"unit":"ohm","default":22000}},
                }))?;
                crate::model::edit(board, operation, crate::parts::get)
            })
            .unwrap();
        project.checkpoint(2, "changed-default".into()).unwrap();
        let edited = project.block_parameter_report(2, "divider").unwrap();
        assert_eq!(edited["parameters"]["resistance"]["default"], 22000);
        project.undo(2).unwrap();
        let undone = project
            .block_parameter_report(project.head(), "divider")
            .unwrap();
        assert_eq!(undone["parameters"], original["parameters"]);
        project.restore(project.head(), "changed-default").unwrap();
        let redone = project
            .block_parameter_report(project.head(), "divider")
            .unwrap();
        assert_eq!(redone["parameters"], edited["parameters"]);
    }

    #[test]
    fn block_parameter_declarations_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-block-parameter-{}.etch",
            std::process::id()
        ));
        let project = block_parameter_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEMPLATE_PARAMETER_FORMAT);
        assert!(
            !reopened
                .board(0)
                .unwrap()
                .schematic
                .has_template_parameters()
        );
        let stored = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            stored["schematic"]["templates"]["divider"]["parameters"]["resistance"],
            serde_json::json!({"unit":"ohm","default":10000})
        );
        fs::remove_file(path).unwrap();
    }

    fn nested_block_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"cell","name":"Cell"}),
                json!({"op":"define_sheet_template","id":"wrapper","name":"Wrapper"}),
                json!({"op":"set_sheet_template_symbols","id":"cell","symbols":[
                    {"local_ref":"R1","part":"R-0805","library_revision":1}
                ]}),
                json!({"op":"set_sheet_template_children","id":"wrapper",
                    "children":[{"name":"stage","template":"cell"}]}),
                json!({"op":"instantiate_sheet_template","path":"root/A","template":"wrapper"}),
                json!({"op":"instantiate_sheet_template","path":"root/B","template":"wrapper"}),
                json!({"op":"set_nested_block_selection","id":"resistors","paths":["root/A/stage","root/B/stage"]}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn two_nested_instances_resolve_distinct_resistor_references() {
        let project = nested_block_fixture();
        let report = project.nested_block_report(1, "resistors").unwrap();
        let first = &report["instances"][0];
        let second = &report["instances"][1];
        assert_eq!(first["path"], "root/A/stage");
        assert_eq!(second["path"], "root/B/stage");
        assert_eq!(first["symbols"][0]["local_ref"], "R1");
        assert_eq!(second["symbols"][0]["local_ref"], "R1");
        assert_ne!(
            first["symbols"][0]["reference"],
            second["symbols"][0]["reference"]
        );
        assert_eq!(
            first["symbols"][0]["reference"],
            project
                .board(1)
                .unwrap()
                .schematic
                .template_reference("root/A/stage", "R1")
                .unwrap()
        );
        assert_eq!(
            second["symbols"][0]["reference"],
            project
                .board(1)
                .unwrap()
                .schematic
                .template_reference("root/B/stage", "R1")
                .unwrap()
        );
    }

    #[test]
    fn nested_block_report_comparison_swaps_old_and_new_paths() {
        let mut project = nested_block_fixture();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_nested_block_selection","id":"resistors","paths":["root/B/stage"],
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_nested_block_reports(1, 2, "resistors")
            .unwrap();
        let backward = project
            .compare_nested_block_reports(2, 1, "resistors")
            .unwrap();
        assert_eq!(forward["old"]["instances"].as_array().unwrap().len(), 2);
        assert_eq!(forward["new"]["instances"].as_array().unwrap().len(), 1);
        assert_eq!(forward["new"]["instances"][0]["path"], "root/B/stage");
        assert_eq!(forward["old"], backward["new"]);
        assert_eq!(forward["new"], backward["old"]);
    }

    #[test]
    fn incomplete_nested_block_selection_names_the_missing_paths() {
        let path = std::env::temp_dir().join(format!(
            "etchline-nested-incomplete-{}.etch",
            std::process::id()
        ));
        let project = nested_block_fixture();
        let mut stored = serde_json::to_value(project).unwrap();
        assert!(
            stored["revisions"][1]["board"]["schematic"]["nested_block_selections"]["resistors"]
                .as_object_mut()
                .unwrap()
                .remove("paths")
                .is_some()
        );
        fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
        let error = Project::read(&path).unwrap_err().to_string();
        assert!(error.contains("missing field `paths`"), "{error}");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn nested_block_selection_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-nested-block-{}.etch", std::process::id()));
        let project = nested_block_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, NESTED_BLOCK_SELECTION_FORMAT);
        assert!(
            !reopened
                .board(0)
                .unwrap()
                .schematic
                .has_nested_block_selections()
        );
        let board = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            board["schematic"]["nested_block_selections"]["resistors"],
            serde_json::json!({
                "paths":["root/A/stage","root/B/stage"],
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn block_isolation_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"cell","name":"Cell","ports":[
                    {"name":"VIN","net":"input","direction":"input"}
                ]}),
                json!({"op":"set_sheet_template_nets","id":"cell","nets":["sense"]}),
                json!({"op":"define_sheet_template","id":"wrapper","name":"Wrapper","ports":[
                    {"name":"SUPPLY","net":"feed","direction":"input"}
                ]}),
                json!({"op":"set_sheet_template_children","id":"wrapper","children":[
                    {"name":"a","template":"cell"},{"name":"b","template":"cell"}
                ]}),
                json!({"op":"set_sheet_template_bindings","id":"wrapper","bindings":[
                    {"child":"a","port":"VIN","parent_net":"feed"},
                    {"child":"b","port":"VIN","parent_net":"feed"}
                ]}),
                json!({"op":"instantiate_sheet_template","path":"root/pair","template":"wrapper"}),
                json!({"op":"set_block_isolation","id":"pair-check","policy":{
                    "first":"root/pair/a","second":"root/pair/b","shared_ports":["VIN"]
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn reusable_block_copies_share_only_declared_ports() {
        let mut project = block_isolation_fixture();
        let report = project.block_isolation_report(1, "pair-check").unwrap();
        assert_eq!(report["only_declared_ports_shared"], true);
        assert_eq!(report["findings"].as_array().unwrap().len(), 1);
        assert_eq!(
            report["findings"][0]["first_nets"],
            serde_json::json!(["input"])
        );
        assert_eq!(
            report["findings"][0]["second_nets"],
            serde_json::json!(["input"])
        );
        assert_eq!(report["findings"][0]["outcome"], "declared_ports_shared");
        assert_eq!(
            report["isolated_nets"],
            serde_json::json!(["root/pair/a/sense", "root/pair/b/sense"])
        );

        project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_block_isolation","id":"pair-check","policy":{
                        "first":"root/pair/a","second":"root/pair/b","shared_ports":[]
                    },
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let undeclared = project.block_isolation_report(2, "pair-check").unwrap();
        assert_eq!(undeclared["only_declared_ports_shared"], false);
        assert_eq!(
            undeclared["findings"][0]["outcome"],
            "unexpected_shared_net"
        );
    }

    #[test]
    fn block_isolation_report_bytes_ignore_policy_input_order() {
        let render =
            |reversed| {
                let mut project = block_isolation_fixture();
                project.apply(1, |board| {
                let mut policies = [("allow-input", vec!["VIN"]), ("strict", Vec::new())];
                if reversed {
                    policies.reverse();
                }
                for (id, ports) in policies {
                    let input = serde_json::json!({
                        "op":"set_block_isolation","id":id,"policy":{
                            "first":"root/pair/a","second":"root/pair/b","shared_ports":ports
                        },
                    });
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
                project.block_isolation_review(2).unwrap()
            };
        let normal = render(false);
        assert_eq!(
            serde_json::to_vec(&normal).unwrap(),
            serde_json::to_vec(&render(true)).unwrap()
        );
        assert_eq!(normal["policies"][0]["policy_id"], "allow-input");
        assert_eq!(normal["policies"][0]["only_declared_ports_shared"], true);
        assert_eq!(normal["policies"][2]["policy_id"], "strict");
        assert_eq!(normal["policies"][2]["only_declared_ports_shared"], false);
    }

    #[test]
    fn block_isolation_policy_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-block-isolation-{}.etch",
            std::process::id()
        ));
        let project = block_isolation_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BLOCK_ISOLATION_POLICY_FORMAT);
        assert!(
            !reopened
                .board(0)
                .unwrap()
                .schematic
                .has_block_isolation_policies()
        );
        let stored = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            stored["schematic"]["block_isolation_policies"]["pair-check"],
            serde_json::json!({
                "first":"root/pair/a","second":"root/pair/b","shared_ports":["VIN"],
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn block_port_migration_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"define_sheet_template","id":"host","name":"Host","ports":[
                    {"name":"FEED","net":"power","direction":"input"}]}),
                json!({"op":"define_sheet_template","id":"cell-v1","name":"Cell v1","ports":[
                    {"name":"VIN","net":"old-input","direction":"input"}]}),
                json!({"op":"define_sheet_template","id":"cell-v2","name":"Cell v2","ports":[
                    {"name":"VCC","net":"new-input","direction":"input"}]}),
                json!({"op":"set_sheet_template_children","id":"host","children":[{"name":"stage","template":"cell-v1"}]}),
                json!({"op":"set_sheet_template_bindings","id":"host","bindings":[{"child":"stage","port":"VIN","parent_net":"power"}]}),
                json!({"op":"instantiate_sheet_template","path":"root/assembly","template":"host"}),
                json!({"op":"set_block_port_migration","id":"power-upgrade","migration":{
                    "parent_template":"host","child":"stage","source_template":"cell-v1","target_template":"cell-v2",
                    "port_map":{"VIN":"VCC"}
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn renamed_block_input_keeps_the_existing_parent_connection() {
        use serde_json::json;
        let mut project = block_port_migration_fixture();
        let old = project.block_port_report(1, "root/assembly/stage").unwrap();
        assert_eq!(old["ports"][0]["port"], "VIN");
        assert_eq!(old["ports"][0]["parent_net"], "power");
        project
            .apply(1, |board| {
                let input = serde_json::from_value(
                    json!({"op":"apply_block_port_migration","id":"power-upgrade"}),
                )?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let new = project.block_port_report(2, "root/assembly/stage").unwrap();
        assert_eq!(new["ports"][0]["port"], "VCC");
        assert_eq!(new["ports"][0]["parent_net"], old["ports"][0]["parent_net"]);
        assert_eq!(
            new["ports"][0]["resolved_net"],
            old["ports"][0]["resolved_net"]
        );
        assert_eq!(
            project
                .block_port_migration_report(2, "power-upgrade")
                .unwrap()["outcome"],
            "target_selected"
        );
    }

    #[test]
    fn block_port_migration_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-port-migration-{}.etch",
            std::process::id()
        ));
        let project = block_port_migration_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BLOCK_PORT_MIGRATION_FORMAT);
        let data = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["block_port_migrations"]["power-upgrade"],
            serde_json::json!({
                "parent_template":"host","child":"stage","source_template":"cell-v1","target_template":"cell-v2",
                "port_map":{"VIN":"VCC"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn parameter_migration_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"define_sheet_template","id":"cell-v1","name":"Cell v1"}),
                    json!({"op":"define_sheet_template","id":"cell-v2","name":"Cell v2"}),
                    json!({"op":"set_sheet_template_parameters","id":"cell-v1","parameters":{
                        "legacy_trim":{"unit":"ohm","default":100},
                        "resistance":{"unit":"ohm","default":10000}
                    }}),
                    json!({"op":"set_sheet_template_parameters","id":"cell-v2","parameters":{
                        "input_resistance":{"unit":"ohm","default":22000}
                    }}),
                    json!({"op":"set_block_parameter_migration","id":"param-upgrade","migration":{
                        "source_template":"cell-v1","target_template":"cell-v2",
                        "renames":{"resistance":"input_resistance"},
                        "overrides":{"resistance":15000,"legacy_trim":125}
                    }}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn obsolete_parameter_override_is_retained_for_review() {
        let project = parameter_migration_fixture();
        let report = project
            .block_parameter_migration_report(1, "param-upgrade")
            .unwrap();
        assert_eq!(report["ready"], false);
        assert_eq!(
            report["proposed_overrides"],
            serde_json::json!({"input_resistance":15000})
        );
        assert_eq!(report["findings"][0]["source_parameter"], "legacy_trim");
        assert_eq!(report["findings"][0]["value"], 125);
        assert_eq!(report["findings"][0]["outcome"], "requires_review");
        assert_eq!(report["findings"][0]["reason"], "obsolete_override");
        assert_eq!(report["findings"][1]["outcome"], "carried_forward");
    }

    #[test]
    fn parameter_migration_inputs_follow_undo_and_checkpoint_redo() {
        let mut project = parameter_migration_fixture();
        let before = project
            .block_parameter_migration_report(1, "param-upgrade")
            .unwrap();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_block_parameter_migration","id":"param-upgrade","migration":{
                        "source_template":"cell-v1","target_template":"cell-v2",
                        "renames":{"resistance":"input_resistance"},"overrides":{"resistance":18000}
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let after = project
            .block_parameter_migration_report(2, "param-upgrade")
            .unwrap();
        assert_eq!(before["ready"], false);
        assert_eq!(after["ready"], true);
        project.checkpoint(2, "reviewed-overrides".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .block_parameter_migration_report(project.head(), "param-upgrade")
            .unwrap();
        assert_eq!(undone["findings"], before["findings"]);
        assert_eq!(undone["proposed_overrides"], before["proposed_overrides"]);
        project
            .restore(project.head(), "reviewed-overrides")
            .unwrap();
        let redone = project
            .block_parameter_migration_report(project.head(), "param-upgrade")
            .unwrap();
        assert_eq!(redone["findings"], after["findings"]);
        assert_eq!(redone["proposed_overrides"], after["proposed_overrides"]);
    }

    #[test]
    fn block_parameter_migration_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-parameter-migration-{}.etch",
            std::process::id()
        ));
        let project = parameter_migration_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BLOCK_PARAMETER_MIGRATION_FORMAT);
        let data = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["block_parameter_migrations"]["param-upgrade"],
            serde_json::json!({
                "source_template":"cell-v1","target_template":"cell-v2",
                "renames":{"resistance":"input_resistance"},"overrides":{"resistance":15000,"legacy_trim":125},
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn block_instance_exception_fixture() -> Project {
        use serde_json::json;
        let mut project = block_port_migration_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_sheet_template_symbols","id":"cell-v1","symbols":[{"local_ref":"C1","part":"C-0805","library_revision":1}]}),
                json!({"op":"set_sheet_template_symbols","id":"cell-v2","symbols":[{"local_ref":"C1","part":"C-0805","library_revision":1}]}),
                json!({"op":"instantiate_sheet_template","path":"root/second","template":"host"}),
                json!({"op":"set_block_instance_exception","id":"local-cap","exception":{
                    "instance":"root/assembly/stage","local_ref":"C1","value":"220 nF"
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn instance_capacitor_value_survives_port_upgrade_without_affecting_other_copies() {
        use serde_json::json;
        let mut project = block_instance_exception_fixture();
        let original = project
            .block_instance_exception_report(2, "local-cap")
            .unwrap();
        assert_eq!(original["template_id"], "cell-v1");
        project.apply(2, |board| {
            for operation in [
                json!({"op":"apply_block_port_migration","id":"power-upgrade"}),
                json!({"op":"set_nested_block_selection","id":"capacitors","paths":["root/assembly/stage","root/second/stage"]}),
            ] {
                crate::model::edit(board, serde_json::from_value(operation)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        let changed = project
            .block_instance_exception_report(3, "local-cap")
            .unwrap();
        assert_eq!(changed["template_id"], "cell-v2");
        assert_eq!(changed["effective_value"], "220 nF");
        assert_eq!(changed["outcome"], "preserved");
        assert_eq!(changed["reference"], original["reference"]);
        let instances = project.nested_block_report(3, "capacitors").unwrap();
        assert_eq!(
            instances["instances"][0]["symbols"][0]["value_override"],
            "220 nF"
        );
        assert!(instances["instances"][1]["symbols"][0]["value_override"].is_null());
    }

    #[test]
    fn instance_exception_comparison_swaps_the_old_and_new_values() {
        let mut project = block_instance_exception_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_block_instance_exception","id":"local-cap","exception":{
                        "instance":"root/assembly/stage","local_ref":"C1","value":"330 nF"
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_block_instance_exceptions(2, 3, "local-cap")
            .unwrap();
        let backward = project
            .compare_block_instance_exceptions(3, 2, "local-cap")
            .unwrap();
        assert_eq!(forward["old"]["effective_value"], "220 nF");
        assert_eq!(forward["new"]["effective_value"], "330 nF");
        assert_eq!(forward["old"]["reference"], forward["new"]["reference"]);
        assert_eq!(forward["old"], backward["new"]);
        assert_eq!(forward["new"], backward["old"]);
    }

    #[test]
    fn incomplete_block_instance_exception_names_the_missing_field() {
        let path = std::env::temp_dir().join(format!(
            "etchline-exception-incomplete-{}.etch",
            std::process::id()
        ));
        let project = block_instance_exception_fixture();
        let original = serde_json::to_value(project).unwrap();
        for field in ["instance", "local_ref", "value"] {
            let mut stored = original.clone();
            assert!(stored["revisions"][2]["board"]["schematic"]["block_instance_exceptions"]["local-cap"]
                .as_object_mut().unwrap().remove(field).is_some());
            fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
            let error = Project::read(&path).unwrap_err().to_string();
            assert!(
                error.contains(&format!("missing field `{field}`")),
                "{error}"
            );
        }
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn block_instance_exception_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-instance-exception-{}.etch",
            std::process::id()
        ));
        let project = block_instance_exception_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BLOCK_INSTANCE_EXCEPTION_FORMAT);
        let data = serde_json::to_value(reopened.board(2).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["block_instance_exceptions"]["local-cap"],
            serde_json::json!({
                "instance":"root/assembly/stage","local_ref":"C1","value":"220 nF",
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn nested_upgrade_plan_fixture() -> Project {
        use serde_json::json;
        let mut project = block_port_migration_fixture();
        project
            .apply(1, |board| {
                for input in [
                    json!({"op":"define_sheet_template","id":"host-v2","name":"Host v2","ports":[
                    {"name":"FEED","net":"power","direction":"input"}]}),
                    json!({"op":"set_sheet_template_children","id":"host-v2","children":[
                    {"name":"stage","template":"cell-v2"}]}),
                    json!({"op":"set_nested_upgrade_plan","id":"host-upgrade","targets":{
                        "root/assembly":"host-v2","root/assembly/stage":"cell-v2"
                    }}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn nested_upgrade_orders_a_child_before_its_parent() {
        let project = nested_upgrade_plan_fixture();
        let report = project.nested_upgrade_report(2, "host-upgrade").unwrap();
        assert_eq!(report["steps"][0]["position"], 1);
        assert_eq!(report["steps"][0]["path"], "root/assembly/stage");
        assert_eq!(report["steps"][0]["target_template"], "cell-v2");
        assert_eq!(report["steps"][1]["position"], 2);
        assert_eq!(report["steps"][1]["path"], "root/assembly");
        assert_eq!(
            report["steps"][1]["prerequisites"],
            serde_json::json!(["root/assembly/stage"])
        );
        assert_eq!(report["steps"][1]["target_template"], "host-v2");
    }

    #[test]
    fn nested_upgrade_review_is_stable_across_independent_plan_order() {
        let render = |reverse| {
            let mut project = nested_upgrade_plan_fixture();
            project
                .apply(2, |board| {
                    let mut plans = [
                        ("child-only", "root/assembly/stage", "cell-v2"),
                        ("parent-only", "root/assembly", "host-v2"),
                    ];
                    if reverse {
                        plans.reverse();
                    }
                    for (id, path, template) in plans {
                        let targets = BTreeMap::from([(path, template)]);
                        let operation = serde_json::from_value(serde_json::json!({
                            "op":"set_nested_upgrade_plan","id":id,"targets":targets,
                        }))?;
                        crate::model::edit(board, operation, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.nested_upgrade_review(3).unwrap()
        };
        let forward = render(false);
        assert_eq!(
            serde_json::to_vec(&forward).unwrap(),
            serde_json::to_vec(&render(true)).unwrap()
        );
        assert_eq!(forward["plans"][0]["plan_id"], "child-only");
        assert_eq!(
            forward["plans"][1]["steps"][0]["path"],
            "root/assembly/stage"
        );
        assert_eq!(forward["plans"][2]["plan_id"], "parent-only");
    }

    #[test]
    fn nested_block_upgrade_plan_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-nested-upgrade-{}.etch",
            std::process::id()
        ));
        let project = nested_upgrade_plan_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, NESTED_UPGRADE_PLAN_FORMAT);
        let data = serde_json::to_value(reopened.board(2).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["nested_upgrade_plans"]["host-upgrade"],
            serde_json::json!({
                "targets":{"root/assembly":"host-v2","root/assembly/stage":"cell-v2"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn block_upgrade_batch_fixture() -> Project {
        use serde_json::json;
        let mut project = block_port_migration_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_sheet_template_children","id":"host","children":[
                    {"name":"stage","template":"cell-v1"},{"name":"backup","template":"cell-v1"},{"name":"spare","template":"cell-v1"}
                ]}),
                json!({"op":"set_sheet_template_bindings","id":"host","bindings":[
                    {"child":"stage","port":"VIN","parent_net":"power"},
                    {"child":"backup","port":"VIN","parent_net":"power"},
                    {"child":"spare","port":"VIN","parent_net":"power"}
                ]}),
                json!({"op":"set_block_port_migration","id":"backup-upgrade","migration":{
                    "parent_template":"host","child":"backup","source_template":"cell-v1","target_template":"cell-v2",
                    "port_map":{"VIN":"VCC"}
                }}),
                json!({"op":"set_block_port_migration","id":"spare-upgrade","migration":{
                    "parent_template":"host","child":"spare","source_template":"cell-v1","target_template":"cell-v2",
                    "port_map":{}
                }}),
                json!({"op":"set_block_upgrade_batch","id":"upgrade-all",
                    "migrations":["power-upgrade","backup-upgrade","spare-upgrade"]}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn failed_third_upgrade_preserves_every_original_child() {
        use serde_json::json;
        let mut project = block_upgrade_batch_fixture();
        let before = project.board(2).unwrap().clone();
        let report = project
            .block_upgrade_batch_report(2, "upgrade-all")
            .unwrap();
        assert_eq!(report["outcome"], "rolled_back");
        assert_eq!(
            report["prepared_on_copy"],
            json!(["power-upgrade", "backup-upgrade"])
        );
        assert_eq!(report["failed_migration"], "spare-upgrade");
        assert_eq!(report["persisted"], false);
        let input = || {
            serde_json::from_value(json!({"op":"apply_block_upgrade_batch","id":"upgrade-all"}))
                .unwrap()
        };

        let mut raw = before.clone();
        assert!(crate::model::edit(&mut raw, input(), crate::parts::get).is_err());
        assert_eq!(raw, before);
        let failed = project
            .apply(2, |board| {
                crate::model::edit(board, input(), crate::parts::get)
            })
            .unwrap_err();
        assert!(failed.to_string().contains("spare-upgrade"));
        assert_eq!(project.head(), 2);
        assert_eq!(project.board(2).unwrap(), &before);
        for child in ["stage", "backup", "spare"] {
            assert_eq!(
                project
                    .block_port_report(2, &format!("root/assembly/{child}"))
                    .unwrap()["template_id"],
                "cell-v1"
            );
        }
    }

    #[test]
    fn block_upgrade_batch_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-block-upgrade-batch-{}.etch",
            std::process::id()
        ));
        let project = block_upgrade_batch_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BLOCK_UPGRADE_BATCH_FORMAT);
        let data = serde_json::to_value(reopened.board(2).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["block_upgrade_batches"]["upgrade-all"],
            serde_json::json!({
                "migrations":["power-upgrade","backup-upgrade","spare-upgrade"],
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn bus_range_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let operation = serde_json::from_value(serde_json::json!({
                    "op":"define_bus_range","id":"data","prefix":"D","first":7,"last":0,
                }))?;
                crate::model::edit(board, operation, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn descending_bus_range_keeps_d7_through_d0_in_order() {
        use serde_json::json;
        let mut project = bus_range_fixture();
        let report = project.bus_range_report(1, "data").unwrap();
        assert_eq!(report["direction"], "descending");
        assert_eq!(report["indices"], json!([7, 6, 5, 4, 3, 2, 1, 0]));
        assert_eq!(
            report["members"],
            json!(["D7", "D6", "D5", "D4", "D3", "D2", "D1", "D0"])
        );

        project.apply(1, |board| {
            let edit = serde_json::from_value(json!({"op":"define_bus_range","id":"data","prefix":"D","first":65534,"last":65535}))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let edge = project.bus_range_report(2, "data").unwrap();
        assert_eq!(edge["direction"], "ascending");
        assert_eq!(edge["members"], json!(["D65534", "D65535"]));
    }

    #[test]
    fn descending_bus_range_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-bus-range-{}.etch", std::process::id()));
        let project = bus_range_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BUS_RANGE_FORMAT);
        assert!(!reopened.board(0).unwrap().schematic.has_bus_ranges());
        let data = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["bus_ranges"]["data"],
            serde_json::json!({
                "prefix":"D","first":7,"last":0,
            })
        );
        fs::remove_file(path).unwrap();
    }

    fn sparse_bus_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                serde_json::json!({"op":"define_bus_range","id":"status","prefix":"S","first":0,"last":3}),
                serde_json::json!({"op":"set_sparse_bus_members","id":"status","members":{"0":"ready","3":"fault"}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn sparse_bus_members_follow_undo_and_checkpoint_redo() {
        use serde_json::json;

        let mut project = sparse_bus_fixture();
        let before = project.sparse_bus_report(1, "status").unwrap();
        let edit = serde_json::from_value(json!({
            "op": "set_sparse_bus_members",
            "id": "status",
            "members": {"0": "ready", "2": "busy", "3": "fault"},
        }))
        .unwrap();
        project
            .apply(1, |board| {
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let after = project.sparse_bus_report(2, "status").unwrap();
        assert_eq!(before["holes"], json!([1, 2]));
        assert_eq!(after["holes"], json!([1]));
        assert_eq!(after["members"], json!(["ready", null, "busy", "fault"]));
        project.checkpoint(2, "bus-reviewed".into()).unwrap();

        project.undo(2).unwrap();
        let undone = project.sparse_bus_report(project.head(), "status").unwrap();
        assert_eq!(undone["revision"], project.head());
        for field in ["bus_id", "indices", "members", "holes"] {
            assert_eq!(undone[field], before[field], "undo changed {field}");
        }

        project.restore(project.head(), "bus-reviewed").unwrap();
        let restored = project.sparse_bus_report(project.head(), "status").unwrap();
        assert_eq!(restored["revision"], project.head());
        for field in ["bus_id", "indices", "members", "holes"] {
            assert_eq!(restored[field], after[field], "restore changed {field}");
        }
    }

    #[test]
    fn sparse_bus_bits_zero_and_three_leave_two_holes() {
        use serde_json::json;
        let mut project = sparse_bus_fixture();
        let report = project.sparse_bus_report(1, "status").unwrap();
        assert_eq!(report["indices"], json!([0, 1, 2, 3]));
        assert_eq!(report["members"], json!(["ready", null, null, "fault"]));
        assert_eq!(report["holes"], json!([1, 2]));

        let invalid = serde_json::from_value(
            json!({"op":"define_bus_range","id":"status","prefix":"S","first":1,"last":3}),
        )
        .unwrap();
        assert!(
            project
                .apply(1, |board| crate::model::edit(
                    board,
                    invalid,
                    crate::parts::get
                ))
                .is_err()
        );
        assert_eq!(project.head(), 1);
        assert_eq!(
            project.sparse_bus_report(project.head(), "status").unwrap(),
            report
        );
    }

    fn bus_concatenation_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"define_bus_range","id":"high","prefix":"H","first":3,"last":0}),
                    json!({"op":"define_bus_range","id":"low","prefix":"L","first":0,"last":3}),
                    json!({"op":"define_bus_concatenation","id":"word","sources":["high","low"]}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn bus_concatenation_expands_nibbles_in_authored_order() {
        use serde_json::json;
        let mut project = bus_concatenation_fixture();
        let report = project.bus_concatenation_report(1, "word").unwrap();
        assert_eq!(
            report,
            json!({
                "revision":1,"concatenation_id":"word","sources":["high","low"],"width":8,
                "members":["H3","H2","H1","H0","L0","L1","L2","L3"],
            })
        );

        project
            .apply(1, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_sparse_bus_members","id":"low","members":{"3":"last"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let sparse = project.bus_concatenation_report(2, "word").unwrap();
        assert_eq!(sparse["width"], 8);
        assert_eq!(
            sparse["members"],
            json!(["H3", "H2", "H1", "H0", null, null, null, "last"])
        );
    }

    #[test]
    fn bus_concatenation_comparison_swaps_sources_and_members() {
        use serde_json::json;
        let mut project = bus_concatenation_fixture();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"define_bus_concatenation","id":"word","sources":["low","high"],
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let forward = project.compare_bus_concatenation(1, 2, "word").unwrap();
        let reverse = project.compare_bus_concatenation(2, 1, "word").unwrap();
        assert_eq!(forward["old"]["sources"], json!(["high", "low"]));
        assert_eq!(forward["new"]["sources"], json!(["low", "high"]));
        assert_eq!(
            forward["new"]["members"],
            json!(["L0", "L1", "L2", "L3", "H3", "H2", "H1", "H0"])
        );
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_bus_concatenation_leaves_no_report() {
        use serde_json::json;
        let mut project = bus_concatenation_fixture();
        let before = project.bus_concatenation_report(1, "word").unwrap();
        let err = project
            .apply(1, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"define_bus_concatenation","id":"incomplete",
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap_err();
        assert!(err.to_string().contains("missing field `sources`"), "{err}");
        assert_eq!(project.head(), 1);
        assert!(
            project
                .bus_concatenation_report(project.head(), "incomplete")
                .is_err()
        );
        assert_eq!(
            project
                .bus_concatenation_report(project.head(), "word")
                .unwrap(),
            before
        );
    }

    fn bus_slice_fixture() -> Project {
        use serde_json::json;

        let mut project = bus_range_fixture();
        project.apply(1, |board| {
            let edit = serde_json::from_value(json!({
                "op":"define_bus_slice_connection","id":"header","slice":{
                    "source":"data","first":7,"last":4,"destinations":["J3","J2","J1","J0","Jextra"]
                },
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn four_bit_bus_slice_rejects_five_destinations() {
        use serde_json::json;
        let mut project = bus_slice_fixture();
        let report = project.bus_slice_connection_report(2, "header").unwrap();
        assert_eq!(report["outcome"], "rejected");
        assert_eq!(report["source_width"], 4);
        assert_eq!(report["destination_count"], 5);
        assert_eq!(report["finding"]["code"], "bus_slice_width_mismatch");
        assert!(report.get("connections").is_none());

        project
            .apply(2, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"define_bus_slice_connection","id":"header","slice":{
                        "source":"data","first":7,"last":4,"destinations":["J3","J2","J1","J0"],
                    },
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let matched = project.bus_slice_connection_report(3, "header").unwrap();
        assert_eq!(matched["outcome"], "matched");
        assert_eq!(
            matched["connections"],
            json!([
                {"index":7,"member":"D7","destination":"J3"},
                {"index":6,"member":"D6","destination":"J2"},
                {"index":5,"member":"D5","destination":"J1"},
                {"index":4,"member":"D4","destination":"J0"},
            ])
        );
    }

    #[test]
    fn bus_slice_review_bytes_are_stable_when_records_are_reversed() {
        fn report(ids: [&str; 2]) -> serde_json::Value {
            use serde_json::json;

            let mut project = bus_range_fixture();
            project.apply(1, |board| {
                for id in ids {
                    let edit = serde_json::from_value(json!({
                        "op":"define_bus_slice_connection","id":id,"slice":{
                            "source":"data","first":7,"last":6,"destinations":[if id == "analog" {"A"} else {"D"}]
                        },
                    }))?;
                    crate::model::edit(board, edit, crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
            project.bus_slice_connection_review(2).unwrap()
        }
        let first = report(["analog", "digital"]);
        let second = report(["digital", "analog"]);
        assert_eq!(first["connections"][0]["connection_id"], "analog");
        assert_eq!(first["connections"][1]["connection_id"], "digital");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn bus_bit_alias_fixture() -> Project {
        use serde_json::json;

        let mut project = bus_range_fixture();
        project
            .apply(1, |board| {
                for id in ["strobe", "sample"] {
                    let edit = serde_json::from_value(json!({
                        "op":"define_bus_bit_alias","id":id,"target":{"range":"data","index":7},
                    }))?;
                    crate::model::edit(board, edit, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn two_bus_aliases_resolve_to_one_physical_bit() {
        use serde_json::json;
        let mut project = bus_bit_alias_fixture();
        let report = project.bus_bit_alias_report(2).unwrap();
        assert_eq!(
            report,
            json!({
                "revision":2,"bits":[{
                    "range":"data","index":7,"member":"D7","aliases":["sample","strobe"],"outcome":"resolved",
                }],
            })
        );
        project
            .apply(2, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_sparse_bus_members","id":"data","members":{"6":"other"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let sparse = project.bus_bit_alias_report(3).unwrap();
        assert!(sparse["bits"][0]["member"].is_null());
        assert_eq!(sparse["bits"][0]["outcome"], "unpopulated");
        assert_eq!(sparse["bits"][0]["aliases"], report["bits"][0]["aliases"]);
    }

    fn pin_bank_voltage_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_pin_bank_voltage","device":"FPGA1","bank":"BANK0",
                    "voltage":{"supply_mv":1800,"requests_mv":{"A3":3300,"B7":1800}},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn pin_bank_flags_a_3300_mv_signal_on_an_1800_mv_supply() {
        let project = pin_bank_voltage_fixture();
        let report = project
            .pin_bank_voltage_report(1, "FPGA1", "BANK0")
            .unwrap();
        assert_eq!(report["supply_mv"], 1800);
        assert_eq!(report["outcome"], "voltage_mismatch");
        assert_eq!(
            report["pins"],
            serde_json::json!([
                {"pin":"A3","requested_mv":3300,"outcome":"voltage_mismatch"},
                {"pin":"B7","requested_mv":1800,"outcome":"matches_supply"},
            ])
        );
        assert!(
            project
                .pin_bank_voltage_report(1, "FPGA2", "BANK0")
                .is_err()
        );
        assert!(
            project
                .pin_bank_voltage_report(0, "FPGA1", "BANK0")
                .is_err()
        );
    }

    fn configuration_pin_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_configuration_pin","device":"FPGA1","pin":"A3",
                    "reservation":{"reserved_for":"boot","requested_use":"gpio"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn boot_pin_cannot_be_used_as_ordinary_gpio() {
        use serde_json::json;
        let mut project = configuration_pin_fixture();
        let rejected = project.configuration_pin_report(1, "FPGA1", "A3").unwrap();
        assert_eq!(
            rejected,
            json!({
                "revision":1,"device":"FPGA1","pin":"A3",
                "reservation":{"reserved_for":"boot","requested_use":"gpio"},"outcome":"reserved_pin",
            })
        );
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_configuration_pin","device":"FPGA1","pin":"A3",
                    "reservation":{"reserved_for":"boot","requested_use":"configuration"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let accepted = project.configuration_pin_report(2, "FPGA1", "A3").unwrap();
        assert_eq!(accepted["outcome"], "configuration_use");
        assert_eq!(accepted["reservation"]["reserved_for"], "boot");
    }

    #[test]
    fn configuration_pin_report_follows_undo_and_checkpoint_redo() {
        let mut project = configuration_pin_fixture();
        let before = project.configuration_pin_report(1, "FPGA1", "A3").unwrap();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_configuration_pin","device":"FPGA1","pin":"A3",
                    "reservation":{"reserved_for":"boot","requested_use":"configuration"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let after = project.configuration_pin_report(2, "FPGA1", "A3").unwrap();
        assert_eq!(before["outcome"], "reserved_pin");
        assert_eq!(after["outcome"], "configuration_use");
        project.checkpoint(2, "pin-reviewed".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .configuration_pin_report(project.head(), "FPGA1", "A3")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["reservation"], before["reservation"]);
        assert_eq!(undone["outcome"], before["outcome"]);
        project.restore(project.head(), "pin-reviewed").unwrap();
        let restored = project
            .configuration_pin_report(project.head(), "FPGA1", "A3")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["reservation"], after["reservation"]);
        assert_eq!(restored["outcome"], after["outcome"]);
    }

    fn pin_clock_input_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_pin_clock_input","device":"FPGA1","pin":"B7",
                    "input":{"clock_capable":false,"requested_signal":"clock"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn clock_request_on_a_data_only_pin_produces_a_finding() {
        let project = pin_clock_input_fixture();
        let report = project.pin_clock_input_report(1, "FPGA1", "B7").unwrap();
        assert_eq!(
            report,
            serde_json::json!({
                "revision":1,"device":"FPGA1","pin":"B7",
                "input":{"clock_capable":false,"requested_signal":"clock"},
                "outcome":"clock_on_data_only_pin",
            })
        );
        assert!(project.pin_clock_input_report(1, "FPGA1", "C7").is_err());
    }

    #[test]
    fn clock_input_comparison_swaps_old_and_new_values() {
        let mut project = pin_clock_input_fixture();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_pin_clock_input","device":"FPGA1","pin":"B7",
                    "input":{"clock_capable":true,"requested_signal":"clock"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_pin_clock_input(1, 2, "FPGA1", "B7")
            .unwrap();
        let reverse = project
            .compare_pin_clock_input(2, 1, "FPGA1", "B7")
            .unwrap();
        assert_eq!(forward["old"]["input"]["clock_capable"], false);
        assert_eq!(forward["new"]["input"]["clock_capable"], true);
        assert_eq!(forward["old"]["outcome"], "clock_on_data_only_pin");
        assert_eq!(forward["new"]["outcome"], "compatible");
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_pin_clock_input_names_the_missing_field() {
        let mut project = pin_clock_input_fixture();
        let err = project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_pin_clock_input","device":"FPGA1","pin":"C7",
                    "input":{"requested_signal":"clock"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("missing field `clock_capable`"),
            "{err}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.pin_clock_input_report(1, "FPGA1", "C7").is_err());
        assert_eq!(
            project.pin_clock_input_report(1, "FPGA1", "B7").unwrap()["outcome"],
            "clock_on_data_only_pin"
        );
    }

    fn planned_pin_pair_fixture() -> Project {
        use serde_json::json;

        let mut project = pin_bank_voltage_fixture();
        project
            .apply(1, |board| {
                for input in [
                    json!({"op":"set_pin_bank_voltage","device":"FPGA1","bank":"BANK1",
                    "voltage":{"supply_mv":1800,"requests_mv":{"C3":1800}}}),
                    json!({"op":"set_planned_pin_pair","device":"FPGA1","id":"signal",
                    "pair":{"positive":"A3","negative":"C3"}}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn planned_pin_pair_cannot_span_two_banks() {
        use serde_json::json;
        let mut project = planned_pin_pair_fixture();
        let report = project
            .planned_pin_pair_report(2, "FPGA1", "signal")
            .unwrap();
        assert_eq!(
            report["banks"],
            json!({"positive":["BANK0"],"negative":["BANK1"]})
        );
        assert_eq!(report["outcome"], "cross_bank");
        assert_eq!(report["finding"]["pair_id"], "signal");

        project
            .apply(2, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_planned_pin_pair","device":"FPGA1","id":"signal",
                    "pair":{"positive":"A3","negative":"B7"},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let matched = project
            .planned_pin_pair_report(3, "FPGA1", "signal")
            .unwrap();
        assert_eq!(matched["outcome"], "same_bank");
        assert!(matched.get("finding").is_none());
    }

    #[test]
    fn planned_pin_pair_review_is_independent_of_record_order() {
        fn review(order: [(&str, &str); 2]) -> serde_json::Value {
            use serde_json::json;
            let mut project = planned_pin_pair_fixture();
            project
                .apply(2, |board| {
                    for (id, negative) in order {
                        let edit = serde_json::from_value(json!({
                            "op":"set_planned_pin_pair","device":"FPGA1","id":id,
                            "pair":{"positive":"A3","negative":negative},
                        }))?;
                        crate::model::edit(board, edit, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.planned_pin_pair_review(3, "FPGA1").unwrap()
        }
        let records = [("lower", "B7"), ("upper", "C3")];
        let forward = review(records);
        let reverse = review([records[1], records[0]]);
        assert_eq!(forward["pairs"][0]["pair_id"], "lower");
        assert_eq!(forward["pairs"][0]["outcome"], "same_bank");
        assert_eq!(forward["pairs"][2]["pair_id"], "upper");
        assert_eq!(forward["pairs"][2]["outcome"], "cross_bank");
        assert_eq!(
            serde_json::to_vec(&forward).unwrap(),
            serde_json::to_vec(&reverse).unwrap()
        );
    }

    fn pin_package_migration_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"footprint","id":"PKG-OLD","revision":1,"description":"Old","source":"Fixture",
                    "pads":{"A3":{"at":[0,0],"diameter":1},"B7":{"at":[2,0],"diameter":1}}}),
                json!({"op":"footprint","id":"PKG-NEW","revision":1,"description":"New","source":"Fixture",
                    "pads":{"A3":{"at":[0,0],"diameter":1},"C6":{"at":[2,0],"diameter":1}}}),
                json!({"op":"set_pin_package_migration","device":"FPGA1","id":"smaller",
                    "migration":{"source":{"part":"PKG-OLD","library_revision":1},
                        "target":{"part":"PKG-NEW","library_revision":1},"balls":{"A3":"A3","B7":"B7"}}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn pin_package_migration_requires_reassignment_for_an_absent_ball() {
        use serde_json::json;
        let mut project = pin_package_migration_fixture();
        let report = project
            .pin_package_migration_report(1, "FPGA1", "smaller")
            .unwrap();
        assert_eq!(report["outcome"], "reassignment_required");
        assert_eq!(
            report["mappings"],
            json!([
                {"source_ball":"A3","target_ball":"A3","outcome":"mapped"},
                {"source_ball":"B7","target_ball":"B7","outcome":"missing_target_ball"},
            ])
        );
        project.apply(1, |board| {
            let edit = serde_json::from_value(json!({
                "op":"set_pin_package_migration","device":"FPGA1","id":"smaller",
                "migration":{"source":{"part":"PKG-OLD","library_revision":1},
                    "target":{"part":"PKG-NEW","library_revision":1},"balls":{"A3":"A3","B7":"C6"}},
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let fixed = project
            .pin_package_migration_report(2, "FPGA1", "smaller")
            .unwrap();
        assert_eq!(fixed["outcome"], "mapped");
        assert_eq!(fixed["mappings"][1]["target_ball"], "C6");
    }

    fn firmware_gpio_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_firmware_gpio_map","id":"control","map":{
                        "device":"MCU1","signals":{"reset-n":"A3","reset_n":"B7","irq":"C6"},
                    },
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn sanitized_firmware_gpio_names_collide_without_selecting_a_pin() {
        use serde_json::json;
        let project = firmware_gpio_fixture();
        let report = project.firmware_gpio_map_report(1, "control").unwrap();
        assert_eq!(report["outcome"], "name_collision");
        assert_eq!(
            report["bindings"],
            json!([{"name":"GPIO_IRQ","signal":"irq","pin":"C6"}])
        );
        assert_eq!(
            report["collisions"],
            json!([{
                "name":"GPIO_RESET_N","candidates":[
                    {"signal":"reset-n","pin":"A3"},{"signal":"reset_n","pin":"B7"}
                ],
            }])
        );
    }

    fn firmware_signal_polarity_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"set_firmware_gpio_map","id":"control","map":{
                    "device":"MCU1","signals":{"reset-n":"A3"},
                }}),
                json!({"op":"set_firmware_signal_polarity","map_id":"control","signal":"reset-n","polarity":"active_low"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn active_low_reset_assertion_writes_zero() {
        use serde_json::json;
        let mut project = firmware_signal_polarity_fixture();
        let low = project
            .firmware_signal_polarity_report(1, "control", "reset-n")
            .unwrap();
        assert_eq!(low["pin"], "A3");
        assert_eq!(low["assert_level"], 0);
        assert_eq!(low["deassert_level"], 1);
        assert_eq!(
            low["macros"],
            json!([
                "#define GPIO_RESET_N_ASSERT_LEVEL 0",
                "#define GPIO_RESET_N_DEASSERT_LEVEL 1",
            ])
        );

        project.apply(1, |board| {
            let edit = serde_json::from_value(json!({
                "op":"set_firmware_signal_polarity","map_id":"control","signal":"reset-n","polarity":"active_high",
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let high = project
            .firmware_signal_polarity_report(2, "control", "reset-n")
            .unwrap();
        assert_eq!(high["assert_level"], 1);
        assert_eq!(high["deassert_level"], 0);
    }

    #[test]
    fn firmware_gpio_macros_follow_undo_and_checkpoint_redo() {
        let mut project = firmware_signal_polarity_fixture();
        let before = project
            .firmware_signal_polarity_report(1, "control", "reset-n")
            .unwrap();
        project.apply(1, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_firmware_signal_polarity","map_id":"control","signal":"reset-n","polarity":"active_high",
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let after = project
            .firmware_signal_polarity_report(2, "control", "reset-n")
            .unwrap();
        assert_eq!(before["assert_level"], 0);
        assert_eq!(after["assert_level"], 1);
        project.checkpoint(2, "polarity-reviewed".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .firmware_signal_polarity_report(project.head(), "control", "reset-n")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["macros"], before["macros"]);
        assert_eq!(undone["polarity"], before["polarity"]);
        project
            .restore(project.head(), "polarity-reviewed")
            .unwrap();
        let restored = project
            .firmware_signal_polarity_report(project.head(), "control", "reset-n")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["macros"], after["macros"]);
        assert_eq!(restored["polarity"], after["polarity"]);
    }

    fn firmware_startup_fixture() -> Project {
        use serde_json::json;
        let mut project = firmware_signal_polarity_fixture();
        project.apply(1, |board| {
            let edit = serde_json::from_value(json!({
                "op":"set_firmware_startup_mode","map_id":"control","signal":"reset-n","mode":"high_impedance",
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn high_impedance_firmware_pin_starts_as_input() {
        let project = firmware_startup_fixture();
        let report = project
            .firmware_startup_direction_report(2, "control")
            .unwrap();
        assert_eq!(
            report,
            serde_json::json!({
                "revision":2,"map_id":"control","device":"MCU1","rows":[
                    {"signal":"reset-n","pin":"A3","mode":"high_impedance","direction":"input","output_level":null},
                ],
            })
        );
        assert!(
            project
                .firmware_startup_direction_report(1, "control")
                .is_err()
        );
    }

    #[test]
    fn firmware_startup_comparison_swaps_direction_and_level() {
        let mut project = firmware_startup_fixture();
        project.apply(2, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_firmware_startup_mode","map_id":"control","signal":"reset-n","mode":"drive_low",
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_firmware_startup_directions(2, 3, "control")
            .unwrap();
        let reverse = project
            .compare_firmware_startup_directions(3, 2, "control")
            .unwrap();
        assert_eq!(forward["old"]["rows"][0]["direction"], "input");
        assert!(forward["old"]["rows"][0]["output_level"].is_null());
        assert_eq!(forward["new"]["rows"][0]["direction"], "output");
        assert_eq!(forward["new"]["rows"][0]["output_level"], 0);
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_firmware_startup_input_does_not_replace_the_table() {
        let mut project = firmware_startup_fixture();
        let before = project
            .firmware_startup_direction_report(2, "control")
            .unwrap();
        let err = project
            .apply(2, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_firmware_startup_mode","map_id":"control","signal":"reset-n",
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap_err();
        assert!(err.to_string().contains("missing field `mode`"), "{err}");
        assert_eq!(project.head(), 2);
        assert!(
            project
                .firmware_startup_direction_report(3, "control")
                .is_err()
        );
        assert_eq!(
            project
                .firmware_startup_direction_report(2, "control")
                .unwrap(),
            before
        );
    }

    fn firmware_mux_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_firmware_mux_table","id":"io","table":{
                    "device":"MCU1","functions":{"uart-tx":"A3","spi-clock":"A3","spi-data":"B7"},
                },
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn peripheral_mux_flags_two_functions_competing_for_one_pad() {
        use serde_json::json;
        let project = firmware_mux_fixture();
        let report = project.firmware_mux_table_report(1, "io").unwrap();
        assert_eq!(report["outcome"], "pad_contention");
        assert_eq!(
            report["bindings"],
            json!([{"pad":"B7","function":"spi-data"}])
        );
        assert_eq!(report["findings"][0]["pad"], "A3");
        assert_eq!(
            report["findings"][0]["functions"],
            json!(["spi-clock", "uart-tx"])
        );
        assert_eq!(report["findings"][0]["code"], "pad_contention");
    }

    #[test]
    fn firmware_mux_review_is_stable_across_independent_input_order() {
        fn review(tables: [(&str, &str); 2]) -> serde_json::Value {
            use serde_json::json;
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    for (id, pad) in tables {
                        let edit = serde_json::from_value(json!({
                            "op":"set_firmware_mux_table","id":id,"table":{
                                "device":"MCU1","functions":{"spi-clock":pad,"uart-tx":pad},
                            },
                        }))?;
                        crate::model::edit(board, edit, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.firmware_mux_table_review(1, "MCU1").unwrap()
        }
        let records = [("left", "A3"), ("right", "B7")];
        let first = review(records);
        let second = review([records[1], records[0]]);
        assert_eq!(first["tables"][0]["table_id"], "left");
        assert_eq!(first["tables"][1]["findings"][0]["pad"], "B7");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn firmware_map_comparison_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        for (revision, edit) in [
            json!({"op":"set_firmware_gpio_map","id":"control","map":{
                "device":"MCU1","signals":{"irq":"A3","wake":"C6"},
            }}),
            json!({"op":"set_firmware_gpio_map","id":"control","map":{
                "device":"MCU1","signals":{"irq":"B7","wake":"C6"},
            }}),
            json!({"op":"set_firmware_map_comparison","id":"review","comparison":{
                "map_id":"control","from_revision":1,"to_revision":2,
            }}),
        ]
        .into_iter()
        .enumerate()
        {
            project
                .apply(revision as u64, |board| {
                    crate::model::edit(board, serde_json::from_value(edit)?, crate::parts::get)
                })
                .unwrap();
        }
        project
    }

    #[test]
    fn moving_a_firmware_interrupt_changes_exactly_one_binding() {
        use serde_json::json;
        let project = firmware_map_comparison_fixture();
        let report = project.firmware_map_comparison_report(3, "review").unwrap();
        assert_eq!(report["outcome"], "changed");
        assert_eq!(report["device"], "MCU1");
        assert_eq!(
            report["comparison"],
            json!({"map_id":"control","from_revision":1,"to_revision":2})
        );
        assert_eq!(
            report["changes"],
            json!([{"signal":"irq","old_pin":"A3","new_pin":"B7"}])
        );
        assert!(project.firmware_map_comparison_report(2, "review").is_err());
    }

    fn rail_enable_dependency_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_rail_enable_dependencies","id":"boot",
                "enable_dependencies":{"core":["io"],"io":["core"],"memory":["core"],"standby":[]},
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn rail_enable_cycle_names_both_rails_and_excludes_its_consumer() {
        use serde_json::json;
        let mut project = rail_enable_dependency_fixture();
        let cycle = project.rail_enable_dependency_report(1, "boot").unwrap();
        assert_eq!(cycle["outcome"], "enable_cycle");
        assert_eq!(cycle["cycle_rails"], json!(["core", "io"]));
        assert_eq!(cycle["blocked_rails"], json!(["core", "io", "memory"]));
        assert_eq!(cycle["enable_order"], json!(["standby"]));

        project
            .apply(1, |board| {
                let edit = serde_json::from_value(json!({
                    "op":"set_rail_enable_dependencies","id":"boot",
                    "enable_dependencies":{"core":[],"io":["core"],"memory":["io"],"standby":[]},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let ordered = project.rail_enable_dependency_report(2, "boot").unwrap();
        assert_eq!(ordered["outcome"], "ordered");
        assert_eq!(
            ordered["enable_order"],
            json!(["core", "io", "memory", "standby"])
        );
        assert_eq!(ordered["cycle_rails"], json!([]));
    }

    fn rail_settling_interval_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"set_rail_enable_dependencies","id":"boot",
                    "enable_dependencies":{"core":[],"consumer":["core"],"storage":["consumer"]}}),
                json!({"op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":5000,"consumer":400}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn rail_consumer_waits_five_milliseconds_for_its_prerequisite() {
        use serde_json::json;
        let project = rail_settling_interval_fixture();
        let report = project.rail_settling_report(1, "boot").unwrap();
        assert_eq!(
            report["rails"],
            json!([
                {"rail":"core","enable_us":0,"settling_us":5000,"stable_us":5000},
                {"rail":"consumer","enable_us":5000,"settling_us":400,"stable_us":5400},
                {"rail":"storage","enable_us":5400,"settling_us":0,"stable_us":5400},
            ])
        );
        let cyclic = rail_enable_dependency_fixture();
        let error = cyclic.rail_settling_report(1, "boot").unwrap_err();
        assert!(error.to_string().contains("core, io"), "{error}");
    }

    #[test]
    fn rail_settling_schedule_follows_undo_and_checkpoint_redo() {
        let mut project = rail_settling_interval_fixture();
        let before = project.rail_settling_report(1, "boot").unwrap();
        project.apply(1, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_rail_settling_intervals","id":"boot","settling_us":{"core":7000,"consumer":400},
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap();
        let after = project.rail_settling_report(2, "boot").unwrap();
        assert_eq!(before["rails"][1]["enable_us"], 5000);
        assert_eq!(after["rails"][1]["enable_us"], 7000);
        project.checkpoint(2, "timing-reviewed".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .rail_settling_report(project.head(), "boot")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["rails"], before["rails"]);
        project.restore(project.head(), "timing-reviewed").unwrap();
        let restored = project
            .rail_settling_report(project.head(), "boot")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["rails"], after["rails"]);
    }

    fn reset_release_fixture() -> Project {
        let mut project = rail_settling_interval_fixture();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_reset_release","sequence_id":"boot","reset":"rst-n",
                    "release":{"rail":"core","release_us":4999},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn reset_release_one_tick_before_stable_power_is_flagged() {
        let project = reset_release_fixture();
        let report = project.reset_release_report(2, "boot", "rst-n").unwrap();
        assert_eq!(report["earliest_release_us"], 5000);
        assert_eq!(report["release"]["release_us"], 4999);
        assert_eq!(report["early_by_us"], 1);
        assert_eq!(report["outcome"], "released_before_power_stable");
    }

    #[test]
    fn reset_release_comparison_swaps_old_and_new_windows() {
        let mut project = reset_release_fixture();
        project
            .apply(2, |board| {
                let edit = serde_json::from_value(serde_json::json!({
                    "op":"set_reset_release","sequence_id":"boot","reset":"rst-n",
                    "release":{"rail":"core","release_us":5000},
                }))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_reset_release(2, 3, "boot", "rst-n")
            .unwrap();
        let reverse = project
            .compare_reset_release(3, 2, "boot", "rst-n")
            .unwrap();
        assert_eq!(forward["old"]["early_by_us"], 1);
        assert_eq!(forward["new"]["early_by_us"], 0);
        assert_eq!(forward["new"]["outcome"], "within_window");
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_reset_release_window_is_rejected_without_a_new_revision() {
        let mut project = reset_release_fixture();
        let before = project.reset_release_report(2, "boot", "rst-n").unwrap();
        let err = project.apply(2, |board| {
            let edit = serde_json::from_value(serde_json::json!({
                "op":"set_reset_release","sequence_id":"boot","reset":"rst-n","release":{"rail":"core"},
            }))?;
            crate::model::edit(board, edit, crate::parts::get)
        }).unwrap_err();
        assert!(
            err.to_string().contains("missing field `release_us`"),
            "{err}"
        );
        assert_eq!(project.head(), 2);
        assert!(project.reset_release_report(3, "boot", "rst-n").is_err());
        assert_eq!(
            project.reset_release_report(2, "boot", "rst-n").unwrap(),
            before
        );
    }

    fn shutdown_sequence_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                json!({"op":"set_rail_enable_dependencies","id":"boot",
                    "enable_dependencies":{"cpu":[],"io":["cpu"],"storage":[]}}),
                json!({"op":"set_rail_shutdown_constraint","sequence_id":"boot","rail":"storage",
                    "constraint":{"after":["cpu","io"],"reason":"Retain storage after the consumers stop."}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn shutdown_order_keeps_the_storage_rail_on_until_last() {
        let project = shutdown_sequence_fixture();
        let report = project.rail_shutdown_report(1, "boot").unwrap();
        assert_eq!(report["outcome"], "ordered");
        assert_eq!(
            report["shutdown_order"],
            serde_json::json!(["io", "cpu", "storage"])
        );
        assert_eq!(report["cycle_rails"], serde_json::json!([]));
    }

    #[test]
    fn rail_shutdown_review_is_stable_when_constraints_are_reversed() {
        fn review(rails: [&str; 2]) -> serde_json::Value {
            use serde_json::json;
            let mut project = Project::default();
            project.apply(0, |board| {
                let plan = serde_json::from_value(json!({
                    "op":"set_rail_enable_dependencies","id":"boot",
                    "enable_dependencies":{"cpu":[],"storage":[],"io":[]},
                }))?;
                crate::model::edit(board, plan, crate::parts::get)?;
                for rail in rails {
                    let input = serde_json::from_value(json!({
                        "op":"set_rail_shutdown_constraint","sequence_id":"boot","rail":rail,
                        "constraint":{"after":["cpu"],"reason":"Power CPU down before this rail."},
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
            project.rail_shutdown_report(1, "boot").unwrap()
        }
        let first = review(["io", "storage"]);
        let second = review(["storage", "io"]);
        assert_eq!(
            first["shutdown_order"],
            serde_json::json!(["cpu", "io", "storage"])
        );
        assert_eq!(first["findings"][0]["rail"], "io");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn brownout_case_fixture() -> Project {
        let mut project = reset_release_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_brownout_case","sequence_id":"boot","id":"short",
                    "case":{"reset":"rst-n","dip_us":50,"recovery_us":300},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn short_brownout_dip_leaves_reset_asserted_until_stable_recovery() {
        use serde_json::json;
        let mut project = brownout_case_fixture();
        let report = project.power_brownout_report(3, "boot", "short").unwrap();
        assert_eq!(report["rail"], "core");
        assert_eq!(report["required_recovery_us"], 5000);
        assert_eq!(report["remaining_us"], 4700);
        assert_eq!(report["outcome"], "reset_asserted");
        assert_eq!(
            report["transitions"],
            json!([{"time_us":0,"reset":"asserted"}])
        );

        project
            .apply(3, |board| {
                let input = serde_json::from_value(json!({
                    "op":"set_brownout_case","sequence_id":"boot","id":"short",
                    "case":{"reset":"rst-n","dip_us":50,"recovery_us":5000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let recovered = project.power_brownout_report(4, "boot", "short").unwrap();
        assert_eq!(recovered["outcome"], "reset_released");
        assert_eq!(
            recovered["transitions"][1],
            json!({"time_us":5050,"reset":"released"})
        );
    }

    fn power_operating_mode_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0, |board| {
            for (mode, loads) in [
                ("sleep",json!({"mcu":1000,"radio":0})),
                ("transmit",json!({"mcu":4000,"radio":20000})),
            ] {
                let input = serde_json::from_value(json!({
                    "op":"set_power_operating_mode","budget_id":"main","mode_id":mode,"mode":{"currents_ua":loads},
                }))?;
                crate::model::edit(board, input, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn sleep_and_transmit_modes_have_different_load_totals() {
        let project = power_operating_mode_fixture();
        let report = project.power_operating_mode_report(1, "main").unwrap();
        assert_eq!(report["outcome"], "calculated");
        assert_eq!(
            report["modes"],
            serde_json::json!([
                {"mode_id":"sleep","currents_ua":{"mcu":1000,"radio":0},"total_ua":1000},
                {"mode_id":"transmit","currents_ua":{"mcu":4000,"radio":20000},"total_ua":24000},
            ])
        );
    }

    fn power_duty_profile_fixture() -> Project {
        use serde_json::json;

        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"set_power_operating_mode","budget_id":"main","mode_id":"tx",
                    "mode":{"currents_ua":{"radio":20000}}}),
                    json!({"op":"set_power_duty_profile","budget_id":"main","id":"half",
                    "profile":{"mode_ppm":{"tx":500000}}}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn twenty_milliamps_at_half_duty_averages_ten_milliamps() {
        use serde_json::json;
        let mut project = power_duty_profile_fixture();
        let report = project
            .power_duty_profile_report(1, "main", "half")
            .unwrap();
        assert_eq!(report["average_ua"], 10000);
        assert_eq!(report["unused_duty_ppm"], 500000);
        assert_eq!(
            report["contributions"],
            json!([{"mode_id":"tx","duty_ppm":500000,"current_ua":20000}])
        );
        project.apply(1, |board| {
            let input = serde_json::from_value(json!({
                "op":"set_power_duty_profile","budget_id":"main","id":"half","profile":{"mode_ppm":{"tx":1}},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        assert_eq!(
            project
                .power_duty_profile_report(2, "main", "half")
                .unwrap()["average_ua"],
            1
        );
    }

    #[test]
    fn power_duty_average_follows_undo_and_checkpoint_redo() {
        let mut project = power_duty_profile_fixture();
        let before = project
            .power_duty_profile_report(1, "main", "half")
            .unwrap();
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_power_duty_profile","budget_id":"main","id":"half","profile":{"mode_ppm":{"tx":250000}},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let after = project
            .power_duty_profile_report(2, "main", "half")
            .unwrap();
        assert_eq!(before["average_ua"], 10000);
        assert_eq!(after["average_ua"], 5000);
        project.checkpoint(2, "budget-reviewed".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .power_duty_profile_report(project.head(), "main", "half")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["average_ua"], before["average_ua"]);
        assert_eq!(undone["contributions"], before["contributions"]);
        project.restore(project.head(), "budget-reviewed").unwrap();
        let restored = project
            .power_duty_profile_report(project.head(), "main", "half")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["average_ua"], after["average_ua"]);
        assert_eq!(restored["contributions"], after["contributions"]);
    }

    fn power_converter_stage_fixture() -> Project {
        let mut project = power_duty_profile_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_power_converter_stage","budget_id":"main","id":"regulator",
                    "stage":{"mode_id":"tx","output_mv":5000,"efficiency_ppm":900000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn ninety_percent_converter_requires_more_input_power_than_it_delivers() {
        let project = power_converter_stage_fixture();
        let report = project
            .power_converter_stage_report(2, "main", "regulator")
            .unwrap();
        assert_eq!(report["stage"]["efficiency_ppm"], 900000);
        assert_eq!(report["output_nw"], 100000000);
        assert_eq!(report["input_nw"], 111111112);
        assert_eq!(report["loss_nw"], 11111112);
    }

    #[test]
    fn converter_efficiency_comparison_swaps_old_and_new_input_power() {
        let mut project = power_converter_stage_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_power_converter_stage","budget_id":"main","id":"regulator",
                    "stage":{"mode_id":"tx","output_mv":5000,"efficiency_ppm":1000000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_power_converter_stage(2, 3, "main", "regulator")
            .unwrap();
        let reverse = project
            .compare_power_converter_stage(3, 2, "main", "regulator")
            .unwrap();
        assert_eq!(forward["old"]["input_nw"], 111111112);
        assert_eq!(forward["new"]["input_nw"], 100000000);
        assert_eq!(forward["old"]["output_nw"], forward["new"]["output_nw"]);
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn converter_input_names_the_missing_efficiency_and_keeps_the_prior_result() {
        let mut project = power_converter_stage_fixture();
        let before = project
            .power_converter_stage_report(2, "main", "regulator")
            .unwrap();
        let err = project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_power_converter_stage","budget_id":"main","id":"regulator",
                    "stage":{"mode_id":"tx","output_mv":5000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("missing field `efficiency_ppm`"),
            "{err}"
        );
        assert_eq!(project.head(), 2);
        assert!(
            project
                .power_converter_stage_report(3, "main", "regulator")
                .is_err()
        );
        assert_eq!(
            project
                .power_converter_stage_report(2, "main", "regulator")
                .unwrap(),
            before
        );
    }

    fn power_load_group_fixture() -> Project {
        use serde_json::json;
        let mut project = power_operating_mode_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_power_operating_mode","budget_id":"main","mode_id":"listen",
                    "mode":{"currents_ua":{"radio":12000}}}),
                json!({"op":"set_power_load_group","budget_id":"main","id":"peak",
                    "group":{"simultaneous_modes":["sleep"],"exclusive_modes":["transmit","listen"]}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn exclusive_load_peaks_are_not_added_to_each_other() {
        use serde_json::json;
        let project = power_load_group_fixture();
        let report = project.power_load_group_report(2, "main", "peak").unwrap();
        assert_eq!(
            report["peak"],
            json!({
                "simultaneous":[{"mode_id":"sleep","current_ua":1000}],
                "exclusive":[{"mode_id":"listen","current_ua":12000},{"mode_id":"transmit","current_ua":24000}],
                "selected_exclusive_mode":"transmit","peak_ua":25000,
            })
        );
    }

    #[test]
    fn power_load_review_ignores_independent_group_insertion_order() {
        fn review(ids: [&str; 2]) -> serde_json::Value {
            use serde_json::json;
            let mut project = power_operating_mode_fixture();
            project.apply(1, |board| {
                for id in ids {
                    let input = serde_json::from_value(json!({
                        "op":"set_power_load_group","budget_id":"main","id":id,
                        "group":{"simultaneous_modes":[],"exclusive_modes":["sleep","transmit"]},
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
            project.power_load_group_review(2, "main").unwrap()
        }
        let first = review(["base", "surge"]);
        let second = review(["surge", "base"]);
        assert_eq!(first["groups"][0]["group_id"], "base");
        assert_eq!(first["findings"][1]["group_id"], "surge");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn power_supply_limit_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"set_power_operating_mode","budget_id":"main","mode_id":"max",
                    "mode":{"currents_ua":{"load":101000}}}),
                    json!({"op":"set_power_load_group","budget_id":"main","id":"peak",
                    "group":{"simultaneous_modes":["max"],"exclusive_modes":[]}}),
                    json!({"op":"set_power_supply_limit","budget_id":"main","id":"usb",
                    "supply":{"group_id":"peak","limit_ua":100000}}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn one_hundred_one_milliamps_exceeds_a_one_hundred_milliamp_supply() {
        use serde_json::json;
        let mut project = power_supply_limit_fixture();
        let report = project
            .power_supply_headroom_report(1, "main", "usb")
            .unwrap();
        assert_eq!(report["peak_ua"], 101000);
        assert_eq!(report["supply"]["limit_ua"], 100000);
        assert_eq!(report["shortfall_ua"], 1000);
        assert_eq!(report["headroom_ua"], 0);
        assert_eq!(report["outcome"], "exceeds_rating");

        project
            .apply(1, |board| {
                let input = serde_json::from_value(json!({
                    "op":"set_power_operating_mode","budget_id":"main","mode_id":"max",
                    "mode":{"currents_ua":{"load":100000}},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let at_limit = project
            .power_supply_headroom_report(2, "main", "usb")
            .unwrap();
        assert_eq!(at_limit["outcome"], "within_rating");
        assert_eq!(at_limit["shortfall_ua"], 0);
        assert_eq!(at_limit["headroom_ua"], 0);
    }

    fn battery_capacity_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_battery_capacity","id":"main","capacity":{
                    "nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":800000,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn eighty_percent_of_two_amp_hours_yields_one_point_six() {
        let mut project = battery_capacity_fixture();
        let report = project.battery_capacity_report(1, "main").unwrap();
        assert_eq!(report["capacity"]["derating_ppm"], 800000);
        assert_eq!(report["derated"]["available_capacity_uah"], 1600000);
        assert_eq!(report["derated"]["available_energy_uwh"], 5920000);

        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_capacity","id":"main","capacity":{
                        "nominal_capacity_uah":3,"nominal_voltage_mv":3500,"derating_ppm":500000,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let fractional = project.battery_capacity_report(2, "main").unwrap();
        assert_eq!(fractional["derated"]["available_capacity_uah"], 1);
        assert_eq!(fractional["derated"]["available_energy_uwh"], 5);
    }

    fn battery_standby_fixture() -> Project {
        let mut project = battery_capacity_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_standby_load","battery_id":"main","id":"converter",
                    "load":{"enabled":false,"enabled_input_ua":1500,"disabled_quiescent_ua":140},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn disabled_converter_still_draws_quiescent_battery_current() {
        let project = battery_standby_fixture();
        let report = project.battery_standby_report(2, "main").unwrap();
        assert_eq!(report["total_ua"], 140);
        assert_eq!(report["loads"][0]["load"]["enabled"], false);
        assert_eq!(report["loads"][0]["input_ua"], 140);
        assert_eq!(report["loads"][0]["load_id"], "converter");
        assert_eq!(
            project.battery_standby_report(1, "main").unwrap()["total_ua"],
            0
        );
    }

    #[test]
    fn battery_standby_draw_follows_undo_and_checkpoint_redo() {
        let mut project = battery_standby_fixture();
        let before = project.battery_standby_report(2, "main").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_standby_load","battery_id":"main","id":"converter",
                    "load":{"enabled":true,"enabled_input_ua":1500,"disabled_quiescent_ua":140},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let after = project.battery_standby_report(3, "main").unwrap();
        assert_eq!(before["total_ua"], 140);
        assert_eq!(after["total_ua"], 1500);
        project.checkpoint(3, "standby-reviewed".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .battery_standby_report(project.head(), "main")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["total_ua"], before["total_ua"]);
        assert_eq!(undone["loads"], before["loads"]);
        project.restore(project.head(), "standby-reviewed").unwrap();
        let restored = project
            .battery_standby_report(project.head(), "main")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["total_ua"], after["total_ua"]);
        assert_eq!(restored["loads"], after["loads"]);
    }

    fn battery_mission_fixture() -> Project {
        let mut project = battery_capacity_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_mission","battery_id":"main","id":"sample",
                    "mission":{"phases":[
                        {"id":"before","duration_ms":3600000,"current_ua":20000},
                        {"id":"after","duration_ms":3600000,"current_ua":20000},
                    ]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn two_identical_mission_phases_double_the_energy_draw() {
        let project = battery_mission_fixture();
        let report = project.battery_mission_report(2, "main", "sample").unwrap();
        assert_eq!(report["phases"][0]["phase"]["id"], "before");
        assert_eq!(report["phases"][1]["phase"]["id"], "after");
        assert_eq!(report["phases"][0]["energy_uwh"], 74000);
        assert_eq!(report["phases"][1]["energy_uwh"], 74000);
        assert_eq!(report["total_energy_uwh"], 148000);
        assert_eq!(report["total_charge_uah"], 40000);
    }

    #[test]
    fn battery_mission_comparison_swaps_the_phase_energy_values() {
        let mut project = battery_mission_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_mission","battery_id":"main","id":"sample",
                    "mission":{"phases":[
                        {"id":"before","duration_ms":3600000,"current_ua":20000},
                        {"id":"after","duration_ms":3600000,"current_ua":40000},
                    ]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_battery_mission(2, 3, "main", "sample")
            .unwrap();
        let reverse = project
            .compare_battery_mission(3, 2, "main", "sample")
            .unwrap();
        assert_eq!(forward["old"]["total_energy_uwh"], 148000);
        assert_eq!(forward["new"]["total_energy_uwh"], 222000);
        assert_eq!(forward["old"]["phases"][0], forward["new"]["phases"][0]);
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_battery_mission_phase_names_the_missing_duration() {
        let mut project = battery_mission_fixture();
        let before = project.battery_mission_report(2, "main", "sample").unwrap();
        let err = project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_mission","battery_id":"main","id":"sample",
                    "mission":{"phases":[{"id":"before","current_ua":20000}]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("missing field `duration_ms`"),
            "{err}"
        );
        assert_eq!(project.head(), 2);
        assert!(project.battery_mission_report(3, "main", "sample").is_err());
        assert_eq!(
            project.battery_mission_report(2, "main", "sample").unwrap(),
            before
        );
    }

    fn battery_reserve_fixture() -> Project {
        let mut project = battery_capacity_fixture();
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_battery_reserve","battery_id":"main","id":"minimum","reserve_ppm":100000,
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn ten_percent_reserve_reduces_the_usable_energy_to_ninety_percent() {
        let mut project = battery_reserve_fixture();
        let report = project
            .battery_reserve_report(2, "main", "minimum")
            .unwrap();
        assert_eq!(report["derated"]["available_energy_uwh"], 5920000);
        assert_eq!(report["usable"]["available_energy_uwh"], 5328000);
        assert_eq!(report["reserved_energy_uwh"], 592000);

        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_reserve","battery_id":"main","id":"minimum","reserve_ppm":1,
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let fractional = project
            .battery_reserve_report(3, "main", "minimum")
            .unwrap();
        assert_eq!(fractional["usable"]["available_energy_uwh"], 5919994);
        assert_eq!(fractional["reserved_energy_uwh"], 6);
    }

    #[test]
    fn battery_reserve_review_bytes_are_stable_when_inputs_are_reversed() {
        fn review(records: [(&str, u32); 2]) -> serde_json::Value {
            let mut project = battery_capacity_fixture();
            project.apply(1, |board| {
                for (id, reserve_ppm) in records {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_battery_reserve","battery_id":"main","id":id,"reserve_ppm":reserve_ppm,
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
            project.battery_reserve_review(2, "main").unwrap()
        }
        let records = [("field", 100000), ("lab", 50000)];
        let first = review(records);
        let second = review([records[1], records[0]]);
        assert_eq!(first["reserves"][0]["reserve_id"], "field");
        assert_eq!(first["findings"][1]["reserve_id"], "lab");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn battery_runtime_fixture() -> Project {
        let mut project = battery_reserve_fixture();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_battery_runtime_scenario","battery_id":"main","id":"idle",
                "scenario":{"baseline_idle_ua":10000,"comparison_idle_ua":20000,"reserve_id":"minimum"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn larger_battery_idle_draw_shortens_the_estimated_runtime() {
        let mut project = battery_runtime_fixture();
        let report = project
            .battery_runtime_sensitivity_report(3, "main", "idle")
            .unwrap();
        assert_eq!(report["usable_capacity_uah"], 1440000);
        assert_eq!(report["baseline"]["runtime_seconds"], 518400);
        assert_eq!(report["comparison"]["runtime_seconds"], 259200);
        assert_eq!(report["outcome"], "shorter");

        project
            .apply(3, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_battery_standby_load","battery_id":"main","id":"converter",
                    "load":{"enabled":false,"enabled_input_ua":1500,"disabled_quiescent_ua":140},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let standby = project
            .battery_runtime_sensitivity_report(4, "main", "idle")
            .unwrap();
        assert_eq!(standby["standby_ua"], 140);
        assert_eq!(standby["comparison"]["total_idle_ua"], 20140);
        assert_eq!(standby["comparison"]["runtime_seconds"], 257398);
    }

    fn copper_branch_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_copper_branch","network_id":"source","id":"feed","branch":{
                        "from":"supply","to":"load","length_um":10000,"width_um":1000,
                        "thickness_um":20,"resistivity_nano_ohm_m":20,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn doubling_a_copper_branch_length_doubles_resistance() {
        let mut project = copper_branch_fixture();
        let before = project
            .dc_copper_branch_report(1, "source", "feed")
            .unwrap();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_copper_branch","network_id":"source","id":"feed","branch":{
                        "from":"supply","to":"load","length_um":20000,"width_um":1000,
                        "thickness_um":20,"resistivity_nano_ohm_m":20,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let after = project
            .dc_copper_branch_report(2, "source", "feed")
            .unwrap();
        assert_eq!(before["resistance_nano_ohms"], 10000000);
        assert_eq!(after["resistance_nano_ohms"], 20000000);
    }

    fn dc_parallel_group_fixture() -> Project {
        use serde_json::json;
        let mut project = copper_branch_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_dc_copper_branch","network_id":"source","id":"return-feed","branch":{
                    "from":"load","to":"supply","length_um":10000,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20,
                }}),
                json!({"op":"set_dc_parallel_group","network_id":"source","id":"shared",
                    "group":{"branches":["feed","return-feed"]}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn two_equal_parallel_copper_paths_halve_resistance() {
        let project = dc_parallel_group_fixture();
        let report = project
            .dc_parallel_group_report(2, "source", "shared")
            .unwrap();
        assert_eq!(
            report["branch_resistances_nano_ohms"]["feed"].as_f64(),
            Some(10000000.0)
        );
        assert_eq!(
            report["branch_resistances_nano_ohms"]["return-feed"].as_f64(),
            Some(10000000.0)
        );
        assert_eq!(report["equivalent_nano_ohms"].as_f64(), Some(5000000.0));
    }

    #[test]
    fn dc_parallel_group_report_follows_undo_and_checkpoint_redo() {
        use serde_json::json;
        let mut project = dc_parallel_group_fixture();
        let before = project
            .dc_parallel_group_report(2, "source", "shared")
            .unwrap();
        project
            .apply(2, |board| {
                for id in ["feed", "return-feed"] {
                    let input = serde_json::from_value(json!({
                        "op":"set_dc_copper_branch","network_id":"source","id":id,"branch":{
                            "from":"supply","to":"load","length_um":20000,"width_um":1000,
                            "thickness_um":20,"resistivity_nano_ohm_m":20,
                        },
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        let after = project
            .dc_parallel_group_report(3, "source", "shared")
            .unwrap();
        assert_eq!(before["equivalent_nano_ohms"].as_f64(), Some(5000000.0));
        assert_eq!(after["equivalent_nano_ohms"].as_f64(), Some(10000000.0));
        project.checkpoint(3, "dc-reviewed".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .dc_parallel_group_report(project.head(), "source", "shared")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(
            undone["equivalent_nano_ohms"],
            before["equivalent_nano_ohms"]
        );
        assert_eq!(
            undone["branch_resistances_nano_ohms"],
            before["branch_resistances_nano_ohms"]
        );
        project.restore(project.head(), "dc-reviewed").unwrap();
        let restored = project
            .dc_parallel_group_report(project.head(), "source", "shared")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(
            restored["equivalent_nano_ohms"],
            after["equivalent_nano_ohms"]
        );
        assert_eq!(
            restored["branch_resistances_nano_ohms"],
            after["branch_resistances_nano_ohms"]
        );
    }

    fn dc_contact_fixture() -> Project {
        let mut project = copper_branch_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_contact_resistance","network_id":"source","id":"connector",
                    "contact":{"branch_id":"feed","resistance_nano_ohms":2000000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn connector_contact_adds_one_series_resistance_term() {
        let project = dc_contact_fixture();
        let report = project.dc_contact_report(2, "source", "connector").unwrap();
        assert_eq!(report["copper_nano_ohms"], 10000000);
        assert_eq!(
            report["series_contacts"],
            serde_json::json!([
                {"contact_id":"connector","resistance_nano_ohms":2000000}
            ])
        );
        assert_eq!(report["total_nano_ohms"], 12000000);
    }

    #[test]
    fn dc_contact_comparison_swaps_old_and_new_resistance() {
        let mut project = dc_contact_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_contact_resistance","network_id":"source","id":"connector",
                    "contact":{"branch_id":"feed","resistance_nano_ohms":3000000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_dc_contact(2, 3, "source", "connector")
            .unwrap();
        let reverse = project
            .compare_dc_contact(3, 2, "source", "connector")
            .unwrap();
        assert_eq!(forward["old"]["total_nano_ohms"], 12000000);
        assert_eq!(forward["new"]["total_nano_ohms"], 13000000);
        assert_eq!(
            forward["old"]["copper_nano_ohms"],
            forward["new"]["copper_nano_ohms"]
        );
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_dc_contact_names_the_missing_resistance() {
        let mut project = dc_contact_fixture();
        let before = project.dc_contact_report(2, "source", "connector").unwrap();
        let err = project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_contact_resistance","network_id":"source","id":"connector",
                    "contact":{"branch_id":"feed"},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("missing field `resistance_nano_ohms`"),
            "{err}"
        );
        assert_eq!(project.head(), 2);
        assert!(project.dc_contact_report(3, "source", "connector").is_err());
        assert_eq!(
            project.dc_contact_report(2, "source", "connector").unwrap(),
            before
        );
    }

    fn dc_temperature_fixture() -> Project {
        let mut project = copper_branch_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_temperature_model","network_id":"source","id":"reference",
                    "model":{"branch_id":"feed","coefficient_ppm_per_c":5000,
                        "reference_millic":20000,"temperature_millic":20000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn zero_temperature_change_preserves_the_copper_resistance() {
        let mut project = dc_temperature_fixture();
        let same = project
            .dc_temperature_report(2, "source", "reference")
            .unwrap();
        assert_eq!(same["delta_millic"], 0);
        assert_eq!(same["outcome"], "reference_temperature");
        assert_eq!(same["base_nano_ohms"], 10000000);
        assert_eq!(same["adjusted_nano_ohms"], same["base_nano_ohms"]);

        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_temperature_model","network_id":"source","id":"reference",
                    "model":{"branch_id":"feed","coefficient_ppm_per_c":5000,
                        "reference_millic":20000,"temperature_millic":40000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let warm = project
            .dc_temperature_report(3, "source", "reference")
            .unwrap();
        assert_eq!(warm["adjusted_nano_ohms"], 11000000);
    }

    #[test]
    fn dc_temperature_review_bytes_ignore_model_insertion_order() {
        fn review(records: [(&str, i32); 2]) -> serde_json::Value {
            let mut project = copper_branch_fixture();
            project
                .apply(1, |board| {
                    for (id, temperature) in records {
                        let input = serde_json::from_value(serde_json::json!({
                            "op":"set_dc_temperature_model","network_id":"source","id":id,
                            "model":{"branch_id":"feed","coefficient_ppm_per_c":5000,
                                "reference_millic":20000,"temperature_millic":temperature},
                        }))?;
                        crate::model::edit(board, input, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.dc_temperature_review(2, "source").unwrap()
        }
        let records = [("cold", 10000), ("warm", 40000)];
        let first = review(records);
        let second = review([records[1], records[0]]);
        assert_eq!(first["findings"][0]["model_id"], "cold");
        assert_eq!(first["findings"][1]["model_id"], "warm");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn dc_island_study_fixture() -> Project {
        use serde_json::json;
        let mut project = copper_branch_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_dc_copper_branch","network_id":"source","id":"island","branch":{
                    "from":"island-a","to":"island-b","length_um":10000,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20,
                }}),
                json!({"op":"set_dc_island_study","network_id":"source","id":"review",
                    "study":{"source_potentials_uv":{"supply":3300000}}}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn floating_dc_island_nodes_have_no_solved_voltage() {
        use serde_json::json;
        let project = dc_island_study_fixture();
        let report = project
            .dc_island_study_report(2, "source", "review")
            .unwrap();
        assert_eq!(report["floating_count"], 1);
        assert_eq!(
            report["components"],
            json!([
                {"nodes":["island-a","island-b"],"node_voltages_uv":{"island-a":null,"island-b":null},
                    "outcome":"floating"},
                {"nodes":["load","supply"],"node_voltages_uv":{"load":null,"supply":3300000},"outcome":"has_source"},
            ])
        );
    }

    fn dc_reference_fixture() -> Project {
        use serde_json::json;
        let mut project = dc_island_study_fixture();
        project
            .apply(2, |board| {
                for input in [
                    json!({"op":"set_dc_island_study","network_id":"source","id":"review",
                    "study":{"source_potentials_uv":{"supply":3300000,"island-a":1800000}}}),
                    json!({"op":"set_dc_reference_selection","network_id":"source","id":"refs",
                    "selection":{"study_id":"review","reference_nodes":["load"]}}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn two_disconnected_dc_sources_need_separate_reference_nodes() {
        use serde_json::json;
        let mut project = dc_reference_fixture();
        let missing = project.dc_reference_report(3, "source", "refs").unwrap();
        assert_eq!(missing["missing_reference_count"], 1);
        assert_eq!(missing["components"][0]["sources"], json!(["island-a"]));
        assert_eq!(missing["components"][0]["outcome"], "missing_reference");
        assert_eq!(missing["components"][1]["references"], json!(["load"]));
        project
            .apply(3, |board| {
                let input = serde_json::from_value(json!({
                    "op":"set_dc_reference_selection","network_id":"source","id":"refs",
                    "selection":{"study_id":"review","reference_nodes":["load","island-b"]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let ready = project.dc_reference_report(4, "source", "refs").unwrap();
        assert_eq!(ready["missing_reference_count"], 0);
        assert_eq!(ready["components"][0]["references"], json!(["island-b"]));
        assert_eq!(ready["outcome"], "ready");
    }

    fn dc_fixed_current_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"set_dc_copper_branch","network_id":"main","id":"feed","branch":{
                        "from":"supply","to":"load","length_um":100000,"width_um":1000,
                        "thickness_um":20,"resistivity_nano_ohm_m":20,
                    }}),
                    json!({"op":"set_dc_copper_branch","network_id":"main","id":"shunt","branch":{
                        "from":"supply","to":"ground","length_um":1000000,"width_um":1000,
                        "thickness_um":20,"resistivity_nano_ohm_m":20,
                    }}),
                    json!({"op":"set_dc_island_study","network_id":"main","id":"power",
                    "study":{"source_potentials_uv":{"supply":1000000}}}),
                    json!({"op":"set_dc_reference_selection","network_id":"main","id":"refs",
                    "selection":{"study_id":"power","reference_nodes":["ground"]}}),
                    json!({"op":"set_dc_fixed_current_study","network_id":"main","id":"loaded",
                    "study":{"selection_id":"refs","sinks_ua":{"load":1000000}}}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn one_ampere_sink_drops_one_hundred_millivolts_across_point_one_ohm() {
        let project = dc_fixed_current_fixture();
        let report = project
            .dc_fixed_current_report(1, "main", "loaded")
            .unwrap();
        let point = &report["operating_point"];
        assert_eq!(report["outcome"], "solved");
        assert_eq!(point["node_voltages_uv"]["ground"].as_f64(), Some(0.0));
        assert_eq!(
            point["node_voltages_uv"]["supply"].as_f64(),
            Some(1000000.0)
        );
        let load = point["node_voltages_uv"]["load"].as_f64().unwrap();
        assert!((load - 900000.0).abs() < 0.001, "{load}");
        let current = point["branch_currents"]["feed"]["current_ua"]
            .as_f64()
            .unwrap();
        assert!((current - 1000000.0).abs() < 0.001, "{current}");
    }

    #[test]
    fn dc_fixed_current_solution_follows_undo_and_checkpoint_redo() {
        let mut project = dc_fixed_current_fixture();
        let before = project
            .dc_fixed_current_report(1, "main", "loaded")
            .unwrap();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_fixed_current_study","network_id":"main","id":"loaded",
                    "study":{"selection_id":"refs","sinks_ua":{"load":500000}},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let after = project
            .dc_fixed_current_report(2, "main", "loaded")
            .unwrap();
        let load = |report: &serde_json::Value| {
            report["operating_point"]["node_voltages_uv"]["load"]
                .as_f64()
                .unwrap()
        };
        assert!((load(&before) - 900000.0).abs() < 0.001);
        assert!((load(&after) - 950000.0).abs() < 0.001);
        project
            .checkpoint(2, "operating-point-reviewed".into())
            .unwrap();
        project.undo(2).unwrap();
        let undone = project
            .dc_fixed_current_report(project.head(), "main", "loaded")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["operating_point"], before["operating_point"]);
        project
            .restore(project.head(), "operating-point-reviewed")
            .unwrap();
        let restored = project
            .dc_fixed_current_report(project.head(), "main", "loaded")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["operating_point"], after["operating_point"]);
    }

    fn dc_source_sharing_fixture() -> Project {
        use serde_json::json;
        let mut project = dc_fixed_current_fixture();
        project.apply(1, |board| {
            for (id, length) in [("alternate",100000),("long",200000)] {
                let input = serde_json::from_value(json!({
                    "op":"set_dc_copper_branch","network_id":"main","id":id,"branch":{
                        "from":"load","to":"supply","length_um":length,"width_um":1000,
                        "thickness_um":20,"resistivity_nano_ohm_m":20,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)?;
            }
            let input = serde_json::from_value(json!({
                "op":"set_dc_source_sharing","network_id":"main","id":"parallel","sharing":{
                    "study_id":"loaded","source_node":"supply","branches":["feed","alternate"],"tolerance_ua":1,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn equal_copper_branches_carry_equal_current_away_from_a_source() {
        let project = dc_source_sharing_fixture();
        let report = project
            .dc_source_sharing_report(2, "main", "parallel")
            .unwrap();
        assert_eq!(report["outcome"], "balanced");
        let first = report["outgoing_ua"]["feed"].as_f64().unwrap();
        let second = report["outgoing_ua"]["alternate"].as_f64().unwrap();
        assert!((first - 400000.0).abs() < 0.001, "{first}");
        assert!((first - second).abs() < 0.001, "{first} vs {second}");
    }

    #[test]
    fn dc_source_sharing_comparison_swaps_the_branch_selections_and_currents() {
        let mut project = dc_source_sharing_fixture();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_dc_source_sharing","network_id":"main","id":"parallel","sharing":{
                    "study_id":"loaded","source_node":"supply","branches":["feed","long"],"tolerance_ua":1,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_dc_source_sharing(2, 3, "main", "parallel")
            .unwrap();
        let reverse = project
            .compare_dc_source_sharing(3, 2, "main", "parallel")
            .unwrap();
        assert_eq!(
            forward["old"]["sharing"]["branches"],
            serde_json::json!(["alternate", "feed"])
        );
        assert_eq!(
            forward["new"]["sharing"]["branches"],
            serde_json::json!(["feed", "long"])
        );
        assert_eq!(forward["old"]["outcome"], "balanced");
        assert_eq!(forward["new"]["outcome"], "imbalanced");
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_dc_source_sharing_names_the_missing_branch_list() {
        let mut project = dc_source_sharing_fixture();
        let before = project
            .dc_source_sharing_report(2, "main", "parallel")
            .unwrap();
        let err = project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_source_sharing","network_id":"main","id":"parallel","sharing":{
                        "study_id":"loaded","source_node":"supply","tolerance_ua":1,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("missing field `branches`"),
            "{err}"
        );
        assert_eq!(project.head(), 2);
        assert!(
            project
                .dc_source_sharing_report(3, "main", "parallel")
                .is_err()
        );
        assert_eq!(
            project
                .dc_source_sharing_report(2, "main", "parallel")
                .unwrap(),
            before
        );
    }

    fn dc_voltage_limit_fixture() -> Project {
        let mut project = dc_fixed_current_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_voltage_limit","network_id":"main","id":"load-min",
                    "limit":{"study_id":"loaded","node":"load","minimum_uv":950000},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn a_remote_dc_load_can_fall_below_its_minimum_voltage() {
        let project = dc_voltage_limit_fixture();
        let report = project
            .dc_voltage_margin_report(2, "main", "load-min")
            .unwrap();
        assert_eq!(report["limit"]["node"], "load");
        assert_eq!(report["limit"]["minimum_uv"], 950000);
        assert_eq!(report["outcome"], "below_minimum");
        let margin = report["margin_uv"].as_f64().unwrap();
        assert!((margin + 50000.0).abs() < 0.001, "{margin}");
    }

    #[test]
    fn dc_voltage_review_bytes_are_independent_of_limit_insertion_order() {
        fn review(records: [(&str, i64); 2]) -> serde_json::Value {
            let mut project = dc_fixed_current_fixture();
            project
                .apply(1, |board| {
                    for (id, minimum_uv) in records {
                        let input = serde_json::from_value(serde_json::json!({
                            "op":"set_dc_voltage_limit","network_id":"main","id":id,
                            "limit":{"study_id":"loaded","node":"load","minimum_uv":minimum_uv},
                        }))?;
                        crate::model::edit(board, input, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.dc_voltage_margin_review(2, "main").unwrap()
        }
        let limits = [("minimum", 850000), ("strict", 950000)];
        let first = review(limits);
        let second = review([limits[1], limits[0]]);
        assert_eq!(first["checks"][0]["outcome"], "meets_minimum");
        assert_eq!(first["findings"][0]["limit_id"], "strict");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn dc_current_balance_fixture() -> Project {
        let mut project = dc_fixed_current_fixture();
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_dc_current_balance_check","network_id":"main","id":"source-check",
                "check":{"study_id":"loaded","source_node":"supply","expected_ua":2000000,"tolerance_ua":1},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn solved_branch_currents_sum_to_the_expected_source_current() {
        let project = dc_current_balance_fixture();
        let report = project
            .dc_current_balance_report(2, "main", "source-check")
            .unwrap();
        assert_eq!(report["outcome"], "balanced");
        let feed = report["branch_outgoing_ua"]["feed"].as_f64().unwrap();
        let shunt = report["branch_outgoing_ua"]["shunt"].as_f64().unwrap();
        let residual = report["residual_ua"].as_f64().unwrap();
        assert!((feed + shunt - 2000000.0).abs() < 0.001);
        assert!(residual.abs() < 0.001, "{residual}");
    }

    fn thermal_component_loss_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_thermal_component_loss","id":"regulator","loss":{
                        "component":"U1","input_uw":3000000,"output_uw":2000000,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn regulator_dissipates_its_input_minus_output_power() {
        let mut project = thermal_component_loss_fixture();
        let report = project
            .thermal_component_loss_report(1, "regulator")
            .unwrap();
        assert_eq!(report["loss"]["component"], "U1");
        assert_eq!(report["loss"]["input_uw"], 3000000);
        assert_eq!(report["loss"]["output_uw"], 2000000);
        assert_eq!(report["dissipated_uw"], 1000000);

        let invalid = serde_json::from_value(serde_json::json!({
            "op":"set_thermal_component_loss","id":"regulator","loss":{
                "component":"U1","input_uw":3000000,"output_uw":4000000,
            },
        }))
        .unwrap();
        assert!(
            project
                .apply(1, |board| crate::model::edit(
                    board,
                    invalid,
                    crate::parts::get
                ))
                .is_err()
        );
        assert_eq!(project.head(), 1);
        assert_eq!(
            project
                .thermal_component_loss_report(1, "regulator")
                .unwrap(),
            report
        );
    }

    fn thermal_ambient_fixture() -> Project {
        let mut project = thermal_component_loss_fixture();
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_ambient_scenario","id":"ambient","scenario":{
                    "loss_id":"regulator","ambient_millic":25000,"junction_to_ambient_mk_per_w":45000,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn ten_degree_ambient_rise_shifts_junction_temperature_equally() {
        let mut project = thermal_ambient_fixture();
        let before = project.thermal_ambient_report(2, "ambient").unwrap();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_ambient_scenario","id":"ambient","scenario":{
                    "loss_id":"regulator","ambient_millic":35000,"junction_to_ambient_mk_per_w":45000,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let after = project.thermal_ambient_report(3, "ambient").unwrap();
        assert_eq!(before["rise_mk"], 45000);
        assert_eq!(after["rise_mk"], before["rise_mk"]);
        assert_eq!(before["junction_millic"], 70000);
        assert_eq!(after["junction_millic"], 80000);
    }

    #[test]
    fn thermal_ambient_junction_estimate_follows_undo_and_checkpoint_redo() {
        let mut project = thermal_ambient_fixture();
        let before = project.thermal_ambient_report(2, "ambient").unwrap();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_ambient_scenario","id":"ambient","scenario":{
                    "loss_id":"regulator","ambient_millic":35000,"junction_to_ambient_mk_per_w":45000,
                },
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let after = project.thermal_ambient_report(3, "ambient").unwrap();
        assert_eq!(before["junction_millic"], 70000);
        assert_eq!(after["junction_millic"], 80000);
        project.checkpoint(3, "ambient-reviewed".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .thermal_ambient_report(project.head(), "ambient")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["scenario"], before["scenario"]);
        assert_eq!(undone["junction_millic"], before["junction_millic"]);
        project.restore(project.head(), "ambient-reviewed").unwrap();
        let restored = project
            .thermal_ambient_report(project.head(), "ambient")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["scenario"], after["scenario"]);
        assert_eq!(restored["junction_millic"], after["junction_millic"]);
    }

    fn thermal_resistance_chain_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_thermal_resistance_chain","id":"package","chain":{"segments":[
                        {"id":"junction-case","resistance_mk_per_w":5000},
                        {"id":"interface","resistance_mk_per_w":2000},
                        {"id":"sink","resistance_mk_per_w":18000},
                    ]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn series_thermal_resistances_add_in_the_authored_chain() {
        let project = thermal_resistance_chain_fixture();
        let report = project
            .thermal_resistance_chain_report(1, "package")
            .unwrap();
        assert_eq!(report["segments"][0]["id"], "junction-case");
        assert_eq!(report["segments"][1]["id"], "interface");
        assert_eq!(report["segments"][2]["id"], "sink");
        assert_eq!(report["total_mk_per_w"], 25000);
    }

    #[test]
    fn thermal_chain_comparison_swaps_segment_values_and_totals() {
        let mut project = thermal_resistance_chain_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_thermal_resistance_chain","id":"package","chain":{"segments":[
                        {"id":"junction-case","resistance_mk_per_w":5000},
                        {"id":"interface","resistance_mk_per_w":4000},
                        {"id":"sink","resistance_mk_per_w":18000},
                    ]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_thermal_resistance_chain(1, 2, "package")
            .unwrap();
        let reverse = project
            .compare_thermal_resistance_chain(2, 1, "package")
            .unwrap();
        assert_eq!(forward["old"]["total_mk_per_w"], 25000);
        assert_eq!(forward["new"]["total_mk_per_w"], 27000);
        assert_eq!(forward["old"]["segments"][1]["resistance_mk_per_w"], 2000);
        assert_eq!(forward["new"]["segments"][1]["resistance_mk_per_w"], 4000);
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
    }

    #[test]
    fn incomplete_thermal_chain_names_the_missing_series_resistance() {
        let mut project = thermal_resistance_chain_fixture();
        let before = project
            .thermal_resistance_chain_report(1, "package")
            .unwrap();
        let err = project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_resistance_chain","id":"package","chain":{"segments":[{"id":"junction-case"}]},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap_err();
        assert!(
            err.to_string()
                .contains("missing field `resistance_mk_per_w`"),
            "{err}"
        );
        assert_eq!(project.head(), 1);
        assert!(
            project
                .thermal_resistance_chain_report(2, "package")
                .is_err()
        );
        assert_eq!(
            project
                .thermal_resistance_chain_report(1, "package")
                .unwrap(),
            before
        );
    }

    fn thermal_shared_heatsink_fixture() -> Project {
        use serde_json::json;
        let mut project = thermal_component_loss_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_thermal_component_loss","id":"driver","loss":{
                    "component":"U2","input_uw":700000,"output_uw":200000,
                }}),
                json!({"op":"set_thermal_shared_heatsink","id":"common","heatsink":{
                    "loss_ids":["regulator","driver"],"ambient_millic":25000,"sink_to_ambient_mk_per_w":10000,
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn two_devices_heat_a_common_heatsink() {
        let project = thermal_shared_heatsink_fixture();
        let report = project.thermal_shared_heatsink_report(2, "common").unwrap();
        assert_eq!(
            report["loads"],
            serde_json::json!([
                {"loss_id":"driver","component":"U2","dissipated_uw":500000},
                {"loss_id":"regulator","component":"U1","dissipated_uw":1000000},
            ])
        );
        assert_eq!(report["total_uw"], 1500000);
        assert_eq!(report["rise_mk"], 15000);
        assert_eq!(report["sink_millic"], 40000);
    }

    #[test]
    fn shared_heatsink_review_bytes_ignore_independent_input_order() {
        fn review(ids: [&str; 2]) -> serde_json::Value {
            let mut project = thermal_shared_heatsink_fixture();
            project
                .apply(2, |board| {
                    for id in ids {
                        let input = serde_json::from_value(serde_json::json!({
                            "op":"set_thermal_shared_heatsink","id":id,
                            "heatsink":{"loss_ids":["driver","regulator"],"ambient_millic":25000,
                                "sink_to_ambient_mk_per_w":10000},
                        }))?;
                        crate::model::edit(board, input, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.thermal_shared_heatsink_review(3).unwrap()
        }
        let first = review(["alpha", "beta"]);
        let second = review(["beta", "alpha"]);
        assert_eq!(first["heatsinks"][0]["sink_id"], "alpha");
        assert_eq!(first["findings"][1]["sink_id"], "beta");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn thermal_temperature_margin_fixture() -> Project {
        let mut project = thermal_ambient_fixture();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_thermal_temperature_margin","id":"review","margin":{"scenario_id":"ambient"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn missing_maximum_junction_temperature_leaves_the_margin_unknown() {
        let mut project = thermal_temperature_margin_fixture();
        let report = project
            .thermal_temperature_margin_report(3, "review")
            .unwrap();
        assert_eq!(report["junction_millic"], 70000);
        assert_eq!(report["outcome"], "unknown_margin");
        assert!(report["maximum_millic"].is_null());
        assert!(report["margin_mk"].is_null());

        project
            .apply(3, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_thermal_temperature_margin","id":"review","margin":{
                        "scenario_id":"ambient","maximum_millic":80000,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let known = project
            .thermal_temperature_margin_report(4, "review")
            .unwrap();
        assert_eq!(known["margin_mk"], 10000);
        assert_eq!(known["outcome"], "within_maximum");
    }

    fn spice_local_model_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_spice_local_model_file","id":"amplifier","model":{"relative_path":"models/opamp.lib"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn spice_model_relative_path_resolves_after_moving_the_workspace() {
        let root = std::env::temp_dir().join(format!("etchline-spice-move-{}", std::process::id()));
        let original = root.join("before");
        let moved = root.join("after");
        fs::create_dir_all(original.join("models")).unwrap();
        fs::write(
            original.join("models/opamp.lib"),
            "* Project model fixture\n",
        )
        .unwrap();
        fs::write(
            original.join("board.etch"),
            serde_json::to_vec(&spice_local_model_fixture()).unwrap(),
        )
        .unwrap();
        fs::rename(original, &moved).unwrap();
        let path = moved.join("board.etch");
        let project = Project::read(&path).unwrap();
        let report = project
            .spice_local_model_file_report(1, &path, "amplifier")
            .unwrap();
        assert_eq!(report["relative_path"], "models/opamp.lib");
        assert_eq!(report["outcome"], "resolved");
        let resolved = crate::native_path::decode(&report["resolved_path"]).unwrap();
        assert_eq!(
            resolved.canonicalize().unwrap(),
            moved.join("models/opamp.lib").canonicalize().unwrap()
        );

        fs::remove_file(moved.join("models/opamp.lib")).unwrap();
        let missing = project
            .spice_local_model_file_report(1, &path, "amplifier")
            .unwrap();
        assert_eq!(missing["outcome"], "missing");
        fs::remove_dir_all(root).unwrap();
    }

    fn spice_subcircuit_fixture() -> Project {
        let mut project = spice_local_model_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_spice_subcircuit_binding","id":"U1","binding":{
                        "model_id":"amplifier","subcircuit":"Demo","terminals":["IN+","IN-","OUT"],
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn spice_subcircuit_detects_reversed_terminal_order() {
        let workspace = std::env::temp_dir().join(format!(
            "etchline-spice-terminal-order-{}",
            std::process::id()
        ));
        fs::create_dir_all(workspace.join("models")).unwrap();
        fs::write(
            workspace.join("models/opamp.lib"),
            "* fixture\n.SUBCKT demo IN- IN+\n+ OUT params: gain=2\n.ENDS\n",
        )
        .unwrap();
        let project = spice_subcircuit_fixture();
        let path = workspace.join("board.etch");
        let report = project.spice_subcircuit_report(2, &path, "U1").unwrap();
        assert_eq!(report["outcome"], "terminal_order_mismatch");
        assert_eq!(
            report["declared_terminals"],
            serde_json::json!(["IN-", "IN+", "OUT"])
        );
        fs::write(
            workspace.join("models/opamp.lib"),
            ".subckt Demo in+ in- out gain = 2\n.ends\n",
        )
        .unwrap();
        let matches = project.spice_subcircuit_report(2, &path, "U1").unwrap();
        assert_eq!(matches["outcome"], "matches");
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn spice_terminal_report_follows_undo_and_checkpoint_redo() {
        let mut project = spice_subcircuit_fixture();
        let workspace = std::env::temp_dir().join(format!(
            "etchline-spice-terminal-history-{}",
            std::process::id()
        ));
        fs::create_dir_all(workspace.join("models")).unwrap();
        fs::write(
            workspace.join("models/opamp.lib"),
            ".subckt Demo IN+ IN- OUT\n.ends\n",
        )
        .unwrap();
        let path = workspace.join("board.etch");
        let before = project.spice_subcircuit_report(2, &path, "U1").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_spice_subcircuit_binding","id":"U1","binding":{
                        "model_id":"amplifier","subcircuit":"Demo","terminals":["IN-","IN+","OUT"],
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let after = project.spice_subcircuit_report(3, &path, "U1").unwrap();
        assert_eq!(before["outcome"], "matches");
        assert_eq!(after["outcome"], "terminal_order_mismatch");
        project.checkpoint(3, "pin-order-reviewed".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .spice_subcircuit_report(project.head(), &path, "U1")
            .unwrap();
        assert_eq!(undone["revision"], project.head());
        assert_eq!(undone["binding"], before["binding"]);
        assert_eq!(undone["outcome"], before["outcome"]);
        project
            .restore(project.head(), "pin-order-reviewed")
            .unwrap();
        let restored = project
            .spice_subcircuit_report(project.head(), &path, "U1")
            .unwrap();
        assert_eq!(restored["revision"], project.head());
        assert_eq!(restored["binding"], after["binding"]);
        assert_eq!(restored["outcome"], after["outcome"]);
        fs::remove_dir_all(workspace).unwrap();
    }

    fn spice_corner_fixture() -> Project {
        let mut project = spice_local_model_fixture();
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_spice_corner_selection","id":"cpu","selection":{"model_id":"amplifier","corner":"slow"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    fn write_spice_corner_file(case: &str) -> std::path::PathBuf {
        let workspace = std::env::temp_dir().join(format!(
            "etchline-spice-corner-{case}-{}",
            std::process::id()
        ));
        fs::create_dir_all(workspace.join("models")).unwrap();
        let input = ".LIB Typical\n.ENDL Typical\n.lib fast\n.endl\n.lib external.lib slow\n";
        fs::write(workspace.join("models/opamp.lib"), input).unwrap();
        workspace
    }

    #[test]
    fn missing_slow_spice_corner_stays_unresolved() {
        let workspace = write_spice_corner_file("missing");
        let path = workspace.join("board.etch");
        let project = spice_corner_fixture();
        let report = project.spice_model_corner_report(2, &path, "cpu").unwrap();
        assert_eq!(report["outcome"], "unresolved_corner");
        assert_eq!(report["selection"]["corner"], "slow");
        assert_eq!(
            report["available_corners"],
            serde_json::json!(["fast", "typical"])
        );
        assert!(report["resolved_corner"].is_null());
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn spice_model_corner_comparison_swaps_old_and_new_choices() {
        let workspace = write_spice_corner_file("compare");
        let path = workspace.join("board.etch");
        let mut project = spice_corner_fixture();
        project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_spice_corner_selection","id":"cpu","selection":{"model_id":"amplifier","corner":"Typical"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_spice_model_corners(2, 3, &path, "cpu")
            .unwrap();
        let reverse = project
            .compare_spice_model_corners(3, 2, &path, "cpu")
            .unwrap();
        assert_eq!(forward["old"]["outcome"], "unresolved_corner");
        assert_eq!(forward["new"]["outcome"], "resolved");
        assert_eq!(forward["new"]["resolved_corner"], "Typical");
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn incomplete_spice_corner_selection_names_the_missing_corner() {
        let workspace = write_spice_corner_file("invalid");
        let path = workspace.join("board.etch");
        let mut project = spice_corner_fixture();
        let before = project.spice_model_corner_report(2, &path, "cpu").unwrap();
        let err = project.apply(2, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_spice_corner_selection","id":"cpu","selection":{"model_id":"amplifier"},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap_err();
        assert!(err.to_string().contains("missing field `corner`"), "{err}");
        assert_eq!(project.head(), 2);
        assert!(project.spice_model_corner_report(3, &path, "cpu").is_err());
        assert_eq!(
            project.spice_model_corner_report(2, &path, "cpu").unwrap(),
            before
        );
        fs::remove_dir_all(workspace).unwrap();
    }

    fn spice_include_graph_fixture() -> Project {
        use serde_json::json;
        let mut project = spice_local_model_fixture();
        project.apply(1, |board| {
            for input in [
                json!({"op":"set_spice_local_model_file","id":"bias","model":{"relative_path":"models/bias.lib"}}),
                json!({"op":"set_spice_include_graph","id":"main","graph":{
                    "includes":{"amplifier":["bias"],"bias":["amplifier"]},
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn recursive_spice_include_names_the_cycle_models() {
        let mut project = spice_include_graph_fixture();
        let report = project.spice_include_graph_report(2, "main").unwrap();
        assert_eq!(report["outcome"], "recursive_include");
        assert_eq!(
            report["cycle_models"],
            serde_json::json!(["amplifier", "bias"])
        );
        assert_eq!(report["include_order"], serde_json::json!([]));
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_spice_include_graph","id":"main","graph":{
                        "includes":{"amplifier":["bias"],"bias":[]},
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let resolved = project.spice_include_graph_report(3, "main").unwrap();
        assert_eq!(resolved["outcome"], "ordered");
        assert_eq!(
            resolved["include_order"],
            serde_json::json!(["bias", "amplifier"])
        );
    }

    #[test]
    fn spice_include_graph_review_bytes_ignore_independent_input_order() {
        fn review(ids: [&str; 2]) -> serde_json::Value {
            let mut project = spice_include_graph_fixture();
            project
                .apply(2, |board| {
                    for id in ids {
                        let input = serde_json::from_value(serde_json::json!({
                            "op":"set_spice_include_graph","id":id,"graph":{
                                "includes":{"amplifier":["bias"],"bias":["amplifier"]},
                            },
                        }))?;
                        crate::model::edit(board, input, crate::parts::get)?;
                    }
                    Ok(())
                })
                .unwrap();
            project.spice_include_graph_review(3).unwrap()
        }
        let first = review(["a", "z"]);
        let second = review(["z", "a"]);
        assert_eq!(first["graphs"][0]["graph_id"], "a");
        assert_eq!(first["findings"][2]["graph_id"], "z");
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&second).unwrap()
        );
    }

    fn spice_redistribution_fixture() -> Project {
        use serde_json::json;
        let mut project = spice_include_graph_fixture();
        project.apply(2, |board| {
            for input in [
                json!({"op":"set_spice_include_graph","id":"main","graph":{
                    "includes":{"amplifier":[],"bias":[]},
                }}),
                json!({"op":"set_spice_model_redistribution","model_id":"amplifier","redistribution":"shareable"}),
                json!({"op":"set_spice_model_redistribution","model_id":"bias","redistribution":"restricted"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn restricted_spice_model_is_omitted_from_shared_export_selection() {
        let workspace =
            std::env::temp_dir().join(format!("etchline-spice-share-{}", std::process::id()));
        fs::create_dir_all(workspace.join("models")).unwrap();
        fs::write(workspace.join("models/opamp.lib"), "* Shareable").unwrap();
        fs::write(workspace.join("models/bias.lib"), "* Restricted").unwrap();
        let path = workspace.join("board.etch");
        let project = spice_redistribution_fixture();
        let report = project.spice_shared_model_report(3, &path, "main").unwrap();
        assert_eq!(report["included_models"], serde_json::json!(["amplifier"]));
        assert_eq!(
            report["models"]["amplifier"]["archive_path"],
            "model-files/models/opamp.lib"
        );
        assert_eq!(report["models"]["bias"]["outcome"], "restricted");
        assert!(report["models"]["bias"]["archive_path"].is_null());
        fs::remove_dir_all(workspace).unwrap();
    }

    fn spice_ground_alias_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            board.nets.insert("AGND".into(), Default::default());
            board.nets.insert("DGND".into(), Default::default());
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_spice_ground_aliases","id":"nominal","aliases":{"nets":["DGND","AGND"]},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn spice_ground_aliases_map_each_declared_return_to_node_zero() {
        let project = spice_ground_alias_fixture();
        let report = project.spice_ground_alias_report(1, "nominal").unwrap();
        assert_eq!(report["revision"], 1);
        assert_eq!(
            report["nodes"],
            serde_json::json!([
                {"source_net":"AGND","resolved_net":"AGND","node":"0"},
                {"source_net":"DGND","resolved_net":"DGND","node":"0"},
            ])
        );
        assert!(project.spice_ground_alias_report(0, "nominal").is_err());
    }

    fn spice_passive_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for (component, exponent) in [("R1", 6), ("R2", -3)] {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_spice_passive_value","component":component,
                        "value":{"kind":"resistance","coefficient":1,"decimal_exponent":exponent},
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn spice_passive_encoding_distinguishes_megaohm_from_milliohm() {
        let project = spice_passive_fixture();
        let large = project.spice_passive_value_report(1, "R1").unwrap();
        let small = project.spice_passive_value_report(1, "R2").unwrap();
        assert_eq!(large["component"], "R1");
        assert_eq!(large["spice_value"], "1e6");
        assert_eq!(small["component"], "R2");
        assert_eq!(small["spice_value"], "1e-3");
        assert_eq!(large["unit"], "ohm");
        assert_eq!(small["unit"], "ohm");
    }

    #[test]
    fn spice_passive_value_follows_undo_and_checkpoint_redo() {
        let mut project = spice_passive_fixture();
        let first = project.spice_passive_value_report(1, "R1").unwrap();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_spice_passive_value","component":"R1",
                    "value":{"kind":"resistance","coefficient":22,"decimal_exponent":3},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.spice_passive_value_report(2, "R1").unwrap();
        assert_eq!(first["spice_value"], "1e6");
        assert_eq!(second["spice_value"], "22e3");
        project.checkpoint(2, "reviewed-value".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .spice_passive_value_report(project.head(), "R1")
            .unwrap();
        project.restore(project.head(), "reviewed-value").unwrap();
        let redone = project
            .spice_passive_value_report(project.head(), "R1")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn spice_controlled_source_input(gain: i64) -> serde_json::Value {
        serde_json::json!({
            "op":"set_spice_controlled_source","id":"amp","source":{
                "kind":"voltage_controlled_voltage",
                "output":{"positive":"OUT","negative":"RET"},
                "control":{"positive":"HIGH","negative":"LOW"},
                "gain_coefficient":gain,"gain_decimal_exponent":-1,
            },
        })
    }

    fn spice_controlled_source_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for net in ["OUT", "RET", "HIGH", "LOW"] {
                    board.nets.insert(net.into(), Default::default());
                }
                let input = serde_json::from_value(spice_controlled_source_input(-25))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn spice_controlled_source_preserves_terminal_and_gain_polarity() {
        let mut project = spice_controlled_source_fixture();
        let negative = project
            .spice_controlled_source_report(1, "amp", None)
            .unwrap();
        assert_eq!(
            negative["line"],
            "E616d70 n4f5554 n524554 n48494748 n4c4f57 -25e-1"
        );
        project
            .apply(1, |board| {
                let mut input = spice_controlled_source_input(25);
                input["source"]["kind"] = serde_json::json!("voltage_controlled_current");
                input["source"]["control"] =
                    serde_json::json!({"positive":"LOW","negative":"HIGH"});
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
        let positive = project
            .spice_controlled_source_report(2, "amp", None)
            .unwrap();
        assert_eq!(
            positive["line"],
            "G616d70 n4f5554 n524554 n4c4f57 n48494748 25e-1"
        );
    }

    #[test]
    fn spice_controlled_source_comparison_swaps_reports_in_both_directions() {
        let mut project = spice_controlled_source_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(spice_controlled_source_input(17))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_spice_controlled_source_reports(1, 2, "amp")
            .unwrap();
        let reverse = project
            .compare_spice_controlled_source_reports(2, 1, "amp")
            .unwrap();
        assert_eq!(forward["source_id"], "amp");
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["source"]["gain_coefficient"], -25);
        assert_eq!(forward["new"]["source"]["gain_coefficient"], 17);
        assert_eq!(forward["old"]["terminals"], forward["new"]["terminals"]);
    }

    #[test]
    fn incomplete_spice_controlled_source_names_each_missing_input() {
        let mut project = spice_controlled_source_fixture();
        let before = project
            .spice_controlled_source_report(1, "amp", None)
            .unwrap();
        for field in ["gain_coefficient", "control", "output"] {
            let mut input = spice_controlled_source_input(17);
            input["source"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(1, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 1);
            assert!(
                project
                    .spice_controlled_source_report(2, "amp", None)
                    .is_err()
            );
            assert_eq!(
                project
                    .spice_controlled_source_report(1, "amp", None)
                    .unwrap(),
                before
            );
        }
    }

    fn spice_hierarchical_subcircuit_fixture(reverse: bool) -> Project {
        use serde_json::json;
        let mut project = nested_block_fixture();
        project.apply(1, |board| {
            board.nets.insert("SUPPLY".into(), Default::default());
            for input in [
                json!({"op":"set_spice_local_model_file","id":"model","model":{"relative_path":"model.lib"}}),
                json!({"op":"set_spice_subcircuit_binding","id":"cell","binding":{
                    "model_id":"model","subcircuit":"DemoCell","terminals":["VDD","VSS"]
                }}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            let mut names = ["A", "B"];
            if reverse {
                names.reverse();
            }
            for name in names {
                let input = serde_json::from_value(json!({
                    "op":"set_spice_hierarchical_subcircuit","id":name,"instance":{
                        "path":format!("root/{name}/stage"),"binding_id":"cell","nets":["SUPPLY","0"],
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn spice_subcircuit_instances_use_distinct_names_for_distinct_paths() {
        let project = spice_hierarchical_subcircuit_fixture(false);
        let report = project
            .spice_hierarchical_subcircuit_report(2, None)
            .unwrap();
        let a = &report["instances"][0];
        let b = &report["instances"][1];
        assert_eq!(a["path"], "root/A/stage");
        assert_eq!(b["path"], "root/B/stage");
        assert_eq!(a["instance"], "X726f6f742f412f7374616765");
        assert_eq!(b["instance"], "X726f6f742f422f7374616765");
        assert_eq!(
            a["line"],
            "X726f6f742f412f7374616765 n535550504c59 0 DemoCell"
        );
        assert_eq!(
            b["line"],
            "X726f6f742f422f7374616765 n535550504c59 0 DemoCell"
        );
    }

    #[test]
    fn spice_hierarchical_subcircuit_review_bytes_ignore_independent_order() {
        let report = |reverse| {
            let project = spice_hierarchical_subcircuit_fixture(reverse);
            let review = project.spice_hierarchical_subcircuit_review(2).unwrap();
            assert_eq!(review["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&review).unwrap()
        };
        assert_eq!(report(false), report(true));
    }

    fn spice_simulation_exclusion_fixture() -> Project {
        use serde_json::json;
        let mut project = spice_controlled_source_fixture();
        project
            .apply(1, |board| {
                for input in [
                    json!({"op":"hole","id":"H1","at":[10.0,10.0],"diameter":3.0}),
                    json!({"op":"set_spice_simulation_exclusion","id":"mounting","exclusion":{
                        "target":"mechanical_hole","target_id":"H1","reason":"Enclosure mounting",
                    }}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn spice_simulation_exclusions_omit_holes_and_explicitly_excluded_sources() {
        let mut project = spice_simulation_exclusion_fixture();
        let report = project.spice_simulation_exclusion_report(2).unwrap();
        assert_eq!(report["exclusions"][0]["record"]["target_id"], "H1");
        assert_eq!(report["exclusions"][0]["outcome"], "geometry_only");
        let devices = report["controlled_sources"].as_array().unwrap();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0]["source_id"], "amp");
        assert_eq!(
            devices[0]["line"],
            "E616d70 n4f5554 n524554 n48494748 n4c4f57 -25e-1"
        );
        assert!(report["subcircuits"].as_array().unwrap().is_empty());
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_spice_simulation_exclusion","id":"model-disabled","exclusion":{
                        "target":"controlled_source","target_id":"amp","reason":"Case under review",
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let updated = project.spice_simulation_exclusion_report(3).unwrap();
        assert!(updated["controlled_sources"].as_array().unwrap().is_empty());
        assert_eq!(updated["exclusions"][0]["outcome"], "omitted_device");
    }

    fn dc_sweep_experiment_fixture(start: i64, stop: i64, step: i64) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_dc_sweep","id":"voltage","sweep":{
                        "source":"V1","start_uv":start,"stop_uv":stop,"step_uv":step,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn dc_sweep_quarter_volt_grid_includes_both_endpoints_once() {
        let ascending = dc_sweep_experiment_fixture(0, 1_000_000, 250_000);
        assert_eq!(
            ascending.dc_sweep_report(1, "voltage").unwrap()["points_uv"],
            serde_json::json!([0, 250_000, 500_000, 750_000, 1_000_000])
        );
        let descending = dc_sweep_experiment_fixture(1_000_000, 0, -250_000);
        assert_eq!(
            descending.dc_sweep_report(1, "voltage").unwrap()["points_uv"],
            serde_json::json!([1_000_000, 750_000, 500_000, 250_000, 0])
        );
        let unaligned = dc_sweep_experiment_fixture(0, 1_000_000, 300_000);
        assert!(
            unaligned
                .dc_sweep_report(1, "voltage")
                .unwrap_err()
                .to_string()
                .contains("align")
        );
        let huge = dc_sweep_experiment_fixture(i64::MIN, i64::MAX, 1);
        assert!(
            huge.dc_sweep_report(1, "voltage")
                .unwrap_err()
                .to_string()
                .contains("limited")
        );
    }

    fn ac_decade_experiment_fixture(start: u64, stop: u64, density: u16) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_ac_decades","id":"frequency","sweep":{
                        "start_mhz":start,"stop_mhz":stop,"points_per_decade":density,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn ac_decade_grid_includes_each_frequency_endpoint_once() {
        let aligned = ac_decade_experiment_fixture(1_000, 100_000, 1);
        assert_eq!(
            aligned.ac_decades_report(1, "frequency").unwrap()["points_mhz"],
            serde_json::json!([1_000, 10_000, 100_000])
        );
        let clipped = ac_decade_experiment_fixture(1_000, 60_000, 1);
        assert_eq!(
            clipped.ac_decades_report(1, "frequency").unwrap()["points_mhz"],
            serde_json::json!([1_000, 10_000, 60_000])
        );
        let rounded = ac_decade_experiment_fixture(1, 2, 100);
        assert_eq!(
            rounded.ac_decades_report(1, "frequency").unwrap()["points_mhz"],
            serde_json::json!([1, 2])
        );
    }

    #[test]
    fn ac_decade_grid_follows_undo_and_checkpoint_redo() {
        let mut project = ac_decade_experiment_fixture(1_000, 10_000, 1);
        let first = project.ac_decades_report(1, "frequency").unwrap();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_ac_decades","id":"frequency","sweep":{
                        "start_mhz":1_000,"stop_mhz":100_000,"points_per_decade":1,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.ac_decades_report(2, "frequency").unwrap();
        assert_eq!(first["points_mhz"], serde_json::json!([1_000, 10_000]));
        assert_eq!(
            second["points_mhz"],
            serde_json::json!([1_000, 10_000, 100_000])
        );
        project.checkpoint(2, "reviewed-frequency".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project
            .ac_decades_report(project.head(), "frequency")
            .unwrap();
        project
            .restore(project.head(), "reviewed-frequency")
            .unwrap();
        let redone = project
            .ac_decades_report(project.head(), "frequency")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn transient_experiment_fixture(stop_ns: u64, step_ns: u64) -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_transient_sampling","id":"startup","sampling":{"stop_ns":stop_ns,"step_ns":step_ns},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn transient_sampling_rejects_stop_times_shorter_than_a_step() {
        let invalid = transient_experiment_fixture(3, 4);
        let error = invalid.transient_sampling_report(1, "startup").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("stop_ns cannot be shorter than step_ns")
        );
        let partial = transient_experiment_fixture(7, 3);
        assert_eq!(
            partial.transient_sampling_report(1, "startup").unwrap()["points_ns"],
            serde_json::json!([0, 3, 6, 7])
        );
        let aligned = transient_experiment_fixture(6, 3);
        assert_eq!(
            aligned.transient_sampling_report(1, "startup").unwrap()["points_ns"],
            serde_json::json!([0, 3, 6])
        );
    }

    #[test]
    fn transient_sampling_comparison_swaps_each_revision_and_grid() {
        let mut project = transient_experiment_fixture(6, 3);
        project.apply(1, |board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_transient_sampling","id":"startup","sampling":{"stop_ns":6,"step_ns":2},
            }))?;
            crate::model::edit(board, input, crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_transient_sampling_reports(1, 2, "startup")
            .unwrap();
        let reverse = project
            .compare_transient_sampling_reports(2, 1, "startup")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["points_ns"], serde_json::json!([0, 3, 6]));
        assert_eq!(forward["new"]["points_ns"], serde_json::json!([0, 2, 4, 6]));
    }

    #[test]
    fn incomplete_transient_sampling_identifies_the_missing_time() {
        let mut project = transient_experiment_fixture(6, 3);
        let before = project.transient_sampling_report(1, "startup").unwrap();
        for (field, sampling) in [
            ("step_ns", serde_json::json!({"stop_ns":9})),
            ("stop_ns", serde_json::json!({"step_ns":4})),
        ] {
            let error = project
                .apply(1, |board| {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_transient_sampling","id":"startup","sampling":sampling,
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 1);
            assert!(project.transient_sampling_report(2, "startup").is_err());
            assert_eq!(
                project.transient_sampling_report(1, "startup").unwrap(),
                before
            );
        }
    }

    fn parameter_experiment_fixture(reverse: bool) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let mut values = [10, 20];
                let mut corners = ["cold", "hot", "typical"];
                if reverse {
                    values.reverse();
                    corners.reverse();
                }
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_experiment_parameter_plan","id":"bias","plan":{
                        "parameter_values":{"bias_mv":values},"corners":corners,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn experiment_parameters_cross_two_values_with_three_corners() {
        let project = parameter_experiment_fixture(false);
        let report = project.experiment_parameter_plan_report(1, "bias").unwrap();
        assert_eq!(report["job_count"], 6);
        let jobs = report["jobs"].as_array().unwrap();
        let ids: Vec<_> = jobs.iter().map(|job| job["id"].as_str().unwrap()).collect();
        assert_eq!(
            ids,
            [
                "cold/bias_mv=10",
                "cold/bias_mv=20",
                "hot/bias_mv=10",
                "hot/bias_mv=20",
                "typical/bias_mv=10",
                "typical/bias_mv=20",
            ]
        );
    }

    #[test]
    fn experiment_parameter_plan_review_bytes_ignore_input_order() {
        let first = parameter_experiment_fixture(false)
            .experiment_parameter_plan_review(1, "bias")
            .unwrap();
        let reversed = parameter_experiment_fixture(true)
            .experiment_parameter_plan_review(1, "bias")
            .unwrap();
        assert_eq!(first["report"]["job_count"], 6);
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&reversed).unwrap()
        );
    }

    fn experiment_run_fixture() -> Project {
        let mut project = parameter_experiment_fixture(false);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"record_experiment_run","id":"batch","plan_id":"bias",
                    "completed_jobs":["cold/bias_mv=10","typical/bias_mv=20"],
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn experiment_cancellation_preserves_completed_jobs_and_frozen_inputs() {
        let mut project = experiment_run_fixture();
        let before = project.experiment_run_report(2, "batch").unwrap();
        assert_eq!(before["outcome"], "pending");
        project.apply(2, |board| {
            for input in [
                serde_json::json!({"op":"set_experiment_parameter_plan","id":"bias","plan":{
                    "corners":["late"],"parameter_values":{"bias_mv":[99]},
                }}),
                serde_json::json!({"op":"cancel_experiment_run","id":"batch","reason":"Bench unavailable"}),
            ] {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        let after = project.experiment_run_report(3, "batch").unwrap();
        assert_eq!(after["outcome"], "cancelled");
        assert_eq!(after["cancellation_reason"], "Bench unavailable");
        let before = before["jobs"].as_array().unwrap();
        let after = after["jobs"].as_array().unwrap();
        assert_eq!(after.len(), 6);
        for (old, new) in before.iter().zip(after) {
            assert_eq!(old["job"], new["job"]);
            assert_eq!(
                new["status"],
                if old["status"] == "completed" {
                    "completed"
                } else {
                    "cancelled"
                }
            );
        }
        assert_eq!(
            after
                .iter()
                .filter(|job| job["status"] == "completed")
                .count(),
            2
        );
    }

    fn voltage_trace_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_voltage_trace","id":"rail","trace":{"unit":"mV","samples":[
                        {"time_ns":2,"value":-250},{"time_ns":12,"value":1250},
                    ]},
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn waveform_millivolts_normalize_to_exact_volts() {
        let project = voltage_trace_fixture();
        let report = project.voltage_trace_report(1, "rail").unwrap();
        assert_eq!(report["trace_id"], "rail");
        assert_eq!(report["source_unit"], "mV");
        assert_eq!(report["normalized_unit"], "V");
        assert_eq!(
            report["samples"],
            serde_json::json!([
                {"time_ns":2,"value_uv":-250_000,"volts":"-0.25"},
                {"time_ns":12,"value_uv":1_250_000,"volts":"1.25"},
            ])
        );
    }

    fn waveform_crossing_fixture() -> Project {
        let mut project = voltage_trace_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_waveform_crossing","id":"half","crossing":{
                        "trace_id":"rail","threshold_uv":500_000,"edge":"rising",
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn waveform_mid_step_rising_edge_interpolates_halfway() {
        let project = waveform_crossing_fixture();
        let report = project.waveform_crossing_report(2, "half").unwrap();
        assert_eq!(report["trace_id"], "rail");
        assert_eq!(report["threshold_uv"], 500_000);
        assert_eq!(report["times_ps"], serde_json::json!([7000]));
    }

    #[test]
    fn waveform_crossing_measurement_follows_undo_and_checkpoint_redo() {
        let mut project = waveform_crossing_fixture();
        let first = project.waveform_crossing_report(2, "half").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_waveform_crossing","id":"half","crossing":{
                        "trace_id":"rail","threshold_uv":800_000,"edge":"rising",
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.waveform_crossing_report(3, "half").unwrap();
        assert_eq!(first["times_ps"], serde_json::json!([7000]));
        assert_eq!(second["times_ps"], serde_json::json!([9000]));
        project.checkpoint(3, "reviewed-crossing".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .waveform_crossing_report(project.head(), "half")
            .unwrap();
        project
            .restore(project.head(), "reviewed-crossing")
            .unwrap();
        let redone = project
            .waveform_crossing_report(project.head(), "half")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn waveform_pulse_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0, |board| {
            for input in [
                serde_json::json!({"op":"set_voltage_trace","id":"rail","trace":{"unit":"V","samples":[
                    {"time_ns":0,"value":0},{"time_ns":10,"value":1},
                    {"time_ns":20,"value":0},{"time_ns":30,"value":1},
                ]}}),
                serde_json::json!({"op":"set_waveform_pulse_width","id":"active","pulse":{
                    "trace_id":"rail","threshold_uv":500_000,
                }}),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn waveform_unfinished_pulse_has_no_end_or_width() {
        let project = waveform_pulse_fixture();
        let report = project.waveform_pulse_width_report(1, "active").unwrap();
        assert_eq!(
            report["pulses"],
            serde_json::json!([
                {"start_ps":5000,"end_ps":15000,"width_ps":10000,"outcome":"complete"},
                {"start_ps":25000,"end_ps":null,"width_ps":null,"outcome":"open"},
            ])
        );
    }

    #[test]
    fn waveform_pulse_width_comparison_swaps_the_old_and_new_measurements() {
        let mut project = waveform_pulse_fixture();
        project.apply(1,|board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_waveform_pulse_width","id":"active","pulse":{"trace_id":"rail","threshold_uv":250_000},
            }))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_waveform_pulse_width_reports(1, 2, "active")
            .unwrap();
        let reverse = project
            .compare_waveform_pulse_width_reports(2, 1, "active")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["pulses"][0]["width_ps"], 10_000);
        assert_eq!(forward["new"]["pulses"][0]["width_ps"], 15_000);
        assert!(forward["new"]["pulses"][1]["width_ps"].is_null());
    }

    #[test]
    fn waveform_incomplete_pulse_measurement_identifies_its_missing_field() {
        let mut project = waveform_pulse_fixture();
        let before = project.waveform_pulse_width_report(1, "active").unwrap();
        for (field, pulse) in [
            ("trace_id", serde_json::json!({"threshold_uv":250_000})),
            ("threshold_uv", serde_json::json!({"trace_id":"rail"})),
        ] {
            let error = project
                .apply(1, |board| {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_waveform_pulse_width","id":"active","pulse":pulse,
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 1);
            assert!(project.waveform_pulse_width_report(2, "active").is_err());
            assert_eq!(
                project.waveform_pulse_width_report(1, "active").unwrap(),
                before
            );
        }
    }

    fn waveform_settling_fixture(reverse: bool) -> Project {
        let mut project = Project::default();
        project.apply(0,|board| {
            let trace = serde_json::from_value(serde_json::json!({
                "op":"set_voltage_trace","id":"rail","trace":{"unit":"mV","samples":[
                    {"time_ns":0,"value":0},{"time_ns":10,"value":1000},
                    {"time_ns":20,"value":1000},{"time_ns":30,"value":1050},
                    {"time_ns":40,"value":1000},{"time_ns":50,"value":1000},
                ]},
            }))?;
            crate::model::edit(board,trace,crate::parts::get)?;
            let mut records = [("short",10),("long",15)];
            if reverse {
                records.reverse();
            }
            for (name,dwell) in records {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_waveform_settling_check","id":name,"check":{
                        "trace_id":"rail","target_uv":1_000_000,"tolerance_uv":25_000,"dwell_ns":dwell,
                    },
                }))?;
                crate::model::edit(board,input,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn waveform_late_excursion_resets_the_settling_window() {
        let project = waveform_settling_fixture(false);
        let reports = project.waveform_settling_reports(1).unwrap();
        assert_eq!(reports[0]["check_id"], "long");
        assert_eq!(reports[0]["last_excursion_ns"], 30);
        assert_eq!(reports[0]["window_start_ns"], 40);
        assert!(reports[0]["settled_at_ns"].is_null());
        assert_eq!(reports[0]["outcome"], "unconfirmed");
        assert_eq!(reports[1]["check_id"], "short");
        assert_eq!(reports[1]["settled_at_ns"], 40);
        assert_eq!(reports[1]["observed_until_ns"], 50);
        assert_eq!(reports[1]["outcome"], "settled");
    }

    #[test]
    fn waveform_settling_review_bytes_ignore_independent_input_order() {
        let report = |reverse| {
            let review = waveform_settling_fixture(reverse)
                .waveform_settling_review(1)
                .unwrap();
            assert_eq!(review["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&review).unwrap()
        };
        assert_eq!(report(false), report(true));
    }

    fn waveform_alignment_fixture(observed_value: i64) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for (trace,crossing,start,value) in [
                ("reference","reference-edge",10,1),("observed","observed-edge",0,observed_value),
            ] {
                for input in [
                    json!({"op":"set_voltage_trace","id":trace,"trace":{"unit":"V","samples":[
                        {"time_ns":start,"value":0},{"time_ns":start + 10,"value":value},
                    ]}}),
                    json!({"op":"set_waveform_crossing","id":crossing,"crossing":{
                        "trace_id":trace,"threshold_uv":500_000,"edge":"rising",
                    }}),
                ] {
                    crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
                }
            }
            let input = serde_json::from_value(json!({"op":"set_waveform_alignment","id":"trigger","alignment":{
                "reference_crossing_id":"reference-edge","observed_crossing_id":"observed-edge",
            }}))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn waveform_delayed_reference_aligns_at_the_observed_trigger() {
        let project = waveform_alignment_fixture(1);
        let report = project.waveform_alignment_report(1, "trigger").unwrap();
        assert_eq!(report["outcome"], "aligned");
        assert_eq!(report["reference_trigger_ps"], 15_000);
        assert_eq!(report["observed_trigger_ps"], 5000);
        assert_eq!(
            report["aligned_reference_trigger_ps"],
            report["observed_trigger_ps"]
        );
        assert_eq!(report["offset_ps"], -10_000);
        assert_eq!(
            report["aligned_reference_sample_times_ps"],
            serde_json::json!([0, 10_000])
        );
        let missing = waveform_alignment_fixture(0)
            .waveform_alignment_report(1, "trigger")
            .unwrap();
        assert_eq!(missing["outcome"], "trigger_missing");
        assert!(missing["offset_ps"].is_null());
        assert!(missing["aligned_reference_sample_times_ps"].is_null());
    }

    fn tolerance_range_fixture(nominal: u64, tolerance_ppm: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_component_tolerance","component":"R1","range":{
                        "unit":"microohm","nominal":nominal,"tolerance_ppm":tolerance_ppm,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn component_tolerance_bounds_a_hundred_ohm_part_to_ninety_five_and_one_hundred_five() {
        let project = tolerance_range_fixture(100_000_000, 50_000);
        let report = project.component_tolerance_report(1, "R1").unwrap();
        assert_eq!(report["component"], "R1");
        assert_eq!(report["unit"], "microohm");
        assert_eq!(report["lower"], 95_000_000);
        assert_eq!(report["upper"], 105_000_000);
        let fraction = tolerance_range_fixture(3, 1)
            .component_tolerance_report(1, "R1")
            .unwrap();
        assert_eq!(fraction["lower"], 2);
        assert_eq!(fraction["upper"], 4);
    }

    fn correlated_tolerance_fixture() -> Project {
        let mut project = tolerance_range_fixture(100_000_000, 50_000);
        project
            .apply(1, |board| {
                for input in [
                    serde_json::json!({"op":"set_component_tolerance","component":"R2","range":{
                        "unit":"microohm","nominal":100_000_000,"tolerance_ppm":50_000,
                    }}),
                    serde_json::json!({"op":"set_correlated_tolerance","id":"matched","variation":{
                        "members":["R2","R1"],"position_ppm":500_000,
                    }}),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn correlated_tolerance_moves_matched_resistors_together() {
        let mut project = correlated_tolerance_fixture();
        let first = project.correlated_tolerance_report(2, "matched").unwrap();
        assert_eq!(first["position_ppm"], 500_000);
        assert_eq!(first["members"][0]["component"], "R1");
        assert_eq!(first["members"][1]["component"], "R2");
        assert_eq!(first["members"][0]["value"], 102_500_000);
        assert_eq!(first["members"][1]["value"], 102_500_000);
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_correlated_tolerance","id":"matched","variation":{
                        "members":["R1","R2"],"position_ppm":-500_000,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.correlated_tolerance_report(3, "matched").unwrap();
        assert_eq!(second["members"][0]["value"], 97_500_000);
        assert_eq!(second["members"][1]["value"], 97_500_000);
    }

    #[test]
    fn correlated_tolerance_follows_undo_and_checkpoint_redo() {
        let mut project = correlated_tolerance_fixture();
        let first = project.correlated_tolerance_report(2, "matched").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_correlated_tolerance","id":"matched","variation":{
                        "members":["R1","R2"],"position_ppm":-500_000,
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.correlated_tolerance_report(3, "matched").unwrap();
        assert_eq!(first["members"][0]["value"], 102_500_000);
        assert_eq!(second["members"][0]["value"], 97_500_000);
        project.checkpoint(3, "reviewed-variation".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .correlated_tolerance_report(project.head(), "matched")
            .unwrap();
        project
            .restore(project.head(), "reviewed-variation")
            .unwrap();
        let redone = project
            .correlated_tolerance_report(project.head(), "matched")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn tolerance_sample_fixture(seed: u64) -> Project {
        let mut project = correlated_tolerance_fixture();
        project.apply(2,|board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_tolerance_sample_set","id":"probe","samples":{
                    "variation_id":"matched","seed":seed,"sample_count":4,"algorithm":"splitmix64_v1",
                },
            }))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn seeded_tolerance_draws_are_stable_and_keep_matched_values_together() {
        let first = tolerance_sample_fixture(17)
            .tolerance_sample_set_report(3, "probe")
            .unwrap();
        let repeat = tolerance_sample_fixture(17)
            .tolerance_sample_set_report(3, "probe")
            .unwrap();
        let other = tolerance_sample_fixture(18)
            .tolerance_sample_set_report(3, "probe")
            .unwrap();
        assert_eq!(first, repeat);
        assert_ne!(first["draws"], other["draws"]);
        let draws = first["draws"].as_array().unwrap();
        let positions: Vec<_> = draws
            .iter()
            .map(|draw| draw["position_ppm"].as_i64().unwrap())
            .collect();
        assert_eq!(positions, [4042, -217_133, -343_341, -552_208]);
        for draw in draws {
            assert_eq!(draw["values"]["R1"], draw["values"]["R2"]);
            let value = draw["values"]["R1"].as_u64().unwrap();
            assert!((95_000_000..=105_000_000).contains(&value));
        }
    }

    #[test]
    fn tolerance_sample_comparison_swaps_seeds_and_draws() {
        let mut project = tolerance_sample_fixture(17);
        project.apply(3,|board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_tolerance_sample_set","id":"probe","samples":{
                    "variation_id":"matched","seed":18,"sample_count":4,"algorithm":"splitmix64_v1",
                },
            }))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        let forward = project
            .compare_tolerance_sample_sets(3, 4, "probe")
            .unwrap();
        let reverse = project
            .compare_tolerance_sample_sets(4, 3, "probe")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["inputs"]["seed"], 17);
        assert_eq!(forward["new"]["inputs"]["seed"], 18);
        assert_ne!(forward["old"]["draws"], forward["new"]["draws"]);
    }

    #[test]
    fn incomplete_tolerance_sample_set_names_each_missing_field() {
        let mut project = tolerance_sample_fixture(17);
        let before = project.tolerance_sample_set_report(3, "probe").unwrap();
        for field in ["seed", "sample_count", "variation_id", "algorithm"] {
            let mut samples = serde_json::json!({
                "variation_id":"matched","seed":18,"sample_count":4,"algorithm":"splitmix64_v1",
            });
            samples.as_object_mut().unwrap().remove(field);
            let error = project
                .apply(3, |board| {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_tolerance_sample_set","id":"probe","samples":samples,
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 3);
            assert!(project.tolerance_sample_set_report(4, "probe").is_err());
            assert_eq!(
                project.tolerance_sample_set_report(3, "probe").unwrap(),
                before
            );
        }
    }

    fn tolerance_corner_fixture(reverse: bool) -> Project {
        let mut project = tolerance_range_fixture(100_000_000, 50_000);
        project.apply(1,|board| {
            let mut corners = [("min",95_000_000),("alias",95_000_000),("max",105_000_000)];
            if reverse {
                corners.reverse();
            }
            let corners = corners.into_iter().map(|(name,value)| format!(r#""{name}":{{"R1":{value}}}"#))
                .collect::<Vec<_>>().join(",");
            let input = serde_json::from_str(&format!(
                r#"{{"op":"set_tolerance_corner_plan","id":"resistor","plan":{{"corners":{{{corners}}}}}}}"#,
            ))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn duplicate_tolerance_endpoints_share_one_run_and_keep_source_ids() {
        let project = tolerance_corner_fixture(false);
        let report = project.tolerance_corner_plan_report(2, "resistor").unwrap();
        assert_eq!(report["source_corner_count"], 3);
        assert_eq!(report["run_count"], 2);
        assert_eq!(
            report["runs"],
            serde_json::json!([
                {"values":{"R1":95_000_000},"source_corner_ids":["alias","min"]},
                {"values":{"R1":105_000_000},"source_corner_ids":["max"]},
            ])
        );
    }

    #[test]
    fn tolerance_corner_review_bytes_ignore_independent_corner_order() {
        let review = |reverse| {
            let report = tolerance_corner_fixture(reverse)
                .tolerance_corner_review(2, "resistor")
                .unwrap();
            assert_eq!(report["findings"].as_array().unwrap().len(), 1);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn tolerance_yield_input() -> serde_json::Value {
        serde_json::json!({
            "op":"set_tolerance_yield_study","id":"pilot","study":{"cases":{
                "A01":"pass","A02":"pass","A03":"pass","A04":"fail","A05":"pass",
                "A06":"pass","A07":"pass","A08":"pass","A09":"fail","A10":"pass",
            }},
        })
    }

    fn tolerance_yield_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(tolerance_yield_input())?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn tolerance_yield_reports_eight_passes_and_two_named_failures() {
        let project = tolerance_yield_fixture();
        let report = project.tolerance_yield_report(1, "pilot").unwrap();
        assert_eq!(report["revision"], 1);
        assert_eq!(report["study_id"], "pilot");
        assert_eq!(report["total"], 10);
        assert_eq!(report["passes"], 8);
        assert_eq!(report["failures"], 2);
        assert_eq!(report["yield_ppm"], 800_000);
        let failed: Vec<_> = report["cases"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, outcome)| *outcome == "fail")
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(failed, ["A04", "A09"]);
    }

    fn clock_source_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_clock_source","id":"reference","source":{
                        "oscillator":"Y1","frequency_hz":24_000_000,"buffers":["U3","U2"],
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn one_declared_oscillator_feeds_two_clock_buffers() {
        let project = clock_source_fixture();
        let report = project.clock_source_report(1, "reference").unwrap();
        assert_eq!(report["source_id"], "reference");
        assert_eq!(
            report["edges"],
            serde_json::json!([
                {"from":"Y1","to":"U2","frequency_hz":24_000_000},
                {"from":"Y1","to":"U3","frequency_hz":24_000_000},
            ])
        );
    }

    fn clock_divider_input(divide_by: u32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_clock_divider_chain","id":"processor","chain":{
                "source_id":"reference","stages":[{"id":"first","divide_by":divide_by},{"id":"second","divide_by":2}],
            },
        })
    }

    fn clock_divider_fixture() -> Project {
        let mut project = clock_source_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(clock_divider_input(4))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn clock_divide_by_four_quarters_oscillator_frequency() {
        let mut project = clock_divider_fixture();
        let report = project.clock_divider_chain_report(2, "processor").unwrap();
        assert_eq!(report["source_id"], "reference");
        assert_eq!(report["source_frequency_hz"], 24_000_000);
        assert_eq!(report["stages"][0]["frequency_hz"], 6_000_000);
        assert_eq!(report["stages"][1]["frequency_hz"], 3_000_000);
        project
            .apply(2, |board| {
                let input = serde_json::from_value(clock_divider_input(7))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let fractional = project.clock_divider_chain_report(3, "processor").unwrap();
        assert_eq!(
            fractional["stages"][0]["ratio"],
            serde_json::json!({
                "numerator_hz":24_000_000,"denominator":7,
            })
        );
        assert!(fractional["stages"][0]["frequency_hz"].is_null());
    }

    #[test]
    fn clock_divider_report_follows_undo_and_checkpoint_redo() {
        let mut project = clock_divider_fixture();
        let first = project.clock_divider_chain_report(2, "processor").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(clock_divider_input(3))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.clock_divider_chain_report(3, "processor").unwrap();
        assert_eq!(first["stages"][0]["frequency_hz"], 6_000_000);
        assert_eq!(second["stages"][0]["frequency_hz"], 8_000_000);
        project.checkpoint(3, "reviewed-divider".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .clock_divider_chain_report(project.head(), "processor")
            .unwrap();
        project.restore(project.head(), "reviewed-divider").unwrap();
        let redone = project
            .clock_divider_chain_report(project.head(), "processor")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn clock_fanout_input(max_loads: u16) -> serde_json::Value {
        serde_json::json!({
            "op":"set_clock_fanout_limit","id":"driver","limit":{"source_id":"reference","max_loads":max_loads},
        })
    }

    fn clock_fanout_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0,|board| {
            for input in [
                serde_json::json!({"op":"set_clock_source","id":"reference","source":{
                    "oscillator":"Y1","frequency_hz":24_000_000,"buffers":["U2","U3","U4","U5","U6"],
                }}),
                clock_fanout_input(4),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn a_fifth_clock_sink_exceeds_a_four_load_budget() {
        let project = clock_fanout_fixture();
        let report = project.clock_fanout_limit_report(1, "driver").unwrap();
        assert_eq!(report["source_id"], "reference");
        assert_eq!(report["loads"], 5);
        assert_eq!(report["max_loads"], 4);
        assert_eq!(report["excess"], 1);
        assert_eq!(report["buffers"][4], "U6");
        assert_eq!(report["outcome"], "over_limit");
    }

    #[test]
    fn clock_fanout_comparison_swaps_limits_and_preserves_load_count() {
        let mut project = clock_fanout_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(clock_fanout_input(5))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_clock_fanout_reports(1, 2, "driver")
            .unwrap();
        let reverse = project
            .compare_clock_fanout_reports(2, 1, "driver")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["loads"], forward["new"]["loads"]);
        assert_eq!(forward["old"]["outcome"], "over_limit");
        assert_eq!(forward["new"]["outcome"], "within_limit");
    }

    #[test]
    fn incomplete_clock_fanout_limit_names_each_missing_input() {
        let mut project = clock_fanout_fixture();
        let before = project.clock_fanout_limit_report(1, "driver").unwrap();
        for field in ["max_loads", "source_id"] {
            let mut input = clock_fanout_input(5);
            input["limit"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(1, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 1);
            assert!(project.clock_fanout_limit_report(2, "driver").is_err());
            assert_eq!(
                project.clock_fanout_limit_report(1, "driver").unwrap(),
                before
            );
        }
    }

    fn clock_jitter_input(name: &str, buffer_fs: Option<u64>) -> serde_json::Value {
        serde_json::json!({
            "op":"set_clock_jitter_budget","id":name,"budget":{
                "source_id":"reference","limit_fs":500,"contributions_fs":{"oscillator":300,"buffer":buffer_fs},
            },
        })
    }

    fn clock_jitter_fixture(reverse: bool) -> Project {
        let mut project = clock_source_fixture();
        project
            .apply(1, |board| {
                let mut budgets = [
                    clock_jitter_input("primary", None),
                    clock_jitter_input("backup", Some(100)),
                ];
                if reverse {
                    budgets.reverse();
                }
                for input in budgets {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn an_unspecified_clock_jitter_contribution_keeps_total_unknown() {
        let project = clock_jitter_fixture(false);
        let reports = project.clock_jitter_reports(2).unwrap();
        assert_eq!(reports[0]["budget_id"], "backup");
        assert_eq!(reports[0]["total_fs"], 400);
        assert_eq!(reports[0]["outcome"], "within_limit");
        assert_eq!(reports[1]["budget_id"], "primary");
        assert_eq!(reports[1]["known_subtotal_fs"], 300);
        assert!(reports[1]["total_fs"].is_null());
        assert_eq!(
            reports[1]["missing_contributions"],
            serde_json::json!(["buffer"])
        );
        assert_eq!(reports[1]["outcome"], "unknown_total");
    }

    #[test]
    fn clock_jitter_review_bytes_ignore_independent_budget_order() {
        let review = |reverse| {
            let report = clock_jitter_fixture(reverse)
                .clock_jitter_review(2)
                .unwrap();
            assert_eq!(report["reports"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn clock_domain_crossing_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0,|board| {
            for (name,signal,synchronizer) in [("ready","READY",None),("busy","BUSY",Some("U9"))] {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_clock_domain_crossing","id":name,"crossing":{
                        "signal":signal,"from_domain":"sensor","to_domain":"core","synchronizer":synchronizer,
                    },
                }))?;
                crate::model::edit(board,input,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn unsynchronized_clock_crossing_identifies_both_domains() {
        let project = clock_domain_crossing_fixture();
        let report = project.clock_domain_crossing_report(1, "ready").unwrap();
        assert_eq!(report["crossing_id"], "ready");
        assert_eq!(report["inputs"]["from_domain"], "sensor");
        assert_eq!(report["inputs"]["to_domain"], "core");
        assert_eq!(report["outcome"], "unsynchronized");
        assert!(
            report["message"]
                .as_str()
                .unwrap()
                .contains("from sensor to core")
        );
        let declared = project.clock_domain_crossing_report(1, "busy").unwrap();
        assert_eq!(declared["outcome"], "synchronizer_declared");
    }

    fn channel_pair_fixture() -> Project {
        let mut project = Project::default();
        project.apply(0,|board| {
            board.nets.insert("DP".into(),Default::default());
            board.nets.insert("DN".into(),Default::default());
            let input = serde_json::from_value(serde_json::json!({
                "op":"differential_pair","id":"lane","nets":["DP","DN"],"spacing_mm":0.3,"width_mm":0.2,
            }))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        project
    }

    fn channel_connector_delay_fixture() -> Project {
        let mut project = channel_pair_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(serde_json::json!({
                    "op":"set_channel_connector_delays","id":"link","connectors":{
                        "pair_id":"lane","delays_fs":{"J1":1200,"J2":1800},
                    },
                }))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn channel_delay_sums_two_identified_connector_terms() {
        let project = channel_connector_delay_fixture();
        let report = project.channel_connector_delay_report(2, "link").unwrap();
        assert_eq!(report["pair_id"], "lane");
        assert_eq!(
            report["terms"],
            serde_json::json!([
                {"connector":"J1","delay_fs":1200},{"connector":"J2","delay_fs":1800},
            ])
        );
        assert_eq!(report["total_fs"], 3000);
    }

    fn channel_package_skew_input(receiver: i64) -> serde_json::Value {
        serde_json::json!({
            "op":"set_channel_package_skew","id":"packages","package":{
                "pair_id":"lane","offsets_fs":{"U1":400,"U2":receiver},
            },
        })
    }

    fn channel_package_skew_fixture() -> Project {
        let mut project = channel_pair_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(channel_package_skew_input(-400))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn oppositely_signed_package_offsets_cancel_on_the_differential_pair() {
        let project = channel_package_skew_fixture();
        let report = project.channel_package_skew_report(2, "packages").unwrap();
        assert_eq!(report["pair_id"], "lane");
        assert_eq!(report["ordered_nets"], serde_json::json!(["DP", "DN"]));
        assert_eq!(
            report["offsets_fs"],
            serde_json::json!({"U1":400,"U2":-400})
        );
        assert_eq!(report["total_skew_fs"], 0);
    }

    #[test]
    fn channel_package_skew_follows_undo_and_checkpoint_redo() {
        let mut project = channel_package_skew_fixture();
        let first = project.channel_package_skew_report(2, "packages").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(channel_package_skew_input(-250))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.channel_package_skew_report(3, "packages").unwrap();
        assert_eq!(first["total_skew_fs"], 0);
        assert_eq!(second["total_skew_fs"], 150);
        project.checkpoint(3, "reviewed-skew".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .channel_package_skew_report(project.head(), "packages")
            .unwrap();
        project.restore(project.head(), "reviewed-skew").unwrap();
        let redone = project
            .channel_package_skew_report(project.head(), "packages")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn channel_cable_delay_input(length_um: u64) -> serde_json::Value {
        serde_json::json!({
            "op":"set_channel_cable_delay","id":"cable","cable":{
                "pair_id":"lane","length_um":length_um,"propagation_fs_per_mm":5000,
            },
        })
    }

    fn channel_cable_delay_fixture() -> Project {
        let mut project = channel_pair_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(channel_cable_delay_input(100_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn doubling_cable_length_doubles_the_propagation_delay() {
        let mut project = channel_cable_delay_fixture();
        let first = project.channel_cable_delay_report(2, "cable").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(channel_cable_delay_input(200_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.channel_cable_delay_report(3, "cable").unwrap();
        assert_eq!(first["delay_fs"], 500_000);
        assert_eq!(second["delay_fs"], 1_000_000);
        assert_eq!(
            first["inputs"]["propagation_fs_per_mm"],
            second["inputs"]["propagation_fs_per_mm"]
        );
    }

    #[test]
    fn channel_cable_comparison_swaps_inputs_and_results() {
        let mut project = channel_cable_delay_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(channel_cable_delay_input(200_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project.compare_channel_cable_delays(2, 3, "cable").unwrap();
        let reverse = project.compare_channel_cable_delays(3, 2, "cable").unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["delay_fs"], 500_000);
        assert_eq!(forward["new"]["delay_fs"], 1_000_000);
    }

    #[test]
    fn incomplete_channel_cable_delay_names_each_missing_input() {
        let mut project = channel_cable_delay_fixture();
        let before = project.channel_cable_delay_report(2, "cable").unwrap();
        for field in ["pair_id", "length_um", "propagation_fs_per_mm"] {
            let mut input = channel_cable_delay_input(200_000);
            input["cable"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(2, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 2);
            assert!(project.channel_cable_delay_report(3, "cable").is_err());
            assert_eq!(
                project.channel_cable_delay_report(2, "cable").unwrap(),
                before
            );
        }
    }

    fn channel_deskew_fixture(reverse: bool) -> Project {
        use serde_json::json;
        let mut project = channel_pair_fixture();
        project
            .apply(1, |board| {
                for (name, positive, negative) in [("lane2", "P2", "N2"), ("lane3", "P3", "N3")] {
                    board.nets.insert(positive.into(), Default::default());
                    board.nets.insert(negative.into(), Default::default());
                    let input = serde_json::from_value(json!({
                        "op":"differential_pair","id":name,"nets":[positive,negative],
                        "spacing_mm":0.3,"width_mm":0.2,
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                let mut windows = [("rx", 300), ("wide", 600)];
                if reverse {
                    windows.reverse();
                }
                for (name, range) in windows {
                    let input = serde_json::from_value(json!({
                        "op":"set_channel_deskew_window","id":name,"window":{
                            "reference_lane":"lane","window_fs":range,
                            "lane_delays_fs":{"lane":1000,"lane2":1200,"lane3":1500},
                        },
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn an_outlying_lane_exceeds_the_receiver_deskew_range() {
        let project = channel_deskew_fixture(false);
        let reports = project.channel_deskew_reports(2).unwrap();
        assert_eq!(reports[0]["window_id"], "rx");
        let lanes = reports[0]["lanes"].as_array().unwrap();
        let outside: Vec<_> = lanes
            .iter()
            .filter(|lane| lane["outside_window"] == true)
            .collect();
        assert_eq!(outside.len(), 1);
        assert_eq!(outside[0]["lane_id"], "lane3");
        assert_eq!(outside[0]["skew_fs"], 500);
        assert_eq!(reports[1]["lanes"][2]["outside_window"], false);
    }

    #[test]
    fn channel_deskew_review_bytes_ignore_independent_window_order() {
        let review = |reverse| {
            let report = channel_deskew_fixture(reverse)
                .channel_deskew_review(2)
                .unwrap();
            assert_eq!(report["findings"].as_array().unwrap().len(), 1);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn channel_uncertainty_input(package: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "op":"set_channel_uncertainty","id":"timing","budget":{
                "pair_id":"lane","limit_fs":1000,
                "contributions_fs":{"connectors":{"lower_fs":200,"upper_fs":300},"package":package},
            },
        })
    }

    fn channel_uncertainty_fixture() -> Project {
        let mut project = channel_pair_fixture();
        project
            .apply(1, |board| {
                let input =
                    serde_json::from_value(channel_uncertainty_input(serde_json::Value::Null))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn missing_package_delay_prevents_a_definitive_channel_pass() {
        let mut project = channel_uncertainty_fixture();
        let missing = project.channel_uncertainty_report(2, "timing").unwrap();
        assert_eq!(missing["missing_terms"], serde_json::json!(["package"]));
        assert!(missing["total_upper_fs"].is_null());
        assert_eq!(missing["outcome"], "unknown_bounds");
        project
            .apply(2, |board| {
                let input = serde_json::from_value(channel_uncertainty_input(serde_json::json!({
                    "lower_fs":200,"upper_fs":400,
                })))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let complete = project.channel_uncertainty_report(3, "timing").unwrap();
        assert_eq!(complete["total_upper_fs"], 700);
        assert_eq!(complete["outcome"], "within_limit");
    }

    fn flex_region_input(bend_right_mm: i32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_flex_region","id":"hinge",
            "bounds_mm":{"min":[5,3],"max":[15,8]},
            "bend_zone_mm":{"min":[8,3],"max":[bend_right_mm,8]},
        })
    }

    fn flex_region_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(flex_region_input(12))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn flex_bend_zone_spans_only_the_flexible_region() {
        let mut project = flex_region_fixture();
        let inside = project.flex_region_report(1, "hinge").unwrap();
        assert_eq!(
            inside["bend_zone_um"]["max"],
            serde_json::json!([12000, 8000])
        );
        assert_eq!(inside["outcome"], "bend_inside_flex");
        project
            .apply(1, |board| {
                let input = serde_json::from_value(flex_region_input(16))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let outside = project.flex_region_report(2, "hinge").unwrap();
        assert_eq!(
            outside["bend_zone_um"]["max"],
            serde_json::json!([16000, 8000])
        );
        assert_eq!(outside["outcome"], "bend_outside_flex");
    }

    fn flex_layer_input(layers: &[&str]) -> serde_json::Value {
        serde_json::json!({"op":"set_flex_layer_availability","id":"seam","availability":{
            "region_id":"hinge","seam":"left","flex_layers":layers,
        }})
    }

    fn flex_layer_fixture() -> Project {
        let mut project = flex_region_fixture();
        project
            .apply(1, |board| {
                for input in [
                    serde_json::json!({"op":"set_copper_layers","inner":["inner1"]}),
                    flex_layer_input(&["top", "bottom"]),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn rigid_only_copper_layer_terminates_at_the_recorded_flex_seam() {
        let project = flex_layer_fixture();
        let report = project.flex_layer_availability_report(2, "seam").unwrap();
        assert_eq!(report["region_id"], "hinge");
        assert_eq!(
            report["seam_um"],
            serde_json::json!([[5000, 3000], [5000, 8000]])
        );
        assert_eq!(
            report["layers"],
            serde_json::json!([
                {"layer":"top","continues_into_flex":true,"terminates_at_um":null},
                {"layer":"inner1","continues_into_flex":false,"terminates_at_um":[[5000,3000],[5000,8000]]},
                {"layer":"bottom","continues_into_flex":true,"terminates_at_um":null},
            ])
        );
    }

    #[test]
    fn flex_layer_availability_follows_undo_and_checkpoint_redo() {
        let mut project = flex_layer_fixture();
        let first = project.flex_layer_availability_report(2, "seam").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(flex_layer_input(&["top", "inner1", "bottom"]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.flex_layer_availability_report(3, "seam").unwrap();
        assert_eq!(first["layers"][1]["continues_into_flex"], false);
        assert_eq!(second["layers"][1]["continues_into_flex"], true);
        project.checkpoint(3, "reviewed-seam".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .flex_layer_availability_report(project.head(), "seam")
            .unwrap();
        project.restore(project.head(), "reviewed-seam").unwrap();
        let redone = project
            .flex_layer_availability_report(project.head(), "seam")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn flex_axis_input(points: [[i32; 2]; 2]) -> serde_json::Value {
        serde_json::json!({
            "op":"set_flex_bend_axis","id":"axis","region_id":"hinge","endpoints_mm":points,
        })
    }

    fn flex_axis_fixture() -> Project {
        let mut project = flex_region_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(flex_axis_input([[10, 3], [10, 8]]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn reversing_flex_bend_axis_endpoints_preserves_location() {
        let mut project = flex_axis_fixture();
        let first = project.flex_bend_axis_report(2, "axis").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(flex_axis_input([[10, 8], [10, 3]]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let reversed = project.flex_bend_axis_report(3, "axis").unwrap();
        assert_ne!(
            first["authored_endpoints_um"],
            reversed["authored_endpoints_um"]
        );
        assert_eq!(first["location_um"], reversed["location_um"]);
    }

    #[test]
    fn flex_axis_comparison_swaps_the_old_and_new_axis_locations() {
        let mut project = flex_axis_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(flex_axis_input([[11, 3], [11, 8]]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project.compare_flex_bend_axes(2, 3, "axis").unwrap();
        let reverse = project.compare_flex_bend_axes(3, 2, "axis").unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(
            forward["old"]["location_um"][0],
            serde_json::json!([10000, 3000])
        );
        assert_eq!(
            forward["new"]["location_um"][0],
            serde_json::json!([11000, 3000])
        );
    }

    #[test]
    fn incomplete_flex_bend_axis_identifies_each_missing_input() {
        let mut project = flex_axis_fixture();
        let before = project.flex_bend_axis_report(2, "axis").unwrap();
        for field in ["region_id", "endpoints_mm"] {
            let mut input = flex_axis_input([[11, 3], [11, 8]]);
            input.as_object_mut().unwrap().remove(field);
            let error = project
                .apply(2, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 2);
            assert!(project.flex_bend_axis_report(3, "axis").is_err());
            assert_eq!(project.flex_bend_axis_report(2, "axis").unwrap(), before);
        }
    }

    fn flex_bend_radius_fixture(reverse: bool) -> Project {
        let mut project = flex_axis_fixture();
        project
            .apply(2, |board| {
                let mut radii = [("tight", 600), ("equal", 800)];
                if reverse {
                    radii.reverse();
                }
                for (name, proposed) in radii {
                    let input = serde_json::from_value(serde_json::json!({
                        "op":"set_flex_bend_radius","id":name,"radius":{
                            "axis_id":"axis","proposed_um":proposed,"minimum_um":800,
                        },
                    }))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn tight_flex_fold_falls_below_the_specified_bend_radius() {
        let project = flex_bend_radius_fixture(false);
        let reports = project.flex_bend_radius_reports(3).unwrap();
        assert_eq!(reports[0]["radius_id"], "equal");
        assert_eq!(reports[0]["outcome"], "within_limit");
        assert_eq!(reports[1]["radius_id"], "tight");
        assert_eq!(reports[1]["axis_id"], "axis");
        assert_eq!(reports[1]["region_id"], "hinge");
        assert_eq!(reports[1]["shortfall_um"], 200);
        assert_eq!(reports[1]["outcome"], "below_minimum");
    }

    #[test]
    fn flex_radius_review_bytes_ignore_independent_input_order() {
        let review = |reverse| {
            let report = flex_bend_radius_fixture(reverse)
                .flex_bend_radius_review(3)
                .unwrap();
            assert_eq!(report["findings"].as_array().unwrap().len(), 1);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn flex_stiffener_input(right_mm: i32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_flex_stiffener","id":"plate","region_id":"hinge","side":"bottom",
            "bounds_mm":{"min":[6,4],"max":[right_mm,7]},
        })
    }

    fn flex_stiffener_fixture() -> Project {
        let mut project = flex_region_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(flex_stiffener_input(9))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn flex_stiffener_intrusion_reports_intersection_with_bend_zone() {
        let mut project = flex_stiffener_fixture();
        let overlap = project.flex_stiffener_report(2, "plate").unwrap();
        assert_eq!(overlap["outcome"], "bend_zone_overlap");
        assert_eq!(
            overlap["overlap_um"],
            serde_json::json!({"min":[8000,4000],"max":[9000,7000]})
        );
        assert_eq!(overlap["overlap_area_um2"], 3_000_000);
        project
            .apply(2, |board| {
                let input = serde_json::from_value(flex_stiffener_input(8))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let edge_contact = project.flex_stiffener_report(3, "plate").unwrap();
        assert_eq!(edge_contact["outcome"], "clear");
        assert!(edge_contact["overlap_um"].is_null());
    }

    fn fold_hinge_input(root_parent: Option<&str>) -> serde_json::Value {
        serde_json::json!({
            "op":"set_fold_hinge_graph","id":"assembly","graph":{"hinges":{
                "root":{"bend_axis_id":"axis","parent":root_parent},
                "tab":{"bend_axis_id":"tab-axis","parent":"root"},
            }},
        })
    }

    fn fold_hinge_fixture(root_parent: Option<&str>) -> Project {
        let mut project = flex_axis_fixture();
        project.apply(2,|board| {
            let axis = serde_json::json!({
                "op":"set_flex_bend_axis","id":"tab-axis","region_id":"hinge","endpoints_mm":[[11,3],[11,8]],
            });
            for input in [axis,fold_hinge_input(root_parent)] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn cyclic_fold_hinge_chain_cannot_produce_a_fold_order() {
        let valid = fold_hinge_fixture(None)
            .fold_hinge_graph_report(3, "assembly")
            .unwrap();
        assert_eq!(valid["fold_order"], serde_json::json!(["root", "tab"]));
        assert_eq!(valid["can_fold"], true);
        let cyclic = fold_hinge_fixture(Some("tab"))
            .fold_hinge_graph_report(3, "assembly")
            .unwrap();
        assert_eq!(cyclic["can_fold"], false);
        assert!(cyclic["fold_order"].is_null());
        assert_eq!(cyclic["outcome"], "cyclic");
        assert_eq!(cyclic["cycle"], serde_json::json!(["root", "tab"]));
    }

    fn fold_pose_input(angle: i32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_fold_pose","id":"folded","pose":{
                "graph_id":"assembly","angles_mdeg":{"tab":angle},
                "markers":{"tip":{"hinge_id":"tab","flat_um":[13000,5000,0]}},
            },
        })
    }

    fn fold_pose_fixture() -> Project {
        let mut project = fold_hinge_fixture(None);
        project
            .apply(3, |board| {
                let input = serde_json::from_value(fold_pose_input(90_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn opposite_signed_fold_angles_place_the_tab_on_opposite_sides() {
        let mut project = fold_pose_fixture();
        let positive = project.fold_pose_report(4, "folded").unwrap();
        assert_eq!(
            positive["markers"][0]["folded_um"],
            serde_json::json!([11000, 5000, -2000])
        );
        project
            .apply(4, |board| {
                let input = serde_json::from_value(fold_pose_input(-90_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let negative = project.fold_pose_report(5, "folded").unwrap();
        assert_eq!(
            negative["markers"][0]["folded_um"],
            serde_json::json!([11000, 5000, 2000])
        );
        project
            .apply(5, |board| {
                let mut input = fold_pose_input(90_000);
                input["pose"]["angles_mdeg"]["root"] = serde_json::json!(90_000);
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
        let nested = project.fold_pose_report(6, "folded").unwrap();
        assert_eq!(
            nested["markers"][0]["folded_um"],
            serde_json::json!([8000, 5000, -1000])
        );
    }

    #[test]
    fn signed_fold_pose_follows_undo_and_checkpoint_redo() {
        let mut project = fold_pose_fixture();
        let first = project.fold_pose_report(4, "folded").unwrap();
        project
            .apply(4, |board| {
                let input = serde_json::from_value(fold_pose_input(-90_000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.fold_pose_report(5, "folded").unwrap();
        assert_eq!(first["markers"][0]["folded_um"][2], -2000);
        assert_eq!(second["markers"][0]["folded_um"][2], 2000);
        project.checkpoint(5, "reviewed-fold".into()).unwrap();
        project.undo(5).unwrap();
        let undone = project.fold_pose_report(project.head(), "folded").unwrap();
        project.restore(project.head(), "reviewed-fold").unwrap();
        let redone = project.fold_pose_report(project.head(), "folded").unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn fold_component_pose_input(hinge_id: &str) -> serde_json::Value {
        serde_json::json!({
            "op":"set_fold_component_pose","id":"connector","component_pose":{
                "pose_id":"folded","component":"J1","hinge_id":hinge_id,
            },
        })
    }

    fn fold_component_pose_fixture() -> Project {
        let mut project = fold_pose_fixture();
        project
            .apply(4, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"J1","part":"POWER-2","library_revision":1,
                    "at":[13,5],"rotation":0,"side":"top"}),
                    fold_component_pose_input("tab"),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_connector_rotates_with_its_folded_island() {
        let project = fold_component_pose_fixture();
        let report = project.fold_component_pose_report(5, "connector").unwrap();
        assert_eq!(report["inputs"]["component"], "J1");
        assert_eq!(
            report["flat_origin_um"],
            serde_json::json!([13000, 5000, 0])
        );
        assert_eq!(
            report["folded_origin_um"],
            serde_json::json!([11000, 5000, -2000])
        );
        assert_eq!(
            report["folded_local_x_probe_um"],
            serde_json::json!([11000, 5000, -3000])
        );
        assert_eq!(
            report["folded_local_y_probe_um"],
            serde_json::json!([11000, 6000, -2000])
        );
    }

    #[test]
    fn fold_component_pose_comparison_swaps_the_two_hinge_assignments() {
        let mut project = fold_component_pose_fixture();
        project
            .apply(5, |board| {
                let input = serde_json::from_value(fold_component_pose_input("root"))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_fold_component_poses(5, 6, "connector")
            .unwrap();
        let reverse = project
            .compare_fold_component_poses(6, 5, "connector")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["inputs"]["hinge_id"], "tab");
        assert_eq!(forward["new"]["inputs"]["hinge_id"], "root");
        assert_ne!(
            forward["old"]["folded_origin_um"],
            forward["new"]["folded_origin_um"]
        );
    }

    #[test]
    fn incomplete_fold_component_pose_reports_each_missing_input() {
        let mut project = fold_component_pose_fixture();
        let before = project.fold_component_pose_report(5, "connector").unwrap();
        for field in ["pose_id", "component", "hinge_id"] {
            let mut input = fold_component_pose_input("root");
            input["component_pose"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            let error = project
                .apply(5, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 5);
            assert!(project.fold_component_pose_report(6, "connector").is_err());
            assert_eq!(
                project.fold_component_pose_report(5, "connector").unwrap(),
                before
            );
        }
    }

    fn fold_sequence_input(name: &str, obstacle_start: i32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_fold_sequence","id":name,"sequence":{
                "stages":["start","middle","folded"],"envelopes":{
                    "tab":{"hinge_id":"tab","min_um":[12900,4900,-100],"max_um":[13100,5100,100]},
                    "fixture":{"hinge_id":null,
                        "min_um":[obstacle_start,4800,-250],"max_um":[obstacle_start+300,5200,250]},
                },
            },
        })
    }

    fn fold_sequence_fixture(reverse: bool) -> Project {
        let mut project = fold_pose_fixture();
        project
            .apply(4, |board| {
                for (name, angle) in [("start", -90_000), ("middle", 0)] {
                    let mut input = fold_pose_input(angle);
                    input["id"] = serde_json::json!(name);
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                let mut sequences = [("sweep", 12900), ("clear", 16000)];
                if reverse {
                    sequences.reverse();
                }
                for (name, start) in sequences {
                    let input = serde_json::from_value(fold_sequence_input(name, start))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_temporary_fold_collision_clears_at_the_final_pose() {
        let project = fold_sequence_fixture(false);
        let reports = project.fold_sequence_reports(5).unwrap();
        let sweep = &reports[1];
        assert_eq!(sweep["sequence_id"], "sweep");
        assert_eq!(sweep["stages"][0]["collisions"], serde_json::json!([]));
        assert_eq!(sweep["stages"][1]["pose_id"], "middle");
        assert_eq!(
            sweep["stages"][1]["collisions"],
            serde_json::json!([{"envelopes":["fixture","tab"]}])
        );
        assert_eq!(sweep["stages"][2]["pose_id"], "folded");
        assert_eq!(sweep["stages"][2]["collisions"], serde_json::json!([]));
    }

    #[test]
    fn fold_sequence_review_bytes_ignore_independent_sequence_order() {
        let review = |reverse| {
            let report = fold_sequence_fixture(reverse)
                .fold_sequence_review(5)
                .unwrap();
            assert_eq!(report["reports"].as_array().unwrap().len(), 2);
            assert_eq!(report["findings"].as_array().unwrap().len(), 1);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn fold_flat_recovery_fixture() -> Project {
        let mut project = fold_pose_fixture();
        project.apply(4,|board| {
            let input = serde_json::from_value(serde_json::json!({
                "op":"set_fold_flat_recovery","id":"flat","recovery":{"pose_id":"folded","marker_ids":["tip"]},
            }))?;
            crate::model::edit(board,input,crate::parts::get)
        }).unwrap();
        project
    }

    #[test]
    fn resetting_all_fold_angles_recovers_the_authored_flat_coordinates() {
        let mut project = fold_flat_recovery_fixture();
        project
            .apply(5, |board| {
                let mut input = fold_pose_input(90_000);
                input["pose"]["angles_mdeg"]["root"] = serde_json::json!(90_000);
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
        let report = project.fold_flat_recovery_report(6, "flat").unwrap();
        let marker = &report["markers"][0];
        assert_eq!(report["outcome"], "restored");
        assert_eq!(marker["flat_um"], serde_json::json!([13000, 5000, 0]));
        assert_eq!(marker["folded_um"], serde_json::json!([8000, 5000, -1000]));
        assert_eq!(marker["restored_um"], marker["flat_um"]);
        assert_eq!(marker["matches_flat"], true);
    }

    fn hdi_lamination_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for input in [
                json!({"op":"set_copper_layers","inner":["core-a","core-b"]}),
                json!({"op":"set_hdi_lamination_plan","id":"build","plan":{"stages":[
                    {"id":"core","present_layers":["core-b","core-a"],
                        "buried_spans":{"pair":{"from":"core-a","to":"core-b"}}},
                    {"id":"outer","present_layers":["top","core-a","core-b","bottom"],"buried_spans":{}},
                ]}}),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn hdi_buried_pair_is_present_before_outer_buildup() {
        let project = hdi_lamination_fixture();
        let report = project.hdi_lamination_report(1, "build").unwrap();
        assert_eq!(report["first_outer_stage"], "outer");
        assert_eq!(report["stages"][0]["stage_id"], "core");
        assert_eq!(report["stages"][0]["before_outer_buildup"], true);
        assert_eq!(
            report["stages"][0]["buried_spans"]["pair"],
            serde_json::json!({"from":"core-a","to":"core-b"})
        );
        assert_eq!(
            report["stages"][1]["layers"],
            serde_json::json!(["top", "core-a", "core-b", "bottom"])
        );
    }

    fn hdi_laser_drill_input(entry: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_hdi_laser_drill","id":"blind","drill":{
            "plan_id":"build","stage_id":"outer","entry_layer":entry,"span":{"from":"top","to":"core-a"},
        }})
    }

    fn hdi_laser_drill_fixture() -> Project {
        let mut project = hdi_lamination_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(hdi_laser_drill_input("top"))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn a_blind_hdi_hole_starts_on_the_exposed_laser_entry_face() {
        let mut project = hdi_laser_drill_fixture();
        let exposed = project.hdi_laser_drill_report(2, "blind").unwrap();
        assert_eq!(
            exposed["exposed_layers"],
            serde_json::json!(["top", "bottom"])
        );
        assert_eq!(exposed["target_layer"], "core-a");
        assert_eq!(exposed["outcome"], "blind_entry_exposed");
        project
            .apply(2, |board| {
                let input = serde_json::from_value(hdi_laser_drill_input("core-a"))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let buried = project.hdi_laser_drill_report(3, "blind").unwrap();
        assert_eq!(buried["inputs"]["entry_layer"], "core-a");
        assert_eq!(buried["outcome"], "entry_not_exposed");
    }

    #[test]
    fn hdi_laser_entry_follows_undo_and_checkpoint_redo() {
        let mut project = hdi_laser_drill_fixture();
        let first = project.hdi_laser_drill_report(2, "blind").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(hdi_laser_drill_input("core-a"))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.hdi_laser_drill_report(3, "blind").unwrap();
        assert_eq!(first["outcome"], "blind_entry_exposed");
        assert_eq!(second["outcome"], "entry_not_exposed");
        project.checkpoint(3, "reviewed-drill".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .hdi_laser_drill_report(project.head(), "blind")
            .unwrap();
        project.restore(project.head(), "reviewed-drill").unwrap();
        let redone = project
            .hdi_laser_drill_report(project.head(), "blind")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn hdi_capture_stack_input(layers: &[&str]) -> serde_json::Value {
        serde_json::json!({"op":"set_hdi_capture_stack","id":"microstack","stack":{
            "drill_ids":["blind","core-hole"],"land_layers":layers,
        }})
    }

    fn hdi_capture_stack_fixture() -> Project {
        use serde_json::json;
        let mut project = hdi_laser_drill_fixture();
        project.apply(2,|board| {
            for input in [
                json!({"op":"set_hdi_laser_drill","id":"core-hole","drill":{
                    "plan_id":"build","stage_id":"core","entry_layer":"core-a","span":{"from":"core-a","to":"core-b"},
                }}),
                hdi_capture_stack_input(&["top","core-b"]),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn missing_inner_capture_land_blocks_the_microvia_stack() {
        let mut project = hdi_capture_stack_fixture();
        let missing = project.hdi_capture_stack_report(3, "microstack").unwrap();
        assert_eq!(
            missing["required_layers"],
            serde_json::json!(["top", "core-a", "core-b"])
        );
        assert_eq!(missing["missing_lands"], serde_json::json!(["core-a"]));
        assert_eq!(missing["outcome"], "blocked");
        project
            .apply(3, |board| {
                let input =
                    serde_json::from_value(hdi_capture_stack_input(&["top", "core-a", "core-b"]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let complete = project.hdi_capture_stack_report(4, "microstack").unwrap();
        assert_eq!(complete["missing_lands"], serde_json::json!([]));
        assert_eq!(complete["outcome"], "lands_present");
    }

    #[test]
    fn hdi_capture_stack_comparison_swaps_the_missing_and_complete_results() {
        let mut project = hdi_capture_stack_fixture();
        project
            .apply(3, |board| {
                let input =
                    serde_json::from_value(hdi_capture_stack_input(&["top", "core-a", "core-b"]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_hdi_capture_stacks(3, 4, "microstack")
            .unwrap();
        let reverse = project
            .compare_hdi_capture_stacks(4, 3, "microstack")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["outcome"], "blocked");
        assert_eq!(forward["new"]["outcome"], "lands_present");
    }

    #[test]
    fn incomplete_hdi_capture_stack_names_its_missing_input() {
        let mut project = hdi_capture_stack_fixture();
        let before = project.hdi_capture_stack_report(3, "microstack").unwrap();
        for field in ["drill_ids", "land_layers"] {
            let mut input = hdi_capture_stack_input(&["top", "core-a", "core-b"]);
            input["stack"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(3, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 3);
            assert!(project.hdi_capture_stack_report(4, "microstack").is_err());
            assert_eq!(
                project.hdi_capture_stack_report(3, "microstack").unwrap(),
                before
            );
        }
    }

    fn hdi_stagger_input(name: &str, second_x: i32) -> serde_json::Value {
        serde_json::json!({"op":"set_hdi_stagger_check","id":name,"check":{
            "drills":["blind","core-hole"],"centers_um":[[8500,7500],[second_x,7500]],"minimum_um":200,
        }})
    }

    fn hdi_stagger_fixture(reverse: bool) -> Project {
        let mut project = hdi_capture_stack_fixture();
        project
            .apply(3, |board| {
                let mut checks = [("coincident", 8500), ("separated", 8750)];
                if reverse {
                    checks.reverse();
                }
                for (name, second_x) in checks {
                    let input = serde_json::from_value(hdi_stagger_input(name, second_x))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn coincident_microvia_drills_violate_the_authored_stagger_policy() {
        let project = hdi_stagger_fixture(false);
        let reports = project.hdi_stagger_reports(4).unwrap();
        assert_eq!(reports[0]["check_id"], "coincident");
        assert_eq!(reports[0]["coincident"], true);
        assert_eq!(reports[0]["distance_squared_um2"], 0);
        assert_eq!(reports[0]["outcome"], "below_minimum");
        assert_eq!(reports[1]["check_id"], "separated");
        assert_eq!(reports[1]["distance_squared_um2"], 62_500);
        assert_eq!(reports[1]["outcome"], "within_limit");
    }

    #[test]
    fn hdi_stagger_review_bytes_ignore_independent_check_order() {
        let review = |reverse| {
            let report = hdi_stagger_fixture(reverse).hdi_stagger_review(4).unwrap();
            assert_eq!(report["reports"].as_array().unwrap().len(), 2);
            assert_eq!(report["findings"].as_array().unwrap().len(), 1);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn hdi_via_fill_input(fill: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_hdi_via_fill_requirement","id":"under-ball","requirement":{
            "via_id":"V1","ball_pad":"U1.A1","fill":fill,
        }})
    }

    fn hdi_via_fill_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for input in [
                json!({"op":"footprint","id":"BALL","revision":1,"description":"Synthetic ball land","source":"Etchline",
                    "assembly":"smd","pads":{"A1":{"at":[0,0],"diameter":0.8}}}),
                json!({"op":"place","id":"U1","part":"BALL","library_revision":1,"at":[5,5],"rotation":0,"side":"top"}),
                json!({"op":"connect","net":"SIGNAL","pads":["U1.A1"]}),
                json!({"op":"via","id":"V1","net":"SIGNAL","at":[5,5],"diameter":0.5,"drill":0.2}),
                hdi_via_fill_input("open"),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn an_open_via_beneath_a_solder_ball_needs_fill_review() {
        let mut project = hdi_via_fill_fixture();
        let open = project.hdi_via_fill_report(1, "under-ball").unwrap();
        assert_eq!(open["inputs"]["ball_pad"], "U1.A1");
        assert_eq!(open["inputs"]["via_id"], "V1");
        assert_eq!(open["under_ball"], true);
        assert_eq!(open["outcome"], "needs_review");
        project
            .apply(1, |board| {
                let input = serde_json::from_value(hdi_via_fill_input("filled"))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let filled = project.hdi_via_fill_report(2, "under-ball").unwrap();
        assert_eq!(filled["under_ball"], true);
        assert_eq!(filled["outcome"], "filled_as_declared");
    }

    fn coupon_rail_input(coupon_right_mm: i32) -> serde_json::Value {
        serde_json::json!({
            "op":"set_coupon_rail","id":"north","reserved":true,
            "bounds_mm":{"min":[0,12],"max":[20,16]},
            "coupons_mm":{"witness":{"min":[2,13],"max":[coupon_right_mm,15]}},
        })
    }

    fn coupon_rail_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"outline","min":[0,0],"max":[20,10]}),
                    coupon_rail_input(8),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_reserved_rail_accepts_one_captured_coupon() {
        let mut project = coupon_rail_fixture();
        let report = project.coupon_rail_report(1, "north").unwrap();
        assert_eq!(report["coupon_count"], 1);
        assert_eq!(report["outcome"], "allocated");
        assert_eq!(
            report["coupon_bounds_um"]["witness"]["max"],
            serde_json::json!([8000, 15000])
        );
        project
            .apply(1, |board| {
                let input = serde_json::from_value(coupon_rail_input(22))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let outside = project.coupon_rail_report(2, "north").unwrap();
        assert_eq!(outside["outcome"], "outside_rail");
        assert_eq!(
            outside["outside_coupon_ids"],
            serde_json::json!(["witness"])
        );
    }

    fn coupon_impedance_input(origin: [i32; 2]) -> serde_json::Value {
        serde_json::json!({"op":"set_coupon_impedance_witness","id":"trace","rail_id":"north",
            "coupon_id":"witness","source_track_id":"source","origin_mm":origin})
    }

    fn coupon_impedance_fixture() -> Project {
        use serde_json::json;
        let mut project = coupon_rail_fixture();
        project.apply(1,|board| {
            board.nets.insert("SIGNAL".into(),Default::default());
            for input in [
                json!({"op":"set_copper_layers","inner":["inner1"]}),
                json!({"op":"inner_track","id":"source","net":"SIGNAL","layer":"inner1","from":[1,1],"to":[5,1],"width":0.23}),
                coupon_impedance_input([3,14]),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn impedance_coupon_witness_copies_the_selected_trace_layer_and_geometry() {
        let project = coupon_impedance_fixture();
        let report = project.coupon_impedance_witness_report(2, "trace").unwrap();
        assert_eq!(report["inputs"]["source_track_id"], "source");
        assert_eq!(report["layer"], "inner1");
        assert_eq!(report["witness_trace"]["layer"], "inner1");
        assert_eq!(report["witness_trace"]["width"], 230);
        assert_eq!(
            report["witness_trace"]["width"],
            report["source_trace"]["width"]
        );
        assert_eq!(
            report["witness_trace"]["a"],
            serde_json::json!([3000, 14000])
        );
        assert_eq!(
            report["witness_trace"]["b"],
            serde_json::json!([7000, 14000])
        );
    }

    #[test]
    fn coupon_impedance_witness_follows_undo_and_checkpoint_redo() {
        let mut project = coupon_impedance_fixture();
        let first = project.coupon_impedance_witness_report(2, "trace").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(coupon_impedance_input([4, 14]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.coupon_impedance_witness_report(3, "trace").unwrap();
        assert_eq!(
            first["witness_trace"]["a"],
            serde_json::json!([3000, 14000])
        );
        assert_eq!(
            second["witness_trace"]["a"],
            serde_json::json!([4000, 14000])
        );
        project.checkpoint(3, "reviewed-witness".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .coupon_impedance_witness_report(project.head(), "trace")
            .unwrap();
        project.restore(project.head(), "reviewed-witness").unwrap();
        let redone = project
            .coupon_impedance_witness_report(project.head(), "trace")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn coupon_via_chain_input() -> serde_json::Value {
        use serde_json::json;
        let transitions: Vec<_> = (0..10).map(|index| {
            let (from,to) = if index % 2 == 0 { ("top","bottom") } else { ("bottom","top") };
            json!({"id":format!("V{index}"),"at_um":[2500+500*index,14000],"from_layer":from,"to_layer":to})
        }).collect();
        let links: Vec<_> = (0..9)
            .map(|index| {
                json!({"from_um":[2500+500*index,14000],"to_um":[3000+500*index,14000],
                "layer":if index % 2 == 0 { "bottom" } else { "top" }})
            })
            .collect();
        json!({"op":"set_coupon_via_chain","id":"continuity","chain":{
            "rail_id":"north","coupon_id":"witness","transitions":transitions,"links":links,
        }})
    }

    fn coupon_via_chain_fixture() -> Project {
        let mut project = coupon_rail_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(coupon_via_chain_input())?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn ten_coupon_via_transitions_join_as_one_continuous_path() {
        let mut project = coupon_via_chain_fixture();
        let report = project.coupon_via_chain_report(2, "continuity").unwrap();
        assert_eq!(report["transition_count"], 10);
        assert_eq!(report["path_count"], 1);
        assert_eq!(report["outcome"], "continuous");
        project
            .apply(2, |board| {
                let mut input = coupon_via_chain_input();
                input["chain"]["links"][4]["layer"] = serde_json::json!("top");
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
        let broken = project.coupon_via_chain_report(3, "continuity").unwrap();
        assert_eq!(broken["path_count"], 2);
        assert_eq!(broken["gaps"][0]["first_transition"], "V4");
        assert_eq!(broken["gaps"][0]["second_transition"], "V5");
    }

    #[test]
    fn coupon_via_chain_comparison_swaps_connected_and_disconnected_results() {
        let mut project = coupon_via_chain_fixture();
        project
            .apply(2, |board| {
                let mut input = coupon_via_chain_input();
                input["chain"]["links"][4]["to_um"] = serde_json::json!([5100, 14000]);
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_coupon_via_chains(2, 3, "continuity")
            .unwrap();
        let reverse = project
            .compare_coupon_via_chains(3, 2, "continuity")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["outcome"], "continuous");
        assert_eq!(forward["new"]["outcome"], "disconnected");
    }

    #[test]
    fn incomplete_coupon_via_chain_names_its_missing_input() {
        let mut project = coupon_via_chain_fixture();
        let before = project.coupon_via_chain_report(2, "continuity").unwrap();
        for field in ["rail_id", "coupon_id", "transitions", "links"] {
            let mut input = coupon_via_chain_input();
            input["chain"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(2, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 2);
            assert!(project.coupon_via_chain_report(3, "continuity").is_err());
            assert_eq!(
                project.coupon_via_chain_report(2, "continuity").unwrap(),
                before
            );
        }
    }

    fn coupon_registration_input(name: &str, y: i32) -> serde_json::Value {
        serde_json::json!({"op":"set_coupon_registration","id":name,"pattern":{
            "rail_id":"north","coupon_id":"witness","markers":{
                "mark-a":{"layer":"top","at_um":[3000,y],"diameter_um":400},
                "mark-b":{"layer":"inner1","at_um":[4000,y],"diameter_um":400},
                "mark-c":{"layer":"inner2","at_um":[5000,y],"diameter_um":400},
                "mark-d":{"layer":"bottom","at_um":[6000,y],"diameter_um":400},
            },
        }})
    }

    fn coupon_registration_fixture(reverse: bool) -> Project {
        let mut project = coupon_rail_fixture();
        project
            .apply(1, |board| {
                let layers = serde_json::from_value(
                    serde_json::json!({"op":"set_copper_layers","inner":["inner1","inner2"]}),
                )?;
                crate::model::edit(board, layers, crate::parts::get)?;
                let mut patterns = [("primary", 14000), ("alternate", 14500)];
                if reverse {
                    patterns.reverse();
                }
                for (name, y) in patterns {
                    let input = serde_json::from_value(coupon_registration_input(name, y))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn each_copper_layer_gets_its_own_coupon_registration_marker() {
        let project = coupon_registration_fixture(false);
        let reports = project.coupon_registration_reports(2).unwrap();
        let primary = &reports[1];
        assert_eq!(primary["pattern_id"], "primary");
        assert_eq!(primary["outcome"], "all_layers_marked");
        let markers = primary["markers"].as_array().unwrap();
        let layers: Vec<_> = markers
            .iter()
            .map(|marker| marker["layer"].as_str().unwrap())
            .collect();
        let ids: Vec<_> = markers
            .iter()
            .map(|marker| marker["marker_id"].as_str().unwrap())
            .collect();
        assert_eq!(layers, ["top", "inner1", "inner2", "bottom"]);
        assert_eq!(ids, ["mark-a", "mark-b", "mark-c", "mark-d"]);
        assert_eq!(markers[0]["at_um"], serde_json::json!([3000, 14000]));
        assert_eq!(markers[3]["at_um"], serde_json::json!([6000, 14000]));
    }

    #[test]
    fn coupon_registration_review_bytes_ignore_independent_pattern_order() {
        let review = |reverse| {
            let report = coupon_registration_fixture(reverse)
                .coupon_registration_review(2)
                .unwrap();
            assert_eq!(report["findings"].as_array().unwrap().len(), 8);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn coupon_removal_input(bottom_mm: i32) -> serde_json::Value {
        serde_json::json!({"op":"set_coupon_removal_boundary","id":"trim","rail_id":"north",
            "coupon_id":"witness","bounds_mm":{"min":[1,bottom_mm],"max":[9,16]}})
    }

    fn coupon_removal_fixture() -> Project {
        let mut project = coupon_rail_fixture();
        project
            .apply(1, |board| {
                let input = serde_json::from_value(coupon_removal_input(12))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn coupon_removal_leaves_the_product_outline_intact() {
        let mut project = coupon_removal_fixture();
        let report = project.coupon_removal_report(2, "trim").unwrap();
        assert_eq!(report["outcome"], "coupon_removed");
        assert_eq!(
            report["before"]["product_outline_um"],
            serde_json::json!({"min":[0,0],"max":[20000,10000]})
        );
        assert_eq!(
            report["after"]["product_outline_um"],
            report["before"]["product_outline_um"]
        );
        assert_eq!(
            report["after"]["product_profile"],
            report["before"]["product_profile"]
        );
        assert!(report["before"]["coupons"]["witness"].is_object());
        assert_eq!(report["after"]["coupons"], serde_json::json!({}));
        project
            .apply(2, |board| {
                let input = serde_json::from_value(coupon_removal_input(9))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let blocked = project.coupon_removal_report(3, "trim").unwrap();
        assert_eq!(blocked["outcome"], "product_overlap");
        assert_eq!(blocked["before"], blocked["after"]);
    }

    fn board_serial_batch_input(name: &str, first: u64, count: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_board_serial_batch","id":name,
            "batch":{"prefix":"PILOT","first":first,"count":count,"minimum_width":5}})
    }

    fn board_serial_batch_fixture() -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    board_serial_batch_input("first", 7, 3),
                    board_serial_batch_input("second", 10, 3),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn adjacent_board_serial_batches_reserve_distinct_numbers() {
        let mut project = board_serial_batch_fixture();
        let first = project.board_serial_batch_report(1, "first").unwrap();
        let second = project.board_serial_batch_report(1, "second").unwrap();
        assert_eq!(first["first_serial"], "PILOT-00007");
        assert_eq!(first["last_serial"], "PILOT-00009");
        assert_eq!(
            first["last"].as_u64().unwrap() + 1,
            second["inputs"]["first"].as_u64().unwrap()
        );
        assert_eq!(second["first_serial"], "PILOT-00010");
        let error = project
            .apply(1, |board| {
                let input = serde_json::from_value(board_serial_batch_input("overlap", 9, 2))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(error.to_string().contains("overlap"));
        assert_eq!(project.head(), 1);
    }

    fn panel_serial_input(rotation: u16) -> serde_json::Value {
        serde_json::json!({"op":"set_panel_serial_mapping","id":"panel-a","panel":{
            "batch_id":"first","rows":1,"columns":2,"rotations_deg":{"R01C02":rotation},
            "slots":{"R01C01":0,"R01C02":1},
        }})
    }

    fn panel_serial_fixture() -> Project {
        let mut project = board_serial_batch_fixture();
        project
            .apply(1, |board| {
                for input in [
                    serde_json::json!({"op":"outline","min":[0,0],"max":[10,10]}),
                    panel_serial_input(0),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_rotated_native_panel_cell_keeps_its_serial() {
        let mut project = panel_serial_fixture();
        let first = project.panel_serial_report(2, "panel-a").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(panel_serial_input(180))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.panel_serial_report(3, "panel-a").unwrap();
        assert_eq!(first["cells"][1]["cell_id"], "R01C02");
        assert_eq!(first["cells"][1]["serial"], "PILOT-00008");
        assert_eq!(second["cells"][1]["serial"], first["cells"][1]["serial"]);
        assert_eq!(first["cells"][1]["rotation_deg"], 0);
        assert_eq!(second["cells"][1]["rotation_deg"], 180);
    }

    #[test]
    fn panel_serial_mapping_follows_undo_and_checkpoint_redo() {
        let mut project = panel_serial_fixture();
        let first = project.panel_serial_report(2, "panel-a").unwrap();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(panel_serial_input(180))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let second = project.panel_serial_report(3, "panel-a").unwrap();
        assert_eq!(first["cells"][1]["rotation_deg"], 0);
        assert_eq!(second["cells"][1]["rotation_deg"], 180);
        project.checkpoint(3, "reviewed-panel".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project
            .panel_serial_report(project.head(), "panel-a")
            .unwrap();
        project.restore(project.head(), "reviewed-panel").unwrap();
        let redone = project
            .panel_serial_report(project.head(), "panel-a")
            .unwrap();
        for (mut actual, mut expected) in [(undone, first), (redone, second)] {
            assert_ne!(actual["revision"], expected["revision"]);
            actual.as_object_mut().unwrap().remove("revision");
            expected.as_object_mut().unwrap().remove("revision");
            assert_eq!(actual, expected);
        }
    }

    fn serial_legend_input(prefix: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_serial_legend","id":"label","legend":{
            "panel_id":"panel-a","cell_id":"R01C02","label_prefix":prefix,"height_um":1200,
        }})
    }

    fn serial_legend_fixture() -> Project {
        let mut project = panel_serial_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serial_legend_input("Unit & "))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn human_readable_serial_legend_preserves_leading_zeros_in_svg() {
        let project = serial_legend_fixture();
        let report = project.serial_legend_report(3, "label").unwrap();
        assert_eq!(report["serial"], "PILOT-00008");
        let svg = roxmltree::Document::parse(report["svg"].as_str().unwrap()).unwrap();
        let text = svg
            .descendants()
            .find(|node| node.has_tag_name("text"))
            .unwrap();
        assert_eq!(text.text(), Some("Unit & PILOT-00008"));
        assert_eq!(text.attribute("font-size"), Some("1200"));
    }

    #[test]
    fn human_readable_legend_comparison_swaps_prefixes_and_rendering() {
        let mut project = serial_legend_fixture();
        project
            .apply(3, |board| {
                let input = serde_json::from_value(serial_legend_input("Board "))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project.compare_serial_legends(3, 4, "label").unwrap();
        let reverse = project.compare_serial_legends(4, 3, "label").unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["serial"], forward["new"]["serial"]);
        assert_eq!(forward["old"]["text"], "Unit & PILOT-00008");
        assert_eq!(forward["new"]["text"], "Board PILOT-00008");
    }

    #[test]
    fn incomplete_serial_legend_names_its_required_inputs() {
        let mut project = serial_legend_fixture();
        let before = project.serial_legend_report(3, "label").unwrap();
        for field in ["panel_id", "cell_id", "label_prefix", "height_um"] {
            let mut input = serial_legend_input("Board ");
            input["legend"].as_object_mut().unwrap().remove(field);
            let error = project
                .apply(3, |board| {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
                })
                .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("missing field `{field}`")),
                "{error}"
            );
            assert_eq!(project.head(), 3);
            assert!(project.serial_legend_report(4, "label").is_err());
            assert_eq!(project.serial_legend_report(3, "label").unwrap(), before);
        }
    }

    fn serial_matrix_input(name: &str, cell: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_serial_data_matrix","id":name,"mark":{
            "panel_id":"panel-a","cell_id":cell,"module_um":250,
        }})
    }

    fn serial_matrix_fixture(reverse: bool) -> Project {
        let mut project = panel_serial_fixture();
        project
            .apply(2, |board| {
                let mut marks = [("mark-a", "R01C01"), ("mark-b", "R01C02")];
                if reverse {
                    marks.reverse();
                }
                for (name, cell) in marks {
                    let input = serde_json::from_value(serial_matrix_input(name, cell))?;
                    crate::model::edit(board, input, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn decoded_data_matrix_modules_reproduce_the_full_board_serial() {
        let project = serial_matrix_fixture(false);
        let reports = project.serial_data_matrix_reports(3).unwrap();
        assert_eq!(reports.len(), 2);
        for (report, expected) in reports.iter().zip(["PILOT-00007", "PILOT-00008"]) {
            let modules: Vec<bool> = serde_json::from_value(report["modules"].clone()).unwrap();
            let width = report["width"].as_u64().unwrap() as usize;
            let height = report["height"].as_u64().unwrap() as usize;
            assert_eq!(modules.len(), width * height);
            let payload = datamatrix::DataMatrix::decode(&modules, width).unwrap();
            assert_eq!(payload, expected.as_bytes());
            assert_eq!(report["decoded"], expected);
        }
    }

    #[test]
    fn serial_data_matrix_review_bytes_ignore_independent_mark_order() {
        let review = |reverse| {
            let report = serial_matrix_fixture(reverse)
                .serial_data_matrix_review(3)
                .unwrap();
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(review(false), review(true));
    }

    fn serial_retirement_input() -> serde_json::Value {
        serde_json::json!({"op":"retire_board_serial","id":"scrap","batch_id":"first","slot":1,
            "reason":"Rejected after inspection"})
    }

    fn serial_retirement_fixture() -> Project {
        let mut project = panel_serial_fixture();
        project
            .apply(2, |board| {
                let input = serde_json::from_value(serial_retirement_input())?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project
    }

    #[test]
    fn retired_serial_cannot_reenter_allocation_after_undo_or_restore() {
        let mut project = serial_retirement_fixture();
        let report = project.serial_retirement_report(3, "scrap").unwrap();
        assert_eq!(report["record"]["serial"], "PILOT-00008");
        assert_eq!(report["reentry_blocked"], true);
        assert_eq!(
            project.panel_serial_report(3, "panel-a").unwrap()["cells"][1]["retired"],
            true
        );
        project.checkpoint(3, "retired".into()).unwrap();
        project.undo(3).unwrap();
        let head = project.head();
        let failure = project
            .apply(head, |board| {
                let input = serde_json::from_value(panel_serial_input(180))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            failure
                .to_string()
                .contains("cannot reenter panel allocation")
        );
        assert_eq!(project.head(), head);
        project.restore(head, "retired").unwrap();
        let after = project
            .serial_retirement_report(project.head(), "scrap")
            .unwrap();
        assert_eq!(after["record"], report["record"]);
        assert_eq!(after["outcome"], "retired");
    }

    fn probe_coverage_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for input in [
                json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"place","id":"P2","part":"POWER-2","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
                json!({"op":"connect","net":"GND","pads":["P1.GND","P2.GND"]}),
                json!({"op":"connect","net":"SUPPLY","pads":["P1.POS"]}),
                json!({"op":"set_probe_coverage","id":"production","objective":{
                    "nets":["SUPPLY","GND"],"targets":["P2.GND","P1.GND"],
                }}),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn redundant_ground_probe_targets_count_as_one_covered_net() {
        let project = probe_coverage_fixture();
        let report = project.probe_coverage_report(1, "production").unwrap();
        assert_eq!(report["requested_net_count"], 2);
        assert_eq!(report["covered_net_count"], 1);
        assert_eq!(
            report["covered"],
            serde_json::json!([{"net":"GND","targets":["P1.GND","P2.GND"]}])
        );
        assert_eq!(report["missing_nets"], serde_json::json!(["SUPPLY"]));
        assert_eq!(report["outcome"], "incomplete");
    }

    fn probe_tip_input(diameter_um: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_probe_tip_check","id":"power-tip","check":{
            "pad":"P1.POS","side":"top","diameter_um":diameter_um,
        }})
    }

    fn apply_probe_tip_input(project: &mut Project, diameter_um: u32) {
        project
            .apply(project.head(), |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(probe_tip_input(diameter_um))?,
                    crate::parts::get,
                )
            })
            .unwrap();
    }

    #[test]
    fn a_wide_probe_tip_overlaps_the_neighboring_pad() {
        let mut project = probe_coverage_fixture();
        apply_probe_tip_input(&mut project, 4000);
        apply_probe_tip_input(&mut project, 500);
        let wide = project.probe_tip_report(2, "power-tip").unwrap();
        let narrow = project.probe_tip_report(3, "power-tip").unwrap();
        assert_eq!(wide["center_um"], serde_json::json!([4000, 4000]));
        assert_eq!(wide["neighbor_pads"], serde_json::json!(["P1.GND"]));
        assert_eq!(wide["outcome"], "overlap");
        assert_eq!(narrow["neighbor_pads"], serde_json::json!([]));
        assert_eq!(narrow["outcome"], "clear");
    }

    #[test]
    fn probe_tip_clearance_follows_undo_and_checkpoint_restore() {
        let mut project = probe_coverage_fixture();
        apply_probe_tip_input(&mut project, 4000);
        apply_probe_tip_input(&mut project, 500);
        project.checkpoint(3, "narrow-tip".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project.head();
        project.restore(undone, "narrow-tip").unwrap();
        let restored = project.head();
        for (revision, diameter) in [(undone, 4000), (restored, 500)] {
            let mut fresh = probe_coverage_fixture();
            apply_probe_tip_input(&mut fresh, diameter);
            let mut expected = fresh.probe_tip_report(2, "power-tip").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project.probe_tip_report(revision, "power-tip").unwrap(),
                expected
            );
        }
    }

    fn probe_approach_input(sides: &[&str]) -> serde_json::Value {
        serde_json::json!({"op":"set_probe_approach","id":"resistor-access","check":{
            "pad":"R1.1","approach_sides":sides,
        }})
    }

    fn probe_approach_fixture() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"bottom"}),
                    probe_approach_input(&["top", "bottom"]),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn bottom_only_probe_pad_excludes_top_approach() {
        let project = probe_approach_fixture();
        let report = project.probe_approach_report(1, "resistor-access").unwrap();
        assert_eq!(report["inputs"]["pad"], "R1.1");
        assert_eq!(report["available_sides"], serde_json::json!(["bottom"]));
        assert_eq!(report["excluded_sides"], serde_json::json!(["top"]));
        assert_eq!(report["outcome"], "accessible");
    }

    #[test]
    fn fixture_approach_comparison_swaps_direction_and_outcome() {
        let mut project = probe_approach_fixture();
        project
            .apply(1, |board| {
                let edit = serde_json::from_value(probe_approach_input(&["top"]))?;
                crate::model::edit(board, edit, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_probe_approaches(1, 2, "resistor-access")
            .unwrap();
        let reverse = project
            .compare_probe_approaches(2, 1, "resistor-access")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["outcome"], "accessible");
        assert_eq!(forward["new"]["outcome"], "blocked");
        assert_eq!(
            forward["old"]["inputs"]["pad"],
            forward["new"]["inputs"]["pad"]
        );
    }

    #[test]
    fn missing_fixture_approach_sides_leave_the_project_unchanged() {
        let mut project = probe_approach_fixture();
        let before = project.probe_approach_report(1, "resistor-access").unwrap();
        let mut edit = probe_approach_input(&["bottom"]);
        edit["check"]
            .as_object_mut()
            .unwrap()
            .remove("approach_sides")
            .unwrap();
        let failure = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(edit)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            failure
                .to_string()
                .contains("missing field `approach_sides`"),
            "{failure}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.probe_approach_report(2, "resistor-access").is_err());
        assert_eq!(
            project.probe_approach_report(1, "resistor-access").unwrap(),
            before
        );
    }

    fn probe_spacing_input(name: &str, pads: [&str; 2]) -> serde_json::Value {
        serde_json::json!({"op":"set_probe_spacing","id":name,"check":{
            "side":"top","minimum_um":3400,"targets":[
                {"pad":pads[0],"alternate_offsets_um":[[0,-500]]},
                {"pad":pads[1],"alternate_offsets_um":[[0,500]]},
            ],
        }})
    }

    fn apply_probe_spacing_inputs(project: &mut Project, inputs: Vec<serde_json::Value>) {
        project
            .apply(project.head(), |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn adjacent_probe_targets_need_two_alternate_locations() {
        let mut project = probe_coverage_fixture();
        let input = probe_spacing_input("power-pair", ["P1.POS", "P1.GND"]);
        apply_probe_spacing_inputs(&mut project, vec![input]);
        let report = project.probe_spacing_report(2, "power-pair").unwrap();
        assert_eq!(report["outcome"], "alternate_locations");
        assert_eq!(
            report["preferred_um"],
            serde_json::json!([[4000, 4000], [4000, 6540]])
        );
        assert_eq!(
            report["selected_um"],
            serde_json::json!([[4000, 3500], [4000, 7040]])
        );
        assert_eq!(report["inputs"]["minimum_um"], 3400);
    }

    #[test]
    fn probe_spacing_review_bytes_ignore_independent_check_order() {
        let evaluate = |reverse| {
            let mut project = probe_coverage_fixture();
            let mut records = vec![
                probe_spacing_input("pair-a", ["P1.POS", "P1.GND"]),
                probe_spacing_input("pair-b", ["P2.POS", "P2.GND"]),
            ];
            if reverse {
                records.reverse();
            }
            apply_probe_spacing_inputs(&mut project, records);
            let report = project.probe_spacing_review(2).unwrap();
            assert_eq!(report["findings"][0]["check_id"], "pair-a");
            assert_eq!(report["findings"][1]["check_id"], "pair-b");
            assert_eq!(report["reports"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    fn probe_selection_input() -> serde_json::Value {
        serde_json::json!({"op":"set_probe_selection","id":"power-cycle","plan":{
            "required_pads":["P1.GND","P1.POS"],"setups":{
                "ground-only":{"cost_units":10,"pads":["P1.GND"]},
                "power-only":{"cost_units":10,"pads":["P1.POS"]},
                "shared":{"cost_units":12,"pads":["P1.GND","P1.POS"]},
            },
        }})
    }

    fn apply_probe_selection_input(project: &mut Project, input: serde_json::Value) {
        project
            .apply(project.head(), |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap();
    }

    #[test]
    fn a_shared_probe_setup_costs_less_than_two_single_pad_setups() {
        let mut project = probe_coverage_fixture();
        let input = probe_selection_input();
        apply_probe_selection_input(&mut project, input.clone());
        let shared = project.probe_selection_report(2, "power-cycle").unwrap();
        assert_eq!(
            shared["selected_setups"],
            serde_json::json!([
                {"setup_id":"shared","cost_units":12,"pads":["P1.GND","P1.POS"]},
            ])
        );
        assert_eq!(shared["total_cost_units"], 12);
        let mut split_only = input;
        split_only["plan"]["setups"]
            .as_object_mut()
            .unwrap()
            .remove("shared");
        apply_probe_selection_input(&mut project, split_only);
        let split = project.probe_selection_report(3, "power-cycle").unwrap();
        assert_eq!(split["selected_setups"].as_array().unwrap().len(), 2);
        assert_eq!(split["total_cost_units"], 20);
        assert_eq!(split["outcome"], "covered");
    }

    fn fixture_datum_input() -> serde_json::Value {
        serde_json::json!({"op":"set_fixture_datums","id":"plate","datums":{
            "origin_hole":"H1","x_axis_hole":"H2","orientation_hole":"H3",
        }})
    }

    fn fixture_plate_project(third: [i32; 2]) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"outline","min":[0,0],"max":[20,20]}),
                    json!({"op":"hole","id":"H1","at":[4,4],"diameter":1}),
                    json!({"op":"hole","id":"H2","at":[10,4],"diameter":1}),
                    json!({"op":"hole","id":"H3","at":third,"diameter":1}),
                    fixture_datum_input(),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn three_tooling_holes_define_one_fixture_plate_frame() {
        let project = fixture_plate_project([4, 12]);
        let report = project.fixture_datum_report(1, "plate").unwrap();
        assert_eq!(
            report["source_holes"],
            serde_json::json!(["H1", "H2", "H3"])
        );
        assert_eq!(report["origin_um"], serde_json::json!([4000, 4000]));
        assert_eq!(
            report["axis_vectors_um"],
            serde_json::json!({"x":[6000,0],"y":[0,6000]})
        );
        assert_eq!(report["outcome"], "frame_resolved");
        let collinear = fixture_plate_project([14, 4]);
        let failure = collinear.fixture_datum_report(1, "plate").unwrap_err();
        assert!(failure.to_string().contains("collinear hole centers"));
    }

    fn fixture_spring_input(height: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_fixture_spring_check","id":"spring-P1","check":{
            "pad":"P1.POS","free_height_um":height,"working_height_um":5300,
            "minimum_compression_um":500,"maximum_compression_um":1100,
        }})
    }

    fn apply_fixture_spring_input(project: &mut Project, height: u32) {
        project
            .apply(project.head(), |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(fixture_spring_input(height))?,
                    crate::parts::get,
                )
            })
            .unwrap();
    }

    #[test]
    fn a_short_fixture_spring_pin_misses_minimum_compression() {
        let mut project = probe_coverage_fixture();
        for height in [5500, 5800, 6500] {
            apply_fixture_spring_input(&mut project, height);
        }
        let short = project.fixture_spring_report(2, "spring-P1").unwrap();
        assert_eq!(short["compression_um"], 200);
        assert_eq!(short["minimum_margin_um"], -300);
        assert_eq!(short["outcome"], "under_compressed");
        let within = project.fixture_spring_report(3, "spring-P1").unwrap();
        assert_eq!(within["minimum_margin_um"], 0);
        assert_eq!(within["outcome"], "within_limits");
        let long = project.fixture_spring_report(4, "spring-P1").unwrap();
        assert_eq!(long["maximum_margin_um"], -100);
        assert_eq!(long["outcome"], "over_compressed");
    }

    #[test]
    fn fixture_spring_travel_follows_undo_and_checkpoint_restore() {
        let mut project = probe_coverage_fixture();
        apply_fixture_spring_input(&mut project, 5500);
        apply_fixture_spring_input(&mut project, 6000);
        project.checkpoint(3, "working-spring".into()).unwrap();
        project.undo(3).unwrap();
        let undone = project.head();
        project.restore(undone, "working-spring").unwrap();
        let restored = project.head();
        for (revision, height) in [(undone, 5500), (restored, 6000)] {
            let mut fresh = probe_coverage_fixture();
            apply_fixture_spring_input(&mut fresh, height);
            let mut expected = fresh.fixture_spring_report(2, "spring-P1").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .fixture_spring_report(revision, "spring-P1")
                    .unwrap(),
                expected
            );
        }
    }

    fn fixture_support_input(at_um: [i32; 2]) -> serde_json::Value {
        serde_json::json!({"op":"set_fixture_support_post","id":"brace","post":{
            "at_um":at_um,"diameter_um":1000,
        }})
    }

    fn fixture_support_project() -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"outline","min":[0,0],"max":[20,15]}),
                    json!({"op":"place","id":"R1","part":"R-1206","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"bottom"}),
                    fixture_support_input([4500, 4000]),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_relocated_support_post_avoids_the_bottom_component() {
        let mut project = fixture_support_project();
        project
            .apply(1, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(fixture_support_input([8000, 4000]))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        let first = project.fixture_support_report(1, "brace").unwrap();
        let second = project.fixture_support_report(2, "brace").unwrap();
        assert_eq!(first["affected_components"], serde_json::json!(["R1"]));
        assert_eq!(first["outcome"], "overlaps_bottom_courtyard");
        assert_eq!(second["affected_components"], serde_json::json!([]));
        assert_eq!(second["outcome"], "clear_of_bottom_courtyards");
    }

    #[test]
    fn fixture_support_comparison_swaps_positions_and_findings() {
        let mut project = fixture_support_project();
        project
            .apply(1, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(fixture_support_input([8000, 4000]))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        let forward = project.compare_fixture_support(1, 2, "brace").unwrap();
        let reverse = project.compare_fixture_support(2, 1, "brace").unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(
            forward["old"]["inputs"]["at_um"],
            serde_json::json!([4500, 4000])
        );
        assert_eq!(
            forward["new"]["inputs"]["at_um"],
            serde_json::json!([8000, 4000])
        );
        assert_eq!(forward["old"]["outcome"], "overlaps_bottom_courtyard");
        assert_eq!(forward["new"]["outcome"], "clear_of_bottom_courtyards");
    }

    #[test]
    fn missing_fixture_support_diameter_leaves_the_project_unchanged() {
        let mut project = fixture_support_project();
        let before = project.fixture_support_report(1, "brace").unwrap();
        let mut input = fixture_support_input([8000, 4000]);
        input["post"]
            .as_object_mut()
            .unwrap()
            .remove("diameter_um")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("missing field `diameter_um`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.fixture_support_report(2, "brace").is_err());
        assert_eq!(project.fixture_support_report(1, "brace").unwrap(), before);
    }

    fn fixture_force_input(name: &str, count: usize, limit_mn: u64) -> serde_json::Value {
        let forces: BTreeMap<_, _> = (0..count)
            .map(|index| (format!("spring-{index:02}"), 250))
            .collect();
        serde_json::json!({"op":"set_fixture_force_budget","id":name,"budget":{
            "limit_mn":limit_mn,"spring_forces_mn":forces,
        }})
    }

    fn fixture_force_project(inputs: Vec<serde_json::Value>) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for index in 0..10 {
                    let part = format!("P{index}");
                    let place = json!({"op":"place","id":part,"part":"POWER-2","library_revision":1,
                    "at":[4+3*index,4],"rotation":0,"side":"top"});
                    crate::model::edit(board, serde_json::from_value(place)?, crate::parts::get)?;
                    let mut spring = fixture_spring_input(6000);
                    spring["id"] = json!(format!("spring-{index:02}"));
                    spring["check"]["pad"] = json!(format!("{part}.POS"));
                    crate::model::edit(board, serde_json::from_value(spring)?, crate::parts::get)?;
                }
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn ten_equal_fixture_springs_exert_ten_times_one_force() {
        let project = fixture_force_project(vec![
            fixture_force_input("single", 1, 2250),
            fixture_force_input("loaded", 10, 2250),
        ]);
        let single = project.fixture_force_report(1, "single").unwrap();
        let loaded = project.fixture_force_report(1, "loaded").unwrap();
        assert_eq!(single["total_force_mn"], 250);
        assert_eq!(loaded["total_force_mn"], 2500);
        assert_eq!(loaded["spring_forces"].as_array().unwrap().len(), 10);
        assert_eq!(loaded["spring_forces"][9]["pad"], "P9.POS");
        assert_eq!(loaded["excess_mn"], 250);
        assert_eq!(loaded["outcome"], "over_limit");
    }

    #[test]
    fn fixture_force_review_bytes_ignore_independent_budget_order() {
        let evaluate = |reverse| {
            let mut budgets = vec![
                fixture_force_input("alpha", 2, 250),
                fixture_force_input("beta", 4, 750),
            ];
            if reverse {
                budgets.reverse();
            }
            let report = fixture_force_project(budgets)
                .fixture_force_review(1)
                .unwrap();
            assert_eq!(report["findings"][0]["budget_id"], "alpha");
            assert_eq!(report["findings"][1]["budget_id"], "beta");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    fn fixture_drill_input() -> serde_json::Value {
        serde_json::json!({"op":"set_fixture_drill_chart","id":"pilot-plate","chart":{
            "probe_diameters_um":{"spring-02":850,"spring-00":700},
        }})
    }

    #[test]
    fn each_selected_fixture_probe_has_one_numbered_hole() {
        let project = fixture_force_project(vec![fixture_drill_input()]);
        let report = project.fixture_drill_report(1, "pilot-plate").unwrap();
        assert_eq!(report["outcome"], "holes_numbered");
        assert_eq!(
            report["holes"],
            serde_json::json!([
                {"number":1,"probe_id":"spring-00","pad":"P0.POS","at_um":[4000,4000],"diameter_um":700},
                {"number":2,"probe_id":"spring-02","pad":"P2.POS","at_um":[10000,4000],"diameter_um":850},
            ])
        );
    }

    fn flying_probe_reach_input(corner: [i32; 2]) -> serde_json::Value {
        serde_json::json!({"op":"set_flying_probe_reach","id":"station","plan":{
            "heads":{
                "west":{"side":"top","bounds_um":{"min":[0,0],"max":[7000,10000]}},
                "east":{"side":"top","bounds_um":{"min":[5000,0],"max":[12000,10000]}},
                "lower":{"side":"bottom","bounds_um":{"min":[0,0],"max":[12000,10000]}},
            },
            "targets":{"corner":{"side":"top","at_um":corner}},
        }})
    }

    fn flying_probe_reach_project(corner: [i32; 2]) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(flying_probe_reach_input(corner))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        project
    }

    #[test]
    fn a_flying_probe_corner_is_reachable_by_only_one_head() {
        let project = flying_probe_reach_project([12000, 10000]);
        let report = project.flying_probe_reach_report(1, "station").unwrap();
        assert_eq!(
            report["targets"],
            serde_json::json!([
                {"target_id":"corner","at_um":[12000,10000],"side":"top","reachable_heads":["east"]},
            ])
        );
        assert_eq!(report["outcome"], "reachable");
        let outside = flying_probe_reach_project([12500, 10000]);
        let report = outside.flying_probe_reach_report(1, "station").unwrap();
        assert_eq!(report["unreachable_targets"], serde_json::json!(["corner"]));
        assert_eq!(report["outcome"], "unreachable_targets");
    }

    fn flying_probe_lift_input(minimum_lift_um: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_flying_probe_lift","id":"traverse","plan":{
            "side":"top","clearance_um":250,"minimum_lift_um":minimum_lift_um,
        }})
    }

    fn flying_probe_lift_project(minimum_lift_um: u32) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"place","id":"R1","part":"R-0805","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    flying_probe_lift_input(minimum_lift_um),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_tall_connector_increases_the_modeled_flying_probe_clearance() {
        let mut project = flying_probe_lift_project(900);
        project
            .apply(1, |board| {
                let connector = serde_json::json!({"op":"place","id":"J1","part":"B2B-PH-K-S",
                "library_revision":1,"at":[10,10],"rotation":0,"side":"top"});
                crate::model::edit(board, serde_json::from_value(connector)?, crate::parts::get)
            })
            .unwrap();
        let low = project.flying_probe_lift_report(1, "traverse").unwrap();
        let high = project.flying_probe_lift_report(2, "traverse").unwrap();
        assert_eq!(low["modeled_lift_um"], 900);
        assert_eq!(high["component_heights_um"]["J1"], 6000);
        assert_eq!(high["tallest_components"], serde_json::json!(["J1"]));
        assert_eq!(high["modeled_lift_um"], 6250);
        assert_eq!(high["outcome"], "modeled_clearance");
    }

    #[test]
    fn flying_probe_lift_follows_undo_and_checkpoint_restore() {
        let mut project = flying_probe_lift_project(900);
        project
            .apply(1, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(flying_probe_lift_input(1500))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        project.checkpoint(2, "high-traverse".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "high-traverse").unwrap();
        let restored = project.head();
        for (revision, height) in [(undone, 900), (restored, 1500)] {
            let fresh = flying_probe_lift_project(height);
            let mut expected = fresh.flying_probe_lift_report(1, "traverse").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .flying_probe_lift_report(revision, "traverse")
                    .unwrap(),
                expected
            );
        }
    }

    fn flying_probe_visit_input(targets: &[&str]) -> serde_json::Value {
        serde_json::json!({"op":"set_flying_probe_visits","id":"program","plan":{
            "reach_plan":"station","targets":targets,
        }})
    }

    fn flying_probe_visit_project(targets: &[&str]) -> Project {
        let mut reach = flying_probe_reach_input([12000, 10000]);
        reach["plan"]["targets"]["center"] = serde_json::json!({"side":"top","at_um":[6000,5000]});
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [reach, flying_probe_visit_input(targets)] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_repeated_flying_probe_target_needs_only_one_visit() {
        let project = flying_probe_visit_project(&["corner", "center", "corner"]);
        let report = project.flying_probe_visit_report(1, "program").unwrap();
        assert_eq!(
            report["inputs"]["targets"],
            serde_json::json!(["corner", "center", "corner"])
        );
        assert_eq!(
            report["visits"],
            serde_json::json!([
                {"target_id":"corner","at_um":[12000,10000],"side":"top"},
                {"target_id":"center","at_um":[6000,5000],"side":"top"},
            ])
        );
        assert_eq!(report["duplicate_count"], 1);
    }

    #[test]
    fn flying_probe_visit_comparison_swaps_the_saved_orders() {
        let mut project = flying_probe_visit_project(&["corner", "center"]);
        project
            .apply(1, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(flying_probe_visit_input(&["center", "corner"]))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        let forward = project
            .compare_flying_probe_visits(1, 2, "program")
            .unwrap();
        let reverse = project
            .compare_flying_probe_visits(2, 1, "program")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["visits"][0], forward["new"]["visits"][1]);
        assert_eq!(forward["old"]["visits"][1], forward["new"]["visits"][0]);
        assert_eq!(forward["old"]["visits"][0]["target_id"], "corner");
        assert_eq!(forward["new"]["visits"][0]["target_id"], "center");
    }

    #[test]
    fn incomplete_flying_probe_visit_order_creates_no_successful_result() {
        let mut project = flying_probe_visit_project(&["corner", "center"]);
        let before = project.flying_probe_visit_report(1, "program").unwrap();
        let mut input = flying_probe_visit_input(&["center", "corner"]);
        input["plan"]
            .as_object_mut()
            .unwrap()
            .remove("targets")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("missing field `targets`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.flying_probe_visit_report(2, "program").is_err());
        assert_eq!(
            project.flying_probe_visit_report(1, "program").unwrap(),
            before
        );
    }

    fn flying_probe_continuity_input(name: &str, anchor_pad: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_flying_probe_continuity","id":name,"check":{
            "net":"POWER","anchor_pad":anchor_pad,
        }})
    }

    fn flying_probe_continuity_project(inputs: Vec<serde_json::Value>) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for index in 1..=3 {
                let input = json!({"op":"place","id":format!("P{index}"),"part":"POWER-2","library_revision":1,
                    "at":[4*index,4],"rotation":0,"side":"top"});
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            for input in [
                json!({"op":"connect","net":"POWER","pads":["P3.POS","P1.POS","P2.POS"]}),
                json!({"op":"connect","net":"RETURN","pads":["P1.GND","P2.GND","P3.GND"]}),
            ].into_iter().chain(inputs) {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn flying_probe_continuity_pairs_include_every_branched_net_endpoint() {
        let project = flying_probe_continuity_project(vec![flying_probe_continuity_input(
            "branch", "P2.POS",
        )]);
        let report = project.flying_probe_continuity_report(1, "branch").unwrap();
        assert_eq!(report["resolved_net"], "POWER");
        assert_eq!(
            report["endpoints"],
            serde_json::json!(["P1.POS", "P2.POS", "P3.POS"])
        );
        assert_eq!(
            report["pairs"],
            serde_json::json!([["P2.POS", "P1.POS"], ["P2.POS", "P3.POS"]])
        );
        assert_eq!(report["outcome"], "pairs_planned");
    }

    #[test]
    fn flying_probe_continuity_review_bytes_ignore_independent_check_order() {
        let evaluate = |reverse| {
            let mut inputs = vec![
                flying_probe_continuity_input("alpha", "P1.POS"),
                flying_probe_continuity_input("beta", "P2.POS"),
            ];
            if reverse {
                inputs.reverse();
            }
            let report = flying_probe_continuity_project(inputs)
                .flying_probe_continuity_review(1)
                .unwrap();
            assert_eq!(report["findings"][0]["check_id"], "alpha");
            assert_eq!(report["findings"][1]["check_id"], "beta");
            assert_eq!(report["reports"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    fn flying_probe_isolation_input(name: &str, second_pad: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_flying_probe_isolation","id":name,"check":{
            "first_pad":"P1.POS","second_pad":second_pad,
        }})
    }

    #[test]
    fn unrelated_nets_receive_a_separate_flying_probe_isolation_check() {
        let project = flying_probe_continuity_project(vec![
            flying_probe_isolation_input("separate", "P2.GND"),
            flying_probe_isolation_input("shared", "P2.POS"),
        ]);
        let separate = project
            .flying_probe_isolation_report(1, "separate")
            .unwrap();
        let shared = project.flying_probe_isolation_report(1, "shared").unwrap();
        assert_eq!(
            separate["measurement"],
            serde_json::json!({
                "kind":"isolation","pads":["P1.POS","P2.GND"],"nets":["POWER","RETURN"],
            })
        );
        assert_eq!(separate["outcome"], "isolation_pair_planned");
        assert_eq!(shared["outcome"], "same_resolved_net");
        assert!(shared["measurement"].is_null());
    }

    fn bsdl_package_input(second_pad: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_bsdl_package_map","id":"device-map","map":{
            "component":"U1","package":"DEMO-2","pins":{
                "1":{"pad":"1","cell":0},"2":{"pad":second_pad,"cell":3},
            },
        }})
    }

    fn bsdl_package_project(second_pad: &str) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    json!({"op":"place","id":"U1","part":"R-0805","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    bsdl_package_input(second_pad),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn bsdl_package_report_identifies_the_missing_package_pin() {
        let project = bsdl_package_project("3");
        let report = project.bsdl_package_report(1, "device-map").unwrap();
        assert_eq!(report["component"], "U1");
        assert_eq!(
            report["resolved_pins"],
            serde_json::json!([
                {"package_pin":"1","pad":"1","endpoint":"U1.1","cell":0},
            ])
        );
        assert_eq!(
            report["missing_pins"],
            serde_json::json!([
                {"package_pin":"2","pad":"3","endpoint":"U1.3","cell":3},
            ])
        );
        assert_eq!(report["outcome"], "missing_package_pins");
    }

    fn boundary_scan_chain_input(devices: &[&str]) -> serde_json::Value {
        let devices: Vec<_> = devices
            .iter()
            .map(|component| serde_json::json!({"component":component,"tdi_pad":"1","tdo_pad":"2"}))
            .collect();
        serde_json::json!({"op":"set_boundary_scan_chain","id":"primary","chain":{"devices":devices}})
    }

    fn boundary_scan_chain_project(devices: &[&str]) -> Project {
        use serde_json::json;
        let mut project = Project::default();
        project.apply(0,|board| {
            for input in [
                json!({"op":"place","id":"U1","part":"R-0805","library_revision":1,"at":[4,4],"rotation":0,"side":"top"}),
                json!({"op":"place","id":"U2","part":"R-0805","library_revision":1,"at":[8,4],"rotation":0,"side":"top"}),
                json!({"op":"connect","net":"SCAN_LINK","pads":["U1.2","U2.1"]}),
                boundary_scan_chain_input(devices),
            ] {
                crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
            }
            Ok(())
        }).unwrap();
        project
    }

    #[test]
    fn boundary_scan_tdo_feeds_the_next_ordered_tdi() {
        let project = boundary_scan_chain_project(&["U1", "U2"]);
        let report = project.boundary_scan_chain_report(1, "primary").unwrap();
        assert_eq!(
            report["links"],
            serde_json::json!([
                {"tdo":"U1.2","tdi":"U2.1","tdo_net":"SCAN_LINK","tdi_net":"SCAN_LINK","connected":true},
            ])
        );
        assert_eq!(report["open_links"], 0);
        assert_eq!(report["outcome"], "connected_in_order");
        let reversed = boundary_scan_chain_project(&["U2", "U1"]);
        let report = reversed.boundary_scan_chain_report(1, "primary").unwrap();
        assert_eq!(report["links"][0]["connected"], false);
        assert_eq!(report["outcome"], "open_chain_links");
    }

    #[test]
    fn boundary_scan_chain_follows_undo_and_checkpoint_restore() {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        project
            .apply(1, |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(boundary_scan_chain_input(&["U2", "U1"]))?,
                    crate::parts::get,
                )
            })
            .unwrap();
        project.checkpoint(2, "reversed-chain".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "reversed-chain").unwrap();
        let restored = project.head();
        for (revision, order) in [(undone, ["U1", "U2"]), (restored, ["U2", "U1"])] {
            let fresh = boundary_scan_chain_project(&order);
            let mut expected = fresh.boundary_scan_chain_report(1, "primary").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .boundary_scan_chain_report(revision, "primary")
                    .unwrap(),
                expected
            );
        }
    }

    fn boundary_scan_instruction_input(second_bits: u16) -> serde_json::Value {
        serde_json::json!({"op":"set_boundary_scan_instruction_lengths","id":"widths","lengths":{
            "chain_id":"primary","bits_by_device":{"U1":4,"U2":second_bits},
        }})
    }

    fn apply_boundary_scan_instruction_input(project: &mut Project, second_bits: u16) {
        project
            .apply(project.head(), |board| {
                crate::model::edit(
                    board,
                    serde_json::from_value(boundary_scan_instruction_input(second_bits))?,
                    crate::parts::get,
                )
            })
            .unwrap();
    }

    #[test]
    fn two_four_bit_boundary_scan_devices_shift_eight_instruction_bits() {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        apply_boundary_scan_instruction_input(&mut project, 4);
        let report = project
            .boundary_scan_instruction_report(2, "widths")
            .unwrap();
        assert_eq!(report["total_bits"], 8);
        assert_eq!(
            report["devices"],
            serde_json::json!([
                {"component":"U1","bits":4,"offset_bits":0},
                {"component":"U2","bits":4,"offset_bits":4},
            ])
        );
        assert_eq!(report["outcome"], "instruction_length_resolved");
    }

    #[test]
    fn boundary_scan_instruction_comparison_swaps_the_saved_lengths() {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        apply_boundary_scan_instruction_input(&mut project, 4);
        apply_boundary_scan_instruction_input(&mut project, 7);
        let forward = project
            .compare_boundary_scan_instruction_lengths(2, 3, "widths")
            .unwrap();
        let reverse = project
            .compare_boundary_scan_instruction_lengths(3, 2, "widths")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["devices"][0], forward["new"]["devices"][0]);
        assert_eq!(forward["old"]["devices"][1]["bits"], 4);
        assert_eq!(forward["new"]["devices"][1]["bits"], 7);
        assert_eq!(forward["old"]["total_bits"], 8);
        assert_eq!(forward["new"]["total_bits"], 11);
    }

    #[test]
    fn missing_scan_device_instruction_length_creates_no_aggregate() {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        apply_boundary_scan_instruction_input(&mut project, 4);
        let before = project
            .boundary_scan_instruction_report(2, "widths")
            .unwrap();
        let mut input = boundary_scan_instruction_input(7);
        input["lengths"]["bits_by_device"]
            .as_object_mut()
            .unwrap()
            .remove("U2")
            .unwrap();
        let error = project
            .apply(2, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("bits_by_device is missing scan device"),
            "{error}"
        );
        assert!(error.to_string().contains("U2"), "{error}");
        assert_eq!(project.head(), 2);
        assert!(
            project
                .boundary_scan_instruction_report(3, "widths")
                .is_err()
        );
        assert_eq!(
            project
                .boundary_scan_instruction_report(2, "widths")
                .unwrap(),
            before
        );
    }

    fn boundary_scan_bypass_input(name: &str, active_bits: u16) -> serde_json::Value {
        serde_json::json!({"op":"set_boundary_scan_bypass_plan","id":name,"plan":{
            "chain_id":"primary","by_device":{"U1":{"mode":"register","bits":active_bits},"U2":{"mode":"bypass"}},
        }})
    }

    fn boundary_scan_bypass_project(plans: Vec<serde_json::Value>) -> Project {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        project
            .apply(1, |board| {
                for input in plans {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    fn boundary_scan_output_states_input(name: &str, second_state: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_boundary_scan_output_states","id":name,"states":{
            "chain_id":"primary","by_pad":{"U1.1":"high","U2.2":second_state},
        }})
    }

    fn boundary_scan_output_states_project(inputs: Vec<serde_json::Value>) -> Project {
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        project
            .apply(1, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    fn functional_resource_input(name: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_functional_resource_binding","id":name,"binding":{
            "steps":{"step-a":"meter-1","step-b":"meter-1"},
        }})
    }

    fn functional_resource_project(inputs: Vec<serde_json::Value>) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn two_simultaneous_steps_compete_for_one_meter() {
        let mut separate = functional_resource_input("pilot");
        separate["binding"]["steps"]["step-b"] = serde_json::json!("meter-2");
        let shared = functional_resource_project(vec![functional_resource_input("pilot")]);
        let report = shared.functional_resource_report(1, "pilot").unwrap();
        assert_eq!(
            report["contested_resources"],
            serde_json::json!(["meter-1"])
        );
        assert_eq!(report["outcome"], "resource_conflict");
        assert_eq!(
            report["steps"][0],
            serde_json::json!({"step":"step-a","resource":"meter-1"})
        );
        let distinct = functional_resource_project(vec![separate]);
        let available = distinct.functional_resource_report(1, "pilot").unwrap();
        assert_eq!(available["contested_resources"], serde_json::json!([]));
        assert_eq!(available["outcome"], "resources_available");
    }

    fn functional_stimulus_input(requested_mv: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_functional_stimulus_limit","id":"pilot","limits":{
            "pad":"P1.POS","maximum_mv":3300,"requested_mv":requested_mv,
        }})
    }

    fn functional_stimulus_project(requested_mv: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    functional_stimulus_input(requested_mv),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_request_above_the_functional_stimulus_limit_is_blocked() {
        let blocked = functional_stimulus_project(5000);
        let report = blocked.functional_stimulus_report(1, "pilot").unwrap();
        assert_eq!(report["maximum_mv"], 3300);
        assert_eq!(report["requested_mv"], 5000);
        assert_eq!(report["excess_mv"], 1700);
        assert_eq!(report["outcome"], "stimulus_blocked");
        let allowed = functional_stimulus_project(3300);
        let accepted = allowed.functional_stimulus_report(1, "pilot").unwrap();
        assert_eq!(accepted["excess_mv"], 0);
        assert_eq!(accepted["outcome"], "stimulus_allowed");
    }

    #[test]
    fn functional_stimulus_limits_follow_undo_and_redo() {
        let mut project = functional_stimulus_project(3300);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(functional_stimulus_input(5000))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project.checkpoint(2, "checked-limits".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "checked-limits").unwrap();
        let redone = project.head();
        for (revision, requested) in [(undone, 3300), (redone, 5000)] {
            let fresh = functional_stimulus_project(requested);
            let mut expected = fresh.functional_stimulus_report(1, "pilot").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .functional_stimulus_report(revision, "pilot")
                    .unwrap(),
                expected
            );
        }
    }

    fn functional_window_input(reading_mv: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_functional_measurement_window","id":"pilot","window":{
            "channel":"output-a","minimum_mv":900,"maximum_mv":3300,"reading_mv":reading_mv,
        }})
    }

    fn functional_window_project(reading_mv: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(functional_window_input(reading_mv))?;
                crate::model::edit(board, input, crate::parts::get)?;
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_functional_measurement_at_the_upper_bound_passes() {
        let upper = functional_window_project(3300);
        let report = upper.functional_window_report(1, "pilot").unwrap();
        assert_eq!(report["minimum_mv"], 900);
        assert_eq!(report["maximum_mv"], 3300);
        assert_eq!(report["reading_mv"], 3300);
        assert_eq!(report["outcome"], "within_window");
        let above = functional_window_project(3301);
        assert_eq!(
            above.functional_window_report(1, "pilot").unwrap()["outcome"],
            "above_window"
        );
        let below = functional_window_project(899);
        assert_eq!(
            below.functional_window_report(1, "pilot").unwrap()["outcome"],
            "below_window"
        );
    }

    #[test]
    fn functional_window_comparison_exchanges_old_and_new_values() {
        let mut project = functional_window_project(800);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(functional_window_input(3300))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project.compare_functional_windows(1, 2, "pilot").unwrap();
        let reverse = project.compare_functional_windows(2, 1, "pilot").unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["reading_mv"], 800);
        assert_eq!(forward["new"]["reading_mv"], 3300);
        assert_eq!(forward["old"]["outcome"], "below_window");
        assert_eq!(forward["new"]["outcome"], "within_window");
    }

    #[test]
    fn missing_functional_window_maximum_leaves_the_project_unchanged() {
        let mut project = functional_window_project(3300);
        let before = project.functional_window_report(1, "pilot").unwrap();
        let mut input = functional_window_input(3300);
        input["window"]
            .as_object_mut()
            .unwrap()
            .remove("maximum_mv")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("missing field `maximum_mv`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.functional_window_report(2, "pilot").is_err());
        assert_eq!(
            project.functional_window_report(1, "pilot").unwrap(),
            before
        );
    }

    fn functional_retry_input(name: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_functional_retry_rule","id":name,"rule":{
            "attempts":[
                {"outcome":"failed","detail":"probe_no_contact"},
                {"outcome":"passed","detail":"probe_contact"},
            ],
        }})
    }

    fn functional_retry_project(inputs: Vec<serde_json::Value>) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_second_functional_retry_attempt_keeps_the_first_failure() {
        let project = functional_retry_project(vec![functional_retry_input("pilot")]);
        let report = project.functional_retry_report(1, "pilot").unwrap();
        assert_eq!(report["attempts"].as_array().unwrap().len(), 2);
        assert_eq!(
            report["attempts"][0],
            serde_json::json!({
                "attempt":1,"outcome":"failed","detail":"probe_no_contact",
            })
        );
        assert_eq!(report["first_failure"], report["attempts"][0]);
        assert_eq!(report["attempts"][1]["outcome"], "passed");
        assert_eq!(report["attempts"][1]["detail"], "probe_contact");
        assert_eq!(report["outcome"], "retry_succeeded");
    }

    #[test]
    fn functional_retry_review_bytes_ignore_independent_rule_order() {
        let evaluate = |reverse| {
            let mut rules = vec![
                functional_retry_input("alpha"),
                functional_retry_input("beta"),
            ];
            if reverse {
                rules.reverse();
            }
            let report = functional_retry_project(rules)
                .functional_retry_review(1)
                .unwrap();
            assert_eq!(report["findings"][0]["rule_id"], "alpha");
            assert_eq!(report["findings"][1]["rule_id"], "beta");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    fn functional_cleanup_input(status: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_functional_cleanup_steps","id":"pilot","cleanup":{
            "run_status":status,
            "supplies":{"supply-5v":"shutdown","supply-3v3":"discharge"},
        }})
    }

    fn functional_cleanup_project(status: &str) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    functional_cleanup_input(status),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn functional_cleanup_step_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-functional-cleanup-{}.etch",
            std::process::id()
        ));
        let input = functional_cleanup_input("aborted");
        let project = functional_cleanup_project("aborted");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FUNCTIONAL_CLEANUP_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().functional_fixture).unwrap();
        assert_eq!(inputs["cleanup_steps"]["pilot"], input["cleanup"]);
        assert_eq!(inputs["cleanup_steps"]["pilot"]["run_status"], "aborted");
        assert_eq!(
            inputs["cleanup_steps"]["pilot"]["supplies"]["supply-5v"],
            "shutdown"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_aborted_functional_run_still_schedules_supply_shutdown() {
        let aborted = functional_cleanup_project("aborted");
        let report = aborted.functional_cleanup_report(1, "pilot").unwrap();
        assert_eq!(report["run_status"], "aborted");
        assert_eq!(report["outcome"], "shutdown_scheduled");
        assert_eq!(
            report["scheduled_steps"],
            serde_json::json!([
                {"supply":"supply-3v3","action":"discharge"},
                {"supply":"supply-5v","action":"shutdown"},
            ])
        );
        let completed = functional_cleanup_project("completed");
        let finished = completed.functional_cleanup_report(1, "pilot").unwrap();
        assert_eq!(finished["outcome"], "shutdown_not_required");
        assert_eq!(finished["scheduled_steps"], serde_json::json!([]));
    }

    #[test]
    fn functional_retry_rule_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-functional-retry-{}.etch",
            std::process::id()
        ));
        let input = functional_retry_input("pilot");
        let project = functional_retry_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FUNCTIONAL_RETRY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().functional_fixture).unwrap();
        assert_eq!(inputs["retry_rules"]["pilot"], input["rule"]);
        assert_eq!(
            inputs["retry_rules"]["pilot"]["attempts"][0]["outcome"],
            "failed"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn functional_measurement_window_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-functional-window-{}.etch",
            std::process::id()
        ));
        let input = functional_window_input(3300);
        let project = functional_window_project(3300);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FUNCTIONAL_WINDOW_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().functional_fixture).unwrap();
        assert_eq!(inputs["measurement_windows"]["pilot"], input["window"]);
        assert_eq!(inputs["measurement_windows"]["pilot"]["maximum_mv"], 3300);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn functional_stimulus_limit_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-functional-stimulus-{}.etch",
            std::process::id()
        ));
        let input = functional_stimulus_input(5000);
        let project = functional_stimulus_project(5000);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FUNCTIONAL_STIMULUS_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().functional_fixture).unwrap();
        assert_eq!(inputs["stimulus_limits"]["pilot"], input["limits"]);
        assert_eq!(inputs["stimulus_limits"]["pilot"]["requested_mv"], 5000);
        fs::remove_file(path).unwrap();
    }

    fn station_identity_input(second_identifier: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_station_identity","id":"incoming","record":{
            "stations":{"ict-1":"station-alpha","fct-1":second_identifier},
        }})
    }

    fn station_identity_project(second_identifier: &str) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(station_identity_input(second_identifier))?;
                crate::model::edit(board, input, crate::parts::get)?;
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn two_stations_use_distinct_identifiers() {
        let distinct = station_identity_project("station-beta");
        let report = distinct.station_identity_report(1, "incoming").unwrap();
        assert_eq!(report["duplicate_identifiers"], serde_json::json!([]));
        assert_eq!(report["outcome"], "identifiers_distinct");
        assert_eq!(
            report["stations"],
            serde_json::json!([
                {"station":"fct-1","identifier":"station-beta"},
                {"station":"ict-1","identifier":"station-alpha"},
            ])
        );
        let duplicate = station_identity_project("station-alpha");
        let conflict = duplicate.station_identity_report(1, "incoming").unwrap();
        assert_eq!(
            conflict["duplicate_identifiers"],
            serde_json::json!(["station-alpha"])
        );
        assert_eq!(conflict["outcome"], "identifier_conflict");
    }

    fn calibration_expiry_input(measurement_day: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_calibration_expiry","id":"meter-7","record":{
            "calibration_day":10,"valid_days":30,"measurement_day":measurement_day,
        }})
    }

    fn calibration_expiry_project(measurement_day: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                let input = serde_json::from_value(calibration_expiry_input(measurement_day))?;
                crate::model::edit(board, input, crate::parts::get)?;
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_late_calibration_measurement_is_marked_for_review() {
        let late = calibration_expiry_project(45);
        let report = late.calibration_expiry_report(1, "meter-7").unwrap();
        assert_eq!(report["expires_day"], 40);
        assert_eq!(report["measurement_day"], 45);
        assert_eq!(report["days_late"], 5);
        assert_eq!(report["outcome"], "marked_for_review");
        let current = calibration_expiry_project(40);
        let accepted = current.calibration_expiry_report(1, "meter-7").unwrap();
        assert_eq!(accepted["days_late"], 0);
        assert_eq!(accepted["outcome"], "calibration_current");
    }

    #[test]
    fn calibration_expiry_follows_undo_and_redo() {
        let mut project = calibration_expiry_project(35);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(calibration_expiry_input(45))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project.checkpoint(2, "checked-calibration".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "checked-calibration").unwrap();
        let redone = project.head();
        for (revision, measurement) in [(undone, 35), (redone, 45)] {
            let fresh = calibration_expiry_project(measurement);
            let mut expected = fresh.calibration_expiry_report(1, "meter-7").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .calibration_expiry_report(revision, "meter-7")
                    .unwrap(),
                expected
            );
        }
    }

    fn unit_result_input(receipts: Vec<(&str, &str)>) -> serde_json::Value {
        let receipts: Vec<_> = receipts
            .iter()
            .map(|(receipt, outcome)| serde_json::json!({"receipt_id":receipt,"outcome":outcome}))
            .collect();
        serde_json::json!({"op":"set_unit_result_ingestion","id":"unit-001","record":{
            "unit_serial":"serial-001","receipts":receipts,
        }})
    }

    fn unit_result_project(inputs: Vec<serde_json::Value>) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_repeated_unit_receipt_stays_idempotent() {
        let single = unit_result_project(vec![unit_result_input(vec![("receipt-1", "passed")])]);
        let repeated = unit_result_project(vec![unit_result_input(vec![
            ("receipt-1", "passed"),
            ("receipt-1", "passed"),
        ])]);
        let once = single.unit_result_report(1, "unit-001").unwrap();
        let twice = repeated.unit_result_report(1, "unit-001").unwrap();
        assert_eq!(once["receipts"], twice["receipts"]);
        assert_eq!(once["ingested_count"], 1);
        assert_eq!(twice["ingested_count"], 1);
        assert_eq!(once["duplicates_ignored"], 0);
        assert_eq!(twice["duplicates_ignored"], 1);
        assert_eq!(once["outcome"], twice["outcome"]);
        assert_eq!(once["outcome"], "receipts_ingested");
    }

    #[test]
    fn unit_result_comparison_exchanges_old_and_new_receipts() {
        let mut project =
            unit_result_project(vec![unit_result_input(vec![("receipt-1", "passed")])]);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(unit_result_input(vec![
                    ("receipt-1", "passed"),
                    ("receipt-2", "failed"),
                ]))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_unit_result_ingestion(1, 2, "unit-001")
            .unwrap();
        let reverse = project
            .compare_unit_result_ingestion(2, 1, "unit-001")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["ingested_count"], 1);
        assert_eq!(forward["new"]["ingested_count"], 2);
        assert_eq!(forward["old"]["receipts"][0]["receipt_id"], "receipt-1");
        assert_eq!(forward["new"]["receipts"][1]["receipt_id"], "receipt-2");
    }

    #[test]
    fn incomplete_unit_result_ingestion_leaves_the_project_unchanged() {
        let mut project =
            unit_result_project(vec![unit_result_input(vec![("receipt-1", "passed")])]);
        let before = project.unit_result_report(1, "unit-001").unwrap();
        let mut input = unit_result_input(vec![("receipt-1", "passed"), ("receipt-2", "failed")]);
        input["record"]
            .as_object_mut()
            .unwrap()
            .remove("receipts")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("missing field `receipts`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.unit_result_report(2, "unit-001").is_err());
        assert_eq!(project.unit_result_report(1, "unit-001").unwrap(), before);
    }

    #[test]
    fn unit_result_ingestion_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-unit-result-{}.etch", std::process::id()));
        let input = unit_result_input(vec![("receipt-1", "passed"), ("receipt-2", "failed")]);
        let project = unit_result_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEST_RESULT_INGESTION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_results).unwrap();
        assert_eq!(inputs["unit_results"]["unit-001"], input["record"]);
        assert_eq!(
            inputs["unit_results"]["unit-001"]["receipts"][0]["outcome"],
            "passed"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn calibration_expiry_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-calibration-expiry-{}.etch",
            std::process::id()
        ));
        let input = calibration_expiry_input(45);
        let project = calibration_expiry_project(45);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEST_RESULT_CALIBRATION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_results).unwrap();
        assert_eq!(inputs["calibration_expiries"]["meter-7"], input["record"]);
        assert_eq!(
            inputs["calibration_expiries"]["meter-7"]["measurement_day"],
            45
        );
        fs::remove_file(path).unwrap();
    }

    fn failure_localization_input(pad: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_failure_localization","id":"probe-4","record":{
            "probe":"probe-4","pad":pad,
        }})
    }

    fn failure_localization_project(pad: &str) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    failure_localization_input(pad),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_failed_probe_resolves_to_one_pad() {
        let project = failure_localization_project("P1.POS");
        let report = project.failure_localization_report(1, "probe-4").unwrap();
        assert_eq!(report["probe"], "probe-4");
        assert_eq!(report["pad"], "P1.POS");
        assert_eq!(report["outcome"], "pad_resolved");
        assert_eq!(report["inputs"]["pad"], "P1.POS");
    }

    #[test]
    fn failure_localization_review_bytes_ignore_independent_record_order() {
        let evaluate = |reverse| {
            let mut inputs = vec![cleanup_place_p1(), failure_localization_input("P1.POS")];
            let mut second = failure_localization_input("P1.POS");
            second["id"] = serde_json::json!("probe-9");
            second["record"]["probe"] = serde_json::json!("probe-9");
            inputs.push(second);
            if reverse {
                inputs.swap(1, 2);
            }
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    for input in inputs {
                        crate::model::edit(
                            board,
                            serde_json::from_value(input)?,
                            crate::parts::get,
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
            let report = project.test_result_failure_review(1).unwrap();
            assert_eq!(report["findings"][0]["record_id"], "probe-4");
            assert_eq!(report["findings"][1]["record_id"], "probe-9");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    fn cleanup_place_p1() -> serde_json::Value {
        serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
            "at":[4,4],"rotation":0,"side":"top"})
    }

    #[test]
    fn failure_localization_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-failure-localization-{}.etch",
            std::process::id()
        ));
        let input = failure_localization_input("P1.POS");
        let project = failure_localization_project("P1.POS");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEST_RESULT_FAILURE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_results).unwrap();
        assert_eq!(inputs["failure_localizations"]["probe-4"], input["record"]);
        assert_eq!(inputs["failure_localizations"]["probe-4"]["pad"], "P1.POS");
        fs::remove_file(path).unwrap();
    }

    fn retest_lineage_input(unit_serial: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_retest_lineage","id":"repair-1","record":{
            "unit_serial":unit_serial,"original_run":"run-100","retest_run":"run-205",
        }})
    }

    fn retest_lineage_project(unit_serial: &str) -> Project {
        let inputs = vec![retest_lineage_input(unit_serial)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_repaired_unit_links_both_runs() {
        let project = retest_lineage_project("unit-042");
        let report = project.retest_lineage_report(1, "repair-1").unwrap();
        assert_eq!(report["unit_serial"], "unit-042");
        assert_eq!(
            report["runs"],
            serde_json::json!([
                {"role":"original","run_id":"run-100"},
                {"role":"retest","run_id":"run-205"},
            ])
        );
        assert_eq!(report["outcome"], "runs_linked");
        assert_eq!(report["inputs"]["retest_run"], "run-205");
    }

    #[test]
    fn retest_lineage_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-retest-lineage-{}.etch",
            std::process::id()
        ));
        let input = retest_lineage_input("unit-042");
        let project = retest_lineage_project("unit-042");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEST_RESULT_RETEST_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_results).unwrap();
        assert_eq!(inputs["retest_lineages"]["repair-1"], input["record"]);
        assert_eq!(
            inputs["retest_lineages"]["repair-1"]["retest_run"],
            "run-205"
        );
        fs::remove_file(path).unwrap();
    }

    fn feeder_slot_input(second_slot: &str) -> serde_json::Value {
        serde_json::json!({"op":"set_feeder_slot_assignment","id":"pilot","assignment":{
            "reels":{"reel-1":"slot-1","reel-2":second_slot},
        }})
    }

    fn feeder_slot_project(second_slot: &str) -> Project {
        let inputs = vec![feeder_slot_input(second_slot)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn two_reels_cannot_occupy_one_slot() {
        let conflict = feeder_slot_project("slot-1");
        let report = conflict.feeder_slot_report(1, "pilot").unwrap();
        assert_eq!(report["contested_slots"], serde_json::json!(["slot-1"]));
        assert_eq!(report["outcome"], "slot_conflict");
        assert_eq!(
            report["reels"][0],
            serde_json::json!({"reel":"reel-1","slot":"slot-1"})
        );
        let distinct = feeder_slot_project("slot-2");
        let available = distinct.feeder_slot_report(1, "pilot").unwrap();
        assert_eq!(available["contested_slots"], serde_json::json!([]));
        assert_eq!(available["outcome"], "slots_available");
    }

    fn nozzle_compatibility_input(
        package_size_mm: u32,
        nozzle_capacity_mm: u32,
    ) -> serde_json::Value {
        serde_json::json!({"op":"set_nozzle_compatibility","id":"nozzle-check","record":{
            "package":"qfn-32","nozzle":"nz-01",
            "package_size_mm":package_size_mm,"nozzle_capacity_mm":nozzle_capacity_mm,
        }})
    }

    fn nozzle_compatibility_project(package_size_mm: u32, nozzle_capacity_mm: u32) -> Project {
        let inputs = vec![nozzle_compatibility_input(
            package_size_mm,
            nozzle_capacity_mm,
        )];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_large_package_rejects_a_small_nozzle() {
        let rejected = nozzle_compatibility_project(60, 12);
        let report = rejected
            .nozzle_compatibility_report(1, "nozzle-check")
            .unwrap();
        assert_eq!(report["package_size_mm"], 60);
        assert_eq!(report["nozzle_capacity_mm"], 12);
        assert_eq!(report["shortfall_mm"], 48);
        assert_eq!(report["outcome"], "nozzle_too_small");
        let accepted = nozzle_compatibility_project(10, 12);
        let compatible = accepted
            .nozzle_compatibility_report(1, "nozzle-check")
            .unwrap();
        assert_eq!(compatible["shortfall_mm"], 0);
        assert_eq!(compatible["outcome"], "nozzle_compatible");
    }

    #[test]
    fn nozzle_compatibility_follows_undo_and_redo() {
        let mut project = nozzle_compatibility_project(10, 12);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(nozzle_compatibility_input(60, 12))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project.checkpoint(2, "checked-nozzles".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "checked-nozzles").unwrap();
        let redone = project.head();
        for (revision, package_size) in [(undone, 10), (redone, 60)] {
            let fresh = nozzle_compatibility_project(package_size, 12);
            let mut expected = fresh
                .nozzle_compatibility_report(1, "nozzle-check")
                .unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project
                    .nozzle_compatibility_report(revision, "nozzle-check")
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn nozzle_compatibility_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-nozzle-compatibility-{}.etch",
            std::process::id()
        ));
        let input = nozzle_compatibility_input(60, 12);
        let project = nozzle_compatibility_project(60, 12);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LINE_NOZZLE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().line_fixture).unwrap();
        assert_eq!(inputs["nozzles"]["nozzle-check"], input["record"]);
        assert_eq!(inputs["nozzles"]["nozzle-check"]["package_size_mm"], 60);
        fs::remove_file(path).unwrap();
    }

    fn reel_offset_input(quarter_turns: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_reel_orientation_offset","id":"reel-8","record":{
            "reel":"reel-8","base_angle_degrees":30,"quarter_turns":quarter_turns,
        }})
    }

    fn reel_offset_project(quarter_turns: u32) -> Project {
        let inputs = vec![reel_offset_input(quarter_turns)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_quarter_turn_changes_the_reel_pickup_angle_by_ninety_degrees() {
        let base = reel_offset_project(0);
        let start = base.reel_offset_report(1, "reel-8").unwrap();
        let turned = reel_offset_project(1);
        let quarter = turned.reel_offset_report(1, "reel-8").unwrap();
        assert_eq!(start["angle_degrees"], 30);
        assert_eq!(quarter["angle_degrees"], 120);
        assert_eq!(
            quarter["angle_degrees"].as_u64().unwrap() - start["angle_degrees"].as_u64().unwrap(),
            90
        );
        assert_eq!(quarter["outcome"], "pickup_angle_resolved");
        let full = reel_offset_project(3);
        let wrapped = full.reel_offset_report(1, "reel-8").unwrap();
        assert_eq!(wrapped["angle_degrees"], 300);
    }

    #[test]
    fn reel_offset_comparison_exchanges_old_and_new_values() {
        let mut project = reel_offset_project(0);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(reel_offset_input(1))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_reel_orientation_offsets(1, 2, "reel-8")
            .unwrap();
        let reverse = project
            .compare_reel_orientation_offsets(2, 1, "reel-8")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["quarter_turns"], 0);
        assert_eq!(forward["new"]["quarter_turns"], 1);
        assert_eq!(forward["old"]["angle_degrees"], 30);
        assert_eq!(forward["new"]["angle_degrees"], 120);
    }

    #[test]
    fn missing_reel_quarter_turns_leaves_the_project_unchanged() {
        let mut project = reel_offset_project(1);
        let before = project.reel_offset_report(1, "reel-8").unwrap();
        let mut input = reel_offset_input(1);
        input["record"]
            .as_object_mut()
            .unwrap()
            .remove("quarter_turns")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("missing field `quarter_turns`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.reel_offset_report(2, "reel-8").is_err());
        assert_eq!(project.reel_offset_report(1, "reel-8").unwrap(), before);
    }

    #[test]
    fn reel_orientation_offset_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-reel-offset-{}.etch", std::process::id()));
        let input = reel_offset_input(1);
        let project = reel_offset_project(1);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LINE_REEL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().line_fixture).unwrap();
        assert_eq!(inputs["reel_offsets"]["reel-8"], input["record"]);
        assert_eq!(inputs["reel_offsets"]["reel-8"]["quarter_turns"], 1);
        fs::remove_file(path).unwrap();
    }

    fn tray_pocket_input(requested_index: u32, skipped_index: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_tray_pocket_index","id":"tray-1","record":{
            "tray":"tray-1","requested_index":requested_index,"skipped_index":skipped_index,
        }})
    }

    fn tray_pocket_project(requested_index: u32, skipped_index: u32) -> Project {
        let inputs = vec![tray_pocket_input(requested_index, skipped_index)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_skipped_tray_pocket_advances_the_pickup_location() {
        let skipped = tray_pocket_project(4, 4);
        let report = skipped.tray_pocket_report(1, "tray-1").unwrap();
        assert_eq!(report["requested_index"], 4);
        assert_eq!(report["skipped_index"], 4);
        assert_eq!(report["pickup_index"], 5);
        assert_eq!(report["outcome"], "pickup_advanced");
        let direct = tray_pocket_project(4, 5);
        let unchanged = direct.tray_pocket_report(1, "tray-1").unwrap();
        assert_eq!(unchanged["pickup_index"], 4);
        assert_eq!(unchanged["outcome"], "pickup_direct");
    }

    #[test]
    fn tray_pocket_review_bytes_ignore_independent_record_order() {
        let evaluate = |reverse| {
            let mut records = vec![tray_pocket_input(4, 4), tray_pocket_input(7, 8)];
            records[1]["id"] = serde_json::json!("tray-2");
            records[1]["record"]["tray"] = serde_json::json!("tray-2");
            if reverse {
                records.reverse();
            }
            let mut project = Project::default();
            project
                .apply(0, |board| {
                    for input in records {
                        crate::model::edit(
                            board,
                            serde_json::from_value(input)?,
                            crate::parts::get,
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
            let report = project.line_tray_review(1).unwrap();
            assert_eq!(report["findings"][0]["record_id"], "tray-1");
            assert_eq!(report["findings"][1]["record_id"], "tray-2");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    #[test]
    fn tray_pocket_index_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-tray-pocket-{}.etch", std::process::id()));
        let input = tray_pocket_input(4, 4);
        let project = tray_pocket_project(4, 4);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LINE_TRAY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().line_fixture).unwrap();
        assert_eq!(inputs["tray_pockets"]["tray-1"], input["record"]);
        assert_eq!(inputs["tray_pockets"]["tray-1"]["skipped_index"], 4);
        fs::remove_file(path).unwrap();
    }

    fn changeover_input(first_feeders: Vec<&str>, second_feeders: Vec<&str>) -> serde_json::Value {
        serde_json::json!({"op":"set_changeover_count","id":"pilot","record":{
            "line":"line-a","first_job":"job-100","second_job":"job-200",
            "first_feeders":first_feeders,"second_feeders":second_feeders,
        }})
    }

    fn changeover_project(first_feeders: Vec<&str>, second_feeders: Vec<&str>) -> Project {
        let inputs = vec![changeover_input(first_feeders, second_feeders)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_shared_feeder_stays_loaded_across_jobs() {
        let project =
            changeover_project(vec!["feeder-8", "feeder-3"], vec!["feeder-8", "feeder-5"]);
        let report = project.changeover_report(1, "pilot").unwrap();
        assert_eq!(report["retained_feeders"], serde_json::json!(["feeder-8"]));
        assert_eq!(report["added_feeders"], serde_json::json!(["feeder-5"]));
        assert_eq!(report["removed_feeders"], serde_json::json!(["feeder-3"]));
        assert_eq!(report["outcome"], "shared_feeder_retained");
        let disjoint = changeover_project(vec!["feeder-1"], vec!["feeder-2"]);
        let required = disjoint.changeover_report(1, "pilot").unwrap();
        assert_eq!(required["retained_feeders"], serde_json::json!([]));
        assert_eq!(required["outcome"], "changeover_required");
    }

    #[test]
    fn changeover_count_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-changeover-{}.etch", std::process::id()));
        let input = changeover_input(vec!["feeder-8", "feeder-3"], vec!["feeder-8", "feeder-5"]);
        let project =
            changeover_project(vec!["feeder-8", "feeder-3"], vec!["feeder-8", "feeder-5"]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LINE_CHANGEOVER_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().line_fixture).unwrap();
        assert_eq!(inputs["changeovers"]["pilot"], input["record"]);
        assert_eq!(
            inputs["changeovers"]["pilot"]["second_feeders"][0],
            "feeder-8"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn feeder_slot_assignment_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-feeder-slot-{}.etch", std::process::id()));
        let input = feeder_slot_input("slot-2");
        let project = feeder_slot_project("slot-2");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, LINE_FEEDER_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().line_fixture).unwrap();
        assert_eq!(inputs["feeder_slots"]["pilot"], input["assignment"]);
        assert_eq!(inputs["feeder_slots"]["pilot"]["reels"]["reel-2"], "slot-2");
        fs::remove_file(path).unwrap();
    }

    fn squeegee_limit_input(stroke_mm: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_squeegee_travel_limit","id":"squeegee-1","record":{
            "frame":"frame-a","start_mm":70,"stroke_mm":stroke_mm,"frame_edge_mm":100,
        }})
    }

    fn squeegee_limit_project(stroke_mm: u32) -> Project {
        let inputs = vec![squeegee_limit_input(stroke_mm)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn a_frame_edge_bounds_the_squeegee_stroke() {
        let bounded = squeegee_limit_project(50);
        let report = bounded.squeegee_travel_report(1, "squeegee-1").unwrap();
        assert_eq!(report["start_mm"], 70);
        assert_eq!(report["stroke_mm"], 50);
        assert_eq!(report["frame_edge_mm"], 100);
        assert_eq!(report["bounded_stroke_mm"], 30);
        assert_eq!(report["end_mm"], 100);
        assert_eq!(report["outcome"], "stroke_bounded");
        let inside = squeegee_limit_project(20);
        let accepted = inside.squeegee_travel_report(1, "squeegee-1").unwrap();
        assert_eq!(accepted["bounded_stroke_mm"], 20);
        assert_eq!(accepted["end_mm"], 90);
        assert_eq!(accepted["outcome"], "stroke_within_frame");
    }

    #[test]
    fn squeegee_travel_limit_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-squeegee-limit-{}.etch",
            std::process::id()
        ));
        let input = squeegee_limit_input(50);
        let project = squeegee_limit_project(50);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PRINTING_SQUEEGEE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().printing_fixture).unwrap();
        assert_eq!(inputs["squeegee_limits"]["squeegee-1"], input["record"]);
        assert_eq!(inputs["squeegee_limits"]["squeegee-1"]["stroke_mm"], 50);
        fs::remove_file(path).unwrap();
    }

    fn paste_volume_input(stencil_thickness_um: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_paste_volume_estimate","id":"volume-1","record":{
            "aperture":"aperture-1","aperture_area_mm2":4,
            "stencil_thickness_um":stencil_thickness_um,
        }})
    }

    fn paste_volume_project(stencil_thickness_um: u32) -> Project {
        let inputs = vec![paste_volume_input(stencil_thickness_um)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn twice_the_stencil_thickness_doubles_the_ideal_paste_volume() {
        let thin = paste_volume_project(100);
        let single = thin.paste_volume_report(1, "volume-1").unwrap();
        assert_eq!(single["aperture_area_mm2"], 4);
        assert_eq!(single["stencil_thickness_um"], 100);
        assert_eq!(single["ideal_volume_nl"], 400);
        assert_eq!(single["outcome"], "volume_estimated");
        let thick = paste_volume_project(200);
        let doubled = thick.paste_volume_report(1, "volume-1").unwrap();
        assert_eq!(doubled["ideal_volume_nl"], 800);
        assert_eq!(
            doubled["ideal_volume_nl"].as_u64().unwrap(),
            single["ideal_volume_nl"].as_u64().unwrap() * 2
        );
    }

    #[test]
    fn paste_volume_estimate_follows_undo_and_redo() {
        let mut project = paste_volume_project(100);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(paste_volume_input(200))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        project.checkpoint(2, "checked-volumes".into()).unwrap();
        project.undo(2).unwrap();
        let undone = project.head();
        project.restore(undone, "checked-volumes").unwrap();
        let redone = project.head();
        for (revision, thickness) in [(undone, 100), (redone, 200)] {
            let fresh = paste_volume_project(thickness);
            let mut expected = fresh.paste_volume_report(1, "volume-1").unwrap();
            expected["revision"] = serde_json::json!(revision);
            assert_eq!(
                project.paste_volume_report(revision, "volume-1").unwrap(),
                expected
            );
        }
    }

    #[test]
    fn paste_volume_estimate_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-paste-volume-{}.etch", std::process::id()));
        let input = paste_volume_input(100);
        let project = paste_volume_project(100);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PRINTING_VOLUME_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().printing_fixture).unwrap();
        assert_eq!(inputs["paste_volumes"]["volume-1"], input["record"]);
        assert_eq!(
            inputs["paste_volumes"]["volume-1"]["stencil_thickness_um"],
            100
        );
        fs::remove_file(path).unwrap();
    }

    fn transfer_efficiency_input(transfer_percent: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_transfer_efficiency","id":"transfer-1","record":{
            "aperture":"aperture-1","ideal_volume_nl":400,"transfer_percent":transfer_percent,
        }})
    }

    fn transfer_efficiency_project(transfer_percent: u32) -> Project {
        let inputs = vec![transfer_efficiency_input(transfer_percent)];
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in inputs {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn half_transfer_halves_the_deposited_volume() {
        let full = transfer_efficiency_project(100);
        let complete = full.transfer_efficiency_report(1, "transfer-1").unwrap();
        assert_eq!(complete["deposited_volume_nl"], 400);
        assert_eq!(complete["transfer_percent"], 100);
        assert_eq!(complete["outcome"], "deposit_resolved");
        let half = transfer_efficiency_project(50);
        let reduced = half.transfer_efficiency_report(1, "transfer-1").unwrap();
        assert_eq!(reduced["deposited_volume_nl"], 200);
        assert_eq!(reduced["transfer_percent"], 50);
        assert_eq!(
            reduced["deposited_volume_nl"].as_u64().unwrap(),
            complete["deposited_volume_nl"].as_u64().unwrap() / 2
        );
    }

    #[test]
    fn transfer_efficiency_comparison_exchanges_old_and_new_values() {
        let mut project = transfer_efficiency_project(50);
        project
            .apply(1, |board| {
                let input = serde_json::from_value(transfer_efficiency_input(100))?;
                crate::model::edit(board, input, crate::parts::get)
            })
            .unwrap();
        let forward = project
            .compare_transfer_efficiency(1, 2, "transfer-1")
            .unwrap();
        let reverse = project
            .compare_transfer_efficiency(2, 1, "transfer-1")
            .unwrap();
        assert_eq!(forward["old"], reverse["new"]);
        assert_eq!(forward["new"], reverse["old"]);
        assert_eq!(forward["old"]["transfer_percent"], 50);
        assert_eq!(forward["new"]["transfer_percent"], 100);
        assert_eq!(forward["old"]["deposited_volume_nl"], 200);
        assert_eq!(forward["new"]["deposited_volume_nl"], 400);
    }

    #[test]
    fn missing_transfer_percent_leaves_the_project_unchanged() {
        let mut project = transfer_efficiency_project(50);
        let before = project.transfer_efficiency_report(1, "transfer-1").unwrap();
        let mut input = transfer_efficiency_input(100);
        input["record"]
            .as_object_mut()
            .unwrap()
            .remove("transfer_percent")
            .unwrap();
        let error = project
            .apply(1, |board| {
                crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)
            })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("missing field `transfer_percent`"),
            "{error}"
        );
        assert_eq!(project.head(), 1);
        assert!(project.transfer_efficiency_report(2, "transfer-1").is_err());
        assert_eq!(
            project.transfer_efficiency_report(1, "transfer-1").unwrap(),
            before
        );
    }

    #[test]
    fn transfer_efficiency_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-transfer-efficiency-{}.etch",
            std::process::id()
        ));
        let input = transfer_efficiency_input(50);
        let project = transfer_efficiency_project(50);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PRINTING_TRANSFER_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().printing_fixture).unwrap();
        assert_eq!(
            inputs["transfer_efficiencies"]["transfer-1"],
            input["record"]
        );
        assert_eq!(
            inputs["transfer_efficiencies"]["transfer-1"]["transfer_percent"],
            50
        );
        fs::remove_file(path).unwrap();
    }

    fn deposit_imbalance_input(deposit_nl: u32, paired_deposit_nl: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_deposit_imbalance","id":"pair-1","record":{
            "pad":"P1.POS","paired_pad":"P1.GND",
            "deposit_nl":deposit_nl,"paired_deposit_nl":paired_deposit_nl,
        }})
    }

    fn deposit_imbalance_project(deposit_nl: u32, paired_deposit_nl: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    deposit_imbalance_input(deposit_nl, paired_deposit_nl),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn one_undersized_deposit_flags_a_paired_pad() {
        let project = deposit_imbalance_project(100, 250);
        let report = project.deposit_imbalance_report(1, "pair-1").unwrap();
        assert_eq!(report["pad"], "P1.POS");
        assert_eq!(report["paired_pad"], "P1.GND");
        assert_eq!(report["flagged_pad"], "P1.POS");
        assert_eq!(report["outcome"], "under_deposit");
        let reversed = deposit_imbalance_project(250, 100);
        let mirrored = reversed.deposit_imbalance_report(1, "pair-1").unwrap();
        assert_eq!(mirrored["flagged_pad"], "P1.GND");
        assert_eq!(mirrored["outcome"], "under_deposit");
        let balanced = deposit_imbalance_project(200, 200);
        let accepted = balanced.deposit_imbalance_report(1, "pair-1").unwrap();
        assert!(accepted["flagged_pad"].is_null());
        assert_eq!(accepted["outcome"], "deposits_balanced");
    }

    #[test]
    fn deposit_imbalance_review_bytes_ignore_independent_record_order() {
        let evaluate = |reverse| {
            let mut records = [
                deposit_imbalance_input(100, 250),
                serde_json::json!({"op":"set_deposit_imbalance","id":"pair-2","record":{
                    "pad":"P1.POS","paired_pad":"P1.GND",
                    "deposit_nl":300,"paired_deposit_nl":200,
                }}),
            ];
            if reverse {
                records.reverse();
            }
            let mut project = Project::default();
            project.apply(0,|board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                        "at":[4,4],"rotation":0,"side":"top"}),
                    records[0].clone(),
                    records[1].clone(),
                ] {
                    crate::model::edit(board,serde_json::from_value(input)?,crate::parts::get)?;
                }
                Ok(())
            }).unwrap();
            let report = project.printing_deposit_review(1).unwrap();
            assert_eq!(report["findings"][0]["record_id"], "pair-1");
            assert_eq!(report["findings"][1]["record_id"], "pair-2");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        };
        assert_eq!(evaluate(false), evaluate(true));
    }

    #[test]
    fn deposit_imbalance_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-deposit-imbalance-{}.etch",
            std::process::id()
        ));
        let input = deposit_imbalance_input(100, 250);
        let project = deposit_imbalance_project(100, 250);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PRINTING_IMBALANCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().printing_fixture).unwrap();
        assert_eq!(inputs["deposit_imbalances"]["pair-1"], input["record"]);
        assert_eq!(
            inputs["deposit_imbalances"]["pair-1"]["paired_pad"],
            "P1.GND"
        );
        fs::remove_file(path).unwrap();
    }

    fn print_inspection_input(measured_deposit_nl: u32) -> serde_json::Value {
        serde_json::json!({"op":"set_print_inspection","id":"inspect-1","record":{
            "pad":"P1.POS","aperture":"aperture-3","measured_deposit_nl":measured_deposit_nl,
        }})
    }

    fn print_inspection_project(measured_deposit_nl: u32) -> Project {
        let mut project = Project::default();
        project
            .apply(0, |board| {
                for input in [
                    serde_json::json!({"op":"place","id":"P1","part":"POWER-2","library_revision":1,
                    "at":[4,4],"rotation":0,"side":"top"}),
                    print_inspection_input(measured_deposit_nl),
                ] {
                    crate::model::edit(board, serde_json::from_value(input)?, crate::parts::get)?;
                }
                Ok(())
            })
            .unwrap();
        project
    }

    #[test]
    fn print_inspection_correlation_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-print-inspection-{}.etch",
            std::process::id()
        ));
        let input = print_inspection_input(180);
        let project = print_inspection_project(180);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PRINTING_INSPECTION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().printing_fixture).unwrap();
        assert_eq!(inputs["print_inspections"]["inspect-1"], input["record"]);
        assert_eq!(
            inputs["print_inspections"]["inspect-1"]["aperture"],
            "aperture-3"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn station_identity_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-station-identity-{}.etch",
            std::process::id()
        ));
        let input = station_identity_input("station-beta");
        let project = station_identity_project("station-beta");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TEST_RESULT_STATION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_results).unwrap();
        assert_eq!(inputs["station_identities"]["incoming"], input["record"]);
        assert_eq!(
            inputs["station_identities"]["incoming"]["stations"]["fct-1"],
            "station-beta"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn functional_resource_binding_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-functional-resource-{}.etch",
            std::process::id()
        ));
        let input = functional_resource_input("pilot");
        let project = functional_resource_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FUNCTIONAL_RESOURCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().functional_fixture).unwrap();
        assert_eq!(inputs["resource_bindings"]["pilot"], input["binding"]);
        assert_eq!(
            inputs["resource_bindings"]["pilot"]["steps"]["step-a"],
            "meter-1"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn unsafe_boundary_scan_drive_vector_is_withheld() {
        let mixed = boundary_scan_output_states_project(vec![boundary_scan_output_states_input(
            "unsafe",
            "uncontrolled",
        )]);
        let withheld = mixed
            .boundary_scan_output_states_report(2, "unsafe")
            .unwrap();
        assert_eq!(withheld["outcome"], "unsafe_drive_withheld");
        assert!(withheld["drive_vector"].is_null());
        assert_eq!(withheld["uncontrolled_pads"], serde_json::json!(["U2.2"]));
        assert_eq!(
            withheld["unsafe_reasons"],
            serde_json::json!(["uncontrolled_output"])
        );
        assert_eq!(
            withheld["states"][1],
            serde_json::json!({
                "component":"U2","pad":"U2.2","net":null,"state":"uncontrolled",
            })
        );

        let controlled =
            boundary_scan_output_states_project(vec![boundary_scan_output_states_input(
                "safe", "low",
            )]);
        let resolved = controlled
            .boundary_scan_output_states_report(2, "safe")
            .unwrap();
        assert_eq!(resolved["outcome"], "drive_vector_resolved");
        assert_eq!(
            resolved["drive_vector"],
            serde_json::json!([
                {"pad":"U1.1","net":null,"level":"high"},
                {"pad":"U2.2","net":null,"level":"low"},
            ])
        );
        assert!(resolved["uncontrolled_pads"].as_array().unwrap().is_empty());
    }

    #[test]
    fn boundary_scan_output_states_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-boundary-output-{}.etch",
            std::process::id()
        ));
        let input = boundary_scan_output_states_input("drive", "uncontrolled");
        let project = boundary_scan_output_states_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BOUNDARY_SCAN_OUTPUT_STATES_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().boundary_scan).unwrap();
        assert_eq!(inputs["output_states"]["drive"], input["states"]);
        assert_eq!(inputs["output_states"]["drive"]["chain_id"], "primary");
        assert_eq!(
            inputs["output_states"]["drive"]["by_pad"]["U2.2"],
            "uncontrolled"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_bypassed_boundary_scan_device_adds_one_data_bit() {
        let project = boundary_scan_bypass_project(vec![boundary_scan_bypass_input("mixed", 12)]);
        let report = project.boundary_scan_bypass_report(2, "mixed").unwrap();
        assert_eq!(
            report["devices"],
            serde_json::json!([
                {"component":"U1","mode":"register","data_bits":12,"offset_bits":0},
                {"component":"U2","mode":"bypass","data_bits":1,"offset_bits":12},
            ])
        );
        assert_eq!(report["bypass_bits"], 1);
        assert_eq!(report["total_data_bits"], 13);
    }

    #[test]
    fn boundary_scan_bypass_review_bytes_ignore_independent_input_order() {
        fn review(ids: [&str; 2]) -> Vec<u8> {
            let inputs = ids
                .iter()
                .map(|id| boundary_scan_bypass_input(id, 12))
                .collect();
            let project = boundary_scan_bypass_project(inputs);
            let report = project.boundary_scan_bypass_review(2).unwrap();
            assert_eq!(report["plans"][0]["plan_id"], "alpha");
            assert_eq!(report["plans"][1]["plan_id"], "beta");
            assert_eq!(report["findings"][0]["plan_id"], "alpha");
            assert_eq!(report["findings"][1]["plan_id"], "beta");
            assert_eq!(report["findings"].as_array().unwrap().len(), 2);
            serde_json::to_vec(&report).unwrap()
        }
        assert_eq!(review(["alpha", "beta"]), review(["beta", "alpha"]));
    }

    #[test]
    fn boundary_scan_bypass_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-boundary-bypass-{}.etch",
            std::process::id()
        ));
        let input = boundary_scan_bypass_input("mixed", 12);
        let project = boundary_scan_bypass_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BOUNDARY_SCAN_BYPASS_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().boundary_scan).unwrap();
        assert_eq!(inputs["bypass_plans"]["mixed"], input["plan"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn boundary_scan_instruction_lengths_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-boundary-instruction-{}.etch",
            std::process::id()
        ));
        let mut project = boundary_scan_chain_project(&["U1", "U2"]);
        apply_boundary_scan_instruction_input(&mut project, 4);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BOUNDARY_SCAN_INSTRUCTION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().boundary_scan).unwrap();
        assert_eq!(
            inputs["instruction_lengths"]["widths"],
            boundary_scan_instruction_input(4)["lengths"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn boundary_scan_chain_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-boundary-scan-chain-{}.etch",
            std::process::id()
        ));
        let devices = ["U1", "U2"];
        let project = boundary_scan_chain_project(&devices);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BOUNDARY_SCAN_CHAIN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().boundary_scan).unwrap();
        assert_eq!(
            inputs["scan_chains"]["primary"],
            boundary_scan_chain_input(&devices)["chain"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn bsdl_package_map_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-bsdl-map-{}.etch", std::process::id()));
        let project = bsdl_package_project("2");
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BSDL_PACKAGE_MAP_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().boundary_scan).unwrap();
        assert_eq!(
            inputs["package_maps"]["device-map"],
            bsdl_package_input("2")["map"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flying_probe_isolation_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-flying-isolation-{}.etch",
            std::process::id()
        ));
        let input = flying_probe_isolation_input("separate", "P2.GND");
        let project = flying_probe_continuity_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLYING_PROBE_ISOLATION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flying_probe).unwrap();
        assert_eq!(inputs["isolation_checks"]["separate"], input["check"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flying_probe_continuity_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-flying-continuity-{}.etch",
            std::process::id()
        ));
        let input = flying_probe_continuity_input("branch", "P2.POS");
        let project = flying_probe_continuity_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLYING_PROBE_CONTINUITY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flying_probe).unwrap();
        assert_eq!(inputs["continuity_checks"]["branch"], input["check"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flying_probe_visit_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-flying-visits-{}.etch",
            std::process::id()
        ));
        let order = ["corner", "center", "corner"];
        let project = flying_probe_visit_project(&order);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLYING_PROBE_VISIT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flying_probe).unwrap();
        assert_eq!(
            inputs["visit_plans"]["program"],
            flying_probe_visit_input(&order)["plan"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flying_probe_lift_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flying-lift-{}.etch", std::process::id()));
        let project = flying_probe_lift_project(900);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLYING_PROBE_LIFT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flying_probe).unwrap();
        assert_eq!(
            inputs["lift_plans"]["traverse"],
            flying_probe_lift_input(900)["plan"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flying_probe_reach_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flying-reach-{}.etch", std::process::id()));
        let corner = [12000, 10000];
        let project = flying_probe_reach_project(corner);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLYING_PROBE_REACH_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flying_probe).unwrap();
        assert_eq!(
            inputs["reach_plans"]["station"],
            flying_probe_reach_input(corner)["plan"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_drill_chart_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fixture-drill-{}.etch",
            std::process::id()
        ));
        let input = fixture_drill_input();
        let project = fixture_force_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIXTURE_DRILL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_fixture).unwrap();
        assert_eq!(inputs["drill_charts"]["pilot-plate"], input["chart"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_force_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fixture-force-{}.etch",
            std::process::id()
        ));
        let input = fixture_force_input("loaded", 10, 2250);
        let project = fixture_force_project(vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIXTURE_FORCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_fixture).unwrap();
        assert_eq!(inputs["force_budgets"]["loaded"], input["budget"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_support_post_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fixture-support-{}.etch",
            std::process::id()
        ));
        let project = fixture_support_project();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIXTURE_SUPPORT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().test_fixture).unwrap();
        assert_eq!(
            inputs["support_posts"]["brace"],
            fixture_support_input([4500, 4000])["post"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_spring_travel_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fixture-spring-{}.etch",
            std::process::id()
        ));
        let mut project = probe_coverage_fixture();
        apply_fixture_spring_input(&mut project, 5500);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIXTURE_SPRING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().test_fixture).unwrap();
        assert_eq!(
            inputs["spring_checks"]["spring-P1"],
            fixture_spring_input(5500)["check"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_plate_datums_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fixture-datums-{}.etch",
            std::process::id()
        ));
        let project = fixture_plate_project([4, 12]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIXTURE_DATUM_FORMAT);
        let board = reopened.board(1).unwrap();
        let inputs = serde_json::to_value(&board.test_fixture).unwrap();
        assert_eq!(
            inputs["datum_sets"]["plate"],
            fixture_datum_input()["datums"]
        );
        assert_eq!(board.holes, project.board(1).unwrap().holes);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn probe_selection_cost_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-probe-selection-{}.etch",
            std::process::id()
        ));
        let mut project = probe_coverage_fixture();
        let input = probe_selection_input();
        apply_probe_selection_input(&mut project, input.clone());
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PROBE_SELECTION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().probe_planning).unwrap();
        assert_eq!(inputs["selection_plans"]["power-cycle"], input["plan"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn probe_spacing_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-probe-spacing-{}.etch",
            std::process::id()
        ));
        let mut project = probe_coverage_fixture();
        let input = probe_spacing_input("power-pair", ["P1.POS", "P1.GND"]);
        apply_probe_spacing_inputs(&mut project, vec![input.clone()]);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PROBE_SPACING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().probe_planning).unwrap();
        assert_eq!(inputs["spacing_checks"]["power-pair"], input["check"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fixture_approach_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-probe-approach-{}.etch",
            std::process::id()
        ));
        let project = probe_approach_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PROBE_APPROACH_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().probe_planning).unwrap();
        assert_eq!(
            inputs["approach_checks"]["resistor-access"],
            probe_approach_input(&["top", "bottom"])["check"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn probe_tip_clearance_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-probe-tip-{}.etch", std::process::id()));
        let mut project = probe_coverage_fixture();
        apply_probe_tip_input(&mut project, 4000);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PROBE_TIP_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().probe_planning).unwrap();
        assert_eq!(
            inputs["tip_checks"]["power-tip"],
            probe_tip_input(4000)["check"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn probe_net_coverage_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-probe-coverage-{}.etch",
            std::process::id()
        ));
        let project = probe_coverage_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PROBE_COVERAGE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().probe_planning).unwrap();
        assert_eq!(
            inputs["coverage_objectives"]["production"],
            serde_json::json!({
                "nets":["GND","SUPPLY"],"targets":["P1.GND","P2.GND"],
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn retired_board_serial_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-serial-retirement-{}.etch",
            std::process::id()
        ));
        let project = serial_retirement_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SERIAL_RETIREMENT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().board_serials).unwrap();
        assert_eq!(
            inputs["retirements"]["scrap"],
            serde_json::json!({
                "batch_id":"first","prefix":"PILOT","number":8,"serial":"PILOT-00008",
                "reason":"Rejected after inspection",
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn serial_data_matrix_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-serial-matrix-{}.etch",
            std::process::id()
        ));
        let project = serial_matrix_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SERIAL_DATA_MATRIX_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().board_serials).unwrap();
        assert_eq!(
            inputs["matrix_marks"]["mark-a"],
            serial_matrix_input("mark-a", "R01C01")["mark"]
        );
        assert_eq!(
            inputs["matrix_marks"]["mark-b"],
            serial_matrix_input("mark-b", "R01C02")["mark"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn human_readable_serial_legend_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-serial-legend-{}.etch",
            std::process::id()
        ));
        let project = serial_legend_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SERIAL_LEGEND_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().board_serials).unwrap();
        assert_eq!(
            inputs["legends"]["label"],
            serial_legend_input("Unit & ")["legend"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn panel_serial_mapping_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-panel-serial-{}.etch", std::process::id()));
        let project = panel_serial_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PANEL_SERIAL_MAPPING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().board_serials).unwrap();
        assert_eq!(
            inputs["panel_mappings"]["panel-a"],
            panel_serial_input(0)["panel"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn board_serial_batch_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-serial-batches-{}.etch",
            std::process::id()
        ));
        let project = board_serial_batch_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BOARD_SERIAL_BATCH_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().board_serials).unwrap();
        assert_eq!(
            inputs["batches"]["first"],
            board_serial_batch_input("first", 7, 3)["batch"]
        );
        assert_eq!(
            inputs["batches"]["second"],
            board_serial_batch_input("second", 10, 3)["batch"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn coupon_removal_boundary_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-coupon-removal-{}.etch",
            std::process::id()
        ));
        let project = coupon_removal_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COUPON_REMOVAL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().fabrication_coupons).unwrap();
        assert_eq!(
            inputs["removal_boundaries"]["trim"],
            serde_json::json!({
                "rail_id":"north","coupon_id":"witness","bounds":{"min":[1000,12000],"max":[9000,16000]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn coupon_registration_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-coupon-registration-{}.etch",
            std::process::id()
        ));
        let project = coupon_registration_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COUPON_REGISTRATION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().fabrication_coupons).unwrap();
        assert_eq!(
            inputs["registration_patterns"]["primary"],
            coupon_registration_input("primary", 14000)["pattern"]
        );
        assert_eq!(
            inputs["registration_patterns"]["alternate"],
            coupon_registration_input("alternate", 14500)["pattern"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn coupon_via_chain_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-coupon-via-chain-{}.etch",
            std::process::id()
        ));
        let project = coupon_via_chain_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COUPON_VIA_CHAIN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().fabrication_coupons).unwrap();
        assert_eq!(
            inputs["via_chains"]["continuity"],
            coupon_via_chain_input()["chain"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn coupon_impedance_witness_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-coupon-impedance-{}.etch",
            std::process::id()
        ));
        let project = coupon_impedance_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COUPON_IMPEDANCE_WITNESS_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().fabrication_coupons).unwrap();
        assert_eq!(
            inputs["impedance_witnesses"]["trace"],
            serde_json::json!({
                "rail_id":"north","coupon_id":"witness","source_track_id":"source","origin_um":[3000,14000],
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn coupon_rail_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-coupon-rail-{}.etch", std::process::id()));
        let project = coupon_rail_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COUPON_RAIL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().fabrication_coupons).unwrap();
        assert_eq!(
            inputs["rails"]["north"],
            serde_json::json!({
                "bounds":{"min":[0,12000],"max":[20000,16000]},"reserved":true,
                "coupons":{"witness":{"min":[2000,13000],"max":[8000,15000]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hdi_via_fill_requirement_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-hdi-fill-{}.etch", std::process::id()));
        let project = hdi_via_fill_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, HDI_VIA_FILL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().hdi_construction).unwrap();
        assert_eq!(
            inputs["via_fill_requirements"]["under-ball"],
            hdi_via_fill_input("open")["requirement"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hdi_stagger_check_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-hdi-stagger-{}.etch", std::process::id()));
        let project = hdi_stagger_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, HDI_STAGGER_CHECK_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(4).unwrap().hdi_construction).unwrap();
        assert_eq!(
            inputs["stagger_checks"]["coincident"],
            hdi_stagger_input("coincident", 8500)["check"]
        );
        assert_eq!(
            inputs["stagger_checks"]["separated"],
            hdi_stagger_input("separated", 8750)["check"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hdi_capture_stack_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-hdi-capture-{}.etch", std::process::id()));
        let project = hdi_capture_stack_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, HDI_CAPTURE_STACK_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().hdi_construction).unwrap();
        assert_eq!(
            inputs["capture_stacks"]["microstack"],
            hdi_capture_stack_input(&["core-b", "top"])["stack"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hdi_laser_drill_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-hdi-laser-{}.etch", std::process::id()));
        let project = hdi_laser_drill_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, HDI_LASER_DRILL_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().hdi_construction).unwrap();
        assert_eq!(
            inputs["laser_drills"]["blind"],
            hdi_laser_drill_input("top")["drill"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn hdi_lamination_plan_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-hdi-lamination-{}.etch",
            std::process::id()
        ));
        let project = hdi_lamination_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, HDI_LAMINATION_PLAN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().hdi_construction).unwrap();
        assert_eq!(
            inputs["lamination_plans"]["build"],
            serde_json::json!({"stages":[
                {"id":"core","present_layers":["core-a","core-b"],"buried_spans":{"pair":{"from":"core-a","to":"core-b"}}},
                {"id":"outer","present_layers":["bottom","core-a","core-b","top"],"buried_spans":{}},
            ]})
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fold_flat_recovery_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-fold-flat-{}.etch", std::process::id()));
        let project = fold_flat_recovery_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOLD_FLAT_RECOVERY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(5).unwrap().fold_inspection).unwrap();
        assert_eq!(
            inputs["flat_recoveries"]["flat"],
            serde_json::json!({"pose_id":"folded","marker_ids":["tip"]})
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fold_sequence_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fold-sequence-{}.etch",
            std::process::id()
        ));
        let project = fold_sequence_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOLD_SEQUENCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(5).unwrap().fold_inspection).unwrap();
        assert_eq!(
            inputs["sequences"]["sweep"],
            fold_sequence_input("sweep", 12900)["sequence"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fold_component_pose_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-fold-component-{}.etch",
            std::process::id()
        ));
        let project = fold_component_pose_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOLD_COMPONENT_POSE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(5).unwrap().fold_inspection).unwrap();
        assert_eq!(
            inputs["component_poses"]["connector"],
            fold_component_pose_input("tab")["component_pose"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn signed_fold_pose_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-fold-pose-{}.etch", std::process::id()));
        let project = fold_pose_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOLD_POSE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(4).unwrap().fold_inspection).unwrap();
        assert_eq!(inputs["poses"]["folded"], fold_pose_input(90_000)["pose"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn fold_hinge_parent_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-fold-hinges-{}.etch", std::process::id()));
        let project = fold_hinge_fixture(None);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FOLD_HINGE_GRAPH_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().fold_inspection).unwrap();
        assert_eq!(
            inputs["hinge_graphs"]["assembly"],
            fold_hinge_input(None)["graph"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flex_stiffener_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-flex-stiffener-{}.etch",
            std::process::id()
        ));
        let project = flex_stiffener_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLEX_STIFFENER_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().flex_construction).unwrap();
        assert_eq!(
            inputs["stiffeners"]["plate"],
            serde_json::json!({
                "region_id":"hinge","side":"bottom","bounds":{"min":[6000,4000],"max":[9000,7000]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flex_bend_radius_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flex-radius-{}.etch", std::process::id()));
        let project = flex_bend_radius_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLEX_BEND_RADIUS_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().flex_construction).unwrap();
        assert_eq!(
            inputs["bend_radii"],
            serde_json::json!({
                "equal":{"axis_id":"axis","proposed_um":800,"minimum_um":800},
                "tight":{"axis_id":"axis","proposed_um":600,"minimum_um":800},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flex_bend_axis_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flex-axis-{}.etch", std::process::id()));
        let project = flex_axis_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLEX_BEND_AXIS_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().flex_construction).unwrap();
        assert_eq!(
            inputs["bend_axes"]["axis"],
            serde_json::json!({
                "region_id":"hinge","endpoints":[[10000,3000],[10000,8000]],
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flex_layer_availability_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flex-layers-{}.etch", std::process::id()));
        let project = flex_layer_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLEX_LAYER_AVAILABILITY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().flex_construction).unwrap();
        assert_eq!(
            inputs["layer_availability"]["seam"],
            flex_layer_input(&["bottom", "top"])["availability"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn flex_region_boundaries_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-flex-region-{}.etch", std::process::id()));
        let project = flex_region_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FLEX_REGION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().flex_construction).unwrap();
        assert_eq!(
            inputs["regions"]["hinge"],
            serde_json::json!({
                "bounds":{"min":[5000,3000],"max":[15000,8000]},
                "bend_zone":{"min":[8000,3000],"max":[12000,8000]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn channel_uncertainty_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-channel-uncertainty-{}.etch",
            std::process::id()
        ));
        let project = channel_uncertainty_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANNEL_UNCERTAINTY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().channel_budgets).unwrap();
        assert_eq!(
            inputs["uncertainty_bounds"]["timing"],
            channel_uncertainty_input(serde_json::Value::Null)["budget"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn channel_deskew_window_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-channel-deskew-{}.etch",
            std::process::id()
        ));
        let project = channel_deskew_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANNEL_DESKEW_WINDOW_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().channel_budgets).unwrap();
        assert_eq!(
            inputs["deskew_windows"]["rx"],
            serde_json::json!({
                "reference_lane":"lane","window_fs":300,"lane_delays_fs":{"lane":1000,"lane2":1200,"lane3":1500},
            })
        );
        assert_eq!(inputs["deskew_windows"]["wide"]["window_fs"], 600);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn channel_cable_delay_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-channel-cable-{}.etch",
            std::process::id()
        ));
        let project = channel_cable_delay_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANNEL_CABLE_DELAY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().channel_budgets).unwrap();
        assert_eq!(
            inputs["cable_delays"]["cable"],
            channel_cable_delay_input(100_000)["cable"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn channel_package_skew_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-channel-skew-{}.etch", std::process::id()));
        let project = channel_package_skew_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANNEL_PACKAGE_SKEW_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().channel_budgets).unwrap();
        assert_eq!(
            inputs["package_skews"]["packages"],
            channel_package_skew_input(-400)["package"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn channel_connector_delay_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-channel-connectors-{}.etch",
            std::process::id()
        ));
        let project = channel_connector_delay_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANNEL_CONNECTOR_DELAY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().channel_budgets).unwrap();
        assert_eq!(
            inputs["connector_delays"]["link"],
            serde_json::json!({
                "pair_id":"lane","delays_fs":{"J1":1200,"J2":1800},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn clock_domain_crossing_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-clock-domains-{}.etch",
            std::process::id()
        ));
        let project = clock_domain_crossing_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CLOCK_DOMAIN_CROSSING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().clock_distribution).unwrap();
        assert_eq!(
            inputs["domain_crossings"],
            serde_json::json!({
                "busy":{"signal":"BUSY","from_domain":"sensor","to_domain":"core","synchronizer":"U9"},
                "ready":{"signal":"READY","from_domain":"sensor","to_domain":"core","synchronizer":null},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn clock_jitter_budget_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-clock-jitter-{}.etch", std::process::id()));
        let project = clock_jitter_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CLOCK_JITTER_BUDGET_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().clock_distribution).unwrap();
        assert_eq!(
            inputs["jitter_budgets"]["primary"],
            clock_jitter_input("primary", None)["budget"]
        );
        assert_eq!(
            inputs["jitter_budgets"]["backup"],
            clock_jitter_input("backup", Some(100))["budget"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn clock_fanout_limit_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-clock-fanout-{}.etch", std::process::id()));
        let project = clock_fanout_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CLOCK_FANOUT_LIMIT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().clock_distribution).unwrap();
        assert_eq!(
            inputs["fanout_limits"]["driver"],
            clock_fanout_input(4)["limit"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn clock_divider_chain_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-clock-divider-{}.etch",
            std::process::id()
        ));
        let project = clock_divider_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CLOCK_DIVIDER_CHAIN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().clock_distribution).unwrap();
        assert_eq!(
            inputs["divider_chains"]["processor"],
            clock_divider_input(4)["chain"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn clock_source_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-clock-source-{}.etch", std::process::id()));
        let project = clock_source_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CLOCK_SOURCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().clock_distribution).unwrap();
        assert_eq!(
            inputs["sources"],
            serde_json::json!({
                "reference":{"oscillator":"Y1","frequency_hz":24_000_000,"buffers":["U2","U3"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tolerance_yield_study_cases_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-tolerance-yield-{}.etch",
            std::process::id()
        ));
        let project = tolerance_yield_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TOLERANCE_YIELD_STUDY_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().tolerance_studies).unwrap();
        assert_eq!(
            inputs["yield_studies"]["pilot"],
            tolerance_yield_input()["study"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tolerance_corner_plan_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-tolerance-corners-{}.etch",
            std::process::id()
        ));
        let project = tolerance_corner_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TOLERANCE_CORNER_PLAN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().tolerance_studies).unwrap();
        assert_eq!(
            inputs["corner_plans"],
            serde_json::json!({
                "resistor":{"corners":{"min":{"R1":95_000_000},"alias":{"R1":95_000_000},"max":{"R1":105_000_000}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn tolerance_sample_set_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-tolerance-samples-{}.etch",
            std::process::id()
        ));
        let project = tolerance_sample_fixture(17);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, TOLERANCE_SAMPLE_SET_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(3).unwrap().tolerance_studies).unwrap();
        assert_eq!(
            inputs["sample_sets"],
            serde_json::json!({
                "probe":{"variation_id":"matched","seed":17,"sample_count":4,"algorithm":"splitmix64_v1"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn correlated_tolerance_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-tolerance-correlation-{}.etch",
            std::process::id()
        ));
        let project = correlated_tolerance_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CORRELATED_TOLERANCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().tolerance_studies).unwrap();
        assert_eq!(
            inputs["correlations"],
            serde_json::json!({
                "matched":{"members":["R1","R2"],"position_ppm":500_000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn component_tolerance_range_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-tolerance-range-{}.etch",
            std::process::id()
        ));
        let project = tolerance_range_fixture(100_000_000, 50_000);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, COMPONENT_TOLERANCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().tolerance_studies).unwrap();
        assert_eq!(
            inputs["ranges"],
            serde_json::json!({
                "R1":{"unit":"microohm","nominal":100_000_000,"tolerance_ppm":50_000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn waveform_alignment_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-waveform-alignment-{}.etch",
            std::process::id()
        ));
        let project = waveform_alignment_fixture(1);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, WAVEFORM_ALIGNMENT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().waveforms).unwrap();
        assert_eq!(
            inputs["alignments"],
            serde_json::json!({
                "trigger":{"reference_crossing_id":"reference-edge","observed_crossing_id":"observed-edge"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn waveform_settling_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-waveform-settling-{}.etch",
            std::process::id()
        ));
        let project = waveform_settling_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, WAVEFORM_SETTLING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().waveforms).unwrap();
        assert_eq!(
            inputs["settling_checks"],
            serde_json::json!({
                "short":{"trace_id":"rail","target_uv":1_000_000,"tolerance_uv":25_000,"dwell_ns":10},
                "long":{"trace_id":"rail","target_uv":1_000_000,"tolerance_uv":25_000,"dwell_ns":15},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn waveform_pulse_width_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-waveform-pulse-{}.etch",
            std::process::id()
        ));
        let project = waveform_pulse_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, WAVEFORM_PULSE_WIDTH_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().waveforms).unwrap();
        assert_eq!(
            inputs["pulse_widths"],
            serde_json::json!({
                "active":{"trace_id":"rail","threshold_uv":500_000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn waveform_crossing_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-waveform-crossing-{}.etch",
            std::process::id()
        ));
        let project = waveform_crossing_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, WAVEFORM_CROSSING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().waveforms).unwrap();
        assert_eq!(
            inputs["crossings"],
            serde_json::json!({
                "half":{"trace_id":"rail","threshold_uv":500_000,"edge":"rising"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn waveform_trace_units_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-waveform-trace-{}.etch",
            std::process::id()
        ));
        let project = voltage_trace_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, VOLTAGE_TRACE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().waveforms).unwrap();
        assert_eq!(
            inputs["traces"],
            serde_json::json!({
                "rail":{"unit":"mV","samples":[{"time_ns":2,"value":-250},{"time_ns":12,"value":1250}]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn experiment_run_cancellation_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-experiment-run-{}.etch",
            std::process::id()
        ));
        let project = experiment_run_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, EXPERIMENT_RUN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().experiments).unwrap();
        assert_eq!(
            inputs["runs"],
            serde_json::json!({
                "batch":{
                    "plan_id":"bias","plan":{"corners":["cold","hot","typical"],"parameter_values":{"bias_mv":[10,20]}},
                    "completed_jobs":["cold/bias_mv=10","typical/bias_mv=20"],
                },
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn experiment_parameter_plan_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-experiment-parameters-{}.etch",
            std::process::id()
        ));
        let project = parameter_experiment_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, EXPERIMENT_PARAMETER_PLAN_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().experiments).unwrap();
        assert_eq!(
            inputs["parameter_plans"],
            serde_json::json!({
                "bias":{"parameter_values":{"bias_mv":[10,20]},"corners":["cold","hot","typical"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn transient_sampling_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-experiment-time-{}.etch",
            std::process::id()
        ));
        let project = transient_experiment_fixture(100_000, 2500);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, EXPERIMENT_TRANSIENT_SAMPLING_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().experiments).unwrap();
        assert_eq!(
            inputs["transient_samples"],
            serde_json::json!({
                "startup":{"stop_ns":100_000,"step_ns":2500},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn ac_decade_experiment_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-experiment-ac-{}.etch",
            std::process::id()
        ));
        let project = ac_decade_experiment_fixture(1_000, 1_000_000, 10);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, EXPERIMENT_AC_DECADES_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().experiments).unwrap();
        assert_eq!(
            inputs["ac_decades"],
            serde_json::json!({
                "frequency":{"start_mhz":1_000,"stop_mhz":1_000_000,"points_per_decade":10},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_sweep_experiment_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-experiment-dc-{}.etch",
            std::process::id()
        ));
        let project = dc_sweep_experiment_fixture(0, 1_000_000, 250_000);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, EXPERIMENT_DC_SWEEP_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().experiments).unwrap();
        assert_eq!(
            inputs["dc_sweeps"],
            serde_json::json!({
                "voltage":{"source":"V1","start_uv":0,"stop_uv":1_000_000,"step_uv":250_000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_simulation_exclusions_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-exclusions-{}.etch",
            std::process::id()
        ));
        let project = spice_simulation_exclusion_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_SIMULATION_EXCLUSION_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().spice_netlists).unwrap();
        assert_eq!(
            inputs["simulation_exclusions"],
            serde_json::json!({
                "mounting":{"target":"mechanical_hole","target_id":"H1","reason":"Enclosure mounting"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_hierarchical_subcircuits_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-hierarchy-{}.etch",
            std::process::id()
        ));
        let project = spice_hierarchical_subcircuit_fixture(false);
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_HIERARCHICAL_SUBCIRCUIT_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(2).unwrap().spice_netlists).unwrap();
        assert_eq!(
            inputs["hierarchical_subcircuits"],
            serde_json::json!({
                "A":{"path":"root/A/stage","binding_id":"cell","nets":["SUPPLY","0"]},
                "B":{"path":"root/B/stage","binding_id":"cell","nets":["SUPPLY","0"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_controlled_sources_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-controlled-{}.etch",
            std::process::id()
        ));
        let project = spice_controlled_source_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_CONTROLLED_SOURCE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().spice_netlists).unwrap();
        assert_eq!(
            inputs["controlled_sources"]["amp"],
            spice_controlled_source_input(-25)["source"]
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_passive_value_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-passive-{}.etch",
            std::process::id()
        ));
        let project = spice_passive_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_PASSIVE_VALUE_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().spice_netlists).unwrap();
        assert_eq!(
            inputs["passive_values"],
            serde_json::json!({
                "R1":{"kind":"resistance","coefficient":1,"decimal_exponent":6},
                "R2":{"kind":"resistance","coefficient":1,"decimal_exponent":-3},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_ground_alias_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-grounds-{}.etch",
            std::process::id()
        ));
        let project = spice_ground_alias_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_GROUND_ALIASES_FORMAT);
        let inputs = serde_json::to_value(&reopened.board(1).unwrap().spice_netlists).unwrap();
        assert_eq!(
            inputs["ground_aliases"],
            serde_json::json!({
                "nominal":{"nets":["AGND","DGND"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_model_redistribution_flags_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-redistribution-{}.etch",
            std::process::id()
        ));
        let project = spice_redistribution_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_REDISTRIBUTION_FORMAT);
        let models = serde_json::to_value(&reopened.board(3).unwrap().spice_models).unwrap();
        assert_eq!(
            models["redistribution"],
            serde_json::json!({
                "amplifier":"shareable","bias":"restricted",
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_include_graph_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-spice-graph-{}.etch", std::process::id()));
        let project = spice_include_graph_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_INCLUDE_GRAPH_FORMAT);
        let models = serde_json::to_value(&reopened.board(2).unwrap().spice_models).unwrap();
        assert_eq!(
            models["include_graphs"],
            serde_json::json!({
                "main":{"includes":{"amplifier":["bias"],"bias":["amplifier"]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_model_corner_selection_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-spice-corner-{}.etch", std::process::id()));
        let project = spice_corner_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_CORNER_SELECTION_FORMAT);
        let models = serde_json::to_value(&reopened.board(2).unwrap().spice_models).unwrap();
        assert_eq!(
            models["corner_selections"],
            serde_json::json!({
                "cpu":{"model_id":"amplifier","corner":"slow"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_subcircuit_terminal_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-subcircuit-{}.etch",
            std::process::id()
        ));
        let project = spice_subcircuit_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_SUBCIRCUIT_BINDING_FORMAT);
        let models = serde_json::to_value(&reopened.board(2).unwrap().spice_models).unwrap();
        assert_eq!(
            models["subcircuit_bindings"],
            serde_json::json!({
                "U1":{"model_id":"amplifier","subcircuit":"Demo","terminals":["IN+","IN-","OUT"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn spice_local_model_file_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-spice-local-model-{}.etch",
            std::process::id()
        ));
        let project = spice_local_model_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPICE_LOCAL_MODEL_FILE_FORMAT);
        let models = serde_json::to_value(&reopened.board(1).unwrap().spice_models).unwrap();
        assert_eq!(
            models["local_files"],
            serde_json::json!({
                "amplifier":{"relative_path":"models/opamp.lib"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn thermal_temperature_margin_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-thermal-margin-{}.etch",
            std::process::id()
        ));
        let project = thermal_temperature_margin_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, THERMAL_TEMPERATURE_MARGIN_FORMAT);
        let thermal = serde_json::to_value(&reopened.board(3).unwrap().thermal_estimates).unwrap();
        assert_eq!(
            thermal["temperature_margins"],
            serde_json::json!({
                "review":{"scenario_id":"ambient"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn shared_heatsink_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-thermal-sink-{}.etch", std::process::id()));
        let project = thermal_shared_heatsink_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, THERMAL_SHARED_HEATSINK_FORMAT);
        let thermal = serde_json::to_value(&reopened.board(2).unwrap().thermal_estimates).unwrap();
        assert_eq!(
            thermal["shared_heatsinks"],
            serde_json::json!({
                "common":{"loss_ids":["driver","regulator"],"ambient_millic":25000,"sink_to_ambient_mk_per_w":10000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn thermal_resistance_chain_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-thermal-chain-{}.etch",
            std::process::id()
        ));
        let project = thermal_resistance_chain_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, THERMAL_RESISTANCE_CHAIN_FORMAT);
        let thermal = serde_json::to_value(&reopened.board(1).unwrap().thermal_estimates).unwrap();
        assert_eq!(
            thermal["resistance_chains"],
            serde_json::json!({
                "package":{"segments":[
                    {"id":"junction-case","resistance_mk_per_w":5000},
                    {"id":"interface","resistance_mk_per_w":2000},
                    {"id":"sink","resistance_mk_per_w":18000},
                ]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn thermal_ambient_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-thermal-ambient-{}.etch",
            std::process::id()
        ));
        let project = thermal_ambient_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, THERMAL_AMBIENT_SCENARIO_FORMAT);
        let thermal = serde_json::to_value(&reopened.board(2).unwrap().thermal_estimates).unwrap();
        assert_eq!(
            thermal["ambient_scenarios"],
            serde_json::json!({
                "ambient":{"loss_id":"regulator","ambient_millic":25000,"junction_to_ambient_mk_per_w":45000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn thermal_component_loss_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-thermal-loss-{}.etch", std::process::id()));
        let project = thermal_component_loss_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, THERMAL_COMPONENT_LOSS_FORMAT);
        let thermal = serde_json::to_value(&reopened.board(1).unwrap().thermal_estimates).unwrap();
        assert_eq!(
            thermal["component_losses"],
            serde_json::json!({
                "regulator":{"component":"U1","input_uw":3000000,"output_uw":2000000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_current_balance_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-balance-{}.etch", std::process::id()));
        let project = dc_current_balance_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_CURRENT_BALANCE_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["current_balance_checks"],
            serde_json::json!({
                "main":{"source-check":{"study_id":"loaded","source_node":"supply","expected_ua":2000000,"tolerance_ua":1}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_voltage_margin_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-dc-voltage-margin-{}.etch",
            std::process::id()
        ));
        let project = dc_voltage_limit_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_VOLTAGE_LIMIT_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["voltage_limits"],
            serde_json::json!({
                "main":{"load-min":{"study_id":"loaded","node":"load","minimum_uv":950000}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_source_sharing_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-sharing-{}.etch", std::process::id()));
        let project = dc_source_sharing_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_SOURCE_SHARING_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["source_sharing"],
            serde_json::json!({
                "main":{"parallel":{"study_id":"loaded","source_node":"supply",
                    "branches":["alternate","feed"],"tolerance_ua":1}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_fixed_current_study_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-dc-fixed-current-{}.etch",
            std::process::id()
        ));
        let project = dc_fixed_current_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_FIXED_CURRENT_FORMAT);
        let network = serde_json::to_value(&reopened.board(1).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["fixed_current_studies"],
            serde_json::json!({
                "main":{"loaded":{"selection_id":"refs","sinks_ua":{"load":1000000}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_reference_selection_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-dc-references-{}.etch",
            std::process::id()
        ));
        let project = dc_reference_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_REFERENCE_SELECTION_FORMAT);
        let network = serde_json::to_value(&reopened.board(3).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["reference_selections"],
            serde_json::json!({
                "source":{"refs":{"study_id":"review","reference_nodes":["load"]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_island_study_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-islands-{}.etch", std::process::id()));
        let project = dc_island_study_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_ISLAND_STUDY_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["island_studies"],
            serde_json::json!({
                "source":{"review":{"source_potentials_uv":{"supply":3300000}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_temperature_model_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-dc-temperature-{}.etch",
            std::process::id()
        ));
        let project = dc_temperature_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_TEMPERATURE_MODEL_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["temperature_models"],
            serde_json::json!({
                "source":{"reference":{"branch_id":"feed","coefficient_ppm_per_c":5000,
                    "reference_millic":20000,"temperature_millic":20000}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_contact_resistance_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-contact-{}.etch", std::process::id()));
        let project = dc_contact_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_CONTACT_RESISTANCE_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["contacts"],
            serde_json::json!({
                "source":{"connector":{"branch_id":"feed","resistance_nano_ohms":2000000}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_parallel_conductor_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-parallel-{}.etch", std::process::id()));
        let project = dc_parallel_group_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_PARALLEL_GROUP_FORMAT);
        let network = serde_json::to_value(&reopened.board(2).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["parallel_groups"],
            serde_json::json!({
                "source":{"shared":{"branches":["feed","return-feed"]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn dc_copper_branch_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-dc-copper-{}.etch", std::process::id()));
        let project = copper_branch_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, DC_COPPER_BRANCH_FORMAT);
        let network = serde_json::to_value(&reopened.board(1).unwrap().dc_networks).unwrap();
        assert_eq!(
            network["copper_branches"],
            serde_json::json!({
                "source":{"feed":{"from":"supply","to":"load","length_um":10000,"width_um":1000,
                    "thickness_um":20,"resistivity_nano_ohm_m":20}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn battery_runtime_sensitivity_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-battery-runtime-{}.etch",
            std::process::id()
        ));
        let project = battery_runtime_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BATTERY_RUNTIME_SCENARIO_FORMAT);
        let fields = serde_json::to_value(&reopened.board(3).unwrap().battery_estimates).unwrap();
        assert_eq!(
            fields["runtime_scenarios"],
            serde_json::json!({
                "main":{"idle":{"baseline_idle_ua":10000,"comparison_idle_ua":20000,"reserve_id":"minimum"}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn battery_reserve_threshold_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-battery-reserve-{}.etch",
            std::process::id()
        ));
        let project = battery_reserve_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BATTERY_RESERVE_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().battery_estimates).unwrap();
        assert_eq!(
            fields["reserves_ppm"],
            serde_json::json!({"main":{"minimum":100000}})
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn battery_mission_phase_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-battery-mission-{}.etch",
            std::process::id()
        ));
        let project = battery_mission_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BATTERY_MISSION_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().battery_estimates).unwrap();
        assert_eq!(
            fields["missions"],
            serde_json::json!({
                "main":{"sample":{"phases":[
                    {"id":"before","duration_ms":3600000,"current_ua":20000},
                    {"id":"after","duration_ms":3600000,"current_ua":20000},
                ]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn battery_standby_drain_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-battery-standby-{}.etch",
            std::process::id()
        ));
        let project = battery_standby_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BATTERY_STANDBY_LOAD_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().battery_estimates).unwrap();
        assert_eq!(
            fields["standby_loads"],
            serde_json::json!({
                "main":{"converter":{"enabled":false,"enabled_input_ua":1500,"disabled_quiescent_ua":140}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn battery_capacity_derating_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-battery-capacity-{}.etch",
            std::process::id()
        ));
        let legacy = serde_json::to_vec(&Project::default()).unwrap();
        fs::write(&path, &legacy).unwrap();
        let reopened_legacy = Project::read(&path).unwrap();
        assert_eq!(reopened_legacy.format, TWO_LAYER_FORMAT);
        assert_eq!(serde_json::to_vec(&reopened_legacy).unwrap(), legacy);

        let project = battery_capacity_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BATTERY_CAPACITY_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().battery_estimates).unwrap();
        assert_eq!(
            fields["capacities"],
            serde_json::json!({
                "main":{"nominal_capacity_uah":2000000,"nominal_voltage_mv":3700,"derating_ppm":800000},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn power_supply_headroom_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-power-headroom-{}.etch",
            std::process::id()
        ));
        let project = power_supply_limit_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_SUPPLY_LIMIT_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_budgets).unwrap();
        assert_eq!(
            fields["supply_limits"],
            serde_json::json!({
                "main":{"usb":{"group_id":"peak","limit_ua":100000}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn simultaneous_power_load_groups_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-power-group-{}.etch", std::process::id()));
        let project = power_load_group_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_LOAD_GROUP_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().power_budgets).unwrap();
        assert_eq!(
            fields["load_groups"],
            serde_json::json!({
                "main":{"peak":{"simultaneous_modes":["sleep"],"exclusive_modes":["listen","transmit"]}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn power_converter_efficiency_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-power-converter-{}.etch",
            std::process::id()
        ));
        let project = power_converter_stage_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_CONVERTER_STAGE_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().power_budgets).unwrap();
        assert_eq!(
            fields["converter_stages"],
            serde_json::json!({
                "main":{"regulator":{"mode_id":"tx","output_mv":5000,"efficiency_ppm":900000}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn power_duty_profile_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-power-duty-{}.etch", std::process::id()));
        let project = power_duty_profile_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_DUTY_PROFILE_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_budgets).unwrap();
        assert_eq!(
            fields["duty_profiles"],
            serde_json::json!({
                "main":{"half":{"mode_ppm":{"tx":500000}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn power_operating_modes_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-power-modes-{}.etch", std::process::id()));
        let project = power_operating_mode_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_OPERATING_MODE_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_budgets).unwrap();
        assert_eq!(
            fields["operating_modes"],
            serde_json::json!({
                "main":{"sleep":{"currents_ua":{"mcu":1000,"radio":0}},
                        "transmit":{"currents_ua":{"mcu":4000,"radio":20000}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn brownout_case_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-brownout-{}.etch", std::process::id()));
        let project = brownout_case_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, POWER_BROWNOUT_FORMAT);
        let fields = serde_json::to_value(&reopened.board(3).unwrap().power_sequencing).unwrap();
        assert_eq!(
            fields["rail_sequences"]["boot"]["brownout_cases"],
            serde_json::json!({
                "short":{"reset":"rst-n","dip_us":50,"recovery_us":300},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rail_shutdown_constraints_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-shutdown-{}.etch", std::process::id()));
        let project = shutdown_sequence_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, RAIL_SHUTDOWN_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_sequencing).unwrap();
        assert_eq!(
            fields["rail_sequences"]["boot"]["shutdown_constraints"],
            serde_json::json!({
                "storage":{"after":["cpu","io"],"reason":"Retain storage after the consumers stop."},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn reset_release_window_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-reset-window-{}.etch", std::process::id()));
        let project = reset_release_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, RESET_RELEASE_FORMAT);
        let fields = serde_json::to_value(&reopened.board(2).unwrap().power_sequencing).unwrap();
        assert_eq!(
            fields["rail_sequences"]["boot"]["reset_releases"],
            serde_json::json!({
                "rst-n":{"rail":"core","release_us":4999},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rail_settling_intervals_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-rail-settling-{}.etch",
            std::process::id()
        ));
        let project = rail_settling_interval_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, RAIL_SETTLING_INTERVAL_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_sequencing).unwrap();
        assert_eq!(
            fields["rail_sequences"]["boot"]["settling_us"],
            serde_json::json!({
                "core":5000,"consumer":400,
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn rail_enable_dependencies_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-rail-graph-{}.etch", std::process::id()));
        let project = rail_enable_dependency_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, RAIL_ENABLE_DEPENDENCY_FORMAT);
        let fields = serde_json::to_value(&reopened.board(1).unwrap().power_sequencing).unwrap();
        assert_eq!(
            fields["rail_sequences"],
            serde_json::json!({
                "boot":{"enable_dependencies":{"core":["io"],"io":["core"],"memory":["core"],"standby":[]}}
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn firmware_map_comparison_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-firmware-compare-{}.etch",
            std::process::id()
        ));
        let project = firmware_map_comparison_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIRMWARE_MAP_COMPARISON_FORMAT);
        let interface =
            serde_json::to_value(&reopened.board(3).unwrap().firmware_interface).unwrap();
        assert_eq!(
            interface["map_comparisons"],
            serde_json::json!({
                "review":{"map_id":"control","from_revision":1,"to_revision":2},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn peripheral_mux_table_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-firmware-mux-{}.etch", std::process::id()));
        let project = firmware_mux_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIRMWARE_MUX_TABLE_FORMAT);
        let interface =
            serde_json::to_value(&reopened.board(1).unwrap().firmware_interface).unwrap();
        assert_eq!(
            interface["mux_tables"],
            serde_json::json!({
                "io":{"device":"MCU1","functions":{"uart-tx":"A3","spi-clock":"A3","spi-data":"B7"}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn firmware_startup_direction_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-firmware-startup-{}.etch",
            std::process::id()
        ));
        let project = firmware_startup_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIRMWARE_STARTUP_MODE_FORMAT);
        let interface =
            serde_json::to_value(&reopened.board(2).unwrap().firmware_interface).unwrap();
        assert_eq!(
            interface["startup_modes"],
            serde_json::json!({"control":{"reset-n":"high_impedance"}})
        );
        assert_eq!(
            interface["gpio_maps"]["control"]["signals"]["reset-n"],
            "A3"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn firmware_signal_polarity_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-firmware-polarity-{}.etch",
            std::process::id()
        ));
        let project = firmware_signal_polarity_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIRMWARE_SIGNAL_POLARITY_FORMAT);
        let interface =
            serde_json::to_value(&reopened.board(1).unwrap().firmware_interface).unwrap();
        assert_eq!(
            interface["signal_polarities"],
            serde_json::json!({"control":{"reset-n":"active_low"}})
        );
        assert_eq!(
            interface["gpio_maps"]["control"]["signals"]["reset-n"],
            "A3"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn firmware_gpio_map_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-firmware-gpio-{}.etch",
            std::process::id()
        ));
        let project = firmware_gpio_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, FIRMWARE_GPIO_MAP_FORMAT);
        assert!(reopened.board(0).unwrap().firmware_interface.is_empty());
        let interface =
            serde_json::to_value(&reopened.board(1).unwrap().firmware_interface).unwrap();
        assert_eq!(
            interface["gpio_maps"],
            serde_json::json!({
                "control":{"device":"MCU1","signals":{"reset-n":"A3","reset_n":"B7","irq":"C6"}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn pin_package_migration_inputs_survive_project_round_trip() {
        let path = std::env::temp_dir().join(format!(
            "etchline-package-migration-{}.etch",
            std::process::id()
        ));
        let project = pin_package_migration_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_PACKAGE_MIGRATION_FORMAT);
        let plan = serde_json::to_value(&reopened.board(1).unwrap().pin_plan).unwrap();
        assert_eq!(
            plan["package_migrations"],
            serde_json::json!({
                "FPGA1":{"smaller":{
                    "source":{"part":"PKG-OLD","library_revision":1},
                    "target":{"part":"PKG-NEW","library_revision":1},
                    "balls":{"A3":"A3","B7":"B7"},
                }},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn planned_pin_pair_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-planned-pair-{}.etch", std::process::id()));
        let project = planned_pin_pair_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_PAIR_ALLOCATION_FORMAT);
        let plan = serde_json::to_value(&reopened.board(2).unwrap().pin_plan).unwrap();
        assert_eq!(
            plan["pin_pairs"],
            serde_json::json!({
                "FPGA1":{"signal":{"positive":"A3","negative":"C3"}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn pin_clock_input_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-clock-pin-{}.etch", std::process::id()));
        let project = pin_clock_input_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_CLOCK_INPUT_FORMAT);
        let plan = serde_json::to_value(&reopened.board(1).unwrap().pin_plan).unwrap();
        assert_eq!(
            plan,
            serde_json::json!({
                "clock_inputs":{"FPGA1":{"B7":{"clock_capable":false,"requested_signal":"clock"}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn configuration_pin_reservation_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-config-pin-{}.etch", std::process::id()));
        let project = configuration_pin_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_CONFIGURATION_FORMAT);
        assert!(reopened.board(0).unwrap().pin_plan.is_empty());
        let plan = serde_json::to_value(&reopened.board(1).unwrap().pin_plan).unwrap();
        assert_eq!(
            plan,
            serde_json::json!({
                "configuration_pins":{"FPGA1":{"A3":{"reserved_for":"boot","requested_use":"gpio"}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn pin_bank_voltage_assignment_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-pin-bank-{}.etch", std::process::id()));
        let project = pin_bank_voltage_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, PIN_BANK_VOLTAGE_FORMAT);
        assert!(reopened.board(0).unwrap().pin_plan.is_empty());
        let pin_plan = serde_json::to_value(&reopened.board(1).unwrap().pin_plan).unwrap();
        assert_eq!(
            pin_plan,
            serde_json::json!({
                "voltage_banks":{"FPGA1":{"BANK0":{"supply_mv":1800,"requests_mv":{"A3":3300,"B7":1800}}}},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn bus_bit_aliases_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-bus-alias-{}.etch", std::process::id()));
        let project = bus_bit_alias_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BUS_BIT_ALIAS_FORMAT);
        let schematic = serde_json::to_value(&reopened.board(2).unwrap().schematic).unwrap();
        assert_eq!(
            schematic["bus_bit_aliases"],
            serde_json::json!({
                "sample":{"range":"data","index":7},
                "strobe":{"range":"data","index":7},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn bus_slice_connection_survives_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-bus-slice-{}.etch", std::process::id()));
        let project = bus_slice_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BUS_SLICE_CONNECTION_FORMAT);
        let schematic = serde_json::to_value(&reopened.board(2).unwrap().schematic).unwrap();
        assert_eq!(
            schematic["bus_slice_connections"],
            serde_json::json!({
                "header":{"source":"data","first":7,"last":4,"destinations":["J3","J2","J1","J0","Jextra"]},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn bus_concatenation_inputs_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-bus-concat-{}.etch", std::process::id()));
        let project = bus_concatenation_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, BUS_CONCATENATION_FORMAT);
        let schematic = serde_json::to_value(&reopened.board(1).unwrap().schematic).unwrap();
        assert_eq!(
            schematic["bus_concatenations"],
            serde_json::json!({
                "word":{"sources":["high","low"]},
            })
        );
        assert_eq!(
            schematic["bus_ranges"],
            serde_json::json!({
                "high":{"prefix":"H","first":3,"last":0},
                "low":{"prefix":"L","first":0,"last":3},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn sparse_bus_members_survive_project_round_trip() {
        let path =
            std::env::temp_dir().join(format!("etchline-sparse-bus-{}.etch", std::process::id()));
        let project = sparse_bus_fixture();
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();
        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, SPARSE_BUS_FORMAT);
        let data = serde_json::to_value(reopened.board(1).unwrap()).unwrap();
        assert_eq!(
            data["schematic"]["sparse_bus_members"]["status"],
            serde_json::json!({
                "members":{"0":"ready","3":"fault"},
            })
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn change_request_identity_survives_project_round_trip() {
        let path = std::env::temp_dir().join(format!("etchline-eco-{}.etch", std::process::id()));
        let mut project = Project::default();
        let identity = crate::model::ChangeRequestIdentity {
            board_id: "controller".into(),
            request_key: "R7".into(),
        };
        project.append(
            Board {
                change_request_identities: vec![identity.clone()],
                ..Board::default()
            },
            Some(0),
        );
        fs::write(&path, serde_json::to_vec(&project).unwrap()).unwrap();

        let reopened = Project::read(&path).unwrap();
        assert_eq!(reopened.format, CHANGE_REQUEST_IDENTITY_FORMAT);
        assert!(
            reopened
                .board(0)
                .unwrap()
                .change_request_identities
                .is_empty()
        );
        assert_eq!(
            reopened.board(1).unwrap().change_request_identities,
            [identity]
        );
        fs::remove_file(path).unwrap();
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
                layers: None,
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
                layers: None,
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

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub(crate) struct StorageReport {
    pub revision_count: usize,
    /// Sum of serialized board payload bytes across every revision (not whole project bytes).
    pub serialized_board_bytes: usize,
    /// Sum of payload bytes for repeated serialized board payloads after the first occurrence.
    pub repeated_board_bytes: usize,
    /// Number of exact repeated serialized board payloads after the first occurrence.
    pub repeated_board_snapshots: usize,
    /// Distinct external model digests referenced by embedded board library parts.
    pub referenced_model_count: usize,
    /// Sum of declared model byte sizes, counting each unique digest once.
    pub referenced_model_bytes: usize,
}

impl Project {
    pub(crate) fn storage_report(&self) -> Result<StorageReport> {
        use sha2::{Digest, Sha256};

        let mut serialized_board_bytes = 0usize;
        let mut repeated_board_bytes = 0usize;
        let mut seen_board_digests = std::collections::BTreeSet::new();
        let mut repeated_board_snapshots = 0usize;
        let mut models = BTreeMap::<String, usize>::new();
        for revision in &self.revisions {
            let bytes = serde_json::to_vec(&revision.board)?;
            serialized_board_bytes = serialized_board_bytes
                .checked_add(bytes.len())
                .ok_or("serialized board byte count overflow")?;
            let digest = format!("{:x}", Sha256::digest(&bytes));
            if !seen_board_digests.insert(digest) {
                repeated_board_snapshots += 1;
                repeated_board_bytes = repeated_board_bytes
                    .checked_add(bytes.len())
                    .ok_or("repeated board byte count overflow")?;
            }
            for versions in revision.board.library.values() {
                for part in versions.values() {
                    if let Some(model) = &part.model {
                        models.entry(model.sha256.clone()).or_insert(model.bytes);
                    }
                }
            }
        }
        let referenced_model_bytes = models.values().try_fold(0usize, |total, bytes| {
            total
                .checked_add(*bytes)
                .ok_or("referenced model byte count overflow")
        })?;
        Ok(StorageReport {
            revision_count: self.revisions.len(),
            serialized_board_bytes,
            repeated_board_bytes,
            repeated_board_snapshots,
            referenced_model_count: models.len(),
            referenced_model_bytes,
        })
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn reports_all_revision_payloads_repeats_and_external_models_once() {
        let mut project = Project::default();
        let initial = project.board(0).unwrap().clone();
        project.append(initial.clone(), Some(0));
        let mut changed = initial.clone();
        use crate::library::{FootprintUnits, Key, Model, ModelFormat, Part};
        let key = Key::parse("Test:R-0805", 1).unwrap();
        let model = Model {
            sha256: "a".repeat(64),
            bytes: 250,
            format: ModelFormat::EtchlineMeshV1,
        };
        let part = Part {
            key: key.clone(),
            footprint_units: FootprintUnits::Micrometers,
            footprint: crate::parts::get("R-0805", 1).unwrap(),
            symbol: serde_json::from_value(serde_json::json!({
                "name": "Resistor",
                "pins": [
                    {"number": "1", "label": "1", "pad": "1", "at": [-1000, 0]},
                    {"number": "2", "label": "2", "pad": "2", "at": [1000, 0]}
                ]
            }))
            .unwrap(),
            metadata: crate::library::Metadata {
                package: "0805".into(),
                ..Default::default()
            },
            model: Some(model),
        };
        changed.embed_library_part(part).unwrap();
        changed.outline = Some(crate::model::Rect {
            min: [0, 0],
            max: [10_000, 10_000],
        });
        project.append(changed, Some(1));
        let payload = serde_json::to_vec(project.board(2).unwrap()).unwrap().len();
        let mut later = project.board(2).unwrap().clone();
        later.thickness_um = Some(1700);
        let later_bytes = serde_json::to_vec(&later).unwrap().len();
        project.append(later, Some(2));
        let report = project.storage_report().unwrap();
        let snapshot_bytes = serde_json::to_vec(&initial).unwrap().len();
        assert_eq!(report.revision_count, 4);
        assert_eq!(
            report.serialized_board_bytes,
            snapshot_bytes * 2 + payload + later_bytes
        );
        assert_eq!(report.repeated_board_snapshots, 1);
        assert_eq!(report.repeated_board_bytes, snapshot_bytes);
        assert_eq!(report.referenced_model_count, 1);
        assert_eq!(report.referenced_model_bytes, 250);
    }
}

impl Project {
    pub(crate) fn retained_library_use(&self) -> Result<BTreeMap<crate::library::Key, Vec<u64>>> {
        let mut used = BTreeMap::<_, Vec<_>>::new();
        for (revision, entry) in self.revisions.iter().enumerate() {
            for key in entry.board.external_part_revisions()? {
                used.entry(key).or_default().push(revision as u64);
            }
        }
        Ok(used)
    }
}
