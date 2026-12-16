//! Path helpers: normalizing, comparing (case-insensitive, like Windows) and showing paths short.

use std::path::{Path, PathBuf};

/// %APPDATA% (Roaming).
/// Claude Profiles' own folder (profiles.json, logs): %APPDATA%\ClaudeProfiles.
/// For testing, CLAUDE_PROFILES_HOME points it elsewhere; that test copy then also runs apart from the
/// normal one (see `instance_suffix`), so testing never stops or changes the copy that is in use.
pub fn own_dir() -> PathBuf {
    match std::env::var_os("CLAUDE_PROFILES_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => app_data().join("ClaudeProfiles"),
    }
}

/// Added to the names of the single-instance lock and windows: empty normally, ".Test" for a test copy.
pub fn instance_suffix() -> &'static str {
    if std::env::var_os("CLAUDE_PROFILES_HOME").is_some_and(|d| !d.is_empty()) { ".Test" } else { "" }
}

pub fn app_data() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(std::env::var("APPDATA").unwrap_or_default()))
}

/// %LOCALAPPDATA%.
pub fn local_app_data() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()))
}

/// Absolute path without a trailing separator, with `..` resolved.
pub fn normalize(path: impl AsRef<Path>) -> String {
    let p = path.as_ref();
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let s = abs.to_string_lossy().replace('/', "\\");
    let trimmed = s.trim_end_matches('\\');
    // Keep "C:\" for a drive root.
    if trimmed.len() == 2 && trimmed.ends_with(':') { format!("{trimmed}\\") } else { trimmed.to_string() }
}

pub fn same(a: impl AsRef<Path>, b: impl AsRef<Path>) -> bool {
    normalize(a).to_lowercase() == normalize(b).to_lowercase()
}

pub fn is_under(path: impl AsRef<Path>, root: impl AsRef<Path>) -> bool {
    let p = normalize(path).to_lowercase();
    let r = normalize(root).to_lowercase() + "\\";
    p.starts_with(&r)
}

/// Shows %APPDATA% / %LOCALAPPDATA% instead of the long path, for readability.
pub fn pretty(path: impl AsRef<Path>) -> String {
    let n = normalize(path.as_ref());
    for (root, name) in [(app_data(), "%APPDATA%"), (local_app_data(), "%LOCALAPPDATA%")] {
        if is_under(&n, &root) {
            return format!("{name}{}", &n[normalize(&root).len()..]);
        }
    }
    n
}

/// How a folder is stored in profiles.json: portable (%APPDATA%\...) when possible.
pub fn to_stored(path: impl AsRef<Path>) -> String {
    pretty(path)
}

/// Expands %VARIABLE% references; unknown ones stay as they are.
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Characters Windows does not allow in file names.
pub fn safe_file_name(name: &str, replace_spaces: bool) -> String {
    name.chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() || (replace_spaces && c == ' ') { '-' } else { c })
        .collect()
}
