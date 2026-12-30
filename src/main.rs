use etchline::engine::{Engine, read_json};
use etchline::error::CallError;
use etchline::{mcp, model::Result};
use serde_json::json;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::PathBuf;

mod cli_completion;

const COMMANDS: &[&str] = &[
    "apply",
    "export",
    "fab-compare",
    "fab-inspect",
    "find",
    "help",
    "import",
    "inspect",
    "library",
    "mcp",
    "new",
    "render",
    "replay",
    "reroute",
    "route",
    "status",
    "tx",
    "view",
];

fn takes_project(command: &str) -> bool {
    COMMANDS.contains(&command) && !matches!(command, "fab-compare" | "fab-inspect" | "help")
}

const USAGE: &str = "etchline [--json-errors] [--catalog CATALOG.json]... [--artifact-dir DIRECTORY] [--publish-dir DIRECTORY] [--expect-member NAME]... [--replace-publication] <command> ([--] PROJECT | --workspace DESCRIPTOR.json) | etchline --commands | etchline --tool-catalog [--effect read|mutate|publish] | etchline --completion bash|zsh\n\
    help [COMMAND]\n\
    find PROJECT [QUERY] | find PROJECT --batch REQUEST.json\n\
    library PROJECT REQUEST.json\n\
    new PROJECT SEED.json\n\
    status PROJECT [REVISION]\n\
    apply PROJECT REVISION BATCH.json [--dry-run] | apply PROJECT REVISION --auto-place [LIMIT] [--dry-run]\n\
    apply PROJECT REVISION --auto-place-options OPTIONS.json [--dry-run]\n\
    import PROJECT REVISION FOOTPRINT.json [--preview]\n\
    import PROJECT REVISION (netlist|dxf|svg) FILE [--preview]\n\
    import PROJECT REVISION kicad-pcb FILE [--options OPTIONS.json] [--preview]\n\
    import PROJECT REVISION kicad-netlist FILE [--preview]\n\
    import PROJECT REVISION kicad FILE [--options OPTIONS.json] [--preview]\n\
    route PROJECT REVISION [NET [through X,Y]] [--search-stats] [--trace-bytes N] [--dry-run]\n\
    route PROJECT REVISION pair ID [--coupled] [--search-nodes N] [--search-stats] [--dry-run]\n\
    reroute PROJECT REVISION NET [NET ...] [--search-stats] [--trace-bytes N] [--dry-run]\n\
    fab-compare LEFT_BUNDLE RIGHT_BUNDLE\n\
    fab-inspect BUNDLE [--verify]\n\
    inspect PROJECT [REVISION [ARTIFACT_DIR]] [--schematic|--electrical-contracts|--erc|--silkscreen|--rules|--pour|--ratsnest|--placement|--copper|--pads|--assembly|--stencil|--stencil-compare|--stackup|--plane-continuity|--dfm|--dfm-compare|--mechanical] [--sheet ID]\n\
    inspect PROJECT --request REQUEST.json [ARTIFACT_DIR]\n\
    inspect PROJECT REVISION --report-output [--] FILE\n\
    inspect PROJECT --plane-continuity REQUEST.json [ARTIFACT_DIR]\n\
    inspect PROJECT REV --copper-diff AGAINST LAYER [ARTIFACT_DIR]\n\
    inspect PROJECT REV --silk-diff AGAINST SIDE [ARTIFACT_DIR]\n\
    inspect PROJECT REV --schematic-diff AGAINST [ARTIFACT_DIR]\n\
    inspect PROJECT --verify [--profile PROFILE.json] | --warn-findings | --help-topic TOPIC | --workspace-config | --workspace-check | --workspace-verify | --workspace-artifacts | --workspace-managed | --workspace-cleanup | --resolve-report REFERENCE.json | --workspace-drift SNAPSHOT_MANIFEST.json\n\
    export PROJECT --panel PANEL_REQUEST.json [ARTIFACT_DIR]\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --schematic-print [--sheet ID]\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --electrical-contract-evidence\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --electrical-contracts\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --schematic-hierarchy\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --kicad-pcb [--kicad-version legacy|modern] | --kicad-footprints\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --fab [--variant NAME] [--stencil] [--member-digests] [--issue-ledger] [--verification-report] [--release]\n\
    export PROJECT REVISION --plan svg,schematic\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] [--schematic|--svg|--glb|--mechanical-glb|--stackup-svg|--insertion|--polarity|--stl|--obj|--3mf] [--sheet ID] [--board-only]\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] [--svg] [--side top|bottom | --inner-layer NAME] [--ratsnest] [--pair ID]\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --mask --side top|bottom\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --paste --side top|bottom [--variant NAME]\n\
    export PROJECT [REVISION [ARTIFACT_DIR]] --experimental (--step [--board-only] | --blend [--board-only])\n\
    render PROJECT [REVISION [ARTIFACT_DIR]] [--preset draft|standard|high] [--view VIEW] [--solder-mask COLOR] [--surface-finish enig|hasl] [--resolution WIDTHxHEIGHT] [--board-thickness-mm MM] [--copper-thickness-um UM] [--transparent]\n\
    view PROJECT [PORT [ARTIFACT_DIR]]\n\
    replay PROJECT TRANSCRIPT [ARTIFACT_DIR]\n\
    mcp PROJECT [ARTIFACT_DIR] [--full-schema]\n\
    tx PROJECT status | format | compatibility-preview | conversion-preview FORMAT | history | metadata [--cache] | descendants REVISION | branch-difference LEFT RIGHT | snapshot-reachability REVISION... | snapshot-identity REVISION | eco-identity REVISION BOARD_ID REQUEST_KEY | baseline-assembly REVISION BASELINE_ID | approval-reviewers REVISION PACKAGE_ID | block-ports REVISION INSTANCE | bus-range REVISION BUS_ID | bus-slice-review REVISION | bus-aliases REVISION [OUTPUT.zip] | pin-bank-voltage REVISION DEVICE BANK | pin-pair-review REVISION DEVICE | pin-package-migration REVISION DEVICE MIGRATION [OUTPUT.zip] | firmware-gpio REVISION MAP | firmware-mux-review REVISION DEVICE | firmware-map-comparison REVISION COMPARISON [OUTPUT.zip] | power-sequence REVISION SEQUENCE | power-shutdown-review REVISION SEQUENCE | power-brownout REVISION SEQUENCE CASE [OUTPUT.zip] | power-budget-modes REVISION BUDGET | power-load-review REVISION BUDGET | power-headroom REVISION BUDGET SUPPLY [OUTPUT.zip] | battery-capacity REVISION BATTERY | battery-reserve-review REVISION BATTERY | battery-runtime REVISION BATTERY SCENARIO [OUTPUT.zip] | dc-copper-branch REVISION NETWORK BRANCH | dc-temperature-review REVISION NETWORK | dc-island-study REVISION NETWORK STUDY [OUTPUT.zip] | dc-reference-review REVISION NETWORK SELECTION | dc-voltage-review REVISION NETWORK | dc-current-balance REVISION NETWORK CHECK [OUTPUT.zip] | thermal-component-loss REVISION LOSS | thermal-heatsink-review REVISION | thermal-temperature-margin REVISION CHECK [OUTPUT.zip] | spice-model-file REVISION MODEL | spice-include-review REVISION | spice-share REVISION GRAPH [OUTPUT.zip] | compare-spice-source OLD NEW SOURCE_ID | spice-exclusion-review REVISION [OUTPUT.zip] | sim-run REVISION REQUEST.json EXECUTABLE | experiment-run REVISION RUN_ID [OUTPUT.zip] | waveform-alignment REVISION ALIGNMENT_ID [OUTPUT.zip] | tolerance-yield REVISION STUDY_ID [OUTPUT.zip] | clock-domain-crossing REVISION CROSSING_ID [OUTPUT.zip] | channel-uncertainty REVISION BUDGET_ID [OUTPUT.zip] | flex-stiffener REVISION STIFFENER_ID [OUTPUT.zip] | fold-flat-recovery REVISION RECOVERY_ID [OUTPUT.zip] | hdi-via-fill REVISION REQUIREMENT_ID [OUTPUT.zip] | coupon-removal REVISION BOUNDARY_ID [OUTPUT.zip] | serial-retirement REVISION RETIREMENT_ID [OUTPUT.zip] | compare-boundary-instructions OLD NEW LENGTHS_ID | boundary-bypass-review REVISION | boundary-output-states REVISION STATES_ID [OUTPUT.zip] | bsdl-package REVISION MAP_ID | flying-isolation REVISION CHECK_ID [OUTPUT.zip] | flying-continuity-review REVISION | compare-flying-visits OLD NEW PLAN_ID | flying-probe-reach REVISION PLAN_ID | functional-cleanup REVISION CLEANUP_ID [OUTPUT.zip] | functional-retry-review REVISION | compare-functional-windows OLD NEW WINDOW_ID | compare-unit-results OLD NEW RECORD_ID | test-results-retest REVISION RECORD_ID [OUTPUT.zip] | test-result-failure-review REVISION | station-identity REVISION RECORD_ID | compare-transfer-efficiency OLD NEW EFFICIENCY_ID | compare-soak-duration OLD NEW SOAK_ID | compare-occlusion-masks OLD NEW MASK_ID | compare-void-fractions OLD NEW MEASUREMENT_ID | compare-placement-genealogy OLD NEW GENEALOGY_ID | compare-attrition-allowances OLD NEW ALLOWANCE_ID | compare-reel-offsets OLD NEW OFFSET_ID | line-changeover REVISION RECORD_ID [OUTPUT.zip] | line-tray-review REVISION | line-feeder-assignment REVISION ASSIGNMENT_ID | print-inspection REVISION RECORD_ID [OUTPUT.zip] | peak-temperature-review REVISION REVIEW_ID [OUTPUT.zip] | false-positive-disposition REVISION RECORD_ID [OUTPUT.zip] | inspection-sampling-rule REVISION RULE_ID [OUTPUT.zip] | printing-deposit-review REVISION | time-above-liquidus-review REVISION | inspection-defect-review REVISION | joint-inventory REVISION INVENTORY_ID | bridge-annotation-review REVISION | supplier-lot REVISION LOT_ID | lot-quarantine-review REVISION | recall-scope REVISION SCOPE_ID [OUTPUT.zip] | split-order REVISION COSTING_ID | review-split-order REVISION COSTING_ID | repair-post-check REVISION CHECK_ID CURRENT_INSTALLATION [OUTPUT.zip] | repair-heat-review REVISION | repair-heat-review REVISION | compare-repair-orientation OLD NEW ORIENTATION_ID | service-kit-review REVISION KIT_ID FIRST SECOND | failure-root-cause-review REVISION | compare-reliability-observations OLD NEW OBSERVATION_ID | reliability-campaign REVISION COMPARISON_ID [OUTPUT.zip] | saved-reference-review REVISION | compare-search-connectivity OLD NEW QUERY_ID | search-provenance-archive REVISION PROVENANCE_ID [OUTPUT.zip] | field-recall-rehearsal REVISION ID [OUTPUT.zip] | factory-handoff-review REVISION WORKSPACE | historical-replay REVISION ID SOURCE.etch | controller-rehearsal REVISION ID | review-returned-comments REVISION | review-attachment REVISION REDACTION_ID [OUTPUT.zip] | disclosure-audit REVISION AUDIT_ID [OUTPUT.zip] | review-drawings REVISION PROFILE_ID [OUTPUT.zip] | search-provenance REVISION PROVENANCE_ID | reference-index REVISION INDEX_ID | reliability-cohort REVISION COHORT_ID | reliability-review REVISION DENOMINATOR_ID | corrective-closure REVISION CLOSURE_ID [OUTPUT.zip] | compare-failure-attachment OLD NEW ATTACHMENT_ID | incident-intake REVISION INCIDENT_ID | compare-service-measurement OLD NEW CALLOUT_ID | service-revision-applicability REVISION OWNER_ID UNIT_ID UNIT_REVISION [OUTPUT.zip] |  field-replaceable-unit REVISION UNIT_ID | repair-removal REVISION SEQUENCE_ID | compare-currency OLD_REV OLD_ID NEW_REV NEW_ID | lead-time REVISION ALTERNATIVES_ID [OUTPUT.zip] | supplier-quote REVISION QUOTE_ID | unit-conversion REVISION CONVERSION_ID | minimum-order-multiple-review REVISION | shortage-dates REVISION SHORTAGE_ID [OUTPUT.zip] | squeegee-limit REVISION LIMIT_ID | thermocouple-assignment REVISION ASSIGNMENT_ID | camera-field-coverage REVISION COVERAGE_ID | functional-resource-binding REVISION BINDING_ID | fixture-drill-chart REVISION CHART_ID [OUTPUT.zip] | fixture-force-review REVISION | compare-fixture-support OLD NEW POST_ID | fixture-datums REVISION DATUM_ID | probe-selection REVISION PLAN_ID [OUTPUT.zip] | probe-spacing-review REVISION | compare-probe-approach OLD NEW CHECK_ID | probe-coverage REVISION OBJECTIVE_ID | serial-data-matrix-review REVISION | compare-serial-legend OLD NEW LEGEND_ID | board-serial-batch REVISION BATCH_ID | coupon-registration-review REVISION | compare-coupon-vias OLD NEW CHAIN_ID | coupon-rail REVISION RAIL_ID | hdi-stagger-review REVISION | compare-hdi-capture OLD NEW STACK_ID | hdi-lamination REVISION PLAN_ID | fold-sequence-review REVISION | compare-fold-component OLD NEW RECORD_ID | fold-hinges REVISION GRAPH_ID | flex-radius-review REVISION | compare-flex-bend-axis OLD NEW AXIS_ID | flex-region REVISION REGION_ID | channel-deskew-review REVISION | compare-channel-cable OLD NEW RECORD_ID | channel-connectors REVISION RECORD_ID | clock-jitter-review REVISION | compare-clock-fanout OLD NEW LIMIT_ID | clock-source REVISION SOURCE_ID | tolerance-corner-review REVISION PLAN_ID | compare-tolerance-samples OLD NEW SAMPLE_SET_ID | component-tolerance REVISION COMPONENT | waveform-settling-review REVISION | compare-waveform-pulse OLD NEW PULSE_ID | waveform-trace REVISION TRACE_ID | experiment-parameter-review REVISION PLAN_ID | compare-transient-sampling OLD NEW SAMPLING_ID | experiment-dc-sweep REVISION SWEEP_ID | spice-subcircuit-review REVISION | spice-ground-aliases REVISION ALIAS_ID | block-port-migration REVISION MIGRATION_ID | block-upgrade-review REVISION | block-upgrade-batch REVISION BATCH_ID [OUTPUT.zip] | block-version REVISION PIN_ID [OUTPUT.zip] | block-isolation REVISION | approval-transfer REVISION TRANSFER_ID OUTPUT.zip | approval-rejections REVISION PACKAGE_ID | merge-symbol REVISION MATCH_ID | layout-moves REVISION MATCH_ID | layout-outline REVISION | layout-lock REVISION MATCH_ID [OUTPUT.zip] | merge-properties REVISION | merge-replay REVISION DECISION_ID ANCESTOR [OUTPUT.zip] | baseline-review REVISION BASELINE_ID | baseline-retirement REVISION BASELINE_ID [OUTPUT.zip] | eco-review REVISION | eco-dependencies REVISION [OUTPUT.zip] | annotation REVISION | annotate REVISION ANNOTATION.json | merge-annotation REVISION MERGE.json | audit [--revision REVISION] | pending | storage | prune-preview | retention-preview REQUEST.json | compact-copy REQUEST.json | (checkpoint|restore) REVISION NAME | undo REVISION | snapshot REVISION [ARTIFACT_DIR] | lineage NAME [ARTIFACT_DIR] | compact [ARTIFACT_DIR] | backup [ARTIFACT_DIR] | backup-rotate OUTPUT.zip | verify-backup BACKUP | restore-backup BACKUP | restore-publication SOURCE DIRECTORY | workspace-snapshot DIRECTORY | deduplicate COPY.etch | convert-minimum COPY.etch | history-bundle OUTPUT.zip | bundle-history [REVISION] | compare-history OTHER.zip | compare-pending LEFT RIGHT | recover-pending NAME [ARTIFACT_DIR]";

fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let (arguments, json_errors) = match arguments.as_slice() {
        [flag, rest @ ..] if flag == "--json-errors" => (rest, true),
        args => (args, false),
    };
    if let Err(error) = dispatch(arguments, io::stdout().lock(), json_errors) {
        let mut stderr = io::stderr().lock();
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe)
        {
            let error = CallError::new("broken_pipe", "The output pipe closed.").at("stdout");
            let _ = writeln!(stderr, "{error}");
        } else if json_errors && error.downcast_ref::<CallError>().is_none() {
            let error = CallError::new("cli_error", &error);
            let _ = writeln!(stderr, "{error}");
        } else {
            let _ = writeln!(stderr, "{error}");
        }
        if error
            .downcast_ref::<CallError>()
            .is_some_and(|error| error.code() == "verification_rule_failure")
        {
            std::process::exit(2);
        }
        std::process::exit(1);
    }
}

fn unknown_command(command: &str) -> CallError {
    CallError::new("unknown_command", format!("Unknown command {command}.")).at("command")
}

fn command_usage(command: &str) -> impl Iterator<Item = &'static str> {
    USAGE.lines().skip(1).map(str::trim).filter(move |line| {
        let name = line.split_ascii_whitespace().next();
        if command == "release" {
            matches!(name, Some("fab-inspect" | "fab-compare"))
                || name == Some("export") && line.contains("--release")
        } else {
            name == Some(command)
        }
    })
}

fn write_command_help(command: &str, mut output: impl Write) -> Result<()> {
    let mut usage = command_usage(command).peekable();
    if usage.peek().is_none() {
        return Err(unknown_command(command).into());
    }
    for line in usage {
        writeln!(output, "etchline {line}")?;
    }
    if command == "apply" {
        writeln!(
            output,
            "\nPROJECT names the native project. REVISION is the expected current revision."
        )?;
        writeln!(
            output,
            "BATCH.json is a file containing the ordered edit array."
        )?;
        writeln!(
            output,
            "Use --dry-run to preview the batch without saving it."
        )?;
    }
    Ok(())
}

fn invalid_option(option: &str) -> CallError {
    CallError::new("invalid_option", format!("Unsupported option {option}.")).at("option")
}

fn revision(value: &str) -> Result<u64> {
    if value.starts_with("--") {
        return Err(invalid_option(value).into());
    }
    value.parse::<u64>().map_err(|cause| {
        let problem = if value.starts_with('-')
            && value[1..].bytes().all(|byte| byte.is_ascii_digit())
            && value.len() > 1
        {
            "A revision cannot be negative."
        } else if matches!(cause.kind(), std::num::IntErrorKind::PosOverflow) {
            "The revision is larger than the maximum unsigned 64-bit value."
        } else {
            "Expected a nonnegative integer."
        };
        CallError::new(
            "invalid_arguments",
            format!("Invalid revision {value:?}. {problem}"),
        )
        .at("revision")
        .into()
    })
}

fn number<T: std::str::FromStr>(text: &str, field: &'static str) -> Result<T> {
    text.parse().map_err(|_| {
        CallError::new("invalid_arguments", "Expected a valid number.")
            .at(field)
            .into()
    })
}

fn finite_number(text: &str, field: &'static str) -> Result<f64> {
    let value: f64 = number(text, field)?;
    if !value.is_finite() {
        return Err(
            CallError::new("invalid_arguments", "Expected a finite number.")
                .at(field)
                .into(),
        );
    }
    Ok(value)
}

