use crate::error::SkillError;
use crate::ops::OpContext;
use crate::path_norm::validate_path_component;
use crate::types::Value;
use cap_std::fs::Dir;
use globset::{Glob, GlobMatcher};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;

const RESERVED_WALK_SKIP: &[&str] = &[".skillmchn-stage", ".skillmchn"];

fn get_path_input<'a>(
    inputs: &'a BTreeMap<String, Value>,
    key: &str,
) -> Result<&'a str, SkillError> {
    match inputs.get(key) {
        Some(Value::Path(s)) | Some(Value::String(s)) => Ok(s.as_str()),
        _ => Err(SkillError::TypeCheck(format!(
            "missing or non-path input {key:?}"
        ))),
    }
}

fn get_string_input<'a>(
    inputs: &'a BTreeMap<String, Value>,
    key: &str,
) -> Result<&'a str, SkillError> {
    match inputs.get(key) {
        Some(Value::String(s)) => Ok(s.as_str()),
        _ => Err(SkillError::TypeCheck(format!(
            "missing or non-string input {key:?}"
        ))),
    }
}

fn map_cap_io_err(context: &str, err: std::io::Error) -> SkillError {
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        SkillError::CapabilityDenied(format!("{context}: {err}"))
    } else {
        SkillError::Execution(format!("{context}: {err}"))
    }
}

fn walk_glob_dir(
    ctx: &OpContext<'_>,
    dir: &Dir,
    rel_prefix: &str,
    root_display: &str,
    matcher: &GlobMatcher,
    out: &mut Vec<String>,
) -> Result<(), SkillError> {
    ctx.check_deadline()?;
    let entries = dir
        .entries()
        .map_err(|e| map_cap_io_err("failed to list directory", e))?;

    for entry in entries {
        ctx.check_deadline()?;
        let entry = entry.map_err(|e| map_cap_io_err("failed reading directory entry", e))?;
        let name = entry.file_name().to_string_lossy().into_owned();

        if RESERVED_WALK_SKIP.contains(&name.as_str()) {
            continue;
        }
        // Skip entries with unsafe Win32 trailing dots/spaces or colons rather than letting them surface
        if validate_path_component(&name, &name).is_err() {
            continue;
        }

        let ft = entry
            .file_type()
            .map_err(|e| map_cap_io_err(&format!("failed to inspect {name:?}"), e))?;

        // Never follow symlinks during glob discovery
        if ft.is_symlink() {
            continue;
        }

        let rel_path = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };

        if ft.is_dir() {
            match dir.open_dir(&name) {
                Ok(sub) => walk_glob_dir(ctx, &sub, &rel_path, root_display, matcher, out)?,
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    // Reject escaping junctions/reparse points that cap-std blocks on open_dir
                    return Err(SkillError::CapabilityDenied(format!(
                        "directory traversal blocked at {rel_path:?}: {e}"
                    )));
                }
                Err(e) => return Err(SkillError::Execution(format!("open_dir {rel_path:?}: {e}"))),
            }
        } else if ft.is_file() && matcher.is_match(&rel_path) {
            let formatted = if root_display == "." {
                rel_path
            } else {
                format!("{}/{}", root_display.trim_end_matches('/'), rel_path)
            };
            out.push(formatted);
        }
    }
    Ok(())
}

pub fn glob(
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let root_raw = get_path_input(inputs, "root")?;
    let pattern = get_string_input(inputs, "pattern")?;
    let matcher = Glob::new(pattern)
        .map_err(|e| SkillError::Validation(format!("invalid glob pattern {pattern:?}: {e}")))?
        .compile_matcher();

    let (grant_dir, rel_root, full_root) = ctx.caps.resolve_for_read(root_raw)?;
    let start_dir = if rel_root == "." {
        grant_dir
            .try_clone()
            .map_err(|e| SkillError::Execution(format!("failed to clone capability dir: {e}")))?
    } else {
        grant_dir
            .open_dir(&rel_root)
            .map_err(|e| map_cap_io_err(&format!("fs.glob cannot open {root_raw:?}"), e))?
    };

    let root_display = full_root.to_string_lossy().replace('\\', "/");
    let mut matches = Vec::new();
    walk_glob_dir(ctx, &start_dir, "", &root_display, &matcher, &mut matches)?;

    // Deterministic lexicographical sort across platforms
    matches.sort();

    let count = matches.len() as i64;
    let list = matches.into_iter().map(Value::Path).collect();
    let mut out = BTreeMap::new();
    out.insert("files".to_string(), Value::List(list));
    out.insert("count".to_string(), Value::Integer(count));
    Ok(out)
}

