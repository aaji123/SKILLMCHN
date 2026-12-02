use skillmchn::ir::lower_and_validate;
use skillmchn::manifest::parse_workflow_manifest;
use skillmchn::path_norm::normalize_relative_path;
use skillmchn::SkillError;

#[test]
fn blocks_windows_ads_trailing_dots_devices_and_staging_paths() {
    let dangerous = [
        "../outside.txt",
        "sub/../../outside.txt",
        "assets\\hero.png",
        "C:/Windows/win.ini",
        "C:outside.txt",
        "allowed.txt:hidden_stream",
        "file. ",
        "file.",
        "CON",
        "NUL.txt",
        "COM1",
        "LPT3",
        ".skillmchn-stage/run_1/out.png",
        "assets/.skillmchn/state.json",
        "/etc/passwd",
        "bad\0.txt",
    ];
    for p in dangerous {
        let err = normalize_relative_path(p).unwrap_err();
        assert_eq!(err.exit_code(), 5, "path {p:?} should fail with exit 5");
    }
}

#[test]
fn rejects_yaml_bombs_deep_nesting_and_duplicate_keys() {
    // Billion-laughs anchor bomb
    let mut bomb = String::from(
        "schema: skillmchn/v1\na: &a [\"x\",\"x\",\"x\",\"x\",\"x\",\"x\",\"x\",\"x\",\"x\"]\n",
    );
    let keys = ["b", "c", "d", "e", "f", "g", "h"];
    let mut prev = "a";
    for k in keys {
        bomb.push_str(&format!(
            "{k}: &{k} [*{prev},*{prev},*{prev},*{prev},*{prev},*{prev},*{prev},*{prev},*{prev}]\n"
        ));
        prev = k;
    }
    let err = parse_workflow_manifest(&bomb).unwrap_err();
    assert!(matches!(err, SkillError::ManifestParse(_)));

    // 100-deep nesting
    let deep = format!(
        "schema: skillmchn/v1\nworkflow: {}",
        "[".repeat(100) + "1" + &"]".repeat(100)
    );
    let err = parse_workflow_manifest(&deep).unwrap_err();
    assert!(matches!(err, SkillError::ManifestParse(_)));

    // Duplicate mapping keys
    let dup_key = "schema: skillmchn/v1\nschema: skillmchn/v2\nworkflow: []\n";
    let err = parse_workflow_manifest(dup_key).unwrap_err();
    assert!(matches!(err, SkillError::ManifestParse(_)));
}

#[test]
fn rejects_string_interpolation_and_mixed_ref_keys_and_allows_literal_escape() {
    let interp = r#"
schema: skillmchn/v1
inputs:
  dir: { type: path, required: true }
workflow:
  - id: s1
    op: fs.stat
    inputs:
      path: "${input.dir}/file.txt"
"#;
    let err = lower_and_validate(parse_workflow_manifest(interp).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));

    let mixed_ref = r#"
schema: skillmchn/v1
workflow:
  - id: s1
    op: fs.write_text
    inputs:
      path: "./out.txt"
      content:
        ref: "input.x"
        extra: "dropped_by_untagged"
"#;
    let err = lower_and_validate(parse_workflow_manifest(mixed_ref).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));

    let literal_escape = r#"
schema: skillmchn/v1
workflow:
  - id: ask
    agent:
      task: "Check"
      inputs:
        metadata:
          literal:
            ref: "plain_user_key"
            extra: 42
      output_schema:
        ok: { type: boolean, required: true }
"#;
    assert!(lower_and_validate(parse_workflow_manifest(literal_escape).unwrap()).is_ok());
}

#[test]
fn enforces_when_skip_flow_safety_via_step_ran() {
    // Unguarded downstream read of `when`-guarded step must fail validation
    let unsafe_when = r#"
schema: skillmchn/v1
inputs:
  run_hash: { type: boolean, default: false }
workflow:
  - id: hash
    when: { eq: [{ ref: input.run_hash }, true] }
    op: fs.sha256
    inputs:
      path: "./a.txt"
  - id: save
    op: fs.write_text
    inputs:
      path: "./out.txt"
      content: { ref: step.hash.sha256 }
"#;
    let err = lower_and_validate(parse_workflow_manifest(unsafe_when).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));

    // Guarded by `{ step_ran: "hash" }` must succeed
    let safe_when = r#"
schema: skillmchn/v1
inputs:
  run_hash: { type: boolean, default: false }
workflow:
  - id: hash
    when: { eq: [{ ref: input.run_hash }, true] }
    op: fs.sha256
    inputs:
      path: "./a.txt"
  - id: save
    when: { step_ran: "hash" }
    op: fs.write_text
    inputs:
      path: "./out.txt"
      content: { ref: step.hash.sha256 }
"#;
    assert!(lower_and_validate(parse_workflow_manifest(safe_when).unwrap()).is_ok());
}

#[test]
fn enforces_0_1_0_capability_restrictions() {
    let net_true = "schema: skillmchn/v1\ncapabilities:\n  network: true\nworkflow:\n  - id: s1\n    op: fs.stat\n    inputs: { path: \"./a\" }\n";
    let err = lower_and_validate(parse_workflow_manifest(net_true).unwrap()).unwrap_err();
    assert_eq!(err.exit_code(), 5);

    let shell_true = "schema: skillmchn/v1\ncapabilities:\n  shell: true\nworkflow:\n  - id: s1\n    op: fs.stat\n    inputs: { path: \"./a\" }\n";
    let err = lower_and_validate(parse_workflow_manifest(shell_true).unwrap()).unwrap_err();
    assert_eq!(err.exit_code(), 5);

    let overwrite_true = "schema: skillmchn/v1\ncapabilities:\n  filesystem:\n    overwrite: true\nworkflow:\n  - id: s1\n    op: fs.stat\n    inputs: { path: \"./a\" }\n";
    let err = lower_and_validate(parse_workflow_manifest(overwrite_true).unwrap()).unwrap_err();
    assert_eq!(err.exit_code(), 4);
}
