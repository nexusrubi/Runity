//! Play mode: physics, scripting, animation and particles.
use crate::comp;
use crate::{assets, audio};
use crate::render::Dot;
use crate::scene::*;
use glam::{Mat4, Quat, Vec3};
use rapier3d::prelude::{
    ActiveCollisionTypes, BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderSet, ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase, PhysicsPipeline, Pose, QueryFilter, Ray,
    RigidBody, RigidBodyBuilder, RigidBodyHandle, RigidBodySet, SoftBodySet,
};
use rhai::{AST, CallFnOptions, Dynamic, Engine, Map, Scope};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Level {
    Info,
    Warn,
    Error,
}
#[derive(Clone)]
pub struct Log {
    pub level: Level,
    pub msg: String,
    pub script: String,
    pub line: usize,
    pub count: usize,
}
pub fn push_log(logs: &mut Vec<Log>, level: Level, msg: impl Into<String>, script: &str, line: usize) {
    let msg = msg.into();
    if let Some(l) = logs.iter_mut().rev().take(20).find(|l| l.msg == msg && l.level == level && l.line == line) {
        l.count += 1;
        return;
    }
    if logs.len() > 500 {
        logs.drain(..100);
    }
    logs.push(Log { level, msg, script: script.into(), line, count: 1 });
}

#[derive(Default, Clone)]
pub struct Input {
    pub move_x: f32,
    pub move_y: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub jump: bool,
    pub fire: bool,
    pub jump_down: bool,
    pub fire_down: bool,
}

#[derive(Default)]
struct Physics {
    pipe: PhysicsPipeline,
    params: IntegrationParameters,
    islands: IslandManager,
    broad: BroadPhaseBvh,
    narrow: NarrowPhase,
    bodies: RigidBodySet,
    cols: ColliderSet,
    joints: ImpulseJointSet,
    multi: MultibodyJointSet,
    soft: SoftBodySet,
    ccd: CCDSolver,
    map: HashMap<Id, RigidBodyHandle>,
    touching: HashSet<(Id, Id)>,
}

fn pose(m: &Mat4) -> (Vec3, Pose) {
    let (s, r, t) = m.to_scale_rotation_translation();
    (s, Pose::from_parts(t, r))
}

/// Builds the physics shape for a collider at a given world scale.
fn shape(o: &Object, c: &Collider, s: Vec3, dynamic: bool) -> Option<ColliderBuilder> {
    let z = (s * c.size).abs().max(Vec3::splat(0.001));
    Some(match c.shape {
        Shape::Box => ColliderBuilder::cuboid(z.x * 0.5, z.y * 0.5, z.z * 0.5),
        Shape::Sphere => ColliderBuilder::ball(z.max_element() * 0.5),
        Shape::Capsule => {
            let r = z.x.max(z.z) * 0.5;
            ColliderBuilder::capsule_y((z.y - r).max(0.001), r)
        }
        Shape::Mesh => {
            let key = comp!(o, Terrain).map(|t| t.mesh_key()).or(comp!(o, Mesh).map(|m| m.mesh.clone()))?;
            let m = assets::mesh(&key);
            let pts: Vec<Vec3> = m.pos.iter().map(|p| *p * s * c.size).collect();
            if dynamic {
                ColliderBuilder::convex_hull(&pts)?
            } else {
                ColliderBuilder::trimesh(pts, m.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect()).ok()?
            }
        }
    })
}

impl Physics {
    fn add(&mut self, o: &Object, m: &Mat4) {
        let (body, cols) = (comp!(o, Body), o.comps.iter().filter_map(|c| if let Comp::Collider(c) = c { Some(c) } else { None }));
        let cols: Vec<_> = cols.collect();
        if (body.is_none() && cols.is_empty()) || self.map.contains_key(&o.id) {
            return;
        }
        let (s, p) = pose(m);
        let moves = comp!(o, Script).is_some() || comp!(o, Animation).is_some() || o.parent.is_some();
        let b = match body {
            Some(b) if !b.kinematic => {
                let r = RigidBodyBuilder::dynamic().linear_damping(b.drag).angular_damping(b.angular_drag).gravity_scale(if b.gravity { 1.0 } else { 0.0 }).ccd_enabled(true);
                if b.freeze_rotation { r.lock_rotations() } else { r }
            }
            None if !moves => RigidBodyBuilder::fixed(),
            _ => RigidBodyBuilder::kinematic_position_based(),
        };
        let dynamic = body.is_some_and(|b| !b.kinematic);
        let h = self.bodies.insert(b.pose(p).can_sleep(false).build());
        self.map.insert(o.id, h);
        let n = cols.len().max(1) as f32;
        for c in cols {
            let Some(b) = shape(o, c, s, dynamic) else { continue };
            let mut b = b.friction(c.friction).restitution(c.bounce).sensor(c.trigger).user_data(o.id as u128).translation(c.center * s).active_collision_types(ActiveCollisionTypes::all());
            if let Some(r) = body {
                b = b.mass(r.mass.max(0.001) / n);
            }
            self.cols.insert_with_parent(b.build(), h, &mut self.bodies);
        }
    }
    fn remove(&mut self, id: Id) {
        if let Some(h) = self.map.remove(&id) {
            self.bodies.remove(h, &mut self.islands, &mut self.cols, &mut self.joints, &mut self.multi, &mut self.soft, true);
        }
        self.touching.retain(|(a, b)| *a != id && *b != id);
    }
    fn step(&mut self, gravity: f32) {
        self.pipe.step(
            Vec3::Y * gravity,
            &self.params,
            &mut self.islands,
            &mut self.broad,
            &mut self.narrow,
            &mut self.bodies,
            &mut self.cols,
            &mut self.joints,
            &mut self.multi,
            &mut self.soft,
            &mut self.ccd,
            &(),
            &(),
        );
    }
    fn ray(&self, from: Vec3, dir: Vec3, max: f32, skip: Option<Id>) -> Option<(Id, f32)> {
        let mut f = QueryFilter::default().exclude_sensors();
        if let Some(h) = skip.and_then(|i| self.map.get(&i)) {
            f = f.exclude_rigid_body(*h);
        }
        let q = self.broad.as_query_pipeline(self.narrow.query_dispatcher(), &self.bodies, &self.cols, f);
        let (h, t) = q.cast_ray(&Ray::new(from, dir.normalize_or_zero()), max, true)?;
        Some((self.cols.get(h)?.user_data as Id, t))
    }
}

