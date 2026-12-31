//! Data model: projects, scenes, game objects and their components.
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub type Id = u64;
pub type Rgb = [f32; 3];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub id: Id,
    pub name: String,
    pub active: bool,
    pub tag: String,
    pub parent: Option<Id>,
    pub pos: Vec3,
    /// Euler angles in degrees, applied in Y-X-Z order.
    pub rot: Vec3,
    pub scale: Vec3,
    pub comps: Vec<Comp>,
}

impl Object {
    pub fn new(id: Id, name: &str) -> Self {
        Self { id, name: name.into(), active: true, tag: "Untagged".into(), parent: None, pos: Vec3::ZERO, rot: Vec3::ZERO, scale: Vec3::ONE, comps: vec![] }
    }
    pub fn quat(&self) -> Quat {
        euler(self.rot)
    }
    pub fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.quat(), self.pos)
    }
}

pub fn euler(r: Vec3) -> Quat {
    Quat::from_euler(EulerRot::YXZ, r.y.to_radians(), r.x.to_radians(), r.z.to_radians())
}
pub fn to_euler(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// Returns the component of the given kind, if the object has one.
#[macro_export]
macro_rules! comp {
    ($o:expr, $k:ident) => {
        $o.comps.iter().find_map(|c| if let $crate::scene::Comp::$k(x) = c { Some(x) } else { None })
    };
    (mut $o:expr, $k:ident) => {
        $o.comps.iter_mut().find_map(|c| if let $crate::scene::Comp::$k(x) = c { Some(x) } else { None })
    };
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Comp {
    Mesh(MeshRenderer),
    Body(Rigidbody),
    Collider(Collider),
    Light(Light),
    Camera(Camera),
    Script(ScriptRef),
    Particles(Particles),
    Animation(Animation),
    Ui(UiElement),
    Terrain(Terrain),
    Audio(AudioSource),
    Motion(Motion),
}

impl Comp {
    pub fn title(&self) -> String {
        match self {
            Comp::Mesh(_) => "Mesh Renderer".into(),
            Comp::Body(_) => "Rigidbody".into(),
            Comp::Collider(c) => format!("{} Collider", c.shape.name()),
            Comp::Light(_) => "Light".into(),
            Comp::Camera(_) => "Camera".into(),
            Comp::Script(s) => format!("{} (Script)", s.name),
            Comp::Particles(_) => "Particle System".into(),
            Comp::Animation(_) => "Animation".into(),
            Comp::Ui(u) => format!("UI {:?}", u.kind),
            Comp::Terrain(_) => "Terrain".into(),
            Comp::Audio(_) => "Audio Source".into(),
            Comp::Motion(_) => "Model Animation".into(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshRenderer {
    pub mesh: String,
    pub material: String,
    pub tint: Rgb,
    pub shadows: bool,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Rigidbody {
    pub mass: f32,
    pub drag: f32,
    pub angular_drag: f32,
    pub gravity: bool,
    pub kinematic: bool,
    pub freeze_rotation: bool,
}
impl Default for Rigidbody {
    fn default() -> Self {
        Self { mass: 1.0, drag: 0.0, angular_drag: 0.05, gravity: true, kinematic: false, freeze_rotation: false }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Shape {
    Box,
    Sphere,
    Capsule,
    Mesh,
}
impl Shape {
    pub const ALL: [Shape; 4] = [Shape::Box, Shape::Sphere, Shape::Capsule, Shape::Mesh];
    pub fn name(self) -> &'static str {
        match self {
            Shape::Box => "Box",
            Shape::Sphere => "Sphere",
            Shape::Capsule => "Capsule",
            Shape::Mesh => "Mesh",
        }
    }
    pub fn for_mesh(m: &str) -> Shape {
        match m {
            "Cube" => Shape::Box,
            "Sphere" => Shape::Sphere,
            "Capsule" => Shape::Capsule,
            _ => Shape::Mesh,
        }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Collider {
    pub shape: Shape,
    pub trigger: bool,
    pub center: Vec3,
    pub size: Vec3,
    pub friction: f32,
    pub bounce: f32,
}
impl Collider {
    pub fn new(shape: Shape) -> Self {
        Self { shape, trigger: false, center: Vec3::ZERO, size: Vec3::ONE, friction: 0.6, bounce: 0.0 }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub kind: LightKind,
    pub color: Rgb,
    pub intensity: f32,
    pub range: f32,
    pub angle: f32,
    pub shadows: bool,
}
impl Light {
    pub fn new(kind: LightKind) -> Self {
        let sun = kind == LightKind::Directional;
        Self { kind, color: [1.0, 0.957, 0.839], intensity: if sun { 1.0 } else { 3.0 }, range: 10.0, angle: 30.0, shadows: sun }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub fov: f32,
    pub near: f32,
    pub far: f32,
    pub orthographic: bool,
    pub size: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self { fov: 60.0, near: 0.1, far: 300.0, orthographic: false, size: 5.0 }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(untagged)]
pub enum Var {
    Bool(bool),
    Num(f32),
    Text(String),
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptRef {
    pub name: String,
    pub enabled: bool,
    /// Public fields overridden in the Inspector.
    pub vars: BTreeMap<String, Var>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Particles {
    pub rate: f32,
    pub lifetime: f32,
    pub speed: f32,
    pub spread: f32,
    pub size: f32,
    pub end_size: f32,
    pub gravity: f32,
    pub color: Rgb,
    pub end_color: Rgb,
    pub additive: bool,
}
impl Default for Particles {
    fn default() -> Self {
        Self { rate: 30.0, lifetime: 1.5, speed: 3.0, spread: 25.0, size: 0.35, end_size: 0.0, gravity: 0.0, color: [1.0, 0.75, 0.2], end_color: [1.0, 0.15, 0.05], additive: true }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub t: f32,
    pub pos: Vec3,
    pub rot: Vec3,
    pub scale: Vec3,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Animation {
    pub keys: Vec<Key>,
    pub looped: bool,
    pub ping_pong: bool,
    pub speed: f32,
}
impl Default for Animation {
    fn default() -> Self {
        Self { keys: vec![], looped: true, ping_pong: false, speed: 1.0 }
    }
}
impl Animation {
    pub fn length(&self) -> f32 {
        self.keys.last().map_or(0.0, |k| k.t)
    }
    pub fn sample(&self, time: f32) -> Option<Key> {
        let len = self.length();
        let (a0, z) = (self.keys.first()?, self.keys.last()?);
        if len <= 0.0 {
            return Some(a0.clone());
        }
        let t = match (self.looped, self.ping_pong) {
            (_, true) => {
                let m = time.rem_euclid(len * 2.0);
                if m > len { len * 2.0 - m } else { m }
            }
            (true, _) => time.rem_euclid(len),
            _ => time.min(len),
        };
        if t <= a0.t {
            return Some(a0.clone());
        }
        for w in self.keys.windows(2) {
            if t <= w[1].t {
                let f = (t - w[0].t) / (w[1].t - w[0].t).max(1e-5);
                let f = f * f * (3.0 - 2.0 * f);
                return Some(Key { t, pos: w[0].pos.lerp(w[1].pos, f), rot: w[0].rot.lerp(w[1].rot, f), scale: w[0].scale.lerp(w[1].scale, f) });
            }
        }
        Some(z.clone())
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum UiKind {
    Text,
    Button,
    Panel,
    Bar,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct UiElement {
    pub kind: UiKind,
    pub text: String,
    /// 0..1 on each axis; (0,0) is the top left of the screen.
    pub anchor: [f32; 2],
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub font: f32,
    pub color: Rgb,
    pub back: Rgb,
    pub value: f32,
}
impl UiElement {
    pub fn new(kind: UiKind) -> Self {
        let size = match kind {
            UiKind::Text => [200.0, 40.0],
            UiKind::Button => [150.0, 44.0],
            UiKind::Panel => [300.0, 180.0],
            UiKind::Bar => [200.0, 18.0],
        };
        let text = if kind == UiKind::Panel || kind == UiKind::Bar { "" } else { "New Text" };
        Self { kind, text: text.into(), anchor: [0.5, 0.5], offset: [0.0; 2], size, font: 24.0, color: [1.0; 3], back: [0.17, 0.36, 0.53], value: 1.0 }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Terrain {
    pub size: f32,
    pub height: f32,
    pub detail: f32,
    pub seed: u32,
    pub flat_center: f32,
    pub material: String,
}
impl Default for Terrain {
    fn default() -> Self {
        Self { size: 60.0, height: 6.0, detail: 4.0, seed: 1, flat_center: 0.0, material: "Grass".into() }
    }
}
impl Terrain {
    pub fn mesh_key(&self) -> String {
        format!("terrain:{}:{}:{}:{}:{}", self.size, self.height, self.detail, self.seed, self.flat_center)
    }
}

/// Plays a sound file from an object.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSource {
    pub sound: String,
    pub volume: f32,
    pub pitch: f32,
    pub looped: bool,
    pub play_on_start: bool,
    /// Quieter with distance, and heard from its side.
    pub in_world: bool,
    pub range: f32,
}
impl Default for AudioSource {
    fn default() -> Self {
        Self { sound: String::new(), volume: 1.0, pitch: 1.0, looped: false, play_on_start: true, in_world: false, range: 20.0 }
    }
}
/// Plays an animation that came inside a model.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub clip: String,
    pub speed: f32,
    pub looped: bool,
    #[serde(skip)]
    pub time: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Self { clip: String::new(), speed: 1.0, looped: true, time: 0.0 }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum FileKind {
    Model,
    Image,
    Sound,
    Text,
}
/// An imported file. Its contents are stored beside the project.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct FileRef {
    pub name: String,
    pub kind: FileKind,
    pub note: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub name: String,
    pub color: Rgb,
    pub metallic: f32,
    pub smoothness: f32,
    pub emission: f32,
    pub texture: Texture,
    pub tiling: f32,
    /// Picture files, or pictures inside a model; empty means none.
    pub image: String,
    pub normal_map: String,
    pub metal_map: String,
    pub glow_map: String,
    pub glow: Rgb,
    pub opacity: f32,
    pub blend: bool,
    /// Hides pixels that are more see-through than this.
    pub cutoff: f32,
    pub unlit: bool,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            color: [0.8; 3],
            metallic: 0.0,
            smoothness: 0.5,
            emission: 0.0,
            texture: Texture::None,
            tiling: 1.0,
            image: String::new(),
            normal_map: String::new(),
            metal_map: String::new(),
            glow_map: String::new(),
            glow: [0.0; 3],
            opacity: 1.0,
            blend: false,
            cutoff: 0.0,
            unlit: false,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Texture {
    None,
    Checker,
    Bricks,
    Wood,
    Grass,
    Prototype,
}
impl Texture {
    pub const ALL: [Texture; 6] = [Texture::None, Texture::Checker, Texture::Bricks, Texture::Wood, Texture::Grass, Texture::Prototype];
}
impl Material {
    pub fn new(name: &str, color: Rgb, metallic: f32, smoothness: f32, texture: Texture) -> Self {
        Self { name: name.into(), color, metallic, smoothness, texture, ..Default::default() }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Script {
    pub name: String,
    pub code: String,
}
/// A saved object tree; the first object is the root.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefab {
    pub name: String,
    pub objects: Vec<Object>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Env {
    pub sky: Rgb,
    pub horizon: Rgb,
    pub ground: Rgb,
    pub ambient: f32,
    pub fog: f32,
    pub gravity: f32,
    pub joystick: bool,
    pub jump: bool,
    pub fire: bool,
    pub look: bool,
}
impl Default for Env {
    fn default() -> Self {
        Self { sky: [0.24, 0.42, 0.68], horizon: [0.72, 0.8, 0.88], ground: [0.37, 0.35, 0.33], ambient: 1.0, fog: 0.0, gravity: -9.81, joystick: true, jump: true, fire: false, look: true }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub objects: Vec<Object>,
    pub env: Env,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub template: String,
    pub scenes: Vec<Scene>,
    pub materials: Vec<Material>,
    pub scripts: Vec<Script>,
    pub prefabs: Vec<Prefab>,
    #[serde(default)]
    pub files: Vec<FileRef>,
    pub next_id: Id,
}

impl Project {
    pub fn material(&self, name: &str) -> Option<&Material> {
        self.materials.iter().find(|m| m.name == name)
    }
}

pub fn index(objs: &[Object]) -> HashMap<Id, usize> {
    objs.iter().enumerate().map(|(i, o)| (o.id, i)).collect()
}

/// World matrix and "active in hierarchy" flag for every object.
pub fn world_matrices(objs: &[Object]) -> Vec<(Mat4, bool)> {
    let ix = index(objs);
    (0..objs.len()).map(|i| world_of(objs, &ix, i)).collect()
}
pub fn world_of(objs: &[Object], ix: &HashMap<Id, usize>, i: usize) -> (Mat4, bool) {
    let (mut m, mut a, mut p) = (objs[i].local(), objs[i].active, objs[i].parent);
    for _ in 0..32 {
        let Some(&j) = p.and_then(|p| ix.get(&p)) else { break };
        m = objs[j].local() * m;
        a &= objs[j].active;
        p = objs[j].parent;
    }
    (m, a)
}

/// The ids of `root` and everything below it, parents first.
pub fn subtree(objs: &[Object], root: Id) -> Vec<Id> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        out.extend(objs.iter().filter(|o| o.parent == Some(p)).map(|o| o.id));
        i += 1;
    }
    out
}

/// Copies an object tree, giving every object a fresh id.
pub fn instantiate(src: &[Object], next: &mut Id) -> Vec<Object> {
    let mut map = HashMap::new();
    for o in src {
        map.insert(o.id, *next);
        *next += 1;
    }
    src.iter()
        .map(|o| {
            let mut n = o.clone();
            n.id = map[&o.id];
            n.parent = o.parent.map(|p| *map.get(&p).unwrap_or(&p));
            n
        })
        .collect()
}
