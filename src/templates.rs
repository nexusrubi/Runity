//! Starter projects shown in the Hub.
use crate::scene::*;
use glam::Vec3;
use std::collections::BTreeMap;

pub const TEMPLATES: &[(&str, &str)] = &[
    ("3D Core", "An empty scene with a camera and a light."),
    ("Bean World", "Third person bean with coins, crates, a lift and enemy beans."),
    ("Bean Shooter", "First person shooter. Clear every red bean."),
    ("Coin Roller", "Roll a ball through a course and collect coins."),
    ("Physics Sandbox", "Towers, ramps and dominoes to knock over."),
];

const PLAYER: &str = r#"// Moves a bean with the joystick, relative to the camera.
let speed = 6.0;
let jump_power = 6.5;

fn update(dt) {
    let dir = move_dir();
    let v = velocity();
    set_velocity(dir.x * this.speed, v.y, dir.z * this.speed);

    if length(dir) > 0.1 {
        look_at(position() + dir);
    }
    if jump() && grounded() {
        add_impulse(0, this.jump_power, 0);
    }
    if position().y < -15.0 {
        set_position(0, 3, 0);
        set_velocity(0, 0, 0);
    }
}
"#;
const FOLLOW: &str = r#"// Orbits around the player. Drag the screen to look.
let distance = 8.0;
let height = 1.2;

fn start() {
    this.yaw = 0.0;
    this.pitch = 22.0;
}

fn update(dt) {
    let player = find("Player");
    if player == 0 { return; }
    this.yaw -= look_x() * 0.3;
    this.pitch = clamp(this.pitch + look_y() * 0.2, 2.0, 75.0);
    let target = position_of(player) + vec3(0, this.height, 0);
    set_position(target - direction(this.pitch, this.yaw) * this.distance);
    look_at(target);
}
"#;
const COIN: &str = r#"// Spins, and adds to the score when the player touches it.
let spin = 120.0;

fn update(dt) {
    rotate(0, this.spin * dt, 0);
}

fn on_trigger(other) {
    if tag_of(other) == "Player" {
        let coins = get_global("coins") + 1;
        set_global("coins", coins);
        set_text("Score", "Coins: " + coins);
        instantiate("Sparkle", position());
        if find_tag("Coin").len() == 1 {
            set_text("Message", "You got them all!");
        }
        destroy();
    }
}
"#;
const TIMED: &str = r#"// Removes this object after a while.
let seconds = 1.0;

fn start() { this.age = 0.0; }

fn update(dt) {
    this.age += dt;
    if this.age > this.seconds { destroy(); }
}
"#;
const ENEMY: &str = r#"// Chases the player when close enough.
let speed = 2.5;
let range = 12.0;

fn update(dt) {
    let player = find("Player");
    if player == 0 { return; }
    let to = position_of(player) - position();
    to.y = 0.0;
    let v = velocity();
    if length(to) < this.range {
        let d = normalize(to);
        set_velocity(d.x * this.speed, v.y, d.z * this.speed);
        look_at(position() + d);
    }
}

fn on_collision(other) {
    if tag_of(other) == "Player" {
        send(other, "hurt");
        let d = normalize(position_of(other) - position());
        push(other, d.x * 6, 4, d.z * 6);
    }
}

fn shot() {
    let kills = get_global("kills") + 1;
    set_global("kills", kills);
    set_text("Score", "Beans down: " + kills);
    instantiate("Sparkle", position());
    if find_tag("Enemy").len() == 1 {
        set_text("Message", "Area clear!");
    }
    destroy();
}
"#;
const HEALTH: &str = r#"// Health bar. Enemies call hurt() on this script.
let max_health = 5.0;

fn start() { this.health = this.max_health; }

fn hurt() {
    this.health -= 1.0;
    set_value("Health", this.health / this.max_health);
    if this.health <= 0.0 {
        load_scene("Main");
    }
}
"#;
const FPS: &str = r#"// First person controls. The camera is a child of this object.
let speed = 6.0;
let sensitivity = 0.22;

