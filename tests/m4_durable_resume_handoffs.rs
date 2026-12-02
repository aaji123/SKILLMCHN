use serde_json::json;
use skillmchn::handoff::{HandoffResponse, HANDOFF_SCHEMA_V1};
use skillmchn::staging::{
    CommitHooks, CommitWal, WalEntry, WalEntryState, WalStatus, STAGE_DIR_NAME, WAL_FILE_NAME,
    WAL_SCHEMA_V1,
};
use skillmchn::state::{
    inspect_run_status, load_and_validate_state, save_state_atomic, RunStatus, StepRecordStatus,
    STATE_FILE_NAME, STATE_SCHEMA_V1,
};
use skillmchn::types::Value;
use skillmchn::{
    cancel_run, load_skill_package, resume_run, resume_run_with_hooks, run_package,
    run_package_with_hooks, ExecutionHooks, HostPolicy, ResumeOptions, RunOptions, RunOutcome,
    SkillError,
};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("skillmchn_m4_test_{label}_{nanos}_{seq}"));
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

fn write_test_skill(dir: &Path, name: &str, yaml: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Milestone 4 test skill {name}.\n---\n# {name}\n"),
    )
    .unwrap();
    fs::write(dir.join("skillmchn.yaml"), yaml).unwrap();
}

struct CrashAfterStepPersisted {
    target_step: String,
    op_calls: Arc<AtomicUsize>,
}

impl ExecutionHooks for CrashAfterStepPersisted {
    fn before_op_execute(&self, _step_id: &str, _op_name: &str) -> Result<(), SkillError> {
        self.op_calls.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn after_step_persisted(&self, step_id: &str) -> Result<(), SkillError> {
        if step_id == self.target_step {
            return Err(SkillError::Execution(
                "simulated crash after step persist".into(),
            ));
        }
        Ok(())
    }
}

struct CountOpsOnly(Arc<AtomicUsize>);
impl ExecutionHooks for CountOpsOnly {
    fn before_op_execute(&self, _step_id: &str, _op_name: &str) -> Result<(), SkillError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct CrashBeforeOpExecute {
    target_step: String,
}
impl ExecutionHooks for CrashBeforeOpExecute {
    fn before_op_execute(&self, step_id: &str, _op_name: &str) -> Result<(), SkillError> {
        if step_id == self.target_step {
            return Err(SkillError::Execution(
                "simulated crash before op execute".into(),
            ));
        }
        Ok(())
    }
}

struct CrashAfterOpBeforeState {
    target_step: String,
}
impl ExecutionHooks for CrashAfterOpBeforeState {
    fn after_op_before_state_persist(&self, step_id: &str) -> Result<(), SkillError> {
        if step_id == self.target_step {
            return Err(SkillError::Execution(
                "simulated crash after op staged before state update".into(),
            ));
        }
        Ok(())
    }
}

struct CrashAfterCommitBeforeState;
impl ExecutionHooks for CrashAfterCommitBeforeState {
    fn after_commit_before_state_persist(&self) -> Result<(), SkillError> {
        Err(SkillError::Execution(
            "simulated crash after commit before state update".into(),
        ))
    }
}

struct CrashWithCommitHooks<C: CommitHooks>(C);
impl<C: CommitHooks> ExecutionHooks for CrashWithCommitHooks<C> {
    fn commit_hooks(&self) -> &dyn CommitHooks {
        &self.0
    }
}

struct WaitInsideBeforeOp {
    target_step: String,
    entered: Arc<Barrier>,
    release: Arc<Barrier>,
}
impl ExecutionHooks for WaitInsideBeforeOp {
    fn before_op_execute(&self, step_id: &str, _op_name: &str) -> Result<(), SkillError> {
        if step_id == self.target_step {
            self.entered.wait();
            self.release.wait();
        }
        Ok(())
    }
}

struct CommitFailAfterWal;
impl CommitHooks for CommitFailAfterWal {
    fn after_wal_write(&self, _grant_idx: usize, _wal: &CommitWal) -> Result<(), SkillError> {
        Err(SkillError::Execution("injected failure after WAL".into()))
    }
}

struct CommitFailAfterEntry0;
impl CommitHooks for CommitFailAfterEntry0 {
    fn after_entry_place(
        &self,
        _grant_idx: usize,
        entry_idx: usize,
        _entry: &WalEntry,
    ) -> Result<(), SkillError> {
        if entry_idx == 0 {
            return Err(SkillError::Execution("injected crash after entry 0".into()));
        }
        Ok(())
    }
}

#[test]
fn _subprocess_lock_holder_helper() {
    let Ok(dir) = std::env::var("SKILLMCHN_TEST_HOLD_LOCK_DIR") else {
        return;
    };
    let run_id = std::env::var("SKILLMCHN_TEST_HOLD_LOCK_RUN_ID").unwrap();
    let _guard =
        skillmchn::RunLockGuard::acquire(Path::new(&dir), &run_id, "child-holder").unwrap();
    eprintln!("SKILLMCHN_CHILD_LOCKED");
    std::io::Write::flush(&mut std::io::stderr()).unwrap();
    std::thread::sleep(Duration::from_secs(30));
}

fn find_only_run_id(state_dir: &Path) -> String {
    let mut ids: Vec<String> = fs::read_dir(state_dir.join("runs"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        ids.len(),
        1,
        "expected 1 run in {}, found {ids:?}",
        state_dir.display()
    );
    ids.pop().unwrap()
}

#[test]
fn persistent_state_validation_tampering_and_invalidation() {
    let tmp = TempDirGuard::new("state_validation");
    let ws = tmp.path().join("ws");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("in.txt"), b"hello").unwrap();

    let skill_dir = tmp.path().join("pause-skill");
    write_test_skill(
        &skill_dir,
        "pause-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
  label: { type: string, default: "v1" }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: stage_it
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "out.txt"] }
      content: { ref: input.label }
  - id: confirm
    approval:
      prompt: "Approve?"
      summary_inputs: {}
outputs:
  path: { ref: step.stage_it.path }
"#,
    );

    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    let outcome = run_package(
        &pkg,
        &RunOptions {
            inputs: inputs.clone(),
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
    )
    .unwrap();
    let run_id = match outcome {
        RunOutcome::PausedForApproval(req) => req.run_id,
        other => panic!("expected PausedForApproval, got {other:?}"),
    };

    // Unsafe run_id paths are rejected.
    for bad_id in ["../escape", "CON", "run:ads", ""] {
        let err = load_and_validate_state(&state_dir, bad_id).unwrap_err();
        assert_eq!(err.exit_code(), 4, "bad run_id {bad_id:?} must exit 4");
    }

    let (run_dir, orig_state) = load_and_validate_state(&state_dir, &run_id).unwrap();
    assert_eq!(orig_state.schema, STATE_SCHEMA_V1);
    assert_eq!(orig_state.status, RunStatus::WaitingForApproval);

    // Backup state.json for sub-tests.
    let state_path = run_dir.join(STATE_FILE_NAME);
    let orig_bytes = fs::read(&state_path).unwrap();

    // 1) Malformed JSON -> StateError (exit 4)
    fs::write(&state_path, b"{not valid json").unwrap();
    let err = load_and_validate_state(&state_dir, &run_id).unwrap_err();
    assert!(matches!(err, SkillError::StateError(_)));
    assert_eq!(err.exit_code(), 4);

    // 2) Unsupported schema version -> StateError (exit 4)
    let mut bad_ver = orig_state.clone();
    bad_ver.schema = "skillmchn/state/v99".into();
    fs::write(&state_path, serde_json::to_vec(&bad_ver).unwrap()).unwrap();
    let err = load_and_validate_state(&state_dir, &run_id).unwrap_err();
    assert!(matches!(err, SkillError::StateError(_)));

    // 3) Tampered inputs without matching hash -> FingerprintMismatch (exit 4)
    let mut tampered_in = orig_state.clone();
    tampered_in
        .inputs
        .insert("label".into(), Value::String("HACKED".into()));
    fs::write(&state_path, serde_json::to_vec(&tampered_in).unwrap()).unwrap();
    let err = load_and_validate_state(&state_dir, &run_id).unwrap_err();
    assert!(matches!(err, SkillError::FingerprintMismatch(_)));

    // 4) Tampered staged dest_rel pointing via traversal -> StateError/CapabilityDenied
    let mut tampered_dest = orig_state.clone();
    tampered_dest.staged_files[0].dest_rel = "../escape.txt".into();
    fs::write(&state_path, serde_json::to_vec(&tampered_dest).unwrap()).unwrap();
    let err = load_and_validate_state(&state_dir, &run_id).unwrap_err();
    assert!(matches!(err, SkillError::CapabilityDenied(_)));

    // Restore valid state.json cleanly
    fs::write(&state_path, &orig_bytes).unwrap();

    let approve_resp = HandoffResponse {
        schema: HANDOFF_SCHEMA_V1.into(),
        run_id: run_id.clone(),
        step_id: "confirm".into(),
        agent_metadata: None,
        output: json!({ "approved": true }),
    };

    // 5) Changed expected_inputs / expected_policy / expected_cwd rejected cleanly (exit 4)
    let mut alt_inputs = inputs.clone();
    alt_inputs.insert("label".into(), Value::String("v2".into()));
    let err_in = resume_run(&ResumeOptions {
        run_id: run_id.clone(),
        state_dir: state_dir.clone(),
        response: Some(approve_resp.clone()),
        expected_inputs: Some(alt_inputs),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_in, SkillError::FingerprintMismatch(_)));
    assert_eq!(err_in.exit_code(), 4);

    let err_cwd = resume_run(&ResumeOptions {
        run_id: run_id.clone(),
        state_dir: state_dir.clone(),
        response: Some(approve_resp.clone()),
        expected_cwd: Some(ws.clone()),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_cwd, SkillError::FingerprintMismatch(_)));

    let err_pol = resume_run(&ResumeOptions {
        run_id: run_id.clone(),
        state_dir: state_dir.clone(),
        response: Some(approve_resp.clone()),
        expected_policy: Some(HostPolicy {
            allowed_read: vec![ws.clone()],
            allowed_write: vec![],
        }),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_pol, SkillError::FingerprintMismatch(_)));

    // 6) Skill modification while paused -> FingerprintMismatch (exit 4)
    let orig_skill_md = fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        format!("{orig_skill_md}\n# Modified\n"),
    )
    .unwrap();
    let err_fp = resume_run(&ResumeOptions {
        run_id: run_id.clone(),
        state_dir: state_dir.clone(),
        response: Some(approve_resp.clone()),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_fp, SkillError::FingerprintMismatch(_)));
    assert_eq!(err_fp.exit_code(), 4);

