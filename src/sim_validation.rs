use crate::experiment::{Analysis, SimulatorAdapter};
use crate::model::{Board, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunRequest {
    adapter: String,
    analysis: Analysis,
    experiment: String,
    #[serde(default, skip_serializing)]
    pub(crate) evidence: bool,
}

impl Analysis {
    fn adapter_arg(self) -> &'static str {
        match self {
            Self::Dc => "dc",
            Self::Transient => "transient",
            Self::Ac => "ac",
        }
    }
}

fn preflight<'a>(
    board: &'a Board,
    revision: u64,
    request: &RunRequest,
) -> Result<(&'a SimulatorAdapter, Value)> {
    let experiments = &board.experiments;
    let adapter = experiments
        .adapters
        .get(&request.adapter)
        .ok_or_else(|| format!("unknown simulator adapter {:?}", request.adapter))?;
    let experiment = match request.analysis {
        Analysis::Dc => experiments.dc_sweep_report(revision, &request.experiment)?,
        Analysis::Transient => {
            experiments.transient_sampling_report(revision, &request.experiment)?
        }
        Analysis::Ac => experiments.ac_decades_report(revision, &request.experiment)?,
    };
    let supported = adapter.analyses.contains(&request.analysis);
    Ok((
        adapter,
        json!({"revision":revision,"adapter":request.adapter,"analysis":request.analysis,
        "experiment":request.experiment,"inputs":experiment["inputs"],"supported":supported,
        "started":false,"outcome":if supported {"ready"} else {"unsupported_analysis"},
        "advertised_analyses":adapter.analyses,"timeout_ms":adapter.timeout_ms,"output_bytes":adapter.output_bytes,
        "rule":"requested_analysis_must_be_advertised_before_process_start"}),
    ))
}

pub(crate) fn run_input_identity(report: &Value) -> Result<String> {
    use sha2::Digest;
    let spec = json!({"adapter":report["adapter"],"analysis":report["analysis"],"experiment":report["experiment"],
        "inputs":report["inputs"],"advertised_analyses":report["advertised_analyses"],
        "timeout_ms":report["timeout_ms"],"output_bytes":report["output_bytes"]});
    Ok(format!(
        "{:x}",
        sha2::Sha256::digest(serde_json::to_vec(&spec)?)
    ))
}

pub(crate) fn capability_report(
    board: &Board,
    revision: u64,
    request: &RunRequest,
) -> Result<Value> {
    preflight(board, revision, request).map(|(_, report)| report)
}

fn capture(pipe: impl Read + Send + 'static, limit: usize) -> Receiver<std::io::Result<Vec<u8>>> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe
            .take((limit + 1) as u64)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = send.send(result);
    });
    receive
}

