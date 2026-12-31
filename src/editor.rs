//! The editor: menus, toolbar, Hierarchy, Scene and Game views, Inspector, Project, Console, code.
use crate::app::{Io, paint_3d};
use crate::comp;
use crate::game::{self, Game, Input, Level, Log, ParticleSim, push_log};
use crate::link::Link;
use crate::mesh;
use crate::render::Frame;
use crate::scene::*;
use crate::style::*;
use crate::templates::{self, Build};
use crate::files::{Importer, News};
use crate::{assets, audio, storage};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use glam::{Mat4, Quat, Vec3};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Hand,
    Move,
    Rotate,
    Scale,
}
#[derive(Clone, Copy, PartialEq)]
enum Center {
    Scene,
    Game,
    Code,
}
#[derive(Clone, Copy, PartialEq)]
enum Bottom {
    Project,
    Console,
    Animation,
}
#[derive(Clone, Copy, PartialEq)]
enum Win {
    Lighting,
    Settings,
    Build,
    Api,
    Prefs,
    About,
    AddComp,
    Ai,
}
#[derive(Clone, PartialEq)]
enum Asset {
    Scene(usize),
    Script(usize),
    Material(usize),
    Prefab(usize),
    File(usize),
}
#[derive(Clone, Copy, PartialEq)]
enum Folder {
    Scenes,
    Scripts,
    Materials,
    Prefabs,
    Files,
}

struct OrbitCam {
    yaw: f32,
    pitch: f32,
    dist: f32,
    target: Vec3,
    ortho: bool,
}
impl OrbitCam {
    fn matrix(&self) -> Mat4 {
        let q = euler(Vec3::new(self.pitch, self.yaw, 0.0));
        Mat4::from_rotation_translation(q, self.target + q * Vec3::Z * self.dist)
    }
    fn proj(&self, aspect: f32) -> Mat4 {
        if self.ortho {
            let h = self.dist * 0.45;
            glam::camera::rh::proj::opengl::orthographic(-h * aspect, h * aspect, -h, h, -500.0, 1000.0)
        } else {
            glam::camera::rh::proj::opengl::perspective(0.9, aspect, 0.05, 1500.0)
        }
    }
}

/// Projects between world space and the screen.
#[derive(Clone, Copy)]
struct Lens {
    pv: Mat4,
    inv: Mat4,
    r: Rect,
}
impl Lens {
    fn at(&self, p: Vec3) -> Option<Pos2> {
        let c = self.pv * p.extend(1.0);
        (c.w > 0.01).then(|| self.r.center() + vec2(c.x / c.w * self.r.width(), -c.y / c.w * self.r.height()) * 0.5)
    }
    fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let n = (p - self.r.center()) * 2.0 / self.r.size();
        let (a, b) = (self.inv.project_point3(Vec3::new(n.x, -n.y, -1.0)), self.inv.project_point3(Vec3::new(n.x, -n.y, 0.9)));
        (a, (b - a).normalize())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Axis(usize),
    Plane(usize),
    Ring(usize),
    All,
}
struct Drag {
    h: Handle,
    axes: [Vec3; 3],
    /// Value under the pointer when the drag began: distance, point or angle.
    grab: Vec3,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
    pointer: Pos2,
}

#[derive(Default)]
struct Hud {
    joy: Option<(u64, Pos2, Pos2)>,
    look: Option<(u64, Pos2)>,
    jump: Option<u64>,
    fire: Option<u64>,
    seen: HashSet<u64>,
    was: (bool, bool),
}

pub struct Editor {
    id: u32,
    logo: egui::TextureHandle,
    p: Project,
    snap: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    scene: usize,
    sel: Option<Id>,
    asset: Option<Asset>,
    folder: Folder,
    tool: Tool,
    local: bool,
    snapping: bool,
    grid: bool,
    gizmos: bool,
    maximize: bool,
    panels: [bool; 3],
    center: Center,
    bottom: Bottom,
    win: Option<Win>,
    cam: OrbitCam,
    drag: Option<Drag>,
    logs: Vec<Log>,
    show: [bool; 3],
    game: Option<Game>,
    paused: bool,
    step: bool,
    hud: Hud,
    script: usize,
    script_error: Option<(usize, String)>,
    checked: String,
    folded: HashSet<Id>,
    search: String,
    comp_search: String,
    import: String,
    import_msg: String,
    clip: Option<Vec<Object>>,
    anim_t: f32,
    anim_play: bool,
    sim: ParticleSim,
    files: Importer,
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    saved: bool,
    view: Rect,
}

const TAGS: [&str; 6] = ["Untagged", "Player", "Enemy", "Coin", "MainCamera", "Respawn"];

impl Editor {
    pub fn new(ctx: &egui::Context, id: u32, p: Project, logo: egui::TextureHandle) -> Self {
        let mut logs = vec![];
        push_log(&mut logs, Level::Info, format!("Opened {}", p.name), "", 0);
        let folded = p.scenes.iter().flat_map(|s| &s.objects).filter_map(|o| o.parent).collect();
        let files = Importer::new(ctx, id, &p);
        Self {
            id,
            logo,
            files,
            thumbs: HashMap::new(),
            snap: p.clone(),
            p,
            undo: vec![],
            redo: vec![],
            scene: 0,
            sel: None,
            asset: None,
            folder: Folder::Prefabs,
            tool: Tool::Move,
            local: false,
            snapping: false,
            grid: true,
            gizmos: true,
            maximize: true,
            panels: [true, true, false],
            center: Center::Scene,
            bottom: Bottom::Project,
            win: None,
            cam: OrbitCam { yaw: 30.0, pitch: -28.0, dist: 20.0, target: Vec3::new(0.0, 1.0, 0.0), ortho: false },
            drag: None,
            logs,
            show: [true; 3],
            game: None,
            paused: false,
            step: false,
            hud: Hud::default(),
            script: 0,
            script_error: None,
            checked: String::new(),
            folded,
            search: String::new(),
            comp_search: String::new(),
            import: String::new(),
            import_msg: String::new(),
            clip: None,
            anim_t: 0.0,
            anim_play: false,
            sim: ParticleSim::default(),
            saved: true,
            view: Rect::NOTHING,
        }
    }

    // ---- for the AI connection ----

    pub fn id(&self) -> u32 {
        self.id
    }
    pub fn project(&self) -> &Project {
        &self.p
    }
    pub fn scene_index(&self) -> usize {
        self.scene
    }
    #[cfg(feature = "taps")]
    pub fn playing(&self) -> bool {
        self.game.is_some()
    }
    pub fn paused(&self) -> bool {
        self.game.is_some() && self.paused
    }
    pub fn view_rect(&self) -> Rect {
        self.view
    }
    pub fn store(&mut self) {
        self.saved = storage::save(self.id, &self.p);
    }
    /// Loads files that this project lists and the one before did not, for example after Undo.
    fn catch_up(&mut self, before: &Project) {
        self.files.reload(self.p.files.iter().filter(|f| !before.files.contains(f)).cloned().collect());
    }
    /// Shows a changed project from the server. It can be undone like any other change.
    pub fn take(&mut self, p: Project) {
        let old = std::mem::replace(&mut self.p, p);
        self.catch_up(&old);
        self.undo.push(old);
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.snap = self.p.clone();
        self.scene = self.scene.min(self.p.scenes.len() - 1);
        self.script = self.script.min(self.p.scripts.len().saturating_sub(1));
        self.drag = None;
        if self.sel.is_some_and(|s| self.get(s).is_none()) {
            self.sel = None;
        }
        self.store();
    }
    /// Answers an AI that asks about the running app. None means: take a picture.
    pub fn live(&mut self, tool: &str, a: &serde_json::Value) -> Result<Option<String>, String> {
        match tool {
            "play" => {
                let on = a["action"] == "play";
                if on != self.game.is_some() {
                    self.play();
                }
                Ok(Some(if on { "Playing." } else { "Stopped." }.into()))
            }
            "get_console" => {
                let l: Vec<String> = self.all_logs().iter().rev().take(60).rev().map(|l| format!("{}{}{}{}", match l.level { Level::Info => "", Level::Warn => "WARNING ", Level::Error => "ERROR " }, if l.line > 0 { format!("{} line {}: ", l.script, l.line) } else { String::new() }, l.msg, if l.count > 1 { format!(" (x{})", l.count) } else { String::new() })).collect();
                Ok(Some(format!("{}\n{}", if self.game.is_some() { "The game is playing." } else { "The game is stopped." }, if l.is_empty() { "The console is empty.".into() } else { l.join("\n") })))
            }
            "screenshot" => {
                self.win = None;
                match a["view"].as_str() {
                    Some("game") => self.center = Center::Game,
                    None if self.game.is_some() => self.center = Center::Game,
                    _ => self.center = Center::Scene,
                }
                let f = |k: &str| a[k].as_f64().filter(|v| v.abs() < 1e5).map(|v| v as f32);
                if let Some([x, y, z]) = a["look_at"].as_array().map(|v| v.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect::<Vec<_>>()).as_deref() {
                    self.cam.target = Vec3::new(*x, *y, *z);
                }
                if let Some(d) = f("distance") {
                    self.cam.dist = d.clamp(0.5, 400.0);
                }
                if let Some(y) = f("yaw") {
                    self.cam.yaw = y;
                }
                if let Some(p) = f("pitch") {
                    self.cam.pitch = p.clamp(-89.0, 89.0);
                }
                Ok(None)
            }
            _ => Err(format!("This app does not know {tool}. Update the app.")),
        }
    }

    // ---- data helpers ----

