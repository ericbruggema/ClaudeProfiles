//! Log file, one per day: %APPDATA%\ClaudeProfiles\logs\ClaudeProfiles-yyyy-MM-dd.log.
//! Logging never fails the program. Old logs are cleaned up at the start and each new day: files older
//! than 14 days go, and the oldest go first when the folder grows past 20 MB.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use crate::paths;

pub const KEEP_DAYS: u64 = 14;
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;

static GATE: Mutex<()> = Mutex::new(());
/// The day of the last cleanup; the program can run for weeks in the tray, so it cleans up again each day.
static CLEANED_ON: Mutex<String> = Mutex::new(String::new());
static ERRORS: AtomicUsize = AtomicUsize::new(0);
static DISABLED: AtomicBool = AtomicBool::new(false);
static ON_ERROR: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

pub fn folder() -> PathBuf {
    paths::own_dir().join("logs")
}

pub fn today_file() -> PathBuf {
    folder().join(format!("ClaudeProfiles-{}.log", local_now().date()))
}

/// Number of errors written since this program started.
pub fn error_count() -> usize {
    ERRORS.load(Ordering::Relaxed)
}

/// Called (on any thread) after an error was written.
pub fn on_error(f: impl Fn() + Send + 'static) {
    *ON_ERROR.lock().unwrap() = Some(Box::new(f));
}

pub fn info(msg: impl AsRef<str>) {
    write("INFO ", msg.as_ref(), None);
}

pub fn warn(msg: impl AsRef<str>) {
    write("WARN ", msg.as_ref(), None);
}

pub fn error(msg: impl AsRef<str>) {
    error_with(msg, None);
}

/// An error with technical details (the underlying error, a panic backtrace, ...).
pub fn error_with(msg: impl AsRef<str>, details: Option<&str>) {
    write("ERROR", msg.as_ref(), details);
    ERRORS.fetch_add(1, Ordering::Relaxed);
    if let Ok(guard) = ON_ERROR.lock() {
        if let Some(f) = guard.as_ref() {
            f();
        }
    }
}

/// A native crash: written straight to the file, without notifying the window (the process is going down).
pub fn crash(msg: &str, details: Option<&str>) {
    write("ERROR", msg, details);
}

/// Stops writing (demo mode for screenshots).
pub fn disable() {
    DISABLED.store(true, Ordering::Relaxed);
}

fn write(level: &str, msg: &str, details: Option<&str>) {
    if DISABLED.load(Ordering::Relaxed) {
        return;
    }
    let now = local_now();
    let mut line = format!("{} [{level}] [{}] {msg}\n", now.timestamp(), std::process::id());
    if let Some(d) = details {
        for l in d.lines() {
            line.push_str("    ");
            line.push_str(l);
            line.push('\n');
        }
    }

    let _guard = GATE.lock();
    let _ = fs::create_dir_all(folder());
    // Several processes may write (window + command line); retry briefly when the file is busy.
    for attempt in 0..6 {
        let ok = OpenOptions::new()
            .create(true)
            .append(true)
            .open(today_file())
            .and_then(|mut f| f.write_all(line.as_bytes()))
            .is_ok();
        if ok || attempt == 5 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let day = now.date();
    if let Ok(mut last) = CLEANED_ON.lock() {
        if *last != day {
            *last = day;
            cleanup();
        }
    }
}

fn cleanup() {
    let Ok(entries) = fs::read_dir(folder()) else { return };
    let today = today_file();
    let limit = SystemTime::now() - Duration::from_secs(KEEP_DAYS * 24 * 3600);
    // Our own log files, oldest name (= oldest day) first.
    let mut logs: Vec<(PathBuf, u64, SystemTime)> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("ClaudeProfiles-") && name.ends_with(".log")
        })
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((e.path(), m.len(), m.modified().ok()?))
        })
        .collect();
    logs.sort();

    let mut total: u64 = logs.iter().map(|l| l.1).sum();
    let (mut removed, mut freed) = (0, 0);
    for (path, len, modified) in &logs {
        if *path == today {
            continue;
        }
        if *modified < limit || total > MAX_TOTAL_BYTES {
            if fs::remove_file(path).is_ok() {
                total -= len;
                removed += 1;
                freed += len;
            }
        }
    }
    if removed > 0 {
        // Straight to the file: `write` holds the lock that called us.
        let line = format!(
            "{} [INFO ] [{}] Logboek opgeruimd: {removed} oud(e) bestand(en) verwijderd ({} kB).\n",
            local_now().timestamp(),
            std::process::id(),
            freed / 1024
        );
        let _ = OpenOptions::new().create(true).append(true).open(today).and_then(|mut f| f.write_all(line.as_bytes()));
    }
}

/// Logs panics (crashes) with a backtrace, then lets the default handling continue.
///
/// A panic on the main (window) thread cannot be recovered from: unwinding through the window system
/// leaves the program hung, with no window or tray icon but still holding the single-instance lock, so
/// starting it again does nothing. So it tells the user, and the process ends. Panics on worker threads
/// are caught where the work runs, and the program keeps going.
pub fn install_panic_hook() {
    let main_thread = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let on_main = std::thread::current().id() == main_thread;
        if on_main {
            // Not error_with: that would notify the window, which is the thing that just failed.
            crash(&format!("Onverwachte fout in het venster, programma stopt: {info}"), Some(&bt));
        } else {
            error_with(format!("Onverwachte fout: {info}"), Some(&bt));
        }
        previous(info);
        if on_main {
            crate::shell::error_box(&format!(
                "Claude Profiles is gestopt door een onverwachte fout:\n\n{}\n\nDe details staan in het logboek:\n{}\n\nStart Claude Profiles opnieuw om verder te gaan.",
                info.payload_as_str().unwrap_or("onbekende fout"),
                today_file().display()
            ));
            std::process::exit(101);
        }
    }));
}

/// First line of a run: version and environment, handy when reading a log someone sends.
pub fn startup(mode: &str) {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    info(format!(
        "---- Claude Profiles {} gestart ({mode}) · {} · {exe}",
        env!("CARGO_PKG_VERSION"),
        windows_version()
    ));
}

fn windows_version() -> String {
    sysinfo::System::kernel_long_version().unwrap_or_default()
}

/// Opens today's log in the default editor, or the log folder when there is no log yet.
pub fn open() -> std::io::Result<()> {
    fs::create_dir_all(folder())?;
    let today = today_file();
    let target = if today.exists() {
        Some(today)
    } else {
        let mut logs: Vec<PathBuf> = fs::read_dir(folder())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "log"))
            .collect();
        logs.sort();
        logs.pop()
    };
    crate::shell::open(target.as_deref().unwrap_or(&folder()))
}

// ---------------------------------------------------------------- local time

pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millis: u16,
}

impl LocalTime {
    fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    pub fn timestamp(&self) -> String {
        format!("{} {:02}:{:02}:{:02}.{:03}", self.date(), self.hour, self.minute, self.second, self.millis)
    }
}

pub fn local_now() -> LocalTime {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime only fills the struct we pass.
    let st = unsafe {
        let mut st = std::mem::zeroed();
        GetLocalTime(&mut st);
        st
    };
    LocalTime {
        year: st.wYear,
        month: st.wMonth,
        day: st.wDay,
        hour: st.wHour,
        minute: st.wMinute,
        second: st.wSecond,
        millis: st.wMilliseconds,
    }
}
