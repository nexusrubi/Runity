//! glTF 2.0 and GLB.
use super::{Files, base64, find, srgb};
use crate::assets::*;
use crate::mesh::Mesh;
use crate::scene::Material;
use glam::{Mat4, Quat, Vec2, Vec3};
use serde_json::Value;
use std::borrow::Cow;

struct Doc<'a> {
    j: Value,
    bufs: Vec<Cow<'a, [u8]>>,
}
fn us(v: &Value) -> Option<usize> {
    v.as_u64().map(|x| x as usize)
}
fn floats(v: &Value) -> Vec<f32> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()
}
fn v3(v: &Value, d: Vec3) -> Vec3 {
    if let [x, y, z, ..] = floats(v)[..] { Vec3::new(x, y, z) } else { d }
}
fn list<'v>(v: &'v Value, k: &str) -> &'v [Value] {
    v[k].as_array().map_or(&[], |a| a.as_slice())
}
fn uri<'a>(u: &str, files: &'a Files) -> Option<Cow<'a, [u8]>> {
    match u.strip_prefix("data:") {
        Some(d) => Some(Cow::Owned(base64(d.split_once(',')?.1.as_bytes()))),
        None => find(files, u).map(Cow::Borrowed),
    }
}

impl Doc<'_> {
    fn view(&self, i: usize) -> Option<(&[u8], usize)> {
        let v = &self.j["bufferViews"][i];
        let (o, l) = (us(&v["byteOffset"]).unwrap_or(0), us(&v["byteLength"])?);
        Some((self.bufs.get(us(&v["buffer"])?)?.get(o..o.checked_add(l)?)?, us(&v["byteStride"]).unwrap_or(0)))
    }
    /// Reads any accessor as numbers. Returns the values and how many belong to each item.
    fn acc(&self, i: &Value) -> Option<(Vec<f32>, usize)> {
        let a = &self.j["accessors"][us(i)?];
        let n = match a["type"].as_str()? {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return None,
        };
        let count = us(&a["count"])?;
        let ct = a["componentType"].as_u64()?;
        let size = match ct { 5120 | 5121 => 1, 5122 | 5123 => 2, _ => 4 };
        let norm = a["normalized"].as_bool().unwrap_or(false);
        let Some(vi) = us(&a["bufferView"]) else { return Some((vec![0.0; count.min(1 << 24) * n], n)) };
        let (b, stride) = self.view(vi)?;
        let b = b.get(us(&a["byteOffset"]).unwrap_or(0)..)?;
        let stride = if stride == 0 { n * size } else { stride };
        let mut out = Vec::with_capacity((count * n).min(b.len()));
        for k in 0..count {
            let item = b.get(k * stride..k * stride + n * size)?;
            for c in item.chunks_exact(size) {
                out.push(match ct {
                    5120 => { let v = c[0] as i8 as f32; if norm { (v / 127.0).max(-1.0) } else { v } }
                    5121 => if norm { c[0] as f32 / 255.0 } else { c[0] as f32 },
                    5122 => { let v = i16::from_le_bytes([c[0], c[1]]) as f32; if norm { (v / 32767.0).max(-1.0) } else { v } }
                    5123 => { let v = u16::from_le_bytes([c[0], c[1]]) as f32; if norm { v / 65535.0 } else { v } }
                    5125 => u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32,
                    _ => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                });
            }
        }
        Some((out, n))
    }
    /// Indices need whole numbers, which f32 cannot hold above 16 million.
    fn indices(&self, i: &Value) -> Option<Vec<u32>> {
        let a = &self.j["accessors"][us(i)?];
        let (b, _) = self.view(us(&a["bufferView"])?)?;
        let b = b.get(us(&a["byteOffset"]).unwrap_or(0)..)?;
        let n = us(&a["count"])?;
        Some(match a["componentType"].as_u64()? {
            5121 => b.iter().take(n).map(|x| *x as u32).collect(),
            5123 => b.chunks_exact(2).take(n).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect(),
            _ => b.chunks_exact(4).take(n).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        })
    }
}

