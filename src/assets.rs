//! Imported files and everything made from them: models, images, sounds, texts and custom shapes.
use crate::audio;
use crate::mesh::{self, Mesh};
use crate::scene::{FileKind, Material, Project};
use crate::shape::Shape3;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

/// One mesh with one material.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    pub mat: usize,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
    pub parts: Vec<usize>,
    pub skin: Option<usize>,
}
impl Node {
    pub fn new(name: &str, parent: Option<usize>, m: Mat4) -> Self {
        let (s, r, t) = m.to_scale_rotation_translation();
        let ok = s.is_finite() && r.is_finite() && t.is_finite();
        let (s, r, t) = if ok { (s, r.normalize(), t) } else { (Vec3::ONE, Quat::IDENTITY, Vec3::ZERO) };
        Self { name: name.into(), parent, t, r, s, parts: vec![], skin: None }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Skin {
    pub joints: Vec<usize>,
    pub inv: Vec<Mat4>,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Path {
    Move,
    Turn,
    Size,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub node: usize,
    pub path: Path,
    pub times: Vec<f32>,
    pub vals: Vec<[f32; 4]>,
    pub step: bool,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    pub len: f32,
    pub tracks: Vec<Track>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Model {
    pub parts: Vec<Part>,
    pub mats: Vec<Material>,
    pub images: Vec<Vec<u8>>,
    /// Parents always come before their children.
    pub nodes: Vec<Node>,
    pub skins: Vec<Skin>,
    pub clips: Vec<Clip>,
}

pub type Pose = Vec<(Vec3, Quat, Vec3)>;

impl Model {
    /// Cleans up after an importer: sorts nodes, repairs meshes, checks indices.
    pub fn finish(mut self) -> Result<Self, String> {
        let n = self.nodes.len();
        let mut order = Vec::with_capacity(n);
        let mut kids: Vec<Vec<usize>> = vec![vec![]; n];
        let mut stack = vec![];
        for (i, x) in self.nodes.iter().enumerate() {
            match x.parent.filter(|p| *p < n && *p != i) {
                Some(p) => kids[p].push(i),
                None => stack.push(i),
            }
        }
        stack.reverse();
        while let Some(i) = stack.pop() {
            order.push(i);
            stack.extend(kids[i].iter().rev());
        }
        let mut map = vec![usize::MAX; n];
        order.iter().enumerate().for_each(|(new, old)| map[*old] = new);
        self.nodes = order.iter().map(|i| {
            let mut x = self.nodes[*i].clone();
            x.parent = x.parent.map(|p| map[p]).filter(|p| *p != usize::MAX);
            x.parts.retain(|p| *p < self.parts.len());
            x.skin = x.skin.filter(|s| *s < self.skins.len());
            x
        }).collect();
        let count = self.nodes.len();
        for s in &mut self.skins {
            s.joints.iter_mut().for_each(|j| *j = map.get(*j).copied().filter(|j| *j < count).unwrap_or(0));
            s.inv.resize(s.joints.len(), Mat4::IDENTITY);
        }
        for c in &mut self.clips {
            c.tracks.iter_mut().for_each(|t| t.node = map.get(t.node).copied().unwrap_or(usize::MAX));
            c.tracks.retain(|t| t.node < count && !t.times.is_empty() && t.times.len() == t.vals.len());
            c.len = c.tracks.iter().filter_map(|t| t.times.last()).fold(0.0, |a: f32, b| a.max(*b));
        }
        self.clips.retain(|c| !c.tracks.is_empty());
        for (i, c) in self.clips.iter_mut().enumerate() {
            if c.name.is_empty() {
                c.name = format!("Clip {}", i + 1);
            }
        }
        self.parts.iter_mut().for_each(|p| p.mesh.fix());
        if self.mats.is_empty() {
            self.mats.push(Material::default());
        }
        if self.parts.iter().all(|p| p.mesh.idx.is_empty()) && self.clips.is_empty() {
            return Err("There are no surfaces in this file.".into());
        }
        Ok(self)
    }
    pub fn rest(&self) -> Pose {
        self.nodes.iter().map(|n| (n.t, n.r, n.s)).collect()
    }
    /// Finds a clip by name, or by part of its name.
    pub fn clip(&self, name: &str) -> Option<&Clip> {
        let q = name.to_lowercase();
        self.clips.iter().find(|c| c.name == name).or_else(|| self.clips.iter().filter(|c| !q.is_empty() && c.name.to_lowercase().contains(&q)).min_by_key(|c| c.name.len()))
    }
    pub fn pose(&self, clip: &str, time: f32, looped: bool) -> Pose {
        let mut p = self.rest();
        let Some(c) = self.clip(clip) else { return p };
        let t = if looped && c.len > 0.0 { time.rem_euclid(c.len) } else { time.clamp(0.0, c.len) };
        for k in &c.tracks {
            let j = k.times.partition_point(|x| *x <= t);
            let (a, b) = (j.saturating_sub(1), j.min(k.times.len() - 1));
            let span = k.times[b] - k.times[a];
            let f = if k.step || span <= 0.0 { 0.0 } else { ((t - k.times[a]) / span).clamp(0.0, 1.0) };
            let (x, y) = (k.vals[a], k.vals[b]);
            let v = |q: [f32; 4]| Vec3::new(q[0], q[1], q[2]);
            match k.path {
                Path::Move => p[k.node].0 = v(x).lerp(v(y), f),
                Path::Size => p[k.node].2 = v(x).lerp(v(y), f),
                Path::Turn => p[k.node].1 = Quat::from_array(x).normalize().slerp(Quat::from_array(y).normalize(), f),
            }
        }
        p
    }
    pub fn globals(&self, pose: &Pose) -> Vec<Mat4> {
        let mut g: Vec<Mat4> = Vec::with_capacity(pose.len());
        for (n, (t, r, s)) in self.nodes.iter().zip(pose) {
            let l = Mat4::from_scale_rotation_translation(*s, *r, *t);
            g.push(n.parent.map_or(l, |p| g[p] * l));
        }
        g
    }
    /// Joint matrices for a skin in a given pose.
    pub fn joints(&self, skin: usize, g: &[Mat4]) -> Vec<Mat4> {
        let s = &self.skins[skin];
        s.joints.iter().zip(&s.inv).map(|(j, i)| g[*j] * *i).collect()
    }
    /// Everything in one mesh, standing still.
    pub fn merged(&self) -> Mesh {
        let g = self.globals(&self.rest());
        let mut out = Mesh::default();
        for (n, m) in self.nodes.iter().zip(&g) {
            for p in n.parts.iter().map(|p| &self.parts[*p].mesh) {
                match n.skin.filter(|_| !p.joints.is_empty()) {
                    Some(s) => {
                        let j = self.joints(s, &g);
                        let mut q = p.clone();
                        for i in 0..q.pos.len() {
                            let mut b = Mat4::ZERO;
                            for k in 0..4 {
                                b += j.get(p.joints[i][k] as usize).copied().unwrap_or(Mat4::IDENTITY) * p.weights[i][k];
                            }
                            q.pos[i] = b.transform_point3(p.pos[i]);
                            q.nrm[i] = b.transform_vector3(p.nrm[i]).normalize_or(Vec3::Y);
                        }
                        out.append(&q, Mat4::IDENTITY);
                    }
                    None => out.append(p, *m),
                }
            }
        }
        out
    }
}

pub fn pack(m: &Model) -> Vec<u8> {
    let mut v = vec![1];
    v.extend(miniz_oxide::deflate::compress_to_vec(&bincode::serialize(m).unwrap_or_default(), 4));
    v
}
fn unpack(b: &[u8]) -> Option<Model> {
    (b.first() == Some(&1)).then_some(())?;
    bincode::deserialize(&miniz_oxide::inflate::decompress_to_vec(&b[1..]).ok()?).ok()
}

pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}
/// Decodes an image and shrinks it when it is too big for a phone's graphics memory.
pub fn decode_image(bytes: &[u8], name: &str) -> Option<Picture> {
    let fmt = image::guess_format(bytes).ok().or_else(|| image::ImageFormat::from_path(name.to_lowercase()).ok()).unwrap_or(image::ImageFormat::Tga);
    let i = image::load_from_memory_with_format(bytes, fmt).ok()?;
    let max = if cfg!(target_arch = "wasm32") { 1024 } else { 2048 };
    let i = if i.width().max(i.height()) > max { i.resize(max, max, image::imageops::FilterType::Triangle) } else { i };
    let i = i.to_rgba8();
    Some(Picture { size: [i.width() as usize, i.height() as usize], rgba: i.into_raw() })
}

type Sculpt = Arc<(Vec<f32>, Vec<u8>)>;
#[derive(Default)]
struct Store {
    models: HashMap<String, Arc<Model>>,
    images: HashMap<String, Arc<Vec<u8>>>,
    sounds: HashMap<String, Arc<audio::Clip>>,
    texts: HashMap<String, Arc<String>>,
    meshes: HashMap<String, Arc<Mesh>>,
    shapes: HashMap<String, (u64, Shape3)>,
    sculpts: HashMap<String, Sculpt>,
    made: HashMap<String, String>,
    rev: u64,
    epoch: u64,
}
static STORE: LazyLock<RwLock<Store>> = LazyLock::new(Default::default);
fn read() -> std::sync::RwLockReadGuard<'static, Store> {
    STORE.read().unwrap_or_else(|e| e.into_inner())
}
fn write() -> std::sync::RwLockWriteGuard<'static, Store> {
    STORE.write().unwrap_or_else(|e| e.into_inner())
}

/// Forgets everything; called when another project opens.
pub fn clear() {
    let mut s = write();
    let e = s.epoch + 1;
    *s = Store { epoch: e, rev: s.rev + 1, ..Default::default() };
}
pub fn epoch() -> u64 {
    read().epoch
}

/// Makes a stored file ready for use.
pub fn load(name: &str, kind: FileKind, bytes: Vec<u8>) -> Result<(), String> {
    match kind {
        FileKind::Model => {
            let m = unpack(&bytes).ok_or("The saved copy of this model is damaged.")?;
            let mut s = write();
            s.meshes.retain(|k, _| !k.starts_with("model:"));
            s.models.insert(name.into(), Arc::new(m));
        }
        FileKind::Image => {
            write().images.insert(name.into(), Arc::new(bytes));
        }
        FileKind::Sound => {
            let c = audio::decode(&bytes, name)?;
            write().sounds.insert(name.into(), Arc::new(c));
        }
        FileKind::Text => {
            write().texts.insert(name.into(), Arc::new(String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    Ok(())
}
pub fn has(name: &str) -> bool {
    let s = read();
    s.models.contains_key(name) || s.images.contains_key(name) || s.sounds.contains_key(name) || s.texts.contains_key(name)
}
pub fn model(name: &str) -> Option<Arc<Model>> {
    read().models.get(name).cloned()
}
/// Splits "model:Name" or "model:Name/3" into the model name and part number.
pub fn model_key(key: &str) -> Option<(&str, Option<usize>)> {
    let k = key.strip_prefix("model:")?;
    match k.rsplit_once('/').and_then(|(a, b)| Some((a, b.parse().ok()?))) {
        Some((a, n)) => Some((a, Some(n))),
        None => Some((k, None)),
    }
}
/// Raw bytes of an image file, or of an image inside a model ("model:Name:2").
pub fn image(key: &str) -> Option<Arc<Vec<u8>>> {
    if let Some((m, i)) = key.strip_prefix("model:").and_then(|k| k.rsplit_once(':')) {
        return model(m)?.images.get(i.parse::<usize>().ok()?).map(|b| Arc::new(b.clone()));
    }
    read().images.get(key).cloned()
}
pub fn sound(name: &str) -> Option<Arc<audio::Clip>> {
    let s = read();
    s.sounds.get(name).or_else(|| s.sounds.iter().find(|(k, _)| k.rsplit_once('.').map_or(k.as_str(), |a| a.0).eq_ignore_ascii_case(name)).map(|k| k.1)).cloned()
}
pub fn text(name: &str) -> Option<Arc<String>> {
    read().texts.get(name).cloned()
}
pub fn sculpt(hash: &str) -> Option<Sculpt> {
    read().sculpts.get(hash).cloned()
}
/// Remembers hand made terrain and returns a short name for it.
pub fn put_sculpt(h: &[f32], paint: &[u8]) -> String {
    let mut x: u64 = 0xcbf29ce484222325;
    for v in h.iter().map(|f| f.to_bits()).chain(paint.iter().map(|b| *b as u32)) {
        x = (x ^ v as u64).wrapping_mul(0x100000001b3);
    }
    let k = format!("{x:x}");
    if !read().sculpts.contains_key(&k) {
        let mut s = write();
        if s.sculpts.len() > 24 {
            s.sculpts.clear();
        }
        s.sculpts.insert(k.clone(), Arc::new((h.to_vec(), paint.to_vec())));
    }
    k
}

/// The triangles behind a mesh name.
pub fn mesh(key: &str) -> Arc<Mesh> {
    if let Some(m) = read().meshes.get(key) {
        return m.clone();
    }
    let m = if let Some((name, part)) = model_key(key) {
        // Not loaded yet: show nothing, and ask again next time.
        let Some(m) = model(name) else { return Arc::new(Mesh::default()) };
        match part {
            Some(i) => m.parts.get(i).map(|p| p.mesh.clone()).unwrap_or_default(),
            None => m.merged(),
        }
    } else if let Some(n) = key.strip_prefix("shape:") {
        read().shapes.get(n).map(|s| s.1.to_mesh()).unwrap_or_default()
    } else {
        mesh::build(key)
    };
    let m = Arc::new(m);
    let mut s = write();
    if key.starts_with("terrain:") && s.meshes.keys().filter(|k| k.starts_with("terrain:")).count() > 8 {
        s.meshes.retain(|k, _| !k.starts_with("terrain:"));
    }
    s.meshes.insert(key.into(), m.clone());
    m
}
/// Changes whenever a custom shape is edited.
pub fn revision(key: &str) -> u64 {
    key.strip_prefix("shape:").and_then(|n| read().shapes.get(n).map(|s| s.0)).unwrap_or(0)
}
/// Copies shapes, made sounds and songs from the project when they changed.
pub fn sync(p: &Project) {
    for x in &p.shapes {
        if read().shapes.get(&x.name).is_none_or(|s| s.1 != *x) {
            let mut s = write();
            s.rev += 1;
            let r = s.rev;
            s.shapes.insert(x.name.clone(), (r, x.clone()));
            s.meshes.remove(&format!("shape:{}", x.name));
        }
    }
    let mut make = |name: &str, sig: String, f: &dyn Fn() -> audio::Clip| {
        if read().made.get(name) != Some(&sig) {
            let c = Arc::new(f());
            let mut s = write();
            s.sounds.insert(name.into(), c);
            s.made.insert(name.into(), sig);
        }
    };
    for x in &p.fx {
        make(&x.name, format!("{x:?}"), &|| x.render());
    }
    for x in &p.songs {
        make(&x.name, format!("{x:?}"), &|| x.render());
    }
}