    /// Objects being looked at: the live game while playing, otherwise the scene.
    fn objs(&self) -> Vec<Object> {
        match &self.game {
            Some(g) => g.w.borrow().objs.clone(),
            None => self.p.scenes[self.scene].objects.clone(),
        }
    }
    fn env(&self) -> Env {
        self.p.scenes[self.scene].env.clone()
    }
    fn get(&self, id: Id) -> Option<Object> {
        match &self.game {
            Some(g) => g.w.borrow().objs.iter().find(|o| o.id == id).cloned(),
            None => self.p.scenes[self.scene].objects.iter().find(|o| o.id == id).cloned(),
        }
    }
    fn put(&mut self, o: Object) {
        match &self.game {
            Some(g) => g.w.borrow_mut().edit(o),
            None => {
                if let Some(x) = self.p.scenes[self.scene].objects.iter_mut().find(|x| x.id == o.id) {
                    *x = o;
                }
            }
        }
    }
    fn insert(&mut self, mut new: Vec<Object>, parent: Option<Id>, at: Option<Vec3>) {
        if self.game.is_some() {
            push_log(&mut self.logs, Level::Warn, "Stop the game before adding objects.", "", 0);
            return;
        }
        let Some(root) = new.first_mut() else { return };
        root.parent = parent;
        if let Some(p) = at {
            root.pos = p;
        }
        self.sel = Some(root.id);
        self.asset = None;
        if let Some(p) = parent {
            self.folded.remove(&p);
        }
        self.p.scenes[self.scene].objects.extend(new);
        self.center = Center::Scene;
    }
    /// Adds an object built by `f` in front of the scene camera.
    fn create(&mut self, parent: Option<Id>, f: impl FnOnce(&mut Build)) {
        let mut b = Build { objs: vec![], next: self.p.next_id };
        f(&mut b);
        self.p.next_id = b.next;
        let flat = Vec3::new(self.cam.target.x, 0.0, self.cam.target.z).round();
        let at = b.objs.first().map(|o| if parent.is_some() || comp!(o, Ui).is_some() { o.pos } else { o.pos + flat });
        self.insert(b.objs, parent, at);
    }
    fn add_prefab(&mut self, i: usize) {
        let Some(p) = self.p.prefabs.get(i).cloned() else { return };
        let new = instantiate(&p.objects, &mut self.p.next_id);
        let at = new.first().map(|o| o.pos + Vec3::new(self.cam.target.x, 0.0, self.cam.target.z).round());
        let parents: Vec<Id> = new.iter().filter_map(|o| o.parent).collect();
        let bean = p.name.contains("Bean");
        self.insert(new, None, at);
        self.folded.extend(parents);
        if bean {
            self.focus();
            self.cam.dist = 6.0;
        }
    }
    /// Puts an imported model into the scene, at a size and place that make sense.
    fn add_model(&mut self, name: &str) {
        let key = format!("model:{name}");
        let (a, b) = assets::mesh(&key).bounds();
        let (a, b) = if a.is_finite() && b.is_finite() { (a, b) } else { (Vec3::ZERO, Vec3::ONE) };
        let (size, long) = (b - a, (b - a).max_element());
        let clip = assets::model(name).and_then(|m| m.clips.first().map(|c| c.name.clone()));
        let title = name.rsplit_once('.').map_or(name, |n| n.0);
        self.create(None, |b| {
            let mut c = vec![templates::renderer(&key, "")];
            // Rooms and landscapes are walked in, other things are bumped into.
            c.push(Comp::Collider(if long > 12.0 { Collider::new(Shape::Mesh) } else { Collider { center: a + size * 0.5, size: size.max(Vec3::splat(0.001)), ..Collider::new(Shape::Box) } }));
            c.extend(clip.map(|clip| Comp::Motion(Motion { clip, ..Default::default() })));
            b.add(title, [0.0, -a.y, 0.0], c);
        });
        self.focus();
    }
    fn import(&mut self) {
        if let Err(e) = self.files.pick() {
            push_log(&mut self.logs, Level::Warn, e, "", 0);
        }
    }
    /// Takes in files that finished importing.
    fn receive(&mut self) {
        for n in self.files.poll() {
            match n {
                News::File(f) => {
                    self.thumbs.remove(&f.name);
                    let (name, kind) = (f.name.clone(), f.kind);
                    let i = match self.p.files.iter().position(|x| x.name == f.name) {
                        Some(i) => {
                            self.p.files[i] = f;
                            i
                        }
                        None => {
                            self.p.files.push(f);
                            self.p.files.len() - 1
                        }
                    };
                    push_log(&mut self.logs, Level::Info, format!("Imported {name}"), "", 0);
                    if kind == FileKind::Model && self.game.is_none() {
                        self.add_model(&name);
                    } else {
                        (self.panels[2], self.bottom, self.folder) = (true, Bottom::Project, Folder::Files);
                        (self.sel, self.asset) = (None, Some(Asset::File(i)));
                    }
                }
                News::Bad(e) => push_log(&mut self.logs, Level::Error, e, "", 0),
                News::Done => {}
            }
        }
    }
    fn names(&self, kind: FileKind) -> Vec<String> {
        self.p.files.iter().filter(|f| f.kind == kind).map(|f| f.name.clone()).collect()
    }
    fn thumb(&mut self, ctx: &egui::Context, i: usize) -> Option<egui::TextureHandle> {
        let f = &self.p.files[i];
        if f.kind != FileKind::Image {
            return None;
        }
        if !self.thumbs.contains_key(&f.name) {
            let p = assets::thumb(&f.name)?;
            let t = ctx.load_texture(&f.name, egui::ColorImage::from_rgba_unmultiplied(p.size, &p.rgba), egui::TextureOptions::LINEAR);
            self.thumbs.insert(f.name.clone(), Some(t));
        }
        self.thumbs.get(&f.name).cloned().flatten()
    }
    fn tree(&self, id: Id) -> Vec<Object> {
        let objs = self.objs();
        let ids = subtree(&objs, id);
        ids.iter().filter_map(|i| objs.iter().find(|o| o.id == *i).cloned()).collect()
    }
    fn delete(&mut self, id: Id) {
        if self.game.is_none() {
            let ids = subtree(&self.p.scenes[self.scene].objects, id);
            self.p.scenes[self.scene].objects.retain(|o| !ids.contains(&o.id));
            self.sel = None;
        }
    }
    fn duplicate(&mut self, id: Id) {
        let src = self.tree(id);
        let Some(parent) = src.first().map(|o| o.parent) else { return };
        let mut new = instantiate(&src, &mut self.p.next_id);
        new[0].pos.x += 1.0;
        self.insert(new, parent, None);
    }
    fn make_prefab(&mut self, id: Id) {
        let mut objs = self.tree(id);
        let Some(o) = objs.first_mut() else { return };
        o.parent = None;
        let name = unique(&o.name, |n| self.p.prefabs.iter().any(|p| p.name == n));
        self.p.prefabs.push(Prefab { name, objects: objs });
        self.folder = Folder::Prefabs;
        self.bottom = Bottom::Project;
        self.asset = Some(Asset::Prefab(self.p.prefabs.len() - 1));
    }
    fn new_script(&mut self) -> String {
        let name = unique("NewScript", |n| self.p.scripts.iter().any(|s| s.name == n));
        self.p.scripts.push(Script { name: name.clone(), code: templates::NEW_SCRIPT.into() });
        self.open_script(self.p.scripts.len() - 1);
        name
    }
    fn open_script(&mut self, i: usize) {
        self.script = i;
        self.center = Center::Code;
        self.folder = Folder::Scripts;
        self.checked.clear();
    }
    fn open_scene(&mut self, i: usize) {
        self.stop();
        self.scene = i;
        self.sel = None;
        self.asset = None;
        self.center = Center::Scene;
    }
    fn new_scene(&mut self) {
        let name = unique("Scene", |n| self.p.scenes.iter().any(|s| s.name == n));
        let mut s = templates::create("", "3D Core").scenes.remove(0);
        s.objects = instantiate(&s.objects, &mut self.p.next_id);
        s.name = name;
        self.p.scenes.push(s);
        self.open_scene(self.p.scenes.len() - 1);
    }
    fn save(&mut self) {
        self.saved = storage::save(self.id, &self.p);
        if !self.saved {
            push_log(&mut self.logs, Level::Error, "Could not save. Storage may be full or blocked.", "", 0);
        }
    }
    fn play(&mut self) {
        if self.game.is_some() {
            return self.stop();
        }
        self.logs.clear();
        audio::stop_all();
        self.game = Some(Game::new(&self.p, self.scene));
        self.paused = false;
        self.hud = Hud::default();
        self.center = Center::Game;
    }
    fn stop(&mut self) {
        if self.game.take().is_some() {
            audio::stop_all();
            self.center = Center::Scene;
            if self.sel.is_some_and(|s| self.get(s).is_none()) {
                self.sel = None;
            }
        }
    }
    fn focus(&mut self) {
        let objs = self.objs();
        if let Some(i) = self.sel.and_then(|s| objs.iter().position(|o| o.id == s)) {
            let (s, _, t) = world_matrices(&objs)[i].0.to_scale_rotation_translation();
            self.cam.target = t;
            self.cam.dist = (s.abs().max_element() * 3.0).clamp(4.0, 60.0);
            if let Some(r) = comp!(objs[i], Mesh).filter(|m| m.mesh.starts_with("model:")) {
                let (a, b) = assets::mesh(&r.mesh).bounds();
                if a.is_finite() && b.is_finite() {
                    self.cam.target = world_matrices(&objs)[i].0.transform_point3((a + b) * 0.5);
                    self.cam.dist = ((b - a) * s.abs()).length().mul_add(1.6, 0.0).clamp(0.6, 300.0);
                }
            }
        }
    }
    fn history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(p) = from.pop() {
            let old = std::mem::replace(&mut self.p, p);
            to.push(old.clone());
            self.catch_up(&old);
            self.snap = self.p.clone();
            self.scene = self.scene.min(self.p.scenes.len() - 1);
            self.script = self.script.min(self.p.scripts.len().saturating_sub(1));
            self.asset = None;
            if self.sel.is_some_and(|s| self.get(s).is_none()) {
                self.sel = None;
            }
            self.save();
        }
    }

    // ---- main layout ----

    /// Draws the editor. Returns true when the user goes back to the Hub.
    pub fn ui(&mut self, ui: &mut Ui, io: &mut Io, link: &mut Link) -> bool {
        let ctx = ui.ctx().clone();
        let mut exit = false;
        if !ctx.egui_wants_keyboard_input() && self.center != Center::Code {
            use egui::Key;
            let k = ctx.input(|i| {
                let c = i.modifiers.command;
                [i.key_pressed(Key::Q), i.key_pressed(Key::W) && !c, i.key_pressed(Key::E), i.key_pressed(Key::R), i.key_pressed(Key::F), i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace), c && i.key_pressed(Key::D), c && i.key_pressed(Key::Z) && !i.modifiers.shift, c && (i.key_pressed(Key::Y) || i.key_pressed(Key::Z) && i.modifiers.shift)]
            });
            if self.game.is_none() {
                for (n, t) in [Tool::Hand, Tool::Move, Tool::Rotate, Tool::Scale].into_iter().enumerate() {
                    if k[n] {
                        self.tool = t;
                    }
                }
                if k[4] {
                    self.focus();
                }
                if let Some(s) = self.sel {
                    if k[5] {
                        self.delete(s);
                    } else if k[6] {
                        self.duplicate(s);
                    }
                }
                if k[7] || k[8] {
                    self.history(k[7]);
                }
            }
        }
        self.receive();
        self.tick(&ctx, io);

        let full = self.game.is_some() && self.maximize && self.center == Center::Game;
        // Give the space to what is being typed while the keyboard is open.
        let typing = io.keyboard.visible();
        let coding = self.center == Center::Code && (typing || ui.available_width() < 1150.0);
        let small = ui.available_height() < 560.0;
        let card = |m: egui::Margin| egui::Frame::new().fill(BG).corner_radius(11).outer_margin(m);
        if !full {
            ui.painter().rect_filled(ui.max_rect(), 0.0, LINE);
            egui::Panel::top("bar").exact_size(42.0).resizable(false).show_separator_line(false).frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 5))).show(ui, |ui| exit = self.top_bar(ui, io, link));
            let w = ui.available_width();
            if self.panels[1] && !coding {
                egui::Panel::right("inspector").show_separator_line(false).default_size((w * 0.26).clamp(236.0, 340.0)).size_range(200.0..=w * 0.45).frame(card(egui::Margin { left: 2, right: 6, top: 0, bottom: 6 })).show(ui, |ui| self.inspector(ui));
            }
            if self.panels[0] && !coding {
                egui::Panel::left("hierarchy").show_separator_line(false).default_size((w * 0.17).clamp(164.0, 250.0)).size_range(130.0..=w * 0.35).frame(card(egui::Margin { left: 6, right: 2, top: 0, bottom: 6 })).show(ui, |ui| self.hierarchy(ui, io));
            }
            if self.panels[2] && !typing {
                let h = ui.available_height();
                egui::Panel::bottom("bottom").show_separator_line(false).default_size(h * if small { 0.45 } else { 0.34 }).size_range(90.0..=h * 0.75).frame(card(egui::Margin { left: 4, right: 4, top: 2, bottom: 6 })).show(ui, |ui| self.bottom_panel(ui, io));
            }
        }
        let edge = if full { egui::Margin::ZERO } else { egui::Margin { left: 4, right: 4, top: 0, bottom: 6 } };
        egui::CentralPanel::default().frame(card(edge)).show(ui, |ui| {
            let r = ui.max_rect();
            self.view = r;
            match self.center {
                Center::Scene => self.scene_view(ui, io),
                Center::Game => self.game_view(ui, io),
                Center::Code => self.code_view(ui),
            }
            if full {
                let b = Rect::from_min_size(pos2(r.right() - 122.0, r.top() + 10.0), vec2(112.0, 38.0));
                float_bar(ui, b, false, |ui| self.transport(ui));
            } else {
                round_mask(ui.painter(), r, 11.0, LINE);
            }
        });
        self.windows(&ctx, io, link);
        if self.files.busy() {
            let r = Rect::from_center_size(pos2(self.view.center().x, self.view.top() + 28.0), vec2(150.0, 34.0));
            egui::Area::new(egui::Id::unique("busy")).fixed_pos(r.min).order(egui::Order::Foreground).show(&ctx, |ui| {
                float_bar(ui, r, false, |ui| {
                    ui.add_space(6.0);
                    ui.spinner();
                    ui.label(RichText::new("Loading files").color(Color32::WHITE));
                });
            });
        }

        // Record one undo step when an edit is finished, and save it.
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        if self.game.is_none() && !busy && self.p != self.snap {
            let old = std::mem::replace(&mut self.snap, self.p.clone());
            self.undo.push(old);
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.save();
        }
        if exit {
            self.stop();
            audio::stop_all();
            self.save();
            let mut l = storage::list();
            l.iter_mut().filter(|e| e.id == self.id).for_each(|e| e.name = self.p.name.clone());
            storage::save_list(&l);
        }
        exit
    }

    /// The one bar at the top: menus, views, play controls, history and panel switches.
    fn top_bar(&mut self, ui: &mut Ui, io: &mut Io, link: &Link) -> bool {
        let r = ui.max_rect();
        let mut exit = false;
        ui.horizontal_centered(|ui| {
            let (l, home) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
            if home.on_hover_text("Back to projects").clicked() {
                exit = true;
            }
            egui::Image::new(&self.logo).paint_at(ui, l.shrink(3.0));
            if r.width() >= 1400.0 {
                egui::MenuBar::new().ui(ui, |ui| exit |= self.menu_items(ui, io));
            } else {
                let b = ui.scope(|ui| {
                    ui.spacing_mut().button_padding = vec2(9.0, 7.0);
                    ui.menu_button("      ", |ui| exit |= self.menu_items(ui, io)).response
                });
                icon(ui.painter(), Rect::from_center_size(b.inner.rect.center(), Vec2::splat(17.0)), Icon::Menu, TXT);
            }
            ui.add_space(4.0);
            for (c, n, i) in [(Center::Scene, "Scene", Icon::Scene), (Center::Game, "Game", Icon::Play), (Center::Code, "Code", Icon::Script)] {
                let on = self.center == c;
                let (q, resp) = ui.allocate_exact_size(vec2(68.0, 32.0), Sense::click());
                if on || resp.hovered() {
                    ui.painter().rect_filled(q, 8.0, if on { HEAD } else { BG });
                }
                if on {
                    ui.painter().rect_filled(Rect::from_center_size(pos2(q.center().x, q.bottom() - 2.0), vec2(26.0, 2.5)), 1.5, ACCENT);
                }
                let col = if on { Color32::WHITE } else { DIM };
                icon(ui.painter(), Rect::from_center_size(q.left_center() + vec2(16.0, 0.0), Vec2::splat(13.0)), i, col);
                ui.painter().text(q.left_center() + vec2(27.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.5), col);
                if resp.clicked() {
                    self.center = c;
                }
            }
        });
        let mid = Rect::from_center_size(r.center(), vec2(112.0, 38.0));
        float_bar(ui, mid, false, |ui| self.transport(ui));
        let end = Rect::from_min_max(pos2(r.center().x + 70.0, r.top()), r.right_bottom());
        ui.scope_builder(egui::UiBuilder::new().max_rect(end).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            for (i, ic, n) in [(1, Icon::Right, "Inspector"), (2, Icon::Bottom, "Project and Console"), (0, Icon::Left, "Hierarchy")] {
                let b = icon_button(ui, ic, self.panels[i], 30.0, n);
                if b.clicked() {
                    self.panels[i] = !self.panels[i];
                }
                let errors = self.all_logs().iter().filter(|l| l.level == Level::Error).count();
                if i == 2 && errors > 0 {
                    ui.painter().circle_filled(b.rect.right_top() + vec2(-4.0, 5.0), 4.0, RED);
                }
            }
            ui.add_space(6.0);
            for (back, ic, n, on) in [(false, Icon::Redo, "Redo", !self.redo.is_empty()), (true, Icon::Undo, "Undo", !self.undo.is_empty())] {
                ui.add_enabled_ui(on && self.game.is_none(), |ui| {
                    if icon_button(ui, ic, false, 30.0, n).clicked() {
                        self.history(back);
                    }
                });
            }
            if let Some((c, t)) = link.status(ui.input(|i| i.time)).filter(|_| ui.available_width() > 70.0) {
                if ui.add(egui::Label::new(RichText::new(t).size(11.0).color(c)).truncate().sense(Sense::click())).clicked() {
                    self.win = Some(Win::Ai);
                }
            } else if ui.available_width() > 90.0 {
                let t = if self.saved { "Saved" } else { "Not saved" };
                ui.label(RichText::new(t).size(11.0).color(if self.saved { DIM } else { RED }));
            }
        });
        exit
    }

    fn transport(&mut self, ui: &mut Ui) {
        let on = self.game.is_some();
        let (r, resp) = ui.allocate_exact_size(vec2(38.0, 30.0), Sense::click());
        ui.painter().rect_filled(r, 8.0, if on { Color32::WHITE } else { ACCENT });
        icon(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(15.0)), if on { Icon::Stop } else { Icon::Play }, if on { ACCENT } else { Color32::WHITE });
        if resp.on_hover_text("Play").clicked() {
            self.play();
        }
        if icon_button(ui, Icon::Pause, self.paused, 25.0, "Pause").clicked() {
            self.paused = !self.paused;
        }
        if icon_button(ui, Icon::Step, false, 25.0, "Step one frame").clicked() {
            (self.paused, self.step) = (true, true);
        }
    }

    fn menu_items(&mut self, ui: &mut Ui, io: &mut Io) -> bool {
        let mut exit = false;
        let item = |ui: &mut Ui, t: &str| ui.add(egui::Button::new(t).min_size(vec2(170.0, 27.0))).clicked();
            ui.menu_button("File", |ui| {
                if item(ui, "New Scene") {
                    self.new_scene();
                }
                ui.menu_button("Open Scene", |ui| {
                    for i in 0..self.p.scenes.len() {
                        if item(ui, &self.p.scenes[i].name.clone()) {
                            self.open_scene(i);
                        }
                    }
                });
                if item(ui, "Save Project") {
                    self.save();
                }
                ui.separator();
                if item(ui, "Build Settings...") {
                    self.win = Some(Win::Build);
                }
                ui.separator();
                if item(ui, "Exit to Hub") {
                    exit = true;
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui.add_enabled(!self.undo.is_empty() && self.game.is_none(), egui::Button::new("Undo").min_size(vec2(170.0, 24.0))).clicked() {
                    self.history(true);
                }
                if ui.add_enabled(!self.redo.is_empty() && self.game.is_none(), egui::Button::new("Redo").min_size(vec2(170.0, 24.0))).clicked() {
                    self.history(false);
                }
                ui.separator();
                if let Some(s) = self.sel {
                    if item(ui, "Copy") {
                        self.clip = Some(self.tree(s));
                    }
                    if item(ui, "Duplicate") {
                        self.duplicate(s);
                    }
                    if item(ui, "Delete") {
                        self.delete(s);
                    }
                    if item(ui, "Frame Selected") {
                        self.focus();
                    }
                }
                if self.clip.is_some() && item(ui, "Paste") {
                    let new = instantiate(self.clip.as_ref().unwrap(), &mut self.p.next_id);
                    self.insert(new, None, None);
                }
                ui.separator();
                if item(ui, "Play") {
                    self.play();
                }
                if item(ui, "Project Settings...") {
                    self.win = Some(Win::Settings);
                }
                if item(ui, "Preferences...") {
                    self.win = Some(Win::Prefs);
                }
            });
            ui.menu_button("Assets", |ui| {
                ui.menu_button("Create", |ui| self.create_asset_menu(ui));
                if self.sel.is_some() && item(ui, "Prefab From Selection") {
                    self.make_prefab(self.sel.unwrap());
                }
                if item(ui, "Import Files...") {
                    self.import();
                }
                if item(ui, "Import Project Code...") {
                    self.win = Some(Win::Build);
                }
            });
            ui.menu_button("GameObject", |ui| self.object_menu(ui));
            ui.menu_button("Component", |ui| {
                if self.sel.is_none() {
                    ui.label("Select an object first");
                } else if item(ui, "Add...") {
                    self.win = Some(Win::AddComp);
                }
                if let Some(mut o) = self.sel.and_then(|s| self.get(s)) {
                    for cat in ["Mesh", "Physics", "Rendering", "Effects", "Audio", "UI", "Scripts"] {
                        ui.menu_button(cat, |ui| {
                            for (_, n, c) in self.catalog().into_iter().filter(|c| c.0 == cat) {
                                if item(ui, &n) {
                                    o.comps.push(c);
                                    self.put(o.clone());
                                }
                            }
                        });
                    }
                }
            });
            ui.menu_button("Window", |ui| {
                for (i, n) in ["Hierarchy", "Inspector", "Project and Console"].iter().enumerate() {
                    ui.checkbox(&mut self.panels[i], *n);
                }
                ui.separator();
                if item(ui, "Lighting") {
                    self.win = Some(Win::Lighting);
                }
                if item(ui, "Animation") {
                    (self.panels[2], self.bottom) = (true, Bottom::Animation);
                }
                if item(ui, "Console") {
                    (self.panels[2], self.bottom) = (true, Bottom::Console);
                }
                if item(ui, "Reset Layout") {
                    self.panels = [true, true, false];
                    ui.ctx().memory_mut(|m| m.reset_areas());
                    io.zoom_pref = 1.0;
                }
            });
            ui.menu_button("Help", |ui| {
                if item(ui, "Connect AI") {
                    self.win = Some(Win::Ai);
                }
                if item(ui, "Scripting Reference") {
                    self.win = Some(Win::Api);
                }
                if item(ui, "About Snake Engine") {
                    self.win = Some(Win::About);
                }
            });
        exit
    }

    fn object_menu(&mut self, ui: &mut Ui) {
        let item = |ui: &mut Ui, t: &str| ui.add(egui::Button::new(t).min_size(vec2(150.0, 27.0))).clicked();
        for n in ["Bean", "Player Bean"] {
            if let Some(i) = self.p.prefabs.iter().position(|p| p.name == n)
                && item(ui, n)
            {
                self.add_prefab(i);
            }
        }
        if item(ui, "Import File...") {
            self.import();
        }
        let models = self.names(FileKind::Model);
        if !models.is_empty() {
            ui.menu_button("My Models", |ui| {
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| for m in models {
                    if item(ui, &m) {
                        self.add_model(&m);
                    }
                });
            });
        }
        ui.separator();
        if item(ui, "Create Empty") {
            self.create(None, |b| { b.add("GameObject", [0.0; 3], vec![]); });
        }
        if let Some(s) = self.sel
            && item(ui, "Create Empty Child")
        {
            self.create(Some(s), |b| { b.add("GameObject", [0.0; 3], vec![]); });
        }
        ui.menu_button("3D Object", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| for m in mesh::PRIMITIVES {
                if item(ui, m) {
                    let y = match m {
                        "Plane" => 0.0,
                        "Capsule" | "Cylinder" => 1.0,
                        _ => 0.5,
                    };
                    self.create(None, |b| { b.solid(m, m, "Default", [0.0, y, 0.0], [1.0; 3]); });
                }
            });
            ui.separator();
            if item(ui, "Terrain") {
                self.create(None, |b| { b.add("Terrain", [0.0; 3], vec![Comp::Terrain(Terrain::default()), Comp::Collider(Collider::new(Shape::Mesh))]); });
            }
        });
        ui.menu_button("Prefabs", |ui| {
            for i in 0..self.p.prefabs.len() {
                if item(ui, &self.p.prefabs[i].name.clone()) {
                    self.add_prefab(i);
                }
            }
        });
        ui.menu_button("Effects", |ui| {
            if item(ui, "Particle System") {
                self.create(None, |b| { b.add("Particle System", [0.0; 3], vec![Comp::Particles(Particles::default())]); });
            }
        });
        if item(ui, "Audio Source") {
            let sound = self.names(FileKind::Sound).into_iter().next().unwrap_or_default();
            self.create(None, |b| { b.add("Audio Source", [0.0; 3], vec![Comp::Audio(AudioSource { sound, ..Default::default() })]); });
        }
        ui.menu_button("Light", |ui| {
            for k in [LightKind::Directional, LightKind::Point, LightKind::Spot] {
                if item(ui, &format!("{k:?} Light")) {
                    self.create(None, |b| {
                        let o = b.add(&format!("{k:?} Light"), [0.0, 3.0, 0.0], vec![Comp::Light(Light::new(k))]);
                        if k != LightKind::Point {
                            o.rot.x = if k == LightKind::Spot { -90.0 } else { -50.0 };
                        }
                    });
                }
            }
        });
        ui.menu_button("UI", |ui| {
            for k in [UiKind::Text, UiKind::Button, UiKind::Panel, UiKind::Bar] {
                if item(ui, &format!("{k:?}")) {
                    self.create(None, |b| { b.add(&format!("{k:?}"), [0.0; 3], vec![Comp::Ui(UiElement::new(k))]); });
                    self.center = Center::Game;
                }
            }
        });
        if item(ui, "Camera") {
            self.create(None, |b| { b.add("Camera", [0.0, 2.0, 6.0], vec![Comp::Camera(Camera::default())]); });
        }
        if let Some(mut o) = self.sel.and_then(|s| self.get(s)) {
            ui.separator();
            if item(ui, "Move To View") {
                o.pos = self.cam.target;
                self.put(o.clone());
            }
            if item(ui, "Align With View") {
                let (_, r, t) = self.cam.matrix().to_scale_rotation_translation();
                (o.pos, o.rot) = (t, to_euler(r));
                self.put(o);
            }
        }
    }

    fn create_asset_menu(&mut self, ui: &mut Ui) {
        let item = |ui: &mut Ui, t: &str| ui.add(egui::Button::new(t).min_size(vec2(130.0, 24.0))).clicked();
        if item(ui, "Script") {
            self.new_script();
        }
        if item(ui, "Material") {
            let name = unique("New Material", |n| self.p.materials.iter().any(|m| m.name == n));
            self.p.materials.push(Material::new(&name, [0.8; 3], 0.0, 0.5, Texture::None));
            self.folder = Folder::Materials;
            self.asset = Some(Asset::Material(self.p.materials.len() - 1));
            self.sel = None;
        }
        if item(ui, "Scene") {
            self.new_scene();
            self.folder = Folder::Scenes;
        }
    }

    fn all_logs(&self) -> Vec<Log> {
        let mut l = self.logs.clone();
        if let Some(g) = &self.game {
            l.extend(g.w.borrow().logs.iter().cloned());
        }
        l
    }

    // ---- hierarchy ----

    fn hierarchy(&mut self, ui: &mut Ui, io: &Io) {
        let mut one = 0;
        tab_strip(ui, &[(0, "Hierarchy", Icon::Folder)], &mut one);
        ui.horizontal(|ui| {
            ui.add_space(3.0);
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search objects").margin(vec2(8.0, 5.0)).desired_width(ui.available_width() - 8.0));
        });
        let objs = self.objs();
        let mut act: Option<(u8, Id)> = None;
        let mut moved: Option<(Id, Option<Id>)> = None;
        egui::ScrollArea::vertical().auto_shrink(false).id_salt("tree").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // The scene itself is the first row; dropping on it removes the parent.
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
            icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(12.0, 0.0), Vec2::splat(14.0)), Icon::Scene, ACCENT);
            ui.painter().text(r.left_center() + vec2(24.0, 0.0), Align2::LEFT_CENTER, &self.p.scenes[self.scene].name, FontId::proportional(12.0), Color32::WHITE);
            if resp.clicked() {
                self.sel = None;
                self.asset = Some(Asset::Scene(self.scene));
            }
            if let Some(p) = resp.dnd_release_payload::<Id>() {
                moved = Some((*p, None));
            }
            let mut rows: Vec<(usize, usize)> = vec![];
            let q = self.search.to_lowercase();
            if q.is_empty() {
                let known: HashSet<Id> = objs.iter().map(|o| o.id).collect();
                let mut kids: HashMap<Option<Id>, Vec<usize>> = HashMap::new();
                for (i, o) in objs.iter().enumerate() {
                    kids.entry(o.parent.filter(|p| known.contains(p))).or_default().push(i);
                }
                let mut stack: Vec<(usize, usize)> = kids.get(&None).map(|v| v.iter().rev().map(|i| (*i, 0)).collect()).unwrap_or_default();
                while let Some((i, d)) = stack.pop() {
                    rows.push((i, d));
                    if !self.folded.contains(&objs[i].id) && d < 32 {
                        stack.extend(kids.get(&Some(objs[i].id)).into_iter().flatten().rev().map(|k| (*k, d + 1)));
                    }
                }
            } else {
                rows = objs.iter().enumerate().filter(|(_, o)| o.name.to_lowercase().contains(&q)).map(|(i, _)| (i, 0)).collect();
            }
            for (i, d) in rows {
                let o = &objs[i];
                let sense = if io.touch { Sense::click() } else { Sense::click_and_drag() };
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), sense);
                let on = self.sel == Some(o.id);
                if on || resp.hovered() {
                    let q = r.shrink2(vec2(4.0, 1.0));
                    ui.painter().rect_filled(q, 6.0, if on { SEL } else { HEAD });
                    if on {
                        ui.painter().rect_filled(Rect::from_min_size(q.left_top() + vec2(0.0, 5.0), vec2(3.0, q.height() - 10.0)), 1.5, ACCENT);
                    }
                }
                let x = r.left() + 16.0 + d as f32 * 12.0;
                if objs.iter().any(|c| c.parent == Some(o.id)) {
                    let c = pos2(x - 6.0, r.center().y);
                    let v = if self.folded.contains(&o.id) { vec![c + vec2(-2.5, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.5, 4.0)] } else { vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.0)] };
                    ui.painter().add(egui::Shape::convex_polygon(v, DIM, Stroke::NONE));
                }
                let c = if !o.active { DIM } else if on { Color32::WHITE } else { TXT };
                icon(ui.painter(), Rect::from_center_size(pos2(x + 8.0, r.center().y), Vec2::splat(14.0)), object_icon(o), if o.active { tint(object_icon(o)) } else { DIM });
                clipped_text(ui, Rect::from_min_max(pos2(x + 18.0, r.top()), r.max), &o.name, 12.0, c, false);
                if resp.clicked() {
                    let on_arrow = resp.interact_pointer_pos().is_some_and(|p| p.x < x);
                    if on_arrow {
                        if !self.folded.remove(&o.id) {
                            self.folded.insert(o.id);
                        }
                    } else {
                        self.sel = Some(o.id);
                        self.asset = None;
                    }
                }
                if resp.double_clicked() {
                    act = Some((0, o.id));
                }
                if !io.touch {
                    resp.dnd_set_drag_payload(o.id);
                    if resp.dnd_hover_payload::<Id>().is_some() {
                        ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
                    }
                    if let Some(p) = resp.dnd_release_payload::<Id>() {
                        moved = Some((*p, Some(o.id)));
                    }
                }
                resp.context_menu(|ui| {
                    for (k, n) in ["Frame", "Duplicate", "Copy", "Create Empty Child", "Make Prefab", "Delete"].iter().enumerate() {
                        if ui.add(egui::Button::new(*n).min_size(vec2(130.0, 24.0))).clicked() {
                            act = Some((k as u8, o.id));
                        }
                    }
                });
            }
        });
        if let Some((a, b)) = moved {
            self.reparent(a, b);
        }
        if let Some((k, id)) = act {
            self.sel = Some(id);
            match k {
                0 => self.focus(),
                1 => self.duplicate(id),
                2 => self.clip = Some(self.tree(id)),
                3 => self.create(Some(id), |b| { b.add("GameObject", [0.0; 3], vec![]); }),
                4 => self.make_prefab(id),
                _ => self.delete(id),
            }
        }
    }

    /// Changes the parent of an object while keeping it in the same place.
    fn reparent(&mut self, id: Id, parent: Option<Id>) {
        let objs = self.objs();
        if self.game.is_some() || parent.is_some_and(|p| subtree(&objs, id).contains(&p)) {
            return;
        }
        let (ws, ix) = (world_matrices(&objs), index(&objs));
        let Some(&i) = ix.get(&id) else { return };
        let pw = parent.and_then(|p| ix.get(&p)).map_or(Mat4::IDENTITY, |&p| ws[p].0);
        let (s, r, t) = (pw.inverse() * ws[i].0).to_scale_rotation_translation();
        let mut o = objs[i].clone();
        (o.parent, o.pos, o.rot, o.scale) = (parent, t, to_euler(r), s);
        self.put(o);
    }

    // ---- scene view ----

    fn scene_view(&mut self, ui: &mut Ui, io: &mut Io) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let objs = self.objs();
        let cm = self.cam.matrix();
        let (view, proj) = (cm.inverse(), self.cam.proj(rect.width() / rect.height().max(1.0)));
        let lens = Lens { pv: proj * view, inv: (proj * view).inverse(), r: rect };
        let ws = world_matrices(&objs);
        let picked = self.sel.and_then(|s| objs.iter().position(|o| o.id == s));

        // Orientation gizmo in the corner.
        let oc = rect.right_top() + vec2(-44.0, 46.0);
        let pointer = resp.interact_pointer_pos();
        if resp.clicked() && let Some(p) = pointer && (p - oc).length() < 40.0 {
            let mut hit = false;
            for (i, d) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                for s in [1.0, -1.0] {
                    let v = view.transform_vector3(d * s) * 28.0;
                    if (p - (oc + vec2(v.x, -v.y))).length() < 10.0 {
                        (self.cam.yaw, self.cam.pitch) = [[(90.0, 0.0), (-90.0, 0.0)], [(0.0, -89.9), (0.0, 89.9)], [(0.0, 0.0), (180.0, 0.0)]][i][(s < 0.0) as usize];
                        hit = true;
                    }
                }
            }
            if !hit {
                self.cam.ortho = !self.cam.ortho;
            }
        } else if resp.clicked() && let Some(p) = pointer {
            self.pick(&objs, &ws, lens, p);
        }

        // Camera and handles.
        let multi = ctx.input(|i| i.multi_touch()).filter(|_| resp.dragged() || resp.contains_pointer());
        let (r, u) = (cm.x_axis.truncate(), cm.y_axis.truncate());
        let per_px = self.cam.dist * 0.97 / rect.height();
        if let Some(m) = multi {
            self.drag = None;
            self.cam.dist = (self.cam.dist / m.zoom_delta).clamp(0.5, 400.0);
            self.cam.target += (r * -m.translation_delta.x + u * m.translation_delta.y) * per_px;
        } else {
            if resp.drag_started() && self.tool != Tool::Hand && ctx.input(|i| i.pointer.primary_down()) {
                let p = ctx.input(|i| i.pointer.press_origin()).or(pointer);
                if let (Some(i), Some(p)) = (picked, p) {
                    self.drag = self.grab(&objs[i], ws[i].0, lens, p, io.touch);
                }
            }
            let d = resp.drag_delta();
            if self.drag.is_some() {
                if let (Some(i), Some(p)) = (picked, pointer) {
                    self.drag_handle(&objs, &ws, i, lens, p);
                }
            } else if resp.dragged() {
                if self.tool == Tool::Hand || resp.dragged_by(egui::PointerButton::Middle) {
                    self.cam.target += (r * -d.x + u * d.y) * per_px;
                } else {
                    self.cam.yaw -= d.x * 0.35;
                    self.cam.pitch = (self.cam.pitch - d.y * 0.3).clamp(-89.9, 89.9);
                }
            }
            if resp.drag_stopped() {
                self.drag = None;
            }
        }
        if resp.contains_pointer() {
            let s = ctx.input(|i| i.smooth_scroll_delta.y);
            self.cam.dist = (self.cam.dist * (1.0 - s * 0.0015)).clamp(0.5, 400.0);
        }

        // The selected model shows its animation without pressing Play.
        let shown = picked.filter(|&i| self.game.is_none() && comp!(objs[i], Motion).is_some()).map(|i| {
            let mut l = objs.clone();
            if let Some(m) = comp!(mut l[i], Motion) {
                m.time = ctx.input(|i| i.time) as f32 * m.speed;
            }
            ctx.request_repaint();
            l
        });
        let mut f = Frame::build(shown.as_ref().unwrap_or(&objs), &self.p.materials, &self.env(), view, proj, self.cam.target, self.sel);
        f.grid = self.grid;
        if let Some(i) = picked.filter(|&i| comp!(objs[i], Particles).is_some()) {
            f.dots = self.sim.tick(&objs, Some(objs[i].id), ctx.input(|i| i.stable_dt).min(0.05));
            ctx.request_repaint();
        }
        if let Some(g) = &self.game {
            f.dots = std::mem::take(&mut g.dots.iter().map(|d| crate::render::Dot { pos: d.pos, size: d.size, color: d.color, additive: d.additive }).collect());
        }
        paint_3d(ui, rect, io, f);

        let p = ui.painter().with_clip_rect(rect);
        if self.gizmos {
            for (o, (m, on)) in objs.iter().zip(&ws) {
                let i = object_icon(o);
                if *on && matches!(i, Icon::Light | Icon::Camera | Icon::Particles) && let Some(c) = lens.at(m.w_axis.truncate()) {
                    icon(&p, Rect::from_center_size(c, Vec2::splat(20.0)), i, Color32::from_rgba_unmultiplied(255, 236, 170, 210));
                }
            }
            if let Some(i) = picked {
                self.draw_gizmos(&p, &objs[i], ws[i].0, lens);
            }
        }
        // Orientation gizmo.
        p.circle_filled(oc, 36.0, Color32::from_black_alpha(50));
        let mut ends: Vec<_> = [Vec3::X, Vec3::Y, Vec3::Z].iter().enumerate().flat_map(|(i, d)| [(i, 1.0, view.transform_vector3(*d)), (i, -1.0, view.transform_vector3(-*d))]).collect();
        ends.sort_by(|a, b| a.2.z.total_cmp(&b.2.z));
        for (i, s, v) in ends {
            let q = oc + vec2(v.x, -v.y) * 28.0;
            if s > 0.0 {
                p.line_segment([oc, q], Stroke::new(2.0, AXES[i]));
                p.circle_filled(q, 7.5, AXES[i]);
                p.text(q, Align2::CENTER_CENTER, ["x", "y", "z"][i], FontId::proportional(11.0), Color32::BLACK);
            } else {
                p.circle_filled(q, 5.0, AXES[i].gamma_multiply(0.45));
            }
        }
        p.text(oc + vec2(0.0, 42.0), Align2::CENTER_CENTER, if self.cam.ortho { "Iso" } else { "Persp" }, FontId::proportional(11.0), Color32::WHITE);

        // Tools, floating on the left.
        let n = 8.0 * 33.0 + 8.0;
        let rail = Rect::from_min_size(pos2(rect.left() + 8.0, (rect.center().y - n * 0.5).max(rect.top() + 6.0)), vec2(44.0, n.min(rect.height() - 12.0)));
        float_bar(ui, rail, true, |ui| {
            let sz = ((rail.height() - 8.0) / 8.0 - 3.0).min(30.0);
            for (t, i, n) in [(Tool::Hand, Icon::Hand, "Hand (Q)"), (Tool::Move, Icon::Move, "Move (W)"), (Tool::Rotate, Icon::Rotate, "Rotate (E)"), (Tool::Scale, Icon::Scale, "Scale (R)")] {
                if icon_button(ui, i, self.tool == t, sz, n).clicked() {
                    self.tool = t;
                }
            }
            for (v, i, n) in [(&mut self.local, Icon::Globe, "Move along the object's own axes"), (&mut self.snapping, Icon::Magnet, "Snap to steps"), (&mut self.grid, Icon::Grid, "Grid"), (&mut self.gizmos, Icon::Eye, "Gizmos")] {
                if icon_button(ui, i, *v, sz, n).clicked() {
                    *v = !*v;
                }
            }
        });
        // What you can do with the selected object.
        if let (Some(i), Some(s)) = (picked, self.sel) {
            let name: String = objs[i].name.chars().take(16).collect();
            let w = 126.0 + name.chars().count() as f32 * 7.2;
            let b = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 28.0), vec2(w, 40.0));
            float_bar(ui, b, false, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(name).color(Color32::WHITE));
                if icon_button(ui, Icon::Focus, false, 30.0, "Frame (F)").clicked() {
                    self.focus();
                }
                if self.game.is_none() {
                    if icon_button(ui, Icon::Copy, false, 30.0, "Duplicate").clicked() {
                        self.duplicate(s);
                    }
                    if icon_button(ui, Icon::Trash, false, 30.0, "Delete").clicked() {
                        self.delete(s);
                    }
                }
            });
        }
        // Add anything.
        if self.game.is_none() {
            let b = Rect::from_min_size(rect.right_bottom() - vec2(56.0, 56.0), Vec2::splat(46.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(b), |ui| {
                let v = ui.visuals_mut();
                for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.open, &mut v.widgets.active] {
                    w.weak_bg_fill = ACCENT;
                    w.corner_radius = egui::CornerRadius::same(23);
                }
                ui.spacing_mut().button_padding = vec2(11.0, 15.0);
                let m = ui.menu_button("      ", |ui| self.object_menu(ui));
                icon(ui.painter(), Rect::from_center_size(m.response.rect.center(), Vec2::splat(20.0)), Icon::Plus, Color32::WHITE);
            });
        }
        // The newest message.
        if let Some(l) = self.all_logs().pop().filter(|l| l.level != Level::Info) {
            let b = Rect::from_min_size(rect.left_top() + vec2(60.0, 8.0), vec2((rect.width() - 170.0).min(420.0), 28.0));
            float_bar(ui, b, false, |ui| {
                if ui.add(egui::Label::new(RichText::new(&l.msg).size(11.0).color(if l.level == Level::Error { RED } else { YELLOW })).truncate().sense(Sense::click())).clicked() {
                    (self.panels[2], self.bottom) = (true, Bottom::Console);
                }
            });
        }
    }

    fn pick(&mut self, objs: &[Object], ws: &[(Mat4, bool)], lens: Lens, p: Pos2) {
        let (from, dir) = lens.ray(p);
        let mut best: Option<(f32, Id)> = None;
        for (o, (m, on)) in objs.iter().zip(ws) {
            if !on {
                continue;
            }
            // Icons are flat targets that win over anything behind them.
            if self.gizmos && matches!(object_icon(o), Icon::Light | Icon::Camera | Icon::Particles) && lens.at(m.w_axis.truncate()).is_some_and(|c| (c - p).length() < 14.0) {
                best = Some((-1.0, o.id));
                break;
            }
            let Some(key) = comp!(o, Mesh).map(|r| r.mesh.clone()).or(comp!(o, Terrain).map(|t| t.mesh_key())) else { continue };
            let me = assets::mesh(&key);
            if let Some(t) = mesh::raycast(&me, *m, from, dir).filter(|t| best.is_none_or(|b| *t < b.0)) {
                best = Some((t, o.id));
            }
        }
        // Tapping part of a model selects the whole model first, then the part.
        let mut id = best.map(|b| b.1);
        if let Some(hit) = id {
            let mut top = hit;
            while let Some(q) = objs.iter().find(|o| o.id == top).and_then(|o| o.parent) {
                top = q;
            }
            if self.sel != Some(top) {
                id = Some(top);
            }
        }
        self.sel = id;
        self.asset = None;
    }

    fn handle_size(&self, lens: Lens, o: Vec3) -> f32 {
        // World units that cover about 80 points on screen.
        let up = self.cam.matrix().y_axis.truncate();
        match (lens.at(o), lens.at(o + up * 0.1)) {
            (Some(a), Some(b)) => 8.0 / (a - b).length().max(0.001),
            _ => 1.0,
        }
    }
    fn gizmo_axes(&self, m: Mat4) -> [Vec3; 3] {
        let q = if self.local || self.tool == Tool::Scale { m.to_scale_rotation_translation().1 } else { Quat::IDENTITY };
        [q * Vec3::X, q * Vec3::Y, q * Vec3::Z]
    }

    fn grab(&self, ob: &Object, m: Mat4, lens: Lens, p: Pos2, touch: bool) -> Option<Drag> {
        let o = m.w_axis.truncate();
        let (axes, k) = (self.gizmo_axes(m), self.handle_size(lens, o));
        let near = if touch { 20.0 } else { 9.0 };
        let c = lens.at(o)?;
        let mut best: Option<(f32, Handle)> = None;
        let mut offer = |d: f32, h: Handle| {
            if d < near && best.is_none_or(|b| d < b.0) {
                best = Some((d, h));
            }
        };
        match self.tool {
            Tool::Rotate => {
                for i in 0..3 {
                    let ring = ring(o, axes[i], k);
                    for w in ring.windows(2) {
                        if let (Some(a), Some(b)) = (lens.at(w[0]), lens.at(w[1])) {
                            offer(seg_dist(p, a, b), Handle::Ring(i));
                        }
                    }
                }
            }
            _ => {
                if self.tool == Tool::Scale && (p - c).length() < near + 4.0 {
                    offer(0.0, Handle::All);
                }
                for i in 0..3 {
                    if let Some(e) = lens.at(o + axes[i] * k) {
                        if (p - c).length() > 14.0 {
                            offer(seg_dist(p, c, e), Handle::Axis(i));
                        }
                    }
                    if self.tool == Tool::Move
                        && let Some(e) = lens.at(o + (axes[(i + 1) % 3] + axes[(i + 2) % 3]) * k * 0.28)
                        && (e - p).length() < near.min(13.0)
                    {
                        offer(0.0, Handle::Plane(i));
                    }
                }
            }
        }
        let h = best?.1;
        let mut d = Drag { h, axes, grab: Vec3::ZERO, pos: o, rot: m.to_scale_rotation_translation().1, scale: ob.scale, pointer: p };
        d.grab = grab_value(&d, lens, p)?;
        Some(d)
    }

    fn drag_handle(&mut self, objs: &[Object], ws: &[(Mat4, bool)], i: usize, lens: Lens, p: Pos2) {
        let Some(d) = &self.drag else { return };
        let mut o = objs[i].clone();
        let pw = o.parent.and_then(|q| objs.iter().position(|x| x.id == q)).map_or(Mat4::IDENTITY, |q| ws[q].0);
        let step = |v: f32, s: f32| if self.snapping { (v / s).round() * s } else { v };
        let Some(v) = grab_value(d, lens, p) else { return };
        match d.h {
            Handle::Ring(a) => {
                let t = step((v.x - d.grab.x).to_degrees(), 15.0).to_radians();
                let q = Quat::from_axis_angle(d.axes[a], t) * d.rot;
                o.rot = to_euler(pw.to_scale_rotation_translation().1.inverse() * q);
            }
            _ if self.tool == Tool::Scale => {
                let c = lens.at(d.pos).unwrap_or(p);
                match d.h {
                    Handle::Axis(a) => o.scale[a] = step(d.scale[a] * v.x / if d.grab.x.abs() < 0.01 { 0.01 } else { d.grab.x }, 0.25).max(0.01),
                    _ => o.scale = (d.scale * (1.0 + ((p.x - d.pointer.x) - (p.y - d.pointer.y)) * 0.01).max(0.02)).map_snap(self.snapping),
                }
                let _ = c;
            }
            Handle::Axis(a) => o.pos = pw.inverse().transform_point3(d.pos + d.axes[a] * step(v.x - d.grab.x, 0.5)),
            _ => {
                let m = v - d.grab;
                let m = if self.snapping { (m * 2.0).round() / 2.0 } else { m };
                o.pos = pw.inverse().transform_point3(d.pos + m);
            }
        }
        self.put(o);
    }

    fn draw_gizmos(&self, p: &egui::Painter, o: &Object, m: Mat4, lens: Lens) {
        let line = |a: Vec3, b: Vec3, s: Stroke| {
            if let (Some(a), Some(b)) = (lens.at(a), lens.at(b)) {
                p.line_segment([a, b], s);
            }
        };
        let wire = |m: Mat4, v: &[[f32; 3]], s: Stroke| {
            for w in v.chunks(2) {
                line(m.transform_point3(w[0].into()), m.transform_point3(w[1].into()), s);
            }
        };
        let green = Stroke::new(1.0, Color32::from_rgb(140, 235, 130));
        let white = Stroke::new(1.0, Color32::from_white_alpha(170));
        for c in &o.comps {
            match c {
                Comp::Collider(c) if c.shape != Shape::Mesh => {
                    let (s, r, t) = m.to_scale_rotation_translation();
                    let z = (s * c.size).abs();
                    let base = Mat4::from_rotation_translation(r, t) * Mat4::from_translation(c.center * s);
                    match c.shape {
                        Shape::Box => wire(base * Mat4::from_scale(z), &BOX, green),
                        _ => {
                            let rad = if c.shape == Shape::Sphere { z.max_element() * 0.5 } else { z.x.max(z.z) * 0.5 };
                            let h = if c.shape == Shape::Sphere { 0.0 } else { (z.y - rad).max(0.0) };
                            for y in [h, -h] {
                                for a in [Vec3::Y, Vec3::X, Vec3::Z] {
                                    for w in ring(Vec3::Y * y, a, rad).windows(2) {
                                        line(base.transform_point3(w[0]), base.transform_point3(w[1]), green);
                                    }
                                }
                            }
                            for a in [Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z] {
                                line(base.transform_point3(a * rad + Vec3::Y * h), base.transform_point3(a * rad - Vec3::Y * h), green);
                            }
                        }
                    }
                }
                Comp::Camera(c) => {
                    let (_, r, t) = m.to_scale_rotation_translation();
                    let b = Mat4::from_rotation_translation(r, t);
                    let at = |d: f32, x: f32, y: f32| {
                        let h = if c.orthographic { c.size } else { (c.fov * 0.5).to_radians().tan() * d };
                        b.transform_point3(Vec3::new(x * h * 1.78, y * h, -d))
                    };
                    let k = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
                    for i in 0..4 {
                        let (a, z) = (k[i], k[(i + 1) % 4]);
                        line(at(6.0, a.0, a.1), at(6.0, z.0, z.1), white);
                        line(at(0.2, a.0, a.1), at(6.0, a.0, a.1), white);
                    }
                }
                Comp::Light(l) => {
                    let (_, r, t) = m.to_scale_rotation_translation();
                    let y = Stroke::new(1.0, YELLOW.gamma_multiply(0.8));
                    match l.kind {
                        LightKind::Point => {
                            for a in [Vec3::X, Vec3::Y, Vec3::Z] {
                                for w in ring(t, a, l.range).windows(2) {
                                    line(w[0], w[1], y);
                                }
                            }
                        }
                        k => {
                            let (len, rad) = if k == LightKind::Spot { (l.range, (l.angle * 0.5).to_radians().tan() * l.range) } else { (2.5, 0.5) };
                            let f = r * Vec3::NEG_Z;
                            let c = ring(if k == LightKind::Spot { t + f * len } else { t }, f, rad);
                            for w in c.windows(2) {
                                line(w[0], w[1], y);
                            }
                            for q in c.iter().step_by(8) {
                                line(if k == LightKind::Spot { t } else { *q + f * len }, *q, y);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let at = m.w_axis.truncate();
        let (axes, k) = (self.gizmo_axes(m), self.handle_size(lens, at));
        let Some(c) = lens.at(at) else { return };
        let hot = self.drag.as_ref().map(|d| d.h);
        let col = |i: usize, h: Handle| if hot == Some(h) { YELLOW } else { AXES[i] };
        match self.tool {
            Tool::Hand => {}
            Tool::Rotate => {
                let eye = self.cam.matrix().z_axis.truncate();
                for i in 0..3 {
                    let c = col(i, Handle::Ring(i));
                    for w in ring(at, axes[i], k).windows(2) {
                        let front = (w[0] - at).dot(eye) > -0.05 * k;
                        line(w[0], w[1], Stroke::new(if front { 3.0 } else { 1.0 }, if front { c } else { c.gamma_multiply(0.35) }));
                    }
                }
            }
            t => {
                for i in 0..3 {
                    if t == Tool::Move {
                        let (a, b) = (axes[(i + 1) % 3] * k * 0.28, axes[(i + 2) % 3] * k * 0.28);
                        let q: Vec<_> = [a * 0.4 + b * 0.4, a * 1.4 + b * 0.4, a * 1.4 + b * 1.4, a * 0.4 + b * 1.4].iter().filter_map(|v| lens.at(at + *v)).collect();
                        if q.len() == 4 {
                            let c = col(i, Handle::Plane(i));
                            p.add(egui::Shape::convex_polygon(q, c.gamma_multiply(0.4), Stroke::new(1.0, c)));
                        }
                    }
                }
                for i in 0..3 {
                    let Some(e) = lens.at(at + axes[i] * k) else { continue };
                    let cl = col(i, Handle::Axis(i));
                    p.line_segment([c, e], Stroke::new(3.0, cl));
                    let d = (e - c).normalized();
                    if t == Tool::Move {
                        p.add(egui::Shape::convex_polygon(vec![e + d * 13.0, e + d.rot90() * 6.0, e - d.rot90() * 6.0], cl, Stroke::NONE));
                    } else {
                        p.rect_filled(Rect::from_center_size(e, Vec2::splat(11.0)), 1.0, cl);
                    }
                }
                if t == Tool::Scale {
                    p.rect_filled(Rect::from_center_size(c, Vec2::splat(13.0)), 1.0, if hot == Some(Handle::All) { YELLOW } else { Color32::LIGHT_GRAY });
                }
            }
        }
    }

    // ---- game view ----

    fn tick(&mut self, ctx: &egui::Context, io: &Io) {
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        if self.anim_play && self.game.is_none() {
            self.anim_t += dt;
            self.scrub();
            ctx.request_repaint();
        }
        let Some(g) = &mut self.game else { return };
        ctx.request_repaint();
        if self.paused && !std::mem::take(&mut self.step) {
            return;
        }
        // Keyboard and touch controls add up.
        let mut i = Input::default();
        if !ctx.egui_wants_keyboard_input() {
            use egui::Key::*;
            ctx.input(|k| {
                let ax = |a, b, c, d| (k.key_down(a) || k.key_down(b)) as i32 as f32 - (k.key_down(c) || k.key_down(d)) as i32 as f32;
                i.move_x = ax(D, ArrowRight, A, ArrowLeft);
                i.move_y = ax(W, ArrowUp, S, ArrowDown);
                i.jump = k.key_down(Space);
                i.fire = k.key_down(F) || k.key_down(Enter);
            });
        }
        if let Some((_, a, b)) = self.hud.joy {
            let v = (b - a) / 45.0;
            let v = v / v.length().max(1.0);
            (i.move_x, i.move_y) = (v.x, -v.y);
        }
        let l = Vec2::new(i.move_x, i.move_y).length().max(1.0);
        (i.move_x, i.move_y) = (i.move_x / l, i.move_y / l);
        i.jump |= self.hud.jump.is_some();
        i.fire |= self.hud.fire.is_some();
        (i.jump_down, i.fire_down) = (i.jump && !self.hud.was.0, i.fire && !self.hud.was.1);
        self.hud.was = (i.jump, i.fire);
        if let Some((id, last)) = &mut self.hud.look {
            let now = if io.touches.is_empty() { ctx.input(|i| i.pointer.latest_pos()) } else { io.touches.get(id).copied() };
            if let Some(p) = now {
                (i.look_x, i.look_y) = (p.x - last.x, p.y - last.y);
                *last = p;
            }
        }
        g.tick(dt, i);
    }

    fn game_view(&mut self, ui: &mut Ui, io: &mut Io) {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::click_and_drag());
        let objs = self.objs();
        let env = self.env();
        let Some((m, c)) = game::camera(&objs) else {
            ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "No camera in this scene", FontId::proportional(18.0), TXT);
            return;
        };
        let aspect = rect.width() / rect.height().max(1.0);
        let (_, r, t) = m.to_scale_rotation_translation();
        let m = Mat4::from_rotation_translation(r, t);
        let proj = if c.orthographic {
            glam::camera::rh::proj::opengl::orthographic(-c.size * aspect, c.size * aspect, -c.size, c.size, c.near, c.far)
        } else {
            glam::camera::rh::proj::opengl::perspective(c.fov.clamp(5.0, 170.0).to_radians(), aspect, c.near.max(0.01), c.far.max(1.0))
        };
        let mut f = Frame::build(&objs, &self.p.materials, &env, m.inverse(), proj, t + r * Vec3::NEG_Z * 14.0, None);
        if let Some(g) = &self.game {
            f.dots = g.dots.iter().map(|d| crate::render::Dot { pos: d.pos, size: d.size, color: d.color, additive: d.additive }).collect();
        }
        paint_3d(ui, rect, io, f);

        // Game UI, laid out for a 480 point high screen.
        let k = rect.height() / 480.0;
        let p = ui.painter().with_clip_rect(rect);
        let mut clicked = None;
        let mut blocked = vec![];
        let on = world_matrices(&objs);
        for (o, _) in objs.iter().zip(&on).filter(|(_, w)| w.1) {
            for u in o.comps.iter().filter_map(|c| if let Comp::Ui(u) = c { Some(u) } else { None }) {
                let c = rect.min + vec2(u.anchor[0] * rect.width(), u.anchor[1] * rect.height()) + Vec2::from(u.offset) * k;
                let r = Rect::from_center_size(c, Vec2::from(u.size) * k);
                let (fg, bg) = (color(u.color), color(u.back));
                let font = FontId::proportional((u.font * k).clamp(4.0, 200.0));
                match u.kind {
                    UiKind::Text => {
                        p.text(c + vec2(1.5, 1.5), Align2::CENTER_CENTER, &u.text, font.clone(), Color32::from_black_alpha(150));
                        p.text(c, Align2::CENTER_CENTER, &u.text, font, fg);
                    }
                    UiKind::Button => {
                        blocked.push(r);
                        let resp = ui.interact(r, ui.scope_id().with(("ui", o.id)), Sense::click());
                        p.rect_filled(r, 6.0 * k, if resp.is_pointer_button_down_on() { bg.gamma_multiply(0.7) } else { bg });
                        p.text(c, Align2::CENTER_CENTER, &u.text, font, fg);
                        if resp.clicked() {
                            clicked = Some(o.id);
                        }
                    }
                    UiKind::Panel => {
                        p.rect_filled(r, 8.0 * k, bg.gamma_multiply(0.85));
                        p.text(r.center_top() + vec2(0.0, 12.0 * k), Align2::CENTER_TOP, &u.text, font, fg);
                    }
                    UiKind::Bar => {
                        p.rect_filled(r, 4.0 * k, Color32::from_black_alpha(160));
                        let mut q = r.shrink(2.0 * k);
                        q.set_width(q.width() * u.value.clamp(0.0, 1.0));
                        p.rect_filled(q, 3.0 * k, bg);
                    }
                }
            }
        }
        if let Some(id) = clicked && let Some(g) = &mut self.game {
            g.send(id, "on_click", None);
        }
        if self.game.is_none() {
            p.text(rect.center_bottom() - vec2(0.0, 14.0), Align2::CENTER_CENTER, "Press Play to run the game", FontId::proportional(13.0), Color32::from_white_alpha(200));
            return;
        }

        // Touch controls.
        let jump = rect.right_bottom() + vec2(-62.0, -58.0);
        let fire = rect.right_bottom() + vec2(-142.0, -44.0);
        let home = rect.left_bottom() + vec2(86.0, -80.0);
        let mut now: BTreeMap<u64, Pos2> = io.touches.clone();
        if now.is_empty() && !io.touch {
            ui.input(|i| if i.pointer.primary_down() && let Some(p) = i.pointer.latest_pos() { now.insert(u64::MAX, p); });
        }
        let h = &mut self.hud;
        for (id, q) in &now {
            if h.seen.contains(id) || !rect.contains(*q) || blocked.iter().any(|b| b.contains(*q)) {
                continue;
            }
            if env.jump && (*q - jump).length() < 44.0 {
                h.jump = Some(*id);
            } else if env.fire && (*q - fire).length() < 42.0 {
                h.fire = Some(*id);
            } else if env.joystick && q.x < rect.left() + rect.width() * 0.42 && q.y > rect.top() + rect.height() * 0.35 && h.joy.is_none() {
                h.joy = Some((*id, *q, *q));
            } else if env.look && h.look.is_none() {
                h.look = Some((*id, *q));
            }
        }
        h.seen = now.keys().copied().collect();
        h.joy = h.joy.and_then(|(i, a, _)| now.get(&i).map(|b| (i, a, *b)));
        h.look = h.look.filter(|l| now.contains_key(&l.0));
        h.jump = h.jump.filter(|i| now.contains_key(i));
        h.fire = h.fire.filter(|i| now.contains_key(i));
        if env.joystick {
            let (a, b) = h.joy.map_or((home, home), |j| (j.1, j.2));
            let d = b - a;
            p.circle(a, 50.0, Color32::from_white_alpha(28), Stroke::new(1.5, Color32::from_white_alpha(110)));
            p.circle_filled(a + d * (45.0 / d.length().max(45.0)), 21.0, Color32::from_white_alpha(170));
        }
        for (show, c, t, held, r) in [(env.jump, jump, "Jump", h.jump.is_some(), 36.0), (env.fire, fire, "Fire", h.fire.is_some(), 34.0)] {
            if show {
                p.circle(c, r, Color32::from_white_alpha(if held { 130 } else { 50 }), Stroke::new(1.5, Color32::from_white_alpha(150)));
                p.text(c, Align2::CENTER_CENTER, t, FontId::proportional(14.0), Color32::WHITE);
            }
        }
    }

    // ---- code ----

    fn code_view(&mut self, ui: &mut Ui) {
        if self.p.scripts.is_empty() {
            ui.centered_and_justified(|ui| {
                if ui.button("Create a script").clicked() {
                    self.new_script();
                }
            });
            return;
        }
        self.script = self.script.min(self.p.scripts.len() - 1);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let mut i = self.script;
            egui::ComboBox::from_id_salt("script").width(140.0).selected_text(format!("{}.rhai", self.p.scripts[i].name)).show_ui(ui, |ui| {
                for (k, s) in self.p.scripts.iter().enumerate() {
                    ui.selectable_value(&mut i, k, &s.name);
                }
            });
            self.script = i;
            if ui.button("New").clicked() {
                self.new_script();
            }
            let mut add = None;
            ui.menu_button("Insert", |ui| {
                for (cat, items) in game::API {
                    ui.menu_button(*cat, |ui| {
                        egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                            for (n, _) in *items {
                                if ui.add(egui::Button::new(RichText::new(*n).monospace()).min_size(vec2(200.0, 22.0))).clicked() {
                                    add = Some(if *cat == "Events" { format!("\n{n} {{\n    \n}}\n") } else { n.to_string() });
                                }
                            }
                        });
                    });
                }
            });
            if let Some(t) = add {
                let id = egui::Id::unique(("code", self.script));
                let code = &mut self.p.scripts[self.script].code;
                let at = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index);
                let at = at.map(usize::from).and_then(|n| code.char_indices().nth(n).map(|c| c.0)).unwrap_or(code.len());
                code.insert_str(if t.starts_with('\n') { code.len() } else { at }, &t);
            }
            if ui.button("Reference").clicked() {
                self.win = Some(Win::Api);
            }
            if let Some(mut o) = self.sel.and_then(|s| self.get(s)) {
                let n = self.p.scripts[self.script].name.clone();
                if !o.comps.iter().any(|c| matches!(c, Comp::Script(s) if s.name == n)) && ui.button(format!("Attach to {}", o.name)).clicked() {
                    o.comps.push(templates::script(&n));
                    self.put(o);
                }
            }
        });
        let code = &self.p.scripts[self.script].code;
        if *code != self.checked {
            self.checked = code.clone();
            self.script_error = game::check(code).err();
        }
        let err = self.script_error.clone();
        egui::Panel::bottom("code_status").exact_size(20.0).resizable(false).frame(egui::Frame::new().fill(DARK).inner_margin(egui::Margin::symmetric(8, 2))).show(ui, |ui| match &err {
            Some((l, e)) => ui.add(egui::Label::new(RichText::new(format!("Line {l}: {e}")).color(RED)).truncate()),
            None => ui.label(RichText::new("No errors").color(Color32::from_rgb(130, 200, 120))),
        });
        let bad = err.map(|e| e.0);
        egui::Frame::new().fill(FIELD).show(ui, |ui| {
            egui::ScrollArea::both().auto_shrink(false).id_salt("code_scroll").show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let n = code_lines(&self.p.scripts[self.script].code);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(2.0);
                        let mut job = egui::text::LayoutJob::default();
                        for l in 1..=n {
                            let c = if bad == Some(l) { RED } else { Color32::from_gray(95) };
                            job.append(&format!("{l:>4}\n"), 0.0, egui::TextFormat::simple(FontId::monospace(13.0), c));
                        }
                        ui.add(egui::Label::new(job));
                    });
                    let mut lay = |ui: &Ui, t: &dyn egui::TextBuffer, _: f32| ui.ctx().fonts_mut(|f| f.layout_job(highlight(t.as_str())));
                    let id = egui::Id::unique(("code", self.script));
                    let w = ui.available_width();
                    ui.add(egui::TextEdit::multiline(&mut self.p.scripts[self.script].code).id(id).code_editor().desired_width(w.max(600.0)).desired_rows(20).frame(egui::Frame::NONE).layouter(&mut lay));
                });
            });
        });
    }

    // ---- bottom panel ----

    fn bottom_panel(&mut self, ui: &mut Ui, io: &Io) {
        let mut b = self.bottom;
        tab_strip(ui, &[(Bottom::Project, "Project", Icon::Folder), (Bottom::Console, "Console", Icon::Info), (Bottom::Animation, "Animation", Icon::Animation)], &mut b);
        self.bottom = b;
        match b {
            Bottom::Project => self.project_panel(ui, io),
            Bottom::Console => self.console(ui),
            Bottom::Animation => self.animation(ui),
        }
    }

    fn project_panel(&mut self, ui: &mut Ui, io: &Io) {
        egui::Panel::left("folders").exact_size(112.0).resizable(false).frame(egui::Frame::new().fill(BG).inner_margin(4)).show(ui, |ui| {
            if ui.add(egui::Button::new(RichText::new("Import").color(Color32::WHITE)).fill(ACCENT).min_size(vec2(104.0, 25.0))).clicked() {
                self.import();
            }
            ui.menu_button("+ Create", |ui| self.create_asset_menu(ui));
            egui::ScrollArea::vertical().show(ui, |ui| for (f, n) in [(Folder::Files, "Files"), (Folder::Scenes, "Scenes"), (Folder::Scripts, "Scripts"), (Folder::Materials, "Materials"), (Folder::Prefabs, "Prefabs")] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::click());
                if self.folder == f {
                    ui.painter().rect_filled(r, 6.0, SEL);
                }
                icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(11.0, 0.0), Vec2::splat(13.0)), Icon::Folder, TXT);
                ui.painter().text(r.left_center() + vec2(23.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.0), TXT);
                if resp.clicked() {
                    self.folder = f;
                }
            });
        });
        let items: Vec<(String, Asset, Icon, Color32)> = match self.folder {
            Folder::Scenes => self.p.scenes.iter().enumerate().map(|(i, s)| (s.name.clone(), Asset::Scene(i), Icon::Scene, TXT)).collect(),
            Folder::Scripts => self.p.scripts.iter().enumerate().map(|(i, s)| (s.name.clone(), Asset::Script(i), Icon::Script, Color32::from_rgb(120, 190, 130))).collect(),
            Folder::Materials => self.p.materials.iter().enumerate().map(|(i, m)| (m.name.clone(), Asset::Material(i), Icon::Material, color(m.color))).collect(),
            Folder::Prefabs => self.p.prefabs.iter().enumerate().map(|(i, p)| (p.name.clone(), Asset::Prefab(i), Icon::Prefab, Color32::from_rgb(120, 180, 240))).collect(),
            Folder::Files => self.p.files.iter().enumerate().map(|(i, f)| (f.name.clone(), Asset::File(i), file_icon(f.kind), tint(file_icon(f.kind)))).collect(),
        };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(DARK).inner_margin(6)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if items.is_empty() {
                    ui.label(RichText::new("Nothing here yet. Import brings in models (GLB, glTF, FBX, OBJ, STL, PLY, DAE, 3MF), pictures, sounds, text and zip files.").color(DIM));
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    for (n, a, i, c) in items {
                        let (r, resp) = ui.allocate_exact_size(vec2(80.0, 78.0), Sense::click());
                        let on = self.asset.as_ref() == Some(&a);
                        if on || resp.hovered() {
                            ui.painter().rect_filled(r, 8.0, if on { SEL } else { HEAD });
                        } else {
                            ui.painter().rect_filled(r, 8.0, BG);
                        }
                        let b = Rect::from_center_size(r.center_top() + vec2(0.0, 32.0), Vec2::splat(34.0));
                        match if let Asset::File(k) = a { self.thumb(ui.ctx(), k) } else { None } {
                            Some(t) => picture(ui, &t, b.expand(8.0)),
                            None => icon(ui.painter(), b, i, c),
                        }
                        clipped_text(ui, Rect::from_min_max(pos2(r.left() + 4.0, r.bottom() - 21.0), r.max - vec2(4.0, 4.0)), &n, 11.0, TXT, true);
                        if resp.clicked() {
                            self.asset = Some(a.clone());
                            self.sel = None;
                        }
                        if resp.double_clicked() {
                            self.open_asset(&a);
                        }
                    }
                });
                ui.label(RichText::new(if io.touch { "Double tap to open or add to the scene" } else { "Double click to open or add to the scene" }).color(DIM).size(11.0));
            });
        });
    }

    fn open_asset(&mut self, a: &Asset) {
        match a {
            Asset::Scene(i) => self.open_scene(*i),
            Asset::Script(i) => self.open_script(*i),
            Asset::Prefab(i) => self.add_prefab(*i),
            Asset::Material(_) => {}
            Asset::File(i) => {
                let Some(f) = self.p.files.get(*i).cloned() else { return };
                match f.kind {
                    FileKind::Model => self.add_model(&f.name),
                    FileKind::Sound => preview(&f.name),
                    _ => {}
                }
            }
        }
    }

    fn console(&mut self, ui: &mut Ui) {
        let logs = self.all_logs();
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if ui.button("Clear").clicked() {
                self.logs.clear();
                if let Some(g) = &self.game {
                    g.w.borrow_mut().logs.clear();
                }
            }
            for (i, n) in ["Info", "Warnings", "Errors"].iter().enumerate() {
                let c = logs.iter().filter(|l| l.level as usize == i).count();
                if ui.add(egui::Button::new(format!("{n} {c}")).selected(self.show[i])).clicked() {
                    self.show[i] = !self.show[i];
                }
            }
        });
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, l) in logs.iter().filter(|l| self.show[l.level as usize]).enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                ui.painter().rect_filled(r, 0.0, if resp.hovered() { SEL } else if i % 2 == 0 { BG } else { DARK });
                icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), Vec2::splat(15.0)), [Icon::Info, Icon::Warn, Icon::Error][l.level as usize], TXT);
                let place = if l.line > 0 { format!("  (line {})", l.line) } else { String::new() };
                clipped_text(ui, Rect::from_min_max(pos2(r.left() + 28.0, r.top()), pos2(r.right() - 40.0, r.bottom())), &format!("{}{place}", l.msg), 12.0, TXT, false);
                if l.count > 1 {
                    ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, l.count, FontId::proportional(11.0), DIM);
                }
                if resp.clicked() {
                    open = self.p.scripts.iter().position(|s| s.name == l.script);
                }
            }
        });
        if let Some(i) = open {
            self.stop();
            self.open_script(i);
        }
    }

    /// Poses the selected object at the current animation time.
    fn scrub(&mut self) {
        if let Some(mut o) = self.sel.and_then(|s| self.get(s))
            && let Some(k) = comp!(o, Animation).and_then(|a| a.sample(self.anim_t * if self.anim_play { a.speed } else { 1.0 }))
        {
            (o.pos, o.rot, o.scale) = (k.pos, k.rot, k.scale);
            self.put(o);
        }
    }

    fn animation(&mut self, ui: &mut Ui) {
        let Some(mut o) = self.sel.and_then(|s| self.get(s)).filter(|_| self.game.is_none()) else {
            ui.centered_and_justified(|ui| ui.label("Select an object to animate it"));
            return;
        };
        if comp!(o, Animation).is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(format!("{} has no animation yet", o.name));
                if ui.button("Create Animation").clicked() {
                    let k = Key { t: 0.0, pos: o.pos, rot: o.rot, scale: o.scale };
                    o.comps.push(Comp::Animation(Animation { keys: vec![k], ..Default::default() }));
                    self.put(o);
                    (self.anim_t, self.anim_play) = (0.0, false);
                }
            });
            return;
        }
        let now = Key { t: (self.anim_t * 20.0).round() / 20.0, pos: o.pos, rot: o.rot, scale: o.scale };
        let a = comp!(mut o, Animation).unwrap();
        let before = a.clone();
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            if icon_button(ui, if self.anim_play { Icon::Stop } else { Icon::Play }, self.anim_play, 21.0, "Preview").clicked() {
                self.anim_play = !self.anim_play;
                self.anim_t = 0.0;
            }
            if ui.button("Add Key").on_hover_text("Stores the object's position, rotation and size at this time").clicked() {
                a.keys.retain(|k| (k.t - now.t).abs() > 0.01);
                a.keys.push(now.clone());
                a.keys.sort_by(|x, y| x.t.total_cmp(&y.t));
            }
            if a.keys.len() > 1 && a.keys.iter().any(|k| (k.t - now.t).abs() < 0.03) && ui.button("Delete Key").clicked() {
                a.keys.retain(|k| (k.t - now.t).abs() >= 0.03);
            }
            ui.checkbox(&mut a.looped, "Loop");
            ui.checkbox(&mut a.ping_pong, "Ping pong");
            ui.label("Speed");
            ui.add(egui::DragValue::new(&mut a.speed).speed(0.02).range(0.01..=10.0));
            ui.label(RichText::new(format!("{:.2} s", self.anim_t)).color(DIM));
        });
        let span = (a.length() * 1.25).max(5.0);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 18.0).clamp(34.0, 70.0)), Sense::click_and_drag());
        let r = r.shrink2(vec2(12.0, 2.0));
        let x = |t: f32| r.left() + t / span * r.width();
        ui.painter().rect_filled(r, 2.0, DARK);
        for i in 0..=(span * 2.0) as i32 {
            let t = i as f32 * 0.5;
            ui.painter().line_segment([pos2(x(t), r.top()), pos2(x(t), r.top() + if i % 2 == 0 { 10.0 } else { 5.0 })], Stroke::new(1.0, DIM));
            if i % 2 == 0 {
                ui.painter().text(pos2(x(t) + 3.0, r.top()), Align2::LEFT_TOP, format!("{t:.0}s"), FontId::proportional(10.0), DIM);
            }
        }
        for k in &a.keys {
            icon(ui.painter(), Rect::from_center_size(pos2(x(k.t) + 0.0, r.center().y + 6.0), Vec2::splat(4.0)), Icon::Material, TXT);
            let c = pos2(x(k.t), r.center().y + 6.0);
            ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(0., -7.), c + vec2(7., 0.), c + vec2(0., 7.), c + vec2(-7., 0.)], if (k.t - now.t).abs() < 0.03 { YELLOW } else { TXT }, Stroke::NONE));
        }
        ui.painter().line_segment([pos2(x(self.anim_t.min(span)), r.top()), pos2(x(self.anim_t.min(span)), r.bottom())], Stroke::new(1.5, Color32::WHITE));
        let changed = *a != before;
        if changed {
            self.put(o.clone());
        }
        if (resp.dragged() || resp.clicked()) && let Some(p) = resp.interact_pointer_pos() {
            self.anim_play = false;
            self.anim_t = (((p.x - r.left()) / r.width() * span).clamp(0.0, span) * 20.0).round() / 20.0;
            // Past the last key the object keeps its pose, ready for a new key.
            if self.anim_t <= comp!(o, Animation).map_or(0.0, |a| a.length()) {
                self.scrub();
            }
        }
        ui.label(RichText::new("Move the time line, move the object, then Add Key").color(DIM).size(11.0));
    }

    // ---- inspector ----

    fn catalog(&self) -> Vec<(&'static str, String, Comp)> {
        let mut v = vec![
            ("Mesh", "Mesh Renderer".into(), templates::renderer("Cube", "Default")),
            ("Mesh", "Terrain".into(), Comp::Terrain(Terrain::default())),
            ("Physics", "Rigidbody".into(), Comp::Body(Rigidbody::default())),
        ];
        v.extend(Shape::ALL.iter().map(|s| ("Physics", format!("{} Collider", s.name()), Comp::Collider(Collider::new(*s)))));
        v.push(("Rendering", "Camera".into(), Comp::Camera(Camera::default())));
        v.extend([LightKind::Directional, LightKind::Point, LightKind::Spot].map(|k| ("Rendering", format!("{k:?} Light"), Comp::Light(Light::new(k)))));
        v.push(("Effects", "Particle System".into(), Comp::Particles(Particles::default())));
        v.push(("Effects", "Animation".into(), Comp::Animation(Animation::default())));
        v.push(("Effects", "Model Animation".into(), Comp::Motion(Motion::default())));
        v.push(("Audio", "Audio Source".into(), Comp::Audio(AudioSource { sound: self.names(FileKind::Sound).into_iter().next().unwrap_or_default(), ..Default::default() })));
        v.extend([UiKind::Text, UiKind::Button, UiKind::Panel, UiKind::Bar].map(|k| ("UI", format!("UI {k:?}"), Comp::Ui(UiElement::new(k)))));
        v.extend(self.p.scripts.iter().map(|s| ("Scripts", s.name.clone(), templates::script(&s.name))));
        v
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let mut one = 0;
        tab_strip(ui, &[(0, "Inspector", Icon::Info)], &mut one);
        egui::ScrollArea::vertical().auto_shrink(false).id_salt("inspector").show(ui, |ui| {
            if let Some(o) = self.sel.and_then(|s| self.get(s)) {
                self.inspect_object(ui, o);
            } else if let Some(a) = self.asset.clone() {
                egui::Frame::new().inner_margin(8).show(ui, |ui| self.inspect_asset(ui, a));
            } else {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| ui.label(RichText::new("Nothing selected").color(DIM)));
            }
        });
    }

    fn inspect_object(&mut self, ui: &mut Ui, mut o: Object) {
        let before = o.clone();
        let objs = self.objs();
        let mats: Vec<String> = self.p.materials.iter().map(|m| m.name.clone()).collect();
        let (models, sounds) = (self.names(FileKind::Model), self.names(FileKind::Sound));
        let model = comp!(o, Mesh).and_then(|m| m.mesh.strip_prefix("model:")).and_then(assets::model);
        let mesh_key = comp!(o, Mesh).map(|m| m.mesh.clone());
        let mut parent = o.parent;
        egui::Frame::new().inner_margin(6).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                icon(ui.painter(), r.shrink(1.0), object_icon(&o), tint(object_icon(&o)));
                ui.checkbox(&mut o.active, "");
                ui.add(egui::TextEdit::singleline(&mut o.name).desired_width(ui.available_width() - 4.0));
            });
            row(ui, "Tag", |ui| combo(ui, "tag", &mut o.tag, TAGS.iter().map(|t| t.to_string())));
            row(ui, "Parent", |ui| {
                let name = |p: Option<Id>| p.and_then(|p| objs.iter().find(|x| x.id == p)).map_or("None".into(), |x| x.name.clone());
                let own = subtree(&objs, o.id);
                egui::ComboBox::from_id_salt("parent").width(ui.available_width() - 8.0).truncate().selected_text(name(parent)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut parent, None, "None");
                    for x in objs.iter().filter(|x| !own.contains(&x.id)) {
                        ui.selectable_value(&mut parent, Some(x.id), &x.name);
                    }
                });
            });
        });
        section(ui, "transform", "Transform", Icon::Move, false, |ui| {
            vec3(ui, "Position", &mut o.pos, 0.05);
            vec3(ui, "Rotation", &mut o.rot, 0.5);
            vec3(ui, "Scale", &mut o.scale, 0.02);
        });
        let mut action: Option<(usize, u8)> = None;
        let mut edit_mat = None;
        let mut edit_script = None;
        for (i, c) in o.comps.iter_mut().enumerate() {
            let (title, ic) = (c.title(), comp_icon(c));
            let a = section(ui, (before.id, i), &title, ic, true, |ui| match c {
                Comp::Mesh(m) => {
                    row(ui, "Mesh", |ui| {
                        let had = m.mesh.starts_with("model:");
                        egui::ComboBox::from_id_salt(("mesh", i)).width(ui.available_width() - 8.0).truncate().selected_text(m.mesh.trim_start_matches("model:")).show_ui(ui, |ui| {
                            for f in &models {
                                ui.selectable_value(&mut m.mesh, format!("model:{f}"), f);
                            }
                            for t in mesh::PRIMITIVES {
                                ui.selectable_value(&mut m.mesh, t.to_string(), t);
                            }
                        });
                        // Models bring their own materials; shapes need one.
                        match (had, m.mesh.starts_with("model:")) {
                            (false, true) => m.material.clear(),
                            (true, false) if m.material.is_empty() => m.material = "Default".into(),
                            _ => {}
                        }
                    });
                    row(ui, "Material", |ui| {
                        if !m.material.is_empty() && ui.button("Edit").clicked() {
                            edit_mat = Some(m.material.clone());
                        }
                        let own = m.mesh.starts_with("model:");
                        egui::ComboBox::from_id_salt(("mat", i)).width(ui.available_width() - 8.0).truncate().selected_text(if m.material.is_empty() { "From the model" } else { &m.material }).show_ui(ui, |ui| {
                            if own {
                                ui.selectable_value(&mut m.material, String::new(), "From the model");
                            }
                            for n in &mats {
                                ui.selectable_value(&mut m.material, n.clone(), n);
                            }
                        });
                    });
                    row(ui, "Tint", |ui| swatch(ui, &mut m.tint));
                    check(ui, "Cast Shadows", &mut m.shadows);
                }
                Comp::Body(b) => {
                    num(ui, "Mass", &mut b.mass, 0.05, 0.001..=1000.0);
                    num(ui, "Drag", &mut b.drag, 0.02, 0.0..=50.0);
                    num(ui, "Angular Drag", &mut b.angular_drag, 0.02, 0.0..=50.0);
                    check(ui, "Use Gravity", &mut b.gravity);
                    check(ui, "Is Kinematic", &mut b.kinematic);
                    check(ui, "Freeze Rotation", &mut b.freeze_rotation);
                }
                Comp::Collider(c) => {
                    row(ui, "Shape", |ui| pick(ui, ("shape", i), &mut c.shape, &Shape::ALL));
                    check(ui, "Is Trigger", &mut c.trigger);
                    vec3(ui, "Center", &mut c.center, 0.02);
                    vec3(ui, "Size", &mut c.size, 0.02);
                    if let Some(k) = mesh_key.as_ref().filter(|_| c.shape != Shape::Mesh) && ui.button("Fit to Mesh").clicked() {
                        let (a, b) = assets::mesh(k).bounds();
                        if a.is_finite() && b.is_finite() {
                            (c.center, c.size) = ((a + b) * 0.5, (b - a).max(Vec3::splat(0.001)));
                        }
                    }
                    num(ui, "Friction", &mut c.friction, 0.01, 0.0..=2.0);
                    slide(ui, "Bounciness", &mut c.bounce, 0.0..=1.0);
                }
                Comp::Light(l) => {
                    row(ui, "Type", |ui| pick(ui, ("light", i), &mut l.kind, &[LightKind::Directional, LightKind::Point, LightKind::Spot]));
                    row(ui, "Color", |ui| swatch(ui, &mut l.color));
                    num(ui, "Intensity", &mut l.intensity, 0.05, 0.0..=100.0);
                    if l.kind != LightKind::Directional {
                        num(ui, "Range", &mut l.range, 0.1, 0.1..=200.0);
                    } else {
                        check(ui, "Shadows", &mut l.shadows);
                    }
                    if l.kind == LightKind::Spot {
                        slide(ui, "Spot Angle", &mut l.angle, 1.0..=170.0);
                    }
                }
                Comp::Camera(c) => {
                    check(ui, "Orthographic", &mut c.orthographic);
                    if c.orthographic {
                        num(ui, "Size", &mut c.size, 0.05, 0.1..=200.0);
                    } else {
                        slide(ui, "Field of View", &mut c.fov, 10.0..=150.0);
                    }
                    num(ui, "Near", &mut c.near, 0.01, 0.01..=10.0);
                    num(ui, "Far", &mut c.far, 1.0, 1.0..=5000.0);
                }
                Comp::Script(s) => {
                    check(ui, "Enabled", &mut s.enabled);
                    match self.p.scripts.iter().position(|x| x.name == s.name) {
                        None => {
                            ui.colored_label(RED, "This script was deleted or renamed.");
                        }
                        Some(k) => {
                            for (n, d) in game::fields(&self.p.scripts[k].code) {
                                let mut v = s.vars.get(&n).cloned().unwrap_or(d.clone());
                                let label = pretty(&n);
                                match &mut v {
                                    Var::Bool(b) => check(ui, &label, b),
                                    Var::Num(x) => num(ui, &label, x, 0.05, -1e6..=1e6),
                                    Var::Text(t) => row(ui, &label, |ui| { ui.add(egui::TextEdit::singleline(t).desired_width(ui.available_width() - 4.0)); }),
                                }
                                if v == d {
                                    s.vars.remove(&n);
                                } else {
                                    s.vars.insert(n, v);
                                }
                            }
                            if ui.button("Edit Script").clicked() {
                                edit_script = Some(k);
                            }
                        }
                    }
                }
                Comp::Particles(p) => {
                    num(ui, "Rate", &mut p.rate, 0.5, 0.0..=400.0);
                    num(ui, "Lifetime", &mut p.lifetime, 0.02, 0.05..=20.0);
                    num(ui, "Start Speed", &mut p.speed, 0.05, 0.0..=100.0);
                    slide(ui, "Spread", &mut p.spread, 0.0..=180.0);
                    num(ui, "Start Size", &mut p.size, 0.01, 0.0..=20.0);
                    num(ui, "End Size", &mut p.end_size, 0.01, 0.0..=20.0);
                    num(ui, "Gravity", &mut p.gravity, 0.1, -50.0..=50.0);
                    row(ui, "Start Color", |ui| swatch(ui, &mut p.color));
                    row(ui, "End Color", |ui| swatch(ui, &mut p.end_color));
                    check(ui, "Glow", &mut p.additive);
                }
                Comp::Animation(a) => {
                    row(ui, "Keys", |ui| ui.label(format!("{} over {:.2} s", a.keys.len(), a.length())));
                    num(ui, "Speed", &mut a.speed, 0.02, 0.01..=10.0);
                    check(ui, "Loop", &mut a.looped);
                    check(ui, "Ping Pong", &mut a.ping_pong);
                    if ui.button("Open Animation Window").clicked() {
                        (self.panels[2], self.bottom) = (true, Bottom::Animation);
                    }
                }
                Comp::Ui(u) => {
                    row(ui, "Text", |ui| { ui.add(egui::TextEdit::singleline(&mut u.text).desired_width(ui.available_width() - 4.0)); });
                    vec2_row(ui, "Anchor", &mut u.anchor, 0.01);
                    vec2_row(ui, "Offset", &mut u.offset, 1.0);
                    vec2_row(ui, "Size", &mut u.size, 1.0);
                    num(ui, "Font Size", &mut u.font, 0.5, 4.0..=200.0);
                    row(ui, "Text Color", |ui| swatch(ui, &mut u.color));
                    row(ui, "Fill Color", |ui| swatch(ui, &mut u.back));
                    if u.kind == UiKind::Bar {
                        slide(ui, "Value", &mut u.value, 0.0..=1.0);
                    }
                }
                Comp::Terrain(t) => {
                    slide(ui, "Size", &mut t.size, 10.0..=200.0);
                    slide(ui, "Height", &mut t.height, 0.0..=40.0);
                    slide(ui, "Detail", &mut t.detail, 0.5..=16.0);
                    slide(ui, "Flat Center", &mut t.flat_center, 0.0..=60.0);
                    row(ui, "Seed", |ui| {
                        ui.add(egui::DragValue::new(&mut t.seed).range(0..=9999));
                        if ui.button("Random").clicked() {
                            t.seed = (t.seed * 31 + 17) % 9999;
                        }
                    });
                    row(ui, "Material", |ui| combo(ui, ("tmat", i), &mut t.material, mats.iter().cloned()));
                }
                Comp::Audio(a) => {
                    row(ui, "Sound", |ui| {
                        if !a.sound.is_empty() && icon_button(ui, Icon::Play, false, 24.0, "Listen").clicked() {
                            preview(&a.sound);
                        }
                        combo(ui, ("sound", i), &mut a.sound, sounds.iter().cloned());
                    });
                    if sounds.is_empty() {
                        ui.label(RichText::new("Import a sound first, with + in the Scene.").color(DIM).size(11.0));
                    }
                    slide(ui, "Volume", &mut a.volume, 0.0..=2.0);
                    slide(ui, "Pitch", &mut a.pitch, 0.25..=3.0);
                    check(ui, "Loop", &mut a.looped);
                    check(ui, "Play On Start", &mut a.play_on_start);
                    check(ui, "3D Sound", &mut a.in_world);
                    if a.in_world {
                        num(ui, "Range", &mut a.range, 0.2, 0.5..=500.0);
                    }
                }
                Comp::Motion(a) => match model.as_ref().filter(|m| !m.clips.is_empty()) {
                    Some(m) => {
                        row(ui, "Clip", |ui| combo(ui, ("clip", i), &mut a.clip, m.clips.iter().map(|c| c.name.clone())));
                        num(ui, "Speed", &mut a.speed, 0.02, -10.0..=10.0);
                        check(ui, "Loop", &mut a.looped);
                    }
                    None => {
                        ui.label(RichText::new("This object needs an imported model that has animations in it.").color(DIM));
                    }
                },
            });
            if let Some(a) = a {
                action = Some((i, a));
            }
        }
        if let Some((i, a)) = action {
            match a {
                0 => {
                    o.comps.remove(i);
                }
                1 if i > 0 => o.comps.swap(i, i - 1),
                2 if i + 1 < o.comps.len() => o.comps.swap(i, i + 1),
                _ => {}
            }
        }
        if o != before {
            self.put(o.clone());
        }
        if parent != before.parent {
            self.reparent(o.id, parent);
        }
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            if ui.add(egui::Button::new(RichText::new("Add Component").color(Color32::WHITE)).fill(ACCENT).corner_radius(8.0).min_size(vec2(190.0, 32.0))).clicked() {
                self.comp_search.clear();
                self.win = Some(Win::AddComp);
            }
        });
        ui.add_space(10.0);
        if let Some(n) = edit_mat {
            self.sel = None;
            self.asset = self.p.materials.iter().position(|m| m.name == n).map(Asset::Material);
        }
        if let Some(k) = edit_script {
            self.open_script(k);
        }
    }

    fn inspect_asset(&mut self, ui: &mut Ui, a: Asset) {
        let mut rename: Option<(String, String)> = None;
        let mut name_field = |ui: &mut Ui, n: &mut String| {
            let old = n.clone();
            ui.add(egui::TextEdit::singleline(n).desired_width(ui.available_width() - 4.0));
            if *n != old {
                rename = Some((old, n.clone()));
            }
        };
        match a {
            Asset::Material(i) if i < self.p.materials.len() => {
                let images = self.names(FileKind::Image);
                let m = &mut self.p.materials[i];
                ui.heading("Material");
                name_field(ui, &mut m.name);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
                icon(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(56.0)), Icon::Material, color(m.color));
                row(ui, "Color", |ui| swatch(ui, &mut m.color));
                slide(ui, "Metallic", &mut m.metallic, 0.0..=1.0);
                slide(ui, "Smoothness", &mut m.smoothness, 0.0..=1.0);
                slide(ui, "Emission", &mut m.emission, 0.0..=3.0);
                row(ui, "Texture", |ui| pick(ui, "tex", &mut m.texture, &Texture::ALL));
                num(ui, "Tiling", &mut m.tiling, 0.02, 0.01..=50.0);
                for (l, v) in [("Picture", &mut m.image), ("Bump Map", &mut m.normal_map), ("Metal Map", &mut m.metal_map), ("Glow Map", &mut m.glow_map)] {
                    row(ui, l, |ui| {
                        egui::ComboBox::from_id_salt(l).width(ui.available_width() - 8.0).truncate().selected_text(if v.is_empty() { "None" } else { v.as_str() }).show_ui(ui, |ui| {
                            ui.selectable_value(v, String::new(), "None");
                            for n in &images {
                                ui.selectable_value(v, n.clone(), n);
                            }
                        });
                    });
                }
                row(ui, "Glow Color", |ui| swatch(ui, &mut m.glow));
                check(ui, "See-through", &mut m.blend);
                if m.blend {
                    slide(ui, "Opacity", &mut m.opacity, 0.0..=1.0);
                } else {
                    slide(ui, "Cut Out", &mut m.cutoff, 0.0..=1.0);
                }
                check(ui, "Ignore Light", &mut m.unlit);
                ui.add_space(6.0);
                if self.p.materials.len() > 1 && ui.button("Delete Material").clicked() {
                    self.p.materials.remove(i);
                    self.asset = None;
                }
                if let Some((old, new)) = rename {
                    // Keep every object that uses this material linked to it.
                    let objs = self.p.scenes.iter_mut().flat_map(|s| &mut s.objects).chain(self.p.prefabs.iter_mut().flat_map(|p| &mut p.objects));
                    for c in objs.flat_map(|o| &mut o.comps) {
                        match c {
                            Comp::Mesh(m) if m.material == old => m.material = new.clone(),
                            Comp::Terrain(t) if t.material == old => t.material = new.clone(),
                            _ => {}
                        }
                    }
                }
            }
            Asset::Script(i) if i < self.p.scripts.len() => {
                ui.heading("Script");
                name_field(ui, &mut self.p.scripts[i].name);
                if let Some((old, new)) = rename {
                    let objs = self.p.scenes.iter_mut().flat_map(|s| &mut s.objects).chain(self.p.prefabs.iter_mut().flat_map(|p| &mut p.objects));
                    for c in objs.flat_map(|o| &mut o.comps) {
                        if let Comp::Script(s) = c && s.name == old {
                            s.name = new.clone();
                        }
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Open").clicked() {
                        self.open_script(i);
                    }
                    if ui.button("Delete").clicked() {
                        self.p.scripts.remove(i);
                        self.asset = None;
                    }
                });
                if let Some(s) = self.p.scripts.get(i) {
                    ui.add(egui::Label::new(highlight(&s.code)));
                }
            }
            Asset::Prefab(i) if i < self.p.prefabs.len() => {
                ui.heading("Prefab");
                name_field(ui, &mut self.p.prefabs[i].name);
                ui.label(format!("{} objects", self.p.prefabs[i].objects.len()));
                if ui.button("Add to Scene").clicked() {
                    self.add_prefab(i);
                } else if ui.button("Delete Prefab").clicked() {
                    self.p.prefabs.remove(i);
                    self.asset = None;
                }
            }
            Asset::Scene(i) if i < self.p.scenes.len() => {
                ui.heading("Scene");
                name_field(ui, &mut self.p.scenes[i].name);
                ui.label(format!("{} objects", self.p.scenes[i].objects.len()));
                if i != self.scene && ui.button("Open Scene").clicked() {
                    self.open_scene(i);
                } else if self.p.scenes.len() > 1 && ui.button("Delete Scene").clicked() {
                    self.p.scenes.remove(i);
                    self.open_scene(0);
                } else if ui.button("Lighting Settings").clicked() {
                    self.win = Some(Win::Lighting);
                }
            }
            Asset::File(i) if i < self.p.files.len() => {
                let f = self.p.files[i].clone();
                ui.heading(format!("{:?}", f.kind));
                ui.label(RichText::new(&f.name).color(Color32::WHITE));
                ui.label(&f.note);
                ui.add_space(6.0);
                match f.kind {
                    FileKind::Model => {
                        if ui.button("Add to Scene").clicked() {
                            return self.add_model(&f.name);
                        }
                    }
                    FileKind::Image => {
                        if let Some(t) = self.thumb(ui.ctx(), i) {
                            let w = ui.available_width();
                            let (r, _) = ui.allocate_exact_size(vec2(w, w.min(180.0)), Sense::hover());
                            picture(ui, &t, r);
                        }
                        if ui.button("Make Material").clicked() {
                            let stem = f.name.rsplit_once('.').map_or(f.name.as_str(), |n| n.0);
                            let name = unique(stem, |n| self.p.materials.iter().any(|m| m.name == n));
                            self.p.materials.push(Material { image: f.name.clone(), color: [1.0; 3], smoothness: 0.3, ..Material::new(&name, [1.0; 3], 0.0, 0.3, Texture::None) });
                            self.folder = Folder::Materials;
                            self.asset = Some(Asset::Material(self.p.materials.len() - 1));
                            return;
                        }
                    }
                    FileKind::Sound => {
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                        ui.painter().rect_filled(r, 8.0, DARK);
                        if let Some(c) = assets::sound(&f.name) {
                            let n = (r.width() / 3.0) as usize;
                            for (k, v) in c.wave(n).into_iter().enumerate() {
                                let x = r.left() + 2.0 + k as f32 * 3.0;
                                ui.painter().vline(x, egui::Rangef::point(r.center().y).expand(1.0 + v * 24.0), Stroke::new(2.0, tint(Icon::Sound)));
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Listen").clicked() {
                                preview(&f.name);
                            }
                            if ui.button("Stop").clicked() {
                                audio::stop_all();
                            }
                            if ui.button("Add to Scene").clicked() {
                                let title = f.name.rsplit_once('.').map_or(f.name.clone(), |n| n.0.into());
                                self.create(None, |b| { b.add(&title, [0.0; 3], vec![Comp::Audio(AudioSource { sound: f.name.clone(), ..Default::default() })]); });
                            }
                        });
                        ui.label(RichText::new(format!("In a script: play_sound({:?})", f.name.rsplit_once('.').map_or(f.name.as_str(), |n| n.0))).color(DIM).size(11.0));
                    }
                    FileKind::Text => {
                        if let Some(t) = assets::text(&f.name) {
                            ui.add(egui::Label::new(RichText::new(t.chars().take(4000).collect::<String>()).monospace().size(11.0)));
                        }
                    }
                }
                ui.add_space(8.0);
                if ui.button("Delete File").clicked() {
                    self.p.files.remove(i);
                    self.asset = None;
                }
            }
            _ => self.asset = None,
        }
    }

    // ---- floating windows ----

    fn windows(&mut self, ctx: &egui::Context, io: &mut Io, link: &mut Link) {
        let Some(w) = self.win else { return };
        let mut open = true;
        let title = match w {
            Win::Lighting => "Lighting",
            Win::Settings => "Project Settings",
            Win::Build => "Build Settings",
            Win::Api => "Scripting Reference",
            Win::Prefs => "Preferences",
            Win::About => "About Snake Engine",
            Win::AddComp => "Add Component",
            Win::Ai => "Connect AI",
        };
        let size = ctx.content_rect().size();
        egui::Window::new(title).open(&mut open).collapsible(false).default_pos(pos2(size.x * 0.32, 50.0)).default_width((size.x * 0.36).max(280.0)).max_height(size.y - 110.0).vscroll(true).show(ctx, |ui| {
            let scene = self.scene;
            match w {
                Win::Lighting => {
                    let e = &mut self.p.scenes[scene].env;
                    row(ui, "Sky Color", |ui| swatch(ui, &mut e.sky));
                    row(ui, "Horizon Color", |ui| swatch(ui, &mut e.horizon));
                    row(ui, "Ground Color", |ui| swatch(ui, &mut e.ground));
                    slide(ui, "Ambient", &mut e.ambient, 0.0..=3.0);
                    slide(ui, "Fog", &mut e.fog, 0.0..=3.0);
                    ui.horizontal(|ui| {
                        for (n, s, h, a) in [("Day", [0.24, 0.42, 0.68], [0.72, 0.8, 0.88], 1.0), ("Sunset", [0.28, 0.26, 0.5], [0.98, 0.6, 0.36], 0.8), ("Night", [0.02, 0.03, 0.08], [0.08, 0.1, 0.2], 0.5)] {
                            if ui.button(n).clicked() {
                                (e.sky, e.horizon, e.ambient) = (s, h, a);
                            }
                        }
                    });
                    ui.label(RichText::new("The sun is the Directional Light in the Hierarchy.").color(DIM));
                }
                Win::Settings => {
                    row(ui, "Product Name", |ui| { ui.add(egui::TextEdit::singleline(&mut self.p.name)); });
                    let e = &mut self.p.scenes[scene].env;
                    num(ui, "Gravity", &mut e.gravity, 0.1, -100.0..=100.0);
                    ui.separator();
                    ui.label("Touch controls in this scene");
                    check(ui, "Joystick", &mut e.joystick);
                    check(ui, "Jump Button", &mut e.jump);
                    check(ui, "Fire Button", &mut e.fire);
                    check(ui, "Drag to Look", &mut e.look);
                }
                Win::Build => {
                    ui.label("Scenes in this project (the first one runs first)");
                    let mut up = None;
                    for (i, s) in self.p.scenes.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{i}   {}", s.name));
                            if i > 0 && ui.small_button("Move up").clicked() {
                                up = Some(i);
                            }
                        });
                    }
                    if let Some(i) = up {
                        self.stop();
                        self.p.scenes.swap(i, i - 1);
                        self.scene = 0;
                        self.sel = None;
                    }
                    ui.separator();
                    ui.label("Share this project as text. Paste it into Snake Engine on another device to open it there.");
                    if ui.button("Copy Project Code").clicked() {
                        ctx.copy_text(serde_json::to_string(&self.p).unwrap_or_default());
                        self.import_msg = "Copied.".into();
                    }
                    ui.separator();
                    ui.label("Replace this project with pasted code");
                    egui::ScrollArea::vertical().max_height(60.0).show(ui, |ui| ui.add(egui::TextEdit::multiline(&mut self.import).desired_rows(2).desired_width(f32::INFINITY)));
                    if ui.add_enabled(!self.import.trim().is_empty(), egui::Button::new("Import")).clicked() {
                        match serde_json::from_str::<Project>(&self.import) {
                            Ok(p) if !p.scenes.is_empty() => {
                                self.stop();
                                (self.p, self.scene, self.script, self.sel, self.asset) = (p, 0, 0, None, None);
                                self.import.clear();
                                self.import_msg = "Imported. Undo brings the old project back.".into();
                            }
                            _ => self.import_msg = "That is not a Snake Engine project.".into(),
                        }
                    }
                    ui.label(&self.import_msg);
                }
                Win::Api => {
                    ui.label("Values set with  let name = 1.0;  at the top of a script are read as this.name.");
                    for (cat, items) in game::API {
                        ui.add_space(6.0);
                        ui.label(RichText::new(*cat).size(14.0).color(Color32::WHITE));
                        egui::Grid::new(cat).num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
                            for (n, d) in *items {
                                ui.label(RichText::new(*n).monospace().color(Color32::from_rgb(150, 200, 255)).size(12.0));
                                ui.label(*d);
                                ui.end_row();
                            }
                        });
                    }
                }
                Win::Prefs => {
                    let mut z = io.zoom_pref;
                    ui.horizontal(|ui| {
                        ui.label("Interface size");
                        if ui.button(" - ").clicked() {
                            z -= 0.1;
                        }
                        ui.label(format!("{:.0}%", z * 100.0));
                        if ui.button(" + ").clicked() {
                            z += 0.1;
                        }
                    });
                    io.zoom_pref = z.clamp(0.7, 1.8);
                    ui.checkbox(&mut io.keyboard.enabled, "Use the built-in keyboard");
                    ui.checkbox(&mut self.maximize, "Maximize the Game view on Play");
                }
                Win::About => {
                    ui.vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
                        ui.painter().rect_filled(r, 14.0, HEAD);
                        egui::Image::new(&self.logo).paint_at(ui, r.shrink(8.0));
                        ui.heading("Snake Engine");
                        ui.label(concat!("Version ", env!("CARGO_PKG_VERSION")));
                        ui.label("A mobile 3D game engine written in Rust.");
                    });
                }
                Win::Ai => link.panel(ui),
                Win::AddComp => {
                    ui.add(egui::TextEdit::singleline(&mut self.comp_search).hint_text("Search").desired_width(f32::INFINITY));
                    let q = self.comp_search.to_lowercase();
                    let mut last = "";
                    let mut done = false;
                    for (cat, n, c) in self.catalog() {
                        if !n.to_lowercase().contains(&q) {
                            continue;
                        }
                        if cat != last {
                            ui.label(RichText::new(cat).color(DIM));
                            last = cat;
                        }
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                        ui.painter().rect_filled(r, 6.0, if resp.hovered() { SEL } else { DARK });
                        icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), Vec2::splat(15.0)), comp_icon(&c), tint(comp_icon(&c)));
                        ui.painter().text(r.left_center() + vec2(28.0, 0.0), Align2::LEFT_CENTER, &n, FontId::proportional(12.0), TXT);
                        if resp.clicked() && let Some(mut o) = self.sel.and_then(|s| self.get(s)) {
                            o.comps.push(c);
                            self.put(o);
                            done = true;
                        }
                    }
                    if ui.button("New Script").clicked() && let Some(mut o) = self.sel.and_then(|s| self.get(s)) {
                        let n = self.new_script();
                        o.comps.push(templates::script(&n));
                        self.put(o);
                        done = true;
                    }
                    if done {
                        self.win = None;
                    }
                }
            }
        });
        if !open {
            self.win = None;
        }
    }
}

