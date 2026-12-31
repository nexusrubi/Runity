//! What an AI can do to a project. This part has no screen, so the Cloudflare server runs the same code.
use crate::comp;
use crate::mesh::PRIMITIVES;
use crate::scene::*;
use crate::{script, templates};
use glam::Vec3;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Ids made here start high, so they never clash with ids the app hands out at the same moment.
const FIRST_ID: Id = 1_000_000_000;
const MAX_OBJECTS: usize = 5000;
type Res<T> = Result<T, String>;

/// Runs one tool. The flag tells whether the project changed.
pub fn run(p: &mut Project, cur: usize, tool: &str, a: &Value) -> Res<(Value, bool)> {
    let s = match a["scene"].as_str() {
        Some(n) => p.scenes.iter().position(|s| s.name == n).ok_or_else(|| format!("There is no scene called {n}."))?,
        None => cur.min(p.scenes.len().saturating_sub(1)),
    };
    if p.scenes.is_empty() {
        return Err("This project has no scenes.".into());
    }
    let read = |v: Value| Ok((v, false));
    let done = |v: Value| Ok((v, true));
    match tool {
        "get_project" => read(overview(p, s)),
        "get_objects" => {
            let objs = &p.scenes[s].objects;
            if let Some(ids) = a["objects"].as_array().filter(|l| !l.is_empty()) {
                let l: Res<Vec<Value>> = ids.iter().map(|i| find(objs, i).map(|i| detail(&objs[i]))).collect();
                return read(json!(l?));
            }
            let q = a["search"].as_str().unwrap_or("").to_lowercase();
            let l: Vec<Value> = objs.iter().filter(|o| o.name.to_lowercase().contains(&q)).take(400).map(brief).collect();
            read(json!({ "scene": p.scenes[s].name, "total": objs.len(), "shown": l.len(), "objects": l }))
        }
        "add_objects" => {
            let l = a["objects"].as_array().filter(|l| !l.is_empty()).ok_or("Give a list called objects.")?;
            let mut next = p.scenes.iter().flat_map(|s| &s.objects).map(|o| o.id + 1).max().unwrap_or(0).max(FIRST_ID);
            let mut made = vec![];
            for v in l {
                add(p, s, v, None, &mut next, &mut made, 0)?;
            }
            done(json!({ "added": made }))
        }
        "update_objects" => {
            let l = a["objects"].as_array().filter(|l| !l.is_empty()).ok_or("Give a list called objects.")?;
            for v in l {
                let i = find(&p.scenes[s].objects, &v["id"])?;
                let mut o = p.scenes[s].objects[i].clone();
                known(v, &["id", "name", "tag", "active", "parent", "position", "rotation", "scale", "components"])?;
                fill(p, s, &mut o, v)?;
                p.scenes[s].objects[i] = o;
            }
            done(json!({ "updated": l.len() }))
        }
        "delete_objects" => {
            let objs = &p.scenes[s].objects;
            let mut gone = vec![];
            for v in a["objects"].as_array().ok_or("Give a list called objects.")? {
                gone.extend(subtree(objs, objs[find(objs, v)?].id));
            }
            p.scenes[s].objects.retain(|o| !gone.contains(&o.id));
            done(json!({ "deleted": gone.len() }))
        }
        "set_material" => {
            let n = name(&a["name"])?;
            let i = p.materials.iter().position(|m| m.name == n);
            let old = i.map_or_else(|| Material::new(&n, [0.8; 3], 0.0, 0.4, Texture::None), |i| p.materials[i].clone());
            let m: Material = patched(&old, a, "material")?;
            for t in [&m.image, &m.normal_map, &m.metal_map, &m.glow_map] {
                if !t.is_empty() && !t.starts_with("model:") {
                    file(p, t, FileKind::Image)?;
                }
            }
            let out = tidy(json!(m));
            match i {
                Some(i) => p.materials[i] = m,
                None => p.materials.push(m),
            }
            done(out)
        }
        "read_script" => {
            let n = a["name"].as_str().unwrap_or("");
            let x = p.scripts.iter().find(|x| x.name == n).ok_or_else(|| format!("There is no script called {n}. Scripts: {}", names(p.scripts.iter().map(|s| &s.name))))?;
            read(json!({ "name": x.name, "code": x.code }))
        }
        "write_script" => {
            let n = name(&a["name"])?.trim_end_matches(".rhai").to_string();
            let code = a["code"].as_str().ok_or("Give the whole script as code.")?;
            if code.len() > 200_000 {
                return Err("That script is too long.".into());
            }
            script::check(code).map_err(|(l, e)| format!("Not saved. Line {l}: {e}"))?;
            match p.scripts.iter_mut().find(|x| x.name == n) {
                Some(x) => x.code = code.into(),
                None => p.scripts.push(Script { name: n.clone(), code: code.into() }),
            }
            done(json!({ "saved": n, "fields": script::fields(code).into_iter().map(|f| f.0).collect::<Vec<_>>(), "used_by": p.scenes[s].objects.iter().filter(|o| o.comps.iter().any(|c| matches!(c, Comp::Script(x) if x.name == n))).map(|o| &o.name).collect::<Vec<_>>() }))
        }
        "scripting_guide" => read(guide(p)),
        "set_environment" => {
            p.scenes[s].env = patched(&p.scenes[s].env, a, "environment")?;
            done(tidy(json!(p.scenes[s].env)))
        }
        "manage_scene" => {
            let n = name(&a["name"])?;
            let at = p.scenes.iter().position(|s| s.name == n);
            match (a["action"].as_str().unwrap_or(""), at) {
                ("add", None) if p.scenes.len() < 50 => {
                    let x = templates::create("", "3D Core").scenes.remove(0);
                    p.scenes.push(Scene { name: n.clone(), ..x });
                }
                ("add", None) => return Err("This project has too many scenes.".into()),
                ("add", Some(_)) => return Err(format!("There is already a scene called {n}.")),
                ("rename", Some(i)) => {
                    let to = name(&a["new_name"])?;
                    if p.scenes.iter().any(|s| s.name == to) {
                        return Err(format!("There is already a scene called {to}."));
                    }
                    p.scenes[i].name = to;
                }
                ("delete", Some(i)) if p.scenes.len() > 1 => {
                    p.scenes.remove(i);
                }
                ("delete", Some(_)) => return Err("A project needs at least one scene.".into()),
                (_, None) => return Err(format!("There is no scene called {n}.")),
                _ => return Err("The action must be add, rename or delete.".into()),
            }
            done(json!({ "scenes": p.scenes.iter().map(|s| &s.name).collect::<Vec<_>>() }))
        }
        "save_prefab" => {
            let n = name(&a["name"])?;
            let objs = &p.scenes[s].objects;
            let root = objs[find(objs, &a["object"])?].id;
            let mut l: Vec<Object> = subtree(objs, root).iter().filter_map(|i| objs.iter().find(|o| o.id == *i).cloned()).collect();
            l[0].parent = None;
            let x = Prefab { name: n.clone(), objects: l };
            match p.prefabs.iter_mut().find(|q| q.name == n) {
                Some(q) => *q = x,
                None => p.prefabs.push(x),
            }
            done(json!({ "saved": n }))
        }
        _ => Err(format!("Unknown tool {tool}.")),
    }
}

