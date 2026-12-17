//! File work shared by moving, backing up and cleaning up: walking folders, recognising build output,
//! copying with progress, free space and network drives.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::actions::{Problem, Res};

// ---------------------------------------------------------------- progress and cancelling

/// What a long job reports: a line of text, a detail line, and how far it is (None: unknown).
#[derive(Clone, Default)]
pub struct Status {
    pub text: String,
    pub detail: String,
    pub fraction: Option<f32>,
}

/// Handed to long work: reports progress (at most a few times per second) and says when the user pressed Stop.
pub struct Job {
    cancel: Arc<AtomicBool>,
    report: Box<dyn Fn(Status) + Send + Sync>,
    last: Mutex<Option<Instant>>,
}

impl Job {
    pub fn new(cancel: Arc<AtomicBool>, report: impl Fn(Status) + Send + Sync + 'static) -> Job {
        Job { cancel, report: Box::new(report), last: Mutex::new(None) }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Err("Gestopt.") once the user pressed Stop; use with `?` between steps.
    pub fn check(&self) -> Res<()> {
        if self.cancelled() { Err(Problem::user("Gestopt.")) } else { Ok(()) }
    }

    /// Always shown (a new step).
    pub fn step(&self, text: impl Into<String>) {
        *self.last.lock().unwrap() = Some(Instant::now());
        (self.report)(Status { text: text.into(), detail: String::new(), fraction: None });
    }

    /// Shown at most every 150 ms (called for every file).
    pub fn progress(&self, text: &str, detail: impl FnOnce() -> String, fraction: Option<f32>) {
        let mut last = self.last.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(150)) {
            return;
        }
        *last = Some(Instant::now());
        drop(last);
        (self.report)(Status { text: text.into(), detail: detail(), fraction });
    }
}

// ---------------------------------------------------------------- sizes

/// "1,2 GB", "340 MB", "12 kB" (Dutch decimal comma).
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = if b >= 1e9 {
        (b / 1e9, "GB")
    } else if b >= 1e6 {
        (b / 1e6, "MB")
    } else {
        (b / 1e3, "kB")
    };
    let s = if v >= 100.0 || unit == "kB" { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {unit}", s.replace('.', ","))
}

pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------- build output

/// Folders that a build tool makes and can make again: leaving them out of a move or backup saves most
/// of the space (a Rust `target` or `node_modules` is often far bigger than the project itself).
/// Only recognised next to the file that proves it (Cargo.toml next to `target`, and so on).
pub fn is_build_output(dir: &Path) -> bool {
    let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return false };
    let Some(parent) = dir.parent() else { return false };
    let has = |f: &str| parent.join(f).exists();
    let has_ext = |exts: &[&str]| {
        fs::read_dir(parent).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                exts.iter().any(|x| n.ends_with(x))
            })
        })
    };
    let gradle = || has("build.gradle") || has("build.gradle.kts") || has("settings.gradle") || has("settings.gradle.kts");
    match name.as_str() {
        "node_modules" => true,
        "__pycache__" | ".gradle" | ".dart_tool" | ".vs" => true,
        "target" => has("Cargo.toml") || has("pom.xml"),
        "build" => gradle() || has("pubspec.yaml") || has("CMakeLists.txt"),
        ".cxx" | ".externalnativebuild" => gradle(),
        ".next" | ".nuxt" | ".svelte-kit" | ".turbo" | ".parcel-cache" | ".angular" => has("package.json"),
        "bin" | "obj" => has_ext(&[".csproj", ".vbproj", ".fsproj"]),
        _ => false,
    }
}

// ---------------------------------------------------------------- scanning

pub struct FileEntry {
    /// Relative to the scanned folder.
    pub rel: PathBuf,
    pub len: u64,
}

#[derive(Default)]
pub struct Scan {
    /// Files to copy (build output left out when asked).
    pub files: Vec<FileEntry>,
    /// Every folder (relative), so empty ones are kept too.
    pub dirs: Vec<PathBuf>,
    pub bytes: u64,
    /// Build-output folders (relative) with their size, whether or not they were left out.
    pub build: Vec<(PathBuf, u64)>,
    pub build_bytes: u64,
    /// Links and junctions: not followed, not copied.
    pub links: Vec<PathBuf>,
}

