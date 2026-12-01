#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod canvas;
mod commands;
mod dialogs;
mod dock;
mod error;
mod files;
mod icons;
mod panels;
mod preview;
mod state;
mod textures;
mod theme;
mod timeline;
mod widgets;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GreatPixel")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    let open_path = std::env::args().nth(1).map(std::path::PathBuf::from);
    eframe::run_native("GreatPixel", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, open_path)))))
}
