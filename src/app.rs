//! Application shell: the Hub, input handling and the built-in touch keyboard.
use crate::editor::Editor;
use crate::link::Link;
use crate::render::{Frame, Renderer};
use crate::style::*;
use crate::{storage, templates};
use egui::{Align2, Color32, Event, FontId, Key, Pos2, Rect, RichText, Sense, TouchPhase, Vec2, pos2, vec2};
use glam::Mat4;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub type SharedRenderer = Arc<Mutex<Renderer>>;

/// Raw input that egui does not expose directly.
#[derive(Default)]
pub struct Io {
    pub touch: bool,
    pub touches: BTreeMap<u64, Pos2>,
    pub keyboard: Keyboard,
    pub gl: Option<SharedRenderer>,
    pub zoom_pref: f32,
}

/// Queues a 3D view for painting.
pub fn paint_3d(ui: &egui::Ui, rect: Rect, io: &Io, frame: Frame) {
    let Some(r) = io.gl.clone() else { return };
    ui.painter().add(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, p| {
            let v = info.viewport_in_pixels();
            if let Ok(mut r) = r.lock() {
                r.draw(p.gl(), &frame, [v.left_px, v.from_bottom_px, v.width_px, v.height_px]);
            }
        })),
    });
}

/// Shows a project's first scene from above.
fn view(ui: &egui::Ui, r: Rect, io: &Io, p: &crate::scene::Project, yaw: f32, dist: f32) {
    let Some(s) = p.scenes.first() else { return };
    let q = crate::scene::euler(glam::Vec3::new(-24.0, yaw, 0.0));
    let m = Mat4::from_rotation_translation(q, q * glam::Vec3::Z * dist - glam::Vec3::Y * 0.5);
    let proj = glam::camera::rh::proj::opengl::perspective(0.8, r.width() / r.height().max(1.0), 0.1, 300.0);
    paint_3d(ui, r, io, Frame::build(&s.objects, &p.materials, &s.env, m.inverse(), proj, glam::Vec3::ZERO, None));
}

