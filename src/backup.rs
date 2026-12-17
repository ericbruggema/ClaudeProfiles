//! Backups of a profile as one zip: Claude's data (login, settings, chats) and/or the work folder (projects).
//! Layout: manifest.json, claude-data/…, werkmap/…. Caches and Claude's virtual machine (which Claude
//! downloads again by itself) are left out.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;

use crate::actions::{self, Problem, Res};
use crate::files::{self, Job};
use crate::store::Profile;
use crate::{log, paths};

/// Folders (anywhere in Claude's data) that are not backed up: caches Claude rebuilds, and the virtual
/// machine image (gigabytes; Claude downloads it again).
pub const NOT_BACKED_UP: &[&str] = &[
    "cache", "code cache", "gpucache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "grshadercache", "shadercache",
    "shared dictionary", "crashpad", "vm_bundles",
];

fn excluded_from_data(rel: &Path) -> bool {
    rel.file_name().is_some_and(|n| NOT_BACKED_UP.contains(&n.to_string_lossy().to_lowercase().as_str()))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub app: String,
    pub app_version: String,
    pub created: String,
    pub profile: String,
    pub is_default: bool,
    pub data_dir: String,
    pub work_dir: Option<String>,
    pub has_data: bool,
    pub has_work: bool,
    pub build_output_included: bool,
}

pub struct BackupReport {
    pub zip: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub zip_bytes: u64,
    pub unreadable: Vec<String>,
    pub was_running: bool,
}

/// Makes `<folder>\Claude-<profile>-<date>.zip`. Claude is closed for this profile while its data is read
/// (open databases cannot be copied reliably); `was_running` says whether to start it again.
pub fn create(p: &Profile, work: Option<&Path>, folder: &Path, with_data: bool, with_work: bool, skip_build: bool, job: &Job) -> Res<BackupReport> {
    let data_dir = PathBuf::from(p.full_data_dir());
    let mut was_running = false;
    if with_data {
        job.step("Claude sluiten…");
        was_running = actions::close(p);
    }

    let mut parts: Vec<(&str, PathBuf, files::Scan)> = vec![];
    if with_data {
        job.step("Claude-gegevens tellen…");
        let s = files::scan(&data_dir, false, &excluded_from_data, job, "Claude-gegevens tellen…")?;
        parts.push(("claude-data", data_dir.clone(), s));
    }
    if let (true, Some(w)) = (with_work, work) {
        job.step("Werkmap tellen…");
        let s = files::scan(w, skip_build, &|_| false, job, "Werkmap tellen…")?;
        parts.push(("werkmap", w.to_path_buf(), s));
    }
    let total: u64 = parts.iter().map(|(_, _, s)| s.bytes).sum();
    let count: usize = parts.iter().map(|(_, _, s)| s.files.len()).sum();
    if let Some(free) = files::free_space(folder) {
        if free < total / 2 {
            return Err(Problem::user(format!("Mogelijk niet genoeg ruimte: de back-up wordt tot {}, vrij is {}.", files::size(total), files::size(free))));
        }
    }

    fs::create_dir_all(folder).map_err(|e| Problem::error(format!("Map maken mislukt: {}\n{e}", folder.display()), e))?;
    let name = format!("Claude-{}-{}.zip", paths::safe_file_name(&p.name, false), files::stamp());
    let zip_path = folder.join(&name);
    let part = folder.join(format!("{name}.part"));
    log::info(format!("Back-up van '{}' maken: {} ({} bestanden, {}).", p.name, zip_path.display(), count, files::size(total)));

    let manifest = Manifest {
        app: "Claude Profiles".into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        created: crate::log::local_now().timestamp(),
        profile: p.name.clone(),
        is_default: p.is_default,
        data_dir: paths::normalize(&data_dir),
        work_dir: work.map(paths::normalize),
        has_data: with_data,
        has_work: with_work && work.is_some(),
        build_output_included: !skip_build,
    };

    let result = write_zip(&part, &manifest, &parts, total, job);
    let unreadable = match result {
        Ok(u) => u,
        Err(e) => {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
    };
    fs::rename(&part, &zip_path).map_err(|e| Problem::error(format!("Back-up afronden mislukt: {e}"), e))?;
    let zip_bytes = fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
    log::info(format!("Back-up klaar: {} ({}).", zip_path.display(), files::size(zip_bytes)));
    for u in &unreadable {
        log::warn(format!("Niet in de back-up (niet te lezen): {u}"));
    }
    Ok(BackupReport { zip: zip_path, files: count, bytes: total, zip_bytes, unreadable, was_running })
}

fn write_zip(path: &Path, manifest: &Manifest, parts: &[(&str, PathBuf, files::Scan)], total: u64, job: &Job) -> Res<Vec<String>> {
    let fail = |e: &dyn std::fmt::Display| Problem::user(format!("Back-up schrijven mislukt: {e}"));
    let file = File::create(path).map_err(|e| fail(&e))?;
    let mut zip = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(1));

    zip.start_file("manifest.json", opts).map_err(|e| fail(&e))?;
    zip.write_all(serde_json::to_string_pretty(manifest).unwrap_or_default().as_bytes()).map_err(|e| fail(&e))?;

    let mut unreadable = vec![];
    let mut done: u64 = 0;
    let mut buf = vec![0u8; 1 << 20];
    for (prefix, root, s) in parts {
        for d in &s.dirs {
            zip.add_directory(format!("{prefix}/{}", slash(d)), opts).map_err(|e| fail(&e))?;
        }
        for f in &s.files {
            job.check()?;
            let src = root.join(&f.rel);
            let mut input = match File::open(&src) {
                Ok(x) => x,
                Err(e) => {
                    unreadable.push(format!("{} ({e})", src.display()));
                    continue;
                }
            };
            let o = opts.large_file(f.len >= 0xFFFF_0000);
            zip.start_file(format!("{prefix}/{}", slash(&f.rel)), o).map_err(|e| fail(&e))?;
            loop {
                let n = input.read(&mut buf).map_err(|e| fail(&e))?;
                if n == 0 {
                    break;
                }
                zip.write_all(&buf[..n]).map_err(|e| fail(&e))?;
                done += n as u64;
                job.progress(
                    "Back-up maken…",
                    || format!("{} van {} · {}", files::size(done), files::size(total), f.rel.display()),
                    Some(done as f32 / total.max(1) as f32),
                );
                if job.cancelled() {
                    return Err(Problem::user("Gestopt."));
                }
            }
        }
    }
    job.step("Back-up afronden…");
    zip.finish().map_err(|e| fail(&e))?.flush().map_err(|e| fail(&e))?;
    Ok(unreadable)
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

// ---------------------------------------------------------------- restore

pub fn read_manifest(zip_path: &Path) -> Res<Manifest> {
    let f = File::open(zip_path).map_err(|e| Problem::error(format!("{} openen mislukt: {e}", zip_path.display()), e))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Problem::user(format!("Geen geldige back-up (geen zip): {e}")))?;
    let mut m = z.by_name("manifest.json").map_err(|_| Problem::user("Dit is geen back-up van Claude Profiles (manifest.json ontbreekt)."))?;
    let mut text = String::new();
    m.read_to_string(&mut text).map_err(|e| Problem::user(format!("manifest.json onleesbaar: {e}")))?;
    serde_json::from_str(&text).map_err(|e| Problem::user(format!("manifest.json onleesbaar: {e}")))
}

