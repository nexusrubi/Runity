//! Procedural primitive meshes, terrain and ray picking.
use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub const PRIMITIVES: [&str; 17] = ["Cube", "Sphere", "Capsule", "Cylinder", "Cone", "Plane", "Quad", "Torus", "Ramp", "Stairs", "Rounded Cube", "Pyramid", "Dome", "Tube", "Arc", "Star", "Heart"];

/// Triangles with optional extras: an empty list means "not used".
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Mesh {
    pub pos: Vec<Vec3>,
    pub nrm: Vec<Vec3>,
    /// (0, 0) is the top left of an image.
    pub uv: Vec<Vec2>,
    pub col: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub idx: Vec<u32>,
}

impl Mesh {
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        let (n, s) = ((b - a).cross(c - a).normalize_or_zero(), self.pos.len() as u32);
        self.pos.extend([a, b, c, d]);
        self.nrm.extend([n; 4]);
        self.uv.extend([Vec2::new(0., 1.), Vec2::ONE, Vec2::new(1., 0.), Vec2::ZERO]);
        self.idx.extend([s, s + 1, s + 2, s, s + 2, s + 3]);
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let (n, s) = ((b - a).cross(c - a).normalize_or_zero(), self.pos.len() as u32);
        self.pos.extend([a, b, c]);
        self.nrm.extend([n; 3]);
        self.uv.extend([a, b, c].map(|p| flat_uv(p, n)));
        self.idx.extend([s, s + 1, s + 2]);
    }
    fn cuboid(&mut self, a: Vec3, b: Vec3) {
        let p = |x: u8, y: u8, z: u8| Vec3::new(if x > 0 { b.x } else { a.x }, if y > 0 { b.y } else { a.y }, if z > 0 { b.z } else { a.z });
        self.quad(p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1));
        self.quad(p(1, 0, 0), p(0, 0, 0), p(0, 1, 0), p(1, 1, 0));
        self.quad(p(1, 0, 1), p(1, 0, 0), p(1, 1, 0), p(1, 1, 1));
        self.quad(p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0));
        self.quad(p(0, 1, 1), p(1, 1, 1), p(1, 1, 0), p(0, 1, 0));
        self.quad(p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1));
    }
    /// Smooth surface from a grid of (position, normal) samples.
    fn grid(&mut self, u: u32, v: u32, f: impl Fn(f32, f32) -> (Vec3, Vec3)) {
        let s = self.pos.len() as u32;
        for j in 0..=v {
            for i in 0..=u {
                let (p, n) = f(i as f32 / u as f32, j as f32 / v as f32);
                self.pos.push(p);
                self.nrm.push(n);
                self.uv.push(Vec2::new(1.0 - i as f32 / u as f32, j as f32 / v as f32));
            }
        }
        for j in 0..v {
            for i in 0..u {
                let a = s + j * (u + 1) + i;
                let b = a + u + 1;
                self.idx.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }
    fn disc(&mut self, y: f32, r: f32, up: f32) {
        for i in 0..32 {
            let p = |k: i32| Vec3::new((k as f32 / 32.0 * TAU).cos() * r, y, (k as f32 / 32.0 * TAU).sin() * r);
            let (a, b) = if up > 0.0 { (p(i + 1), p(i)) } else { (p(i), p(i + 1)) };
            self.tri(Vec3::new(0.0, y, 0.0), a, b);
        }
    }
    /// Pushes a flat outline out along Z, for shapes like a star or a heart.
    fn extrude_outline(&mut self, pts: &[Vec2], depth: f32) {
        let c = pts.iter().sum::<Vec2>() / pts.len() as f32;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            self.tri(c.extend(depth), a.extend(depth), b.extend(depth));
            self.tri(c.extend(-depth), b.extend(-depth), a.extend(-depth));
            self.quad(a.extend(-depth), b.extend(-depth), b.extend(depth), a.extend(depth));
        }
    }
    /// Fills in missing normals and drops lists of the wrong length and bad indices.
    pub fn fix(&mut self) {
        let n = self.pos.len();
        let bad = |t: &[u32]| t.iter().any(|i| *i as usize >= n);
        if self.idx.len() % 3 != 0 || bad(&self.idx) {
            self.idx = self.idx.chunks_exact(3).filter(|t| !bad(t)).flatten().copied().collect();
        }
        if self.nrm.len() != n {
            self.nrm = vec![Vec3::ZERO; n];
            for t in self.idx.chunks_exact(3) {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                let f = (self.pos[b] - self.pos[a]).cross(self.pos[c] - self.pos[a]);
                [a, b, c].iter().for_each(|i| self.nrm[*i] += f);
            }
        }
        self.nrm.iter_mut().for_each(|v| *v = v.normalize_or(Vec3::Y));
        self.pos.iter_mut().filter(|p| !p.is_finite()).for_each(|p| *p = Vec3::ZERO);
        if self.uv.len() != n {
            self.uv.clear();
        }
        if self.col.len() != n {
            self.col.clear();
        }
        if self.joints.len() != n || self.weights.len() != n {
            self.joints.clear();
            self.weights.clear();
        }
        for w in &mut self.weights {
            let s: f32 = w.iter().sum();
            *w = if s > 1e-6 { w.map(|x| x / s) } else { [1.0, 0.0, 0.0, 0.0] };
        }
    }
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.pos.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), p| (a.min(*p), b.max(*p)))
    }
    pub fn append(&mut self, o: &Mesh, m: Mat4) {
        let (s, nm) = (self.pos.len() as u32, m.inverse().transpose());
        self.pos.extend(o.pos.iter().map(|p| m.transform_point3(*p)));
        self.nrm.extend(o.nrm.iter().map(|n| nm.transform_vector3(*n).normalize_or(Vec3::Y)));
        self.uv.resize(s as usize, Vec2::ZERO);
        self.uv.extend(o.uv.iter());
        self.uv.resize(self.pos.len(), Vec2::ZERO);
        self.idx.extend(o.idx.iter().map(|i| i + s));
    }
    pub fn tris(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.idx.chunks_exact(3).map(|t| [self.pos[t[0] as usize], self.pos[t[1] as usize], self.pos[t[2] as usize]])
    }
}

