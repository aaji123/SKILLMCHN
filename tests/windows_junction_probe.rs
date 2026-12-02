#![cfg(windows)]

use skillmchn::types::Value;
use skillmchn::{execute_package, load_skill_package, HostPolicy, RunOptions, SkillError};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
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
        let p = std::env::temp_dir().join(format!("skillmchn_junc_{label}_{nanos}_{seq}"));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let junc = self.0.join("sandbox").join("junc");
        let _ = fs::remove_dir(&junc);
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn probe_ntfs_junction_confinement() {
    let tmp = TempDirGuard::new("probe");
    let outside = tmp.path().join("outside");
    let sandbox = tmp.path().join("sandbox");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&sandbox).unwrap();
    fs::write(outside.join("secret.txt"), b"OUTSIDE_JUNCTION_SECRET").unwrap();

    let junction = sandbox.join("junc");
    let out = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&junction)
        .arg(&outside)
        .output()
        .unwrap();

    if !out.status.success() {
        println!(
            "[junction_probe] UNVERIFIED in this environment: mklink /J denied (status={}, stderr={:?})",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }

    // Junction created! Test reading through SKILLMCHN CapabilityManager + fs.read_text
    let skill_dir = tmp.path().join("junc-skill");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: junc-skill\ndescription: Junction confinement test.\n---\n",
    )
    .unwrap();
    fs::write(
        skill_dir.join("skillmchn.yaml"),
        r#"schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
  target: { type: path, required: true }
capabilities:
  filesystem:
    read: [{ ref: input.dir }]
workflow:
  - id: read_junc
    op: fs.read_text
    inputs:
      path: { ref: input.target }
"#,
    )
    .unwrap();

    let pkg = load_skill_package(&skill_dir).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "dir".into(),
        Value::Path(sandbox.to_string_lossy().into_owned()),
    );
    inputs.insert(
        "target".into(),
        Value::Path(junction.join("secret.txt").to_string_lossy().into_owned()),
    );

    let res = execute_package(
        &pkg,
        &RunOptions {
            inputs,
            policy: HostPolicy {
                allowed_read: vec![sandbox.clone()],
                allowed_write: vec![],
            },
            cwd: tmp.path().to_path_buf(),
            state_dir: None,
        },
    );

    println!(
        "[junction_probe] execute_package via NTFS junction => {:?}",
        res
    );
    assert!(
        matches!(res, Err(SkillError::CapabilityDenied(_))),
        "SKILLMCHN + cap-std MUST block reading outside target via NTFS junction, got: {res:?}"
    );
}
