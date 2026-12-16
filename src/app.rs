//! The application state and the frame layout: header, sidebar, stage.

use eframe::egui;

use crate::ui::{header, sidebar, stage};

pub struct App {
    sidebar: sidebar::Sidebar,
}

impl App {
    pub fn new() -> Self {
        Self { sidebar: sidebar::Sidebar::new() }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // order matters: the header spans the window, the sidebar takes the left of what is under it
        header::show(ui);
        self.sidebar.show(ui);
        stage::show(ui);
    }
}
