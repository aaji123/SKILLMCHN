use crate::error::SkillError;
use serde::Deserialize;
use serde_saphyr::DuplicateKeyPolicy;
use std::collections::BTreeMap;

/// Maximum raw YAML / SKILL.md size accepted by Milestone 1 parsers (1 MiB).
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSkillMdFrontmatter {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub compatibility: Option<String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    #[serde(default, rename = "allowed-tools")]
    pub allowed_tools: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawWorkflowManifest {
    pub schema: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub inputs: BTreeMap<String, RawInputSpec>,
    #[serde(default)]
    pub outputs: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub capabilities: RawCapabilities,
    #[serde(default)]
    pub limits: RawLimits,
    #[serde(default)]
    pub preconditions: Vec<RawContractRule>,
    pub workflow: Vec<RawStep>,
    #[serde(default)]
    pub postconditions: Vec<RawContractRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawInputSpec {
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub min: Option<serde_json::Value>,
    #[serde(default)]
    pub max: Option<serde_json::Value>,
    #[serde(default, rename = "enum")]
    pub allowed_values: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawCapabilities {
    #[serde(default)]
    pub filesystem: RawFilesystemCaps,
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub shell: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawFilesystemCaps {
    #[serde(default)]
    pub read: Vec<serde_json::Value>,
    #[serde(default)]
    pub write: Vec<serde_json::Value>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawLimits {
    #[serde(default = "default_max_steps")]
    pub max_steps: usize,
    #[serde(default = "default_max_items")]
    pub max_items: usize,
    #[serde(default = "default_max_total_iterations")]
    pub max_total_iterations: usize,
    #[serde(default = "default_exec_timeout_sec")]
    pub exec_timeout_sec: u64,
    #[serde(default = "default_handoff_timeout_sec")]
    pub handoff_timeout_sec: u64,
    #[serde(default = "default_max_output_bytes")]
    pub max_output_bytes: usize,
}

impl Default for RawLimits {
    fn default() -> Self {
        Self {
            max_steps: default_max_steps(),
            max_items: default_max_items(),
            max_total_iterations: default_max_total_iterations(),
            exec_timeout_sec: default_exec_timeout_sec(),
            handoff_timeout_sec: default_handoff_timeout_sec(),
            max_output_bytes: default_max_output_bytes(),
        }
    }
}

fn default_max_steps() -> usize {
    50
}
fn default_max_items() -> usize {
    1000
}
fn default_max_total_iterations() -> usize {
    5000
}
fn default_exec_timeout_sec() -> u64 {
    120
}
fn default_handoff_timeout_sec() -> u64 {
    3600
}
fn default_max_output_bytes() -> usize {
    10 * 1024 * 1024
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawContractRule {
    pub condition: serde_json::Value,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawForEach {
    pub list: serde_json::Value,
    #[serde(default)]
    pub max_items: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawStep {
    pub id: String,
    #[serde(default)]
    pub when: Option<serde_json::Value>,
    #[serde(default)]
    pub for_each: Option<RawForEach>,
    #[serde(default)]
    pub op: Option<String>,
    #[serde(default)]
    pub inputs: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub assert: Option<RawContractRule>,
    #[serde(default)]
    pub agent: Option<RawAgentStep>,
    #[serde(default)]
    pub approval: Option<RawApprovalStep>,
    #[serde(default)]
    pub assertions: Vec<RawContractRule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawAgentStep {
    pub task: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, serde_json::Value>,
    pub output_schema: BTreeMap<String, RawOutputFieldSchema>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawOutputFieldSchema {
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawApprovalStep {
    pub prompt: String,
    #[serde(default)]
    pub summary_inputs: BTreeMap<String, serde_json::Value>,
}

fn strict_yaml_options() -> serde_saphyr::Options {
    serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_events: 50_000,
            max_aliases: 256,
            max_anchors: 128,
            max_nodes: 10_000,
            max_depth: 32,
            flow_nesting_limit: 32,
            max_inclusion_depth: 0,
            max_total_scalar_bytes: 2 * 1024 * 1024,
            max_documents: 1,
        },
        duplicate_keys: DuplicateKeyPolicy::Error,
    }
}

/// Parses YAML cleanly using `serde-saphyr` under strict resource budgets and duplicate-key rejection.
pub fn parse_yaml_strict<T: serde::de::DeserializeOwned>(
    yaml: &str,
    label: &str,
) -> Result<T, SkillError> {
    if yaml.len() > MAX_MANIFEST_BYTES {
        return Err(SkillError::ManifestParse(format!(
            "{label} exceeds maximum allowed size ({} > {} bytes)",
            yaml.len(),
            MAX_MANIFEST_BYTES
        )));
    }
    serde_saphyr::from_str_with_options(yaml, strict_yaml_options())
        .map_err(|e| SkillError::ManifestParse(format!("failed to parse {label}: {e}")))
}

pub fn parse_workflow_manifest(yaml: &str) -> Result<RawWorkflowManifest, SkillError> {
    parse_yaml_strict(yaml, "skillmchn.yaml")
}

pub fn parse_skill_md_frontmatter(
    raw_frontmatter: &str,
) -> Result<RawSkillMdFrontmatter, SkillError> {
    parse_yaml_strict(raw_frontmatter, "SKILL.md frontmatter")
}
