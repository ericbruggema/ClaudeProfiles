//! The work folder of a profile: where Claude (Cowork, Claude Code) keeps the projects it makes, e.g.
//! C:\Users\Me\Desktop\Claude-Work. Claude stores it as "coworkUserFilesPath" in the profile's
//! claude_desktop_config.json, and remembers the path in many more places: trusted and pinned folders,
//! session lists, git checkpoints, and Claude Code's history and memory (~/.claude/projects/<path>).
//! Moving the folder therefore also updates those references; a plain move would lose them.

use std::fs;
use std::path::{Path, PathBuf};

use crate::actions::{self, Problem, Res};
use crate::files::{self, Job};
use crate::store::Profile;
use crate::{log, paths};

/// The work folder Claude has set for this profile, if any.
pub fn current(p: &Profile) -> Option<String> {
    let cfg = Path::new(&p.full_data_dir()).join("claude_desktop_config.json");
    let text = fs::read_to_string(cfg).ok()?;
    let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let dir = json["coworkUserFilesPath"]
        .as_str()
        .or_else(|| json["preferences"]["chillingSlothLocation"]["customPath"].as_str())?
        .trim();
    (!dir.is_empty()).then(|| paths::normalize(dir))
}

/// Claude Code's own folder (history, memory): %USERPROFILE%\.claude, or CLAUDE_CONFIG_DIR.
pub fn claude_home() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => dirs::home_dir().unwrap_or_default().join(".claude"),
    }
}

/// Claude Code's settings file with per-folder settings (trust, allowed tools).
fn claude_code_json() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join(".claude.json"),
        _ => dirs::home_dir().unwrap_or_default().join(".claude.json"),
    }
}

/// Where the folder ends up: the chosen folder itself when it is empty or new (N:\claude\work), otherwise a
/// subfolder with the same name (N:\claude\Claude-Work).
pub fn target_for(src: &Path, chosen: &Path) -> Res<PathBuf> {
    let empty = fs::read_dir(chosen).map(|mut rd| rd.next().is_none()).unwrap_or(true);
    let target = if empty { chosen.to_path_buf() } else { chosen.join(src.file_name().unwrap_or_default()) };
    let (s, t) = (paths::normalize(src), paths::normalize(&target));
    if paths::same(&s, &t) {
        return Err(Problem::user("Dat is dezelfde map."));
    }
    if paths::is_under(&t, &s) {
        return Err(Problem::user("De nieuwe plek ligt in de werkmap zelf. Kies een map daarbuiten."));
    }
    if paths::is_under(&s, &t) {
        return Err(Problem::user("De werkmap ligt al in die map. Kies een andere plek."));
    }
    if target.exists() && fs::read_dir(&target).is_ok_and(|mut rd| rd.next().is_some()) {
        return Err(Problem::user(format!("{} bestaat al en is niet leeg. Kies een andere plek.", t)));
    }
    Ok(PathBuf::from(t))
}

#[derive(Default)]
pub struct MoveReport {
    pub files: usize,
    pub bytes: u64,
    pub build_skipped: u64,
    pub settings_changed: usize,
    pub history_moved: usize,
    pub worktrees: Vec<String>,
    pub links_skipped: usize,
    pub backup_of_settings: PathBuf,
    pub old_removed: Option<Result<(), String>>,
}

