//! Command line, used by desktop shortcuts and scripts. No main window opens.
//! Output goes to the console it was started from; without a console, problems appear in a dialog.

use crate::actions::{self, Problem, Res};
use crate::checks::{self, CheckResult, Level};
use crate::store::{self, Config, Profile};
use crate::files::{self, Job};
use crate::{backup, claude, log, paths, shell, workspace};
use std::path::{Path, PathBuf};

struct Out {
    console: bool,
}

impl Out {
    fn line(&self, s: impl AsRef<str>) {
        if self.console {
            println!("{}", s.as_ref());
        }
    }
}

pub fn run(args: &[String]) -> i32 {
    let out = Out { console: shell::attach_console() };
    if out.console {
        println!();
    }
    log::startup(&format!("opdracht: {}", args.join(" ")));

    match run_inner(args, &out) {
        Ok(code) => code,
        Err(p) => {
            p.log();
            if out.console {
                eprintln!("{}", p.message);
            } else {
                shell::error_box(&p.message);
            }
            1
        }
    }
}

fn run_inner(a: &[String], out: &Out) -> Res<i32> {
    let mut config = store::load()?;
    if !store::exists() {
        config.profiles.push(Profile { name: "Standaard".into(), is_default: true, data_dir: String::new() });
        store::save(&config)?;
    }

    let cmd = a[0].to_lowercase();
    let name = a.iter().skip(1).find(|x| !x.starts_with("--")).cloned();
    let has = |flag: &str| a.iter().any(|x| x.eq_ignore_ascii_case(flag));
    let force = has("--force");
    // Positional arguments after the command (flags and the value after --from left out).
    let positional: Vec<String> = {
        let mut v = vec![];
        let mut skip = false;
        for x in a.iter().skip(1) {
            if skip {
                skip = false;
            } else if x.eq_ignore_ascii_case("--from") {
                skip = true;
            } else if !x.starts_with("--") {
                v.push(x.clone());
            }
        }
        v
    };
    let from = a.iter().position(|x| x.eq_ignore_ascii_case("--from")).and_then(|i| a.get(i + 1)).cloned();
    let need = |config: &Config| -> Res<usize> {
        let n = name.as_deref().ok_or_else(|| Problem::user("Geef een profielnaam op."))?;
        config.find(n).ok_or_else(|| {
            let names: Vec<&str> = config.profiles.iter().map(|p| p.name.as_str()).collect();
            Problem::user(format!("Geen profiel met de naam '{n}'. Bestaande profielen: {}", names.join(", ")))
        })
    };

    match cmd.as_str() {
        "list" => {
            list(&config, out);
            Ok(0)
        }
        "check" => Ok(if check_all(&config, out) { 0 } else { 2 }),
        "open" => open(&config, need(&config)?, false, force, out),
        "switch" => open(&config, need(&config)?, true, force, out),
        "close" => {
            let p = &config.profiles[need(&config)?];
            out.line(if actions::close(p) { format!("'{}' gesloten.", p.name) } else { format!("'{}' draaide niet.", p.name) });
            Ok(0)
        }
        "add" => {
            let n = name.clone().ok_or_else(|| Problem::user("Geef een naam op."))?;
            let i = actions::add(&mut config, &n)?;
            let p = &config.profiles[i];
            out.line(format!("'{}' toegevoegd: {}. Log in als Claude ermee opent.", p.name, paths::pretty(p.full_data_dir())));
            Ok(0)
        }
        "save" => {
            let i = actions::save_folder(&mut config, name.as_deref().unwrap_or("Standaard"), &claude::default_data_dir())?;
            out.line(format!("Huidig account opgeslagen als '{}'.", config.profiles[i].name));
            Ok(0)
        }
        "remove" => {
            let i = need(&config)?;
            let p = actions::remove(&mut config, i)?;
            if has("--delete-data") {
                actions::delete_data(&p)?;
            }
            out.line(format!("'{}' verwijderd.", p.name));
            Ok(0)
        }
        "workdir" => {
            let p = &config.profiles[need(&config)?];
            match workspace::current(p) {
                Some(w) => {
                    let job = cli_job(out);
                    let s = files::scan(Path::new(&w), true, &|_| false, &job, "Tellen…")?;
                    out.line(format!(
                        "Werkmap van '{}': {w}\n  {} zonder bouwbestanden, plus {} bouwbestanden ({} mappen)",
                        p.name,
                        files::size(s.bytes),
                        files::size(s.build_bytes),
                        s.build.len()
                    ));
                }
                None => out.line(format!("Voor '{}' is in Claude geen werkmap ingesteld.", p.name)),
            }
            Ok(0)
        }
        "move-workdir" => {
            let p = config.profiles[need(&config)?].clone();
            let src = from.clone().or_else(|| workspace::current(&p)).ok_or_else(|| {
                Problem::user(format!("Voor '{}' is geen werkmap ingesteld. Geef de huidige map op met --from <map>.", p.name))
            })?;
            let chosen = positional.get(1).ok_or_else(|| Problem::user("Geef de nieuwe plek op."))?;
            let dst = workspace::target_for(Path::new(&src), Path::new(chosen))?;
            out.line(format!("Van:  {src}\nNaar: {}", dst.display()));
            out.line(OWN_RISK);
            if files::is_network(&dst) {
                out.line("Let op: dit is een netwerkmap. Bouwen en git zijn daar trager, en zonder verbinding kan Claude niet bij je projecten.");
            }
            if !has("--yes") {
                out.line("Voeg --yes toe om te verplaatsen.");
                return Ok(3);
            }
            let job = cli_job(out);
            let r = workspace::move_folder(&p, Path::new(&src), &dst, !has("--with-build-output"), !has("--keep-old"), &job)?;
            out.line(format!(
                "\rVerplaatst: {} bestanden, {}. {} bouwbestanden niet meegenomen. {} instellingenbestand(en) bijgewerkt, {} geschiedenismap(pen) verplaatst.",
                files::count(r.files),
                files::size(r.bytes),
                files::size(r.build_skipped),
                r.settings_changed,
                r.history_moved
            ));
            for w in &r.worktrees {
                out.line(format!("  {w}"));
            }
            if let Some(Err(e)) = &r.old_removed {
                out.line(format!("Oude map niet helemaal verwijderd: {e}"));
            }
            out.line(format!("Reservekopie van de oude instellingen: {}", r.backup_of_settings.display()));
            Ok(0)
        }
        "backup" => {
            let p = config.profiles[need(&config)?].clone();
            let folder = positional.get(1).ok_or_else(|| Problem::user("Geef de map voor de back-up op."))?;
            let work = workspace::current(&p).map(PathBuf::from);
            let job = cli_job(out);
            let r = backup::create(&p, work.as_deref(), Path::new(folder), !has("--workdir-only"), !has("--data-only"), !has("--with-build-output"), &job)?;
            out.line(format!("\rBack-up: {} ({} bestanden, {} → {}).", r.zip.display(), files::count(r.files), files::size(r.bytes), files::size(r.zip_bytes)));
            for u in &r.unreadable {
                out.line(format!("  niet te lezen: {u}"));
            }
            Ok(if r.unreadable.is_empty() { 0 } else { 2 })
        }
        "restore" => {
            let p = config.profiles[need(&config)?].clone();
            let zip = positional.get(1).ok_or_else(|| Problem::user("Geef het zip-bestand op."))?;
            let m = backup::read_manifest(Path::new(zip))?;
            out.line(format!("Back-up van '{}', gemaakt {} (gegevens: {}, werkmap: {}).", m.profile, m.created, m.has_data, m.has_work));
            out.line(OWN_RISK);
            let data = m.has_data && !has("--workdir-only");
            let work: Option<PathBuf> = if m.has_work && !has("--data-only") {
                Some(PathBuf::from(from.clone().or_else(|| workspace::current(&p)).ok_or_else(|| Problem::user("Dit profiel heeft geen werkmap. Geef met --from de map op waar de werkmap heen moet."))?))
            } else {
                None
            };
            if !has("--yes") {
                out.line("Voeg --yes toe om terug te zetten.");
                return Ok(3);
            }
            let job = cli_job(out);
            let r = backup::restore(&p, Path::new(zip), data, work.as_deref(), &job)?;
            out.line(format!("\rTeruggezet: {} bestanden.", files::count(r.files)));
            if let Some(prev) = r.previous_data {
                out.line(format!("De vorige gegevens staan nog in {}", prev.display()));
            }
            Ok(0)
        }
        "cleanup" => {
            let p = config.profiles[need(&config)?].clone();
            let work = workspace::current(&p).map(PathBuf::from);
            let job = cli_job(out);
            let plan = backup::plan_cleanup(&p, work.as_deref(), &job)?;
            out.line(format!("\rCaches: {}. Bouwbestanden in de werkmap: {} ({} mappen).", files::size(plan.cache_bytes), files::size(plan.build_bytes), plan.build.len()));
            out.line(OWN_RISK);
            if !has("--yes") {
                out.line("Voeg --yes toe om de caches te verwijderen (en --build-output voor de bouwbestanden).");
                return Ok(3);
            }
            let (freed, failed) = backup::clean(&p, &plan, true, has("--build-output"), &job)?;
            out.line(format!("\rVrijgemaakt: {}.", files::size(freed)));
            for f in &failed {
                out.line(format!("  niet verwijderd: {f}"));
            }
            Ok(0)
        }
        "log" => {
            out.line(log::today_file().display().to_string());
            log::open().map_err(|e| Problem::error(format!("Logboek openen mislukt: {e}"), e))?;
            Ok(0)
        }
        "--version" | "version" => {
            out.line(format!("Claude Profiles {}", env!("CARGO_PKG_VERSION")));
            Ok(0)
        }
        _ => {
            usage(out);
            Ok(1)
        }
    }
}

