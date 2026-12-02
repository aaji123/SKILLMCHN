use crate::error::SkillError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldSchema {
    #[serde(rename = "type")]
    pub ty: Type,
    #[serde(default)]
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    String,
    Integer,
    Float,
    Boolean,
    Path,
    List(Box<Type>),
    Object(BTreeMap<String, FieldSchema>),
    #[serde(skip)]
    Any,
}

impl Type {
    /// Parses normative type strings such as `"string"`, `"integer"`, `"path"`, `"list<path>"`.
    pub fn parse_str(raw: &str) -> Result<Self, SkillError> {
        let s = raw.trim();
        match s {
            "string" => Ok(Type::String),
            "integer" => Ok(Type::Integer),
            "float" => Ok(Type::Float),
            "boolean" => Ok(Type::Boolean),
            "path" => Ok(Type::Path),
            "object" => Ok(Type::Object(BTreeMap::new())),
            _ if s.starts_with("list<") && s.ends_with('>') => {
                let inner = &s[5..s.len() - 1];
                Ok(Type::List(Box::new(Type::parse_str(inner)?)))
            }
            _ => Err(SkillError::TypeCheck(format!("unknown type name: {s:?}"))),
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Type::Integer | Type::Float)
    }

    /// Checks whether a value of `self` is assignable to `expected`.
    pub fn is_assignable_to(&self, expected: &Type) -> bool {
        if matches!(expected, Type::Any) || matches!(self, Type::Any) {
            return true;
        }
        match (self, expected) {
            (Type::String, Type::String)
            | (Type::Integer, Type::Integer)
            | (Type::Float, Type::Float)
            | (Type::Boolean, Type::Boolean)
            | (Type::Path, Type::Path) => true,
            (Type::List(a), Type::List(b)) => a.is_assignable_to(b),
            (Type::Object(actual), Type::Object(req)) => {
                if req.is_empty() {
                    return true;
                }
                req.iter().all(|(k, req_field)| match actual.get(k) {
                    Some(actual_field) => actual_field.ty.is_assignable_to(&req_field.ty),
                    None => !req_field.required,
                })
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Null,
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Path(String),
    List(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn inferred_type(&self) -> Type {
        match self {
            Value::Null => Type::Any,
            Value::Boolean(_) => Type::Boolean,
            Value::Integer(_) => Type::Integer,
            Value::Float(_) => Type::Float,
            Value::String(_) => Type::String,
            Value::Path(_) => Type::Path,
            Value::List(items) => {
                if let Some(first) = items.first() {
                    Type::List(Box::new(first.inferred_type()))
                } else {
                    Type::List(Box::new(Type::Any))
                }
            }
            Value::Object(map) => {
                let fields = map
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            FieldSchema {
                                ty: v.inferred_type(),
                                required: true,
                            },
                        )
                    })
                    .collect();
                Type::Object(fields)
            }
        }
    }
}

/// Validates a JSON/YAML `Value` against a static `Type` (enforcing strict relative `validate_path_literal` for `Type::Path`).
pub fn value_matches_type(val: &Value, expected: &Type) -> Result<(), SkillError> {
    value_matches_type_with_path_mode(val, expected, None)
}

/// Validates a host-supplied runtime input `Value` against `Type` (allowing host absolute/relative paths
/// checked via `normalize_runtime_path`).
pub fn value_matches_runtime_type(
    val: &Value,
    expected: &Type,
    canonical_cwd: &std::path::Path,
) -> Result<(), SkillError> {
    value_matches_type_with_path_mode(val, expected, Some(canonical_cwd))
}

fn value_matches_type_with_path_mode(
    val: &Value,
    expected: &Type,
    runtime_cwd: Option<&std::path::Path>,
) -> Result<(), SkillError> {
    match (val, expected) {
        (_, Type::Any) => Ok(()),
        (Value::Boolean(_), Type::Boolean) => Ok(()),
        (Value::Integer(_), Type::Integer) => Ok(()),
        (Value::Float(f), Type::Float) => {
            if f.is_finite() {
                Ok(())
            } else {
                Err(SkillError::TypeCheck("float value must be finite".into()))
            }
        }
        (Value::Integer(_), Type::Float) => Ok(()),
        (Value::String(_), Type::String) => Ok(()),
        (Value::Path(s), Type::Path) | (Value::String(s), Type::Path) => {
            if let Some(cwd) = runtime_cwd {
                crate::path_norm::normalize_runtime_path(s, cwd)?;
            } else {
                crate::path_norm::validate_path_literal(s)?;
            }
            Ok(())
        }
        (Value::List(items), Type::List(elem_ty)) => {
            for item in items {
                value_matches_type_with_path_mode(item, elem_ty, runtime_cwd)?;
            }
            Ok(())
        }
        (Value::Object(obj), Type::Object(schema)) => {
            for (k, field) in schema {
                match obj.get(k) {
                    Some(v) => value_matches_type_with_path_mode(v, &field.ty, runtime_cwd)?,
                    None if field.required => {
                        return Err(SkillError::TypeCheck(format!(
                            "missing required object field {k:?}"
                        )));
                    }
                    None => {}
                }
            }
            Ok(())
        }
        (other, exp) => Err(SkillError::TypeCheck(format!(
            "value {other:?} does not match expected type {exp:?}"
        ))),
    }
}

pub fn json_to_value(json: &serde_json::Value) -> Result<Value, SkillError> {
    match json {
        serde_json::Value::Null => Ok(Value::Null),
        serde_json::Value::Bool(b) => Ok(Value::Boolean(*b)),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::Integer(i))
            } else if let Some(f) = n.as_f64() {
                if f.is_finite() {
                    Ok(Value::Float(f))
                } else {
                    Err(SkillError::TypeCheck("non-finite float".into()))
                }
            } else {
                Err(SkillError::TypeCheck(format!(
                    "unsupported integer range: {n}"
                )))
            }
        }
        serde_json::Value::String(s) => Ok(Value::String(s.clone())),
        serde_json::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(json_to_value(item)?);
            }
            Ok(Value::List(out))
        }
        serde_json::Value::Object(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k.clone(), json_to_value(v)?);
            }
            Ok(Value::Object(out))
        }
    }
}
