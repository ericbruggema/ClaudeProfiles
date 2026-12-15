//! Profile operations shared by the window, the tray icon and the command line.

use std::fs;
use std::path::Path;

use crate::claude::{self, Instance};
use crate::store::{self, Config, Profile};
use crate::{log, paths};

/// A problem to show to the user. `user` problems are things the user can fix (wrong name, still running, ...);
/// they are logged as warnings. Others are real errors and carry technical details for the log.
#[derive(Debug, Clone)]
pub struct Problem {
    pub message: String,
    pub user: bool,
    pub details: Option<String>,
}

impl Problem {
    pub fn user(message: impl Into<String>) -> Self {
        Problem { message: message.into(), user: true, details: None }
    }
    pub fn error(message: impl Into<String>, details: impl std::fmt::Debug) -> Self {
        Problem { message: message.into(), user: false, details: Some(format!("{details:?}")) }
    }
    /// Writes the problem to the log (warning or error).
    pub fn log(&self) {
        if self.user {
            log::warn(&self.message);
        } else {
            log::error_with(&self.message, self.details.as_deref());
        }
    }
}

impl From<String> for Problem {
    fn from(message: String) -> Self {
        Problem { message, user: false, details: None }
    }
}

pub type Res<T> = Result<T, Problem>;

fn io(context: &str, e: std::io::Error) -> Problem {
    Problem::error(format!("{context}: {e}"), e)
}

pub fn is_running(p: &Profile, running: &[Instance]) -> bool {
    let dir = p.full_data_dir();
    running.iter().any(|r| paths::same(&r.data_dir, &dir))
}

pub fn clean_name(config: &Config, name: &str, self_index: Option<usize>) -> Res<String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(Problem::user("Geef een naam op."));
    }
    if name.contains('"') {
        return Err(Problem::user("Een naam mag geen aanhalingstekens (\") bevatten."));
    }
    let taken = config.profiles.iter().enumerate().any(|(i, p)| Some(i) != self_index && p.name.to_lowercase() == name.to_lowercase());
    if taken {
        return Err(Problem::user(format!("Er is al een profiel met de naam '{name}'.")));
    }
    Ok(name)
}

/// New empty profile in %APPDATA%\Claude-<name>. Sign in when Claude first opens with it.
pub fn add(config: &mut Config, name: &str) -> Res<usize> {
    let name = clean_name(config, name, None)?;
    let dir = paths::normalize(paths::app_data().join(format!("Claude-{}", paths::safe_file_name(&name, true))));
    if let Some(i) = config.find_by_dir(&dir) {
        return Err(Problem::user(format!("De map {} wordt al gebruikt door '{}'.", paths::pretty(&dir), config.profiles[i].name)));
    }
    fs::create_dir_all(&dir).map_err(|e| io("Map maken mislukt", e))?;
    config.profiles.push(Profile { name: name.clone(), is_default: false, data_dir: paths::to_stored(&dir) });
    store::save(config)?;
    log::info(format!("Profiel '{name}' toegevoegd: {}", paths::pretty(&dir)));
    Ok(config.profiles.len() - 1)
}

/// Save an existing data folder (e.g. the default one, or a running unsaved instance) as a profile.
pub fn save_folder(config: &mut Config, name: &str, dir: &str) -> Res<usize> {
    if let Some(i) = config.find_by_dir(dir) {
        return Err(Problem::user(format!("Deze map is al opgeslagen als '{}'.", config.profiles[i].name)));
    }
    let name = clean_name(config, name, None)?;
    if !Path::new(dir).is_dir() {
        return Err(Problem::user(format!("Geen Claude-gegevens gevonden in {}. Start Claude en log eerst in.", paths::pretty(dir))));
    }
    // Claude's own default folder is stored as "default", so it keeps working when Claude moves it.
    let is_default = claude::is_default_location(dir) && !config.profiles.iter().any(|p| p.is_default);
    let data_dir = if is_default { String::new() } else { paths::to_stored(dir) };
    config.profiles.push(Profile { name: name.clone(), is_default, data_dir });
    store::save(config)?;
    log::info(format!("Profiel '{name}' opgeslagen: {}", if is_default { "standaardaccount".into() } else { paths::pretty(dir) }));
    Ok(config.profiles.len() - 1)
}

pub fn rename(config: &mut Config, index: usize, new_name: &str) -> Res<()> {
    let name = clean_name(config, new_name, Some(index))?;
    let old = std::mem::replace(&mut config.profiles[index].name, name.clone());
    store::save(config)?;
    log::info(format!("Profiel '{old}' hernoemd naar '{name}'."));
    Ok(())
}