struct Particle {
    pos: Vec3,
    vel: Vec3,
    age: f32,
}
/// Simulates every particle system in a scene; also used for previews in the editor.
#[derive(Default)]
pub struct ParticleSim {
    live: HashMap<Id, (f32, Vec<Particle>)>,
    seed: u32,
}
impl ParticleSim {
    fn rnd(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.0
    }
    pub fn tick(&mut self, objs: &[Object], only: Option<Id>, dt: f32) -> Vec<Dot> {
        let mut out = vec![];
        let ws = world_matrices(objs);
        let mut seen = HashSet::new();
        for (o, (m, active)) in objs.iter().zip(ws) {
            let Some(p) = comp!(o, Particles) else { continue };
            if !active || only.is_some_and(|i| i != o.id) {
                continue;
            }
            seen.insert(o.id);
            let (mut acc, mut v) = self.live.remove(&o.id).unwrap_or_default();
            for q in &mut v {
                q.age += dt;
                q.vel.y += p.gravity * dt;
                q.pos += q.vel * dt;
            }
            v.retain(|q| q.age < p.lifetime);
            acc += p.rate * dt;
            while acc >= 1.0 && v.len() < 600 {
                acc -= 1.0;
                let (a, r) = (self.rnd() * std::f32::consts::TAU, self.rnd().sqrt() * p.spread.to_radians());
                let d = Vec3::new(a.cos() * r.sin(), r.cos(), a.sin() * r.sin());
                let d = m.transform_vector3(d).normalize_or_zero();
                let k = 0.7 + 0.6 * self.rnd();
                v.push(Particle { pos: m.w_axis.truncate(), vel: d * p.speed * k, age: 0.0 });
            }
            acc = acc.min(1.0);
            for q in &v {
                let t = q.age / p.lifetime.max(0.01);
                let c = Vec3::from(p.color).lerp(Vec3::from(p.end_color), t);
                out.push(Dot { pos: q.pos, size: p.size + (p.end_size - p.size) * t, color: [c.x, c.y, c.z, (1.0 - t).min(t * 12.0)], additive: p.additive });
            }
            self.live.insert(o.id, (acc, v));
        }
        self.live.retain(|k, _| seen.contains(k));
        out
    }
}

/// Everything scripts can see and change.
pub struct World {
    pub objs: Vec<Object>,
    ix: HashMap<Id, usize>,
    pub env: Env,
    prefabs: Vec<Prefab>,
    phys: Physics,
    pub input: Input,
    pub logs: Vec<Log>,
    globals: HashMap<String, Dynamic>,
    pub time: f32,
    next_id: Id,
    cur: Id,
    script: String,
    dead: Vec<Id>,
    messages: Vec<(Id, String)>,
    load: Option<String>,
    seed: u32,
}

