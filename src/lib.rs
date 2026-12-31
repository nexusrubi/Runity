//! Snake Engine: a touch-first 3D game engine and editor.
pub mod ai;
pub mod app;
pub mod assets;
pub mod audio;
pub mod editor;
pub mod files;
pub mod game;
pub mod import;
#[cfg(target_os = "ios")]
pub mod ios;
pub mod link;
pub mod mesh;
pub mod render;
pub mod scene;
pub mod script;
pub mod storage;
pub mod style;
pub mod templates;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<(), wasm_bindgen::JsValue> {
    eframe::WebLogger::init(log::LevelFilter::Warn).ok();
    let opt = eframe::WebOptions { depth_buffer: 24, ..Default::default() };
    eframe::WebRunner::new().start(canvas, opt, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, cc.gl.clone()))))).await
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_tag("snake").with_max_level(log::LevelFilter::Info));
    if let Some(p) = app.internal_data_path() {
        let _ = storage::DIR.set(p);
    }
    link::set_android(app.clone());
    let opt = eframe::NativeOptions { android_app: Some(app), depth_buffer: 24, ..Default::default() };
    if let Err(e) = eframe::run_native("Snake Engine", opt, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, cc.gl.clone()))))) {
        log::error!("{e}");
    }
}
#[cfg(feature = "taps")]
pub mod taps;
