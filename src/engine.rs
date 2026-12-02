use crate::capability::{strip_win_verbatim, CapabilityManager, HostPolicy};
use crate::error::SkillError;
use crate::expr::{eval_bool, eval_value_source, EvalEnv};
use crate::ir::{ContractRule, StepKind, WorkflowIr};
use crate::ops::{execute_op, OpContext};
use crate::package::{SkillKind, SkillPackage};
use crate::receipt::{
    AgentClaimed, ExecutionReceipt, GrantedCapabilitiesSummary, OperationReported,
    PolicyEnforcement, ReceiptError, RuntimeObserved, SkillIdentity, StagingReport, StepTrace,
    RECEIPT_SCHEMA_V1,
};
use crate::staging::{generate_run_id, CommitHooks, NoopCommitHooks, StagingManager};
use crate::types::{value_matches_runtime_type, Type, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct RunOptions {
    pub inputs: BTreeMap<String, Value>,
    pub policy: HostPolicy,
    pub cwd: PathBuf,
}

fn check_numeric_bounds(
    name: &str,
    val: &Value,
    min: Option<f64>,
    max: Option<f64>,
) -> Result<(), SkillError> {
    if min.is_none() && max.is_none() {
        return Ok(());
    }
    let num = match val {
        Value::Integer(i) => *i as f64,
        Value::Float(f) => *f,
        _ => return Ok(()),
    };
    if let Some(lo) = min {
        if num < lo {
            return Err(SkillError::Validation(format!(
                "input {name:?} value {num} is below minimum {lo}"
            )));
        }
    }
    if let Some(hi) = max {
        if num > hi {
            return Err(SkillError::Validation(format!(
                "input {name:?} value {num} exceeds maximum {hi}"
            )));
        }
    }
    Ok(())
}

/// Resolves, defaults, and validates caller-supplied inputs against `WorkflowIr.inputs`.
pub fn resolve_runtime_inputs(
    ir: &WorkflowIr,
    raw: &BTreeMap<String, Value>,
    canonical_cwd: &Path,
) -> Result<BTreeMap<String, Value>, SkillError> {
    for key in raw.keys() {
        if !ir.inputs.contains_key(key) {
            return Err(SkillError::Validation(format!(
                "unknown input parameter {key:?}"
            )));
        }
    }

    let mut resolved = BTreeMap::new();
    for (name, spec) in &ir.inputs {
        let val = if let Some(v) = raw.get(name) {
            value_matches_runtime_type(v, &spec.ty, canonical_cwd)?;
            match (&spec.ty, v) {
                (Type::Path, Value::String(s)) => Value::Path(s.clone()),
                _ => v.clone(),
            }
        } else if let Some(ref def) = spec.default {
            match (&spec.ty, def) {
                (Type::Path, Value::String(s)) => Value::Path(s.clone()),
                _ => def.clone(),
            }
        } else if spec.required {
            return Err(SkillError::Validation(format!(
                "missing required input {name:?}"
            )));
        } else {
            continue;
        };

        check_numeric_bounds(name, &val, spec.min, spec.max)?;
        if let Some(ref allowed) = spec.allowed_values {
            if !allowed.contains(&val) {
                return Err(SkillError::Validation(format!(
                    "input {name:?} value {val:?} is not in allowed enum set"
                )));
            }
        }
        resolved.insert(name.clone(), val);
    }

    Ok(resolved)
}

fn eval_contracts(
    rules: &[ContractRule],
    env: &EvalEnv<'_>,
    phase: &str,
) -> Result<(), SkillError> {
    for rule in rules {
        if !eval_bool(&rule.condition, env)? {
            return Err(SkillError::ContractFailed(format!(
                "{phase} failed: {}",
                rule.message
            )));
        }
    }
    Ok(())
}

fn step_kind_label(kind: &StepKind) -> &'static str {
    match kind {
        StepKind::Op { .. } => "op",
        StepKind::Assert { .. } => "assert",
        StepKind::Agent { .. } => "agent",
        StepKind::Approval { .. } => "approval",
    }
}

