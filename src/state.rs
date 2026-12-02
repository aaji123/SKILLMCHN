use crate::error::SkillError;
use crate::handoff::{ApprovalRequest, HandoffRequest};
use crate::ir::WorkflowIr;
use crate::package::SkillKind;
use crate::path_norm::normalize_relative_path;
use crate::receipt::{ExecutionReceipt, ReceiptError};
use crate::types::Value;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const STATE_SCHEMA_V1: &str = "skillmchn/state/v1";
pub const LOCK_SCHEMA_V1: &str = "skillmchn/lock/v1";
pub const STATUS_SCHEMA_V1: &str = "skillmchn/status/v1";

pub const DEFAULT_STATE_DIR_NAME: &str = ".skillmchn";
pub const STATE_FILE_NAME: &str = "state.json";
pub const LOCK_FILE_NAME: &str = "resume.lock";
pub const PENDING_HANDOFF_FILE_NAME: &str = "pending_handoff.json";
pub const RECEIPT_FILE_NAME: &str = "receipt.json";

const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;
static LOCK_NONCE: AtomicU64 = AtomicU64::new(0);

const WIN32_RESERVED_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn epoch_now_sec() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Strictly validates execution run IDs before they ever touch filesystem paths.
pub fn validate_run_id(run_id: &str) -> Result<(), SkillError> {
    if run_id.is_empty() || run_id.len() > 96 {
        return Err(SkillError::Validation(format!(
            "invalid run_id {run_id:?}: length must be 1..=96"
        )));
    }
    let bytes = run_id.as_bytes();
    if !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
    {
        return Err(SkillError::Validation(format!(
            "invalid run_id {run_id:?}: must start with ASCII alphanumeric and use only [A-Za-z0-9_-]"
        )));
    }
    let upper = run_id.to_ascii_uppercase();
    if WIN32_RESERVED_DEVICES.contains(&upper.as_str()) {
        return Err(SkillError::Validation(format!(
            "invalid run_id {run_id:?}: Win32 reserved device name"
        )));
    }
    Ok(())
}

fn validate_staged_part_filename(name: &str) -> Result<(), SkillError> {
    if name.is_empty()
        || name.len() > 64
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains("..")
        || name.ends_with('.')
        || name.ends_with(' ')
    {
        return Err(SkillError::StateError(format!(
            "state contains invalid staged filename {name:?}"
        )));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        return Err(SkillError::StateError(format!(
            "state contains unsafe staged filename {name:?}"
        )));
    }
    Ok(())
}

pub fn compute_json_sha256<T: Serialize>(value: &T) -> Result<String, SkillError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|e| SkillError::Execution(format!("failed to serialize data for hashing: {e}")))?;
    Ok(format!("sha256:{:x}", Sha256::digest(&bytes)))
}

#[derive(Serialize)]
struct ConfigFingerprintPayload<'a> {
    ir: &'a WorkflowIr,
    canonical_cwd: String,
    allowed_read_roots: &'a [String],
    allowed_write_roots: &'a [String],
    inputs_sha256: &'a str,
}

pub fn compute_config_fingerprint(
    ir: &WorkflowIr,
    canonical_cwd: &Path,
    allowed_read_roots: &[String],
    allowed_write_roots: &[String],
    inputs_sha256: &str,
) -> Result<String, SkillError> {
    let payload = ConfigFingerprintPayload {
        ir,
        canonical_cwd: canonical_cwd.to_string_lossy().replace('\\', "/"),
        allowed_read_roots,
        allowed_write_roots,
        inputs_sha256,
    };
    compute_json_sha256(&payload)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    WaitingForAgent,
    WaitingForApproval,
    Committing,
    Completed,
    RolledBack,
    Failed,
    CommitFailed,
    Cancelled,
}

