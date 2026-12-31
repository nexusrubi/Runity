<p align="center"><img src="assets/logo.png" width="160" alt="Snake Engine logo"></p>

# Snake Engine

A touch-first 3D game engine and editor for phones, written in Rust. It runs as an Android app, in a browser (including iPhone and iPad), and on the desktop.

## What is in it

- **Hub**: create projects from templates, open, copy, rename and delete them.
- **Editor**: Hierarchy, Scene, Game, Code, Inspector, Project, Console and Animation panels. Always landscape.
- **Scene tools**: orbit, pan, pinch zoom, tap to select, move/rotate/scale handles, snapping, undo and redo.
- **Objects**: ten primitive meshes, terrain, lights, cameras, particles, UI and prefabs (including beans).
- **Components**: Mesh Renderer, Rigidbody, colliders, triggers, lights, Camera, Script, Particle System, Animation, UI, Terrain.
- **Rendering**: metallic/smoothness materials, sun shadows, point and spot lights, sky, fog, procedural textures.
- **Scripting**: [Rhai](https://rhai.rs), with syntax close to Rust. The calls are listed in the app under Help > Scripting Reference.
- **Play mode**: joystick, look, Jump and Fire controls. Changes made while playing are discarded on Stop.

```rust
let speed = 6.0; // shows up in the Inspector

fn update(dt) {
    let dir = move_dir();
    set_velocity(dir.x * this.speed, velocity().y, dir.z * this.speed);
    if jump() && grounded() { add_impulse(0, 6, 0); }
}
```

## Build

| Target | Command | Result |
| --- | --- | --- |
| Desktop | `cargo run --release` | a window |
| Browser | `web/build.sh` | `dist/`, serve it over HTTP |
| Android | `ANDROID_HOME=... android/build.sh` | `dist/snake-engine.apk` (arm64, Android 9+) |
| Tests | `cargo test` | |

Each script lists what it needs at the top.

## Code

| File | Purpose |
| --- | --- |
| `src/scene.rs` | projects, scenes, objects and components |
| `src/game.rs` | play mode: physics (Rapier), scripts, particles |
| `src/render.rs`, `src/mesh.rs` | OpenGL ES 3 / WebGL 2 renderer and meshes |
| `src/editor.rs`, `src/app.rs`, `src/style.rs` | editor, Hub, touch keyboard, theme |
| `src/templates.rs` | starter projects and scripts |

The Inter font in `assets/` is under the SIL Open Font License.
