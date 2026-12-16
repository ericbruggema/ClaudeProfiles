//! Keeps track of how the window program ends, so the log always says why it stopped.
//!
//! - While running, `%APPDATA%\ClaudeProfiles\running.txt` holds the process id and a "last alive" time
//!   (updated every minute). A clean exit removes it. If it is still there at the next start, the previous
//!   run stopped unexpectedly, and the log says so: crashed, forcibly ended (Task Manager, taskkill), or
//!   Windows restarted.
//! - Native crashes (access violations and other Windows exceptions, not Rust panics; those are logged by
//!   the panic hook) are written to the log with the exception code and the module it happened in.
//! - Windows shutting down or the user signing out is logged, and counts as a clean exit.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
    GetModuleHandleW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW, TranslateMessage, WM_ENDSESSION,
    WNDCLASSW, WS_OVERLAPPED,
};

use crate::{log, paths};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_BEAT: AtomicU64 = AtomicU64::new(0);

fn marker() -> PathBuf {
    paths::own_dir().join("running.txt")
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Start of the window program: report an unexpected end of the previous run, then start watching this one.
pub fn start() {
    install_crash_handler();
    report_previous_run();
    ACTIVE.store(true, Ordering::SeqCst);
    write_marker(true);
    watch_windows_shutdown();
}

/// Called often (every second); writes the "last alive" time once a minute.
pub fn heartbeat() {
    let now = unix_now();
    if ACTIVE.load(Ordering::SeqCst) && now.saturating_sub(LAST_BEAT.load(Ordering::Relaxed)) >= 60 {
        write_marker(false);
    }
}

/// Clean exit: log why, and remove the marker so the next start knows all was well.
pub fn end(reason: &str) {
    if ACTIVE.swap(false, Ordering::SeqCst) {
        log::info(format!("Afgesloten ({reason})."));
        let _ = fs::remove_file(marker());
    }
}

fn write_marker(first: bool) {
    let now = unix_now();
    LAST_BEAT.store(now, Ordering::Relaxed);
    let path = marker();
    let started = if first {
        log::local_now().timestamp()
    } else {
        read_marker(&path).and_then(|m| m.started).unwrap_or_default()
    };
    let text = format!(
        "pid={}\nversion={}\nstarted={started}\nalive={}\nalive_unix={now}\n",
        std::process::id(),
        env!("CARGO_PKG_VERSION"),
        log::local_now().timestamp()
    );
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&path, text);
}

struct Marker {
    pid: Option<u32>,
    version: Option<String>,
    started: Option<String>,
    alive: Option<String>,
    alive_unix: Option<u64>,
}

fn read_marker(path: &PathBuf) -> Option<Marker> {
    let text = fs::read_to_string(path).ok()?;
    let get = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
            .map(|v| v.trim().to_string())
    };
    Some(Marker {
        pid: get("pid").and_then(|v| v.parse().ok()),
        version: get("version"),
        started: get("started"),
        alive: get("alive"),
        alive_unix: get("alive_unix").and_then(|v| v.parse().ok()),
    })
}

fn report_previous_run() {
    let Some(m) = read_marker(&marker()) else { return };
    let pid = m.pid.map(|p| p.to_string()).unwrap_or_else(|| "?".into());
    let version = m.version.unwrap_or_else(|| "?".into());
    let started = m.started.unwrap_or_else(|| "?".into());
    let alive = m.alive.unwrap_or_else(|| "?".into());
    // Windows started after the last sign of life: the PC was restarted or shut down (or went out of power).
    let boot = unix_now().saturating_sub(unsafe { GetTickCount64() } / 1000);
    if m.alive_unix.is_some_and(|t| t < boot) {
        log::info(format!(
            "De vorige keer (versie {version}, proces {pid}, gestart {started}) draaide Claude Profiles nog toen Windows \
             werd afgesloten of opnieuw opgestart. Laatst actief: {alive}."
        ));
    } else {
        log::warn(format!(
            "De vorige keer (versie {version}, proces {pid}, gestart {started}) is Claude Profiles onverwacht gestopt, \
             tussen {alive} en een minuut later. Staat hiervoor geen fout in het logboek, dan is het programma van buitenaf \
             beëindigd (Taakbeheer, taskkill, een installatie) of zonder melding gecrasht."
        ));
    }
}

