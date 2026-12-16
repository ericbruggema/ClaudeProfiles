//! The main window, its dialogs and the tray icon. All state lives on the UI thread (thread-local);
//! slow work (scanning processes, stopping Claude) runs on background threads and reports back
//! through `slint::invoke_from_event_loop`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::actions::{self, Problem, Res, autostart};
use crate::checks::{self, CheckResult, Level};
use crate::claude::{self, Instance};
use crate::store::{self, Config, Profile};
use crate::tray::{self, Tray};
use crate::{CheckLine, Dialog, MainWindow, ProfileRow, log, paths, shell, update};

use crate::REPO_URL;

const UPDATE_INTERVAL_SECS: u32 = 12 * 3600;

/// One card: a saved profile, or a running instance that is not saved yet.
#[derive(Clone)]
struct RowMeta {
    profile: Option<usize>,
    name: String,
    dir: String,
    running: bool,
    checks: Vec<CheckResult>,
}

struct App {
    window: MainWindow,
    model: Rc<VecModel<ProfileRow>>,
    config: Config,
    exe: Option<String>,
    exe_searched: bool,
    rows: Vec<RowMeta>,
    busy: bool,
    refreshing: bool,
    refresh_again: bool,
    last_refresh_error: Option<String>,
    logged_checks: HashMap<String, String>,
    tray: Option<Tray>,
    shown: bool,
    ever_shown: bool,
    status_generation: u64,
    demo: bool,
    /// Newer release on GitHub (None: up to date or not checked yet).
    update: Option<update::Release>,
    /// Version the user said "Later" to: no banner for it until the next start.
    update_dismissed: Option<String>,
    update_logged: Option<String>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Open dialogs (kept alive here), with an id to find them back.
    static DIALOGS: RefCell<Vec<(u64, Dialog)>> = const { RefCell::new(Vec::new()) };
    static NEXT_DIALOG: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn with<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|a| f(a.borrow_mut().as_mut().expect("app not started")))
}

/// Runs `work` on a background thread and `done` with its result on the UI thread.
/// A panic in `work` is logged (by the panic hook) and reported as an error.
fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(Res<T>) + Send + 'static) {
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(AssertUnwindSafe(work))
            .map_err(|_| Problem { message: "Er ging iets onverwachts mis. De details staan in het logboek.".into(), user: false, details: None });
        let _ = slint::invoke_from_event_loop(move || done(r));
    });
}

// ================================================================ start

pub fn run(instance: Option<&'static shell::SingleInstance>, start_hidden: bool, demo: Option<String>) -> i32 {
    let window = match MainWindow::new() {
        Ok(w) => w,
        Err(e) => {
            log::error(format!("Venster maken mislukt: {e}"));
            shell::error_box(&format!("Venster maken mislukt: {e}"));
            return 1;
        }
    };
    if demo.is_none() {
        log::startup(if start_hidden { "systeemvak" } else { "venster" });
        crate::session::start();
        crate::session::test_crash_if_requested();
    }

    let config = if demo.is_some() {
        Config::default()
    } else {
        match store::load() {
            Ok(c) => c,
            Err(e) => {
                log::error(&e);
                shell::error_box(&e);
                return 1;
            }
        }
    };
    let first_run = demo.is_none() && !store::exists();

    let model = Rc::new(VecModel::<ProfileRow>::default());
    window.set_rows(ModelRc::from(model.clone()));
    window.set_autostart(autostart::enabled());
    window.set_errors(log::error_count() as i32);
    connect(&window);

    APP.with(|a| {
        *a.borrow_mut() = Some(App {
            window: window.clone_strong(),
            model,
            config,
            exe: None,
            exe_searched: false,
            rows: vec![],
            busy: false,
            refreshing: false,
            refresh_again: false,
            last_refresh_error: None,
            logged_checks: HashMap::new(),
            tray: None,
            shown: false,
            ever_shown: false,
            status_generation: 0,
            demo: demo.is_some(),
            update: None,
            update_dismissed: None,
            update_logged: None,
        })
    });

    if let Some(mode) = demo {
        demo_rows(&mode);
        show_and_activate();
        let _ = slint::run_event_loop_until_quit();
        return 0;
    }

    // Closing the window hides it; the program keeps running in the tray.
    window.window().on_close_requested(|| {
        with(|a| {
            a.shown = false;
        });
        slint::CloseRequestResponse::HideWindow
    });

    let tray = Tray::create(|cmd| {
        let _ = slint::invoke_from_event_loop(move || tray_command(cmd));
    });
    with(|a| a.tray = tray);

    if let Some(i) = instance {
        i.on_show_request(|| {
            let _ = slint::invoke_from_event_loop(show_and_activate);
        });
    }
    log::on_error(|| {
        let _ = slint::invoke_from_event_loop(|| {
            with(|a| a.window.set_errors(log::error_count() as i32));
            update_tray();
        });
    });

    // Status: every 3 seconds while the window is visible, every 10 seconds in the tray (for its menu).
    let timer = slint::Timer::default();
    let mut tick = 0u32;
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        tick += 1;
        crate::session::heartbeat();
        let shown = with(|a| a.shown);
        if (shown && tick % 3 == 0) || tick % 10 == 0 {
            refresh(false);
        }
        // Updates: shortly after the start, then twice a day.
        if tick % UPDATE_INTERVAL_SECS == 15 {
            check_for_update(false);
        }
    });

    if first_run {
        first_run_prompt();
    } else if !start_hidden {
        show_and_activate();
    }
    refresh(false);

    let r = slint::run_event_loop_until_quit();
    drop(timer);
    if let Err(e) = r {
        log::error(format!("Fout in de gebeurtenislus: {e}"));
        return 1;
    }
    0
}

