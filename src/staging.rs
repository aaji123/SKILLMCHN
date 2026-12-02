use crate::capability::CapabilityManager;
use crate::error::SkillError;
use crate::path_norm::normalize_relative_path;
use crate::receipt::FileRecord;
use cap_std::fs::{Dir, File, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const STAGE_DIR_NAME: &str = ".skillmchn-stage";
pub const WAL_FILE_NAME: &str = "commit_wal.json";
pub const WAL_TMP_FILE_NAME: &str = "commit_wal.json.tmp";
pub const WAL_SCHEMA_V1: &str = "skillmchn/wal/v1";

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Generates a filename-safe unique run ID without adding external dependencies.
pub fn generate_run_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(
        "run_{:016x}_{:04x}_{:04x}",
        nanos as u64,
        std::process::id(),
        seq
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalStatus {
    Committing,
    Committed,
    RollingBack,
    RolledBack,
    RollbackFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalEntryState {
    Pending,
    Placed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalEntry {
    pub staged_rel: String,
    pub dest_rel: String,
    pub logical_path: String,
    pub bytes: u64,
    pub sha256: String,
    pub state: WalEntryState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitWal {
    pub schema: String,
    pub run_id: String,
    pub status: WalStatus,
    pub entries: Vec<WalEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Internal fault-injection hooks used by Milestone 3 recovery and rollback tests.
pub trait CommitHooks {
    fn before_wal_write(&self, _grant_idx: usize, _wal: &CommitWal) -> Result<(), SkillError> {
        Ok(())
    }
    fn after_wal_write(&self, _grant_idx: usize, _wal: &CommitWal) -> Result<(), SkillError> {
        Ok(())
    }
    fn before_entry_place(
        &self,
        _grant_idx: usize,
        _entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        Ok(())
    }
    fn after_entry_place(
        &self,
        _grant_idx: usize,
        _entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        Ok(())
    }
    fn before_rollback_entry(
        &self,
        _grant_idx: usize,
        _entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        Ok(())
    }
}

#[derive(Default)]
pub struct NoopCommitHooks;

impl CommitHooks for NoopCommitHooks {}

#[derive(Clone, Debug)]
pub struct StagedFileInfo {
    pub grant_idx: usize,
    pub staged_rel: String,
    pub dest_rel: String,
    pub logical_path: String,
    pub target: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

struct GrantStage {
    run_stage_dir: Dir,
    entries: Vec<StagedFileInfo>,
}

pub struct StagingManager {
    run_id: String,
    grants: BTreeMap<usize, GrantStage>,
    by_logical: HashMap<PathBuf, StagedFileInfo>,
    ordered_records: Vec<FileRecord>,
    committed: bool,
    rolled_back: bool,
    wal_retained: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub pre_wal_cleaned: usize,
    pub committed_cleaned: usize,
    pub rolled_back: usize,
    pub rollback_failed: usize,
    pub corrupt_wals: usize,
    pub warnings: Vec<String>,
}

fn is_retryable_win_lock(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

fn retry_on_win_lock<T, F>(mut op: F) -> std::io::Result<T>
where
    F: FnMut() -> std::io::Result<T>,
{
    const BACKOFFS_MS: [u64; 4] = [10, 25, 50, 100];
    let mut attempt = 0;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) if attempt < BACKOFFS_MS.len() && is_retryable_win_lock(&err) => {
                std::thread::sleep(Duration::from_millis(BACKOFFS_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

fn ensure_stage_root_safe(grant_dir: &Dir) -> Result<Dir, SkillError> {
    match grant_dir.symlink_metadata(STAGE_DIR_NAME) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(SkillError::CapabilityDenied(format!(
                    "{STAGE_DIR_NAME} is not a real directory inside write grant"
                )));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => match grant_dir.create_dir(STAGE_DIR_NAME) {
            Ok(()) => {}
            Err(ce) if ce.kind() == ErrorKind::AlreadyExists => {
                // Another concurrent run created `.skillmchn-stage`; re-verify it is not a symlink.
                let meta = grant_dir.symlink_metadata(STAGE_DIR_NAME).map_err(|err| {
                    SkillError::Execution(format!("failed to inspect staging root: {err}"))
                })?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(SkillError::CapabilityDenied(format!(
                        "{STAGE_DIR_NAME} is not a real directory inside write grant"
                    )));
                }
            }
            Err(err) => {
                return Err(SkillError::Execution(format!(
                    "failed to create staging root: {err}"
                )));
            }
        },
        Err(e) => {
            return Err(SkillError::Execution(format!(
                "failed to inspect staging root: {e}"
            )));
        }
    }
    grant_dir
        .open_dir(STAGE_DIR_NAME)
        .map_err(|e| SkillError::Execution(format!("failed to open staging root: {e}")))
}

fn write_wal_durable(run_dir: &Dir, wal: &CommitWal) -> Result<(), SkillError> {
    let json = serde_json::to_vec_pretty(wal)
        .map_err(|e| SkillError::Execution(format!("failed to serialize commit WAL: {e}")))?;
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    let mut tmp = run_dir
        .open_with(WAL_TMP_FILE_NAME, &opts)
        .map_err(|e| SkillError::Execution(format!("failed to create temporary WAL file: {e}")))?;
    tmp.write_all(&json)
        .map_err(|e| SkillError::Execution(format!("failed to write temporary WAL: {e}")))?;
    tmp.sync_all()
        .map_err(|e| SkillError::Execution(format!("failed to sync temporary WAL: {e}")))?;
    drop(tmp);

    retry_on_win_lock(|| run_dir.rename(WAL_TMP_FILE_NAME, run_dir, WAL_FILE_NAME))
        .map_err(|e| SkillError::Execution(format!("failed to commit WAL rename: {e}")))?;
    Ok(())
}

fn copy_staged_create_new(
    run_dir: &Dir,
    staged_rel: &str,
    grant_dir: &Dir,
    dest_rel: &str,
) -> Result<(), (bool, SkillError)> {
    if let Some(parent) = Path::new(dest_rel).parent() {
        let parent_str = parent.to_string_lossy().replace('\\', "/");
        if !parent_str.is_empty() && parent_str != "." {
            grant_dir.create_dir_all(&parent_str).map_err(|e| {
                let err = if e.kind() == ErrorKind::PermissionDenied {
                    SkillError::CapabilityDenied(format!(
                        "permission denied creating parent directories for {dest_rel:?}: {e}"
                    ))
                } else {
                    SkillError::Execution(format!(
                        "failed to create parent directories for {dest_rel:?}: {e}"
                    ))
                };
                (false, err)
            })?;
        }
    }

    let mut src = run_dir.open(staged_rel).map_err(|e| {
        (
            false,
            SkillError::Execution(format!("failed to reopen staged file: {e}")),
        )
    })?;

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    let mut dst = grant_dir.open_with(dest_rel, &opts).map_err(|e| {
        let err = if e.kind() == ErrorKind::AlreadyExists {
            SkillError::Execution(format!(
                "concurrent modification detected: destination {dest_rel:?} already exists"
            ))
        } else if e.kind() == ErrorKind::PermissionDenied {
            SkillError::CapabilityDenied(format!(
                "permission denied creating destination {dest_rel:?}: {e}"
            ))
        } else {
            SkillError::Execution(format!("failed to create destination {dest_rel:?}: {e}"))
        };
        (false, err)
    })?;

    // Destination file was created exclusively by this run (`create_new(true)`); any
    // subsequent failure must treat the destination as placed so rollback removes it.
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = src.read(&mut buf).map_err(|e| {
            (
                true,
                SkillError::Execution(format!("failed reading staged data: {e}")),
            )
        })?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).map_err(|e| {
            (
                true,
                SkillError::Execution(format!("failed writing destination {dest_rel:?}: {e}")),
            )
        })?;
    }
    dst.sync_all().map_err(|e| {
        (
            true,
            SkillError::Execution(format!("failed syncing destination {dest_rel:?}: {e}")),
        )
    })?;
    Ok(())
}

fn remove_file_with_retry(dir: &Dir, rel: &str) -> Result<(), std::io::Error> {
    match retry_on_win_lock(|| dir.remove_file(rel)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn cleanup_run_stage_dir(grant_dir: &Dir, run_id: &str) -> Result<(), std::io::Error> {
    let stage_root = match grant_dir.open_dir(STAGE_DIR_NAME) {
        Ok(d) => d,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    match retry_on_win_lock(|| stage_root.remove_dir_all(run_id)) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // Drop open handle to `.skillmchn-stage` before attempting to remove it on Windows.
    drop(stage_root);
    let _ = retry_on_win_lock(|| grant_dir.remove_dir(STAGE_DIR_NAME));
    Ok(())
}

impl StagingManager {
    pub fn new(run_id: String) -> Self {
        Self {
            run_id,
            grants: BTreeMap::new(),
            by_logical: HashMap::new(),
            ordered_records: Vec::new(),
            committed: false,
            rolled_back: false,
            wal_retained: false,
        }
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn staged_file_count(&self) -> usize {
        self.ordered_records.len()
    }

    pub fn files_written(&self) -> &[FileRecord] {
        &self.ordered_records
    }

    pub fn is_committed(&self) -> bool {
        self.committed
    }

    pub fn is_rolled_back(&self) -> bool {
        self.rolled_back
    }

    pub fn is_wal_retained(&self) -> bool {
        self.wal_retained
    }

    /// Stages `content` for create-only `fs.write_text` into `.skillmchn-stage/<run_id>/`.
    pub fn stage_write_text(
        &mut self,
        caps: &CapabilityManager,
        raw_path: &str,
        content: &str,
    ) -> Result<(String, u64, String), SkillError> {
        let (grant_idx, grant_dir, dest_rel, target) = caps.resolve_for_write(raw_path)?;

        if self.by_logical.contains_key(&target) {
            return Err(SkillError::Execution(format!(
                "refusing to overwrite already-staged destination {dest_rel:?} (create-only mode in 0.1.0)"
            )));
        }

        // Pre-check destination existence without following symlinks outside grant.
        match grant_dir.symlink_metadata(&dest_rel) {
            Ok(_) => {
                return Err(SkillError::Execution(format!(
                    "refusing to overwrite existing file {dest_rel:?} (capabilities.filesystem.overwrite is false)"
                )));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                return Err(SkillError::CapabilityDenied(format!(
                    "permission denied checking destination {dest_rel:?}: {e}"
                )));
            }
            Err(e) => {
                return Err(SkillError::Execution(format!(
                    "failed to inspect destination {dest_rel:?}: {e}"
                )));
            }
        }

        let grant_stage = if let Some(existing) = self.grants.get_mut(&grant_idx) {
            existing
        } else {
            let stage_root = ensure_stage_root_safe(grant_dir)?;
            stage_root.create_dir_all(&self.run_id).map_err(|e| {
                SkillError::Execution(format!("failed to create run staging dir: {e}"))
            })?;
            let run_stage_dir = stage_root.open_dir(&self.run_id).map_err(|e| {
                SkillError::Execution(format!("failed to open run staging dir: {e}"))
            })?;
            self.grants.insert(
                grant_idx,
                GrantStage {
                    run_stage_dir,
                    entries: Vec::new(),
                },
            );
            self.grants.get_mut(&grant_idx).expect("just inserted")
        };

        let staged_rel = format!("f_{:04}.part", grant_stage.entries.len());
        let bytes_slice = content.as_bytes();
        let bytes = bytes_slice.len() as u64;
        let sha256 = format!("sha256:{:x}", Sha256::digest(bytes_slice));

        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        let mut staged_file = grant_stage
            .run_stage_dir
            .open_with(&staged_rel, &opts)
            .map_err(|e| SkillError::Execution(format!("failed creating staged file: {e}")))?;
        staged_file
            .write_all(bytes_slice)
            .map_err(|e| SkillError::Execution(format!("failed writing staged file: {e}")))?;
        staged_file
            .sync_all()
            .map_err(|e| SkillError::Execution(format!("failed syncing staged file: {e}")))?;

        let logical_display = target.to_string_lossy().replace('\\', "/");
        let info = StagedFileInfo {
            grant_idx,
            staged_rel,
            dest_rel,
            logical_path: logical_display.clone(),
            target: target.clone(),
            bytes,
            sha256: sha256.clone(),
        };

        grant_stage.entries.push(info.clone());
        self.by_logical.insert(target, info);
        self.ordered_records.push(FileRecord {
            path: logical_display.clone(),
            bytes,
            sha256: sha256.clone(),
        });

        Ok((logical_display, bytes, sha256))
    }

    /// Read-your-own-writes helper: returns staged file metadata if `logical_path` was staged in this run.
    pub fn lookup_staged(&self, logical_path: &Path) -> Option<&StagedFileInfo> {
        self.by_logical.get(logical_path)
    }

    /// Read-your-own-writes helper for `exists()`: true if `logical_path` is a staged file or parent dir of one.
    pub fn exists_staged(&self, logical_path: &Path) -> bool {
        if self.by_logical.contains_key(logical_path) {
            return true;
        }
        self.by_logical.keys().any(|p| p.starts_with(logical_path))
    }

    /// Opens a staged file from `.skillmchn-stage/<run_id>/` via `cap-std` for read-your-own-writes ops.
    pub fn open_staged_file(
        &self,
        logical_path: &Path,
    ) -> Result<Option<(File, &StagedFileInfo)>, SkillError> {
        let Some(info) = self.by_logical.get(logical_path) else {
            return Ok(None);
        };
        let stage = self
            .grants
            .get(&info.grant_idx)
            .ok_or_else(|| SkillError::Execution("missing grant stage handle".into()))?;
        let file = stage
            .run_stage_dir
            .open(&info.staged_rel)
            .map_err(|e| SkillError::Execution(format!("failed opening staged file: {e}")))?;
        Ok(Some((file, info)))
    }

    /// Cleans up pre-commit staged files (before any destination placement began).
    pub fn rollback_pre_commit(&mut self, caps: &CapabilityManager) {
        if self.grants.is_empty() {
            return;
        }
        let grant_ids: Vec<usize> = self.grants.keys().copied().collect();
        // Drop all open `run_stage_dir` handles before removing directories on Windows.
        self.grants.clear();
        let mut all_cleaned = true;
        for grant_idx in grant_ids {
            if let Some(grant_dir) = caps.write_grant_dir(grant_idx) {
                if cleanup_run_stage_dir(grant_dir, &self.run_id).is_err() {
                    all_cleaned = false;
                }
            }
        }
        self.rolled_back = true;
        self.wal_retained = !all_cleaned;
    }

    /// Commits all staged files with WAL-before-move durability and automatic rollback on failure.
    pub fn commit_with_hooks(
        &mut self,
        caps: &CapabilityManager,
        hooks: &dyn CommitHooks,
    ) -> Result<(), SkillError> {
        if self.ordered_records.is_empty() {
            return Ok(());
        }

        let grant_ids: Vec<usize> = self.grants.keys().copied().collect();
        let mut grant_wals: BTreeMap<usize, CommitWal> = BTreeMap::new();
        let mut placed_grants: Vec<usize> = Vec::new();

        for grant_idx in grant_ids {
            let grant_dir = caps
                .write_grant_dir(grant_idx)
                .ok_or_else(|| SkillError::Execution("missing write grant directory".into()))?;
            let entries = &self.grants[&grant_idx].entries;

            let wal_entries: Vec<WalEntry> = entries
                .iter()
                .map(|e| WalEntry {
                    staged_rel: e.staged_rel.clone(),
                    dest_rel: e.dest_rel.clone(),
                    logical_path: e.logical_path.clone(),
                    bytes: e.bytes,
                    sha256: e.sha256.clone(),
                    state: WalEntryState::Pending,
                })
                .collect();

            let mut wal = CommitWal {
                schema: WAL_SCHEMA_V1.to_string(),
                run_id: self.run_id.clone(),
                status: WalStatus::Committing,
                entries: wal_entries,
                last_error: None,
            };

            if let Err(err) = hooks.before_wal_write(grant_idx, &wal) {
                return self.rollback_after_failure(
                    caps,
                    &mut grant_wals,
                    &placed_grants,
                    grant_idx,
                    None,
                    hooks,
                    err,
                );
            }

            {
                let run_dir = &self.grants[&grant_idx].run_stage_dir;
                if let Err(err) = write_wal_durable(run_dir, &wal) {
                    return self.rollback_after_failure(
                        caps,
                        &mut grant_wals,
                        &placed_grants,
                        grant_idx,
                        None,
                        hooks,
                        err,
                    );
                }
            }

            if let Err(err) = hooks.after_wal_write(grant_idx, &wal) {
                return self.rollback_after_failure(
                    caps,
                    &mut grant_wals,
                    &placed_grants,
                    grant_idx,
                    Some(&mut wal),
                    hooks,
                    err,
                );
            }

            for entry_idx in 0..wal.entries.len() {
                if let Err(err) =
                    hooks.before_entry_place(grant_idx, entry_idx, &wal.entries[entry_idx])
                {
                    return self.rollback_after_failure(
                        caps,
                        &mut grant_wals,
                        &placed_grants,
                        grant_idx,
                        Some(&mut wal),
                        hooks,
                        err,
                    );
                }

                let dest_rel = wal.entries[entry_idx].dest_rel.clone();
                let staged_rel = wal.entries[entry_idx].staged_rel.clone();
                let copy_res = {
                    let run_dir = &self.grants[&grant_idx].run_stage_dir;
                    copy_staged_create_new(run_dir, &staged_rel, grant_dir, &dest_rel)
                };

                if let Err((dest_created, err)) = copy_res {
                    if dest_created {
                        wal.entries[entry_idx].state = WalEntryState::Placed;
                        let run_dir = &self.grants[&grant_idx].run_stage_dir;
                        let _ = write_wal_durable(run_dir, &wal);
                    }
                    return self.rollback_after_failure(
                        caps,
                        &mut grant_wals,
                        &placed_grants,
                        grant_idx,
                        Some(&mut wal),
                        hooks,
                        err,
                    );
                }

                wal.entries[entry_idx].state = WalEntryState::Placed;
                {
                    let run_dir = &self.grants[&grant_idx].run_stage_dir;
                    if let Err(err) = write_wal_durable(run_dir, &wal) {
                        return self.rollback_after_failure(
                            caps,
                            &mut grant_wals,
                            &placed_grants,
                            grant_idx,
                            Some(&mut wal),
                            hooks,
                            err,
                        );
                    }
                }

                if let Err(err) =
                    hooks.after_entry_place(grant_idx, entry_idx, &wal.entries[entry_idx])
                {
                    return self.rollback_after_failure(
                        caps,
                        &mut grant_wals,
                        &placed_grants,
                        grant_idx,
                        Some(&mut wal),
                        hooks,
                        err,
                    );
                }
            }

            wal.status = WalStatus::Committed;
            {
                let run_dir = &self.grants[&grant_idx].run_stage_dir;
                write_wal_durable(run_dir, &wal)?;
            }
            grant_wals.insert(grant_idx, wal);
            placed_grants.push(grant_idx);
        }

        // Drop all open `run_stage_dir` handles before removing staging directories on Windows.
        self.grants.clear();
        for grant_idx in placed_grants {
            if let Some(grant_dir) = caps.write_grant_dir(grant_idx) {
                let _ = cleanup_run_stage_dir(grant_dir, &self.run_id);
            }
        }
        self.committed = true;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn rollback_after_failure(
        &mut self,
        caps: &CapabilityManager,
        prior_wals: &mut BTreeMap<usize, CommitWal>,
        prior_grants: &[usize],
        current_grant: usize,
        current_wal: Option<&mut CommitWal>,
        hooks: &dyn CommitHooks,
        cause: SkillError,
    ) -> Result<(), SkillError> {
        let mut rollback_errors: Vec<String> = Vec::new();

        if let Some(wal) = current_wal {
            if let Some(stage) = self.grants.remove(&current_grant) {
                if let Err(e) = rollback_single_grant(
                    caps,
                    stage.run_stage_dir,
                    current_grant,
                    &self.run_id,
                    wal,
                    hooks,
                ) {
                    rollback_errors.push(e);
                    self.wal_retained = true;
                }
            }
        } else {
            self.grants.remove(&current_grant);
            if let Some(grant_dir) = caps.write_grant_dir(current_grant) {
                let _ = cleanup_run_stage_dir(grant_dir, &self.run_id);
            }
        }

        for &prev_grant in prior_grants.iter().rev() {
            if let Some(wal) = prior_wals.get_mut(&prev_grant) {
                if let Some(stage) = self.grants.remove(&prev_grant) {
                    if let Err(e) = rollback_single_grant(
                        caps,
                        stage.run_stage_dir,
                        prev_grant,
                        &self.run_id,
                        wal,
                        hooks,
                    ) {
                        rollback_errors.push(e);
                        self.wal_retained = true;
                    }
                }
            }
        }

        if rollback_errors.is_empty() {
            self.rolled_back = true;
            Err(SkillError::CommitRolledBack(format!(
                "{cause}; all placed files rolled back"
            )))
        } else {
            self.rolled_back = false;
            Err(SkillError::CommitFailed(format!(
                "{cause}; rollback failed and WAL preserved: {}",
                rollback_errors.join("; ")
            )))
        }
    }
}

fn rollback_single_grant(
    caps: &CapabilityManager,
    run_dir: Dir,
    grant_idx: usize,
    run_id: &str,
    wal: &mut CommitWal,
    hooks: &dyn CommitHooks,
) -> Result<(), String> {
    let Some(grant_dir) = caps.write_grant_dir(grant_idx) else {
        return Err(format!("missing write grant {grant_idx} during rollback"));
    };

    wal.status = WalStatus::RollingBack;
    if let Err(e) = write_wal_durable(&run_dir, wal) {
        return Err(format!("failed to persist rolling_back WAL: {e}"));
    }

    for idx in (0..wal.entries.len()).rev() {
        if wal.entries[idx].state != WalEntryState::Placed {
            continue;
        }
        if let Err(e) = hooks.before_rollback_entry(grant_idx, idx, &wal.entries[idx]) {
            wal.status = WalStatus::RollbackFailed;
            wal.last_error = Some(e.to_string());
            let _ = write_wal_durable(&run_dir, wal);
            return Err(e.to_string());
        }
        let dest_rel = wal.entries[idx].dest_rel.clone();
        if let Err(e) = remove_file_with_retry(grant_dir, &dest_rel) {
            let msg = format!("failed removing placed destination {dest_rel:?}: {e}");
            wal.status = WalStatus::RollbackFailed;
            wal.last_error = Some(msg.clone());
            let _ = write_wal_durable(&run_dir, wal);
            return Err(msg);
        }
        wal.entries[idx].state = WalEntryState::Removed;
    }

    wal.status = WalStatus::RolledBack;
    wal.last_error = None;
    if let Err(e) = write_wal_durable(&run_dir, wal) {
        return Err(format!("failed to persist rolled_back WAL: {e}"));
    }

    // Drop open handle to `<run_id>` before removing the staging directory on Windows.
    drop(run_dir);
    if let Err(e) = cleanup_run_stage_dir(grant_dir, run_id) {
        let msg = format!("failed cleaning staging dir after rollback: {e}");
        return Err(msg);
    }

    Ok(())
}

fn validate_wal_dest_rel(dest_rel: &str) -> Result<String, SkillError> {
    let norm = normalize_relative_path(dest_rel)?;
    if norm == "."
        || norm
            .split('/')
            .any(|seg| seg == STAGE_DIR_NAME || seg == ".skillmchn")
    {
        return Err(SkillError::CapabilityDenied(format!(
            "WAL contains unsafe destination path {dest_rel:?}"
        )));
    }
    Ok(norm)
}

/// Scans `<grant_dir>/.skillmchn-stage/` and completes or rolls back interrupted commits safely.
pub fn recover_incomplete_transactions(grant_dir: &Dir) -> Result<RecoveryReport, SkillError> {
    let mut report = RecoveryReport::default();
    let stage_root = match grant_dir.open_dir(STAGE_DIR_NAME) {
        Ok(d) => d,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(report),
        Err(e) => {
            return Err(SkillError::Execution(format!(
                "failed opening {STAGE_DIR_NAME} for recovery: {e}"
            )));
        }
    };

    let entries = stage_root
        .entries()
        .map_err(|e| SkillError::Execution(format!("failed listing {STAGE_DIR_NAME}: {e}")))?;

    let mut run_ids = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        run_ids.push(entry.file_name().to_string_lossy().into_owned());
    }

    for run_id in run_ids {
        let Ok(run_dir) = stage_root.open_dir(&run_id) else {
            continue;
        };

        let wal_bytes = match run_dir.read(WAL_FILE_NAME) {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // Interrupted before WAL creation; drop handle then delete staging dir.
                drop(run_dir);
                let _ = retry_on_win_lock(|| stage_root.remove_dir_all(&run_id));
                report.pre_wal_cleaned += 1;
                continue;
            }
            Err(e) => {
                report.corrupt_wals += 1;
                report.warnings.push(format!(
                    "could not read WAL for {run_id}; preserving staging dir: {e}"
                ));
                continue;
            }
        };

        let mut wal: CommitWal = match serde_json::from_slice(&wal_bytes) {
            Ok(w) => w,
            Err(e) => {
                report.corrupt_wals += 1;
                report.warnings.push(format!(
                    "malformed WAL in {run_id}; preserving evidence untouched: {e}"
                ));
                continue;
            }
        };

        if wal.schema != WAL_SCHEMA_V1 {
            report.corrupt_wals += 1;
            report.warnings.push(format!(
                "unknown WAL schema {:?} in {run_id}; preserving evidence untouched",
                wal.schema
            ));
            continue;
        }

        // Validate every WAL destination path before touching anything in grant_dir.
        let mut unsafe_wal = None;
        for w_entry in &wal.entries {
            if let Err(e) = validate_wal_dest_rel(&w_entry.dest_rel) {
                unsafe_wal = Some(e.to_string());
                break;
            }
        }
        if let Some(reason) = unsafe_wal {
            report.corrupt_wals += 1;
            report.warnings.push(format!(
                "rejected unsafe WAL destination in {run_id}; preserving evidence: {reason}"
            ));
            continue;
        }

        match wal.status {
            WalStatus::Committed => {
                drop(run_dir);
                if retry_on_win_lock(|| stage_root.remove_dir_all(&run_id)).is_ok() {
                    report.committed_cleaned += 1;
                } else {
                    report
                        .warnings
                        .push(format!("committed run {run_id} cleanup deferred (locked)"));
                }
            }
            WalStatus::RolledBack => {
                drop(run_dir);
                if retry_on_win_lock(|| stage_root.remove_dir_all(&run_id)).is_ok() {
                    report.rolled_back += 1;
                } else {
                    report.rollback_failed += 1;
                }
            }
            WalStatus::Committing | WalStatus::RollingBack | WalStatus::RollbackFailed => {
                wal.status = WalStatus::RollingBack;
                let _ = write_wal_durable(&run_dir, &wal);

                let mut failed = false;
                for idx in (0..wal.entries.len()).rev() {
                    if wal.entries[idx].state != WalEntryState::Placed {
                        continue;
                    }
                    let safe_dest = match validate_wal_dest_rel(&wal.entries[idx].dest_rel) {
                        Ok(d) => d,
                        Err(e) => {
                            failed = true;
                            report.warnings.push(e.to_string());
                            break;
                        }
                    };
                    if let Err(e) = remove_file_with_retry(grant_dir, &safe_dest) {
                        let msg =
                            format!("recovery failed removing {safe_dest:?} for {run_id}: {e}");
                        wal.status = WalStatus::RollbackFailed;
                        wal.last_error = Some(msg.clone());
                        let _ = write_wal_durable(&run_dir, &wal);
                        report.warnings.push(msg);
                        failed = true;
                        break;
                    }
                    wal.entries[idx].state = WalEntryState::Removed;
                }

                if failed {
                    report.rollback_failed += 1;
                    continue;
                }

                wal.status = WalStatus::RolledBack;
                wal.last_error = None;
                let _ = write_wal_durable(&run_dir, &wal);
                drop(run_dir);
                if retry_on_win_lock(|| stage_root.remove_dir_all(&run_id)).is_ok() {
                    report.rolled_back += 1;
                } else {
                    report.rollback_failed += 1;
                }
            }
        }
    }

    drop(stage_root);
    let _ = retry_on_win_lock(|| grant_dir.remove_dir(STAGE_DIR_NAME));

    Ok(report)
}