// ---- small helpers ----

trait MapSnap {
    fn map_snap(self, on: bool) -> Self;
}
impl MapSnap for Vec3 {
    fn map_snap(self, on: bool) -> Self {
        if on { ((self * 4.0).round() / 4.0).max(Vec3::splat(0.25)) } else { self }
    }
}

const BOX: [[f32; 3]; 24] = {
    const H: f32 = 0.5;
    [
        [-H, -H, -H], [H, -H, -H], [H, -H, -H], [H, -H, H], [H, -H, H], [-H, -H, H], [-H, -H, H], [-H, -H, -H],
        [-H, H, -H], [H, H, -H], [H, H, -H], [H, H, H], [H, H, H], [-H, H, H], [-H, H, H], [-H, H, -H],
        [-H, -H, -H], [-H, H, -H], [H, -H, -H], [H, H, -H], [H, -H, H], [H, H, H], [-H, -H, H], [-H, H, H],
    ]
};

fn ring(o: Vec3, n: Vec3, r: f32) -> Vec<Vec3> {
    let (a, b) = n.normalize_or(Vec3::Y).any_orthonormal_pair();
    (0..=48).map(|i| i as f32 / 48.0 * std::f32::consts::TAU).map(|t| o + (a * t.cos() + b * t.sin()) * r).collect()
}
fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}
/// Turns the pointer position into a value along the dragged handle.
fn grab_value(d: &Drag, lens: Lens, p: Pos2) -> Option<Vec3> {
    let (o, v) = lens.ray(p);
    let plane = |n: Vec3| {
        let k = v.dot(n);
        (k.abs() > 1e-3).then(|| o + v * ((d.pos - o).dot(n) / k))
    };
    Some(match d.h {
        Handle::Axis(i) => {
            // Closest point between the pointer ray and the axis line.
            let a = d.axes[i];
            let (w, b) = (o - d.pos, a.dot(v));
            let den = 1.0 - b * b;
            if den < 1e-4 {
                return None;
            }
            Vec3::X * ((a.dot(w) - b * v.dot(w)) / den)
        }
        Handle::Plane(i) => plane(d.axes[i])?,
        Handle::Ring(i) => {
            let n = d.axes[i];
            if v.dot(n).abs() < 0.12 {
                // Seen edge on: use the horizontal and vertical movement instead.
                return Some(Vec3::X * ((p.x - p.y) * 0.01));
            }
            let q = plane(n)? - d.pos;
            let (a, b) = n.any_orthonormal_pair();
            Vec3::X * f32::atan2(q.dot(n.cross(a)), q.dot(a)) + Vec3::Y * 0.0 * b.x
        }
        Handle::All => Vec3::ZERO,
    })
}
fn unique(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    (1..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
}
fn color(c: Rgb) -> Color32 {
    Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
}
fn swatch(ui: &mut Ui, c: &mut Rgb) {
    let mut b = c.map(|v| (v * 255.0).round() as u8);
    if ui.color_edit_button_srgb(&mut b).changed() {
        *c = b.map(|v| v as f32 / 255.0);
    }
}
fn code_lines(s: &str) -> usize {
    s.split('\n').count()
}
/// "jump_power" becomes "Jump Power".
fn pretty(s: &str) -> String {
    s.split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }).collect::<Vec<_>>().join(" ")
}
fn comp_icon(c: &Comp) -> Icon {
    match c {
        Comp::Mesh(_) => Icon::Cube,
        Comp::Body(_) => Icon::Body,
        Comp::Collider(_) => Icon::Collider,
        Comp::Light(_) => Icon::Light,
        Comp::Camera(_) => Icon::Camera,
        Comp::Script(_) => Icon::Script,
        Comp::Particles(_) => Icon::Particles,
        Comp::Animation(_) => Icon::Animation,
        Comp::Ui(_) => Icon::Ui,
        Comp::Terrain(_) => Icon::Terrain,
        Comp::Audio(_) => Icon::Sound,
        Comp::Motion(_) => Icon::Animation,
    }
}
fn file_icon(k: FileKind) -> Icon {
    match k {
        FileKind::Model => Icon::Cube,
        FileKind::Image => Icon::Image,
        FileKind::Sound => Icon::Sound,
        FileKind::Text => Icon::Script,
    }
}
/// Draws a picture as large as fits into `r`, without stretching it.
fn picture(ui: &Ui, t: &egui::TextureHandle, r: Rect) {
    let s = t.resolution_vec2();
    let q = Rect::from_center_size(r.center(), s * (r.width() / s.x).min(r.height() / s.y));
    ui.painter().image(t.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}
/// Plays a sound file once, to hear what it is.
fn preview(name: &str) {
    audio::stop_all();
    if let Some(c) = assets::sound(name) {
        audio::play(c, 1.0, 1.0, false, None, None);
    }
}
fn object_icon(o: &Object) -> Icon {
    for want in [Icon::Camera, Icon::Light, Icon::Particles, Icon::Ui, Icon::Terrain, Icon::Cube, Icon::Sound] {
        if o.comps.iter().any(|c| comp_icon(c) == want) {
            return want;
        }
    }
    Icon::Empty
}

fn tab_strip<T: PartialEq + Copy>(ui: &mut Ui, tabs: &[(T, &str, Icon)], cur: &mut T) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
    let mut x = r.left() + 4.0;
    for (t, n, i) in tabs {
        let w = 40.0 + n.len() as f32 * 7.0;
        let tr = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
        x += w;
        let resp = ui.interact(tr, ui.scope_id().with(n), Sense::click());
        if resp.clicked() {
            *cur = *t;
        }
        let on = *cur == *t;
        if on && tabs.len() > 1 {
            ui.painter().rect_filled(Rect::from_min_max(pos2(tr.left() + 10.0, tr.bottom() - 3.0), pos2(tr.right() - 8.0, tr.bottom() - 1.0)), 1.0, ACCENT);
        }
        let c = if on { Color32::WHITE } else { DIM };
        icon(ui.painter(), Rect::from_center_size(tr.left_center() + vec2(16.0, 0.0), Vec2::splat(13.0)), *i, if on { ACCENT } else { DIM });
        ui.painter().text(tr.left_center() + vec2(28.0, 0.0), Align2::LEFT_CENTER, n, FontId::proportional(12.5), c);
    }
}