fn connect(w: &MainWindow) {
    w.on_action(|i| row_action(i as usize));
    w.on_switch(|i| {
        if let Some(p) = profile_of_row(i as usize) {
            open_profile(p, true, false);
        }
    });
    w.on_stop(|i| {
        if let Some(p) = profile_of_row(i as usize) {
            close_profile(p);
        }
    });
    w.on_folder(|i| {
        let dir = with(|a| a.rows.get(i as usize).map(|r| r.dir.clone()));
        if let Some(d) = dir.filter(|d| Path::new(d).is_dir()) {
            if let Err(e) = shell::open(&d) {
                show_problem(Problem::error(format!("Map openen mislukt: {e}"), e));
            }
        }
    });
    w.on_problems(|i| show_row_checks(i as usize));
    w.on_menu(|i, item| {
        let Some(p) = profile_of_row(i as usize) else { return };
        match item.as_str() {
            "rename" => rename(p),
            "shortcut" => shortcut(p),
            "checks" => show_row_checks(i as usize),
            "remove" => remove(p),
            _ => {}
        }
    });
    w.on_add(add);
    w.on_check_all(check_all);
    w.on_refresh(|| {
        refresh(true);
        flash("Bijgewerkt.");
    });
    w.on_toggle_autostart(toggle_autostart);
    w.on_open_log(open_log);
    w.on_info(info);
    w.on_update_now(update_now);
    w.on_update_later(|| {
        with(|a| {
            a.update_dismissed = a.update.as_ref().map(|r| r.version.clone());
            a.window.set_update_version(SharedString::new());
        });
    });
}

fn show_and_activate() {
    let (w, first) = with(|a| {
        a.shown = true;
        let first = !a.ever_shown;
        a.ever_shown = true;
        (a.window.clone_strong(), first)
    });
    let _ = w.show();
    apply_forced_theme(&w);
    if first {
        center_on_screen(w.window());
    }
    bring_to_front(w.window());
    w.set_autostart(autostart::enabled());
    refresh(false);
}

thread_local! {
    /// Demo mode only: light or dark regardless of the Windows setting (for the README screenshots).
    static FORCED_DARK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Makes the title bar match a forced (demo) theme. Normally Windows and Slint both follow the system setting.
fn apply_forced_theme<C: slint::ComponentHandle + 'static>(component: &C) {
    let Some(dark) = FORCED_DARK.with(|f| f.get()) else { return };
    // The native window is created a moment after show(), so retry until it exists.
    let weak = component.as_weak();
    let tries = Rc::new(std::cell::Cell::new(0));
    let timer = Rc::new(slint::Timer::default());
    let t = timer.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        tries.set(tries.get() + 1);
        let done = weak.upgrade().is_none_or(|c| {
            let ok = set_title_bar_theme(c.window(), dark);
            if ok {
                c.window().request_redraw();
            }
            ok
        });
        if done || tries.get() > 40 {
            t.stop();
        }
    });
    std::mem::forget(timer);
}

fn set_title_bar_theme(window: &slint::Window, dark: bool) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // Straight to Windows (DWM): winit's own set_theme undoes a dark title bar again on Windows 11.
    window.with_winit_window(|w| {
        if let Ok(h) = w.window_handle() {
            if let RawWindowHandle::Win32(h) = h.as_raw() {
                shell::set_dark_title_bar(h.hwnd.get(), dark);
            }
        }
    })
    .is_some()
}

/// The first time the window opens, put it in the middle of the screen it is on.
fn center_on_screen(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    window.with_winit_window(|w| {
        let (Some(m), size) = (w.current_monitor(), w.outer_size()) else { return };
        let (mp, ms) = (m.position(), m.size());
        let x = mp.x + (ms.width as i32 - size.width as i32) / 2;
        let y = mp.y + (ms.height as i32 - size.height as i32) / 2;
        w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(x.max(mp.x), y.max(mp.y)));
    });
}

