//! OBJ, STL, PLY, Collada and 3MF.
use super::{Files, find, stem, triangulate, z_up};
use crate::assets::{Model, Node, Part};
use crate::mesh::Mesh;
use crate::scene::Material;
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;

fn text(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b)).into_owned(),
    }
}
fn nums(s: &str) -> Vec<f32> {
    s.split_whitespace().filter_map(|x| x.parse().ok()).collect()
}
fn v3(v: &[f32]) -> Vec3 {
    if v.len() < 3 { Vec3::ZERO } else { Vec3::new(v[0], v[1], v[2]) }
}
/// A model with one object and one mesh per material.
fn single(parts: Vec<(Mesh, usize, String)>, mats: Vec<Material>, images: Vec<Vec<u8>>, m: Mat4) -> Model {
    let mut n = Node::new("Root", None, m);
    n.parts = (0..parts.len()).collect();
    Model { parts: parts.into_iter().map(|(mesh, mat, name)| Part { name, mesh, mat }).collect(), mats, images, nodes: vec![n], ..Default::default() }
}

pub fn obj(b: &[u8], files: &Files) -> Result<Model, String> {
    let src = text(b).replace("\\\r\n", " ").replace("\\\n", " ");
    let (mut v, mut vt, mut vn, mut vc) = (vec![], vec![], vec![], vec![]);
    let (mut mats, mut images): (Vec<Material>, Vec<Vec<u8>>) = (vec![], vec![]);
    let mut parts: Vec<(Mesh, usize, String)> = vec![];
    let mut seen: HashMap<(usize, usize, usize), u32> = HashMap::new();
    let (mut group, mut mat, mut fresh) = (String::from("Mesh"), usize::MAX, true);
    for l in src.lines() {
        let (k, r) = l.trim().split_once(char::is_whitespace).unwrap_or((l.trim(), ""));
        match k {
            "v" => {
                let n = nums(r);
                v.push(v3(&n));
                vc.push(if n.len() >= 6 { [n[3], n[4], n[5], 1.0] } else { [1.0; 4] });
            }
            "vt" => {
                let n = nums(r);
                vt.push(Vec2::new(*n.first().unwrap_or(&0.0), 1.0 - n.get(1).unwrap_or(&0.0)));
            }
            "vn" => vn.push(v3(&nums(r))),
            "o" | "g" => (group, fresh) = (r.trim().into(), true),
            "usemtl" => {
                mat = mats.iter().position(|m| m.name == r.trim()).unwrap_or(usize::MAX);
                fresh = true;
            }
            "mtllib" => {
                if let Some(f) = find(files, r.trim()) {
                    mtl(&text(f), files, &mut mats, &mut images);
                }
            }
            "f" => {
                if std::mem::take(&mut fresh) {
                    parts.push((Mesh::default(), mat, group.clone()));
                    seen.clear();
                }
                let fix = |s: Option<&str>, n: usize| s.and_then(|s| s.parse::<i64>().ok()).map_or(0, |i| if i < 0 { (n as i64 + i + 1).max(0) as usize } else { i as usize });
                let c: Vec<_> = r.split_whitespace().map(|w| { let mut p = w.split('/'); (fix(p.next(), v.len()), fix(p.next(), vt.len()), fix(p.next(), vn.len())) }).filter(|c| c.0 > 0 && c.0 <= v.len()).collect();
                let pts: Vec<Vec3> = c.iter().map(|c| v[c.0 - 1]).collect();
                let m = &mut parts.last_mut().unwrap().0;
                for t in triangulate(&pts) {
                    for q in t.map(|i| c[i]) {
                        let i = *seen.entry(q).or_insert_with(|| {
                            m.pos.push(v[q.0 - 1]);
                            m.col.push(vc[q.0 - 1]);
                            if let Some(t) = q.1.checked_sub(1).and_then(|i| vt.get(i)) { m.uv.push(*t) }
                            if let Some(n) = q.2.checked_sub(1).and_then(|i| vn.get(i)) { m.nrm.push(*n) }
                            m.pos.len() as u32 - 1
                        });
                        m.idx.push(i);
                    }
                }
            }
            _ => {}
        }
    }
    let plain = mats.len();
    mats.push(Material::default());
    for p in &mut parts {
        p.1 = p.1.min(plain);
        if p.0.col.iter().all(|c| *c == [1.0; 4]) { p.0.col.clear() }
    }
    Ok(single(parts, mats, images, Mat4::IDENTITY))
}
fn mtl(s: &str, files: &Files, mats: &mut Vec<Material>, images: &mut Vec<Vec<u8>>) {
    for l in s.lines() {
        let (k, r) = l.trim().split_once(char::is_whitespace).unwrap_or((l.trim(), ""));
        if k == "newmtl" {
            mats.push(Material { name: r.trim().into(), smoothness: 0.3, ..Default::default() });
        }
        let Some(m) = mats.last_mut() else { continue };
        let n = nums(r);
        // Options such as "-bm 0.2" come before the file name.
        let mut pic = || {
            let mut f = r.trim();
            while f.starts_with('-') { f = f.split_once(char::is_whitespace)?.1.trim_start().trim_start_matches(|c: char| c.is_ascii_digit() || " .-".contains(c)) }
            images.push(find(files, f)?.to_vec());
            Some(format!("#{}", images.len() - 1))
        };
        match k.to_lowercase().as_str() {
            "kd" if n.len() >= 3 => m.color = [n[0], n[1], n[2]],
            "ke" if n.len() >= 3 => m.glow = [n[0], n[1], n[2]],
            "ns" if !n.is_empty() => m.smoothness = (n[0].max(0.0) / 1000.0).sqrt().min(1.0),
            "pm" if !n.is_empty() => m.metallic = n[0],
            "pr" if !n.is_empty() => m.smoothness = 1.0 - n[0],
            "d" if !n.is_empty() && n[0] > 0.0 => (m.opacity, m.blend) = (n[0], n[0] < 0.99),
            "map_kd" => if let Some(p) = pic() { (m.image, m.color) = (p, [1.0; 3]) },
            "map_bump" | "bump" | "norm" => if let Some(p) = pic() { m.normal_map = p },
            "map_ke" => if let Some(p) = pic() { (m.glow_map, m.glow) = (p, [1.0; 3]) },
            _ => {}
        }
    }
}

