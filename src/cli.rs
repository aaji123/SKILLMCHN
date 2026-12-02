use crate::capability::HostPolicy;
use crate::engine::{cancel_run, resume_run, run_package, ResumeOptions, RunOptions, RunOutcome};
use crate::error::{ErrorReport, SkillError};
use crate::handoff::HandoffResponse;
use crate::package::{load_skill_package, SkillKind, SkillPackage};
use crate::state::{inspect_run_status, resolve_state_root_path};
use crate::types::{json_to_value, Type, Value};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "skillmchn",
    version,
    about = "Lightweight, capability-confined execution runtime for Agent Skills"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Validate SKILL.md, skillmchn.yaml, types, references, and security policies
    Validate {
        /// Path to the skill package directory
        skill_dir: PathBuf,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
    /// Inspect package metadata, capabilities, inputs, outputs, and workflow steps
    Inspect {
        /// Path to the skill package directory
        skill_dir: PathBuf,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
    /// Execute a skill workflow inside granted filesystem capabilities
    Run {
        /// Path to the skill package directory
        skill_dir: PathBuf,
        /// Input key=value pair (repeatable)
        #[arg(long = "input", value_name = "KEY=VAL")]
        inputs: Vec<String>,
        /// JSON file containing an object of input values
        #[arg(long = "input-file", value_name = "FILE")]
        input_file: Option<PathBuf>,
        /// Grant read access to an existing directory (repeatable)
        #[arg(long = "allow-read", value_name = "DIR")]
        allow_read: Vec<PathBuf>,
        /// Grant write access to an existing directory (repeatable)
        #[arg(long = "allow-write", value_name = "DIR")]
        allow_write: Vec<PathBuf>,
        /// Directory for durable execution state (defaults to ./.skillmchn)
        #[arg(long = "state-dir", value_name = "DIR")]
        state_dir: Option<PathBuf>,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
    /// Resume an interrupted or paused (`WAITING_FOR_AGENT` / `WAITING_FOR_APPROVAL`) run
    Resume {
        /// Run ID to resume
        run_id: String,
        /// Path to HandoffResponse JSON file, or '-' for stdin
        #[arg(long = "response", value_name = "FILE|-")]
        response: Option<PathBuf>,
        /// Directory containing durable execution state (defaults to ./.skillmchn)
        #[arg(long = "state-dir", value_name = "DIR")]
        state_dir: Option<PathBuf>,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
    /// Inspect persisted run status, step progress, and lock state (strictly read-only)
    Status {
        /// Run ID to inspect
        run_id: String,
        /// Directory containing durable execution state (defaults to ./.skillmchn)
        #[arg(long = "state-dir", value_name = "DIR")]
        state_dir: Option<PathBuf>,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
    /// Cancel a paused or interrupted run and roll back uncommitted staged outputs
    Cancel {
        /// Run ID to cancel
        run_id: String,
        /// Directory containing durable execution state (defaults to ./.skillmchn)
        #[arg(long = "state-dir", value_name = "DIR")]
        state_dir: Option<PathBuf>,
        /// Emit structured JSON output
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Serialize)]
struct ValidateReport<'a> {
    ok: bool,
    skill: &'a str,
    kind: SkillKind,
    fingerprint: &'a str,
    step_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow_version: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct InspectReport<'a> {
    ok: bool,
    package: &'a SkillPackage,
}

fn parse_cli_typed_value(raw: &str, expected: Option<&Type>) -> Result<Value, SkillError> {
    match expected {
        Some(Type::Boolean) => match raw {
            "true" => Ok(Value::Boolean(true)),
            "false" => Ok(Value::Boolean(false)),
            _ => Err(SkillError::TypeCheck(format!(
                "expected boolean ('true' or 'false'), got {raw:?}"
            ))),
        },
        Some(Type::Integer) => raw
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|e| SkillError::TypeCheck(format!("invalid integer {raw:?}: {e}"))),
        Some(Type::Float) => {
            let f = raw
                .parse::<f64>()
                .map_err(|e| SkillError::TypeCheck(format!("invalid float {raw:?}: {e}")))?;
            if f.is_finite() {
                Ok(Value::Float(f))
            } else {
                Err(SkillError::TypeCheck("float value must be finite".into()))
            }
        }
        Some(Type::Path) => Ok(Value::Path(raw.to_string())),
        Some(Type::List(_)) | Some(Type::Object(_)) => {
            let j: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
                SkillError::Usage(format!("expected JSON value for structured input: {e}"))
            })?;
            json_to_value(&j)
        }
        Some(Type::String) | Some(Type::Any) | None => Ok(Value::String(raw.to_string())),
    }
}

