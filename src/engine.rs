use crate::capability::{strip_win_verbatim, CapabilityManager, HostPolicy};
use crate::error::SkillError;
use crate::expr::{eval_bool, eval_value_source, EvalEnv};
use crate::handoff::{
    approval_output_schema, validate_handoff_response, AgentClaimedEntry, ApprovalRequest,
    HandoffRequest, HandoffResponse, HANDOFF_SCHEMA_V1,
};
use crate::ir::{ContractRule, StepKind, WorkflowIr};
use crate::ops::{execute_op, OpContext};
use crate::package::{load_skill_package, SkillKind, SkillPackage};
use crate::receipt::{
    AgentClaimed, ExecutionReceipt, FileRecord, GrantedCapabilitiesSummary, OperationReported,
    PolicyEnforcement, ReceiptError, RuntimeObserved, SkillIdentity, StagingReport, StepTrace,
    RECEIPT_SCHEMA_V1,
};
use crate::staging::{
    generate_run_id, recover_single_run_transaction, CommitHooks, NoopCommitHooks,
    SingleRunRecoveryOutcome, StagingManager,
};
use crate::state::{
    compute_config_fingerprint, compute_json_sha256, ensure_run_dir, epoch_now_sec,
    load_and_validate_state, remove_pending_handoff, resolve_state_root_path,
    save_pending_handoff_atomic, save_receipt_atomic, save_state_atomic, PendingHandoff,
    PersistedStepRecord, RunLockGuard, RunState, RunStatus, StepRecordStatus, STATE_SCHEMA_V1,
};
use crate::types::{value_matches_runtime_type, Type, Value};
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct RunOptions {
    pub inputs: BTreeMap<String, Value>,
    pub policy: HostPolicy,
    pub cwd: PathBuf,
    pub state_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct ResumeOptions {
    pub run_id: String,
    pub state_dir: PathBuf,
    pub response: Option<HandoffResponse>,
    pub expected_inputs: Option<BTreeMap<String, Value>>,
    pub expected_policy: Option<HostPolicy>,
    pub expected_cwd: Option<PathBuf>,
}

#[derive(Debug)]
pub enum RunOutcome {
    Completed(ExecutionReceipt),
    Failed {
        receipt: ExecutionReceipt,
        error: SkillError,
    },
    PausedForAgent(HandoffRequest),
    PausedForApproval(ApprovalRequest),
    Cancelled(ExecutionReceipt),
}

/// Internal fault-injection and instrumentation hooks for M4 crash-window and memoization tests.
pub trait ExecutionHooks {
    fn commit_hooks(&self) -> &dyn CommitHooks {
        static NOOP: NoopCommitHooks = NoopCommitHooks;
        &NOOP
    }
    fn before_op_execute(&self, _step_id: &str, _op_name: &str) -> Result<(), SkillError> {
        Ok(())
    }
    fn after_op_before_state_persist(&self, _step_id: &str) -> Result<(), SkillError> {
        Ok(())
    }
    fn after_step_persisted(&self, _step_id: &str) -> Result<(), SkillError> {
        Ok(())
    }
    fn after_commit_before_state_persist(&self) -> Result<(), SkillError> {
        Ok(())
    }
}

#[derive(Default)]
pub struct NoopExecutionHooks;

impl ExecutionHooks for NoopExecutionHooks {}

type EvaluatedOpInputs = Vec<BTreeMap<String, Value>>;

enum StepAbort {
    Operational(SkillError),
    SimulatedCrash(SkillError),
    PausedAgent(Box<HandoffRequest>),
    PausedApproval(Box<ApprovalRequest>),
}

fn is_side_effecting_op(op: &str) -> bool {
    matches!(op, "fs.write_text" | "image.optimize")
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

fn canonicalize_existing_dir(p: &Path, label: &str) -> Result<PathBuf, SkillError> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(SkillError::FingerprintMismatch(format!(
                "{label} {} became a symlink",
                p.display()
            )));
        }
        Ok(_) => {}
        Err(e) => {
            return Err(SkillError::FingerprintMismatch(format!(
                "{label} {} is unavailable: {e}",
                p.display()
            )));
        }
    }
    Ok(strip_win_verbatim(&std::fs::canonicalize(p).map_err(
        |e| {
            SkillError::FingerprintMismatch(format!(
                "{label} {} cannot be canonicalized: {e}",
                p.display()
            ))
        },
    )?))
}

