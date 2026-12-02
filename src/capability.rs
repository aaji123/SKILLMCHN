use crate::error::SkillError;
use crate::expr::{eval_path_value_for_caps, ValueSource};
use crate::ir::CapabilityRequest;
use crate::path_norm::normalize_runtime_path;
use crate::types::Value;
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct HostPolicy {
    pub allowed_read: Vec<PathBuf>,
    pub allowed_write: Vec<PathBuf>,
}

struct ReadGrant {
    canonical_root: PathBuf,
    dir: Dir,
}

struct WriteGrant {
    canonical_root: PathBuf,
    dir: Dir,
}

#[derive(Clone, Debug)]
struct ScopedGrant {
    grant_idx: usize,
    /// Relative normalized path inside `grant.canonical_root` (`""` means whole grant root).
    rel_scope: Vec<String>,
}

pub struct CapabilityManager {
    canonical_cwd: PathBuf,
    read_grants: Vec<ReadGrant>,
    write_grants: Vec<WriteGrant>,
    read_scopes: Vec<ScopedGrant>,
    write_scopes: Vec<ScopedGrant>,
}

/// Strips Windows `\\?\` verbatim prefix from `std::fs::canonicalize` outputs.
pub fn strip_win_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

fn open_existing_dir_grant(raw: &Path, cwd: &Path) -> Result<(PathBuf, Dir), SkillError> {
    let abs = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        cwd.join(raw)
    };
    let meta = std::fs::metadata(&abs).map_err(|e| {
        SkillError::CapabilityDenied(format!(
            "host grant directory {} is inaccessible: {e}",
            abs.display()
        ))
    })?;
    if !meta.is_dir() {
        return Err(SkillError::CapabilityDenied(format!(
            "host grant {} must be an existing directory",
            abs.display()
        )));
    }
    let canon = strip_win_verbatim(&std::fs::canonicalize(&abs)?);
    let dir = Dir::open_ambient_dir(&canon, ambient_authority()).map_err(|e| {
        SkillError::CapabilityDenied(format!(
            "failed to open capability directory {}: {e}",
            canon.display()
        ))
    })?;
    Ok((canon, dir))
}

fn components_of(p: &Path) -> Result<Vec<String>, SkillError> {
    let mut out = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pre) => {
                let s = pre.as_os_str().to_string_lossy().to_ascii_uppercase();
                out.push(s);
            }
            Component::RootDir => out.push("/".to_string()),
            Component::Normal(seg) => {
                out.push(seg.to_string_lossy().into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(SkillError::CapabilityDenied(
                    "parent '..' component is forbidden".into(),
                ));
            }
        }
    }
    Ok(out)
}