fn bring_to_front(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    window.with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
    });
}

fn tray_command(cmd: tray::Command) {
    match cmd {
        tray::Command::Show => show_and_activate(),
        tray::Command::Switch(i) => {
            let p = with(|a| a.config.profiles.get(i).cloned());
            if let Some(p) = p {
                open_profile(p, true, false);
            }
        }
        tray::Command::ToggleAutostart => toggle_autostart(),
        tray::Command::OpenLog => open_log(),
        tray::Command::Update => {
            show_and_activate();
            update_now();
        }
        tray::Command::Exit => quit(),
    }
}

fn quit() {
    DIALOGS.with(|d| {
        for (_, dlg) in d.borrow_mut().drain(..) {
            let _ = dlg.hide();
        }
    });
    with(|a| {
        let _ = a.window.hide();
        a.tray = None;
    });
    let _ = slint::quit_event_loop();
}

fn first_run_prompt() {
    prompt(
        "Welkom bij Claude Profiles",
        "Eerst sla ik het account op dat Claude nu gebruikt.\nHoe wil je dit account noemen? (bijvoorbeeld je e-mailadres)",
        "Standaard",
        "Opslaan",
        |name| {
            let name = name.unwrap_or_else(|| "Standaard".into()).replace('"', "");
            let name = if name.trim().is_empty() { "Standaard".to_string() } else { name.trim().to_string() };
            let r = with(|a| {
                a.config.profiles.push(Profile { name: name.clone(), is_default: true, data_dir: String::new() });
                store::save(&a.config)
            });
            match r {
                Ok(()) => log::info(format!("Eerste start: standaardaccount opgeslagen als '{name}'.")),
                Err(e) => show_problem(e.into()),
            }
            show_and_activate();
        },
    );
}

// ================================================================ refresh

fn refresh(find_exe: bool) {
    let job = with(|a| {
        if a.demo {
            return None;
        }
        if a.refreshing {
            a.refresh_again = true;
            return None;
        }
        a.refreshing = true;
        let search = find_exe || !a.exe_searched;
        a.exe_searched = true;
        Some((a.config.clone(), search, a.exe.clone()))
    });
    let Some((config, search, known)) = job else { return };

    background(
        move || {
            let running = claude::get_running();
            let mut exe = if search { claude::find_exe(config.claude_exe.as_deref()) } else { known };
            if exe.is_none() {
                exe = running.iter().map(|r| r.exe_path.clone()).find(|p| !p.is_empty());
            }
            let checks: Vec<Vec<CheckResult>> = config.profiles.iter().map(|p| checks::run(p, &config, exe.as_deref())).collect();
            let dirs: Vec<String> = config.profiles.iter().map(Profile::full_data_dir).collect();
            (config, running, exe, checks, dirs)
        },
        |r| {
            let again = with(|a| {
                a.refreshing = false;
                match r {
                    Ok((config, running, exe, checks, dirs)) => {
                        a.last_refresh_error = None;
                        if config.profiles == a.config.profiles {
                            a.apply(running, exe, checks, dirs);
                        } else {
                            a.refresh_again = true; // the list changed meanwhile
                        }
                    }
                    Err(p) => {
                        if a.last_refresh_error.as_deref() != Some(&p.message) {
                            log::error(format!("Status lezen mislukt: {}", p.message));
                        }
                        a.last_refresh_error = Some(p.message);
                    }
                }
                std::mem::take(&mut a.refresh_again)
            });
            update_tray();
            if again {
                refresh(false);
            }
        },
    );
}

impl App {
    fn apply(&mut self, running: Vec<Instance>, exe: Option<String>, checks: Vec<Vec<CheckResult>>, dirs: Vec<String>) {
        if exe != self.exe {
            log::info(format!("Claude.exe: {}", exe.as_deref().unwrap_or("niet gevonden")));
            self.exe = exe;
        }

        let mut rows = vec![];
        for (i, p) in self.config.profiles.iter().enumerate() {
            let dir = dirs[i].clone();
            let is_running = running.iter().any(|r| paths::same(&r.data_dir, &dir));
            log_check_changes(&mut self.logged_checks, &p.name, &checks[i]);
            rows.push(RowMeta { profile: Some(i), name: p.name.clone(), dir, running: is_running, checks: checks[i].clone() });
        }
        let mut seen: Vec<String> = vec![];
        for inst in &running {
            let key = inst.data_dir.to_lowercase();
            if dirs.iter().any(|d| paths::same(d, &inst.data_dir)) || seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let name = Path::new(&inst.data_dir).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            rows.push(RowMeta { profile: None, name, dir: inst.data_dir.clone(), running: true, checks: vec![] });
        }
        self.rows = rows;
        self.show_rows();
    }

