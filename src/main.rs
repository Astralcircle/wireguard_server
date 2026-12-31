#![cfg_attr(not(test), windows_subsystem = "windows")]
mod askpass;
mod backend;
mod ui;
mod windows;
use eframe::egui;
use std::{env, process};
use windows::{install_ssh, notice, wide};

const TITLE: &str = "WireGuard Server";

fn main() -> process::ExitCode {
    if let Ok(pipe) = env::var("PVPN_PIPE") {
        return match askpass::relay(&pipe) {
            Ok(()) => process::ExitCode::SUCCESS,
            Err(_) => process::ExitCode::FAILURE,
        };
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("tower.png")).expect("app icon");
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_decorations(true)
        .with_resizable(true)
        .with_maximize_button(true)
        .with_min_inner_size([420., 330.])
        .with_icon(icon)
        .with_inner_size([456., 330.]);
    let opts = eframe::NativeOptions {
        viewport,
        // Keep the Windows event thread free while the title bar is being dragged.
        vsync: false,
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    let result = eframe::run_native(
        TITLE,
        opts,
        Box::new(move |cc| {
            windows::style_frame(cc);
            Ok(Box::new(ui::Installer::new(&cc.egui_ctx)))
        }),
    );
    if let Err(e) = result {
        notice(&format!("Could not start the installer: {e}"));
        return process::ExitCode::FAILURE;
    }
    process::ExitCode::SUCCESS
}