/// Moves the work folder: copy, verify, update Claude's references, and only then remove the old folder.
/// Until the references are updated nothing has changed for Claude; on an error or Stop the copy is removed.
pub fn move_folder(p: &Profile, src: &Path, dst: &Path, skip_build: bool, remove_old: bool, job: &Job) -> Res<MoveReport> {
    let (src_s, dst_s) = (paths::normalize(src), paths::normalize(dst));
    log::info(format!("Werkmap verplaatsen voor '{}': {src_s} -> {dst_s} (bouwbestanden {}).", p.name, if skip_build { "overgeslagen" } else { "mee" }));

    job.step("Claude sluiten…");
    actions::close(p);

    job.step("Bestanden tellen…");
    let s = files::scan(src, skip_build, &|_| false, job, "Bestanden tellen…")?;
    if let Some(free) = files::free_space(dst) {
        if free < s.bytes + s.bytes / 50 {
            return Err(Problem::user(format!("Niet genoeg ruimte: nodig {}, vrij {}.", files::size(s.bytes), files::size(free))));
        }
    }

    let created = !dst.exists();
    let undo_copy = |why: &str| {
        log::warn(format!("Werkmap verplaatsen afgebroken ({why}); kopie wordt verwijderd."));
        if created {
            let _ = files::remove_tree(dst);
        } else if let Ok(rd) = fs::read_dir(dst) {
            for e in rd.flatten() {
                let _ = if e.path().is_dir() { fs::remove_dir_all(e.path()) } else { fs::remove_file(e.path()) };
            }
        }
    };
    if let Err(e) = files::copy_tree(src, dst, &s, job).and_then(|()| files::verify_copy(dst, &s, job)) {
        undo_copy(&e.message);
        return Err(e);
    }
    if job.cancelled() {
        undo_copy("gestopt");
        return Err(Problem::user("Gestopt."));
    }

    // From here on the copy is complete and checked; Stop is no longer honoured (half-updated settings are worse).
    let mut r = MoveReport {
        files: s.files.len(),
        bytes: s.bytes,
        build_skipped: if skip_build { s.build_bytes } else { 0 },
        links_skipped: s.links.len(),
        backup_of_settings: crate::paths::own_dir().join("backups").join(format!("werkmap-{}", files::stamp())),
        ..Default::default()
    };
    job.step("Verwijzingen in Claude bijwerken…");
    r.settings_changed = update_references(p, &src_s, &dst_s, &r.backup_of_settings);
    job.step("Geschiedenis en geheugen van Claude Code verplaatsen…");
    r.history_moved = move_history(&src_s, &dst_s);
    job.step("Git-worktrees herstellen…");
    r.worktrees = repair_worktrees(&src_s, &dst_s);

    if remove_old {
        job.step("Oude map verwijderen…");
        let res = files::remove_tree(src);
        match &res {
            Ok(()) => log::info(format!("Oude werkmap verwijderd: {src_s}")),
            Err(e) => log::warn(format!("Oude werkmap niet helemaal verwijderd: {e}")),
        }
        r.old_removed = Some(res);
    }
    log::info(format!(
        "Werkmap verplaatst: {} bestanden ({}), {} instellingenbestand(en) bijgewerkt, {} geschiedenismap(pen) verplaatst.",
        r.files,
        files::size(r.bytes),
        r.settings_changed,
        r.history_moved
    ));
    Ok(r)
}

// ---------------------------------------------------------------- references in Claude's files

/// Folders in a profile's data that never hold path settings (browser caches and storage, downloads).
const NOT_SETTINGS: &[&str] = &[
    "cache", "code cache", "gpucache", "dawncache", "dawngraphitecache", "dawnwebgpucache", "grshadercache", "shadercache",
    "shared dictionary", "local storage", "session storage", "indexeddb", "network", "webstorage", "blob_storage",
    "service worker", "vm_bundles", "claude-code", "claude-code-vm", "logs", "crashpad", "file system", "extension state",
    "partitions", "dictionaries", "local extension settings", "sentry",
];

/// Text files in the profile data that may contain the path: JSON settings, session lists, git checkpoint config.
fn settings_files(data_dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut stack = vec![data_dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_lowercase();
            if ft.is_dir() {
                if !NOT_SETTINGS.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if ft.is_file() {
                let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                let small = e.metadata().is_ok_and(|m| m.len() < 20 * 1024 * 1024);
                if small && matches!(ext.as_str(), "json" | "jsonl" | "" | "txt") {
                    out.push(path);
                }
            }
        }
    }
    out
}

/// Replaces the old path by the new one in Claude's settings files; returns how many files changed.
/// Each changed file is saved first under `backup` (with its place in the data folder), so it can be undone.
fn update_references(p: &Profile, old: &str, new: &str, backup: &Path) -> usize {
    let data_dir = PathBuf::from(p.full_data_dir());
    let mut targets: Vec<(PathBuf, PathBuf)> = settings_files(&data_dir)
        .into_iter()
        .map(|f| {
            let rel = f.strip_prefix(&data_dir).unwrap_or(&f).to_path_buf();
            (f, PathBuf::from("claude-data").join(rel))
        })
        .collect();
    let cc = claude_code_json();
    if cc.is_file() {
        targets.push((cc, PathBuf::from(".claude.json")));
    }

    let mut changed = 0;
    for (file, rel) in targets {
        let Ok(text) = fs::read_to_string(&file) else { continue }; // not text: skip
        let Some(updated) = replace_path(&text, old, new) else { continue };
        let saved = backup.join(&rel);
        if let Some(parent) = saved.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::copy(&file, &saved) {
            log::warn(format!("Reservekopie van {} mislukt, niet bijgewerkt: {e}", file.display()));
            continue;
        }
        let tmp = file.with_extension("cp-tmp");
        match fs::write(&tmp, &updated).and_then(|()| fs::rename(&tmp, &file)) {
            Ok(()) => {
                changed += 1;
                log::info(format!("Verwijzingen bijgewerkt: {}", paths::pretty(&file)));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                log::warn(format!("Bijwerken van {} mislukt: {e}", file.display()));
            }
        }
    }
    changed
}

