#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod align;
mod app;
mod autofix;
mod config;
mod diag;
mod export;
mod finish;
mod io;
mod keys;
mod load;
mod model;
mod par;
mod seams;
mod settings;
mod ui;
mod view;

use eframe::egui;

fn main() -> eframe::Result {
    let vb = egui::ViewportBuilder::default()
        .with_title("Scan Stitcher")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([800.0, 500.0])
        .with_drag_and_drop(true)
        .with_icon(window_icon());
    let mut wgpu_cfg = eframe::egui_wgpu::WgpuConfiguration::default();
    // DX12 only: the other wgpu backends are not compiled in (Cargo.toml)
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(c) = &mut wgpu_cfg.wgpu_setup {
        c.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        // egui asks for 8192 px textures; scans can be taller, so ask for what the card can do
        c.device_descriptor = std::sync::Arc::new(|adapter: &eframe::wgpu::Adapter| eframe::wgpu::DeviceDescriptor {
            label: Some("rsst device"),
            required_limits: eframe::wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let opts = eframe::NativeOptions { viewport: vb, wgpu_options: wgpu_cfg, ..Default::default() };
    eframe::run_native(
        "Scan Stitcher",
        opts,
        Box::new(|cc| {
            ui::theme::apply(&cc.egui_ctx);
            view::gpu::install(cc);
            let mut app = app::App::new();
            if let Some(state) = cc.wgpu_render_state.as_ref() {
                app.use_card(state);
            }
            Ok(Box::new(app))
        }),
    )
}

/// Window and taskbar icon as raw RGBA (the exe file icon comes from `build.rs`).
fn window_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 }
}
