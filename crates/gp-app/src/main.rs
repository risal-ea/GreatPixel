#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod agents;
mod agents_panel;
mod app;
mod canvas;
mod chat;
mod chat_panel;
mod commands;
mod dialogs;
mod dock;
mod error;
mod export_panel;
mod files;
mod icons;
mod panels;
mod preview;
mod state;
mod textures;
mod theme;
mod tiles_panel;
mod timeline;
mod widgets;

fn main() -> eframe::Result {
    // `greatpixel mcp`: stdio bridge for MCP clients that launch a command. stdout is the protocol,
    // so nothing else may print there.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        run_mcp_bridge();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GreatPixel")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    // greatpixel [--agents] [file.gpx|file.png]   (--agents: start the agent server for this run)
    let args: Vec<String> = std::env::args().skip(1).collect();
    let launch = app::Launch {
        open_path: args.iter().find(|a| !a.starts_with("--")).map(std::path::PathBuf::from),
        agents: args.iter().any(|a| a == "--agents"),
    };
    eframe::run_native("GreatPixel", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, launch)))))
}

fn run_mcp_bridge() {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    let launch = || {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn();
        }
    };
    if let Err(e) = rt.block_on(gp_mcp::run_stdio_bridge(launch)) {
        eprintln!("greatpixel mcp: {e}");
        std::process::exit(1);
    }
}