impl World {
    fn w(&self, id: Id) -> Mat4 {
        self.ix.get(&id).map_or(Mat4::IDENTITY, |&i| world_of(&self.objs, &self.ix, i).0)
    }
    fn o(&mut self, id: Id) -> Option<&mut Object> {
        self.ix.get(&id).map(|&i| &mut self.objs[i])
    }
    fn body(&mut self, id: Id) -> Option<&mut RigidBody> {
        let h = *self.phys.map.get(&id)?;
        self.phys.bodies.get_mut(h)
    }
    fn parent_w(&self, id: Id) -> Mat4 {
        self.ix.get(&id).and_then(|&i| self.objs[i].parent).map_or(Mat4::IDENTITY, |p| self.w(p))
    }
    fn sync(&mut self, id: Id) {
        let (_, p) = pose(&self.w(id));
        if let Some(b) = self.body(id).filter(|b| b.is_dynamic()) {
            b.set_position(p, true);
        }
    }
    fn set_pos(&mut self, id: Id, v: Vec3) {
        let l = self.parent_w(id).inverse().transform_point3(v);
        if let Some(o) = self.o(id) {
            o.pos = l;
        }
        self.sync(id);
    }
    fn set_quat(&mut self, id: Id, q: Quat) {
        let l = self.parent_w(id).to_scale_rotation_translation().1.inverse() * q;
        if let Some(o) = self.o(id) {
            o.rot = to_euler(l);
        }
        self.sync(id);
    }
    /// Applies a change made in the Inspector while the game runs.
    pub fn edit(&mut self, new: Object) {
        let id = new.id;
        if let Some(o) = self.o(id) {
            let rebuild = o.comps != new.comps || o.scale != new.scale;
            *o = new;
            if rebuild {
                self.phys.remove(id);
            }
        }
        self.sync(id);
        self.refresh();
    }
    fn dir(&self, id: Id, v: Vec3) -> Vec3 {
        self.w(id).transform_vector3(v).normalize_or_zero()
    }
    fn find(&self, n: &str) -> Id {
        self.objs.iter().find(|o| o.name == n).map_or(0, |o| o.id)
    }
    /// The world matrix and settings of the first active camera.
    pub fn camera(&self) -> Option<(Mat4, Camera)> {
        camera(&self.objs)
    }
    fn grounded(&self, id: Id) -> bool {
        let Some(b) = self.phys.map.get(&id).and_then(|h| self.phys.bodies.get(*h)) else { return false };
        let Some(c) = b.colliders().first().and_then(|c| self.phys.cols.get(*c)) else { return false };
        let a = c.compute_aabb();
        let (mid, e) = ((a.mins + a.maxs) * 0.5, (a.maxs - a.mins) * 0.5);
        [(0., 0.), (0.6, 0.), (-0.6, 0.), (0., 0.6), (0., -0.6)].iter().any(|(x, z)| self.phys.ray(mid + Vec3::new(e.x * x, 0., e.z * z), Vec3::NEG_Y, e.y + 0.12, Some(id)).is_some())
    }
    fn spawn(&mut self, name: &str, at: Vec3) -> Id {
        let Some(p) = self.prefabs.iter().find(|p| p.name == name).cloned() else {
            let s = self.script.clone();
            push_log(&mut self.logs, Level::Error, format!("instantiate: no prefab called \"{name}\""), &s, 0);
            return 0;
        };
        if self.objs.len() > 3000 {
            return 0;
        }
        let mut n = instantiate(&p.objects, &mut self.next_id);
        n[0].parent = None;
        n[0].pos = at;
        let id = n[0].id;
        self.objs.extend(n);
        self.refresh();
        id
    }
    /// Rebuilds lookups and creates physics bodies for new objects.
    fn refresh(&mut self) {
        self.ix = index(&self.objs);
        for i in 0..self.objs.len() {
            let has = self.phys.map.contains_key(&self.objs[i].id);
            let (m, a) = world_of(&self.objs, &self.ix, i);
            if a && !has {
                self.phys.add(&self.objs[i], &m);
            } else if !a && has {
                self.phys.remove(self.objs[i].id);
            }
        }
    }
    fn sound(&mut self, name: &str, volume: f32, at: Option<Vec3>) {
        match assets::sound(name) {
            Some(c) => audio::play(c, volume, 1.0, false, at.map(|p| (p, 40.0)), None),
            None => {
                let s = self.script.clone();
                push_log(&mut self.logs, Level::Error, format!("There is no sound called \"{name}\". Import it in the Project panel."), &s, 0);
            }
        }
    }
    fn start_sound(&mut self, id: Id) {
        let at = self.w(id).w_axis.truncate();
        let Some(a) = self.o(id).and_then(|o| comp!(o, Audio)).cloned() else { return };
        if !a.sound.is_empty() && !audio::start(id, &a, at) {
            push_log(&mut self.logs, Level::Error, format!("The sound \"{}\" is not in this project.", a.sound), "", 0);
        }
    }
    /// Starts another animation on an object, or on the first animated model inside it.
    fn animate(&mut self, id: Id, clip: &str) {
        for i in subtree(&self.objs, id) {
            let Some(o) = self.o(i) else { continue };
            if comp!(o, Motion).is_none() && comp!(o, Mesh).is_some_and(|m| m.mesh.starts_with("model:")) {
                o.comps.push(Comp::Motion(Motion::default()));
            }
            if let Some(m) = comp!(mut o, Motion) {
                if m.clip != clip {
                    (m.clip, m.time) = (clip.into(), 0.0);
                }
                return;
            }
        }
    }
    fn rnd(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.0
    }
    fn physics(&mut self, dt: f32) -> Vec<(Id, Id, bool)> {
        self.phys.params.dt = dt;
        for i in 0..self.objs.len() {
            let Some(h) = self.phys.map.get(&self.objs[i].id).copied() else { continue };
            let p = pose(&world_of(&self.objs, &self.ix, i).0).1;
            if let Some(b) = self.phys.bodies.get_mut(h).filter(|b| b.is_kinematic()) {
                b.set_next_kinematic_position(p);
            }
        }
        self.phys.step(self.env.gravity);
        for i in 0..self.objs.len() {
            let id = self.objs[i].id;
            let Some(b) = self.phys.map.get(&id).and_then(|h| self.phys.bodies.get(*h)).filter(|b| b.is_dynamic()) else { continue };
            let p = *b.position();
            let (_, r, t) = (self.parent_w(id).inverse() * Mat4::from_rotation_translation(p.rotation, p.translation)).to_scale_rotation_translation();
            self.objs[i].pos = t;
            self.objs[i].rot = to_euler(r);
        }
        let id = |h| self.phys.cols.get(h).map_or(0, |c| c.user_data as Id);
        let mut now: HashMap<(Id, Id), bool> = HashMap::new();
        for p in self.phys.narrow.contact_pairs().filter(|p| p.has_any_active_contact()) {
            now.insert((id(p.collider1), id(p.collider2)), false);
        }
        for (a, b, hit) in self.phys.narrow.intersection_pairs() {
            if hit {
                now.insert((id(a), id(b)), true);
            }
        }
        let new = now.iter().filter(|(k, _)| !self.phys.touching.contains(k)).map(|((a, b), t)| (*a, *b, *t)).collect();
        self.phys.touching = now.into_keys().collect();
        new
    }
}

