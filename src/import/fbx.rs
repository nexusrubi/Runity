//! FBX 7 (2011 and newer), both the binary and the text form.
use super::{Files, base64, find, triangulate};
use crate::assets::*;
use crate::mesh::Mesh;
use crate::scene::Material;
use glam::{DVec3, EulerRot, Mat4, Quat, Vec2, Vec3};
use std::collections::HashMap;

enum P {
    N(f64),
    /// Object ids do not fit in an f64.
    I(i64),
    S(Vec<u8>),
    A(Vec<f64>),
}
#[derive(Default)]
struct N {
    name: String,
    props: Vec<P>,
    kids: Vec<N>,
}
impl N {
    fn get(&self, n: &str) -> Option<&N> {
        self.kids.iter().find(|k| k.name == n)
    }
    fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a N> {
        self.kids.iter().filter(move |k| k.name == n)
    }
    fn id(&self, i: usize) -> i64 {
        match self.props.get(i) {
            Some(P::I(v)) => *v,
            Some(P::N(v)) => *v as i64,
            _ => 0,
        }
    }
    fn num(&self, i: usize) -> Option<f64> {
        match self.props.get(i)? {
            P::I(v) => Some(*v as f64),
            P::N(v) => Some(*v),
            _ => None,
        }
    }
    fn text(&self, i: usize) -> String {
        match self.props.get(i) {
            Some(P::S(s)) => String::from_utf8_lossy(s).into_owned(),
            _ => String::new(),
        }
    }
    /// "Cube\0\x01Model" and "Model::Cube" both become "Cube".
    fn label(&self) -> String {
        let s = self.text(1);
        let s = s.split('\0').next().unwrap_or("");
        s.rsplit("::").next().unwrap_or(s).to_string()
    }
    fn nums(&self) -> Vec<f64> {
        if let Some(P::A(a)) = self.props.first() {
            return a.clone();
        }
        let n = self.get("a").unwrap_or(self);
        (0..n.props.len()).filter_map(|i| n.num(i)).collect()
    }
    fn list(&self, n: &str) -> Vec<f64> {
        self.get(n).map(|n| n.nums()).unwrap_or_default()
    }
    fn prop(&self, n: &str) -> Option<&N> {
        self.get("Properties70")?.kids.iter().find(|p| p.text(0) == n)
    }
    fn f(&self, n: &str) -> Option<f64> {
        self.prop(n)?.num(4)
    }
    fn v(&self, n: &str) -> Option<DVec3> {
        let p = self.prop(n)?;
        Some(DVec3::new(p.num(4)?, p.num(5)?, p.num(6)?))
    }
}