/// Replaces `old` (and anything below it) by `new` in text, in the three ways paths are written:
/// plain (C:\a\b), JSON/git-escaped (C:\\a\\b) and with forward slashes (C:/a/b). Case-insensitive, like
/// Windows; a longer folder name that only starts the same (C:\a\b-old) is left alone. None: nothing found.
pub fn replace_path(text: &str, old: &str, new: &str) -> Option<String> {
    let forms = [
        (old.replace('\\', "\\\\"), new.replace('\\', "\\\\")),
        (old.to_string(), new.to_string()),
        (old.replace('\\', "/"), new.replace('\\', "/")),
    ];
    let mut out = text.to_string();
    let mut any = false;
    for (o, n) in forms {
        if let Some(r) = replace_one(&out, &o, &n) {
            out = r;
            any = true;
        }
    }
    any.then_some(out)
}

fn replace_one(text: &str, old: &str, new: &str) -> Option<String> {
    let (hay, needle) = (text.to_ascii_lowercase(), old.to_ascii_lowercase());
    let bytes = text.as_bytes();
    let continues_name = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'@');
    let mut out = String::with_capacity(text.len());
    let (mut pos, mut last, mut any) = (0, 0, false);
    while let Some(i) = hay[pos..].find(&needle) {
        let start = pos + i;
        let end = start + needle.len();
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after_ok = match bytes.get(end) {
            None => true,
            Some(b'.') => !bytes.get(end + 1).is_some_and(|c| c.is_ascii_alphanumeric()),
            Some(&c) => !continues_name(c),
        };
        if before_ok && after_ok {
            out.push_str(&text[last..start]);
            out.push_str(new);
            last = end;
            any = true;
        }
        pos = end;
    }
    if !any {
        return None;
    }
    out.push_str(&text[last..]);
    Some(out)
}

// ---------------------------------------------------------------- Claude Code history and memory

/// The folder name Claude Code uses for a project path: every character other than a letter or digit becomes '-'.
pub fn encode(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The working folder a history folder belongs to, read from its conversation files.
fn history_cwd(dir: &Path) -> Option<String> {
    use std::io::{BufRead, BufReader};
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jsonl")).take(5) {
        let Ok(f) = fs::File::open(e.path()) else { continue };
        for line in BufReader::new(f).lines().take(50).map_while(Result::ok) {
            if !line.contains("\"cwd\"") {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim_start_matches('\u{feff}')) {
                if let Some(cwd) = v["cwd"].as_str() {
                    return Some(paths::normalize(cwd));
                }
            }
        }
    }
    None
}

/// Renames ~/.claude/projects/<old path> (and those of folders below it) to the new path, so history,
/// "resume" and memory keep working. Returns how many were moved.
fn move_history(old: &str, new: &str) -> usize {
    let projects = claude_home().join("projects");
    let Ok(rd) = fs::read_dir(&projects) else { return 0 };
    let prefix = encode(old);
    let mut moved = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !(name == prefix || name.starts_with(&format!("{prefix}-"))) {
            continue;
        }
        // Which real folder is this? The encoding loses information, so check with the recorded working folder.
        let rel = match history_cwd(&e.path()) {
            Some(cwd) if paths::same(&cwd, old) => String::new(),
            Some(cwd) if paths::is_under(&cwd, old) => cwd[old.len()..].to_string(),
            Some(_) => continue, // another folder that only encodes the same way
            None if name == prefix => String::new(),
            None => {
                log::warn(format!("Geschiedenismap {name} niet verplaatst: niet vast te stellen bij welke map hij hoort."));
                continue;
            }
        };
        let target = projects.join(encode(&format!("{new}{rel}")));
        let result = if target.exists() { merge_dir(&e.path(), &target) } else { fs::rename(e.path(), &target) };
        match result {
            Ok(()) => {
                moved += 1;
                log::info(format!("Claude Code-geschiedenis verplaatst: {name} -> {}", target.file_name().unwrap_or_default().to_string_lossy()));
            }
            Err(err) => log::warn(format!("Geschiedenismap {name} verplaatsen mislukt: {err}")),
        }
    }
    moved
}

