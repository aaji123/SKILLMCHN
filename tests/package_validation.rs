use skillmchn::{load_skill_package, SkillError, SkillKind};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("skillmchn_pkg_test_{label}_{nanos}_{seq}"));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn create_skill_dir(root: &Path, name: &str, skill_md: &str, wf_yaml: Option<&str>) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), skill_md).unwrap();
    if let Some(y) = wf_yaml {
        fs::write(dir.join("skillmchn.yaml"), y).unwrap();
    }
    dir
}

#[test]
fn classifies_knowledge_executable_and_hybrid_skills() {
    let tmp = TempTestDir::new("classify");
    let root = tmp.path();

    let knowledge = create_skill_dir(
        root,
        "know-me",
        "---\nname: know-me\ndescription: Knowledge only skill.\n---\n# Guide\n",
        None,
    );
    let pkg_k = load_skill_package(&knowledge).unwrap();
    assert_eq!(pkg_k.kind, SkillKind::Knowledge);
    assert!(pkg_k.workflow.is_none());

    let exe = create_skill_dir(
        root,
        "exe-me",
        "---\nname: exe-me\ndescription: Executable skill.\n---\n",
        Some(
            "schema: skillmchn/v1\nworkflow:\n  - id: s1\n    op: fs.stat\n    inputs:\n      path: \"./a.txt\"\n",
        ),
    );
    let pkg_e = load_skill_package(&exe).unwrap();
    assert_eq!(pkg_e.kind, SkillKind::Executable);

    let hyb = create_skill_dir(
        root,
        "hyb-me",
        "---\nname: hyb-me\ndescription: Hybrid skill.\n---\n",
        Some(
            "schema: skillmchn/v1\nworkflow:\n  - id: a1\n    agent:\n      task: \"Judge\"\n      output_schema:\n        ok: { type: boolean, required: true }\n",
        ),
    );
    let pkg_h = load_skill_package(&hyb).unwrap();
    assert_eq!(pkg_h.kind, SkillKind::Hybrid);
}

#[test]
fn rejects_invalid_agentskills_frontmatter() {
    let tmp = TempTestDir::new("frontmatter");
    let root = tmp.path();

    let mismatch = create_skill_dir(
        root,
        "dir-a",
        "---\nname: dir-b\ndescription: Mismatched.\n---\n",
        None,
    );
    assert!(matches!(
        load_skill_package(&mismatch),
        Err(SkillError::Validation(_))
    ));

    let bad_chars = create_skill_dir(
        root,
        "BadName",
        "---\nname: BadName\ndescription: Bad chars.\n---\n",
        None,
    );
    assert!(matches!(
        load_skill_package(&bad_chars),
        Err(SkillError::Validation(_))
    ));

    let no_fm = create_skill_dir(root, "no-fm", "# Just Markdown\n", None);
    assert!(matches!(
        load_skill_package(&no_fm),
        Err(SkillError::PackageLoad(_))
    ));

    let long_compat = "x".repeat(501);
    let too_long = create_skill_dir(
        root,
        "long-compat",
        &format!("---\nname: long-compat\ndescription: ok\ncompatibility: {long_compat}\n---\n"),
        None,
    );
    assert!(matches!(
        load_skill_package(&too_long),
        Err(SkillError::Validation(_))
    ));
}

#[test]
fn fingerprint_is_deterministic_across_crlf_and_lf_and_assets() {
    let tmp = TempTestDir::new("fingerprint");
    let root = tmp.path();

    let lf_dir = root.join("lf-pkg");
    let root2 = root.join("second");
    let lf_dir2 = root2.join("lf-pkg");
    fs::create_dir_all(lf_dir.join("assets/sub")).unwrap();
    fs::create_dir_all(lf_dir2.join("assets/sub")).unwrap();

    let md = "---\nname: lf-pkg\ndescription: Determinism test.\n---\nBody\n";
    let wf = "schema: skillmchn/v1\nworkflow:\n  - id: s1\n    op: fs.stat\n    inputs:\n      path: \"./a.txt\"\n";

    fs::write(lf_dir.join("SKILL.md"), md).unwrap();
    fs::write(lf_dir.join("skillmchn.yaml"), wf).unwrap();
    fs::write(lf_dir.join("assets/sub/a.bin"), b"A").unwrap();
    fs::write(lf_dir.join("assets/b.bin"), b"B").unwrap();

    fs::write(lf_dir2.join("SKILL.md"), md.replace('\n', "\r\n")).unwrap();
    fs::write(lf_dir2.join("skillmchn.yaml"), wf.replace('\n', "\r\n")).unwrap();
    fs::write(lf_dir2.join("assets/sub/a.bin"), b"A").unwrap();
    fs::write(lf_dir2.join("assets/b.bin"), b"B").unwrap();

    let p1 = load_skill_package(&lf_dir).unwrap();
    let p2 = load_skill_package(&lf_dir2).unwrap();
    assert_eq!(p1.fingerprint, p2.fingerprint);

    fs::write(lf_dir2.join("assets/b.bin"), b"C").unwrap();
    let p3 = load_skill_package(&lf_dir2).unwrap();
    assert_ne!(p1.fingerprint, p3.fingerprint);
}
