use std::path::{Component, Path, PathBuf};

/// SHA-256 of arbitrary bytes, hex encoded (lowercase).
pub fn sha256_hex(data: &[u8]) -> String {
    use ring::digest::{digest, SHA256};
    let h = digest(&SHA256, data);
    hex(&h.as_ref()[..])
}

pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Characters that are illegal in Windows file names.
const ILLEGAL: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Reserved DOS device names (case-insensitive).
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes a single file name for safe use on Windows.
/// Strips illegal characters, control characters and trailing dots/spaces,
/// handles reserved device names and enforces a sane length.
pub fn sanitize_file_name(name: &str) -> String {
    let mut cleaned: String = name
        .chars()
        .map(|c| {
            if ILLEGAL.contains(&c) || (c as u32) < 0x20 || c == '\u{7f}' {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Trim trailing dots and spaces (invalid on Windows)
    while cleaned.ends_with('.') || cleaned.ends_with(' ') {
        cleaned.pop();
    }
    if cleaned.is_empty() {
        return "unnamed".to_string();
    }
    // Reserved device names -> prefix
    let upper = cleaned.to_uppercase();
    let stem = upper.split('.').next().unwrap_or("");
    if RESERVED.contains(&stem) {
        cleaned = format!("_{}", cleaned);
    }
    // Keep a reasonable length (leave room for " (n)" suffixes and extensions)
    let count = cleaned.chars().count();
    if count > 180 {
        let ext = Path::new(&cleaned)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.chars().count())
            .unwrap_or(0);
        let stem_len = 180usize.saturating_sub(ext + if ext > 0 { 1 } else { 0 });
        let stem: String = cleaned.chars().take(stem_len).collect();
        cleaned = if ext > 0 {
            let dot = cleaned.rfind('.').unwrap_or(cleaned.len());
            let ext_str: String = cleaned[dot..].to_string();
            format!("{}{}", stem, ext_str)
        } else {
            stem
        };
    }
    cleaned
}

/// Validates and sanitizes a relative path sent by a peer.
/// Rejects absolute paths, traversal (`..`), drive letters and empty components.
/// Returns the joined, sanitized relative path.
pub fn sanitize_rel_path(rel: &str) -> Result<PathBuf, String> {
    let rel = rel.replace('\\', "/");
    if rel.is_empty() {
        return Err("empty path".into());
    }
    if rel.starts_with('/') {
        return Err("absolute paths are not allowed".into());
    }
    // Drive letter check (C: etc.)
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        return Err("drive paths are not allowed".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in rel.split('/') {
        match seg {
            "" => {}
            "." => {}
            ".." => return Err("path traversal is not allowed".into()),
            s => {
                let sanitized = sanitize_file_name(s);
                if sanitized.is_empty() {
                    return Err("invalid path component".into());
                }
                parts.push(sanitized);
            }
        }
    }
    if parts.is_empty() {
        return Err("empty path".into());
    }
    let mut path = PathBuf::new();
    for p in parts {
        path.push(p);
    }
    // Defense in depth: verify the final path has no weird components
    for c in path.components() {
        match c {
            Component::Normal(_) => {}
            _ => return Err("invalid path".into()),
        }
    }
    Ok(path)
}

/// Ensures `child` is inside `base` (defense in depth against traversal).
pub fn is_within(base: &Path, child: &Path) -> bool {
    child.starts_with(base)
}

/// Returns a non-existing path by appending " (n)" before the extension.
pub fn unique_path(dest: &Path) -> PathBuf {
    if !dest.exists() {
        return dest.to_path_buf();
    }
    let stem = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file")
        .to_string();
    let ext = dest.extension().and_then(|e| e.to_str()).map(|e| e.to_string());
    for n in 1..10000u32 {
        let candidate = match &ext {
            Some(e) => dest.with_file_name(format!("{} ({}).{}", stem, n, e)),
            None => dest.with_file_name(format!("{} ({})", stem, n)),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dest.with_file_name(format!("{}-{}", stem, now_ms()))
}

/// Short fingerprint prefix for logs and UI.
pub fn short_fp(fp: &str) -> &str {
    &fp[..fp.len().min(12)]
}

/// Human readable byte count for logs.
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
    if n == 0 {
        return "0 B".into();
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{} B", n)
    } else {
        format!("{:.2} {}", v, UNITS[u])
    }
}

/// Formats a std Duration for logs.
#[allow(dead_code)]
pub fn human_duration(secs: f64) -> String {
    if secs < 1.0 {
        format!("{}ms", (secs * 1000.0) as u64)
    } else if secs < 60.0 {
        format!("{:.1}s", secs)
    } else if secs < 3600.0 {
        format!("{}m {}s", (secs / 60.0) as u64, secs as u64 % 60)
    } else {
        format!("{}h {}m", (secs / 3600.0) as u64, (secs / 60.0) as u64 % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize_file_name("hello.txt"), "hello.txt");
        assert_eq!(sanitize_file_name("bad<name>"), "bad_name_");
        assert_eq!(sanitize_file_name("trailing... "), "trailing");
        assert_eq!(sanitize_file_name("con"), "_con");
        assert_eq!(sanitize_file_name(""), "unnamed");
        assert!(sanitize_file_name(&"a".repeat(300)).chars().count() <= 181);
    }

    #[test]
    fn rel_paths() {
        assert!(sanitize_rel_path("a/b/c.txt").is_ok());
        assert!(sanitize_rel_path("../evil").is_err());
        assert!(sanitize_rel_path("a/../../evil").is_err());
        assert!(sanitize_rel_path("/abs").is_err());
        assert!(sanitize_rel_path("C:/abs").is_err());
        assert!(sanitize_rel_path("").is_err());
        assert!(sanitize_rel_path("a//b").is_ok());
        let p = sanitize_rel_path("dir/file name?.txt").unwrap();
        assert_eq!(p, PathBuf::from("dir").join("file name_.txt"));
    }

    #[test]
    fn sha256_known() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn unique() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, b"x").unwrap();
        let u = unique_path(&p);
        assert_eq!(u.file_name().unwrap().to_str().unwrap(), "a (1).txt");
    }
}
