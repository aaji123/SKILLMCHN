use clap::Parser;
use skillmchn::cli::{run_cli, Cli};
use skillmchn::staging::{
    recover_incomplete_transactions, CommitHooks, CommitWal, WalEntry, WalEntryState, WalStatus,
    STAGE_DIR_NAME, WAL_FILE_NAME, WAL_SCHEMA_V1,
};
use skillmchn::types::Value;
use skillmchn::{
    execute_package, execute_package_with_hooks, load_skill_package, run_with_receipt, HostPolicy,
    RunOptions, SkillError,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{SystemTime, UNIX_EPOCH};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("skillmchn_m3_test_{label}_{nanos}_{seq}"));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name)
}

fn write_test_skill(dir: &Path, name: &str, yaml: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Milestone 3 test skill {name}.\n---\n# {name}\n"),
    )
    .unwrap();
    fs::write(dir.join("skillmchn.yaml"), yaml).unwrap();
}

struct FailBeforeWal;
impl CommitHooks for FailBeforeWal {
    fn before_wal_write(&self, _grant_idx: usize, _wal: &CommitWal) -> Result<(), SkillError> {
        Err(SkillError::Execution("injected failure before WAL".into()))
    }
}

struct FailAfterWal;
impl CommitHooks for FailAfterWal {
    fn after_wal_write(&self, _grant_idx: usize, _wal: &CommitWal) -> Result<(), SkillError> {
        Err(SkillError::Execution("injected failure after WAL".into()))
    }
}

struct FailAfterEntry0;
impl CommitHooks for FailAfterEntry0 {
    fn after_entry_place(
        &self,
        _grant_idx: usize,
        entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        if entry_idx == 0 {
            return Err(SkillError::Execution(
                "injected crash after placing first entry".into(),
            ));
        }
        Ok(())
    }
}

struct BarrierBeforeEntry0 {
    barrier: Arc<Barrier>,
}
impl CommitHooks for BarrierBeforeEntry0 {
    fn before_entry_place(
        &self,
        _grant_idx: usize,
        entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        if entry_idx == 0 {
            self.barrier.wait();
        }
        Ok(())
    }
}

struct LockOnAfterEntry0 {
    grant_dir: PathBuf,
    target_rel: String,
    #[cfg(windows)]
    held: std::sync::Mutex<Option<std::fs::File>>,
}

impl CommitHooks for LockOnAfterEntry0 {
    fn after_entry_place(
        &self,
        _grant_idx: usize,
        entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        if entry_idx == 0 {
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                // Windows FILE_SHARE_READ (1) prevents deletion while handle stays open.
                let f = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(self.grant_dir.join(&self.target_rel))
                    .map_err(SkillError::Io)?;
                *self.held.lock().unwrap() = Some(f);
            }
            return Err(SkillError::Execution(
                "injected failure while file 1 is locked".into(),
            ));
        }
        Ok(())
    }
}

struct FailDuringRollback;
impl CommitHooks for FailDuringRollback {
    fn after_entry_place(
        &self,
        _grant_idx: usize,
        entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        if entry_idx == 0 {
            return Err(SkillError::Execution(
                "injected commit failure after first file".into(),
            ));
        }
        Ok(())
    }

    fn before_rollback_entry(
        &self,
        _grant_idx: usize,
        _entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        Err(SkillError::Execution("injected rollback failure".into()))
    }
}

