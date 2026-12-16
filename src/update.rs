//! Update notice: asks GitHub for the newest release, and installs it on request.
//!
//! The check sends nothing about the user: a plain request for the public release list, with a generic
//! User-Agent. Updating downloads the setup to %TEMP% and runs it silently once this program has stopped;
//! the setup then starts Claude Profiles again.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::log;

const LATEST_URL: &str = "https://api.github.com/repos/ericbruggema/ClaudeProfiles/releases/latest";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub setup_url: String,
    pub setup_name: String,
}

/// The version this program reports. CLAUDE_PROFILES_TEST_VERSION pretends to be older (for testing the notice).
pub fn current_version() -> String {
    std::env::var("CLAUDE_PROFILES_TEST_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent(concat!("ClaudeProfiles/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The newest release when it is newer than this program, None when this one is up to date.
pub fn check() -> Result<Option<Release>, String> {
    let text = agent()
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("Zoeken naar updates mislukt: {e}"))?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("Antwoord van GitHub onleesbaar: {e}"))?;

    let tag = json["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if !is_newer(&version, &current_version()) {
        return Ok(None);
    }
    let setup = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str().is_some_and(|n| n.starts_with("ClaudeProfiles-Setup-") && n.ends_with(".exe")));
    let Some(setup) = setup else {
        return Err(format!("Versie {version} staat op GitHub, maar zonder installatiebestand."));
    };
    Ok(Some(Release {
        version,
        notes: json["body"].as_str().unwrap_or_default().replace("\r\n", "\n"),
        setup_url: setup["browser_download_url"].as_str().unwrap_or_default().into(),
        setup_name: setup["name"].as_str().unwrap_or_default().into(),
    }))
}

fn parse(v: &str) -> Vec<u64> {
    v.split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    !candidate.is_empty() && parse(candidate) > parse(current)
}

/// Downloads the setup to %TEMP%\ClaudeProfiles-update\.
pub fn download(release: &Release) -> Result<PathBuf, String> {
    let fail = |e: String| format!("Downloaden van {} mislukt: {e}", release.setup_name);
    if !release.setup_url.starts_with("https://github.com/") {
        return Err(fail(format!("onverwacht adres {}", release.setup_url)));
    }
    let dir = std::env::temp_dir().join("ClaudeProfiles-update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| fail(e.to_string()))?;
    let target = dir.join(&release.setup_name);

    let mut resp = agent().get(&release.setup_url).call().map_err(|e| fail(e.to_string()))?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .reader()
        .read_to_end(&mut bytes)
        .map_err(|e| fail(e.to_string()))?;
    // An Inno Setup exe is a few MB and starts with "MZ"; anything else is not what we asked for.
    if bytes.len() < 1024 * 1024 || !bytes.starts_with(b"MZ") {
        return Err(fail(format!("het bestand is geen installatieprogramma ({} bytes)", bytes.len())));
    }
    std::fs::write(&target, &bytes).map_err(|e| fail(e.to_string()))?;
    log::info(format!("Update {} gedownload: {} ({} kB).", release.version, target.display(), bytes.len() / 1024));
    Ok(target)
}

/// The downloaded setup, run by `main` after the window has closed.
static PENDING: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_pending(setup: PathBuf) {
    *PENDING.lock().unwrap() = Some(setup);
}

pub fn take_pending() -> Option<PathBuf> {
    PENDING.lock().unwrap().take()
}

/// Runs the setup silently: it keeps the install folder and settings, keeps "Starten met Windows" as it is now,
/// and starts Claude Profiles again when it is done (/RELAUNCH=1, see installer/ClaudeProfiles.iss).
pub fn run_setup(setup: &Path) -> Result<(), String> {
    let tasks = if crate::actions::autostart::enabled() { "autostart" } else { "!autostart" };
    let args = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", &format!("/MERGETASKS={tasks}"), "/RELAUNCH=1"];
    if crate::paths::instance_suffix().is_empty() {
        std::process::Command::new(setup)
            .args(args)
            // Test settings must not reach the new copy.
            .env_remove("CLAUDE_PROFILES_TEST_VERSION")
            .env_remove("CLAUDE_PROFILES_TEST_CRASH")
            .spawn()
            .map_err(|e| format!("Installatie starten mislukt: {e}"))?;
        log::info(format!("Installatie gestart: {} {}", setup.display(), args.join(" ")));
    } else {
        // Test copy (CLAUDE_PROFILES_HOME): never touch the real installation.
        log::info(format!("Testkopie: installatie niet gestart ({} {}).", setup.display(), args.join(" ")));
    }
    Ok(())
}
