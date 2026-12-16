//! Small Windows helpers: open files/folders/links, native message boxes, console, single instance.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    MessageBoxW, SW_SHOWNORMAL,
};

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// Opens a file (in its default program), a folder (in Explorer) or a web link.
pub fn open(target: impl AsRef<Path>) -> std::io::Result<()> {
    let t = wide(target.as_ref().as_os_str());
    let verb = wide("open");
    // SAFETY: both strings are NUL-terminated and live for the call.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    if r as isize > 32 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

fn message_box(title: &str, text: &str, flags: u32) -> i32 {
    let (t, m) = (wide(title), wide(text));
    // SAFETY: NUL-terminated strings; no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), flags | MB_TOPMOST | MB_SETFOREGROUND) }
}

/// Native dialogs, used where no Slint window is running (command line without a console).
pub fn info_box(title: &str, text: &str) {
    message_box(title, text, MB_OK | MB_ICONINFORMATION);
}

pub fn error_box(text: &str) {
    message_box("Claude Profiles", text, MB_OK | MB_ICONERROR);
}

pub fn confirm_box(title: &str, text: &str) -> bool {
    message_box(title, text, MB_YESNO | MB_ICONWARNING) == IDYES
}

/// Dark or light title bar for a window (Windows 10 20H1 and newer).
pub fn set_dark_title_bar(hwnd: isize, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let value: i32 = dark.into();
    // SAFETY: plain Win32 call with a pointer to a local BOOL.
    unsafe {
        DwmSetWindowAttribute(hwnd as _, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const value).cast(), 4);
    }
}

/// True when there is somewhere to print to: output redirected to a file or pipe, or the console of the
/// shell that started us (the exe is a GUI program, so it has no console of its own).
pub fn attach_console() -> bool {
    // SAFETY: plain Win32 calls.
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if !h.is_null() && h != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return true;
        }
        AttachConsole(ATTACH_PARENT_PROCESS) != 0
    }
}

// ---------------------------------------------------------------- single instance

/// Same names as the C# versions, so the installer (AppMutex) and older copies see each other.
// The installer's AppMutex uses the same name: keep them in step.
fn mutex_name() -> String {
    format!(r"Local\ClaudeProfiles.Gui{}", crate::paths::instance_suffix())
}
fn show_event_name() -> String {
    format!(r"Local\ClaudeProfiles.Show{}", crate::paths::instance_suffix())
}

pub struct SingleInstance {
    mutex: std::sync::atomic::AtomicPtr<std::ffi::c_void>,
    event: HANDLE,
}

// The handles are only used to wait/signal, which is thread-safe.
unsafe impl Send for SingleInstance {}
unsafe impl Sync for SingleInstance {}

impl SingleInstance {
    /// None when another window is already running; that one is then asked to show itself.
    pub fn acquire() -> Option<SingleInstance> {
        let name = wide(&mutex_name());
        // SAFETY: plain Win32 calls with NUL-terminated names.
        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
            if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                let ev_name = wide(&show_event_name());
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, ev_name.as_ptr());
                if !ev.is_null() {
                    SetEvent(ev);
                    CloseHandle(ev);
                }
                if !mutex.is_null() {
                    CloseHandle(mutex);
                }
                return None;
            }
            let ev_name = wide(&show_event_name());
            let event = CreateEventW(std::ptr::null(), 0, 0, ev_name.as_ptr());
            Some(SingleInstance { mutex: std::sync::atomic::AtomicPtr::new(mutex), event })
        }
    }

    /// Calls `f` (on a background thread) each time a second start asks us to show the window.
    pub fn on_show_request(&'static self, f: impl Fn() + Send + 'static) {
        std::thread::spawn(move || loop {
            // SAFETY: the event handle lives as long as `self` ('static).
            if unsafe { WaitForSingleObject(self.event, INFINITE) } != 0 {
                break;
            }
            f();
        });
    }
}

impl SingleInstance {
    /// Lets go of the lock early (before an update), so the setup sees that the window is gone.
    pub fn release(&self) {
        let m = self.mutex.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::SeqCst);
        if !m.is_null() {
            // SAFETY: a handle we created, closed once (swapped out above).
            unsafe {
                CloseHandle(m);
            }
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.release();
        // SAFETY: a handle we created.
        unsafe {
            CloseHandle(self.event);
        }
    }
}
