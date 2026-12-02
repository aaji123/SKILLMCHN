use crate::error::SkillError;
use crate::package::SkillKind;
use crate::types::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RECEIPT_SCHEMA_V1: &str = "skillmchn/receipt/v1";

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct StepTrace {
    pub id: String,
    pub kind: &'static str,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<usize>,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub memo_hit: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SkillIdentity {
    pub name: String,
    pub kind: SkillKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow_version: Option<String>,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrantedCapabilitiesSummary {
    pub filesystem_read: Vec<String>,
    pub filesystem_write: Vec<String>,
    pub overwrite: bool,
    pub network: bool,
    pub shell: bool,
}

/// Runtime policy checks recorded with honest terms: `"enforced"`, `"validated"`, `"failed"`, or `"not_run"`.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PolicyEnforcement {
    pub capability_sandbox: &'static str,
    pub create_only_writes: &'static str,
    pub preconditions: &'static str,
    pub postconditions: &'static str,
    pub response_schema_validation: &'static str,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileRecord {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StagingReport {
    pub staged_files: usize,
    pub committed: bool,
    pub rolled_back: bool,
    pub wal_retained: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReceiptError {
    pub kind: String,
    pub exit_code: i32,
    pub message: String,
}

impl ReceiptError {
    pub fn from_skill_error(err: &SkillError) -> Self {
        Self {
            kind: err.kind_name().to_string(),
            exit_code: err.exit_code(),
            message: err.to_string(),
        }
    }
}

/// Facts directly enforced or measured by the SKILLMCHN runtime.
#[derive(Clone, Debug, Serialize)]
pub struct RuntimeObserved {
    pub skill: SkillIdentity,
    pub granted_capabilities: GrantedCapabilitiesSummary,
    pub policy_enforcement: PolicyEnforcement,
    pub steps: Vec<StepTrace>,
    pub files_written: Vec<FileRecord>,
    pub staging: StagingReport,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ReceiptError>,
}

/// Structured outputs produced by executed deterministic workflow operations.
#[derive(Clone, Debug, Serialize)]
pub struct OperationReported {
    pub outputs: BTreeMap<String, Value>,
}

/// Untrusted payloads supplied by external AI agents in future handoff steps (empty in M3).
#[derive(Clone, Debug, Default, Serialize)]
pub struct AgentClaimed {
    pub handoffs: Vec<serde_json::Value>,
}

/// Three-tier execution receipt (`skillmchn/receipt/v1`).
#[derive(Clone, Debug, Serialize)]
pub struct ExecutionReceipt {
    pub schema: &'static str,
    pub runtime: &'static str,
    pub runtime_version: &'static str,
    pub run_id: String,
    pub status: &'static str,
    pub runtime_observed: RuntimeObserved,
    pub operation_reported: OperationReported,
    pub agent_claimed: AgentClaimed,
}

impl ExecutionReceipt {
    pub fn is_ok(&self) -> bool {
        self.status == "completed"
    }
}
