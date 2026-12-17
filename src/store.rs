//! Profiles and settings in %APPDATA%\ClaudeProfiles\profiles.json (same format as the C# versions).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{claude, log, paths};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub name: String,

    /// The account Claude uses when it is started normally. No folder is stored for it:
    /// Claude decides where that data lives, and newer versions move it (see `claude::default_data_dir`).
    pub is_default: bool,

    /// Data folder; may contain %ENV% variables (e.g. %APPDATA%\Claude-Work). Empty for the default profile.
    pub data_dir: String,
}

impl Profile {
    pub fn full_data_dir(&self) -> String {
        if self.is_default {
            claude::default_data_dir()
        } else {
            paths::normalize(paths::expand_env(&self.data_dir))
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Optional: full path to Claude.exe. Leave empty to auto-detect.
    pub claude_exe: Option<String>,
    pub profiles: Vec<Profile>,
    /// Folder of the last backup, suggested for the next one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_dir: Option<String>,
}

impl Config {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.profiles.iter().position(|p| p.name.eq_ignore_ascii_case(name) || p.name.to_lowercase() == name.to_lowercase())
    }

    pub fn find_by_dir(&self, dir: &str) -> Option<usize> {
        self.profiles.iter().position(|p| paths::same(p.full_data_dir(), dir))
    }
}

pub fn file_path() -> PathBuf {
    paths::own_dir().join("profiles.json")
}

pub fn exists() -> bool {
    file_path().exists()
}

pub fn load() -> Result<Config, String> {
    let path = file_path();
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{} kon niet gelezen worden: {e}", path.display()))?;
    let mut config: Config = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{} is geen geldige JSON: {e}", path.display()))?;
    if migrate(&mut config) {
        save(&config)?;
    }
    Ok(config)
}

pub fn save(config: &Config) -> Result<(), String> {
    let path = file_path();
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let json = serde_json::to_string_pretty(config).map_err(std::io::Error::other)?;
        // Write to a temporary file first, so a crash never leaves half a file behind.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &path)
    };
    write().map_err(|e| format!("{} kon niet opgeslagen worden: {e}", path.display()))
}

/// Repairs profiles after Claude moved its data. Older versions of this program stored the default
/// account as a fixed folder (e.g. %APPDATA%\Claude or the Store package folder); Claude updates can move
/// that data, after which the folder no longer matched. Such profiles become "default" profiles.
/// Returns true when something changed.
fn migrate(config: &mut Config) -> bool {
    let mut changed = false;
    let mut has_default = config.profiles.iter().any(|p| p.is_default);
    for p in config.profiles.iter_mut().filter(|p| !p.is_default && !p.data_dir.is_empty()) {
        let dir = p.full_data_dir();
        if !has_default && claude::is_default_location(&dir) {
            log::info(format!("Profiel '{}' omgezet naar standaardaccount (was {}).", p.name, p.data_dir));
            p.is_default = true;
            p.data_dir.clear();
            has_default = true;
            changed = true;
        } else if let Some(moved) = claude::moved_to(&dir) {
            let stored = paths::to_stored(&moved);
            log::info(format!("Profiel '{}': Claude heeft de map verplaatst, {} -> {stored}.", p.name, p.data_dir));
            p.data_dir = stored;
            changed = true;
        }
    }
    changed
}
