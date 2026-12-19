#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use app::SerialMidiApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([960.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ponte Serial MIDI",
        options,
        Box::new(|_cc| Ok(Box::new(SerialMidiApp::new()))),
    )
}