fn collect_cli_inputs(
    pkg: &SkillPackage,
    input_file: Option<&PathBuf>,
    kv_args: &[String],
) -> Result<BTreeMap<String, Value>, SkillError> {
    let mut map = BTreeMap::new();

    if let Some(file_path) = input_file {
        let bytes = std::fs::read(file_path).map_err(|e| {
            SkillError::Usage(format!(
                "failed to read --input-file {}: {e}",
                file_path.display()
            ))
        })?;
        let j: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| SkillError::Usage(format!("invalid JSON in --input-file: {e}")))?;
        let obj = j.as_object().ok_or_else(|| {
            SkillError::Usage("--input-file must contain a top-level JSON object".into())
        })?;
        for (k, v) in obj {
            map.insert(k.clone(), json_to_value(v)?);
        }
    }

    let input_specs = pkg.workflow.as_ref().map(|w| &w.inputs);
    for pair in kv_args {
        let (key, val_str) = pair.split_once('=').ok_or_else(|| {
            SkillError::Usage(format!("--input {pair:?} must be formatted as KEY=VALUE"))
        })?;
        let expected_ty = input_specs.and_then(|specs| specs.get(key)).map(|s| &s.ty);
        let val = parse_cli_typed_value(val_str, expected_ty)?;
        map.insert(key.to_string(), val);
    }

    Ok(map)
}

pub fn run_cli(cli: Cli) -> i32 {
    match cli.command {
        Command::Validate { skill_dir, json } => {
            let path_str = skill_dir.display().to_string();
            match load_skill_package(&skill_dir) {
                Ok(pkg) => {
                    let step_count = pkg.workflow.as_ref().map_or(0, |w| w.steps.len());
                    let wf_ver = pkg.workflow.as_ref().and_then(|w| w.version.as_deref());
                    if json {
                        let report = ValidateReport {
                            ok: true,
                            skill: &pkg.metadata.name,
                            kind: pkg.kind,
                            fingerprint: &pkg.fingerprint,
                            step_count,
                            workflow_version: wf_ver,
                        };
                        println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    } else {
                        println!(
                            "VALID {} ({:?}, {} steps, {})",
                            pkg.metadata.name, pkg.kind, step_count, pkg.fingerprint
                        );
                    }
                    0
                }
                Err(err) => print_error(&err, Some(&path_str), json),
            }
        }
        Command::Inspect { skill_dir, json } => {
            let path_str = skill_dir.display().to_string();
            match load_skill_package(&skill_dir) {
                Ok(pkg) => {
                    if json {
                        let report = InspectReport {
                            ok: true,
                            package: &pkg,
                        };
                        println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    } else {
                        println!("Skill:       {}", pkg.metadata.name);
                        println!("Kind:        {:?}", pkg.kind);
                        println!("Fingerprint: {}", pkg.fingerprint);
                        println!("Description: {}", pkg.metadata.description);
                        if let Some(ref wf) = pkg.workflow {
                            println!("Schema:      {}", wf.schema);
                            println!("Inputs:      {}", wf.inputs.len());
                            println!("Steps:       {}", wf.steps.len());
                            for (idx, step) in wf.steps.iter().enumerate() {
                                println!("  {}. {}", idx + 1, step.id);
                            }
                        } else {
                            println!("Workflow:    none (Knowledge skill)");
                        }
                    }
                    0
                }
                Err(err) => print_error(&err, Some(&path_str), json),
            }
        }
        Command::Run {
            skill_dir,
            inputs,
            input_file,
            allow_read,
            allow_write,
            state_dir,
            json,
        } => {
            let path_str = skill_dir.display().to_string();
            let pkg = match load_skill_package(&skill_dir) {
                Ok(p) => p,
                Err(err) => return print_error(&err, Some(&path_str), json),
            };
            let parsed_inputs = match collect_cli_inputs(&pkg, input_file.as_ref(), &inputs) {
                Ok(m) => m,
                Err(err) => return print_error(&err, Some(&path_str), json),
            };
            let cwd = match std::env::current_dir() {
                Ok(d) => d,
                Err(e) => return print_error(&SkillError::Io(e), Some(&path_str), json),
            };
            let opts = RunOptions {
                inputs: parsed_inputs,
                policy: HostPolicy {
                    allowed_read: allow_read,
                    allowed_write: allow_write,
                },
                cwd,
                state_dir,
            };
            handle_run_outcome(run_package(&pkg, &opts), Some(&path_str), json)
        }
        Command::Resume {
            run_id,
            response,
            state_dir,
            json,
        } => {
            let cwd = match std::env::current_dir() {
                Ok(d) => d,
                Err(e) => return print_error(&SkillError::Io(e), Some(&run_id), json),
            };
            let state_root = resolve_state_root_path(state_dir.as_deref(), &cwd);
            let parsed_resp = match response {
                Some(ref resp_path) => match read_handoff_response(resp_path) {
                    Ok(r) => Some(r),
                    Err(err) => return print_error(&err, Some(&run_id), json),
                },
                None => None,
            };
            let opts = ResumeOptions {
                run_id: run_id.clone(),
                state_dir: state_root,
                response: parsed_resp,
                ..Default::default()
            };
            handle_run_outcome(resume_run(&opts), Some(&run_id), json)
        }
        Command::Status {
            run_id,
            state_dir,
            json,
        } => {
            let cwd = match std::env::current_dir() {
                Ok(d) => d,
                Err(e) => return print_error(&SkillError::Io(e), Some(&run_id), json),
            };
            let state_root = resolve_state_root_path(state_dir.as_deref(), &cwd);
            match inspect_run_status(&state_root, &run_id) {
                Ok(report) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    } else {
                        println!(
                            "Run: {} | Status: {} | Skill: {} | Next step idx: {}",
                            report.run_id,
                            report.status.as_str(),
                            report.skill_name,
                            report.next_step_index
                        );
                        println!(
                            "  Completed: {:?} | Skipped: {:?} | Staged: {} | Lock present: {}",
                            report.completed_steps,
                            report.skipped_steps,
                            report.staged_files_count,
                            report.lock_present
                        );
                        if let Some(ref step) = report.pending_step_id {
                            println!(
                                "  Pending {}: {}",
                                report.pending_handoff_kind.unwrap_or("handoff"),
                                step
                            );
                        }
                    }
                    0
                }
                Err(err) => print_error(&err, Some(&run_id), json),
            }
        }
        Command::Cancel {
            run_id,
            state_dir,
            json,
        } => {
            let cwd = match std::env::current_dir() {
                Ok(d) => d,
                Err(e) => return print_error(&SkillError::Io(e), Some(&run_id), json),
            };
            let state_root = resolve_state_root_path(state_dir.as_deref(), &cwd);
            match cancel_run(&state_root, &run_id) {
                Ok(receipt) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
                    } else {
                        println!(
                            "CANCELLED {} (rolled_back={})",
                            receipt.run_id, receipt.runtime_observed.staging.rolled_back
                        );
                    }
                    6
                }
                Err(err) => print_error(&err, Some(&run_id), json),
            }
        }
    }
}