#[test]
fn hello_checksum_end_to_end_and_cli_receipt_json() {
    let tmp = TempDirGuard::new("hello_checksum");
    let src_dir = tmp.path().join("src");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&out_dir).unwrap();
    let input_file = src_dir.join("payload.txt");
    fs::write(&input_file, b"skillmchn-m3-checksum").unwrap();
    let out_file = out_dir.join("checksum.txt");

    let pkg = load_skill_package(&repo_example("hello-checksum")).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "file".into(),
        Value::Path(input_file.to_string_lossy().into_owned()),
    );
    inputs.insert(
        "out_file".into(),
        Value::Path(out_file.to_string_lossy().into_owned()),
    );

    let receipt = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![src_dir.clone()],
                allowed_write: vec![out_dir.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();

    assert!(receipt.is_ok());
    assert_eq!(receipt.schema, "skillmchn/receipt/v1");
    assert_eq!(receipt.status, "completed");
    assert_eq!(receipt.runtime_observed.skill.name, "hello-checksum");
    assert_eq!(
        receipt
            .runtime_observed
            .policy_enforcement
            .capability_sandbox,
        "enforced"
    );
    assert_eq!(
        receipt
            .runtime_observed
            .policy_enforcement
            .create_only_writes,
        "enforced"
    );
    assert_eq!(
        receipt.runtime_observed.policy_enforcement.preconditions,
        "validated"
    );
    assert_eq!(
        receipt.runtime_observed.policy_enforcement.postconditions,
        "validated"
    );
    assert_eq!(receipt.runtime_observed.files_written.len(), 1);
    assert!(receipt.runtime_observed.staging.committed);
    assert!(!receipt.runtime_observed.staging.rolled_back);
    assert!(!receipt.runtime_observed.staging.wal_retained);
    assert_eq!(receipt.runtime_observed.staging.staged_files, 1);
    assert!(receipt.agent_claimed.handoffs.is_empty());

    let serialized = serde_json::to_string_pretty(&receipt).unwrap();
    assert!(!serialized.contains("proven"));
    assert!(serialized.contains("\"runtime_observed\""));
    assert!(serialized.contains("\"operation_reported\""));
    assert!(serialized.contains("\"agent_claimed\""));

    let digest = match receipt.operation_reported.outputs.get("sha256").unwrap() {
        Value::String(s) => s.clone(),
        other => panic!("expected sha256 string output, got {other:?}"),
    };
    assert!(digest.starts_with("sha256:"));
    assert_eq!(fs::read_to_string(&out_file).unwrap(), digest);
    assert!(!out_dir.join(STAGE_DIR_NAME).exists());

    // CLI `run --json` to a fresh destination returns exit 0.
    let cli_out = out_dir.join("checksum_cli.txt");
    let cli = Cli::try_parse_from([
        "skillmchn",
        "run",
        repo_example("hello-checksum").to_str().unwrap(),
        "--input",
        &format!("file={}", input_file.display()),
        "--input",
        &format!("out_file={}", cli_out.display()),
        "--allow-read",
        src_dir.to_str().unwrap(),
        "--allow-write",
        out_dir.to_str().unwrap(),
        "--state-dir",
        tmp.path().join("state").to_str().unwrap(),
        "--json",
    ])
    .unwrap();
    assert_eq!(run_cli(cli), 0);
    assert_eq!(fs::read_to_string(&cli_out).unwrap(), digest);
    assert!(!out_dir.join(STAGE_DIR_NAME).exists());
}

#[test]
fn read_your_own_writes_before_commit_and_glob_excludes_staging() {
    let tmp = TempDirGuard::new("ryow");
    let ws = tmp.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("seed.txt"), b"seed").unwrap();
    fs::create_dir_all(ws.join(".skillmchn/runs")).unwrap();
    fs::write(ws.join(".skillmchn/runs/ignore.txt"), b"hidden").unwrap();

    let skill_dir = tmp.path().join("ryow-skill");
    write_test_skill(
        &skill_dir,
        "ryow-skill",
        r#"schema: skillmchn/v1
inputs:
  root: { type: path, required: true }
  target: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.root }]
    write: [{ ref: input.root }]
    overwrite: false
