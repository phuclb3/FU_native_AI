#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! FU Native AI — giao diện đồ họa (Windows / macOS / Linux).

mod ai_tab;
mod app;
mod doc_tab;
mod flow_tab;
mod jobs;
mod office_common;
mod pdf_editor;
mod pdf_tab;
mod sheet_tab;
mod slide_tab;
mod theme;
mod updater;

mod word_tab;

fn app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .ok()?
        .resize(256, 256, image::imageops::FilterType::Triangle)
        .to_rgba8();
    Some(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default();
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_title("FU Native AI")
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([960.0, 640.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "FU Native AI",
        options,
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}
