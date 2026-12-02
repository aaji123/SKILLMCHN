use crate::error::SkillError;
use crate::expr::{
    collect_expr_step_refs, collect_value_source_step_refs, parse_expr, parse_value_source,
    typecheck_expr, typecheck_value_source, DataRef, Expr, TypeEnv, ValueSource,
};
use crate::manifest::{RawStep, RawWorkflowManifest};
use crate::ops_schema::{lookup_op, validate_glob_pattern};
use crate::types::{value_matches_type, FieldSchema, Type, Value};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub const WORKFLOW_SCHEMA_V1: &str = "skillmchn/v1";

#[derive(Clone, Debug, Serialize)]
pub struct InputSpec {
    #[serde(rename = "type")]
    pub ty: Type,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_values: Option<Vec<Value>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CapabilityRequest {
    pub fs_read: Vec<ValueSource>,
    pub fs_write: Vec<ValueSource>,
    pub overwrite: bool,
    pub network: bool,
    pub shell: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ExecutionLimits {
    pub max_steps: usize,
    pub max_items: usize,
    pub max_total_iterations: usize,
    pub exec_timeout_sec: u64,
    pub handoff_timeout_sec: u64,
    pub max_output_bytes: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContractRule {
    pub condition: Expr,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ForEachSpec {
    pub list: ValueSource,
    pub max_items: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepKind {
    Op {
        op: String,
        inputs: BTreeMap<String, ValueSource>,
    },
    Assert {
        condition: Expr,
        message: String,
    },
    Agent {
        task: String,
        inputs: BTreeMap<String, ValueSource>,
        output_schema: BTreeMap<String, FieldSchema>,
    },
    Approval {
        prompt: String,
        summary_inputs: BTreeMap<String, ValueSource>,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<Expr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub for_each: Option<ForEachSpec>,
    #[serde(flatten)]
    pub kind: StepKind,
    pub assertions: Vec<ContractRule>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkflowIr {
    pub schema: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub inputs: BTreeMap<String, InputSpec>,
    pub outputs: BTreeMap<String, ValueSource>,
    pub capabilities: CapabilityRequest,
    pub limits: ExecutionLimits,
    pub preconditions: Vec<ContractRule>,
    pub steps: Vec<Step>,
    pub postconditions: Vec<ContractRule>,
}

impl WorkflowIr {
    pub fn is_hybrid(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s.kind, StepKind::Agent { .. } | StepKind::Approval { .. }))
    }
}

fn is_valid_step_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn json_to_number(v: &serde_json::Value) -> Result<f64, SkillError> {
    v.as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| SkillError::TypeCheck(format!("expected finite numeric bound, got {v}")))
}

fn guaranteed_ran_steps(when_expr: &Option<Expr>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(expr) = when_expr {
        collect_conjunctive_step_ran(expr, &mut out);
    }
    out
}

fn collect_conjunctive_step_ran(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::StepRan(id) => {
            out.insert(id.clone());
        }
        Expr::And(items) => {
            for item in items {
                collect_conjunctive_step_ran(item, out);
            }
        }
        _ => {}
    }
}

fn check_when_flow_safety(
    refs: &BTreeSet<String>,
    conditional_steps: &BTreeSet<String>,
    guarded: &BTreeSet<String>,
    context: &str,
) -> Result<(), SkillError> {
    for r in refs {
        if conditional_steps.contains(r) && !guarded.contains(r) {
            return Err(SkillError::Validation(format!(
                "{context} references output of 'when'-guarded step {r:?} without requiring {{ step_ran: {r:?} }} in its 'when' guard"
            )));
        }
    }
    Ok(())
}

fn parse_capability_paths(
    raw: &[serde_json::Value],
    input_types: &BTreeMap<String, Type>,
) -> Result<Vec<ValueSource>, SkillError> {
    let empty_steps = BTreeMap::new();
    let env = TypeEnv {
        inputs: input_types,
        step_outputs: &empty_steps,
        loop_item: None,
    };
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        let vs = parse_value_source(entry)?;
        let mut step_refs = BTreeSet::new();
        collect_value_source_step_refs(&vs, &mut step_refs);
        if !step_refs.is_empty() {
            return Err(SkillError::Validation(
                "capability paths may reference only literals, path_join, and input.<name> (step outputs are forbidden)".into(),
            ));
        }
        let ty = typecheck_value_source(&vs, None, &env)?;
        if !matches!(ty, Type::Path | Type::String) {
            return Err(SkillError::TypeCheck(format!(
                "capability path expression must produce path or string, got {ty:?}"
            )));
        }
        out.push(vs);
    }
    Ok(out)
}

fn lower_step_kind(raw: &RawStep) -> Result<StepKind, SkillError> {
    let present = usize::from(raw.op.is_some())
        + usize::from(raw.assert.is_some())
        + usize::from(raw.agent.is_some())
        + usize::from(raw.approval.is_some());
    if present != 1 {
        return Err(SkillError::Validation(format!(
            "step {:?} must specify exactly one of 'op', 'assert', 'agent', or 'approval'",
            raw.id
        )));
    }
    if !raw.inputs.is_empty() && raw.op.is_none() {
        return Err(SkillError::Validation(format!(
            "step {:?} has top-level 'inputs', which is only valid on 'op' steps",
            raw.id
        )));
    }

    if let Some(op_name) = &raw.op {
        let mut parsed_inputs = BTreeMap::new();
        for (k, v) in &raw.inputs {
            parsed_inputs.insert(k.clone(), parse_value_source(v)?);
        }
        return Ok(StepKind::Op {
            op: op_name.clone(),
            inputs: parsed_inputs,
        });
    }
    if let Some(assert_rule) = &raw.assert {
        return Ok(StepKind::Assert {
            condition: parse_expr(&assert_rule.condition)?,
            message: assert_rule.message.clone(),
        });
    }
    if let Some(agent) = &raw.agent {
        if agent.task.trim().is_empty() {
            return Err(SkillError::Validation(format!(
                "agent step {:?} task cannot be empty",
                raw.id
            )));
        }
        if agent.output_schema.is_empty() {
            return Err(SkillError::Validation(format!(
                "agent step {:?} must declare a non-empty output_schema",
                raw.id
            )));
        }
        let mut parsed_inputs = BTreeMap::new();
        for (k, v) in &agent.inputs {
            parsed_inputs.insert(k.clone(), parse_value_source(v)?);
        }
        let mut schema = BTreeMap::new();
        for (k, f) in &agent.output_schema {
            schema.insert(
                k.clone(),
                FieldSchema {
                    ty: Type::parse_str(&f.ty)?,
                    required: f.required,
                },
            );
        }
        return Ok(StepKind::Agent {
            task: agent.task.clone(),
            inputs: parsed_inputs,
            output_schema: schema,
        });
    }
    if let Some(approval) = &raw.approval {
        if approval.prompt.trim().is_empty() {
            return Err(SkillError::Validation(format!(
                "approval step {:?} prompt cannot be empty",
                raw.id
            )));
        }
        let mut parsed_summary = BTreeMap::new();
        for (k, v) in &approval.summary_inputs {
            parsed_summary.insert(k.clone(), parse_value_source(v)?);
        }
        return Ok(StepKind::Approval {
            prompt: approval.prompt.clone(),
            summary_inputs: parsed_summary,
        });
    }
    unreachable!()
}

/// Lowers and statically validates a raw `skillmchn.yaml` manifest into `WorkflowIr`.
pub fn lower_and_validate(raw: RawWorkflowManifest) -> Result<WorkflowIr, SkillError> {
    if raw.schema != WORKFLOW_SCHEMA_V1 {
        return Err(SkillError::Validation(format!(
            "unsupported workflow schema {:?}; expected {:?}",
            raw.schema, WORKFLOW_SCHEMA_V1
        )));
    }
    if raw.workflow.is_empty() {
        return Err(SkillError::Validation(
            "'workflow' must contain at least one step".into(),
        ));
    }
    if raw.capabilities.network {
        return Err(SkillError::CapabilityDenied(
            "network: true is not supported in SKILLMCHN 0.1.0".into(),
        ));
    }
    if raw.capabilities.shell {
        return Err(SkillError::CapabilityDenied(
            "shell: true is forbidden in SKILLMCHN 0.1.0".into(),
        ));
    }
    if raw.capabilities.filesystem.overwrite {
        return Err(SkillError::Validation(
            "capabilities.filesystem.overwrite: true is not supported in SKILLMCHN 0.1.0 (create-only commits enforced; deferred to 0.2.0)".into(),
        ));
    }

    if raw.limits.max_steps == 0
        || raw.limits.max_items == 0
        || raw.limits.max_total_iterations == 0
        || raw.limits.exec_timeout_sec == 0
        || raw.limits.handoff_timeout_sec == 0
        || raw.limits.max_output_bytes == 0
    {
        return Err(SkillError::Validation(
            "all execution limits must be greater than zero".into(),
        ));
    }
    if raw.workflow.len() > raw.limits.max_steps {
        return Err(SkillError::Validation(format!(
            "workflow defines {} steps which exceeds limits.max_steps ({})",
            raw.workflow.len(),
            raw.limits.max_steps
        )));
    }

    let limits = ExecutionLimits {
        max_steps: raw.limits.max_steps,
        max_items: raw.limits.max_items,
        max_total_iterations: raw.limits.max_total_iterations,
        exec_timeout_sec: raw.limits.exec_timeout_sec,
        handoff_timeout_sec: raw.limits.handoff_timeout_sec,
        max_output_bytes: raw.limits.max_output_bytes,
    };

    // Parse and validate inputs
    let mut inputs = BTreeMap::new();
    let mut input_types = BTreeMap::new();
    for (name, spec) in raw.inputs {
        let ty = Type::parse_str(&spec.ty)?;
        let default = match spec.default {
            Some(ref d) => {
                let val = crate::types::json_to_value(d)?;
                value_matches_type(&val, &ty)?;
                Some(val)
            }
            None => None,
        };
        let min = spec.min.as_ref().map(json_to_number).transpose()?;
        let max = spec.max.as_ref().map(json_to_number).transpose()?;
        if (min.is_some() || max.is_some()) && !ty.is_numeric() {
            return Err(SkillError::TypeCheck(format!(
                "input {name:?} specifies min/max bounds on non-numeric type {ty:?}"
            )));
        }
        if let (Some(lo), Some(hi)) = (min, max) {
            if lo > hi {
                return Err(SkillError::Validation(format!(
                    "input {name:?} has min ({lo}) > max ({hi})"
                )));
            }
        }
        let allowed_values = match spec.allowed_values {
            Some(vals) => {
                let mut parsed = Vec::with_capacity(vals.len());
                for v in vals {
                    let val = crate::types::json_to_value(&v)?;
                    value_matches_type(&val, &ty)?;
                    parsed.push(val);
                }
                Some(parsed)
            }
            None => None,
        };
        input_types.insert(name.clone(), ty.clone());
        inputs.insert(
            name,
            InputSpec {
                ty,
                required: spec.required,
                default,
                min,
                max,
                allowed_values,
            },
        );
    }

    let capabilities = CapabilityRequest {
        fs_read: parse_capability_paths(&raw.capabilities.filesystem.read, &input_types)?,
        fs_write: parse_capability_paths(&raw.capabilities.filesystem.write, &input_types)?,
        overwrite: false,
        network: false,
        shell: false,
    };

    // Preconditions
    let empty_steps = BTreeMap::new();
    let pre_env = TypeEnv {
        inputs: &input_types,
        step_outputs: &empty_steps,
        loop_item: None,
    };
    let mut preconditions = Vec::with_capacity(raw.preconditions.len());
    for rule in raw.preconditions {
        let condition = parse_expr(&rule.condition)?;
        let ty = typecheck_expr(&condition, &pre_env)?;
        if !ty.is_assignable_to(&Type::Boolean) {
            return Err(SkillError::TypeCheck(format!(
                "precondition must evaluate to boolean, got {ty:?}"
            )));
        }
        preconditions.push(ContractRule {
            condition,
            message: rule.message,
        });
    }

    // Workflow steps
    let mut steps = Vec::with_capacity(raw.workflow.len());
    let mut step_outputs: BTreeMap<String, BTreeMap<String, FieldSchema>> = BTreeMap::new();
    let mut seen_ids = BTreeSet::new();
    let mut conditional_steps = BTreeSet::new();

    for raw_step in raw.workflow {
        if !is_valid_step_id(&raw_step.id) {
            return Err(SkillError::Validation(format!(
                "invalid step id {:?}; must match [a-z0-9_]+",
                raw_step.id
            )));
        }
        if !seen_ids.insert(raw_step.id.clone()) {
            return Err(SkillError::Validation(format!(
                "duplicate step id {:?}",
                raw_step.id
            )));
        }

        let when = raw_step.when.as_ref().map(parse_expr).transpose()?;
        let guarded = guaranteed_ran_steps(&when);

        if let Some(ref w) = when {
            let env = TypeEnv {
                inputs: &input_types,
                step_outputs: &step_outputs,
                loop_item: None,
            };
            let ty = typecheck_expr(w, &env)?;
            if !ty.is_assignable_to(&Type::Boolean) {
                return Err(SkillError::TypeCheck(format!(
                    "step {:?} 'when' must return boolean, got {ty:?}",
                    raw_step.id
                )));
            }
            let mut refs = BTreeSet::new();
            collect_expr_step_refs(w, &mut refs);
            check_when_flow_safety(
                &refs,
                &conditional_steps,
                &guarded,
                &format!("step {:?} 'when'", raw_step.id),
            )?;
        }

        let kind = lower_step_kind(&raw_step)?;
        if raw_step.for_each.is_some()
            && matches!(kind, StepKind::Agent { .. } | StepKind::Approval { .. })
        {
            return Err(SkillError::Validation(format!(
                "step {:?}: 'for_each' is not permitted on 'agent' or 'approval' steps in 0.1.0",
                raw_step.id
            )));
        }

        // Handle optional for_each
        let (for_each, loop_item_ty) = if let Some(fe) = raw_step.for_each {
            let max_items = fe.max_items.unwrap_or(limits.max_items);
            if max_items == 0 || max_items > limits.max_items {
                return Err(SkillError::Validation(format!(
                    "step {:?} for_each max_items ({max_items}) must be in 1..={}",
                    raw_step.id, limits.max_items
                )));
            }
            let list_vs = parse_value_source(&fe.list)?;
            let mut refs = BTreeSet::new();
            collect_value_source_step_refs(&list_vs, &mut refs);
            check_when_flow_safety(
                &refs,
                &conditional_steps,
                &guarded,
                &format!("step {:?} 'for_each'", raw_step.id),
            )?;
            let env = TypeEnv {
                inputs: &input_types,
                step_outputs: &step_outputs,
                loop_item: None,
            };
            let list_ty = typecheck_value_source(&list_vs, None, &env)?;
            let elem_ty = match list_ty {
                Type::List(inner) => *inner,
                _ => {
                    return Err(SkillError::TypeCheck(format!(
                        "step {:?} for_each 'list' must be list<T>, got {list_ty:?}",
                        raw_step.id
                    )));
                }
            };
            (
                Some(ForEachSpec {
                    list: list_vs,
                    max_items,
                }),
                Some(elem_ty),
            )
        } else {
            (None, None)
        };

        let step_env = TypeEnv {
            inputs: &input_types,
            step_outputs: &step_outputs,
            loop_item: loop_item_ty.clone(),
        };

        // Validate step kind & compute step outputs schema
        let current_outputs: BTreeMap<String, FieldSchema> = match &kind {
            StepKind::Op { op, inputs: op_in } => {
                let sig = lookup_op(op).ok_or_else(|| {
                    SkillError::Validation(format!(
                        "step {:?} calls unknown operation {:?}",
                        raw_step.id, op
                    ))
                })?;

                let mut expected_params: BTreeMap<&str, (&Type, bool)> = BTreeMap::new();
                for p in &sig.inputs {
                    expected_params.insert(p.name, (&p.ty, p.required));
                }

                for (k, vs) in op_in {
                    let (exp_ty, _) = expected_params.get(k.as_str()).ok_or_else(|| {
                        SkillError::Validation(format!(
                            "step {:?}: unknown input {:?} for op {:?}",
                            raw_step.id, k, op
                        ))
                    })?;
                    let mut refs = BTreeSet::new();
                    collect_value_source_step_refs(vs, &mut refs);
                    check_when_flow_safety(
                        &refs,
                        &conditional_steps,
                        &guarded,
                        &format!("step {:?} input {:?}", raw_step.id, k),
                    )?;
                    typecheck_value_source(vs, Some(exp_ty), &step_env)?;
                    if op == "fs.glob" && k == "pattern" {
                        if let ValueSource::Literal(Value::String(pat)) = vs {
                            validate_glob_pattern(pat)?;
                        }
                    }
                }
                for (req_name, (_, required)) in expected_params {
                    if required && !op_in.contains_key(req_name) {
                        return Err(SkillError::Validation(format!(
                            "step {:?}: op {:?} missing required input {:?}",
                            raw_step.id, op, req_name
                        )));
                    }
                }

                if for_each.is_some() {
                    let item_obj = sig.output_object_type();
                    let mut m = BTreeMap::new();
                    m.insert(
                        "items".to_string(),
                        FieldSchema {
                            ty: Type::List(Box::new(item_obj)),
                            required: true,
                        },
                    );
                    m
                } else {
                    sig.outputs
                }
            }
            StepKind::Assert { condition, .. } => {
                let mut refs = BTreeSet::new();
                collect_expr_step_refs(condition, &mut refs);
                check_when_flow_safety(
                    &refs,
                    &conditional_steps,
                    &guarded,
                    &format!("step {:?} 'assert'", raw_step.id),
                )?;
                let ty = typecheck_expr(condition, &step_env)?;
                if !ty.is_assignable_to(&Type::Boolean) {
                    return Err(SkillError::TypeCheck(format!(
                        "assert step {:?} condition must be boolean, got {ty:?}",
                        raw_step.id
                    )));
                }
                BTreeMap::new()
            }
            StepKind::Agent {
                inputs: agent_in,
                output_schema,
                ..
            } => {
                for (k, vs) in agent_in {
                    let mut refs = BTreeSet::new();
                    collect_value_source_step_refs(vs, &mut refs);
                    check_when_flow_safety(
                        &refs,
                        &conditional_steps,
                        &guarded,
                        &format!("agent step {:?} input {:?}", raw_step.id, k),
                    )?;
                    typecheck_value_source(vs, None, &step_env)?;
                }
                output_schema.clone()
            }
            StepKind::Approval { summary_inputs, .. } => {
                for (k, vs) in summary_inputs {
                    let mut refs = BTreeSet::new();
                    collect_value_source_step_refs(vs, &mut refs);
                    check_when_flow_safety(
                        &refs,
                        &conditional_steps,
                        &guarded,
                        &format!("approval step {:?} summary_input {:?}", raw_step.id, k),
                    )?;
                    typecheck_value_source(vs, None, &step_env)?;
                }
                let mut out = BTreeMap::new();
                out.insert(
                    "approved".to_string(),
                    FieldSchema {
                        ty: Type::Boolean,
                        required: true,
                    },
                );
                out.insert(
                    "comment".to_string(),
                    FieldSchema {
                        ty: Type::String,
                        required: false,
                    },
                );
                out
            }
        };

        step_outputs.insert(raw_step.id.clone(), current_outputs);

        // Step-level assertions run after the step completes, so current step outputs are in scope
        let post_step_env = TypeEnv {
            inputs: &input_types,
            step_outputs: &step_outputs,
            loop_item: loop_item_ty,
        };
        let mut assertions = Vec::with_capacity(raw_step.assertions.len());
        for a in raw_step.assertions {
            let condition = parse_expr(&a.condition)?;
            let mut refs = BTreeSet::new();
            collect_expr_step_refs(&condition, &mut refs);
            // Allow referencing the current step inside its own assertions
            refs.remove(&raw_step.id);
            check_when_flow_safety(
                &refs,
                &conditional_steps,
                &guarded,
                &format!("step {:?} assertion", raw_step.id),
            )?;
            let ty = typecheck_expr(&condition, &post_step_env)?;
            if !ty.is_assignable_to(&Type::Boolean) {
                return Err(SkillError::TypeCheck(format!(
                    "step {:?} assertion must be boolean, got {ty:?}",
                    raw_step.id
                )));
            }
            assertions.push(ContractRule {
                condition,
                message: a.message,
            });
        }

        if when.is_some() {
            conditional_steps.insert(raw_step.id.clone());
        }

        steps.push(Step {
            id: raw_step.id,
            when,
            for_each,
            kind,
            assertions,
        });
    }

    // Postconditions & Outputs (unguarded: cannot reference conditional steps)
    let end_env = TypeEnv {
        inputs: &input_types,
        step_outputs: &step_outputs,
        loop_item: None,
    };
    let no_guards = BTreeSet::new();

    let mut postconditions = Vec::with_capacity(raw.postconditions.len());
    for rule in raw.postconditions {
        let condition = parse_expr(&rule.condition)?;
        let mut refs = BTreeSet::new();
        collect_expr_step_refs(&condition, &mut refs);
        check_when_flow_safety(&refs, &conditional_steps, &no_guards, "postcondition")?;
        let ty = typecheck_expr(&condition, &end_env)?;
        if !ty.is_assignable_to(&Type::Boolean) {
            return Err(SkillError::TypeCheck(format!(
                "postcondition must be boolean, got {ty:?}"
            )));
        }
        postconditions.push(ContractRule {
            condition,
            message: rule.message,
        });
    }

    let mut outputs = BTreeMap::new();
    for (k, v) in raw.outputs {
        let vs = parse_value_source(&v)?;
        let mut refs = BTreeSet::new();
        collect_value_source_step_refs(&vs, &mut refs);
        check_when_flow_safety(
            &refs,
            &conditional_steps,
            &no_guards,
            &format!("workflow output {k:?}"),
        )?;
        typecheck_value_source(&vs, None, &end_env)?;
        outputs.insert(k, vs);
    }

    Ok(WorkflowIr {
        schema: raw.schema,
        version: raw.version,
        inputs,
        outputs,
        capabilities,
        limits,
        preconditions,
        steps,
        postconditions,
    })
}

/// Helper used by tests to validate `DataRef` formatting consistency.
pub fn _assert_step_ref_is_valid(r: &DataRef) -> bool {
    matches!(
        r,
        DataRef::Input { .. }
            | DataRef::StepOutput { .. }
            | DataRef::LoopItem { .. }
            | DataRef::LoopIndex
    )
}