pub struct RestoreReport {
    pub files: usize,
    /// Where the data was before the restore (kept, in case the backup was not what you wanted).
    pub previous_data: Option<PathBuf>,
}

/// Restores from a backup into profile `p`: Claude's data (the current data is kept aside as
/// "<map>.voor-herstel-<datum>") and/or the work folder into `work_target` (files with the same name are
/// overwritten, others stay). Claude is closed for this profile first.
pub fn restore(p: &Profile, zip_path: &Path, restore_data: bool, work_target: Option<&Path>, job: &Job) -> Res<RestoreReport> {
    let data_dir = PathBuf::from(p.full_data_dir());
    let f = File::open(zip_path).map_err(|e| Problem::error(format!("{} openen mislukt: {e}", zip_path.display()), e))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| Problem::user(format!("Geen geldige back-up: {e}")))?;

    // What to extract, and how much.
    let mut wanted: Vec<(usize, PathBuf, u64)> = vec![];
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(|e| Problem::user(format!("Back-up beschadigd: {e}")))?;
        let Some(name) = e.enclosed_name() else { continue }; // never outside the target folder
        let mut comps = name.components();
        let Some(first) = comps.next() else { continue };
        let rest: PathBuf = comps.collect();
        let target = match (first.as_os_str().to_string_lossy().as_ref(), work_target) {
            ("claude-data", _) if restore_data => data_dir.join(&rest),
            ("werkmap", Some(w)) => w.join(&rest),
            _ => continue,
        };
        wanted.push((i, if e.is_dir() { target.join("") } else { target }, if e.is_dir() { u64::MAX } else { e.size() }));
    }
    if restore_data && !wanted.iter().any(|w| w.1.starts_with(&data_dir)) {
        return Err(Problem::user("Deze back-up bevat geen Claude-gegevens."));
    }
    if work_target.is_some() && !wanted.iter().any(|w| !w.1.starts_with(&data_dir)) {
        return Err(Problem::user("Deze back-up bevat geen werkmap."));
    }
    let total: u64 = wanted.iter().filter(|w| w.2 != u64::MAX).map(|w| w.2).sum();
    log::info(format!("Back-up terugzetten in '{}': {} ({}).", p.name, zip_path.display(), files::size(total)));

    job.step("Claude sluiten…");
    actions::close(p);

    let mut previous = None;
    if restore_data && data_dir.exists() {
        let aside = PathBuf::from(format!("{}.voor-herstel-{}", paths::normalize(&data_dir), files::stamp()));
        fs::rename(&data_dir, &aside).map_err(|e| {
            Problem::error(format!("De huidige gegevens opzij zetten mislukt (draait Claude nog?):\n{e}"), e)
        })?;
        log::info(format!("Huidige gegevens opzij gezet: {}", aside.display()));
        previous = Some(aside);
    }
    let undo = |previous: &Option<PathBuf>| {
        if let Some(aside) = previous {
            let _ = fs::remove_dir_all(&data_dir);
            if fs::rename(aside, &data_dir).is_ok() {
                log::info("Terugzetten afgebroken; de vorige gegevens staan weer op hun plek.");
            }
        }
    };

    let mut done: u64 = 0;
    let mut n = 0;
    for (i, target, len) in &wanted {
        if let Err(e) = job.check() {
            undo(&previous);
            return Err(e);
        }
        let step = (|| -> io::Result<()> {
            if *len == u64::MAX {
                return fs::create_dir_all(target);
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut e = z.by_index(*i).map_err(io::Error::other)?;
            // Git marks its object files read-only; overwriting them needs that taken off first.
            if let Ok(m) = fs::metadata(target) {
                let mut perm = m.permissions();
                if perm.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perm.set_readonly(false);
                    let _ = fs::set_permissions(target, perm);
                }
            }
            let mut out = BufWriter::new(File::create(target)?);
            io::copy(&mut e, &mut out)?;
            out.flush()
        })();
        if let Err(e) = step {
            undo(&previous);
            return Err(Problem::error(format!("Terugzetten mislukt bij {}:\n{e}", target.display()), e));
        }
        if *len != u64::MAX {
            done += len;
            n += 1;
        }
        job.progress("Terugzetten…", || format!("{} van {}", files::size(done), files::size(total)), Some(done as f32 / total.max(1) as f32));
    }

    // The virtual machine is not in backups: give the restored data the one Claude already had.
    if let Some(aside) = &previous {
        let vm = aside.join("vm_bundles");
        if vm.is_dir() && !data_dir.join("vm_bundles").exists() {
            let _ = fs::rename(&vm, data_dir.join("vm_bundles"));
        }
    }
    log::info(format!("Back-up teruggezet: {n} bestanden ({}).", files::size(done)));
    Ok(RestoreReport { files: n, previous_data: previous })
}

