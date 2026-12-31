//! Brings files from the phone into a project, away from the drawing so the screen never freezes.
use crate::scene::{FileRef, Project};
use crate::{assets, import, storage};
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum News {
    File(FileRef),
    Bad(String),
    Done,
}

pub struct Importer {
    id: u32,
    epoch: u64,
    ctx: egui::Context,
    tx: Sender<News>,
    rx: Receiver<News>,
    jobs: usize,
    /// The system's file picker is open.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    waiting: bool,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    next: f64,
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(f);
}
#[cfg(target_arch = "wasm32")]
fn spawn(f: impl FnOnce() + Send + 'static) {
    f();
}
/// Runs a file reader; a file that breaks it must not take the app down.
fn safely<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| "This file is damaged.".into())
}

impl Importer {
    /// Starts loading the files of a project that opens.
    pub fn new(ctx: &egui::Context, id: u32, p: &Project) -> Self {
        storage::tidy_files(id, p);
        #[cfg(target_arch = "wasm32")]
        web::WAKE.set(Some(ctx.clone()));
        let (tx, rx) = channel();
        let mut s = Self { id, epoch: assets::clear(), ctx: ctx.clone(), tx, rx, jobs: 0, waiting: false, next: 0.0 };
        s.reload(p.files.clone());
        s
    }
    /// Reads stored files again, for example after a deletion was undone.
    pub fn reload(&mut self, files: Vec<FileRef>) {
        if files.is_empty() {
            return;
        }
        self.jobs += 1;
        let (id, epoch, tx, ctx) = (self.id, self.epoch, self.tx.clone(), self.ctx.clone());
        spawn(move || {
            for f in files {
                if assets::epoch() != epoch {
                    break;
                }
                let r = storage::read_file(id, &f.name).ok_or("This file is missing on this device. Import it again.".to_string()).and_then(|b| safely(|| assets::load(&f.name, f.kind, b, epoch))?);
                if let Err(e) = r {
                    let _ = tx.send(News::Bad(format!("{}: {e}", f.name)));
                }
                ctx.request_repaint();
            }
            let _ = tx.send(News::Done);
            ctx.request_repaint();
        });
    }
    /// Turns picked files into project files.
    pub fn add(&mut self, files: Vec<(String, Vec<u8>)>) {
        if files.is_empty() {
            return;
        }
        self.jobs += 1;
        let (id, epoch, tx, ctx) = (self.id, self.epoch, self.tx.clone(), self.ctx.clone());
        spawn(move || {
            let names = files.iter().map(|f| import::base(&f.0)).collect::<Vec<_>>().join(", ");
            let (new, bad) = safely(|| import::import(files)).unwrap_or_else(|e| (vec![], vec![format!("{names}: {e}")]));
            for a in new {
                let f = FileRef { name: a.name, kind: a.kind, note: a.note };
                let r = if storage::write_file(id, &f.name, &a.bytes) { safely(|| assets::load(&f.name, f.kind, a.bytes, epoch)).flatten() } else { Err("there is no space left to save this file.".into()) };
                let _ = tx.send(match r {
                    Ok(()) => News::File(f),
                    Err(e) => News::Bad(format!("{}: {e}", f.name)),
                });
            }
            for b in bad {
                let _ = tx.send(News::Bad(b));
            }
            let _ = tx.send(News::Done);
            ctx.request_repaint();
        });
    }
    pub fn busy(&self) -> bool {
        self.jobs > 0
    }
    /// Opens the system's file picker. Fails with an explanation where there is none.
    pub fn pick(&mut self) -> Result<(), String> {
        open_picker()?;
        self.waiting = true;
        Ok(())
    }
    /// Collects picked and dropped files, and tells what became of them.
    pub fn poll(&mut self) -> Vec<News> {
        #[cfg(not(target_arch = "wasm32"))]
        self.add(self.ctx.input(|i| i.raw.dropped_files.iter().filter_map(|d| Some((d.path().file_name()?.to_string_lossy().into_owned(), d.bytes().ok()?))).collect()));
        #[cfg(not(target_arch = "wasm32"))]
        if self.waiting {
            let now = self.ctx.input(|i| i.time);
            if now >= self.next {
                self.next = now + 0.4;
                if let Some(f) = inbox() {
                    self.waiting = false;
                    self.add(f);
                }
            }
            self.ctx.request_repaint_after(std::time::Duration::from_millis(400));
        }
        #[cfg(target_arch = "wasm32")]
        self.add(web::take());
        let news: Vec<News> = self.rx.try_iter().collect();
        self.jobs -= news.iter().filter(|n| matches!(n, News::Done)).count();
        news
    }
}

