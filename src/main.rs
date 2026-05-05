#[allow(dead_code)]
mod scanner;
mod tree_model;
#[allow(dead_code)]
mod watcher;
mod python_imports;
#[allow(dead_code)]
mod theme;
#[allow(dead_code)]
mod utils;
mod spacesniffer;
mod app;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 900.0])
            .with_title("Prism — File Selector & Bundler"),
        ..Default::default()
    };
    eframe::run_native(
        "Prism",
        options,
        Box::new(|cc| Ok(Box::new(app::PrismApp::new(cc)))),
    )
}