fn component_eq(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Checks whether `target` is inside `root`, returning the relative segments if true.
fn relative_within(target: &[String], root: &[String]) -> Option<Vec<String>> {
    if target.len() < root.len() {
        return None;
    }
    for (t, r) in target.iter().zip(root.iter()) {
        if !component_eq(t, r) {
            return None;
        }
    }
    Some(target[root.len()..].to_vec())
}

fn scope_covers(candidate_rel: &[String], scope_rel: &[String]) -> bool {
    relative_within(candidate_rel, scope_rel).is_some()
}

fn format_rel(segs: &[String]) -> String {
    if segs.is_empty() {
        ".".to_string()
    } else {
        segs.join("/")
    }
}

impl CapabilityManager {
    pub fn authorize(
        cap_req: &CapabilityRequest,
        resolved_inputs: &BTreeMap<String, Value>,
        policy: &HostPolicy,
        cwd: &Path,
    ) -> Result<Self, SkillError> {
        let canonical_cwd = strip_win_verbatim(&std::fs::canonicalize(cwd).map_err(|e| {
            SkillError::CapabilityDenied(format!("invalid working directory: {e}"))
        })?);

        let mut read_grants = Vec::with_capacity(policy.allowed_read.len());
        for p in &policy.allowed_read {
            let (canonical_root, dir) = open_existing_dir_grant(p, &canonical_cwd)?;
            read_grants.push(ReadGrant {
                canonical_root,
                dir,
            });
        }

        let mut write_grants = Vec::with_capacity(policy.allowed_write.len());
        for p in &policy.allowed_write {
            let (canonical_root, dir) = open_existing_dir_grant(p, &canonical_cwd)?;
            write_grants.push(WriteGrant {
                canonical_root,
                dir,
            });
        }

        // Narrow read capabilities to intersection of manifest fs_read and host read_grants
        let mut read_scopes = Vec::new();
        for vs in &cap_req.fs_read {
            let raw = eval_path_value_for_caps(vs, resolved_inputs)?;
            let target = normalize_runtime_path(&raw, &canonical_cwd)?;
            let target_comps = components_of(&target)?;

            let mut matched = false;
            for (idx, grant) in read_grants.iter().enumerate() {
                let root_comps = components_of(&grant.canonical_root)?;
                if let Some(rel_scope) = relative_within(&target_comps, &root_comps) {
                    read_scopes.push(ScopedGrant {
                        grant_idx: idx,
                        rel_scope,
                    });
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(SkillError::CapabilityDenied(format!(
                    "read capability {raw:?} (resolved: {}) is not covered by any --allow-read grant",
                    target.display()
                )));
            }
        }

        // Validate declared write capabilities fall inside host write_grants (leaf need not exist yet)
        let mut write_scopes = Vec::new();
        for vs in &cap_req.fs_write {
            let raw = eval_path_value_for_caps(vs, resolved_inputs)?;
            let target = normalize_runtime_path(&raw, &canonical_cwd)?;
            let target_comps = components_of(&target)?;

            let mut matched = false;
            for (idx, grant) in write_grants.iter().enumerate() {
                let root_comps = components_of(&grant.canonical_root)?;
                if let Some(rel_scope) = relative_within(&target_comps, &root_comps) {
                    write_scopes.push(ScopedGrant {
                        grant_idx: idx,
                        rel_scope,
                    });
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(SkillError::CapabilityDenied(format!(
                    "write capability {raw:?} (resolved: {}) is not covered by any --allow-write grant",
                    target.display()
                )));
            }
        }

        Ok(Self {
            canonical_cwd,
            read_grants,
            write_grants,
            read_scopes,
            write_scopes,
        })
    }

    pub fn canonical_cwd(&self) -> &Path {
        &self.canonical_cwd
    }

    pub fn resolve_logical_path(&self, raw: &str) -> Result<PathBuf, SkillError> {
        normalize_runtime_path(raw, &self.canonical_cwd)
    }

    /// Resolves `raw` for reading, enforcing BOTH host `--allow-read` AND manifest `fs_read` scopes.
    pub fn resolve_for_read(&self, raw: &str) -> Result<(&Dir, String, PathBuf), SkillError> {
        let target = normalize_runtime_path(raw, &self.canonical_cwd)?;
        let target_comps = components_of(&target)?;

        for scope in &self.read_scopes {
            let grant = &self.read_grants[scope.grant_idx];
            let root_comps = components_of(&grant.canonical_root)?;
            if let Some(rel_to_grant) = relative_within(&target_comps, &root_comps) {
                if scope_covers(&rel_to_grant, &scope.rel_scope) {
                    return Ok((&grant.dir, format_rel(&rel_to_grant), target));
                }
            }
        }

        Err(SkillError::CapabilityDenied(format!(
            "read access denied for path {raw:?} (resolved: {}); outside authorized read capabilities",
            target.display()
        )))
    }

    /// Resolves `raw` for writing, enforcing BOTH host `--allow-write` AND manifest `fs_write` scopes.
    /// Returns `(grant_idx, &grant_dir, rel_to_grant, resolved_logical_target)`.
    pub fn resolve_for_write(
        &self,
        raw: &str,
    ) -> Result<(usize, &Dir, String, PathBuf), SkillError> {
        let target = normalize_runtime_path(raw, &self.canonical_cwd)?;
        let target_comps = components_of(&target)?;

        for scope in &self.write_scopes {
            let grant = &self.write_grants[scope.grant_idx];
            let root_comps = components_of(&grant.canonical_root)?;
            if let Some(rel_to_grant) = relative_within(&target_comps, &root_comps) {
                if scope_covers(&rel_to_grant, &scope.rel_scope) {
                    if rel_to_grant.is_empty() {
                        return Err(SkillError::Validation(format!(
                            "write target {raw:?} resolves to directory root"
                        )));
                    }
                    if rel_to_grant
                        .iter()
                        .any(|c| c == ".skillmchn-stage" || c == ".skillmchn")
                    {
                        return Err(SkillError::CapabilityDenied(format!(
                            "write access denied for reserved runtime directory in {raw:?}"
                        )));
                    }
                    return Ok((
                        scope.grant_idx,
                        &grant.dir,
                        format_rel(&rel_to_grant),
                        target,
                    ));
                }
            }
        }

        Err(SkillError::CapabilityDenied(format!(
            "write access denied for path {raw:?} (resolved: {}); outside authorized write capabilities",
            target.display()
        )))
    }

    pub fn write_grant_count(&self) -> usize {
        self.write_grants.len()
    }

    pub fn write_grant_dir(&self, idx: usize) -> Option<&Dir> {
        self.write_grants.get(idx).map(|g| &g.dir)
    }

    pub fn write_grant_root(&self, idx: usize) -> Option<&Path> {
        self.write_grants
            .get(idx)
            .map(|g| g.canonical_root.as_path())
    }

    pub fn granted_read_roots(&self) -> Vec<String> {
        self.read_grants
            .iter()
            .map(|g| g.canonical_root.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    pub fn granted_write_roots(&self) -> Vec<String> {
        self.write_grants
            .iter()
            .map(|g| g.canonical_root.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    pub fn exists_read(&self, raw: &str) -> Result<bool, SkillError> {
        let (dir, rel, _) = self.resolve_for_read(raw)?;
        if rel == "." {
            return Ok(true);
        }
        match dir.symlink_metadata(&rel) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Err(SkillError::CapabilityDenied(format!(
                    "access denied checking existence of {raw:?}: {e}"
                )))
            }
            Err(e) => Err(SkillError::Execution(format!(
                "failed to stat {raw:?}: {e}"
            ))),
        }
    }

    pub fn is_within(&self, candidate: &str, root: &str) -> Result<bool, SkillError> {
        let c_path = self.resolve_logical_path(candidate)?;
        let r_path = self.resolve_logical_path(root)?;
        let c_comps = components_of(&c_path)?;
        let r_comps = components_of(&r_path)?;
        Ok(relative_within(&c_comps, &r_comps).is_some())
    }
}

/// Joins a base path (resolved/host) with validated relative suffix segments cleanly.
pub fn join_eval_paths(base: &str, suffixes: &[&str]) -> Result<String, SkillError> {
    let mut joined = base.replace('\\', "/");
    for s in suffixes {
        let rel = crate::path_norm::normalize_relative_path(s)?;
        if rel == "." {
            continue;
        }
        if joined.ends_with('/') {
            joined.push_str(&rel);
        } else if joined == "." {
            joined = rel;
        } else {
            joined.push('/');
            joined.push_str(&rel);
        }
    }
    Ok(joined)
}

#[allow(dead_code)]
fn _unused_value_source_marker(_: &ValueSource) {}