/// An on-screen keyboard made for code. It works the same on every phone, and in a rotated page.
pub struct Keyboard {
    pub enabled: bool,
    rect: Rect,
    keys: Vec<(Rect, String)>,
    shift: bool,
    held: Option<(String, f64)>,
    owned: Option<u64>,
    out: Vec<Event>,
}
impl Default for Keyboard {
    fn default() -> Self {
        Self { enabled: false, rect: Rect::NOTHING, keys: vec![], shift: false, held: None, owned: None, out: vec![] }
    }
}
impl Keyboard {
    const ROWS: [&str; 6] = ["1 2 3 4 5 6 7 8 9 0 - + =", "q w e r t y u i o p Del", "a s d f g h j k l Enter", "Shift z x c v b n m , . Up", "( ) { } [ ] ; : \" ' ! & | < >", "_ * / % # Space Left Down Right Done"];
    pub fn visible(&self) -> bool {
        self.rect.is_positive()
    }
    fn press(&mut self, k: &str, now: f64) {
        let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let e = match k {
            "Del" => key(Key::Backspace),
            "Enter" => key(Key::Enter),
            "Left" => key(Key::ArrowLeft),
            "Right" => key(Key::ArrowRight),
            "Up" => key(Key::ArrowUp),
            "Down" => key(Key::ArrowDown),
            "Done" => key(Key::Escape),
            "Shift" => {
                self.shift = !self.shift;
                return;
            }
            "Space" => Event::Text(" ".into()),
            c if self.shift => {
                self.shift = false;
                Event::Text(c.to_uppercase())
            }
            c => Event::Text(c.into()),
        };
        self.out.push(e);
        self.held = Some((k.into(), now + 0.45));
    }
    fn filter(&mut self, raw: &mut egui::RawInput, touch: bool) {
        let now = raw.time.unwrap_or(0.0);
        let mut events = std::mem::take(&mut raw.events);
        events.retain(|e| {
            let (id, pos, start, end) = match e {
                Event::Touch { id, phase, pos, .. } => (id.0, *pos, *phase == TouchPhase::Start, matches!(phase, TouchPhase::End | TouchPhase::Cancel)),
                Event::PointerButton { pos, pressed, .. } => (u64::MAX, *pos, *pressed, !*pressed),
                Event::PointerMoved(pos) => (u64::MAX, *pos, false, false),
                _ => return true,
            };
            let inside = self.rect.contains(pos);
            if start && inside {
                // Touches also arrive as pointer events, so only react to one of them.
                if touch == (id != u64::MAX) {
                    self.owned = Some(id);
                    if let Some((_, k)) = self.keys.iter().find(|(r, _)| r.expand(1.5).contains(pos)).cloned() {
                        self.press(&k, now);
                    }
                }
                return false;
            }
            if end && self.owned == Some(id) {
                self.owned = None;
                self.held = None;
                return false;
            }
            !(inside && (self.owned.is_some() || id == u64::MAX || end))
        });
        if let Some((k, at)) = self.held.clone().filter(|(k, at)| now > *at && matches!(k.as_str(), "Del" | "Left" | "Right" | "Up" | "Down")) {
            self.press(&k, now);
            self.held = Some((k, at.max(now) + 0.06));
        }
        events.append(&mut self.out);
        raw.events = events;
    }
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.keys.clear();
        if !(self.enabled && ui.ctx().egui_wants_keyboard_input()) {
            self.rect = Rect::NOTHING;
            self.held = None;
            return;
        }
        egui::Panel::bottom("keyboard").exact_size(176.0).resizable(false).frame(egui::Frame::new().fill(LINE)).show(ui, |ui| {
            let r = ui.max_rect();
            self.rect = r;
            let h = r.height() / 6.0;
            for (j, row) in Self::ROWS.iter().enumerate() {
                let names: Vec<_> = row.split(' ').collect();
                let w = |k: &str| if k == "Space" { 3.5 } else if k.len() > 1 { 1.5 } else { 1.0 };
                let unit = r.width() / names.iter().map(|k| w(k)).sum::<f32>();
                let mut x = r.left();
                for k in names {
                    let kr = Rect::from_min_size(pos2(x, r.top() + j as f32 * h), vec2(w(k) * unit, h)).shrink(1.5);
                    x += w(k) * unit;
                    let held = self.held.as_ref().is_some_and(|(q, _)| q == k);
                    let fill = if held || (k == "Shift" && self.shift) { ACCENT } else if k.len() > 1 { HEAD } else { BTN };
                    ui.painter().rect_filled(kr, 7.0, fill);
                    let t = if self.shift && k.len() == 1 { k.to_uppercase() } else { k.to_string() };
                    ui.painter().text(kr.center(), Align2::CENTER_CENTER, t, FontId::proportional(if k.len() > 1 { 12.0 } else { 15.0 }), Color32::WHITE);
                    self.keys.push((kr, k.into()));
                }
            }
        });
        if self.held.is_some() {
            ui.ctx().request_repaint();
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Projects,
    New,
    Ai,
    Learn,
}
const KINDS: [Icon; 5] = [Icon::Cube, Icon::Terrain, Icon::Camera, Icon::Material, Icon::Body];

struct Hub {
    thumbs: std::collections::HashMap<u32, Option<crate::scene::Project>>,
    page: Page,
    list: Vec<storage::Entry>,
    pick: usize,
    name: String,
    search: String,
    rename: Option<(u32, String)>,
    delete: Option<u32>,
    preview: Option<(usize, crate::scene::Project)>,
    error: String,
}

pub struct App {
    io: Io,
    hub: Hub,
    editor: Option<Editor>,
    logo: egui::TextureHandle,
    link: Link,
    settle: u8,
}

/// True when the web page has been turned sideways to stay in landscape.
fn rotated() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()).is_some_and(|b| b.has_attribute("data-rotated"));
    #[cfg(not(target_arch = "wasm32"))]
    false
}

