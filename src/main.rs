#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod cache;
mod cli;
mod color_mgmt;
mod config;
mod device_scanner;
mod fonts;
mod formats;
mod i18n;
mod image_loader;
mod library_db;
mod rupic_space;
mod scanner;
mod thumb_disk_cache;
mod ui;
mod updater;
mod win_shell;
mod win_wic;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let launch_mode = cli::parse_args(std::env::args().skip(1));
    if matches!(launch_mode, cli::LaunchMode::SpaceDaemon) {
        rupic_space::run_daemon();
        return Ok(());
    }
    let is_viewer = matches!(launch_mode, cli::LaunchMode::File(_));
    let payload = match &launch_mode {
        cli::LaunchMode::Empty | cli::LaunchMode::SpaceDaemon => None,
        cli::LaunchMode::File(p) => Some(format!("file:{}", p.to_string_lossy())),
        cli::LaunchMode::Dir { path, recursive } => {
            Some(format!("dir:{}:{}", if *recursive { 1 } else { 0 }, path.to_string_lossy()))
        }
    };

    // 每级界面（主界面/图库 vs 独立看图窗口）仅允许存在一个窗口实例
    let Some(_guard) = win_shell::try_acquire_single_instance(is_viewer, payload.as_deref()) else {
        return Ok(());
    };

    let title = if is_viewer { "RuPic Viewer" } else { "RuPic" };

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_icon(std::sync::Arc::new(ui::icons::build_window_icon()))
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([420.0, 320.0])
            .with_decorations(false)
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        title,
        native_options,
        Box::new(move |cc| Ok(Box::new(app::RuPicApp::new(cc, launch_mode)))),
    )
}