pub fn stl(b: &[u8]) -> Result<Model, String> {
    let mut m = Mesh::default();
    let f = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    let count = b.get(80..84).map_or(0, |c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
    let mut add = |t: [Vec3; 3]| {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(Vec3::Y);
        m.idx.extend([0, 1, 2].map(|i| m.pos.len() as u32 + i));
        m.pos.extend(t);
        m.nrm.extend([n; 3]);
    };
    if b.len() >= 84 && count.checked_mul(50).is_some_and(|n| n > 0 && n + 84 <= b.len()) {
        for t in b[84..].chunks_exact(50).take(count) {
            add([12, 24, 36].map(|o| Vec3::new(f(&t[o..]), f(&t[o + 4..]), f(&t[o + 8..]))));
        }
    } else {
        let s = text(b);
        let v: Vec<Vec3> = s.lines().filter_map(|l| l.trim().strip_prefix("vertex")).map(|l| v3(&nums(l))).collect();
        v.chunks_exact(3).for_each(|t| add([t[0], t[1], t[2]]));
    }
    Ok(single(vec![(m, 0, "Mesh".into())], vec![], vec![], z_up()))
}

pub fn ply(b: &[u8]) -> Result<Model, String> {
    let bad = || "This PLY file is damaged.".to_string();
    let end = b.windows(10).position(|w| w == b"end_header").ok_or_else(bad)?;
    let mut at = end + b[end..].iter().position(|c| *c == b'\n').ok_or_else(bad)? + 1;
    let head = String::from_utf8_lossy(&b[..end]).into_owned();
    let mut form = "ascii";
    // Name, count, and properties as (name, type, count type for lists).
    let mut els: Vec<(String, usize, Vec<(String, String, Option<String>)>)> = vec![];
    for l in head.lines() {
        match l.split_whitespace().collect::<Vec<_>>()[..] {
            ["format", f, _] => form = if f == "ascii" { "ascii" } else if f.ends_with("big_endian") { "be" } else { "le" },
            ["element", n, c] => els.push((n.into(), c.parse().map_err(|_| bad())?, vec![])),
            ["property", "list", c, t, n] => els.last_mut().ok_or_else(bad)?.2.push((n.into(), t.into(), Some(c.into()))),
            ["property", t, n] => els.last_mut().ok_or_else(bad)?.2.push((n.into(), t.into(), None)),
            _ => {}
        }
    }
    let mut read = |t: &str| -> Option<f64> {
        if form == "ascii" {
            while b.get(at)?.is_ascii_whitespace() { at += 1 }
            let s = at;
            while b.get(at).is_some_and(|c| !c.is_ascii_whitespace()) { at += 1 }
            return std::str::from_utf8(&b[s..at]).ok()?.parse().ok();
        }
        let n = match t { "char" | "uchar" | "int8" | "uint8" => 1, "short" | "ushort" | "int16" | "uint16" => 2, "double" | "float64" => 8, _ => 4 };
        let mut c = [0u8; 8];
        c[..n].copy_from_slice(b.get(at..at + n)?);
        if form == "be" { c[..n].reverse() }
        at += n;
        let u = u64::from_le_bytes(c);
        Some(match t {
            "char" | "int8" => u as i8 as f64,
            "short" | "int16" => u as i16 as f64,
            "int" | "int32" => u as i32 as f64,
            "float" | "float32" => f32::from_bits(u as u32) as f64,
            "double" | "float64" => f64::from_bits(u),
            _ => u as f64,
        })
    };
    let mut m = Mesh::default();
    for (el, count, props) in &els {
        for _ in 0..*count {
            let (mut p, mut n, mut c, mut t) = (Vec3::ZERO, Vec3::ZERO, [1.0f32; 4], Vec2::ZERO);
            for (name, ty, list) in props {
                if let Some(ct) = list {
                    let k = read(ct).ok_or_else(bad)? as usize;
                    let v: Vec<u32> = (0..k.min(1 << 16)).map_while(|_| read(ty)).map(|x| x as u32).collect();
                    if v.len() != k { return Err(bad()) }
                    if el == "face" && name.starts_with("vertex_ind") && v.iter().all(|i| (*i as usize) < m.pos.len()) {
                        let pts: Vec<Vec3> = v.iter().map(|i| m.pos[*i as usize]).collect();
                        m.idx.extend(triangulate(&pts).into_iter().flatten().map(|i| v[i]));
                    }
                    continue;
                }
                let x = read(ty).ok_or_else(bad)? as f32;
                let k = if ty.contains("char") || ty.contains("int8") { 1.0 / 255.0 } else { 1.0 };
                match name.as_str() {
                    "x" => p.x = x, "y" => p.y = x, "z" => p.z = x,
                    "nx" => n.x = x, "ny" => n.y = x, "nz" => n.z = x,
                    "red" | "r" => c[0] = x * k, "green" | "g" => c[1] = x * k, "blue" | "b" => c[2] = x * k,
                    "s" | "u" | "texture_u" => t.x = x, "t" | "v" | "texture_v" => t.y = 1.0 - x,
                    _ => {}
                }
            }
            if el == "vertex" {
                let has = |k: &str| props.iter().any(|q| q.0 == k);
                m.pos.push(p);
                if has("nx") { m.nrm.push(n) }
                if has("red") || has("r") { m.col.push(c) }
                if has("s") || has("u") || has("texture_u") { m.uv.push(t) }
            }
        }
    }
    Ok(single(vec![(m, 0, "Mesh".into())], vec![], vec![], Mat4::IDENTITY))
}

type X<'a, 'b> = roxmltree::Node<'a, 'b>;
fn kid<'a, 'b>(n: X<'a, 'b>, t: &str) -> Option<X<'a, 'b>> {
    n.children().find(|c| c.tag_name().name() == t)
}
fn deep<'a, 'b: 'a>(n: X<'a, 'b>, t: &'a str) -> impl Iterator<Item = X<'a, 'b>> + 'a {
    n.descendants().filter(move |c| c.tag_name().name() == t)
}
fn xml(s: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse(s).map_err(|e| format!("The file is not valid: {e}"))
}