/// A foldable component block. Returns 0 to remove, 1 to move up, 2 to move down.
fn section(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, title: &str, i: Icon, menu: bool, body: impl FnOnce(&mut Ui)) -> Option<u8> {
    let id = egui::Id::unique(("section", id));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, true));
    let mut act = None;
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    ui.painter().rect_filled(r.shrink2(vec2(5.0, 1.0)), 7.0, HEAD);
    let c = r.left_center() + vec2(15.0, 0.0);
    let v = if open { vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.5, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.5, 4.0)] };
    ui.painter().add(egui::Shape::convex_polygon(v, TXT, Stroke::NONE));
    icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(32.0, 0.0), Vec2::splat(15.0)), i, tint(i));
    clipped_text(ui, Rect::from_min_max(pos2(r.left() + 46.0, r.top()), pos2(r.right() - 38.0, r.bottom())), title, 12.5, Color32::WHITE, false);
    if menu {
        let m = Rect::from_min_max(pos2(r.right() - 36.0, r.top() + 4.0), r.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(m).id_salt((id, "menu")), |ui| {
            ui.menu_button("...", |ui| {
                for (k, n) in ["Remove Component", "Move Up", "Move Down"].iter().enumerate() {
                    if ui.add(egui::Button::new(*n).min_size(vec2(140.0, 24.0))).clicked() {
                        act = Some(k as u8);
                    }
                }
            });
        });
        // Continue below the header, wherever the menu button left the cursor.
        ui.advance_cursor_after_rect(r);
    }
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if open {
        ui.push_id(id, |ui| egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 6, top: 4, bottom: 6 }).show(ui, body));
    }
    act
}
fn row<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(82.0, 24.0), Sense::hover());
        clipped_text(ui, r, label, 12.0, TXT, false);
        f(ui);
    });
}
fn num(ui: &mut Ui, l: &str, v: &mut f32, speed: f32, range: std::ops::RangeInclusive<f32>) {
    row(ui, l, |ui| {
        let w = ui.available_width() - 4.0;
        field(ui, w, egui::DragValue::new(v).speed(speed).range(range).max_decimals(3));
    });
}
fn field(ui: &mut Ui, w: f32, d: egui::DragValue<'_>) {
    ui.scope(|ui| {
        let v = &mut ui.visuals_mut().widgets;
        v.inactive.weak_bg_fill = FIELD;
        v.inactive.bg_fill = FIELD;
        ui.add_sized([w, 24.0], d);
    });
}
fn slide(ui: &mut Ui, l: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    row(ui, l, |ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(30.0);
        ui.add(egui::Slider::new(v, range).max_decimals(2));
    });
}
fn check(ui: &mut Ui, l: &str, v: &mut bool) {
    row(ui, l, |ui| ui.checkbox(v, ""));
}
fn axes_row(ui: &mut Ui, l: &str, v: &mut [f32], speed: f32) {
    row(ui, l, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let w = (ui.available_width() - 4.0) / v.len() as f32 - 13.0;
        for (i, x) in v.iter_mut().enumerate() {
            ui.label(RichText::new(["X", "Y", "Z"][i]).size(10.5).color(AXES[i]));
            field(ui, w.max(20.0), egui::DragValue::new(x).speed(speed).max_decimals(2));
        }
    });
}
fn vec3(ui: &mut Ui, l: &str, v: &mut Vec3, speed: f32) {
    let mut a = v.to_array();
    axes_row(ui, l, &mut a, speed);
    *v = a.into();
}
fn vec2_row(ui: &mut Ui, l: &str, v: &mut [f32; 2], speed: f32) {
    axes_row(ui, l, v, speed);
}
fn combo(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, v: &mut String, items: impl Iterator<Item = String>) {
    egui::ComboBox::from_id_salt(id).width(ui.available_width() - 8.0).truncate().selected_text(v.clone()).show_ui(ui, |ui| {
        for i in items {
            ui.selectable_value(v, i.clone(), i);
        }
    });
}
fn pick<T: PartialEq + Copy + std::fmt::Debug>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug + Copy, v: &mut T, items: &[T]) {
    egui::ComboBox::from_id_salt(id).width(ui.available_width() - 8.0).truncate().selected_text(format!("{v:?}")).show_ui(ui, |ui| {
        for i in items {
            ui.selectable_value(v, *i, format!("{i:?}"));
        }
    });
}