pub fn camera(objs: &[Object]) -> Option<(Mat4, Camera)> {
    let ix = index(objs);
    objs.iter().enumerate().find_map(|(i, o)| {
        let c = comp!(o, Camera)?;
        let (m, a) = world_of(objs, &ix, i);
        a.then(|| (m, c.clone()))
    })
}

fn n(d: Dynamic) -> f32 {
    d.as_float().unwrap_or_else(|_| d.as_int().map_or(0.0, |i| i as f32))
}

pub use crate::script::{API, check, fields};

macro_rules! reg {
    ($e:ident, $w:ident, $name:expr, |$x:ident $(, $a:ident : $t:ty)*| $b:expr) => {{
        let w = $w.clone();
        $e.register_fn($name, move |$($a: $t),*| { let mut g = w.borrow_mut(); let $x = &mut *g; $b });
    }};
}
/// Registers a function taking either a Vec3 or three numbers.
macro_rules! regv {
    ($e:ident, $w:ident, $name:expr, |$x:ident, $v:ident| $b:expr) => {{
        reg!($e, $w, $name, |$x, $v: Vec3| $b);
        reg!($e, $w, $name, |$x, a: Dynamic, b: Dynamic, c: Dynamic| { let $v = Vec3::new(n(a), n(b), n(c)); $b });
    }};
}

/// Like regv, for functions that name another object first.
macro_rules! regv_of {
    ($e:ident, $w:ident, $name:expr, |$x:ident, $id:ident, $v:ident| $b:expr) => {{
        reg!($e, $w, $name, |$x, i: i64, $v: Vec3| { let $id = i as Id; $b });
        reg!($e, $w, $name, |$x, i: i64, a: Dynamic, b: Dynamic, c: Dynamic| { let ($id, $v) = (i as Id, Vec3::new(n(a), n(b), n(c))); $b });
    }};
}