impl RunStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunStatus::Completed
                | RunStatus::RolledBack
                | RunStatus::Failed
                | RunStatus::CommitFailed
                | RunStatus::Cancelled
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::WaitingForAgent => "waiting_for_agent",
            RunStatus::WaitingForApproval => "waiting_for_approval",
            RunStatus::Committing => "committing",
            RunStatus::Completed => "completed",
            RunStatus::RolledBack => "rolled_back",
            RunStatus::Failed => "failed",
            RunStatus::CommitFailed => "commit_failed",
            RunStatus::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepRecordStatus {
    InProgress,
    Completed,
    Skipped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedStepRecord {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op_name: Option<String>,
    pub status: StepRecordStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_sha256: Option<String>,
    #[serde(default)]
    pub outputs: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<usize>,
    pub duration_ms: u64,
    #[serde(default)]
    pub memo_hit: bool,
    #[serde(default)]
    pub side_effecting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedStagedFile {
    pub grant_idx: usize,
    pub grant_root: String,
    pub staged_rel: String,
    pub dest_rel: String,
    pub logical_path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "handoff_type", rename_all = "snake_case")]
pub enum PendingHandoff {
    Agent(HandoffRequest),
    Approval(ApprovalRequest),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunState {
    pub schema: String,
    pub run_id: String,
    pub skill_dir: String,
    pub skill_name: String,
    pub skill_kind: SkillKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_version: Option<String>,
    pub skill_fingerprint: String,
    pub canonical_cwd: String,
    pub allowed_read_roots: Vec<String>,
    pub allowed_write_roots: Vec<String>,
    pub inputs: BTreeMap<String, Value>,
    pub inputs_sha256: String,
    pub config_fingerprint: String,
    pub status: RunStatus,
    pub next_step_index: usize,
    pub step_records: Vec<PersistedStepRecord>,
    pub staged_files: Vec<PersistedStagedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_handoff: Option<PendingHandoff>,
    #[serde(default)]
    pub agent_handoffs: Vec<crate::handoff::AgentClaimedEntry>,
    pub executed_step_defs: usize,
    pub total_iterations: usize,
    pub output_bytes_used: usize,
    pub created_at_epoch_sec: u64,
    pub updated_at_epoch_sec: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_at_epoch_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<ReceiptError>,
    #[serde(default)]
    pub wal_retained: bool,
    #[serde(default)]
    pub committed: bool,
    #[serde(default)]
    pub rolled_back: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockMetadata {
    pub schema: String,
    pub run_id: String,
    pub pid: u32,
    pub owner_nonce: u64,
    pub acquired_at_epoch_sec: u64,
    pub command: String,
    pub recovered_stale_lock: bool,
}

/// Exclusive OS kernel file-lock guard (`resume.lock`) for preventing concurrent mutations.
pub struct RunLockGuard {
    file: Option<File>,
    lock_path: PathBuf,
    pub recovered_stale_lock: bool,
}

impl RunLockGuard {
    pub fn acquire(run_dir: &Path, run_id: &str, command: &str) -> Result<Self, SkillError> {
        validate_run_id(run_id)?;
        reject_if_symlink(run_dir)?;
        let lock_path = run_dir.join(LOCK_FILE_NAME);
        reject_if_symlink(&lock_path)?;

        let mut file = retry_win_lock_io(|| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
        })
        .map_err(|e| {
            SkillError::StateError(format!("failed opening lock file for {run_id:?}: {e}"))
        })?;

        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(SkillError::LockContention(format!(
                    "run {run_id:?} is currently owned by another active process"
                )));
            }
            Err(TryLockError::Error(e)) => {
                return Err(SkillError::StateError(format!(
                    "failed acquiring lock on {run_id:?}: {e}"
                )));
            }
        }

        let mut existing = String::new();
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.read_to_string(&mut existing);
        let recovered_stale_lock = !existing.trim().is_empty();

        let meta = LockMetadata {
            schema: LOCK_SCHEMA_V1.to_string(),
            run_id: run_id.to_string(),
            pid: std::process::id(),
            owner_nonce: LOCK_NONCE.fetch_add(1, Ordering::Relaxed),
            acquired_at_epoch_sec: epoch_now_sec(),
            command: command.to_string(),
            recovered_stale_lock,
        };
        let bytes = serde_json::to_vec_pretty(&meta)
            .map_err(|e| SkillError::Execution(format!("failed serializing lock metadata: {e}")))?;

        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.set_len(0))
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .map_err(|e| {
                SkillError::StateError(format!("failed writing lock metadata for {run_id:?}: {e}"))
            })?;

        Ok(Self {
            file: Some(file),
            lock_path,
            recovered_stale_lock,
        })
    }
}