workflow:
  - id: stage_file
    op: fs.write_text
    inputs:
      path: { ref: input.target }
      content: "staged-payload"
  - id: stat_staged
    op: fs.stat
    inputs: { path: { ref: input.target } }
  - id: read_staged
    op: fs.read_text
    inputs: { path: { ref: input.target } }
  - id: hash_staged
    op: fs.sha256
    inputs: { path: { ref: input.target } }
  - id: list_root
    op: fs.glob
    inputs:
      root: { ref: input.root }
      pattern: "**/*"
  - id: check_staged
    assert:
      condition:
        and:
          - { eq: [{ ref: step.stat_staged.exists }, true] }
          - { eq: [{ ref: step.stat_staged.size_bytes }, 14] }
          - { eq: [{ ref: step.read_staged.content }, "staged-payload"] }
          - { exists: { ref: input.target } }
      message: "Read-your-own-writes failed before commit"
postconditions:
  - condition: { exists: { ref: input.target } }
    message: "Target must exist in staged workspace"
outputs:
  content: { ref: step.read_staged.content }
  sha256: { ref: step.hash_staged.sha256 }
  glob_count: { ref: step.list_root.count }
"#,
    );

    let target = ws.join("nested/deep/note.txt");
    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "root".into(),
        Value::Path(ws.to_string_lossy().into_owned()),
    );
    inputs.insert(
        "target".into(),
        Value::Path(target.to_string_lossy().into_owned()),
    );

    let receipt = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();

    assert!(receipt.is_ok());
    assert_eq!(
        receipt.operation_reported.outputs.get("content"),
        Some(&Value::String("staged-payload".into()))
    );
    // Only seed.txt existed on disk during glob; `.skillmchn` and `.skillmchn-stage` are excluded.
    assert_eq!(
        receipt.operation_reported.outputs.get("glob_count"),
        Some(&Value::Integer(1))
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "staged-payload");
    assert!(!ws.join(STAGE_DIR_NAME).exists());
}

#[test]
fn refuses_overwrite_existing_file_and_duplicate_staged_dest() {
    let tmp = TempDirGuard::new("collision");
    let ws = tmp.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let existing = ws.join("existing.txt");
    let first = ws.join("first.txt");
    fs::write(&existing, b"ORIGINAL").unwrap();

    // 1) First writes `first.txt`, second tries to overwrite `existing.txt` -> rolls back `first.txt`.
    let skill_collide = tmp.path().join("collide-skill");
    write_test_skill(
        &skill_collide,
        "collide-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: w1
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "first.txt"] }
      content: "should-roll-back"
  - id: w2
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "existing.txt"] }
      content: "OVERWRITE"
"#,
    );

    let pkg = load_skill_package(&skill_collide).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    let (receipt, err) = run_with_receipt(
        &pkg,
        &RunOptions {
            inputs: inputs.clone(),
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();

    let err = err.unwrap();
    assert_eq!(err.exit_code(), 1);
    assert_eq!(receipt.status, "rolled_back");
    assert!(receipt.runtime_observed.staging.rolled_back);
    assert_eq!(fs::read_to_string(&existing).unwrap(), "ORIGINAL");
    assert!(!first.exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());

    // 2) Duplicate write to same destination in one workflow -> rejected + rolled back.
    let skill_dup = tmp.path().join("dup-skill");
    write_test_skill(
        &skill_dup,
        "dup-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: w1
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "dup.txt"] }
      content: "one"
  - id: w2
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "dup.txt"] }
      content: "two"
"#,
    );
    let pkg_dup = load_skill_package(&skill_dup).unwrap();
    let (dup_receipt, dup_err) = run_with_receipt(
        &pkg_dup,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();
    assert_eq!(dup_err.unwrap().exit_code(), 1);
    assert_eq!(dup_receipt.status, "rolled_back");
    assert!(!ws.join("dup.txt").exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());
}