fn traces_from_records(records: &[PersistedStepRecord]) -> Vec<StepTrace> {
    records
        .iter()
        .filter_map(|r| {
            let status = match r.status {
                StepRecordStatus::Completed => "success",
                StepRecordStatus::Skipped => "skipped",
                StepRecordStatus::Failed => "failed",
                StepRecordStatus::InProgress => return None,
            };
            let kind: &'static str = match r.kind.as_str() {
                "op" => "op",
                "assert" => "assert",
                "agent" => "agent",
                "approval" => "approval",
                _ => "op",
            };
            Some(StepTrace {
                id: r.id.clone(),
                kind,
                status,
                items: r.items,
                duration_ms: r.duration_ms,
                memo_hit: r.memo_hit,
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_receipt_from_state(
    state: &RunState,
    ir: Option<&WorkflowIr>,
    preconditions_status: &'static str,
    postconditions_status: &'static str,
    files_written: Vec<FileRecord>,
    outputs: BTreeMap<String, Value>,
    duration_ms: u64,
    error: Option<&SkillError>,
) -> ExecutionReceipt {
    let status_str = match state.status {
        RunStatus::Completed => "completed",
        RunStatus::RolledBack => "rolled_back",
        RunStatus::CommitFailed => "commit_failed",
        RunStatus::Cancelled => "cancelled",
        _ => "failed",
    };
    let response_validation = if state.agent_handoffs.is_empty() {
        "not_run"
    } else {
        "validated"
    };
    let agent_handoffs: Vec<serde_json::Value> = state
        .agent_handoffs
        .iter()
        .filter_map(|h| serde_json::to_value(h).ok())
        .collect();

    ExecutionReceipt {
        schema: RECEIPT_SCHEMA_V1,
        runtime: "skillmchn",
        runtime_version: env!("CARGO_PKG_VERSION"),
        run_id: state.run_id.clone(),
        status: status_str,
        runtime_observed: RuntimeObserved {
            skill: SkillIdentity {
                name: state.skill_name.clone(),
                kind: state.skill_kind,
                workflow_version: state.workflow_version.clone(),
                fingerprint: state.skill_fingerprint.clone(),
            },
            granted_capabilities: GrantedCapabilitiesSummary {
                filesystem_read: state.allowed_read_roots.clone(),
                filesystem_write: state.allowed_write_roots.clone(),
                overwrite: ir.is_some_and(|w| w.capabilities.overwrite),
                network: ir.is_some_and(|w| w.capabilities.network),
                shell: ir.is_some_and(|w| w.capabilities.shell),
            },
            policy_enforcement: PolicyEnforcement {
                capability_sandbox: "enforced",
                create_only_writes: "enforced",
                preconditions: preconditions_status,
                postconditions: postconditions_status,
                response_schema_validation: response_validation,
            },
            steps: traces_from_records(&state.step_records),
            files_written,
            staging: StagingReport {
                staged_files: state.staged_files.len(),
                committed: state.committed,
                rolled_back: state.rolled_back,
                wal_retained: state.wal_retained,
            },
            duration_ms,
            error: error
                .map(ReceiptError::from_skill_error)
                .or_else(|| state.last_error.clone()),
        },
        operation_reported: OperationReported { outputs },
        agent_claimed: AgentClaimed {
            handoffs: agent_handoffs,
        },
    }
}

fn upsert_step_record(state: &mut RunState, record: PersistedStepRecord) {
    if let Some(pos) = state.step_records.iter().position(|r| r.id == record.id) {
        state.step_records[pos] = record;
    } else {
        state.step_records.push(record);
    }
}

struct DurableExecContext<'a> {
    ir: &'a WorkflowIr,
    run_dir: &'a Path,
    state: &'a mut RunState,
    caps: &'a CapabilityManager,
    staging: &'a mut StagingManager,
    deadline: Instant,
    hooks: &'a dyn ExecutionHooks,
}

#[allow(clippy::too_many_arguments)]
fn rebuild_runtime_from_records(
    ir: &WorkflowIr,
    state: &RunState,
    resolved_inputs: &BTreeMap<String, Value>,
    caps: &CapabilityManager,
    staging: &StagingManager,
) -> (BTreeMap<String, BTreeMap<String, Value>>, BTreeSet<String>) {
    let mut step_outputs = BTreeMap::new();
    let mut executed_steps = BTreeSet::new();
    for rec in &state.step_records {
        if rec.status == StepRecordStatus::Completed {
            let mut restored_outputs = rec.outputs.clone();
            // Re-coerce Path string fields based on static IR schema so downstream runtime ops see expected types.
            if let Some(step_def) = ir.steps.iter().find(|s| s.id == rec.id) {
                if let StepKind::Op { op, .. } = &step_def.kind {
                    if let Some(sig) = crate::ops_schema::lookup_op(op) {
                        if step_def.for_each.is_some() {
                            if let Some(Value::List(items)) = restored_outputs.get_mut("items") {
                                for item in items {
                                    if let Value::Object(map) = item {
                                        coerce_map_paths(map, &sig.outputs);
                                    }
                                }
                            }
                        } else {
                            coerce_map_paths(&mut restored_outputs, &sig.outputs);
                        }
                    }
                }
            }
            step_outputs.insert(rec.id.clone(), restored_outputs);
            executed_steps.insert(rec.id.clone());
        }
    }
    let _ = (resolved_inputs, caps, staging);
    (step_outputs, executed_steps)
}

fn coerce_map_paths(
    map: &mut BTreeMap<String, Value>,
    schema: &BTreeMap<String, crate::types::FieldSchema>,
) {
    for (k, spec) in schema {
        if let Some(val) = map.get_mut(k) {
            match (&spec.ty, &*val) {
                (Type::Path, Value::String(s)) => {
                    *val = Value::Path(s.clone());
                }
                (Type::List(inner), Value::List(_)) if matches!(**inner, Type::Path) => {
                    if let Value::List(list) = val {
                        for elem in list {
                            if let Value::String(s) = elem {
                                *elem = Value::Path(s.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn evaluate_op_step_inputs(
    step: &crate::ir::Step,
    env: &EvalEnv<'_>,
) -> Result<(EvaluatedOpInputs, Option<usize>), SkillError> {
    let StepKind::Op { inputs, .. } = &step.kind else {
        return Ok((Vec::new(), None));
    };

    if let Some(ref fe) = step.for_each {
        let list_val = eval_value_source(&fe.list, env)?;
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
        let mut all_eval = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            let iter_env = EvalEnv {
                inputs: env.inputs,
                step_outputs: env.step_outputs,
                executed_steps: env.executed_steps,
                loop_item: Some(item),
                loop_index: Some(idx as i64),
                caps: env.caps,
                staging: env.staging,
            };
            let mut map = BTreeMap::new();
            for (k, vs) in inputs {
                map.insert(k.clone(), eval_value_source(vs, &iter_env)?);
            }
            all_eval.push(map);
        }
        Ok((all_eval, Some(items.len())))
    } else {
        let mut map = BTreeMap::new();
        for (k, vs) in inputs {
            map.insert(k.clone(), eval_value_source(vs, env)?);
        }
        Ok((vec![map], None))
    }
}

fn run_durable_steps(ctx: &mut DurableExecContext<'_>) -> Result<(), StepAbort> {
    let resolved_inputs = ctx.state.inputs.clone();
    let (mut step_outputs, mut executed_steps) =
        rebuild_runtime_from_records(ctx.ir, ctx.state, &resolved_inputs, ctx.caps, ctx.staging);

    let start_idx = ctx.state.next_step_index;
    for step_idx in 0..ctx.ir.steps.len() {
        if Instant::now() > ctx.deadline {
            return Err(StepAbort::Operational(SkillError::LimitExceeded(
                "execution exceeded limits.exec_timeout_sec".into(),
            )));
        }

        let step = &ctx.ir.steps[step_idx];
        let kind_label = step_kind_label(&step.kind);
        let existing_rec = ctx
            .state
            .step_records
            .iter()
            .find(|r| r.id == step.id)
            .cloned();

        // Check completed/skipped/in-progress status for steps at or before resume cursor or previously recorded.
        if let Some(ref rec) = existing_rec {
            match rec.status {
                StepRecordStatus::Completed => {
                    if let StepKind::Op { op, .. } = &step.kind {
                        let env = EvalEnv {
                            inputs: &resolved_inputs,
                            step_outputs: &step_outputs,
                            executed_steps: &executed_steps,
                            loop_item: None,
                            loop_index: None,
                            caps: ctx.caps,
                            staging: Some(ctx.staging),
                        };
                        let (eval_list, _) =
                            evaluate_op_step_inputs(step, &env).map_err(StepAbort::Operational)?;
                        let cur_hash = compute_json_sha256(&(op, &eval_list))
                            .map_err(StepAbort::Operational)?;
                        if rec.input_sha256.as_deref() == Some(cur_hash.as_str())
                            && rec.op_name.as_deref() == Some(op.as_str())
                        {
                            let mut hit_rec = rec.clone();
                            hit_rec.memo_hit = true;
                            upsert_step_record(ctx.state, hit_rec);
                            continue;
                        }
                        if is_side_effecting_op(op) {
                            return Err(StepAbort::Operational(SkillError::StateError(format!(
                                "cannot replay side-effecting step {:?} with changed inputs",
                                step.id
                            ))));
                        }
                        // Read-only op with changed inputs: fall through and re-evaluate cleanly.
                    } else {
                        // Assert, Agent, or Approval already Completed: mark memo_hit cleanly and advance.
                        let mut hit_rec = rec.clone();
                        hit_rec.memo_hit = true;
                        upsert_step_record(ctx.state, hit_rec);
                        continue;
                    }
                }
                StepRecordStatus::Skipped => {
                    if let Some(ref when_expr) = step.when {
                        let env = EvalEnv {
                            inputs: &resolved_inputs,
                            step_outputs: &step_outputs,
                            executed_steps: &executed_steps,
                            loop_item: None,
                            loop_index: None,
                            caps: ctx.caps,
                            staging: Some(ctx.staging),
                        };
                        if !eval_bool(when_expr, &env).map_err(StepAbort::Operational)? {
                            continue;
                        }
                    }
                    // Upstream invalidation flipped `when` to true: fall through and execute.
                }
                StepRecordStatus::Failed => {
                    return Err(StepAbort::Operational(SkillError::StateError(format!(
                        "cannot resume past failed step {:?}",
                        step.id
                    ))));
                }
                StepRecordStatus::InProgress => {
                    if let StepKind::Op { op, .. } = &step.kind {
                        if is_side_effecting_op(op)
                            && ctx
                                .staging
                                .has_unrecorded_staged_files(ctx.caps)
                                .map_err(StepAbort::Operational)?
                        {
                            return Err(StepAbort::Operational(SkillError::StateError(format!(
                                "side-effecting step {:?} was interrupted mid-staging with unrecorded staged artifacts; cancel run before retrying",
                                step.id
                            ))));
                        }
                    }
                    // Safe to re-execute this interrupted step cleanly.
                }
            }
        } else if step_idx < start_idx {
            // Defensive guard if next_step_index was advanced beyond recorded entries.
            return Err(StepAbort::Operational(SkillError::StateError(format!(
                "corrupt execution cursor: step {:?} precedes cursor without record",
                step.id
            ))));
        }

        let step_start = Instant::now();

        // Evaluate optional `when` guard.
        if let Some(ref when_expr) = step.when {
            let env = EvalEnv {
                inputs: &resolved_inputs,
                step_outputs: &step_outputs,
                executed_steps: &executed_steps,
                loop_item: None,
                loop_index: None,
                caps: ctx.caps,
                staging: Some(ctx.staging),
            };
            if !eval_bool(when_expr, &env).map_err(StepAbort::Operational)? {
                let rec = PersistedStepRecord {
                    id: step.id.clone(),
                    kind: kind_label.to_string(),
                    op_name: None,
                    status: StepRecordStatus::Skipped,
                    input_sha256: None,
                    outputs: BTreeMap::new(),
                    items: None,
                    duration_ms: step_start.elapsed().as_millis() as u64,
                    memo_hit: false,
                    side_effecting: false,
                };
                upsert_step_record(ctx.state, rec);
                ctx.state.next_step_index = step_idx + 1;
                save_state_atomic(ctx.run_dir, ctx.state).map_err(StepAbort::Operational)?;
                continue;
            }
        }

        // Only count step definition if it wasn't already recorded as Executed or InProgress.
        if existing_rec
            .as_ref()
            .is_none_or(|r| r.status == StepRecordStatus::Skipped)
        {
            ctx.state.executed_step_defs += 1;
            if ctx.state.executed_step_defs > ctx.ir.limits.max_steps {
                return Err(StepAbort::Operational(SkillError::LimitExceeded(format!(
                    "executed steps exceeded limits.max_steps ({})",
                    ctx.ir.limits.max_steps
                ))));
            }
        }

        let env = EvalEnv {
            inputs: &resolved_inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps: ctx.caps,
            staging: Some(ctx.staging),
        };

        match &step.kind {
            StepKind::Agent {
                task,
                inputs,
                output_schema,
            } => {
                if step.for_each.is_some() {
                    return Err(StepAbort::Operational(SkillError::Validation(format!(
                        "agent step {:?} does not support for_each in 0.1.0",
                        step.id
                    ))));
                }
                let mut eval_inputs = BTreeMap::new();
                for (k, vs) in inputs {
                    eval_inputs.insert(
                        k.clone(),
                        eval_value_source(vs, &env).map_err(StepAbort::Operational)?,
                    );
                }
                let req = HandoffRequest {
                    schema: HANDOFF_SCHEMA_V1.to_string(),
                    kind: "agent_handoff".to_string(),
                    run_id: ctx.state.run_id.clone(),
                    skill_name: ctx.state.skill_name.clone(),
                    skill_fingerprint: ctx.state.skill_fingerprint.clone(),
                    step_id: step.id.clone(),
                    task: task.clone(),
                    inputs: eval_inputs,
                    staged_preview_paths: ctx.staging.staged_preview_paths(ctx.caps),
                    output_schema: output_schema.clone(),
                };
                let pending = PendingHandoff::Agent(req.clone());
                save_pending_handoff_atomic(ctx.run_dir, &pending)
                    .map_err(StepAbort::Operational)?;
                ctx.state.status = RunStatus::WaitingForAgent;
                ctx.state.paused_at_epoch_sec = Some(epoch_now_sec());
                ctx.state.next_step_index = step_idx;
                ctx.state.pending_handoff = Some(pending);
                ctx.state.staged_files = ctx.staging.staged_entries_snapshot(ctx.caps);
                save_state_atomic(ctx.run_dir, ctx.state).map_err(StepAbort::Operational)?;
                return Err(StepAbort::PausedAgent(Box::new(req)));
            }
            StepKind::Approval {
                prompt,
                summary_inputs,
            } => {
                if step.for_each.is_some() {
                    return Err(StepAbort::Operational(SkillError::Validation(format!(
                        "approval step {:?} does not support for_each in 0.1.0",
                        step.id
                    ))));
                }
                let mut summary = BTreeMap::new();
                for (k, vs) in summary_inputs {
                    summary.insert(
                        k.clone(),
                        eval_value_source(vs, &env).map_err(StepAbort::Operational)?,
                    );
                }
                let req = ApprovalRequest {
                    schema: HANDOFF_SCHEMA_V1.to_string(),
                    kind: "approval_request".to_string(),
                    run_id: ctx.state.run_id.clone(),
                    skill_name: ctx.state.skill_name.clone(),
                    skill_fingerprint: ctx.state.skill_fingerprint.clone(),
                    step_id: step.id.clone(),
                    prompt: prompt.clone(),
                    summary,
                    staged_preview_paths: ctx.staging.staged_preview_paths(ctx.caps),
                    expected_response: approval_output_schema(),
                };
                let pending = PendingHandoff::Approval(req.clone());
                save_pending_handoff_atomic(ctx.run_dir, &pending)
                    .map_err(StepAbort::Operational)?;
                ctx.state.status = RunStatus::WaitingForApproval;
                ctx.state.paused_at_epoch_sec = Some(epoch_now_sec());
                ctx.state.next_step_index = step_idx;
                ctx.state.pending_handoff = Some(pending);
                ctx.state.staged_files = ctx.staging.staged_entries_snapshot(ctx.caps);
                save_state_atomic(ctx.run_dir, ctx.state).map_err(StepAbort::Operational)?;
                return Err(StepAbort::PausedApproval(Box::new(req)));
            }
            StepKind::Assert { condition, message } => {
                if let Some(ref fe) = step.for_each {
                    let list_val =
                        eval_value_source(&fe.list, &env).map_err(StepAbort::Operational)?;
                    let items = match list_val {
                        Value::List(v) => v,
                        other => {
                            return Err(StepAbort::Operational(SkillError::TypeCheck(format!(
                                "for_each expected list, got {other:?}"
                            ))));
                        }
                    };
                    if items.len() > fe.max_items {
                        return Err(StepAbort::Operational(SkillError::LimitExceeded(format!(
                            "step {:?} for_each items ({}) exceeded max_items ({})",
                            step.id,
                            items.len(),
                            fe.max_items
                        ))));
                    }
                    for (idx, item) in items.iter().enumerate() {
                        ctx.state.total_iterations += 1;
                        if ctx.state.total_iterations > ctx.ir.limits.max_total_iterations {
                            return Err(StepAbort::Operational(SkillError::LimitExceeded(
                                format!(
                                "total loop iterations exceeded limits.max_total_iterations ({})",
                                ctx.ir.limits.max_total_iterations
                            ),
                            )));
                        }
                        let iter_env = EvalEnv {
                            inputs: &resolved_inputs,
                            step_outputs: &step_outputs,
                            executed_steps: &executed_steps,
                            loop_item: Some(item),
                            loop_index: Some(idx as i64),
                            caps: ctx.caps,
                            staging: Some(ctx.staging),
                        };
                        if !eval_bool(condition, &iter_env).map_err(StepAbort::Operational)? {
                            let err = SkillError::ContractFailed(format!(
                                "assert step {:?} (item {idx}) failed: {message}",
                                step.id
                            ));
                            upsert_step_record(
                                ctx.state,
                                PersistedStepRecord {
                                    id: step.id.clone(),
                                    kind: "assert".into(),
                                    op_name: None,
                                    status: StepRecordStatus::Failed,
                                    input_sha256: None,
                                    outputs: BTreeMap::new(),
                                    items: Some(items.len()),
                                    duration_ms: step_start.elapsed().as_millis() as u64,
                                    memo_hit: false,
                                    side_effecting: false,
                                },
                            );
                            return Err(StepAbort::Operational(err));
                        }
                    }
                    step_outputs.insert(step.id.clone(), BTreeMap::new());
                    executed_steps.insert(step.id.clone());
                    let rec = PersistedStepRecord {
                        id: step.id.clone(),
                        kind: "assert".into(),
                        op_name: None,
                        status: StepRecordStatus::Completed,
                        input_sha256: None,
                        outputs: BTreeMap::new(),
                        items: Some(items.len()),
                        duration_ms: step_start.elapsed().as_millis() as u64,
                        memo_hit: false,
                        side_effecting: false,
                    };
                    upsert_step_record(ctx.state, rec);
                } else {
                    if !eval_bool(condition, &env).map_err(StepAbort::Operational)? {
                        let err = SkillError::ContractFailed(format!(
                            "assert step {:?} failed: {message}",
                            step.id
                        ));
                        upsert_step_record(
                            ctx.state,
                            PersistedStepRecord {
                                id: step.id.clone(),
                                kind: "assert".into(),
                                op_name: None,
                                status: StepRecordStatus::Failed,
                                input_sha256: None,
                                outputs: BTreeMap::new(),
                                items: None,
                                duration_ms: step_start.elapsed().as_millis() as u64,
                                memo_hit: false,
                                side_effecting: false,
                            },
                        );
                        return Err(StepAbort::Operational(err));
                    }
                    step_outputs.insert(step.id.clone(), BTreeMap::new());
                    executed_steps.insert(step.id.clone());
                    let rec = PersistedStepRecord {
                        id: step.id.clone(),
                        kind: "assert".into(),
                        op_name: None,
                        status: StepRecordStatus::Completed,
                        input_sha256: None,
                        outputs: BTreeMap::new(),
                        items: None,
                        duration_ms: step_start.elapsed().as_millis() as u64,
                        memo_hit: false,
                        side_effecting: false,
                    };
                    upsert_step_record(ctx.state, rec);
                }
            }
            StepKind::Op { op, .. } => {
                let (eval_inputs_list, iter_count) =
                    evaluate_op_step_inputs(step, &env).map_err(StepAbort::Operational)?;
                let input_sha256 = compute_json_sha256(&(op, &eval_inputs_list))
                    .map_err(StepAbort::Operational)?;
                let side_effecting = is_side_effecting_op(op);

                // Persist InProgress marker before starting operation so crashes can distinguish
                // Crash Window #1 (before side effect) vs Crash Window #2/#3 (mid/after staging).
                upsert_step_record(
                    ctx.state,
                    PersistedStepRecord {
                        id: step.id.clone(),
                        kind: "op".into(),
                        op_name: Some(op.clone()),
                        status: StepRecordStatus::InProgress,
                        input_sha256: Some(input_sha256.clone()),
                        outputs: BTreeMap::new(),
                        items: iter_count,
                        duration_ms: 0,
                        memo_hit: false,
                        side_effecting,
                    },
                );
                save_state_atomic(ctx.run_dir, ctx.state).map_err(StepAbort::Operational)?;

                ctx.hooks
                    .before_op_execute(&step.id, op)
                    .map_err(StepAbort::SimulatedCrash)?;

                let op_result: Result<BTreeMap<String, Value>, SkillError> = if iter_count.is_some()
                {
                    let mut collected = Vec::with_capacity(eval_inputs_list.len());
                    let mut iter_err = None;
                    for eval_in in &eval_inputs_list {
                        ctx.state.total_iterations += 1;
                        if ctx.state.total_iterations > ctx.ir.limits.max_total_iterations {
                            iter_err = Some(SkillError::LimitExceeded(format!(
                                "total loop iterations exceeded limits.max_total_iterations ({})",
                                ctx.ir.limits.max_total_iterations
                            )));
                            break;
                        }
                        let mut op_ctx = OpContext {
                            caps: ctx.caps,
                            staging: ctx.staging,
                            max_output_bytes: ctx.ir.limits.max_output_bytes,
                            output_bytes_used: &mut ctx.state.output_bytes_used,
                            deadline: ctx.deadline,
                        };
                        match execute_op(op, &mut op_ctx, eval_in) {
                            Ok(res) => collected.push(Value::Object(res)),
                            Err(e) => {
                                iter_err = Some(e);
                                break;
                            }
                        }
                    }
                    match iter_err {
                        Some(e) => Err(e),
                        None => {
                            let mut map = BTreeMap::new();
                            map.insert("items".to_string(), Value::List(collected));
                            Ok(map)
                        }
                    }
                } else {
                    let mut op_ctx = OpContext {
                        caps: ctx.caps,
                        staging: ctx.staging,
                        max_output_bytes: ctx.ir.limits.max_output_bytes,
                        output_bytes_used: &mut ctx.state.output_bytes_used,
                        deadline: ctx.deadline,
                    };
                    execute_op(op, &mut op_ctx, &eval_inputs_list[0])
                };

                let step_out_map = match op_result {
                    Ok(m) => m,
                    Err(e) => {
                        upsert_step_record(
                            ctx.state,
                            PersistedStepRecord {
                                id: step.id.clone(),
                                kind: "op".into(),
                                op_name: Some(op.clone()),
                                status: StepRecordStatus::Failed,
                                input_sha256: Some(input_sha256),
                                outputs: BTreeMap::new(),
                                items: iter_count,
                                duration_ms: step_start.elapsed().as_millis() as u64,
                                memo_hit: false,
                                side_effecting,
                            },
                        );
                        return Err(StepAbort::Operational(e));
                    }
                };

                // Crash Window #3 injection point (op succeeded & staged, state.json not yet updated).
                ctx.hooks
                    .after_op_before_state_persist(&step.id)
                    .map_err(StepAbort::SimulatedCrash)?;

                step_outputs.insert(step.id.clone(), step_out_map.clone());
                executed_steps.insert(step.id.clone());

                upsert_step_record(
                    ctx.state,
                    PersistedStepRecord {
                        id: step.id.clone(),
                        kind: "op".into(),
                        op_name: Some(op.clone()),
                        status: StepRecordStatus::Completed,
                        input_sha256: Some(input_sha256),
                        outputs: step_out_map,
                        items: iter_count,
                        duration_ms: step_start.elapsed().as_millis() as u64,
                        memo_hit: false,
                        side_effecting,
                    },
                );
            }
        }

        // Check step-level assertions before committing cursor progression.
        if !step.assertions.is_empty() {
            let post_env = EvalEnv {
                inputs: &resolved_inputs,
                step_outputs: &step_outputs,
                executed_steps: &executed_steps,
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
                if let Some(rec) = ctx.state.step_records.iter_mut().find(|r| r.id == step.id) {
                    rec.status = StepRecordStatus::Failed;
                }
                return Err(StepAbort::Operational(err));
            }
        }

        ctx.state.staged_files = ctx.staging.staged_entries_snapshot(ctx.caps);
        ctx.state.next_step_index = step_idx + 1;
        save_state_atomic(ctx.run_dir, ctx.state).map_err(StepAbort::Operational)?;

        ctx.hooks
            .after_step_persisted(&step.id)
            .map_err(StepAbort::SimulatedCrash)?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn finalize_workflow_tail(
    ir: &WorkflowIr,
    run_dir: &Path,
    state: &mut RunState,
    caps: &CapabilityManager,
    staging: &mut StagingManager,
    run_start: Instant,
    deadline: Instant,
    hooks: &dyn ExecutionHooks,
) -> Result<RunOutcome, SkillError> {
    {
        let mut ctx = DurableExecContext {
            ir,
            run_dir,
            state,
            caps,
            staging,
            deadline,
            hooks,
        };
        match run_durable_steps(&mut ctx) {
            Ok(()) => {}
            Err(StepAbort::PausedAgent(req)) => return Ok(RunOutcome::PausedForAgent(*req)),
            Err(StepAbort::PausedApproval(req)) => return Ok(RunOutcome::PausedForApproval(*req)),
            Err(StepAbort::SimulatedCrash(err)) => {
                // Intentionally leave state + staging untouched so recovery/resume tests can exercise the crash window.
                return Err(err);
            }
            Err(StepAbort::Operational(err)) => {
                if matches!(
                    err,
                    SkillError::StateError(_) | SkillError::FingerprintMismatch(_)
                ) {
                    return Err(err);
                }
                let staged_count = staging.staged_file_count();
                staging.rollback_pre_commit(caps);
                state.status = if staged_count > 0 && staging.is_rolled_back() {
                    RunStatus::RolledBack
                } else {
                    RunStatus::Failed
                };
                state.rolled_back = staging.is_rolled_back();
                state.wal_retained = staging.is_wal_retained();
                state.last_error = Some(ReceiptError::from_skill_error(&err));
                let _ = save_state_atomic(run_dir, state);
                let receipt = build_receipt_from_state(
                    state,
                    Some(ir),
                    "validated",
                    "not_run",
                    Vec::new(),
                    BTreeMap::new(),
                    run_start.elapsed().as_millis() as u64,
                    Some(&err),
                );
                let _ = save_receipt_atomic(run_dir, &receipt);
                return Ok(RunOutcome::Failed {
                    receipt,
                    error: err,
                });
            }
        }
    }

    // Postconditions & Outputs evaluation against staged workspace
    let (step_outputs, executed_steps) =
        rebuild_runtime_from_records(ir, state, &state.inputs, caps, staging);
    let end_res = (|| -> Result<BTreeMap<String, Value>, SkillError> {
        let end_env = EvalEnv {
            inputs: &state.inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps,
            staging: Some(staging),
        };
        eval_contracts(&ir.postconditions, &end_env, "postcondition")?;
        let mut outputs = BTreeMap::new();
        for (k, vs) in &ir.outputs {
            outputs.insert(k.clone(), eval_value_source(vs, &end_env)?);
        }
        Ok(outputs)
    })();

    let outputs = match end_res {
        Ok(o) => o,
        Err(err) => {
            let staged_count = staging.staged_file_count();
            staging.rollback_pre_commit(caps);
            state.status = if staged_count > 0 && staging.is_rolled_back() {
                RunStatus::RolledBack
            } else {
                RunStatus::Failed
            };
            state.rolled_back = staging.is_rolled_back();
            state.wal_retained = staging.is_wal_retained();
            state.last_error = Some(ReceiptError::from_skill_error(&err));
            let _ = save_state_atomic(run_dir, state);
            let receipt = build_receipt_from_state(
                state,
                Some(ir),
                "validated",
                "failed",
                Vec::new(),
                BTreeMap::new(),
                run_start.elapsed().as_millis() as u64,
                Some(&err),
            );
            let _ = save_receipt_atomic(run_dir, &receipt);
            return Ok(RunOutcome::Failed {
                receipt,
                error: err,
            });
        }
    };

    // Persist `Committing` state before touching live destination paths.
    state.status = RunStatus::Committing;
    state.staged_files = staging.staged_entries_snapshot(caps);
    save_state_atomic(run_dir, state)?;

    let staged_count = staging.staged_file_count();
    if let Err(err) = staging.commit_with_hooks(caps, hooks.commit_hooks()) {
        state.status = if staging.is_rolled_back() {
            RunStatus::RolledBack
        } else {
            RunStatus::CommitFailed
        };
        state.rolled_back = staging.is_rolled_back();
        state.wal_retained = staging.is_wal_retained();
        state.last_error = Some(ReceiptError::from_skill_error(&err));
        let _ = save_state_atomic(run_dir, state);
        let receipt = build_receipt_from_state(
            state,
            Some(ir),
            "validated",
            "validated",
            Vec::new(),
            BTreeMap::new(),
            run_start.elapsed().as_millis() as u64,
            Some(&err),
        );
        let _ = save_receipt_atomic(run_dir, &receipt);
        return Ok(RunOutcome::Failed {
            receipt,
            error: err,
        });
    }

    // Crash Window #5/#6 injection point (WAL commit succeeded on disk, state.json still says `Committing`).
    hooks.after_commit_before_state_persist()?;

    let files_written = staging.files_written().to_vec();
    state.status = RunStatus::Completed;
    state.committed = staged_count > 0;
    state.rolled_back = false;
    state.wal_retained = false;
    state.last_error = None;
    save_state_atomic(run_dir, state)?;

    let receipt = build_receipt_from_state(
        state,
        Some(ir),
        "validated",
        "validated",
        files_written,
        outputs,
        run_start.elapsed().as_millis() as u64,
        None,
    );
    save_receipt_atomic(run_dir, &receipt)?;
    Ok(RunOutcome::Completed(receipt))
}

/// Starts a fresh durable workflow execution (supporting pause at `agent`/`approval` steps).
pub fn run_package(pkg: &SkillPackage, opts: &RunOptions) -> Result<RunOutcome, SkillError> {
    run_package_with_hooks(pkg, opts, &NoopExecutionHooks)
}

/// Internal entry point for M4 fault-injection tests.
pub fn run_package_with_hooks(
    pkg: &SkillPackage,
    opts: &RunOptions,
    hooks: &dyn ExecutionHooks,
) -> Result<RunOutcome, SkillError> {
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
    let canonical_skill_dir = strip_win_verbatim(
        &std::fs::canonicalize(&pkg.root)
            .map_err(|e| SkillError::PackageLoad(format!("invalid skill directory: {e}")))?,
    );
    let resolved_inputs = resolve_runtime_inputs(ir, &opts.inputs, &canonical_cwd)?;
    let caps = CapabilityManager::authorize(
        &ir.capabilities,
        &resolved_inputs,
        &opts.policy,
        &canonical_cwd,
    )?;

    let run_id = generate_run_id();
    let state_root = resolve_state_root_path(opts.state_dir.as_deref(), &canonical_cwd);
    let run_dir = ensure_run_dir(&state_root, &run_id)?;
    let _lock = RunLockGuard::acquire(&run_dir, &run_id, "run")?;

    let now = epoch_now_sec();
    let read_roots = caps.granted_read_roots();
    let write_roots = caps.granted_write_roots();
    let inputs_sha256 = compute_json_sha256(&resolved_inputs)?;
    let config_fingerprint = compute_config_fingerprint(
        ir,
        &canonical_cwd,
        &read_roots,
        &write_roots,
        &inputs_sha256,
    )?;

    let mut state = RunState {
        schema: STATE_SCHEMA_V1.to_string(),
        run_id: run_id.clone(),
        skill_dir: canonical_skill_dir.to_string_lossy().replace('\\', "/"),
        skill_name: pkg.metadata.name.clone(),
        skill_kind: pkg.kind,
        workflow_version: ir.version.clone(),
        skill_fingerprint: pkg.fingerprint.clone(),
        canonical_cwd: canonical_cwd.to_string_lossy().replace('\\', "/"),
        allowed_read_roots: read_roots,
        allowed_write_roots: write_roots,
        inputs: resolved_inputs,
        inputs_sha256,
        config_fingerprint,
        status: RunStatus::Running,
        next_step_index: 0,
        step_records: Vec::new(),
        staged_files: Vec::new(),
        pending_handoff: None,
        agent_handoffs: Vec::new(),
        executed_step_defs: 0,
        total_iterations: 0,
        output_bytes_used: 0,
        created_at_epoch_sec: now,
        updated_at_epoch_sec: now,
        paused_at_epoch_sec: None,
        last_error: None,
        wal_retained: false,
        committed: false,
        rolled_back: false,
    };
    save_state_atomic(&run_dir, &mut state)?;

    let run_start = Instant::now();
    let deadline = run_start + Duration::from_secs(ir.limits.exec_timeout_sec);
    let mut staging = StagingManager::new(run_id);

    // Preconditions
    let pre_res = {
        let empty_out = BTreeMap::new();
        let empty_exec = BTreeSet::new();
        let pre_env = EvalEnv {
            inputs: &state.inputs,
            step_outputs: &empty_out,
            executed_steps: &empty_exec,
            loop_item: None,
            loop_index: None,
            caps: &caps,
            staging: Some(&staging),
        };
        eval_contracts(&ir.preconditions, &pre_env, "precondition")
    };
    if let Err(err) = pre_res {
        state.status = RunStatus::Failed;
        state.last_error = Some(ReceiptError::from_skill_error(&err));
        let _ = save_state_atomic(&run_dir, &mut state);
        let receipt = build_receipt_from_state(
            &state,
            Some(ir),
            "failed",
            "not_run",
            Vec::new(),
            BTreeMap::new(),
            run_start.elapsed().as_millis() as u64,
            Some(&err),
        );
        let _ = save_receipt_atomic(&run_dir, &receipt);
        return Ok(RunOutcome::Failed {
            receipt,
            error: err,
        });
    }

    finalize_workflow_tail(
        ir,
        &run_dir,
        &mut state,
        &caps,
        &mut staging,
        run_start,
        deadline,
        hooks,
    )
}

/// Resumes an interrupted or paused (`WaitingForAgent` / `WaitingForApproval` / `Running` / `Committing`) run.
pub fn resume_run(opts: &ResumeOptions) -> Result<RunOutcome, SkillError> {
    resume_run_with_hooks(opts, &NoopExecutionHooks)
}

/// Internal resume entry point supporting fault injection and execution hooks for M4 tests.
pub fn resume_run_with_hooks(
    opts: &ResumeOptions,
    hooks: &dyn ExecutionHooks,
) -> Result<RunOutcome, SkillError> {
    let (run_dir, _pre_lock_state) = load_and_validate_state(&opts.state_dir, &opts.run_id)?;
    let _lock = RunLockGuard::acquire(&run_dir, &opts.run_id, "resume")?;
    // Re-load authoritative state strictly inside the lock to prevent TOCTOU races.
    let (_run_dir, mut state) = load_and_validate_state(&opts.state_dir, &opts.run_id)?;

    if state.status.is_terminal() {
        return Err(SkillError::StateError(format!(
            "cannot resume run {:?} in terminal status {:?}",
            state.run_id,
            state.status.as_str()
        )));
    }

    // Re-verify canonical directories and optional caller expectations before reloading skill/capabilities.
    let canonical_cwd =
        canonicalize_existing_dir(Path::new(&state.canonical_cwd), "canonical_cwd")?;
    if canonical_cwd.to_string_lossy().replace('\\', "/") != state.canonical_cwd {
        return Err(SkillError::FingerprintMismatch(format!(
            "working directory {:?} changed canonical location",
            state.canonical_cwd
        )));
    }
    if let Some(ref exp_cwd) = opts.expected_cwd {
        let exp_canon = canonicalize_existing_dir(exp_cwd, "expected_cwd")?;
        if exp_canon != canonical_cwd {
            return Err(SkillError::FingerprintMismatch(
                "caller working directory differs from original execution".into(),
            ));
        }
    }

    let skill_dir = canonicalize_existing_dir(Path::new(&state.skill_dir), "skill_dir")?;
    if skill_dir.to_string_lossy().replace('\\', "/") != state.skill_dir {
        return Err(SkillError::FingerprintMismatch(format!(
            "skill directory {:?} changed canonical location",
            state.skill_dir
        )));
    }
    let pkg = load_skill_package(&skill_dir)?;
    if pkg.fingerprint != state.skill_fingerprint {
        return Err(SkillError::FingerprintMismatch(format!(
            "skill fingerprint mismatch on resume (expected {}, found {})",
            state.skill_fingerprint, pkg.fingerprint
        )));
    }
    let ir = pkg
        .workflow
        .as_ref()
        .ok_or_else(|| SkillError::StateError("reloaded skill has no workflow IR".into()))?;

    let mut read_roots = Vec::with_capacity(state.allowed_read_roots.len());
    let mut read_root_strs = Vec::with_capacity(state.allowed_read_roots.len());
    for r in &state.allowed_read_roots {
        let p = canonicalize_existing_dir(Path::new(r), "allowed_read root")?;
        let norm = p.to_string_lossy().replace('\\', "/");
        if &norm != r {
            return Err(SkillError::FingerprintMismatch(format!(
                "read root {r:?} changed canonical target"
            )));
        }
        read_root_strs.push(norm);
        read_roots.push(p);
    }

    let mut write_roots = Vec::with_capacity(state.allowed_write_roots.len());
    let mut write_root_strs = Vec::with_capacity(state.allowed_write_roots.len());
    for w in &state.allowed_write_roots {
        let p = canonicalize_existing_dir(Path::new(w), "allowed_write root")?;
        let norm = p.to_string_lossy().replace('\\', "/");
        if &norm != w {
            return Err(SkillError::FingerprintMismatch(format!(
                "write root {w:?} changed canonical target"
            )));
        }
        write_root_strs.push(norm);
        write_roots.push(p);
    }

    if let Some(ref exp_policy) = opts.expected_policy {
        let mut exp_read = Vec::with_capacity(exp_policy.allowed_read.len());
        for p in &exp_policy.allowed_read {
            exp_read.push(
                canonicalize_existing_dir(p, "expected allow-read")?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
        let mut exp_write = Vec::with_capacity(exp_policy.allowed_write.len());
        for p in &exp_policy.allowed_write {
            exp_write.push(
                canonicalize_existing_dir(p, "expected allow-write")?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
        if exp_read != read_root_strs || exp_write != write_root_strs {
            return Err(SkillError::FingerprintMismatch(
                "host capability grants differ from persisted execution state".into(),
            ));
        }
    }

    if let Some(ref exp_inputs) = opts.expected_inputs {
        let resolved_exp = resolve_runtime_inputs(ir, exp_inputs, &canonical_cwd)?;
        let exp_hash = compute_json_sha256(&resolved_exp)?;
        if exp_hash != state.inputs_sha256 {
            return Err(SkillError::FingerprintMismatch(
                "supplied inputs differ from persisted execution inputs".into(),
            ));
        }
    }

    let normalized_inputs = resolve_runtime_inputs(ir, &state.inputs, &canonical_cwd)?;
    let cur_config_fp = compute_config_fingerprint(
        ir,
        &canonical_cwd,
        &read_root_strs,
        &write_root_strs,
        &state.inputs_sha256,
    )?;
    if cur_config_fp != state.config_fingerprint {
        return Err(SkillError::FingerprintMismatch(
            "workflow or environment configuration changed since run started".into(),
        ));
    }

    state.inputs = normalized_inputs;
    let caps = CapabilityManager::authorize(
        &ir.capabilities,
        &state.inputs,
        &HostPolicy {
            allowed_read: read_roots,
            allowed_write: write_roots,
        },
        &canonical_cwd,
    )?;

    let run_start = Instant::now();
    let deadline = run_start + Duration::from_secs(ir.limits.exec_timeout_sec);

    // Handle crash recovery during `Committing` phase cleanly using run-scoped WAL reconciliation.
    if state.status == RunStatus::Committing {
        return reconcile_committing_on_resume(
            ir,
            &run_dir,
            &mut state,
            &caps,
            run_start.elapsed().as_millis() as u64,
        );
    }

    // Restore and cryptographically verify staged artifacts before continuing execution.
    let mut staging =
        StagingManager::restore_from_state(state.run_id.clone(), &caps, &state.staged_files)?;

    match state.status {
        RunStatus::WaitingForAgent => {
            if let Some(paused_at) = state.paused_at_epoch_sec {
                if epoch_now_sec().saturating_sub(paused_at) > ir.limits.handoff_timeout_sec {
                    return Err(SkillError::StateError(format!(
                        "handoff wait exceeded limits.handoff_timeout_sec ({}s)",
                        ir.limits.handoff_timeout_sec
                    )));
                }
            }
            let Some(PendingHandoff::Agent(req)) = state.pending_handoff.clone() else {
                return Err(SkillError::StateError(
                    "paused agent run missing PendingHandoff::Agent".into(),
                ));
            };
            let Some(ref raw_resp) = opts.response else {
                return Err(SkillError::Usage(format!(
                    "run {:?} is waiting for agent step {:?}; pass --response <file|->",
                    state.run_id, req.step_id
                )));
            };
            let validated_out = validate_handoff_response(
                raw_resp,
                &state.run_id,
                &req.step_id,
                &req.output_schema,
                &canonical_cwd,
            )?;

            state.agent_handoffs.push(AgentClaimedEntry {
                step_id: req.step_id.clone(),
                kind: "agent".into(),
                agent_metadata: raw_resp.agent_metadata.clone(),
                output: validated_out.clone(),
            });
            upsert_step_record(
                &mut state,
                PersistedStepRecord {
                    id: req.step_id.clone(),
                    kind: "agent".into(),
                    op_name: None,
                    status: StepRecordStatus::Completed,
                    input_sha256: None,
                    outputs: validated_out,
                    items: None,
                    duration_ms: 0,
                    memo_hit: false,
                    side_effecting: false,
                },
            );
            state.pending_handoff = None;
            state.paused_at_epoch_sec = None;
            state.status = RunStatus::Running;
            state.next_step_index += 1;
            remove_pending_handoff(&run_dir);
            save_state_atomic(&run_dir, &mut state)?;

            // Check step assertions attached to the resumed agent step before moving forward.
            if let Some(step_def) = ir.steps.iter().find(|s| s.id == req.step_id) {
                if !step_def.assertions.is_empty() {
                    let (step_outputs, executed_steps) =
                        rebuild_runtime_from_records(ir, &state, &state.inputs, &caps, &staging);
                    let post_env = EvalEnv {
                        inputs: &state.inputs,
                        step_outputs: &step_outputs,
                        executed_steps: &executed_steps,
                        loop_item: None,
                        loop_index: None,
                        caps: &caps,
                        staging: Some(&staging),
                    };
                    if let Err(err) = eval_contracts(
                        &step_def.assertions,
                        &post_env,
                        &format!("step {:?} assertion", step_def.id),
                    ) {
                        staging.rollback_pre_commit(&caps);
                        state.status = RunStatus::RolledBack;
                        state.rolled_back = true;
                        state.last_error = Some(ReceiptError::from_skill_error(&err));
                        let _ = save_state_atomic(&run_dir, &mut state);
                        let receipt = build_receipt_from_state(
                            &state,
                            Some(ir),
                            "validated",
                            "not_run",
                            Vec::new(),
                            BTreeMap::new(),
                            run_start.elapsed().as_millis() as u64,
                            Some(&err),
                        );
                        let _ = save_receipt_atomic(&run_dir, &receipt);
                        return Ok(RunOutcome::Failed {
                            receipt,
                            error: err,
                        });
                    }
                }
            }
        }
        RunStatus::WaitingForApproval => {
            if let Some(paused_at) = state.paused_at_epoch_sec {
                if epoch_now_sec().saturating_sub(paused_at) > ir.limits.handoff_timeout_sec {
                    return Err(SkillError::StateError(format!(
                        "approval wait exceeded limits.handoff_timeout_sec ({}s)",
                        ir.limits.handoff_timeout_sec
                    )));
                }
            }
            let Some(PendingHandoff::Approval(req)) = state.pending_handoff.clone() else {
                return Err(SkillError::StateError(
                    "paused approval run missing PendingHandoff::Approval".into(),
                ));
            };
            let Some(ref raw_resp) = opts.response else {
                return Err(SkillError::Usage(format!(
                    "run {:?} is waiting for approval step {:?}; explicit --response is required",
                    state.run_id, req.step_id
                )));
            };
            let validated_out = validate_handoff_response(
                raw_resp,
                &state.run_id,
                &req.step_id,
                &approval_output_schema(),
                &canonical_cwd,
            )?;
            let approved = matches!(validated_out.get("approved"), Some(Value::Boolean(true)));

            state.agent_handoffs.push(AgentClaimedEntry {
                step_id: req.step_id.clone(),
                kind: "approval".into(),
                agent_metadata: raw_resp.agent_metadata.clone(),
                output: validated_out.clone(),
            });

            if !approved {
                staging.rollback_pre_commit(&caps);
                upsert_step_record(
                    &mut state,
                    PersistedStepRecord {
                        id: req.step_id.clone(),
                        kind: "approval".into(),
                        op_name: None,
                        status: StepRecordStatus::Failed,
                        input_sha256: None,
                        outputs: validated_out,
                        items: None,
                        duration_ms: 0,
                        memo_hit: false,
                        side_effecting: false,
                    },
                );
                let err = SkillError::ApprovalRejected(format!(
                    "approval step {:?} was denied (approved: false)",
                    req.step_id
                ));
                state.status = RunStatus::RolledBack;
                state.pending_handoff = None;
                state.paused_at_epoch_sec = None;
                state.rolled_back = true;
                state.last_error = Some(ReceiptError::from_skill_error(&err));
                remove_pending_handoff(&run_dir);
                save_state_atomic(&run_dir, &mut state)?;
                let receipt = build_receipt_from_state(
                    &state,
                    Some(ir),
                    "validated",
                    "not_run",
                    Vec::new(),
                    BTreeMap::new(),
                    run_start.elapsed().as_millis() as u64,
                    Some(&err),
                );
                save_receipt_atomic(&run_dir, &receipt)?;
                return Ok(RunOutcome::Failed {
                    receipt,
                    error: err,
                });
            }

            upsert_step_record(
                &mut state,
                PersistedStepRecord {
                    id: req.step_id.clone(),
                    kind: "approval".into(),
                    op_name: None,
                    status: StepRecordStatus::Completed,
                    input_sha256: None,
                    outputs: validated_out,
                    items: None,
                    duration_ms: 0,
                    memo_hit: false,
                    side_effecting: false,
                },
            );
            state.pending_handoff = None;
            state.paused_at_epoch_sec = None;
            state.status = RunStatus::Running;
            state.next_step_index += 1;
            remove_pending_handoff(&run_dir);
            save_state_atomic(&run_dir, &mut state)?;
        }
        RunStatus::Running => {
            if opts.response.is_some() {
                return Err(SkillError::Usage(format!(
                    "run {:?} is not paused at a handoff step; omit --response to resume",
                    state.run_id
                )));
            }
        }
        _ => unreachable!("handled above"),
    }

    finalize_workflow_tail(
        ir,
        &run_dir,
        &mut state,
        &caps,
        &mut staging,
        run_start,
        deadline,
        hooks,
    )
}

fn reconcile_committing_on_resume(
    ir: &WorkflowIr,
    run_dir: &Path,
    state: &mut RunState,
    caps: &CapabilityManager,
    duration_ms: u64,
) -> Result<RunOutcome, SkillError> {
    let mut outcomes = Vec::new();
    for idx in 0..caps.write_grant_count() {
        if let Some(grant_dir) = caps.write_grant_dir(idx) {
            outcomes.push(recover_single_run_transaction(grant_dir, &state.run_id)?);
        }
    }

    if let Some(failure_msg) = outcomes.iter().find_map(|o| match o {
        SingleRunRecoveryOutcome::RollbackFailed(m) | SingleRunRecoveryOutcome::CorruptWal(m) => {
            Some(m.clone())
        }
        _ => None,
    }) {
        let err = SkillError::CommitFailed(format!(
            "crash recovery encountered unresolved WAL error: {failure_msg}"
        ));
        state.status = RunStatus::CommitFailed;
        state.wal_retained = true;
        state.last_error = Some(ReceiptError::from_skill_error(&err));
        save_state_atomic(run_dir, state)?;
        let receipt = build_receipt_from_state(
            state,
            Some(ir),
            "validated",
            "validated",
            Vec::new(),
            BTreeMap::new(),
            duration_ms,
            Some(&err),
        );
        save_receipt_atomic(run_dir, &receipt)?;
        return Ok(RunOutcome::Failed {
            receipt,
            error: err,
        });
    }

    let had_committed_wal = outcomes
        .iter()
        .any(|o| matches!(o, SingleRunRecoveryOutcome::AlreadyCommittedCleaned));
    let any_rolled_back = outcomes.iter().any(|o| {
        matches!(
            o,
            SingleRunRecoveryOutcome::RolledBack | SingleRunRecoveryOutcome::PreWalCleaned
        )
    });

    let all_destinations_on_disk =
        StagingManager::verify_committed_destinations_on_disk(caps, &state.staged_files)?;

    if (had_committed_wal && !any_rolled_back) || (!any_rolled_back && all_destinations_on_disk) {
        let (step_outputs, executed_steps) = rebuild_runtime_from_records(
            ir,
            state,
            &state.inputs,
            caps,
            &StagingManager::new(state.run_id.clone()),
        );
        let env = EvalEnv {
            inputs: &state.inputs,
            step_outputs: &step_outputs,
            executed_steps: &executed_steps,
            loop_item: None,
            loop_index: None,
            caps,
            staging: None,
        };
        let mut outputs = BTreeMap::new();
        for (k, vs) in &ir.outputs {
            outputs.insert(k.clone(), eval_value_source(vs, &env)?);
        }

        let files_written: Vec<FileRecord> = state
            .staged_files
            .iter()
            .map(|f| FileRecord {
                path: f.logical_path.clone(),
                bytes: f.bytes,
                sha256: f.sha256.clone(),
            })
            .collect();
        state.status = RunStatus::Completed;
        state.committed = !files_written.is_empty();
        state.rolled_back = false;
        state.wal_retained = false;
        state.last_error = None;
        save_state_atomic(run_dir, state)?;

        let receipt = build_receipt_from_state(
            state,
            Some(ir),
            "validated",
            "validated",
            files_written,
            outputs,
            duration_ms,
            None,
        );
        save_receipt_atomic(run_dir, &receipt)?;
        return Ok(RunOutcome::Completed(receipt));
    }

    let err = SkillError::CommitRolledBack(
        "interrupted commit rolled back safely during recovery".into(),
    );
    state.status = RunStatus::RolledBack;
    state.rolled_back = true;
    state.wal_retained = false;
    state.last_error = Some(ReceiptError::from_skill_error(&err));
    save_state_atomic(run_dir, state)?;
    let receipt = build_receipt_from_state(
        state,
        Some(ir),
        "validated",
        "validated",
        Vec::new(),
        BTreeMap::new(),
        duration_ms,
        Some(&err),
    );
    save_receipt_atomic(run_dir, &receipt)?;
    Ok(RunOutcome::Failed {
        receipt,
        error: err,
    })
}

/// Safely cancels a paused or interrupted execution, rolling back staged/WAL state for ONLY `run_id`.
pub fn cancel_run(state_root: &Path, run_id: &str) -> Result<ExecutionReceipt, SkillError> {
    let (run_dir, _pre) = load_and_validate_state(state_root, run_id)?;
    let _lock = RunLockGuard::acquire(&run_dir, run_id, "cancel")?;
    let (_run_dir, mut state) = load_and_validate_state(state_root, run_id)?;

    if state.status == RunStatus::Completed {
        return Err(SkillError::StateError(format!(
            "cannot cancel run {run_id:?}: execution already completed"
        )));
    }
    if state.status == RunStatus::Cancelled {
        let receipt = build_receipt_from_state(
            &state,
            None,
            "not_run",
            "not_run",
            Vec::new(),
            BTreeMap::new(),
            0,
            None,
        );
        return Ok(receipt);
    }

    let mut outcomes = Vec::new();
    for w in &state.allowed_write_roots {
        let canon = canonicalize_existing_dir(Path::new(w), "allowed_write root")?;
        if canon.to_string_lossy().replace('\\', "/") != *w {
            return Err(SkillError::FingerprintMismatch(format!(
                "write root {w:?} changed canonical target"
            )));
        }
        let dir = Dir::open_ambient_dir(&canon, ambient_authority()).map_err(|e| {
            SkillError::CapabilityDenied(format!("cannot open write root {w:?}: {e}"))
        })?;
        outcomes.push(recover_single_run_transaction(&dir, run_id)?);
    }

    if outcomes
        .iter()
        .any(|o| matches!(o, SingleRunRecoveryOutcome::AlreadyCommittedCleaned))
    {
        state.status = RunStatus::Completed;
        state.committed = !state.staged_files.is_empty();
        let _ = save_state_atomic(&run_dir, &mut state);
        return Err(SkillError::StateError(format!(
            "cannot cancel run {run_id:?}: WAL commit had already completed"
        )));
    }

    if let Some(failure_msg) = outcomes.iter().find_map(|o| match o {
        SingleRunRecoveryOutcome::RollbackFailed(m) | SingleRunRecoveryOutcome::CorruptWal(m) => {
            Some(m.clone())
        }
        _ => None,
    }) {
        let err = SkillError::CommitFailed(format!(
            "cannot mark run {run_id:?} cancelled while filesystem state remains unresolved: {failure_msg}"
        ));
        state.status = RunStatus::CommitFailed;
        state.wal_retained = true;
        state.last_error = Some(ReceiptError::from_skill_error(&err));
        save_state_atomic(&run_dir, &mut state)?;
        let receipt = build_receipt_from_state(
            &state,
            None,
            "not_run",
            "not_run",
            Vec::new(),
            BTreeMap::new(),
            0,
            Some(&err),
        );
        let _ = save_receipt_atomic(&run_dir, &receipt);
        return Err(err);
    }

    remove_pending_handoff(&run_dir);
    state.status = RunStatus::Cancelled;
    state.pending_handoff = None;
    state.paused_at_epoch_sec = None;
    state.rolled_back = !state.staged_files.is_empty() || !outcomes.is_empty();
    state.wal_retained = false;
    save_state_atomic(&run_dir, &mut state)?;

    let receipt = build_receipt_from_state(
        &state,
        None,
        "validated",
        "not_run",
        Vec::new(),
        BTreeMap::new(),
        0,
        None,
    );
    save_receipt_atomic(&run_dir, &receipt)?;
    Ok(receipt)
}

/// Backward-compatible M2/M3 single-shot runner returning `(ExecutionReceipt, Option<SkillError>)`.
pub fn run_with_receipt(
    pkg: &SkillPackage,
    opts: &RunOptions,
) -> Result<(ExecutionReceipt, Option<SkillError>), SkillError> {
    match run_package(pkg, opts)? {
        RunOutcome::Completed(r) => Ok((r, None)),
        RunOutcome::Failed { receipt, error } => Ok((receipt, Some(error))),
        RunOutcome::PausedForAgent(req) => Err(SkillError::UnsupportedInMilestone(format!(
            "agent step {:?} paused (use run_package or CLI `run`)",
            req.step_id
        ))),
        RunOutcome::PausedForApproval(req) => Err(SkillError::UnsupportedInMilestone(format!(
            "approval step {:?} paused (use run_package or CLI `run`)",
            req.step_id
        ))),
        RunOutcome::Cancelled(r) => Ok((r, None)),
    }
}

/// Backward-compatible M2/M3 entry point returning `Ok(ExecutionReceipt)` on completion.
pub fn execute_package(
    pkg: &SkillPackage,
    opts: &RunOptions,
) -> Result<ExecutionReceipt, SkillError> {
    let (receipt, err) = run_with_receipt(pkg, opts)?;
    match err {
        None => Ok(receipt),
        Some(e) => Err(e),
    }
}

struct CommitHooksAdapter<'a>(&'a dyn CommitHooks);
impl<'a> ExecutionHooks for CommitHooksAdapter<'a> {
    fn commit_hooks(&self) -> &dyn CommitHooks {
        self.0
    }
}

/// Backward-compatible M3 commit hook test entry point.
pub fn execute_package_with_hooks(
    pkg: &SkillPackage,
    opts: &RunOptions,
    hooks: &dyn CommitHooks,
) -> Result<ExecutionReceipt, SkillError> {
    match run_package_with_hooks(pkg, opts, &CommitHooksAdapter(hooks))? {
        RunOutcome::Completed(r) => Ok(r),
        RunOutcome::Failed { error, .. } => Err(error),
        RunOutcome::PausedForAgent(req) => Err(SkillError::UnsupportedInMilestone(format!(
            "agent step {:?} paused",
            req.step_id
        ))),
        RunOutcome::PausedForApproval(req) => Err(SkillError::UnsupportedInMilestone(format!(
            "approval step {:?} paused",
            req.step_id
        ))),
        RunOutcome::Cancelled(r) => Ok(r),
    }
}