pub fn dae(b: &[u8], files: &Files) -> Result<Model, String> {
    let s = text(b);
    let d = xml(&s)?;
    let root = d.root_element();
    let ids: HashMap<&str, X> = root.descendants().filter_map(|n| Some((n.attribute("id")?, n))).collect();
    let link = |n: X, a: &str| -> Option<X> { ids.get(n.attribute(a)?.trim_start_matches('#')).copied() };
    let mut out = Model::default();
    let mut mats: HashMap<&str, usize> = HashMap::new();
    for x in deep(root, "material") {
        let mut m = Material { name: x.attribute("name").or(x.attribute("id")).unwrap_or("Material").into(), smoothness: 0.3, ..Default::default() };
        let fx = kid(x, "instance_effect").and_then(|i| link(i, "url"));
        if let Some(df) = fx.and_then(|f| deep(f, "diffuse").next()) {
            if let Some(c) = kid(df, "color").and_then(|c| c.text()) {
                m.color = v3(&nums(c)).to_array();
            }
            if let Some(t) = kid(df, "texture").and_then(|t| t.attribute("texture")) {
                // texture -> sampler -> surface -> image, or straight to the image.
                let sid = |n: &str| fx.and_then(|f| f.descendants().find(|c| c.attribute("sid") == Some(n)));
                let src = sid(t).and_then(|p| deep(p, "source").next()).and_then(|s| s.text());
                let img = src.and_then(sid).and_then(|p| deep(p, "init_from").next()).and_then(|i| i.text()).or(src).unwrap_or(t);
                let f = ids.get(img.trim()).and_then(|i| deep(*i, "init_from").next()).and_then(|f| f.text().or(kid(f, "ref").and_then(|r| r.text())));
                if let Some(p) = f.and_then(|f| find(files, f.trim())) {
                    (m.image, m.color) = (format!("#{}", out.images.len()), [1.0; 3]);
                    out.images.push(p.to_vec());
                }
            }
        }
        if let Some(id) = x.attribute("id") { mats.insert(id, out.mats.len()); }
        out.mats.push(m);
    }
    let plain = out.mats.len();
    out.mats.push(Material::default());

    let source = |n: X| -> (Vec<f32>, usize) {
        let v = deep(n, "float_array").next().and_then(|f| f.text()).map(nums).unwrap_or_default();
        (v, deep(n, "accessor").next().and_then(|a| a.attribute("stride")?.parse().ok()).unwrap_or(3).max(1))
    };
    // Geometry id to its meshes and the name of the material each one wants.
    let mut geos: HashMap<&str, Vec<(Mesh, String)>> = HashMap::new();
    for g in deep(root, "geometry") {
        let (Some(id), Some(me)) = (g.attribute("id"), kid(g, "mesh")) else { continue };
        for p in me.children().filter(|p| ["triangles", "polylist", "polygons", "tristrips", "trifans"].contains(&p.tag_name().name())) {
            let (mut pos, mut nrm, mut uv, mut w) = (None, None, None, 1);
            for i in p.children().filter(|c| c.tag_name().name() == "input") {
                let o: usize = i.attribute("offset").and_then(|o| o.parse().ok()).unwrap_or(0);
                w = w.max(o + 1);
                let Some(s) = link(i, "source") else { continue };
                match i.attribute("semantic") {
                    Some("VERTEX") => for v in s.children().filter(|c| c.tag_name().name() == "input") {
                        let Some(s) = link(v, "source") else { continue };
                        match v.attribute("semantic") {
                            Some("POSITION") => pos = Some((source(s), o)),
                            Some("NORMAL") => nrm = Some((source(s), o)),
                            Some("TEXCOORD") => uv = Some((source(s), o)),
                            _ => {}
                        }
                    },
                    Some("NORMAL") => nrm = Some((source(s), o)),
                    Some("TEXCOORD") if uv.is_none() => uv = Some((source(s), o)),
                    _ => {}
                }
            }
            let Some(pos) = pos else { continue };
            let lists: Vec<Vec<usize>> = deep(p, "p").filter_map(|p| p.text()).map(|t| t.split_whitespace().filter_map(|x| x.parse().ok()).collect()).collect();
            let kind = p.tag_name().name();
            let mut polys: Vec<Vec<&[usize]>> = vec![];
            let counts: Vec<usize> = kid(p, "vcount").and_then(|v| v.text()).map(|t| t.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
            for l in &lists {
                let c: Vec<&[usize]> = l.chunks_exact(w).collect();
                match kind {
                    "triangles" => polys.extend(c.chunks_exact(3).map(|t| t.to_vec())),
                    "polygons" => polys.push(c),
                    "tristrips" => polys.extend(c.windows(3).enumerate().map(|(i, t)| if i % 2 == 0 { t.to_vec() } else { vec![t[1], t[0], t[2]] })),
                    "trifans" => polys.extend((1..c.len().saturating_sub(1)).map(|i| vec![c[0], c[i], c[i + 1]])),
                    _ => {
                        let mut at = 0;
                        for n in &counts {
                            let Some(s) = c.get(at..at + n) else { break };
                            polys.push(s.to_vec());
                            at += n;
                        }
                    }
                }
            }
            let mut m = Mesh::default();
            let get = |s: &((Vec<f32>, usize), usize), c: &[usize]| -> Vec<f32> { let (v, st) = &s.0; let i = c[s.1].saturating_mul(*st); v.get(i..i.saturating_add(*st)).map(|x| x.to_vec()).unwrap_or(vec![0.0; 3]) };
            for q in polys {
                let pts: Vec<Vec3> = q.iter().map(|c| v3(&get(&pos, c))).collect();
                for t in triangulate(&pts) {
                    let flat = (pts[t[1]] - pts[t[0]]).cross(pts[t[2]] - pts[t[0]]);
                    for k in t {
                        m.idx.push(m.pos.len() as u32);
                        m.pos.push(pts[k]);
                        m.nrm.push(nrm.as_ref().map_or(flat, |s| v3(&get(s, q[k]))));
                        if let Some(s) = &uv { let v = get(s, q[k]); m.uv.push(Vec2::new(v[0], 1.0 - v.get(1).unwrap_or(&0.0))) }
                    }
                }
            }
            geos.entry(id).or_default().push((m, p.attribute("material").unwrap_or("").into()));
        }
    }
    let unit = deep(root, "unit").next().and_then(|u| u.attribute("meter")?.parse().ok()).unwrap_or(1.0f32);
    let up = deep(root, "up_axis").next().and_then(|u| u.text()).unwrap_or("Y_UP").trim().to_string();
    out.nodes.push(Node::new("Root", None, Mat4::from_scale(Vec3::splat(unit)) * match up.as_str() { "Z_UP" => z_up(), "X_UP" => Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2), _ => Mat4::IDENTITY }));
    let scene = deep(root, "instance_visual_scene").next().and_then(|i| link(i, "url")).or_else(|| deep(root, "visual_scene").next()).ok_or("There is no scene in this file.")?;
    let mut todo: Vec<(X, usize, usize)> = scene.children().filter(|c| c.tag_name().name() == "node").map(|n| (n, 0, 0)).collect();
    while let Some((n, parent, depth)) = todo.pop() {
        if depth > 64 || out.nodes.len() > 20000 { break }
        let mut m = Mat4::IDENTITY;
        for c in n.children() {
            let v = c.text().map(nums).unwrap_or_default();
            m *= match c.tag_name().name() {
                "matrix" if v.len() == 16 => Mat4::from_cols_slice(&v).transpose(),
                "translate" => Mat4::from_translation(v3(&v)),
                "scale" => Mat4::from_scale(v3(&v)),
                "rotate" if v.len() == 4 => Mat4::from_axis_angle(v3(&v).normalize_or(Vec3::Y), v[3].to_radians()),
                _ => Mat4::IDENTITY,
            };
        }
        let me = out.nodes.len();
        out.nodes.push(Node::new(n.attribute("name").unwrap_or("Node"), Some(parent), m));
        for c in n.children() {
            let g = match c.tag_name().name() {
                "node" => { todo.push((c, me, depth + 1)); continue }
                "instance_node" => { if let Some(x) = link(c, "url") { todo.push((x, me, depth + 1)) } continue }
                "instance_geometry" => link(c, "url"),
                "instance_controller" => link(c, "url").and_then(|c| deep(c, "skin").next()).and_then(|s| link(s, "source")),
                _ => continue,
            };
            for (mesh, want) in g.and_then(|g| g.attribute("id")).and_then(|i| geos.get(i)).into_iter().flatten() {
                let to = deep(c, "instance_material").find(|i| i.attribute("symbol") == Some(want)).and_then(|i| i.attribute("target")).map(|t| t.trim_start_matches('#')).unwrap_or(want);
                out.nodes[me].parts.push(out.parts.len());
                out.parts.push(Part { name: stem(n.attribute("name").unwrap_or("Mesh")).into(), mesh: mesh.clone(), mat: mats.get(to).copied().unwrap_or(plain) });
            }
        }
    }
    Ok(out)
}

