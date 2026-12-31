#![cfg_attr(not(test), windows_subsystem = "windows")]
mod backend;
mod ui;
mod windows;
use eframe::egui;
use std::{env, process, sync::mpsc};
use windows::{confirm, install_ssh, notice, wide};

const TITLE: &str = "WireGuard Server";

fn main() -> process::ExitCode {
    let askpass = env::var_os("PVPN_PROMPT").is_some();
    let _hidden = askpass.then(windows::HiddenWindow::parent);
    let prompt = askpass.then(|| env::args().nth(1).unwrap_or_else(|| "SSH password".into()));
    if let Some(text) = &prompt {
        if text.contains("yes/no") || env::var("SSH_ASKPASS_PROMPT").as_deref() == Ok("confirm") {
            if confirm(&format!(
                "{text}\n\nVerify the fingerprint with your provider before continuing"
            )) {
                println!("yes");
                return process::ExitCode::SUCCESS;
            }
            return process::ExitCode::FAILURE;
        }
    }
    let (answer, reply) = mpsc::channel();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("tower.png")).expect("app icon");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_decorations(true)
        .with_resizable(true)
        .with_maximize_button(true)
        .with_min_inner_size(if askpass { [392., 205.] } else { [420., 330.] })
        .with_icon(icon)
        .with_inner_size(if askpass { [432., 205.] } else { [456., 330.] });
    if askpass {
        viewport = viewport.with_always_on_top();
    }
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
            Ok(Box::new(ui::Installer::new(&cc.egui_ctx, prompt, answer)))
        }),
    );
    if let Err(e) = result {
        notice(&format!("Could not start the installer: {e}"));
        return process::ExitCode::FAILURE;
    }
    if askpass {
        if let Ok(value) = reply.try_recv() {
            println!("{value}");
        } else {
            return process::ExitCode::FAILURE;
        }
    }
    process::ExitCode::SUCCESS
}