fn open(config: &Config, index: usize, close_others: bool, force: bool, out: &Out) -> Res<i32> {
    let p = &config.profiles[index];
    let exe = claude::find_exe(config.claude_exe.as_deref()).ok_or_else(|| {
        Problem::user(format!("Claude.exe niet gevonden. Stel \"claudeExe\" in, in {}", store::file_path().display()))
    })?;
    let results = checks::run(p, config, Some(&exe));
    if out.console {
        print(&results, out);
    }

    let errors: Vec<&CheckResult> = results.iter().filter(|r| r.level == Level::Error).collect();
    if !errors.is_empty() && !force {
        if out.console {
            eprintln!("Problemen gevonden. Gebruik --force om toch te starten.");
            return Ok(2);
        }
        let list: Vec<String> = errors.iter().map(|e| format!("✘ {}", e.message)).collect();
        if !shell::confirm_box("Problemen gevonden", &format!("'{}' heeft problemen:\n\n{}\n\nToch starten?", p.name, list.join("\n"))) {
            return Ok(2);
        }
    }

    actions::launch(&exe, p, close_others)?;
    out.line(format!("'{}' gestart.", p.name));
    Ok(0)
}

fn list(config: &Config, out: &Out) {
    let running = claude::get_running();
    for p in &config.profiles {
        let state = if actions::is_running(p, &running) { "● draait  " } else { "○ gesloten" };
        out.line(format!("{state}  {:<24} {}", p.name, paths::pretty(p.full_data_dir())));
    }
    for r in running.iter().filter(|r| config.find_by_dir(&r.data_dir).is_none()) {
        out.line(format!("● draait    {:<24} {}", "(niet opgeslagen)", paths::pretty(&r.data_dir)));
    }
}

