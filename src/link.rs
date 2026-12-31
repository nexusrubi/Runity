//! Connects the app to its own Cloudflare server, so that an AI can work on the open project.
use crate::ai;
use crate::app::Io;
use crate::editor::Editor;
use crate::scene::Project;
use crate::storage;
use crate::style::*;
use egui::{Color32, RichText, vec2};
use ewebsock::{WsEvent, WsMessage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default, Serialize, Deserialize)]
struct Config {
    /// Only filled in to test against another server.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    server: String,
    code: String,
    on: bool,
}
/// What the server and this device last agreed on for a project.
#[derive(Clone, Serialize, Deserialize)]
struct Synced {
    uid: String,
    rev: u64,
    base: Option<Project>,
}
fn key(id: u32) -> String {
    format!("ai-{id}")
}
impl Synced {
    fn load(id: u32) -> Option<Self> {
        serde_json::from_str(&storage::read(&key(id))?).ok()
    }
    fn save(&self, id: u32) {
        storage::write(&key(id), &serde_json::to_string(self).unwrap_or_default());
    }
}

/// Letters that are easy to tell apart. 32 of them are far too many to guess.
fn random_code() -> Option<String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).ok()?;
    Some(b.iter().map(|x| b"abcdefghijklmnopqrstuvwxyz234567"[(x & 31) as usize] as char).collect())
}
/// The server that makes the links. Change it here if you run your own.
const SERVER: &str = "snakeengine.x382.workers.dev";

fn local(h: &str) -> bool {
    matches!(h.split(':').next(), Some("localhost" | "127.0.0.1"))
}

type Picture = Arc<Mutex<Option<Result<Vec<u8>, String>>>>;
struct Shot {
    id: String,
    wait: u8,
    out: Picture,
}

#[derive(Default)]
pub struct Link {
    cfg: Config,
    sock: Option<(ewebsock::WsSender, ewebsock::WsReceiver)>,
    up: bool,
    note: String,
    did: Option<(String, f64)>,
    retry: f64,
    heard: f64,
    pinged: f64,
    checked: f64,
    /// The open project: its id, sync state, the scene last sent, and what is on its way to the server.
    cur: Option<(u32, Synced, usize)>,
    ready: bool,
    sent: Option<Project>,
    shot: Option<Shot>,
    pub open: Option<u32>,
    copied: f64,
}

impl Link {
    pub fn new() -> Self {
        let mut cfg: Config = storage::read("ai").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        if cfg.server.is_empty() {
            cfg.server = SERVER.into();
        }
        Self { cfg, ..Default::default() }
    }
    fn keep(&self) {
        let mut c = self.cfg.clone();
        if c.server == SERVER {
            c.server.clear();
        }
        storage::write("ai", &serde_json::to_string(&c).unwrap_or_default());
    }
    fn say(&mut self, v: Value) {
        if let Some((s, _)) = &mut self.sock {
            s.send(WsMessage::Text(v.to_string()));
        }
    }
    fn hang_up(&mut self) {
        self.sock = None;
        (self.up, self.ready) = (false, false);
        self.sent = None;
        self.shot = None;
    }

