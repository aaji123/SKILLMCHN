use crate::error::SkillError;
use crate::types::{json_to_value, value_matches_runtime_type, FieldSchema, Type, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const HANDOFF_SCHEMA_V1: &str = "skillmchn/handoff/v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedPreviewPath {
    pub logical_output: String,
    pub staged_path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandoffRequest {
    pub schema: String,
    pub kind: String,
    pub run_id: String,
    pub skill_name: String,
    pub skill_fingerprint: String,
    pub step_id: String,
    pub task: String,
    pub inputs: BTreeMap<String, Value>,
    pub staged_preview_paths: Vec<StagedPreviewPath>,
    pub output_schema: BTreeMap<String, FieldSchema>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub schema: String,
    pub kind: String,
    pub run_id: String,
    pub skill_name: String,
    pub skill_fingerprint: String,
    pub step_id: String,
    pub prompt: String,
    pub summary: BTreeMap<String, Value>,
    pub staged_preview_paths: Vec<StagedPreviewPath>,
    pub expected_response: BTreeMap<String, FieldSchema>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandoffResponse {
    pub schema: String,
    pub run_id: String,
    pub step_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_metadata: Option<serde_json::Value>,
    pub output: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentClaimedEntry {
    pub step_id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_metadata: Option<serde_json::Value>,
    pub output: BTreeMap<String, Value>,
}

/// Fixed expected response schema for `approval` steps per SPECIFICATION.md.
pub fn approval_output_schema() -> BTreeMap<String, FieldSchema> {
    let mut schema = BTreeMap::new();
    schema.insert(
        "approved".to_string(),
        FieldSchema {
            ty: Type::Boolean,
            required: true,
        },
    );
    schema.insert(
        "comment".to_string(),
        FieldSchema {
            ty: Type::String,
            required: false,
        },
    );
    schema
}

/// Strictly validates a supplied `HandoffResponse` against the paused step's contract.
pub fn validate_handoff_response(
    raw: &HandoffResponse,
    expected_run_id: &str,
    expected_step_id: &str,
    expected_schema: &BTreeMap<String, FieldSchema>,
    canonical_cwd: &Path,
) -> Result<BTreeMap<String, Value>, SkillError> {
    if raw.schema != HANDOFF_SCHEMA_V1 {
        return Err(SkillError::Validation(format!(
            "unsupported handoff response schema {:?} (expected {HANDOFF_SCHEMA_V1:?})",
            raw.schema
        )));
    }
    if raw.run_id != expected_run_id {
        return Err(SkillError::Validation(format!(
            "handoff response run_id {:?} does not match paused run {expected_run_id:?}",
            raw.run_id
        )));
    }
    if raw.step_id != expected_step_id {
        return Err(SkillError::Validation(format!(
            "handoff response step_id {:?} does not match pending step {expected_step_id:?}",
            raw.step_id
        )));
    }

    let obj = raw.output.as_object().ok_or_else(|| {
        SkillError::TypeCheck("handoff response 'output' must be a JSON object".into())
    })?;

    for key in obj.keys() {
        if !expected_schema.contains_key(key) {
            return Err(SkillError::Validation(format!(
                "handoff response contains unknown output field {key:?}"
            )));
        }
    }

    let mut validated = BTreeMap::new();
    for (field_name, field_spec) in expected_schema {
        match obj.get(field_name) {
            Some(json_val) => {
                let mut val = json_to_value(json_val)?;
                value_matches_runtime_type(&val, &field_spec.ty, canonical_cwd)?;
                if matches!(field_spec.ty, Type::Path) {
                    if let Value::String(s) = val {
                        val = Value::Path(s);
                    }
                }
                validated.insert(field_name.clone(), val);
            }
            None if field_spec.required => {
                return Err(SkillError::Validation(format!(
                    "handoff response missing required output field {field_name:?}"
                )));
            }
            None => {}
        }
    }

    Ok(validated)
}