impl Drop for RunLockGuard {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.set_len(0);
            let _ = file.unlock();
            drop(file);
            let _ = retry_win_lock_io(|| match std::fs::remove_file(&self.lock_path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            });
        }
    }
}

#[derive(Clone, Debug)]
pub struct LockInspection {
    pub present: bool,
    pub metadata: Option<LockMetadata>,
}

/// Inspects `resume.lock` strictly read-only without creating, locking, or deleting it.
pub fn inspect_lock_readonly(run_dir: &Path) -> Result<LockInspection, SkillError> {
    let lock_path = run_dir.join(LOCK_FILE_NAME);
    match std::fs::symlink_metadata(&lock_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(SkillError::CapabilityDenied(format!(
                    "lock path {} is not a regular file",
                    lock_path.display()
                )));
            }
            let bytes = std::fs::read(&lock_path).unwrap_or_default();
            let parsed = serde_json::from_slice::<LockMetadata>(&bytes).ok();
            Ok(LockInspection {
                present: true,
                metadata: parsed,
            })
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(LockInspection {
            present: false,
            metadata: None,
        }),
        Err(e) => Err(SkillError::StateError(format!(
            "failed inspecting lock file {}: {e}",
            lock_path.display()
        ))),
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct RunStatusReport {
    pub schema: &'static str,
    pub run_id: String,
    pub status: RunStatus,
    pub skill_name: String,
    pub skill_dir: String,
    pub skill_fingerprint: String,
    pub next_step_index: usize,
    pub total_steps: usize,
    pub completed_steps: Vec<String>,
    pub skipped_steps: Vec<String>,
    pub failed_steps: Vec<String>,
    pub staged_files_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_handoff_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_step_id: Option<String>,
    pub lock_present: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_metadata: Option<LockMetadata>,
    pub wal_retained: bool,
    pub committed: bool,
    pub rolled_back: bool,
    pub created_at_epoch_sec: u64,
    pub updated_at_epoch_sec: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_at_epoch_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<ReceiptError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<serde_json::Value>,
}

fn retry_win_lock_io<T, F>(mut op: F) -> std::io::Result<T>
where
    F: FnMut() -> std::io::Result<T>,
{
    const BACKOFFS_MS: [u64; 4] = [10, 25, 50, 100];
    let mut attempt = 0;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err)
                if attempt < BACKOFFS_MS.len()
                    && (err.kind() == ErrorKind::PermissionDenied
                        || matches!(err.raw_os_error(), Some(5 | 32 | 33))) =>
            {
                std::thread::sleep(Duration::from_millis(BACKOFFS_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

fn reject_if_symlink(path: &Path) -> Result<(), SkillError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SkillError::CapabilityDenied(format!(
                    "refusing symlink in state store: {}",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(SkillError::StateError(format!(
            "failed inspecting path {}: {e}",
            path.display()
        ))),
    }
}

pub fn resolve_state_root_path(state_dir: Option<&Path>, cwd: &Path) -> PathBuf {
    match state_dir {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        Some(p) => cwd.join(p),
        None => cwd.join(DEFAULT_STATE_DIR_NAME),
    }
}

/// Ensures `<state_root>/runs/<run_id>` exists without symlinks and returns the run directory path.
pub fn ensure_run_dir(state_root: &Path, run_id: &str) -> Result<PathBuf, SkillError> {
    validate_run_id(run_id)?;
    if state_root.as_os_str().to_string_lossy().contains('\0') {
        return Err(SkillError::CapabilityDenied(
            "state directory cannot contain NUL bytes".into(),
        ));
    }
    let runs_dir = state_root.join("runs");
    let run_dir = runs_dir.join(run_id);
    std::fs::create_dir_all(&run_dir).map_err(|e| {
        SkillError::StateError(format!(
            "failed creating state directory {}: {e}",
            run_dir.display()
        ))
    })?;
    reject_if_symlink(state_root)?;
    reject_if_symlink(&runs_dir)?;
    reject_if_symlink(&run_dir)?;
    Ok(run_dir)
}

fn write_json_atomic<T: Serialize>(
    run_dir: &Path,
    file_name: &str,
    value: &T,
) -> Result<(), SkillError> {
    reject_if_symlink(run_dir)?;
    let target = run_dir.join(file_name);
    let tmp = run_dir.join(format!("{file_name}.tmp"));
    reject_if_symlink(&target)?;
    reject_if_symlink(&tmp)?;

    let json = serde_json::to_vec_pretty(value)
        .map_err(|e| SkillError::Execution(format!("failed serializing {file_name}: {e}")))?;

    let mut f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| {
            SkillError::StateError(format!("failed creating temp file {}: {e}", tmp.display()))
        })?;
    f.write_all(&json).map_err(|e| {
        SkillError::StateError(format!("failed writing temp file {}: {e}", tmp.display()))
    })?;
    f.sync_all().map_err(|e| {
        SkillError::StateError(format!("failed syncing temp file {}: {e}", tmp.display()))
    })?;
    drop(f);

    retry_win_lock_io(|| std::fs::rename(&tmp, &target)).map_err(|e| {
        SkillError::StateError(format!(
            "failed replacing state file {}: {e}",
            target.display()
        ))
    })?;
    Ok(())
}

pub fn save_state_atomic(run_dir: &Path, state: &mut RunState) -> Result<(), SkillError> {
    state.updated_at_epoch_sec = epoch_now_sec();
    write_json_atomic(run_dir, STATE_FILE_NAME, state)
}

pub fn save_pending_handoff_atomic(
    run_dir: &Path,
    pending: &PendingHandoff,
) -> Result<(), SkillError> {
    write_json_atomic(run_dir, PENDING_HANDOFF_FILE_NAME, pending)
}

pub fn remove_pending_handoff(run_dir: &Path) {
    let p = run_dir.join(PENDING_HANDOFF_FILE_NAME);
    let _ = retry_win_lock_io(|| match std::fs::remove_file(&p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    });
}

pub fn save_receipt_atomic(run_dir: &Path, receipt: &ExecutionReceipt) -> Result<(), SkillError> {
    write_json_atomic(run_dir, RECEIPT_FILE_NAME, receipt)
}

pub fn load_receipt_if_present(run_dir: &Path) -> Result<Option<serde_json::Value>, SkillError> {
    let p = run_dir.join(RECEIPT_FILE_NAME);
    match std::fs::symlink_metadata(&p) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_STATE_BYTES {
                return Err(SkillError::StateError(format!(
                    "invalid receipt artifact {}",
                    p.display()
                )));
            }
            let bytes = std::fs::read(&p).map_err(|e| {
                SkillError::StateError(format!("failed reading receipt {}: {e}", p.display()))
            })?;
            let val = serde_json::from_slice(&bytes).map_err(|e| {
                SkillError::StateError(format!("corrupt receipt JSON {}: {e}", p.display()))
            })?;
            Ok(Some(val))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SkillError::StateError(format!(
            "failed inspecting receipt {}: {e}",
            p.display()
        ))),
    }
}

/// Loads `state.json` and validates schema version, run_id, input integrity, staged paths, and pending handoffs.
pub fn load_and_validate_state(
    state_root: &Path,
    run_id: &str,
) -> Result<(PathBuf, RunState), SkillError> {
    validate_run_id(run_id)?;
    reject_if_symlink(state_root)?;
    let runs_dir = state_root.join("runs");
    reject_if_symlink(&runs_dir)?;
    let run_dir = runs_dir.join(run_id);
    reject_if_symlink(&run_dir)?;

    let state_path = run_dir.join(STATE_FILE_NAME);
    let meta = std::fs::symlink_metadata(&state_path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => SkillError::StateError(format!(
            "execution state not found for run {run_id:?} at {}",
            state_path.display()
        )),
        _ => SkillError::StateError(format!(
            "failed inspecting state file {}: {e}",
            state_path.display()
        )),
    })?;

    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(SkillError::CapabilityDenied(format!(
            "state file {} is not a regular file",
            state_path.display()
        )));
    }
    if meta.len() > MAX_STATE_BYTES {
        return Err(SkillError::StateError(format!(
            "state file {} exceeds 16 MiB size cap",
            state_path.display()
        )));
    }

    let bytes = std::fs::read(&state_path).map_err(|e| {
        SkillError::StateError(format!(
            "failed reading state {}: {e}",
            state_path.display()
        ))
    })?;
    let state: RunState = serde_json::from_slice(&bytes)
        .map_err(|e| SkillError::StateError(format!("malformed state JSON for {run_id:?}: {e}")))?;

    if state.schema != STATE_SCHEMA_V1 {
        return Err(SkillError::StateError(format!(
            "unsupported state schema {:?} (expected {STATE_SCHEMA_V1:?})",
            state.schema
        )));
    }
    if state.run_id != run_id {
        return Err(SkillError::StateError(format!(
            "state run_id {:?} does not match requested {run_id:?}",
            state.run_id
        )));
    }

    let actual_inputs_hash = compute_json_sha256(&state.inputs)?;
    if actual_inputs_hash != state.inputs_sha256 {
        return Err(SkillError::FingerprintMismatch(format!(
            "state inputs_sha256 mismatch for {run_id:?}: persisted inputs were modified"
        )));
    }

    for staged in &state.staged_files {
        validate_staged_part_filename(&staged.staged_rel)?;
        let norm_dest = normalize_relative_path(&staged.dest_rel)?;
        if norm_dest == "."
            || norm_dest
                .split('/')
                .any(|seg| seg == ".skillmchn-stage" || seg == ".skillmchn")
        {
            return Err(SkillError::StateError(format!(
                "state staged entry contains unsafe dest_rel {:?}",
                staged.dest_rel
            )));
        }
        if staged.grant_idx >= state.allowed_write_roots.len() {
            return Err(SkillError::StateError(format!(
                "state staged entry references out-of-range write grant {}",
                staged.grant_idx
            )));
        }
    }

    match (state.status, &state.pending_handoff) {
        (RunStatus::WaitingForAgent, Some(PendingHandoff::Agent(_)))
        | (RunStatus::WaitingForApproval, Some(PendingHandoff::Approval(_))) => {}
        (RunStatus::WaitingForAgent, _) | (RunStatus::WaitingForApproval, _) => {
            return Err(SkillError::StateError(format!(
                "paused run {run_id:?} is missing matching pending_handoff metadata"
            )));
        }
        _ => {}
    }

    Ok((run_dir, state))
}