struct WorkflowPhaseContext<'a> {
    ir: &'a WorkflowIr,
    resolved_inputs: &'a BTreeMap<String, Value>,
    caps: &'a CapabilityManager,
    staging: &'a mut StagingManager,
    deadline: Instant,
    step_outputs: &'a mut BTreeMap<String, BTreeMap<String, Value>>,
    executed_steps: &'a mut BTreeSet<String>,
    traces: &'a mut Vec<StepTrace>,
}

fn run_workflow_steps(ctx: &mut WorkflowPhaseContext<'_>) -> Result<(), SkillError> {
    let mut executed_step_defs: usize = 0;
    let mut total_iterations: usize = 0;
    let mut output_bytes_used: usize = 0;

    for step in &ctx.ir.steps {
        if Instant::now() > ctx.deadline {
            return Err(SkillError::LimitExceeded(
                "execution exceeded limits.exec_timeout_sec".into(),
            ));
        }

        let step_start = Instant::now();
        let kind_label = step_kind_label(&step.kind);

        if let Some(ref when_expr) = step.when {
            let env = EvalEnv {
                inputs: ctx.resolved_inputs,
                step_outputs: ctx.step_outputs,
                executed_steps: ctx.executed_steps,
                loop_item: None,
                loop_index: None,
                caps: ctx.caps,
                staging: Some(ctx.staging),
            };
            if !eval_bool(when_expr, &env)? {
                ctx.traces.push(StepTrace {
                    id: step.id.clone(),
                    kind: kind_label,
                    status: "skipped",
                    items: None,
                    duration_ms: step_start.elapsed().as_millis() as u64,
                });
                continue;
            }
        }

        executed_step_defs += 1;
        if executed_step_defs > ctx.ir.limits.max_steps {
            return Err(SkillError::LimitExceeded(format!(
                "executed steps exceeded limits.max_steps ({})",
                ctx.ir.limits.max_steps
            )));
        }

        let mut iter_count: Option<usize> = None;

        let step_result: Result<(), SkillError> = if let Some(ref fe) = step.for_each {
            (|| {
                let list_val = {
                    let env = EvalEnv {
                        inputs: ctx.resolved_inputs,
                        step_outputs: ctx.step_outputs,
                        executed_steps: ctx.executed_steps,
                        loop_item: None,
                        loop_index: None,
                        caps: ctx.caps,
                        staging: Some(ctx.staging),
                    };
                    eval_value_source(&fe.list, &env)?
                };
                let items = match list_val {
                    Value::List(v) => v,
                    other => {
                        return Err(SkillError::TypeCheck(format!(
                            "for_each expected list, got {other:?}"
                        )));
                    }
                };
                if items.len() > fe.max_items {
                    return Err(SkillError::LimitExceeded(format!(
                        "step {:?} for_each items ({}) exceeded max_items ({})",
                        step.id,
                        items.len(),
                        fe.max_items
                    )));
                }

                let mut collected = Vec::with_capacity(items.len());
                for (idx, item) in items.iter().enumerate() {
                    total_iterations += 1;
                    if total_iterations > ctx.ir.limits.max_total_iterations {
                        return Err(SkillError::LimitExceeded(format!(
                            "total loop iterations exceeded limits.max_total_iterations ({})",
                            ctx.ir.limits.max_total_iterations
                        )));
                    }
                    let evaluated = match &step.kind {
                        StepKind::Op { inputs, .. } => {
                            let iter_env = EvalEnv {
                                inputs: ctx.resolved_inputs,
                                step_outputs: ctx.step_outputs,
                                executed_steps: ctx.executed_steps,
                                loop_item: Some(item),
                                loop_index: Some(idx as i64),
                                caps: ctx.caps,
                                staging: Some(ctx.staging),
                            };
                            let mut map = BTreeMap::new();
                            for (k, vs) in inputs {
                                map.insert(k.clone(), eval_value_source(vs, &iter_env)?);
                            }
                            Some(map)
                        }
                        StepKind::Assert { condition, message } => {
                            let iter_env = EvalEnv {
                                inputs: ctx.resolved_inputs,
                                step_outputs: ctx.step_outputs,
                                executed_steps: ctx.executed_steps,
                                loop_item: Some(item),
                                loop_index: Some(idx as i64),
                                caps: ctx.caps,
                                staging: Some(ctx.staging),
                            };
                            if !eval_bool(condition, &iter_env)? {
                                return Err(SkillError::ContractFailed(format!(
                                    "assert step {:?} (item {idx}) failed: {message}",
                                    step.id
                                )));
                            }
                            None
                        }
                        StepKind::Agent { .. } | StepKind::Approval { .. } => {
                            return Err(SkillError::UnsupportedInMilestone(
                                "agent/approval steps are scheduled for Milestone 4".into(),
                            ));
                        }
                    };

                    if let (StepKind::Op { op, .. }, Some(eval_inputs)) = (&step.kind, evaluated) {
                        let mut op_ctx = OpContext {
                            caps: ctx.caps,
                            staging: ctx.staging,
                            max_output_bytes: ctx.ir.limits.max_output_bytes,
                            output_bytes_used: &mut output_bytes_used,
                            deadline: ctx.deadline,
                        };
                        let res = execute_op(op, &mut op_ctx, &eval_inputs)?;
                        collected.push(Value::Object(res));
                    }
                }
                iter_count = Some(items.len());
                let mut map = BTreeMap::new();
                if matches!(step.kind, StepKind::Op { .. }) {
                    map.insert("items".to_string(), Value::List(collected));
                }
                ctx.step_outputs.insert(step.id.clone(), map);
                Ok(())
            })()
        } else {
            (|| {
                let evaluated = match &step.kind {
                    StepKind::Op { inputs, .. } => {
                        let env = EvalEnv {
                            inputs: ctx.resolved_inputs,
                            step_outputs: ctx.step_outputs,
                            executed_steps: ctx.executed_steps,
                            loop_item: None,
                            loop_index: None,
                            caps: ctx.caps,
                            staging: Some(ctx.staging),
                        };
                        let mut map = BTreeMap::new();
                        for (k, vs) in inputs {
                            map.insert(k.clone(), eval_value_source(vs, &env)?);
                        }
                        Some(map)
                    }
                    StepKind::Assert { condition, message } => {
                        let env = EvalEnv {
                            inputs: ctx.resolved_inputs,
                            step_outputs: ctx.step_outputs,
                            executed_steps: ctx.executed_steps,
                            loop_item: None,
                            loop_index: None,
                            caps: ctx.caps,
                            staging: Some(ctx.staging),
                        };
                        if !eval_bool(condition, &env)? {
                            return Err(SkillError::ContractFailed(format!(
                                "assert step {:?} failed: {message}",
                                step.id
                            )));
                        }
                        ctx.step_outputs.insert(step.id.clone(), BTreeMap::new());
                        None
                    }
                    StepKind::Agent { .. } => {
                        return Err(SkillError::UnsupportedInMilestone(format!(
                            "agent step {:?} requires Milestone 4 handoff support",
                            step.id
                        )));
                    }
                    StepKind::Approval { .. } => {
                        return Err(SkillError::UnsupportedInMilestone(format!(
                            "approval step {:?} requires Milestone 4 handoff support",
                            step.id
                        )));
                    }
                };

                if let (StepKind::Op { op, .. }, Some(eval_inputs)) = (&step.kind, evaluated) {
                    let mut op_ctx = OpContext {
                        caps: ctx.caps,
                        staging: ctx.staging,
                        max_output_bytes: ctx.ir.limits.max_output_bytes,
                        output_bytes_used: &mut output_bytes_used,
                        deadline: ctx.deadline,
                    };
                    let res = execute_op(op, &mut op_ctx, &eval_inputs)?;
                    ctx.step_outputs.insert(step.id.clone(), res);
                }
                Ok(())
            })()
        };

        if let Err(err) = step_result {
            ctx.traces.push(StepTrace {
                id: step.id.clone(),
                kind: kind_label,
                status: "failed",
                items: iter_count,
                duration_ms: step_start.elapsed().as_millis() as u64,
            });
            return Err(err);
        }

        ctx.executed_steps.insert(step.id.clone());

        if !step.assertions.is_empty() {
            let post_env = EvalEnv {
                inputs: ctx.resolved_inputs,
                step_outputs: ctx.step_outputs,
                executed_steps: ctx.executed_steps,
                loop_item: None,
                loop_index: None,
                caps: ctx.caps,
                staging: Some(ctx.staging),
            };
            if let Err(err) = eval_contracts(
                &step.assertions,
                &post_env,
                &format!("step {:?} assertion", step.id),
            ) {
                ctx.traces.push(StepTrace {
                    id: step.id.clone(),
                    kind: kind_label,
                    status: "failed",
                    items: iter_count,
                    duration_ms: step_start.elapsed().as_millis() as u64,
                });
                return Err(err);
            }
        }

        ctx.traces.push(StepTrace {
            id: step.id.clone(),
            kind: kind_label,
            status: "success",
            items: iter_count,
            duration_ms: step_start.elapsed().as_millis() as u64,
        });
    }

    Ok(())
}