fn engine(w: &Rc<RefCell<World>>) -> Engine {
    let mut e = Engine::new();
    e.set_max_operations(3_000_000);
    e.set_max_expr_depths(128, 128);
    e.register_type_with_name::<Vec3>("Vec3")
        .register_get("x", |v: &mut Vec3| v.x)
        .register_set("x", |v: &mut Vec3, x: f32| v.x = x)
        .register_set("x", |v: &mut Vec3, x: i64| v.x = x as f32)
        .register_get("y", |v: &mut Vec3| v.y)
        .register_set("y", |v: &mut Vec3, x: f32| v.y = x)
        .register_set("y", |v: &mut Vec3, x: i64| v.y = x as f32)
        .register_get("z", |v: &mut Vec3| v.z)
        .register_set("z", |v: &mut Vec3, x: f32| v.z = x)
        .register_set("z", |v: &mut Vec3, x: i64| v.z = x as f32)
        .register_fn("vec3", |x: Dynamic, y: Dynamic, z: Dynamic| Vec3::new(n(x), n(y), n(z)))
        .register_fn("+", |a: Vec3, b: Vec3| a + b)
        .register_fn("-", |a: Vec3, b: Vec3| a - b)
        .register_fn("-", |a: Vec3| -a)
        .register_fn("*", |a: Vec3, b: f32| a * b)
        .register_fn("*", |a: Vec3, b: i64| a * b as f32)
        .register_fn("*", |b: f32, a: Vec3| a * b)
        .register_fn("/", |a: Vec3, b: f32| a / b)
        .register_fn("==", |a: Vec3, b: Vec3| a == b)
        .register_fn("to_string", |v: &mut Vec3| format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z))
        .register_fn("to_debug", |v: &mut Vec3| format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z))
        .register_fn("length", |v: Vec3| v.length())
        .register_fn("normalize", |v: Vec3| v.normalize_or_zero())
        .register_fn("distance", |a: Vec3, b: Vec3| a.distance(b))
        .register_fn("lerp", |a: Vec3, b: Vec3, t: Dynamic| a.lerp(b, n(t)))
        .register_fn("lerp", |a: Dynamic, b: Dynamic, t: Dynamic| { let (a, b) = (n(a), n(b)); a + (b - a) * n(t) })
        .register_fn("clamp", |v: Dynamic, a: Dynamic, b: Dynamic| n(v).max(n(a)).min(n(b)))
        .register_fn("direction", |p: Dynamic, y: Dynamic| euler(Vec3::new(-n(p), n(y), 0.0)) * Vec3::NEG_Z);

    reg!(e, w, "me", |w| w.cur as i64);
    reg!(e, w, "position", |w| w.w(w.cur).w_axis.truncate());
    regv!(e, w, "set_position", |w, v| w.set_pos(w.cur, v));
    regv!(e, w, "translate", |w, v| { let p = w.w(w.cur).w_axis.truncate(); w.set_pos(w.cur, p + v) });
    reg!(e, w, "rotation", |w| { let c = w.cur; w.o(c).map_or(Vec3::ZERO, |o| o.rot) });
    regv!(e, w, "set_rotation", |w, v| { let c = w.cur; if let Some(o) = w.o(c) { o.rot = v } w.sync(c) });
    regv!(e, w, "rotate", |w, v| { let c = w.cur; if let Some(o) = w.o(c) { o.rot += v } w.sync(c) });
    reg!(e, w, "scale", |w| { let c = w.cur; w.o(c).map_or(Vec3::ONE, |o| o.scale) });
    regv!(e, w, "set_scale", |w, v| { let c = w.cur; if let Some(o) = w.o(c) { o.scale = v } });
    reg!(e, w, "forward", |w| w.dir(w.cur, Vec3::NEG_Z));
    reg!(e, w, "right", |w| w.dir(w.cur, Vec3::X));
    reg!(e, w, "look_at", |w, t: Vec3| {
        let d = (t - w.w(w.cur).w_axis.truncate()).normalize_or_zero();
        if d != Vec3::ZERO {
            let r = Vec3::new(d.y.clamp(-1.0, 1.0).asin().to_degrees(), (-d.x).atan2(-d.z).to_degrees(), 0.0);
            w.set_quat(w.cur, euler(r));
        }
    });
    reg!(e, w, "velocity", |w| { let c = w.cur; w.body(c).map_or(Vec3::ZERO, |b| b.linvel()) });
    regv!(e, w, "set_velocity", |w, v| { let c = w.cur; if let Some(b) = w.body(c) { b.set_linvel(v, true) } });
    regv!(e, w, "add_force", |w, v| { let c = w.cur; if let Some(b) = w.body(c) { b.add_force(v, true) } });
    regv!(e, w, "add_impulse", |w, v| { let c = w.cur; if let Some(b) = w.body(c) { b.apply_impulse(v, true) } });
    regv!(e, w, "add_torque", |w, v| { let c = w.cur; if let Some(b) = w.body(c) { b.apply_torque_impulse(v, true) } });
    reg!(e, w, "push", |w, id: i64, x: Dynamic, y: Dynamic, z: Dynamic| if let Some(b) = w.body(id as Id) { b.apply_impulse(Vec3::new(n(x), n(y), n(z)), true) });
    reg!(e, w, "grounded", |w| w.grounded(w.cur));
    reg!(e, w, "raycast", |w, a: Vec3, d: Vec3, m: Dynamic| w.phys.ray(a, d, n(m), Some(w.cur)).map_or(0, |h| h.0 as i64));

    reg!(e, w, "axis_x", |w| w.input.move_x);
    reg!(e, w, "axis_y", |w| w.input.move_y);
    reg!(e, w, "move_dir", |w| {
        let m = w.camera().map_or(Mat4::IDENTITY, |c| c.0);
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z).normalize_or_zero();
        flat(m.x_axis.truncate()) * w.input.move_x - flat(m.z_axis.truncate()) * w.input.move_y
    });
    reg!(e, w, "look_x", |w| w.input.look_x);
    reg!(e, w, "look_y", |w| w.input.look_y);
    reg!(e, w, "jump", |w| w.input.jump_down);
    reg!(e, w, "fire", |w| w.input.fire_down);
    reg!(e, w, "jump_held", |w| w.input.jump);
    reg!(e, w, "fire_held", |w| w.input.fire);

    reg!(e, w, "find", |w, s: &str| w.find(s) as i64);
    reg!(e, w, "find_tag", |w, s: &str| w.objs.iter().filter(|o| o.active && o.tag == s).map(|o| Dynamic::from(o.id as i64)).collect::<rhai::Array>());
    reg!(e, w, "name_of", |w, i: i64| w.o(i as Id).map_or(String::new(), |o| o.name.clone()));
    reg!(e, w, "tag_of", |w, i: i64| w.o(i as Id).map_or(String::new(), |o| o.tag.clone()));
    reg!(e, w, "position_of", |w, i: i64| w.w(i as Id).w_axis.truncate());
    reg!(e, w, "child", |w, s: &str| subtree(&w.objs, w.cur).into_iter().skip(1).find(|i| w.ix.get(i).is_some_and(|k| w.objs[*k].name == s)).unwrap_or(0) as i64);
    regv_of!(e, w, "set_rotation_of", |w, id, v| { if let Some(o) = w.o(id) { o.rot = v } w.sync(id) });
    reg!(e, w, "set_position_of", |w, i: i64, v: Vec3| w.set_pos(i as Id, v));
    reg!(e, w, "instantiate", |w, s: &str, v: Vec3| w.spawn(s, v) as i64);
    reg!(e, w, "destroy", |w| w.dead.push(w.cur));
    reg!(e, w, "destroy_obj", |w, i: i64| w.dead.push(i as Id));
    reg!(e, w, "set_active", |w, i: i64, a: bool| { if let Some(o) = w.o(i as Id) { o.active = a } w.refresh() });
    reg!(e, w, "send", |w, i: i64, f: &str| w.messages.push((i as Id, f.to_string())));

    reg!(e, w, "set_color", |w, r: Dynamic, g: Dynamic, b: Dynamic| { let c = w.cur; if let Some(m) = w.o(c).and_then(|o| comp!(mut o, Mesh)) { m.tint = [n(r), n(g), n(b)] } });
    reg!(e, w, "set_text", |w, s: &str, t: Dynamic| { let i = w.find(s); if let Some(u) = w.o(i).and_then(|o| comp!(mut o, Ui)) { u.text = t.to_string() } });
    reg!(e, w, "set_value", |w, s: &str, t: Dynamic| { let i = w.find(s); if let Some(u) = w.o(i).and_then(|o| comp!(mut o, Ui)) { u.value = n(t) } });
    reg!(e, w, "play_sound", |w, s: &str| w.sound(s, 1.0, None));
    reg!(e, w, "play_sound", |w, s: &str, v: Dynamic| w.sound(s, n(v), None));
    reg!(e, w, "play_sound_at", |w, s: &str, p: Vec3| w.sound(s, 1.0, Some(p)));
    reg!(e, w, "start_sound", |w| w.start_sound(w.cur));
    reg!(e, w, "stop_sound", |w| audio::stop(w.cur));
    reg!(e, w, "sound_playing", |w| audio::playing(w.cur));
    reg!(e, w, "set_volume", |w, v: Dynamic| { let c = w.cur; if let Some(a) = w.o(c).and_then(|o| comp!(mut o, Audio)) { a.volume = n(v) } });
    reg!(e, w, "set_pitch", |w, v: Dynamic| { let c = w.cur; if let Some(a) = w.o(c).and_then(|o| comp!(mut o, Audio)) { a.pitch = n(v) } });
    reg!(e, w, "play_animation", |w, s: &str| w.animate(w.cur, s));
    reg!(e, w, "play_animation_of", |w, i: i64, s: &str| w.animate(i as Id, s));
    reg!(e, w, "get_global", |w, s: &str| w.globals.get(s).cloned().unwrap_or(Dynamic::from(0_i64)));
    reg!(e, w, "set_global", |w, s: &str, v: Dynamic| { w.globals.insert(s.into(), v); });
    reg!(e, w, "load_scene", |w, s: &str| w.load = Some(s.into()));
    reg!(e, w, "time", |w| w.time);
    reg!(e, w, "random", |w, a: Dynamic, b: Dynamic| { let (a, b) = (n(a), n(b)); a + (b - a) * w.rnd() });
    let w2 = w.clone();
    e.on_print(move |s| {
        let mut w = w2.borrow_mut();
        let sc = w.script.clone();
        push_log(&mut w.logs, Level::Info, s, &sc, 0);
    });
    e
}

