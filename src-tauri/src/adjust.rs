//! "Adjust overlay" mode: while active, bare Arrow keys, Shift+Arrows, `+`/`-` and Enter/Esc
//! are registered as global shortcuts to move, resize and fade the overlay without ever
//! focusing it. They are unregistered on exit and after 10 s without a key press, so they
//! never stay captured. On Windows only tao's position/size setters are used (never
//! show/hide/set_focusable; see `shell.rs`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::geometry::{Rect, MIN_H, MIN_W};
use crate::state::AppState;
use crate::{nav, shell};

const STEP: f64 = 20.0;
const NUDGE: f64 = 2.0;
const IDLE: Duration = Duration::from_secs(10);
pub const OPACITY_MIN: f32 = 0.35;
const OPACITY_STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    /// `true` = fine nudge (Alt held; Cmd on macOS).
    Move(Dir, bool),
    Resize(Dir),
    Opacity(i8),
    /// `[` / `]`: answer text size, one px per press.
    AnswerFont(i8),
    Exit,
}

/// Fine-nudge modifier. macOS 15 refuses global hotkeys whose only modifier is Option, and
/// Ctrl+arrows switch Spaces there, so macOS uses Cmd.
macro_rules! nudge {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("Cmd+", $key)
        } else {
            concat!("Alt+", $key)
        }
    };
}

/// Every accelerator registered while the mode is active.
pub const KEYS: &[(&str, Cmd)] = &[
    ("Left", Cmd::Move(Dir::Left, false)),
    ("Right", Cmd::Move(Dir::Right, false)),
    ("Up", Cmd::Move(Dir::Up, false)),
    ("Down", Cmd::Move(Dir::Down, false)),
    (nudge!("Left"), Cmd::Move(Dir::Left, true)),
    (nudge!("Right"), Cmd::Move(Dir::Right, true)),
    (nudge!("Up"), Cmd::Move(Dir::Up, true)),
    (nudge!("Down"), Cmd::Move(Dir::Down, true)),
    ("Shift+Left", Cmd::Resize(Dir::Left)),
    ("Shift+Right", Cmd::Resize(Dir::Right)),
    ("Shift+Up", Cmd::Resize(Dir::Up)),
    ("Shift+Down", Cmd::Resize(Dir::Down)),
    ("Equal", Cmd::Opacity(1)),
    ("Shift+Equal", Cmd::Opacity(1)),
    ("NumpadAdd", Cmd::Opacity(1)),
    ("Minus", Cmd::Opacity(-1)),
    ("NumpadSubtract", Cmd::Opacity(-1)),
    ("BracketLeft", Cmd::AnswerFont(-1)),
    ("BracketRight", Cmd::AnswerFont(1)),
    ("Enter", Cmd::Exit),
    ("Escape", Cmd::Exit),
];

/// New bounds after a move or resize command, in physical pixels (`scale` converts the
/// 20 px / 2 px steps). Not clamped to the screen; that is `clamp_to_monitors`' job.
pub fn apply_geometry(b: Rect, cmd: Cmd, scale: f64) -> Rect {
    let mut r = b;
    match cmd {
        Cmd::Move(d, fine) => {
            let s = (if fine { NUDGE } else { STEP } * scale).round() as i32;
            match d {
                Dir::Left => r.x -= s,
                Dir::Right => r.x += s,
                Dir::Up => r.y -= s,
                Dir::Down => r.y += s,
            }
        }
        Cmd::Resize(d) => {
            let s = (STEP * scale).round() as i64;
            let (min_w, min_h) = (
                (MIN_W * scale).round() as i64,
                (MIN_H * scale).round() as i64,
            );
            let grow = |v: u32, delta: i64, min: i64| (i64::from(v) + delta).max(min) as u32;
            match d {
                Dir::Left => r.w = grow(r.w, -s, min_w),
                Dir::Right => r.w = grow(r.w, s, min_w),
                Dir::Up => r.h = grow(r.h, -s, min_h),
                Dir::Down => r.h = grow(r.h, s, min_h),
            }
        }
        Cmd::Opacity(_) | Cmd::AnswerFont(_) | Cmd::Exit => {}
    }
    r
}

/// Next opacity after `steps` presses of +/-, rounded to whole percent.
pub fn step_opacity(current: f32, steps: i8) -> f32 {
    let v = (current + f32::from(steps) * OPACITY_STEP).clamp(OPACITY_MIN, 1.0);
    (v * 100.0).round() / 100.0
}