impl App {
    /// Which screen is showing, for the simulator test.
    #[cfg(feature = "taps")]
    pub fn screen(&self) -> &'static str {
        match &self.editor {
            None => "hub",
            Some(e) if e.playing() => "game",
            Some(_) => "editor",
        }
    }
    pub fn new(ctx: &egui::Context, gl: Option<Arc<egui_glow::glow::Context>>) -> Self {
        apply(ctx);
        let img = image::load_from_memory(include_bytes!("../assets/logo.png")).expect("embedded logo").to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let logo = ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR);
        let gl = gl.map(|gl| Arc::new(Mutex::new(Renderer::new(&gl))));
        let mut io = Io { gl, zoom_pref: 1.0, touch: cfg!(any(target_os = "android", target_os = "ios")), ..Default::default() };
        io.keyboard.enabled = io.touch;
        let hub = Hub { thumbs: Default::default(), page: Page::Projects, list: storage::list(), pick: 1, name: "My Game".into(), search: String::new(), rename: None, delete: None, preview: None, error: String::new() };
        Self { io, hub, editor: None, logo, link: Link::new(), settle: 4 }
    }

    fn open(&mut self, ctx: &egui::Context, id: u32) {
        match storage::load(id) {
            Some(p) => self.editor = Some(Editor::new(ctx, id, p, self.logo.clone())),
            None => self.hub.error = "That project could not be read.".into(),
        }
    }

    fn hub(&mut self, ui: &mut egui::Ui) {
        let h = &mut self.hub;
        let mut open = None;
        ui.painter().rect_filled(ui.max_rect(), 0.0, LINE);
        let narrow = ui.available_width() < 760.0;
        egui::Panel::left("hub_nav").exact_size(if narrow { 62.0 } else { 196.0 }).resizable(false).show_separator_line(false).frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 14))).show(ui, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
            egui::Image::new(&self.logo).paint_at(ui, Rect::from_min_size(r.min, Vec2::splat(40.0)));
            if !narrow {
                ui.painter().text(r.min + vec2(50.0, 3.0), Align2::LEFT_TOP, "SNAKE", FontId::proportional(17.0), Color32::WHITE);
                ui.painter().text(r.min + vec2(50.0, 21.0), Align2::LEFT_TOP, "ENGINE", FontId::proportional(13.0), ACCENT);
            }
            ui.add_space(12.0);
            for (p, t, i) in [(Page::Projects, "Projects", Icon::Folder), (Page::New, "New project", Icon::Plus), (Page::Ai, "Connect AI", Icon::Globe), (Page::Learn, "Learn", Icon::Book)] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                let on = h.page == p;
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 9.0, if on { SEL } else { BG });
                }
                icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(19.0, 0.0), Vec2::splat(16.0)), i, if on { Color32::WHITE } else { DIM });
                if !narrow {
                    ui.painter().text(r.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, t, FontId::proportional(13.5), if on { Color32::WHITE } else { TXT });
                }
                if resp.clicked() {
                    h.page = p;
                }
            }
            if !narrow {
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| ui.label(RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION"))).size(11.0).color(DIM)));
            }
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).corner_radius(14).outer_margin(egui::Margin { left: 0, right: 8, top: 8, bottom: 8 }).inner_margin(18)).show(ui, |ui| match h.page {
            Page::Projects => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Projects").size(24.0).color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary(ui, "New project", vec2(124.0, 36.0)).clicked() {
                            h.page = Page::New;
                        }
                        if !h.list.is_empty() {
                            ui.add(egui::TextEdit::singleline(&mut h.search).hint_text("Search projects").desired_width(170.0).margin(vec2(10.0, 9.0)));
                        }
                    });
                });
                if !h.error.is_empty() {
                    ui.colored_label(RED, &h.error);
                }
                ui.add_space(10.0);
                if h.list.is_empty() {
                    let r = ui.available_rect_before_wrap();
                    let k = (r.height() * 0.5).min(190.0);
                    egui::Image::new(&self.logo).paint_at(ui, Rect::from_center_size(pos2(r.center().x, r.top() + k * 0.55), Vec2::splat(k)));
                    ui.add_space(k * 1.12);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Build your first game").size(21.0).color(Color32::WHITE));
                        ui.label(RichText::new("Pick a template and press Play. Bean World is a good one to start with.").size(13.0).color(DIM));
                        ui.add_space(6.0);
                        if primary(ui, "Choose a template", vec2(200.0, 38.0)).clicked() {
                            h.page = Page::New;
                        }
                    });
                }
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    let q = h.search.to_lowercase();
                    let list: Vec<_> = h.list.iter().filter(|e| e.name.to_lowercase().contains(&q)).cloned().collect();
                    let cols = ((ui.available_width() + 12.0) / 250.0).floor().max(1.0);
                    let w = (ui.available_width() - 12.0 * (cols - 1.0)) / cols;
                    ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
                    for line in list.chunks(cols as usize) {
                        ui.horizontal(|ui| {
                            for e in line {
                                let (r, resp) = ui.allocate_exact_size(vec2(w, 196.0), Sense::click());
                                ui.painter().rect(r, 12.0, DARK, egui::Stroke::new(1.0, if resp.hovered() { ACCENT } else { HEAD }), egui::StrokeKind::Inside);
                                let pic = Rect::from_min_max(r.min + vec2(6.0, 6.0), pos2(r.right() - 6.0, r.bottom() - 68.0));
                                if ui.is_rect_visible(r) {
                                    let p = h.thumbs.entry(e.id).or_insert_with(|| storage::load(e.id));
                                    if let Some(p) = p {
                                        view(ui, pic, &self.io, p, 25.0, 22.0);
                                        round_mask(ui.painter(), pic, 8.0, DARK);
                                    }
                                }
                                if resp.clicked() {
                                    open = Some(e.id);
                                }
                                let foot = Rect::from_min_max(pos2(r.left() + 12.0, r.bottom() - 60.0), r.max - vec2(8.0, 6.0));
                                ui.scope_builder(egui::UiBuilder::new().max_rect(foot).id_salt(e.id), |ui| {
                                    ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
                                    if let Some((_, n)) = h.rename.as_mut().filter(|r| r.0 == e.id) {
                                        ui.add(egui::TextEdit::singleline(n).desired_width(foot.width() - 12.0));
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.add(egui::Label::new(RichText::new(&e.name).size(14.0).color(Color32::WHITE)).truncate());
                                            ui.label(RichText::new(&e.template).size(11.0).color(DIM));
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        let b = |ui: &mut egui::Ui, t: &str, c: Color32| ui.add(egui::Button::new(RichText::new(t).color(Color32::WHITE)).fill(c).min_size(vec2(44.0, 26.0))).clicked();
                                        if h.delete == Some(e.id) {
                                            if b(ui, "Delete forever", ACCENT) {
                                                storage::delete(e.id);
                                                h.list.retain(|x| x.id != e.id);
                                                storage::save_list(&h.list);
                                            }
                                            if b(ui, "Cancel", BTN) {
                                                h.delete = None;
                                            }
                                        } else if h.rename.as_ref().is_some_and(|r| r.0 == e.id) {
                                            if b(ui, "Save name", ACCENT) {
                                                let n = h.rename.take().map(|r| r.1).unwrap_or_default();
                                                if let Some(mut p) = storage::load(e.id) {
                                                    p.name = n.clone();
                                                    storage::save(e.id, &p);
                                                }
                                                h.list.iter_mut().filter(|x| x.id == e.id).for_each(|x| x.name = n.clone());
                                                storage::save_list(&h.list);
                                            }
                                        } else {
                                            if b(ui, "Open", ACCENT) {
                                                open = Some(e.id);
                                            }
                                            if icon_button(ui, Icon::Script, false, 26.0, "Rename").clicked() {
                                                h.rename = Some((e.id, e.name.clone()));
                                            }
                                            if icon_button(ui, Icon::Copy, false, 26.0, "Copy").clicked() && let Some(p) = storage::load(e.id) {
                                                let id = h.list.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                                                if storage::copy_files(e.id, id) && storage::save(id, &p) {
                                                    h.list.insert(0, storage::Entry { id, name: format!("{} copy", e.name), template: e.template.clone() });
                                                    storage::save_list(&h.list);
                                                }
                                            }
                                            if icon_button(ui, Icon::Trash, false, 26.0, "Delete").clicked() {
                                                h.delete = Some(e.id);
                                            }
                                        }
                                    });
                                });
                            }
                        });
                    }
                });
            }
            Page::New => {
                ui.label(RichText::new("New project").size(24.0).color(Color32::WHITE));
                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    let ht = ui.available_height();
                    let list = vec2((ui.available_width() * 0.46).min(380.0), ht);
                    ui.allocate_ui_with_layout(list, egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (i, (n, d)) in templates::TEMPLATES.iter().enumerate() {
                                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
                                let on = h.pick == i;
                                ui.painter().rect(r, 10.0, if on { SEL } else if resp.hovered() { HEAD } else { DARK }, egui::Stroke::new(1.0, if on { ACCENT } else { HEAD }), egui::StrokeKind::Inside);
                                icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(24.0, 0.0), Vec2::splat(23.0)), KINDS[i], if on { Color32::WHITE } else { tint(KINDS[i]) });
                                ui.painter().text(r.left_top() + vec2(48.0, 11.0), Align2::LEFT_TOP, n, FontId::proportional(14.0), Color32::WHITE);
                                clipped_text(ui, Rect::from_min_max(r.left_top() + vec2(48.0, 30.0), r.right_bottom() - vec2(8.0, 8.0)), d, 11.0, TXT, false);
                                if resp.clicked() {
                                    h.pick = i;
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ht - 90.0).max(60.0)), Sense::hover());
                        if h.preview.as_ref().is_none_or(|p| p.0 != h.pick) {
                            h.preview = Some((h.pick, templates::create("", templates::TEMPLATES[h.pick].0)));
                        }
                        if let Some((_, p)) = &h.preview {
                            view(ui, r, &self.io, p, 25.0 + ui.input(|i| i.time) as f32 * 8.0, 24.0);
                            round_mask(ui.painter(), r, 11.0, BG);
                            ui.ctx().request_repaint();
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Project name");
                            ui.add(egui::TextEdit::singleline(&mut h.name).desired_width(f32::INFINITY).margin(vec2(8.0, 6.0)));
                        });
                        ui.add_space(4.0);
                        let w = ui.available_width();
                        if primary(ui, "Create project", vec2(w, 38.0)).clicked() && !h.name.trim().is_empty() {
                            let t = templates::TEMPLATES[h.pick].0;
                            let p = templates::create(h.name.trim(), t);
                            let id = h.list.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                            h.list.insert(0, storage::Entry { id, name: p.name.clone(), template: t.into() });
                            storage::save_list(&h.list);
                            h.error = if storage::save(id, &p) { String::new() } else { "This device did not let Snake Engine save. Your work will be lost when you close it.".into() };
                            self.editor = Some(Editor::new(ui.ctx(), id, p, self.logo.clone()));
                            h.page = Page::Projects;
                        }
                    });
                });
            }
            Page::Ai => {
                ui.label(RichText::new("Connect AI").size(24.0).color(Color32::WHITE));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.link.panel(ui));
            }
            Page::Learn => {
                ui.label(RichText::new("Learn").size(24.0).color(Color32::WHITE));
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for (t, d) in [
                        ("Move around the Scene", "Drag with one finger to orbit. Use two fingers to pan and pinch to zoom. With a mouse: drag, middle drag and scroll."),
                        ("Add things", "Tap the red + in the Scene. Beans are at the top, then shapes, lights, effects and UI."),
                        ("Change things", "Tap an object, then pick Move, Rotate or Scale and drag its handles. The Inspector shows every value. Drag a number sideways, or tap it to type."),
                        ("Give it behaviour", "Tap Add Component. A Rigidbody makes it fall, a Collider makes it solid, and a Script lets you code it."),
                        ("Write code", "Scripts use Rhai, a small language with Rust-like syntax. start() runs once and update(dt) runs every frame. Help > Scripting Reference lists every call."),
                        ("Public fields", "A line like  let speed = 6.0;  at the top of a script appears in the Inspector. Read it in code as this.speed."),
                        ("Play", "Press the play button in the top bar. Changes made while playing are thrown away when you stop, just like you would expect."),
                    ] {
                        ui.add_space(6.0);
                        ui.label(RichText::new(t).size(14.0).color(Color32::WHITE));
                        ui.label(d);
                    }
                });
            }
        });
        if let Some(id) = open {
            self.open(ui.ctx(), id);
        }
    }
}