/// Inspects persisted state, lock status, and receipt strictly read-only.
pub fn inspect_run_status(state_root: &Path, run_id: &str) -> Result<RunStatusReport, SkillError> {
    let (run_dir, state) = load_and_validate_state(state_root, run_id)?;
    let lock_info = inspect_lock_readonly(&run_dir)?;
    let receipt = load_receipt_if_present(&run_dir)?;

    let mut completed_steps = Vec::new();
    let mut skipped_steps = Vec::new();
    let mut failed_steps = Vec::new();
    for rec in &state.step_records {
        match rec.status {
            StepRecordStatus::Completed => completed_steps.push(rec.id.clone()),
            StepRecordStatus::Skipped => skipped_steps.push(rec.id.clone()),
            StepRecordStatus::Failed => failed_steps.push(rec.id.clone()),
            StepRecordStatus::InProgress => {}
        }
    }

    let (pending_handoff_kind, pending_step_id) = match &state.pending_handoff {
        Some(PendingHandoff::Agent(req)) => (Some("agent_handoff"), Some(req.step_id.clone())),
        Some(PendingHandoff::Approval(req)) => {
            (Some("approval_request"), Some(req.step_id.clone()))
        }
        None => (None, None),
    };

    Ok(RunStatusReport {
        schema: STATUS_SCHEMA_V1,
        run_id: state.run_id,
        status: state.status,
        skill_name: state.skill_name,
        skill_dir: state.skill_dir,
        skill_fingerprint: state.skill_fingerprint,
        next_step_index: state.next_step_index,
        total_steps: state.step_records.len(),
        completed_steps,
        skipped_steps,
        failed_steps,
        staged_files_count: state.staged_files.len(),
        pending_handoff_kind,
        pending_step_id,
        lock_present: lock_info.present,
        lock_metadata: lock_info.metadata,
        wal_retained: state.wal_retained,
        committed: state.committed,
        rolled_back: state.rolled_back,
        created_at_epoch_sec: state.created_at_epoch_sec,
        updated_at_epoch_sec: state.updated_at_epoch_sec,
        paused_at_epoch_sec: state.paused_at_epoch_sec,
        last_error: state.last_error,
        receipt,
    })
}
