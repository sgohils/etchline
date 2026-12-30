use crate::error::{CallError, tool_codes};
use crate::export;
use crate::fab::{Bundle, Snapshot};
use crate::model::{Board, Result, Side, edit_with_report};
mod source_links;
mod workflow;

use crate::placement::{LockedMove, Move};
use crate::project::{publish_atomic, read_snapshot, with_project};
use crate::{parts, placement, router};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

pub use crate::import::Format as AssetFormat;

mod dry_run;
mod inspection;
pub(crate) use inspection::MAX_BATCH_INSPECTIONS;
mod library;

#[derive(Clone)]
pub struct Engine {
    project: PathBuf,
    artifacts: PathBuf,
    catalogs: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Find {
    #[serde(default)]
    query: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    #[serde(default)]
    revision: Value,
    #[serde(default = "empty_edits")]
    edits: Value,
    #[serde(default)]
    route: Value,
    #[serde(default)]
    dry_run: bool,
    auto_place: Option<AutoPlaceInput>,
    fingerprint: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AutoPlaceInput {
    Limit(usize),
    Options(placement::InitialPlacementOptions),
}

impl AutoPlaceInput {
    fn options(self) -> placement::InitialPlacementOptions {
        match self {
            Self::Limit(limit) => placement::InitialPlacementOptions::defaults(limit),
            Self::Options(options) => options,
        }
    }
}

struct ApplyOutcome {
    unresolved: Option<(Vec<router::Unresolved>, router::RetryStats, Value)>,
    references: Option<crate::silk::ReferenceReport>,
    changed_trace_segments: std::collections::BTreeSet<String>,
    clears: Vec<crate::copper_lock::ClearReport>,
}

struct CompareOptions<'a> {
    trial: Option<router::Options>,
    copper_diff: Option<&'a str>,
    silk_diff: Option<&'a str>,
    schematic_diff: bool,
}

fn empty_edits() -> Value {
    json!([])
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Import {
    Native(NativeImport),
    Asset(AssetImport),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetImport {
    revision: u64,
    format: AssetFormat,
    path: PathBuf,
    options: Option<Value>,
    #[serde(default)]
    evidence: bool,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InterchangeBoardImport {
    path: PathBuf,
    options: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeImport {
    revision: u64,
    footprint: Value,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessibleReviewRequest {
    id: String,
    against: Option<u64>,
    browser_capture: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionRecordRequest {
    id: String,
    against: Option<u64>,
    #[serde(default)]
    evidence: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    revision: Option<u64>,
    #[serde(default)]
    fabrication_evidence: bool,
    #[serde(default)]
    fabrication_comparison_evidence: bool,
    #[serde(default)]
    verify_fabrication_publication: bool,
    frame_attestation: Option<crate::fab::assurance::FrameAttestation>,
    fabrication_review_receipt: Option<crate::fab::assurance::FabricationReviewReceipt>,
    other_bundle: Option<PathBuf>,
    bundle: Option<PathBuf>,
    panel: Option<crate::fab::panel::Input>,
    placement_trials: Option<crate::placement::trials::Options>,
    view: Option<InspectView>,
    signoff_checks: Option<Vec<crate::fab::signoff::ChecklistEntry>>,
    alternative_profile: Option<String>,
    stackup_against: Option<u64>,
    plane_continuity: Option<PlaneContinuityRequest>,
    variant: Option<String>,
    sheet: Option<String>,
    harness: Option<String>,
    topic: Option<String>,
    net: Option<String>,
    minimum_region_area_um2: Option<u64>,
    drc_gate: Option<crate::rules::gate::Profile>,
    drc_dependencies: Option<crate::rules::dependencies::Request>,
    clearance_witness: Option<crate::rules::ClearanceWitnessRequest>,
    rule_point: Option<[f64; 2]>,
    rule_layer: Option<String>,
    rule_class: Option<String>,
    rule_net: Option<String>,
    rule_trace: Option<String>,
    rule_via: Option<String>,
    router_grid: Option<crate::router::OccupancyRequest>,
    #[serde(default)]
    instruction_evidence: bool,
    #[serde(default)]
    assembly_variant_evidence: bool,
    gerber_replay: Option<crate::pour::reader_parity::Request>,
    neck_width_pour: Option<String>,
    opening_width_um: Option<i32>,
    ownership: Option<crate::pour::OwnershipQuery>,
    priority_swap: Option<[String; 2]>,
    #[serde(default)]
    pour_evidence: bool,
    #[serde(default)]
    route_evidence: bool,
    route_via_candidates: Option<router::via_review::Request>,
    route_transcript: Option<String>,
    route_checkpoint: Option<String>,
    route_completion: Option<router::completion::Request>,
    route_waypoint: Option<String>,
    route_rip_up: Option<String>,
    route_escape: Option<crate::route_edit::escape::ConnectorEscape>,
    route_shove: Option<crate::route_edit::shove::ShoveTrack>,
    track_point: Option<crate::route_edit::TrackPoint>,
    pair_tuning: Option<router::PairTuningQuery>,
    group_transform: Option<placement::MeasuredGroupTransform>,
    layout_baseline: Option<String>,
    measured_layout: Option<placement::layout_actions::MeasuredLayoutAction>,
    #[serde(default)]
    preview_route_endpoints: bool,
    #[serde(default)]
    rules_evidence: bool,
    #[serde(default)]
    layout_review_evidence: bool,
    placement_limits: Option<placement::layout_limits::PlacementLimits>,
    movement: Option<Move>,
    against: Option<u64>,
    copper_diff: Option<String>,
    silk_diff: Option<String>,
    #[serde(default)]
    schematic_diff: bool,
    preview_symbol_role: Option<SymbolRolePreview>,
    mating_connector_preview: Option<MatingConnectorPreview>,
    footprint_upgrade_preview: Option<FootprintUpgradePreview>,
    footprint_review_profile: Option<crate::library::review::Profile>,
    interchange_capabilities: Option<crate::import::capabilities::Request>,
    interchange_local_geometry: Option<crate::import::local_geometry::Request>,
    interchange_board_import: Option<InterchangeBoardImport>,
    connector_sweep: Option<crate::visual::mechanical::ConnectorSweepRequest>,
    service_removal: Option<crate::repair::RemovalOrderRequest>,
    datum_trace: Option<crate::mechanical::DatumTraceRequest>,
    directional_clearance: Option<crate::mechanical::DirectionalClearanceRequest>,
    enclosure_review: Option<crate::visual::mechanical::EnclosureReviewRequest>,
    simulator_capabilities: Option<crate::sim_validation::RunRequest>,
    spice_directives: Option<crate::sim_validation::DirectiveRequest>,
    simulator_capture: Option<crate::sim_validation::CaptureRequest>,
    simulation_input_identity: Option<crate::sim_validation::DirectiveRequest>,
    simulator_receipt: Option<crate::sim_validation::ReceiptReviewRequest>,
    simulation_waveform: Option<crate::sim_validation::WaveformReviewRequest>,
    simulation_tolerance: Option<crate::sim_validation::ToleranceRequest>,
    calibration_profile: Option<RevisionRecordRequest>,
    genealogy_reel_edges: Option<RevisionRecordRequest>,
    service_case_link: Option<RevisionRecordRequest>,
    reliability_cohort_selection: Option<RevisionRecordRequest>,
    offline_manifest: Option<RevisionRecordRequest>,
    accessible_review: Option<AccessibleReviewRequest>,
    scale_object_reads: Option<crate::scale::ObjectReads>,
    source_links: Option<source_links::SourceLinks>,
    enclosure_fit: Option<EnclosureFitRequest>,
    scale_history_replay: Option<crate::scale::HistoryReplay>,
    offline_note_merge: Option<RevisionRecordRequest>,
    offline_portable_links: Option<RevisionRecordRequest>,
    reliability_stratified_comparison: Option<RevisionRecordRequest>,
    reliability_confidence_bound: Option<RevisionRecordRequest>,
    reliability_rate_estimate: Option<RevisionRecordRequest>,
    reliability_exposure_intervals: Option<RevisionRecordRequest>,
    service_review_decision: Option<RevisionRecordRequest>,
    service_disposition_review: Option<RevisionRecordRequest>,
    service_evidence_freshness: Option<RevisionRecordRequest>,
    service_symptom_review: Option<RevisionRecordRequest>,
    procurement_demand: Option<RevisionRecordRequest>,
    procurement_pack_plan: Option<RevisionRecordRequest>,
    procurement_bid_ranking: Option<RevisionRecordRequest>,
    procurement_lead_time: Option<RevisionRecordRequest>,
    procurement_stock: Option<RevisionRecordRequest>,
    genealogy_release_evidence: Option<RevisionRecordRequest>,
    genealogy_hold_timeline: Option<RevisionRecordRequest>,
    genealogy_hold_scope: Option<RevisionRecordRequest>,
    genealogy_placement_history: Option<RevisionRecordRequest>,
    measurement_batch: Option<RevisionRecordRequest>,
    measurement_keys: Option<RevisionRecordRequest>,
    measurement_readings: Option<RevisionRecordRequest>,
    calibration_applicability: Option<RevisionRecordRequest>,
    calibration_channel_mapping: Option<RevisionRecordRequest>,
    calibration_uncertainty: Option<RevisionRecordRequest>,
    calibration_reference: Option<RevisionRecordRequest>,
    fastener_access: Option<crate::visual::mechanical::FastenerAccessRequest>,
    cable_access: Option<crate::visual::mechanical::CableAccessRequest>,
    interchange_netlist_crosscheck: Option<crate::import::crosscheck::Request>,
    #[serde(default)]
    footprint_review_evidence: bool,
    #[serde(default)]
    footprint_upgrade_evidence: bool,
    footprint_paint_comparison: Option<FootprintPaintComparison>,
    pin_remap_preview: Option<PinRemapPreview>,
    #[serde(default)]
    pin_remap_evidence: bool,
    footprint_drawing: Option<FootprintDrawingRequest>,
    #[serde(default)]
    trial_route: bool,
    search_nodes: Option<usize>,
    max_placements: Option<usize>,
    sides: Option<Vec<Side>>,
    rotations: Option<Vec<f64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaneContinuityRequest {
    pour: String,
    layer: String,
    net: String,
    terminals: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolRolePreview {
    reference: String,
    pin: String,
    role: crate::schematic::Kind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MatingConnectorPreview {
    source_instance: String,
    destination_instance: String,
    #[serde(default)]
    required_contacts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FootprintUpgradePreview {
    part: String,
    candidate_revision: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FootprintPaintComparison {
    part: String,
    base_revision: u32,
    candidate_revision: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PinRemapPreview {
    reference: String,
    candidate_revision: u32,
    #[serde(default)]
    pad_remap: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pin_aliases: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FootprintDrawingRequest {
    part: String,
    revision: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum InspectView {
    Board,
    Schematic,
    #[serde(rename = "electrical_contracts")]
    ElectricalContracts,
    #[serde(rename = "electrical_contract_migration")]
    ElectricalContractMigration,
    #[serde(rename = "sheet_templates")]
    SheetTemplates,
    Erc,
    Silkscreen,
    Rules,
    Pour,
    #[serde(rename = "route_via_candidates")]
    RouteViaCandidates,
    #[serde(rename = "route_transcript")]
    RouteTranscript,
    #[serde(rename = "route_checkpoint")]
    RouteCheckpoint,
    #[serde(rename = "route_completion")]
    RouteCompletion,
    #[serde(rename = "route_waypoint")]
    RouteWaypoint,
    #[serde(rename = "route_rip_up")]
    RouteRipUp,
    #[serde(rename = "route_escape")]
    RouteEscape,
    #[serde(rename = "route_shove")]
    RouteShove,
    #[serde(rename = "route_neighbors")]
    RouteNeighbors,
    #[serde(rename = "route_pick")]
    RoutePick,
    #[serde(rename = "route_chain")]
    RouteChain,
    #[serde(rename = "pair_tuning")]
    PairTuning,
    Ratsnest,
    #[serde(rename = "placement_trials")]
    PlacementTrials,
    #[serde(rename = "layout_baseline")]
    LayoutBaseline,
    #[serde(rename = "measured_layout")]
    MeasuredLayout,
    #[serde(rename = "group_transform")]
    GroupTransform,
    Placement,
    #[serde(rename = "footprint_upgrade")]
    FootprintUpgrade,
    #[serde(rename = "footprint_paint_compare")]
    FootprintPaintCompare,
    #[serde(rename = "pin_remap")]
    PinRemap,
    #[serde(rename = "footprint_drawing")]
    FootprintDrawing,
    #[serde(rename = "auto_place")]
    AutoPlace,
    Compare,
    Copper,
    Pads,
    Profile,
    Stackup,
    #[serde(rename = "reference_overlay")]
    ReferenceOverlay,
    #[serde(rename = "plane_continuity")]
    PlaneContinuity,
    Mechanical,
    Stencil,
    #[serde(rename = "stencil_compare")]
    StencilCompare,
    #[serde(rename = "fabrication_instructions")]
    FabricationInstructions,
    #[serde(rename = "interchange_capabilities")]
    InterchangeCapabilities,
    #[serde(rename = "interchange_local_geometry")]
    InterchangeLocalGeometry,
    #[serde(rename = "interchange_board_import")]
    InterchangeBoardImport,
    #[serde(rename = "service_removal")]
    ServiceRemoval,
    #[serde(rename = "datum_trace")]
    DatumTrace,
    #[serde(rename = "directional_clearance")]
    DirectionalClearance,
    #[serde(rename = "enclosure_review")]
    EnclosureReview,
    #[serde(rename = "simulator_capabilities")]
    SimulatorCapabilities,
    #[serde(rename = "spice_directives")]
    SpiceDirectives,
    #[serde(rename = "simulator_capture")]
    SimulatorCapture,
    #[serde(rename = "simulation_input_identity")]
    SimulationInputIdentity,
    #[serde(rename = "simulator_receipt")]
    SimulatorReceipt,
    #[serde(rename = "simulation_waveform")]
    SimulationWaveform,
    #[serde(rename = "simulation_tolerance")]
    SimulationTolerance,
    #[serde(rename = "calibration_profile")]
    CalibrationProfile,
    #[serde(rename = "genealogy_reel_edges")]
    GenealogyReelEdges,
    #[serde(rename = "service_case_link")]
    ServiceCaseLink,
    #[serde(rename = "reliability_cohort_selection")]
    ReliabilityCohortSelection,
    #[serde(rename = "offline_manifest")]
    OfflineManifest,
    #[serde(rename = "accessible_review")]
    AccessibleReview,
    #[serde(rename = "scale_object_reads")]
    ScaleObjectReads,
    #[serde(rename = "source_links")]
    SourceLinks,
    #[serde(rename = "drc_summary")]
    DrcSummary,
    #[serde(rename = "enclosure_fit")]
    EnclosureFit,
    #[serde(rename = "scale_history_replay")]
    ScaleHistoryReplay,
    #[serde(rename = "offline_note_merge")]
    OfflineNoteMerge,
    #[serde(rename = "offline_portable_links")]
    OfflinePortableLinks,
    #[serde(rename = "reliability_stratified_comparison")]
    ReliabilityStratifiedComparison,
    #[serde(rename = "reliability_confidence_bound")]
    ReliabilityConfidenceBound,
    #[serde(rename = "reliability_rate_estimate")]
    ReliabilityRateEstimate,
    #[serde(rename = "reliability_exposure_intervals")]
    ReliabilityExposureIntervals,
    #[serde(rename = "service_review_decision")]
    ServiceReviewDecision,
    #[serde(rename = "service_disposition_review")]
    ServiceDispositionReview,
    #[serde(rename = "service_evidence_freshness")]
    ServiceEvidenceFreshness,
    #[serde(rename = "service_symptom_review")]
    ServiceSymptomReview,
    #[serde(rename = "procurement_demand")]
    ProcurementDemand,
    #[serde(rename = "procurement_pack_plan")]
    ProcurementPackPlan,
    #[serde(rename = "procurement_bid_ranking")]
    ProcurementBidRanking,
    #[serde(rename = "procurement_lead_time")]
    ProcurementLeadTime,
    #[serde(rename = "procurement_stock")]
    ProcurementStock,
    #[serde(rename = "genealogy_release_evidence")]
    GenealogyReleaseEvidence,
    #[serde(rename = "genealogy_hold_timeline")]
    GenealogyHoldTimeline,
    #[serde(rename = "genealogy_hold_scope")]
    GenealogyHoldScope,
    #[serde(rename = "genealogy_placement_history")]
    GenealogyPlacementHistory,
    #[serde(rename = "measurement_batch")]
    MeasurementBatch,
    #[serde(rename = "measurement_keys")]
    MeasurementKeys,
    #[serde(rename = "measurement_readings")]
    MeasurementReadings,
    #[serde(rename = "calibration_applicability")]
    CalibrationApplicability,
    #[serde(rename = "calibration_channel_mapping")]
    CalibrationChannelMapping,
    #[serde(rename = "calibration_uncertainty")]
    CalibrationUncertainty,
    #[serde(rename = "calibration_reference")]
    CalibrationReference,
    #[serde(rename = "interchange_netlist_crosscheck")]
    InterchangeNetlistCrosscheck,
    #[serde(rename = "footprint_review")]
    FootprintReview,
    #[serde(rename = "fabrication_bundle")]
    FabricationBundle,
    Panel,
    Assembly,
    Dfm,
    #[serde(rename = "dfm_compare")]
    DfmCompare,
    #[serde(rename = "signoff")]
    Signoff,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExportFormat {
    Preview,
    Panel,
    Fab,
    Insertion,
    Polarity,
    Svg,
    Mask,
    Paste,
    Schematic,
    #[serde(rename = "electrical_contract_evidence")]
    ElectricalContractEvidence,
    #[serde(rename = "electrical_contracts")]
    ElectricalContracts,
    #[serde(rename = "schematic_hierarchy")]
    SchematicHierarchy,
    #[serde(rename = "schematic_print")]
    SchematicPrint,
    Glb,
    #[serde(rename = "mechanical_glb")]
    MechanicalGlb,
    #[serde(rename = "stackup_svg")]
    StackupSvg,
    Stl,
    Obj,
    #[serde(rename = "3mf")]
    ThreeMf,
    Step,
    Blend,
    #[serde(rename = "kicad_pcb", alias = "kicad")]
    KicadPcb,
    #[serde(rename = "kicad_footprints")]
    KicadFootprints,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    kicad_version: Option<crate::kicad_export::BoardVersion>,
    revision: Option<u64>,
    panel: Option<crate::fab::panel::Input>,
    format: Option<ExportFormat>,
    side: Option<Side>,
    inner_layer: Option<String>,
    #[serde(default)]
    board_only: bool,
    #[serde(default)]
    experimental: bool,
    #[serde(default)]
    ratsnest: bool,
    variant: Option<String>,
    sheet: Option<String>,
    #[serde(default)]
    stencil: bool,
    #[serde(default)]
    member_digests: bool,
    #[serde(default)]
    issue_ledger: bool,
    #[serde(default)]
    verification_report: bool,
    #[serde(default)]
    release: bool,
    uncoupled_pair: Option<String>,
    probe_pad: Option<String>,
    schematic_net: Option<String>,
    erc_pin: Option<String>,
    render: Option<crate::visual::glb::studio::Settings>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Transaction {
    Status,
    Format,
    CompatibilityPreview,
    ConversionPreview {
        format: u32,
    },
    History,
    Metadata {
        #[serde(default)]
        cache: bool,
    },
    Descendants {
        revision: u64,
    },
    ApproveClearanceWaiver {
        revision: u64,
        waiver: crate::rules::waivers::ClearanceApproval,
    },
    SnapshotIdentity {
        revision: u64,
    },
    ChangeRequestAffectedObjects {
        revision: u64,
        board_id: String,
        request_key: String,
    },
    BranchOrigins {
        revision: u64,
    },
    PinReconnect {
        revision: u64,
        match_id: String,
    },
    TraceReplacement {
        revision: u64,
        match_id: String,
    },
    ApprovalQuorum {
        revision: u64,
        package_id: String,
    },
    BlockPorts {
        revision: u64,
        instance: String,
    },
    BlockParameters {
        revision: u64,
        template_id: String,
    },
    BlockParameterMigration {
        revision: u64,
        migration_id: String,
    },
    PanelSerialMapping {
        revision: u64,
        mapping_id: String,
    },
    BoundaryScanChain {
        revision: u64,
        chain_id: String,
    },
    FlyingProbeLift {
        revision: u64,
        plan_id: String,
    },
    CalibrationExpiry {
        revision: u64,
        record_id: String,
    },
    LineNozzleCompatibility {
        revision: u64,
        compatibility_id: String,
    },
    PrintingPasteVolume {
        revision: u64,
        estimate_id: String,
    },
    ReflowRampRate {
        revision: u64,
        ramp_limit_id: String,
    },
    FunctionalStimulusLimit {
        revision: u64,
        limit_id: String,
    },
    AoiPolarityRegion {
        revision: u64,
        polarity_id: String,
    },
    XrayViewAngle {
        revision: u64,
        view_angle_id: String,
    },
    LotsReelSplit {
        revision: u64,
        split_id: String,
    },
    PowerRedesignRehearsal {
        revision: u64,
        record_id: String,
    },
    NativeRunCoverage {
        revision: u64,
        evidence_id: String,
        targets: Vec<String>,
    },
    ReviewPseudonyms {
        revision: u64,
        record_id: String,
    },
    SearchResistanceQuery {
        revision: u64,
        record_id: String,
    },
    ReliabilityCycleExposure {
        revision: u64,
        record_id: String,
    },
    FailureModeCatalog {
        revision: u64,
        record_id: String,
    },
    ServiceSymptomTree {
        revision: u64,
        record_id: String,
    },
    RepairToolAccess {
        revision: u64,
        region_id: String,
    },
    SourcingQuantityPriceBreaks {
        revision: u64,
        record_id: String,
    },
    InventoryStockReservation {
        revision: u64,
        reservation_id: String,
    },
    FixtureSpringTravel {
        revision: u64,
        check_id: String,
    },
    ProbeTipClearance {
        revision: u64,
        check_id: String,
    },
    CouponImpedanceWitness {
        revision: u64,
        witness_id: String,
    },
    HdiLaserDrill {
        revision: u64,
        drill_id: String,
    },
    FoldPose {
        revision: u64,
        pose_id: String,
    },
    FlexLayerAvailability {
        revision: u64,
        availability_id: String,
    },
    ChannelPackageSkew {
        revision: u64,
        record_id: String,
    },
    ClockDividerChain {
        revision: u64,
        chain_id: String,
    },
    CorrelatedTolerance {
        revision: u64,
        variation_id: String,
    },
    WaveformCrossing {
        revision: u64,
        crossing_id: String,
    },
    ExperimentAcDecades {
        revision: u64,
        sweep_id: String,
    },
    SpicePassiveValue {
        revision: u64,
        component: String,
    },
    SpiceSubcircuit {
        revision: u64,
        binding_id: String,
    },
    ThermalAmbient {
        revision: u64,
        scenario_id: String,
    },
    DcFixedCurrent {
        revision: u64,
        network_id: String,
        study_id: String,
    },
    DcParallelGroup {
        revision: u64,
        network_id: String,
        group_id: String,
    },
    BatteryStandbyDrain {
        revision: u64,
        battery_id: String,
    },
    PowerDutyProfile {
        revision: u64,
        budget_id: String,
        duty_profile_id: String,
    },
    RailSettling {
        revision: u64,
        sequence_id: String,
    },
    FirmwareSignalPolarity {
        revision: u64,
        map_id: String,
        signal: String,
    },
    ConfigurationPin {
        revision: u64,
        device: String,
        pin: String,
    },
    BusSparseMembers {
        revision: u64,
        bus_id: String,
    },
    Annotation {
        revision: u64,
    },
    MergeAnnotation {
        revision: u64,
        base: Option<crate::project::annotations::Annotation>,
        annotation: crate::project::annotations::Annotation,
    },
    Annotate {
        revision: u64,
        annotation: crate::project::annotations::Annotation,
    },
    Audit {
        revision: Option<u64>,
    },
    Storage,
    Snapshot {
        revision: u64,
    },
    Lineage {
        name: String,
    },
    PrunePreview,
    RetentionPreview {
        #[serde(default)]
        publications: Vec<PathBuf>,
    },
    CompactCopy {
        path: PathBuf,
        #[serde(default)]
        publications: Vec<PathBuf>,
    },
    Compact,
    Backup,
    HistoryBundle {
        path: PathBuf,
    },
    BundleHistory {
        revision: Option<u64>,
    },
    CompareHistory {
        other: PathBuf,
    },
    Pending,
    RecoverPending {
        candidate: String,
    },
    VerifyBackup {
        path: PathBuf,
    },
    RestoreBackup {
        path: PathBuf,
    },
    Deduplicate {
        path: PathBuf,
    },
    ConvertMinimum {
        path: PathBuf,
    },
    RestorePublication {
        source: PathBuf,
        destination: PathBuf,
    },
    Checkpoint {
        revision: u64,
        name: String,
    },
    Restore {
        revision: u64,
        name: String,
    },
    Undo {
        revision: u64,
    },
}

#[cfg(test)]
#[test]
fn multiword_transaction_actions_use_snake_case() {
    assert!(matches!(
        args::<Transaction>(json!({"action":"prune_preview"})).unwrap(),
        Transaction::PrunePreview
    ));
    assert!(matches!(
        args::<Transaction>(json!({"action":"verify_backup","path":"backup.zip"})).unwrap(),
        Transaction::VerifyBackup { .. }
    ));
    assert!(matches!(
        args::<Transaction>(json!({"action":"restore_backup","path":"backup.zip"})).unwrap(),
        Transaction::RestoreBackup { .. }
    ));
}

fn args<T: DeserializeOwned>(value: Value) -> Result<T> {
    Ok(serde_json::from_value(value)?)
}

fn edit_args<T: DeserializeOwned>(value: &Value, index: usize) -> Result<T> {
    if let Some(conflict) =
        crate::mcp::diagnostics::InputError::for_measurement_conflict(value, index)
    {
        return Err(conflict.into());
    }
    T::deserialize(value).map_err(|source| {
        Box::new(crate::mcp::diagnostics::InputError::for_edit(
            value, index, source,
        )) as Box<dyn std::error::Error>
    })
}

pub(crate) const MAX_BATCH_EDITS: usize = 4096;

const INLINE_REPORT_BYTES: usize = 640;

// Canonicalize the existing prefix so a missing project can still be compared
// against an artifact directory reached through a different path.
fn resolve_destination(absolute: &Path) -> io::Result<PathBuf> {
    let mut missing = Vec::new();
    for ancestor in absolute.ancestors() {
        match ancestor.canonicalize() {
            Ok(mut resolved) => {
                for component in missing.into_iter().rev() {
                    match component {
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        Component::Normal(name) => resolved.push(name),
                        _ => {}
                    }
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                missing.extend(ancestor.components().next_back());
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "path root does not exist",
    ))
}

fn is_at_or_under(path: &Path, parent: &Path) -> bool {
    if cfg!(windows) {
        let mut components = path.components();
        parent.components().all(|expected| {
            components.next().is_some_and(|actual| {
                actual
                    .as_os_str()
                    .eq_ignore_ascii_case(expected.as_os_str())
            })
        })
    } else {
        path.starts_with(parent)
    }
}

impl Engine {
    pub fn new(project: impl Into<PathBuf>, artifacts: Option<PathBuf>) -> Self {
        let project = project.into();
        let artifacts = artifacts.unwrap_or_else(|| crate::workspace::default_artifacts(&project));
        Self {
            project,
            artifacts,
            catalogs: Vec::new(),
        }
    }

    pub fn with_catalogs(mut self, catalogs: Vec<PathBuf>) -> Result<Self> {
        self.catalogs.clear();
        if catalogs.is_empty() {
            return Ok(self);
        }
        if catalogs.len() > 16 {
            return Err("configure at most 16 catalogs".into());
        }
        let mut reserved = file_and_lock(&self.project)?.to_vec();
        reserved.push(resolve_suffix(&self.project, ".pending")?);
        for catalog in catalogs {
            let path = resolve_destination(&std::path::absolute(&catalog)?)?;
            let [_, lock] = file_and_lock(&path)?;
            if path.is_dir() {
                return Err(format!("catalog path {} must be a file", catalog.display()).into());
            }
            if overlaps(&path, &lock)
                || reserved
                    .iter()
                    .any(|other| overlaps(other, &path) || overlaps(other, &lock))
            {
                return Err(format!(
                    "catalog path {} overlaps the project or another catalog",
                    catalog.display()
                )
                .into());
            }
            self.catalogs.push(path.clone());
            reserved.extend([path, lock]);
        }
        Ok(self)
    }

    /// Publish a native project whose initial board is formed by a batch of model edits.
    pub fn create_seed_project(&self, input: Value) -> Result<Value> {
        let values = input
            .as_array()
            .ok_or("project seed must be an array of edits")?;
        if values.is_empty() {
            return Err("project seed must contain at least one edit".into());
        }
        let mut project = crate::project::Project::default();
        project.apply(0, |board| {
            for (index, value) in values.iter().enumerate() {
                let edit: crate::model::Edit = edit_args(value, index)?;
                crate::model::edit(board, edit, crate::parts::get)?;
            }
            Ok(())
        })?;
        let initial = project.single_revision_snapshot(1)?;
        let destination = resolve_destination(&std::path::absolute(&self.project)?)?;
        crate::project::publish_fresh(&destination, |out| {
            serde_json::to_writer(out, &initial)?;
            Ok(())
        })?;
        let board = initial.board(0)?;
        Ok(
            json!({"revision":0,"components":board.components.keys().collect::<Vec<_>>(),
            "nets":board.nets.keys().collect::<Vec<_>>()}),
        )
    }

    /// Read the selected stored board and calculate DRC findings without writing an artifact.
    pub fn design_status(&self, revision: Option<u64>) -> Result<Value> {
        if !self.project.is_file() {
            return Err(format!("project {} is unavailable", self.project.display()).into());
        }
        crate::project::with_project(&self.project, false, |project| {
            let revision = revision.unwrap_or_else(|| project.head());
            let board = project.board(revision)?;
            Ok(
                json!({"revision":revision,"components":board.components.len(),"nets":board.nets.len(),
                "tracks":board.tracks.len(),"vias":board.vias.len(),"issue_count":crate::geometry::check(board).len()}),
            )
        })
    }

    pub(crate) fn open_selected_project(&self, input: Value) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct OpenProject {
            project: std::path::PathBuf,
            revision: u64,
            checkpoint: Option<String>,
        }
        let request = args::<OpenProject>(input)?;
        if request.project.canonicalize()? != self.project.canonicalize()? {
            return Err("project/open must name the project selected for this MCP session".into());
        }
        crate::project::with_project(&self.project, false, |project| {
            let source = project.snapshot_identity(request.revision)?;
            if let Some(name) = &request.checkpoint {
                let selected = project
                    .checkpoints()
                    .get(name)
                    .ok_or_else(|| format!("unknown checkpoint {name:?}"))?;
                if *selected != request.revision {
                    return Err(format!(
                        "checkpoint {name:?} pins revision {selected}, not {}",
                        request.revision
                    )
                    .into());
                }
            }
            Ok(
                json!({"revision":request.revision,"source":source,"checkpoint":request.checkpoint,
                "project":crate::native_path::encode(&self.project)}),
            )
        })
    }

    pub(crate) fn project_path(&self) -> &Path {
        &self.project
    }

    pub(crate) fn project_feature_format(&self) -> Result<u32> {
        Ok(read_snapshot(&self.project)?.feature_format())
    }

    pub(crate) fn has_catalogs(&self) -> bool {
        !self.catalogs.is_empty()
    }

    fn output_path(&self, name: &str) -> Result<PathBuf> {
        let project = resolve_destination(&std::path::absolute(&self.project)?)?;
        let output_error = |error: io::Error| {
            CallError::new(
                tool_codes::OUTPUT_FILE,
                format!(
                    "Could not use output directory {}. {error}",
                    self.artifacts.display()
                ),
            )
            .at("output_path")
        };
        let directory = std::path::absolute(&self.artifacts).map_err(output_error)?;
        let resolved_directory = resolve_destination(&directory).map_err(output_error)?;
        let output = resolved_directory.join(name);
        if is_at_or_under(&output, &project)
            || output
                .canonicalize()
                .is_ok_and(|output| is_at_or_under(&output, &project))
        {
            return Err("artifact path overlaps the active project".into());
        }
        if !self.catalogs.is_empty() {
            self.check_catalog_output(&resolve_destination(&output)?)?;
        }
        std::fs::create_dir_all(&resolved_directory).map_err(output_error)?;
        Ok(if directory.is_dir() {
            directory.join(name)
        } else {
            output
        })
    }

    fn write_report(&self, kind: &str, revision: u64, bytes: &[u8]) -> Result<PathBuf> {
        // Different imports of the same revision can run concurrently.
        let digest = Sha256::digest(bytes);
        let path = self.output_path(&format!("{kind}-r{revision}-{digest:x}.json"))?;
        publish_atomic(&path, |output| {
            output.write_all(bytes)?;
            Ok(())
        })?;
        Ok(path)
    }

    /// Import a local asset using its filesystem path.
    pub fn import_asset(
        &self,
        revision: u64,
        format: AssetFormat,
        path: &Path,
        options: Option<Value>,
        preview: bool,
    ) -> Result<Value> {
        self.import(revision, preview, "path", |board| {
            format.prepare(path, options, board)
        })
    }

    /// Run the explicitly supplied local simulator with the selected native analysis.
    pub fn run_local_simulation(
        &self,
        revision: u64,
        request: Value,
        executable: &Path,
    ) -> Result<Value> {
        let project = read_snapshot(&self.project)?;
        let request: crate::sim_validation::RunRequest = serde_json::from_value(request)?;
        let mut report =
            crate::sim_validation::run(project.board(revision)?, revision, &request, executable)?;
        if report["started"] == true {
            report["receipt"] = json!({"schema_version":1,"source":project.snapshot_identity(revision)?,
                "request":request,"input_identity":crate::sim_validation::run_input_identity(&report)?,
                "outcome":report["outcome"],"exit_status":report["exit_status"]});
        }
        Ok(report)
    }

    /// Render into a sibling staging directory and publish the files as a group.
    pub fn inspect_to_file(&self, revision: u64, path: &Path) -> Result<Value> {
        let destination = self.project_copy_destination(path)?;
        let project = read_snapshot(&self.project)?;
        let count = export::report(project.board(revision)?, revision, &destination)?;
        Ok(
            json!({"revision":revision,"ok":count == 0,"issue_count":count,
            "report":crate::native_path::encode(&destination)}),
        )
    }

    pub fn plan_svg_exports(&self, revision: u64, formats: &[&str]) -> Result<Value> {
        use std::collections::BTreeSet;
        if formats.is_empty() {
            return Err("supply at least one SVG export format".into());
        }
        let mut selected = BTreeSet::new();
        let mut members = Vec::with_capacity(formats.len());
        for &format in formats {
            if !selected.insert(format) {
                return Err(format!("duplicate export format {format}").into());
            }
            let name = match format {
                "svg" => board_svg_filename(revision, "", "", ""),
                "schematic" => schematic_svg_filename(revision),
                _ => return Err(format!("unknown SVG export format {format}").into()),
            };
            members.push(json!({"role":format,"filename":name}));
        }
        read_snapshot(&self.project)?.board(revision)?;
        Ok(json!({"revision":revision,"members":members}))
    }

    pub fn publish_export(&self, mut input: Value, directory: &Path) -> Result<Value> {
        let replace = input
            .as_object_mut()
            .and_then(|fields| fields.remove("replace_publication"))
            .map(args::<bool>)
            .transpose()?
            .unwrap_or(false);
        let members = input
            .as_object_mut()
            .and_then(|fields| fields.remove("publication_members"))
            .map(args::<Vec<String>>)
            .transpose()?
            .unwrap_or_default();
        let destination = self.publication_destination(directory)?;
        let fabrication = input["format"] == "fab";
        let assembly_archive = input
            .as_object_mut()
            .and_then(|fields| fields.remove("assembly_archive"))
            .map(args::<PathBuf>)
            .transpose()?;
        let assembly = if let Some(path) = assembly_archive {
            if !fabrication
                || input.as_object().is_none_or(|fields| {
                    fields
                        .keys()
                        .any(|key| !matches!(key.as_str(), "format" | "revision"))
                })
            {
                return Err(
                    "assembly_archive requires only fabrication format and explicit revision"
                        .into(),
                );
            }
            let revision = input["revision"]
                .as_u64()
                .ok_or("assembly_archive requires an explicit revision")?;
            let snapshot = read_snapshot(&self.project)?;
            let board_sha256 = crate::project::snapshot_digest(snapshot.board(revision)?)?;
            let archive = crate::fab::assurance::read_archive_bytes(&path)?;
            crate::fab::assurance::verify_assembly_sources(&archive, revision, &board_sha256)?;
            Some((revision, board_sha256, archive))
        } else {
            None
        };
        let mut output =
            crate::workspace::publication::publish(&destination, &members, replace, |stage| {
                if let Some((revision, board_sha256, archive)) = assembly {
                    let output = stage.join(format!("board-r{revision}-fab.zip"));
                    std::fs::write(&output, archive)?;
                    return Ok(
                        json!({"revision":revision,"zip":crate::native_path::encode(&output),
                        "publication_board_sha256":board_sha256}),
                    );
                }
                let mut engine = self.clone();
                engine.artifacts = stage.to_owned();
                let mut output = engine.call("export", input)?;
                if let Some(revision) = output["revision"].as_u64()
                    && let Ok(snapshot) = read_snapshot(&engine.project)
                    && let Ok(board) = snapshot.board(revision)
                {
                    output["publication_board_sha256"] =
                        json!(crate::project::snapshot_digest(board)?);
                }
                Ok(output)
            })?;
        if fabrication && let Some(archive) = output.get("zip") {
            output["fabrication_publication"] = json!({
                "status":"published",
                "archive":archive,
                "success_receipt":output["publication_manifest"]
            });
        }
        Ok(output)
    }

    fn publication_destination(&self, directory: &Path) -> Result<PathBuf> {
        let destination = resolve_destination(&std::path::absolute(directory)?)?;
        let publication_lock =
            resolve_destination(&crate::workspace::publication::lock_path(&destination)?)?;
        let journal =
            resolve_destination(&crate::workspace::publication::journal_path(&destination)?)?;
        let mut reserved = file_and_lock(&self.project)?.to_vec();
        reserved.push(resolve_suffix(&self.project, ".pending")?);
        for catalog in &self.catalogs {
            reserved.extend(file_and_lock(catalog)?);
        }
        if reserved.iter().any(|path| {
            overlaps(path, &destination)
                || overlaps(path, &publication_lock)
                || overlaps(path, &journal)
        }) {
            return Err(
                "Publication destination overlaps the project or a configured catalog".into(),
            );
        }
        Ok(destination)
    }

    fn project_copy_destination(&self, path: &Path) -> Result<PathBuf> {
        let destination = resolve_destination(&std::path::absolute(path)?)?;
        if file_and_lock(&self.project)?
            .iter()
            .any(|path| overlaps(path, &destination))
            || overlaps(&resolve_suffix(&self.project, ".pending")?, &destination)
        {
            return Err("Project copy overlaps the active project".into());
        }
        self.check_catalog_output(&destination)?;
        Ok(destination)
    }

    pub fn compare_history_bundles(&self, other: &Path) -> Result<Value> {
        read_history_bundle(&self.project)?.compare_archived_history(&read_history_bundle(other)?)
    }

    pub fn rotate_project_backup(&self, path: &Path) -> Result<Value> {
        let destination = self.project_copy_destination(path)?;
        let source = read_snapshot(&self.project)?;
        crate::project::backup::rotate_bundle(&destination, &source)?;
        Ok(json!({"revision":source.head(),"backup":crate::native_path::encode(&destination)}))
    }

    pub fn write_history_bundle(&self, path: &Path) -> Result<Value> {
        let destination = self.project_copy_destination(path)?;
        let source = read_snapshot(&self.project)?;
        let mut member_sizes = None;
        crate::project::publish_fresh(&destination, |output| {
            member_sizes = Some(crate::project::backup::write_history_archive(
                output, &source,
            )?);
            Ok(())
        })?;
        Ok(json!({
            "revision": source.head(),
            "archive": crate::native_path::encode(&destination),
            "member_sizes": member_sizes.expect("published history archive has member sizes"),
        }))
    }

    pub fn convert_project_minimum(&self, path: &Path) -> Result<Value> {
        let destination = self.project_copy_destination(path)?;
        read_snapshot(&self.project)?.save_minimum_copy(&destination)
    }

    pub fn deduplicate_project(&self, path: &Path) -> Result<Value> {
        let destination = self.project_copy_destination(path)?;
        let source = read_snapshot(&self.project)?;
        let revision = source.head();
        source.save_deduplicated_copy(&destination)?;
        Ok(json!({"revision":revision,"native":crate::native_path::encode(&destination)}))
    }

    pub fn verify_fabrication_archive(path: &Path) -> Result<Value> {
        crate::fab::assurance::verify_archive(path)
    }

    pub fn verify_publication(directory: &Path) -> Result<Value> {
        Ok(serde_json::to_value(
            crate::workspace::publication::verify_manifest(directory)?,
        )?)
    }

    pub fn restore_publication(&self, source: &Path, destination: &Path) -> Result<Value> {
        crate::workspace::publication::restore(source, &self.publication_destination(destination)?)
    }

    pub fn call(&self, name: &str, input: Value) -> Result<Value> {
        match name {
            "viewer" => crate::viewer::call(self, args(input)?),
            "project/open" => self.open_selected_project(input),
            "library" => self.library(args(input)?),
            "find" => {
                if input.get("query").is_some() && input.get("queries").is_some() {
                    let mut error = CallError::new(
                        tool_codes::INVALID_ARGUMENTS,
                        "Supply only one of query and queries.",
                    )
                    .at("queries");
                    error.path = Some("/queries".into());
                    error.paths = vec!["/query".into(), "/queries".into()];
                    return Err(error.into());
                }
                let catalogs = self.open_catalogs()?;
                if input.get("queries").is_some() {
                    let batch: parts::Batch = args(input)?;
                    with_project(&self.project, false, |p| {
                        batch.search(p.board(p.head())?, &catalogs)
                    })
                } else {
                    let Find { query } = args(input)?;
                    with_project(&self.project, false, |p| {
                        let board = p.board(p.head())?;
                        if catalogs.is_empty() && board.library.is_empty() {
                            Ok(json!({"parts": parts::find(board, &query)}))
                        } else {
                            parts::Batch::legacy(board, &catalogs, query)
                        }
                    })
                }
            }
            "apply" => {
                let placement_request = input.get("auto_place").cloned().unwrap_or(Value::Null);
                let Apply {
                    revision,
                    edits,
                    route,
                    dry_run,
                    auto_place,
                    fingerprint,
                } = args(input).map_err(|cause| {
                    let mut error =
                        CallError::new(tool_codes::INVALID_ARGUMENTS, &cause).at("arguments");
                    error.details = cause
                        .downcast_ref::<serde_json::Error>()
                        .and_then(crate::mcp::diagnostics::details);
                    error
                })?;
                let revision = revision.as_u64().ok_or_else(|| {
                    CallError::new(
                        tool_codes::INVALID_ARGUMENTS,
                        "Expected a nonnegative integer.",
                    )
                    .at("revision")
                })?;
                if let Some(changes) = edits.as_array()
                    && changes.len() > MAX_BATCH_EDITS
                {
                    return Err(CallError::new(
                        tool_codes::INVALID_BATCH,
                        format!("Edit batch exceeds {MAX_BATCH_EDITS} operations"),
                    )
                    .at("edits")
                    .into());
                }
                if auto_place.is_some() && (edits != json!([]) || !route.is_null()) {
                    return Err(CallError::new(
                        tool_codes::INVALID_ARGUMENTS,
                        "auto_place cannot be combined with manual edits or routing.",
                    )
                    .at("auto_place")
                    .into());
                }
                let auto_place = auto_place.map(AutoPlaceInput::options);
                if let Some(options) = &auto_place {
                    options.resolve()?;
                }
                if let Some(command) = route.as_str() {
                    router::Options::parse(command).map_err(|error| {
                        CallError::new(tool_codes::INVALID_ROUTE, error)
                            .at("route")
                            .at_revision(revision)
                    })?;
                }
                if dry_run {
                    self.dry_run(revision, edits, route, auto_place, placement_request)
                } else {
                    self.apply(
                        revision,
                        edits,
                        route,
                        auto_place,
                        fingerprint.map(|expected| (expected, placement_request)),
                    )
                }
            }
            "import" => match args(input)? {
                Import::Native(NativeImport {
                    revision,
                    footprint,
                    preview,
                }) => self.import(revision, preview, "footprint", |_| {
                    args(footprint).and_then(crate::import::Plan::native)
                }),
                Import::Asset(AssetImport {
                    revision,
                    format,
                    path,
                    options,
                    preview,
                    evidence,
                }) => {
                    if evidence {
                        match (preview, &format) {
                            (true, AssetFormat::KicadPcb) => {
                                self.import_board_evidence(revision, &path, options)
                            }
                            (true, AssetFormat::Kicad) => {
                                self.import_footprint_evidence(revision, &path, options)
                            }
                            _ => Err("import evidence requires a KiCad asset preview".into()),
                        }
                    } else {
                        self.import_asset(revision, format, &path, options, preview)
                    }
                }
            },
            "inspect" => {
                let mut input = input;
                if let Some(relative) = input
                    .as_object_mut()
                    .and_then(|fields| fields.remove("relative_reports"))
                    && args::<bool>(relative)?
                {
                    let mut result = self.call("inspect", input)?;
                    if let Some(reference) =
                        crate::workspace::report_reference(&self.project, &result["report"])?
                    {
                        result["report_ref"] = reference;
                    }
                    return Ok(result);
                }
                if input["view"] == "batch" {
                    return self.inspect_batch(args(input)?);
                }
                if input["view"] == "net_membership" {
                    return self.inspect_net_membership(args(input)?);
                }
                if input["view"] == "schema_change_summary" {
                    return crate::mcp::capability_diff::schema_change_summary(input);
                }
                if input["view"] == "capability_diff" {
                    return crate::mcp::capability_diff::inspect(input);
                }
                if matches!(input["view"].as_str(), Some("components" | "drc_findings")) {
                    return self.inspect_page(args(input)?);
                }
                let replay_request = (input["layout_review_evidence"] == true
                    || input["footprint_upgrade_evidence"] == true
                    || input["footprint_review_evidence"] == true
                    || input["interchange_capabilities"]["evidence"] == true
                    || input["interchange_local_geometry"]["evidence"] == true
                    || input["connector_sweep"]["evidence"] == true
                    || input["fastener_access"]["evidence"] == true
                    || input["service_removal"]["evidence"] == true
                    || input["datum_trace"]["evidence"] == true
                    || input["directional_clearance"]["evidence"] == true
                    || input["cable_access"]["evidence"] == true
                    || input["enclosure_review"]["evidence"] == true
                    || input["simulator_capabilities"]["evidence"] == true
                    || input["spice_directives"]["evidence"] == true
                    || input["simulator_capture"]["evidence"] == true
                    || input["simulation_input_identity"]["evidence"] == true
                    || input["simulator_receipt"]["evidence"] == true
                    || input["simulation_waveform"]["evidence"] == true
                    || input["simulation_tolerance"]["evidence"] == true
                    || input["pin_remap_evidence"] == true
                    || input["rules_evidence"] == true
                    || input["fabrication_evidence"] == true
                    || input["instruction_evidence"] == true
                    || input["assembly_variant_evidence"] == true
                    || input["pour_evidence"] == true
                    || input["route_evidence"] == true)
                    .then(|| input.clone());
                let Selected {
                    revision,
                    fabrication_evidence,
                    fabrication_comparison_evidence,
                    verify_fabrication_publication,
                    frame_attestation,
                    fabrication_review_receipt,
                    other_bundle,
                    bundle,
                    panel,
                    placement_trials,
                    view,
                    signoff_checks,
                    alternative_profile,
                    stackup_against,
                    plane_continuity,
                    variant,
                    sheet,
                    harness,
                    topic,
                    net,
                    minimum_region_area_um2,
                    drc_gate,
                    drc_dependencies,
                    clearance_witness,
                    rule_point,
                    rule_layer,
                    rule_class,
                    rule_net,
                    rule_trace,
                    rule_via,
                    instruction_evidence,
                    assembly_variant_evidence,
                    gerber_replay,
                    neck_width_pour,
                    router_grid,
                    opening_width_um,
                    ownership,
                    priority_swap,
                    pour_evidence,
                    route_evidence,
                    route_via_candidates,
                    route_transcript,
                    route_checkpoint,
                    route_completion,
                    route_waypoint,
                    route_rip_up,
                    route_escape,
                    route_shove,
                    track_point,
                    pair_tuning,
                    group_transform,
                    layout_baseline,
                    measured_layout,
                    preview_route_endpoints,
                    rules_evidence,
                    layout_review_evidence,
                    placement_limits,
                    movement,
                    against,
                    copper_diff,
                    silk_diff,
                    schematic_diff,
                    preview_symbol_role,
                    mating_connector_preview,
                    footprint_upgrade_preview,
                    footprint_review_profile,
                    interchange_capabilities,
                    interchange_local_geometry,
                    interchange_board_import,
                    connector_sweep,
                    service_removal,
                    datum_trace,
                    directional_clearance,
                    enclosure_review,
                    simulator_capabilities,
                    spice_directives,
                    simulator_capture,
                    simulation_input_identity,
                    simulator_receipt,
                    simulation_waveform,
                    simulation_tolerance,
                    calibration_profile,
                    genealogy_reel_edges,
                    service_case_link,
                    reliability_cohort_selection,
                    offline_manifest,
                    accessible_review,
                    scale_object_reads,
                    source_links,
                    enclosure_fit,
                    scale_history_replay,
                    offline_note_merge,
                    offline_portable_links,
                    reliability_stratified_comparison,
                    reliability_confidence_bound,
                    reliability_rate_estimate,
                    reliability_exposure_intervals,
                    service_review_decision,
                    service_disposition_review,
                    service_evidence_freshness,
                    service_symptom_review,
                    procurement_demand,
                    procurement_pack_plan,
                    procurement_bid_ranking,
                    procurement_lead_time,
                    procurement_stock,
                    genealogy_release_evidence,
                    genealogy_hold_timeline,
                    genealogy_hold_scope,
                    genealogy_placement_history,
                    measurement_batch,
                    measurement_keys,
                    measurement_readings,
                    calibration_applicability,
                    calibration_channel_mapping,
                    calibration_uncertainty,
                    calibration_reference,
                    fastener_access,
                    cable_access,
                    interchange_netlist_crosscheck,
                    footprint_review_evidence,
                    footprint_upgrade_evidence,
                    footprint_paint_comparison,
                    pin_remap_preview,
                    pin_remap_evidence,
                    footprint_drawing,
                    trial_route,
                    search_nodes,
                    max_placements,
                    sides,
                    rotations,
                } = args(input)?;
                if matches!(view, Some(InspectView::Signoff)) {
                    let checks =
                        signoff_checks.ok_or("signoff inspection requires signoff_checks")?;
                    let report_text = crate::fab::signoff::render_go_through_checklist(&checks);
                    let path = self.output_path("signoff-checklist.md")?;
                    std::fs::write(&path, &report_text)?;
                    return Ok(json!({
                        "checklist": report_text,
                        "report": crate::native_path::encode(&path),
                        "accepted": checks.iter().filter(|check| check.status == crate::fab::signoff::DecisionStatus::Accepted).count(),
                        "outstanding": checks.iter().filter(|check| check.status != crate::fab::signoff::DecisionStatus::Accepted).count(),
                    }));
                }
                if matches!(view, Some(InspectView::FabricationBundle)) {
                    if frame_attestation.is_some() && (revision.is_none() || other_bundle.is_some())
                    {
                        return Err("frame attestation requires one fabrication bundle and a native project revision".into());
                    }
                    if fabrication_review_receipt.is_some()
                        && (revision.is_none() || other_bundle.is_some())
                    {
                        return Err("fabrication review receipt requires one bundle and a source project revision".into());
                    }
                    if fabrication_evidence && (revision.is_none() || other_bundle.is_some()) {
                        return Err("fabrication evidence requires one archive and a native project revision".into());
                    }
                    let path = bundle
                        .as_deref()
                        .ok_or("fabrication bundle inspection requires a ZIP path")?;
                    let receipt = if verify_fabrication_publication {
                        if other_bundle.is_some() {
                            return Err(
                                "publication verification requires one fabrication archive".into(),
                            );
                        }
                        Some(crate::workspace::publication::inspect_member(path)?)
                    } else {
                        None
                    };
                    if fabrication_comparison_evidence && other_bundle.is_none() {
                        return Err("fabrication comparison evidence requires two archives".into());
                    }
                    if let Some(other) = other_bundle.as_deref() {
                        if revision.is_some() {
                            return Err("compare a fabrication bundle to another bundle or a project revision".into());
                        }
                        if fabrication_comparison_evidence {
                            let left = crate::fab::assurance::read_archive_bytes(path)?;
                            let right = crate::fab::assurance::read_archive_bytes(other)?;
                            let mut report =
                                crate::fab::assurance::compare_bundle_bytes(&left, &right)?;
                            report["fabrication_comparison_evidence"] =
                                self.publish_fabrication_comparison_evidence(left, right, &report)?;
                            return Ok(report);
                        }
                        return crate::fab::assurance::compare_bundles(path, other);
                    }
                    if let Some(revision) = revision {
                        return with_project(&self.project, false, |project| {
                            let snapshot = crate::fab::Snapshot::select(project, Some(revision))?;
                            if fabrication_evidence {
                                let request = replay_request
                                    .ok_or("fabrication evidence request was not retained")?;
                                let bytes = crate::fab::assurance::read_archive_bytes(path)?;
                                let mut result = crate::fab::assurance::inspect_bytes_against(
                                    &bytes,
                                    snapshot,
                                    frame_attestation,
                                    fabrication_review_receipt,
                                )?;
                                if let Some(receipt) = receipt {
                                    result["fabrication_publication"] = receipt;
                                }
                                result["fabrication_evidence"] = self
                                    .publish_fabrication_evidence(
                                        project, revision, request, &result, bytes, path,
                                    )?;
                                Ok(result)
                            } else {
                                let mut result = crate::fab::assurance::inspect_against(
                                    path,
                                    snapshot,
                                    frame_attestation,
                                    fabrication_review_receipt,
                                )?;
                                if let Some(receipt) = receipt {
                                    result["fabrication_publication"] = receipt;
                                }
                                Ok(result)
                            }
                        });
                    }
                    let mut result = crate::fab::assurance::inspect(path)?;
                    if let Some(receipt) = receipt {
                        result["fabrication_publication"] = receipt;
                    }
                    return Ok(result);
                }
                if bundle.is_some()
                    || other_bundle.is_some()
                    || frame_attestation.is_some()
                    || fabrication_review_receipt.is_some()
                    || fabrication_evidence
                    || verify_fabrication_publication
                    || fabrication_comparison_evidence
                {
                    return Err("bundle path requires fabrication_bundle inspection".into());
                }
                if panel.is_some() && !matches!(view, Some(InspectView::Panel)) {
                    return Err("panel options require panel inspection".into());
                }
                if variant.is_some()
                    && !matches!(
                        view,
                        Some(
                            InspectView::Stencil
                                | InspectView::Assembly
                                | InspectView::Mechanical
                                | InspectView::FootprintUpgrade
                        )
                    )
                    && !(harness.is_some() && matches!(view, Some(InspectView::SheetTemplates)))
                {
                    return Err(
                        "the variant selector requires stencil or assembly inspection".into(),
                    );
                }
                if rules_evidence && (!matches!(view, Some(InspectView::Rules)) || topic.is_some())
                {
                    return Err("rules_evidence requires rules inspection".into());
                }
                if layout_review_evidence
                    && (movement.is_none()
                        || !matches!(view, Some(InspectView::Placement))
                        || topic.is_some())
                {
                    return Err(
                        "layout_review_evidence requires a placement preview with movement".into(),
                    );
                }
                if let Some(topic) = topic {
                    if revision.is_some()
                        || view.is_some()
                        || sheet.is_some()
                        || net.is_some()
                        || minimum_region_area_um2.is_some()
                        || gerber_replay.is_some()
                        || neck_width_pour.is_some()
                        || opening_width_um.is_some()
                        || ownership.is_some()
                        || priority_swap.is_some()
                        || track_point.is_some()
                        || pair_tuning.is_some()
                        || movement.is_some()
                        || against.is_some()
                        || copper_diff.is_some()
                        || silk_diff.is_some()
                        || schematic_diff
                        || trial_route
                        || search_nodes.is_some()
                        || max_placements.is_some()
                        || sides.is_some()
                        || rotations.is_some()
                    {
                        return Err("topic must be used on its own".into());
                    }
                    if topic == "capabilities" {
                        return Ok(crate::mcp::capabilities(self));
                    }
                    return crate::mcp::help(&topic);
                }
                if (net.is_some()
                    && !matches!(view, Some(InspectView::Ratsnest | InspectView::Copper)))
                    || ((minimum_region_area_um2.is_some()
                        || gerber_replay.is_some()
                        || neck_width_pour.is_some()
                        || opening_width_um.is_some()
                        || ownership.is_some()
                        || priority_swap.is_some())
                        && !matches!(view, Some(InspectView::Pour)))
                    || (stackup_against.is_some() && !matches!(view, Some(InspectView::Stackup)))
                    || (plane_continuity.is_some()
                        && !matches!(view, Some(InspectView::PlaneContinuity)))
                    || (assembly_variant_evidence
                        && (!matches!(view, Some(InspectView::Assembly)) || variant.is_none()))
                    || (instruction_evidence
                        && !matches!(view, Some(InspectView::FabricationInstructions)))
                    || (pour_evidence && !matches!(view, Some(InspectView::Pour)))
                    || (route_evidence
                        && !matches!(
                            view,
                            Some(
                                InspectView::RouteShove
                                    | InspectView::RouteViaCandidates
                                    | InspectView::RouteEscape
                                    | InspectView::RouteRipUp
                                    | InspectView::RouteWaypoint
                                    | InspectView::RouteCompletion
                                    | InspectView::RouteCheckpoint
                                    | InspectView::RouteTranscript
                            )
                        ))
                    || (route_via_candidates.is_some()
                        && !matches!(view, Some(InspectView::RouteViaCandidates)))
                    || (route_transcript.is_some()
                        && !matches!(view, Some(InspectView::RouteTranscript)))
                    || (route_checkpoint.is_some()
                        && !matches!(view, Some(InspectView::RouteCheckpoint)))
                    || (route_completion.is_some()
                        && !matches!(view, Some(InspectView::RouteCompletion)))
                    || (route_waypoint.is_some()
                        && !matches!(view, Some(InspectView::RouteWaypoint)))
                    || (route_rip_up.is_some() && !matches!(view, Some(InspectView::RouteRipUp)))
                    || (route_escape.is_some() && !matches!(view, Some(InspectView::RouteEscape)))
                    || (route_shove.is_some() && !matches!(view, Some(InspectView::RouteShove)))
                    || (track_point.is_some()
                        && !matches!(
                            view,
                            Some(
                                InspectView::RouteNeighbors
                                    | InspectView::RoutePick
                                    | InspectView::RouteChain
                            )
                        ))
                    || (pair_tuning.is_some() && !matches!(view, Some(InspectView::PairTuning)))
                    || (group_transform.is_some()
                        && !matches!(view, Some(InspectView::GroupTransform)))
                    || (placement_limits.is_some()
                        && (movement.is_none() || !matches!(view, Some(InspectView::Placement))))
                    || (measured_layout.is_some()
                        && !matches!(view, Some(InspectView::MeasuredLayout)))
                    || (preview_route_endpoints
                        && (movement.is_none() || !matches!(view, Some(InspectView::Placement))))
                    || (layout_baseline.is_some()
                        && !matches!(view, Some(InspectView::LayoutBaseline)))
                    || (movement.is_some() && !matches!(view, Some(InspectView::Placement)))
                    || (against.is_some()
                        && !matches!(
                            view,
                            Some(
                                InspectView::Compare
                                    | InspectView::Rules
                                    | InspectView::RouteTranscript
                                    | InspectView::Pour
                            )
                        ))
                    || (clearance_witness.is_some() && !matches!(view, Some(InspectView::Rules)))
                    || (drc_dependencies.is_some() && !matches!(view, Some(InspectView::Rules)))
                    || (drc_gate.is_some() && !matches!(view, Some(InspectView::Rules)))
                    || (router_grid.is_some() && !matches!(view, Some(InspectView::Rules)))
                    || ((copper_diff.is_some() || silk_diff.is_some() || schematic_diff)
                        && !matches!(view, Some(InspectView::Compare)))
                    || ((trial_route || search_nodes.is_some())
                        && !matches!(view, Some(InspectView::Compare))
                        && movement.is_none())
                    || (search_nodes.is_some() && !trial_route)
                    || ((max_placements.is_some() || sides.is_some() || rotations.is_some())
                        && !matches!(view, Some(InspectView::AutoPlace)))
                    || (preview_symbol_role.is_some() && !matches!(view, Some(InspectView::Erc)))
                    || (mating_connector_preview.is_some()
                        && !matches!(view, Some(InspectView::SheetTemplates)))
                    || (footprint_review_evidence && footprint_review_profile.is_none())
                    || (interchange_netlist_crosscheck.is_some()
                        && !matches!(view, Some(InspectView::InterchangeNetlistCrosscheck)))
                    || ((connector_sweep.is_some()
                        || fastener_access.is_some()
                        || cable_access.is_some())
                        && !matches!(view, Some(InspectView::Mechanical)))
                    || (service_removal.is_some()
                        && !matches!(view, Some(InspectView::ServiceRemoval)))
                    || (datum_trace.is_some() && !matches!(view, Some(InspectView::DatumTrace)))
                    || (directional_clearance.is_some()
                        && !matches!(view, Some(InspectView::DirectionalClearance)))
                    || (enclosure_review.is_some()
                        && !matches!(view, Some(InspectView::EnclosureReview)))
                    || (simulator_capabilities.is_some()
                        && !matches!(view, Some(InspectView::SimulatorCapabilities)))
                    || (spice_directives.is_some()
                        && !matches!(view, Some(InspectView::SpiceDirectives)))
                    || (simulator_capture.is_some()
                        && !matches!(view, Some(InspectView::SimulatorCapture)))
                    || (simulation_input_identity.is_some()
                        && !matches!(view, Some(InspectView::SimulationInputIdentity)))
                    || (simulator_receipt.is_some()
                        && !matches!(view, Some(InspectView::SimulatorReceipt)))
                    || (simulation_waveform.is_some()
                        && !matches!(view, Some(InspectView::SimulationWaveform)))
                    || (calibration_reference.is_some()
                        && !matches!(view, Some(InspectView::CalibrationReference)))
                    || (calibration_uncertainty.is_some()
                        && !matches!(view, Some(InspectView::CalibrationUncertainty)))
                    || (calibration_channel_mapping.is_some()
                        && !matches!(view, Some(InspectView::CalibrationChannelMapping)))
                    || (calibration_applicability.is_some()
                        && !matches!(view, Some(InspectView::CalibrationApplicability)))
                    || (measurement_readings.is_some()
                        && !matches!(view, Some(InspectView::MeasurementReadings)))
                    || (measurement_keys.is_some()
                        && !matches!(view, Some(InspectView::MeasurementKeys)))
                    || (measurement_batch.is_some()
                        && !matches!(view, Some(InspectView::MeasurementBatch)))
                    || (genealogy_placement_history.is_some()
                        && !matches!(view, Some(InspectView::GenealogyPlacementHistory)))
                    || (genealogy_hold_scope.is_some()
                        && !matches!(view, Some(InspectView::GenealogyHoldScope)))
                    || (genealogy_hold_timeline.is_some()
                        && !matches!(view, Some(InspectView::GenealogyHoldTimeline)))
                    || (genealogy_release_evidence.is_some()
                        && !matches!(view, Some(InspectView::GenealogyReleaseEvidence)))
                    || (procurement_stock.is_some()
                        && !matches!(view, Some(InspectView::ProcurementStock)))
                    || (procurement_lead_time.is_some()
                        && !matches!(view, Some(InspectView::ProcurementLeadTime)))
                    || (procurement_bid_ranking.is_some()
                        && !matches!(view, Some(InspectView::ProcurementBidRanking)))
                    || (procurement_pack_plan.is_some()
                        && !matches!(view, Some(InspectView::ProcurementPackPlan)))
                    || (procurement_demand.is_some()
                        && !matches!(view, Some(InspectView::ProcurementDemand)))
                    || (service_symptom_review.is_some()
                        && !matches!(view, Some(InspectView::ServiceSymptomReview)))
                    || (service_evidence_freshness.is_some()
                        && !matches!(view, Some(InspectView::ServiceEvidenceFreshness)))
                    || (service_disposition_review.is_some()
                        && !matches!(view, Some(InspectView::ServiceDispositionReview)))
                    || (service_review_decision.is_some()
                        && !matches!(view, Some(InspectView::ServiceReviewDecision)))
                    || (reliability_exposure_intervals.is_some()
                        && !matches!(view, Some(InspectView::ReliabilityExposureIntervals)))
                    || (reliability_rate_estimate.is_some()
                        && !matches!(view, Some(InspectView::ReliabilityRateEstimate)))
                    || (reliability_confidence_bound.is_some()
                        && !matches!(view, Some(InspectView::ReliabilityConfidenceBound)))
                    || (reliability_stratified_comparison.is_some()
                        && !matches!(view, Some(InspectView::ReliabilityStratifiedComparison)))
                    || (offline_portable_links.is_some()
                        && !matches!(view, Some(InspectView::OfflinePortableLinks)))
                    || (offline_note_merge.is_some()
                        && !matches!(view, Some(InspectView::OfflineNoteMerge)))
                    || (scale_history_replay.is_some()
                        && !matches!(view, Some(InspectView::ScaleHistoryReplay)))
                    || (enclosure_fit.is_some() && !matches!(view, Some(InspectView::EnclosureFit)))
                    || (source_links.is_some() && !matches!(view, Some(InspectView::SourceLinks)))
                    || (scale_object_reads.is_some()
                        && !matches!(view, Some(InspectView::ScaleObjectReads)))
                    || (accessible_review.is_some()
                        && !matches!(view, Some(InspectView::AccessibleReview)))
                    || (offline_manifest.is_some()
                        && !matches!(view, Some(InspectView::OfflineManifest)))
                    || (reliability_cohort_selection.is_some()
                        && !matches!(view, Some(InspectView::ReliabilityCohortSelection)))
                    || (service_case_link.is_some()
                        && !matches!(view, Some(InspectView::ServiceCaseLink)))
                    || (genealogy_reel_edges.is_some()
                        && !matches!(view, Some(InspectView::GenealogyReelEdges)))
                    || (calibration_profile.is_some()
                        && !matches!(view, Some(InspectView::CalibrationProfile)))
                    || (simulation_tolerance.is_some()
                        && !matches!(view, Some(InspectView::SimulationTolerance)))
                    || (interchange_board_import.is_some()
                        && !matches!(view, Some(InspectView::InterchangeBoardImport)))
                    || (interchange_local_geometry.is_some()
                        && !matches!(view, Some(InspectView::InterchangeLocalGeometry)))
                    || (interchange_capabilities.is_some()
                        && !matches!(view, Some(InspectView::InterchangeCapabilities)))
                    || (footprint_review_profile.is_some()
                        && !matches!(view, Some(InspectView::FootprintReview)))
                    || (footprint_upgrade_evidence && footprint_upgrade_preview.is_none())
                    || (footprint_upgrade_preview.is_some()
                        && !matches!(view, Some(InspectView::FootprintUpgrade)))
                    || (footprint_paint_comparison.is_some()
                        && !matches!(view, Some(InspectView::FootprintPaintCompare)))
                    || (pin_remap_evidence && pin_remap_preview.is_none())
                    || (pin_remap_preview.is_some() && !matches!(view, Some(InspectView::PinRemap)))
                    || (footprint_drawing.is_some()
                        && !matches!(view, Some(InspectView::FootprintDrawing)))
                    || (sheet.is_some()
                        && !matches!(
                            view,
                            Some(
                                InspectView::Schematic
                                    | InspectView::Erc
                                    | InspectView::SheetTemplates
                            )
                        ))
                {
                    return Err("option is incompatible with the selected inspect view".into());
                }
                let trial = if trial_route {
                    Some(match search_nodes {
                        Some(nodes) => {
                            router::Options::parse(&format!("--search-nodes {nodes}"))?.1
                        }
                        None => router::Options::default(),
                    })
                } else {
                    None
                };
                with_project(&self.project, false, |project| {
                    let revision = revision.unwrap_or_else(|| project.head());
                    let board = project.board(revision)?;
                    if let Some(preview) = preview_symbol_role {
                        let detail = crate::schematic::preview_symbol_role(
                            board,
                            &preview.reference,
                            &preview.pin,
                            preview.role,
                        )?;
                        return Ok(json!({"revision":revision,"symbol_role_preview":detail}));
                    }
                    if let Some(preview) = mating_connector_preview {
                        let detail = crate::schematic::preview_mating_connector_map(
                            board,
                            &preview.source_instance,
                            &preview.destination_instance,
                            &preview.required_contacts,
                        )?;
                        return Ok(json!({"revision":revision,"mating_connector_preview":detail}));
                    }
                    if let Some(preview) = footprint_upgrade_preview {
                        let mut report = preview_footprint_upgrade(
                            board,
                            revision,
                            &preview,
                            variant.as_deref(),
                        )?;
                        if footprint_upgrade_evidence {
                            let request = replay_request
                                .ok_or("upgrade evidence request was not retained")?;
                            report["footprint_upgrade_evidence"] = self.publish_review_evidence(
                                "footprint-upgrade",
                                project,
                                revision,
                                request,
                                serde_json::to_string_pretty(&report)?,
                            )?;
                        }
                        return Ok(report);
                    }
                    if let Some(comparison) = footprint_paint_comparison {
                        return compare_footprint_paint(board, revision, &comparison);
                    }
                    if let Some(preview) = pin_remap_preview {
                        let mut report = preview_pin_remap(board, revision, &preview)?;
                        if pin_remap_evidence {
                            let request = replay_request
                                .ok_or("pin-remap evidence request was not retained")?;
                            report["pin_remap_evidence"] = self.publish_review_evidence(
                                "pin-remap",
                                project,
                                revision,
                                request,
                                serde_json::to_string_pretty(&report)?,
                            )?;
                        }
                        return Ok(report);
                    }
                    if let Some(drawing) = footprint_drawing {
                        return render_footprint_drawing(board, revision, &drawing);
                    }
                    if matches!(view, Some(InspectView::FootprintUpgrade)) {
                        return Err(
                            "footprint_upgrade inspection requires footprint_upgrade_preview"
                                .into(),
                        );
                    }
                    if matches!(view, Some(InspectView::FootprintPaintCompare)) {
                        return Err("footprint_paint_compare inspection requires footprint_paint_comparison".into());
                    }
                    if matches!(view, Some(InspectView::PinRemap)) {
                        return Err("pin_remap inspection requires pin_remap_preview".into());
                    }
                    if matches!(view, Some(InspectView::FootprintDrawing)) {
                        return Err(
                            "footprint_drawing inspection requires footprint_drawing".into()
                        );
                    }
                    let view = match view {
                        Some(InspectView::Schematic) => Some("schematic"),
                        Some(InspectView::ElectricalContractMigration) => {
                            return project.electrical_contract_migration_preview(revision);
                        }
                        Some(InspectView::ElectricalContracts) => {
                            let mut report = project.electrical_contracts_report(revision)?;
                            let mut source_paths = std::collections::BTreeSet::new();
                            if let Some(contracts) = report["contracts"].as_array() {
                                for contract in contracts {
                                    if let Some(rows) = contract["resolved_requirements"].as_array()
                                    {
                                        for row in rows {
                                            if let Some(path) =
                                                row["declaration"]["instance_path"].as_str()
                                            {
                                                source_paths.insert(path.to_owned());
                                            }
                                        }
                                    }
                                }
                            }
                            report["requested_revision"] = json!(revision);
                            report["source_paths"] = json!(source_paths);
                            return Ok(report);
                        }
                        Some(InspectView::Erc) => Some("erc"),
                        Some(InspectView::Silkscreen) => {
                            let path = self.output_path(&format!("silkscreen-r{revision}.json"))?;
                            let markings = crate::silk::report(board, revision, &path)?;
                            return Ok(
                                json!({"revision":revision,"markings":markings,"report":crate::native_path::encode(&path)}),
                            );
                        }
                        Some(InspectView::SheetTemplates) => {
                            let mut detail = crate::schematic::template_report(
                                board,
                                revision,
                                sheet.as_deref(),
                            )?;
                            if let Some(harness_id) = harness.as_deref() {
                                detail = crate::schematic::select_harness_report(
                                    detail,
                                    harness_id,
                                    variant.as_deref(),
                                )?;
                            } else if variant.is_some() {
                                return Err(
                                    "harness variant selection requires a harness id".into()
                                );
                            }
                            let report = self.write_report(
                                "sheet-templates",
                                revision,
                                &serde_json::to_vec_pretty(&detail)?,
                            )?;
                            return Ok(
                                json!({"revision":revision,"report":crate::native_path::encode(&report)}),
                            );
                        }
                        Some(InspectView::Rules) => {
                            let path = self.output_path(&format!("rules-r{revision}.json"))?;
                            let rule_point = rule_point.map(crate::model::point).transpose()?;
                            let baseline = against
                                .map(|baseline_revision| {
                                    Ok::<_, Box<dyn std::error::Error>>((
                                        project.board(baseline_revision)?,
                                        baseline_revision,
                                    ))
                                })
                                .transpose()?;
                            let (mut result, report) = crate::rules::report(
                                board,
                                revision,
                                &path,
                                crate::rules::Probe {
                                    gate: drc_gate,
                                    dependencies: drc_dependencies,
                                    witness: clearance_witness,
                                    point: rule_point,
                                    layer: rule_layer.as_deref(),
                                    class: rule_class.as_deref(),
                                    net: rule_net.as_deref(),
                                    trace: rule_trace.as_deref(),
                                    via: rule_via.as_deref(),
                                    router_grid,
                                },
                                baseline,
                            )?;
                            if let Some(request) = replay_request {
                                result["rules_evidence"] = self.publish_review_evidence(
                                    "rules-review",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(result);
                        }
                        Some(InspectView::Pour) => {
                            let path = self.output_path(&format!("pour-r{revision}.json"))?;
                            let mut result = crate::pour::report(
                                board,
                                revision,
                                &path,
                                crate::pour::ReportOptions {
                                    baseline: against
                                        .map(|base| project.board(base).map(|board| (base, board)))
                                        .transpose()?,
                                    gerber_replay,
                                    neck_width_pour,
                                    minimum_region_area_um2,
                                    opening_width_um,
                                    ownership,
                                    priority_swap,
                                },
                            )?;
                            if let Some(request) = replay_request {
                                result["pour_evidence"] = self.publish_review_evidence(
                                    "pour-review",
                                    project,
                                    revision,
                                    request,
                                    std::fs::read_to_string(&path)?,
                                )?;
                            }
                            return Ok(result);
                        }
                        Some(InspectView::RouteViaCandidates) => {
                            let query = route_via_candidates
                                .as_ref()
                                .ok_or("route_via_candidates requires a via preview request")?;
                            let mut report =
                                json!({"revision":revision,"via_review":query.evaluate(board)?});
                            if let Some(request) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-via",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }

                        Some(InspectView::RouteTranscript) => {
                            let command = route_transcript
                                .as_deref()
                                .ok_or("route_transcript requires a route command")?;
                            let transcript = router::transcript::review(board, command)?;
                            let mut report =
                                json!({"revision":revision,"transcript_review":transcript});
                            if let Some(baseline_revision) = against {
                                let baseline = router::transcript::review(
                                    project.board(baseline_revision)?,
                                    command,
                                )?;
                                report["transcript_comparison"] = router::transcript::compare(
                                    &baseline["transcript"],
                                    &report["transcript_review"]["transcript"],
                                );
                                report["baseline_revision"] = json!(baseline_revision);
                            }
                            if let Some(input) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-transcript",
                                    project,
                                    revision,
                                    input,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteCheckpoint) => {
                            let command = route_checkpoint
                                .as_deref()
                                .ok_or("route_checkpoint requires a route command")?;
                            let (selector, options) = router::Options::parse(command)?;
                            if !options.checkpoint {
                                return Err("route_checkpoint requires --checkpoint".into());
                            }
                            let mut candidate = board.clone();
                            let (unresolved, _, stats) =
                                router::run(&mut candidate, &selector, options)?;
                            let status = if unresolved.is_empty() {
                                "complete"
                            } else {
                                "rolled_back"
                            };
                            let mut report = json!({"revision":revision,"checkpoint_review":{"command":command,
                                "status":status,"rollback":stats.checkpoint_rollback,"unresolved":unresolved,
                                "search_budget":options.limits()}});
                            if let Some(input) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-checkpoint",
                                    project,
                                    revision,
                                    input,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteCompletion) => {
                            let request =
                                route_completion.ok_or("route_completion requires candidates")?;
                            let mut report = json!({"revision":revision,"completion_review":request.preview(board)?});
                            if let Some(input) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-completion",
                                    project,
                                    revision,
                                    input,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteWaypoint) => {
                            let command = route_waypoint
                                .as_deref()
                                .ok_or("route_waypoint requires a route command")?;
                            let (selector, options) = router::Options::parse(command)?;
                            let mut candidate = board.clone();
                            let (unresolved, _, _) =
                                router::run(&mut candidate, &selector, options)?;
                            let mut report = json!({"revision":revision,"waypoint_review":{
                                "command":command,"unresolved":unresolved,"search_budget":options.limits()
                            }});
                            if let Some(request) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "locked-route-waypoint",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteRipUp) => {
                            let command = route_rip_up
                                .as_deref()
                                .ok_or("route_rip_up requires a route command")?;
                            let (selector, options) = router::Options::parse(command)?;
                            if options.rip_up_attempts.is_none() {
                                return Err(
                                    "route_rip_up requires an explicit --rip-up-attempts budget"
                                        .into(),
                                );
                            }
                            let mut candidate = board.clone();
                            let (unresolved, _, stats) =
                                router::run(&mut candidate, &selector, options)?;
                            let mut report = json!({
                                "revision":revision,
                                "rip_up_review":{
                                    "command":command,"accounting":stats.rip_up,"trials":stats.trials,
                                    "unresolved":unresolved,"search_budget":options.limits()
                                }
                            });
                            if let Some(request) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-rip-up",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteEscape) => {
                            let query = route_escape
                                .as_ref()
                                .ok_or("route_escape requires an escape preview request")?;
                            let mut report =
                                json!({"revision":revision,"escape_review":query.preview(board)?});
                            if let Some(request) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "connector-escape",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteShove) => {
                            let query = route_shove
                                .as_ref()
                                .ok_or("route_shove requires a shove request")?;
                            let mut report =
                                json!({"revision":revision,"shove":query.preview(board)?});
                            if let Some(request) = replay_request {
                                report["route_evidence"] = self.publish_review_evidence(
                                    "route-shove",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::RouteNeighbors) => {
                            let query =
                                track_point.ok_or("route_neighbors requires track_point")?;
                            return crate::route_edit::neighbors(board, revision, query);
                        }
                        Some(InspectView::RoutePick) => {
                            let query = track_point.ok_or("route_pick requires track_point")?;
                            return crate::route_edit::pick(board, revision, query);
                        }
                        Some(InspectView::PairTuning) => {
                            let query = pair_tuning
                                .ok_or("pair_tuning view requires pair_tuning options")?;
                            let report = query.preview(board, revision)?;
                            let bytes = serde_json::to_vec(&report)?;
                            if bytes.len() <= INLINE_REPORT_BYTES {
                                return Ok(report);
                            }
                            let path = self.write_report("pair-tuning", revision, &bytes)?;
                            return Ok(json!({
                                "revision":revision,"pair":report["pair"],"exhausted":report["exhausted"],
                                "report":crate::native_path::encode(&path),
                            }));
                        }
                        Some(InspectView::RouteChain) => {
                            let query = track_point.ok_or("route_chain requires track_point")?;
                            return crate::route_edit::chain(board, revision, query);
                        }
                        Some(InspectView::Ratsnest) => {
                            return self.ratsnest(board, revision, net.as_deref());
                        }
                        Some(InspectView::PlacementTrials) => {
                            let options = placement_trials
                                .ok_or("placement_trials requires group search options")?;
                            return placement::trials::preview(board, revision, &options);
                        }
                        Some(InspectView::LayoutBaseline) => {
                            let id = layout_baseline
                                .as_deref()
                                .ok_or("layout_baseline input is required")?;
                            return project.measured_placement_against_baseline(revision, id);
                        }
                        Some(InspectView::MeasuredLayout) => {
                            let action =
                                measured_layout.ok_or("measured_layout input is required")?;
                            return action.preview(board, revision);
                        }
                        Some(InspectView::GroupTransform) => {
                            let transform = group_transform
                                .as_ref()
                                .ok_or("group_transform input is required")?;
                            return transform.preview(board, revision);
                        }
                        Some(InspectView::Placement) => {
                            let mut result = self.placement(
                                board,
                                revision,
                                movement.as_ref(),
                                trial,
                                preview_route_endpoints,
                                placement_limits.as_ref(),
                            )?;
                            if let Some(request) = replay_request {
                                let report = crate::native_path::decode(&result["report"])
                                    .ok_or("missing measured placement report")?;
                                result["layout_evidence"] = self.publish_review_evidence(
                                    "layout-review",
                                    project,
                                    revision,
                                    request,
                                    std::fs::read_to_string(report)?,
                                )?;
                            }
                            return Ok(result);
                        }
                        Some(InspectView::AutoPlace) => {
                            return crate::placement::initial_preview(
                                board,
                                revision,
                                placement::InitialPlacementOptions {
                                    max_placements: max_placements.unwrap_or(8),
                                    sides,
                                    rotations,
                                },
                            );
                        }
                        Some(InspectView::Compare) => {
                            let against = against.ok_or("compare requires an against revision")?;
                            return self.compare(
                                project.board(against)?,
                                against,
                                board,
                                revision,
                                CompareOptions {
                                    trial,
                                    copper_diff: copper_diff.as_deref(),
                                    silk_diff: silk_diff.as_deref(),
                                    schematic_diff,
                                },
                            );
                        }
                        Some(InspectView::Copper) => {
                            return self.copper(board, revision, net.as_deref());
                        }
                        Some(InspectView::Pads) => {
                            let pads = crate::apertures::inspect(board);
                            let mut details = json!({"revision":revision,"pads":pads});
                            if let Some(vias) = crate::apertures::via_mask_report(board) {
                                details["via_mask"] = vias;
                            }
                            let report = self.write_report(
                                "pads",
                                revision,
                                &serde_json::to_vec_pretty(&details)?,
                            )?;
                            return Ok(
                                json!({"revision":revision,"report":crate::native_path::encode(&report)}),
                            );
                        }
                        Some(InspectView::Profile) => {
                            let mut report = json!({
                                "revision":revision,
                                "bounds_um":board.outline,
                                "profile_um":board.profile,
                            });
                            if let Some(profile) = &board.profile {
                                report["cutout_manufacturing_roles"] =
                                    json!(profile.cutout_manufacturing_roles());
                                if let Some(segments) = &profile.outer_segments {
                                    report["outer_segments_um"] = json!(segments);
                                }
                                if !profile.cutout_segments.is_empty() {
                                    report["cutout_segments_um"] = json!(profile.cutout_segments);
                                }
                                if profile.has_arcs() {
                                    report["arc_count"] = json!(profile.arc_count());
                                    report["tessellation"] = json!({
                                        "tolerance_um":crate::profile::ARC_TOLERANCE_UM,
                                        "max_chords_per_arc":crate::profile::MAX_ARC_CHORDS,
                                    });
                                }
                            }
                            let report = self.write_report(
                                "profile",
                                revision,
                                &serde_json::to_vec_pretty(&report)?,
                            )?;
                            let mut reply = json!({"revision":revision,"report":crate::native_path::encode(&report),
                                "cutout_count":board.profile.as_ref().map_or(0, |profile| profile.cutouts.len())});
                            if let Some(profile) = &board.profile
                                && profile.has_arcs()
                            {
                                reply["arc_count"] = json!(profile.arc_count());
                            }
                            return Ok(reply);
                        }
                        Some(InspectView::Stackup) => {
                            let mut stackup = inspection::stackup_inventory(board, revision);
                            if let Some(physical) = &board.physical_stackup
                                && let Some(name) = alternative_profile.as_deref()
                            {
                                if name != "prototype" {
                                    return Err(
                                        format!("unknown fabrication profile {name}").into()
                                    );
                                }
                                stackup["alternative_profile_preview"] = json!({
                                    "profile": name,
                                    "profile_version": 1,
                                    "thickness_tolerance_um": 5,
                                    "via_capability_um": {"drill_min_um":200,"drill_max_um":500,"pad_min_um":400,"pad_max_um":1200},
                                    "saved_materials_unchanged": physical.materials,
                                    "saved_dielectrics_unchanged": physical.dielectrics,
                                });
                            }
                            if let Some(before_revision) = stackup_against {
                                let before = project.board(before_revision)?;
                                let before_stack = before.physical_stackup.as_ref();
                                let after_stack = board.physical_stackup.as_ref();
                                let before_copper = before_stack.map(|stack| &stack.copper_um);
                                let after_copper = after_stack.map(|stack| &stack.copper_um);
                                let copper_names: std::collections::BTreeSet<_> = before_copper
                                    .into_iter()
                                    .flat_map(|values| values.keys())
                                    .chain(
                                        after_copper.into_iter().flat_map(|values| values.keys()),
                                    )
                                    .collect();
                                let changed_copper: Vec<_> = copper_names
                                    .into_iter()
                                    .filter(|name| {
                                        before_copper.and_then(|values| values.get(*name))
                                            != after_copper.and_then(|values| values.get(*name))
                                    })
                                    .collect();
                                let before_intervals = before_stack.map(|stack| &stack.dielectrics);
                                let after_intervals = after_stack.map(|stack| &stack.dielectrics);
                                let intervals =
                                    |values: Option<&Vec<crate::stackup::Dielectric>>| {
                                        values
                                            .into_iter()
                                            .flatten()
                                            .enumerate()
                                            .map(|(index, interval)| {
                                                (
                                                    interval.id.clone().unwrap_or_else(|| {
                                                        format!("interval-{index}")
                                                    }),
                                                    interval.clone(),
                                                )
                                            })
                                            .collect::<std::collections::BTreeMap<_, _>>()
                                    };
                                let before_intervals = intervals(before_intervals);
                                let after_intervals = intervals(after_intervals);
                                let interval_ids: std::collections::BTreeSet<_> = before_intervals
                                    .keys()
                                    .chain(after_intervals.keys())
                                    .cloned()
                                    .collect();
                                let changed_intervals: Vec<_> = interval_ids
                                    .into_iter()
                                    .filter(|id| {
                                        before_intervals.get(id) != after_intervals.get(id)
                                    })
                                    .collect();
                                let before_materials = before_stack.map(|stack| &stack.materials);
                                let after_materials = after_stack.map(|stack| &stack.materials);
                                let material_ids: std::collections::BTreeSet<_> = before_materials
                                    .into_iter()
                                    .flat_map(|values| values.keys())
                                    .chain(
                                        after_materials
                                            .into_iter()
                                            .flat_map(|values| values.keys()),
                                    )
                                    .collect();
                                let changed_materials: Vec<_> = material_ids
                                    .into_iter()
                                    .filter(|id| {
                                        before_materials.and_then(|values| values.get(*id))
                                            != after_materials.and_then(|values| values.get(*id))
                                    })
                                    .collect();
                                stackup["revision_comparison"] = json!({"against":before_revision,
                                    "changed_copper_layers":changed_copper,
                                    "changed_dielectric_intervals":changed_intervals,
                                    "changed_material_records":changed_materials});
                                if before_stack
                                    .is_some_and(|stack| !stack.reference_planes.is_empty())
                                    || after_stack
                                        .is_some_and(|stack| !stack.reference_planes.is_empty())
                                {
                                    let before_items = crate::geometry::items(before);
                                    let after_items = crate::geometry::items(board);
                                    let before_fills =
                                        crate::pour::FillSnapshot::evaluate(before, &before_items);
                                    let after_fills =
                                        crate::pour::FillSnapshot::evaluate(board, &after_items);
                                    stackup["revision_comparison"]["reference_plane_changes"] =
                                        crate::stackup::reference_review_delta(
                                            before,
                                            Some(&before_fills),
                                            board,
                                            Some(&after_fills),
                                        );
                                }
                            }
                            if !board.vias.is_empty() {
                                let depths: std::collections::BTreeMap<_, _> = board
                                    .vias
                                    .iter()
                                    .map(|(id, via)| {
                                        (id, board.via_barrel_depth_um(via.span.as_ref()))
                                    })
                                    .collect();
                                stackup["via_barrel_depth_um"] = json!(depths);
                            }
                            return Ok(stackup);
                        }
                        Some(InspectView::PlaneContinuity) => {
                            let query = plane_continuity
                                .ok_or("plane_continuity view requires a plane_continuity query")?;
                            return crate::pour::plane_continuity(
                                board,
                                &query.pour,
                                &query.layer,
                                &query.net,
                                &query.terminals,
                            );
                        }
                        Some(InspectView::ReferenceOverlay) => {
                            let items = crate::geometry::items(board);
                            let fills = crate::pour::FillSnapshot::evaluate(board, &items);
                            let review = crate::stackup::reference_review(board, Some(&fills))
                                .ok_or("reference_overlay requires configured reference planes")?;
                            let findings: Vec<_> = review
                                .iter()
                                .flat_map(|(track_id, evidence)| {
                                    evidence.iter().filter_map(move |plane| {
                                        let track = board.tracks.get(*track_id)?;
                                        Some(json!({
                                            "track_id": track_id,
                                            "signal_layer": track.layer.conductor_name(),
                                            "reference_layer": plane.layer,
                                            "pour": plane.pour,
                                            "net": plane.net,
                                            "path_um": {"from": track.a, "mid": track.arc.as_ref().map(|arc| arc.mid), "to": track.b},
                                            "reference_islands": plane.reference_islands,
                                            "unsupported_intervals": plane.unsupported_intervals,
                                            "status": plane.status,
                                        }))
                                    })
                                })
                                .collect();
                            let overlay =
                                json!({"revision":revision,"schema_version":1,"findings":findings});
                            let path = self.write_report(
                                "reference-overlay",
                                revision,
                                &serde_json::to_vec_pretty(&overlay)?,
                            )?;
                            return Ok(
                                json!({"revision":revision,"overlay":crate::native_path::encode(&path),"finding_count":overlay["findings"].as_array().map_or(0,Vec::len)}),
                            );
                        }
                        Some(InspectView::Mechanical) => {
                            let catalogs = self.model_catalogs(board);
                            let detail = crate::visual::mechanical::report(
                                board,
                                &catalogs,
                                variant.as_deref(),
                                connector_sweep.as_ref(),
                                fastener_access.as_ref(),
                                cable_access.as_ref(),
                            )?;
                            let report = self.write_report(
                                "mechanical",
                                revision,
                                &serde_json::to_vec_pretty(&detail)?,
                            )?;
                            let mut result = json!({"revision":revision,"report":crate::native_path::encode(&report)});
                            let evidence = [
                                (
                                    "cable_access",
                                    "cable_access",
                                    cable_access.as_ref().is_some_and(|r| r.evidence),
                                ),
                                (
                                    "connector_sweep",
                                    "connector_sweeps",
                                    connector_sweep.as_ref().is_some_and(|r| r.evidence),
                                ),
                                (
                                    "fastener_access",
                                    "fastener_access",
                                    fastener_access.as_ref().is_some_and(|r| r.evidence),
                                ),
                            ]
                            .into_iter()
                            .filter(|(_, _, selected)| *selected)
                            .collect::<Vec<_>>();
                            if evidence.len() > 1 {
                                return Err(
                                    "select one mechanical evidence case per inspection".into()
                                );
                            }
                            if let Some((option, section, _)) = evidence.first() {
                                let mut replay = replay_request
                                    .ok_or("missing mechanical inspection request for replay")?;
                                replay[*option]
                                    .as_object_mut()
                                    .ok_or("missing mechanical case options")?
                                    .remove("evidence");
                                result["evidence"] = self.publish_review_evidence(
                                    "mechanical-review",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&detail[*section])?,
                                )?;
                            }
                            return Ok(result);
                        }
                        Some(InspectView::StencilCompare) => {
                            return Ok(
                                json!({"revision":revision,"foils":crate::apertures::compare_stencils(board)?}),
                            );
                        }
                        Some(InspectView::Stencil) => {
                            let selected =
                                crate::fab::assembly::Variant::select(board, variant.as_deref())?;
                            let stencil = crate::apertures::Stencil::build(board, selected)?;
                            let mut result = json!({"revision":revision,"variant":variant,"stencil":stencil.coverage(board)});
                            if let Some(thickness) = board.dfm_rules.stencil_thickness_um {
                                result["paste_volume"] = stencil.paste_volume(thickness);
                            }
                            return Ok(result);
                        }

                        Some(InspectView::InterchangeNetlistCrosscheck) => {
                            let request = interchange_netlist_crosscheck.ok_or(
                                "netlist cross-check requires interchange_netlist_crosscheck",
                            )?;
                            let mut result =
                                crate::import::crosscheck::report(board, revision, &request)?;
                            result["board_source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let source = std::fs::read(&request.path)?;
                                if result["source_sha256"]
                                    != format!("{:x}", Sha256::digest(&source))
                                {
                                    return Err("netlist source changed after cross-check".into());
                                }
                                let source_file = request.source_file.as_deref().or_else(|| {
                                    request.path.file_name().and_then(|name| name.to_str())
                                });
                                let request = json!({"view":"interchange_netlist_crosscheck",
                                    "interchange_netlist_crosscheck":{"path":"declared.net","source_file":source_file}});
                                result["evidence"] = self.publish_review_evidence_with_source(
                                    "board-netlist-crosscheck",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&result)?,
                                    Some(("declared.net", source)),
                                )?;
                            }
                            return Ok(result);
                        }
                        Some(InspectView::CalibrationReference) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "calibration_reference",
                                calibration_reference,
                                crate::project::Project::calibration_reference_report,
                            );
                        }
                        Some(InspectView::CalibrationUncertainty) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "calibration_uncertainty",
                                calibration_uncertainty,
                                crate::project::Project::calibration_uncertainty_report,
                            );
                        }
                        Some(InspectView::CalibrationChannelMapping) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "calibration_channel_mapping",
                                calibration_channel_mapping,
                                crate::project::Project::calibration_channel_mapping_report,
                            );
                        }
                        Some(InspectView::CalibrationApplicability) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "calibration_applicability",
                                calibration_applicability,
                                crate::project::Project::calibration_applicability_report,
                            );
                        }
                        Some(InspectView::MeasurementReadings) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "measurement_readings",
                                measurement_readings,
                                crate::project::Project::measurement_readings_report,
                            );
                        }
                        Some(InspectView::MeasurementKeys) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "measurement_keys",
                                measurement_keys,
                                crate::project::Project::measurement_keys_report,
                            );
                        }
                        Some(InspectView::MeasurementBatch) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "measurement_batch",
                                measurement_batch,
                                crate::project::Project::measurement_batch_report,
                            );
                        }
                        Some(InspectView::GenealogyPlacementHistory) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "genealogy_placement_history",
                                genealogy_placement_history,
                                crate::project::Project::genealogy_placement_history_report,
                            );
                        }
                        Some(InspectView::GenealogyHoldScope) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "genealogy_hold_scope",
                                genealogy_hold_scope,
                                crate::project::Project::genealogy_hold_scope_report,
                            );
                        }
                        Some(InspectView::GenealogyHoldTimeline) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "genealogy_hold_timeline",
                                genealogy_hold_timeline,
                                crate::project::Project::genealogy_hold_timeline_report,
                            );
                        }
                        Some(InspectView::GenealogyReleaseEvidence) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "genealogy_release_evidence",
                                genealogy_release_evidence,
                                crate::project::Project::genealogy_release_evidence_report,
                            );
                        }
                        Some(InspectView::ProcurementStock) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "procurement_stock",
                                procurement_stock,
                                crate::project::Project::procurement_stock_report,
                            );
                        }
                        Some(InspectView::ProcurementLeadTime) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "procurement_lead_time",
                                procurement_lead_time,
                                crate::project::Project::procurement_lead_time_report,
                            );
                        }
                        Some(InspectView::ProcurementBidRanking) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "procurement_bid_ranking",
                                procurement_bid_ranking,
                                crate::project::Project::procurement_bid_ranking_report,
                            );
                        }
                        Some(InspectView::ProcurementPackPlan) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "procurement_pack_plan",
                                procurement_pack_plan,
                                crate::project::Project::procurement_pack_plan_report,
                            );
                        }
                        Some(InspectView::ProcurementDemand) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "procurement_demand",
                                procurement_demand,
                                crate::project::Project::procurement_demand_report,
                            );
                        }
                        Some(InspectView::ServiceSymptomReview) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "service_symptom_review",
                                service_symptom_review,
                                crate::project::Project::service_symptom_review_report,
                            );
                        }
                        Some(InspectView::ServiceEvidenceFreshness) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "service_evidence_freshness",
                                service_evidence_freshness,
                                crate::project::Project::service_evidence_freshness_report,
                            );
                        }
                        Some(InspectView::ServiceDispositionReview) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "service_disposition_review",
                                service_disposition_review,
                                crate::project::Project::service_disposition_review_report,
                            );
                        }
                        Some(InspectView::ServiceReviewDecision) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "service_review_decision",
                                service_review_decision,
                                crate::project::Project::service_review_decision_report,
                            );
                        }
                        Some(InspectView::ReliabilityExposureIntervals) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "reliability_exposure_intervals",
                                reliability_exposure_intervals,
                                crate::project::Project::reliability_exposure_intervals_report,
                            );
                        }
                        Some(InspectView::ReliabilityRateEstimate) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "reliability_rate_estimate",
                                reliability_rate_estimate,
                                crate::project::Project::reliability_rate_estimate_report,
                            );
                        }
                        Some(InspectView::ReliabilityConfidenceBound) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "reliability_confidence_bound",
                                reliability_confidence_bound,
                                crate::project::Project::reliability_confidence_bound_report,
                            );
                        }
                        Some(InspectView::ReliabilityStratifiedComparison) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "reliability_stratified_comparison",
                                reliability_stratified_comparison,
                                crate::project::Project::reliability_stratified_comparison_report,
                            );
                        }
                        Some(InspectView::OfflinePortableLinks) => {
                            let request = offline_portable_links
                                .ok_or("inspection requires offline_portable_links")?;
                            if request.evidence {
                                if request.against.is_some() {
                                    return Err("offline portable link evidence requires one selected revision".into());
                                }
                                let (mut report, files) = project
                                    .board(revision)?
                                    .offline_review
                                    .portable_links_evidence(
                                    revision,
                                    &request.id,
                                    &self.project,
                                )?;
                                report["source"] = project.snapshot_identity(revision)?;
                                let replay = json!({"view":"offline_portable_links","offline_portable_links":{"id":request.id}});
                                report["evidence"] = self.publish_review_archive(
                                    "offline-portable-links",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    ReviewArchiveInputs::Files(files),
                                )?;
                                return Ok(report);
                            }
                            let mut report = project.offline_portable_links_report(
                                revision,
                                &request.id,
                                &self.project,
                            )?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if let Some(against) = request.against {
                                let mut old = project.offline_portable_links_report(
                                    against,
                                    &request.id,
                                    &self.project,
                                )?;
                                old["source"] = project.snapshot_identity(against)?;
                                return Ok(json!({"old":old,"new":report}));
                            }
                            return Ok(report);
                        }
                        Some(InspectView::OfflineNoteMerge) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "offline_note_merge",
                                offline_note_merge,
                                crate::project::Project::offline_note_merge_report,
                            );
                        }
                        Some(InspectView::ScaleHistoryReplay) => {
                            let request = scale_history_replay
                                .ok_or("inspection requires scale_history_replay")?;
                            return project.scale_history_replay(
                                revision,
                                request.maximum_revision_records,
                                request.maximum_object_records,
                            );
                        }
                        Some(InspectView::EnclosureFit) => {
                            let request =
                                enclosure_fit.ok_or("inspection requires enclosure_fit")?;
                            return crate::mechanical::selected_datum_fit(
                                board,
                                revision,
                                &request.datum,
                                &request.endpoint,
                            );
                        }
                        Some(InspectView::DrcSummary) => {
                            let issues = crate::geometry::check(board);
                            let mut rule_counts = std::collections::BTreeMap::new();
                            for issue in &issues {
                                *rule_counts.entry(issue.code).or_insert(0_usize) += 1;
                            }
                            return Ok(json!({"revision":revision,"errors":issues.len(),
                                "warnings":0,"rule_counts":rule_counts}));
                        }
                        Some(InspectView::SourceLinks) => {
                            return source_links
                                .ok_or("inspection requires source_links")?
                                .resolve(project, revision);
                        }
                        Some(InspectView::ScaleObjectReads) => {
                            return scale_object_reads
                                .ok_or("inspection requires scale_object_reads")?
                                .evaluate(board, revision);
                        }
                        Some(InspectView::AccessibleReview) => {
                            let request =
                                accessible_review.ok_or("inspection requires accessible_review")?;
                            let document =
                                project.board(revision)?.review_documents.get(&request.id)?;
                            if let Some(against) = request.against {
                                if request.browser_capture.is_some() {
                                    return Err(
                                        "a browser capture requires one selected review revision"
                                            .into(),
                                    );
                                }
                                let previous =
                                    project.board(against)?.review_documents.get(&request.id)?;
                                let mut old = previous.report();
                                old["record_id"] = json!(request.id);
                                old["source"] = project.snapshot_identity(against)?;
                                let mut new = document.report();
                                new["record_id"] = json!(request.id);
                                new["source"] = project.snapshot_identity(revision)?;
                                return Ok(json!({"old":old,"new":new}));
                            }
                            let html = document.html()?;
                            let digest = Sha256::digest(html.as_bytes());
                            let mut report = document.report();
                            report["record_id"] = json!(request.id);
                            report["source"] = project.snapshot_identity(revision)?;
                            report["document_sha256"] = json!(format!("{digest:x}"));
                            if let Some(capture) = request.browser_capture {
                                let browser = crate::viewer::accessible_review::validated_capture(
                                    capture,
                                    &format!("{digest:x}"),
                                )?;
                                let replay = json!({"view":"accessible_review","accessible_review":{"id":request.id}});
                                let files = std::collections::BTreeMap::from([
                                    ("document.html".into(), html.into_bytes()),
                                    ("browser.json".into(), browser),
                                ]);
                                report["evidence"] = self.publish_review_archive(
                                    "accessible-review",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    ReviewArchiveInputs::Files(files),
                                )?;
                                return Ok(report);
                            }
                            let destination =
                                self.output_path(&format!("review-r{revision}-{digest:x}.html"))?;
                            crate::project::publish_atomic(&destination, |output| {
                                output.write_all(html.as_bytes())?;
                                Ok(())
                            })?;
                            report["document"] = crate::native_path::encode(&destination);
                            return Ok(report);
                        }
                        Some(InspectView::OfflineManifest) => {
                            let request =
                                offline_manifest.ok_or("inspection requires offline_manifest")?;
                            if request.evidence {
                                if request.against.is_some() {
                                    return Err(
                                        "offline manifest evidence requires one selected revision"
                                            .into(),
                                    );
                                }
                                let (mut report, files) =
                                    project.board(revision)?.offline_review.manifest_evidence(
                                        revision,
                                        &request.id,
                                        &self.project,
                                    )?;
                                report["source"] = project.snapshot_identity(revision)?;
                                let replay = json!({"view":"offline_manifest","offline_manifest":{"id":request.id}});
                                report["evidence"] = self.publish_review_archive(
                                    "offline-manifest",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    ReviewArchiveInputs::Files(files),
                                )?;
                                return Ok(report);
                            }
                            let mut report = project.offline_manifest_report(
                                revision,
                                &request.id,
                                &self.project,
                            )?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if let Some(against) = request.against {
                                let mut old = project.offline_manifest_report(
                                    against,
                                    &request.id,
                                    &self.project,
                                )?;
                                old["source"] = project.snapshot_identity(against)?;
                                return Ok(json!({"old":old,"new":report}));
                            }
                            return Ok(report);
                        }
                        Some(InspectView::ReliabilityCohortSelection) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "reliability_cohort_selection",
                                reliability_cohort_selection,
                                crate::project::Project::reliability_cohort_selection_report,
                            );
                        }
                        Some(InspectView::ServiceCaseLink) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "service_case_link",
                                service_case_link,
                                crate::project::Project::service_case_link_report,
                            );
                        }
                        Some(InspectView::GenealogyReelEdges) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "genealogy_reel_edges",
                                genealogy_reel_edges,
                                crate::project::Project::genealogy_reel_edges_report,
                            );
                        }
                        Some(InspectView::CalibrationProfile) => {
                            return self.inspect_revision_record(
                                project,
                                revision,
                                "calibration_profile",
                                calibration_profile,
                                crate::project::Project::calibration_profile_report,
                            );
                        }
                        Some(InspectView::SimulationTolerance) => {
                            let request = simulation_tolerance
                                .ok_or("inspection requires simulation_tolerance")?;
                            let mut report =
                                crate::sim_validation::tolerance_report(board, &request)?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing simulation tolerance request for replay")?;
                                replay["simulation_tolerance"]
                                    .as_object_mut()
                                    .ok_or("missing simulation tolerance options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "simulation-tolerance",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SimulationWaveform) => {
                            let request = simulation_waveform
                                .ok_or("inspection requires simulation_waveform")?;
                            let mut report =
                                crate::sim_validation::waveform_report(board, &request)?;
                            report["source_revision"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing simulator waveform request for replay")?;
                                replay["simulation_waveform"]
                                    .as_object_mut()
                                    .ok_or("missing simulator waveform options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "simulation-waveform",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SimulatorReceipt) => {
                            let request =
                                simulator_receipt.ok_or("inspection requires simulator_receipt")?;
                            let mut report = crate::sim_validation::receipt_report(
                                board,
                                project.snapshot_identity(revision)?,
                                &request.receipt,
                            )?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing simulator receipt request for replay")?;
                                replay["simulator_receipt"]
                                    .as_object_mut()
                                    .ok_or("missing simulator receipt options")?
                                    .remove("evidence");
                                replay["preserve_source_lineage"] = json!(true);
                                report["evidence"] = self.publish_review_evidence(
                                    "simulator-receipt",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SimulationInputIdentity) => {
                            let request = simulation_input_identity
                                .ok_or("inspection requires simulation_input_identity")?;
                            let (path, bytes) = board
                                .spice_models
                                .local_source(&self.project, &request.source)?;
                            let mut report = crate::sim_validation::input_identity_report(
                                &request.source,
                                path,
                                &bytes,
                            )?;
                            report["source_revision"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing input identity request for replay")?;
                                replay["simulation_input_identity"]
                                    .as_object_mut()
                                    .ok_or("missing input identity options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence_with_source(
                                    "simulation-input-identity",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    Some((path, bytes)),
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SimulatorCapture) => {
                            let request =
                                simulator_capture.ok_or("inspection requires simulator_capture")?;
                            let mut report =
                                crate::sim_validation::capture_report(board, revision, &request)?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing simulator capture request for replay")?;
                                replay["simulator_capture"]
                                    .as_object_mut()
                                    .ok_or("missing simulator capture options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "simulator-capture",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SpiceDirectives) => {
                            let request =
                                spice_directives.ok_or("inspection requires spice_directives")?;
                            let (path, bytes) = board
                                .spice_models
                                .local_source(&self.project, &request.source)?;
                            let mut report = crate::sim_validation::directive_report(
                                &request.source,
                                path,
                                &bytes,
                            )?;
                            report["source_revision"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing SPICE source request for replay")?;
                                replay["spice_directives"]
                                    .as_object_mut()
                                    .ok_or("missing SPICE directive options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence_with_source(
                                    "spice-directives",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    Some((path, bytes)),
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::SimulatorCapabilities) => {
                            let request = simulator_capabilities
                                .ok_or("inspection requires simulator_capabilities")?;
                            let mut report = crate::sim_validation::capability_report(
                                board, revision, &request,
                            )?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing simulator capability request for replay")?;
                                replay["simulator_capabilities"]
                                    .as_object_mut()
                                    .ok_or("missing simulator capability options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "simulator-capabilities",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::EnclosureReview) => {
                            let request =
                                enclosure_review.ok_or("inspection requires enclosure_review")?;
                            let catalogs = self.model_catalogs(board);
                            let mut report = crate::visual::mechanical::enclosure_review(
                                board, &catalogs, &request,
                            )?;
                            report["source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing enclosure review request for replay")?;
                                replay["enclosure_review"]
                                    .as_object_mut()
                                    .ok_or("missing proposed enclosure options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "enclosure-review",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::DirectionalClearance) => {
                            let request = directional_clearance
                                .ok_or("inspection requires directional_clearance")?;
                            let mut report =
                                crate::mechanical::directional_clearance_report(board, &request)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing directional clearance request for replay")?;
                                replay["directional_clearance"]
                                    .as_object_mut()
                                    .ok_or("missing directional clearance options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "directional-clearance",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::DatumTrace) => {
                            let request =
                                datum_trace.ok_or("datum conversion requires datum_trace")?;
                            let mut report = crate::mechanical::datum_trace(board, &request)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing mechanical datum request for replay")?;
                                replay["datum_trace"]
                                    .as_object_mut()
                                    .ok_or("missing datum frame options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "datum-trace",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::ServiceRemoval) => {
                            let request = service_removal
                                .ok_or("service removal inspection requires service_removal")?;
                            let mut review = board
                                .repair_fixture
                                .removal_order_review(board, revision, &request)?;
                            review["source"] = project.snapshot_identity(revision)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("missing service removal request for replay")?;
                                replay["service_removal"]
                                    .as_object_mut()
                                    .ok_or("missing service removal options")?
                                    .remove("evidence");
                                review["evidence"] = self.publish_review_evidence(
                                    "service-removal",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&review)?,
                                )?;
                            }
                            return Ok(review);
                        }
                        Some(InspectView::InterchangeBoardImport) => {
                            let request = interchange_board_import.ok_or(
                                "board import inspection requires interchange_board_import",
                            )?;
                            return self.import_asset(
                                revision,
                                AssetFormat::KicadPcb,
                                &request.path,
                                request.options,
                                true,
                            );
                        }
                        Some(InspectView::InterchangeLocalGeometry) => {
                            let request = interchange_local_geometry.ok_or(
                                "local geometry inspection requires interchange_local_geometry",
                            )?;
                            let mut report =
                                crate::import::local_geometry::report(board, revision, &request)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("local geometry evidence request was not retained")?;
                                replay["interchange_local_geometry"]
                                    .as_object_mut()
                                    .ok_or("local geometry evidence requires comparison options")?
                                    .remove("evidence");
                                report["evidence"] = self.publish_review_evidence(
                                    "local-geometry",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::InterchangeCapabilities) => {
                            let request = interchange_capabilities.ok_or(
                                "interchange inspection requires interchange_capabilities",
                            )?;
                            let mut report =
                                crate::import::capabilities::report(board, revision, &request)?;
                            if request.evidence {
                                let mut replay = replay_request
                                    .ok_or("interchange evidence request was not retained")?;
                                let options = replay["interchange_capabilities"]
                                    .as_object_mut()
                                    .ok_or("interchange evidence requires capability options")?;
                                options.remove("evidence");
                                let source = request
                                    .local_footprint
                                    .as_deref()
                                    .map(|path| -> Result<_> {
                                        let bytes = std::fs::read(path)?;
                                        if report["unsupported"][0]["source_sha256"]
                                            != format!("{:x}", Sha256::digest(&bytes))
                                        {
                                            return Err(
                                                "interchange source changed after inspection"
                                                    .into(),
                                            );
                                        }
                                        options.insert(
                                            "local_footprint".into(),
                                            json!("source.kicad_mod"),
                                        );
                                        Ok(("source.kicad_mod", bytes))
                                    })
                                    .transpose()?;
                                report["evidence"] = self.publish_review_evidence_with_source(
                                    "interchange-capability",
                                    project,
                                    revision,
                                    replay,
                                    serde_json::to_string_pretty(&report)?,
                                    source,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::FootprintReview) => {
                            let profile = footprint_review_profile
                                .ok_or("footprint review requires footprint_review_profile")?;
                            let mut report =
                                crate::library::review::footprints(board, revision, &profile)?;
                            if footprint_review_evidence {
                                let request = replay_request
                                    .ok_or("footprint review evidence request was not retained")?;
                                report["footprint_review_evidence"] = self
                                    .publish_review_evidence(
                                        "footprint-review",
                                        project,
                                        revision,
                                        request,
                                        serde_json::to_string_pretty(&report)?,
                                    )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::FabricationInstructions) => {
                            let mut report = crate::fab::instructions::review(board, revision);
                            report["source"] = project.snapshot_identity(revision)?;
                            if instruction_evidence {
                                let request = replay_request
                                    .ok_or("instruction evidence request was not retained")?;
                                report["instruction_evidence"] = self.publish_review_evidence(
                                    "fabrication-instructions",
                                    project,
                                    revision,
                                    request,
                                    serde_json::to_string_pretty(&report)?,
                                )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::FabricationBundle) => {
                            unreachable!("handled without opening a project")
                        }
                        Some(InspectView::Panel) => {
                            let options =
                                panel.ok_or("panel inspection requires rows and columns")?;
                            let mut result = options.inspect(revision, board)?;
                            if options.preview {
                                let path = self.output_path(&format!("panel-r{revision}.svg"))?;
                                let svg = options.preview_svg(board)?;
                                crate::project::publish_atomic(&path, |out| {
                                    std::io::Write::write_all(out, svg.as_bytes())?;
                                    Ok(())
                                })?;
                                result["svg"] = crate::native_path::encode(&path);
                            }
                            return Ok(result);
                        }
                        Some(InspectView::Assembly) => {
                            let mut report =
                                json!({"revision":revision,"variants":board.assembly_variants});
                            if !board.assembly_variant_values.is_empty() {
                                report["variant_values"] = json!(board.assembly_variant_values);
                            }
                            if !board.assembly_variant_alternates.is_empty() {
                                report["variant_alternates"] =
                                    json!(board.assembly_variant_alternates);
                            }
                            if !board.assembly_variants.is_empty() {
                                report["population_matrix"] =
                                    crate::fab::assembly::population_matrix(board);
                            }
                            if !board.assembly_datums.is_empty() {
                                report["assembly_datums"] = json!(board.assembly_datums);
                                report["selected_datum"] = json!(board.assembly_datum);
                                report["assembly_datum_frames"] = json!(board.assembly_datums.iter().map(|(name, origin)| {
                                    let rotation_deg = board.assembly_datum_x_axes_deg.get(name).copied().unwrap_or(0);
                                    let x_axis = match rotation_deg { 0 => [1, 0], 90 => [0, 1], 180 => [-1, 0], 270 => [0, -1], _ => unreachable!("validated datum axis") };
                                    let y_axis = [-x_axis[1], x_axis[0]];
                                    json!({"name":name,"origin_um":origin,"x_axis":x_axis,"y_axis":y_axis})
                                }).collect::<Vec<_>>());
                            }
                            if let Some(convention) = board.bottom_placement {
                                report["bottom_convention"] = json!(convention);
                            }
                            if !board.mechanical.enclosure_envelopes.is_empty() {
                                report["enclosure_envelopes"] =
                                    crate::mechanical::enclosure_report(board);
                            }
                            if !board.mechanical.mounting_features.is_empty() {
                                report["mounting_features"] =
                                    crate::mechanical::mounting_feature_report(board);
                            }
                            let selection =
                                crate::fab::assembly::Variant::select(board, variant.as_deref())?;
                            if let Some(selected_variant) = variant.as_deref() {
                                if let Some(selection) = selection {
                                    report["variant_population_provenance"] =
                                        crate::fab::assembly::population_provenance(
                                            project,
                                            revision,
                                            selected_variant,
                                            selection,
                                        )?;
                                }
                                report["harness_wiring_evidence"] =
                                    crate::schematic::harness_variant_evidence(
                                        board,
                                        revision,
                                        selected_variant,
                                    )?;
                            }
                            report["reconciliation"] =
                                crate::fab::assembly::reconciliation(board, selection);
                            let components = crate::fab::assembly::inspect(board);
                            if !components.is_empty() {
                                report["components"] = json!(components);
                            }
                            if assembly_variant_evidence {
                                let request = replay_request
                                    .ok_or("assembly evidence request was not retained")?;
                                report["assembly_variant_evidence"] = self
                                    .publish_review_evidence(
                                        "assembly-variant",
                                        project,
                                        revision,
                                        request,
                                        serde_json::to_string_pretty(&report)?,
                                    )?;
                            }
                            return Ok(report);
                        }
                        Some(InspectView::DfmCompare) => {
                            return Ok(crate::dfm::compare_presets(revision, board));
                        }
                        Some(InspectView::Dfm) => {
                            return Ok(board.dfm_preset.report(revision, board));
                        }
                        None
                        | Some(
                            InspectView::Board
                            | InspectView::FootprintUpgrade
                            | InspectView::FootprintPaintCompare
                            | InspectView::PinRemap
                            | InspectView::FootprintDrawing
                            | InspectView::Signoff,
                        ) => None,
                    };
                    if let Some(view) = view {
                        let name = sheet.as_deref().map_or_else(
                            || format!("{view}-r{revision}.json"),
                            |sheet| format!("{view}-{sheet}-r{revision}.json"),
                        );
                        let path = self.output_path(&name)?;
                        let (count, unknown) = crate::schematic::save_report(
                            board,
                            revision,
                            view,
                            &path,
                            sheet.as_deref(),
                        )?;
                        return Ok(
                            json!({"revision":revision,"ok":count == 0,"issue_count":count,
                            "missing_pin_types":unknown,"report":crate::native_path::encode(&path)}),
                        );
                    }
                    let path = self.output_path(&format!("drc-r{revision}.json"))?;
                    let count = export::report(board, revision, &path)?;
                    Ok(
                        json!({"revision":revision,"ok":count == 0,"issue_count":count,"report":crate::native_path::encode(&path),
                        "components":board.components.len(),"nets":board.nets.len(),
                        "tracks":board.tracks.len(),"vias":board.vias.len()}),
                    )
                })
            }
            "tx" => {
                let transaction: Transaction = args(input)?;
                if let Transaction::Metadata { cache } = transaction {
                    if cache {
                        self.check_catalog_output(&resolve_suffix(
                            &self.project,
                            ".etchline-topology-index.json",
                        )?)?;
                    }
                    return crate::project::metadata::read(&self.project, cache);
                }
                if matches!(&transaction, Transaction::CompatibilityPreview) {
                    return crate::project::compatibility_preview(&self.project);
                }
                if let Transaction::Audit { revision } = transaction {
                    let file = std::io::BufReader::new(std::fs::File::open(&self.project)?);
                    let report = if let Some(revision) = revision {
                        crate::project::audit_selected(file, revision)?
                    } else {
                        crate::project::audit_reader(file)?
                    };
                    return Ok(serde_json::to_value(report)?);
                }
                if let Transaction::VerifyBackup { path } = &transaction {
                    let file = std::fs::File::open(path)?;
                    let backup =
                        crate::project::backup::read_bundle(std::io::BufReader::new(file))?;
                    return Ok(json!({"verified": true, "revision": backup.head()}));
                }
                if let Transaction::RetentionPreview { publications } = &transaction {
                    return read_snapshot(&self.project)?.retention_preview(publications);
                }
                if let Transaction::CompactCopy { path, publications } = &transaction {
                    return read_snapshot(&self.project)?
                        .save_retained_copy(&self.publication_destination(path)?, publications);
                }
                if let Transaction::HistoryBundle { path } = &transaction {
                    return self.write_history_bundle(path);
                }
                if let Transaction::CompareHistory { other } = &transaction {
                    return self.compare_history_bundles(other);
                }
                if let Transaction::BundleHistory { revision } = transaction {
                    return inspect_history_bundle(&self.project, revision);
                }
                if let Transaction::ConvertMinimum { path } = &transaction {
                    return self.convert_project_minimum(path);
                }
                if let Transaction::Deduplicate { path } = &transaction {
                    return self.deduplicate_project(path);
                }
                if let Transaction::RestorePublication {
                    source,
                    destination,
                } = &transaction
                {
                    return self.restore_publication(source, destination);
                }
                if let Transaction::RestoreBackup { path } = &transaction {
                    let file = std::fs::File::open(path)?;
                    let revision = crate::project::backup::restore_bundle(
                        std::io::BufReader::new(file),
                        &self.project,
                    )?;
                    return Ok(
                        json!({"revision": revision, "native": crate::native_path::encode(&self.project)}),
                    );
                }
                if matches!(transaction, Transaction::Pending) {
                    return crate::project::recovery::pending_report(&self.project);
                }
                if let Transaction::RecoverPending { candidate } = &transaction {
                    let path = self.output_path("recovered.etch")?;
                    let revision =
                        crate::project::recovery::recover_pending(&self.project, candidate, &path)?;
                    return Ok(
                        json!({"revision":revision,"native":crate::native_path::encode(&path)}),
                    );
                }
                with_project(
                    &self.project,
                    !matches!(
                        transaction,
                        Transaction::Status
                            | Transaction::Format
                            | Transaction::ConversionPreview { .. }
                            | Transaction::History
                            | Transaction::Descendants { .. }
                            | Transaction::SnapshotIdentity { .. }
                            | Transaction::ChangeRequestAffectedObjects { .. }
                            | Transaction::BranchOrigins { .. }
                            | Transaction::PinReconnect { .. }
                            | Transaction::TraceReplacement { .. }
                            | Transaction::ApprovalQuorum { .. }
                            | Transaction::BlockPorts { .. }
                            | Transaction::BlockParameters { .. }
                            | Transaction::BlockParameterMigration { .. }
                            | Transaction::PanelSerialMapping { .. }
                            | Transaction::BoundaryScanChain { .. }
                            | Transaction::FlyingProbeLift { .. }
                            | Transaction::CalibrationExpiry { .. }
                            | Transaction::LineNozzleCompatibility { .. }
                            | Transaction::PrintingPasteVolume { .. }
                            | Transaction::PowerRedesignRehearsal { .. }
                            | Transaction::NativeRunCoverage { .. }
                            | Transaction::ReviewPseudonyms { .. }
                            | Transaction::SearchResistanceQuery { .. }
                            | Transaction::ReliabilityCycleExposure { .. }
                            | Transaction::FailureModeCatalog { .. }
                            | Transaction::ServiceSymptomTree { .. }
                            | Transaction::RepairToolAccess { .. }
                            | Transaction::SourcingQuantityPriceBreaks { .. }
                            | Transaction::InventoryStockReservation { .. }
                            | Transaction::LotsReelSplit { .. }
                            | Transaction::XrayViewAngle { .. }
                            | Transaction::AoiPolarityRegion { .. }
                            | Transaction::ReflowRampRate { .. }
                            | Transaction::FunctionalStimulusLimit { .. }
                            | Transaction::FixtureSpringTravel { .. }
                            | Transaction::ProbeTipClearance { .. }
                            | Transaction::CouponImpedanceWitness { .. }
                            | Transaction::HdiLaserDrill { .. }
                            | Transaction::FoldPose { .. }
                            | Transaction::FlexLayerAvailability { .. }
                            | Transaction::ChannelPackageSkew { .. }
                            | Transaction::ClockDividerChain { .. }
                            | Transaction::CorrelatedTolerance { .. }
                            | Transaction::WaveformCrossing { .. }
                            | Transaction::ExperimentAcDecades { .. }
                            | Transaction::SpicePassiveValue { .. }
                            | Transaction::SpiceSubcircuit { .. }
                            | Transaction::ThermalAmbient { .. }
                            | Transaction::DcFixedCurrent { .. }
                            | Transaction::DcParallelGroup { .. }
                            | Transaction::BatteryStandbyDrain { .. }
                            | Transaction::PowerDutyProfile { .. }
                            | Transaction::RailSettling { .. }
                            | Transaction::FirmwareSignalPolarity { .. }
                            | Transaction::ConfigurationPin { .. }
                            | Transaction::BusSparseMembers { .. }
                            | Transaction::Annotation { .. }
                            | Transaction::Storage
                            | Transaction::Snapshot { .. }
                            | Transaction::Lineage { .. }
                            | Transaction::PrunePreview
                            | Transaction::Compact
                            | Transaction::Backup
                    ),
                    |p| {
                        match transaction {
                            Transaction::Status => {}
                            Transaction::CompatibilityPreview => {
                                unreachable!("preview reads the format header directly")
                            }
                            Transaction::Format => return Ok(p.format_report()),
                            Transaction::ConversionPreview { format } => {
                                return p.conversion_preview(format);
                            }
                            Transaction::History => return Ok(p.history_report()),
                            Transaction::ApproveClearanceWaiver { revision, waiver } => {
                                waiver.apply(p, revision)?;
                                return Ok(json!({"revision":p.head()}));
                            }
                            Transaction::SnapshotIdentity { revision } => {
                                return p.snapshot_identity(revision);
                            }
                            Transaction::ChangeRequestAffectedObjects {
                                revision,
                                board_id,
                                request_key,
                            } => {
                                let objects = p.change_request_affected_objects(
                                    revision,
                                    &board_id,
                                    &request_key,
                                )?;
                                return Ok(json!({
                                    "revision": revision,
                                    "board_id": board_id,
                                    "request_key": request_key,
                                    "affected_objects": objects,
                                }));
                            }
                            Transaction::BranchOrigins { revision } => {
                                return p.branch_origin_report(revision);
                            }
                            Transaction::PinReconnect { revision, match_id } => {
                                return p.pin_reconnect_report(revision, &match_id);
                            }
                            Transaction::TraceReplacement { revision, match_id } => {
                                return p.trace_replacement_report(revision, &match_id);
                            }
                            Transaction::ApprovalQuorum {
                                revision,
                                package_id,
                            } => {
                                return p.approval_quorum_report(revision, &package_id);
                            }
                            Transaction::BlockPorts { revision, instance } => {
                                return p.block_port_report(revision, &instance);
                            }
                            Transaction::BlockParameters {
                                revision,
                                template_id,
                            } => {
                                return p.block_parameter_report(revision, &template_id);
                            }
                            Transaction::BlockParameterMigration {
                                revision,
                                migration_id,
                            } => {
                                return p.block_parameter_migration_report(revision, &migration_id);
                            }
                            Transaction::PanelSerialMapping {
                                revision,
                                mapping_id,
                            } => {
                                return p.panel_serial_report(revision, &mapping_id);
                            }
                            Transaction::BoundaryScanChain { revision, chain_id } => {
                                return p.boundary_scan_chain_report(revision, &chain_id);
                            }
                            Transaction::FlyingProbeLift { revision, plan_id } => {
                                return p.flying_probe_lift_report(revision, &plan_id);
                            }
                            Transaction::CalibrationExpiry {
                                revision,
                                record_id,
                            } => {
                                return p.calibration_expiry_report(revision, &record_id);
                            }
                            Transaction::LineNozzleCompatibility {
                                revision,
                                compatibility_id,
                            } => {
                                return p.nozzle_compatibility_report(revision, &compatibility_id);
                            }
                            Transaction::PrintingPasteVolume {
                                revision,
                                estimate_id,
                            } => {
                                return p.paste_volume_report(revision, &estimate_id);
                            }
                            Transaction::PowerRedesignRehearsal {
                                revision,
                                record_id,
                            } => {
                                return p.power_redesign_report(revision, &record_id);
                            }
                            Transaction::NativeRunCoverage {
                                revision,
                                evidence_id,
                                targets,
                            } => {
                                return p.native_run_report(revision, &evidence_id, &targets);
                            }
                            Transaction::ReviewPseudonyms {
                                revision,
                                record_id,
                            } => {
                                return p.review_pseudonym_report(revision, &record_id);
                            }
                            Transaction::SearchResistanceQuery {
                                revision,
                                record_id,
                            } => {
                                return p.resistance_query_report(revision, &record_id);
                            }
                            Transaction::ReliabilityCycleExposure {
                                revision,
                                record_id,
                            } => {
                                return p.reliability_exposure_report(revision, &record_id);
                            }
                            Transaction::FailureModeCatalog {
                                revision,
                                record_id,
                            } => {
                                return p.failure_mode_catalog_report(revision, &record_id);
                            }
                            Transaction::ServiceSymptomTree {
                                revision,
                                record_id,
                            } => {
                                return p.service_symptom_tree_report(revision, &record_id);
                            }
                            Transaction::RepairToolAccess {
                                revision,
                                region_id,
                            } => {
                                return p.repair_tool_access_report(revision, &region_id);
                            }
                            Transaction::SourcingQuantityPriceBreaks {
                                revision,
                                record_id,
                            } => {
                                return p.quantity_price_break_report(revision, &record_id);
                            }
                            Transaction::InventoryStockReservation {
                                revision,
                                reservation_id,
                            } => {
                                return p.stock_reservation_report(revision, &reservation_id);
                            }
                            Transaction::LotsReelSplit { revision, split_id } => {
                                return p.reel_split_report(revision, &split_id);
                            }
                            Transaction::XrayViewAngle {
                                revision,
                                view_angle_id,
                            } => {
                                return p.view_angle_report(revision, &view_angle_id);
                            }
                            Transaction::AoiPolarityRegion {
                                revision,
                                polarity_id,
                            } => {
                                return p.polarity_region_report(revision, &polarity_id);
                            }
                            Transaction::ReflowRampRate {
                                revision,
                                ramp_limit_id,
                            } => {
                                return p.ramp_rate_report(revision, &ramp_limit_id);
                            }
                            Transaction::FunctionalStimulusLimit { revision, limit_id } => {
                                return p.functional_stimulus_report(revision, &limit_id);
                            }
                            Transaction::FixtureSpringTravel { revision, check_id } => {
                                return p.fixture_spring_report(revision, &check_id);
                            }
                            Transaction::ProbeTipClearance { revision, check_id } => {
                                return p.probe_tip_report(revision, &check_id);
                            }
                            Transaction::CouponImpedanceWitness {
                                revision,
                                witness_id,
                            } => {
                                return p.coupon_impedance_witness_report(revision, &witness_id);
                            }
                            Transaction::HdiLaserDrill { revision, drill_id } => {
                                return p.hdi_laser_drill_report(revision, &drill_id);
                            }
                            Transaction::FoldPose { revision, pose_id } => {
                                return p.fold_pose_report(revision, &pose_id);
                            }
                            Transaction::FlexLayerAvailability {
                                revision,
                                availability_id,
                            } => {
                                return p
                                    .flex_layer_availability_report(revision, &availability_id);
                            }
                            Transaction::ChannelPackageSkew {
                                revision,
                                record_id,
                            } => {
                                return p.channel_package_skew_report(revision, &record_id);
                            }
                            Transaction::ClockDividerChain { revision, chain_id } => {
                                return p.clock_divider_chain_report(revision, &chain_id);
                            }
                            Transaction::CorrelatedTolerance {
                                revision,
                                variation_id,
                            } => {
                                return p.correlated_tolerance_report(revision, &variation_id);
                            }
                            Transaction::WaveformCrossing {
                                revision,
                                crossing_id,
                            } => {
                                return p.waveform_crossing_report(revision, &crossing_id);
                            }
                            Transaction::ExperimentAcDecades { revision, sweep_id } => {
                                return p.ac_decades_report(revision, &sweep_id);
                            }
                            Transaction::SpicePassiveValue {
                                revision,
                                component,
                            } => {
                                return p.spice_passive_value_report(revision, &component);
                            }
                            Transaction::SpiceSubcircuit {
                                revision,
                                binding_id,
                            } => {
                                return p.spice_subcircuit_report(
                                    revision,
                                    &self.project,
                                    &binding_id,
                                );
                            }
                            Transaction::ThermalAmbient {
                                revision,
                                scenario_id,
                            } => {
                                return p.thermal_ambient_report(revision, &scenario_id);
                            }
                            Transaction::DcFixedCurrent {
                                revision,
                                network_id,
                                study_id,
                            } => {
                                return p.dc_fixed_current_report(revision, &network_id, &study_id);
                            }
                            Transaction::DcParallelGroup {
                                revision,
                                network_id,
                                group_id,
                            } => {
                                return p.dc_parallel_group_report(
                                    revision,
                                    &network_id,
                                    &group_id,
                                );
                            }
                            Transaction::BatteryStandbyDrain {
                                revision,
                                battery_id,
                            } => {
                                return p.battery_standby_report(revision, &battery_id);
                            }
                            Transaction::PowerDutyProfile {
                                revision,
                                budget_id,
                                duty_profile_id,
                            } => {
                                return p.power_duty_profile_report(
                                    revision,
                                    &budget_id,
                                    &duty_profile_id,
                                );
                            }
                            Transaction::RailSettling {
                                revision,
                                sequence_id,
                            } => {
                                return p.rail_settling_report(revision, &sequence_id);
                            }
                            Transaction::FirmwareSignalPolarity {
                                revision,
                                map_id,
                                signal,
                            } => {
                                return p
                                    .firmware_signal_polarity_report(revision, &map_id, &signal);
                            }
                            Transaction::ConfigurationPin {
                                revision,
                                device,
                                pin,
                            } => {
                                return p.configuration_pin_report(revision, &device, &pin);
                            }
                            Transaction::BusSparseMembers { revision, bus_id } => {
                                return p.sparse_bus_report(revision, &bus_id);
                            }
                            Transaction::Annotation { revision } => return p.annotation(revision),
                            Transaction::MergeAnnotation {
                                revision,
                                base,
                                annotation,
                            } => {
                                return p.merge_annotation(revision, base, annotation);
                            }
                            Transaction::Annotate {
                                revision,
                                annotation,
                            } => return p.annotate(revision, annotation),
                            Transaction::Descendants { revision } => {
                                return Ok(json!({
                                    "revision":revision,"children":p.direct_descendants(revision)?
                                }));
                            }
                            Transaction::PrunePreview => return p.pruning_preview(),
                            Transaction::Storage => {
                                return Ok(serde_json::to_value(p.storage_report()?)?);
                            }
                            Transaction::Snapshot { revision } => {
                                let snapshot = p.single_revision_snapshot(revision)?;
                                let path =
                                    self.output_path(&format!("snapshot-r{revision}.etch"))?;
                                publish_atomic(&path, |out| {
                                    serde_json::to_writer(out, &snapshot)?;
                                    Ok(())
                                })?;
                                return Ok(
                                    json!({"source_revision":revision,"revision":0,"native":crate::native_path::encode(&path)}),
                                );
                            }
                            Transaction::Lineage { name } => {
                                let (lineage, revision_map) =
                                    p.checkpoint_lineage_snapshot(&name)?;
                                let source_revision = p.checkpoints()[&name];
                                let path =
                                    self.output_path(&format!("lineage-r{source_revision}.etch"))?;
                                publish_atomic(&path, |out| {
                                    serde_json::to_writer(out, &lineage)?;
                                    Ok(())
                                })?;
                                return Ok(json!({
                                    "source_revision":source_revision,"revision":lineage.head(),
                                    "revision_map":revision_map,"native":crate::native_path::encode(&path)
                                }));
                            }
                            Transaction::Compact => {
                                let (copy, revision_map) = p.compacted_copy()?;
                                let path =
                                    self.output_path(&format!("compacted-r{}.etch", p.head()))?;
                                publish_atomic(&path, |out| {
                                    serde_json::to_writer(out, &copy)?;
                                    Ok(())
                                })?;
                                return Ok(json!({
                                    "source_revision":p.head(),"revision":copy.head(),
                                    "revision_map":revision_map,"native":crate::native_path::encode(&path)
                                }));
                            }
                            Transaction::Backup => {
                                let path =
                                    self.output_path(&format!("backup-r{}.zip", p.head()))?;
                                publish_atomic(&path, |out| {
                                    crate::project::backup::write_bundle(out, p)
                                })?;
                                return Ok(
                                    json!({"revision": p.head(), "backup": crate::native_path::encode(&path)}),
                                );
                            }
                            Transaction::VerifyBackup { .. }
                            | Transaction::RestoreBackup { .. }
                            | Transaction::RestorePublication { .. }
                            | Transaction::Deduplicate { .. }
                            | Transaction::ConvertMinimum { .. }
                            | Transaction::RetentionPreview { .. }
                            | Transaction::CompactCopy { .. }
                            | Transaction::HistoryBundle { .. }
                            | Transaction::BundleHistory { .. }
                            | Transaction::CompareHistory { .. } => {
                                unreachable!(
                                    "artifact transactions are handled without opening the project"
                                )
                            }
                            Transaction::Metadata { .. }
                            | Transaction::Audit { .. }
                            | Transaction::Pending
                            | Transaction::RecoverPending { .. } => {
                                unreachable!("audit reads the saved file directly")
                            }
                            Transaction::Checkpoint { revision, name } => {
                                p.checkpoint(revision, name)?
                            }
                            Transaction::Restore { revision, name } => {
                                let checkpoint_revision = p.restore_with_origin(revision, &name)?;
                                return Ok(json!({
                                    "revision":p.head(),"checkpoints":p.checkpoints(),
                                    "parent_revision":revision,"checkpoint_revision":checkpoint_revision,
                                    "checkpoint":name,
                                }));
                            }
                            Transaction::Undo { revision } => p.undo(revision)?,
                        }
                        Ok(json!({"revision":p.head(),"checkpoints":p.checkpoints()}))
                    },
                )
            }
            "export" => {
                let mut input = input;
                if let Some(directory) = input
                    .as_object_mut()
                    .and_then(|fields| fields.remove("workflow_directory"))
                {
                    if input["format"] != "fab"
                        || input.as_object().is_none_or(|fields| {
                            fields
                                .keys()
                                .any(|key| !matches!(key.as_str(), "format" | "revision"))
                        })
                    {
                        return Err("workflow_directory requires only fabrication format and explicit revision".into());
                    }
                    let revision = input["revision"]
                        .as_u64()
                        .ok_or("workflow_directory requires an explicit revision")?;
                    return self.complete_workflow(revision, &args::<PathBuf>(directory)?);
                }
                if let Some(directory) = input
                    .as_object_mut()
                    .and_then(|fields| fields.remove("publish_directory"))
                {
                    return self.publish_export(input, &args::<PathBuf>(directory)?);
                }
                let Export {
                    kicad_version,
                    revision,
                    panel,
                    format,
                    side,
                    inner_layer,
                    board_only,
                    experimental,
                    ratsnest,
                    variant,
                    release,
                    issue_ledger,
                    member_digests,
                    verification_report,
                    stencil,
                    sheet,
                    uncoupled_pair,
                    probe_pad,
                    schematic_net,
                    erc_pin,
                    render,
                } = args(input)?;
                if (schematic_net.is_some() || erc_pin.is_some())
                    && !matches!(format, Some(ExportFormat::Schematic))
                {
                    return Err("schematic_net requires schematic SVG output".into());
                }
                if probe_pad.is_some() && !matches!(format, Some(ExportFormat::Svg)) {
                    return Err("probe_pad requires an SVG copper preview".into());
                }
                if let Some(pair) = &uncoupled_pair {
                    crate::model::id(pair)?;
                    if !matches!(format, Some(ExportFormat::Svg)) {
                        return Err("uncoupled_pair requires an SVG copper preview".into());
                    }
                }
                if let Some(settings) = &render {
                    if !matches!(format, Some(ExportFormat::Glb)) {
                        return Err("render settings require GLB output".into());
                    }
                    settings.dimensions(1.6)?;
                }
                if sheet.is_some()
                    && !matches!(
                        format,
                        Some(ExportFormat::Schematic | ExportFormat::SchematicPrint)
                    )
                {
                    return Err("sheet selection requires schematic output".into());
                }
                let board_preview = matches!(
                    format,
                    None | Some(ExportFormat::Preview | ExportFormat::Svg)
                );
                if inner_layer.is_some() && (!board_preview || side.is_some() || ratsnest) {
                    return Err(
                        "inner_layer requires a PNG or SVG preview without side or ratsnest".into(),
                    );
                }
                let aperture_preview =
                    matches!(format, Some(ExportFormat::Mask | ExportFormat::Paste));
                if matches!(format, Some(ExportFormat::Panel)) {
                    let panel = panel.ok_or("panel export requires grid options")?;
                    return with_project(&self.project, false, |project| {
                        let snapshot = Snapshot::select(project, revision)?;
                        let suffix = crate::fab::variant_suffix(variant.as_deref());
                        let path =
                            self.output_path(&format!("panel-r{}{suffix}.zip", snapshot.revision))?;
                        panel.publish(snapshot, variant.as_deref(), stencil, &path)
                    });
                }
                if panel.is_some() {
                    return Err("panel options require a panel export".into());
                }
                let fab = matches!(format, Some(ExportFormat::Fab));
                if release && !fab {
                    return Err("release mode requires a fabrication export".into());
                }
                if issue_ledger && !fab {
                    return Err("draft issue ledger requires a fabrication export".into());
                }
                if member_digests && !fab {
                    return Err("member digests require a fabrication export".into());
                }
                if verification_report && !fab {
                    return Err("artwork verification report requires a fabrication export".into());
                }
                if stencil && !fab {
                    return Err("stencil requires a fabrication export".into());
                }
                if variant.is_some()
                    && !(fab
                        || matches!(
                            format,
                            Some(
                                ExportFormat::Paste
                                    | ExportFormat::Insertion
                                    | ExportFormat::Polarity
                            )
                        ))
                {
                    return Err("variant requires a fabrication, insertion, or paste output".into());
                }
                if (ratsnest && !board_preview)
                    || (side.is_some() && !(board_preview || aperture_preview))
                {
                    return Err(
                        "side requires a preview, and ratsnest requires a PCB preview".into(),
                    );
                }
                if aperture_preview && side.is_none() {
                    return Err("mask and paste previews require a side".into());
                }
                let side_suffix = match side {
                    Some(Side::Top) => "-top",
                    Some(Side::Bottom) => "-bottom",
                    None => "",
                };
                let suffix = format!("{side_suffix}{}", if ratsnest { "-ratsnest" } else { "" });
                if matches!(format, Some(ExportFormat::Step | ExportFormat::Blend)) != experimental
                {
                    return Err("STEP and BLEND require experimental opt-in".into());
                }
                let solid = match format {
                    Some(ExportFormat::Stl) => Some(crate::visual::solid::Format::Stl),
                    Some(ExportFormat::Obj) => Some(crate::visual::solid::Format::Obj),
                    Some(ExportFormat::ThreeMf) => Some(crate::visual::solid::Format::ThreeMf),
                    Some(ExportFormat::Step) => Some(crate::visual::solid::Format::Step),
                    Some(ExportFormat::Blend) => Some(crate::visual::solid::Format::Blend),
                    _ => None,
                };
                if board_only && solid.is_none() {
                    return Err("board_only requires a mesh export format".into());
                }
                if kicad_version.is_some() && !matches!(format, Some(ExportFormat::KicadPcb)) {
                    return Err("KiCad version requires a KiCad board export".into());
                }
                with_project(&self.project, false, |project| {
                    if fab {
                        let options = crate::fab::Options {
                            variant: variant.as_deref(),
                            issue_ledger,
                            member_digests,
                            stencil,
                            verification_report,
                        };
                        let bundle = Bundle::build_with_options(
                            Snapshot::select(project, revision)?,
                            options,
                        )?;
                        if release {
                            bundle.require_ready()?;
                        }
                        return bundle.publish(&self.output_path(&bundle.filename())?);
                    }
                    let revision = revision.unwrap_or_else(|| project.head());
                    if matches!(format, Some(ExportFormat::Polarity)) {
                        let board = project.board(revision)?;
                        let selection =
                            crate::fab::assembly::Variant::select(board, variant.as_deref())?;
                        let suffix = crate::fab::variant_suffix(variant.as_deref());
                        let path =
                            self.output_path(&format!("polarity-r{revision}{suffix}.svg"))?;
                        let svg = crate::fab::assembly::polarity_svg(board, selection)?;
                        crate::project::publish_atomic(&path, |out| {
                            std::io::Write::write_all(out, svg.as_bytes())?;
                            Ok(())
                        })?;
                        return Ok(
                            json!({"revision":revision,"variant":variant,"svg":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::Insertion)) {
                        let board = project.board(revision)?;
                        let selection =
                            crate::fab::assembly::Variant::select(board, variant.as_deref())?;
                        let suffix = crate::fab::variant_suffix(variant.as_deref());
                        let path =
                            self.output_path(&format!("insertion-r{revision}{suffix}.csv"))?;
                        let table = crate::fab::assembly::insertion_list(
                            board,
                            selection,
                            variant.as_deref(),
                        );
                        crate::project::publish_atomic(&path, |out| {
                            std::io::Write::write_all(out, table.as_bytes())?;
                            Ok(())
                        })?;
                        return Ok(
                            json!({"revision":revision,"variant":variant,"csv":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(
                        format,
                        Some(ExportFormat::KicadPcb | ExportFormat::KicadFootprints)
                    ) {
                        let board = project.board(revision)?;
                        return if matches!(format, Some(ExportFormat::KicadPcb)) {
                            let path = self.output_path(&format!("board-r{revision}.kicad_pcb"))?;
                            crate::kicad_export::board(board, revision, &path, kicad_version)
                        } else {
                            let path =
                                self.output_path(&format!("footprints-r{revision}-kicad.zip"))?;
                            crate::kicad_export::library(board, revision, &path)
                        };
                    }
                    if let (true, Some(side)) = (aperture_preview, side) {
                        let board = project.board(revision)?;
                        let (layer, openings) = if matches!(format, Some(ExportFormat::Paste)) {
                            let selected =
                                crate::fab::assembly::Variant::select(board, variant.as_deref())?;
                            let mut stencil = crate::apertures::Stencil::build(board, selected)?;
                            ("paste", stencil.layers.remove(&side).unwrap_or_default())
                        } else {
                            ("mask", crate::apertures::mask(board, side).collect())
                        };
                        let variant_suffix = crate::fab::variant_suffix(variant.as_deref());
                        let path = self.output_path(&format!(
                            "board-r{revision}-{layer}{suffix}{variant_suffix}.svg"
                        ))?;
                        crate::visual::svg::save_apertures(board, &path, side, layer, openings)?;
                        return Ok(
                            json!({"revision":revision,"svg":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::SchematicPrint)) {
                        let suffix = sheet.as_ref().map_or(String::new(), |address| {
                            format!("-{:x}", Sha256::digest(address.as_bytes()))
                        });
                        let path =
                            self.output_path(&format!("schematic-print-r{revision}{suffix}.zip"))?;
                        let pages = crate::schematic::save_print_tiles(
                            project.board(revision)?,
                            &path,
                            sheet.as_deref(),
                        )?;
                        return Ok(
                            json!({"revision":revision,"zip":crate::native_path::encode(&path),"index":"print.html","pages":pages}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::ElectricalContractEvidence)) {
                        let path = self.output_path(&format!(
                            "electrical-contract-evidence-r{revision}.zip"
                        ))?;
                        let manifest =
                            project.export_electrical_contracts_evidence(revision, &path)?;
                        return Ok(
                            json!({"revision":revision,"zip":crate::native_path::encode(&path),"manifest":manifest}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::ElectricalContracts)) {
                        let path =
                            self.output_path(&format!("electrical-contracts-r{revision}.json"))?;
                        project.export_electrical_contracts_report(revision, &path)?;
                        return Ok(
                            json!({"revision":revision,"report":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::SchematicHierarchy)) {
                        let path =
                            self.output_path(&format!("schematic-hierarchy-r{revision}.zip"))?;
                        let sheets =
                            crate::schematic::save_hierarchy(project.board(revision)?, &path)?;
                        return Ok(
                            json!({"revision":revision,"zip":crate::native_path::encode(&path),"index":"index.html","sheets":sheets}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::Schematic)) {
                        let name = sheet.as_deref().map_or_else(
                            || schematic_svg_filename(revision),
                            |sheet| {
                                if sheet.starts_with("root/") {
                                    let digest = Sha256::digest(sheet.as_bytes());
                                    format!("schematic-instance-r{revision}-{digest:x}.svg")
                                } else {
                                    format!("schematic-{sheet}-r{revision}.svg")
                                }
                            },
                        );
                        let name = schematic_net.as_ref().map_or(name.clone(), |net| {
                            let digest = Sha256::digest(net.as_bytes());
                            format!("{}-net-{digest:x}.svg", name.trim_end_matches(".svg"))
                        });
                        let name = erc_pin.as_ref().map_or(name.clone(), |pin| {
                            let digest = Sha256::digest(pin.as_bytes());
                            format!("{}-erc-{digest:x}.svg", name.trim_end_matches(".svg"))
                        });
                        let path = self.output_path(&name)?;
                        crate::schematic::save(
                            project.board(revision)?,
                            &path,
                            sheet.as_deref(),
                            schematic_net.as_deref(),
                            erc_pin.as_deref(),
                        )?;
                        return Ok(
                            json!({"revision":revision,"svg":crate::native_path::encode(&path)}),
                        );
                    }
                    if let Some(solid) = solid {
                        let path = self.output_path(&solid.filename(revision, board_only))?;
                        let board = project.board(revision)?;
                        let catalogs = if board_only {
                            Vec::new()
                        } else {
                            self.model_catalogs(board)
                        };
                        return solid.save(board, revision, board_only, &path, &catalogs);
                    }
                    let inner = inner_layer
                        .as_deref()
                        .map(|name| -> Result<usize> {
                            project
                                .board(revision)?
                                .inner_copper_layers
                                .iter()
                                .position(|layer| layer == name)
                                .ok_or_else(|| format!("unknown inner copper layer {name}").into())
                        })
                        .transpose()?;
                    let suffix = match inner {
                        Some(index) => format!("-copper-L{}", index + 2),
                        None => suffix,
                    };
                    if matches!(format, Some(ExportFormat::StackupSvg)) {
                        let svg = crate::stackup::cross_section(project.board(revision)?)?;
                        let path = self.output_path(&format!("stackup-r{revision}.svg"))?;
                        crate::project::publish_atomic(&path, |out| {
                            std::io::Write::write_all(out, svg.as_bytes())?;
                            Ok(())
                        })?;
                        return Ok(
                            json!({"revision":revision,"svg":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(format, Some(ExportFormat::Svg)) {
                        let board = project.board(revision)?;
                        let pair_suffix = uncoupled_pair
                            .as_ref()
                            .map_or(String::new(), |pair| format!("-pair-{pair}"));
                        let probe_suffix = if let Some(pad) = &probe_pad {
                            board.pad(pad)?;
                            format!("-probe-{:x}", Sha256::digest(pad.as_bytes()))
                        } else {
                            String::new()
                        };
                        let path = self.output_path(&board_svg_filename(
                            revision,
                            &suffix,
                            &pair_suffix,
                            &probe_suffix,
                        ))?;
                        crate::visual::svg::save(
                            board,
                            &path,
                            side,
                            inner,
                            ratsnest,
                            crate::visual::svg::Overlays {
                                movement: None,
                                courtyards: None,
                                pair: uncoupled_pair.as_deref(),
                                probe: probe_pad.as_deref(),
                            },
                        )?;
                        return Ok(
                            json!({"revision":revision,"svg":crate::native_path::encode(&path)}),
                        );
                    }
                    if matches!(
                        format,
                        Some(ExportFormat::Glb | ExportFormat::MechanicalGlb)
                    ) {
                        let review = matches!(format, Some(ExportFormat::MechanicalGlb));
                        let suffix = if review { "-mechanical" } else { "" };
                        let board = project.board(revision)?;
                        let path = self.output_path(&format!("board-r{revision}{suffix}.glb"))?;
                        let report =
                            self.output_path(&format!("board-r{revision}{suffix}-glb.json"))?;
                        if let Some(settings) = render {
                            let path =
                                self.output_path(&format!("board-r{revision}-render.glb"))?;
                            let report =
                                self.output_path(&format!("board-r{revision}-render.json"))?;
                            return crate::visual::glb::studio::save(
                                board,
                                revision,
                                &path,
                                &report,
                                &self.model_catalogs(board),
                                &settings,
                            );
                        }
                        crate::visual::glb::save(
                            board,
                            revision,
                            &path,
                            &report,
                            &self.model_catalogs(board),
                            review,
                        )?;
                        return Ok(
                            json!({"revision":revision,"glb":crate::native_path::encode(&path),"report":crate::native_path::encode(&report)}),
                        );
                    }
                    let png = self.output_path(&format!("board-r{revision}{suffix}.png"))?;
                    let native = self.output_path(&format!("board-r{revision}.etch"))?;
                    export::save_face(project, revision, &png, &native, side, inner, ratsnest)
                })
            }
            _ => Err(format!("unknown tool {name}").into()),
        }
    }

    fn ratsnest(&self, board: &Board, revision: u64, net: Option<&str>) -> Result<Value> {
        let nest = crate::ratsnest::Ratsnest::new(board);
        let nets = if let Some(net) = net {
            board.require_net(net)?;
            [(net, nest.net(net))].into()
        } else {
            nest.nets()
        };
        let report = self.write_report(
            "ratsnest",
            revision,
            &serde_json::to_vec(&json!({"revision":revision,"nets":nets}))?,
        )?;
        let mut summary = serde_json::to_value(crate::ratsnest::metrics(&nets))?;
        summary["revision"] = json!(revision);
        summary["report"] = crate::native_path::encode(&report);
        Ok(summary)
    }

    fn placement(
        &self,
        board: &Board,
        revision: u64,
        movement: Option<&Move>,
        trial: Option<router::Options>,
        preview_route_endpoints: bool,
        limits: Option<&placement::layout_limits::PlacementLimits>,
    ) -> Result<Value> {
        let Some(movement) = movement else {
            let courtyards = placement::courtyards(board);
            let mut details = json!({"revision":revision,"courtyards":courtyards});
            if !board.placement_groups.is_empty() {
                details["groups"] = json!(board.placement_groups);
            }
            if !board.placement_constraints.is_empty() {
                details["constraint_conflicts"] =
                    placement::constraints::conflicts(&courtyards.issues);
            }
            details["clearance_review"] = placement::layout_review::report(board, &courtyards)?;
            details["edge_distances"] = placement::edge_distances(board, &courtyards);
            let nets = crate::ratsnest::Ratsnest::new(board);
            details["placement_cost"] = placement::cost_by_net(&nets.nets());
            details["decoupling"] = placement::constraints::decoupling_cost(board);
            let mut summary = json!({"revision":revision,"issue_count":courtyards.issues.len(),
                "missing_courtyards":courtyards.missing,"outline_present":board.outline.is_some()});
            if !board.locked_components.is_empty() {
                details["locked_components"] = json!(board.locked_components);
                summary["locked_components"] = json!(board.locked_components);
            }
            summary["report"] = crate::native_path::encode(&self.write_report(
                "placement",
                revision,
                &serde_json::to_vec(&details)?,
            )?);
            return Ok(summary);
        };
        let (after, mut affected, detached) = placement::candidate(board, movement)?;
        let old_courtyards = placement::courtyards(board);
        let courtyards = placement::courtyards(&after);
        let before_ratsnest = crate::ratsnest::Ratsnest::new(board);
        let after_ratsnest = crate::ratsnest::Ratsnest::new(&after);
        for pour in board.pour.iter().chain(board.pours.values()) {
            if board.nets.contains_key(&pour.net)
                && before_ratsnest.net(&pour.net).groups != after_ratsnest.net(&pour.net).groups
            {
                affected.insert(pour.net.clone());
            }
        }
        let before = affected
            .iter()
            .map(|net| (net.as_str(), before_ratsnest.net(net)))
            .collect();
        let next = affected
            .iter()
            .map(|net| (net.as_str(), after_ratsnest.net(net)))
            .collect();
        let pad_prefix = format!("{}.", movement.id);
        let hole_prefix = format!("hole/{}.hole.", movement.id);
        let issues_after = crate::geometry::check(&after);
        let route_obstacles =
            crate::route_edit::placement_obstacles(board, &issues_after, &movement.id);
        let copper_edge: Vec<_> = issues_after
            .into_iter()
            .filter(|issue| {
                issue.code == "board_edge"
                    && issue
                        .items
                        .iter()
                        .any(|item| item.starts_with(&pad_prefix) || item.starts_with(&hole_prefix))
            })
            .collect();
        let moves = placement::moves(board, &after);
        let mut detail = json!({
            "revision":revision,"component":movement.id,"moves":moves,"courtyards":courtyards,
            "before_courtyards":old_courtyards,
            "net_changes":placement::estimate_delta(&before,&next),
            "remaining":{"before":crate::ratsnest::metrics(&before_ratsnest.nets()),
                "after":crate::ratsnest::metrics(&after_ratsnest.nets())},
            "copper_edge":copper_edge,"locked_pad_conflicts":detached
        });
        let keepout_blockers: Vec<_> = courtyards
            .issues
            .iter()
            .filter(|issue| {
                issue.code == "courtyard_keepout"
                    && issue.items.first().is_some_and(|item| item == &movement.id)
            })
            .filter_map(|issue| {
                let rule = issue.items.get(1)?.strip_prefix("keepout/")?;
                Some(json!({"kind":"component_keepout","rule":rule,
                    "component":movement.id,"side":issue.side,"issue":issue.code}))
            })
            .collect();
        if !keepout_blockers.is_empty() {
            detail["placement_blocked"] = json!(true);
            detail["keepout_blockers"] = json!(keepout_blockers);
        }
        if !route_obstacles.is_empty() {
            detail["route_obstacles"] = json!(route_obstacles);
        }
        if preview_route_endpoints {
            detail["route_endpoint_adjustments"] =
                placement::preview_routed_move(board, &after, &movement.id)?;
        }
        if let Some(limits) = limits {
            detail["placement_limits"] = limits.check(board, &after, &courtyards, &movement.id)?;
        }
        if movement.has_measured_coordinates() || movement.anchor_pad().is_some() {
            let component = &after.components[&movement.id];
            let pads: std::collections::BTreeMap<_, _> = component
                .pads
                .iter()
                .filter(|(name, _)| !component.mechanical_pads.contains(*name))
                .map(|(name, pad)| (name, placement::pad_center(pad)))
                .collect();
            if let Some(anchor_pad) = movement.anchor_pad() {
                detail["anchor_pad"] = json!(anchor_pad);
            }
            detail["pad_centers_after_um"] = json!(pads);
        }
        if !after.placement_constraints.is_empty() {
            let conflicts =
                placement::constraints::conflicts_for_component(&courtyards.issues, &movement.id);
            if !conflicts["smallest_conflict"].is_null() {
                detail["placement_blocked"] = json!(true);
            }
            detail["constraint_conflicts"] = conflicts;
        }
        if let Some(options) = trial {
            detail["trial"] = json!({"before":placement::trial(board, options)?,
                "after":placement::trial(&after, options)?, "search_budget":options.limits()});
        }
        detail["clearance_review"] = placement::layout_review::report(&after, &courtyards)?;
        let mut dimensions = movement.dimensions(&after.components[&movement.id]);
        dimensions["findings"] = json!({
            "courtyards":courtyards.issues.iter().filter(|issue|
                issue.items.iter().any(|item| item == &movement.id)).collect::<Vec<_>>(),
            "copper_edge":detail["copper_edge"],
            "locked_pad_conflicts":detail["locked_pad_conflicts"],
            "route_obstacles":route_obstacles
        });
        detail["dimensions"] = dimensions;
        let report = self.write_report("move", revision, &serde_json::to_vec(&detail)?)?;
        let mut summary = json!({"revision":revision,"component":movement.id,
            "affected_nets":affected,"issue_count":courtyards.issues.len(),
            "copper_edge_issues":copper_edge.len(),"missing_courtyards":courtyards.missing,
            "outline_present":board.outline.is_some(),
            "lock_conflicts":detached.len(),"report":crate::native_path::encode(&report)});
        summary["remaining_connections_delta"] = json!(
            detail["remaining"]["after"]["connections"]
                .as_i64()
                .unwrap_or(0)
                - detail["remaining"]["before"]["connections"]
                    .as_i64()
                    .unwrap_or(0)
        );
        if trial.is_some() {
            summary["trial"] = trial_summary(&detail["trial"]["before"], &detail["trial"]["after"]);
        }
        if after.outline.is_some() {
            let name = report
                .file_stem()
                .expect("report has a filename")
                .to_string_lossy();
            let svg = self.output_path(&format!("{name}.svg"))?;
            crate::visual::svg::save(
                &after,
                &svg,
                None,
                None,
                true,
                crate::visual::svg::Overlays {
                    movement: movement.has_measured_coordinates().then(|| {
                        (
                            movement.id.as_str(),
                            board.components[&movement.id].at,
                            after.components[&movement.id].at,
                        )
                    }),
                    courtyards: Some(&courtyards),
                    ..Default::default()
                },
            )?;
            summary["svg"] = json!(svg);
        }
        Ok(summary)
    }

    fn publish_fabrication_comparison_evidence(
        &self,
        left: Vec<u8>,
        right: Vec<u8>,
        report: &Value,
    ) -> Result<Value> {
        let request =
            json!({"view":"fabrication_bundle","bundle":"left.zip","other_bundle":"right.zip"});
        let report_bytes = serde_json::to_vec_pretty(report)?;
        let manifest = json!({"schema_version":1,"sources":report["source_packages"],
        "members":{
            "left.zip":format!("{:x}",Sha256::digest(&left)),
            "right.zip":format!("{:x}",Sha256::digest(&right)),
            "review.json":format!("{:x}",Sha256::digest(&report_bytes))
        }});
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        let digest = Sha256::digest(&manifest);
        let path = self.output_path(&format!("fabrication-comparison-{digest:x}.zip"))?;
        let members = std::collections::BTreeMap::from([
            ("manifest.json".into(), manifest),
            ("left.zip".into(), left),
            ("right.zip".into(), right),
            ("request.json".into(), serde_json::to_vec_pretty(&request)?),
            ("review.json".into(), report_bytes),
        ]);
        crate::fab::publish_binary_archive(&path, &members)?;
        Ok(crate::native_path::encode(&path))
    }

    fn publish_fabrication_evidence(
        &self,
        project: &crate::project::Project,
        revision: u64,
        mut request: Value,
        report: &Value,
        archive: Vec<u8>,
        archive_path: &Path,
    ) -> Result<Value> {
        let snapshot = project.single_revision_snapshot(revision)?;
        let fields = request
            .as_object_mut()
            .ok_or("fabrication evidence request must be an object")?;
        fields.remove("fabrication_evidence");
        fields.insert("revision".into(), json!(0));
        let publication = &report["fabrication_publication"];
        let mut publication_receipt = None;
        let archive_member = if publication["status"] == "verified" {
            let file = publication["file"]
                .as_str()
                .ok_or("missing verified archive member name")?;
            let receipt = publication["receipt"]
                .as_str()
                .ok_or("missing verified receipt name")?;
            publication_receipt = Some((
                format!("publication/{receipt}"),
                crate::workspace::publication::archive_receipt(archive_path, &archive)?,
            ));
            format!("publication/{file}")
        } else {
            "fabrication.zip".into()
        };
        fields.insert("bundle".into(), json!(archive_member));
        let request = serde_json::to_vec_pretty(&request)?;
        let report = serde_json::to_vec_pretty(report)?;
        let mut manifest = json!({"schema_version":1,"source":project.snapshot_identity(revision)?,"replay_revision":0,
            "snapshot":"project.etch","request":"request.json","report":"review.json","fabrication_archive":archive_member,
            "fabrication_sha256":format!("{:x}",Sha256::digest(&archive)),
            "request_sha256":format!("{:x}",Sha256::digest(&request)),
            "report_sha256":format!("{:x}",Sha256::digest(&report))});
        if let Some((name, receipt)) = &publication_receipt {
            manifest["publication_receipt"] = json!({"member":name,
                "sha256":format!("{:x}",Sha256::digest(receipt))});
        }
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        let digest = Sha256::digest(&manifest);
        let mut members = std::collections::BTreeMap::from([
            ("manifest.json".into(), manifest),
            ("project.etch".into(), serde_json::to_vec(&snapshot)?),
            ("request.json".into(), request),
            ("review.json".into(), report),
            (archive_member, archive),
        ]);
        if let Some((name, receipt)) = publication_receipt {
            members.insert(name, receipt);
        }
        let destination =
            self.output_path(&format!("fabrication-evidence-r{revision}-{digest:x}.zip"))?;
        crate::fab::publish_binary_archive(&destination, &members)?;
        Ok(crate::native_path::encode(&destination))
    }

    fn inspect_revision_record(
        &self,
        project: &crate::project::Project,
        revision: u64,
        view: &str,
        request: Option<RevisionRecordRequest>,
        evaluate: fn(&crate::project::Project, u64, &str) -> Result<Value>,
    ) -> Result<Value> {
        let request = request.ok_or_else(|| format!("inspection requires {view}"))?;
        let mut report = evaluate(project, revision, &request.id)?;
        report["source"] = project.snapshot_identity(revision)?;
        if let Some(old) = request.against {
            if request.evidence {
                return Err(format!(
                    "{} evidence requires one selected revision",
                    view.replace('_', " ")
                )
                .into());
            }
            let mut previous = evaluate(project, old, &request.id)?;
            previous["source"] = project.snapshot_identity(old)?;
            return Ok(json!({"old":previous,"new":report}));
        }
        if request.evidence {
            let replay = json!({"view":view,(view):{"id":request.id}});
            report["evidence"] = self.publish_review_evidence(
                &view.replace('_', "-"),
                project,
                revision,
                replay,
                serde_json::to_string_pretty(&report)?,
            )?;
        }
        Ok(report)
    }

    fn publish_review_evidence(
        &self,
        kind: &str,
        project: &crate::project::Project,
        revision: u64,
        request: Value,
        report: String,
    ) -> Result<Value> {
        self.publish_review_evidence_with_source(kind, project, revision, request, report, None)
    }

    fn publish_review_evidence_with_source(
        &self,
        kind: &str,
        project: &crate::project::Project,
        revision: u64,
        request: Value,
        report: String,
        source: Option<(&str, Vec<u8>)>,
    ) -> Result<Value> {
        self.publish_review_archive(
            kind,
            project,
            revision,
            request,
            report,
            ReviewArchiveInputs::Single(source),
        )
    }

    fn publish_review_archive(
        &self,
        kind: &str,
        project: &crate::project::Project,
        revision: u64,
        mut request: Value,
        report: String,
        inputs: ReviewArchiveInputs<'_>,
    ) -> Result<Value> {
        let fields = request
            .as_object_mut()
            .ok_or("review request must be an object")?;
        fields.remove("layout_review_evidence");
        fields.remove("instruction_evidence");
        fields.remove("footprint_upgrade_evidence");
        fields.remove("footprint_review_evidence");
        fields.remove("pin_remap_evidence");
        fields.remove("pour_evidence");
        fields.remove("route_evidence");
        fields.remove("rules_evidence");
        let assembly_lineage =
            fields.remove("assembly_variant_evidence") == Some(Value::Bool(true));
        let requested_lineage = fields.remove("preserve_source_lineage") == Some(Value::Bool(true));
        let replay_lineage = assembly_lineage || requested_lineage;
        let against = fields.get("against").and_then(Value::as_u64);
        let (mut snapshot, revision_map) = if replay_lineage {
            if against.is_some() {
                return Err("assembly variant evidence requires a single selected revision".into());
            }
            let (snapshot, revisions) = project.revision_lineage_snapshot(revision)?;
            (snapshot, Some(revisions))
        } else {
            (
                project.single_revision_snapshot(against.unwrap_or(revision))?,
                None,
            )
        };
        let mut replay_revision = snapshot.head();
        if against.is_some() {
            let selected = project.board(revision)?;
            snapshot.apply(0, |board| {
                *board = selected.clone();
                Ok(())
            })?;
            replay_revision = snapshot.head();
            fields.insert("against".into(), json!(0));
        }
        fields.insert("revision".into(), json!(replay_revision));
        let mut manifest = json!({"schema_version":1,
            "source":project.snapshot_identity(revision)?,"replay_revision":replay_revision,
            "snapshot":"project.etch","request":"request.json","report":"review.json",
            "review_sha256":format!("{:x}",Sha256::digest(report.as_bytes()))});
        if let ReviewArchiveInputs::Single(Some((name, bytes))) = &inputs {
            manifest["local_input"] = json!({"member":name,
                "sha256":format!("{:x}",Sha256::digest(bytes))});
        }
        if let ReviewArchiveInputs::Files(files) = &inputs {
            manifest["local_inputs"] =
                json!(files.iter().map(|(name,bytes)|
                (name,json!({"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))})))
                .collect::<std::collections::BTreeMap<_,_>>());
        }
        if let Some(revisions) = revision_map {
            manifest["source_to_replay_revisions"] = json!(revisions);
        }
        if let Some(against) = against {
            manifest["baseline_source"] = project.snapshot_identity(against)?;
            manifest["replay_baseline"] = json!(0);
        }
        let members = std::collections::BTreeMap::from([
            (
                "manifest.json".into(),
                serde_json::to_string_pretty(&manifest)?,
            ),
            ("project.etch".into(), serde_json::to_string(&snapshot)?),
            (
                "request.json".into(),
                serde_json::to_string_pretty(&request)?,
            ),
            ("review.json".into(), report),
        ]);
        let digest = Sha256::digest(serde_json::to_vec(&members)?);
        let destination = self.output_path(&format!("{kind}-r{revision}-{digest:x}.zip"))?;
        let captured = match inputs {
            ReviewArchiveInputs::Single(None) => None,
            ReviewArchiveInputs::Single(Some((name, bytes))) => {
                Some(std::collections::BTreeMap::from([(name.into(), bytes)]))
            }
            ReviewArchiveInputs::Files(files) => Some(files),
        };
        if let Some(files) = captured {
            let mut binary: std::collections::BTreeMap<_, _> = members
                .into_iter()
                .map(|(name, contents)| (name, contents.into_bytes()))
                .collect();
            for (name, bytes) in files {
                let root = name.split('/').next().unwrap_or(&name);
                if [
                    "manifest.json",
                    "project.etch",
                    "request.json",
                    "review.json",
                ]
                .iter()
                .any(|reserved| root.eq_ignore_ascii_case(reserved))
                {
                    return Err(format!(
                        "local evidence source conflicts with reserved archive member {name:?}"
                    )
                    .into());
                }
                binary.insert(name, bytes);
            }
            crate::fab::publish_binary_archive(&destination, &binary)?;
        } else {
            crate::fab::publish_archive(&destination, &members)?;
        }
        Ok(crate::native_path::encode(&destination))
    }

    fn compare(
        &self,
        before: &Board,
        against: u64,
        after: &Board,
        revision: u64,
        options: CompareOptions<'_>,
    ) -> Result<Value> {
        let diff = options
            .copper_diff
            .map(|layer| crate::visual::svg::diff::render(before, after, layer))
            .transpose()?;
        let silk_diff = options
            .silk_diff
            .map(|side| crate::visual::svg::diff::render_silkscreen(before, after, side))
            .transpose()?;
        let schematic_diff = options
            .schematic_diff
            .then(|| crate::schematic::diff(before, against, after, revision))
            .transpose()?;
        let old_courtyards = placement::courtyards(before);
        let new_courtyards = placement::courtyards(after);
        let old_ratsnest = crate::ratsnest::Ratsnest::new(before);
        let new_ratsnest = crate::ratsnest::Ratsnest::new(after);
        let old_nets = old_ratsnest.nets();
        let new_nets = new_ratsnest.nets();
        let old_count = crate::ratsnest::metrics(&old_nets).connections;
        let new_count = crate::ratsnest::metrics(&new_nets).connections;
        let moves = placement::moves(before, after);
        let displacements = before
            .components
            .iter()
            .filter_map(|(reference, entry)| {
                let next = after.components.get(reference)?;
                let delta = [0, 1].map(|axis| i64::from(next.at[axis]) - i64::from(entry.at[axis]));
                (delta != [0, 0]).then_some((reference, delta))
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut summary = json!({"revision":revision,"against":against,"changed_footprints":moves.len(),
            "remaining_connections_delta":new_count as i64 - old_count as i64,
            "before":placement_summary(&old_nets,&old_courtyards,before),
            "after":placement_summary(&new_nets,&new_courtyards,after)});
        let mut report = json!({"summary":summary,"moves":moves,"placement_displacements_um":displacements,
            "courtyards":{"before":old_courtyards,"after":new_courtyards},
            "nets":placement::estimate_delta(&old_nets,&new_nets)});
        report["placement_findings"] =
            dry_run::compare_issues(&old_courtyards.issues, &new_courtyards.issues, true)?;
        if let Some(options) = options.trial {
            let before = placement::trial(before, options)?;
            let after = placement::trial(after, options)?;
            report["trial"] = json!({"before":before,"after":after,
                "search_budget":options.limits()});
            summary["trial"] = trial_summary(&before, &after);
        }
        if let Some((svg, details)) = diff {
            let digest = Sha256::digest(svg.as_bytes());
            let path = self.output_path(&format!(
                "copper-diff-r{against}-r{revision}-{digest:x}.svg"
            ))?;
            publish_atomic(&path, |out| {
                out.write_all(svg.as_bytes())?;
                Ok(())
            })?;
            report["copper_diff"] = details;
            summary["copper_diff_svg"] = crate::native_path::encode(&path);
        }
        if let Some((svg, details)) = silk_diff {
            let digest = Sha256::digest(svg.as_bytes());
            let path =
                self.output_path(&format!("silk-diff-r{against}-r{revision}-{digest:x}.svg"))?;
            publish_atomic(&path, |out| {
                out.write_all(svg.as_bytes())?;
                Ok(())
            })?;
            report["silk_diff"] = details;
            summary["silk_diff_svg"] = crate::native_path::encode(&path);
        }
        if let Some((svg, details)) = schematic_diff {
            let digest = Sha256::digest(svg.as_bytes());
            let path = self.output_path(&format!(
                "schematic-diff-r{against}-r{revision}-{digest:x}.svg"
            ))?;
            publish_atomic(&path, |out| {
                out.write_all(svg.as_bytes())?;
                Ok(())
            })?;
            report["schematic_diff"] = details;
            summary["schematic_diff_svg"] = crate::native_path::encode(&path);
        }
        summary["report"] = crate::native_path::encode(&self.write_report(
            "compare",
            revision,
            &serde_json::to_vec(&report)?,
        )?);
        Ok(summary)
    }

    fn copper(&self, board: &Board, revision: u64, net: Option<&str>) -> Result<Value> {
        if let Some(net) = net
            && !board.stale_routes.contains(net)
        {
            board.require_net(net)?;
        }
        let items: Vec<_> = crate::geometry::items(board)
            .into_iter()
            .filter(|item| item.id.contains('/') && net.is_none_or(|net| item.net == Some(net)))
            .map(|item| {
                let mut report = json!({"id":item.id,"net":item.net,"locked":board.locked_copper.contains(&item.id),
                "from_um":item.copper.a,"to_um":item.copper.b,"side":item.copper.layers.face(),
                "diameter_um":item.copper.radius * 2.0,"drill_um":item.drill});
                if let crate::geometry::LayerSet::Single(crate::geometry::CopperLayer::Inner(index)) = item.copper.layers {
                    report["layer"] = json!(board.inner_copper_layers[index]);
                } else if item.id.starts_with("via/") && !board.inner_copper_layers.is_empty() {
                    let count = board.inner_copper_layers.len() + 2;
                    let layers: Vec<_> = board.copper_layer_names()
                        .enumerate()
                        .filter_map(|(index, name)| item.copper.layers
                            .includes(crate::geometry::CopperLayer::at(index, count))
                            .then_some(name))
                        .collect();
                    report["layers"] = json!(layers);
                }
                report
            })
            .collect();
        let locked = items.iter().filter(|item| item["locked"] == true).count();
        let report = self.write_report(
            "copper",
            revision,
            &serde_json::to_vec(&json!({"revision":revision,"objects":items}))?,
        )?;
        Ok(
            json!({"revision":revision,"object_count":items.len(),"locked_count":locked,"report":crate::native_path::encode(&report)}),
        )
    }

    fn import_board_evidence(
        &self,
        revision: u64,
        path: &Path,
        options: Option<Value>,
    ) -> Result<Value> {
        const MEMBER: &str = "asset.kicad_pcb";
        let mut options = options.unwrap_or_else(|| json!({}));
        let fields = options
            .as_object_mut()
            .ok_or("board import evidence options must be an object")?;
        if fields.contains_key("model_roots")
            || fields.contains_key("variant")
            || path.with_extension("etchline-variants.json").is_file()
            || path.with_extension("etchline-nets.json").is_file()
        {
            return Err(
                "board import evidence requires a board with self-contained options".into(),
            );
        }
        let source_file = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("board.kicad_pcb");
        fields
            .entry("identity_source")
            .or_insert_with(|| json!(source_file));
        let mut result = self.import_asset(
            revision,
            AssetFormat::KicadPcb,
            path,
            Some(options.clone()),
            true,
        )?;
        let report: Value = match result["report"].as_str() {
            Some(file) => serde_json::from_slice(&std::fs::read(file)?)?,
            None => result.clone(),
        };
        let asset = std::fs::read(path)?;
        if report["preview"]["source_sha256"] != format!("{:x}", Sha256::digest(&asset)) {
            return Err("board import asset changed after preview".into());
        }
        let project = read_snapshot(&self.project)?;
        let request = json!({"format":"kicad_pcb","path":MEMBER,"options":options,
            "revision":revision,"preview":true});
        result["evidence"] = self.publish_review_evidence_with_source(
            "kicad-board-import",
            &project,
            revision,
            request,
            serde_json::to_string_pretty(&report)?,
            Some((MEMBER, asset)),
        )?;
        Ok(result)
    }

    fn import_footprint_evidence(
        &self,
        revision: u64,
        path: &Path,
        options: Option<Value>,
    ) -> Result<Value> {
        let mut options = options.unwrap_or_else(|| json!({}));
        let fields = options
            .as_object_mut()
            .ok_or("import evidence options must be an object")?;
        fields
            .entry("source")
            .or_insert_with(|| json!("asset.kicad_mod"));
        let mut result = self.import_asset(
            revision,
            AssetFormat::Kicad,
            path,
            Some(options.clone()),
            true,
        )?;
        let report: Value = match result["report"].as_str() {
            Some(path) => serde_json::from_slice(&std::fs::read(path)?)?,
            None => result.clone(),
        };
        let asset = std::fs::read(path)?;
        if report["preview"]["source_sha256"] != format!("{:x}", Sha256::digest(&asset)) {
            return Err("import asset changed after preview".into());
        }
        let project = read_snapshot(&self.project)?;
        let request = json!({"format":"kicad","path":"asset.kicad_mod","options":options,
            "revision":revision,"preview":true});
        result["evidence"] = self.publish_review_evidence_with_source(
            "kicad-import",
            &project,
            revision,
            request,
            serde_json::to_string_pretty(&report)?,
            Some(("asset.kicad_mod", asset)),
        )?;
        Ok(result)
    }

    fn import(
        &self,
        revision: u64,
        preview: bool,
        field: &'static str,
        prepare: impl FnOnce(&Board) -> Result<crate::import::Plan>,
    ) -> Result<Value> {
        if !preview {
            return with_project(&self.project, true, |project| {
                let invalid = |error: Box<dyn std::error::Error>| {
                    let code = if field == "path"
                        && error
                            .downcast_ref::<io::Error>()
                            .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
                    {
                        tool_codes::MISSING_ARTIFACT
                    } else {
                        tool_codes::INVALID_IMPORT
                    };
                    let mut failure = CallError::new(code, &error).at(field).at_revision(revision);
                    if let Some(syntax) = error.downcast_ref::<crate::import::InvalidSyntax>() {
                        failure.details = Some(json!({"syntax_error":syntax.details()}));
                    }
                    failure
                };
                let omissions = project.apply(revision, |board| {
                    let mut plan = prepare(board).map_err(invalid)?;
                    plan.check_mappings(board);
                    let rejected_loss=plan.rejected_losses();
                    if !plan.preview.ready() || !rejected_loss.is_empty() {
                        let (code, message) = if plan.preview.net_alias_conflicts.is_empty() {
                            (tool_codes::IMPORT_BLOCKED, "Review the report and correct the asset.")
                        } else {
                            (tool_codes::INVALID_IMPORT, plan.preview.errors.last()
                                .map_or("KiCad net aliases conflict",String::as_str))
                        };
                        let mut error = CallError::new(code, message)
                        .at(field)
                        .at_revision(revision);
                        let mut report =
                            json!({"revision":revision,"ready":false,"loss_categories":plan.preview.loss_categories(),"preview":plan.preview});
                        if !rejected_loss.is_empty() { report["rejected_loss"]=json!(rejected_loss); }
                        error.report = Some(self.write_report(
                            "import",
                            revision,
                            &serde_json::to_vec(&report)?,
                        )?);
                        return Err(error.into());
                    }
                    let omissions = std::mem::take(&mut plan.preview.omissions);
                    plan.execute(board).map_err(invalid)?;
                    Ok(omissions)
                })?;
                let revision = project.head();
                let mut result = json!({"revision":revision});
                if !omissions.is_empty() {
                    let report = json!({"revision":revision,"omissions":omissions});
                    let bytes = serde_json::to_vec(&report)?;
                    if bytes.len() > INLINE_REPORT_BYTES {
                        result["omission_count"] = json!(omissions.len());
                        result["report"] = crate::native_path::encode(
                            &self.write_report("import", revision, &bytes)?,
                        );
                    } else {
                        result["omissions"] = report["omissions"].clone();
                    }
                }
                board_sync_summary(project.board(project.head())?, &mut result);
                Ok(result)
            });
        }
        let mut board = read_snapshot(&self.project)?.board(revision)?.clone();
        let plan = prepare(&board);
        let (mut report, validation) = match plan {
            Ok(mut plan) => {
                plan.check_mappings(&board);
                let report = std::mem::take(&mut plan.preview);
                let validation = if report.ready() {
                    plan.execute(&mut board)
                } else {
                    Ok(())
                };
                (report, validation)
            }
            Err(error) => (crate::import::Preview::default(), Err(error)),
        };
        if let Err(error) = validation {
            if let Some(syntax) = error.downcast_ref::<crate::import::InvalidSyntax>() {
                report.syntax_error = Some(syntax.details());
                report.source_sha256 = Some(syntax.source_sha256.clone());
            }
            report.errors.push(error.to_string());
        }
        let ready = report.ready();
        let losses = report.loss_categories();
        let mut reply = json!({"revision":revision,"ready":ready,"preview":report});
        if !losses.is_empty() {
            reply["loss_categories"] = json!(losses);
        }
        let bytes = serde_json::to_vec(&reply)?;
        if bytes.len() <= INLINE_REPORT_BYTES {
            return Ok(reply);
        }
        let path = self.write_report("import", revision, &bytes)?;
        Ok(
            json!({"revision":revision,"ready":ready,"report":crate::native_path::encode(&path),
            "objects":report.objects.len(),"missing_mappings":report.missing_mappings.len(),
            "unsupported_geometry":report.unsupported_geometry.len(),"errors":report.errors.len()}),
        )
    }

    fn evaluate_apply(
        &self,
        board: &mut Board,
        revision: u64,
        edits: Value,
        command: Value,
        dry_run: bool,
    ) -> Result<ApplyOutcome> {
        let previous_tracks = board.tracks.clone();
        let edits: Vec<Value> = args(edits).map_err(|error| {
            CallError::new(tool_codes::INVALID_BATCH, error)
                .at("edits")
                .at_revision(revision)
        })?;
        let route_error = |error: &dyn std::fmt::Display| {
            CallError::new(tool_codes::INVALID_ROUTE, error)
                .at("route")
                .at_revision(revision)
        };
        let command: Option<String> = args(command).map_err(|error| route_error(&error))?;
        if edits.is_empty() && command.is_none() {
            return Err(CallError::new(
                tool_codes::INVALID_BATCH,
                "Provide edits or a route command.",
            )
            .at("edits")
            .at_revision(revision)
            .into());
        }
        let mut changed_trace_segments = std::collections::BTreeSet::new();
        let mut references = None;
        let mut clears = Vec::new();
        let mut pending_edits = edits.into_iter().enumerate();
        while let Some((index, change)) = pending_edits.next() {
            let report = if change["op"] == "use_part" {
                edit_args(&change, index)
                    .and_then(|request| self.use_part(board, request))
                    .map(|()| Default::default())
            } else if change["op"] == "apply_placement_trial" {
                let mut payload = change;
                if let Some(object) = payload.as_object_mut() {
                    object.remove("op");
                }
                args::<crate::placement::trials::Selection>(payload)
                    .and_then(|selection| selection.apply(board, revision))
                    .map(|()| Default::default())
            } else if change["op"] == "upgrade_parts" {
                edit_args(&change, index)
                    .and_then(|request| self.upgrade_parts(board, request))
                    .map(|()| Default::default())
            } else if change["op"] == "upgrade_part" {
                edit_args(&change, index)
                    .and_then(|request| self.upgrade_part(board, request))
                    .map(|()| Default::default())
            } else {
                edit_args(&change, index)
                    .and_then(|change| edit_with_report(board, change, parts::get))
            }
            .map_err(|cause| {
                let mut error = CallError::new(tool_codes::INVALID_EDIT, &cause)
                    .at("edits")
                    .at_revision(revision);
                error.edit_index = Some(index);
                if let Some(input) = cause.downcast_ref::<crate::mcp::diagnostics::InputError>() {
                    error.path = input.paths.first().cloned();
                    error.paths.clone_from(&input.paths);
                    error.details = input.details();
                    if pending_edits.len() >= 8 {
                        let batch = crate::mcp::diagnostics::bounded_batch_findings(
                            input,
                            &mut pending_edits,
                        );
                        error.details.get_or_insert_with(|| json!({}))["batch_validation"] = batch;
                    }
                }
                if let Some(enclosure) =
                    cause.downcast_ref::<crate::mechanical::EnclosurePolygonRejected>()
                {
                    error.path = Some(format!("/edits/{index}/polygon"));
                    error.details = Some(json!({"enclosure_polygon":enclosure}));
                } else if let Some(locked) = cause.downcast_ref::<LockedMove>() {
                    error.details = Some(json!({"locked_pad_conflicts":locked.0}));
                } else if let Some(blocked) =
                    cause.downcast_ref::<placement::PlacementConstraintBlocked>()
                {
                    error.details = Some(json!({"constraint_conflicts":blocked.conflicts}));
                } else if let Some(rollback) =
                    cause.downcast_ref::<library::UpgradeBatchRejection>()
                {
                    error.details = Some(json!({"library_batch":rollback.receipt()}));
                } else if let Some(cycle) = cause.downcast_ref::<crate::schematic::TemplateCycle>()
                {
                    error.details = Some(json!({"template_cycle":cycle.0}));
                } else if let Some(drivers) =
                    cause.downcast_ref::<crate::schematic::IncompatibleTemplateDrivers>()
                {
                    error.details = Some(json!({"template_drivers":drivers}));
                } else if let Some(rules) =
                    cause.downcast_ref::<crate::schematic::ConflictingTemplateRules>()
                {
                    error.details = Some(json!({"template_rules":rules}));
                } else if dry_run
                    && let Some(blocked) =
                        cause.downcast_ref::<crate::route_edit::RoutingEditBlocked>()
                {
                    error.details = Some(json!({
                        "drc":{"added":blocked.issues},
                        "length_um_by_net":blocked.length_um_by_net
                    }));
                }
                error
            })?;
            changed_trace_segments.extend(report.changed_trace_segments);
            if report.references.is_some() {
                references = report.references;
            }
            if let Some(clear) = report.clear {
                clears.push(clear);
            }
        }
        let mut run = |cmd: &str| -> Result<_> {
            let (cmd, options) = router::Options::parse(cmd)?;
            let (unresolved, cleared, retry) = router::run(board, &cmd, options)?;
            clears.extend(cleared);
            Ok((unresolved, retry, options.limits()))
        };
        let unresolved = command
            .as_deref()
            .map(&mut run)
            .transpose()
            .map_err(|cause| {
                let mut error = route_error(&cause);
                if let Some(blocked) = cause.downcast_ref::<router::CoupledRouteBlocked>() {
                    error.details = Some(json!({"coupled":blocked}));
                }
                error
            })?;
        crate::rules::validate_via_capture_regions(board)?;
        crate::rules::validate_regional_clearances(board, Some(&previous_tracks))?;
        board.schematic.validate(board)?;
        Ok(ApplyOutcome {
            changed_trace_segments,
            unresolved,
            references,
            clears,
        })
    }

    fn fingerprint_catalogs(&self) -> Result<Vec<Option<[u8; 32]>>> {
        self.catalogs
            .iter()
            .map(|path| {
                let mut file = match std::fs::File::open(path) {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(error) => return Err(error.into()),
                };
                let mut digest = Sha256::new();
                std::io::copy(&mut file, &mut digest)?;
                Ok(Some(digest.finalize().into()))
            })
            .collect()
    }

    fn apply_fingerprint(
        revision: u64,
        board: &Board,
        request: [&Value; 3],
        catalogs: &[Option<[u8; 32]>],
    ) -> Result<String> {
        let mut digest = Sha256::new();
        serde_json::to_writer(
            &mut digest,
            &("etchline-apply-v1", revision, board, request, catalogs),
        )?;
        Ok(format!("{:x}", digest.finalize()))
    }

    fn stale_fingerprint(revision: u64) -> Box<dyn std::error::Error> {
        CallError::new(
            tool_codes::STALE_FINGERPRINT,
            "Dry-run fingerprint no longer matches the board, inputs or catalogs",
        )
        .at("fingerprint")
        .at_revision(revision)
        .into()
    }

    fn apply(
        &self,
        revision: u64,
        edits: Value,
        command: Value,
        auto_place: Option<placement::InitialPlacementOptions>,
        binding: Option<(String, Value)>,
    ) -> Result<Value> {
        let mut placement_summary = None;
        with_project(&self.project, true, |p| {
            let ApplyOutcome {
                changed_trace_segments,
                unresolved,
                references,
                clears,
            } = p.apply(revision, |board| {
                let catalogs = if let Some((expected, placement)) = &binding {
                    let catalogs = self.fingerprint_catalogs()?;
                    let actual = Self::apply_fingerprint(
                        revision,
                        board,
                        [&edits, &command, placement],
                        &catalogs,
                    )?;
                    if &actual != expected {
                        return Err(Self::stale_fingerprint(revision));
                    }
                    Some(catalogs)
                } else {
                    None
                };
                let edits = if let Some(options) = auto_place {
                    let (generated, summary) = placement::initial_edits(board, revision, options)?;
                    placement_summary = Some(summary);
                    generated
                } else {
                    edits
                };
                let outcome = self.evaluate_apply(board, revision, edits, command, false)?;
                if let Some(catalogs) = catalogs
                    && self.fingerprint_catalogs()? != catalogs
                {
                    return Err(Self::stale_fingerprint(revision));
                }
                Ok(outcome)
            })?;
            let revision = p.head();
            let mut result = json!({"revision":revision});
            if let Some(summary) = placement_summary {
                result["initial_placement"] = summary;
            }
            if let Some((unresolved, retry, budget)) = unresolved {
                if let Some(trace) = &retry.trace {
                    let trace = trace.borrow();
                    let document = trace.document();
                    let path = self.write_report("route-trace", revision, &document)?;
                    let outline = p
                        .board(revision)?
                        .outline
                        .expect("routing requires outline");
                    let density = router::density_svg(&document, outline)?;
                    let digest = Sha256::digest(density.as_bytes());
                    let svg_path =
                        self.output_path(&format!("route-density-r{revision}-{digest:x}.svg"))?;
                    publish_atomic(&svg_path, |out| {
                        out.write_all(density.as_bytes())?;
                        Ok(())
                    })?;
                    result["trace"] = json!({"path":crate::native_path::encode(&path),"density_svg":crate::native_path::encode(&svg_path),"bytes":document.len(),"limit_bytes":trace.limit,
                        "retained_events":trace.retained,"omitted_events":trace.omitted});
                }
                let search_stats = retry.show_search_stats.then(|| {
                    let mut stats = retry.search_stats();
                    stats["revision"] = json!(revision);
                    stats
                });
                let mut inline_stats = true;
                if let Some(stats) = &search_stats {
                    inline_stats = serde_json::to_vec(stats)?.len() <= INLINE_REPORT_BYTES;
                    result["search_stats"] = if inline_stats {
                        stats.clone()
                    } else {
                        json!({"expanded_states":stats["expanded_states"]})
                    };
                }

                if let Some(rollback) = &retry.checkpoint_rollback {
                    result["route_checkpoint_rollback"] = json!(rollback);
                }
                if let Some(accounting) = &retry.rip_up {
                    result["rip_up"] = json!(accounting);
                }
                if retry.attempted > 0 || !unresolved.is_empty() {
                    result["retry"] = json!(retry);
                }
                if retry.attempted > 0 || !unresolved.is_empty() || retry.show_search_stats {
                    result["search_budget"] = budget;
                }
                let summary: Vec<_> = unresolved
                    .iter()
                    .map(|item| {
                        json!({
                            "net":item.net,"reason":item.reason
                        })
                    })
                    .collect();
                if serde_json::to_vec(&summary)?.len() <= INLINE_REPORT_BYTES {
                    result["unresolved"] = json!(summary);
                }
                if !unresolved.is_empty() {
                    result["unresolved_count"] = json!(summary.len());
                }
                if !unresolved.is_empty() || retry.attempted > 0 || !inline_stats {
                    let mut report = json!({"revision":revision,"unresolved":unresolved,"retry_trials":retry.trials});
                    if let Some(stats) = search_stats {
                        report["search_stats"] = stats;
                    }
                    let bytes = serde_json::to_vec(&report)?;
                    result["report"] =
                        crate::native_path::encode(&self.write_report("route", revision, &bytes)?);
                }
            }
            if let Some(references) = references {
                let mut summary = json!({"generated":references.generated,"preserved":references.preserved,
                    "unplaced_count":references.unplaced.len()});
                let bytes = serde_json::to_vec(&references)?;
                if bytes.len() > INLINE_REPORT_BYTES {
                    summary["report"] = crate::native_path::encode(&self.write_report(
                        "silk-refs",
                        revision,
                        &bytes,
                    )?);
                } else {
                    summary["unplaced"] = json!(references.unplaced);
                }
                result["silk_references"] = summary;
            }
            if !changed_trace_segments.is_empty() {
                let bytes = serde_json::to_vec(&changed_trace_segments)?;
                if bytes.len() <= INLINE_REPORT_BYTES {
                    result["changed_trace_segments"] = json!(changed_trace_segments);
                } else {
                    let path = self.write_report("changed-traces", p.head(), &bytes)?;
                    result["changed_trace_report"] = crate::native_path::encode(&path);
                }
                result["changed_trace_segment_count"] = json!(changed_trace_segments.len());
            }
            if !clears.is_empty() {
                let bytes = serde_json::to_vec(&clears)?;
                result["cleared_routes"] = if bytes.len() > INLINE_REPORT_BYTES {
                    json!({"count":clears.len(),"report":crate::native_path::encode(&self.write_report("cleared-routes", revision, &bytes)?)})
                } else {
                    json!(clears)
                };
            }
            let board = p.board(revision)?;
            let items = crate::geometry::items(board);
            let fills = crate::pour::FillSnapshot::evaluate(board, &items);
            if let Some(fill) = fills.primary() {
                result["pour"] = crate::pour::summary(Some(fill));
            }
            board_sync_summary(board, &mut result);
            Ok(result)
        })
    }
}

fn board_svg_filename(revision: u64, side: &str, pair: &str, probe: &str) -> String {
    format!("board-r{revision}{side}{pair}{probe}.svg")
}

fn schematic_svg_filename(revision: u64) -> String {
    format!("schematic-r{revision}.svg")
}

fn read_history_bundle(path: &Path) -> Result<crate::project::Project> {
    crate::project::backup::read_bundle(io::BufReader::new(std::fs::File::open(path)?))
}

fn inspect_history_bundle(path: &Path, revision: Option<u64>) -> Result<Value> {
    let project = read_history_bundle(path)?;
    let mut report = project.history_report();
    report["format"] = project.format_report()["format"].clone();
    if let Some(revision) = revision {
        let mut selected = project.snapshot_identity(revision)?;
        selected["board"] = serde_json::to_value(project.board(revision)?)?;
        report["selected"] = selected;
    }
    Ok(report)
}

fn file_and_lock(path: &Path) -> Result<[PathBuf; 2]> {
    Ok([
        resolve_destination(&std::path::absolute(path)?)?,
        resolve_suffix(path, ".lock")?,
    ])
}

fn resolve_suffix(path: &Path, suffix: &str) -> Result<PathBuf> {
    let mut sibling = path.as_os_str().to_owned();
    sibling.push(suffix);
    Ok(resolve_destination(&std::path::absolute(PathBuf::from(
        sibling,
    ))?)?)
}

fn overlaps(a: &Path, b: &Path) -> bool {
    is_at_or_under(a, b) || is_at_or_under(b, a)
}

fn trial_summary(before: &Value, after: &Value) -> Value {
    let side = |trial: &Value| {
        json!({"routed_nets":trial["routed_nets"],"added_vias":trial["added_vias"],
        "remaining_connections":trial["remaining"]["connections"],"retry":trial["retry"],
        "physical_drc_count":trial["physical_drc_count"]})
    };
    json!({"before":side(before),"after":side(after)})
}

fn render_footprint_drawing(
    board: &Board,
    project_revision: u64,
    request: &FootprintDrawingRequest,
) -> Result<Value> {
    let footprint = board
        .local_footprint(&request.part, request.revision)
        .ok_or_else(|| {
            format!(
                "unknown saved footprint {}@{}",
                request.part, request.revision
            )
        })?;
    let mut points = Vec::new();
    for pad in footprint.pads.values() {
        let radius = pad.diameter / 2;
        for endpoint in [pad.a, pad.b] {
            points.push([endpoint[0] - radius, endpoint[1] - radius]);
            points.push([endpoint[0] + radius, endpoint[1] + radius]);
        }
    }
    for hole in &footprint.geometry.holes {
        let radius = hole.diameter / 2;
        points.push([hole.at[0] - radius, hole.at[1] - radius]);
        points.push([hole.at[0] + radius, hole.at[1] + radius]);
    }
    if let Some(body) = &footprint.geometry.body {
        points.extend([body.profile.min, body.profile.max]);
    }
    for dimension in footprint.geometry.review_dimensions.values() {
        points.extend([dimension.from, dimension.to]);
    }
    if let Some(datum) = footprint.geometry.mechanical_datum {
        points.push(datum);
    }
    if points.is_empty() {
        points.push([0, 0]);
    }
    let min = std::array::from_fn::<_, 2, _>(|axis| points.iter().map(|p| p[axis]).min().unwrap());
    let max = std::array::from_fn::<_, 2, _>(|axis| points.iter().map(|p| p[axis]).max().unwrap());
    let pad = 2_000_i32;
    let width = (max[0] - min[0] + pad * 2).max(1);
    let height = (max[1] - min[1] + pad * 2).max(1);
    let x = |value: i32| f64::from(value) / 1000.0;
    let y = |value: i32| -f64::from(value) / 1000.0;
    let escape = |label: &str| {
        label
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" role=\"img\" aria-label=\"Dimensional review drawing for {} revision {}\">\n<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\"/>\n",
        x(min[0] - pad),
        y(max[1] + pad),
        x(width),
        x(height),
        escape(&request.part),
        request.revision,
        x(min[0] - pad),
        y(max[1] + pad),
        x(width),
        x(height)
    );
    if let Some(body) = &footprint.geometry.body {
        svg.push_str(&format!("<rect data-feature=\"body\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#334155\" stroke-width=\"0.15\"/>\n",
            x(body.profile.min[0]), y(body.profile.max[1]), x(body.profile.max[0]-body.profile.min[0]), x(body.profile.max[1]-body.profile.min[1])));
    }
    for (index, hole) in footprint.geometry.holes.iter().enumerate() {
        let id = format!("hole-{}", index + 1);
        svg.push_str(&format!("<circle data-hole=\"{}\" cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"#b45309\"/><text x=\"{}\" y=\"{}\">{}</text>\n",
            escape(&id), x(hole.at[0]), y(hole.at[1]), x(hole.diameter/2), x(hole.at[0]), y(hole.at[1]), escape(&id)));
    }
    for (id, pad_spec) in &footprint.pads {
        let center = [
            (pad_spec.a[0] + pad_spec.b[0]) / 2,
            (pad_spec.a[1] + pad_spec.b[1]) / 2,
        ];
        svg.push_str(&format!("<line data-contact=\"{}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#2563eb\" stroke-width=\"{}\" stroke-linecap=\"round\"/><text x=\"{}\" y=\"{}\">{}</text>\n",
            escape(id), x(pad_spec.a[0]), y(pad_spec.a[1]), x(pad_spec.b[0]), y(pad_spec.b[1]), x(pad_spec.diameter), x(center[0]), y(center[1]), escape(id)));
    }
    for (name, dimension) in &footprint.geometry.review_dimensions {
        let middle = [
            (dimension.from[0] + dimension.to[0]) / 2,
            (dimension.from[1] + dimension.to[1]) / 2,
        ];
        svg.push_str(&format!("<line data-dimension=\"{}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#dc2626\" stroke-width=\"0.12\"/><text x=\"{}\" y=\"{}\">{}: {}</text>\n",
            escape(name), x(dimension.from[0]), y(dimension.from[1]), x(dimension.to[0]), y(dimension.to[1]), x(middle[0]), y(middle[1]), escape(name), escape(&dimension.label)));
    }
    if let Some(datum) = footprint.geometry.mechanical_datum {
        svg.push_str(&format!("<path data-mechanical-datum=\"origin\" d=\"M {} {} h 1 M {} {} v -1\" fill=\"none\" stroke=\"#16a34a\"/><text x=\"{}\" y=\"{}\">datum</text>\n",
            x(datum[0]-500), y(datum[1]), x(datum[0]), y(datum[1]-500), x(datum[0]), y(datum[1])));
    }
    svg.push_str("</svg>");
    Ok(
        json!({"revision":project_revision,"part":request.part,"footprint_revision":request.revision,
        "drawing_svg":svg,"named_dimensions":footprint.geometry.review_dimensions.keys().collect::<Vec<_>>(),
        "mechanical_datum":footprint.geometry.mechanical_datum,
        "certificate_evidence":footprint.geometry.certificate_evidence,"project_modified":false}),
    )
}

fn preview_pin_remap(board: &Board, revision: u64, request: &PinRemapPreview) -> Result<Value> {
    let component = board
        .components
        .get(&request.reference)
        .ok_or_else(|| format!("unknown placed component {}", request.reference))?;
    let candidate = board
        .local_footprint(&component.part, request.candidate_revision)
        .ok_or_else(|| {
            format!(
                "unknown candidate footprint {}@{}",
                component.part, request.candidate_revision
            )
        })?;
    let mut pad_remap = request.pad_remap.clone();
    if !request.pin_aliases.is_empty() {
        let part = board
            .library_part(&component.part, request.candidate_revision)
            .ok_or("pin alias matching needs a saved catalog symbol")?;
        for (old, label) in &request.pin_aliases {
            let candidates: std::collections::BTreeSet<_> = part
                .symbol
                .pins
                .iter()
                .filter(|pin| &pin.label == label)
                .filter_map(|pin| pin.pad.as_deref())
                .collect();
            if let Some(selected) = pad_remap.get(old) {
                if !candidates.contains(selected.as_str()) {
                    return Err(format!(
                        "selected contact {selected} does not match alias {label}"
                    )
                    .into());
                }
                continue;
            }
            if candidates.len() != 1 {
                let choices = candidates.iter().copied().collect::<Vec<_>>().join(", ");
                return Err(format!(
                    "pin alias {old} -> {label} needs an explicit contact; candidates: {choices}"
                )
                .into());
            }
            let selected = candidates.first().expect("one resolved contact");
            pad_remap.insert(old.clone(), (*selected).to_owned());
        }
    }
    if pad_remap.is_empty() {
        return Err("pin remap requires at least one contact mapping".into());
    }
    let mut target_nets: std::collections::BTreeMap<&str, std::collections::BTreeSet<&str>> =
        std::collections::BTreeMap::new();
    let mut mappings = Vec::new();
    let transform = crate::model::ComponentTransform::from_component(component);
    for (old, new) in &pad_remap {
        let current = component
            .pads
            .get(old)
            .ok_or_else(|| format!("pin remap references unknown current contact {old}"))?;
        let target = candidate
            .pads
            .get(new)
            .ok_or_else(|| format!("pin remap references unknown candidate contact {new}"))?;
        let old_endpoint = format!("{}.{}", request.reference, old);
        let nets: Vec<_> = board
            .nets
            .iter()
            .filter_map(|(net, endpoints)| {
                endpoints.contains(&old_endpoint).then_some(net.as_str())
            })
            .collect();
        for net in &nets {
            target_nets.entry(new).or_default().insert(net);
        }
        mappings.push(
            json!({"current_contact":old,"candidate_contact":new,"nets":nets,
            "current_pad_id":old_endpoint,"candidate_pad_id":format!("{}.{new}",request.reference),
            "current_um":current.a,"candidate_um":transform.checked_point(target.a)?,
            "current_diameter_um":current.diameter,"candidate_diameter_um":target.diameter,
            "rule":"mapped_target_cannot_combine_distinct_nets"}),
        );
    }
    if let Some((contact, nets)) = target_nets.iter().find(|(_, nets)| nets.len() > 1) {
        return Err(format!(
            "candidate contact {contact} would combine distinct nets: {}",
            nets.iter().copied().collect::<Vec<_>>().join(", ")
        )
        .into());
    }
    Ok(
        json!({"revision":revision,"reference":request.reference,"part":component.part,
        "current_revision":component.library_revision,"candidate_revision":request.candidate_revision,
        "mappings":mappings,"preserved_net_assignments":true,"project_modified":false}),
    )
}

fn compare_footprint_paint(
    board: &Board,
    revision: u64,
    request: &FootprintPaintComparison,
) -> Result<Value> {
    let base = board
        .local_footprint(&request.part, request.base_revision)
        .ok_or_else(|| {
            format!(
                "unknown saved footprint {}@{}",
                request.part, request.base_revision
            )
        })?;
    let candidate = board
        .local_footprint(&request.part, request.candidate_revision)
        .ok_or_else(|| {
            format!(
                "unknown saved footprint {}@{}",
                request.part, request.candidate_revision
            )
        })?;
    let ids: std::collections::BTreeSet<_> = base
        .pads
        .keys()
        .chain(candidate.pads.keys())
        .cloned()
        .collect();
    let mut pad_changes = Vec::new();
    for id in ids {
        let before = base.pads.get(&id);
        let after = candidate.pads.get(&id);
        let copper = |pad: Option<&crate::model::PadSpec>| {
            pad.map(|pad| {
                json!({
                    "a":pad.a,"b":pad.b,"diameter_um":pad.diameter,"shape":pad.shape,
                    "drill_um":pad.drill,"drill_offset_um":pad.drill_offset,"slot":pad.slot,
                    "layer_overrides":pad.layer_overrides
                })
            })
        };
        let mask = |pad: Option<&crate::model::PadSpec>| {
            pad.map(|pad| {
                json!({
                    "expansion_um":pad.apertures.mask_expansion,
                    "top_expansion_um":pad.apertures.mask_expansion_top,
                    "bottom_expansion_um":pad.apertures.mask_expansion_bottom,
                    "enabled":pad.apertures.mask_enabled,
                    "top_enabled":pad.apertures.mask_enabled_top,
                    "bottom_enabled":pad.apertures.mask_enabled_bottom
                })
            })
        };
        let paste = |pad: Option<&crate::model::PadSpec>| {
            pad.map(|pad| {
                json!({
                    "expansion_um":pad.apertures.paste_expansion,
                    "top_expansion_um":pad.apertures.paste_expansion_top,
                    "bottom_expansion_um":pad.apertures.paste_expansion_bottom,
                    "margin_ratio_ppm":pad.apertures.paste_margin_ratio_ppm,
                    "enabled":pad.apertures.paste_enabled
                })
            })
        };
        let old_copper = copper(before);
        let new_copper = copper(after);
        let old_mask = mask(before);
        let new_mask = mask(after);
        let old_paste = paste(before);
        let new_paste = paste(after);
        let mut changed = Vec::new();
        if old_copper != new_copper {
            changed.push("copper");
        }
        if old_mask != new_mask {
            changed.push("mask");
        }
        if old_paste != new_paste {
            changed.push("paste");
        }
        if !changed.is_empty() {
            pad_changes.push(json!({"pad_id":id,"changed":changed,
                "base":{"copper":old_copper,"mask":old_mask,"paste":old_paste},
                "candidate":{"copper":new_copper,"mask":new_mask,"paste":new_paste}}));
        }
    }
    let legend_changed = base.geometry.silk != candidate.geometry.silk
        || base.geometry.silk_text != candidate.geometry.silk_text;
    Ok(
        json!({"revision":revision,"part":request.part,"base_revision":request.base_revision,
        "candidate_revision":request.candidate_revision,"pad_changes":pad_changes,
        "legend_changed":legend_changed,
        "legend":{"base_lines":base.geometry.silk,"candidate_lines":candidate.geometry.silk,
            "base_text":base.geometry.silk_text,"candidate_text":candidate.geometry.silk_text}}),
    )
}

fn preview_footprint_upgrade(
    board: &Board,
    revision: u64,
    request: &FootprintUpgradePreview,
    variant: Option<&str>,
) -> Result<Value> {
    let selection = crate::fab::assembly::Variant::select(board, variant)?;
    let (included, excluded): (Vec<_>, Vec<_>) = board
        .components
        .iter()
        .filter(|(_, component)| component.part == request.part)
        .partition(|(reference, _)| crate::fab::assembly::Variant::populated(selection, reference));
    let excluded_instances: Vec<_> = excluded
        .iter()
        .map(|(reference, component)| {
            json!({"reference":reference,"current_revision":component.library_revision,
            "decision":"dnp_in_selected_variant","source_revision":revision,"eligible":false})
        })
        .collect();
    let available_revisions: std::collections::BTreeSet<_> = board
        .custom
        .get(&request.part)
        .into_iter()
        .flat_map(|family| family.keys().copied())
        .chain(
            board
                .library
                .get(&request.part)
                .into_iter()
                .flat_map(|family| family.keys().copied()),
        )
        .collect();
    let current_revisions: std::collections::BTreeSet<_> = included
        .iter()
        .map(|(_, component)| component.library_revision)
        .collect();
    let candidate_revision = request.candidate_revision.or_else(|| {
        available_revisions.last().copied().filter(|candidate| {
            current_revisions
                .last()
                .is_some_and(|current| candidate > current)
        })
    });
    let Some(candidate_revision) = candidate_revision else {
        if current_revisions.is_empty() && excluded_instances.is_empty() {
            return Err(format!("no placed instances use footprint {}", request.part).into());
        }
        return Ok(
            json!({"revision":revision,"part":request.part,"candidate_revision":null,
            "available_revisions":available_revisions,"current_revisions":current_revisions,
            "variant":variant,"excluded_instances":excluded_instances,
            "instance_count":0,"instances":[],"project_modified":false}),
        );
    };
    let selection = if request.candidate_revision.is_some() {
        "explicit_saved_revision"
    } else {
        "greatest_numeric_revision_above_all_placed_revisions"
    };
    let candidate = board
        .local_footprint(&request.part, candidate_revision)
        .ok_or_else(|| {
            format!(
                "unknown saved footprint {}@{}",
                request.part, candidate_revision
            )
        })?;
    let mut instances = Vec::new();
    for (reference, component) in included {
        if component.library_revision == candidate_revision {
            return Err(
                format!("component {reference} already uses candidate footprint revision").into(),
            );
        }
        let transform = crate::model::ComponentTransform::from_component(component);
        let mut changed_contacts = Vec::new();
        let mut candidate_contacts = serde_json::Map::new();
        for (contact, pad) in &candidate.pads {
            let a = transform.checked_point(pad.a)?;
            let b = transform.checked_point(pad.b)?;
            let side = if pad.opposite == Some(true) {
                component.side.other()
            } else {
                component.side
            };
            let next = json!({"a":a,"b":b,"diameter_um":pad.diameter,"side":side});
            let current = component
                .pads
                .get(contact)
                .map(|old| json!({"a":old.a,"b":old.b,"diameter_um":old.diameter,"side":old.side}));
            if current.as_ref() != Some(&next) {
                changed_contacts.push(contact.clone());
            }
            candidate_contacts.insert(contact.clone(), next);
        }
        for contact in component.pads.keys() {
            if !candidate.pads.contains_key(contact) {
                changed_contacts.push(contact.clone());
            }
        }
        changed_contacts.sort();
        changed_contacts.dedup();
        let existing = board.local_footprint(&component.part, component.library_revision);
        let assembly_impact = existing.map(|old| {
            json!({
                "changed":old.assembly != candidate.assembly || old.metadata != candidate.metadata,
                "current":{"assembly":old.assembly,"metadata":old.metadata},
                "candidate":{"assembly":candidate.assembly,"metadata":candidate.metadata}
            })
        });
        let courtyard_changed = existing.is_some_and(|old| {
            old.geometry.courtyard != candidate.geometry.courtyard
                || old.geometry.courtyards != candidate.geometry.courtyards
        });
        let mut equivalent_assignments = Vec::new();
        for (logical_pin, contacts) in &candidate.geometry.logical_pin_contacts {
            let was_equivalent = existing.is_some_and(|old| {
                old.geometry.logical_pin_contacts.get(logical_pin) == Some(contacts)
            });
            if !was_equivalent {
                continue;
            }
            let assignments: Vec<_> = contacts
                .iter()
                .map(|contact| {
                    let endpoint = format!("{reference}.{contact}");
                    let nets: Vec<_> = board
                        .nets
                        .iter()
                        .filter_map(|(net, endpoints)| endpoints.contains(&endpoint).then_some(net))
                        .collect();
                    json!({"contact":contact,"nets":nets})
                })
                .collect();
            equivalent_assignments.push(json!({"logical_pin":logical_pin,"contacts":assignments}));
        }
        let connected_nets: std::collections::BTreeSet<_> = board
            .nets
            .iter()
            .filter(|(_, endpoints)| {
                endpoints
                    .iter()
                    .any(|endpoint| endpoint.starts_with(&format!("{reference}.")))
            })
            .map(|(net, _)| net)
            .collect();
        let retained_routes = board
            .tracks
            .values()
            .filter(|track| connected_nets.contains(&track.net))
            .count()
            + board
                .vias
                .values()
                .filter(|via| connected_nets.contains(&via.net))
                .count();
        instances.push(json!({
            "reference":reference,
            "current_revision":component.library_revision,
            "candidate_revision":candidate_revision,
            "side":component.side,
            "rotation_mdeg":component.pose_rotation_mdeg(),
            "origin_um":component.at,
            "eligibility":{"eligible":true,"source_revision":revision,
                "rule":if variant.is_some() {"populated_in_selected_variant"} else {"placed_instance"}},
            "changed_contacts":changed_contacts,
            "candidate_contacts":candidate_contacts,
            "changed_geometry":changed_contacts.iter().map(|contact| {
                let before = component.pads.get(contact).map(|pad|
                    json!({"a":pad.a,"b":pad.b,"diameter_um":pad.diameter,"side":pad.side}));
                json!({"pad":format!("{reference}.{contact}"),"current":before,
                    "candidate":candidate_contacts.get(contact)})
            }).collect::<Vec<_>>(),
            "equivalent_assignments":equivalent_assignments,
            "retained_route_item_count":retained_routes,
            "drc_impact":{"clearance_review_contacts":changed_contacts,"courtyard_changed":courtyard_changed},
            "assembly_impact":assembly_impact,
        }));
    }
    if instances.is_empty() && excluded_instances.is_empty() {
        return Err(format!("no placed instances use footprint {}", request.part).into());
    }
    Ok(
        json!({"revision":revision,"part":request.part,"candidate_revision":candidate_revision,
        "available_revisions":available_revisions,"current_revisions":current_revisions,
        "selection":{"rule":selection,"project_revision":revision,"part":request.part,
            "current_revisions":current_revisions,"candidate_revision":candidate_revision},
        "variant":variant,"excluded_instances":excluded_instances,
        "instance_count":instances.len(),"instances":instances,"project_modified":false}),
    )
}

fn placement_summary(
    nets: &std::collections::BTreeMap<&str, crate::ratsnest::Net<'_>>,
    courtyards: &placement::Courtyards<'_>,
    board: &Board,
) -> Value {
    json!({"ratsnest":crate::ratsnest::metrics(nets),"courtyard_issues":courtyards.issues.len(),
        "missing_courtyards":courtyards.missing.len(),"outline_present":board.outline.is_some()})
}

fn board_sync_summary(board: &Board, result: &mut Value) {
    if let Some(summary) = bounded_nets(board.stale_routes.iter()) {
        result["stale_nets"] = summary;
    }
    let missing = board
        .nets
        .iter()
        .filter_map(|(net, pads)| board.unavailable_pads(pads).next().map(|_| net));
    if let Some(summary) = bounded_nets(missing) {
        result["nets_missing_board_pads"] = summary;
    }
}

fn bounded_nets<'a>(nets: impl Iterator<Item = &'a String>) -> Option<Value> {
    let mut names = Vec::new();
    let mut count = 0;
    for net in nets {
        if count < 8 {
            names.push(net);
        }
        count += 1;
    }
    (count > 0).then(|| json!({"count":count,"nets":names}))
}

pub fn read_json(path: impl AsRef<Path>) -> Result<Value> {
    Ok(serde_json::from_reader(std::fs::File::open(path)?)?)
}

enum ReviewArchiveInputs<'a> {
    Single(Option<(&'a str, Vec<u8>)>),
    Files(std::collections::BTreeMap<String, Vec<u8>>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnclosureFitRequest {
    datum: String,
    endpoint: String,
}
