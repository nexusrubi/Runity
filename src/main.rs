#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn main() -> eframe::Result {
    let opt = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1280.0, 720.0]).with_title("Snake Engine"),
        depth_buffer: 24,
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native("Snake Engine", opt, Box::new(|cc| Ok(Box::new(snake_engine::app::App::new(cc)))))
}

#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn main() {}