/// Moves the contents of `from` into the existing `to` (existing names are kept), then removes `from`.
fn merge_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    for e in fs::read_dir(from)?.flatten() {
        let t = to.join(e.file_name());
        if t.exists() {
            if e.path().is_dir() {
                merge_dir(&e.path(), &t)?;
            }
            continue;
        }
        fs::rename(e.path(), t)?;
    }
    let _ = fs::remove_dir_all(from);
    Ok(())
}

// ---------------------------------------------------------------- git worktrees

/// Repositories with worktrees store absolute paths in both directions; `git worktree repair` fixes them
/// after a move. Returns a line per repository.
fn repair_worktrees(old: &str, new: &str) -> Vec<String> {
    let mut out = vec![];
    for repo in repos_with_worktrees(Path::new(new), 3) {
        let mut wts = vec![];
        if let Ok(rd) = fs::read_dir(repo.join(".git").join("worktrees")) {
            for e in rd.flatten() {
                let Ok(gitdir) = fs::read_to_string(e.path().join("gitdir")) else { continue };
                let p = paths::normalize(gitdir.trim().replace('/', "\\"));
                let moved = match replace_path(&p, old, new) {
                    Some(m) => m,
                    None => p,
                };
                // gitdir points at the worktree's ".git" file; repair wants the worktree folder.
                let wt = Path::new(&moved).parent().map(Path::to_path_buf).unwrap_or_default();
                if wt.is_dir() {
                    wts.push(wt);
                }
            }
        }
        if wts.is_empty() {
            continue;
        }
        let name = repo.file_name().unwrap_or_default().to_string_lossy().to_string();
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(&repo).args(["worktree", "repair"]).args(&wts);
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let line = match cmd.output() {
            Ok(o) if o.status.success() => format!("{name}: {} worktree(s) hersteld", wts.len()),
            Ok(o) => format!("{name}: git worktree repair gaf een fout: {}", String::from_utf8_lossy(&o.stderr).trim()),
            Err(_) => format!("{name}: git niet gevonden; voer zelf 'git worktree repair' uit in deze map"),
        };
        log::info(format!("Worktrees: {line}"));
        out.push(line);
    }
    out
}

fn repos_with_worktrees(dir: &Path, depth: u32) -> Vec<PathBuf> {
    let mut out = vec![];
    if dir.join(".git").join("worktrees").is_dir() {
        out.push(dir.to_path_buf());
    }
    if depth == 0 {
        return out;
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if e.file_type().is_ok_and(|t| t.is_dir()) && n != ".git" && n != "node_modules" && n != "target" {
                out.extend(repos_with_worktrees(&e.path(), depth - 1));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_all_forms_and_respects_name_boundaries() {
        let old = r"C:\Users\Me\Desktop\Claude-Work";
        let new = r"N:\claude\work";
        let text = r#"{"a":"C:\\Users\\Me\\Desktop\\Claude-Work","b":"c:\\users\\me\\desktop\\claude-work\\proj","c":"C:/Users/Me/Desktop/Claude-Work/x","d":"C:\\Users\\Me\\Desktop\\Claude-Work-old","e":"C:\\Users\\Me\\Desktop\\Claude"}"#;
        let r = replace_path(text, old, new).unwrap();
        assert_eq!(
            r,
            r#"{"a":"N:\\claude\\work","b":"N:\\claude\\work\\proj","c":"N:/claude/work/x","d":"C:\\Users\\Me\\Desktop\\Claude-Work-old","e":"C:\\Users\\Me\\Desktop\\Claude"}"#
        );
        assert_eq!(replace_path(r"C:\Users\Me\Desktop\Claude-Work\a.git", old, new).unwrap(), r"N:\claude\work\a.git");
        assert_eq!(replace_path("in C:\\Users\\Me\\Desktop\\Claude-Work.", old, new).unwrap(), "in N:\\claude\\work.");
        assert!(replace_path(r"C:\Users\Me\Desktop\Claude-Work.nl", old, new).is_none());
        assert!(replace_path("nothing here", old, new).is_none());
    }

    #[test]
    fn encodes_like_claude_code() {
        assert_eq!(encode(r"C:\Users\Me\Desktop\Claude-jan@voorbeeld.nl"), "C--Users-Me-Desktop-Claude-jan-voorbeeld-nl");
    }
}