/// Testing aid: CLAUDE_PROFILES_TEST_CRASH=native|panic makes the program crash 3 seconds after start,
/// to check that crashes end up in the log.
pub fn test_crash_if_requested() {
    let Ok(kind) = std::env::var("CLAUDE_PROFILES_TEST_CRASH") else { return };
    log::info(format!("Testcrash aangevraagd: {kind}"));
    let _ = slint::Timer::single_shot(std::time::Duration::from_secs(3), move || {
        if kind == "native" {
            // SAFETY: deliberately not safe: an access violation on purpose.
            unsafe { std::ptr::write_volatile(8 as *mut u32, 1) };
        } else {
            panic!("testcrash");
        }
    });
}

// ---- native crashes -------------------------------------------------------------------------------

fn install_crash_handler() {
    // SAFETY: plain Win32 call with a valid function pointer.
    unsafe {
        SetUnhandledExceptionFilter(Some(on_crash));
    }
}

unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes valid exception pointers to the filter.
    let (code, addr) = unsafe {
        let rec = &*(*info).ExceptionRecord;
        (rec.ExceptionCode as u32, rec.ExceptionAddress as usize)
    };
    let name = match code {
        0xC0000005 => "toegangsfout (access violation)",
        0xC00000FD => "stack overflow",
        0xC0000409 => "stack buffer overrun / fast fail",
        0xC000001D => "ongeldige instructie",
        0xC0000094 => "deling door nul",
        0xC0000374 => "beschadigd geheugen (heap corruption)",
        0x80000003 => "breakpoint",
        _ => "onbekende uitzondering",
    };
    let (module, offset) = module_of(addr);
    // No backtrace after a stack overflow: there is no stack left to collect it with.
    let details = (code != 0xC00000FD).then(|| std::backtrace::Backtrace::force_capture().to_string());
    log::crash(
        &format!("Programma gecrasht: 0x{code:08X} {name}, in {module}+0x{offset:X} (adres 0x{addr:X})."),
        details.as_deref(),
    );
    0 // EXCEPTION_CONTINUE_SEARCH: let Windows end the process (and report it) as usual.
}

fn module_of(addr: usize) -> (String, usize) {
    let mut module: HMODULE = std::ptr::null_mut();
    // SAFETY: FROM_ADDRESS treats the name argument as an address; UNCHANGED_REFCOUNT means no FreeLibrary needed.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr as *const u16,
            &mut module,
        )
    };
    if ok == 0 || module.is_null() {
        return ("?".into(), addr);
    }
    let mut buf = [0u16; 512];
    // SAFETY: valid module handle and buffer.
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&buf[..len]);
    let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
    (name, addr - module as usize)
}

// ---- Windows shutdown / sign out --------------------------------------------------------------------

/// A hidden top-level window on its own thread: only top-level windows get WM_ENDSESSION, and the main
/// window may never have been created (started in the tray).
fn watch_windows_shutdown() {
    std::thread::spawn(|| {
        let class: Vec<u16> = format!("ClaudeProfiles.Session{}\0", paths::instance_suffix()).encode_utf16().collect();
        // SAFETY: plain Win32 calls; the class name outlives the window (this thread never returns).
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(session_wndproc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                log::warn("Kan het afsluiten van Windows niet volgen (venster maken mislukt).");
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    });
}

unsafe extern "system" fn session_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_ENDSESSION && wparam != 0 {
        const ENDSESSION_LOGOFF: isize = 0x8000_0000u32 as i32 as isize;
        let reason = if lparam & ENDSESSION_LOGOFF != 0 { "je meldt je af bij Windows" } else { "Windows wordt afgesloten" };
        end(reason);
        return 0;
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
