use crate::error::SkillError;
use crate::path_norm::validate_path_literal;
use crate::types::{json_to_value, FieldSchema, Type, Value};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DataRef {
    Input {
        name: String,
    },
    StepOutput {
        step_id: String,
        field: Option<String>,
    },
    LoopItem {
        field: Option<String>,
    },
    LoopIndex,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ValueSource {
    Literal(Value),
    Ref(DataRef),
    PathJoin(Vec<ValueSource>),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "op", content = "args", rename_all = "snake_case")]
pub enum Expr {
    Value(ValueSource),
    Eq(Box<Expr>, Box<Expr>),
    Ne(Box<Expr>, Box<Expr>),
    Lt(Box<Expr>, Box<Expr>),
    Lte(Box<Expr>, Box<Expr>),
    Gt(Box<Expr>, Box<Expr>),
    Gte(Box<Expr>, Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Len(Box<Expr>),
    All { list: DataRef, predicate: Box<Expr> },
    Any { list: DataRef, predicate: Box<Expr> },
    Exists(Box<Expr>),
    IsWithin { path: Box<Expr>, root: Box<Expr> },
    StepRan(String),
}

pub fn check_no_interpolation(s: &str) -> Result<(), SkillError> {
    if let Some(start) = s.find("${") {
        if s[start + 2..].contains('}') {
            return Err(SkillError::Validation(format!(
                "string interpolation '${{...}}' is forbidden in skillmchn/v1: {s:?}; use typed {{ ref: ... }} or {{ path_join: [...] }}"
            )));
        }
    }
    Ok(())
}

fn check_json_no_interpolation(v: &serde_json::Value) -> Result<(), SkillError> {
    match v {
        serde_json::Value::String(s) => check_no_interpolation(s),
        serde_json::Value::Array(arr) => {
            for item in arr {
                check_json_no_interpolation(item)?;
            }
            Ok(())
        }
        serde_json::Value::Object(map) => {
            for val in map.values() {
                check_json_no_interpolation(val)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn parse_data_ref(raw: &str) -> Result<DataRef, SkillError> {
    check_no_interpolation(raw)?;
    if raw == "item" {
        return Ok(DataRef::LoopItem { field: None });
    }
    if raw == "item_index" {
        return Ok(DataRef::LoopIndex);
    }
    if let Some(field) = raw.strip_prefix("item.") {
        if field.is_empty() || field.contains('.') {
            return Err(SkillError::Validation(format!(
                "invalid item reference {raw:?}"
            )));
        }
        return Ok(DataRef::LoopItem {
            field: Some(field.to_string()),
        });
    }
    if let Some(name) = raw.strip_prefix("input.") {
        if name.is_empty() || name.contains('.') {
            return Err(SkillError::Validation(format!(
                "invalid input reference {raw:?}"
            )));
        }
        return Ok(DataRef::Input {
            name: name.to_string(),
        });
    }
    if let Some(rest) = raw.strip_prefix("step.") {
        let mut parts = rest.split('.');
        let step_id = parts.next().unwrap_or("");
        let field = parts.next();
        if step_id.is_empty() || parts.next().is_some() {
            return Err(SkillError::Validation(format!(
                "invalid step reference {raw:?}; expected 'step.<id>' or 'step.<id>.<field>'"
            )));
        }
        if let Some(f) = field {
            if f.is_empty() {
                return Err(SkillError::Validation(format!(
                    "invalid step reference {raw:?}"
                )));
            }
        }
        return Ok(DataRef::StepOutput {
            step_id: step_id.to_string(),
            field: field.map(str::to_string),
        });
    }
    Err(SkillError::Validation(format!(
        "unknown reference {raw:?}; expected input.<name>, step.<id>.<field>, item, item.<field>, or item_index"
    )))
}

/// Strictly parses a `ValueSource` from JSON, rejecting `${...}` and mixed sibling keys.
pub fn parse_value_source(raw: &serde_json::Value) -> Result<ValueSource, SkillError> {
    match raw {
        serde_json::Value::String(s) => {
            check_no_interpolation(s)?;
            Ok(ValueSource::Literal(Value::String(s.clone())))
        }
        serde_json::Value::Object(map) => {
            if map.contains_key("ref") {
                if map.len() != 1 {
                    return Err(SkillError::Validation(
                        "{ ref: ... } must not have sibling keys; wrap literal maps with { literal: ... }".into(),
                    ));
                }
                let s = map["ref"].as_str().ok_or_else(|| {
                    SkillError::Validation("{ ref: ... } value must be a string".into())
                })?;
                return Ok(ValueSource::Ref(parse_data_ref(s)?));
            }
            if map.contains_key("path_join") {
                if map.len() != 1 {
                    return Err(SkillError::Validation(
                        "{ path_join: [...] } must not have sibling keys".into(),
                    ));
                }
                let arr = map["path_join"].as_array().ok_or_else(|| {
                    SkillError::Validation("{ path_join: ... } must be a list".into())
                })?;
                if arr.is_empty() {
                    return Err(SkillError::Validation(
                        "{ path_join: [...] } must contain at least one element".into(),
                    ));
                }
                let mut segs = Vec::with_capacity(arr.len());
                for item in arr {
                    segs.push(parse_value_source(item)?);
                }
                return Ok(ValueSource::PathJoin(segs));
            }
            if map.contains_key("literal") {
                if map.len() != 1 {
                    return Err(SkillError::Validation(
                        "{ literal: ... } must not have sibling keys".into(),
                    ));
                }
                check_json_no_interpolation(&map["literal"])?;
                return Ok(ValueSource::Literal(json_to_value(&map["literal"])?));
            }
            check_json_no_interpolation(raw)?;
            Ok(ValueSource::Literal(json_to_value(raw)?))
        }
        _ => {
            check_json_no_interpolation(raw)?;
            Ok(ValueSource::Literal(json_to_value(raw)?))
        }
    }
}

fn parse_binary(op: &str, val: &serde_json::Value) -> Result<(Box<Expr>, Box<Expr>), SkillError> {
    let arr = val.as_array().ok_or_else(|| {
        SkillError::Validation(format!("operator '{op}' requires a 2-element list"))
    })?;
    if arr.len() != 2 {
        return Err(SkillError::Validation(format!(
            "operator '{op}' requires exactly 2 operands, got {}",
            arr.len()
        )));
    }
    Ok((
        Box::new(parse_expr(&arr[0])?),
        Box::new(parse_expr(&arr[1])?),
    ))
}

fn parse_list_ref_obj(val: &serde_json::Value) -> Result<DataRef, SkillError> {
    let map = val.as_object().ok_or_else(|| {
        SkillError::Validation("quantifier 'list' must be a { ref: ... } object".into())
    })?;
    if map.len() != 1 || !map.contains_key("ref") {
        return Err(SkillError::Validation(
            "quantifier 'list' must be strictly { ref: \"...\" }".into(),
        ));
    }
    let s = map["ref"]
        .as_str()
        .ok_or_else(|| SkillError::Validation("{ ref: ... } value must be a string".into()))?;
    parse_data_ref(s)
}

/// Parses a closed predicate expression AST from JSON.
pub fn parse_expr(raw: &serde_json::Value) -> Result<Expr, SkillError> {
    if let serde_json::Value::Object(map) = raw {
        if map.len() == 1 {
            let (k, v) = map.iter().next().unwrap();
            match k.as_str() {
                "ref" | "path_join" | "literal" => {
                    return Ok(Expr::Value(parse_value_source(raw)?));
                }
                "eq" => {
                    let (a, b) = parse_binary("eq", v)?;
                    return Ok(Expr::Eq(a, b));
                }
                "ne" => {
                    let (a, b) = parse_binary("ne", v)?;
                    return Ok(Expr::Ne(a, b));
                }
                "lt" => {
                    let (a, b) = parse_binary("lt", v)?;
                    return Ok(Expr::Lt(a, b));
                }
                "lte" => {
                    let (a, b) = parse_binary("lte", v)?;
                    return Ok(Expr::Lte(a, b));
                }
                "gt" => {
                    let (a, b) = parse_binary("gt", v)?;
                    return Ok(Expr::Gt(a, b));
                }
                "gte" => {
                    let (a, b) = parse_binary("gte", v)?;
                    return Ok(Expr::Gte(a, b));
                }
                "and" | "or" => {
                    let arr = v.as_array().ok_or_else(|| {
                        SkillError::Validation(format!("'{k}' requires a non-empty list"))
                    })?;
                    if arr.is_empty() {
                        return Err(SkillError::Validation(format!(
                            "'{k}' requires at least one sub-expression"
                        )));
                    }
                    let mut items = Vec::with_capacity(arr.len());
                    for sub in arr {
                        items.push(parse_expr(sub)?);
                    }
                    return Ok(if k == "and" {
                        Expr::And(items)
                    } else {
                        Expr::Or(items)
                    });
                }
                "not" => return Ok(Expr::Not(Box::new(parse_expr(v)?))),
                "len" => return Ok(Expr::Len(Box::new(parse_expr(v)?))),
                "exists" => return Ok(Expr::Exists(Box::new(parse_expr(v)?))),
                "step_ran" => {
                    let id = v.as_str().ok_or_else(|| {
                        SkillError::Validation("'step_ran' requires a step id string".into())
                    })?;
                    if id.is_empty() {
                        return Err(SkillError::Validation(
                            "'step_ran' step id cannot be empty".into(),
                        ));
                    }
                    return Ok(Expr::StepRan(id.to_string()));
                }
                "is_within" => {
                    let inner = v.as_object().ok_or_else(|| {
                        SkillError::Validation("'is_within' requires { path, root }".into())
                    })?;
                    if inner.len() != 2
                        || !inner.contains_key("path")
                        || !inner.contains_key("root")
                    {
                        return Err(SkillError::Validation(
                            "'is_within' requires exactly 'path' and 'root' fields".into(),
                        ));
                    }
                    return Ok(Expr::IsWithin {
                        path: Box::new(parse_expr(&inner["path"])?),
                        root: Box::new(parse_expr(&inner["root"])?),
                    });
                }
                "all" | "any" => {
                    let inner = v.as_object().ok_or_else(|| {
                        SkillError::Validation(format!("'{k}' requires {{ list, predicate }}"))
                    })?;
                    if inner.len() != 2
                        || !inner.contains_key("list")
                        || !inner.contains_key("predicate")
                    {
                        return Err(SkillError::Validation(format!(
                            "'{k}' requires exactly 'list' and 'predicate' fields"
                        )));
                    }
                    let list = parse_list_ref_obj(&inner["list"])?;
                    let predicate = Box::new(parse_expr(&inner["predicate"])?);
                    return Ok(if k == "all" {
                        Expr::All { list, predicate }
                    } else {
                        Expr::Any { list, predicate }
                    });
                }
                _ => {
                    return Err(SkillError::Validation(format!(
                        "unknown expression operator or malformed object key {k:?}; wrap literal objects in {{ literal: ... }}"
                    )));
                }
            }
        } else if map.contains_key("ref")
            || map.contains_key("path_join")
            || map.contains_key("literal")
        {
            return Err(SkillError::Validation(
                "expression reference/path_join/literal objects must not contain sibling keys"
                    .into(),
            ));
        } else {
            return Err(SkillError::Validation(
                "expression object must have a single operator key; wrap literal objects in { literal: ... }".into(),
            ));
        }
    }

    Ok(Expr::Value(parse_value_source(raw)?))
}

/// Static typing context during IR validation.
pub struct TypeEnv<'a> {
    pub inputs: &'a BTreeMap<String, Type>,
    pub step_outputs: &'a BTreeMap<String, BTreeMap<String, FieldSchema>>,
    pub loop_item: Option<Type>,
}

pub fn resolve_data_ref_type(r: &DataRef, env: &TypeEnv<'_>) -> Result<Type, SkillError> {
    match r {
        DataRef::Input { name } => {
            env.inputs.get(name).cloned().ok_or_else(|| {
                SkillError::TypeCheck(format!("reference to undefined input {name:?}"))
            })
        }
        DataRef::LoopIndex => {
            if env.loop_item.is_some() {
                Ok(Type::Integer)
            } else {
                Err(SkillError::TypeCheck(
                    "'item_index' is only valid inside a 'for_each' step".into(),
                ))
            }
        }
        DataRef::LoopItem { field } => {
            let item_ty = env.loop_item.as_ref().ok_or_else(|| {
                SkillError::TypeCheck(
                    "'item' is only valid inside 'for_each', 'all', or 'any'".into(),
                )
            })?;
            match field {
                None => Ok(item_ty.clone()),
                Some(f) => match item_ty {
                    Type::Object(fields) => {
                        if fields.is_empty() {
                            Ok(Type::Any)
                        } else {
                            fields.get(f).map(|s| s.ty.clone()).ok_or_else(|| {
                                SkillError::TypeCheck(format!(
                                    "loop item object has no field {f:?}"
                                ))
                            })
                        }
                    }
                    _ => Err(SkillError::TypeCheck(format!(
                        "cannot access field {f:?} on non-object loop item {item_ty:?}"
                    ))),
                },
            }
        }
        DataRef::StepOutput { step_id, field } => {
            let outputs = env.step_outputs.get(step_id).ok_or_else(|| {
                SkillError::TypeCheck(format!("reference to unknown or forward step {step_id:?}"))
            })?;
            match field {
                None => Ok(Type::Object(outputs.clone())),
                Some(f) => outputs.get(f).map(|s| s.ty.clone()).ok_or_else(|| {
                    SkillError::TypeCheck(format!("step {step_id:?} has no output field {f:?}"))
                }),
            }
        }
    }
}

pub fn typecheck_value_source(
    vs: &ValueSource,
    expected: Option<&Type>,
    env: &TypeEnv<'_>,
) -> Result<Type, SkillError> {
    match vs {
        ValueSource::Literal(val) => {
            if let Some(exp) = expected {
                crate::types::value_matches_type(val, exp)?;
                if matches!(exp, Type::Path) {
                    if let Value::String(s) = val {
                        validate_path_literal(s)?;
                    }
                }
                Ok(exp.clone())
            } else {
                Ok(val.inferred_type())
            }
        }
        ValueSource::Ref(r) => {
            let actual = resolve_data_ref_type(r, env)?;
            if let Some(exp) = expected {
                if !actual.is_assignable_to(exp) {
                    return Err(SkillError::TypeCheck(format!(
                        "reference {r:?} has type {actual:?}, expected {exp:?}"
                    )));
                }
            }
            Ok(actual)
        }
        ValueSource::PathJoin(segs) => {
            for seg in segs {
                let ty = typecheck_value_source(seg, None, env)?;
                if !matches!(ty, Type::Path | Type::String | Type::Any) {
                    return Err(SkillError::TypeCheck(format!(
                        "path_join segment must be path or string, got {ty:?}"
                    )));
                }
            }
            if let Some(exp) = expected {
                if !Type::Path.is_assignable_to(exp) {
                    return Err(SkillError::TypeCheck(format!(
                        "path_join produces Path, expected {exp:?}"
                    )));
                }
            }
            Ok(Type::Path)
        }
    }
}

pub fn typecheck_expr(expr: &Expr, env: &TypeEnv<'_>) -> Result<Type, SkillError> {
    match expr {
        Expr::Value(vs) => typecheck_value_source(vs, None, env),
        Expr::Eq(a, b) | Expr::Ne(a, b) => {
            let ta = typecheck_expr(a, env)?;
            let tb = typecheck_expr(b, env)?;
            if !(ta.is_assignable_to(&tb)
                || tb.is_assignable_to(&ta)
                || (ta.is_numeric() && tb.is_numeric()))
            {
                return Err(SkillError::TypeCheck(format!(
                    "incompatible types for equality comparison: {ta:?} vs {tb:?}"
                )));
            }
            Ok(Type::Boolean)
        }
        Expr::Lt(a, b) | Expr::Lte(a, b) | Expr::Gt(a, b) | Expr::Gte(a, b) => {
            let ta = typecheck_expr(a, env)?;
            let tb = typecheck_expr(b, env)?;
            if !(ta.is_numeric() && tb.is_numeric()) {
                return Err(SkillError::TypeCheck(format!(
                    "ordering comparison requires numeric types, got {ta:?} and {tb:?}"
                )));
            }
            Ok(Type::Boolean)
        }
        Expr::And(items) | Expr::Or(items) => {
            for item in items {
                let ty = typecheck_expr(item, env)?;
                if !ty.is_assignable_to(&Type::Boolean) {
                    return Err(SkillError::TypeCheck(format!(
                        "boolean combinator requires boolean operand, got {ty:?}"
                    )));
                }
            }
            Ok(Type::Boolean)
        }
        Expr::Not(inner) => {
            let ty = typecheck_expr(inner, env)?;
            if !ty.is_assignable_to(&Type::Boolean) {
                return Err(SkillError::TypeCheck(format!(
                    "'not' requires boolean operand, got {ty:?}"
                )));
            }
            Ok(Type::Boolean)
        }
        Expr::Len(inner) => {
            let ty = typecheck_expr(inner, env)?;
            match ty {
                Type::List(_) | Type::String | Type::Any => Ok(Type::Integer),
                _ => Err(SkillError::TypeCheck(format!(
                    "'len' requires list or string, got {ty:?}"
                ))),
            }
        }
        Expr::Exists(inner) => {
            let ty = typecheck_expr(inner, env)?;
            if !matches!(ty, Type::Path | Type::String | Type::Any) {
                return Err(SkillError::TypeCheck(format!(
                    "'exists' requires path or string, got {ty:?}"
                )));
            }
            Ok(Type::Boolean)
        }
        Expr::IsWithin { path, root } => {
            let tp = typecheck_expr(path, env)?;
            let tr = typecheck_expr(root, env)?;
            if !matches!(tp, Type::Path | Type::String | Type::Any)
                || !matches!(tr, Type::Path | Type::String | Type::Any)
            {
                return Err(SkillError::TypeCheck(
                    "'is_within' requires path/string operands".into(),
                ));
            }
            Ok(Type::Boolean)
        }
        Expr::StepRan(step_id) => {
            if !env.step_outputs.contains_key(step_id) {
                return Err(SkillError::TypeCheck(format!(
                    "'step_ran' references unknown or forward step {step_id:?}"
                )));
            }
            Ok(Type::Boolean)
        }
        Expr::All { list, predicate } | Expr::Any { list, predicate } => {
            let list_ty = resolve_data_ref_type(list, env)?;
            let elem_ty = match list_ty {
                Type::List(inner) => *inner,
                _ => {
                    return Err(SkillError::TypeCheck(format!(
                        "'all'/'any' requires a list reference, got {list_ty:?}"
                    )));
                }
            };
            let nested_env = TypeEnv {
                inputs: env.inputs,
                step_outputs: env.step_outputs,
                loop_item: Some(elem_ty),
            };
            let pred_ty = typecheck_expr(predicate, &nested_env)?;
            if !pred_ty.is_assignable_to(&Type::Boolean) {
                return Err(SkillError::TypeCheck(format!(
                    "'all'/'any' predicate must return boolean, got {pred_ty:?}"
                )));
            }
            Ok(Type::Boolean)
        }
    }
}

/// Collects all step IDs whose output values are read by a `ValueSource`.
pub fn collect_value_source_step_refs(vs: &ValueSource, out: &mut BTreeSet<String>) {
    match vs {
        ValueSource::Literal(_) => {}
        ValueSource::Ref(DataRef::StepOutput { step_id, .. }) => {
            out.insert(step_id.clone());
        }
        ValueSource::Ref(_) => {}
        ValueSource::PathJoin(segs) => {
            for s in segs {
                collect_value_source_step_refs(s, out);
            }
        }
    }
}

/// Collects all step IDs whose output values are read by an `Expr` (excluding `StepRan` itself).
pub fn collect_expr_step_refs(expr: &Expr, out: &mut BTreeSet<String>) {
    match expr {
        Expr::Value(vs) => collect_value_source_step_refs(vs, out),
        Expr::Eq(a, b)
        | Expr::Ne(a, b)
        | Expr::Lt(a, b)
        | Expr::Lte(a, b)
        | Expr::Gt(a, b)
        | Expr::Gte(a, b) => {
            collect_expr_step_refs(a, out);
            collect_expr_step_refs(b, out);
        }
        Expr::And(items) | Expr::Or(items) => {
            for item in items {
                collect_expr_step_refs(item, out);
            }
        }
        Expr::Not(e) | Expr::Len(e) | Expr::Exists(e) => collect_expr_step_refs(e, out),
        Expr::IsWithin { path, root } => {
            collect_expr_step_refs(path, out);
            collect_expr_step_refs(root, out);
        }
        Expr::All { list, predicate } | Expr::Any { list, predicate } => {
            if let DataRef::StepOutput { step_id, .. } = list {
                out.insert(step_id.clone());
            }
            collect_expr_step_refs(predicate, out);
        }
        Expr::StepRan(_) => {}
    }
}

/// Evaluates a capability path expression before `CapabilityManager` is constructed (only literals, `path_join`, and `input.<name>`).
pub fn eval_path_value_for_caps(
    vs: &ValueSource,
    inputs: &BTreeMap<String, Value>,
) -> Result<String, SkillError> {
    match vs {
        ValueSource::Literal(Value::Path(s)) | ValueSource::Literal(Value::String(s)) => {
            Ok(s.clone())
        }
        ValueSource::Literal(other) => Err(SkillError::TypeCheck(format!(
            "capability path literal must be path/string, got {other:?}"
        ))),
        ValueSource::Ref(DataRef::Input { name }) => match inputs.get(name) {
            Some(Value::Path(s)) | Some(Value::String(s)) => Ok(s.clone()),
            Some(other) => Err(SkillError::TypeCheck(format!(
                "capability input {name:?} must be path/string, got {other:?}"
            ))),
            None => Err(SkillError::Validation(format!(
                "missing input {name:?} referenced by capability"
            ))),
        },
        ValueSource::Ref(other) => Err(SkillError::Validation(format!(
            "capability path cannot reference {other:?}"
        ))),
        ValueSource::PathJoin(segs) => {
            let mut evaled = Vec::with_capacity(segs.len());
            for seg in segs {
                evaled.push(eval_path_value_for_caps(seg, inputs)?);
            }
            let base = &evaled[0];
            let suffix_refs: Vec<&str> = evaled[1..].iter().map(String::as_str).collect();
            crate::capability::join_eval_paths(base, &suffix_refs)
        }
    }
}

pub struct EvalEnv<'a> {
    pub inputs: &'a BTreeMap<String, Value>,
    pub step_outputs: &'a BTreeMap<String, BTreeMap<String, Value>>,
    pub executed_steps: &'a BTreeSet<String>,
    pub loop_item: Option<&'a Value>,
    pub loop_index: Option<i64>,
    pub caps: &'a crate::capability::CapabilityManager,
    pub staging: Option<&'a crate::staging::StagingManager>,
}

fn value_as_path_str(v: &Value) -> Result<&str, SkillError> {
    match v {
        Value::Path(s) | Value::String(s) => Ok(s.as_str()),
        other => Err(SkillError::TypeCheck(format!(
            "expected path or string value, got {other:?}"
        ))),
    }
}

fn value_as_number(v: &Value) -> Result<f64, SkillError> {
    match v {
        Value::Integer(i) => Ok(*i as f64),
        Value::Float(f) if f.is_finite() => Ok(*f),
        other => Err(SkillError::TypeCheck(format!(
            "expected numeric value, got {other:?}"
        ))),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Path(x), Value::String(y)) | (Value::String(x), Value::Path(y)) => x == y,
        (Value::Integer(i), Value::Float(f)) | (Value::Float(f), Value::Integer(i)) => {
            (*i as f64) == *f
        }
        _ => a == b,
    }
}

pub fn eval_data_ref(r: &DataRef, env: &EvalEnv<'_>) -> Result<Value, SkillError> {
    match r {
        DataRef::Input { name } => env
            .inputs
            .get(name)
            .cloned()
            .ok_or_else(|| SkillError::Execution(format!("runtime missing input {name:?}"))),
        DataRef::LoopIndex => env
            .loop_index
            .map(Value::Integer)
            .ok_or_else(|| SkillError::Execution("'item_index' outside loop".into())),
        DataRef::LoopItem { field } => {
            let item = env
                .loop_item
                .ok_or_else(|| SkillError::Execution("'item' outside loop".into()))?;
            match field {
                None => Ok(item.clone()),
                Some(f) => match item {
                    Value::Object(map) => map.get(f).cloned().ok_or_else(|| {
                        SkillError::Execution(format!("loop item missing field {f:?}"))
                    }),
                    other => Err(SkillError::Execution(format!(
                        "cannot read field {f:?} on {other:?}"
                    ))),
                },
            }
        }
        DataRef::StepOutput { step_id, field } => {
            let outputs = env.step_outputs.get(step_id).ok_or_else(|| {
                SkillError::Execution(format!(
                    "step {step_id:?} output unavailable (step did not run)"
                ))
            })?;
            match field {
                None => Ok(Value::Object(outputs.clone())),
                Some(f) => outputs.get(f).cloned().ok_or_else(|| {
                    SkillError::Execution(format!("step {step_id:?} has no output field {f:?}"))
                }),
            }
        }
    }
}

pub fn eval_value_source(vs: &ValueSource, env: &EvalEnv<'_>) -> Result<Value, SkillError> {
    match vs {
        ValueSource::Literal(v) => Ok(v.clone()),
        ValueSource::Ref(r) => eval_data_ref(r, env),
        ValueSource::PathJoin(segs) => {
            let mut parts = Vec::with_capacity(segs.len());
            for seg in segs {
                let v = eval_value_source(seg, env)?;
                parts.push(value_as_path_str(&v)?.to_string());
            }
            let suffix_refs: Vec<&str> = parts[1..].iter().map(String::as_str).collect();
            let joined = crate::capability::join_eval_paths(&parts[0], &suffix_refs)?;
            Ok(Value::Path(joined))
        }
    }
}

pub fn eval_expr(expr: &Expr, env: &EvalEnv<'_>) -> Result<Value, SkillError> {
    match expr {
        Expr::Value(vs) => eval_value_source(vs, env),
        Expr::Eq(a, b) => Ok(Value::Boolean(values_equal(
            &eval_expr(a, env)?,
            &eval_expr(b, env)?,
        ))),
        Expr::Ne(a, b) => Ok(Value::Boolean(!values_equal(
            &eval_expr(a, env)?,
            &eval_expr(b, env)?,
        ))),
        Expr::Lt(a, b) => Ok(Value::Boolean(
            value_as_number(&eval_expr(a, env)?)? < value_as_number(&eval_expr(b, env)?)?,
        )),
        Expr::Lte(a, b) => Ok(Value::Boolean(
            value_as_number(&eval_expr(a, env)?)? <= value_as_number(&eval_expr(b, env)?)?,
        )),
        Expr::Gt(a, b) => Ok(Value::Boolean(
            value_as_number(&eval_expr(a, env)?)? > value_as_number(&eval_expr(b, env)?)?,
        )),
        Expr::Gte(a, b) => Ok(Value::Boolean(
            value_as_number(&eval_expr(a, env)?)? >= value_as_number(&eval_expr(b, env)?)?,
        )),
        Expr::And(items) => {
            for item in items {
                if !eval_bool(item, env)? {
                    return Ok(Value::Boolean(false));
                }
            }
            Ok(Value::Boolean(true))
        }
        Expr::Or(items) => {
            for item in items {
                if eval_bool(item, env)? {
                    return Ok(Value::Boolean(true));
                }
            }
            Ok(Value::Boolean(false))
        }
        Expr::Not(inner) => Ok(Value::Boolean(!eval_bool(inner, env)?)),
        Expr::Len(inner) => match eval_expr(inner, env)? {
            Value::List(v) => Ok(Value::Integer(v.len() as i64)),
            Value::String(s) => Ok(Value::Integer(s.len() as i64)),
            other => Err(SkillError::TypeCheck(format!(
                "'len' requires list or string, got {other:?}"
            ))),
        },
        Expr::Exists(inner) => {
            let v = eval_expr(inner, env)?;
            let p = value_as_path_str(&v)?;
            if let Some(staging) = env.staging {
                let logical = env.caps.resolve_logical_path(p)?;
                if staging.exists_staged(&logical) {
                    return Ok(Value::Boolean(true));
                }
            }
            Ok(Value::Boolean(env.caps.exists_read(p)?))
        }
        Expr::IsWithin { path, root } => {
            let vp = eval_expr(path, env)?;
            let vr = eval_expr(root, env)?;
            Ok(Value::Boolean(env.caps.is_within(
                value_as_path_str(&vp)?,
                value_as_path_str(&vr)?,
            )?))
        }
        Expr::StepRan(id) => Ok(Value::Boolean(env.executed_steps.contains(id))),
        Expr::All { list, predicate } => {
            let items = match eval_data_ref(list, env)? {
                Value::List(v) => v,
                other => {
                    return Err(SkillError::TypeCheck(format!(
                        "'all' requires list, got {other:?}"
                    )));
                }
            };
            for item in &items {
                let nested = EvalEnv {
                    inputs: env.inputs,
                    step_outputs: env.step_outputs,
                    executed_steps: env.executed_steps,
                    loop_item: Some(item),
                    loop_index: env.loop_index,
                    caps: env.caps,
                    staging: env.staging,
                };
                if !eval_bool(predicate, &nested)? {
                    return Ok(Value::Boolean(false));
                }
            }
            Ok(Value::Boolean(true))
        }
        Expr::Any { list, predicate } => {
            let items = match eval_data_ref(list, env)? {
                Value::List(v) => v,
                other => {
                    return Err(SkillError::TypeCheck(format!(
                        "'any' requires list, got {other:?}"
                    )));
                }
            };
            for item in &items {
                let nested = EvalEnv {
                    inputs: env.inputs,
                    step_outputs: env.step_outputs,
                    executed_steps: env.executed_steps,
                    loop_item: Some(item),
                    loop_index: env.loop_index,
                    caps: env.caps,
                    staging: env.staging,
                };
                if eval_bool(predicate, &nested)? {
                    return Ok(Value::Boolean(true));
                }
            }
            Ok(Value::Boolean(false))
        }
    }
}

pub fn eval_bool(expr: &Expr, env: &EvalEnv<'_>) -> Result<bool, SkillError> {
    match eval_expr(expr, env)? {
        Value::Boolean(b) => Ok(b),
        other => Err(SkillError::TypeCheck(format!(
            "expected boolean result, got {other:?}"
        ))),
    }
}
