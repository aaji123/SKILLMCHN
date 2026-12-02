use crate::error::SkillError;
use crate::ir::{lower_and_validate, WorkflowIr};
use crate::manifest::{parse_skill_md_frontmatter, parse_workflow_manifest, MAX_MANIFEST_BYTES};
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillKind {
    Knowledge,
    Executable,
    Hybrid,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillMetadata {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_tools: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkillPackage {
    pub root: PathBuf,
    pub kind: SkillKind,
    pub metadata: SkillMetadata,
    pub fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<WorkflowIr>,
}

fn read_bounded_utf8(dir: &Dir, rel: &str, max_bytes: usize) -> Result<String, SkillError> {
    let mut file = dir
        .open(rel)
        .map_err(|e| SkillError::PackageLoad(format!("failed to open {rel:?}: {e}")))?;
    let meta = file.metadata()?;
    if meta.len() > max_bytes as u64 {
        return Err(SkillError::ManifestParse(format!(
            "{rel:?} exceeds maximum size ({} > {max_bytes} bytes)",
            meta.len()
        )));
    }
    let mut buf = String::new();
    file.read_to_string(&mut buf)
        .map_err(|e| SkillError::PackageLoad(format!("failed to read {rel:?} as UTF-8: {e}")))?;
    Ok(buf)
}

fn read_bounded_bytes(dir: &Dir, rel: &str, max_bytes: usize) -> Result<Vec<u8>, SkillError> {
    let mut file = dir
        .open(rel)
        .map_err(|e| SkillError::PackageLoad(format!("failed to open asset {rel:?}: {e}")))?;
    let meta = file.metadata()?;
    if meta.len() > max_bytes as u64 {
        return Err(SkillError::PackageLoad(format!(
            "asset {rel:?} exceeds 16 MiB fingerprint cap ({} bytes)",
            meta.len()
        )));
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

fn extract_frontmatter(skill_md: &str) -> Result<(&str, &str), SkillError> {
    let normalized_start = skill_md.strip_prefix('\u{feff}').unwrap_or(skill_md);
    let rest = if let Some(r) = normalized_start.strip_prefix("---\r\n") {
        r
    } else if let Some(r) = normalized_start.strip_prefix("---\n") {
        r
    } else {
        return Err(SkillError::PackageLoad(
            "SKILL.md must begin with YAML frontmatter delimited by '---'".into(),
        ));
    };

    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "---" {
            let fm = &rest[..offset];
            let body = &rest[offset + line.len()..];
            return Ok((fm, body));
        }
        offset += line.len();
    }

    Err(SkillError::PackageLoad(
        "SKILL.md frontmatter is missing closing '---' delimiter".into(),
    ))
}

fn validate_skill_name(name: &str, expected_dir_name: &str) -> Result<(), SkillError> {
    if name.is_empty() || name.len() > 64 {
        return Err(SkillError::Validation(format!(
            "SKILL.md name {name:?} must be 1..=64 characters"
        )));
    }
    if name.starts_with('-') || name.ends_with('-') {
        return Err(SkillError::Validation(format!(
            "SKILL.md name {name:?} must not start or end with '-'"
        )));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(SkillError::Validation(format!(
            "SKILL.md name {name:?} must use only lowercase [a-z0-9-]"
        )));
    }
    if name != expected_dir_name {
        return Err(SkillError::Validation(format!(
            "SKILL.md name {name:?} must match parent directory name {expected_dir_name:?}"
        )));
    }
    Ok(())
}

fn hash_record(hasher: &mut Sha256, tag: &[u8], payload: &[u8]) {
    hasher.update((tag.len() as u64).to_le_bytes());
    hasher.update(tag);
    hasher.update((payload.len() as u64).to_le_bytes());
    hasher.update(payload);
}

fn collect_assets_sorted(
    dir: &Dir,
    prefix: &str,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), SkillError> {
    const MAX_ASSET_BYTES: usize = 16 * 1024 * 1024;
    let entries = dir.entries()?;
    for entry in entries {
        let entry = entry?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.contains('\\') || file_name.contains(':') {
            return Err(SkillError::CapabilityDenied(format!(
                "unsafe asset filename {file_name:?}"
            )));
        }
        let rel = if prefix.is_empty() {
            file_name.clone()
        } else {
            format!("{prefix}/{file_name}")
        };
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            return Err(SkillError::CapabilityDenied(format!(
                "symlinked asset {rel:?} is forbidden in skill packages"
            )));
        } else if ft.is_dir() {
            let sub = dir.open_dir(&file_name)?;
            collect_assets_sorted(&sub, &rel, out)?;
        } else if ft.is_file() {
            let bytes = read_bounded_bytes(dir, &file_name, MAX_ASSET_BYTES)?;
            out.insert(rel, bytes);
        }
    }
    Ok(())
}

/// Loads, validates, classifies, and fingerprints a SKILLMCHN package directory.
pub fn load_skill_package(path: &Path) -> Result<SkillPackage, SkillError> {
    let canonical_root = std::fs::canonicalize(path).map_err(|e| {
        SkillError::PackageLoad(format!(
            "cannot resolve skill directory {}: {e}",
            path.display()
        ))
    })?;
    let dir_name = canonical_root
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| {
            SkillError::PackageLoad(format!(
                "skill directory {} has no valid UTF-8 folder name",
                canonical_root.display()
            ))
        })?;

    let pkg_dir = Dir::open_ambient_dir(&canonical_root, ambient_authority()).map_err(|e| {
        SkillError::PackageLoad(format!(
            "failed to open skill directory {}: {e}",
            canonical_root.display()
        ))
    })?;

    let skill_md_raw = read_bounded_utf8(&pkg_dir, "SKILL.md", MAX_MANIFEST_BYTES)?;
    let (fm_raw, _body) = extract_frontmatter(&skill_md_raw)?;
    let fm = parse_skill_md_frontmatter(fm_raw)?;

    validate_skill_name(&fm.name, dir_name)?;
    if fm.description.trim().is_empty() || fm.description.len() > 1024 {
        return Err(SkillError::Validation(
            "SKILL.md description must be 1..=1024 characters".into(),
        ));
    }
    if let Some(ref compat) = fm.compatibility {
        if compat.len() > 500 {
            return Err(SkillError::Validation(
                "SKILL.md compatibility must be <= 500 characters".into(),
            ));
        }
    }

    let metadata = SkillMetadata {
        name: fm.name,
        description: fm.description,
        license: fm.license,
        compatibility: fm.compatibility,
        metadata: fm.metadata,
        allowed_tools: fm.allowed_tools,
    };

    let (workflow_raw_norm, workflow) = if pkg_dir.exists("skillmchn.yaml") {
        let raw_yaml = read_bounded_utf8(&pkg_dir, "skillmchn.yaml", MAX_MANIFEST_BYTES)?;
        let parsed = parse_workflow_manifest(&raw_yaml)?;
        let ir = lower_and_validate(parsed)?;
        (Some(raw_yaml.replace("\r\n", "\n")), Some(ir))
    } else {
        (None, None)
    };

    let kind = match &workflow {
        None => SkillKind::Knowledge,
        Some(ir) if ir.is_hybrid() => SkillKind::Hybrid,
        Some(_) => SkillKind::Executable,
    };

    // Compute canonical SHA-256 fingerprint
    let mut hasher = Sha256::new();
    let skill_md_norm = skill_md_raw.replace("\r\n", "\n");
    hash_record(&mut hasher, b"SKILL.md", skill_md_norm.as_bytes());
    if let Some(ref wf) = workflow_raw_norm {
        hash_record(&mut hasher, b"skillmchn.yaml", wf.as_bytes());
    }
    if pkg_dir.exists("assets") {
        let assets_dir = pkg_dir.open_dir("assets")?;
        let mut assets = BTreeMap::new();
        collect_assets_sorted(&assets_dir, "assets", &mut assets)?;
        for (rel, bytes) in assets {
            hash_record(&mut hasher, rel.as_bytes(), &bytes);
        }
    }
    let fingerprint = format!("sha256:{:x}", hasher.finalize());

    Ok(SkillPackage {
        root: canonical_root,
        kind,
        metadata,
        fingerprint,
        workflow,
    })
}