    fn show_rows(&self) {
        let new: Vec<ProfileRow> = self.rows.iter().map(row_view).collect();
        let current: Vec<ProfileRow> = slint::Model::iter(&*self.model).collect();
        if new != current {
            self.model.set_vec(new);
        }
    }
}

fn row_view(r: &RowMeta) -> ProfileRow {
    let worst = checks::worst(&r.checks);
    let problems: Vec<&str> = r.checks.iter().filter(|c| c.level != Level::Ok).map(|c| c.message.as_str()).collect();
    ProfileRow {
        name: r.name.clone().into(),
        folder: paths::pretty(&r.dir).into(),
        status: if r.profile.is_none() { "Draait · niet opgeslagen" } else if r.running { "Draait" } else { "Gesloten" }.into(),
        running: r.running,
        saved: r.profile.is_some(),
        problem: worst as i32,
        problem_tip: format!("{}\n\nKlik voor alle controles.", problems.join("\n")).into(),
        folder_exists: Path::new(&r.dir).is_dir(),
    }
}

/// Logs a profile's check problems when they appear or clear, not on every refresh.
fn log_check_changes(logged: &mut HashMap<String, String>, name: &str, results: &[CheckResult]) {
    let problems: Vec<String> = results.iter().filter(|r| r.level != Level::Ok).map(|r| format!("{}: {}", r.level.name(), r.message)).collect();
    let problems = problems.join(" | ");
    let before = logged.insert(name.to_string(), problems.clone());
    let changed = match &before {
        Some(b) => *b != problems,
        None => !problems.is_empty(),
    };
    if !changed {
        return;
    }
    if problems.is_empty() {
        log::info(format!("Controles '{name}': weer in orde."));
    } else if results.iter().any(|r| r.level == Level::Error) {
        log::error(format!("Controles '{name}': {problems}"));
    } else {
        log::warn(format!("Controles '{name}': {problems}"));
    }
}

fn update_tray() {
    APP.with(|a| {
        let mut guard = a.borrow_mut();
        let Some(app) = guard.as_mut() else { return };
        let profiles: Vec<(String, bool)> = app
            .config
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), app.rows.iter().any(|r| r.profile == Some(i) && r.running)))
            .collect();
        let auto = autostart::enabled();
        let newer = app.update.as_ref().map(|r| r.version.clone());
        if let Some(t) = app.tray.as_mut() {
            t.update(&profiles, auto, log::error_count(), newer.as_deref());
        }
    });
}

// ================================================================ status line and busy work

fn flash(message: &str) {
    let generation = with(|a| {
        a.window.set_status(message.into());
        a.status_generation += 1;
        a.status_generation
    });
    slint::Timer::single_shot(Duration::from_secs(5), move || {
        with(|a| {
            if a.status_generation == generation && !a.busy {
                a.window.set_status(SharedString::new());
            }
        })
    });
}

/// Runs slow work (stopping Claude can take seconds) off the UI thread, with a status message.
fn busy<T: Send + 'static>(message: String, work: impl FnOnce() -> Res<T> + Send + 'static, done: impl FnOnce(T) + Send + 'static) {
    let started = with(|a| {
        if a.busy {
            return false;
        }
        a.busy = true;
        a.status_generation += 1;
        a.window.set_busy(true);
        a.window.set_status(message.into());
        true
    });
    if !started {
        return;
    }
    background(work, move |r| {
        with(|a| {
            a.busy = false;
            a.window.set_busy(false);
            a.window.set_status(SharedString::new());
        });
        match r.and_then(|x| x) {
            Ok(v) => done(v),
            Err(p) => show_problem(p),
        }
        refresh(false);
    });
}

// ================================================================ actions

fn profile_of_row(i: usize) -> Option<Profile> {
    with(|a| a.rows.get(i).and_then(|r| r.profile).and_then(|p| a.config.profiles.get(p).cloned()))
}

fn row_action(i: usize) {
    let row = with(|a| a.rows.get(i).cloned());
    let Some(row) = row else { return };
    match row.profile.and_then(|p| with(|a| a.config.profiles.get(p).cloned())) {
        Some(p) => open_profile(p, false, false),
        None => save_running(row),
    }
}

