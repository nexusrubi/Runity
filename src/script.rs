//! What scripts can call, and quick checks of their text.
use crate::scene::Var;
use rhai::Engine;

/// Name, arguments and description of every scripting call, shown in the in-app reference.
pub const API: &[(&str, &[(&str, &str)])] = &[
    ("Events", &[("fn start()", "runs once when Play begins"), ("fn update(dt)", "runs every frame"), ("fn on_collision(other)", "touched a solid object"), ("fn on_trigger(other)", "entered a trigger"), ("fn on_click()", "UI button was tapped")]),
    ("Transform", &[("position()", "world position"), ("set_position(v)", ""), ("translate(x, y, z)", "move in world space"), ("rotation()", "degrees"), ("set_rotation(x, y, z)", ""), ("rotate(x, y, z)", "add degrees"), ("scale()", ""), ("set_scale(x, y, z)", ""), ("forward()", "facing direction"), ("right()", ""), ("look_at(v)", "")]),
    ("Physics", &[("velocity()", ""), ("set_velocity(x, y, z)", ""), ("add_force(x, y, z)", "push continuously"), ("add_impulse(x, y, z)", "one kick"), ("add_torque(x, y, z)", "spin"), ("grounded()", "standing on something?"), ("raycast(from, dir, distance)", "id of what was hit, or 0")]),
    ("Input", &[("axis_x()", "joystick or A/D"), ("axis_y()", "joystick or W/S"), ("move_dir()", "joystick, relative to the camera"), ("look_x()", "drag"), ("look_y()", "drag"), ("jump()", "Jump pressed this frame"), ("fire()", "Fire pressed this frame"), ("jump_held()", ""), ("fire_held()", "")]),
    ("Objects", &[("find(\"Name\")", "id, or 0"), ("find_tag(\"Tag\")", "list of ids"), ("me()", "own id"), ("name_of(id)", ""), ("tag_of(id)", ""), ("position_of(id)", ""), ("set_position_of(id, v)", ""), ("child(\"Name\")", "id of a part of this object"), ("set_rotation_of(id, x, y, z)", ""), ("push(id, x, y, z)", "impulse on another object"), ("instantiate(\"Prefab\", v)", "new object, returns id"), ("destroy()", "remove this object"), ("destroy_obj(id)", ""), ("set_active(id, true)", ""), ("send(id, \"function\")", "call a function on its script")]),
    ("Look and UI", &[("set_color(r, g, b)", "0 to 1"), ("set_text(\"Object\", text)", "change a UI text"), ("set_value(\"Object\", 0.5)", "fill a UI bar")]),
    ("Sound", &[("play_sound(\"Name\")", "play a sound file once"), ("play_sound(\"Name\", 0.5)", "with a volume"), ("play_sound_at(\"Name\", v)", "heard from a place in the world"), ("start_sound()", "play this object's Audio Source"), ("stop_sound()", ""), ("sound_playing()", ""), ("set_volume(v)", "of this object's Audio Source"), ("set_pitch(p)", "1 is normal")]),
    ("Models", &[("play_animation(\"Clip\")", "animation inside this object's model"), ("play_animation_of(id, \"Clip\")", "on another object")]),
    ("Game", &[("get_global(\"key\")", "0 if not set"), ("set_global(\"key\", value)", "shared by all scripts"), ("load_scene(\"Name\")", ""), ("time()", "seconds since Play"), ("print(value)", "write to the Console")]),
    ("Math", &[("vec3(x, y, z)", "has .x .y .z, + - *"), ("length(v)", ""), ("normalize(v)", ""), ("distance(a, b)", ""), ("direction(pitch, yaw)", "unit vector from degrees"), ("lerp(a, b, t)", ""), ("clamp(v, min, max)", ""), ("random(min, max)", "")]),
];

/// Top level `let name = value;` lines become public fields in the Inspector.
pub fn fields(code: &str) -> Vec<(String, Var)> {
    code.lines()
        .filter_map(|l| {
            let (k, v) = l.strip_prefix("let ")?.split_once('=')?;
            let v = v.split("//").next()?.trim().trim_end_matches(';').trim();
            let v = match v {
                "true" => Var::Bool(true),
                "false" => Var::Bool(false),
                _ if v.starts_with('"') => Var::Text(v.trim_matches('"').into()),
                _ => Var::Num(v.parse().ok()?),
            };
            Some((k.trim().to_string(), v))
        })
        .collect()
}

/// Checks a script for syntax errors.
pub fn check(code: &str) -> Result<(), (usize, String)> {
    Engine::new().compile(code).map(|_| ()).map_err(|e| (e.position().line().unwrap_or(0), e.err_type().to_string()))
}