struct Instance {
    obj: Id,
    script: String,
    this: Dynamic,
    started: bool,
}

pub struct Game {
    pub w: Rc<RefCell<World>>,
    engine: Engine,
    asts: HashMap<String, (AST, HashSet<String>)>,
    insts: Vec<Instance>,
    known: HashSet<Id>,
    sim: ParticleSim,
    pub dots: Vec<Dot>,
    acc: f32,
    project: Project,
}

impl Game {
    pub fn new(project: &Project, scene: usize) -> Self {
        let s = &project.scenes[scene];
        let mut world = World {
            objs: s.objects.clone(),
            ix: HashMap::new(),
            env: s.env.clone(),
            prefabs: project.prefabs.clone(),
            phys: Physics::default(),
            input: Input::default(),
            logs: vec![],
            globals: HashMap::new(),
            time: 0.0,
            next_id: project.next_id + 1_000_000,
            cur: 0,
            script: String::new(),
            dead: vec![],
            messages: vec![],
            load: None,
            seed: 7,
        };
        world.refresh();
        if world.camera().is_none() {
            push_log(&mut world.logs, Level::Warn, "No camera in this scene. Add one from GameObject > Camera.", "", 0);
        }
        let w = Rc::new(RefCell::new(world));
        let engine = engine(&w);
        let mut asts = HashMap::new();
        for s in &project.scripts {
            match engine.compile(&s.code) {
                Ok(mut a) => {
                    a.clear_statements();
                    let f = a.iter_functions().map(|f| f.name.to_string()).collect();
                    asts.insert(s.name.clone(), (a, f));
                }
                Err(e) => push_log(&mut w.borrow_mut().logs, Level::Error, format!("{}.rhai: {}", s.name, e), &s.name, e.position().line().unwrap_or(0)),
            }
        }
        Self { w, engine, asts, insts: vec![], known: HashSet::new(), sim: ParticleSim::default(), dots: vec![], acc: 0.0, project: project.clone() }
    }

    fn call(&mut self, i: usize, f: &str, args: impl rhai::FuncArgs) {
        let inst = &mut self.insts[i];
        let Some((ast, _)) = self.asts.get(&inst.script).filter(|(_, fns)| fns.contains(f)) else { return };
        {
            let mut w = self.w.borrow_mut();
            if !w.ix.contains_key(&inst.obj) {
                return;
            }
            w.cur = inst.obj;
            w.script = inst.script.clone();
        }
        let opt = CallFnOptions::new().eval_ast(false).bind_this_ptr(&mut inst.this);
        if let Err(e) = self.engine.call_fn_with_options::<Dynamic>(opt, &mut Scope::new(), ast, f, args) {
            let mut p = &*e;
            while let rhai::EvalAltResult::ErrorInFunctionCall(_, _, inner, _) = p {
                p = inner;
            }
            let line = p.position().line().unwrap_or(0);
            push_log(&mut self.w.borrow_mut().logs, Level::Error, format!("{}.rhai: {p}", inst.script), &inst.script, line);
        }
    }
    /// Calls a function on every script attached to an object.
    pub fn send(&mut self, id: Id, f: &str, arg: Option<Id>) {
        for i in 0..self.insts.len() {
            if self.insts[i].obj == id {
                match arg {
                    Some(a) => self.call(i, f, (a as i64,)),
                    None => self.call(i, f, ()),
                }
            }
        }
    }