fn open_profile(p: Profile, close_others: bool, skip_checks: bool) {
    if with(|a| a.busy || a.demo) {
        return;
    }
    let (config, known) = with(|a| (a.config.clone(), a.exe.clone()));
    let p2 = p.clone();
    background(
        move || {
            let exe = known.or_else(|| claude::find_exe(config.claude_exe.as_deref()));
            let running = claude::get_running();
            let errors: Vec<String> = match &exe {
                Some(e) => checks::run(&p2, &config, Some(e)).into_iter().filter(|c| c.level == Level::Error).map(|c| c.message).collect(),
                None => vec![],
            };
            (exe, running, errors)
        },
        move |r| {
            let (exe, running, errors) = match r {
                Ok(x) => x,
                Err(e) => return show_problem(e),
            };
            let Some(exe) = exe else {
                return show_problem(Problem::user(format!(
                    "Claude.exe niet gevonden. Is Claude Desktop geïnstalleerd?\n\nJe kunt het pad zelf instellen als \"claudeExe\" in:\n{}",
                    store::file_path().display()
                )));
            };
            with(|a| a.exe = Some(exe.clone()));
            let already = actions::is_running(&p, &running);
            let dir = p.full_data_dir();
            let others = close_others && running.iter().any(|r| !paths::same(&r.data_dir, &dir));

            let go = move || {
                let what = if others {
                    format!("Andere profielen sluiten en '{}' starten…", p.name)
                } else if already {
                    format!("'{}' naar voren halen…", p.name)
                } else {
                    format!("'{}' starten…", p.name)
                };
                let name = p.name.clone();
                busy(what, move || actions::launch(&exe, &p, close_others), move |()| {
                    flash(&if already { format!("'{name}' staat vooraan.") } else { format!("'{name}' gestart.") });
                });
            };

            if !already && !skip_checks && !errors.is_empty() {
                let list: Vec<String> = errors.iter().map(|e| format!("✘ {e}")).collect();
                let name = with(|a| a.config.profiles.iter().find(|x| paths::same(x.full_data_dir(), &dir)).map(|x| x.name.clone()))
                    .unwrap_or_default();
                confirm(
                    "Problemen gevonden",
                    &format!("'{name}' heeft problemen:\n\n{}\n\nToch starten?", list.join("\n")),
                    "Toch starten",
                    "Annuleren",
                    move |yes| {
                        if yes {
                            go();
                        }
                    },
                );
            } else {
                go();
            }
        },
    );
}

fn close_profile(p: Profile) {
    let name = p.name.clone();
    busy(format!("'{name}' sluiten…"), move || Ok(actions::close(&p)), move |was_running| {
        flash(&if was_running { format!("'{name}' gesloten.") } else { format!("'{name}' draaide niet.") });
    });
}

fn add() {
    prompt("Account toevoegen", "Naam voor het nieuwe account (bijvoorbeeld je e-mailadres of 'Werk'):", "", "Toevoegen", |name| {
        let Some(name) = name else { return };
        let r = with(|a| actions::add(&mut a.config, &name).map(|i| a.config.profiles[i].clone()));
        let p = match r {
            Ok(p) => p,
            Err(e) => return show_problem(e),
        };
        refresh(false);
        confirm(
            "Account toevoegen",
            &format!(
                "Profiel '{}' is aangemaakt in {}.\n\nClaude opent dan met een leeg profiel. Log daar in met dit account.\n\nNu openen?",
                p.name,
                paths::pretty(p.full_data_dir())
            ),
            "Nu openen",
            "Later",
            move |yes| {
                if yes {
                    open_profile(p, false, true);
                }
            },
        );
    });
}

fn save_running(row: RowMeta) {
    prompt(
        "Profiel opslaan",
        &format!("Er draait een Claude met de map {}.\nOnder welke naam wil je deze opslaan?", paths::pretty(&row.dir)),
        "",
        "Opslaan",
        move |name| {
            let Some(name) = name else { return };
            match with(|a| actions::save_folder(&mut a.config, &name, &row.dir)) {
                Ok(_) => flash(&format!("'{}' opgeslagen.", name.trim())),
                Err(e) => show_problem(e),
            }
            refresh(false);
        },
    );
}

fn rename(p: Profile) {
    let old = p.name.clone();
    prompt("Hernoemen", "Nieuwe naam:", &old.clone(), "Hernoemen", move |name| {
        let Some(name) = name.filter(|n| n.trim() != old) else { return };
        let r = with(|a| match a.config.find(&old) {
            Some(i) => actions::rename(&mut a.config, i, &name),
            None => Ok(()),
        });
        if let Err(e) = r {
            show_problem(e);
        }
        refresh(false);
    });
}