    // Restore SKILL.md -> resume completes cleanly!
    fs::write(skill_dir.join("SKILL.md"), orig_skill_md).unwrap();
    match resume_run(&ResumeOptions {
        run_id: run_id.clone(),
        state_dir: state_dir.clone(),
        response: Some(approve_resp),
        ..Default::default()
    })
    .unwrap()
    {
        RunOutcome::Completed(receipt) => {
            assert_eq!(receipt.run_id, run_id);
            assert_eq!(fs::read_to_string(ws.join("out.txt")).unwrap(), "v1");
        }
        other => panic!("expected Completed, got {other:?}"),
    }

    // 7) Missing canonical write root rejected if tested on paused run
    let pkg2 = load_skill_package(&skill_dir).unwrap();
    let ws2 = tmp.path().join("ws_vanish");
    fs::create_dir_all(&ws2).unwrap();
    let mut in2 = BTreeMap::new();
    in2.insert(
        "dir".into(),
        Value::Path(ws2.to_string_lossy().into_owned()),
    );
    let run2 = match run_package(
        &pkg2,
        &RunOptions {
            inputs: in2,
            policy: HostPolicy {
                allowed_read: vec![ws2.clone()],
                allowed_write: vec![ws2.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };
    fs::remove_dir_all(&ws2).unwrap();
    let err_missing_root = resume_run(&ResumeOptions {
        run_id: run2,
        state_dir,
        response: None,
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(
        err_missing_root,
        SkillError::FingerprintMismatch(_)
    ));
}

#[test]
fn resume_and_memoization_across_crash_windows() {
    let tmp = TempDirGuard::new("memo_crash");
    let ws = tmp.path().join("ws");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("a.txt"), b"alpha").unwrap();
    fs::write(ws.join("b.md"), b"beta").unwrap();
    fs::write(ws.join("pointer.txt"), b"*.txt").unwrap();

    // 1) Interrupted execution after step `hash` & step `write_note`:
    // Memoized completed steps must NOT re-execute on resume (`memo_hit == true`).
    let skill_dir = tmp.path().join("memo-skill");
    write_test_skill(
        &skill_dir,
        "memo-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
  run_optional: { type: boolean, default: false }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: read_pat
    op: fs.read_text
    inputs: { path: { path_join: [{ ref: input.dir }, "pointer.txt"] } }
  - id: glob_match
    op: fs.glob
    inputs:
      root: { ref: input.dir }
      pattern: { ref: step.read_pat.content }
  - id: skipped_branch
    when: { eq: [{ ref: input.run_optional }, true] }
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "opt.txt"] }
      content: "optional"
  - id: write_out
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "summary.txt"] }
      content: { ref: step.read_pat.content }
  - id: stat_out
    op: fs.stat
    inputs: { path: { path_join: [{ ref: input.dir }, "summary.txt"] } }
outputs:
  count: { ref: step.glob_match.count }
  written_exists: { ref: step.stat_out.exists }
"#,
    );

    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));

    let op_calls_initial = Arc::new(AtomicUsize::new(0));
    let crash_hook = CrashAfterStepPersisted {
        target_step: "write_out".into(),
        op_calls: Arc::clone(&op_calls_initial),
    };
    let crash_err = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: inputs.clone(),
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
        &crash_hook,
    )
    .unwrap_err();
    assert!(crash_err.to_string().contains("simulated crash"));
    assert_eq!(op_calls_initial.load(Ordering::SeqCst), 3); // read_pat, glob_match, write_out (skipped_branch skipped)
    assert!(!ws.join("summary.txt").exists()); // not yet committed!

    let run_id = find_only_run_id(&state_dir);
    let op_calls_resume = Arc::new(AtomicUsize::new(0));
    let outcome = resume_run_with_hooks(
        &ResumeOptions {
            run_id: run_id.clone(),
            state_dir: state_dir.clone(),
            ..Default::default()
        },
        &CountOpsOnly(Arc::clone(&op_calls_resume)),
    )
    .unwrap();

    // Only `stat_out` executed on resume; `read_pat`, `glob_match`, and `write_out` were memoized!
    assert_eq!(op_calls_resume.load(Ordering::SeqCst), 1);
    match outcome {
        RunOutcome::Completed(receipt) => {
            assert_eq!(receipt.run_id, run_id);
            let steps = &receipt.runtime_observed.steps;
            assert!(steps.iter().find(|s| s.id == "read_pat").unwrap().memo_hit);
            assert!(
                steps
                    .iter()
                    .find(|s| s.id == "glob_match")
                    .unwrap()
                    .memo_hit
            );
            assert_eq!(
                steps
                    .iter()
                    .find(|s| s.id == "skipped_branch")
                    .unwrap()
                    .status,
                "skipped"
            );
            assert!(steps.iter().find(|s| s.id == "write_out").unwrap().memo_hit);
            assert!(!steps.iter().find(|s| s.id == "stat_out").unwrap().memo_hit);
            assert_eq!(fs::read_to_string(ws.join("summary.txt")).unwrap(), "*.txt");
            assert!(!ws.join("opt.txt").exists());
        }
        other => panic!("expected Completed, got {other:?}"),
    }

    // Repeated resume on already-completed run is rejected cleanly (terminal state).
    let err_term = resume_run(&ResumeOptions {
        run_id,
        state_dir: state_dir.clone(),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_term, SkillError::StateError(_)));
    assert_eq!(err_term.exit_code(), 4);

    // 2) Crash Window #1: crash before op executes (`InProgress` saved, no `.part` file yet) -> safe to re-execute!
    let ws2 = tmp.path().join("ws2");
    let state2 = tmp.path().join("state2");
    fs::create_dir_all(&ws2).unwrap();
    fs::write(ws2.join("a.txt"), b"1").unwrap();
    fs::write(ws2.join("pointer.txt"), b"*.txt").unwrap();
    let mut in2 = BTreeMap::new();
    in2.insert(
        "dir".into(),
        Value::Path(ws2.to_string_lossy().into_owned()),
    );

    let _ = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: in2.clone(),
            policy: HostPolicy {
                allowed_read: vec![ws2.clone()],
                allowed_write: vec![ws2.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state2.clone()),
        },
        &CrashBeforeOpExecute {
            target_step: "write_out".into(),
        },
    )
    .unwrap_err();
    let run2 = find_only_run_id(&state2);
    match resume_run(&ResumeOptions {
        run_id: run2,
        state_dir: state2,
        ..Default::default()
    })
    .unwrap()
    {
        RunOutcome::Completed(_) => {
            assert_eq!(
                fs::read_to_string(ws2.join("summary.txt")).unwrap(),
                "*.txt"
            );
        }
        other => panic!("expected Completed recovery from Crash Window #1, got {other:?}"),
    }

    // 3) Crash Window #3: crash after `fs.write_text` wrote `.part` file BEFORE `state.json` was marked Completed:
    // Resume refuses blind duplicate replay (`StateError`), and `cancel_run` cleans staging safely.
    let ws3 = tmp.path().join("ws3");
    let state3 = tmp.path().join("state3");
    fs::create_dir_all(&ws3).unwrap();
    fs::write(ws3.join("a.txt"), b"1").unwrap();
    fs::write(ws3.join("pointer.txt"), b"*.txt").unwrap();
    let mut in3 = BTreeMap::new();
    in3.insert(
        "dir".into(),
        Value::Path(ws3.to_string_lossy().into_owned()),
    );

    let _ = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: in3.clone(),
            policy: HostPolicy {
                allowed_read: vec![ws3.clone()],
                allowed_write: vec![ws3.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state3.clone()),
        },
        &CrashAfterOpBeforeState {
            target_step: "write_out".into(),
        },
    )
    .unwrap_err();
    let run3 = find_only_run_id(&state3);
    assert!(ws3.join(STAGE_DIR_NAME).join(&run3).exists());

    let err_cw3 = resume_run(&ResumeOptions {
        run_id: run3.clone(),
        state_dir: state3.clone(),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_cw3, SkillError::StateError(_)));
    assert_eq!(err_cw3.exit_code(), 4);

    let cancelled = cancel_run(&state3, &run3).unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(!ws3.join(STAGE_DIR_NAME).join(&run3).exists());
    assert!(!ws3.join("summary.txt").exists());

    // 4) Changed input invalidation: read-only op invalidates & re-runs when upstream input changes,
    // whereas side-effecting op refuses replay if its inputs changed!
    let ws4 = tmp.path().join("ws4");
    let state4 = tmp.path().join("state4");
    fs::create_dir_all(&ws4).unwrap();
    fs::write(ws4.join("one.txt"), b"txt").unwrap();
    fs::write(ws4.join("one.md"), b"md1").unwrap();
    fs::write(ws4.join("two.md"), b"md2").unwrap();
    fs::write(ws4.join("pointer.txt"), b"*.txt").unwrap();
    let mut in4 = BTreeMap::new();
    in4.insert(
        "dir".into(),
        Value::Path(ws4.to_string_lossy().into_owned()),
    );

    let _ = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: in4,
            policy: HostPolicy {
                allowed_read: vec![ws4.clone()],
                allowed_write: vec![ws4.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state4.clone()),
        },
        &CrashBeforeOpExecute {
            target_step: "stat_out".into(),
        },
    )
    .unwrap_err();
    let run4 = find_only_run_id(&state4);
    // Simulate `read_pat` having been InProgress while pointer.txt changed from "*.txt" to "*.md":
    // `glob_match` (read-only) must invalidate its cache & return count=2, while `write_out`
    // (side-effecting with changed content) must refuse blind replay.
    let (r4_dir, mut st4) = load_and_validate_state(&state4, &run4).unwrap();
    st4.step_records[0].status = StepRecordStatus::InProgress;
    st4.next_step_index = 0;
    save_state_atomic(&r4_dir, &mut st4).unwrap();
    fs::write(ws4.join("pointer.txt"), b"*.md").unwrap();

    let err_se_changed = resume_run(&ResumeOptions {
        run_id: run4.clone(),
        state_dir: state4.clone(),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_se_changed, SkillError::StateError(_)));
    assert!(err_se_changed
        .to_string()
        .contains("cannot replay side-effecting step"));

    // Read-only invalidation test on a pure read-only skill (zero side-effecting steps):
    let ro_skill = tmp.path().join("ro-skill");
    write_test_skill(
        &ro_skill,
        "ro-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
workflow:
  - id: read_pat
    op: fs.read_text
    inputs: { path: { path_join: [{ ref: input.dir }, "pointer.txt"] } }
  - id: glob_match
    op: fs.glob
    inputs:
      root: { ref: input.dir }
      pattern: { ref: step.read_pat.content }
  - id: done_stat
    op: fs.stat
    inputs: { path: { path_join: [{ ref: input.dir }, "pointer.txt"] } }
outputs:
  count: { ref: step.glob_match.count }
"#,
    );
    let ro_pkg = load_skill_package(&ro_skill).unwrap();
    fs::write(ws4.join("pointer.txt"), b"*.txt").unwrap();
    let state_ro = tmp.path().join("state_ro");
    let mut in_ro = BTreeMap::new();
    in_ro.insert(
        "dir".into(),
        Value::Path(ws4.to_string_lossy().into_owned()),
    );
    let _ = run_package_with_hooks(
        &ro_pkg,
        &RunOptions {
            inputs: in_ro,
            policy: HostPolicy {
                allowed_read: vec![ws4.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_ro.clone()),
        },
        &CrashBeforeOpExecute {
            target_step: "done_stat".into(),
        },
    )
    .unwrap_err();
    let ro_id = find_only_run_id(&state_ro);
    let (ro_dir, mut st_ro) = load_and_validate_state(&state_ro, &ro_id).unwrap();
    st_ro.step_records[0].status = StepRecordStatus::InProgress;
    st_ro.next_step_index = 0;
    save_state_atomic(&ro_dir, &mut st_ro).unwrap();
    fs::write(ws4.join("pointer.txt"), b"*.md").unwrap();

    match resume_run(&ResumeOptions {
        run_id: ro_id,
        state_dir: state_ro,
        ..Default::default()
    })
    .unwrap()
    {
        RunOutcome::Completed(r) => {
            assert_eq!(
                r.operation_reported.outputs.get("count"),
                Some(&Value::Integer(2))
            );
            assert!(
                !r.runtime_observed
                    .steps
                    .iter()
                    .find(|s| s.id == "glob_match")
                    .unwrap()
                    .memo_hit
            );
        }
        other => panic!("expected Completed, got {other:?}"),
    }
}

