//! Reads files made by other programs.
mod fbx;
mod gltf;
mod simple;
use crate::assets::{Model, pack};
use crate::scene::FileKind;
use glam::{Mat4, Vec3};

pub type Files = [(String, Vec<u8>)];

pub struct Asset {
    pub name: String,
    pub kind: FileKind,
    pub bytes: Vec<u8>,
    pub note: String,
}

pub fn base(n: &str) -> &str {
    n.rsplit(['/', '\\']).next().unwrap_or(n)
}
pub fn ext(n: &str) -> String {
    base(n).rsplit_once('.').map(|e| e.1.to_lowercase()).unwrap_or_default()
}
fn stem(n: &str) -> &str {
    base(n).rsplit_once('.').map_or(base(n), |e| e.0)
}
/// Finds a file another file refers to, ignoring folders and upper or lower case.
fn find<'a>(files: &'a Files, name: &str) -> Option<&'a [u8]> {
    let n = base(name).replace("%20", " ").to_lowercase();
    files.iter().find(|f| base(&f.0).to_lowercase() == n).map(|f| f.1.as_slice())
}
fn is_model(e: &str) -> bool {
    matches!(e, "glb" | "gltf" | "vrm" | "fbx" | "obj" | "stl" | "ply" | "dae" | "3mf")
}
pub fn is_image(e: &str) -> bool {
    matches!(e, "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tga")
}
fn is_sound(e: &str) -> bool {
    matches!(e, "wav" | "mp3" | "ogg" | "oga" | "flac" | "m4a" | "aac" | "mp4" | "aif" | "aiff" | "caf")
}
pub fn base64(s: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut n) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for c in s {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

fn unzip(b: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).map_err(|e| format!("The archive could not be opened: {e}"))?;
    let mut out = vec![];
    let mut total = 0u64;
    for i in 0..z.len() {
        let Ok(f) = z.by_index(i) else { continue };
        let Ok(name) = f.name().map(|n| n.to_string()) else { continue };
        if f.is_dir() || name.contains("__MACOSX") {
            continue;
        }
        let mut v = vec![];
        // Read with a limit, so a harmful archive cannot fill the memory.
        let _ = f.take(400 << 20).read_to_end(&mut v);
        total += v.len() as u64;
        if total > 600 << 20 {
            return Err("The archive is too big for a phone.".into());
        }
        out.push((name, v));
    }
    Ok(out)
}

pub fn model(name: &str, bytes: &[u8], files: &Files) -> Result<Model, String> {
    let m = match ext(name).as_str() {
        "glb" | "gltf" | "vrm" => gltf::read(bytes, files),
        "fbx" => fbx::read(bytes, files),
        "obj" => simple::obj(bytes, files),
        "stl" => simple::stl(bytes),
        "ply" => simple::ply(bytes),
        "dae" => simple::dae(bytes, files),
        "3mf" => simple::threemf(&unzip(bytes)?),
        e => Err(format!("Unknown model type .{e}")),
    }?;
    let mut m = m.finish()?;
    // Files made in other units come out tiny or enormous.
    let (a, b) = m.merged().bounds();
    let long = (b - a).max_element();
    // These kinds do not say what their numbers mean, so a spider can be 100 metres tall.
    let most = if matches!(ext(name).as_str(), "obj" | "stl" | "ply") { 20.0 } else { 300.0 };
    if long.is_finite() && long > 0.0 && !(0.05..most).contains(&long) {
        m.resize(2.0 / long);
    }
    // Pictures inside a model are stored with it, under its own name.
    for x in &mut m.mats {
        for t in [&mut x.image, &mut x.normal_map, &mut x.metal_map, &mut x.glow_map] {
            if let Some(i) = t.strip_prefix('#') {
                *t = format!("model:{}:{i}", base(name));
            }
        }
    }
    Ok(m)
}

