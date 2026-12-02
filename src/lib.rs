pub mod capability;
pub mod cli;
pub mod engine;
pub mod error;
pub mod expr;
pub mod handoff;
pub mod ir;
pub mod manifest;
pub mod ops;
pub mod ops_schema;
pub mod package;
pub mod path_norm;
pub mod receipt;
pub mod staging;
pub mod state;
pub mod types;

pub use capability::{CapabilityManager, HostPolicy};
pub use engine::{
    cancel_run, execute_package, execute_package_with_hooks, resume_run, resume_run_with_hooks,
    run_package, run_package_with_hooks, run_with_receipt, ExecutionHooks, ResumeOptions,
    RunOptions, RunOutcome,
};
pub use error::SkillError;
pub use handoff::{ApprovalRequest, HandoffRequest, HandoffResponse, StagedPreviewPath};
pub use package::{load_skill_package, SkillKind, SkillMetadata, SkillPackage};
pub use receipt::ExecutionReceipt;
pub use state::{inspect_run_status, RunLockGuard, RunState, RunStatus, RunStatusReport};