fn input_file_error(path: &OsStr, error: impl std::fmt::Display) -> CallError {
    let path = std::path::Path::new(path);
    CallError::new(
        "input_file",
        format!("Could not read input file {}. {error}", path.display()),
    )
    .at("input_path")
}

fn read_input_json(path: &OsStr) -> Result<serde_json::Value> {
    read_json(path).map_err(|error| input_file_error(path, error).into())
}

fn text_argument(index: usize, argument: &OsStr) -> Result<&str> {
    argument.to_str().ok_or_else(|| {
        CallError::new(
            "invalid_arguments",
            format!("Command-line argument {} must be valid UTF-8.", index + 1),
        )
        .at("arguments")
        .into()
    })
}

fn artifact_argument(args: &[&str]) -> Option<usize> {
    match args {
        ["mcp", _, directory] | ["mcp", _, directory, "--full-schema"]
            if *directory != "--full-schema" =>
        {
            Some(2)
        }
        ["replay" | "view", _, _, _] => Some(3),
        ["inspect", _, _, "--report-output", "--", _] => Some(5),
        ["inspect", _, _, "--report-output", _] => Some(4),
        ["render" | "export", _, revision, directory, ..]
            if !revision.starts_with("--") && !directory.starts_with("--") =>
        {
            Some(3)
        }
        ["export", _, "--panel", _, _] | ["inspect", _, "--request", _, _] => Some(4),
        ["inspect", _, _, "--schematic-diff", _, _] => Some(5),
        ["inspect", _, _, "--copper-diff" | "--silk-diff", _, _, _] => Some(6),
        ["inspect", _, revision, directory, ..]
            if !revision.starts_with("--") && !directory.starts_with("--") =>
        {
            Some(3)
        }
        [
            "tx",
            _,
            "recover-pending"
            | "lineage"
            | "snapshot"
            | "restore-publication"
            | "workflow-start"
            | "workflow-resume"
            | "workflow-status",
            _,
            _,
        ] => Some(4),
        [
            "tx",
            _,
            "backup" | "compact" | "workspace-snapshot" | "deduplicate" | "convert-minimum"
            | "history-bundle" | "backup-rotate",
            _,
        ] => Some(3),
        _ => None,
    }
}

fn import_source_argument(args: &[&str]) -> Option<usize> {
    match args {
        ["import", _, _, _] | ["import", _, _, _, "--preview"] => Some(3),
        [
            "import",
            _,
            _,
            "netlist" | "dxf" | "svg" | "kicad-netlist" | "kicad" | "kicad-pcb",
            _,
            ..,
        ] => Some(4),
        _ => None,
    }
}

fn request_file_argument(args: &[&str]) -> Option<usize> {
    match args {
        ["library" | "replay", _, _, ..] => Some(2),
        ["fab-inspect", _, "--verify"] => Some(1),
        ["tx", _, "restore-publication", _, _]
        | ["tx", _, "verify-publication" | "workflow-verify", _] => Some(3),
        [
            "tx",
            _,
            "retention-preview" | "compact-copy" | "compare-history",
            _,
        ] => Some(3),
        ["find", _, "--batch", _]
        | [
            "inspect",
            _,
            "--request" | "--resolve-report" | "--workspace-drift",
            _,
            ..,
        ]
        | ["export", _, "--panel", _, ..] => Some(3),
        ["inspect", _, "--verify", "--profile", _] => Some(4),
        ["apply", _, _, "--auto-place-options", _, ..] => Some(4),
        ["apply", _, _, "--auto-place", ..] => None,
        ["apply", _, _, _, ..] => Some(3),
        ["import", _, _, "kicad" | "kicad-pcb", _, "--options", _, ..] => Some(6),
        _ => None,
    }
}

