#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod smpp;
mod smpp_ui;
mod theme;
mod updater;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([980.0, 700.0])
            .with_min_inner_size([880.0, 660.0]),
        ..Default::default()
    };
    // 版本号放在系统标题栏，避免占用界面空间
    let title = format!("SMPP Tool - v{}", env!("CARGO_PKG_VERSION"));
    eframe::run_native(
        &title,
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