/// Walks `root`. `skip_build` leaves build output out of `files` (it is always listed in `build`).
/// `exclude` (relative path) drops folders entirely, e.g. caches.
pub fn scan(root: &Path, skip_build: bool, exclude: &dyn Fn(&Path) -> bool, job: &Job, label: &str) -> Res<Scan> {
    let mut s = Scan::default();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        job.check()?;
        let dir = root.join(&rel);
        let entries = fs::read_dir(&dir).map_err(|e| Problem::error(format!("Map lezen mislukt: {}\n{e}", dir.display()), e))?;
        for e in entries.flatten() {
            let r = rel.join(e.file_name());
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                s.links.push(r);
                continue;
            }
            if ft.is_dir() {
                if exclude(&r) {
                    continue;
                }
                if r.file_name().is_some_and(|n| n == ".git") {
                    // A repository's own data: never build output, walk it as-is.
                } else if is_build_output(&root.join(&r)) {
                    let size = dir_size(&root.join(&r));
                    s.build.push((r.clone(), size));
                    s.build_bytes += size;
                    if skip_build {
                        continue;
                    }
                }
                s.dirs.push(r.clone());
                stack.push(r);
            } else {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                s.bytes += len;
                s.files.push(FileEntry { rel: r, len });
                if s.files.len() % 500 == 0 {
                    let (n, b) = (s.files.len(), s.bytes);
                    job.progress(label, || format!("{} bestanden, {}", count(n), size(b)), None);
                }
            }
        }
    }
    Ok(s)
}

/// Total size of a folder (links not followed); 0 when it cannot be read.
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

// ---------------------------------------------------------------- copying

/// Copies the scanned files (and all folders) from `src` to `dst`, with progress. Stops at the first error.
pub fn copy_tree(src: &Path, dst: &Path, s: &Scan, job: &Job) -> Res<()> {
    fs::create_dir_all(dst).map_err(|e| Problem::error(format!("Map maken mislukt: {}\n{e}", dst.display()), e))?;
    for d in &s.dirs {
        let t = dst.join(d);
        fs::create_dir_all(&t).map_err(|e| Problem::error(format!("Map maken mislukt: {}\n{e}", t.display()), e))?;
    }
    let total = s.bytes.max(1);
    let mut done: u64 = 0;
    for (i, f) in s.files.iter().enumerate() {
        job.check()?;
        let (from, to) = (src.join(&f.rel), dst.join(&f.rel));
        if let Some(parent) = to.parent() {
            let _ = fs::create_dir_all(parent);
        }
        // fs::copy uses CopyFileEx: keeps timestamps and attributes.
        fs::copy(&from, &to).map_err(|e| {
            Problem::error(format!("Kopiëren mislukt bij {}:\n{e}\n\nIs het bestand nog open in een ander programma?", from.display()), e)
        })?;
        done += f.len;
        job.progress(
            "Kopiëren…",
            || format!("{} van {} · bestand {} van {}", size(done), size(total), count(i + 1), count(s.files.len())),
            Some(done as f32 / total as f32),
        );
    }
    Ok(())
}

/// Checks that every scanned file arrived with the same size.
pub fn verify_copy(dst: &Path, s: &Scan, job: &Job) -> Res<()> {
    for (i, f) in s.files.iter().enumerate() {
        job.check()?;
        let t = dst.join(&f.rel);
        match fs::metadata(&t) {
            Ok(m) if m.len() == f.len => {}
            Ok(m) => return Err(Problem::user(format!("Controle mislukt: {} is {} bytes in plaats van {}.", t.display(), m.len(), f.len))),
            Err(e) => return Err(Problem::error(format!("Controle mislukt: {} ontbreekt.", t.display()), e)),
        }
        job.progress("Kopie controleren…", || format!("{} van {} bestanden", count(i + 1), count(s.files.len())), Some((i + 1) as f32 / s.files.len().max(1) as f32));
    }
    Ok(())
}

/// Deletes a folder with everything in it. Returns what could not be removed (files in use).
pub fn remove_tree(dir: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

// ---------------------------------------------------------------- drives

fn wide(s: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// The nearest part of `path` that exists (the target folder itself may not exist yet).
fn existing_ancestor(path: &Path) -> PathBuf {
    let mut p = path.to_path_buf();
    while !p.exists() {
        match p.parent() {
            Some(parent) => p = parent.to_path_buf(),
            None => break,
        }
    }
    p
}

/// Free bytes for the current user on the drive of `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let p = wide(&existing_ancestor(path));
    let mut free: u64 = 0;
    // SAFETY: NUL-terminated path; out pointer to a local.
    let ok = unsafe { GetDiskFreeSpaceExW(p.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// True for \\server\share paths and mapped network drives (like a NAS on N:).
pub fn is_network(path: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let s = path.to_string_lossy();
    if s.starts_with(r"\\") && !s.starts_with(r"\\?\") {
        return true;
    }
    let Some(root) = path.components().next() else { return false };
    let root = PathBuf::from(format!("{}\\", root.as_os_str().to_string_lossy()));
    // SAFETY: NUL-terminated path.
    unsafe { GetDriveTypeW(wide(&root).as_ptr()) == 4 } // DRIVE_REMOTE
}

/// For names of backups: 2026-12-17_1430.
pub fn stamp() -> String {
    let t = crate::log::local_now();
    format!("{:04}-{:02}-{:02}_{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute)
}
