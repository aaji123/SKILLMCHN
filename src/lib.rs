pub mod capability;
pub mod cli;
pub mod engine;
pub mod error;
pub mod expr;
pub mod ir;
pub mod manifest;
pub mod ops;
pub mod ops_schema;
pub mod package;
pub mod path_norm;
pub mod types;

pub use capability::{CapabilityManager, HostPolicy};
pub use engine::{execute_package, ExecutionResult, RunOptions};
pub use error::SkillError;
pub use package::{load_skill_package, SkillKind, SkillMetadata, SkillPackage};