/// Looks straight at the side a normal points to and uses metres as image coordinates.
pub fn flat_uv(p: Vec3, n: Vec3) -> Vec2 {
    let a = n.abs();
    let q = if a.y > a.x && a.y > a.z { Vec2::new(p.x, p.z) } else if a.x > a.z { Vec2::new(-p.z * n.x.signum(), -p.y) } else { Vec2::new(p.x * n.z.signum(), -p.y) };
    q + Vec2::splat(0.5)
}

pub fn build(key: &str) -> Mesh {
    let mut m = Mesh::default();
    let h = Vec3::splat(0.5);
    let ring = |a: f32| Vec3::new((a * TAU).cos(), 0.0, (a * TAU).sin());
    match key {
        "Sphere" => m.grid(40, 24, |u, v| {
            let t = v * PI;
            let n = ring(u) * t.sin() + Vec3::Y * t.cos();
            (n * 0.5, n)
        }),
        "Capsule" => m.grid(32, 25, |u, v| {
            // The middle row pair forms the straight side.
            let j = (v * 25.0).round();
            let t = if j <= 12.0 { j / 12.0 * PI / 2.0 } else { PI / 2.0 + (j - 13.0) / 12.0 * PI / 2.0 };
            let n = ring(u) * t.sin() + Vec3::Y * t.cos();
            (n * 0.5 + Vec3::Y * if j <= 12.0 { 0.5 } else { -0.5 }, n)
        }),
        "Cylinder" => {
            m.grid(32, 1, |u, v| (ring(u) * 0.5 + Vec3::Y * (1.0 - 2.0 * v), ring(u)));
            m.disc(1.0, 0.5, 1.0);
            m.disc(-1.0, 0.5, -1.0);
        }
        "Cone" => {
            m.grid(32, 8, |u, v| (ring(u) * 0.5 * v + Vec3::Y * (0.5 - v), (ring(u) + Vec3::Y * 0.5).normalize()));
            m.disc(-0.5, 0.5, -1.0);
        }
        "Plane" => m.quad(Vec3::new(-5., 0., 5.), Vec3::new(5., 0., 5.), Vec3::new(5., 0., -5.), Vec3::new(-5., 0., -5.)),
        "Quad" => m.quad(Vec3::new(-0.5, -0.5, 0.), Vec3::new(0.5, -0.5, 0.), Vec3::new(0.5, 0.5, 0.), Vec3::new(-0.5, 0.5, 0.)),
        "Torus" => m.grid(40, 18, |u, v| {
            let t = -v * TAU;
            let n = ring(u) * t.cos() + Vec3::Y * t.sin();
            (ring(u) * 0.36 + n * 0.14, n)
        }),
        "Ramp" => {
            let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
            m.quad(p(-0.5, -0.5, 0.5), p(0.5, -0.5, 0.5), p(0.5, 0.5, -0.5), p(-0.5, 0.5, -0.5));
            m.quad(p(0.5, -0.5, -0.5), p(-0.5, -0.5, -0.5), p(-0.5, 0.5, -0.5), p(0.5, 0.5, -0.5));
            m.quad(p(-0.5, -0.5, -0.5), p(0.5, -0.5, -0.5), p(0.5, -0.5, 0.5), p(-0.5, -0.5, 0.5));
            m.tri(p(0.5, -0.5, 0.5), p(0.5, -0.5, -0.5), p(0.5, 0.5, -0.5));
            m.tri(p(-0.5, -0.5, -0.5), p(-0.5, -0.5, 0.5), p(-0.5, 0.5, -0.5));
        }
        "Stairs" => {
            for i in 0..5 {
                let f = i as f32 / 5.0;
                m.cuboid(Vec3::new(-0.5, -0.5, 0.3 - f), Vec3::new(0.5, -0.3 + f, 0.5 - f));
            }
        }
        "Rounded Cube" => {
            // Each side is a grid whose points are pulled onto a box with round edges.
            const R: f32 = 0.14;
            for (n, u, v) in [(Vec3::X, Vec3::Y, Vec3::Z), (Vec3::Y, Vec3::Z, Vec3::X), (Vec3::Z, Vec3::X, Vec3::Y)].into_iter().flat_map(|(n, u, v)| [(n, u, v), (-n, v, u)]) {
                m.grid(12, 12, |a, b| {
                    let e = |t: f32| { let t = t * 2.0 - 1.0; t.signum() * 0.5 * (1.0 - (1.0 - t.abs()).powf(1.6)) };
                    let p = n * 0.5 + u * e(a) + v * e(b);
                    let c = p.clamp(Vec3::splat(R - 0.5), Vec3::splat(0.5 - R));
                    let d = (p - c).normalize_or(n);
                    (c + d * R, d)
                });
            }
        }
        "Pyramid" => {
            let (t, p) = (Vec3::Y * 0.5, |x: f32, z: f32| Vec3::new(x, -0.5, z));
            let q = [p(-0.5, 0.5), p(0.5, 0.5), p(0.5, -0.5), p(-0.5, -0.5)];
            (0..4).for_each(|i| m.tri(q[i], q[(i + 1) % 4], t));
            m.quad(q[3], q[2], q[1], q[0]);
        }
        "Dome" => {
            m.grid(32, 12, |u, v| {
                let n = ring(u) * (v * PI / 2.0).sin() + Vec3::Y * (v * PI / 2.0).cos();
                (n * 0.5, n)
            });
            m.disc(0.0, 0.5, -1.0);
        }
        "Tube" => {
            m.grid(32, 1, |u, v| (ring(u) * 0.5 + Vec3::Y * (0.5 - v), ring(u)));
            m.grid(32, 1, |u, v| (ring(u) * 0.38 + Vec3::Y * (0.5 - v), -ring(u)));
            m.grid(32, 1, |u, v| (ring(u) * (0.38 + 0.12 * v) + Vec3::Y * 0.5, Vec3::Y));
            m.grid(32, 1, |u, v| (ring(u) * (0.38 + 0.12 * v) - Vec3::Y * 0.5, Vec3::NEG_Y));
        }
        "Arc" => {
            // Half a ring that opens upwards, with round ends. Good for smiles and handles.
            let dir = |a: f32| Vec3::new(a.cos(), a.sin(), 0.0);
            m.grid(12, 24, |u, v| {
                let (a, t) = (PI + v * PI, u * TAU);
                let n = dir(a) * t.cos() + Vec3::Z * t.sin();
                (dir(a) * 0.43 + n * 0.07 + Vec3::Y * 0.25, n)
            });
            for x in [-0.43, 0.43] {
                m.grid(12, 8, |u, v| {
                    let n = ring(u) * (v * PI).sin() + Vec3::Y * (v * PI).cos();
                    (n * 0.07 + Vec3::new(x, 0.25, 0.0), n)
                });
            }
        }
        "Star" => {
            let v: Vec<Vec2> = (0..10).map(|i| Vec2::from_angle(PI / 2.0 + i as f32 * TAU / 10.0) * if i % 2 == 0 { 0.5 } else { 0.21 }).collect();
            m.extrude_outline(&v, 0.12);
        }
        "Heart" => {
            let v: Vec<Vec2> = (0..40).map(|i| -(i as f32) / 40.0 * TAU).map(|t| Vec2::new(16.0 * t.sin().powi(3), 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()) / 33.0).collect();
            m.extrude_outline(&v, 0.13);
        }
        k if k.starts_with("terrain:") => {
            let v: Vec<f32> = k.split(':').skip(1).take(5).filter_map(|s| s.parse().ok()).collect();
            let art = k.split(':').nth(6).and_then(sculpt);
            if let [size, height, detail, seed, flat] = v[..] {
                let sc = |x: f32, z: f32| art.as_ref().map_or(0.0, |a| sample_grid(&a.0, x / size + 0.5, z / size + 0.5));
                let y = |x: f32, z: f32| terrain_height(x, z, size, height, detail, seed, flat) + sc(x, z);
                if let Some(a) = art.as_ref().filter(|a| a.1.len() == 73 * 73) {
                    m.col = a.1.iter().map(|c| PAINTS.get(*c as usize).map_or([1.0, 1.0, 1.0, 0.0], |p| [p.1[0], p.1[1], p.1[2], 1.0])).collect();
                }
                m.grid(72, 72, |u, v| {
                    let (x, z) = ((u - 0.5) * size, (v - 0.5) * size);
                    let e = size / 72.0;
                    let n = Vec3::new(y(x - e, z) - y(x + e, z), 2.0 * e, y(x, z - e) - y(x, z + e)).normalize();
                    (Vec3::new(x, y(x, z), z), n)
                });
            }
        }
        _ => m.cuboid(-h, h),
    }
    m.fix();
    // Make every triangle face the way its normals point.
    for t in m.idx.chunks_exact_mut(3) {
        let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
        let face = (m.pos[b] - m.pos[a]).cross(m.pos[c] - m.pos[a]);
        if face.dot(m.nrm[a] + m.nrm[b] + m.nrm[c]) < 0.0 {
            t.swap(1, 2);
        }
    }
    m
}