fn start() { this.yaw = 0.0; }

fn update(dt) {
    this.yaw -= look_x() * this.sensitivity;
    set_rotation(0, this.yaw, 0);
    let d = move_dir();
    let v = velocity();
    set_velocity(d.x * this.speed, v.y, d.z * this.speed);
    if jump() && grounded() { add_impulse(0, 6, 0); }
}
"#;
const GUN: &str = r#"// Looks up and down, and shoots with Fire.
let force = 9.0;

fn start() { this.pitch = 0.0; this.kick = 0.0; }

fn update(dt) {
    this.pitch = clamp(this.pitch - look_y() * 0.2, -80.0, 80.0);
    this.kick = lerp(this.kick, 0.0, clamp(dt * 12.0, 0, 1));
    set_rotation(this.pitch + this.kick, 0, 0);

    if fire() {
        this.kick = 4.0;
        let hit = raycast(position() + forward() * 0.8, forward(), 80);
        if hit != 0 {
            let f = forward() * this.force;
            push(hit, f.x, f.y + 2, f.z);
            if tag_of(hit) == "Enemy" { send(hit, "shot"); }
        }
    }
}
"#;
const BALL: &str = r#"// Rolls the ball with forces.
let speed = 14.0;

fn update(dt) {
    let d = move_dir() * this.speed;
    add_force(d.x, 0, d.z);
    if jump() && grounded() { add_impulse(0, 5.5, 0); }
    if position().y < -10.0 {
        set_position(0, 2, 6);
        set_velocity(0, 0, 0);
    }
}
"#;
const CANNON: &str = r#"// Fires a ball from the camera. Drag to aim.
let power = 28.0;

fn start() { this.yaw = 0.0; this.pitch = -8.0; }

fn update(dt) {
    this.yaw -= look_x() * 0.25;
    this.pitch = clamp(this.pitch - look_y() * 0.2, -80.0, 60.0);
    set_rotation(this.pitch, this.yaw, 0);
    let m = move_dir() * dt * 8.0;
    translate(m.x, 0, m.z);

    if fire() {
        let ball = instantiate("Cannonball", position() + forward() * 1.5);
        let f = forward() * this.power * 3.0;
        push(ball, f.x, f.y, f.z);
        let shots = get_global("shots") + 1;
        set_global("shots", shots);
        set_text("Score", "Shots: " + shots);
    }
}
"#;
pub const NEW_SCRIPT: &str = "// Lines like this show up in the Inspector.\nlet speed = 90.0;\n\nfn start() {\n    print(\"Hello from \" + name_of(me()));\n}\n\nfn update(dt) {\n    rotate(0, this.speed * dt, 0);\n}\n";

pub fn materials() -> Vec<Material> {
    use Texture::*;
    let m = Material::new;
    let mut glow = m("Glow", [0.3, 0.9, 1.0], 0.0, 0.5, None);
    glow.emission = 1.0;
    vec![
        m("Default", [0.8, 0.8, 0.8], 0.0, 0.45, None),
        m("Red", [0.82, 0.2, 0.17], 0.0, 0.55, None),
        m("Orange", [1.0, 0.42, 0.1], 0.0, 0.6, None),
        m("Blue", [0.16, 0.42, 0.85], 0.0, 0.55, None),
        m("Green", [0.27, 0.6, 0.25], 0.0, 0.3, None),
        m("Dark", [0.1, 0.11, 0.13], 0.0, 0.7, None),
        m("Gold", [1.0, 0.74, 0.12], 0.35, 0.7, None),
        m("Metal", [0.75, 0.77, 0.8], 1.0, 0.75, None),
        m("Grass", [0.38, 0.58, 0.24], 0.0, 0.1, Grass),
        m("Wood", [0.72, 0.48, 0.28], 0.0, 0.3, Wood),
        m("Bricks", [0.68, 0.32, 0.24], 0.0, 0.15, Bricks),
        m("Checker", [0.85, 0.85, 0.88], 0.0, 0.4, Checker),
        m("Prototype", [0.4, 0.43, 0.48], 0.0, 0.3, Prototype),
        glow,
    ]
}