struct Bin<'a> {
    b: &'a [u8],
    at: usize,
    wide: bool,
}
impl<'a> Bin<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u32(&mut self) -> Option<usize> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
    }
    fn size(&mut self) -> Option<usize> {
        if self.wide { self.take(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()) as usize) } else { self.u32() }
    }
    fn node(&mut self, depth: usize) -> Option<Option<N>> {
        let (end, props, _) = (self.size()?, self.size()?, self.size()?);
        let l = self.take(1)?[0] as usize;
        let name = String::from_utf8_lossy(self.take(l)?).into_owned();
        if end == 0 {
            return Some(None);
        }
        let mut n = N { name, ..Default::default() };
        for _ in 0..props {
            let p = match self.take(1)?[0] {
                b'Y' => P::I(i16::from_le_bytes(self.take(2)?.try_into().unwrap()) as i64),
                b'C' | b'B' => P::I(self.take(1)?[0] as i64),
                b'I' => P::I(i32::from_le_bytes(self.take(4)?.try_into().unwrap()) as i64),
                b'F' => P::N(f32::from_le_bytes(self.take(4)?.try_into().unwrap()) as f64),
                b'D' => P::N(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                b'L' => P::I(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
                b'S' | b'R' => {
                    let l = self.u32()?;
                    P::S(self.take(l)?.to_vec())
                }
                t @ (b'f' | b'd' | b'l' | b'i' | b'b' | b'c') => {
                    let (n, enc, l) = (self.u32()?, self.u32()?, self.u32()?);
                    let w = match t { b'd' | b'l' => 8, b'b' | b'c' => 1, _ => 4 };
                    let raw = self.take(if enc == 1 { l } else { n.checked_mul(w)? })?;
                    let raw = if enc == 1 { miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(raw, n.checked_mul(w)?).ok()? } else { raw.to_vec() };
                    P::A(raw.chunks_exact(w).map(|c| match t {
                        b'f' => f32::from_le_bytes(c.try_into().unwrap()) as f64,
                        b'd' => f64::from_le_bytes(c.try_into().unwrap()),
                        b'l' => i64::from_le_bytes(c.try_into().unwrap()) as f64,
                        b'i' => i32::from_le_bytes(c.try_into().unwrap()) as f64,
                        _ => c[0] as f64,
                    }).collect())
                }
                _ => return None,
            };
            n.props.push(p);
        }
        while self.at < end && depth < 64 {
            match self.node(depth + 1)? {
                Some(k) => n.kids.push(k),
                None => break,
            }
        }
        if end > self.b.len() {
            return None;
        }
        self.at = end;
        Some(Some(n))
    }
}

/// The text form: `Name: value, value { children }`.
fn ascii(b: &[u8]) -> Option<N> {
    let mut stack = vec![N::default()];
    let mut i = 0;
    let mut open = false;
    while i < b.len() {
        match b[i] {
            b';' => while i < b.len() && b[i] != b'\n' { i += 1 },
            b'"' => {
                let s = i + 1;
                i = s;
                while i < b.len() && b[i] != b'"' { i += 1 }
                if open { stack.last_mut()?.kids.last_mut()?.props.push(P::S(b.get(s..i)?.to_vec())) }
                i += 1;
            }
            b'{' => {
                let n = stack.last_mut()?.kids.pop()?;
                stack.push(n);
                open = false;
                i += 1;
            }
            b'}' => {
                if stack.len() < 2 { return None }
                let n = stack.pop()?;
                stack.last_mut()?.kids.push(n);
                open = false;
                i += 1;
            }
            c if c.is_ascii_whitespace() || c == b',' => i += 1,
            _ => {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b',' | b':' | b'{' | b'}' | b'"') { i += 1 }
                let w = std::str::from_utf8(&b[s..i]).ok()?;
                if b.get(i) == Some(&b':') {
                    stack.last_mut()?.kids.push(N { name: w.into(), ..Default::default() });
                    open = true;
                    i += 1;
                } else if open {
                    let p = w.parse().map(P::I).or_else(|_| w.parse().map(P::N)).unwrap_or_else(|_| P::S(w.as_bytes().to_vec()));
                    stack.last_mut()?.kids.last_mut()?.props.push(p);
                }
                if i == s { i += 1 }
            }
        }
    }
    while stack.len() > 1 {
        let n = stack.pop()?;
        stack.last_mut()?.kids.push(n);
    }
    stack.pop()
}

fn parse(b: &[u8]) -> Option<N> {
    if !b.starts_with(b"Kaydara FBX Binary") {
        return ascii(b);
    }
    let v = u32::from_le_bytes(b.get(23..27)?.try_into().ok()?);
    let mut r = Bin { b, at: 27, wide: v >= 7500 };
    let mut root = N::default();
    while let Some(n) = r.node(0)? {
        root.kids.push(n);
        if r.at >= b.len() { break }
    }
    Some(root)
}

fn turn(v: DVec3, order: i64) -> Quat {
    let v = v.as_vec3() * std::f32::consts::PI / 180.0;
    let (x, y, z) = (v.x, v.y, v.z);
    // The names list which axis turns first; glam lists the outermost first.
    match order {
        1 => Quat::from_euler(EulerRot::YZX, y, z, x),
        2 => Quat::from_euler(EulerRot::XZY, x, z, y),
        3 => Quat::from_euler(EulerRot::ZXY, z, x, y),
        4 => Quat::from_euler(EulerRot::YXZ, y, x, z),
        5 => Quat::from_euler(EulerRot::XYZ, x, y, z),
        _ => Quat::from_euler(EulerRot::ZYX, z, y, x),
    }
}
fn local(n: &N, t: DVec3, r: DVec3, s: DVec3) -> Mat4 {
    let mv = |k: &str| Mat4::from_translation(n.v(k).unwrap_or_default().as_vec3());
    let q = |k: &str| Mat4::from_quat(turn(n.v(k).unwrap_or_default(), 0));
    let (rp, sp) = (mv("RotationPivot"), mv("ScalingPivot"));
    Mat4::from_translation(t.as_vec3())
        * mv("RotationOffset")
        * rp
        * q("PreRotation")
        * Mat4::from_quat(turn(r, n.f("RotationOrder").unwrap_or(0.0) as i64))
        * q("PostRotation").inverse()
        * rp.inverse()
        * mv("ScalingOffset")
        * sp
        * Mat4::from_scale(s.as_vec3())
        * sp.inverse()
}