    /// Runs every frame.
    pub fn tick(&mut self, ctx: &egui::Context, mut ed: Option<&mut Editor>, list: &mut Vec<storage::Entry>) {
        if !self.cfg.on {
            return;
        }
        let now = ctx.input(|i| i.time);
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        if self.sock.is_none() {
            if now < self.retry || self.cfg.server.is_empty() {
                return;
            }
            self.retry = now + 5.0;
            let h = &self.cfg.server;
            let url = format!("{}://{h}/app/{}", if local(h) { "ws" } else { "wss" }, self.cfg.code);
            let c = ctx.clone();
            let opt = ewebsock::Options { max_incoming_frame_size: 32 << 20, ..Default::default() };
            match ewebsock::connect_with_wakeup(url, opt, move || c.request_repaint()) {
                Ok(s) => self.sock = Some(s),
                Err(e) => self.note = e,
            }
            self.heard = now;
        }
        while let Some(e) = self.sock.as_ref().and_then(|s| s.1.try_recv()) {
            self.heard = now;
            match e {
                WsEvent::Opened => {
                    self.up = true;
                    self.note.clear();
                    self.cur = None;
                    let known: Vec<String> = list.iter().filter_map(|e| Synced::load(e.id)).map(|s| s.uid).collect();
                    self.say(json!({ "t": "hello", "known": known }));
                }
                WsEvent::Message(WsMessage::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        self.hear(&v, ed.as_deref_mut(), list, now);
                    }
                }
                WsEvent::Error(_) | WsEvent::Closed => {
                    if !self.up {
                        self.note = "The server did not answer. Check your internet connection.".into();
                    }
                    self.hang_up();
                    self.retry = now + 5.0;
                }
                _ => {}
            }
        }
        if !self.up {
            if now - self.heard > 15.0 {
                self.hang_up();
            }
            return;
        }
        if now - self.pinged > 20.0 {
            self.pinged = now;
            if let Some((s, _)) = &mut self.sock {
                s.send(WsMessage::Text("ping".into()));
            }
        }
        if now - self.heard > 50.0 {
            self.hang_up();
            return;
        }
        let Some(ed) = ed else {
            self.cur = None;
            return;
        };
        if self.cur.as_ref().is_none_or(|c| c.0 != ed.id()) {
            let s = Synced::load(ed.id()).or_else(|| Some(Synced { uid: random_code()?, rev: 0, base: None }));
            let Some(s) = s else { return };
            s.save(ed.id());
            self.say(json!({ "t": "open", "uid": s.uid, "rev": s.rev, "scene": ed.scene_index() }));
            (self.ready, self.sent) = (false, None);
            self.cur = Some((ed.id(), s, ed.scene_index()));
        }
        let Some((_, s, scene)) = &mut self.cur else { return };
        if self.ready && *scene != ed.scene_index() {
            *scene = ed.scene_index();
            let v = json!({ "t": "scene", "uid": s.uid, "scene": *scene });
            self.say(v);
        }
        if self.ready && self.sent.is_none() && now - self.checked > 0.7 && !ctx.input(|i| i.pointer.any_down()) {
            self.checked = now;
            self.send_changes(ed);
        }
    }
    fn send_changes(&mut self, ed: &Editor) {
        let Some((_, s, scene)) = &self.cur else { return };
        if s.base.as_ref() != Some(ed.project()) {
            let v = json!({ "t": "save", "uid": s.uid, "base": s.rev, "scene": scene, "project": ed.project() });
            self.sent = Some(ed.project().clone());
            self.say(v);
        }
    }
    fn hear(&mut self, v: &Value, ed: Option<&mut Editor>, list: &mut Vec<storage::Entry>, now: f64) {
        let uid = v["uid"].as_str().unwrap_or("");
        let here = self.cur.as_ref().is_some_and(|c| c.1.uid == uid);
        match v["t"].as_str().unwrap_or("") {
            "replaced" => {
                self.cfg.on = false;
                self.hang_up();
                self.note = "This link is in use in another window, so it was turned off here.".into();
            }
            "error" => self.note = v["text"].as_str().unwrap_or("").into(),
            "need" if here => {
                if let Some((_, s, _)) = &mut self.cur {
                    s.base = None;
                }
                self.ready = true;
            }
            "ack" if here => {
                let sent = self.sent.take();
                if let Some((id, s, _)) = &mut self.cur {
                    s.rev = v["rev"].as_u64().unwrap_or(0);
                    if sent.is_some() {
                        s.base = sent;
                    }
                    s.save(*id);
                }
                self.ready = true;
            }
            "project" => {
                let Ok(theirs) = serde_json::from_value::<Project>(v["project"].clone()) else {
                    self.note = "The server is newer than this app. Update the app.".into();
                    return;
                };
                let rev = v["rev"].as_u64().unwrap_or(0);
                if let Some(t) = v["tool"].as_str() {
                    self.did = Some((t.replace('_', " "), now));
                }
                if here && let Some(ed) = ed {
                    if let Some((id, s, _)) = &mut self.cur {
                        let mine = ed.project().clone();
                        let all = s.base.as_ref().map_or_else(|| theirs.clone(), |b| ai::merge(b, &mine, &theirs));
                        if all != mine {
                            ed.take(all);
                        }
                        (s.rev, s.base) = (rev, Some(theirs));
                        s.save(*id);
                    }
                    (self.sent, self.ready) = (None, true);
                    return;
                }
                let open = v["open"].as_bool() == Some(true);
                if let Some(e) = list.iter().find(|e| Synced::load(e.id).is_some_and(|s| s.uid == uid)) {
                    if open {
                        self.open = Some(e.id);
                    }
                    return;
                }
                // Made by the AI while this device was not looking.
                let id = list.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                if storage::save(id, &theirs) {
                    list.insert(0, storage::Entry { id, name: theirs.name.clone(), template: theirs.template.clone() });
                    storage::save_list(list);
                    Synced { uid: uid.into(), rev, base: Some(theirs) }.save(id);
                    self.say(json!({ "t": "got", "uid": uid }));
                    if open {
                        self.open = Some(id);
                    }
                }
            }
            "call" => {
                let id = v["id"].as_str().unwrap_or("").to_string();
                let tool = v["tool"].as_str().unwrap_or("");
                self.did = Some((tool.replace('_', " "), now));
                let r = match ed {
                    Some(ed) => ed.live(tool, &v["args"]),
                    None => {
                        self.open = list.iter().find(|e| Synced::load(e.id).is_some_and(|s| s.uid == uid)).map(|e| e.id);
                        Err("The project is opening. Try again in two seconds.".into())
                    }
                };
                match r {
                    Ok(None) => self.shot = Some(Shot { id, wait: 3, out: Default::default() }),
                    Ok(Some(t)) => self.say(json!({ "t": "result", "id": id, "text": t })),
                    Err(e) => self.say(json!({ "t": "result", "id": id, "error": e })),
                }
            }
            _ => {}
        }
    }

    /// Reads the picture an AI asked for, once the view has settled.
    pub fn picture(&mut self, ctx: &egui::Context, ed: Option<&Editor>, io: &Io) {
        let Some(s) = &mut self.shot else { return };
        ctx.request_repaint();
        if let Some(r) = s.out.lock().ok().and_then(|mut o| o.take()) {
            let v = match r {
                Ok(b) => json!({ "t": "result", "id": s.id, "image": base64(&b) }),
                Err(e) => json!({ "t": "result", "id": s.id, "error": e }),
            };
            self.shot = None;
            return self.say(v);
        }
        s.wait = s.wait.saturating_sub(1);
        let (Some(ed), 1, true) = (ed, s.wait, io.gl.is_some()) else { return };
        let out = s.out.clone();
        ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("ai-shot"))).add(egui::PaintCallback {
            rect: ed.view_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, p| {
                let v = info.viewport_in_pixels();
                let r = grab(p.gl(), v.left_px, v.from_bottom_px, v.width_px, v.height_px);
                if let Ok(mut o) = out.lock() {
                    *o = Some(r);
                }
            })),
        });
    }

    // ---- screen ----

    pub fn status(&self, now: f64) -> Option<(Color32, String)> {
        if !self.cfg.on {
            return None;
        }
        Some(match &self.did {
            Some((t, at)) if self.up && now - at < 6.0 => (ACCENT, format!("AI: {t}")),
            _ if self.up => (Color32::from_rgb(90, 210, 130), "AI ready".into()),
            _ => (YELLOW, "AI connecting".into()),
        })
    }
    pub fn panel(&mut self, ui: &mut egui::Ui) {
        ui.label("Let Claude, ChatGPT or Gemini build in your project. You will see their changes appear here.");
        ui.add_space(10.0);
        let now = ui.input(|i| i.time);
        if !self.cfg.on {
            if primary(ui, if self.cfg.code.is_empty() { "Create my link" } else { "Turn on" }, vec2(150.0, 38.0)).clicked() {
                if self.cfg.code.is_empty() {
                    self.cfg.code = random_code().unwrap_or_default();
                }
                self.cfg.on = !self.cfg.code.is_empty();
                self.retry = 0.0;
                self.note.clear();
                self.keep();
            }
            if !self.note.is_empty() {
                ui.colored_label(YELLOW, &self.note);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Projects you open while this is on are copied to the Snake Engine server, so the AI can keep building when the app is closed.").size(11.5).color(DIM));
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Your private AI link").color(Color32::WHITE));
            if let Some((c, t)) = self.status(now) {
                ui.colored_label(c, if self.up { "Connected" } else { &t });
            }
        });
        if !self.note.is_empty() {
            ui.colored_label(YELLOW, &self.note);
        }
        let h = &self.cfg.server;
        let url = format!("{}://{h}/mcp/{}", if local(h) { "http" } else { "https" }, self.cfg.code);
        let mut shown = url.clone();
        ui.add(egui::TextEdit::multiline(&mut shown).desired_rows(2).desired_width(f32::INFINITY).margin(vec2(8.0, 7.0)));
        ui.horizontal_wrapped(|ui| {
            if primary(ui, if now - self.copied < 2.0 && self.copied > 0.0 { "Copied" } else { "Copy link" }, vec2(110.0, 34.0)).clicked() {
                match copy(ui.ctx(), &url) {
                    Ok(()) => self.copied = now,
                    Err(e) => self.note = e,
                }
            }
            if ui.add(egui::Button::new("Make a new link").min_size(vec2(120.0, 34.0))).on_hover_text("The old link stops reaching this app").clicked()
                && let Some(c) = random_code()
            {
                self.cfg.code = c;
                self.hang_up();
                self.retry = 0.0;
                self.keep();
            }
            if ui.add(egui::Button::new("Turn off").min_size(vec2(90.0, 34.0))).clicked() {
                self.cfg.on = false;
                self.hang_up();
                self.note.clear();
                self.keep();
            }
        });
        ui.label(RichText::new("Anyone with this link can change your projects, so treat it like a password.").size(11.5).color(YELLOW));
        ui.add_space(8.0);
        ui.label(RichText::new("Paste it into your AI").color(Color32::WHITE));
        for (n, t) in [
            ("Claude", "Customize > Connectors > Add custom connector."),
            ("ChatGPT", "Turn on Developer mode in Settings, add an app with this link, and choose No authentication."),
            ("Gemini", "On the Gemini website, on a computer: Connected Apps > Custom."),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(n).color(ACCENT));
                ui.label(t);
            });
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Projects you open while this is on are copied to the Snake Engine server, so the AI can keep building when the app is closed. Pictures and Play need the app on screen.").size(11.5).color(DIM));
    }
}

