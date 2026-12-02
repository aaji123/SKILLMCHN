use clap::Parser;
use skillmchn::cli::{run_cli, Cli};
use skillmchn::types::Value;
use skillmchn::{execute_package, load_skill_package, HostPolicy, RunOptions, SkillError};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("skillmchn_m2_test_{label}_{nanos}_{seq}"));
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

#[test]
fn runs_dir_inventory_with_and_without_hashes_and_sorted_globs() {
    let tmp = TempDirGuard::new("inventory");
    let data = tmp.path().join("docs");
    fs::create_dir_all(data.join("sub")).unwrap();
    fs::write(data.join("z.txt"), b"zeta").unwrap();
    fs::write(data.join("a.txt"), b"alpha").unwrap();
    fs::write(data.join("sub/m.txt"), b"middle").unwrap();
    // Internal runtime dirs must be excluded from fs.glob
    fs::create_dir_all(data.join(".skillmchn-stage/run_1")).unwrap();
    fs::write(data.join(".skillmchn-stage/run_1/staged.txt"), b"HIDDEN").unwrap();
    fs::create_dir_all(data.join(".skillmchn/runs")).unwrap();
    fs::write(data.join(".skillmchn/runs/state.txt"), b"HIDDEN2").unwrap();

    let pkg = load_skill_package(&repo_example("dir-inventory")).unwrap();

    // 1) Run with include_hashes=true
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "directory".to_string(),
        Value::Path(data.to_string_lossy().into_owned()),
    );
    let res = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![data.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap();

    assert!(res.is_ok());
    assert_eq!(
        res.operation_reported.outputs.get("file_count"),
        Some(&Value::Integer(3))
    );
    let files = match res.operation_reported.outputs.get("files").unwrap() {
        Value::List(v) => v
            .iter()
            .map(|x| match x {
                Value::Path(s) => s.clone(),
                _ => panic!("expected Path"),
            })
            .collect::<Vec<_>>(),
        _ => panic!("expected List"),
    };
    assert_eq!(files.len(), 3);
    assert!(files[0].ends_with("/a.txt"));
    assert!(files[1].ends_with("/sub/m.txt"));
    assert!(files[2].ends_with("/z.txt"));
    assert!(files.iter().all(|f| !f.contains(".skillmchn")));
    assert_eq!(res.runtime_observed.steps[3].id, "hashes");
    assert_eq!(res.runtime_observed.steps[3].status, "success");

    // 2) Run via CLI with include_hashes=false (exercises `when` skip + `step_ran` gating)
    let cli = Cli::try_parse_from([
        "skillmchn",
        "run",
        repo_example("dir-inventory").to_str().unwrap(),
        "--input",
        &format!("directory={}", data.display()),
        "--input",
        "include_hashes=false",
        "--allow-read",
        data.to_str().unwrap(),
        "--state-dir",
        tmp.path().join("state").to_str().unwrap(),
        "--json",
    ])
    .unwrap();
    assert_eq!(run_cli(cli), 0);
}

#[test]
fn enforces_capability_intersection_and_denies_missing_or_narrowed_access() {
    let tmp = TempDirGuard::new("caps");
    let parent = tmp.path().join("parent");
    let allowed_sub = parent.join("allowed_sub");
    let forbidden_sub = parent.join("forbidden_sub");
    fs::create_dir_all(&allowed_sub).unwrap();
    fs::create_dir_all(&forbidden_sub).unwrap();
    fs::write(allowed_sub.join("ok.txt"), b"ok").unwrap();
    fs::write(forbidden_sub.join("secret.txt"), b"SECRET").unwrap();

    // Missing --allow-read must fail with exit 5
    let cli_denied = Cli::try_parse_from([
        "skillmchn",
        "run",
        repo_example("dir-inventory").to_str().unwrap(),
        "--input",
        &format!("directory={}", allowed_sub.display()),
        "--state-dir",
        tmp.path().join("state_denied").to_str().unwrap(),
        "--json",
    ])
    .unwrap();
    assert_eq!(run_cli(cli_denied), 5);

    // Skill requests ONLY `allowed_sub`, even though host grants `parent`:
    // Reading `forbidden_sub/secret.txt` must STILL fail with CapabilityDenied (intersection)!
    let skill_dir = tmp.path().join("narrow-skill");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: narrow-skill\ndescription: Narrow cap test.\n---\n",
    )
    .unwrap();
    fs::write(
        skill_dir.join("skillmchn.yaml"),
        r#"schema: skillmchn/v1
inputs:
  allowed_dir: { type: path, required: true }
  target_file: { type: path, required: true }
capabilities:
  filesystem:
    read:
      - { ref: input.allowed_dir }
workflow:
  - id: read_target
    op: fs.read_text
    inputs:
      path: { ref: input.target_file }
"#,
    )
    .unwrap();

    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "allowed_dir".into(),
        Value::Path(allowed_sub.to_string_lossy().into_owned()),
    );
    inputs.insert(
        "target_file".into(),
        Value::Path(
            forbidden_sub
                .join("secret.txt")
                .to_string_lossy()
                .into_owned(),
        ),
    );
    let err = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![parent.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), 5);
}