pub(crate) fn run(
    board: &Board,
    revision: u64,
    request: &RunRequest,
    executable: &Path,
) -> Result<Value> {
    let (adapter, mut report) = preflight(board, revision, request)?;
    if report["supported"] == false {
        return Ok(report);
    }
    let executable = executable.canonicalize()?;
    let args = serde_json::to_string(&report["inputs"])?;
    let mut child = Command::new(executable)
        .args([request.analysis.adapter_arg(), &request.experiment, &args])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    report["started"] = json!(true);
    let deadline = Instant::now() + Duration::from_millis(adapter.timeout_ms);
    let stdout = capture(
        child.stdout.take().expect("configured stdout"),
        adapter.output_bytes,
    );
    let stderr = capture(
        child.stderr.take().expect("configured stderr"),
        adapter.output_bytes,
    );
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            status => {
                let _ = child.kill();
                let _ = child.wait();
                if let Err(error) = status {
                    return Err(error.into());
                }
                report["outcome"] = json!("timeout");
                return Ok(report);
            }
        }
    };
    let receive = |stream: Receiver<std::io::Result<Vec<u8>>>| {
        stream
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()
            .transpose()
    };
    let (Some(stdout), Some(stderr)) = (receive(stdout)?, receive(stderr)?) else {
        report["outcome"] = json!("timeout");
        return Ok(report);
    };
    if stdout.len().saturating_add(stderr.len()) > adapter.output_bytes {
        report["outcome"] = json!("output_limit");
        return Ok(report);
    }
    report["exit_status"] = json!(status.code());
    report["stdout"] = json!(String::from_utf8_lossy(&stdout));
    report["stderr"] = json!(String::from_utf8_lossy(&stderr));
    report["outcome"] = json!(if status.success() {
        "completed"
    } else {
        "process_error"
    });
    Ok(report)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectiveRequest {
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn directive_report(source: &str, path: &str, bytes: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(bytes)?;
    use sha2::Digest;
    let mut rows = Vec::new();
    let mut offset = 0;
    for (index, segment) in text.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += segment.len();
        let line = segment.trim_end_matches(['\n', '\r']);
        let directive = line.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let Some(token) = directive
            .split_ascii_whitespace()
            .next()
            .filter(|part| index > 0 && part.starts_with('.'))
        else {
            continue;
        };
        let normalized = token.to_ascii_lowercase();
        let supported = matches!(
            normalized.as_str(),
            ".op" | ".dc" | ".tran" | ".ac" | ".param" | ".end"
        );
        let leading = line.len() - directive.len();
        rows.push(
            json!({"line":index+1,"column":leading+1,"directive":normalized,"supported":supported,
            "source_text":line,"source_byte_range":[start+leading,start+line.len()]}),
        );
    }
    let violations = rows
        .iter()
        .filter(|row| row["supported"] == false)
        .collect::<Vec<_>>();
    Ok(
        json!({"source":source,"path":path,"outcome":if violations.is_empty() {"accepted"} else {"unsupported_directives"},
         "directives":rows,"findings":violations,"numeric_result":Value::Null,
        "rule":"offline_supported_directive_inventory","source_sha256":format!("{:x}",sha2::Sha256::digest(bytes)),
        "source_bytes":bytes.len()}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CaptureRequest {
    id: String,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn capture_report(
    board: &Board,
    revision: u64,
    request: &CaptureRequest,
) -> Result<Value> {
    let capture = board
        .experiments
        .simulator_captures
        .get(&request.id)
        .ok_or_else(|| format!("unknown simulator capture {}", request.id))?;
    let diagnostic = format!("{}\n{}", capture.stdout, capture.stderr).to_ascii_lowercase();
    let numeric = (capture.exit_status == Some(0))
        .then(|| serde_json::from_str::<Value>(&capture.stdout).ok())
        .flatten()
        .filter(|reply| reply["outcome"] == "converged")
        .map(|mut reply| reply["numeric_result"].take())
        .filter(Value::is_object);
    let (outcome, mut numeric_result, rule, matched_phrase) = match capture.exit_status {
        None if capture.timeout_ms.is_some() => {
            ("incomplete", None, "captured_process_timeout", None)
        }
        None => ("incomplete", None, "missing_exit_status", None),
        Some(0) if numeric.is_some() => {
            ("converged", numeric, "success_with_numeric_receipt", None)
        }
        Some(_) if diagnostic.contains("singular matrix") => (
            "singular_matrix",
            None,
            "recorded_solver_diagnostic",
            Some("singular matrix"),
        ),
        Some(_) if diagnostic.contains("iteration limit") => (
            "iteration_limit",
            None,
            "recorded_solver_diagnostic",
            Some("iteration limit"),
        ),
        _ => ("process_error", None, "unusable_process_receipt", None),
    };
    use sha2::Digest;
    if let Some(values) = numeric_result.as_mut().and_then(Value::as_object_mut) {
        values.remove("waveform");
    }
    let capture_sha256 = format!("{:x}", sha2::Sha256::digest(serde_json::to_vec(capture)?));
    Ok(
        json!({"revision":revision,"id":request.id,"outcome":outcome,"rule":rule,
        "matched_phrase":matched_phrase,"exit_status":capture.exit_status,"numeric_result":numeric_result,
        "adapter":capture.adapter,"analysis":capture.analysis,"experiment":capture.experiment,
        "stdout_bytes":capture.stdout.len(),"stderr_bytes":capture.stderr.len(),"capture_sha256":capture_sha256,
        "completion":{"exit_status":capture.exit_status,"timeout_ms":capture.timeout_ms,
            "reason":if capture.timeout_ms.is_some() {"timeout"} else if capture.exit_status.is_none() {"missing_status"} else {"exited"}},
        "stdout_sha256":format!("{:x}",sha2::Sha256::digest(&capture.stdout)),
        "stderr_sha256":format!("{:x}",sha2::Sha256::digest(&capture.stderr))}),
    )
}

fn param_assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let split = line.find(char::is_whitespace)?;
    if !line[..split].eq_ignore_ascii_case(".param") {
        return None;
    }
    let (name, value) = line[split..].split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return None;
    }
    Some((name, value.trim()))
}

fn literal_spice_value(raw: &str) -> bool {
    let finite = |part: &str| part.parse::<f64>().is_ok_and(f64::is_finite);
    let lower = raw.to_ascii_lowercase();
    finite(raw)
        || ["meg", "mil", "t", "g", "k", "m", "u", "n", "p", "f"]
            .into_iter()
            .any(|suffix| lower.strip_suffix(suffix).is_some_and(finite))
}

pub(crate) fn input_identity_report(source: &str, path: &str, bytes: &[u8]) -> Result<Value> {
    use sha2::Digest;
    use std::collections::BTreeSet;
    let text = std::str::from_utf8(bytes)?;
    let mut canonical = Vec::new();
    let mut inputs = text.lines().peekable();
    if let Some(title) = inputs.next() {
        canonical.push(title.trim_end().to_owned());
    }
    let known_names = text
        .lines()
        .skip(1)
        .filter_map(param_assignment)
        .map(|(name, _)| name.to_ascii_uppercase())
        .collect::<BTreeSet<_>>();
    let mut preceding = BTreeSet::new();
    let mut parameter_blocks = Vec::new();
    while let Some(line) = inputs.next() {
        let Some(first) = param_assignment(line) else {
            canonical.push(line.trim_end().to_owned());
            continue;
        };
        let mut block = vec![first];
        while let Some(next) = inputs.peek().and_then(|line| param_assignment(line)) {
            inputs.next();
            block.push(next);
        }
        let declarations=block.iter().map(|(name,value)| {
            let id=name.to_ascii_uppercase();
            let mentions=if literal_spice_value(value) {
                BTreeSet::new()
            } else {
                value.split(|c:char| !c.is_ascii_alphanumeric() && c!='_')
                    .map(str::to_ascii_uppercase).filter(|name|known_names.contains(name))
                    .collect::<BTreeSet<_>>()
            };
            let unavailable=mentions.difference(&preceding).collect::<Vec<_>>();
            let row=json!({"parameter":id,"source_expression":value,"references":mentions,
                "unavailable_before_declaration":unavailable,"dependencies_available":unavailable.is_empty()});
            preceding.insert(id);
            row
        }).collect::<Vec<_>>();
        let mut names = BTreeSet::new();
        let reorderable = block.iter().all(|(name, value)| {
            literal_spice_value(value) && names.insert(name.to_ascii_uppercase())
        });
        if reorderable {
            block.sort_by_cached_key(|(name, _)| name.to_ascii_uppercase());
        }
        for (name, value) in &block {
            canonical.push(format!(".param {}={value}", name.to_ascii_uppercase()));
        }
        parameter_blocks.push(json!({"order_independent":reorderable,"parameters":block,
            "order_significant":!reorderable,"declarations":declarations}));
    }
    let input_identity = format!(
        "{:x}",
        sha2::Sha256::digest(serde_json::to_vec(&canonical)?)
    );
    Ok(json!({"source":source,"path":path,
        "source_sha256":format!("{:x}",sha2::Sha256::digest(bytes)),
         "input_identity":input_identity,"parameter_blocks":parameter_blocks,
        "rule":"sort_only_independent_literal_parameters_in_contiguous_blocks",
        "source_bytes":bytes.len(),"canonical_statements":canonical}))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunReceipt {
    schema_version: u32,
    source: Value,
    request: RunRequest,
    input_identity: String,
    outcome: String,
    exit_status: Option<i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReceiptReviewRequest {
    pub(crate) receipt: RunReceipt,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn receipt_report(board: &Board, source: Value, receipt: &RunReceipt) -> Result<Value> {
    let revision = source["revision"]
        .as_u64()
        .ok_or("missing selected simulator source revision")?;
    if receipt.schema_version != 1 || receipt.source["revision"].as_u64().is_none() {
        return Err("invalid simulator receipt source schema".into());
    }
    let capabilities = capability_report(board, revision, &receipt.request)?;
    let current = run_input_identity(&capabilities)?;
    let revision_matches = receipt.source["revision"] == revision;
    let snapshot_matches = receipt.source["snapshot_id"] == source["snapshot_id"];
    let lineage_matches = receipt.source["parent"] == source["parent"];
    let input_matches = receipt.input_identity == current;
    let outcome = if !revision_matches {
        "revision_mismatch"
    } else if !snapshot_matches {
        "snapshot_mismatch"
    } else if !lineage_matches {
        "lineage_mismatch"
    } else if !input_matches {
        "input_mismatch"
    } else {
        "current"
    };
    Ok(
        json!({"outcome":outcome,"rule":"receipt_matches_source_revision_snapshot_and_run_inputs",
        "recorded":receipt,"selected_source":source,"resolved_inputs":capabilities["inputs"],
        "revision_matches":revision_matches,"snapshot_matches":snapshot_matches,"lineage_matches":lineage_matches,
        "input_identity_matches":input_matches,"selected_input_identity":current}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaveformReviewRequest {
    id: String,
    #[serde(default)]
    duplicate_time_policy: DuplicateTimePolicy,
    #[serde(default)]
    pub(crate) evidence: bool,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DuplicateTimePolicy {
    #[default]
    Reject,
    KeepFirst,
    KeepLast,
}

pub(crate) fn waveform_report(board: &Board, request: &WaveformReviewRequest) -> Result<Value> {
    let capture = board
        .experiments
        .simulator_captures
        .get(&request.id)
        .ok_or_else(|| format!("unknown simulator capture {}", request.id))?;
    use sha2::Digest;
    let mut report = validate_captured_waveform(capture, request)?;
    report["source_capture"] = json!({"id":request.id,"adapter":capture.adapter,"analysis":capture.analysis,
        "experiment":capture.experiment,"output_sha256":format!("{:x}",sha2::Sha256::digest(&capture.stdout)),
        "output_bytes":capture.stdout.len()});
    report["rule"] = json!("strictly_increasing_native_waveform_timestamps");
    Ok(report)
}

fn validate_captured_waveform(
    capture: &crate::experiment::SimulatorCapture,
    request: &WaveformReviewRequest,
) -> Result<Value> {
    if let Some(timeout_ms) = capture.timeout_ms {
        return Ok(
            json!({"id":request.id,"outcome":"incomplete","completion_reason":"timeout",
            "timeout_ms":timeout_ms,"waveform":Value::Null}),
        );
    }
    if capture.exit_status != Some(0) {
        return Ok(
            json!({"id":request.id,"outcome":"capture_not_completed","waveform":Value::Null}),
        );
    }
    let output: Value = serde_json::from_str(&capture.stdout)?;
    if output["outcome"] != "converged" {
        return Ok(
            json!({"id":request.id,"outcome":"capture_not_converged","waveform":Value::Null}),
        );
    }
    let mut trace: crate::waveform::VoltageTrace =
        serde_json::from_value(output["numeric_result"]["waveform"].clone())?;
    if let Some((index, pair)) = trace.samples.windows(2).enumerate().find(|(_, pair)| {
        pair[0].time_ns > pair[1].time_ns
            || pair[0].time_ns == pair[1].time_ns
                && matches!(request.duplicate_time_policy, DuplicateTimePolicy::Reject)
    }) {
        return Ok(json!({"id":request.id,
            "outcome":if pair[0].time_ns==pair[1].time_ns {"duplicate_time"} else {"nonmonotonic"},
            "finding":{"previous_index":index+1,"offending_index":index+2,
                 "previous_time_ns":pair[0].time_ns,"offending_time_ns":pair[1].time_ns,
                "previous_value":pair[0].value,"offending_value":pair[1].value,
                "voltage_unit":trace.unit,"sample_count":trace.samples.len()},
            "duplicate_time_policy":request.duplicate_time_policy,"waveform":Value::Null}));
    }
    let source_sample_count = trace.samples.len();
    if !matches!(request.duplicate_time_policy, DuplicateTimePolicy::Reject) {
        let mut retained =
            Vec::<crate::waveform::VoltageSample>::with_capacity(trace.samples.len());
        for sample in trace.samples {
            if let Some(previous) = retained
                .last_mut()
                .filter(|previous| previous.time_ns == sample.time_ns)
            {
                if matches!(request.duplicate_time_policy, DuplicateTimePolicy::KeepLast) {
                    *previous = sample;
                }
            } else {
                retained.push(sample);
            }
        }
        trace.samples = retained;
    }
    trace.validate()?;
    Ok(
        json!({"id":request.id,"outcome":"accepted","waveform":trace,
        "duplicate_time_policy":request.duplicate_time_policy,
        "source_sample_count":source_sample_count,"duplicate_samples_removed":source_sample_count-trace.samples.len()}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToleranceRequest {
    trace: String,
    expected_uv: i64,
    relative_ppm: u32,
    absolute_uv: u64,
    #[serde(default)]
    pub(crate) evidence: bool,
}

pub(crate) fn tolerance_report(board: &Board, request: &ToleranceRequest) -> Result<Value> {
    if request.relative_ppm > 1_000_000 {
        return Err("relative tolerance must not exceed 1000000 ppm".into());
    }
    let trace = board.waveforms.trace(&request.trace)?;
    let relative = request.expected_uv != 0;
    let limit_uv = if relative {
        u64::try_from(
            u128::from(request.expected_uv.unsigned_abs()) * u128::from(request.relative_ppm)
                / 1_000_000,
        )?
    } else {
        request.absolute_uv
    };
    let mut results = Vec::new();
    for (index, sample) in trace.samples.iter().enumerate() {
        let observed_uv = trace.unit.microvolts(sample.value)?;
        let error_uv = request.expected_uv.abs_diff(observed_uv);
        results.push(json!({"sample":index+1,"time_ns":sample.time_ns,
             "observed_uv":observed_uv,"error_uv":error_uv,"accepted":error_uv<=limit_uv,
            "boundary":if error_uv==limit_uv {"at_limit"} else if error_uv<limit_uv {"inside"} else {"outside"}}));
    }
    Ok(
        json!({"trace":request.trace,"expected_uv":request.expected_uv,"limit_uv":limit_uv,
         "comparison":if relative {"relative"} else {"absolute"},"results":results,
        "voltage_unit":"uV","trace_source_unit":trace.unit,
        "relative_ppm":request.relative_ppm,"declared_absolute_uv":request.absolute_uv,
        "rule":if relative {"inclusive_relative_tolerance"} else {"inclusive_absolute_tolerance_for_zero_expected"}}),
    )
}