    fn adopt(&mut self) {
        let (mut new, mut loud) = (vec![], vec![]);
        for o in &self.w.borrow().objs {
            if !self.known.insert(o.id) {
                continue;
            }
            if comp!(o, Audio).is_some_and(|a| a.play_on_start) {
                loud.push(o.id);
            }
            for c in &o.comps {
                let Comp::Script(s) = c else { continue };
                if !s.enabled {
                    continue;
                }
                let mut this = Map::new();
                let code = self.project.scripts.iter().find(|p| p.name == s.name).map_or("", |p| &p.code);
                for (k, v) in fields(code) {
                    let v = s.vars.get(&k).cloned().unwrap_or(v);
                    this.insert(k.into(), match v {
                        Var::Bool(b) => b.into(),
                        Var::Num(x) => x.into(),
                        Var::Text(t) => t.into(),
                    });
                }
                new.push(Instance { obj: o.id, script: s.name.clone(), this: Dynamic::from_map(this), started: false });
            }
        }
        self.insts.extend(new);
        let mut w = self.w.borrow_mut();
        for id in loud {
            if w.ix.get(&id).is_some_and(|&i| world_of(&w.objs, &w.ix, i).1) {
                w.start_sound(id);
            }
        }
    }
    /// Moves sounds with their objects and the ears with the camera.
    fn hear(&self) {
        let w = self.w.borrow();
        if let Some((m, _)) = w.camera() {
            audio::listen(m.w_axis.truncate(), m.x_axis.truncate().normalize_or_zero());
        }
        audio::keep(|id| w.ix.get(&id).is_some_and(|&i| world_of(&w.objs, &w.ix, i).1));
        for o in &w.objs {
            if let Some(a) = comp!(o, Audio) {
                audio::follow(o.id, a, w.w(o.id).w_axis.truncate());
            }
        }
    }

    fn bury(&mut self) {
        let mut w = self.w.borrow_mut();
        if w.dead.is_empty() {
            return;
        }
        let dead: HashSet<Id> = std::mem::take(&mut w.dead).into_iter().flat_map(|d| subtree(&w.objs, d)).collect();
        for d in &dead {
            w.phys.remove(*d);
        }
        w.objs.retain(|o| !dead.contains(&o.id));
        w.ix = index(&w.objs);
        self.insts.retain(|i| !dead.contains(&i.obj));
    }