/// Colours keywords, numbers, strings, comments and calls.
fn highlight(s: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mut add = |t: &str, c: Color32| job.append(t, 0.0, egui::TextFormat::simple(FontId::monospace(13.0), c));
    let b: Vec<(usize, char)> = s.char_indices().collect();
    let end = |i: usize| b.get(i).map_or(s.len(), |c| c.0);
    let mut i = 0;
    while i < b.len() {
        let (start, c) = (i, b[i].1);
        let col;
        if s[b[i].0..].starts_with("//") {
            while i < b.len() && b[i].1 != '\n' {
                i += 1;
            }
            col = Color32::from_rgb(106, 153, 85);
        } else if c == '"' {
            i += 1;
            while i < b.len() && b[i].1 != '"' && b[i].1 != '\n' {
                i += 1;
            }
            i = (i + 1).min(b.len());
            col = Color32::from_rgb(214, 157, 133);
        } else if c.is_alphabetic() || c == '_' {
            while i < b.len() && (b[i].1.is_alphanumeric() || b[i].1 == '_') {
                i += 1;
            }
            col = match &s[b[start].0..end(i)] {
                "fn" | "let" | "if" | "else" | "return" | "for" | "in" | "while" | "loop" | "break" | "continue" | "true" | "false" | "this" | "const" | "switch" => Color32::from_rgb(86, 156, 214),
                _ if b.get(i).is_some_and(|c| c.1 == '(') => Color32::from_rgb(220, 220, 170),
                _ => Color32::from_rgb(200, 220, 240),
            };
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].1.is_ascii_digit() || b[i].1 == '.') {
                i += 1;
            }
            col = Color32::from_rgb(181, 206, 168);
        } else {
            i += 1;
            col = Color32::from_rgb(200, 200, 200);
        }
        add(&s[b[start].0..end(i)], col);
    }
    job
}