fn names<'a>(l: impl Iterator<Item = &'a String>) -> String {
    l.map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
}
fn name(v: &Value) -> Res<String> {
    let n = v.as_str().unwrap_or("").trim();
    if n.is_empty() || n.chars().count() > 60 { Err("Give a name of 1 to 60 characters.".into()) } else { Ok(n.into()) }
}
fn known(v: &Value, keys: &[&str]) -> Res<()> {
    let m = v.as_object().ok_or("Every item in objects must be an object with fields.")?;
    match m.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("Unknown field {k}. Use: {}", keys.join(", "))),
        None => Ok(()),
    }
}
/// Finds an object by id or by its exact name.
fn find(objs: &[Object], v: &Value) -> Res<usize> {
    let hit = match (v.as_u64(), v.as_str()) {
        (Some(i), _) => objs.iter().position(|o| o.id == i),
        (_, Some(n)) => objs.iter().position(|o| o.name == n).or_else(|| n.parse().ok().and_then(|i: Id| objs.iter().position(|o| o.id == i))),
        _ => None,
    };
    hit.ok_or_else(|| format!("There is no object {v} in this scene. Call get_objects to see ids and names."))
}
/// Rounds numbers so that answers stay short.
fn tidy(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => json!((n.as_f64().unwrap_or(0.0) * 1000.0).round() / 1000.0),
        Value::Array(a) => a.into_iter().map(tidy).collect(),
        Value::Object(m) => m.into_iter().map(|(k, v)| (k, tidy(v))).collect::<Map<_, _>>().into(),
        v => v,
    }
}
fn kind(c: &Comp) -> &'static str {
    match c {
        Comp::Mesh(_) => "Mesh",
        Comp::Body(_) => "Body",
        Comp::Collider(_) => "Collider",
        Comp::Light(_) => "Light",
        Comp::Camera(_) => "Camera",
        Comp::Script(_) => "Script",
        Comp::Particles(_) => "Particles",
        Comp::Animation(_) => "Animation",
        Comp::Ui(_) => "Ui",
        Comp::Terrain(_) => "Terrain",
        Comp::Audio(_) => "Audio",
        Comp::Motion(_) => "Motion",
    }
}
const KINDS: [&str; 12] = ["Mesh", "Body", "Collider", "Light", "Camera", "Script", "Particles", "Animation", "Ui", "Terrain", "Audio", "Motion"];