pub fn threemf(files: &Files) -> Result<Model, String> {
    let (_, b) = files.iter().find(|f| f.0.to_lowercase().ends_with(".model")).ok_or("There is no model in this 3MF file.")?;
    let s = text(b);
    let d = xml(&s)?;
    let root = d.root_element();
    let colors: HashMap<&str, Vec<&str>> = deep(root, "basematerials").filter_map(|m| Some((m.attribute("id")?, deep(m, "base").filter_map(|b| b.attribute("displaycolor")).collect()))).collect();
    let hex = |c: &str| -> [f32; 3] { std::array::from_fn(|i| c.trim_start_matches('#').get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).map_or(0.8, |v| v as f32 / 255.0)) };
    let mut out = Model::default();
    out.nodes.push(Node::new("Root", None, Mat4::from_scale(Vec3::splat(0.001)) * z_up()));
    let matrix = |n: X| {
        let v = n.attribute("transform").map(nums).unwrap_or_default();
        if v.len() == 12 { Mat4::from_cols_array(&[v[0], v[1], v[2], 0., v[3], v[4], v[5], 0., v[6], v[7], v[8], 0., v[9], v[10], v[11], 1.]) } else { Mat4::IDENTITY }
    };
    let objs: HashMap<&str, X> = deep(root, "object").filter_map(|o| Some((o.attribute("id")?, o))).collect();
    let mut todo: Vec<(&str, usize, Mat4, usize)> = deep(root, "item").filter_map(|i| Some((i.attribute("objectid")?, 0, matrix(i), 0))).collect();
    while let Some((id, parent, m, depth)) = todo.pop() {
        let Some(o) = objs.get(id).filter(|_| depth < 16 && out.nodes.len() < 5000) else { continue };
        let me = out.nodes.len();
        out.nodes.push(Node::new(o.attribute("name").unwrap_or("Part"), Some(parent), m));
        todo.extend(deep(*o, "component").filter_map(|c| Some((c.attribute("objectid")?, me, matrix(c), depth + 1))));
        if let Some(me_) = kid(*o, "mesh") {
            let a = |n: X, k: &str| n.attribute(k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let v: Vec<Vec3> = deep(me_, "vertex").map(|n| Vec3::new(a(n, "x"), a(n, "y"), a(n, "z"))).collect();
            let mut q = Mesh::default();
            for t in deep(me_, "triangle") {
                let i = ["v1", "v2", "v3"].map(|k| a(t, k) as usize);
                if i.iter().any(|i| *i >= v.len()) { continue }
                let n = (v[i[1]] - v[i[0]]).cross(v[i[2]] - v[i[0]]);
                q.idx.extend([0, 1, 2].map(|k| q.pos.len() as u32 + k));
                q.pos.extend(i.map(|i| v[i]));
                q.nrm.extend([n; 3]);
            }
            let c = o.attribute("pid").and_then(|p| colors.get(p)?.get(o.attribute("pindex").and_then(|i| i.parse::<usize>().ok()).unwrap_or(0)).copied());
            out.nodes[me].parts.push(out.parts.len());
            out.parts.push(Part { name: "Mesh".into(), mesh: q, mat: out.mats.len() });
            out.mats.push(Material { color: c.map_or([0.8; 3], hex), ..Default::default() });
        }
    }
    Ok(out)
}
