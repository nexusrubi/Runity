<p align="center"><img src="assets/logo.png" width="160" alt="Snake Engine logo"></p>

# Snake Engine

A touch-first 3D game engine and editor for phones, written in Rust. It runs on Android, iPhone and iPad, and on the desktop.

## What is in it

- **Hub**: create projects from templates, open, copy, rename and delete them.
- **Editor**: Hierarchy, Scene, Game, Code, Inspector, Project, Console and Animation panels. Always landscape.
- **Scene tools**: orbit, pan, pinch zoom, tap to select, move/rotate/scale handles, snapping, undo and redo.
- **Objects**: ten primitive meshes, terrain, lights, cameras, particles, UI and prefabs (including beans).
- **Components**: Mesh Renderer, Rigidbody, colliders, triggers, lights, Camera, Script, Particle System, Animation, Model Animation, Audio Source, UI, Terrain.
- **Importing**: models (GLB, glTF 2, VRM, FBX 7, OBJ, STL, PLY, DAE, 3MF) with their materials, pictures, skeletons and animations; pictures (PNG, JPG, WebP, GIF, BMP, TGA); sounds (MP3, WAV, OGG Vorbis, FLAC, M4A, AIFF, CAF); text; and zip files with any of these. A file that needs others, like OBJ with MTL, is picked together with them or as a zip. glTF files with Draco or Meshopt compression, and shape keys, are not supported.
- **Sound**: 2D and 3D sounds, volume, pitch and loops, from an Audio Source or a script.
- **Rendering**: metallic/smoothness materials, sun shadows, point and spot lights, sky, fog, procedural and imported textures, normal, metal and glow maps, see-through materials.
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
| `src/import/`, `src/assets.rs`, `src/files.rs` | file readers, loaded files, file pickers |
| `src/audio.rs` | sound decoding and mixing |
| `src/render.rs`, `src/mesh.rs` | OpenGL ES 3 / WebGL 2 renderer and meshes |
| `src/editor.rs`, `src/app.rs`, `src/style.rs` | editor, Hub, touch keyboard, theme |
| `src/templates.rs` | starter projects and scripts |

The Inter font in `assets/` is under the SIL Open Font License.

## Connect an AI

`cloudflare/` is a small server for Cloudflare Workers (the free plan is enough). It gives every app its own
private MCP link, so Claude, ChatGPT, Gemini and others can build in your projects.

- Deploy: import this repository in Workers & Pages with `cloudflare` as the root directory and `npx wrangler deploy` as the deploy command. The project name must match `name` in `cloudflare/wrangler.jsonc`.
- The app uses the address in `SERVER` in `src/link.rs`.
- Connect: open the app, tap Connect AI, then Create my link, and paste the link into your AI. Anyone with the link can change your projects.
- The server keeps a copy of the projects you open while the connection is on, so an AI can keep building while the app is closed. Copies are deleted after 90 days without use.
- After changing Rust code, run `cloudflare/build.sh` to refresh the built files in `cloudflare/src`. Test with `npm test` in `cloudflare/`.

## Website

`docs/` is the website, served by GitHub Pages at https://nexusrubi.github.io/Runity/ (Settings > Pages > Deploy from a branch > `/docs`).
To release a new Android version, copy the new APK to `docs/snake-engine.apk` and update the version in `docs/index.html`.
Always sign with the same key, or phones will refuse the update.