fn brief(o: &Object) -> Value {
    let c: Vec<String> = o.comps.iter().map(|c| if let Comp::Script(s) = c { format!("Script:{}", s.name) } else { kind(c).into() }).collect();
    let mut v = json!({ "id": o.id, "name": o.name, "position": o.pos, "components": c });
    if let Some(p) = o.parent {
        v["parent"] = json!(p);
    }
    if o.tag != "Untagged" {
        v["tag"] = json!(o.tag);
    }
    tidy(v)
}
fn detail(o: &Object) -> Value {
    let mut c = Map::new();
    for x in &o.comps {
        let v = json!(x)[kind(x)].take();
        if let Comp::Script(_) = x {
            if let Some(l) = c.entry("Script").or_insert(json!([])).as_array_mut() {
                l.push(v);
            }
        } else {
            c.insert(kind(x).into(), v);
        }
    }
    tidy(json!({ "id": o.id, "name": o.name, "tag": o.tag, "active": o.active, "parent": o.parent, "position": o.pos, "rotation": o.rot, "scale": o.scale, "components": c }))
}
fn overview(p: &Project, s: usize) -> Value {
    json!({
        "project": p.name,
        "scene": p.scenes[s].name,
        "scenes": p.scenes.iter().map(|s| json!({ "name": s.name, "objects": s.objects.len() })).collect::<Vec<_>>(),
        "environment": tidy(json!(p.scenes[s].env)),
        "materials": p.materials.iter().map(|m| &m.name).collect::<Vec<_>>(),
        "scripts": p.scripts.iter().map(|m| &m.name).collect::<Vec<_>>(),
        "prefabs": p.prefabs.iter().map(|m| &m.name).collect::<Vec<_>>(),
        "files": p.files,
        "shapes": PRIMITIVES,
        "textures": Texture::ALL.iter().map(|t| format!("{t:?}")).collect::<Vec<_>>(),
        "units": "metres and degrees; Y is up, -Z is forward, the ground is usually at y = 0",
    })
}
/// The defaults of a component, as a starting point for changes.
fn blank(k: &str, v: &Value) -> Option<Comp> {
    Some(match k {
        "Mesh" => templates::renderer("Cube", "Default"),
        "Body" => Comp::Body(Default::default()),
        "Collider" => Comp::Collider(Collider::new(Shape::Box)),
        "Light" => Comp::Light(Light::new(serde_json::from_value(v["kind"].clone()).unwrap_or(LightKind::Point))),
        "Camera" => Comp::Camera(Default::default()),
        "Particles" => Comp::Particles(Default::default()),
        "Animation" => Comp::Animation(Default::default()),
        "Ui" => Comp::Ui(UiElement::new(serde_json::from_value(v["kind"].clone()).unwrap_or(UiKind::Text))),
        "Terrain" => Comp::Terrain(Default::default()),
        "Audio" => Comp::Audio(Default::default()),
        "Motion" => Comp::Motion(Default::default()),
        _ => return None,
    })
}
pub fn guide(p: &Project) -> Value {
    let calls: BTreeMap<&str, Vec<String>> = script::API.iter().map(|(g, l)| (*g, l.iter().map(|(c, d)| if d.is_empty() { c.to_string() } else { format!("{c}  // {d}") }).collect())).collect();
    let parts: Map<String, Value> = KINDS.iter().filter_map(|k| Some((k.to_string(), tidy(json!(blank(k, &Value::Null)?)[*k].take())))).collect();
    json!({
        "language": "Rhai. Rust-like: let x = 1.0; if a { } else { }; for i in 0..5 { }; fn f(a) { }. Strings use double quotes; `text ${value}` inserts values. There are no types to write.",
        "rules": [
            "A line `let speed = 6.0;` at the top of a script is a public field: read it as this.speed, and set it per object with vars.",
            "Keep values between frames in this, for example this.timer = 0.0 in start().",
            "Functions called with this.x inside must be called as this.helper() style only if they use this; events get this automatically.",
            "Use instantiate(\"Prefab\", position) to make objects while playing. spawn is a reserved word."
        ],
        "calls": calls,
        "component_defaults": parts,
        "script_component": { "name": "PlayerController", "enabled": true, "vars": { "speed": 8.0 } },
        "animation_keys": "keys is a list of { t, pos, rot, scale } sorted by t in seconds, relative to the parent",
        "example": p.scripts.first().map(|s| &s.code),
    })
}

