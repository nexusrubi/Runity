//! Saves projects to files, or to localStorage in a browser.
use crate::scene::Project;

#[cfg(target_arch = "wasm32")]
mod back {
    use std::{cell::RefCell, collections::HashMap};
    // A browser page has little storage, so imported files last until it is closed.
    thread_local!(static FILES: RefCell<HashMap<(u32, String), Vec<u8>>> = RefCell::default());
    pub fn write_file(id: u32, name: &str, b: &[u8]) -> bool {
        FILES.with_borrow_mut(|f| f.insert((id, name.into()), b.to_vec()));
        true
    }
    pub fn read_file(id: u32, name: &str) -> Option<Vec<u8>> {
        FILES.with_borrow(|f| f.get(&(id, name.into())).cloned())
    }
    pub fn copy_files(from: u32, to: u32) -> bool {
        FILES.with_borrow_mut(|f| {
            let new: Vec<_> = f.iter().filter(|x| x.0.0 == from).map(|(k, v)| ((to, k.1.clone()), v.clone())).collect();
            f.extend(new);
        });
        true
    }
    pub fn keep_files(id: u32, keep: impl Fn(&str) -> bool) {
        FILES.with_borrow_mut(|f| f.retain(|k, _| k.0 != id || keep(&k.1)));
    }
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
    pub fn dir() -> &'static PathBuf {
        let d = DIR.get_or_init(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".runity"));
        let _ = fs::create_dir_all(d);
        d
    }
    fn path(k: &str) -> PathBuf {
        dir().join(format!("{k}.json"))
    }
    fn folder(id: u32) -> PathBuf {
        dir().join(format!("files-{id}"))
    }
    fn plain(name: &str) -> String {
        name.replace(['/', '\\', ':', '\0'], "_")
    }
    pub fn write_file(id: u32, name: &str, b: &[u8]) -> bool {
        let (d, n) = (folder(id), plain(name));
        let tmp = d.join(format!(".{n}.tmp"));
        fs::create_dir_all(&d).is_ok() && fs::write(&tmp, b).is_ok() && fs::rename(&tmp, d.join(n)).is_ok()
    }
    pub fn read_file(id: u32, name: &str) -> Option<Vec<u8>> {
        fs::read(folder(id).join(plain(name))).ok()
    }
    pub fn copy_files(from: u32, to: u32) -> bool {
        let Ok(l) = fs::read_dir(folder(from)) else { return true };
        let d = folder(to);
        fs::create_dir_all(&d).is_ok() && l.flatten().all(|f| fs::copy(f.path(), d.join(f.file_name())).is_ok())
    }
    /// Removes the files of a project that are no longer wanted.
    pub fn keep_files(id: u32, keep: impl Fn(&str) -> bool) {
        for f in fs::read_dir(folder(id)).into_iter().flatten().flatten() {
            if !keep(&f.file_name().to_string_lossy()) {
                let _ = fs::remove_file(f.path());
            }
        }
        // Only works, and only should, once the folder is empty.
        let _ = fs::remove_dir(folder(id));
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
#[cfg(test)]
pub use back::DIR as TEST_DIR;
#[cfg(not(target_arch = "wasm32"))]
pub use back::dir;
pub use back::{copy_files, read, read_file, write, write_file};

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
    back::keep_files(id, |_| false);
}
/// Deletes stored files that a project does not list any more.
pub fn tidy_files(id: u32, p: &Project) {
    let names: Vec<String> = p.files.iter().map(|f| f.name.replace(['/', '\\', ':'], "_")).collect();
    back::keep_files(id, |n| names.iter().any(|x| x == n));
}
