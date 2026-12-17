//! Claude Profiles: work with several accounts in Claude Desktop on Windows.
//! Without arguments the window opens; with arguments it runs a command (see cli.rs).

#![windows_subsystem = "windows"]

mod actions;
mod backup;
mod checks;
mod claude;
mod cli;
mod files;
mod log;
mod paths;
mod session;
mod shell;
mod store;
mod tray;
mod ui;
mod update;
mod workspace;

pub const REPO_URL: &str = "https://github.com/ericbruggema/ClaudeProfiles";

slint::include_modules!();

fn main() {
    log::install_panic_hook();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let start_hidden = args.iter().any(|a| a.eq_ignore_ascii_case("--tray"));
    let rest: Vec<String> = args.into_iter().filter(|a| !a.eq_ignore_ascii_case("--tray")).collect();
    if !rest.is_empty() {
        std::process::exit(cli::run(&rest));
    }

    // CLAUDE_PROFILES_DEMO=light|dark shows made-up profiles (for screenshots) without touching real data.
    let demo = std::env::var("CLAUDE_PROFILES_DEMO").ok();
    if demo.is_some() {
        log::disable();
    }

    // One window at a time: a second start just brings the first one to the front.
    let instance = if demo.is_some() {
        None
    } else {
        match shell::SingleInstance::acquire() {
            Some(i) => Some(&*Box::leak(Box::new(i))),
            None => return,
        }
    };

    let code = ui::run(instance, start_hidden, demo);
    match update::take_pending() {
        Some(setup) => {
            session::end("voor een update");
            // The setup refuses to run while this program holds its lock (AppMutex), so let go of it first.
            if let Some(i) = instance {
                i.release();
            }
            if let Err(e) = update::run_setup(&setup) {
                log::error(&e);
                shell::error_box(&e);
            }
        }
        None => session::end(if code == 0 { "via Afsluiten" } else { "na een fout" }),
    }
    std::process::exit(code);
}