/// Small helper for writing scenes in code.
pub struct Build {
    pub objs: Vec<Object>,
    pub next: Id,
}
impl Build {
    pub fn add(&mut self, name: &str, pos: [f32; 3], comps: Vec<Comp>) -> &mut Object {
        let mut o = Object::new(self.next, name);
        self.next += 1;
        o.pos = pos.into();
        o.comps = comps;
        self.objs.push(o);
        self.objs.last_mut().unwrap()
    }
    pub fn solid(&mut self, name: &str, mesh: &str, mat: &str, pos: [f32; 3], scale: [f32; 3]) -> &mut Object {
        let o = self.add(name, pos, vec![renderer(mesh, mat), Comp::Collider(Collider::new(Shape::for_mesh(mesh)))]);
        o.scale = scale.into();
        o
    }
    fn part(&mut self, parent: Id, name: &str, mesh: &str, mat: &str, pos: [f32; 3], scale: [f32; 3]) -> &mut Object {
        let o = self.add(name, pos, vec![renderer(mesh, mat)]);
        o.parent = Some(parent);
        o.scale = scale.into();
        o
    }
    fn camera_light(&mut self, pos: [f32; 3], rot: [f32; 3]) {
        let c = self.add("Main Camera", pos, vec![Comp::Camera(Camera::default())]);
        c.rot = rot.into();
        c.tag = "MainCamera".into();
        self.add("Directional Light", [0.0, 12.0, 0.0], vec![Comp::Light(Light::new(LightKind::Directional))]).rot = Vec3::new(-50.0, -30.0, 0.0);
    }
    /// A capsule with eyes and arms: the classic bean.
    pub fn bean(&mut self, name: &str, tag: &str, mat: &str, pos: [f32; 3], scripts: &[&str]) -> Id {
        let mut c = Collider::new(Shape::Capsule);
        c.friction = 0.0;
        let mut comps = vec![renderer("Capsule", mat), Comp::Collider(c), Comp::Body(Rigidbody { freeze_rotation: true, ..Default::default() })];
        comps.extend(scripts.iter().map(|s| script(s)));
        let o = self.add(name, pos, comps);
        o.tag = tag.into();
        let id = o.id;
        for s in [-1.0, 1.0] {
            self.part(id, "Eye", "Sphere", "Dark", [0.17 * s, 0.55, -0.42], [0.13, 0.2, 0.12]);
            self.part(id, "Arm", "Capsule", mat, [0.56 * s, 0.0, 0.0], [0.2, 0.32, 0.2]).rot.z = 18.0 * s;
        }
        id
    }
    fn coin(&mut self, pos: [f32; 3]) {
        let mut c = Collider::new(Shape::Mesh);
        c.trigger = true;
        // Big, easy to touch trigger around a thin disc.
        c.shape = Shape::Box;
        c.size = Vec3::new(1.4, 14.0, 1.4);
        let o = self.add("Coin", pos, vec![renderer("Cylinder", "Gold"), Comp::Collider(c), script("Coin")]);
        o.scale = Vec3::new(0.8, 0.05, 0.8);
        o.rot = Vec3::new(90.0, pos[0] * 40.0, 0.0);
        o.tag = "Coin".into();
    }
    fn crate_(&mut self, pos: [f32; 3], s: f32) {
        self.solid("Crate", "Cube", "Wood", pos, [s; 3]).comps.push(Comp::Body(Rigidbody { mass: 0.6 * s, ..Default::default() }));
    }
    fn tree(&mut self, pos: [f32; 3]) {
        let o = self.solid("Tree", "Cylinder", "Wood", pos, [0.4, 0.8, 0.4]);
        let id = o.id;
        o.pos.y += 0.8;
        self.part(id, "Leaves", "Cone", "Green", [0.0, 1.7, 0.0], [6.0, 2.4, 6.0]);
        self.part(id, "Leaves", "Cone", "Green", [0.0, 2.8, 0.0], [4.4, 2.0, 4.4]);
    }
    fn text(&mut self, name: &str, text: &str, anchor: [f32; 2], offset: [f32; 2], font: f32) {
        let mut u = UiElement::new(UiKind::Text);
        (u.text, u.anchor, u.offset, u.font) = (text.into(), anchor, offset, font);
        self.add(name, [0.0; 3], vec![Comp::Ui(u)]);
    }
}
pub fn renderer(mesh: &str, mat: &str) -> Comp {
    Comp::Mesh(MeshRenderer { mesh: mesh.into(), material: mat.into(), tint: [1.0; 3], shadows: true })
}
pub fn script(name: &str) -> Comp {
    Comp::Script(ScriptRef { name: name.into(), enabled: true, vars: BTreeMap::new() })
}