fn check_all(config: &Config, out: &Out) -> bool {
    let exe = claude::find_exe(config.claude_exe.as_deref());
    let mut ok = true;
    let mut text = String::new();
    for p in &config.profiles {
        let results = checks::run(p, config, exe.as_deref());
        out.line(format!("[{}]", p.name));
        print(&results, out);
        text.push_str(&format!("{}\n", p.name));
        for r in &results {
            text.push_str(&format!("  {} {}\n", r.level.glyph(), r.message));
        }
        text.push('\n');
        ok &= checks::worst(&results) != Level::Error;
    }
    if !out.console {
        shell::info_box("Alle controles", &text);
    }
    ok
}

const OWN_RISK: &str = "Op eigen risico: maak eerst zelf een back-up van je projecten en Claude-gegevens en controleer die.";

/// Progress on one console line.
fn cli_job(out: &Out) -> Job {
    let console = out.console;
    Job::new(Default::default(), move |s| {
        if console {
            use std::io::Write;
            let line = if s.detail.is_empty() { s.text } else { format!("{} {}", s.text, s.detail) };
            let line: String = line.chars().take(110).collect();
            print!("\r{line:<110}");
            let _ = std::io::stdout().flush();
        }
    })
}

fn print(results: &[CheckResult], out: &Out) {
    for r in results {
        out.line(format!("  {} {}", r.level.glyph(), r.message));
    }
}

fn usage(out: &Out) {
    const TEXT: &str = "Zonder argumenten opent het venster. Opdrachten:
  ClaudeProfiles open   <naam> [--force]   profiel starten of naar voren halen
  ClaudeProfiles switch <naam> [--force]   andere profielen sluiten, dan dit openen
  ClaudeProfiles close  <naam>
  ClaudeProfiles list
  ClaudeProfiles check
  ClaudeProfiles add    <naam>             nieuw leeg profiel (inloggen bij eerste start)
  ClaudeProfiles save   <naam>             huidig standaardaccount opslaan
  ClaudeProfiles remove <naam> [--delete-data]
  ClaudeProfiles log                       logboek openen (fouten en acties)
  ClaudeProfiles workdir <naam>            werkmap van het profiel tonen, met grootte
  ClaudeProfiles move-workdir <naam> <nieuwe plek> [--from <map>] [--with-build-output] [--keep-old] --yes
  ClaudeProfiles backup  <naam> <map> [--data-only | --workdir-only] [--with-build-output]
  ClaudeProfiles restore <naam> <zip> [--data-only | --workdir-only] [--from <werkmap>] --yes
  ClaudeProfiles cleanup <naam> [--build-output] --yes   caches (en bouwbestanden) verwijderen
  ClaudeProfiles --version
  ClaudeProfiles --tray                    verborgen starten in het systeemvak";
    if out.console {
        println!("{TEXT}");
    } else {
        shell::info_box("Claude Profiles", TEXT);
    }
}