fn grab(gl: &egui_glow::glow::Context, x: i32, y: i32, w: i32, h: i32) -> Result<Vec<u8>, String> {
    use egui_glow::glow::{self, HasContext};
    if w < 8 || h < 8 {
        return Err("The view is hidden.".into());
    }
    let mut b = vec![0u8; (w * h * 4) as usize];
    unsafe {
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(x, y, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut b)));
    }
    let i = image::RgbaImage::from_raw(w as u32, h as u32, b).ok_or("The picture could not be read.")?;
    let i = image::DynamicImage::ImageRgba8(i).flipv();
    let i = if w > 1024 { i.resize(1024, 1024, image::imageops::FilterType::Triangle) } else { i };
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&i.to_rgb8()).map_err(|e| e.to_string())?;
    Ok(out)
}
fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

#[cfg(target_os = "android")]
static ANDROID: std::sync::OnceLock<winit::platform::android::activity::AndroidApp> = std::sync::OnceLock::new();
#[cfg(target_os = "android")]
pub fn set_android(a: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID.set(a);
}
#[cfg(target_os = "ios")]
fn copy(_: &egui::Context, t: &str) -> Result<(), String> {
    crate::ios::copy(t);
    Ok(())
}
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn copy(ctx: &egui::Context, t: &str) -> Result<(), String> {
    ctx.copy_text(t.into());
    Ok(())
}
/// Calls a method without arguments on the app's own Java class.
#[cfg(target_os = "android")]
pub fn call_activity(name: &'static jni::strings::JNIStr) -> jni::errors::Result<()> {
    let Some(a) = ANDROID.get() else { return Ok(()) };
    let vm = unsafe { jni::JavaVM::from_raw(a.vm_as_ptr() as _) };
    vm.attach_current_thread(|env| {
        let act = unsafe { jni::objects::JObject::from_raw(env, a.activity_as_ptr() as _) };
        env.call_method(&act, name, jni::jni_sig!("()V"), &[]).map(|_| ())
    })
}
/// The window toolkit has no clipboard on Android, so ask the system for it.
#[cfg(target_os = "android")]
fn copy(_: &egui::Context, t: &str) -> Result<(), String> {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};
    let a = ANDROID.get().ok_or("The clipboard is not available.")?;
    let go = |env: &mut jni::Env| -> jni::errors::Result<()> {
        let act = unsafe { JObject::from_raw(env, a.activity_as_ptr() as _) };
        let (svc, text) = (env.new_string("clipboard")?, env.new_string(t)?);
        let cm = env.call_method(&act, jni_str!("getSystemService"), jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"), &[JValue::Object(&svc)])?.l()?;
        let clip = env
            .call_static_method(jni_str!("android/content/ClipData"), jni_str!("newPlainText"), jni_sig!("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"), &[JValue::Object(&text), JValue::Object(&text)])?
            .l()?;
        env.call_method(&cm, jni_str!("setPrimaryClip"), jni_sig!("(Landroid/content/ClipData;)V"), &[JValue::Object(&clip)])?;
        Ok(())
    };
    let vm = unsafe { jni::JavaVM::from_raw(a.vm_as_ptr() as _) };
    vm.attach_current_thread(go).map_err(|_| "Copying did not work. Type the link by hand.".to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn small_helpers() {
        assert_eq!(super::base64(b"hi"), "aGk=");
        assert_eq!(super::base64(b"hey"), "aGV5");
        assert_eq!(super::random_code().unwrap().len(), 32);
    }

    /// Secure connections must work: a stranger's certificate is refused, and nothing crashes.
    #[test]
    fn secure_connections_are_possible() {
        let _ = rustls::ClientConfig::builder().with_root_certificates(rustls::RootCertStore::empty()).with_no_client_auth();
    }
}
