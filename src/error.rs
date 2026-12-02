use serde::Serialize;
use thiserror::Error;

/// Unified error taxonomy for SKILLMCHN Milestone 1 and beyond.
#[derive(Debug, Error)]
pub enum SkillError {
    #[error("package load error: {0}")]
    PackageLoad(String),

    #[error("manifest parse error: {0}")]
    ManifestParse(String),

    #[error("type check error: {0}")]
    TypeCheck(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("CLI usage error: {0}")]
    Usage(String),

    #[error("capability or path security violation: {0}")]
    CapabilityDenied(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("execution error: {0}")]
    Execution(String),

    #[error("contract failed: {0}")]
    ContractFailed(String),

    #[error("execution limit exceeded: {0}")]
    LimitExceeded(String),

    #[error("unsupported in current milestone: {0}")]
    UnsupportedInMilestone(String),

    #[error("commit rolled back: {0}")]
    CommitRolledBack(String),

    #[error("commit failed: {0}")]
    CommitFailed(String),

    #[error("fingerprint or integrity mismatch: {0}")]
    FingerprintMismatch(String),

    #[error("execution state error: {0}")]
    StateError(String),

    #[error("execution lock contention: {0}")]
    LockContention(String),

    #[error("approval rejected: {0}")]
    ApprovalRejected(String),
}

impl SkillError {
    /// Maps errors deterministically to the normative CLI exit codes in SPECIFICATION.md.
    pub fn exit_code(&self) -> i32 {
        match self {
            SkillError::CapabilityDenied(_) => 5,
            SkillError::Execution(_)
            | SkillError::ContractFailed(_)
            | SkillError::LimitExceeded(_)
            | SkillError::CommitRolledBack(_)
            | SkillError::CommitFailed(_)
            | SkillError::LockContention(_)
            | SkillError::ApprovalRejected(_) => 1,
            SkillError::PackageLoad(_)
            | SkillError::ManifestParse(_)
            | SkillError::TypeCheck(_)
            | SkillError::Validation(_)
            | SkillError::Usage(_)
            | SkillError::UnsupportedInMilestone(_)
            | SkillError::FingerprintMismatch(_)
            | SkillError::StateError(_)
            | SkillError::Io(_) => 4,
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            SkillError::PackageLoad(_) => "package_load_error",
            SkillError::ManifestParse(_) => "manifest_parse_error",
            SkillError::TypeCheck(_) => "type_check_error",
            SkillError::Validation(_) => "validation_error",
            SkillError::Usage(_) => "usage_error",
            SkillError::CapabilityDenied(_) => "capability_denied",
            SkillError::Io(_) => "io_error",
            SkillError::Execution(_) => "execution_error",
            SkillError::ContractFailed(_) => "contract_failed",
            SkillError::LimitExceeded(_) => "limit_exceeded",
            SkillError::UnsupportedInMilestone(_) => "unsupported_in_milestone",
            SkillError::CommitRolledBack(_) => "commit_rolled_back",
            SkillError::CommitFailed(_) => "commit_failed",
            SkillError::FingerprintMismatch(_) => "fingerprint_mismatch",
            SkillError::StateError(_) => "state_error",
            SkillError::LockContention(_) => "lock_contention",
            SkillError::ApprovalRejected(_) => "approval_rejected",
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ErrorReport<'a> {
    pub ok: bool,
    pub exit_code: i32,
    pub error_kind: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<&'a str>,
}

impl<'a> ErrorReport<'a> {
    pub fn from_error(err: &SkillError, path: Option<&'a str>) -> Self {
        Self {
            ok: false,
            exit_code: err.exit_code(),
            error_kind: err.kind_name(),
            message: err.to_string(),
            path,
        }
    }
}
