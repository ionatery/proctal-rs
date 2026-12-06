//! "Navigate overlay" mode: while active, Tab / Shift+Tab / arrows / Enter / Space / Esc and the
//! paging keys are registered as global shortcuts and forwarded to the overlay page, which moves
//! a highlight over its buttons and scrolls the answer, so the whole overlay can be driven from
//! the keyboard without it ever taking focus. Keys are unregistered on exit, after 20 s without
//! a key press, when the overlay hides and when its editor takes real focus (typing needs them).

use std::sync::Mutex;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::{adjust, shell};

const IDLE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Next,
    Prev,
    Activate,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Exit,
}

impl Cmd {
    /// The `detail.cmd` value the overlay page receives; `None` for `Exit` (handled in Rust).
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Cmd::Next => "next",
            Cmd::Prev => "prev",
            Cmd::Activate => "activate",
            Cmd::Up => "up",
            Cmd::Down => "down",
            Cmd::PageUp => "pageup",
            Cmd::PageDown => "pagedown",
            Cmd::Home => "home",
            Cmd::End => "end",
            Cmd::Exit => return None,
        })
    }
}

/// Every accelerator registered while the mode is active.
pub const KEYS: &[(&str, Cmd)] = &[
    ("Tab", Cmd::Next),
    ("Right", Cmd::Next),
    ("Shift+Tab", Cmd::Prev),
    ("Left", Cmd::Prev),
    ("Up", Cmd::Up),
    ("Down", Cmd::Down),
    ("PageUp", Cmd::PageUp),
    ("PageDown", Cmd::PageDown),
    ("Home", Cmd::Home),
    ("End", Cmd::End),
    ("Enter", Cmd::Activate),
    ("Space", Cmd::Activate),
    ("Escape", Cmd::Exit),
];

struct Session {
    active: bool,
    /// Bumped on every key press and on enter/exit; the idle timer checks it.
    gen: u64,
    registered: Vec<&'static str>,
}

static SESSION: Mutex<Session> = Mutex::new(Session {
    active: false,
    gen: 0,
    registered: Vec::new(),
});

fn session() -> std::sync::MutexGuard<'static, Session> {
    SESSION.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn is_active() -> bool {
    session().active
}

pub fn toggle(app: &AppHandle) {
    if is_active() {
        exit(app);
    } else {
        enter(app);
    }
}

fn enter(app: &AppHandle) {
    adjust::exit(app);
    // Its global keys would otherwise fight typing in the overlay.
    shell::set_focus_mode(app, false);
    shell::show_overlay(app);
    let gs = app.global_shortcut();
    let mut registered = Vec::new();
    for &(acc, cmd) in KEYS {
        let res = gs.on_shortcut(acc, move |app, _s, ev| {
            if ev.state() == ShortcutState::Pressed {
                run(app, cmd);
            }
        });
        match res {
            Ok(()) => registered.push(acc),
            Err(e) => tracing::warn!(accelerator = acc, error = %e, "nav key not registered"),
        }
    }
    let gen = {
        let mut s = session();
        s.active = true;
        s.gen += 1;
        s.registered = registered;
        s.gen
    };
    shell::notify_nav_mode(app, true);
    schedule_idle(app, gen);
}

/// Unregisters every nav key and tells the overlay. Safe to call when inactive.
pub fn exit(app: &AppHandle) {
    let (was_active, regs) = {
        let mut s = session();
        let was = s.active;
        s.active = false;
        s.gen += 1;
        (was, std::mem::take(&mut s.registered))
    };
    let gs = app.global_shortcut();
    for acc in regs {
        if let Err(e) = gs.unregister(acc) {
            tracing::warn!(accelerator = acc, error = %e, "nav key not unregistered");
        }
    }
    if was_active {
        shell::notify_nav_mode(app, false);
    }
}

fn schedule_idle(app: &AppHandle, gen: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(IDLE);
        let still = {
            let s = session();
            s.active && s.gen == gen
        };
        if still {
            tracing::info!("navigate mode timed out");
            exit(&app);
        }
    });
}

fn run(app: &AppHandle, cmd: Cmd) {
    let gen = {
        let mut s = session();
        if !s.active {
            return;
        }
        s.gen += 1;
        s.gen
    };
    match cmd.name() {
        None => exit(app),
        Some(name) => {
            shell::notify_nav(app, name);
            schedule_idle(app, gen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerators_are_unique_and_escape_exits() {
        let mut seen = std::collections::HashSet::new();
        assert!(KEYS.iter().all(|(k, _)| seen.insert(*k)));
        assert!(KEYS.iter().any(|(k, c)| *k == "Escape" && *c == Cmd::Exit));
        assert_eq!(KEYS.iter().filter(|(_, c)| *c == Cmd::Exit).count(), 1);
    }

    #[test]
    fn every_key_maps_to_its_command() {
        let expect = [
            ("Tab", Cmd::Next),
            ("Right", Cmd::Next),
            ("Shift+Tab", Cmd::Prev),
            ("Left", Cmd::Prev),
            ("Up", Cmd::Up),
            ("Down", Cmd::Down),
            ("PageUp", Cmd::PageUp),
            ("PageDown", Cmd::PageDown),
            ("Home", Cmd::Home),
            ("End", Cmd::End),
            ("Enter", Cmd::Activate),
            ("Space", Cmd::Activate),
        ];
        for e in expect {
            assert!(KEYS.contains(&e), "{e:?} missing");
        }
        assert_eq!(KEYS.len(), expect.len() + 1);
    }

    #[test]
    fn forwarded_commands_have_distinct_page_names() {
        let names: Vec<_> = KEYS.iter().filter_map(|(_, c)| c.name()).collect();
        for n in [
            "next", "prev", "activate", "up", "down", "pageup", "pagedown", "home", "end",
        ] {
            assert!(names.contains(&n), "{n}");
        }
        assert_eq!(Cmd::Exit.name(), None);
    }
}