/// Ground colours for the terrain brush; the first one means "not painted".
pub const PAINTS: [(&str, [f32; 3]); 6] = [("Base", [0.38, 0.58, 0.24]), ("Dirt", [0.4, 0.27, 0.16]), ("Sand", [0.82, 0.7, 0.45]), ("Rock", [0.42, 0.42, 0.43]), ("Snow", [0.93, 0.95, 0.98]), ("Path", [0.6, 0.52, 0.42])];

/// Reads a 73 by 73 grid at a position from 0 to 1 on each axis.
fn sample_grid(g: &[f32], u: f32, v: f32) -> f32 {
    if g.len() != 73 * 73 {
        return 0.0;
    }
    let p = (Vec2::new(u, v) * 72.0).clamp(Vec2::ZERO, Vec2::splat(71.999));
    let (i, f) = (p.floor(), p.fract());
    let at = |x: usize, y: usize| g[(i.y as usize + y) * 73 + i.x as usize + x];
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    l(l(at(0, 0), at(1, 0), f.x), l(at(0, 1), at(1, 1), f.x), f.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_shapes_face_outwards() {
        for k in PRIMITIVES.iter().filter(|k| !["Plane", "Quad"].contains(*k)) {
            let m = build(k);
            // The signed volume is only positive when the triangles face out.
            let v: f32 = m.tris().map(|[a, b, c]| a.dot(b.cross(c)) / 6.0).sum();
            assert!(v > 0.01, "{k}: {v}");
        }
    }

    #[test]
    fn rays_hit_shapes() {
        let hit = |d| raycast(&build("Cube"), Mat4::from_scale(Vec3::splat(2.0)), Vec3::new(0.1, 0.2, 5.0), d);
        assert!((hit(Vec3::NEG_Z).unwrap() - 4.0).abs() < 1e-4);
        assert!(hit(Vec3::Z).is_none());
    }
}

fn hash(x: f32, y: f32, seed: f32) -> f32 {
    let mut h = (x as i32 as u32).wrapping_mul(374761393) ^ (y as i32 as u32).wrapping_mul(668265263) ^ (seed as u32).wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}
fn noise(p: Vec2, seed: f32) -> f32 {
    let (i, f) = (p.floor(), p - p.floor());
    let f = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    l(l(hash(i.x, i.y, seed), hash(i.x + 1., i.y, seed), f.x), l(hash(i.x, i.y + 1., seed), hash(i.x + 1., i.y + 1., seed), f.x), f.y)
}
fn terrain_height(x: f32, z: f32, size: f32, height: f32, detail: f32, seed: f32, flat: f32) -> f32 {
    let p = Vec2::new(x, z) / size * detail;
    let h = noise(p, seed) * 0.65 + noise(p * 2.1, seed + 7.0) * 0.25 + noise(p * 4.7, seed + 13.0) * 0.1;
    let d = Vec2::new(x, z).length();
    let mask = if flat > 0.0 { ((d - flat) / (size * 0.2)).clamp(0.0, 1.0) } else { 1.0 };
    h * height * mask * mask * (3.0 - 2.0 * mask)
}

/// Distance along a world space ray to the closest triangle of a mesh.
pub fn raycast(mesh: &Mesh, model: Mat4, origin: Vec3, dir: Vec3) -> Option<f32> {
    if model.determinant().abs() < 1e-12 {
        return None;
    }
    let inv = model.inverse();
    let (o, d) = (inv.transform_point3(origin), inv.transform_vector3(dir));
    let mut best: Option<f32> = None;
    for [a, b, c] in mesh.tris() {
        let (e1, e2) = (b - a, c - a);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            continue;
        }
        let s = (o - a) / det;
        let u = s.dot(p);
        let q = s.cross(e1);
        let (v, t) = (d.dot(q), e2.dot(q));
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-4 && best.is_none_or(|b| t < b) {
            best = Some(t);
        }
    }
    best
}

fn sculpt(_: &str) -> Option<std::sync::Arc<(Vec<f32>, Vec<u8>)>> {
    None
}