/// Reads one finished batch from the inbox folder, where the pickers put copies. Names that start with a dot are unfinished.
#[cfg(not(target_arch = "wasm32"))]
fn inbox() -> Option<Vec<(String, Vec<u8>)>> {
    let d = std::fs::read_dir(storage::dir().join("inbox")).ok()?.flatten().find(|d| !d.file_name().to_string_lossy().starts_with('.'))?.path();
    let l = std::fs::read_dir(&d).ok()?.flatten().filter_map(|f| Some((f.file_name().to_string_lossy().into_owned(), std::fs::read(f.path()).ok()?))).collect();
    let _ = std::fs::remove_dir_all(&d);
    Some(l)
}

#[cfg(target_os = "android")]
fn open_picker() -> Result<(), String> {
    let _ = std::fs::remove_dir_all(storage::dir().join("inbox"));
    crate::link::call_activity(jni::jni_str!("pick")).map_err(|_| "The file picker did not open.".to_string())
}
#[cfg(target_os = "ios")]
fn open_picker() -> Result<(), String> {
    let _ = std::fs::remove_dir_all(storage::dir().join("inbox"));
    crate::ios::pick()
}
#[cfg(target_arch = "wasm32")]
fn open_picker() -> Result<(), String> {
    web::snake_pick();
    Ok(())
}
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
fn open_picker() -> Result<(), String> {
    Err("Drop files onto this window to import them.".into())
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::RefCell;
    use wasm_bindgen::prelude::*;
    type Files = Vec<(String, Vec<u8>)>;
    thread_local!(static GIVEN: RefCell<(Files, bool)> = RefCell::default());
    thread_local!(pub static WAKE: RefCell<Option<egui::Context>> = const { RefCell::new(None) });

    #[wasm_bindgen]
    unsafe extern "C" {
        #[wasm_bindgen(js_namespace = window)]
        pub safe fn snake_pick();
    }
    /// The page hands over picked files one by one; an empty name ends the batch.
    #[wasm_bindgen]
    pub fn give_file(name: &str, bytes: Vec<u8>) {
        GIVEN.with_borrow_mut(|g| if name.is_empty() { g.1 = true } else { g.0.push((name.into(), bytes)) });
        // The app sleeps while nothing happens.
        WAKE.with_borrow(|c| c.iter().for_each(|c| c.request_repaint()));
    }
    pub fn take() -> Files {
        GIVEN.with_borrow_mut(|g| if std::mem::take(&mut g.1) { std::mem::take(&mut g.0) } else { vec![] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates;

    #[test]
    fn picked_files_are_kept_and_found_again() {
        let _turn = assets::TURN.lock();
        let dir = std::env::temp_dir().join(format!("snake-test-{}", std::process::id()));
        let _ = storage::TEST_DIR.set(dir.clone());
        let ctx = egui::Context::default();
        let mut p = templates::create("t", "3D Core");
        let mut i = Importer::new(&ctx, 7, &p);
        // The way a phone's file picker hands them over.
        let batch = storage::dir().join("inbox/1");
        std::fs::create_dir_all(&batch).unwrap();
        std::fs::write(batch.join("Beep: one.wav"), crate::audio::tests::wav(8000, &[500; 800])).unwrap();
        std::fs::write(batch.join("cube.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        std::fs::write(batch.join("broken.fbx"), [0; 64]).unwrap();
        i.waiting = true;
        let settle = |i: &mut Importer, p: &mut Project| {
            let mut bad = vec![];
            for n in 0..200 {
                for x in i.poll() {
                    match x {
                        News::File(f) => p.files.push(f),
                        News::Bad(e) => bad.push(e),
                        News::Done => {}
                    }
                }
                if n > 2 && !i.busy() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            bad
        };
        let bad = settle(&mut i, &mut p);
        assert!(bad.len() == 1 && bad[0].starts_with("broken.fbx"), "{bad:?}");
        assert_eq!(p.files.len(), 2);
        assert!(!batch.exists());
        // Opening the project again loads them from storage.
        let mut i = Importer::new(&ctx, 7, &p);
        assert!(settle(&mut i, &mut p.clone()).is_empty());
        assert!(assets::sound("beep: one").is_some() && assets::model("cube.obj").is_some());
        assert!(storage::copy_files(7, 8) && storage::read_file(8, "cube.obj").is_some());
        storage::delete(8);
        assert!(storage::read_file(8, "cube.obj").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