/// Changes only the given fields of a value and checks the outcome.
fn patched<T: serde::Serialize + serde::de::DeserializeOwned>(old: &T, v: &Value, what: &str) -> Res<T> {
    let mut b = json!(old);
    let m = b.as_object_mut().ok_or("internal")?;
    for (k, x) in v.as_object().ok_or_else(|| format!("{what} must be an object with fields."))? {
        if k == "scene" {
            continue;
        }
        if !m.contains_key(k) {
            return Err(format!("{what} has no field {k}. Fields: {}", names(m.keys())));
        }
        m.insert(k.clone(), x.clone());
    }
    serde_json::from_value(b).map_err(|e| format!("{what}: {e}"))
}
/// Checks that an imported file exists. Only the user can import files, in the app.
fn file(p: &Project, name: &str, kind: FileKind) -> Res<()> {
    if p.files.iter().any(|f| f.name == name && f.kind == kind) {
        return Ok(());
    }
    let have = names(p.files.iter().filter(|f| f.kind == kind).map(|f| &f.name));
    Err(format!("There is no imported {kind:?} file called {name}. The user can add files with Import in the app. Files of this kind: {}", if have.is_empty() { "none" } else { &have }))
}
fn vec3(v: &Value, k: &str, to: &mut Vec3) -> Res<()> {
    let Some(v) = v.get(k) else { return Ok(()) };
    let n: Option<Vec<f32>> = v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect());
    match (n.as_deref(), v.as_f64()) {
        (Some([x, y, z]), _) if [x, y, z].iter().all(|c| c.abs() < 1e6) => *to = Vec3::new(*x, *y, *z),
        (_, Some(s)) if k == "scale" => *to = Vec3::splat(s as f32),
        _ => return Err(format!("{k} must be three numbers, like [0, 1, 0].")),
    }
    Ok(())
}
fn fill(p: &Project, s: usize, o: &mut Object, v: &Value) -> Res<()> {
    let objs = &p.scenes[s].objects;
    if v.get("name").is_some() {
        o.name = name(&v["name"])?;
    }
    if let Some(t) = v["tag"].as_str() {
        o.tag = t.into();
    }
    if let Some(b) = v["active"].as_bool() {
        o.active = b;
    }
    if let Some(x) = v.get("parent") {
        o.parent = if x.is_null() { None } else { Some(objs[find(objs, x)?].id) };
        if o.parent.is_some_and(|q| subtree(objs, o.id).contains(&q)) {
            return Err(format!("{} cannot be inside itself.", o.name));
        }
    }
    vec3(v, "position", &mut o.pos)?;
    vec3(v, "rotation", &mut o.rot)?;
    vec3(v, "scale", &mut o.scale)?;
    let Some(cs) = v.get("components") else { return Ok(()) };
    for (k, x) in cs.as_object().ok_or("components must be an object like { \"Mesh\": { \"mesh\": \"Cube\" } }.")? {
        let k = match k.to_lowercase().as_str() {
            "rigidbody" => "Body",
            "meshrenderer" | "mesh renderer" => "Mesh",
            "scripts" => "Script",
            l => KINDS.iter().find(|k| k.to_lowercase() == l).copied().ok_or_else(|| format!("Unknown component {k}. Use: {}", KINDS.join(", ")))?,
        };
        if k == "Script" {
            // Scripts are given as the whole list.
            let one = [x.clone()];
            let l = if x.is_null() { &[][..] } else { x.as_array().map_or(&one[..], |a| a) };
            o.comps.retain(|c| !matches!(c, Comp::Script(_)));
            for x in l {
                let r = ScriptRef { name: x.as_str().unwrap_or("").into(), enabled: true, vars: BTreeMap::new() };
                let r = if x.is_string() { r } else { patched(&r, x, "Script")? };
                if !p.scripts.iter().any(|s| s.name == r.name) {
                    return Err(format!("There is no script called {:?}. Make it with write_script first. Scripts: {}", r.name, names(p.scripts.iter().map(|s| &s.name))));
                }
                o.comps.push(Comp::Script(r));
            }
            continue;
        }
        let at = o.comps.iter().position(|c| kind(c) == k);
        if x.is_null() || *x == json!(false) {
            at.map(|i| o.comps.remove(i));
            continue;
        }
        let empty = json!({});
        let x = if *x == json!(true) { &empty } else { x };
        let old = at.map(|i| o.comps[i].clone()).or_else(|| blank(k, x)).ok_or("internal")?;
        let c = match old {
            Comp::Mesh(c) => Comp::Mesh(patched(&c, x, k)?),
            Comp::Body(c) => Comp::Body(patched(&c, x, k)?),
            Comp::Collider(c) => Comp::Collider(patched(&c, x, k)?),
            Comp::Light(c) => Comp::Light(patched(&c, x, k)?),
            Comp::Camera(c) => Comp::Camera(patched(&c, x, k)?),
            Comp::Particles(c) => Comp::Particles(patched(&c, x, k)?),
            Comp::Animation(c) => Comp::Animation(patched(&c, x, k)?),
            Comp::Ui(c) => Comp::Ui(patched(&c, x, k)?),
            Comp::Terrain(c) => Comp::Terrain(patched(&c, x, k)?),
            Comp::Audio(c) => Comp::Audio(patched(&c, x, k)?),
            Comp::Motion(c) => Comp::Motion(patched(&c, x, k)?),
            c => c,
        };
        match at {
            Some(i) => o.comps[i] = c,
            None => o.comps.push(c),
        }
    }
    if let Some(m) = comp!(o, Mesh) {
        match m.mesh.strip_prefix("model:") {
            Some(f) => file(p, f, FileKind::Model)?,
            None if PRIMITIVES.contains(&m.mesh.as_str()) => {}
            None => return Err(format!("There is no shape called {}. Shapes: {}. Imported models are written model:File.glb", m.mesh, PRIMITIVES.join(", "))),
        }
        // A model without a material uses the ones that came with it.
        if !(m.material.is_empty() && m.mesh.starts_with("model:")) && p.material(&m.material).is_none() {
            return Err(format!("There is no material called {}. Make it with set_material first. Materials: {}", m.material, names(p.materials.iter().map(|m| &m.name))));
        }
    }
    if let Some(a) = comp!(o, Audio).filter(|a| !a.sound.is_empty()) {
        file(p, &a.sound, FileKind::Sound)?;
    }
    if let Some(t) = comp!(o, Terrain)
        && !(t.size > 0.0 && t.size <= 2000.0)
    {
        return Err("The terrain size must be from 1 to 2000.".into());
    }
    Ok(())
}
fn add(p: &mut Project, s: usize, v: &Value, parent: Option<Id>, next: &mut Id, made: &mut Vec<Value>, depth: usize) -> Res<()> {
    known(v, &["name", "prefab", "shape", "material", "solid", "physics", "tag", "active", "parent", "position", "rotation", "scale", "components", "children"])?;
    if depth > 12 {
        return Err("Children are nested too deeply.".into());
    }
    let mut l = match v["prefab"].as_str() {
        Some(n) => {
            let f = p.prefabs.iter().find(|x| x.name == n).ok_or_else(|| format!("There is no prefab called {n}. Prefabs: {}", names(p.prefabs.iter().map(|x| &x.name))))?;
            instantiate(&f.objects, next)
        }
        None => {
            *next += 1;
            vec![Object::new(*next - 1, "Object")]
        }
    };
    if p.scenes[s].objects.len() + l.len() > MAX_OBJECTS {
        return Err(format!("A scene can hold {MAX_OBJECTS} objects."));
    }
    let o = l.first_mut().ok_or("That prefab is empty.")?;
    o.parent = parent;
    if let Some(m) = v["shape"].as_str() {
        o.name = m.into();
        o.comps.push(templates::renderer(m, v["material"].as_str().unwrap_or(if m.starts_with("model:") { "" } else { "Default" })));
        if v["solid"].as_bool().unwrap_or(true) {
            o.comps.push(Comp::Collider(Collider::new(Shape::for_mesh(m))));
        }
    } else if let (Some(m), Some(r)) = (v["material"].as_str(), comp!(mut o, Mesh)) {
        r.material = m.into();
    }
    if v["physics"].as_bool() == Some(true) && comp!(o, Body).is_none() {
        o.comps.push(Comp::Body(Default::default()));
    }
    // Runs the checks on shapes and materials too.
    let mut v2 = v.clone();
    if v2.get("components").is_none() {
        v2["components"] = json!({});
    }
    fill(p, s, o, &v2)?;
    let (id, n) = (o.id, o.name.clone());
    p.scenes[s].objects.extend(l);
    made.push(json!({ "id": id, "name": n }));
    for c in v["children"].as_array().into_iter().flatten() {
        add(p, s, c, Some(id), next, made, depth + 1)?;
    }
    Ok(())
}

