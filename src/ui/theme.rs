//! Dark theme: the colours and fonts of the html version.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke};

pub const BG: Color32 = Color32::from_rgb(0x0e, 0x11, 0x16);
pub const SURF: Color32 = Color32::from_rgb(0x15, 0x1a, 0x21);
pub const SURF2: Color32 = Color32::from_rgb(0x1b, 0x22, 0x2b);
pub const LINE: Color32 = Color32::from_rgb(0x2a, 0x32, 0x3d);
pub const LINE2: Color32 = Color32::from_rgb(0x3a, 0x45, 0x53);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xeb, 0xf0);
pub const MUTED: Color32 = Color32::from_rgb(0x98, 0xa2, 0xb0);
pub const ACCENT: Color32 = Color32::from_rgb(0x25, 0x63, 0xeb);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x7a, 0xa7, 0xff);
pub const STAGE: Color32 = Color32::from_rgb(0x0b, 0x0e, 0x12);

const SEMIBOLD: &str = "semibold";

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    fonts(ctx);
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = SURF2;
        v.extreme_bg_color = SURF2;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT;
        // panel separator lines
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

/// Segoe UI from the Windows fonts folder; egui's own fonts stay as the fallback.
fn fonts(ctx: &egui::Context) {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::PathBuf::from(windows).join("Fonts");
    let mut defs = FontDefinitions::default();
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut add = |name: &str, file: &str| match std::fs::read(dir.join(file)) {
        Ok(bytes) => {
            defs.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    };
    let regular = add("segoe", "segoeui.ttf");
    let bold = add("segoe-semibold", "seguisb.ttf");

    let mut plain = fallback.clone();
    if regular {
        plain.insert(0, "segoe".to_owned());
    }
    let mut strong = plain.clone();
    if bold {
        strong.insert(0, "segoe-semibold".to_owned());
    }
    defs.families.insert(FontFamily::Proportional, plain);
    // always registered: using an unknown family would panic
    defs.families.insert(FontFamily::Name(SEMIBOLD.into()), strong);
    ctx.set_fonts(defs);
}
