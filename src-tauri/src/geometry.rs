//! Pure window-geometry helpers (physical pixels), kept free of tauri types so they are testable.

pub const MIN_W: f64 = 360.0;
pub const MIN_H: f64 = 280.0;
/// At least this much of the window must stay on a monitor for the bounds to count as visible.
const VISIBLE_W: i64 = 120;
const VISIBLE_H: i64 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

fn overlap(a: Rect, b: Rect) -> (i64, i64) {
    let w = (i64::from(a.x) + i64::from(a.w)).min(i64::from(b.x) + i64::from(b.w))
        - i64::from(a.x).max(i64::from(b.x));
    let h = (i64::from(a.y) + i64::from(a.h)).min(i64::from(b.y) + i64::from(b.h))
        - i64::from(a.y).max(i64::from(b.y));
    (w.max(0), h.max(0))
}

/// Moves `b` fully onto the monitor it overlaps most (shrinking it to fit), or `None` when it
/// is off every monitor (the caller then uses the default placement).
pub fn clamp_to_monitors(b: Rect, monitors: &[Rect]) -> Option<Rect> {
    let (mon, (ow, oh)) = monitors
        .iter()
        .map(|m| (*m, overlap(b, *m)))
        .max_by_key(|(_, (w, h))| w * h)?;
    if ow < VISIBLE_W || oh < VISIBLE_H {
        return None;
    }
    let w = b.w.clamp(MIN_W as u32, mon.w.max(MIN_W as u32));
    let h = b.h.clamp(MIN_H as u32, mon.h.max(MIN_H as u32));
    let max_x = (i64::from(mon.x) + i64::from(mon.w) - i64::from(w)).max(i64::from(mon.x));
    let max_y = (i64::from(mon.y) + i64::from(mon.h) - i64::from(h)).max(i64::from(mon.y));
    let x = i64::from(b.x).clamp(i64::from(mon.x), max_x);
    let y = i64::from(b.y).clamp(i64::from(mon.y), max_y);
    Some(Rect {
        x: x as i32,
        y: y as i32,
        w,
        h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };

    #[test]
    fn on_screen_bounds_are_kept() {
        let b = Rect {
            x: 200,
            y: 100,
            w: 620,
            h: 620,
        };
        assert_eq!(clamp_to_monitors(b, &[MON]), Some(b));
    }

    #[test]
    fn partly_off_screen_bounds_are_pulled_back() {
        let b = Rect {
            x: 1700,
            y: 900,
            w: 620,
            h: 620,
        };
        assert_eq!(
            clamp_to_monitors(b, &[MON]),
            Some(Rect {
                x: 1300,
                y: 460,
                w: 620,
                h: 620
            })
        );
    }

    #[test]
    fn bounds_on_a_disconnected_monitor_fall_back_to_default() {
        let b = Rect {
            x: 3000,
            y: 100,
            w: 620,
            h: 620,
        };
        assert_eq!(clamp_to_monitors(b, &[MON]), None);
    }

    #[test]
    fn oversized_bounds_shrink_to_the_monitor_but_never_below_the_minimum() {
        let b = Rect {
            x: -50,
            y: -50,
            w: 4000,
            h: 4000,
        };
        assert_eq!(
            clamp_to_monitors(b, &[MON]),
            Some(Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080
            })
        );
        let tiny = Rect {
            x: 10,
            y: 10,
            w: 200,
            h: 100,
        };
        assert_eq!(
            clamp_to_monitors(tiny, &[MON]),
            Some(Rect {
                x: 10,
                y: 10,
                w: 360,
                h: 280
            })
        );
    }
}