pub fn is_default_folder(p: &Profile) -> bool {
    p.is_default || claude::is_default_location(&p.full_data_dir())
}

/// Removes the profile from the list. The data folder stays; see `delete_data`.
pub fn remove(config: &mut Config, index: usize) -> Res<Profile> {
    let p = config.profiles[index].clone();
    if is_running(&p, &claude::get_running()) {
        return Err(Problem::user(format!("'{}' draait nog. Sluit het eerst.", p.name)));
    }
    config.profiles.remove(index);
    store::save(config)?;
    log::info(format!("Profiel '{}' verwijderd.", p.name));
    Ok(p)
}

pub fn delete_data(p: &Profile) -> Res<()> {
    if is_default_folder(p) {
        return Err(Problem::user("De standaardmap van Claude wordt nooit verwijderd."));
    }
    let dir = p.full_data_dir();
    if !Path::new(&dir).is_dir() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).map_err(|e| io("Gegevensmap verwijderen mislukt", e))?;
    log::info(format!("Gegevensmap van '{}' verwijderd: {}", p.name, paths::pretty(&dir)));
    Ok(())
}

/// Starts (or focuses) the profile. With close_others, all other Claude instances are closed first.
pub fn launch(exe: &str, p: &Profile, close_others: bool) -> Res<()> {
    let dir = p.full_data_dir();
    if close_others {
        for r in claude::get_running().iter().filter(|r| !paths::same(&r.data_dir, &dir)) {
            log::info(format!("Wisselen: Claude sluiten (pid {}, {}).", r.pid, paths::pretty(&r.data_dir)));
            claude::stop(r);
        }
    }
    log::info(format!(
        "Starten: '{}' ({}{}) met {exe}",
        p.name,
        if p.is_default { "standaardaccount, " } else { "" },
        paths::pretty(&dir)
    ));
    // The default profile starts without --user-data-dir, so Claude itself picks (and may move) its folder.
    claude::start(exe, if p.is_default { None } else { Some(&dir) }).map_err(|e| io("Claude starten mislukt", e))
}

/// Returns false when the profile was not running.
pub fn close(p: &Profile) -> bool {
    let dir = p.full_data_dir();
    let instances: Vec<Instance> = claude::get_running().into_iter().filter(|r| paths::same(&r.data_dir, &dir)).collect();
    for i in &instances {
        claude::stop(i);
    }
    if !instances.is_empty() {
        log::info(format!("'{}' gesloten.", p.name));
    }
    !instances.is_empty()
}

/// Desktop shortcut that opens Claude with this profile (via this program, so the checks still run).
pub fn create_desktop_shortcut(p: &Profile, claude_exe: Option<&str>) -> Res<String> {
    let desktop = dirs::desktop_dir().ok_or_else(|| Problem::user("Het bureaublad is niet gevonden."))?;
    let path = desktop.join(format!("Claude - {}.lnk", paths::safe_file_name(&p.name, false)));
    let me = std::env::current_exe().map_err(|e| io("Kan het pad van dit programma niet bepalen", e))?;

    let mut link = mslnk::ShellLink::new(&me).map_err(|e| Problem::error(format!("Snelkoppeling maken mislukt: {e}"), e))?;
    link.set_arguments(Some(format!("open \"{}\"", p.name)));
    link.set_working_dir(me.parent().map(|d| d.display().to_string()));
    link.set_name(Some(format!("Claude openen met profiel {}", p.name)));
    link.set_icon_location(Some(claude_exe.map(str::to_string).unwrap_or_else(|| me.display().to_string())));
    link.create_lnk(&path).map_err(|e| Problem::error(format!("Snelkoppeling maken mislukt: {e}"), e))?;
    log::info(format!("Snelkoppeling gemaakt voor '{}': {}", p.name, path.display()));
    Ok(path.display().to_string())
}

/// "Start with Windows" via the HKCU Run key (same value name as the installer and the C# versions).
pub mod autostart {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

    use crate::log;

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "ClaudeProfiles";

    pub fn enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_READ)
            .and_then(|k| k.get_value::<String, _>(NAME))
            .is_ok()
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(KEY, KEY_READ | KEY_WRITE)?;
        if on {
            let exe = std::env::current_exe()?;
            key.set_value(NAME, &format!("\"{}\" --tray", exe.display()))?;
        } else {
            match key.delete_value(NAME) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        log::info(format!("Starten met Windows: {}", if on { "aan" } else { "uit" }));
        Ok(())
    }
}