fn prefab(name: &str, f: impl FnOnce(&mut Build)) -> Prefab {
    let mut b = Build { objs: vec![], next: 1 };
    f(&mut b);
    Prefab { name: name.into(), objects: b.objs }
}

pub fn create(name: &str, template: &str) -> Project {
    let mut b = Build { objs: vec![], next: 1 };
    let mut env = Env::default();
    let mut scripts: Vec<(&str, &str)> = vec![];
    match template {
        "Bean World" => {
            env.fog = 0.25;
            b.camera_light([0.0, 5.0, 12.0], [-18.0, 0.0, 0.0]);
            let t = Terrain { size: 90.0, height: 9.0, detail: 5.0, seed: 4, flat_center: 17.0, material: "Grass".into() };
            b.add("Terrain", [0.0; 3], vec![Comp::Terrain(t), Comp::Collider(Collider::new(Shape::Mesh))]);
            b.bean("Player", "Player", "Orange", [0.0, 1.2, 4.0], &["PlayerController", "Health"]);
            if let Some(Comp::Script(s)) = b.objs.iter_mut().find(|o| o.name == "Main Camera").and_then(|o| { o.comps.push(script("FollowCamera")); o.comps.last_mut() }) {
                s.vars.insert("distance".into(), Var::Num(9.0));
            }
            b.solid("Platform", "Cube", "Prototype", [-8.0, 1.0, -4.0], [6.0, 2.0, 6.0]);
            b.solid("Stairs", "Stairs", "Bricks", [-3.0, 1.0, -4.0], [3.0, 2.0, 4.0]).rot.y = 90.0;
            b.solid("Tower", "Cube", "Bricks", [-9.0, 3.25, -12.0], [5.0, 6.5, 5.0]);
            let k = |y: f32, t: f32| Key { t, pos: Vec3::new(-8.8, y, -8.2), rot: Vec3::ZERO, scale: Vec3::new(2.4, 0.3, 2.4) };
            let lift = b.solid("Lift", "Cube", "Metal", [-8.8, 2.0, -8.2], [2.4, 0.3, 2.4]);
            lift.comps.push(Comp::Animation(Animation { keys: vec![k(1.9, 0.0), k(1.9, 1.0), k(6.35, 4.0), k(6.35, 5.0)], ping_pong: true, ..Default::default() }));
            b.solid("Ramp", "Ramp", "Prototype", [8.0, 0.75, -5.0], [4.0, 1.5, 5.0]);
            b.solid("Ledge", "Cube", "Prototype", [8.0, 0.75, -10.0], [4.0, 1.5, 5.0]);
            for (x, y) in [(3.0, 0.5), (4.05, 0.5), (5.1, 0.5), (3.5, 1.55), (4.55, 1.55), (4.0, 2.6)] {
                b.crate_([x, y, 1.0], 1.0);
            }
            for p in [[0.0, 1.0, -3.0], [0.0, 1.0, -7.0], [-8.0, 2.9, -3.5], [-9.0, 7.4, -12.0], [8.0, 2.4, -10.0], [11.0, 1.0, 5.0], [-11.0, 1.0, 6.0], [4.0, 4.2, 1.0]] {
                b.coin(p);
            }
            b.bean("Enemy", "Enemy", "Red", [6.0, 1.2, -14.0], &["Enemy"]);
            b.bean("Enemy", "Enemy", "Red", [-13.0, 1.2, 3.0], &["Enemy"]);
            for p in [[13.0, 0.0, -2.0], [14.0, 0.0, 9.0], [-14.0, 0.0, 10.0], [-15.0, 0.0, -6.0], [3.0, 0.0, -15.0], [5.0, 0.0, 14.0], [-6.0, 0.0, 14.0]] {
                b.tree(p);
            }
            let mut fire = Particles::default();
            fire.speed = 2.0;
            b.add("Campfire", [7.0, 0.1, 7.0], vec![Comp::Particles(fire), Comp::Light(Light { color: [1.0, 0.55, 0.2], intensity: 4.0, range: 9.0, ..Light::new(LightKind::Point) })]);
            b.text("Score", "Coins: 0", [0.0, 0.0], [110.0, 30.0], 24.0);
            b.text("Message", "", [0.5, 0.25], [0.0, 0.0], 34.0);
            let mut u = UiElement::new(UiKind::Bar);
            (u.anchor, u.offset, u.back) = ([0.5, 0.0], [0.0, 26.0], [0.85, 0.22, 0.2]);
            b.add("Health", [0.0; 3], vec![Comp::Ui(u)]);
            scripts = vec![("PlayerController", PLAYER), ("FollowCamera", FOLLOW), ("Coin", COIN), ("Enemy", ENEMY), ("Health", HEALTH), ("DestroyAfter", TIMED)];
        }
        "Bean Shooter" => {
            env.fire = true;
            b.camera_light([0.0, 0.7, 0.0], [0.0; 3]);
            b.solid("Floor", "Cube", "Prototype", [0.0, -0.5, 0.0], [44.0, 1.0, 44.0]);
            for (x, z, w, d) in [(0.0, -22.0, 44.0, 1.0), (0.0, 22.0, 44.0, 1.0), (-22.0, 0.0, 1.0, 44.0), (22.0, 0.0, 1.0, 44.0)] {
                b.solid("Wall", "Cube", "Bricks", [x, 2.0, z], [w, 5.0, d]);
            }
            for (x, z, w, d) in [(-7.0, -2.0, 6.0, 1.0), (8.0, -5.0, 1.0, 7.0), (0.0, -11.0, 8.0, 1.0), (-13.0, -12.0, 1.0, 6.0), (13.0, 7.0, 6.0, 1.0)] {
                b.solid("Cover", "Cube", "Checker", [x, 1.0, z], [w, 2.0, d]);
            }
            let mut c = Collider::new(Shape::Capsule);
            c.friction = 0.0;
            let p = b.add("Player", [0.0, 1.1, 12.0], vec![Comp::Collider(c), Comp::Body(Rigidbody { freeze_rotation: true, ..Default::default() }), script("FirstPerson"), script("Health")]);
            p.tag = "Player".into();
            let id = p.id;
            let cam = b.objs.iter_mut().find(|o| o.name == "Main Camera").unwrap();
            cam.parent = Some(id);
            cam.comps.push(script("Gun"));
            let cam = cam.id;
            b.part(cam, "Gun", "Cube", "Dark", [0.32, -0.28, -0.7], [0.12, 0.16, 0.7]);
            b.part(cam, "Barrel", "Cylinder", "Metal", [0.32, -0.24, -1.1], [0.07, 0.15, 0.07]).rot.x = 90.0;
            for p in [[-6.0, 1.2, -6.0], [5.0, 1.2, -9.0], [0.0, 1.2, -16.0], [-16.0, 1.2, -10.0], [15.0, 1.2, -12.0], [12.0, 1.2, 0.0], [-14.0, 1.2, 4.0]] {
                b.bean("Enemy", "Enemy", "Red", p, &["Enemy"]);
            }
            for (x, y) in [(-1.0, 0.5), (0.1, 0.5), (-0.4, 1.55)] {
                b.crate_([x + 4.0, y, 3.0], 1.0);
            }
            b.text("Score", "Beans down: 0", [0.0, 0.0], [130.0, 30.0], 24.0);
            b.text("Crosshair", "+", [0.5, 0.5], [0.0, 0.0], 28.0);
            b.text("Message", "", [0.5, 0.3], [0.0, 0.0], 34.0);
            let mut u = UiElement::new(UiKind::Bar);
            (u.anchor, u.offset, u.back) = ([0.5, 0.0], [0.0, 26.0], [0.85, 0.22, 0.2]);
            b.add("Health", [0.0; 3], vec![Comp::Ui(u)]);
            scripts = vec![("FirstPerson", FPS), ("Gun", GUN), ("Enemy", ENEMY), ("Health", HEALTH), ("DestroyAfter", TIMED)];
        }
        "Coin Roller" => {
            b.camera_light([0.0, 6.0, 14.0], [-20.0, 0.0, 0.0]);
            b.objs[0].comps.push(script("FollowCamera"));
            b.solid("Start", "Cube", "Checker", [0.0, -0.5, 4.0], [10.0, 1.0, 10.0]);
            b.solid("Bridge", "Cube", "Wood", [0.0, -0.5, -5.0], [2.4, 1.0, 8.0]);
            b.solid("Island", "Cube", "Checker", [0.0, -0.5, -14.0], [12.0, 1.0, 10.0]);
            b.solid("Ramp", "Ramp", "Blue", [4.0, 1.0, -12.0], [3.0, 2.0, 5.0]);
            b.solid("High Road", "Cube", "Blue", [4.0, 1.5, -20.0], [3.0, 1.0, 11.0]);
            b.solid("Goal", "Cube", "Gold", [4.0, 1.5, -28.0], [6.0, 1.0, 5.0]);
            let k = |x: f32, t: f32| Key { t, pos: Vec3::new(x, 0.5, -14.0), rot: Vec3::ZERO, scale: Vec3::new(1.0, 1.0, 3.0) };
            b.solid("Pusher", "Cube", "Red", [-4.0, 0.5, -14.0], [1.0, 1.0, 3.0]).comps.push(Comp::Animation(Animation { keys: vec![k(-5.0, 0.0), k(1.0, 2.0)], ping_pong: true, ..Default::default() }));
            let mut c = Collider::new(Shape::Sphere);
            c.friction = 1.0;
            let p = b.add("Player", [0.0, 1.0, 6.0], vec![renderer("Sphere", "Orange"), Comp::Collider(c), Comp::Body(Rigidbody { drag: 0.4, angular_drag: 0.8, ..Default::default() }), script("Ball")]);
            p.tag = "Player".into();
            for p in [[-3.0, 0.7, 2.0], [3.0, 0.7, 2.0], [0.0, 0.7, -3.0], [0.0, 0.7, -7.0], [-4.0, 0.7, -17.0], [4.0, 2.8, -18.0], [4.0, 2.8, -22.0], [4.0, 2.8, -28.0]] {
                b.coin(p);
            }
            b.text("Score", "Coins: 0", [0.0, 0.0], [110.0, 30.0], 24.0);
            b.text("Message", "", [0.5, 0.25], [0.0, 0.0], 34.0);
            scripts = vec![("Ball", BALL), ("FollowCamera", FOLLOW), ("Coin", COIN), ("DestroyAfter", TIMED)];
        }
        "Physics Sandbox" => {
            env.fire = true;
            env.jump = false;
            b.camera_light([0.0, 3.5, 13.0], [-8.0, 0.0, 0.0]);
            b.objs[0].comps.push(script("Cannon"));
            b.solid("Ground", "Plane", "Prototype", [0.0; 3], [6.0, 1.0, 6.0]);
            for y in 0..6 {
                for x in 0..4 {
                    b.crate_([x as f32 * 1.02 - 1.5, y as f32 + 0.5, -4.0], 1.0);
                }
            }
            for i in 0..12 {
                b.solid("Domino", "Cube", if i % 2 == 0 { "Red" } else { "Blue" }, [-9.0, 1.0, 5.0 - i as f32 * 1.1], [1.0, 2.0, 0.25]).comps.push(Comp::Body(Rigidbody::default()));
            }
            b.solid("Ramp", "Ramp", "Bricks", [9.0, 1.5, -4.0], [4.0, 3.0, 7.0]);
            for (i, m) in ["Sphere", "Capsule", "Torus", "Cylinder"].iter().enumerate() {
                b.solid(m, m, ["Orange", "Green", "Gold", "Metal"][i], [7.8 + i as f32 * 0.8, 6.0 + i as f32 * 1.5, -6.0], [1.0; 3]).comps.push(Comp::Body(Rigidbody::default()));
            }
            b.text("Score", "Shots: 0", [0.0, 0.0], [110.0, 30.0], 24.0);
            b.text("Crosshair", "+", [0.5, 0.5], [0.0, 0.0], 28.0);
            scripts = vec![("Cannon", CANNON), ("DestroyAfter", TIMED)];
        }
        _ => b.camera_light([0.0, 2.0, 10.0], [-6.0, 0.0, 0.0]),
    }
    for (n, c) in [("PlayerController", PLAYER), ("FollowCamera", FOLLOW), ("Coin", COIN), ("DestroyAfter", TIMED)] {
        if !scripts.iter().any(|s| s.0 == n) {
            scripts.push((n, c));
        }
    }
    let burst = Particles { rate: 60.0, lifetime: 0.6, speed: 4.0, spread: 180.0, size: 0.3, color: [1.0, 0.9, 0.4], end_color: [1.0, 0.5, 0.1], ..Default::default() };
    let prefabs = vec![
        prefab("Bean", |b| { b.bean("Bean", "Untagged", "Blue", [0.0, 1.0, 0.0], &[]); }),
        prefab("Player Bean", |b| { b.bean("Player", "Player", "Orange", [0.0, 1.0, 0.0], &["PlayerController"]); }),
        prefab("Tree", |b| b.tree([0.0; 3])),
        prefab("Crate", |b| b.crate_([0.0, 0.5, 0.0], 1.0)),
        prefab("Coin", |b| b.coin([0.0, 1.0, 0.0])),
        prefab("Sparkle", |b| { b.add("Sparkle", [0.0; 3], vec![Comp::Particles(burst), script("DestroyAfter")]); }),
        prefab("Cannonball", |b| {
            let o = b.solid("Cannonball", "Sphere", "Dark", [0.0; 3], [0.7; 3]);
            o.comps.push(Comp::Body(Rigidbody { mass: 3.0, ..Default::default() }));
            let mut s = ScriptRef { name: "DestroyAfter".into(), enabled: true, vars: BTreeMap::new() };
            s.vars.insert("seconds".into(), Var::Num(8.0));
            o.comps.push(Comp::Script(s));
        }),
    ];
    Project {
        name: name.into(),
        template: template.into(),
        scenes: vec![Scene { name: "Main".into(), objects: b.objs, env }],
        materials: materials(),
        scripts: scripts.into_iter().map(|(n, c)| Script { name: n.into(), code: c.into() }).collect(),
        prefabs,
        next_id: b.next,
    }
}