/// What each platform's window calls every frame, in this order.
impl App {
    pub fn before(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if rotated() {
            // The page is turned 90 degrees clockwise: map screen points back onto it.
            let h = raw.screen_rect.map_or(ctx.content_rect().height(), |r| r.height());
            let f = |p: &mut Pos2| *p = pos2(p.y, h - p.x);
            for e in &mut raw.events {
                match e {
                    Event::PointerMoved(p) | Event::PointerButton { pos: p, .. } | Event::Touch { pos: p, .. } => f(p),
                    _ => {}
                }
            }
        }
        let io = &mut self.io;
        for e in &raw.events {
            if let Event::Touch { id, phase, pos, .. } = e {
                if !io.touch {
                    io.touch = true;
                    io.keyboard.enabled = true;
                }
                match phase {
                    TouchPhase::Start | TouchPhase::Move => {
                        io.touches.insert(id.0, *pos);
                    }
                    _ => {
                        io.touches.remove(&id.0);
                    }
                }
            }
        }
        if io.keyboard.enabled {
            raw.focused = true;
            io.keyboard.filter(raw, io.touch);
        }
    }

    /// Saves everything now, because the system may close the app at any time after this.
    pub fn pause(&mut self) {
        if let Some(e) = &mut self.editor {
            e.store();
        }
        self.io.touches.clear();
        crate::audio::sleep();
    }

