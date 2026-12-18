mod app;
mod content;
mod data;
mod demo;
mod glyphs;
mod help;
mod jobs;
mod logic;
mod nav;
mod style;
mod theme;
mod treemap;
mod ui;
mod views;
mod worker;

use std::path::PathBuf;

use app::{ExplorerApp, Startup};

fn startup_from_args() -> Startup {
    let mut out = Startup::None;
    for arg in std::env::args().skip(1) {
        if arg == "--demo" {
            return Startup::Demo;
        }
        if arg.starts_with("--") {
            continue;
        }
        let p = PathBuf::from(&arg);
        out = if p.exists() {
            Startup::Open(p)
        } else {
            Startup::Fetch(arg)
        };
    }
    out
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
        .expect("embedded icon is a valid PNG")
}

fn main() -> eframe::Result {
    let startup = startup_from_args();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title("Nydus Explorer")
            .with_icon(icon())
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Nydus Explorer",
        options,
        Box::new(|cc| Ok(Box::new(ExplorerApp::new(cc, startup)))),
    )
}