/// Turns picked files into assets. One message per file that could not be used.
pub fn import(mut files: Vec<(String, Vec<u8>)>) -> (Vec<Asset>, Vec<String>) {
    let (mut out, mut bad) = (vec![], vec![]);
    let mut i = 0;
    while i < files.len() {
        if ext(&files[i].0) == "zip" {
            let (n, b) = files.remove(i);
            match unzip(&b) {
                Ok(v) => files.extend(v),
                Err(e) => bad.push(format!("{}: {e}", base(&n))),
            }
        } else {
            i += 1;
        }
    }
    let models = files.iter().any(|f| is_model(&ext(&f.0)));
    for (name, bytes) in &files {
        let (n, e) = (base(name).to_string(), ext(name));
        if n.starts_with('.') {
            continue;
        }
        if is_model(&e) {
            match model(&n, bytes, &files) {
                Ok(m) => {
                    let t: usize = m.parts.iter().map(|p| p.mesh.idx.len() / 3).sum();
                    let clips = if m.clips.is_empty() { String::new() } else { format!(", animations: {}", m.clips.iter().take(40).map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")) };
                    out.push(Asset { name: n, kind: FileKind::Model, bytes: pack(&m), note: format!("{t} triangles{clips}") });
                }
                Err(e) => bad.push(format!("{n}: {e}")),
            }
        } else if is_image(&e) {
            // Textures that came along with a model are already inside it.
            if !models || files.len() == 1 {
                match crate::assets::decode_image(bytes, &n, crate::assets::BIG) {
                    Some(p) => out.push(Asset { name: n, kind: FileKind::Image, note: format!("{} x {}", p.size[0], p.size[1]), bytes: bytes.clone() }),
                    None => bad.push(format!("{n}: this picture could not be read.")),
                }
            }
        } else if is_sound(&e) {
            match crate::audio::decode(bytes, &n) {
                Ok(c) => out.push(Asset { name: n, kind: FileKind::Sound, note: format!("{:.1} seconds", c.seconds()), bytes: bytes.clone() }),
                Err(e) => bad.push(format!("{n}: {e}")),
            }
        } else if matches!(e.as_str(), "mtl" | "bin") && models {
        } else if matches!(e.as_str(), "blend" | "max" | "ma" | "mb" | "c4d" | "skp" | "usdz" | "usd" | "usdc" | "3ds" | "lwo") {
            bad.push(format!("{n}: .{e} files only open in the program that made them. Export it there as GLB or FBX."));
        } else if matches!(e.as_str(), "heic" | "avif" | "psd" | "svg" | "tif" | "tiff" | "exr" | "hdr" | "dds" | "ktx2") {
            bad.push(format!("{n}: .{e} pictures are not supported. Save it as PNG or JPG."));
        } else if bytes.len() < 4 << 20 && std::str::from_utf8(bytes).is_ok() {
            if !models {
                out.push(Asset { name: n, kind: FileKind::Text, note: format!("{} characters", bytes.len()), bytes: bytes.clone() });
            }
        } else {
            bad.push(format!("{n}: .{e} is not a file type Snake Engine knows."));
        }
    }
    (out, bad)
}

/// Splits a polygon into triangles, also when it has dents.
fn triangulate(p: &[Vec3]) -> Vec<[usize; 3]> {
    let n = p.len();
    if n < 3 {
        return vec![];
    }
    let mut nrm = Vec3::ZERO;
    for i in 0..n {
        nrm += (p[i] - p[0]).cross(p[(i + 1) % n] - p[0]);
    }
    let turn = |a: usize, b: usize, c: usize| (p[b] - p[a]).cross(p[c] - p[b]).dot(nrm);
    if n == 3 || n > 200 || (0..n).all(|i| turn(i, (i + 1) % n, (i + 2) % n) >= 0.0) {
        return (1..n - 1).map(|i| [0, i, i + 1]).collect();
    }
    let (mut left, mut out): (Vec<usize>, Vec<_>) = ((0..n).collect(), vec![]);
    while left.len() > 3 {
        let m = left.len();
        let ear = (0..m).find(|i| {
            let (a, b, c) = (left[(i + m - 1) % m], left[*i], left[(i + 1) % m]);
            turn(a, b, c) > 0.0 && left.iter().all(|q| [a, b, c].contains(q) || !(turn(a, b, *q) >= 0.0 && turn(b, c, *q) >= 0.0 && turn(c, a, *q) >= 0.0))
        }).unwrap_or(0);
        out.push([left[(ear + m - 1) % m], left[ear], left[(ear + 1) % m]]);
        left.remove(ear);
    }
    out.push([left[0], left[1], left[2]]);
    out
}
/// Turns a file where Z points up so that Y does.
fn z_up() -> Mat4 {
    Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
}
fn srgb(v: f32) -> f32 {
    v.max(0.0).powf(1.0 / 2.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn load(p: &str) -> Option<Result<Model, String>> {
        let p = Path::new("/usr/share/assimp/models").join(p);
        let b = std::fs::read(&p).ok()?;
        let near: Vec<_> = std::fs::read_dir(p.parent()?).ok()?.flatten().filter(|f| f.path().is_file()).filter_map(|f| Some((f.file_name().to_string_lossy().into_owned(), std::fs::read(f.path()).ok()?))).collect();
        Some(model(&p.to_string_lossy(), &b, &near))
    }

    #[test]
    fn dented_polygons_are_split() {
        let p = [(0., 0.), (4., 0.), (4., 4.), (2., 1.), (0., 4.)].map(|(x, y)| Vec3::new(x, y, 0.0));
        let area: f32 = triangulate(&p).iter().map(|t| (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).z / 2.0).inspect(|a| assert!(*a > 0.0)).sum();
        assert!((area - 10.0).abs() < 1e-4);
    }

    #[test]
    fn unknown_files_get_a_message() {
        let (ok, bad) = import(vec![("a.blend".into(), vec![0xff; 9]), ("notes.txt".into(), b"hi".to_vec()), ("x.glb".into(), vec![1, 2, 3]), ("y.fbx".into(), vec![0; 40])]);
        assert_eq!((ok.len(), bad.len()), (0, 3));
        assert_eq!(import(vec![("notes.txt".into(), b"hi".to_vec())]).0.len(), 1);
    }

    /// Reads every sample model that is installed (Debian package assimp-testmodels).
    #[test]
    fn sample_models() {
        let root = Path::new("/usr/share/assimp/models");
        let mut dirs = vec![root.to_path_buf()];
        let (mut ok, mut bad) = (0, vec![]);
        while let Some(d) = dirs.pop() {
            for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = f.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if is_model(&ext(&p.to_string_lossy())) {
                    let n = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                    match load(&n).unwrap() {
                        Ok(m) => {
                            ok += 1;
                            let (a, b) = m.merged().bounds();
                            assert!(m.parts.is_empty() || (a.is_finite() && b.is_finite()), "{n}");
                            let packed = pack(&m);
                            assert!(!packed.is_empty());
                        }
                        Err(e) => bad.push(format!("{n}: {e}")),
                    }
                }
            }
        }
        println!("{ok} read, {} refused\n{}", bad.len(), bad.join("\n"));
    }
}
