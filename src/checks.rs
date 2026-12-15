//! Checks that a profile is usable before Claude is started with it.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::store::{self, Config, Profile};
use crate::{claude, paths};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Warn,
    Error,
}

impl Level {
    pub fn glyph(self) -> &'static str {
        match self {
            Level::Ok => "✔",
            Level::Warn => "!",
            Level::Error => "✘",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Level::Ok => "Ok",
            Level::Warn => "Warn",
            Level::Error => "Error",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckResult {
    pub level: Level,
    pub message: String,
}

pub fn worst(results: &[CheckResult]) -> Level {
    results.iter().map(|r| r.level).max().unwrap_or(Level::Ok)
}

pub fn run(profile: &Profile, config: &Config, exe: Option<&str>) -> Vec<CheckResult> {
    let mut r = vec![];
    let mut push = |level: Level, message: String| r.push(CheckResult { level, message });

    // Claude itself
    match exe {
        None => push(Level::Error, format!("Claude.exe niet gevonden. Stel \"claudeExe\" in, in {}", store::file_path().display())),
        Some(e) => push(Level::Ok, format!("Claude.exe: {e}")),
    }

    // Name and folder
    if profile.name.trim().is_empty() {
        push(Level::Error, "Profiel heeft geen naam.".into());
    }
    if !profile.is_default && profile.data_dir.trim().is_empty() {
        push(Level::Error, "Profiel heeft geen gegevensmap.".into());
        return r;
    }

    let dir = profile.full_data_dir();
    let others: Vec<&Profile> = config.profiles.iter().filter(|p| *p != profile).collect();
    if others.iter().any(|p| p.name.to_lowercase() == profile.name.to_lowercase()) {
        push(Level::Error, format!("Een ander profiel heet ook '{}'.", profile.name));
    }
    if let Some(dup) = others.iter().find(|p| paths::same(p.full_data_dir(), &dir)) {
        push(Level::Error, format!("Profiel '{}' gebruikt dezelfde map. Elk profiel heeft een eigen map nodig.", dup.name));
    }

    let is_default = profile.is_default || paths::same(&dir, claude::default_data_dir());
    if profile.is_default {
        push(Level::Ok, "Standaardaccount van Claude; de map volgt Claude ook als een update hem verplaatst.".into());
    }
    if !profile.is_default {
        if let Some(moved) = claude::moved_to(&dir) {
            push(
                Level::Error,
                format!("Claude heeft de gegevens van deze map verplaatst naar {}. Herstart Claude Profiles om het profiel bij te werken.", paths::pretty(moved)),
            );
        }
    }
    if !is_default && !paths::is_under(&dir, paths::app_data()) {
        push(Level::Warn, "Map staat niet onder %APPDATA%. Cowork/agent-functies werken daar mogelijk niet.".into());
    }

    let d = Path::new(&dir);
    if !d.is_dir() {
        push(Level::Warn, "Map bestaat nog niet. Hij wordt bij het starten gemaakt; log dan in.".into());
        return r;
    }
    push(Level::Ok, format!("Map: {}", paths::pretty(&dir)));

    // Login data (heuristic: Electron stores the session in these places)
    let has_session = d.join("Local Storage").is_dir() || d.join("Network").join("Cookies").is_file() || d.join("Cookies").is_file();
    if has_session {
        push(Level::Ok, "Inloggegevens aanwezig.".into());
    } else {
        push(Level::Warn, "Nog geen inloggegevens. Log in na het starten.".into());
    }

    // claude_desktop_config.json (MCP servers, including folders they point to)
    let cfg = d.join("claude_desktop_config.json");
    if cfg.is_file() {
        check_desktop_config(&cfg, &mut push);
    }
    r
}

fn check_desktop_config(file: &Path, push: &mut impl FnMut(Level, String)) {
    let text = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => return push(Level::Warn, format!("claude_desktop_config.json kon niet gelezen worden: {e}")),
    };
    let doc: Value = match serde_json::from_str(&relaxed_json(text.trim_start_matches('\u{feff}'))) {
        Ok(v) => v,
        Err(e) => return push(Level::Error, format!("claude_desktop_config.json is geen geldige JSON: {e}")),
    };
    let Some(servers) = doc.get("mcpServers").and_then(Value::as_object) else {
        return push(Level::Ok, "claude_desktop_config.json is geldig (geen MCP-servers).".into());
    };

    let mut problems = 0;
    for (name, server) in servers {
        if let Some(cmd) = server.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()) {
            if !command_exists(cmd) {
                push(Level::Warn, format!("MCP '{name}': opdracht '{cmd}' niet gevonden."));
                problems += 1;
            }
        }
        if let Some(args) = server.get("args").and_then(Value::as_array) {
            for s in args.iter().filter_map(Value::as_str) {
                if s.starts_with('-') || !looks_like_local_path(s) {
                    continue;
                }
                if !Path::new(s).exists() {
                    push(Level::Warn, format!("MCP '{name}': pad bestaat niet: {s}"));
                    problems += 1;
                }
            }
        }
    }
    if problems == 0 {
        push(
            Level::Ok,
            format!("claude_desktop_config.json is geldig ({} MCP-server(s), alle opdrachten en paden gevonden).", servers.len()),
        );
    }
}

/// Allows // and /* */ comments and trailing commas, like Claude itself does.
fn relaxed_json(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut in_str) = (0, false);
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 1;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        } else if c == ',' {
            // Drop a comma that only has whitespace before the closing bracket.
            let next = chars[i + 1..].iter().find(|x| !x.is_whitespace());
            if !matches!(next, Some('}') | Some(']')) {
                out.push(c);
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

fn looks_like_local_path(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || s.starts_with("\\\\")
}

fn command_exists(command: &str) -> bool {
    let command = paths::expand_env(command);
    let p = Path::new(&command);
    if p.is_absolute() {
        return p.is_file();
    }
    let exts: Vec<String> = if p.extension().is_some() {
        vec![String::new()]
    } else {
        std::iter::once(String::new())
            .chain(std::env::var("PATHEXT").unwrap_or(".EXE;.CMD;.BAT".into()).split(';').map(str::to_string))
            .collect()
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|d| {
        let d = d.to_string_lossy().trim_matches('"').to_string();
        exts.iter().any(|e| Path::new(&d).join(format!("{command}{e}")).is_file())
    })
}