/// Executes a package and always returns a structured `ExecutionReceipt` once capability checks succeed.
pub fn run_with_receipt(
    pkg: &SkillPackage,
    opts: &RunOptions,
) -> Result<(ExecutionReceipt, Option<SkillError>), SkillError> {
    run_with_receipt_with_hooks(pkg, opts, &NoopCommitHooks)
}

/// Internal entry point supporting fault injection during commit/rollback testing.
pub fn run_with_receipt_with_hooks(
    pkg: &SkillPackage,
    opts: &RunOptions,
    hooks: &dyn CommitHooks,
) -> Result<(ExecutionReceipt, Option<SkillError>), SkillError> {
    if pkg.kind == SkillKind::Knowledge {
        return Err(SkillError::Validation(format!(
            "skill {:?} is a Knowledge skill (no skillmchn.yaml) and cannot be executed",
            pkg.metadata.name
        )));
    }
    let ir = pkg
        .workflow
        .as_ref()
        .ok_or_else(|| SkillError::Validation("missing workflow IR".into()))?;

    let canonical_cwd = strip_win_verbatim(
        &std::fs::canonicalize(&opts.cwd)
            .map_err(|e| SkillError::Validation(format!("invalid working directory: {e}")))?,
    );
    let resolved_inputs = resolve_runtime_inputs(ir, &opts.inputs, &canonical_cwd)?;
    let caps = CapabilityManager::authorize(
        &ir.capabilities,
        &resolved_inputs,
        &opts.policy,
        &canonical_cwd,
    )?;

    let run_id = generate_run_id();
    let run_start = Instant::now();
    let deadline = run_start + Duration::from_secs(ir.limits.exec_timeout_sec);
    let mut step_outputs: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut executed_steps: BTreeSet<String> = BTreeSet::new();
    let mut traces = Vec::with_capacity(ir.steps.len());
    let mut staging = StagingManager::new(run_id.clone());

    let skill_identity = SkillIdentity {
        name: pkg.metadata.name.clone(),
        kind: pkg.kind,
        workflow_version: ir.version.clone(),
        fingerprint: pkg.fingerprint.clone(),
    };
    let granted_caps = GrantedCapabilitiesSummary {
        filesystem_read: caps.granted_read_roots(),
        filesystem_write: caps.granted_write_roots(),
        overwrite: ir.capabilities.overwrite,
        network: ir.capabilities.network,
        shell: ir.capabilities.shell,
    };

    // 1. Preconditions
    let pre_res = {
        let pre_env = EvalEnv {
            inputs: &resolved_inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps: &caps,
            staging: Some(&staging),
        };
        eval_contracts(&ir.preconditions, &pre_env, "precondition")
    };
    if let Err(err) = pre_res {
        let receipt = ExecutionReceipt {
            schema: RECEIPT_SCHEMA_V1,
            runtime: "skillmchn",
            runtime_version: env!("CARGO_PKG_VERSION"),
            run_id,
            status: "failed",
            runtime_observed: RuntimeObserved {
                skill: skill_identity,
                granted_capabilities: granted_caps,
                policy_enforcement: PolicyEnforcement {
                    capability_sandbox: "enforced",
                    create_only_writes: "enforced",
                    preconditions: "failed",
                    postconditions: "not_run",
                },
                steps: traces,
                files_written: Vec::new(),
                staging: StagingReport {
                    staged_files: 0,
                    committed: false,
                    rolled_back: false,
                    wal_retained: false,
                },
                duration_ms: run_start.elapsed().as_millis() as u64,
                error: Some(ReceiptError::from_skill_error(&err)),
            },
            operation_reported: OperationReported {
                outputs: BTreeMap::new(),
            },
            agent_claimed: AgentClaimed::default(),
        };
        return Ok((receipt, Some(err)));
    }

    // 2. Workflow steps (staging writes in `.skillmchn-stage/<run_id>/`)
    let body_res = {
        let mut wf_ctx = WorkflowPhaseContext {
            ir,
            resolved_inputs: &resolved_inputs,
            caps: &caps,
            staging: &mut staging,
            deadline,
            step_outputs: &mut step_outputs,
            executed_steps: &mut executed_steps,
            traces: &mut traces,
        };
        run_workflow_steps(&mut wf_ctx)
    };

    if let Err(err) = body_res {
        let staged_count = staging.staged_file_count();
        staging.rollback_pre_commit(&caps);
        let status = if staged_count > 0 && staging.is_rolled_back() {
            "rolled_back"
        } else {
            "failed"
        };
        let receipt = ExecutionReceipt {
            schema: RECEIPT_SCHEMA_V1,
            runtime: "skillmchn",
            runtime_version: env!("CARGO_PKG_VERSION"),
            run_id,
            status,
            runtime_observed: RuntimeObserved {
                skill: skill_identity,
                granted_capabilities: granted_caps,
                policy_enforcement: PolicyEnforcement {
                    capability_sandbox: "enforced",
                    create_only_writes: "enforced",
                    preconditions: "validated",
                    postconditions: "not_run",
                },
                steps: traces,
                files_written: Vec::new(),
                staging: StagingReport {
                    staged_files: staged_count,
                    committed: false,
                    rolled_back: staging.is_rolled_back(),
                    wal_retained: staging.is_wal_retained(),
                },
                duration_ms: run_start.elapsed().as_millis() as u64,
                error: Some(ReceiptError::from_skill_error(&err)),
            },
            operation_reported: OperationReported {
                outputs: BTreeMap::new(),
            },
            agent_claimed: AgentClaimed::default(),
        };
        return Ok((receipt, Some(err)));
    }

    // 3. Postconditions & output evaluation against staged workspace (read-your-own-writes)
    let post_res = (|| -> Result<BTreeMap<String, Value>, SkillError> {
        let end_env = EvalEnv {
            inputs: &resolved_inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps: &caps,
            staging: Some(&staging),
        };
        eval_contracts(&ir.postconditions, &end_env, "postcondition")?;
        let mut outputs = BTreeMap::new();
        for (k, vs) in &ir.outputs {
            outputs.insert(k.clone(), eval_value_source(vs, &end_env)?);
        }
        Ok(outputs)
    })();

    let outputs = match post_res {
        Ok(o) => o,
        Err(err) => {
            let staged_count = staging.staged_file_count();
            staging.rollback_pre_commit(&caps);
            let status = if staged_count > 0 && staging.is_rolled_back() {
                "rolled_back"
            } else {
                "failed"
            };
            let receipt = ExecutionReceipt {
                schema: RECEIPT_SCHEMA_V1,
                runtime: "skillmchn",
                runtime_version: env!("CARGO_PKG_VERSION"),
                run_id,
                status,
                runtime_observed: RuntimeObserved {
                    skill: skill_identity,
                    granted_capabilities: granted_caps,
                    policy_enforcement: PolicyEnforcement {
                        capability_sandbox: "enforced",
                        create_only_writes: "enforced",
                        preconditions: "validated",
                        postconditions: "failed",
                    },
                    steps: traces,
                    files_written: Vec::new(),
                    staging: StagingReport {
                        staged_files: staged_count,
                        committed: false,
                        rolled_back: staging.is_rolled_back(),
                        wal_retained: staging.is_wal_retained(),
                    },
                    duration_ms: run_start.elapsed().as_millis() as u64,
                    error: Some(ReceiptError::from_skill_error(&err)),
                },
                operation_reported: OperationReported {
                    outputs: BTreeMap::new(),
                },
                agent_claimed: AgentClaimed::default(),
            };
            return Ok((receipt, Some(err)));
        }
    };

    // 4. Durable WAL commit of staged writes
    let staged_count = staging.staged_file_count();
    if let Err(err) = staging.commit_with_hooks(&caps, hooks) {
        let status = if staging.is_rolled_back() {
            "rolled_back"
        } else {
            "commit_failed"
        };
        let receipt = ExecutionReceipt {
            schema: RECEIPT_SCHEMA_V1,
            runtime: "skillmchn",
            runtime_version: env!("CARGO_PKG_VERSION"),
            run_id,
            status,
            runtime_observed: RuntimeObserved {
                skill: skill_identity,
                granted_capabilities: granted_caps,
                policy_enforcement: PolicyEnforcement {
                    capability_sandbox: "enforced",
                    create_only_writes: "enforced",
                    preconditions: "validated",
                    postconditions: "validated",
                },
                steps: traces,
                files_written: Vec::new(),
                staging: StagingReport {
                    staged_files: staged_count,
                    committed: false,
                    rolled_back: staging.is_rolled_back(),
                    wal_retained: staging.is_wal_retained(),
                },
                duration_ms: run_start.elapsed().as_millis() as u64,
                error: Some(ReceiptError::from_skill_error(&err)),
            },
            operation_reported: OperationReported {
                outputs: BTreeMap::new(),
            },
            agent_claimed: AgentClaimed::default(),
        };
        return Ok((receipt, Some(err)));
    }

    let files_written = staging.files_written().to_vec();
    let receipt = ExecutionReceipt {
        schema: RECEIPT_SCHEMA_V1,
        runtime: "skillmchn",
        runtime_version: env!("CARGO_PKG_VERSION"),
        run_id,
        status: "completed",
        runtime_observed: RuntimeObserved {
            skill: skill_identity,
            granted_capabilities: granted_caps,
            policy_enforcement: PolicyEnforcement {
                capability_sandbox: "enforced",
                create_only_writes: "enforced",
                preconditions: "validated",
                postconditions: "validated",
            },
            steps: traces,
            files_written,
            staging: StagingReport {
                staged_files: staged_count,
                committed: staged_count > 0,
                rolled_back: false,
                wal_retained: false,
            },
            duration_ms: run_start.elapsed().as_millis() as u64,
            error: None,
        },
        operation_reported: OperationReported { outputs },
        agent_claimed: AgentClaimed::default(),
    };
    Ok((receipt, None))
}

/// Executes a validated `SkillPackage` in Milestone 3 scope, returning `ExecutionReceipt` on success.
pub fn execute_package(
    pkg: &SkillPackage,
    opts: &RunOptions,
) -> Result<ExecutionReceipt, SkillError> {
    execute_package_with_hooks(pkg, opts, &NoopCommitHooks)
}

/// Executes a validated `SkillPackage` with custom `CommitHooks` (used by tests).
pub fn execute_package_with_hooks(
    pkg: &SkillPackage,
    opts: &RunOptions,
    hooks: &dyn CommitHooks,
) -> Result<ExecutionReceipt, SkillError> {
    let (receipt, err) = run_with_receipt_with_hooks(pkg, opts, hooks)?;
    match err {
        None => Ok(receipt),
        Some(e) => Err(e),
    }
}
