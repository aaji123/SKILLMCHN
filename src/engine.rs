use crate::capability::{strip_win_verbatim, CapabilityManager, HostPolicy};
use crate::error::SkillError;
use crate::expr::{eval_bool, eval_value_source, EvalEnv};
use crate::ir::{ContractRule, StepKind, WorkflowIr};
use crate::ops::{execute_op, OpContext};
use crate::package::{SkillKind, SkillPackage};
use crate::types::{value_matches_runtime_type, Type, Value};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct RunOptions {
    pub inputs: BTreeMap<String, Value>,
    pub policy: HostPolicy,
    pub cwd: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct StepTrace {
    pub id: String,
    pub kind: &'static str,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<usize>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExecutionResult {
    pub ok: bool,
    pub skill: String,
    pub fingerprint: String,
    pub status: &'static str,
    pub steps: Vec<StepTrace>,
    pub outputs: BTreeMap<String, Value>,
    pub duration_ms: u64,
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

/// Executes a validated `SkillPackage` in Milestone 2 scope (`op` and `assert` steps).
pub fn execute_package(
    pkg: &SkillPackage,
    opts: &RunOptions,
) -> Result<ExecutionResult, SkillError> {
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

    let run_start = Instant::now();
    let deadline = run_start + Duration::from_secs(ir.limits.exec_timeout_sec);
    let mut step_outputs: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    let mut executed_steps: BTreeSet<String> = BTreeSet::new();
    let mut traces = Vec::with_capacity(ir.steps.len());

    // Preconditions
    {
        let pre_env = EvalEnv {
            inputs: &resolved_inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps: &caps,
        };
        eval_contracts(&ir.preconditions, &pre_env, "precondition")?;
    }

    let mut executed_step_defs: usize = 0;
    let mut total_iterations: usize = 0;
    let mut output_bytes_used: usize = 0;

    for step in &ir.steps {
        if Instant::now() > deadline {
            return Err(SkillError::LimitExceeded(
                "execution exceeded limits.exec_timeout_sec".into(),
            ));
        }

        let step_start = Instant::now();
        let kind_label = match &step.kind {
            StepKind::Op { .. } => "op",
            StepKind::Assert { .. } => "assert",
            StepKind::Agent { .. } => "agent",
            StepKind::Approval { .. } => "approval",
        };

        if let Some(ref when_expr) = step.when {
            let env = EvalEnv {
                inputs: &resolved_inputs,
                step_outputs: &step_outputs,
                executed_steps: &executed_steps,
                loop_item: None,
                loop_index: None,
                caps: &caps,
            };
            if !eval_bool(when_expr, &env)? {
                traces.push(StepTrace {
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
        if executed_step_defs > ir.limits.max_steps {
            return Err(SkillError::LimitExceeded(format!(
                "executed steps exceeded limits.max_steps ({})",
                ir.limits.max_steps
            )));
        }

        let mut iter_count: Option<usize> = None;

        if let Some(ref fe) = step.for_each {
            let list_val = {
                let env = EvalEnv {
                    inputs: &resolved_inputs,
                    step_outputs: &step_outputs,
                    executed_steps: &executed_steps,
                    loop_item: None,
                    loop_index: None,
                    caps: &caps,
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
                if total_iterations > ir.limits.max_total_iterations {
                    return Err(SkillError::LimitExceeded(format!(
                        "total loop iterations exceeded limits.max_total_iterations ({})",
                        ir.limits.max_total_iterations
                    )));
                }
                let iter_env = EvalEnv {
                    inputs: &resolved_inputs,
                    step_outputs: &step_outputs,
                    executed_steps: &executed_steps,
                    loop_item: Some(item),
                    loop_index: Some(idx as i64),
                    caps: &caps,
                };
                match &step.kind {
                    StepKind::Op { op, inputs } => {
                        let mut evaluated = BTreeMap::new();
                        for (k, vs) in inputs {
                            evaluated.insert(k.clone(), eval_value_source(vs, &iter_env)?);
                        }
                        let mut op_ctx = OpContext {
                            caps: &caps,
                            max_output_bytes: ir.limits.max_output_bytes,
                            output_bytes_used: &mut output_bytes_used,
                            deadline,
                        };
                        let res = execute_op(op, &mut op_ctx, &evaluated)?;
                        collected.push(Value::Object(res));
                    }
                    StepKind::Assert { condition, message } => {
                        if !eval_bool(condition, &iter_env)? {
                            return Err(SkillError::ContractFailed(format!(
                                "assert step {:?} (item {idx}) failed: {message}",
                                step.id
                            )));
                        }
                    }
                    StepKind::Agent { .. } | StepKind::Approval { .. } => {
                        return Err(SkillError::UnsupportedInMilestone(
                            "agent/approval steps are scheduled for Milestone 4".into(),
                        ));
                    }
                }
            }
            iter_count = Some(items.len());
            let mut map = BTreeMap::new();
            if matches!(step.kind, StepKind::Op { .. }) {
                map.insert("items".to_string(), Value::List(collected));
            }
            step_outputs.insert(step.id.clone(), map);
        } else {
            let env = EvalEnv {
                inputs: &resolved_inputs,
                step_outputs: &step_outputs,
                executed_steps: &executed_steps,
                loop_item: None,
                loop_index: None,
                caps: &caps,
            };
            match &step.kind {
                StepKind::Op { op, inputs } => {
                    let mut evaluated = BTreeMap::new();
                    for (k, vs) in inputs {
                        evaluated.insert(k.clone(), eval_value_source(vs, &env)?);
                    }
                    let mut op_ctx = OpContext {
                        caps: &caps,
                        max_output_bytes: ir.limits.max_output_bytes,
                        output_bytes_used: &mut output_bytes_used,
                        deadline,
                    };
                    let res = execute_op(op, &mut op_ctx, &evaluated)?;
                    step_outputs.insert(step.id.clone(), res);
                }
                StepKind::Assert { condition, message } => {
                    if !eval_bool(condition, &env)? {
                        return Err(SkillError::ContractFailed(format!(
                            "assert step {:?} failed: {message}",
                            step.id
                        )));
                    }
                    step_outputs.insert(step.id.clone(), BTreeMap::new());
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
            }
        }

        executed_steps.insert(step.id.clone());

        if !step.assertions.is_empty() {
            let post_env = EvalEnv {
                inputs: &resolved_inputs,
                step_outputs: &step_outputs,
                executed_steps: &executed_steps,
                loop_item: None,
                loop_index: None,
                caps: &caps,
            };
            eval_contracts(
                &step.assertions,
                &post_env,
                &format!("step {:?} assertion", step.id),
            )?;
        }

        traces.push(StepTrace {
            id: step.id.clone(),
            kind: kind_label,
            status: "success",
            items: iter_count,
            duration_ms: step_start.elapsed().as_millis() as u64,
        });
    }

    // Postconditions & Outputs
    let end_env = EvalEnv {
        inputs: &resolved_inputs,
        step_outputs: &step_outputs,
        executed_steps: &executed_steps,
        loop_item: None,
        loop_index: None,
        caps: &caps,
    };
    eval_contracts(&ir.postconditions, &end_env, "postcondition")?;

    let mut outputs = BTreeMap::new();
    for (k, vs) in &ir.outputs {
        outputs.insert(k.clone(), eval_value_source(vs, &end_env)?);
    }

    Ok(ExecutionResult {
        ok: true,
        skill: pkg.metadata.name.clone(),
        fingerprint: pkg.fingerprint.clone(),
        status: "completed",
        steps: traces,
        outputs,
        duration_ms: run_start.elapsed().as_millis() as u64,
    })
}