#[test]
fn concurrency_locking_subprocess_kill_and_isolation() {
    let tmp = TempDirGuard::new("locking_conc");
    let ws = tmp.path().join("ws");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("seed.txt"), b"seed").unwrap();

    let skill_dir = tmp.path().join("lock-skill");
    write_test_skill(
        &skill_dir,
        "lock-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
  name: { type: string, default: "locked_out.txt" }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: s1
    op: fs.stat
    inputs: { path: { path_join: [{ ref: input.dir }, "seed.txt"] } }
  - id: w1
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, { ref: input.name }] }
      content: "final"
"#,
    );
    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut in_a = BTreeMap::new();
    in_a.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));

    // Create interrupted run A
    let _ = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: in_a,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
        &CrashBeforeOpExecute {
            target_step: "w1".into(),
        },
    )
    .unwrap_err();
    let run_a = find_only_run_id(&state_dir);
    let run_a_dir = state_dir.join("runs").join(&run_a);

    // 1) In-process contention across threads while one resume holds lock inside `w1`.
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    std::thread::scope(|s| {
        let s1 = state_dir.clone();
        let id1 = run_a.clone();
        let ent = Arc::clone(&entered);
        let rel = Arc::clone(&release);
        let holder = s.spawn(move || {
            resume_run_with_hooks(
                &ResumeOptions {
                    run_id: id1,
                    state_dir: s1,
                    ..Default::default()
                },
                &WaitInsideBeforeOp {
                    target_step: "w1".into(),
                    entered: ent,
                    release: rel,
                },
            )
        });

        entered.wait();
        let contender = resume_run(&ResumeOptions {
            run_id: run_a.clone(),
            state_dir: state_dir.clone(),
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(contender, SkillError::LockContention(_)));
        assert_eq!(contender.exit_code(), 1);
        release.wait();

        assert!(matches!(
            holder.join().unwrap().unwrap(),
            RunOutcome::Completed(_)
        ));
    });
    assert!(!run_a_dir.join("resume.lock").exists());

    // 2) Active Run B isolation + Real Subprocess Kill + Stale Lock Recovery
    let mut in_b = BTreeMap::new();
    in_b.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    in_b.insert("name".into(), Value::String("run_b_out.txt".into()));
    let _ = run_package_with_hooks(
        &pkg,
        &RunOptions {
            inputs: in_b,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
        &CrashAfterStepPersisted {
            target_step: "s1".into(),
            op_calls: Arc::new(AtomicUsize::new(0)),
        },
    )
    .unwrap_err();

    let mut all_ids: Vec<String> = fs::read_dir(state_dir.join("runs"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    all_ids.retain(|id| id != &run_a);
    let run_b = all_ids.pop().unwrap();
    let run_b_dir = state_dir.join("runs").join(&run_b);

    // Spawn real child process holding OS lock on run_b's resume.lock, verify contention,
    // kill child process abruptly (`child.kill()`), then verify parent resumes cleanly.
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg("_subprocess_lock_holder_helper")
        .arg("--nocapture")
        .env("SKILLMCHN_TEST_HOLD_LOCK_DIR", &run_b_dir)
        .env("SKILLMCHN_TEST_HOLD_LOCK_RUN_ID", &run_b)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut reader = BufReader::new(child.stderr.take().unwrap());
    let mut locked = false;
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap() > 0 {
        if line.trim() == "SKILLMCHN_CHILD_LOCKED" {
            locked = true;
            break;
        }
        line.clear();
    }
    assert!(locked, "child subprocess did not acquire lock cleanly");

    let live_err = resume_run(&ResumeOptions {
        run_id: run_b.clone(),
        state_dir: state_dir.clone(),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(live_err, SkillError::LockContention(_)));
    assert_eq!(live_err.exit_code(), 1);

    // Abruptly terminate child process while lock file still exists on disk.
    child.kill().unwrap();
    let _ = child.wait().unwrap();
    assert!(run_b_dir.join("resume.lock").exists());

    // Also test Run C isolation: cancelling Run C must NEVER touch Run B's stage!
    let approval_skill = tmp.path().join("iso-skill");
    write_test_skill(
        &approval_skill,
        "iso-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
workflow:
  - id: w_iso
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "iso_c.txt"] }
      content: "c"
  - id: gate
    approval:
      prompt: "ok?"
      summary_inputs: {}
"#,
    );
    let pkg_iso = load_skill_package(&approval_skill).unwrap();
    let mut in_c = BTreeMap::new();
    in_c.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
    let run_c = match run_package(
        &pkg_iso,
        &RunOptions {
            inputs: in_c,
            policy: HostPolicy {
                allowed_read: vec![ws.clone()],
                allowed_write: vec![ws.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(state_dir.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };

    // Fake another run's active staging dir in ws/.skillmchn-stage/run_other_active
    let active_other_stage = ws.join(STAGE_DIR_NAME).join("run_other_active");
    fs::create_dir_all(&active_other_stage).unwrap();
    fs::write(active_other_stage.join("f_0000.part"), b"active").unwrap();

    // Cancel Run C -> Run C's stage cleaned, `run_other_active` untouched!
    cancel_run(&state_dir, &run_c).unwrap();
    assert!(!ws.join(STAGE_DIR_NAME).join(&run_c).exists());
    assert!(active_other_stage.join("f_0000.part").exists());

    // Now resume Run B (recovering the dead child's stale resume.lock automatically).
    match resume_run(&ResumeOptions {
        run_id: run_b.clone(),
        state_dir: state_dir.clone(),
        ..Default::default()
    })
    .unwrap()
    {
        RunOutcome::Completed(_) => {
            assert_eq!(
                fs::read_to_string(ws.join("run_b_out.txt")).unwrap(),
                "final"
            );
            assert!(!run_b_dir.join("resume.lock").exists());
        }
        other => panic!("expected Completed for run_b, got {other:?}"),
    }
}

#[test]
fn wal_recovery_integration_with_durable_state() {
    let tmp = TempDirGuard::new("wal_state");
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
  - id: gate
    approval:
      prompt: "Commit?"
      summary_inputs: {}
outputs:
  first: { ref: step.f1.path }
"#,
    );
    let pkg = load_skill_package(&two_file_skill).unwrap();

    // 1) Crash after commit WAL `Committed` before state.json marked Completed:
    // Resume reconciles state -> Completed (exit 0) without deleting committed files!
    let ws1 = tmp.path().join("ws1");
    let st1 = tmp.path().join("st1");
    fs::create_dir_all(&ws1).unwrap();
    let mut in1 = BTreeMap::new();
    in1.insert(
        "dir".into(),
        Value::Path(ws1.to_string_lossy().into_owned()),
    );
    let run1 = match run_package(
        &pkg,
        &RunOptions {
            inputs: in1,
            policy: HostPolicy {
                allowed_read: vec![ws1.clone()],
                allowed_write: vec![ws1.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(st1.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };
    let resp1 = HandoffResponse {
        schema: HANDOFF_SCHEMA_V1.into(),
        run_id: run1.clone(),
        step_id: "gate".into(),
        agent_metadata: None,
        output: json!({ "approved": true }),
    };
    let crash_commit = resume_run_with_hooks(
        &ResumeOptions {
            run_id: run1.clone(),
            state_dir: st1.clone(),
            response: Some(resp1),
            ..Default::default()
        },
        &CrashAfterCommitBeforeState,
    )
    .unwrap_err();
    assert!(crash_commit.to_string().contains("after commit"));
    assert_eq!(fs::read_to_string(ws1.join("one.txt")).unwrap(), "first");
    assert_eq!(
        fs::read_to_string(ws1.join("sub/two.txt")).unwrap(),
        "second"
    );
    assert_eq!(
        inspect_run_status(&st1, &run1).unwrap().status,
        RunStatus::Committing
    );

    // Resuming (with no response needed because status is Committing) reconciles to Completed!
    match resume_run(&ResumeOptions {
        run_id: run1.clone(),
        state_dir: st1.clone(),
        response: None,
        ..Default::default()
    })
    .unwrap()
    {
        RunOutcome::Completed(receipt) => {
            assert_eq!(receipt.status, "completed");
            assert!(receipt.runtime_observed.staging.committed);
            assert_eq!(fs::read_to_string(ws1.join("one.txt")).unwrap(), "first");
        }
        other => panic!("expected reconciled Completed, got {other:?}"),
    }

    // 2) Simulated crash after WAL write (Pending) and mid-placement (entry 0 Placed):
    // Resume reconciles cleanly to RolledBack (`CommitRolledBack`), removing placed file 1!
    for (label, use_after_entry) in [("wal_pending", false), ("mid_place", true)] {
        let ws = tmp.path().join(format!("ws_{label}"));
        let st = tmp.path().join(format!("st_{label}"));
        fs::create_dir_all(&ws).unwrap();
        fs::write(ws.join("keep.txt"), b"KEEP").unwrap();
        let mut inp = BTreeMap::new();
        inp.insert("dir".into(), Value::Path(ws.to_string_lossy().into_owned()));
        let run_id = match run_package(
            &pkg,
            &RunOptions {
                inputs: inp,
                policy: HostPolicy {
                    allowed_read: vec![ws.clone()],
                    allowed_write: vec![ws.clone()],
                },
                cwd: tmp.path().to_path_buf(),
                state_dir: Some(st.clone()),
            },
        )
        .unwrap()
        {
            RunOutcome::PausedForApproval(r) => r.run_id,
            other => panic!("expected pause, got {other:?}"),
        };
        let resp = HandoffResponse {
            schema: HANDOFF_SCHEMA_V1.into(),
            run_id: run_id.clone(),
            step_id: "gate".into(),
            agent_metadata: None,
            output: json!({ "approved": true }),
        };
        if use_after_entry {
            let _ = resume_run_with_hooks(
                &ResumeOptions {
                    run_id: run_id.clone(),
                    state_dir: st.clone(),
                    response: Some(resp),
                    ..Default::default()
                },
                &CrashWithCommitHooks(CommitFailAfterEntry0),
            )
            .unwrap();
        } else {
            let _ = resume_run_with_hooks(
                &ResumeOptions {
                    run_id: run_id.clone(),
                    state_dir: st.clone(),
                    response: Some(resp),
                    ..Default::default()
                },
                &CrashWithCommitHooks(CommitFailAfterWal),
            )
            .unwrap();
        }
        assert!(!ws.join("one.txt").exists());
        assert!(!ws.join("sub/two.txt").exists());
        assert_eq!(fs::read_to_string(ws.join("keep.txt")).unwrap(), "KEEP");
        assert_eq!(
            inspect_run_status(&st, &run_id).unwrap().status,
            RunStatus::RolledBack
        );
    }

    // 3) Synthetic crash leaving state=Committing + entry 0 Placed on disk (bypassing M3 inline rollback)
    // AND Windows `share_mode(1)` lock blocking `cancel_run` until unlocked!
    let ws3 = tmp.path().join("ws_win_lock");
    let st3 = tmp.path().join("st_win_lock");
    fs::create_dir_all(&ws3).unwrap();
    fs::write(ws3.join("keep.txt"), b"KEEP").unwrap();
    let mut in3 = BTreeMap::new();
    in3.insert(
        "dir".into(),
        Value::Path(ws3.to_string_lossy().into_owned()),
    );
    let run3 = match run_package(
        &pkg,
        &RunOptions {
            inputs: in3,
            policy: HostPolicy {
                allowed_read: vec![ws3.clone()],
                allowed_write: vec![ws3.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(st3.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };
    // Simulate a crash mid-commit: move f_0000.part to one.txt, write WAL Committing/Placed, set state Committing.
    fs::copy(
        ws3.join(STAGE_DIR_NAME).join(&run3).join("f_0000.part"),
        ws3.join("one.txt"),
    )
    .unwrap();
    let wal = CommitWal {
        schema: WAL_SCHEMA_V1.into(),
        run_id: run3.clone(),
        status: WalStatus::Committing,
        entries: vec![WalEntry {
            staged_rel: "f_0000.part".into(),
            dest_rel: "one.txt".into(),
            logical_path: ws3.join("one.txt").to_string_lossy().replace('\\', "/"),
            bytes: 5,
            sha256: "sha256:00".into(),
            state: WalEntryState::Placed,
        }],
        last_error: None,
    };
    fs::write(
        ws3.join(STAGE_DIR_NAME).join(&run3).join(WAL_FILE_NAME),
        serde_json::to_vec_pretty(&wal).unwrap(),
    )
    .unwrap();
    let (r3_dir, mut s3) = load_and_validate_state(&st3, &run3).unwrap();
    s3.status = RunStatus::Committing;
    s3.pending_handoff = None;
    save_state_atomic(&r3_dir, &mut s3).unwrap();

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let locked_handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(ws3.join("one.txt"))
            .unwrap();
        let c_err = cancel_run(&st3, &run3).unwrap_err();
        assert!(matches!(c_err, SkillError::CommitFailed(_)));
        assert_eq!(c_err.exit_code(), 1);
        assert_eq!(
            inspect_run_status(&st3, &run3).unwrap().status,
            RunStatus::CommitFailed
        );
        assert!(inspect_run_status(&st3, &run3).unwrap().wal_retained);
        drop(locked_handle);
    }
    let cancelled = cancel_run(&st3, &run3).unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(!ws3.join("one.txt").exists());
    assert!(!ws3.join(STAGE_DIR_NAME).join(&run3).exists());
    assert_eq!(fs::read_to_string(ws3.join("keep.txt")).unwrap(), "KEEP");

    // 4) Staged file SHA-256 tamper mismatch -> FingerprintMismatch (exit 4)
    let ws4 = tmp.path().join("ws_tamper_stage");
    let st4 = tmp.path().join("st_tamper_stage");
    fs::create_dir_all(&ws4).unwrap();
    let mut in4 = BTreeMap::new();
    in4.insert(
        "dir".into(),
        Value::Path(ws4.to_string_lossy().into_owned()),
    );
    let run4 = match run_package(
        &pkg,
        &RunOptions {
            inputs: in4,
            policy: HostPolicy {
                allowed_read: vec![ws4.clone()],
                allowed_write: vec![ws4.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(st4.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };
    fs::write(
        ws4.join(STAGE_DIR_NAME).join(&run4).join("f_0000.part"),
        b"TAMPERED",
    )
    .unwrap();
    let err_tamper = resume_run(&ResumeOptions {
        run_id: run4.clone(),
        state_dir: st4.clone(),
        response: Some(HandoffResponse {
            schema: HANDOFF_SCHEMA_V1.into(),
            run_id: run4,
            step_id: "gate".into(),
            agent_metadata: None,
            output: json!({ "approved": true }),
        }),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_tamper, SkillError::FingerprintMismatch(_)));
    assert_eq!(err_tamper.exit_code(), 4);

    // 5) Malformed WAL on Committing run -> cancel_run refuses to report Cancelled & preserves evidence
    let ws5 = tmp.path().join("ws_bad_wal");
    let st5 = tmp.path().join("st_bad_wal");
    fs::create_dir_all(&ws5).unwrap();
    fs::write(ws5.join("valid.txt"), b"SAFE").unwrap();
    let mut in5 = BTreeMap::new();
    in5.insert(
        "dir".into(),
        Value::Path(ws5.to_string_lossy().into_owned()),
    );
    let run5 = match run_package(
        &pkg,
        &RunOptions {
            inputs: in5,
            policy: HostPolicy {
                allowed_read: vec![ws5.clone()],
                allowed_write: vec![ws5.clone()],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: Some(st5.clone()),
        },
    )
    .unwrap()
    {
        RunOutcome::PausedForApproval(r) => r.run_id,
        other => panic!("expected pause, got {other:?}"),
    };
    fs::write(
        ws5.join(STAGE_DIR_NAME).join(&run5).join(WAL_FILE_NAME),
        b"{malformed wal",
    )
    .unwrap();
    let err_bad_wal = cancel_run(&st5, &run5).unwrap_err();
    assert!(matches!(err_bad_wal, SkillError::CommitFailed(_)));
    assert_eq!(fs::read_to_string(ws5.join("valid.txt")).unwrap(), "SAFE");
    assert!(ws5
        .join(STAGE_DIR_NAME)
        .join(&run5)
        .join(WAL_FILE_NAME)
        .exists());
}

#[test]
fn agent_and_approval_handoffs_status_cancel_and_cli() {
    let tmp = TempDirGuard::new("cli_handoff");
    let ws = tmp.path().join("ws");
    let st = tmp.path().join("state");
    fs::create_dir_all(&ws).unwrap();
    fs::write(ws.join("src.txt"), b"source-data").unwrap();

    let agent_skill = tmp.path().join("agent-skill");
    write_test_skill(
        &agent_skill,
        "agent-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
limits:
  handoff_timeout_sec: 300
workflow:
  - id: read_src
    op: fs.read_text
    inputs: { path: { path_join: [{ ref: input.dir }, "src.txt"] } }
  - id: draft
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "draft.txt"] }
      content: { ref: step.read_src.content }
  - id: review
    agent:
      task: "Review draft.txt and provide sign-off."
      inputs:
        draft_path: { ref: step.draft.path }
        bytes: { ref: step.draft.bytes_written }
      output_schema:
        acceptable: { type: boolean, required: true }
        note: { type: string, required: true }
  - id: enforce_review
    assert:
      condition: { eq: [{ ref: step.review.acceptable }, true] }
      message: "Agent review rejected output"
outputs:
  final_note: { ref: step.review.note }
"#,
    );

    let bin = env!("CARGO_BIN_EXE_skillmchn");

    // 1) CLI `run --json` pauses at `review` (exit 2, HandoffRequest with staged_preview_paths)
    let out1 = Command::new(bin)
        .args([
            "run",
            agent_skill.to_str().unwrap(),
            "--input",
            &format!("dir={}", ws.display()),
            "--allow-read",
            ws.to_str().unwrap(),
            "--allow-write",
            ws.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out1.status.code(), Some(2));
    let handoff_req: serde_json::Value = serde_json::from_slice(&out1.stdout).unwrap();
    assert_eq!(handoff_req["schema"], "skillmchn/handoff/v1");
    assert_eq!(handoff_req["kind"], "agent_handoff");
    assert_eq!(handoff_req["step_id"], "review");
    assert_eq!(
        handoff_req["staged_preview_paths"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let run_id = handoff_req["run_id"].as_str().unwrap().to_string();
    assert!(!ws.join("draft.txt").exists());
    assert!(ws.join(STAGE_DIR_NAME).join(&run_id).exists());

    // 2) CLI `status --json` exits 0 without modifying state.json or creating resume.lock
    let state_path = st.join("runs").join(&run_id).join(STATE_FILE_NAME);
    let state_bytes_before = fs::read(&state_path).unwrap();
    let out_status = Command::new(bin)
        .args([
            "status",
            &run_id,
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_status.status.code(), Some(0));
    let status_json: serde_json::Value = serde_json::from_slice(&out_status.stdout).unwrap();
    assert_eq!(status_json["schema"], "skillmchn/status/v1");
    assert_eq!(status_json["status"], "waiting_for_agent");
    assert_eq!(status_json["pending_step_id"], "review");
    assert_eq!(status_json["lock_present"], false);
    assert_eq!(fs::read(&state_path).unwrap(), state_bytes_before);
    assert!(!st.join("runs").join(&run_id).join("resume.lock").exists());

    // 3) Invalid agent response (unknown field / wrong type) rejected with exit 4 & state preserved
    let bad_resp_file = tmp.path().join("bad_resp.json");
    fs::write(
        &bad_resp_file,
        serde_json::to_vec_pretty(&json!({
            "schema": "skillmchn/handoff/v1",
            "run_id": run_id,
            "step_id": "review",
            "output": { "acceptable": "not-a-bool", "note": "bad", "extra": 123 }
        }))
        .unwrap(),
    )
    .unwrap();
    let out_bad = Command::new(bin)
        .args([
            "resume",
            &run_id,
            "--response",
            bad_resp_file.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_bad.status.code(), Some(4));
    assert_eq!(
        inspect_run_status(&st, &run_id).unwrap().status,
        RunStatus::WaitingForAgent
    );

    // 4) Valid agent response resumes, validates schema, separates agent_claimed, and commits (exit 0)
    let good_resp_file = tmp.path().join("good_resp.json");
    fs::write(
        &good_resp_file,
        serde_json::to_vec_pretty(&json!({
            "schema": "skillmchn/handoff/v1",
            "run_id": run_id,
            "step_id": "review",
            "agent_metadata": { "agent": "test-runner" },
            "output": { "acceptable": true, "note": "Verified clear" }
        }))
        .unwrap(),
    )
    .unwrap();
    let out_ok = Command::new(bin)
        .args([
            "resume",
            &run_id,
            "--response",
            good_resp_file.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_ok.status.code(), Some(0));
    let receipt_json: serde_json::Value = serde_json::from_slice(&out_ok.stdout).unwrap();
    assert_eq!(receipt_json["schema"], "skillmchn/receipt/v1");
    assert_eq!(receipt_json["status"], "completed");
    assert_eq!(
        receipt_json["runtime_observed"]["policy_enforcement"]["response_schema_validation"],
        "validated"
    );
    assert_eq!(
        receipt_json["agent_claimed"]["handoffs"][0]["output"]["note"],
        "Verified clear"
    );
    assert_eq!(
        receipt_json["operation_reported"]["outputs"]["final_note"],
        "Verified clear"
    );
    assert_eq!(
        fs::read_to_string(ws.join("draft.txt")).unwrap(),
        "source-data"
    );
    assert!(!ws.join(STAGE_DIR_NAME).exists());

    // Cannot cancel a completed run -> exit 4
    let out_cancel_done = Command::new(bin)
        .args([
            "cancel",
            &run_id,
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_cancel_done.status.code(), Some(4));

    // 5) Approval handoff CLI lifecycle: exit 3 -> missing response exit 4 -> rejected exit 1 -> cancel exit 6
    let ws2 = tmp.path().join("ws_appr");
    fs::create_dir_all(&ws2).unwrap();
    let appr_skill = tmp.path().join("appr-skill");
    write_test_skill(
        &appr_skill,
        "appr-skill",
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
    write: [{ ref: input.dir }]
    overwrite: false
limits:
  handoff_timeout_sec: 10
workflow:
  - id: w
    op: fs.write_text
    inputs:
      path: { path_join: [{ ref: input.dir }, "approved_out.txt"] }
      content: "payload"
  - id: gate
    approval:
      prompt: "Proceed with commit?"
      summary_inputs: { target: { ref: step.w.path } }
"#,
    );

    // Pause run #1 -> missing response rejected -> reject approval (`approved: false`) rolls back (exit 1)
    let out_p1 = Command::new(bin)
        .args([
            "run",
            appr_skill.to_str().unwrap(),
            "--input",
            &format!("dir={}", ws2.display()),
            "--allow-read",
            ws2.to_str().unwrap(),
            "--allow-write",
            ws2.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_p1.status.code(), Some(3));
    let p1_req: serde_json::Value = serde_json::from_slice(&out_p1.stdout).unwrap();
    assert_eq!(p1_req["kind"], "approval_request");
    let p1_id = p1_req["run_id"].as_str().unwrap().to_string();

    // Missing --response does NOT auto-approve!
    let out_missing = Command::new(bin)
        .args([
            "resume",
            &p1_id,
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_missing.status.code(), Some(4));

    let deny_file = tmp.path().join("deny.json");
    fs::write(
        &deny_file,
        serde_json::to_vec_pretty(&json!({
            "schema": "skillmchn/handoff/v1",
            "run_id": p1_id,
            "step_id": "gate",
            "output": { "approved": false, "comment": "Not ready" }
        }))
        .unwrap(),
    )
    .unwrap();
    let out_deny = Command::new(bin)
        .args([
            "resume",
            &p1_id,
            "--response",
            deny_file.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_deny.status.code(), Some(1));
    let deny_rec: serde_json::Value = serde_json::from_slice(&out_deny.stdout).unwrap();
    assert_eq!(deny_rec["status"], "rolled_back");
    assert!(!ws2.join("approved_out.txt").exists());
    assert!(!ws2.join(STAGE_DIR_NAME).exists());

    // Pause run #2 -> check expired timeout AND CLI `cancel` (exit 6 + idempotent repeat exit 6)
    let out_p2 = Command::new(bin)
        .args([
            "run",
            appr_skill.to_str().unwrap(),
            "--input",
            &format!("dir={}", ws2.display()),
            "--allow-read",
            ws2.to_str().unwrap(),
            "--allow-write",
            ws2.to_str().unwrap(),
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_p2.status.code(), Some(3));
    let p2_req: serde_json::Value = serde_json::from_slice(&out_p2.stdout).unwrap();
    let p2_id = p2_req["run_id"].as_str().unwrap().to_string();

    // Expired handoff_timeout_sec rejected with exit 4
    let (p2_dir, mut s_p2) = load_and_validate_state(&st, &p2_id).unwrap();
    s_p2.paused_at_epoch_sec = Some(1);
    save_state_atomic(&p2_dir, &mut s_p2).unwrap();
    let err_exp = resume_run(&ResumeOptions {
        run_id: p2_id.clone(),
        state_dir: st.clone(),
        response: Some(HandoffResponse {
            schema: HANDOFF_SCHEMA_V1.into(),
            run_id: p2_id.clone(),
            step_id: "gate".into(),
            agent_metadata: None,
            output: json!({ "approved": true }),
        }),
        ..Default::default()
    })
    .unwrap_err();
    assert!(matches!(err_exp, SkillError::StateError(_)));
    assert_eq!(err_exp.exit_code(), 4);

    // Cancel via CLI (exit 6), cleans staging, repeat cancel is idempotent (exit 6).
    let out_cancel = Command::new(bin)
        .args([
            "cancel",
            &p2_id,
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_cancel.status.code(), Some(6));
    let cancel_rec: serde_json::Value = serde_json::from_slice(&out_cancel.stdout).unwrap();
    assert_eq!(cancel_rec["status"], "cancelled");
    assert!(!ws2.join(STAGE_DIR_NAME).exists());

    let out_cancel2 = Command::new(bin)
        .args([
            "cancel",
            &p2_id,
            "--state-dir",
            st.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out_cancel2.status.code(), Some(6));
}
