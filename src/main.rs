#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod server;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_title("Rusty Drop")
        .with_inner_size([840.0, 490.0])
        .with_min_inner_size([660.0, 400.0])
        .with_drag_and_drop(true);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Rusty Drop",
        options,
        Box::new(|cc| Ok(Box::new(app::RustyDropApp::new(cc)))),
    )
}
