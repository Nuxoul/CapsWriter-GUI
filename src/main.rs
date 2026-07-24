#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod config;
mod hotkey;
mod logger;
mod overlay;
mod process;
mod settings;
mod theme;
mod tray;
mod util;
mod window_state;

use app::{CapsWriterGui, CliOptions};
use eframe::egui;

fn main() -> eframe::Result<()> {
    let cli = CliOptions::parse();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([920.0, 620.0])
        .with_min_inner_size([760.0, 520.0])
        .with_app_id("capswriter_offline_gui");

    if let Some(icon) = util::load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    eframe::run_native(
        "CapsWriter Offline",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(CapsWriterGui::new(cc, cli)))),
    )
}