/// Next answer text size after `steps` presses of `[` / `]`, within the supported range.
pub fn step_answer_font(current: u8, steps: i8) -> u8 {
    let v = i16::from(current) + i16::from(steps);
    v.clamp(
        i16::from(proctal_core::store::FONT_PX_MIN),
        i16::from(proctal_core::store::FONT_PX_MAX),
    ) as u8
}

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
    nav::exit(app);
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
            Err(e) => tracing::warn!(accelerator = acc, error = %e, "adjust key not registered"),
        }
    }
    let gen = {
        let mut s = session();
        s.active = true;
        s.gen += 1;
        s.registered = registered;
        s.gen
    };
    shell::notify_adjust(app, true);
    schedule_idle(app, gen);
}

/// Unregisters every adjust key and tells the overlay. Safe to call when inactive.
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
            tracing::warn!(accelerator = acc, error = %e, "adjust key not unregistered");
        }
    }
    if was_active {
        shell::notify_adjust(app, false);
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
            tracing::info!("adjust mode timed out");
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
    match cmd {
        Cmd::Exit => return exit(app),
        Cmd::Opacity(steps) => {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let next = step_opacity(state.prefs_snapshot().overlay_opacity, steps);
            shell::set_overlay_opacity(app, next, true);
        }
        Cmd::AnswerFont(steps) => {
            let state = app.state::<Arc<AppState>>().inner().clone();
            let next = step_answer_font(state.prefs_snapshot().answer_font_px, steps);
            shell::set_answer_font(app, next);
        }
        Cmd::Move(..) | Cmd::Resize(..) => {
            shell::transform_overlay(app, |b, scale| apply_geometry(b, cmd, scale))
        }
    }
    schedule_idle(app, gen);
}

/// Applies a position/size change through tao's setters (no show/hide/focus calls).
pub fn set_bounds(w: &tauri::WebviewWindow, b: Rect) {
    let _ = w.set_size(PhysicalSize::new(b.w, b.h));
    let _ = w.set_position(PhysicalPosition::new(b.x, b.y));
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Rect = Rect {
        x: 100,
        y: 100,
        w: 620,
        h: 620,
    };

    #[test]
    fn arrows_move_by_20_and_alt_by_2() {
        assert_eq!(apply_geometry(B, Cmd::Move(Dir::Right, false), 1.0).x, 120);
        assert_eq!(apply_geometry(B, Cmd::Move(Dir::Up, false), 1.0).y, 80);
        assert_eq!(apply_geometry(B, Cmd::Move(Dir::Left, true), 1.0).x, 98);
        assert_eq!(apply_geometry(B, Cmd::Move(Dir::Down, true), 2.0).y, 104);
    }

    #[test]
    fn shift_arrows_resize_and_stop_at_the_minimum() {
        assert_eq!(apply_geometry(B, Cmd::Resize(Dir::Right), 1.0).w, 640);
        assert_eq!(apply_geometry(B, Cmd::Resize(Dir::Down), 1.0).h, 640);
        let small = Rect {
            w: 370,
            h: 285,
            ..B
        };
        assert_eq!(apply_geometry(small, Cmd::Resize(Dir::Left), 1.0).w, 360);
        assert_eq!(apply_geometry(small, Cmd::Resize(Dir::Up), 1.0).h, 280);
        assert_eq!(
            apply_geometry(Rect { w: 720, ..B }, Cmd::Resize(Dir::Left), 2.0).w,
            720
        );
    }

    #[test]
    fn opacity_steps_by_5_percent_within_bounds() {
        assert_eq!(step_opacity(0.96, 1), 1.0);
        assert_eq!(step_opacity(0.5, -1), 0.45);
        assert_eq!(step_opacity(0.36, -1), 0.35);
    }

    #[test]
    fn answer_font_steps_by_one_within_bounds() {
        assert_eq!(step_answer_font(17, 1), 18);
        assert_eq!(step_answer_font(17, -1), 16);
        assert_eq!(step_answer_font(24, 1), 24);
        assert_eq!(step_answer_font(13, -1), 13);
    }

    #[test]
    fn bracket_keys_adjust_the_answer_size() {
        assert!(KEYS.contains(&("BracketLeft", Cmd::AnswerFont(-1))));
        assert!(KEYS.contains(&("BracketRight", Cmd::AnswerFont(1))));
    }

    #[test]
    fn accelerators_are_unique_and_enter_and_escape_exit() {
        let mut seen = std::collections::HashSet::new();
        assert!(KEYS.iter().all(|(k, _)| seen.insert(*k)));
        assert!(KEYS.iter().any(|(k, c)| *k == "Escape" && *c == Cmd::Exit));
        assert!(KEYS.iter().any(|(k, c)| *k == "Enter" && *c == Cmd::Exit));
    }
}
