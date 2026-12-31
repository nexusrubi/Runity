//! The parts of Snake Engine that work without a screen, for the Cloudflare server.
#[path = "../../../src/ai.rs"]
mod ai;
#[allow(dead_code)]
#[path = "../../../src/mesh.rs"]
mod mesh;
#[allow(dead_code)]
#[path = "../../../src/scene.rs"]
mod scene;
#[path = "../../../src/script.rs"]
mod script;
#[allow(dead_code)]
#[path = "../../../src/templates.rs"]
mod templates;
use serde_json::json;
use wasm_bindgen::prelude::*;

/// Runs a tool on a saved project: `{ "text": …, "project": … }` or `{ "error": … }`.
#[wasm_bindgen]
pub fn run(project: &str, scene: usize, tool: &str, args: &str) -> String {
    let go = || -> Result<serde_json::Value, String> {
        let mut p: scene::Project = serde_json::from_str(project).map_err(|e| format!("The project could not be read: {e}"))?;
        let a = serde_json::from_str(args).map_err(|e| e.to_string())?;
        let (v, changed) = ai::run(&mut p, scene, tool, &a)?;
        let text = serde_json::to_string(&v).unwrap_or_default();
        Ok(if changed { json!({ "text": text, "project": serde_json::to_string(&p).map_err(|e| e.to_string())? }) } else { json!({ "text": text }) })
    };
    go().unwrap_or_else(|e| json!({ "error": e })).to_string()
}
#[wasm_bindgen]
pub fn create(name: &str, template: &str) -> Option<String> {
    templates::TEMPLATES.iter().any(|t| t.0 == template).then(|| serde_json::to_string(&templates::create(name, template)).ok())?
}
#[wasm_bindgen]
pub fn valid(project: &str) -> bool {
    serde_json::from_str::<scene::Project>(project).is_ok()
}
