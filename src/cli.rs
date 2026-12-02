use crate::capability::HostPolicy;
use crate::engine::{run_with_receipt, RunOptions};
use crate::error::{ErrorReport, SkillError};
use crate::package::{load_skill_package, SkillKind, SkillPackage};
use crate::types::{json_to_value, Type, Value};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::collections::BTreeMap;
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
    /// Execute a skill workflow inside granted filesystem capabilities (Milestone 2: op & assert)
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
            };
            match run_with_receipt(&pkg, &opts) {
                Ok((receipt, None)) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
                    } else {
                        println!(
                            "COMPLETED {} ({} steps, {} files written, {} ms)",
                            receipt.runtime_observed.skill.name,
                            receipt.runtime_observed.steps.len(),
                            receipt.runtime_observed.files_written.len(),
                            receipt.runtime_observed.duration_ms
                        );
                        for st in &receipt.runtime_observed.steps {
                            println!("  - {} [{}]: {}", st.id, st.kind, st.status);
                        }
                    }
                    0
                }
                Ok((receipt, Some(err))) => {
                    if json && err.exit_code() == 1 {
                        println!("{}", serde_json::to_string_pretty(&receipt).unwrap());
                        1
                    } else {
                        print_error(&err, Some(&path_str), json)
                    }
                }
                Err(err) => print_error(&err, Some(&path_str), json),
            }
        }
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