// ---------------------------------------------------------------- free space

pub struct CleanPlan {
    pub caches: Vec<(PathBuf, u64)>,
    pub cache_bytes: u64,
    /// Build output in the work folder (absolute paths).
    pub build: Vec<(PathBuf, u64)>,
    pub build_bytes: u64,
}

/// Caches in Claude's data (also those of embedded web views, in Partitions) and build output in the work folder.
pub fn plan_cleanup(p: &Profile, work: Option<&Path>, job: &Job) -> Res<CleanPlan> {
    const CACHES: &[&str] = &["cache", "code cache", "gpucache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "grshadercache", "shadercache", "shared dictionary", "crashpad"];
    let data = PathBuf::from(p.full_data_dir());
    let mut caches = vec![];
    let mut stack = vec![(data.clone(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let n = e.file_name().to_string_lossy().to_lowercase();
            if CACHES.contains(&n.as_str()) {
                caches.push((e.path(), files::dir_size(&e.path())));
            } else if depth < 3 && !matches!(n.as_str(), "vm_bundles" | "claude-code" | "claude-code-vm" | "indexeddb" | "local storage") {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    let mut build = vec![];
    if let Some(w) = work.filter(|w| w.is_dir()) {
        job.step("Bouwbestanden zoeken…");
        let s = files::scan(w, true, &|_| false, job, "Bouwbestanden zoeken…")?;
        build = s.build.into_iter().map(|(rel, size)| (w.join(rel), size)).collect();
    }
    build.sort_by(|a, b| b.1.cmp(&a.1));
    Ok(CleanPlan {
        cache_bytes: caches.iter().map(|c| c.1).sum(),
        caches,
        build_bytes: build.iter().map(|b| b.1).sum(),
        build,
    })
}

/// Removes the chosen parts. Returns bytes freed and what could not be removed (in use).
pub fn clean(p: &Profile, plan: &CleanPlan, caches: bool, build: bool, job: &Job) -> Res<(u64, Vec<String>)> {
    if caches {
        job.step("Claude sluiten…");
        actions::close(p);
    }
    let mut list: Vec<&(PathBuf, u64)> = vec![];
    if caches {
        list.extend(&plan.caches);
    }
    if build {
        list.extend(&plan.build);
    }
    let total: u64 = list.iter().map(|x| x.1).sum();
    let (mut freed, mut failed) = (0u64, vec![]);
    for (path, size) in list {
        job.check()?;
        job.progress("Ruimte vrijmaken…", || format!("{} van {} · {}", files::size(freed), files::size(total), path.display()), Some(freed as f32 / total.max(1) as f32));
        match files::remove_tree(path) {
            Ok(()) => freed += size,
            Err(e) => failed.push(e),
        }
    }
    log::info(format!("Ruimte vrijgemaakt voor '{}': {} ({} map(pen) niet gelukt).", p.name, files::size(freed), failed.len()));
    for f in &failed {
        log::warn(format!("Niet verwijderd: {f}"));
    }
    Ok((freed, failed))
}