/// Joins two lists that both grew out of `base`. Where both sides changed the same thing, `theirs` wins.
fn join<T: Clone + PartialEq, K: PartialEq>(base: &[T], mine: &[T], theirs: &[T], key: impl Fn(&T) -> K) -> Vec<T> {
    let get = |l: &[T], k: &K| l.iter().find(|x| key(x) == *k).cloned();
    let mut out: Vec<T> = theirs
        .iter()
        .filter_map(|t| {
            let k = key(t);
            match (get(base, &k), get(mine, &k)) {
                (Some(b), None) if b == *t => None,
                (Some(b), Some(m)) if b == *t => Some(m),
                _ => Some(t.clone()),
            }
        })
        .collect();
    out.extend(mine.iter().filter(|m| {
        let k = key(m);
        get(theirs, &k).is_none() && get(base, &k).is_none_or(|b| b != **m)
    }).cloned());
    out
}
/// Combines changes made on this device with changes made by an AI.
pub fn merge(base: &Project, mine: &Project, theirs: &Project) -> Project {
    let mut p = theirs.clone();
    if theirs.name == base.name {
        p.name = mine.name.clone();
    }
    p.scenes = join(&base.scenes, &mine.scenes, &theirs.scenes, |s| s.name.clone());
    for s in &mut p.scenes {
        let at = |q: &Project| q.scenes.iter().find(|x| x.name == s.name).cloned();
        if let (Some(b), Some(m), Some(t)) = (at(base), at(mine), at(theirs)) {
            s.objects = join(&b.objects, &m.objects, &t.objects, |o| o.id);
            s.env = if t.env == b.env { m.env } else { t.env };
        }
        let ids: std::collections::HashSet<Id> = s.objects.iter().map(|o| o.id).collect();
        s.objects.iter_mut().for_each(|o| o.parent = o.parent.filter(|p| ids.contains(p)));
    }
    p.materials = join(&base.materials, &mine.materials, &theirs.materials, |x| x.name.clone());
    p.scripts = join(&base.scripts, &mine.scripts, &theirs.scripts, |x| x.name.clone());
    p.prefabs = join(&base.prefabs, &mine.prefabs, &theirs.prefabs, |x| x.name.clone());
    p.files = join(&base.files, &mine.files, &theirs.files, |x| x.name.clone());
    p.next_id = mine.next_id.max(theirs.next_id);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(p: &mut Project, t: &str, a: Value) -> Res<Value> {
        run(p, 0, t, &a).map(|r| r.0)
    }

    #[test]
    fn an_ai_can_build_a_scene() {
        let mut p = templates::create("T", "3D Core");
        go(&mut p, "set_material", json!({ "name": "Lava", "color": [1, 0.2, 0], "emission": 2 })).unwrap();
        go(&mut p, "write_script", json!({ "name": "Spin", "code": "let speed = 90.0;\nfn update(dt) { rotate(0, this.speed * dt, 0); }" })).unwrap();
        let r = go(&mut p, "add_objects", json!({ "objects": [
            { "name": "Tower", "shape": "Cylinder", "material": "Lava", "position": [2, 1, 0], "scale": 2, "children": [{ "name": "Roof", "shape": "Cone", "position": [0, 1, 0] }], "components": { "Script": [{ "name": "Spin", "vars": { "speed": 10.0 } }] } },
            { "prefab": "Bean", "name": "Bob", "position": [0, 1, 3] },
            { "name": "Sun", "components": { "Light": { "kind": "Point", "range": 5 } } }] })).unwrap();
        assert_eq!(r["added"].as_array().unwrap().len(), 4);
        let o = go(&mut p, "get_objects", json!({ "objects": ["Tower"] })).unwrap();
        assert_eq!((o[0]["scale"][1].as_f64(), o[0]["components"]["Script"][0]["vars"]["speed"].as_f64()), (Some(2.0), Some(10.0)));
        go(&mut p, "update_objects", json!({ "objects": [{ "id": "Roof", "components": { "Mesh": { "tint": [0, 1, 0] }, "Collider": null } }] })).unwrap();
        let roof = p.scenes[0].objects.iter().find(|o| o.name == "Roof").unwrap();
        assert!(comp!(roof, Collider).is_none() && comp!(roof, Mesh).unwrap().mesh == "Cone");
        go(&mut p, "delete_objects", json!({ "objects": ["Tower"] })).unwrap();
        assert!(!p.scenes[0].objects.iter().any(|o| o.name == "Roof"));
        // What it made still runs, and still saves.
        let q: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(q == p);
    }

    #[test]
    fn imported_files_can_be_used() {
        let mut p = templates::create("t", "3D Core");
        let car = json!({ "objects": [{ "shape": "model:Car.glb", "components": { "Audio": { "sound": "Horn.mp3" }, "Motion": { "clip": "Drive" } } }] });
        assert!(go(&mut p, "add_objects", car.clone()).unwrap_err().contains("Car.glb"));
        for (n, kind) in [("Car.glb", FileKind::Model), ("Horn.mp3", FileKind::Sound), ("Rust.png", FileKind::Image)] {
            p.files.push(FileRef { name: n.into(), kind, note: String::new() });
        }
        go(&mut p, "add_objects", car).unwrap();
        let o = p.scenes[0].objects.last().unwrap();
        assert!(comp!(o, Mesh).unwrap().material.is_empty() && comp!(o, Motion).unwrap().clip == "Drive");
        go(&mut p, "set_material", json!({ "name": "Rusty", "image": "Rust.png" })).unwrap();
        assert!(go(&mut p, "set_material", json!({ "name": "Rusty", "image": "Car.glb" })).is_err());
        assert_eq!(go(&mut p, "get_project", json!({})).unwrap()["files"][0]["name"], "Car.glb");
    }

    #[test]
    fn mistakes_are_explained() {
        let mut p = templates::create("T", "3D Core");
        for (t, a, want) in [
            ("add_objects", json!({ "objects": [{ "shape": "Blob" }] }), "Shapes:"),
            ("add_objects", json!({ "objects": [{ "shape": "Cube", "material": "Nope" }] }), "set_material"),
            ("add_objects", json!({ "objects": [{ "colour": 1 }] }), "Unknown field colour"),
            ("add_objects", json!({ "objects": [{ "components": { "Light": { "kind": "Laser" } } }] }), "Laser"),
            ("add_objects", json!({ "objects": [{ "position": "up" }] }), "three numbers"),
            ("update_objects", json!({ "objects": [{ "id": 99 }] }), "get_objects"),
            ("write_script", json!({ "name": "A", "code": "fn update(dt) {\n let = 3;\n}" }), "Line 2"),
            ("get_objects", json!({ "scene": "Nowhere" }), "Nowhere"),
        ] {
            let e = go(&mut p, t, a).unwrap_err();
            assert!(e.contains(want), "{e}");
        }
    }

    #[test]
    fn both_sides_keep_their_changes() {
        let base = templates::create("T", "Bean World");
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        let id = base.scenes[0].objects[3].id;
        mine.scenes[0].objects[3].pos.x = 42.0;
        let gone = mine.scenes[0].objects.pop().unwrap().id;
        go(&mut theirs, "add_objects", json!({ "objects": [{ "name": "New", "shape": "Cube" }] })).unwrap();
        theirs.scripts[0].code.push_str("// hi");
        let m = merge(&base, &mine, &theirs);
        let o = &m.scenes[0].objects;
        assert!(o.iter().any(|o| o.name == "New") && !o.iter().any(|o| o.id == gone) && o.iter().find(|o| o.id == id).unwrap().pos.x == 42.0);
        assert!(m.scripts[0].code.ends_with("// hi"));
        assert!(merge(&base, &base, &theirs) == theirs && merge(&base, &mine, &base).scenes[0].objects.len() == mine.scenes[0].objects.len());
    }
}