fn shortcut(p: Profile) {
    let exe = with(|a| a.exe.clone());
    match actions::create_desktop_shortcut(&p, exe.as_deref()) {
        Ok(path) => flash(&format!(
            "Snelkoppeling gemaakt: {}",
            Path::new(&path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(path)
        )),
        Err(e) => show_problem(e),
    }
}

fn remove(p: Profile) {
    let running = claude::get_running();
    if actions::is_running(&p, &running) {
        return show_problem(Problem::user(format!("'{}' draait nog. Sluit het eerst.", p.name)));
    }
    let can_delete = !actions::is_default_folder(&p) && Path::new(&p.full_data_dir()).is_dir();
    let note = if can_delete {
        String::new()
    } else if Path::new(&p.full_data_dir()).is_dir() {
        "Dit is de standaardmap van Claude; die blijft altijd staan.".into()
    } else {
        "De map bestaat niet (meer).".into()
    };
    let spec = DialogSpec {
        title: "Profiel verwijderen".into(),
        message: format!("'{}' uit de lijst verwijderen?", p.name),
        bold: true,
        check: Some((format!("Ook de gegevensmap verwijderen (login, geschiedenis):\n{}", paths::pretty(p.full_data_dir())), can_delete)),
        note,
        ok: "Verwijderen".into(),
        cancel: Some("Annuleren".into()),
        ..Default::default()
    };
    show_dialog(spec, move |r| {
        if !r.ok {
            return;
        }
        let removed = with(|a| match a.config.find(&p.name) {
            Some(i) => actions::remove(&mut a.config, i),
            None => Ok(p.clone()),
        });
        let removed = match removed {
            Ok(x) => x,
            Err(e) => return show_problem(e),
        };
        let name = removed.name.clone();
        if r.checked {
            busy(format!("'{name}' verwijderen…"), move || actions::delete_data(&removed), move |()| flash(&format!("'{name}' verwijderd.")));
        } else {
            flash(&format!("'{name}' verwijderd."));
            refresh(false);
        }
    });
}

fn show_row_checks(i: usize) {
    let row = with(|a| a.rows.get(i).cloned());
    if let Some(r) = row {
        show_checks("Controles", vec![(r.name, r.checks)]);
    }
}

fn check_all() {
    if with(|a| a.demo) {
        return;
    }
    with(|a| a.window.set_status("Controleren…".into()));
    let config = with(|a| a.config.clone());
    background(
        move || {
            let exe = claude::find_exe(config.claude_exe.as_deref());
            config.profiles.iter().map(|p| (p.name.clone(), checks::run(p, &config, exe.as_deref()))).collect::<Vec<_>>()
        },
        |r| {
            with(|a| a.window.set_status(SharedString::new()));
            match r {
                Ok(groups) if groups.is_empty() => info_dialog("Controles", "Er zijn nog geen profielen."),
                Ok(groups) => show_checks("Alle controles", groups),
                Err(e) => show_problem(e),
            }
            refresh(true);
        },
    );
}

fn toggle_autostart() {
    let on = !autostart::enabled();
    if let Err(e) = autostart::set(on) {
        show_problem(Problem::error(format!("Starten met Windows instellen mislukt: {e}"), e));
    }
    with(|a| a.window.set_autostart(autostart::enabled()));
    update_tray();
}

fn open_log() {
    if let Err(e) = log::open() {
        show_problem(Problem::error(format!("Logboek openen mislukt: {e}"), e));
    }
}

fn info() {
    let exe = with(|a| a.exe.clone());
    let spec = DialogSpec {
        title: "Over Claude Profiles".into(),
        message: format!(
            "Claude Profiles {}{}\n\nWerk met meerdere accounts in Claude Desktop.\n\nClaude: {}\nInstellingen: {}\nLogboek: {} (bewaard: {} dagen)\n\n{REPO_URL}",
            env!("CARGO_PKG_VERSION"),
            match with(|a| a.update.as_ref().map(|r| r.version.clone())) {
                Some(v) => format!(" · versie {v} is beschikbaar (knop Bijwerken in het hoofdvenster)"),
                None => String::new(),
            },
            exe.as_deref().map(paths::pretty).unwrap_or_else(|| "niet gevonden".into()),
            paths::pretty(store::file_path()),
            paths::pretty(log::folder()),
            log::KEEP_DAYS
        ),
        note: "★ Vind je Claude Profiles handig? Geef het project een ster op GitHub; zo vinden anderen het ook.".into(),
        ok: "★ Ster geven op GitHub".into(),
        cancel: Some("Sluiten".into()),
        ..Default::default()
    };
    show_dialog(spec, |r| {
        if r.ok {
            let _ = shell::open(REPO_URL);
        }
    });
}

// ================================================================ updates

/// Asks GitHub for a newer version. Quiet when nothing is found or GitHub cannot be reached (offline is normal).
fn check_for_update(manual: bool) {
    background(update::check, move |r| match r.unwrap_or_else(|p| Err(p.message)) {
        Ok(Some(release)) => {
            with(|a| {
                if a.update_logged.as_deref() != Some(&release.version) {
                    log::info(format!("Nieuwe versie {} beschikbaar (deze: {}).", release.version, update::current_version()));
                    a.update_logged = Some(release.version.clone());
                }
                if a.update_dismissed.as_deref() != Some(&release.version) {
                    a.window.set_update_version(release.version.clone().into());
                }
                a.update = Some(release);
            });
            update_tray();
        }
        Ok(None) => {
            with(|a| {
                a.update = None;
                a.window.set_update_version(SharedString::new());
            });
            update_tray();
            if manual {
                flash("Je hebt de nieuwste versie.");
            }
        }
        Err(e) => {
            log::warn(&e);
            if manual {
                show_problem(Problem::user(e));
            }
        }
    });
}

/// Shows what is new, then downloads the setup and closes; `main` runs the setup, which starts us again.
fn update_now() {
    let Some(release) = with(|a| a.update.clone()) else { return };
    let message = format!(
        "Claude Profiles {} → {}\n\n{}\n\nDe update wordt gedownload en geïnstalleerd. Claude Profiles sluit even en start daarna vanzelf opnieuw. Claude zelf blijft gewoon draaien, je profielen en instellingen blijven behouden.",
        update::current_version(),
        release.version,
        release_notes(&release.notes)
    );
    let spec = DialogSpec {
        title: format!("Bijwerken naar {}", release.version),
        message,
        ok: "Bijwerken".into(),
        cancel: Some("Annuleren".into()),
        width: Some(560.0),
        ..Default::default()
    };
    show_dialog(spec, move |r| {
        if !r.ok {
            return;
        }
        log::info(format!("Bijwerken naar {} gevraagd.", release.version));
        let rel = release.clone();
        busy(
            format!("Versie {} downloaden…", release.version),
            move || update::download(&rel).map_err(|e| Problem::error(e.clone(), e)),
            |setup| {
                update::set_pending(setup);
                quit();
            },
        );
    });
}

/// Release notes from GitHub as plain text: without Markdown marks and the "how to install" part.
fn release_notes(md: &str) -> String {
    let lines: Vec<String> = md
        .lines()
        .map(|l| l.replace("**", "").replace('`', ""))
        .filter(|l| !l.trim_start().starts_with("Installeren:"))
        .map(|l| match l.strip_prefix("- ") {
            Some(rest) => format!("•  {rest}"),
            None => l,
        })
        .collect();
    let text = lines.join("\n").trim().to_string();
    if text.is_empty() { "Zie GitHub voor de wijzigingen.".into() } else { text }
}

// ================================================================ dialogs

#[derive(Default)]
struct DialogSpec {
    title: String,
    message: String,
    bold: bool,
    input: Option<String>,
    /// Checkbox text and whether it can be ticked.
    check: Option<(String, bool)>,
    note: String,
    lines: Vec<CheckLine>,
    ok: String,
    cancel: Option<String>,
    width: Option<f32>,
}

struct DialogResult {
    ok: bool,
    input: String,
    checked: bool,
}

fn show_dialog(spec: DialogSpec, on_result: impl FnOnce(DialogResult) + 'static) {
    let d = match Dialog::new() {
        Ok(d) => d,
        Err(e) => {
            log::error(format!("Dialoogvenster maken mislukt: {e}"));
            shell::error_box(&spec.message);
            return;
        }
    };
    d.window().set_size(slint::LogicalSize::new(spec.width.unwrap_or(420.0), 10.0));
    d.set_dialog_width(spec.width.unwrap_or(420.0));
    d.set_heading(spec.title.into());
    d.set_message(spec.message.into());
    d.set_bold_message(spec.bold);
    if let Some(text) = spec.input {
        d.set_has_input(true);
        d.set_input(text.into());
    }
    if let Some((text, enabled)) = spec.check {
        d.set_has_check(true);
        d.set_check_text(text.into());
        d.set_check_enabled(enabled);
    }
    d.set_note(spec.note.into());
    d.set_lines(ModelRc::from(Rc::new(VecModel::from(spec.lines))));
    d.set_ok_text(if spec.ok.is_empty() { "OK".into() } else { spec.ok.into() });
    d.set_cancel_text(spec.cancel.unwrap_or_default().into());

    let id = NEXT_DIALOG.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    let callback: Rc<RefCell<Option<Box<dyn FnOnce(DialogResult)>>>> = Rc::new(RefCell::new(Some(Box::new(on_result))));
    let finish = {
        let weak = d.as_weak();
        let callback = callback.clone();
        move |ok: bool| {
            let Some(d) = weak.upgrade() else { return };
            let result = DialogResult { ok, input: d.get_input().trim().to_string(), checked: d.get_checked() };
            let _ = d.hide();
            // Drop it later: we are inside one of its own callbacks.
            let _ = slint::invoke_from_event_loop(move || DIALOGS.with(|list| list.borrow_mut().retain(|(i, _)| *i != id)));
            if let Some(cb) = callback.borrow_mut().take() {
                cb(result);
            }
        }
    };
    let f = finish.clone();
    d.on_ok(move || f(true));
    let f = finish.clone();
    d.on_cancel(move || f(false));
    let f = finish;
    d.window().on_close_requested(move || {
        f(false);
        slint::CloseRequestResponse::HideWindow
    });

    if let Some(dark) = FORCED_DARK.with(|f| f.get()) {
        d.invoke_set_dark(dark);
    }
    let _ = d.show();
    apply_forced_theme(&d);
    {
        use slint::winit_030::WinitWindowAccessor;
        use slint::winit_030::winit::window::WindowButtons;
        d.window().with_winit_window(|w| {
            w.set_resizable(false);
            w.set_enabled_buttons(WindowButtons::CLOSE);
        });
    }
    center_over_main(&d);
    bring_to_front(d.window());
    DIALOGS.with(|list| list.borrow_mut().push((id, d)));
}

/// Places a dialog in the middle of the main window (or leaves it where Windows put it when that is hidden).
fn center_over_main(d: &Dialog) {
    let main = APP.with(|a| a.borrow().as_ref().filter(|a| a.shown).map(|a| a.window.clone_strong()));
    let Some(main) = main else { return };
    let (mp, ms) = (main.window().position(), main.window().size());
    let ds = d.window().size();
    let x = mp.x + (ms.width as i32 - ds.width as i32) / 2;
    let y = mp.y + (ms.height as i32 - ds.height as i32) / 3;
    d.window().set_position(slint::PhysicalPosition::new(x.max(0), y.max(0)));
}

fn info_dialog(title: &str, message: &str) {
    show_dialog(DialogSpec { title: title.into(), message: message.into(), ..Default::default() }, |_| {});
}

/// Shows a problem and writes it to the log (warning for user problems, error otherwise).
fn show_problem(p: Problem) {
    p.log();
    show_dialog(DialogSpec { title: "Claude Profiles".into(), message: p.message, ..Default::default() }, |_| {});
}

fn confirm(title: &str, message: &str, yes: &str, no: &str, then: impl FnOnce(bool) + 'static) {
    let spec = DialogSpec { title: title.into(), message: message.into(), ok: yes.into(), cancel: Some(no.into()), ..Default::default() };
    show_dialog(spec, move |r| then(r.ok));
}

/// Asks for a line of text; `None` when cancelled.
fn prompt(title: &str, label: &str, initial: &str, ok: &str, then: impl FnOnce(Option<String>) + 'static) {
    let spec = DialogSpec {
        title: title.into(),
        message: label.into(),
        input: Some(initial.into()),
        ok: ok.into(),
        cancel: Some("Annuleren".into()),
        ..Default::default()
    };
    show_dialog(spec, move |r| then(if r.ok && !r.input.is_empty() { Some(r.input) } else { None }));
}

fn show_checks(title: &str, groups: Vec<(String, Vec<CheckResult>)>) {
    let mut lines = vec![];
    for (name, results) in groups {
        lines.push(CheckLine { header: true, level: 0, text: name.into() });
        for r in results {
            lines.push(CheckLine { header: false, level: r.level as i32, text: r.message.into() });
        }
    }
    show_dialog(
        DialogSpec { title: title.into(), lines, ok: "Sluiten".into(), width: Some(560.0), ..Default::default() },
        |_| {},
    );
}

// ================================================================ demo (README screenshots)

/// Fills the window with made-up profiles, so screenshots never show real accounts or folders.
fn demo_rows(mode: &str) {
    let dark = mode.starts_with("dark");
    let ad = paths::app_data();
    let rows = vec![
        RowMeta { profile: Some(0), name: "Werk".into(), dir: paths::normalize(ad.join("Claude")), running: true, checks: vec![] },
        RowMeta { profile: Some(1), name: "Privé".into(), dir: paths::normalize(ad.join("Claude-Prive")), running: false, checks: vec![] },
        RowMeta {
            profile: Some(2),
            name: "Klant A".into(),
            dir: paths::normalize(ad.join("Claude-Klant-A")),
            running: false,
            checks: vec![CheckResult { level: Level::Warn, message: "Nog geen inloggegevens. Log in na het starten.".into() }],
        },
        RowMeta { profile: None, name: "Claude-Test".into(), dir: paths::normalize(ad.join("Claude-Test")), running: true, checks: vec![] },
    ];
    with(|a| {
        a.rows = rows;
        let views: Vec<ProfileRow> = a.rows.iter().map(|r| ProfileRow { folder_exists: true, ..row_view(r) }).collect();
        a.model.set_vec(views);
        a.window.set_status("'Werk' gestart.".into());
        a.window.set_autostart(true);
        a.window.set_errors(0);
        a.window.invoke_set_dark(dark);
        // CLAUDE_PROFILES_DEMO=light,update shows the update notice.
        if mode.contains("update") {
            a.window.set_update_version("3.2.0".into());
        }
    });
    FORCED_DARK.with(|f| f.set(Some(dark)));
}
