//! Imported files and everything made from them: models, images, sounds and texts.
use crate::audio;
use crate::mesh::{self, Mesh};
use crate::scene::{FileKind, Material};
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
    /// Makes everything larger or smaller by putting it all under one more node.
    pub fn resize(&mut self, by: f32) {
        for n in &mut self.nodes {
            n.parent = Some(n.parent.map_or(0, |p| p + 1));
        }
        self.nodes.insert(0, Node::new("Size", None, Mat4::from_scale(Vec3::splat(by))));
        self.skins.iter_mut().flat_map(|s| &mut s.joints).for_each(|j| *j += 1);
        self.clips.iter_mut().flat_map(|c| &mut c.tracks).for_each(|t| t.node += 1);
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

/// The longest side a picture may have.
pub const BIG: u32 = if cfg!(target_arch = "wasm32") { 1024 } else { 2048 };
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}
/// Decodes an image and shrinks it when it is too big for a phone's graphics memory.
pub fn decode_image(bytes: &[u8], name: &str, max: u32) -> Option<Picture> {
    let fmt = image::guess_format(bytes).ok().or_else(|| image::ImageFormat::from_path(name.to_lowercase()).ok()).unwrap_or(image::ImageFormat::Tga);
    let i = image::load_from_memory_with_format(bytes, fmt).ok()?;
    let i = if i.width().max(i.height()) > max { i.resize(max, max, image::imageops::FilterType::Triangle) } else { i };
    let i = i.to_rgba8();
    Some(Picture { size: [i.width() as usize, i.height() as usize], rgba: i.into_raw() })
}

/// Tests that use the store take turns.
#[cfg(test)]
pub static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Default)]
struct Store {
    models: HashMap<String, Arc<Model>>,
    images: HashMap<String, Arc<Vec<u8>>>,
    sounds: HashMap<String, Arc<audio::Clip>>,
    texts: HashMap<String, Arc<String>>,
    meshes: HashMap<String, Arc<Mesh>>,
    /// Pictures decoded ahead of time, waiting to go to the graphics chip.
    ready: HashMap<String, Picture>,
    epoch: u64,
    rev: u64,
}
static STORE: LazyLock<RwLock<Store>> = LazyLock::new(Default::default);
fn read() -> std::sync::RwLockReadGuard<'static, Store> {
    STORE.read().unwrap_or_else(|e| e.into_inner())
}
fn write() -> std::sync::RwLockWriteGuard<'static, Store> {
    STORE.write().unwrap_or_else(|e| e.into_inner())
}

/// Forgets everything, for when another project opens. Returns a ticket for loading into the new one.
pub fn clear() -> u64 {
    let mut s = write();
    let (epoch, rev) = (s.epoch + 1, s.rev + 1);
    *s = Store { epoch, rev, ..Default::default() };
    epoch
}
pub fn epoch() -> u64 {
    read().epoch
}
/// Changes whenever a file is replaced, so that copies on the graphics chip are renewed.
pub fn revision() -> u64 {
    read().rev
}
/// Large pictures are shrunk further when a model brings many of them.
fn limit(m: &Model) -> u32 {
    if m.images.len() > 4 { 1024 } else { BIG }
}

/// Makes a stored file ready for use. Does nothing when another project was opened since `epoch`.
pub fn load(name: &str, kind: FileKind, bytes: Vec<u8>, epoch: u64) -> Result<(), String> {
    // The slow work happens before the lock is taken.
    let mut model = None;
    let mut sound = None;
    let mut ready = vec![];
    match kind {
        FileKind::Model => {
            let m = unpack(&bytes).ok_or("The saved copy of this model is damaged.")?;
            for (i, b) in m.images.iter().enumerate() {
                ready.extend(decode_image(b, "", limit(&m)).map(|p| (format!("model:{name}:{i}"), p)));
            }
            model = Some(m);
        }
        FileKind::Sound => sound = Some(audio::decode(&bytes, name)?),
        FileKind::Image => ready.extend(decode_image(&bytes, name, BIG).map(|p| (name.to_string(), p))),
        FileKind::Text => {}
    }
    let mut s = write();
    if s.epoch != epoch {
        return Ok(());
    }
    s.rev += 1;
    s.ready.extend(ready);
    match kind {
        FileKind::Model => {
            s.meshes.retain(|k, _| model_key(k).is_none_or(|k| k.0 != name));
            s.models.extend(model.map(|m| (name.into(), Arc::new(m))));
        }
        FileKind::Sound => s.sounds.extend(sound.map(|c| (name.into(), Arc::new(c)))),
        FileKind::Image => {
            s.images.insert(name.into(), Arc::new(bytes));
        }
        FileKind::Text => {
            s.texts.insert(name.into(), Arc::new(String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    Ok(())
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
/// The pixels of an image file, or of an image inside a model ("model:Name:2").
pub fn picture(key: &str) -> Option<Picture> {
    if let Some(p) = write().ready.remove(key) {
        return Some(p);
    }
    if let Some((m, i)) = key.strip_prefix("model:").and_then(|k| k.rsplit_once(':')) {
        let m = model(m)?;
        return decode_image(m.images.get(i.parse::<usize>().ok()?)?, "", limit(&m));
    }
    let b = read().images.get(key).cloned()?;
    decode_image(&b, key, BIG)
}
/// A small copy of an image file for lists.
pub fn thumb(name: &str) -> Option<Picture> {
    let b = read().images.get(name).cloned()?;
    decode_image(&b, name, 256)
}
/// Finds a sound by its file name, with or without the ending.
pub fn sound(name: &str) -> Option<Arc<audio::Clip>> {
    let s = read();
    s.sounds.get(name).or_else(|| s.sounds.iter().find(|(k, _)| k.rsplit_once('.').map_or(k.as_str(), |a| a.0).eq_ignore_ascii_case(name)).map(|k| k.1)).cloned()
}
pub fn text(name: &str) -> Option<Arc<String>> {
    read().texts.get(name).cloned()
}

/// The triangles behind a mesh name.
pub fn mesh(key: &str) -> Arc<Mesh> {
    if let Some(m) = read().meshes.get(key) {
        return m.clone();
    }
    let m = if let Some((name, part)) = model_key(key) {
        // Not loaded yet: show nothing, and ask again next time.
        let Some(m) = model(name) else { return Default::default() };
        match part {
            Some(i) => m.parts.get(i).map(|p| p.mesh.clone()).unwrap_or_default(),
            None => m.merged(),
        }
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
