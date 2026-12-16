//! Where the pointer is while files are dragged onto the window. winit passes no position with
//! dragged or dropped files, so Windows is asked.

use eframe::egui;

/// The pointer in the window's own coordinates.
#[cfg(windows)]
pub fn position(ctx: &egui::Context) -> Option<egui::Pos2> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: the call only writes to the POINT it is given, which lives through the call
    if unsafe { GetCursorPos(&mut at) } == 0 {
        return None;
    }
    // the window's inner rectangle on the screen, in points
    let inner = ctx.input(|i| i.viewport().inner_rect)?;
    let ppp = ctx.pixels_per_point();
    Some(egui::pos2(at.x as f32 / ppp, at.y as f32 / ppp) - inner.min.to_vec2())
}

#[cfg(not(windows))]
pub fn position(_ctx: &egui::Context) -> Option<egui::Pos2> {
    None
}
