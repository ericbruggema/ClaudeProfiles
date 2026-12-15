//! Finds, inspects, starts and stops Claude Desktop instances.

use std::ffi::OsString;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::{log, paths};

const MOVED_MARKER: &str = ".user-data-left.";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
pub struct Instance {
    pub pid: u32,
    pub exe_path: String,
    pub data_dir: String,
}

static DEFAULT_CACHE: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static LAST_LOGGED_DEFAULT: Mutex<Option<String>> = Mutex::new(None);

/// The data folder Claude Desktop uses when started normally (no --user-data-dir).
/// This changes between Claude versions:
/// - regular installer: %APPDATA%\Claude
/// - older Store (MSIX) versions: %LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude
/// - newer Store versions: %LOCALAPPDATA%\Claude-Data\<package>. Claude moves the data there and leaves a
///   ".user-data-left.<package>" file in the old folder.
///
/// The candidate with the most recently used Claude data wins.
pub fn default_data_dir() -> String {
    if let Some((dir, at)) = DEFAULT_CACHE.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(3) {
            return dir.clone();
        }
    }

    let best = default_candidates()
        .into_iter()
        .filter(|d| has_user_data(d) && moved_to(d).is_none())
        .max_by_key(|d| last_used(d))
        .map(paths::normalize)
        // Nothing there yet (fresh install): follow a move marker, otherwise the classic location.
        .or_else(|| default_candidates().iter().find_map(|d| moved_to(d)))
        .unwrap_or_else(|| paths::normalize(paths::app_data().join("Claude")));

    let mut last = LAST_LOGGED_DEFAULT.lock().unwrap();
    match last.as_deref() {
        None => log::info(format!("Standaardmap van Claude: {}", paths::pretty(&best))),
        Some(prev) if !paths::same(prev, &best) => log::info(format!(
            "Standaardmap van Claude is verplaatst: {} -> {}",
            paths::pretty(prev),
            paths::pretty(&best)
        )),
        _ => {}
    }
    *last = Some(best.clone());
    *DEFAULT_CACHE.lock().unwrap() = Some((best.clone(), Instant::now()));
    best
}

/// All places where Claude keeps (or kept) the data of its default account.
fn default_candidates() -> Vec<PathBuf> {
    let mut out = vec![paths::app_data().join("Claude")];
    out.extend(sub_dirs(&paths::local_app_data().join("Claude-Data"), |_| true));
    for pkg in sub_dirs(&paths::local_app_data().join("Packages"), |n| n.to_lowercase().contains("claude")) {
        out.push(pkg.join("LocalCache").join("Roaming").join("Claude"));
    }
    out
}

fn sub_dirs(dir: &Path, filter: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| filter(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect()
}

/// True for any folder Claude uses or used for its default account, also after it moved.
pub fn is_default_location(dir: &str) -> bool {
    paths::same(dir, default_data_dir()) || default_candidates().iter().any(|c| paths::same(c, dir))
}

/// When Claude moved the data out of this folder, the new folder; otherwise None.
pub fn moved_to(dir: impl AsRef<Path>) -> Option<String> {
    let entries = fs::read_dir(dir.as_ref()).ok()?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(id) = name.strip_prefix(MOVED_MARKER) {
            let target = paths::local_app_data().join("Claude-Data").join(id);
            if !id.is_empty() && target.is_dir() {
                return Some(paths::normalize(target));
            }
        }
    }
    None
}

fn has_user_data(dir: &Path) -> bool {
    dir.join("Local State").is_file() || dir.join("Local Storage").is_dir() || dir.join("config.json").is_file()
}

fn last_used(dir: &Path) -> SystemTime {
    ["Local State", "Preferences", "config.json"]
        .iter()
        .filter_map(|f| fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok())
        .max()
        .or_else(|| fs::metadata(dir).and_then(|m| m.modified()).ok())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

// ---------------------------------------------------------------- finding Claude.exe

pub fn find_exe(configured: Option<&str>) -> Option<String> {
    if let Some(c) = configured.filter(|c| !c.trim().is_empty()) {
        let p = paths::expand_env(c);
        if Path::new(&p).is_file() {
            return Some(p);
        }
        // The configured path may point into an old version folder (Store installs put the version in the path).
    }

    // 1. Take it from a running instance.
    if let Some(i) = get_running().into_iter().find(|i| !i.exe_path.is_empty()) {
        return Some(i.exe_path);
    }

    // 2. Regular installer (Squirrel): %LOCALAPPDATA%\AnthropicClaude\app-x.y.z\claude.exe
    let squirrel = paths::local_app_data().join("AnthropicClaude");
    if squirrel.is_dir() {
        let mut apps: Vec<(Vec<u32>, PathBuf)> = sub_dirs(&squirrel, |n| n.starts_with("app-"))
            .into_iter()
            .map(|d| {
                let name = d.file_name().unwrap().to_string_lossy().to_string();
                let ver = name[4..].split('.').map(|x| x.parse().unwrap_or(0)).collect();
                (ver, d.join("claude.exe"))
            })
            .filter(|(_, exe)| exe.is_file())
            .collect();
        apps.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, exe)) = apps.into_iter().next() {
            return Some(exe.display().to_string());
        }
        let stub = squirrel.join("claude.exe");
        if stub.is_file() {
            return Some(stub.display().to_string());
        }
    }

    // 3. Microsoft Store / MSIX: start the exe inside the package directly.
    if let Some(location) = run_powershell("(Get-AppxPackage -Name '*Claude*' | Select-Object -First 1).InstallLocation") {
        let p = Path::new(location.trim()).join("app").join("Claude.exe");
        if !location.trim().is_empty() && p.is_file() {
            return Some(p.display().to_string());
        }
    }
    None
}

