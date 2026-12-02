use crate::error::SkillError;

const WIN32_RESERVED_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const RESERVED_RUNTIME_DIRS: &[&str] = &[".skillmchn-stage", ".skillmchn"];

/// Normalizes and strictly validates a workflow relative path before it ever reaches `cap-std`.
///
/// Rejects NUL bytes, backslashes, colons (drive letters & NTFS Alternate Data Streams),
/// leading `/`, `..` traversal segments, trailing `.` or ` ` on components, Win32 device names,
/// and reserved `.skillmchn-stage` / `.skillmchn` directories.
pub fn normalize_relative_path(raw: &str) -> Result<String, SkillError> {
    if raw.is_empty() {
        return Err(SkillError::CapabilityDenied("path cannot be empty".into()));
    }
    if raw.contains('\0') {
        return Err(SkillError::CapabilityDenied(
            "path cannot contain NUL bytes".into(),
        ));
    }
    if raw.contains('\\') {
        return Err(SkillError::CapabilityDenied(format!(
            "backslash '\\' is forbidden in portable paths: {raw:?}"
        )));
    }
    if raw.contains(':') {
        return Err(SkillError::CapabilityDenied(format!(
            "colon ':' (drive prefix or NTFS Alternate Data Stream) is forbidden: {raw:?}"
        )));
    }
    if raw.starts_with('/') {
        return Err(SkillError::CapabilityDenied(format!(
            "absolute leading '/' is forbidden in workflow paths: {raw:?}"
        )));
    }

    let mut normalized: Vec<&str> = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(SkillError::CapabilityDenied(format!(
                "parent traversal '..' is forbidden: {raw:?}"
            )));
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(SkillError::CapabilityDenied(format!(
                "trailing dot or space in path component {seg:?} is forbidden on Windows: {raw:?}"
            )));
        }
        let stem = seg.split('.').next().unwrap_or(seg);
        let upper = stem.to_ascii_uppercase();
        if WIN32_RESERVED_DEVICES.contains(&upper.as_str()) {
            return Err(SkillError::CapabilityDenied(format!(
                "reserved Win32 device name {seg:?} is forbidden: {raw:?}"
            )));
        }
        if RESERVED_RUNTIME_DIRS.contains(&seg) {
            return Err(SkillError::CapabilityDenied(format!(
                "reserved runtime directory {seg:?} cannot be targeted by workflows: {raw:?}"
            )));
        }
        normalized.push(seg);
    }

    if normalized.is_empty() {
        Ok(".".to_string())
    } else {
        Ok(normalized.join("/"))
    }
}

/// Validates a path literal declared in `skillmchn.yaml`.
pub fn validate_path_literal(raw: &str) -> Result<String, SkillError> {
    normalize_relative_path(raw)
}

/// Validates a single relative path segment (rejects ADS `:`, trailing `.`/` `, Win32 devices, `.skillmchn*`).
pub fn validate_path_component(seg: &str, raw_context: &str) -> Result<(), SkillError> {
    if seg.contains(':') {
        return Err(SkillError::CapabilityDenied(format!(
            "colon ':' (drive prefix or NTFS Alternate Data Stream) is forbidden: {raw_context:?}"
        )));
    }
    if seg.ends_with('.') || seg.ends_with(' ') {
        return Err(SkillError::CapabilityDenied(format!(
            "trailing dot or space in path component {seg:?} is forbidden on Windows: {raw_context:?}"
        )));
    }
    let stem = seg.split('.').next().unwrap_or(seg);
    let upper = stem.to_ascii_uppercase();
    if WIN32_RESERVED_DEVICES.contains(&upper.as_str()) {
        return Err(SkillError::CapabilityDenied(format!(
            "reserved Win32 device name {seg:?} is forbidden: {raw_context:?}"
        )));
    }
    if RESERVED_RUNTIME_DIRS.contains(&seg) {
        return Err(SkillError::CapabilityDenied(format!(
            "reserved runtime directory {seg:?} cannot be targeted by workflows: {raw_context:?}"
        )));
    }
    Ok(())
}

/// Validates and lexically resolves an absolute or relative runtime path (from host CLI `--input` or
/// resolved step output) without touching the OS filesystem. Rejects `..`, NUL bytes, ADS colons,
/// trailing dots/spaces, Win32 reserved device names, and `.skillmchn-stage`/`.skillmchn`.
pub fn normalize_runtime_path(
    raw: &str,
    canonical_cwd: &std::path::Path,
) -> Result<std::path::PathBuf, SkillError> {
    if raw.is_empty() {
        return Err(SkillError::CapabilityDenied("path cannot be empty".into()));
    }
    if raw.contains('\0') {
        return Err(SkillError::CapabilityDenied(
            "path cannot contain NUL bytes".into(),
        ));
    }

    let unified = raw.replace('\\', "/");
    if unified.starts_with("//") {
        return Err(SkillError::CapabilityDenied(format!(
            "UNC/network path is forbidden: {raw:?}"
        )));
    }

    // Check optional leading Windows drive prefix (e.g. "C:/...") or Unix "/"
    let (base, rest): (std::path::PathBuf, &str) = if unified.len() >= 2
        && unified.as_bytes()[0].is_ascii_alphabetic()
        && unified.as_bytes()[1] == b':'
    {
        let drive_prefix = format!("{}:\\", unified.as_bytes()[0].to_ascii_uppercase() as char);
        let tail = unified[2..].trim_start_matches('/');
        (std::path::PathBuf::from(drive_prefix), tail)
    } else if let Some(tail) = unified.strip_prefix('/') {
        (std::path::PathBuf::from("/"), tail)
    } else {
        (canonical_cwd.to_path_buf(), unified.as_str())
    };

    let mut out = base;
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(SkillError::CapabilityDenied(format!(
                "parent traversal '..' is forbidden: {raw:?}"
            )));
        }
        validate_path_component(seg, raw)?;
        out.push(seg);
    }
    Ok(out)
}

/// Joins already-validated or raw path segments into a normalized relative path.
pub fn join_relative_paths(segments: &[&str]) -> Result<String, SkillError> {
    if segments.is_empty() {
        return Err(SkillError::Validation(
            "path_join requires at least one segment".into(),
        ));
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in segments {
        let norm = normalize_relative_path(seg)?;
        if norm != "." {
            parts.push(norm);
        }
    }
    if parts.is_empty() {
        Ok(".".to_string())
    } else {
        Ok(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_clean_relative_paths() {
        assert_eq!(normalize_relative_path("./assets").unwrap(), "assets");
        assert_eq!(normalize_relative_path(".").unwrap(), ".");
        assert_eq!(
            normalize_relative_path("./assets/./sub/hero.png").unwrap(),
            "assets/sub/hero.png"
        );
        assert_eq!(
            join_relative_paths(&["./assets", "optimized"]).unwrap(),
            "assets/optimized"
        );
    }

    #[test]
    fn rejects_unsafe_windows_and_traversal_paths() {
        let bad = [
            "",
            "../secret.txt",
            "assets/../../secret.txt",
            "/etc/passwd",
            "assets\\hero.png",
            "C:/Windows/System32",
            "C:outside.txt",
            "allowed.txt:hidden_stream",
            "file. ",
            "file.",
            "sub/file. /x",
            "CON",
            "nul",
            "NUL.txt",
            "com1",
            "LPT9.log",
            ".skillmchn-stage/run_1/out.txt",
            "assets/.skillmchn/state.json",
            "bad\0name.txt",
        ];
        for p in bad {
            assert!(
                normalize_relative_path(p).is_err(),
                "expected path {p:?} to be rejected"
            );
        }
    }
}