pub fn read(bytes: &[u8], files: &Files) -> Result<Model, String> {
    let bad = || "This glTF file is damaged.".to_string();
    let (json, bin) = if bytes.starts_with(b"glTF") {
        let (mut at, mut json, mut bin) = (12, None, None);
        while let Some(h) = bytes.get(at..at + 8) {
            let l = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize;
            let d = bytes.get(at + 8..(at + 8).saturating_add(l)).ok_or("The file is cut off. Try downloading it again.")?;
            match &h[4..8] {
                b"JSON" => json = Some(d),
                b"BIN\0" => bin = Some(d),
                _ => {}
            }
            at += 8 + l;
        }
        (json.ok_or_else(bad)?, bin)
    } else {
        (bytes, None)
    };
    let j: Value = serde_json::from_slice(json).map_err(|_| bad())?;
    if j["asset"]["version"].as_str().is_some_and(|v| v.starts_with('1')) || j["meshes"].is_object() {
        return Err("This is an old glTF 1 file. Export or download it as glTF 2 or GLB.".into());
    }
    for e in list(&j, "extensionsRequired").iter().filter_map(|e| e.as_str()) {
        if e.contains("draco") || e.contains("meshopt") {
            return Err("This model is compressed (Draco or Meshopt). Download or export it without compression.".into());
        }
    }
    let mut bufs = vec![];
    for b in list(&j, "buffers") {
        bufs.push(match b["uri"].as_str() {
            None => Cow::Borrowed(bin.unwrap_or(&[])),
            Some(u) => uri(u, files).ok_or_else(|| format!("It also needs the file {u}. Pick both files together, or a zip with everything."))?,
        });
    }
    let d = Doc { j, bufs };
    let mut m = Model::default();
    for i in list(&d.j, "images") {
        let b = match (us(&i["bufferView"]), i["uri"].as_str()) {
            (Some(v), _) => d.view(v).map(|v| v.0.to_vec()),
            (_, Some(u)) => uri(u, files).map(|c| c.into_owned()),
            _ => None,
        };
        m.images.push(b.unwrap_or_default());
    }
    let mut moves = vec![];
    for x in list(&d.j, "materials") {
        let pbr = &x["pbrMetallicRoughness"];
        let sg = &x["extensions"]["KHR_materials_pbrSpecularGlossiness"];
        let f = |v: &Value, d: f64| v.as_f64().unwrap_or(d) as f32;
        let tex = |t: &Value| -> String {
            let t = &d.j["textures"][us(&t["index"]).unwrap_or(usize::MAX)];
            let s = us(&t["source"]).or(us(&t["extensions"]["EXT_texture_webp"]["source"]));
            s.filter(|s| m.images.get(*s).is_some_and(|b| !b.is_empty())).map_or(String::new(), |s| format!("#{s}"))
        };
        let old = sg.is_object();
        let (c, base) = if old { (&sg["diffuseFactor"], &sg["diffuseTexture"]) } else { (&pbr["baseColorFactor"], &pbr["baseColorTexture"]) };
        let mut c = floats(c);
        c.resize(4, 1.0);
        let glow = v3(&x["emissiveFactor"], Vec3::ZERO) * f(&x["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"], 1.0);
        let mode = x["alphaMode"].as_str().unwrap_or("OPAQUE");
        let t = &base["extensions"]["KHR_texture_transform"];
        moves.push(t.is_object().then(|| {
            let (s, o) = (floats(&t["scale"]), floats(&t["offset"]));
            (Vec2::new(*s.first().unwrap_or(&1.0), *s.get(1).unwrap_or(&1.0)), Vec2::new(*o.first().unwrap_or(&0.0), *o.get(1).unwrap_or(&0.0)))
        }));
        m.mats.push(Material {
            name: x["name"].as_str().unwrap_or("Material").into(),
            color: [srgb(c[0]), srgb(c[1]), srgb(c[2])],
            metallic: if old { 0.0 } else { f(&pbr["metallicFactor"], 1.0) },
            smoothness: if old { f(&sg["glossinessFactor"], 1.0) } else { 1.0 - f(&pbr["roughnessFactor"], 1.0) },
            opacity: if mode == "BLEND" { c[3] } else { 1.0 },
            blend: mode == "BLEND",
            cutoff: if mode == "MASK" { f(&x["alphaCutoff"], 0.5) } else { 0.0 },
            unlit: x["extensions"]["KHR_materials_unlit"].is_object(),
            image: tex(base),
            normal_map: tex(&x["normalTexture"]),
            metal_map: if old { String::new() } else { tex(&pbr["metallicRoughnessTexture"]) },
            glow_map: tex(&x["emissiveTexture"]),
            glow: glow.to_array(),
            ..Default::default()
        });
    }
    let plain = m.mats.len();
    m.mats.push(Material::default());
    let mut meshes: Vec<Vec<usize>> = vec![];
    for x in list(&d.j, "meshes") {
        let mut parts = vec![];
        for p in list(x, "primitives") {
            let a = &p["attributes"];
            let Some((pos, 3)) = d.acc(&a["POSITION"]) else { continue };
            let mut q = Mesh { pos: pos.chunks_exact(3).map(Vec3::from_slice).collect(), ..Default::default() };
            if let Some((v, 3)) = d.acc(&a["NORMAL"]) {
                q.nrm = v.chunks_exact(3).map(Vec3::from_slice).collect();
            }
            let mat = us(&p["material"]).filter(|i| *i < plain).unwrap_or(plain);
            if let Some((v, 2)) = d.acc(&a["TEXCOORD_0"]) {
                let (s, o) = moves.get(mat).copied().flatten().unwrap_or((Vec2::ONE, Vec2::ZERO));
                q.uv = v.chunks_exact(2).map(|c| Vec2::from_slice(c) * s + o).collect();
            }
            if let Some((v, n)) = d.acc(&a["COLOR_0"]) {
                q.col = v.chunks_exact(n).map(|c| [c[0], c[1.min(n - 1)], c[2.min(n - 1)], if n > 3 { c[3] } else { 1.0 }]).collect();
            }
            if let (Some((js, 4)), Some((w, 4))) = (d.acc(&a["JOINTS_0"]), d.acc(&a["WEIGHTS_0"])) {
                q.joints = js.chunks_exact(4).map(|c| [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16]).collect();
                q.weights = w.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
            }
            let i = d.indices(&p["indices"]).unwrap_or_else(|| (0..q.pos.len() as u32).collect());
            q.idx = match p["mode"].as_u64().unwrap_or(4) {
                4 => i,
                5 => i.windows(3).enumerate().flat_map(|(k, t)| if k % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] }).collect(),
                6 => i.windows(2).skip(1).flat_map(|t| [i[0], t[0], t[1]]).collect(),
                _ => continue,
            };
            parts.push(m.parts.len());
            m.parts.push(Part { name: x["name"].as_str().unwrap_or("Mesh").into(), mesh: q, mat });
        }
        meshes.push(parts);
    }
    for x in list(&d.j, "nodes") {
        let mat = floats(&x["matrix"]);
        let mut n = Node::new(x["name"].as_str().unwrap_or("Node"), None, if mat.len() == 16 { Mat4::from_cols_slice(&mat) } else { Mat4::IDENTITY });
        if mat.len() != 16 {
            (n.t, n.s) = (v3(&x["translation"], Vec3::ZERO), v3(&x["scale"], Vec3::ONE));
            if let [a, b, c, w] = floats(&x["rotation"])[..] {
                n.r = Quat::from_xyzw(a, b, c, w).normalize();
            }
        }
        n.parts = us(&x["mesh"]).and_then(|i| meshes.get(i).cloned()).unwrap_or_default();
        n.skin = us(&x["skin"]);
        m.nodes.push(n);
    }
    let mut keep = vec![false; m.nodes.len()];
    for (i, x) in list(&d.j, "nodes").iter().enumerate() {
        for c in list(x, "children").iter().filter_map(us) {
            if let Some(n) = m.nodes.get_mut(c) {
                n.parent = Some(i);
            }
        }
    }
    // Only draw what the file's main scene shows.
    let roots: Vec<usize> = list(&d.j["scenes"][us(&d.j["scene"]).unwrap_or(0)], "nodes").iter().filter_map(us).filter(|i| *i < keep.len()).collect();
    if !roots.is_empty() {
        let mut todo = roots;
        while let Some(i) = todo.pop() {
            if !std::mem::replace(&mut keep[i], true) {
                todo.extend(list(&d.j["nodes"][i], "children").iter().filter_map(us).filter(|i| *i < keep.len()));
            }
        }
        m.nodes.iter_mut().zip(&keep).filter(|k| !k.1).for_each(|(n, _)| n.parts.clear());
    }
    for s in list(&d.j, "skins") {
        let joints: Vec<usize> = list(s, "joints").iter().filter_map(us).collect();
        let inv = d.acc(&s["inverseBindMatrices"]).map(|a| a.0.chunks_exact(16).map(Mat4::from_cols_slice).collect()).unwrap_or_default();
        m.skins.push(Skin { joints, inv });
    }
    for a in list(&d.j, "animations") {
        let mut c = Clip { name: a["name"].as_str().unwrap_or("").into(), ..Default::default() };
        for ch in list(a, "channels") {
            let s = &a["samplers"][us(&ch["sampler"]).unwrap_or(usize::MAX)];
            let path = match ch["target"]["path"].as_str() {
                Some("translation") => Path::Move,
                Some("rotation") => Path::Turn,
                Some("scale") => Path::Size,
                _ => continue,
            };
            let (Some(node), Some((times, 1)), Some((v, n))) = (us(&ch["target"]["node"]), d.acc(&s["input"]), d.acc(&s["output"])) else { continue };
            let vals = v.chunks_exact(n).map(|c| [c[0], c[1.min(n - 1)], c[2.min(n - 1)], if n > 3 { c[3] } else { 0.0 }]);
            // Curved keys store three values each; the middle one is the key itself.
            let vals: Vec<_> = if s["interpolation"] == "CUBICSPLINE" { vals.skip(1).step_by(3).collect() } else { vals.collect() };
            c.tracks.push(Track { node, path, times, vals, step: s["interpolation"] == "STEP" });
        }
        m.clips.push(c);
    }
    Ok(m)
}