/// A list of values with its rule for which corner uses which value.
struct Layer {
    vals: Vec<f64>,
    idx: Vec<f64>,
    by: String,
    w: usize,
}
impl Layer {
    fn new(g: &N, layer: &str, vals: &str, idx: &str, w: usize) -> Option<Self> {
        let l = g.get(layer)?;
        let by = l.get("MappingInformationType")?.text(0);
        let direct = l.get("ReferenceInformationType").is_none_or(|r| r.text(0) == "Direct");
        Some(Self { vals: l.list(vals), idx: if direct { vec![] } else { l.list(idx) }, by, w })
    }
    fn at(&self, corner: usize, vert: usize, face: usize) -> Option<&[f64]> {
        let i = match self.by.as_str() {
            "ByPolygonVertex" => corner,
            "ByVertice" | "ByVertex" => vert,
            "ByPolygon" => face,
            _ => 0,
        };
        let i = if self.idx.is_empty() { i } else { *self.idx.get(i)? as i64 as usize };
        self.vals.get(i.checked_mul(self.w)?..(i + 1).checked_mul(self.w)?)
    }
}

type Weights = Vec<Vec<(u16, f32)>>;

/// Splits a geometry into one mesh per material slot.
fn geometry(g: &N, geo: Mat4, weights: Option<&Weights>) -> Vec<(usize, Mesh)> {
    let pts: Vec<Vec3> = g.list("Vertices").chunks_exact(3).map(|c| geo.transform_point3(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32))).collect();
    let nm = geo.inverse().transpose();
    let nrm = Layer::new(g, "LayerElementNormal", "Normals", "NormalsIndex", 3).filter(|l| !l.vals.is_empty());
    let uv = Layer::new(g, "LayerElementUV", "UV", "UVIndex", 2).filter(|l| !l.vals.is_empty());
    let col = Layer::new(g, "LayerElementColor", "Colors", "ColorIndex", 4).filter(|l| !l.vals.is_empty());
    let mats = g.get("LayerElementMaterial").map(|l| (l.list("Materials"), l.get("MappingInformationType").is_some_and(|m| m.text(0) == "ByPolygon")));
    let mut out: HashMap<usize, (Mesh, HashMap<[u32; 9], u32>)> = HashMap::new();
    let (mut poly, mut face): (Vec<(usize, usize)>, usize) = (vec![], 0);
    for (corner, v) in g.list("PolygonVertexIndex").into_iter().enumerate() {
        let v = v as i64;
        let last = v < 0;
        poly.push((corner, if last { !v } else { v } as usize));
        if !last {
            continue;
        }
        if poly.iter().all(|p| p.1 < pts.len()) {
            let slot = mats.as_ref().and_then(|(m, by)| m.get(if *by { face } else { 0 })).map_or(0, |m| m.max(0.0) as usize);
            let (m, seen) = out.entry(slot).or_default();
            let p: Vec<Vec3> = poly.iter().map(|p| pts[p.1]).collect();
            let flat = if nrm.is_none() && p.len() > 2 { (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() } else { Vec3::ZERO };
            for t in triangulate(&p) {
                for k in t {
                    let (c, v) = poly[k];
                    let n = nrm.as_ref().and_then(|l| l.at(c, v, face)).map_or(flat, |n| nm.transform_vector3(Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32)));
                    let t = uv.as_ref().and_then(|l| l.at(c, v, face)).map_or(Vec2::ZERO, |t| Vec2::new(t[0] as f32, 1.0 - t[1] as f32));
                    let cl = col.as_ref().and_then(|l| l.at(c, v, face)).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, 1.0]);
                    let cc = cl.map_or(0, |c| c.iter().fold(0u32, |a, x| a.rotate_left(9) ^ x.to_bits()));
                    let key = [v as u32, n.x.to_bits(), n.y.to_bits(), n.z.to_bits(), t.x.to_bits(), t.y.to_bits(), cc, 0, 0];
                    let i = *seen.entry(key).or_insert_with(|| {
                        m.pos.push(pts[v]);
                        m.nrm.push(n);
                        if uv.is_some() { m.uv.push(t) }
                        if let Some(c) = cl { m.col.push(c) }
                        if let Some(w) = weights {
                            let mut w = w[v].clone();
                            w.sort_by(|a, b| b.1.total_cmp(&a.1));
                            w.resize(4, (0, 0.0));
                            m.joints.push([w[0].0, w[1].0, w[2].0, w[3].0]);
                            m.weights.push([w[0].1, w[1].1, w[2].1, w[3].1]);
                        }
                        m.pos.len() as u32 - 1
                    });
                    m.idx.push(i);
                }
            }
        }
        poly.clear();
        face += 1;
    }
    let mut v: Vec<_> = out.into_iter().map(|(k, m)| (k, m.0)).collect();
    v.sort_by_key(|x| x.0);
    v
}

