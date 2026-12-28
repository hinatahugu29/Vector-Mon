//! Vector-Mon デスクトップアプリ（試作）のエントリポイント。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod dialog;
mod gpu;
mod panels;
mod setview;
mod style_ui;
mod storage;
mod widgets;

use std::path::PathBuf;

use eframe::egui;

pub const APP_TITLE: &str = "Vector-Mon（試作）";

fn main() -> eframe::Result<()> {
    install_crash_log();
    let initial_path: Option<PathBuf> = std::env::args_os().nth(1).map(PathBuf::from);
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_TITLE)
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([900.0, 600.0]);
    let options = eframe::NativeOptions {
        viewport,
        wgpu_options: gpu::options(),
        ..Default::default()
    };
    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(app::VectorMonApp::new(cc, initial_path)))),
    )
}

/// 落ちたとき（panic）に、場所と呼び出しの流れを `%APPDATA%\Vector-Mon\crash.log` の末尾に書き足す。
/// release ではコンソールがないので、これがないと何が起きたか分からない。
fn install_crash_log() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = storage::config_dir() {
            use std::io::Write;
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("crash.log")) {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let bt = std::backtrace::Backtrace::force_capture();
                let _ = writeln!(f, "--- {APP_TITLE} {} / unix {secs}\n{info}\n{bt}\n", env!("CARGO_PKG_VERSION"));
            }
        }
        default(info);
    }));
}
