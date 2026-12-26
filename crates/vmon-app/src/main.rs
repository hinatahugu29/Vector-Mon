//! Vector-Mon デスクトップアプリ（試作）のエントリポイント。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod panels;
mod setview;
mod style_ui;
mod storage;
mod widgets;

use std::path::PathBuf;

use eframe::egui;

pub const APP_TITLE: &str = "Vector-Mon（試作）";

fn main() -> eframe::Result<()> {
    let initial_path: Option<PathBuf> = std::env::args_os().nth(1).map(PathBuf::from);
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([900.0, 600.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(app::VectorMonApp::new(cc, initial_path)))),
    )
}
