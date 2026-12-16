//! Icon in the notification area: left-click shows the window, right-click to switch profiles.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::log;

pub struct Tray {
    icon: TrayIcon,
    /// What the menu was last built from; the menu is only rebuilt when this changes.
    key: String,
}

/// Commands from the tray menu, handled by the window code.
pub enum Command {
    Show,
    Switch(usize),
    ToggleAutostart,
    OpenLog,
    Update,
    Exit,
}

impl Tray {
    pub fn create(on_command: impl Fn(Command) + Send + Sync + 'static) -> Option<Tray> {
        let on_command = std::sync::Arc::new(on_command);
        let c = on_command.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let id = e.id.0.as_str();
            let cmd = match id {
                "show" => Command::Show,
                "autostart" => Command::ToggleAutostart,
                "log" => Command::OpenLog,
                "update" => Command::Update,
                "exit" => Command::Exit,
                _ => match id.strip_prefix("profile:").and_then(|n| n.parse().ok()) {
                    Some(i) => Command::Switch(i),
                    None => return,
                },
            };
            c(cmd);
        })));
        let c = on_command.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                c(Command::Show);
            }
        }));

        // Icon resource 1 is app.ico, embedded by build.rs.
        let icon = Icon::from_resource(1, Some((16, 16))).ok();
        match TrayIconBuilder::new().with_tooltip("Claude Profiles").with_icon_opt(icon).build() {
            Ok(icon) => Some(Tray { icon, key: String::new() }),
            Err(e) => {
                log::error(format!("Systeemvakpictogram maken mislukt: {e}"));
                None
            }
        }
    }

    /// Rebuilds the menu when the profiles, their state, autostart, the error count or the update notice changed.
    pub fn update(&mut self, profiles: &[(String, bool)], autostart: bool, errors: usize, newer: Option<&str>) {
        let key = format!("{profiles:?}|{autostart}|{errors}|{newer:?}");
        if key == self.key {
            return;
        }
        self.key = key;

        let menu = Menu::new();
        let _ = menu.append(&MenuItem::new("Wisselen naar:", false, None));
        for (i, (name, running)) in profiles.iter().enumerate() {
            let _ = menu.append(&CheckMenuItem::with_id(format!("profile:{i}"), name, true, *running, None));
        }
        if profiles.is_empty() {
            let _ = menu.append(&MenuItem::new("(geen profielen)", false, None));
        }
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&MenuItem::with_id("show", "Venster openen", true, None));
        if let Some(v) = newer {
            let _ = menu.append(&MenuItem::with_id("update", format!("Bijwerken naar {v}…"), true, None));
        }
        let _ = menu.append(&CheckMenuItem::with_id("autostart", "Starten met Windows", true, autostart, None));
        let log_text = if errors > 0 { format!("Logboek openen ({errors} fout(en))") } else { "Logboek openen".into() };
        let _ = menu.append(&MenuItem::with_id("log", log_text, true, None));
        let _ = menu.append(&MenuItem::with_id("exit", "Afsluiten", true, None));
        self.icon.set_menu(Some(Box::new(menu)));
    }
}

trait WithIconOpt {
    fn with_icon_opt(self, icon: Option<Icon>) -> Self;
}

impl WithIconOpt for TrayIconBuilder {
    fn with_icon_opt(self, icon: Option<Icon>) -> Self {
        match icon {
            Some(i) => self.with_icon(i),
            None => self,
        }
    }
}
