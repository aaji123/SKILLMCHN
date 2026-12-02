use crate::error::{ErrorReport, SkillError};
use crate::package::{load_skill_package, SkillKind, SkillPackage};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "skillvm",
    version,
    about = "Lightweight, capability-confined execution runtime for Agent Skills"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Validate SKILL.md, skillvm.yaml, types, references, and security policies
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
