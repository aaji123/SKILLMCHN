use crate::error::SkillError;

const WIN32_RESERVED_DEVICES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const RESERVED_RUNTIME_DIRS: &[&str] = &[".skillvm-stage", ".skillvm"];

/// Normalizes and strictly validates a workflow relative path before it ever reaches `cap-std`.
///
/// Rejects NUL bytes, backslashes, colons (drive letters & NTFS Alternate Data Streams),
/// leading `/`, `..` traversal segments, trailing `.` or ` ` on components, Win32 device names,
/// and reserved `.skillvm-stage` / `.skillvm` directories.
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

/// Validates a path literal declared in `skillvm.yaml`.
pub fn validate_path_literal(raw: &str) -> Result<String, SkillError> {
    normalize_relative_path(raw)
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
            ".skillvm-stage/run_1/out.txt",
            "assets/.skillvm/state.json",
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