#[test]
fn enforces_write_capability_denial_and_path_attacks() {
    let tmp = TempDirGuard::new("write_security");
    let parent = tmp.path().join("parent");
    let allowed = parent.join("allowed");
    let forbidden = parent.join("forbidden");
    fs::create_dir_all(&allowed).unwrap();
    fs::create_dir_all(&forbidden).unwrap();
    let src_file = allowed.join("in.txt");
    fs::write(&src_file, b"hi").unwrap();

    // 1) Missing `--allow-write` fails with exit 5 (`CapabilityDenied`).
    let pkg_hello = load_skill_package(&repo_example("hello-checksum")).unwrap();
    let mut hello_in = BTreeMap::new();
    hello_in.insert(
        "file".into(),
        Value::Path(src_file.to_string_lossy().into_owned()),
    );
    hello_in.insert(
        "out_file".into(),
        Value::Path(allowed.join("c.txt").to_string_lossy().into_owned()),
    );
    let err = execute_package(
        &pkg_hello,
        &RunOptions {
            inputs: hello_in,
            policy: HostPolicy {
                allowed_read: vec![allowed.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err, SkillError::CapabilityDenied(_)));
    assert_eq!(err.exit_code(), 5);

    // 2) Narrowed manifest write capability cannot write sibling even if host granted parent.
    let skill_write = tmp.path().join("write-target");
    write_test_skill(
        &skill_write,
        "write-target",
        r#"schema: skillmchn/v1
inputs:
  cap_dir: { type: path, required: true }
  target: { type: path, required: true }
  content: { type: string, default: "data" }
capabilities:
  filesystem:
    read: [{ ref: input.cap_dir }]
    write: [{ ref: input.cap_dir }]
    overwrite: false
limits:
  max_output_bytes: 8
workflow:
  - id: w
    op: fs.write_text
    inputs:
      path: { ref: input.target }
      content: { ref: input.content }
"#,
    );
    let pkg_w = load_skill_package(&skill_write).unwrap();

    let mut narrow_in = BTreeMap::new();
    narrow_in.insert(
        "cap_dir".into(),
        Value::Path(allowed.to_string_lossy().into_owned()),
    );
    narrow_in.insert(
        "target".into(),
        Value::Path(forbidden.join("leak.txt").to_string_lossy().into_owned()),
    );
    let err_narrow = execute_package(
        &pkg_w,
        &RunOptions {
            inputs: narrow_in,
            policy: HostPolicy {
                allowed_read: vec![parent.clone()],
                allowed_write: vec![parent.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err_narrow, SkillError::CapabilityDenied(_)));
    assert_eq!(err_narrow.exit_code(), 5);
    assert!(!forbidden.join("leak.txt").exists());

    // 3) Path attacks against `fs.write_text` are blocked.
    for attack in [
        "../escape.txt",
        "out.txt:ads",
        "CON.txt",
        "trailing.",
        ".skillmchn-stage/evil.txt",
        ".skillmchn/wal.json",
    ] {
        let mut atk_in = BTreeMap::new();
        atk_in.insert(
            "cap_dir".into(),
            Value::Path(allowed.to_string_lossy().into_owned()),
        );
        atk_in.insert(
            "target".into(),
            Value::Path(format!("{}/{attack}", allowed.display())),
        );
        let atk_err = execute_package(
            &pkg_w,
            &RunOptions {
                inputs: atk_in,
                policy: HostPolicy {
                    allowed_read: vec![allowed.clone()],
                    allowed_write: vec![allowed.clone()],
                },
                cwd: allowed.clone(),
                state_dir: None,
            },
        )
        .unwrap_err();
        assert_eq!(atk_err.exit_code(), 5, "attack {attack:?} was not denied");
    }

    // 4) Output byte limit is enforced on `fs.write_text`.
    let mut lim_in = BTreeMap::new();
    lim_in.insert(
        "cap_dir".into(),
        Value::Path(allowed.to_string_lossy().into_owned()),
    );
    lim_in.insert(
        "target".into(),
        Value::Path(allowed.join("big.txt").to_string_lossy().into_owned()),
    );
    lim_in.insert("content".into(), Value::String("123456789".into()));
    let lim_err = execute_package(
        &pkg_w,
        &RunOptions {
            inputs: lim_in,
            policy: HostPolicy {
                allowed_read: vec![allowed.clone()],
                allowed_write: vec![allowed.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(lim_err, SkillError::LimitExceeded(_)));
    assert_eq!(lim_err.exit_code(), 1);
    assert!(!allowed.join("big.txt").exists());
}

#[test]
fn postcondition_failure_rolls_back_staged_files() {
    let tmp = TempDirGuard::new("postcondition");
    let ws = tmp.path().join("ws");
    fs::create_dir_all(&ws).unwrap();

    let skill_dir = tmp.path().join("post-fail");
    write_test_skill(
        &skill_dir,
        "post-fail",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: w
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "staged_only.txt"] }
      content: "never-committed"
postconditions:
  - condition: { eq: [{ ref: step.w.bytes_written }, 9999] }
    message: "forced postcondition mismatch"
"#,
    );

    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    let (receipt, err) = run_with_receipt(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();

    assert!(matches!(err.unwrap(), SkillError::ContractFailed(_)));
    assert_eq!(receipt.status, "rolled_back");
    assert_eq!(
        receipt.runtime_observed.policy_enforcement.postconditions,
        "failed"
    );
    assert!(receipt.runtime_observed.staging.rolled_back);
    assert!(!receipt.runtime_observed.staging.committed);
    assert!(!ws.join("staged_only.txt").exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());
}

#[test]
fn concurrent_barrier_destination_race_safe() {
    let tmp = TempDirGuard::new("barrier_race");
    let ws = tmp.path().join("ws");
    fs::create_dir_all(&ws).unwrap();

    let make_skill = |label: &str, extra_name: &str, body: &str| {
        let dir = tmp.path().join(label);
        write_test_skill(
            &dir,
            label,
            &format!(
                r#"schema: skillmchn/v1
inputs:
  dir: {{ type: path, required: true }}
capabilities:
  filesystem:
    read: [{{ ref: input.dir }}]
    write: [{{ ref: input.dir }}]
    overwrite: false
workflow:
  - id: w_shared
    op: fs.write_text
    inputs:
      path: {{ path_join: [{{ ref: input.dir }}, "shared.txt"] }}
      content: "{body}"
  - id: w_other
    op: fs.write_text
    inputs:
      path: {{ path_join: [{{ ref: input.dir }}, "{extra_name}"] }}
      content: "extra-{body}"
"#
            ),
        );
        load_skill_package(&dir).unwrap()
    };

    let pkg_a = make_skill("race-a", "a_extra.txt", "thread-A");
    let pkg_b = make_skill("race-b", "b_extra.txt", "thread-B");
    let barrier = Arc::new(Barrier::new(2));

    let (res_a, res_b) = std::thread::scope(|s| {
        let mut in_a = BTreeMap::new();
        in_a.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
        let opts_a = RunOptions {
            inputs: in_a,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        };
        let mut in_b = BTreeMap::new();
        in_b.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
        let opts_b = RunOptions {
            inputs: in_b,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        };

        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let t1 = s.spawn(move || {
            execute_package_with_hooks(&pkg_a, &opts_a, &BarrierBeforeEntry0 { barrier: b1 })
        });
        let t2 = s.spawn(move || {
            execute_package_with_hooks(&pkg_b, &opts_b, &BarrierBeforeEntry0 { barrier: b2 })
        });
        (t1.join().unwrap(), t2.join().unwrap())
    });

    match (res_a, res_b) {
        (Ok(_), Err(err)) => {
            assert!(matches!(err, SkillError::CommitRolledBack(_)));
            assert_eq!(
                fs::read_to_string(ws.join("shared.txt")).unwrap(),
                "thread-A"
            );
            assert!(ws.join("a_extra.txt").exists());
            assert!(!ws.join("b_extra.txt").exists());
        }
        (Err(err), Ok(_)) => {
            assert!(matches!(err, SkillError::CommitRolledBack(_)));
            assert_eq!(
                fs::read_to_string(ws.join("shared.txt")).unwrap(),
                "thread-B"
            );
            assert!(ws.join("b_extra.txt").exists());
            assert!(!ws.join("a_extra.txt").exists());
        }
        other => panic!("expected exactly 1 winner and 1 rolled-back loser, got {other:?}"),
    }
    assert!(!ws.join(STAGE_DIR_NAME).exists());
}

#[test]
fn commit_hooks_fault_injection_windows_lock_and_recovery() {
    let tmp = TempDirGuard::new("wal_recovery");
    let ws = tmp.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("unrelated.txt"), b"KEEP").unwrap();

    let two_file_skill = tmp.path().join("two-files");
    write_test_skill(
        &two_file_skill,
        "two-files",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: f1
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "one.txt"] }
      content: "first"
  - id: f2
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "sub/two.txt"] }
      content: "second"
"#,
    );
    let pkg = load_skill_package(&two_file_skill).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    let opts = RunOptions {
        inputs,
        policy: HostPolicy {
            allowed_read: vec![ws.clone()],
            allowed_write: vec![ws.clone()],
        },
        cwd: tmp.path().to_path_buf(),
        state_dir: None,
    };

    // 1) Failure before WAL write
    let err = execute_package_with_hooks(&pkg, &opts, &FailBeforeWal).unwrap_err();
    assert!(matches!(err, SkillError::CommitRolledBack(_)));
    assert!(!ws.join("one.txt").exists());
    assert!(!ws.join("sub/two.txt").exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());

    // 2) Failure after WAL write
    let err = execute_package_with_hooks(&pkg, &opts, &FailAfterWal).unwrap_err();
    assert!(matches!(err, SkillError::CommitRolledBack(_)));
    assert!(!ws.join("one.txt").exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());

    // 3) Failure after entry 0 placed -> entry 0 rolled back cleanly, unrelated file untouched
    let err = execute_package_with_hooks(&pkg, &opts, &FailAfterEntry0).unwrap_err();
    assert!(matches!(err, SkillError::CommitRolledBack(_)));
    assert_eq!(err.exit_code(), 1);
    assert!(!ws.join("one.txt").exists());
    assert!(!ws.join("sub/two.txt").exists());
    assert_eq!(
        fs::read_to_string(ws.join("unrelated.txt")).unwrap(),
        "KEEP"
    );
    assert!(!ws.join(STAGE_DIR_NAME).exists());

    // 4) Rollback failure via hook retains WAL + staged files -> recover cleans up
    let err = execute_package_with_hooks(&pkg, &opts, &FailDuringRollback).unwrap_err();
    assert!(matches!(err, SkillError::CommitFailed(_)));
    assert_eq!(err.exit_code(), 1);
    assert!(ws.join("one.txt").exists());
    assert!(ws.join(STAGE_DIR_NAME).exists());

    let grant_dir = cap_std::fs::Dir::open_ambient_dir(&ws, cap_std::ambient_authority()).unwrap();
    let rep1 = recover_incomplete_transactions(&grant_dir).unwrap();
    assert_eq!(rep1.rolled_back, 1);
    assert_eq!(rep1.rollback_failed, 0);
    assert!(!ws.join("one.txt").exists());
    assert!(!ws.join(STAGE_DIR_NAME).exists());
    assert_eq!(
        fs::read_to_string(ws.join("unrelated.txt")).unwrap(),
        "KEEP"
    );

    // Recovery is idempotent
    let rep_idem = recover_incomplete_transactions(&grant_dir).unwrap();
    assert_eq!(rep_idem, Default::default());

    // 5) Real Windows file lock (`share_mode(1)`) prevents deletion during rollback, then release allows recovery
    #[cfg(windows)]
    {
        let lock_hook = LockOnAfterEntry0 {
            grant_dir: ws.clone(),
            target_rel: "one.txt".to_string(),
            held: std::sync::Mutex::new(None),
        };
        let lock_err = execute_package_with_hooks(&pkg, &opts, &lock_hook).unwrap_err();
        assert!(matches!(lock_err, SkillError::CommitFailed(_)));
        assert!(ws.join("one.txt").exists());
        assert!(ws.join(STAGE_DIR_NAME).exists());

        // Recovery while still locked cannot remove `one.txt` -> retains WAL as rollback_failed
        let rep_locked = recover_incomplete_transactions(&grant_dir).unwrap();
        assert_eq!(rep_locked.rollback_failed, 1);
        assert!(ws.join("one.txt").exists());

        // Drop Windows handle lock -> recovery deletes `one.txt` and removes staging dir
        drop(lock_hook.held.lock().unwrap().take());
        let rep_unlocked = recover_incomplete_transactions(&grant_dir).unwrap();
        assert_eq!(rep_unlocked.rolled_back, 1);
        assert_eq!(rep_unlocked.rollback_failed, 0);
        assert!(!ws.join("one.txt").exists());
        assert!(!ws.join(STAGE_DIR_NAME).exists());
    }

    // 6) Committed-but-uncleaned WAL preserves live committed destination and cleans staging
    let kept = ws.join("kept.txt");
    fs::write(&kept, b"committed-data").unwrap();
    let committed_run_dir = ws.join(STAGE_DIR_NAME).join("run_committed_leftover");
    fs::create_dir_all(&committed_run_dir).unwrap();
    let committed_wal = CommitWal {
        schema: WAL_SCHEMA_V1.to_string(),
        run_id: "run_committed_leftover".to_string(),
        status: WalStatus::Committed,
        entries: vec![WalEntry {
            staged_rel: "f_0000.part".to_string(),
            dest_rel: "kept.txt".to_string(),
            logical_path: kept.to_string_lossy().into_owned(),
            bytes: 14,
            sha256: "sha256:00".to_string(),
            state: WalEntryState::Placed,
        }],
        last_error: None,
    };
    fs::write(
        committed_run_dir.join(WAL_FILE_NAME),
        serde_json::to_vec_pretty(&committed_wal).unwrap(),
    )
    .unwrap();

    // 7) Malformed WAL JSON + unsafe WAL traversal path do not panic or delete valid files
    let corrupt_dir = ws.join(STAGE_DIR_NAME).join("run_corrupt_json");
    fs::create_dir_all(&corrupt_dir).unwrap();
    fs::write(corrupt_dir.join(WAL_FILE_NAME), b"{broken json").unwrap();

    let unsafe_dir = ws.join(STAGE_DIR_NAME).join("run_unsafe_path");
    fs::create_dir_all(&unsafe_dir).unwrap();
    let unsafe_wal = CommitWal {
        schema: WAL_SCHEMA_V1.to_string(),
        run_id: "run_unsafe_path".to_string(),
        status: WalStatus::Committing,
        entries: vec![WalEntry {
            staged_rel: "f_0000.part".to_string(),
            dest_rel: "../unrelated.txt".to_string(),
            logical_path: "unrelated.txt".to_string(),
            bytes: 4,
            sha256: "sha256:00".to_string(),
            state: WalEntryState::Placed,
        }],
        last_error: None,
    };
    fs::write(
        unsafe_dir.join(WAL_FILE_NAME),
        serde_json::to_vec_pretty(&unsafe_wal).unwrap(),
    )
    .unwrap();

    let rep_mixed = recover_incomplete_transactions(&grant_dir).unwrap();
    assert_eq!(rep_mixed.committed_cleaned, 1);
    assert_eq!(rep_mixed.corrupt_wals, 2);
    assert!(kept.exists());
    assert_eq!(fs::read_to_string(&kept).unwrap(), "committed-data");
    assert_eq!(
        fs::read_to_string(ws.join("unrelated.txt")).unwrap(),
        "KEEP"
    );
    assert!(!committed_run_dir.exists());
    assert!(corrupt_dir.exists());
    assert!(unsafe_dir.exists());
}