#[test]
fn enforces_limits_contracts_and_unsupported_milestone_ops() {
    let tmp = TempDirGuard::new("limits_contracts");
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("big.txt"), b"0123456789ABCDEF").unwrap(); // 16 bytes
    fs::write(data.join("a.txt"), b"1").unwrap();
    fs::write(data.join("b.txt"), b"2").unwrap();

    // 1) max_output_bytes limit exceeded -> exit 1
    let skill_bytes = tmp.path().join("byte-cap");
    fs::create_dir_all(&skill_bytes).unwrap();
    fs::write(
        skill_bytes.join("SKILL.md"),
        "---\nname: byte-cap\ndescription: Byte cap test.\n---\n",
    )
    .unwrap();
    fs::write(
        skill_bytes.join("skillmchn.yaml"),
        r#"schema: skillmchn/v1
inputs:
  file: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.file }]
limits:
  max_output_bytes: 8
workflow:
  - id: r
    op: fs.read_text
    inputs: { path: { ref: input.file } }
"#,
    )
    .unwrap();
    let pkg = load_skill_package(&skill_bytes).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "file".into(),
        Value::Path(data.join("big.txt").to_string_lossy().into_owned()),
    );
    let err = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![data.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err, SkillError::LimitExceeded(_)));
    assert_eq!(err.exit_code(), 1);

    // 2) for_each max_items exceeded -> exit 1
    let skill_loop = tmp.path().join("loop-cap");
    fs::create_dir_all(&skill_loop).unwrap();
    fs::write(
        skill_loop.join("SKILL.md"),
        "---\nname: loop-cap\ndescription: Loop cap test.\n---\n",
    )
    .unwrap();
    fs::write(
        skill_loop.join("skillmchn.yaml"),
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
limits:
  max_items: 2
workflow:
  - id: discover
    op: fs.glob
    inputs: { root: { ref: input.dir }, pattern: "*.txt" }
  - id: st
    op: fs.stat
    for_each: { list: { ref: step.discover.files }, max_items: 2 }
    inputs: { path: { ref: item } }
"#,
    )
    .unwrap();
    let pkg_loop = load_skill_package(&skill_loop).unwrap();
    let mut inputs_loop = BTreeMap::new();
    inputs_loop.insert(
        "dir".into(),
        Value::Path(data.to_string_lossy().into_owned()),
    );
    let err_loop = execute_package(
        &pkg_loop,
        &RunOptions {
            inputs: inputs_loop,
            policy: HostPolicy {
                allowed_read: vec![data.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err_loop, SkillError::LimitExceeded(_)));

    // 3) Precondition / assert failure -> ContractFailed (exit 1)
    let empty_dir = tmp.path().join("empty");
    fs::create_dir_all(&empty_dir).unwrap();
    let pkg_inv = load_skill_package(&repo_example("dir-inventory")).unwrap();
    let mut inv_in = BTreeMap::new();
    inv_in.insert(
        "directory".into(),
        Value::Path(empty_dir.to_string_lossy().into_owned()),
    );
    let err_assert = execute_package(
        &pkg_inv,
        &RunOptions {
            inputs: inv_in,
            policy: HostPolicy {
                allowed_read: vec![empty_dir],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err_assert, SkillError::ContractFailed(_)));
    assert_eq!(err_assert.exit_code(), 1);

    // 4) Milestone 5 op (`image.inspect`) returns UnsupportedInMilestone (exit 4)
    let img_dir = tmp.path().join("imgs");
    fs::create_dir_all(&img_dir).unwrap();
    fs::write(img_dir.join("hero.png"), b"not-a-real-png").unwrap();
    let pkg_img = load_skill_package(&repo_example("image-optimizer")).unwrap();
    let mut img_in = BTreeMap::new();
    img_in.insert(
        "directory".into(),
        Value::Path(img_dir.to_string_lossy().into_owned()),
    );
    let err_m5 = execute_package(
        &pkg_img,
        &RunOptions {
            inputs: img_in,
            policy: HostPolicy {
                allowed_read: vec![img_dir.clone()],
                allowed_write: vec![img_dir],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    )
    .unwrap_err();
    assert!(matches!(err_m5, SkillError::UnsupportedInMilestone(_)));
    assert_eq!(err_m5.exit_code(), 4);
}
