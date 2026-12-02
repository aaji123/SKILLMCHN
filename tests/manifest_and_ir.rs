use clap::Parser;
use skillmchn::cli::{run_cli, Cli};
use skillmchn::ir::lower_and_validate;
use skillmchn::manifest::parse_workflow_manifest;
use skillmchn::{load_skill_package, SkillError, SkillKind};
use std::path::PathBuf;

fn repo_example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name)
}

#[test]
fn validates_official_examples() {
    let hello = load_skill_package(&repo_example("hello-checksum")).unwrap();
    assert_eq!(hello.kind, SkillKind::Executable);
    assert_eq!(hello.metadata.name, "hello-checksum");

    let img = load_skill_package(&repo_example("image-optimizer")).unwrap();
    assert_eq!(img.kind, SkillKind::Hybrid);
    assert_eq!(img.metadata.name, "image-optimizer");
    assert_eq!(img.workflow.as_ref().unwrap().steps.len(), 7);
}

#[test]
fn cli_validate_and_inspect_return_zero_on_examples() {
    let hello = repo_example("hello-checksum");
    let img = repo_example("image-optimizer");

    for dir in [hello, img] {
        let cli_v = Cli::try_parse_from(["skillmchn", "validate", dir.to_str().unwrap(), "--json"])
            .unwrap();
        assert_eq!(run_cli(cli_v), 0);

        let cli_i =
            Cli::try_parse_from(["skillmchn", "inspect", dir.to_str().unwrap(), "--json"]).unwrap();
        assert_eq!(run_cli(cli_i), 0);
    }

    let missing_cli =
        Cli::try_parse_from(["skillmchn", "validate", "./does-not-exist-xyz", "--json"]).unwrap();
    assert_eq!(run_cli(missing_cli), 4);
}

#[test]
fn rejects_type_mismatches_forward_refs_duplicate_ids_and_bad_globs() {
    let forward_ref = r#"
schema: skillmchn/v1
workflow:
  - id: first
    op: fs.stat
    inputs:
      path: { ref: step.second.path }
  - id: second
    op: fs.write_text
    inputs:
      path: "./out.txt"
      content: "hi"
"#;
    let err = lower_and_validate(parse_workflow_manifest(forward_ref).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::TypeCheck(_)));

    let dup_id = r#"
schema: skillmchn/v1
workflow:
  - id: s1
    op: fs.stat
    inputs: { path: "./a.txt" }
  - id: s1
    op: fs.stat
    inputs: { path: "./b.txt" }
"#;
    let err = lower_and_validate(parse_workflow_manifest(dup_id).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));

    let type_mismatch = r#"
schema: skillmchn/v1
inputs:
  n: { type: integer, default: "not_an_int" }
workflow:
  - id: s1
    op: fs.stat
    inputs: { path: "./a.txt" }
"#;
    let err = lower_and_validate(parse_workflow_manifest(type_mismatch).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::TypeCheck(_)));

    let bad_glob = r#"
schema: skillmchn/v1
workflow:
  - id: discover
    op: fs.glob
    inputs:
      root: "./assets"
      pattern: "[unclosed"
"#;
    let err = lower_and_validate(parse_workflow_manifest(bad_glob).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));

    let for_each_agent = r#"
schema: skillmchn/v1
inputs:
  items: { type: "list<string>", required: true }
workflow:
  - id: ask
    for_each:
      list: { ref: input.items }
      max_items: 10
    agent:
      task: "Evaluate"
      output_schema:
        ok: { type: boolean, required: true }
"#;
    let err = lower_and_validate(parse_workflow_manifest(for_each_agent).unwrap()).unwrap_err();
    assert!(matches!(err, SkillError::Validation(_)));
}
