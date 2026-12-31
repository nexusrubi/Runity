//! Saves projects to files, or to localStorage in a browser.
use crate::scene::Project;

#[cfg(target_arch = "wasm32")]
mod back {
    fn ls() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }
    pub fn read(k: &str) -> Option<String> {
        ls()?.get_item(&format!("runity:{k}")).ok()?
    }
    pub fn write(k: &str, v: &str) -> bool {
        ls().is_some_and(|s| s.set_item(&format!("runity:{k}"), v).is_ok())
    }
    pub fn remove(k: &str) {
        if let Some(s) = ls() {
            let _ = s.remove_item(&format!("runity:{k}"));
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
mod back {
    use std::{fs, path::PathBuf, sync::OnceLock};
    pub static DIR: OnceLock<PathBuf> = OnceLock::new();
    fn path(k: &str) -> PathBuf {
        let d = DIR.get_or_init(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".runity"));
        let _ = fs::create_dir_all(d);
        d.join(format!("{k}.json"))
    }
    pub fn read(k: &str) -> Option<String> {
        fs::read_to_string(path(k)).ok()
    }
    pub fn write(k: &str, v: &str) -> bool {
        // Write beside the old file first so a crash cannot lose the project.
        let (p, tmp) = (path(k), path(&format!("{k}.tmp")));
        fs::write(&tmp, v).is_ok() && fs::rename(tmp, p).is_ok()
    }
    pub fn remove(k: &str) {
        let _ = fs::remove_file(path(k));
    }
}
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use back::DIR;
pub use back::{read, write};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub id: u32,
    pub name: String,
    pub template: String,
}
pub fn list() -> Vec<Entry> {
    read("index").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
pub fn save_list(l: &[Entry]) {
    write("index", &serde_json::to_string(l).unwrap_or_default());
}
pub fn load(id: u32) -> Option<Project> {
    serde_json::from_str(&read(&format!("project-{id}"))?).ok()
}
pub fn save(id: u32, p: &Project) -> bool {
    serde_json::to_string(p).is_ok_and(|s| write(&format!("project-{id}"), &s))
}
pub fn delete(id: u32) {
    back::remove(&format!("project-{id}"));
    back::remove(&format!("ai-{id}"));
}
