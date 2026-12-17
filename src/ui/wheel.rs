//! Alt + wheel over a field (html 901-967): number fields step, drop-downs cycle, crop fields speed up.
//! A plain wheel keeps scrolling the sidebar.

use eframe::egui::{self, Event, MouseWheelUnit, Rect, Vec2};

/// Wheel units: a Windows wheel notch is one line here, a Chromium notch is 100 px (html `normDelta`).
const LINE: f64 = 100.0;
const PAGE: f64 = 400.0;

#[derive(Clone, Copy, Default)]
struct Acc {
    acc: f64,
    /// ms
    t: f64,
}

/// Html `deltaY` (wheel down = positive) of this frame's wheel events, and Shift, when Alt is held and the
/// pointer is over `rect`. The scroll is taken away from the sidebar.
fn alt_delta(ui: &egui::Ui, rect: Rect) -> Option<(f64, bool)> {
    let over = ui.ctx().input(|i| i.pointer.hover_pos()).is_some_and(|p| rect.contains(p));
    // a locked field must not change either
    if !over || !ui.is_enabled() || !ui.input(|i| i.modifiers.alt) {
        return None;
    }
    let found = ui.input(|i| {
        let mut dy = 0.0;
        for event in &i.events {
            if let Event::MouseWheel { unit, delta, .. } = event {
                let scale = match unit {
                    MouseWheelUnit::Point => 1.0,
                    MouseWheelUnit::Line => LINE,
                    MouseWheelUnit::Page => PAGE,
                };
                dy -= f64::from(delta.y) * scale;
            }
        }
        (dy, i.modifiers.shift)
    });
    ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    Some(found)
}

fn load(ui: &egui::Ui, id: egui::Id) -> (Acc, f64) {
    let now = ui.input(|i| i.time) * 1000.0;
    (ui.data(|d| d.get_temp::<Acc>(id)).unwrap_or_default(), now)
}

/// One step per 60 units of wheel (html 939-967, accumulator resets after 300 ms).
/// Returns the direction (1 = wheel down) and Shift.
pub(super) fn tick(ui: &egui::Ui, rect: Rect, id: egui::Id) -> Option<(i32, bool)> {
    let (dy, shift) = alt_delta(ui, rect)?;
    if dy == 0.0 {
        return None;
    }
    let (mut st, now) = load(ui, id);
    if now - st.t > 300.0 {
        st.acc = 0.0;
    }
    st.t = now;
    st.acc += dy;
    let out = (st.acc.abs() >= 60.0).then(|| {
        let dir = if st.acc > 0.0 { 1 } else { -1 };
        st.acc = 0.0;
        (dir, shift)
    });
    ui.data_mut(|d| d.insert_temp(id, st));
    out
}

/// Crop fields (html 914-934): slow scroll = fine steps, fast scroll = big steps. Wheel up = positive.
pub(super) fn fast_steps(ui: &egui::Ui, rect: Rect, id: egui::Id) -> i64 {
    let Some((dy, _)) = alt_delta(ui, rect) else {
        return 0;
    };
    if dy == 0.0 {
        return 0;
    }
    let (mut st, now) = load(ui, id);
    let idle = now - st.t > 400.0;
    let dt = (now - st.t).clamp(4.0, 400.0);
    let dir = -dy.signum();
    let speed = dy.abs() / dt;
    st.t = now;
    if idle || (st.acc != 0.0 && st.acc.signum() != dir) {
        st.acc = 0.0;
    }
    st.acc += dir * dy.abs() * (0.015 + 0.02 * speed.powf(1.4));
    let mut whole = st.acc.trunc();
    if whole != 0.0 {
        st.acc -= whole;
    } else if idle {
        // the first tick after a pause always moves one step and leaves no remainder behind
        whole = dir;
        st.acc = 0.0;
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    whole as i64
}

/// A drop-down: Alt + wheel moves to the next (wheel down) or previous option. Returns the new index.
pub(super) fn cycle(ui: &egui::Ui, rect: Rect, id: egui::Id, index: usize, count: usize) -> Option<usize> {
    let (dir, _) = tick(ui, rect, id)?;
    let next = index as i64 + i64::from(dir);
    (0..count as i64).contains(&next).then_some(next as usize)
}