    pub fn tick(&mut self, dt: f32, input: Input) {
        let dt = dt.clamp(0.0, 0.1);
        {
            let mut w = self.w.borrow_mut();
            w.input = input;
            w.time += dt;
            let t = w.time;
            for o in &mut w.objs {
                if let Some(m) = comp!(mut o, Motion) {
                    m.time += dt * m.speed;
                }
                if let Some(k) = comp!(o, Animation).and_then(|a| a.sample(t * a.speed)) {
                    (o.pos, o.rot, o.scale) = (k.pos, k.rot, k.scale);
                }
            }
        }
        self.adopt();
        for i in 0..self.insts.len() {
            if !std::mem::replace(&mut self.insts[i].started, true) {
                self.call(i, "start", ());
            }
        }
        for i in 0..self.insts.len() {
            let on = { let w = self.w.borrow(); w.ix.get(&self.insts[i].obj).is_some_and(|&k| world_of(&w.objs, &w.ix, k).1) };
            if on {
                self.call(i, "update", (dt,));
            }
        }
        self.acc = (self.acc + dt).min(0.1);
        const STEP: f32 = 1.0 / 60.0;
        let mut hits = vec![];
        while self.acc >= STEP {
            self.acc -= STEP;
            hits.extend(self.w.borrow_mut().physics(STEP));
        }
        if self.acc < dt {
            for (_, b) in self.w.borrow_mut().phys.bodies.iter_mut() {
                b.reset_forces(false);
            }
        }
        for (a, b, trigger) in hits {
            let f = if trigger { "on_trigger" } else { "on_collision" };
            self.send(a, f, Some(b));
            self.send(b, f, Some(a));
        }
        let msgs = std::mem::take(&mut self.w.borrow_mut().messages);
        for (id, f) in msgs {
            self.send(id, &f, None);
        }
        self.bury();
        self.dots = self.sim.tick(&self.w.borrow().objs, None, dt);
        self.hear();
        let load = self.w.borrow_mut().load.take();
        if let Some(name) = load {
            match self.project.scenes.iter().position(|s| s.name == name) {
                Some(i) => {
                    let (logs, globals) = { let mut w = self.w.borrow_mut(); (std::mem::take(&mut w.logs), std::mem::take(&mut w.globals)) };
                    let p = self.project.clone();
                    // Scripts hold a handle to the old world, so start a fresh game.
                    audio::stop_all();
                    *self = Game::new(&p, i);
                    let mut w = self.w.borrow_mut();
                    w.globals = globals;
                    let newer = std::mem::replace(&mut w.logs, logs);
                    w.logs.extend(newer);
                }
                None => push_log(&mut self.w.borrow_mut().logs, Level::Error, format!("load_scene: no scene called \"{name}\""), "", 0),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates;

    fn errors(g: &Game) -> Vec<String> {
        g.w.borrow().logs.iter().filter(|l| l.level != Level::Info).map(|l| l.msg.clone()).collect()
    }

    #[test]
    fn templates_run_without_errors() {
        for (t, _) in templates::TEMPLATES {
            let mut g = Game::new(&templates::create("t", t), 0);
            for i in 0..600 {
                let on = i % 40 == 5;
                g.tick(1.0 / 60.0, Input { move_y: 1.0, move_x: (i as f32 * 0.02).sin(), look_x: 1.0, look_y: 0.2, jump: on, jump_down: on, fire: on, fire_down: on });
            }
            assert_eq!(errors(&g), Vec::<String>::new(), "{t}");
        }
    }

    #[test]
    fn player_stands_moves_and_jumps() {
        let mut g = Game::new(&templates::create("t", "Bean World"), 0);
        let pos = |g: &Game| { let w = g.w.borrow(); w.w(w.find("Player")).w_axis.truncate() };
        for _ in 0..120 {
            g.tick(1.0 / 60.0, Input::default());
        }
        let a = pos(&g);
        assert!((a.y - 1.0).abs() < 0.1, "stands on the ground: {a}");
        g.tick(1.0 / 60.0, Input { jump_down: true, ..Default::default() });
        for _ in 0..20 {
            g.tick(1.0 / 60.0, Input { move_x: 1.0, ..Default::default() });
        }
        let b = pos(&g);
        assert!(b.y > a.y + 0.8, "jumped: {b}");
        assert!(b.x > a.x + 1.0, "moved right: {b}");
    }

    #[test]
    fn coins_are_collected() {
        let mut g = Game::new(&templates::create("t", "Bean World"), 0);
        for _ in 0..90 {
            g.tick(1.0 / 60.0, Input { move_y: 1.0, ..Default::default() });
        }
        assert!(g.w.borrow().globals.get("coins").is_some_and(|c| c.as_int().unwrap() >= 1));
        assert_eq!(errors(&g), Vec::<String>::new());
    }

    #[test]
    fn script_errors_are_reported_with_a_line() {
        let mut p = templates::create("t", "Bean World");
        p.scripts[0].code = "fn update(dt) {\n    nope();\n}".into();
        let mut g = Game::new(&p, 0);
        g.tick(0.016, Input::default());
        assert!(g.w.borrow().logs.iter().any(|l| l.level == Level::Error && l.line == 2));
        p.scripts[0].code = "fn update(dt) { loop {} }".into();
        let mut g = Game::new(&p, 0);
        g.tick(0.016, Input::default());
        assert!(!errors(&g).is_empty(), "endless loops are stopped");
    }

    #[test]
    fn shots_remove_enemies() {
        let mut p = templates::create("t", "Bean Shooter");
        // Put one enemy straight ahead of the player.
        p.scenes[0].objects.iter_mut().find(|o| o.tag == "Enemy").unwrap().pos = Vec3::new(0.0, 1.2, 4.0);
        let mut g = Game::new(&p, 0);
        let count = |g: &Game| g.w.borrow().objs.iter().filter(|o| o.tag == "Enemy").count();
        let before = count(&g);
        for _ in 0..10 {
            g.tick(1.0 / 60.0, Input::default());
        }
        for _ in 0..3 {
            g.tick(1.0 / 60.0, Input { fire_down: true, ..Default::default() });
        }
        assert_eq!(count(&g), before - 1);
        assert_eq!(errors(&g), Vec::<String>::new());
    }

    #[test]
    fn sounds_and_model_animations_play() {
        let _turn = assets::TURN.lock();
        let e = assets::epoch();
        let wav = crate::audio::tests::wav(8000, &[1000; 8000]);
        assets::load("Beep.wav", FileKind::Sound, wav, e).unwrap();
        let mut p = templates::create("t", "Bean World");
        p.scripts.push(Script { name: "Noise".into(), code: "fn start() { play_sound(\"beep\", 0.5); start_sound(); play_animation(\"Run\"); play_sound(\"nope\"); }".into() });
        let mut o = Object::new(77_000, "Radio");
        o.comps = vec![templates::renderer("model:x.glb", ""), Comp::Audio(AudioSource { sound: "Beep.wav".into(), play_on_start: false, looped: true, ..Default::default() }), templates::script("Noise")];
        p.scenes[0].objects.push(o);
        let mut g = Game::new(&p, 0);
        g.tick(0.016, Input::default());
        g.tick(0.016, Input::default());
        assert!(crate::audio::playing(77_000));
        assert!(comp!(g.w.borrow().objs.iter().find(|o| o.id == 77_000).unwrap(), Motion).is_some_and(|m| m.clip == "Run" && m.time > 0.0));
        assert!(errors(&g).len() == 1 && errors(&g)[0].contains("nope"), "{:?}", errors(&g));
        g.w.borrow_mut().dead.push(77_000);
        g.tick(0.016, Input::default());
        assert!(!crate::audio::playing(77_000), "silent once it is gone");
        crate::audio::stop_all();
    }

    #[test]
    fn projects_survive_saving() {
        for (t, _) in templates::TEMPLATES {
            let p = templates::create("t", t);
            let s = serde_json::to_string(&p).unwrap();
            assert!(serde_json::from_str::<Project>(&s).unwrap() == p, "{t}");
        }
    }
}