pub fn stat(
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let path_raw = get_path_input(inputs, "path")?;
    let logical = ctx.caps.resolve_logical_path(path_raw)?;
    if let Some(info) = ctx.staging.lookup_staged(&logical) {
        let mut out = BTreeMap::new();
        out.insert("exists".to_string(), Value::Boolean(true));
        out.insert("size_bytes".to_string(), Value::Integer(info.bytes as i64));
        out.insert("is_file".to_string(), Value::Boolean(true));
        return Ok(out);
    }

    let (dir, rel, _) = match ctx.caps.resolve_for_read(path_raw) {
        Ok(res) => res,
        Err(err) => {
            if ctx.staging.exists_staged(&logical) {
                let mut out = BTreeMap::new();
                out.insert("exists".to_string(), Value::Boolean(true));
                out.insert("size_bytes".to_string(), Value::Integer(0));
                out.insert("is_file".to_string(), Value::Boolean(false));
                return Ok(out);
            }
            return Err(err);
        }
    };

    let mut out = BTreeMap::new();
    if rel == "." {
        let meta = dir
            .dir_metadata()
            .map_err(|e| map_cap_io_err(&format!("fs.stat {path_raw:?}"), e))?;
        out.insert("exists".to_string(), Value::Boolean(true));
        out.insert("size_bytes".to_string(), Value::Integer(meta.len() as i64));
        out.insert("is_file".to_string(), Value::Boolean(false));
        return Ok(out);
    }

    match dir.metadata(&rel) {
        Ok(meta) => {
            out.insert("exists".to_string(), Value::Boolean(true));
            out.insert("size_bytes".to_string(), Value::Integer(meta.len() as i64));
            out.insert("is_file".to_string(), Value::Boolean(meta.is_file()));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let staged_dir = ctx.staging.exists_staged(&logical);
            out.insert("exists".to_string(), Value::Boolean(staged_dir));
            out.insert("size_bytes".to_string(), Value::Integer(0));
            out.insert("is_file".to_string(), Value::Boolean(false));
        }
        Err(e) => return Err(map_cap_io_err(&format!("fs.stat {path_raw:?}"), e)),
    }
    Ok(out)
}

pub fn read_text(
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let path_raw = get_path_input(inputs, "path")?;
    let logical = ctx.caps.resolve_logical_path(path_raw)?;
    if let Some((mut file, info)) = ctx.staging.open_staged_file(&logical)? {
        let staged_bytes = info.bytes;
        let len = usize::try_from(staged_bytes)
            .map_err(|_| SkillError::LimitExceeded("file exceeds addressable size".into()))?;
        ctx.charge_output_bytes(len)?;
        let mut content = String::with_capacity(len);
        file.read_to_string(&mut content).map_err(|e| {
            SkillError::Execution(format!("fs.read_text UTF-8 error on {path_raw:?}: {e}"))
        })?;
        let mut out = BTreeMap::new();
        out.insert("content".to_string(), Value::String(content));
        out.insert(
            "size_bytes".to_string(),
            Value::Integer(staged_bytes as i64),
        );
        return Ok(out);
    }

    let (dir, rel, _) = ctx.caps.resolve_for_read(path_raw)?;

    let mut file = dir
        .open(&rel)
        .map_err(|e| map_cap_io_err(&format!("fs.read_text {path_raw:?}"), e))?;
    let meta = file
        .metadata()
        .map_err(|e| map_cap_io_err(&format!("fs.read_text metadata {path_raw:?}"), e))?;
    let len = usize::try_from(meta.len())
        .map_err(|_| SkillError::LimitExceeded("file exceeds addressable size".into()))?;
    ctx.charge_output_bytes(len)?;

    let mut content = String::with_capacity(len);
    file.read_to_string(&mut content).map_err(|e| {
        SkillError::Execution(format!("fs.read_text UTF-8 error on {path_raw:?}: {e}"))
    })?;

    let mut out = BTreeMap::new();
    out.insert("content".to_string(), Value::String(content));
    out.insert("size_bytes".to_string(), Value::Integer(meta.len() as i64));
    Ok(out)
}

fn hash_file_stream(
    ctx: &OpContext<'_>,
    path_raw: &str,
    mut file: cap_std::fs::File,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        ctx.check_deadline()?;
        let n = file.read(&mut buf).map_err(|e| {
            SkillError::Execution(format!("fs.sha256 read error on {path_raw:?}: {e}"))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = format!("sha256:{:x}", hasher.finalize());
    let mut out = BTreeMap::new();
    out.insert("sha256".to_string(), Value::String(digest));
    Ok(out)
}

pub fn sha256(
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let path_raw = get_path_input(inputs, "path")?;
    let logical = ctx.caps.resolve_logical_path(path_raw)?;
    if let Some((file, _info)) = ctx.staging.open_staged_file(&logical)? {
        return hash_file_stream(ctx, path_raw, file);
    }

    let (dir, rel, _) = ctx.caps.resolve_for_read(path_raw)?;
    let file = dir
        .open(&rel)
        .map_err(|e| map_cap_io_err(&format!("fs.sha256 {path_raw:?}"), e))?;
    hash_file_stream(ctx, path_raw, file)
}

pub fn write_text(
    ctx: &mut OpContext<'_>,
    inputs: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, SkillError> {
    let path_raw = get_path_input(inputs, "path")?;
    let content = get_string_input(inputs, "content")?;
    ctx.charge_output_bytes(content.len())?;

    let (logical_path, bytes_written, _sha256) =
        ctx.staging.stage_write_text(ctx.caps, path_raw, content)?;
    let mut out = BTreeMap::new();
    out.insert("path".to_string(), Value::Path(logical_path));
    out.insert(
        "bytes_written".to_string(),
        Value::Integer(bytes_written as i64),
    );
    Ok(out)
}