struct Curve {
    t: Vec<f64>,
    v: Vec<f64>,
}
impl Curve {
    fn at(&self, t: f64) -> f64 {
        let i = self.t.partition_point(|x| *x <= t);
        if i == 0 { return self.v[0] }
        if i == self.t.len() { return self.v[i - 1] }
        let f = (t - self.t[i - 1]) / (self.t[i] - self.t[i - 1]).max(1e-9);
        self.v[i - 1] + (self.v[i] - self.v[i - 1]) * f
    }
}

pub fn read(bytes: &[u8], files: &Files) -> Result<Model, String> {
    let root = parse(bytes).ok_or("This FBX file is damaged or not an FBX file.")?;
    let objs = root.get("Objects").ok_or("This FBX file has no objects in it.")?;
    if objs.get("Geometry").is_none() && objs.all("Model").any(|m| m.get("Vertices").is_some()) {
        return Err("This FBX was saved in a very old format. Save it as FBX 2013 or newer, or as GLB.".into());
    }
    let by_id: HashMap<i64, &N> = objs.kids.iter().map(|o| (o.id(0), o)).collect();
    let (mut kids, mut ups): (HashMap<i64, Vec<(i64, String)>>, HashMap<i64, Vec<(i64, String)>>) = Default::default();
    for c in root.get("Connections").into_iter().flat_map(|c| c.kids.iter()) {
        let (a, b, p) = (c.id(1), c.id(2), c.text(3));
        kids.entry(b).or_default().push((a, p.clone()));
        ups.entry(a).or_default().push((b, p));
    }
    let under = |id: i64, kind: &'static str| kids.get(&id).into_iter().flatten().filter_map(|(k, p)| by_id.get(k).map(|n| (*k, p, *n))).filter(move |x| x.2.name == kind);

    let mut m = Model::default();
    // Units and which way is up.
    let set = root.get("GlobalSettings");
    let gi = |n: &str, d: f64| set.and_then(|s| s.f(n)).unwrap_or(d);
    let axis = |a: f64, s: f64| Vec3::from_array(std::array::from_fn(|i| if i == a as usize { s as f32 } else { 0.0 }));
    let up = axis(gi("UpAxis", 1.0), gi("UpAxisSign", 1.0));
    let front = axis(gi("FrontAxis", 2.0), gi("FrontAxisSign", 1.0));
    let side = axis(gi("CoordAxis", 0.0), gi("CoordAxisSign", 1.0));
    let k = (gi("UnitScaleFactor", 1.0) / 100.0) as f32;
    let basis = Mat4::from_cols(side.extend(0.0), up.extend(0.0), front.extend(0.0), glam::Vec4::W);
    let fix = if basis.determinant().abs() > 0.5 { basis.transpose() } else { Mat4::IDENTITY };
    m.nodes.push(Node::new("Root", None, Mat4::from_scale(Vec3::splat(k)) * fix));

    // Pictures.
    let mut pics: HashMap<i64, usize> = HashMap::new();
    for t in objs.all("Texture") {
        let vid = under(t.id(0), "Video").next().map(|v| v.2);
        let mut data = None;
        if let Some(c) = vid.and_then(|v| v.get("Content")) {
            let raw: Vec<u8> = c.props.iter().flat_map(|p| if let P::S(s) = p { s.clone() } else { vec![] }).collect();
            if raw.len() > 16 {
                data = Some(if bytes.starts_with(b"Kaydara") { raw } else { base64(&raw) });
            }
        }
        for f in [Some(t), vid].into_iter().flatten().flat_map(|n| ["RelativeFilename", "FileName", "Filename"].map(|k| n.get(k).map(|n| n.text(0)))).flatten() {
            if data.is_none() {
                data = find(files, &f).map(|b| b.to_vec());
            }
        }
        if let Some(b) = data {
            pics.insert(t.id(0), m.images.len());
            m.images.push(b);
        }
    }
    let mut mats: HashMap<i64, usize> = HashMap::new();
    for x in objs.all("Material") {
        let id = x.id(0);
        let color = x.v("Maya|baseColor").or(x.v("Maya|base_color")).or(x.v("3dsMax|Parameters|base_color")).or(x.v("DiffuseColor")).or(x.v("Diffuse")).unwrap_or(DVec3::splat(0.8));
        let color = color * if x.v("Maya|baseColor").is_some() { 1.0 } else { x.f("DiffuseFactor").unwrap_or(1.0) };
        let shine = x.f("Shininess").or(x.f("ShininessExponent")).map_or(0.4, |s| (s.max(0.0).sqrt() / 10.0).min(1.0));
        let smooth = x.f("Maya|roughness").or(x.f("3dsMax|Parameters|roughness")).map_or(shine, |r| 1.0 - r);
        let metal = x.f("Maya|metalness").or(x.f("Maya|metallic")).or(x.f("3dsMax|Parameters|metalness")).unwrap_or(0.0);
        let glow = x.v("EmissiveColor").unwrap_or_default() * x.f("EmissiveFactor").unwrap_or(1.0);
        let mut o = x.f("Opacity").unwrap_or_else(|| 1.0 - x.f("TransparencyFactor").unwrap_or(0.0) * x.v("TransparentColor").map_or(0.0, |c| c.max_element()));
        if o <= 0.0 {
            // Some programs write these the wrong way round; an invisible model helps nobody.
            o = 1.0;
        }
        let mut y = Material { name: x.label(), color: color.as_vec3().to_array(), smoothness: smooth as f32, metallic: metal as f32, glow: glow.as_vec3().to_array(), opacity: o as f32, blend: o < 0.99, ..Default::default() };
        for (t, p, _) in under(id, "Texture") {
            let Some(i) = pics.get(&t).map(|i| format!("#{i}")) else { continue };
            let p = p.to_lowercase();
            if p.contains("normal") || p.contains("bump") {
                y.normal_map = i;
            } else if p.contains("emissi") {
                y.glow_map = i;
                if y.glow == [0.0; 3] { y.glow = [1.0; 3] }
            } else if p.contains("diffuse") || p.contains("base") || p.contains("color_map") {
                y.image = i;
                y.color = [1.0; 3];
            } else if p.contains("transparen") || p.contains("opacity") {
                y.cutoff = 0.4;
            }
        }
        mats.insert(id, m.mats.len());
        m.mats.push(y);
    }
    let plain = m.mats.len();
    m.mats.push(Material::default());

    // Objects and bones.
    let models: Vec<&N> = objs.all("Model").collect();
    let ix: HashMap<i64, usize> = models.iter().enumerate().map(|(i, n)| (n.id(0), i + 1)).collect();
    let rest = |n: &N| (n.v("Lcl Translation").unwrap_or_default(), n.v("Lcl Rotation").unwrap_or_default(), n.v("Lcl Scaling").unwrap_or(DVec3::ONE));
    for n in &models {
        let p = ups.get(&n.id(0)).into_iter().flatten().find_map(|(p, _)| ix.get(p)).copied().unwrap_or(0);
        let (t, r, s) = rest(n);
        m.nodes.push(Node::new(&n.label(), Some(p), local(n, t, r, s)));
    }
    let global = |mut i: usize| {
        let mut g = Mat4::IDENTITY;
        for _ in 0..256 {
            if i == 0 { break }
            let n = &m.nodes[i];
            g = Mat4::from_scale_rotation_translation(n.s, n.r, n.t) * g;
            i = n.parent.unwrap_or(0);
        }
        g
    };
    let mut found = vec![];
    for (i, n) in models.iter().enumerate() {
        let id = n.id(0);
        let geo = Mat4::from_scale_rotation_translation(n.v("GeometricScaling").unwrap_or(DVec3::ONE).as_vec3(), turn(n.v("GeometricRotation").unwrap_or_default(), 0), n.v("GeometricTranslation").unwrap_or_default().as_vec3());
        let slots: Vec<usize> = under(id, "Material").filter_map(|x| mats.get(&x.0).copied()).collect();
        for (gid, _, g) in under(id, "Geometry") {
            if g.get("Vertices").is_none() { continue }
            let mut skin = None;
            for (sid, _, _) in under(gid, "Deformer").filter(|d| d.2.text(2) == "Skin") {
                let count = g.list("Vertices").len() / 3;
                let (mut sk, mut w) = (Skin { joints: vec![], inv: vec![] }, vec![vec![]; count] as Weights);
                for (cid, _, c) in under(sid, "Deformer") {
                    let Some(bone) = under(cid, "Model").next().and_then(|b| ix.get(&b.0)) else { continue };
                    let l: Vec<f32> = c.list("TransformLink").iter().map(|x| *x as f32).collect();
                    let link = if l.len() == 16 { Mat4::from_cols_slice(&l) } else { global(*bone) };
                    let j = sk.joints.len() as u16;
                    sk.joints.push(*bone);
                    sk.inv.push(link.inverse() * global(i + 1));
                    for (v, x) in c.list("Indexes").iter().zip(c.list("Weights")) {
                        if let Some(e) = w.get_mut(*v as usize) { e.push((j, x as f32)) }
                    }
                }
                if !sk.joints.is_empty() { skin = Some((sk, w)) }
            }
            found.push((i + 1, n.label(), slots.clone(), geometry(g, geo, skin.as_ref().map(|s| &s.1)), skin.map(|s| s.0)));
        }
    }
    for (node, name, slots, meshes, skin) in found {
        if let Some(s) = skin {
            m.nodes[node].skin = Some(m.skins.len());
            m.skins.push(s);
        }
        for (slot, mesh) in meshes {
            m.nodes[node].parts.push(m.parts.len());
            m.parts.push(Part { name: name.clone(), mesh, mat: slots.get(slot).or(slots.first()).copied().unwrap_or(plain) });
        }
    }

    // Animations are sampled 30 times a second.
    const TICKS: f64 = 46186158000.0;
    for st in objs.all("AnimationStack") {
        let mut moving: HashMap<usize, [[Option<Curve>; 3]; 3]> = HashMap::new();
        let (mut a, mut z) = (f64::MAX, f64::MIN);
        for (lid, _, _) in under(st.id(0), "AnimationLayer") {
            for (cid, _, _) in under(lid, "AnimationCurveNode") {
                let Some((node, what)) = ups.get(&cid).into_iter().flatten().find_map(|(p, w)| Some((*ix.get(p)?, ["Lcl Translation", "Lcl Rotation", "Lcl Scaling"].iter().position(|x| x == w)?))) else { continue };
                for (_, p, c) in under(cid, "AnimationCurve") {
                    let Some(ax) = ["d|X", "d|Y", "d|Z"].iter().position(|x| x == p) else { continue };
                    let c = Curve { t: c.list("KeyTime").iter().map(|t| t / TICKS).collect(), v: c.list("KeyValueFloat") };
                    if c.t.is_empty() || c.t.len() != c.v.len() { continue }
                    a = a.min(c.t[0]);
                    z = z.max(c.t[c.t.len() - 1]);
                    moving.entry(node).or_default()[what][ax] = Some(c);
                }
            }
        }
        if moving.is_empty() || z < a { continue }
        let frames = (((z - a) * 30.0).ceil() as usize).clamp(1, 30 * 300);
        let mut clip = Clip { name: st.label(), ..Default::default() };
        for (node, c) in moving {
            let n = models[node - 1];
            let r = rest(n);
            let base = [r.0, r.1, r.2];
            let mut v: [Vec<[f32; 4]>; 3] = Default::default();
            let times: Vec<f32> = (0..=frames).map(|f| f as f32 / 30.0).collect();
            let mut prev = Quat::IDENTITY;
            for t in &times {
                let at = |k: usize| DVec3::from_array(std::array::from_fn(|i| c[k][i].as_ref().map_or(base[k][i], |c| c.at(a + *t as f64))));
                let (s, mut q, p) = local(n, at(0), at(1), at(2)).to_scale_rotation_translation();
                if q.dot(prev) < 0.0 { q = -q }
                prev = q;
                v[0].push(p.extend(0.0).to_array());
                v[1].push(q.to_array());
                v[2].push(s.extend(0.0).to_array());
            }
            for (path, vals) in [Path::Move, Path::Turn, Path::Size].into_iter().zip(v) {
                let still = vals.iter().all(|x| x.iter().zip(&vals[0]).all(|(a, b)| (a - b).abs() < 1e-5));
                let (times, vals) = if still { (vec![0.0], vec![vals[0]]) } else { (times.clone(), vals) };
                clip.tracks.push(Track { node, path, times, vals, step: false });
            }
        }
        m.clips.push(clip);
    }
    Ok(m)
}