fn run_powershell(command: &str) -> Option<String> {
    match Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) => Some(String::from_utf8_lossy(&out.stdout).to_string()),
        Err(e) => {
            log::warn(format!("PowerShell uitvoeren mislukt (zoeken naar de Store-versie van Claude): {e}"));
            None
        }
    }
}

// ---------------------------------------------------------------- running instances

/// All running Claude Desktop main processes, with the data folder each one uses.
pub fn get_running() -> Vec<Instance> {
    let Ok(mut sys) = System::new() else {
        log::warn("Processen lezen is niet beschikbaar.");
        return vec![];
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).with_cmd(UpdateKind::Always),
    );

    let mut out = vec![];
    for (pid, p) in sys.processes() {
        if !p.name().to_string_lossy().eq_ignore_ascii_case("claude.exe") {
            continue;
        }
        let args: Vec<String> = p.cmd().iter().map(|a: &OsString| a.to_string_lossy().to_string()).collect();
        if args.iter().any(|a| a.starts_with("--type=")) {
            continue; // Electron child process (renderer, gpu, ...)
        }
        let exe = p.exe().map(|e| e.display().to_string()).unwrap_or_default();
        if !is_desktop_exe(&exe) {
            continue; // e.g. the Claude Code CLI, which is also claude.exe
        }
        let dir = parse_data_dir(&args).unwrap_or_else(default_data_dir);
        out.push(Instance { pid: pid.as_u32(), exe_path: exe, data_dir: paths::normalize(dir) });
    }
    out
}

fn is_desktop_exe(exe: &str) -> bool {
    if exe.is_empty() {
        return true; // no access to the path; assume desktop
    }
    let lower = exe.to_lowercase();
    if lower.contains("\\anthropicclaude\\") || lower.contains("\\windowsapps\\") {
        return true;
    }
    Path::new(exe).parent().is_some_and(|d| d.join("resources").join("app.asar").is_file()) // Electron app layout
}

fn parse_data_dir(args: &[String]) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        let lower = a.to_lowercase();
        if let Some(v) = lower.strip_prefix("--user-data-dir=").map(|_| &a["--user-data-dir=".len()..]) {
            return Some(v.trim_matches('"').to_string());
        }
        if lower == "--user-data-dir" {
            return args.get(i + 1).map(|v| v.trim_matches('"').to_string());
        }
    }
    None
}

/// Starts Claude for this data folder, or with Claude's own default folder when data_dir is None.
/// If it is already running, Claude just brings that window to the front.
pub fn start(exe: &str, data_dir: Option<&str>) -> std::io::Result<()> {
    let mut cmd = Command::new(exe);
    if let Some(dir) = data_dir {
        fs::create_dir_all(dir)?;
        cmd.arg(format!("--user-data-dir={dir}"));
    }
    if let Some(parent) = Path::new(exe).parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn().map(|_| ())
}

/// Closes an instance: first politely (WM_CLOSE to its windows), then forcefully after a few seconds.
pub fn stop(instance: &Instance) {
    win::close_windows_of(instance.pid);
    if !win::wait_for_exit(instance.pid, 5000) {
        log::warn(format!("Claude (pid {}) sloot niet binnen 5 seconden; wordt geforceerd gestopt.", instance.pid));
        kill_tree(instance.pid);
        win::wait_for_exit(instance.pid, 5000);
    }
}

fn kill_tree(pid: u32) {
    let Ok(mut sys) = System::new() else { return };
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut todo = vec![sysinfo::Pid::from_u32(pid)];
    let mut all = vec![];
    while let Some(p) = todo.pop() {
        all.push(p);
        todo.extend(sys.processes().iter().filter(|(_, c)| c.parent() == Some(p)).map(|(id, _)| *id));
    }
    for p in all.into_iter().rev() {
        if let Some(proc_) = sys.process(p) {
            proc_.kill();
        }
    }
}

mod win {
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
    };

    unsafe extern "system" fn post_close(hwnd: HWND, lparam: LPARAM) -> i32 {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            // Only visible top-level windows, like .NET's CloseMainWindow; hidden helper windows are left alone.
            if pid == lparam as u32 && IsWindowVisible(hwnd) != 0 {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        1
    }

    pub fn close_windows_of(pid: u32) {
        // SAFETY: the callback only reads the window's process id and posts a message.
        unsafe {
            EnumWindows(Some(post_close), pid as LPARAM);
        }
    }

    /// True when the process has exited (or was already gone).
    pub fn wait_for_exit(pid: u32, ms: u32) -> bool {
        // SAFETY: plain handle use; the handle is closed before returning.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return true;
            }
            let r = WaitForSingleObject(h, ms);
            CloseHandle(h);
            r == WAIT_OBJECT_0
        }
    }
}