fn read_handoff_response(path: &PathBuf) -> Result<HandoffResponse, SkillError> {
    const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
    let bytes = if path.as_os_str() == "-" {
        let mut buf = Vec::new();
        std::io::stdin()
            .take((MAX_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| SkillError::Usage(format!("failed reading --response stdin: {e}")))?;
        if buf.len() > MAX_RESPONSE_BYTES {
            return Err(SkillError::Usage(
                "--response stdin exceeds 1 MiB size limit".into(),
            ));
        }
        buf
    } else {
        let meta = std::fs::metadata(path).map_err(|e| {
            SkillError::Usage(format!("failed reading --response {}: {e}", path.display()))
        })?;
        if meta.len() > MAX_RESPONSE_BYTES as u64 {
            return Err(SkillError::Usage(format!(
                "--response {} exceeds 1 MiB size limit",
                path.display()
            )));
        }
        std::fs::read(path).map_err(|e| {
            SkillError::Usage(format!("failed reading --response {}: {e}", path.display()))
        })?
    };

    serde_json::from_slice(&bytes)
        .map_err(|e| SkillError::Usage(format!("invalid HandoffResponse JSON: {e}")))
}

fn handle_run_outcome(res: Result<RunOutcome, SkillError>, path: Option<&str>, json: bool) -> i32 {
    match res {
        Ok(RunOutcome::Completed(receipt)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
            } else {
                println!(
                    "COMPLETED {} ({} steps, {} files written, {} ms, run_id={})",
                    receipt.runtime_observed.skill.name,
                    receipt.runtime_observed.steps.len(),
                    receipt.runtime_observed.files_written.len(),
                    receipt.runtime_observed.duration_ms,
                    receipt.run_id
                );
                for st in &receipt.runtime_observed.steps {
                    let memo = if st.memo_hit { " [memo_hit]" } else { "" };
                    println!("  - {} [{}]: {}{}", st.id, st.kind, st.status, memo);
                }
            }
            0
        }
        Ok(RunOutcome::Failed { receipt, error }) => {
            if json && error.exit_code() == 1 {
                println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
                1
            } else {
                print_error(&error, path, json)
            }
        }
        Ok(RunOutcome::PausedForAgent(req)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&req).unwrap());
            } else {
                println!(
                    "PAUSED_FOR_AGENT {} at step {:?} (run_id={}); resume with: skillmchn resume {} --response <file>",
                    req.skill_name, req.step_id, req.run_id, req.run_id
                );
            }
            2
        }
        Ok(RunOutcome::PausedForApproval(req)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&req).unwrap());
            } else {
                println!(
                    "PAUSED_FOR_APPROVAL {} at step {:?} (run_id={}); resume with: skillmchn resume {} --response <file>",
                    req.skill_name, req.step_id, req.run_id, req.run_id
                );
            }
            3
        }
        Ok(RunOutcome::Cancelled(receipt)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
            } else {
                println!("CANCELLED {}", receipt.run_id);
            }
            6
        }
        Err(err) => print_error(&err, path, json),
    }
}

fn print_error(err: &SkillError, path: Option<&str>, json: bool) -> i32 {
    if json {
        let report = ErrorReport::from_error(err, path);
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    } else {
        eprintln!("error[{}]: {}", err.kind_name(), err);
    }
    err.exit_code()
}