    pub fn after(&mut self, out: &mut egui::FullOutput) {
        if self.io.keyboard.enabled {
            // The app shows its own keyboard, so keep the system one closed.
            out.platform_output.ime = None;
        }
    }

    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let h = ctx.viewport_rect().height() * ctx.zoom_factor();
        let z = if h < 560.0 { (h / 450.0).max(0.55) } else { 1.0 } * self.io.zoom_pref;
        if (ctx.zoom_factor() - z).abs() > 0.01 {
            ctx.set_zoom_factor(z);
            self.settle = 4;
        }
        // The first frames after a change of scale are laid out for the old size.
        if self.settle > 0 {
            self.settle -= 1;
            ctx.request_repaint();
        }
        #[cfg(target_os = "ios")]
        let ui = &mut {
            // Stay clear of the notch.
            let r = ctx.content_rect();
            ui.new_child(egui::UiBuilder::new().max_rect(r))
        };
        #[cfg(target_os = "android")]
        let ui = &mut {
            // Stay clear of the camera cutout.
            let r = ui.max_rect().shrink2(vec2(30.0, 0.0));
            ui.painter().rect_filled(ui.max_rect(), 0.0, LINE);
            ui.new_child(egui::UiBuilder::new().max_rect(r))
        };
        self.io.keyboard.ui(ui);
        self.link.tick(&ctx, self.editor.as_mut(), &mut self.hub.list);
        if let Some(id) = self.link.open.take() {
            if let Some(e) = &mut self.editor {
                e.store();
            }
            self.open(&ctx, id);
        }
        self.link.picture(&ctx, self.editor.as_ref(), &self.io);
        match &mut self.editor {
            Some(e) => {
                if e.ui(ui, &mut self.io, &mut self.link) {
                    self.editor = None;
                    self.hub.list = storage::list();
                    self.hub.thumbs.clear();
                }
            }
            None => self.hub(ui),
        }
        crate::audio::tick(self.editor.as_ref().is_some_and(|e| e.paused()));
        if crate::audio::busy() {
            // Without regular signs of life the sound goes quiet.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

#[cfg(not(target_os = "ios"))]
impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.before(ctx, raw);
    }
    fn output_hook(&mut self, _: &egui::Context, out: &mut egui::FullOutput) {
        self.after(out);
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.frame(ui);
    }
}