fn dispatch(arguments: &[OsString], mut output: impl Write, json_errors: bool) -> Result<()> {
    match arguments {
        [flag, shell] if flag == "--completion" => {
            return cli_completion::write_script(text_argument(1, shell)?, output);
        }
        [flag, prefix, words @ ..] if flag == "--complete" => {
            return cli_completion::write_candidates(prefix, words, output);
        }
        _ => {}
    }
    let mut native = arguments;
    let mut catalogs = Vec::new();
    let mut named_artifacts = None;
    let mut publication = None;
    let mut publication_members = Vec::new();
    let mut replace_publication = false;
    while let [flag, path, tail @ ..] = native {
        match flag.to_str() {
            Some("--catalog") => catalogs.push(PathBuf::from(path)),
            Some("--artifact-dir") if named_artifacts.is_none() => {
                named_artifacts = Some(PathBuf::from(path));
            }
            Some("--artifact-dir") => {
                return Err(
                    CallError::new("conflicting_options", "Specify --artifact-dir once.")
                        .at("artifact_directory")
                        .into(),
                );
            }
            Some("--replace-publication") if !replace_publication => {
                replace_publication = true;
                native = &native[1..];
                continue;
            }
            Some("--replace-publication") => {
                return Err(CallError::new(
                    "conflicting_options",
                    "Specify --replace-publication once.",
                )
                .at("publication")
                .into());
            }
            Some("--expect-member") => {
                let member = path.to_str().ok_or_else(|| {
                    CallError::new(
                        "invalid_arguments",
                        "Expected a UTF-8 publication filename.",
                    )
                    .at("publication_members")
                })?;
                publication_members.push(member.to_owned());
            }
            Some("--publish-dir") if publication.is_none() => {
                publication = Some(PathBuf::from(path))
            }
            Some("--publish-dir") => {
                return Err(
                    CallError::new("conflicting_options", "Specify --publish-dir once.")
                        .at("publication")
                        .into(),
                );
            }
            _ => break,
        }
        native = tail;
    }
    let offset = arguments.len() - native.len();
    let command = native.first().and_then(|value| value.to_str());
    let uses_project = command.is_some_and(takes_project);
    let literal_project = uses_project && native.get(1).is_some_and(|arg| arg == "--");
    let workspace = if uses_project && native.get(1).is_some_and(|arg| arg == "--workspace") {
        let path = native.get(2).ok_or_else(|| {
            CallError::new("invalid_arguments", "Supply the workspace descriptor path.")
                .at("workspace")
        })?;
        Some(etchline::workspace::Descriptor::read(path)?)
    } else {
        None
    };
    let native = if let Some(descriptor) = &workspace {
        let mut normalized = native.to_vec();
        normalized[1] = descriptor.project().as_os_str().to_owned();
        normalized.remove(2);
        Cow::Owned(normalized)
    } else if literal_project {
        let mut normalized = native.to_vec();
        normalized.remove(1);
        Cow::Owned(normalized)
    } else {
        Cow::Borrowed(native)
    };
    let descriptor_artifacts = workspace
        .as_ref()
        .and_then(|descriptor| descriptor.artifacts())
        .map(PathBuf::from);
    let text: Vec<_> = native
        .iter()
        .map(|argument| argument.to_str().unwrap_or_default())
        .collect();
    let args = text.as_slice();
    let artifact_index = artifact_argument(args);
    let import_index = import_source_argument(args);
    let request_index = request_file_argument(args);
    if named_artifacts.is_some() && artifact_index.is_some() {
        return Err(CallError::new(
            "conflicting_options",
            "Choose either --artifact-dir or the positional artifact directory.",
        )
        .at("artifact_directory")
        .into());
    }
    let artifact_directory = named_artifacts.or_else(|| {
        artifact_index
            .filter(|&index| native[index].to_str().is_none())
            .map(|index| PathBuf::from(&native[index]))
    });
    for (index, argument) in native.iter().enumerate() {
        if !(index == 1 && uses_project
            || Some(index) == artifact_index
            || Some(index) == import_index
            || Some(index) == request_index)
        {
            text_argument(
                offset + index + usize::from((literal_project || workspace.is_some()) && index > 0),
                argument,
            )?;
        }
    }
    if native.as_ref() == ["--version"] {
        writeln!(output, "etchline {}", env!("CARGO_PKG_VERSION"))?;
        return Ok(());
    }
    if native.is_empty() || matches!(native.as_ref(), [flag] if flag == "--help" || flag == "-h") {
        writeln!(output, "{USAGE}")?;
        return Ok(());
    }
    match args {
        ["--tool-catalog"] => {
            writeln!(
                output,
                "{}",
                etchline::mcp::local_tool_catalog(None, !catalogs.is_empty())?
            )?;
            return Ok(());
        }
        ["--tool-catalog", "--effect", effect] => {
            writeln!(
                output,
                "{}",
                etchline::mcp::local_tool_catalog(Some(effect), !catalogs.is_empty())?
            )?;
            return Ok(());
        }
        _ => {}
    }
    if args == ["--commands"] {
        let commands = COMMANDS
            .iter()
            .map(|command| {
                json!({"id": command, "project_argument": takes_project(command),
                "usage": command_usage(command).collect::<Vec<_>>()})
            })
            .collect::<Vec<_>>();
        writeln!(
            output,
            "{}",
            json!({"commands":commands,"help_topics":["release"]})
        )?;
        return Ok(());
    }
    if args == ["help"] {
        writeln!(output, "{USAGE}")?;
        return Ok(());
    }
    if !literal_project && let [topic, "--help" | "-h"] | ["help", topic] = args {
        return write_command_help(topic, &mut output);
    }
    if !command.is_some_and(|command| COMMANDS.contains(&command)) {
        let command = args[0];
        if command.starts_with('-') {
            return Err(invalid_option(command).into());
        }
        return Err(unknown_command(command).into());
    }
    if replace_publication && publication.is_none() {
        return Err(CallError::new(
            "invalid_arguments",
            "--replace-publication requires --publish-dir.",
        )
        .at("publication")
        .into());
    }
    if !publication_members.is_empty() && publication.is_none() {
        return Err(CallError::new(
            "invalid_arguments",
            "--expect-member requires --publish-dir.",
        )
        .at("publication_members")
        .into());
    }
    if publication.is_some() {
        if command != Some("export") {
            return Err(invalid_option("--publish-dir").into());
        }
        if artifact_directory.is_some() || artifact_index.is_some() {
            return Err(CallError::new(
                "conflicting_options",
                "Choose either an artifact directory or --publish-dir.",
            )
            .at("publication")
            .into());
        }
    }
    if let ["inspect", _, rev, "--report-output", _]
    | ["inspect", _, rev, "--report-output", "--", _] = args
    {
        let selected = revision(rev)?;
        let destination = native.last().expect("an inspection report destination");
        if args.len() == 5
            && destination
                .to_str()
                .is_some_and(|value| value.starts_with('-'))
        {
            return Err(CallError::new(
                "invalid_arguments",
                "Put -- before a report filename beginning with a dash.",
            )
            .at("report")
            .into());
        }
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let result = engine.inspect_to_file(selected, std::path::Path::new(destination))?;
        writeln!(output, "{result}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-drift", _] = args {
        let descriptor = workspace.as_ref().ok_or_else(|| {
            CallError::new(
                "invalid_arguments",
                "Workspace drift inspection requires --workspace.",
            )
            .at("workspace")
        })?;
        let report = descriptor.input_drift(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["inspect", _, "--resolve-report", _] = args {
        let reference = read_input_json(&native[3])?;
        let resolved =
            etchline::workspace::resolve_report(std::path::Path::new(&native[1]), &reference)?;
        writeln!(output, "{resolved}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-cleanup"] = args {
        let report = etchline::workspace::cleanup_preview(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            artifact_directory.as_deref(),
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-managed"] = args {
        let report = etchline::workspace::managed_artifacts(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            artifact_directory.as_deref(),
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-artifacts"] = args {
        let report = etchline::workspace::artifact_roles(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            artifact_directory.as_deref(),
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if json_errors
        && (matches!(
            args,
            ["inspect", _]
                | ["inspect", _, "--verify" | "--warn-findings"]
                | ["inspect", _, "--verify", "--profile", _]
        ) || matches!(args, ["inspect", _, revision, ..] if revision.parse::<u64>().is_ok()))
    {
        let path = std::path::Path::new(&native[1]);
        if let Err(error) = std::fs::metadata(path)
            && error.kind() == io::ErrorKind::NotFound
        {
            return Err(CallError::new(
                "project_not_found",
                format!("Project input {} was not found.", path.display()),
            )
            .at("project")
            .into());
        }
    }
    let verification = match args {
        ["inspect", _, mode @ ("--verify" | "--warn-findings")] => Some((*mode, None)),
        ["inspect", _, "--verify", "--profile", _] => Some(("--verify", Some(&native[4]))),
        _ => None,
    };
    if let Some((mode, profile)) = verification {
        let engine = Engine::new(&native[1], artifact_directory.or(descriptor_artifacts))
            .with_catalogs(catalogs)?;
        let request = if let Some(profile) = profile {
            json!({"view":"rules","drc_gate":read_input_json(profile)?})
        } else {
            json!({"view":"board"})
        };
        let report = engine.call("inspect", request)?;
        writeln!(output, "{report}")?;
        if report["ok"] != true {
            if mode == "--warn-findings" {
                let warning = CallError::new(
                    "verification_warning",
                    "Inspection found design rule issues.",
                )
                .at("report");
                writeln!(io::stderr().lock(), "{warning}")?;
                return Ok(());
            }
            return Err(CallError::new(
                "verification_rule_failure",
                "Completed verification found design rule issues.",
            )
            .at("report")
            .into());
        }
        return Ok(());
    }
    if let ["inspect", _, "--workspace-verify"] = args {
        let report = etchline::workspace::verify(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            &catalogs,
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-check"] = args {
        let report = etchline::workspace::preflight(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            &catalogs,
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["inspect", _, "--workspace-config"] = args {
        let configuration = etchline::workspace::configuration(
            std::path::Path::new(&native[1]),
            workspace.as_ref(),
            artifact_directory.as_deref(),
            &catalogs,
        )?;
        writeln!(output, "{configuration}")?;
        return Ok(());
    }
    if let Some(descriptor) = &workspace
        && catalogs.is_empty()
    {
        catalogs.extend(
            descriptor
                .catalogs()
                .iter()
                .map(|catalog| catalog.path.clone()),
        );
    }
    if let ["tx", _, "branch-difference", left, right] = args {
        let report = etchline::project::compare_branch_snapshots(
            std::path::Path::new(&native[1]),
            left.parse()?,
            right.parse()?,
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "snapshot-reachability", roots @ ..] = args {
        let roots = roots
            .iter()
            .map(|root| revision(root))
            .collect::<Result<Vec<_>>>()?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |p| {
            p.snapshot_reachability_report(&roots)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-pending", left, right] = args {
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::compare_recovery_candidates(path, left, right)?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-history", _] = args {
        let engine = Engine::new(&native[1], None);
        let report = engine.compare_history_bundles(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "backup-rotate", _] = args {
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let report = engine.rotate_project_backup(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "history-bundle", _] = args {
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let report = engine.write_history_bundle(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "convert-minimum", _] = args {
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let report = engine.convert_project_minimum(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "deduplicate", _] = args {
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let report = engine.deduplicate_project(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "workspace-snapshot", _] = args {
        let descriptor = workspace.as_ref().ok_or_else(|| {
            CallError::new(
                "invalid_arguments",
                "Workspace snapshots require --workspace.",
            )
            .at("workspace")
        })?;
        let report = descriptor.write_snapshot(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["fab-inspect", _, "--verify"] = args {
        let report = Engine::verify_fabrication_archive(std::path::Path::new(&native[1]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "design-guide", rev, component, net] = args {
        let report = Engine::new(&native[1], None).design_guide(revision(rev)?, component, net)?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "workflow-status", rev, _] = args {
        let report = Engine::new(&native[1], None)
            .status_workflow(revision(rev)?, std::path::Path::new(&native[4]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "workflow-verify", _] = args {
        let report = Engine::verify_workflow(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "workflow-resume", rev, _] = args {
        let engine = Engine::new(&native[1], None);
        let report = engine
            .with_catalogs(catalogs)?
            .resume_workflow(revision(rev)?, std::path::Path::new(&native[4]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "workflow-start", rev, _] = args {
        let engine = Engine::new(&native[1], None);
        let report = engine
            .with_catalogs(catalogs)?
            .start_workflow(revision(rev)?, std::path::Path::new(&native[4]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "verify-publication", _] = args {
        let report = Engine::verify_publication(std::path::Path::new(&native[3]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "restore-publication", _, _] = args {
        let engine = Engine::new(&native[1], None).with_catalogs(catalogs)?;
        let report = engine.restore_publication(
            std::path::Path::new(&native[3]),
            std::path::Path::new(&native[4]),
        )?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["replay", _, _, rest @ ..] = args {
        if rest.len() > 1 {
            return Err(USAGE.into());
        }
        let artifacts = artifact_directory
            .or_else(|| rest.first().map(PathBuf::from))
            .or(descriptor_artifacts)
            .unwrap_or_else(|| {
                etchline::workspace::default_artifacts(std::path::Path::new(&native[1]))
            });
        let engine = Engine::new(&native[1], Some(artifacts.clone())).with_catalogs(catalogs)?;
        let input = std::io::BufReader::new(
            std::fs::File::open(&native[2]).map_err(|error| input_file_error(&native[2], error))?,
        );
        return mcp::replay(&engine, &artifacts, input, &mut output);
    }
    if let ["mcp", _, tail @ ..] = args {
        let (full_schema, artifacts) = match tail.strip_suffix(&["--full-schema"]) {
            Some(artifacts) => (true, artifacts),
            None => (false, tail),
        };
        if artifacts.len() > 1 {
            return Err(USAGE.into());
        }
        let engine = Engine::new(
            &native[1],
            artifact_directory
                .or_else(|| artifacts.first().map(PathBuf::from))
                .or(descriptor_artifacts),
        )
        .with_catalogs(catalogs)?;
        return mcp::serve_queued(
            &engine,
            io::BufReader::new(io::stdin()),
            &mut output,
            full_schema,
        );
    }
    if let ["view", _, tail @ ..] = args {
        if tail.len() > 2 {
            return Err(USAGE.into());
        }
        let port = tail
            .first()
            .map_or(Ok(8765), |value| number::<u16>(value, "port"))?;
        let engine = Engine::new(
            &native[1],
            artifact_directory
                .or_else(|| tail.get(1).map(PathBuf::from))
                .or(descriptor_artifacts),
        )
        .with_catalogs(catalogs)?;
        let started = engine.call("viewer", json!({"action":"start","port":port}))?;
        writeln!(
            output,
            "{}\nPress Enter to stop the local viewer.",
            started["url"]
        )?;
        output.flush()?;
        let mut input = String::new();
        std::io::stdin().read_line(&mut input)?;
        engine.call("viewer", json!({"action":"stop"}))?;
        return Ok(());
    }
    if let ["render", _, tail @ ..] = args {
        let split = tail
            .iter()
            .position(|value| value.starts_with("--"))
            .unwrap_or(tail.len());
        let (selection, options) = tail.split_at(split);
        if selection.len() > 2 {
            return Err(USAGE.into());
        }
        let mut options = options.iter().copied();
        let mut settings = serde_json::Map::new();
        while let Some(option) = options.next() {
            let (key, value) = match option {
                "--preset" => ("preset", json!(options.next().ok_or(USAGE)?)),
                "--view" => ("view", json!(options.next().ok_or(USAGE)?)),
                "--solder-mask" => ("solder_mask", json!(options.next().ok_or(USAGE)?)),
                "--surface-finish" => ("surface_finish", json!(options.next().ok_or(USAGE)?)),
                "--board-thickness-mm" => (
                    "board_thickness_mm",
                    json!(finite_number(
                        options.next().ok_or(USAGE)?,
                        "board_thickness_mm"
                    )?),
                ),
                "--copper-thickness-um" => (
                    "copper_thickness_um",
                    json!(finite_number(
                        options.next().ok_or(USAGE)?,
                        "copper_thickness_um"
                    )?),
                ),
                "--resolution" => {
                    let (width, height) = options
                        .next()
                        .and_then(|value| value.split_once('x'))
                        .ok_or(USAGE)?;
                    if settings
                        .insert("height".into(), json!(number::<u32>(height, "resolution")?))
                        .is_some()
                    {
                        return Err("duplicate render resolution".into());
                    }
                    ("width", json!(number::<u32>(width, "resolution")?))
                }
                "--transparent" => ("transparent", json!(true)),
                _ => return Err(invalid_option(option).into()),
            };
            if settings.insert(key.to_owned(), value).is_some() {
                return Err(format!("duplicate render option {option}").into());
            }
        }
        let rev = selection.first().map(|value| revision(value)).transpose()?;
        let input = json!({"format":"glb","revision":rev,"render":settings});
        writeln!(
            output,
            "{}",
            Engine::new(
                &native[1],
                artifact_directory
                    .or_else(|| selection.get(1).map(PathBuf::from))
                    .or(descriptor_artifacts)
            )
            .with_catalogs(catalogs)?
            .call("export", input)?
        )?;
        return Ok(());
    }
    if let ["export", _, rev, "--plan", formats] = args {
        if publication.is_some() {
            return Err(CallError::new(
                "invalid_arguments",
                "An export plan does not create a publication.",
            )
            .at("publication")
            .into());
        }
        let formats: Vec<_> = formats.split(',').collect();
        let report = Engine::new(&native[1], None).plan_svg_exports(revision(rev)?, &formats)?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    let mut kicad_version = None;
    let mut inner_layer = None;
    let mut sheet = None;
    let mut member_digests = false;
    let mut issue_ledger = false;
    let mut verification_report = false;
    let mut release = false;
    let mut uncoupled_pair = None;
    let (args, option, board_only, experimental, side, ratsnest, variant, stencil) = match args {
        [
            "inspect",
            _,
            ..,
            view @ ("--schematic" | "--erc"),
            "--sheet",
            selected,
        ] => {
            sheet = Some(*selected);
            (
                &args[..args.len() - 3],
                Some(&view[2..]),
                false,
                false,
                None,
                false,
                None,
                false,
            )
        }
        [
            "inspect",
            _,
            ..,
            option @ ("--schematic"
            | "--electrical-contracts"
            | "--erc"
            | "--silkscreen"
            | "--rules"
            | "--pour"
            | "--ratsnest"
            | "--placement"
            | "--copper"
            | "--pads"
            | "--assembly"
            | "--stencil"
            | "--stencil-compare"
            | "--stackup"
            | "--dfm"
            | "--dfm-compare"
            | "--mechanical"),
        ] => (
            &args[..args.len() - 1],
            Some(if *option == "--stencil-compare" {
                "stencil_compare"
            } else if *option == "--dfm-compare" {
                "dfm_compare"
            } else if *option == "--electrical-contracts" {
                "electrical_contracts"
            } else {
                &option[2..]
            }),
            false,
            false,
            None,
            false,
            None,
            false,
        ),
        ["export", _, "--panel", _, ..] => (args, None, false, false, None, false, None, false),
        ["export", _, tail @ ..] => {
            let positional_count = tail.iter().take_while(|arg| !arg.starts_with("--")).count();
            let (mut format, mut board_only, mut experimental, mut side) =
                (None, false, false, None);
            let mut ratsnest = false;
            let mut variant = None;
            let mut stencil = false;
            let mut options = tail[positional_count..].iter().copied();
            while let Some(option) = options.next() {
                match option {
                    "--fab" | "--svg" | "--glb" | "--stl" | "--obj" | "--3mf" | "--step"
                    | "--blend" | "--schematic" | "--mask" | "--paste" | "--insertion"
                    | "--polarity"
                        if format.is_none() =>
                    {
                        format = Some(&option[2..])
                    }
                    "--electrical-contract-evidence" if format.is_none() => {
                        format = Some("electrical_contract_evidence")
                    }
                    "--electrical-contracts" if format.is_none() => {
                        format = Some("electrical_contracts")
                    }
                    "--schematic-hierarchy" if format.is_none() => {
                        format = Some("schematic_hierarchy")
                    }
                    "--schematic-print" if format.is_none() => format = Some("schematic_print"),
                    "--stackup-svg" if format.is_none() => format = Some("stackup_svg"),
                    "--mechanical-glb" if format.is_none() => format = Some("mechanical_glb"),
                    "--kicad" | "--kicad-pcb" if format.is_none() => format = Some("kicad_pcb"),
                    "--kicad-version" if kicad_version.is_none() => {
                        kicad_version = Some(
                            options
                                .next()
                                .filter(|version| matches!(*version, "legacy" | "modern"))
                                .ok_or(USAGE)?,
                        );
                    }
                    "--kicad-footprints" if format.is_none() => format = Some("kicad_footprints"),
                    "--board-only" if !board_only => board_only = true,
                    "--experimental" if !experimental => experimental = true,
                    "--ratsnest" if !ratsnest => ratsnest = true,
                    "--pair" if uncoupled_pair.is_none() => {
                        uncoupled_pair = Some(options.next().ok_or(USAGE)?);
                    }
                    "--release" => release = true,
                    "--issue-ledger" => issue_ledger = true,
                    "--member-digests" => member_digests = true,
                    "--verification-report" => verification_report = true,
                    "--stencil" if !stencil => stencil = true,
                    "--variant" if variant.is_none() => {
                        variant = Some(options.next().ok_or(USAGE)?);
                    }
                    "--sheet" if sheet.is_none() => {
                        sheet = Some(options.next().ok_or(USAGE)?);
                    }
                    "--inner-layer" if inner_layer.is_none() => {
                        inner_layer = Some(options.next().ok_or(USAGE)?);
                    }
                    "--side" if side.is_none() => {
                        side = Some(
                            options
                                .next()
                                .filter(|side| matches!(*side, "top" | "bottom"))
                                .ok_or(USAGE)?,
                        );
                    }
                    _ => return Err(invalid_option(option).into()),
                }
            }
            (
                &args[..2 + positional_count],
                format,
                board_only,
                experimental,
                side,
                ratsnest,
                variant,
                stencil,
            )
        }
        _ => (args, None, false, false, None, false, None, false),
    };
    if let ["tx", _, "eco-dependencies", rev, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match tail {
                    [destination] => {
                        let path = std::path::Path::new(destination);
                        if !std::path::Path::new(&native[1]).is_file() {
                            return Err(
                                "dependency evidence requires an existing project file".into()
                            );
                        }
                        project.export_change_request_dependency_evidence(revision, path)
                    }
                    _ => project.change_request_dependency_report(revision),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "eco-review", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.change_request_review_report(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "baseline-retirement", rev, baseline_id, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match tail {
            [destination] => project.export_baseline_retirement_evidence(
                revision,
                baseline_id,
                std::path::Path::new(destination),
            ),
            _ => project.baseline_retirement_report(revision, baseline_id),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "baseline-review", rev, baseline_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.baseline_review_report(revision, baseline_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "merge-replay",
        rev,
        decision_id,
        ancestor,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let ancestor = revision(ancestor)?;
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match tail {
                    [destination] => project.export_symbol_resolution_replay(
                        revision,
                        decision_id,
                        ancestor,
                        std::path::Path::new(destination),
                    ),
                    _ => project.symbol_resolution_replay_report(revision, decision_id, ancestor),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "merge-properties", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.parallel_property_review(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "layout-lock", rev, match_id, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match tail {
                    [destination] => project.export_layout_lock_evidence(
                        revision,
                        match_id,
                        std::path::Path::new(destination),
                    ),
                    _ => project.layout_lock_report(revision, match_id),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "layout-outline", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.outline_boundary_review(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "layout-moves", rev, match_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.footprint_move_report(revision, match_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "merge-symbol", rev, match_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.symbol_rename_match_report(revision, match_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "approval-rejections", rev, package_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.rejection_review_report(revision, package_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "approval-transfer", rev, transfer_id, _] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.export_approval_transfer(
                    revision,
                    transfer_id,
                    std::path::Path::new(&native[5]),
                )
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "block-isolation", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.block_isolation_review(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "block-version", rev, pin_id, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match tail {
                    [destination] => project.export_block_version_evidence(
                        revision,
                        pin_id,
                        std::path::Path::new(destination),
                    ),
                    _ => project.block_version_report(revision, pin_id),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "block-upgrade-batch", rev, batch_id, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match tail {
                    [destination] => project.export_block_upgrade_evidence(
                        revision,
                        batch_id,
                        std::path::Path::new(destination),
                    ),
                    _ => project.block_upgrade_batch_report(revision, batch_id),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "block-upgrade-review", rev] = args {
        let revision = revision(rev)?;
        let review =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.nested_upgrade_review(revision)
            })?;
        writeln!(output, "{review}")?;
        return Ok(());
    }
    if let ["tx", _, "block-port-migration", rev, migration_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.block_port_migration_report(revision, migration_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "pin-package-migration",
        rev,
        device,
        migration_id,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(output) => project.export_pin_package_migration_evidence(
                        revision,
                        device,
                        migration_id,
                        std::path::Path::new(output),
                    ),
                    None => project.pin_package_migration_report(revision, device, migration_id),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "firmware-map-comparison",
        rev,
        comparison_id,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let result =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(5) {
                    Some(path) => project.export_firmware_map_comparison(
                        revision,
                        comparison_id,
                        std::path::Path::new(path),
                    ),
                    None => project.firmware_map_comparison_report(revision, comparison_id),
                }
            })?;
        writeln!(output, "{result}")?;
        return Ok(());
    }
    if let ["tx", _, "power-brownout", rev, sequence, case, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(destination) => project.export_power_brownout_evidence(
                        revision,
                        sequence,
                        case,
                        std::path::Path::new(destination),
                    ),
                    None => project.power_brownout_report(revision, sequence, case),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "power-headroom", rev, budget, supply, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(destination) => project.export_power_supply_headroom(
                        revision,
                        budget,
                        supply,
                        std::path::Path::new(destination),
                    ),
                    None => project.power_supply_headroom_report(revision, budget, supply),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "battery-runtime",
        rev,
        battery,
        scenario,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(destination) => project.export_battery_runtime_sensitivity(
                        revision,
                        battery,
                        scenario,
                        std::path::Path::new(destination),
                    ),
                    None => project.battery_runtime_sensitivity_report(revision, battery, scenario),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "dc-island-study", rev, network, study, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(destination) => project.export_dc_island_study(
                        revision,
                        network,
                        study,
                        std::path::Path::new(destination),
                    ),
                    None => project.dc_island_study_report(revision, network, study),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "dc-current-balance",
        rev,
        network,
        check,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(6) {
                    Some(destination) => project.export_dc_current_balance(
                        revision,
                        network,
                        check,
                        std::path::Path::new(destination),
                    ),
                    None => project.dc_current_balance_report(revision, network, check),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "thermal-temperature-margin", rev, id, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(5) {
                    Some(destination) => project.export_thermal_temperature_margin(
                        revision,
                        id,
                        std::path::Path::new(destination),
                    ),
                    None => project.thermal_temperature_margin_report(revision, id),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "boundary-bypass-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.boundary_scan_bypass_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-boundary-instructions", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_boundary_scan_instruction_lengths(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "boundary-output-states", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => project.export_boundary_scan_output_states(
                selected,
                name,
                std::path::Path::new(output),
            ),
            None => project.boundary_scan_output_states_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "bsdl-package", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.bsdl_package_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flying-isolation", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_flying_probe_isolation(selected, name, std::path::Path::new(output))
            }
            None => project.flying_probe_isolation_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flying-continuity-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.flying_probe_continuity_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-flying-visits", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_flying_probe_visits(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flying-probe-reach", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.flying_probe_reach_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "functional-cleanup", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_functional_cleanup(selected, name, std::path::Path::new(output))
            }
            None => project.functional_cleanup_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "functional-retry-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.functional_retry_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-functional-windows", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_functional_windows(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-unit-results", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_unit_result_ingestion(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "test-results-retest", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_retest_lineage(selected, name, std::path::Path::new(output))
            }
            None => project.retest_lineage_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "test-result-failure-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.test_result_failure_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "station-identity", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.station_identity_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-attrition-allowances", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_attrition_allowances(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-placement-genealogy", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_placement_genealogy(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-void-fractions", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_void_fractions(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-occlusion-masks", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_occlusion_masks(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-soak-duration", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_soak_duration(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-transfer-efficiency", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_transfer_efficiency(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-reel-offsets", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_reel_orientation_offsets(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "line-changeover", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_changeover_count(selected, name, std::path::Path::new(output))
            }
            None => project.changeover_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "line-tray-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.line_tray_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "line-feeder-assignment", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.feeder_slot_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "inspection-sampling-rule", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => project.export_inspection_sampling_rule(
                selected,
                name,
                std::path::Path::new(output),
            ),
            None => project.inspection_sampling_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "false-positive-disposition", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => project.export_false_positive_disposition(
                selected,
                name,
                std::path::Path::new(output),
            ),
            None => project.false_positive_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "peak-temperature-review", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_peak_temperature_review(selected, name, std::path::Path::new(output))
            }
            None => project.peak_temperature_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "print-inspection", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_print_inspection(selected, name, std::path::Path::new(output))
            }
            None => project.print_inspection_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "shortage-dates", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_shortage_dates(selected, name, std::path::Path::new(output))
            }
            None => project.shortage_dates_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "minimum-order-multiple-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.minimum_order_multiple_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "split-order", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.split_order_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "review-split-order", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.split_order_review_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "repair-post-check",
        rev,
        name,
        installation,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            if let Some(destination) = native.get(6) {
                project.export_post_repair_check_evidence(
                    selected,
                    name,
                    installation,
                    destination,
                )?;
            }
            project.repair_post_check_report(selected, name, installation)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "repair-heat-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.repair_heat_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-repair-orientation", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_repair_orientations(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "service-kit-review", rev, name, first, second] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.service_kit_review(revision, name, first, second)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "failure-root-cause-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.failure_root_cause_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-reliability-observations", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_reliability_observations(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "reliability-campaign", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => project.export_reliability_campaign_comparison(
                revision,
                name,
                std::path::Path::new(destination),
            ),
            None => project.reliability_campaign_comparison_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "saved-reference-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.saved_reference_query_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-search-connectivity", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_connectivity_queries(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "search-provenance-archive", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_search_provenance(revision, name, std::path::Path::new(destination))
            }
            None => project.search_provenance_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "field-recall-rehearsal", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |p| match native.get(5) {
            Some(destination) => {
                p.export_field_recall(revision, name, std::path::Path::new(destination))
            }
            None => p.field_recall_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "factory-handoff-review", rev, _] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let workspace = std::path::Path::new(&native[4]);
        let report = etchline::project::with_project(path, false, |p| {
            p.factory_handoff_review(revision, workspace)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "historical-replay", rev, name, _] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let source = std::path::Path::new(&native[5]);
        let report = etchline::project::with_project(path, false, |p| {
            p.historical_replay_report(revision, name, source)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "controller-rehearsal", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |p| {
            p.controller_rehearsal_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "review-returned-comments", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.review_returned_comments(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "review-attachment", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_review_attachment(revision, name, std::path::Path::new(destination))
            }
            None => project.review_attachment_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "disclosure-audit", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_disclosure_audit(revision, name, std::path::Path::new(destination))
            }
            None => project.disclosure_audit_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "review-drawings", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_review_drawings(revision, name, std::path::Path::new(destination))
            }
            None => project.review_drawing_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "search-provenance", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.search_provenance_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "reference-index", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.reference_index_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "reliability-cohort", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.reliability_cohort_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "reliability-review", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.reliability_offline_review(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "corrective-closure", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_corrective_closure(revision, name, std::path::Path::new(destination))
            }
            None => project.corrective_closure_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-failure-attachment", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_failure_attachments(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "incident-intake", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.incident_intake_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-service-measurement", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_service_measurements(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let [
        "tx",
        _,
        "service-revision-applicability",
        rev,
        owner,
        unit,
        unit_revision,
        tail @ ..,
    ] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let unit_revision: u32 = unit_revision.parse()?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(7) {
            Some(destination) => project.export_service_revision_applicability(
                selected,
                owner,
                unit,
                unit_revision,
                std::path::Path::new(destination),
            ),
            None => {
                project.service_revision_applicability_report(selected, owner, unit, unit_revision)
            }
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "field-replaceable-unit", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.field_replaceable_unit_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "repair-removal", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.repair_removal_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-currency", old, old_id, new, new_id] = args {
        let old = (revision(old)?, *old_id);
        let new = (revision(new)?, *new_id);
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_currency_snapshots(old, new)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "lead-time", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(destination) => {
                project.export_lead_time(selected, name, std::path::Path::new(destination))
            }
            None => project.lead_time_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "supplier-quote", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.dated_supplier_quote_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "unit-conversion", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.unit_conversion_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "recall-scope", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_recall_scope(selected, name, std::path::Path::new(output))
            }
            None => project.recall_scope_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "lot-quarantine-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.lot_quarantine_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "supplier-lot", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.supplier_lot_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "bridge-annotation-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.bridge_annotation_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "joint-inventory", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.joint_inventory_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "inspection-defect-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.inspection_defect_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "time-above-liquidus-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.time_above_liquidus_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "printing-deposit-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.printing_deposit_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "camera-field-coverage", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.camera_field_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "thermocouple-assignment", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.thermocouple_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "squeegee-limit", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.squeegee_travel_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "functional-resource-binding", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.functional_resource_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fixture-drill-chart", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_fixture_drill_chart(selected, name, std::path::Path::new(output))
            }
            None => project.fixture_drill_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fixture-force-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.fixture_force_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-fixture-support", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_fixture_support(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fixture-datums", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.fixture_datum_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "probe-selection", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_probe_selection(selected, name, std::path::Path::new(output))
            }
            None => project.probe_selection_report(selected, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "probe-spacing-review", rev] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.probe_spacing_review(selected)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-probe-approach", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_probe_approaches(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "probe-coverage", rev, name] = args {
        let selected = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.probe_coverage_report(selected, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "serial-retirement", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_serial_retirement(revision, name, std::path::Path::new(output))
            }
            None => project.serial_retirement_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "serial-data-matrix-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.serial_data_matrix_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-serial-legend", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_serial_legends(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "board-serial-batch", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.board_serial_batch_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "coupon-removal", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_coupon_removal(revision, name, std::path::Path::new(output))
            }
            None => project.coupon_removal_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "coupon-registration-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.coupon_registration_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-coupon-vias", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_coupon_via_chains(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "coupon-rail", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.coupon_rail_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "hdi-via-fill", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_hdi_via_fill(revision, name, std::path::Path::new(output))
            }
            None => project.hdi_via_fill_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "hdi-stagger-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.hdi_stagger_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-hdi-capture", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_hdi_capture_stacks(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "hdi-lamination", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.hdi_lamination_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fold-flat-recovery", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_fold_flat_recovery(revision, name, std::path::Path::new(output))
            }
            None => project.fold_flat_recovery_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fold-sequence-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.fold_sequence_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-fold-component", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_fold_component_poses(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "fold-hinges", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.fold_hinge_graph_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flex-stiffener", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_flex_stiffener(revision, name, std::path::Path::new(output))
            }
            None => project.flex_stiffener_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flex-radius-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.flex_bend_radius_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-flex-bend-axis", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_flex_bend_axes(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "flex-region", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.flex_region_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "channel-uncertainty", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_channel_uncertainty(revision, name, std::path::Path::new(output))
            }
            None => project.channel_uncertainty_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "channel-deskew-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.channel_deskew_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-channel-cable", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_channel_cable_delays(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "channel-connectors", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.channel_connector_delay_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "clock-domain-crossing", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_clock_domain_crossing(revision, name, std::path::Path::new(output))
            }
            None => project.clock_domain_crossing_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "clock-jitter-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.clock_jitter_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-clock-fanout", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_clock_fanout_reports(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "clock-source", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.clock_source_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "tolerance-yield", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_tolerance_yield(revision, name, std::path::Path::new(output))
            }
            None => project.tolerance_yield_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "tolerance-corner-review", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.tolerance_corner_review(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-tolerance-samples", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_tolerance_sample_sets(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "component-tolerance", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.component_tolerance_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "waveform-alignment", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_waveform_alignment(revision, name, std::path::Path::new(output))
            }
            None => project.waveform_alignment_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "waveform-settling-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.waveform_settling_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-waveform-pulse", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_waveform_pulse_width_reports(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "waveform-trace", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.voltage_trace_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "sim-run", rev, _, _] = args {
        let revision = revision(rev)?;
        let project = std::path::Path::new(&native[1]);
        let request = etchline::engine::read_json(std::path::Path::new(&native[4]))?;
        let engine = etchline::engine::Engine::new(project, None);
        let report =
            engine.run_local_simulation(revision, request, std::path::Path::new(&native[5]))?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "experiment-run", rev, name, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(5) {
            Some(output) => {
                project.export_experiment_run(revision, name, std::path::Path::new(output))
            }
            None => project.experiment_run_report(revision, name),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "experiment-parameter-review", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.experiment_parameter_plan_review(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-transient-sampling", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_transient_sampling_reports(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "experiment-dc-sweep", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.dc_sweep_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-exclusion-review", rev, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| match native.get(4) {
            Some(output) => {
                project.export_spice_simulation_exclusions(revision, std::path::Path::new(output))
            }
            None => project.spice_simulation_exclusion_report(revision),
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-subcircuit-review", rev] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.spice_hierarchical_subcircuit_review(revision)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "compare-spice-source", old, new, name] = args {
        let old = revision(old)?;
        let new = revision(new)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.compare_spice_controlled_source_reports(old, new, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-ground-aliases", rev, name] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.spice_ground_alias_report(revision, name)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-share", rev, graph, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let project_path = std::path::Path::new(&native[1]);
        let report =
            etchline::project::with_project(project_path, false, |project| match native.get(5) {
                Some(output) => project.export_spice_shared_models(
                    revision,
                    project_path,
                    graph,
                    std::path::Path::new(output),
                ),
                None => project.spice_shared_model_report(revision, project_path, graph),
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-include-review", rev] = args {
        let revision = revision(rev)?;
        let review =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.spice_include_graph_review(revision)
            })?;
        writeln!(output, "{review}")?;
        return Ok(());
    }
    if let ["tx", _, "spice-model-file", rev, id] = args {
        let revision = revision(rev)?;
        let path = std::path::Path::new(&native[1]);
        let report = etchline::project::with_project(path, false, |project| {
            project.spice_local_model_file_report(revision, path, id)
        })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "thermal-heatsink-review", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.thermal_shared_heatsink_review(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "thermal-component-loss", rev, loss] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.thermal_component_loss_report(revision, loss)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "dc-voltage-review", rev, network] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.dc_voltage_margin_review(revision, network)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "dc-reference-review", rev, network, selection] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.dc_reference_report(revision, network, selection)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "dc-temperature-review", rev, network] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.dc_temperature_review(revision, network)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "dc-copper-branch", rev, network, branch] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.dc_copper_branch_report(revision, network, branch)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "battery-reserve-review", rev, battery] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.battery_reserve_review(revision, battery)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "battery-capacity", rev, battery] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.battery_capacity_report(revision, battery)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "power-load-review", rev, budget] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.power_load_group_review(revision, budget)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "power-budget-modes", rev, budget] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.power_operating_mode_report(revision, budget)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "power-shutdown-review", rev, id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.rail_shutdown_report(revision, id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "power-sequence", rev, id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.rail_enable_dependency_report(revision, id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "firmware-mux-review", rev, device] = args {
        let revision = revision(rev)?;
        let review =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.firmware_mux_table_review(revision, device)
            })?;
        writeln!(output, "{review}")?;
        return Ok(());
    }
    if let ["tx", _, "firmware-gpio", rev, map_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.firmware_gpio_map_report(revision, map_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "pin-pair-review", rev, device] = args {
        let revision = revision(rev)?;
        let review =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.planned_pin_pair_review(revision, device)
            })?;
        writeln!(output, "{review}")?;
        return Ok(());
    }
    if let ["tx", _, "pin-bank-voltage", rev, device, bank] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.pin_bank_voltage_report(revision, device, bank)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "bus-aliases", rev, tail @ ..] = args
        && tail.len() <= 1
    {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                match native.get(4) {
                    Some(destination) => project
                        .export_bus_bit_alias_evidence(revision, std::path::Path::new(destination)),
                    None => project.bus_bit_alias_report(revision),
                }
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "bus-slice-review", rev] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.bus_slice_connection_review(revision)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "bus-range", rev, bus_id] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.bus_range_report(revision, bus_id)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "block-ports", rev, instance] = args {
        let revision = revision(rev)?;
        let report =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.block_port_report(revision, instance)
            })?;
        writeln!(output, "{report}")?;
        return Ok(());
    }
    if let ["tx", _, "approval-reviewers", rev, package_id] = args {
        let revision = revision(rev)?;
        let assignments =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                project.reviewer_assignments(revision, package_id)
            })?;
        let outcome = if assignments.is_empty() {
            "no_assignments"
        } else {
            "assigned"
        };
        writeln!(
            output,
            "{}",
            json!({
                "revision": revision, "package_id":package_id, "outcome":outcome, "reviewers":assignments,
            })
        )?;
        return Ok(());
    }
    if let ["tx", _, "baseline-assembly", rev, baseline_id] = args {
        let revision = revision(rev)?;
        let snapshot =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                Ok(project
                    .frozen_assembly_snapshot(revision, baseline_id)?
                    .cloned())
            })?;
        let outcome = if snapshot.is_some() {
            "found"
        } else {
            "missing"
        };
        writeln!(
            output,
            "{}",
            json!({
                "revision": revision,
                "baseline_id": baseline_id,
                "outcome": outcome,
                "assembly": snapshot,
            })
        )?;
        return Ok(());
    }
    if let ["tx", _, "eco-identity", rev, board_id, request_key] = args {
        let revision = revision(rev)?;
        let identity =
            etchline::project::with_project(std::path::Path::new(&native[1]), false, |project| {
                Ok(project
                    .change_request_identity(revision, board_id, request_key)?
                    .cloned())
            })?;
        let outcome = if identity.is_some() {
            "found"
        } else {
            "missing"
        };
        writeln!(
            output,
            "{}",
            json!({"revision":revision,"board_id":board_id,"request_key":request_key,
                "outcome":outcome,"identity":identity})
        )?;
        return Ok(());
    }
    if let ["status", _, rest @ ..] = args {
        let selected = match rest {
            [] => None,
            [value] => Some(revision(value)?),
            _ => return Err(invalid_option(rest[1]).into()),
        };
        let engine = Engine::new(&native[1], None);
        writeln!(output, "{}", engine.design_status(selected)?)?;
        return Ok(());
    }
    if let ["new", _, _] = args {
        let input = read_input_json(&native[2])?;
        let engine = Engine::new(&native[1], None);
        let result = engine.create_seed_project(input)?;
        writeln!(output, "{result}")?;
        return Ok(());
    }
    let (tool, artifacts, mut input) = match args {
        ["find", _] => ("find", None, json!({})),
        ["find", _, query] => ("find", None, json!({"query":query})),
        ["find", _, "--batch", _] => ("find", None, read_input_json(&native[3])?),
        ["library", _, _] => ("library", None, read_input_json(&native[2])?),
        ["apply", _, rev, "--auto-place-options", _]
        | ["apply", _, rev, "--auto-place-options", _, "--dry-run"] => (
            "apply",
            None,
            json!({"revision":revision(rev)?,"auto_place":read_input_json(&native[4])?,"dry_run":args.len() == 6}),
        ),
        ["apply", _, rev, "--auto-place", tail @ ..]
            if matches!(tail, [] | ["--dry-run"] | [_] | [_, "--dry-run"]) =>
        {
            let (limit, dry_run) = match tail {
                [] => (8, false),
                ["--dry-run"] => (8, true),
                [limit] => (number::<usize>(limit, "max_placements")?, false),
                [limit, "--dry-run"] => (number::<usize>(limit, "max_placements")?, true),
                _ => unreachable!(),
            };
            (
                "apply",
                None,
                json!({"revision":revision(rev)?,"auto_place":limit,"dry_run":dry_run}),
            )
        }
        ["apply", _, rev, _] | ["apply", _, rev, _, "--dry-run"] => (
            "apply",
            None,
            json!({"revision":revision(rev)?,"dry_run":args.len() == 5,"edits":read_json(&native[3]).map_err(|error| {
                if error.is::<io::Error>() {
                    input_file_error(&native[3], error)
                } else {
                    CallError::new("invalid_batch", error).at("edits")
                }
            })?}),
        ),
        ["import", _, rev, _] | ["import", _, rev, _, "--preview"] => (
            "import",
            None,
            json!({"revision":revision(rev)?,"footprint":read_input_json(&native[3])?,"preview":args.len() == 5}),
        ),
        [
            "import",
            _,
            rev,
            format @ ("netlist" | "dxf" | "svg" | "kicad-netlist" | "kicad" | "kicad-pcb"),
            _,
            tail @ ..,
        ] => {
            let (preview, tail) = match tail.strip_suffix(&["--preview"]) {
                Some(rest) => (true, rest),
                None => (false, tail),
            };
            let revision = revision(rev)?;
            let options = match tail {
                [] => None,
                ["--options", _] if matches!(*format, "kicad" | "kicad-pcb") => {
                    Some(read_input_json(&native[6])?)
                }
                [option, ..] => return Err(invalid_option(option).into()),
            };
            let format = serde_json::from_value(json!(format.replace('-', "_")))?;
            let engine = Engine::new(&native[1], artifact_directory.or(descriptor_artifacts))
                .with_catalogs(catalogs)?;
            writeln!(
                output,
                "{}",
                engine.import_asset(
                    revision,
                    format,
                    std::path::Path::new(&native[4]),
                    options,
                    preview,
                )?
            )?;
            return Ok(());
        }
        [operation @ ("route" | "reroute"), _, rev, selector @ ..] => {
            let (selector, dry_run) = selector
                .strip_suffix(&["--dry-run"])
                .map_or((selector, false), |selector| (selector, true));
            let command = [*operation]
                .into_iter()
                .chain(selector.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            (
                "apply",
                None,
                json!({"revision":revision(rev)?,"route":command,"dry_run":dry_run}),
            )
        }
        [
            "inspect",
            _,
            rev,
            "--copper-diff",
            against,
            layer,
            tail @ ..,
        ] if tail.len() <= 1 => (
            "inspect",
            tail.first().map(PathBuf::from),
            json!({"view":"compare","revision":revision(rev)?,"against":revision(against)?,"copper_diff":layer}),
        ),
        ["inspect", _, rev, "--silk-diff", against, side, tail @ ..] if tail.len() <= 1 => (
            "inspect",
            tail.first().map(PathBuf::from),
            json!({"view":"compare","revision":revision(rev)?,"against":revision(against)?,"silk_diff":side}),
        ),
        ["inspect", _, rev, "--schematic-diff", against, tail @ ..] if tail.len() <= 1 => (
            "inspect",
            tail.first().map(PathBuf::from),
            json!({"view":"compare","revision":revision(rev)?,"against":revision(against)?,"schematic_diff":true}),
        ),
        ["fab-compare", left, right] => (
            "inspect",
            None,
            json!({"view":"fabrication_bundle","bundle":left,"other_bundle":right}),
        ),
        ["export", _, "--panel", _, tail @ ..] if tail.len() <= 1 => {
            let mut input = read_input_json(&native[3])?;
            input["format"] = json!("panel");
            ("export", tail.first().map(PathBuf::from), input)
        }
        ["fab-inspect", path] => (
            "inspect",
            None,
            json!({"view":"fabrication_bundle","bundle":path}),
        ),
        ["inspect", _, "--help-topic", topic] => ("inspect", None, json!({"topic":topic})),
        ["inspect", _, "--plane-continuity", _, tail @ ..] if tail.len() <= 1 => {
            let mut input = read_input_json(&native[3])?;
            input["view"] = json!("plane_continuity");
            ("inspect", tail.first().map(PathBuf::from), input)
        }
        ["inspect", _, "--request", source, tail @ ..] if tail.len() <= 1 => {
            let input = if *source == "-" {
                serde_json::from_reader(io::stdin().lock()).map_err(|error| {
                    CallError::new("invalid_arguments", error).at("standard_input")
                })?
            } else {
                read_input_json(&native[3])?
            };
            ("inspect", tail.first().map(PathBuf::from), input)
        }
        [tool @ ("inspect" | "export"), _, selection @ ..] if selection.len() <= 2 => {
            let rev = selection.first().map(|r| revision(r)).transpose()?;
            (
                *tool,
                selection.get(1).map(PathBuf::from),
                if *tool == "export" {
                    json!({"revision":rev,"format":option,"kicad_version":kicad_version,"board_only":board_only,"experimental":experimental,"side":side,"inner_layer":inner_layer,"ratsnest":ratsnest,
                        "variant":variant,"stencil":stencil,"member_digests":member_digests,"issue_ledger":issue_ledger,"verification_report":verification_report,"release":release,"sheet":sheet,"uncoupled_pair":uncoupled_pair})
                } else {
                    json!({"revision":rev,"view":option,"sheet":sheet})
                },
            )
        }
        ["tx", _, "status"] => ("tx", None, json!({"action":"status"})),
        ["tx", _, "format"] => ("tx", None, json!({"action":"format"})),
        ["tx", _, "compatibility-preview"] => {
            ("tx", None, json!({"action":"compatibility_preview"}))
        }
        ["tx", _, "bundle-history", tail @ ..] if tail.len() <= 1 => (
            "tx",
            None,
            json!({"action":"bundle_history","revision":tail.first().map(|rev| revision(rev)).transpose()?}),
        ),
        ["tx", _, "conversion-preview", format] => (
            "tx",
            None,
            json!({"action":"conversion_preview","format":number::<u32>(format,"format")?}),
        ),
        ["tx", _, "history"] => ("tx", None, json!({"action":"history"})),
        ["tx", _, "metadata"] => ("tx", None, json!({"action":"metadata"})),
        ["tx", _, "metadata", "--cache"] => ("tx", None, json!({"action":"metadata","cache":true})),
        ["tx", _, "annotation", rev] => (
            "tx",
            None,
            json!({"action":"annotation","revision":revision(rev)?}),
        ),
        ["tx", _, "merge-annotation", rev, _] => {
            let mut input = read_input_json(&native[4])?;
            let fields = input
                .as_object_mut()
                .ok_or("Annotation merge request must be a JSON object")?;
            fields.insert("action".into(), json!("merge_annotation"));
            fields.insert("revision".into(), json!(revision(rev)?));
            ("tx", None, input)
        }
        ["tx", _, "annotate", rev, _] => (
            "tx",
            None,
            json!({"action":"annotate","revision":revision(rev)?,"annotation":read_input_json(&native[4])?}),
        ),
        ["tx", _, "snapshot-identity", rev] => (
            "tx",
            None,
            json!({"action":"snapshot_identity","revision":revision(rev)?}),
        ),
        ["tx", _, "descendants", rev] => (
            "tx",
            None,
            json!({"action":"descendants","revision":revision(rev)?}),
        ),
        ["tx", _, "storage"] => ("tx", None, json!({"action":"storage"})),
        ["tx", _, "recover-pending", candidate, tail @ ..] if tail.len() <= 1 => (
            "tx",
            tail.first().map(PathBuf::from),
            json!({"action":"recover_pending","candidate":candidate}),
        ),
        ["tx", _, "pending"] => ("tx", None, json!({"action":"pending"})),
        ["tx", _, "audit"] => ("tx", None, json!({"action":"audit"})),
        ["tx", _, "audit", "--revision", rev] => (
            "tx",
            None,
            json!({"action":"audit","revision":revision(rev)?}),
        ),
        ["tx", _, "prune-preview"] => ("tx", None, json!({"action":"prune_preview"})),
        ["tx", _, action @ ("retention-preview" | "compact-copy"), _] => {
            let mut input = read_input_json(&native[3])?;
            let fields = input
                .as_object_mut()
                .ok_or("Retention request must be a JSON object")?;
            fields.insert("action".into(), json!(action.replace('-', "_")));
            ("tx", None, input)
        }
        ["tx", _, "backup", tail @ ..] if tail.len() <= 1 => (
            "tx",
            tail.first().map(PathBuf::from),
            json!({"action":"backup"}),
        ),
        ["tx", _, "restore-backup", backup] => {
            ("tx", None, json!({"action":"restore_backup","path":backup}))
        }
        ["tx", _, "verify-backup", backup] => {
            ("tx", None, json!({"action":"verify_backup","path":backup}))
        }
        ["tx", _, "compact", tail @ ..] if tail.len() <= 1 => (
            "tx",
            tail.first().map(PathBuf::from),
            json!({"action":"compact"}),
        ),
        ["tx", _, "lineage", name, tail @ ..] if tail.len() <= 1 => (
            "tx",
            tail.first().map(PathBuf::from),
            json!({"action":"lineage","name":name}),
        ),
        ["tx", _, "snapshot", rev, tail @ ..] if tail.len() <= 1 => (
            "tx",
            tail.first().map(PathBuf::from),
            json!({"action":"snapshot","revision":revision(rev)?}),
        ),
        ["tx", _, "undo", rev] => (
            "tx",
            None,
            json!({"action":"undo","revision":revision(rev)?}),
        ),
        ["tx", _, action @ ("checkpoint" | "restore"), rev, name] => (
            "tx",
            None,
            json!({"action":action,"revision":revision(rev)?,"name":name}),
        ),
        _ => {
            if let Some(option) = args.iter().skip(2).find(|arg| arg.starts_with("--")) {
                return Err(invalid_option(option).into());
            }
            return Err(USAGE.into());
        }
    };
    let engine = Engine::new(
        &native[1],
        artifact_directory.or(artifacts).or(descriptor_artifacts),
    )
    .with_catalogs(catalogs)?;
    let applied_operations = if args.first() == Some(&"apply") && input["dry_run"] != true {
        input["edits"].as_array().map(|edits| {
            edits
                .iter()
                .filter_map(|edit| edit["op"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        })
    } else {
        None
    };
    let mut result = if let Some(destination) = publication {
        if replace_publication {
            input["replace_publication"] = json!(true);
        }
        if !publication_members.is_empty() {
            input["publication_members"] = json!(publication_members);
        }
        engine.publish_export(input, &destination)?
    } else {
        engine.call(tool, input)?
    };
    if tool == "inspect" && option == Some("electrical_contracts") {
        let contracts = result["contracts"]
            .as_array()
            .ok_or("contract inspection omitted contracts")?;
        let conflicts = result["conflicts"]
            .as_array()
            .ok_or("contract inspection omitted conflicts")?;
        result = json!({"revision":result["revision"],"contracts":contracts.iter().map(|contract| json!({
            "id":contract["id"],
            "resolved_instance_count":contract["instance_paths"].as_array().map_or(0, Vec::len),
            "finding_count":contract["findings"].as_array().map_or(0, Vec::len) + conflicts.iter()
                .filter(|finding| finding["child"]["contract_id"] == contract["id"]).count()
        })).collect::<Vec<_>>()});
    }
    if let Some(operations) = applied_operations {
        result["operations"] = json!(operations);
    }
    writeln!(output, "{result}")?;
    Ok(())
}
