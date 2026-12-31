// What an AI sees. The work itself is done in ../core (Rust) or by the open app.
const v3 = (d) => ({ type: 'array', items: { type: 'number' }, minItems: 3, maxItems: 3, description: d });
const str = (d, e) => ({ type: 'string', description: d, ...(e && { enum: e }) });
const scene = str('Scene name. Leave out for the scene that is open.');
const ref = { type: ['integer', 'string'], description: 'Object id, or its exact name' };
const comps = {
  type: 'object',
  description: 'Components by kind: Mesh, Body, Collider, Light, Camera, Script, Particles, Animation, Ui, Terrain, Audio, Motion. Give only the fields to change; null removes one. Examples: {"Light":{"kind":"Point","color":[1,0.5,0.2],"intensity":4,"range":12}}, {"Collider":{"shape":"Box","trigger":true}}, {"Script":[{"name":"Coin","vars":{"speed":90}}]}, {"Ui":{"kind":"Text","text":"Hi","anchor":[0.5,0.1]}}. Audio plays an imported sound: {"Audio":{"sound":"Horn.mp3","looped":true,"in_world":true}}. Motion plays an animation inside an imported model: {"Motion":{"clip":"Run"}}. scripting_guide lists every field.',
};
const place = {
  name: str('Name in the Hierarchy'), tag: str('For example Player, Enemy or Coin'), active: { type: 'boolean' },
  parent: { type: ['integer', 'string', 'null'], description: 'Id or name of the object this one belongs to' },
  position: v3('Metres, relative to the parent. Y is up.'), rotation: v3('Degrees around X, Y and Z'), scale: { type: ['array', 'number'], items: { type: 'number' }, description: 'Three numbers, or one for all axes' },
  components: comps,
};
const tool = (name, title, description, properties = {}, required = [], hints = {}) => ({
  name, title, description, inputSchema: { type: 'object', properties, required, additionalProperties: false },
  annotations: { title, readOnlyHint: false, destructiveHint: false, idempotentHint: false, openWorldHint: false, ...hints },
});
const READ = { readOnlyHint: true, idempotentHint: true };
export const TEMPLATES = ['3D Core', 'Bean World', 'Bean Shooter', 'Coin Roller', 'Physics Sandbox'];

export const TOOLS = [
  tool('list_projects', 'List projects', 'Lists the projects this link can reach, and which one is current.', {}, [], READ),
  tool('open_project', 'Open project', 'Makes another project the current one, by its id from list_projects.', { id: str('Project id') }, ['id']),
  tool('new_project', 'New project', 'Makes a new project from a template and makes it the current one.', { name: str('Project name'), template: str('What to start from', TEMPLATES) }, ['name', 'template']),
  tool('get_project', 'Look at the project', 'Start here. Shows scenes, environment, materials, scripts, prefabs, imported files and available shapes.', { scene }, [], READ),
  tool('get_objects', 'Look at objects', 'Lists the objects in a scene, or every detail of the ones you name.', { objects: { type: 'array', items: ref, description: 'Ids or names to show in full' }, search: str('Only names containing this'), scene }, [], READ),
  tool('add_objects', 'Add objects', 'Adds objects to a scene. Build in several parts and group them with children. Shapes are 1 metre in each direction before scaling, except: Capsule and Cylinder are 2 metres tall, Plane is 10 x 10 metres and flat, Dome is 0.5 tall and stands on its origin, Torus lies flat and is 0.28 thick. Other origins are in the middle, so a Cube resting on the ground is at y = half its height, and a Cylinder with scale y 3 is 6 metres tall and rests at y = 3. Position and scale of children are multiplied by the scale of their parent, so put parts of different sizes under an empty parent (no shape) with scale 1.', {
    objects: { type: 'array', minItems: 1, maxItems: 300, items: { type: 'object', properties: {
      ...place, prefab: str('Place a copy of this prefab, for example Bean, Tree or Coin'), shape: str('Cube, Sphere, Capsule, Cylinder, Cone, Plane, Quad, Torus, Ramp, Stairs, Rounded Cube, Pyramid, Dome, Tube, Arc, Star or Heart. An imported model is model: and its file name, for example model:Car.glb; get_project lists the files'),
      material: str('Material name'), solid: { type: 'boolean', description: 'Things bump into it. True unless you say false.' }, physics: { type: 'boolean', description: 'Falls and can be pushed' },
      children: { type: 'array', items: { type: 'object' }, description: 'More objects, placed relative to this one, with these same fields' },
    } } }, scene }, ['objects']),
  tool('update_objects', 'Change objects', 'Changes objects. Only the fields you give are touched.', { objects: { type: 'array', minItems: 1, maxItems: 300, items: { type: 'object', properties: { id: ref, ...place }, required: ['id'] } }, scene }, ['objects'], { destructiveHint: true, idempotentHint: true }),
  tool('delete_objects', 'Delete objects', 'Deletes objects and everything inside them.', { objects: { type: 'array', items: ref, minItems: 1 }, scene }, ['objects'], { destructiveHint: true }),
  tool('set_material', 'Make a material', 'Makes a material, or changes the one with this name.', { name: str('Material name'), color: v3('Red, green and blue from 0 to 1'), metallic: { type: 'number' }, smoothness: { type: 'number' }, emission: { type: 'number', description: 'Glow, from 0' }, texture: str('Surface pattern', ['None', 'Checker', 'Bricks', 'Wood', 'Grass', 'Prototype']), tiling: { type: 'number' }, image: str('Imported picture file to cover it with'), opacity: { type: 'number', description: '0 to 1; needs blend' }, blend: { type: 'boolean', description: 'See-through' } }, ['name'], { destructiveHint: true, idempotentHint: true }),
  tool('scripting_guide', 'Scripting guide', 'How scripts work, every call they can make, and every component field. Read it before writing a script.', {}, [], READ),
  tool('read_script', 'Read a script', 'Shows the code of a script.', { name: str('Script name') }, ['name'], READ),
  tool('write_script', 'Write a script', 'Saves a whole script after checking its syntax. Attach it with components: {"Script":[...]}.', { name: str('Script name'), code: str('The whole script, in Rhai') }, ['name', 'code'], { destructiveHint: true, idempotentHint: true }),
  tool('set_environment', 'Sky and controls', 'Changes the sky, fog, light, gravity and which touch controls the game shows.', { sky: v3('Colour, 0 to 1'), horizon: v3('Colour, 0 to 1'), ground: v3('Colour, 0 to 1'), ambient: { type: 'number' }, fog: { type: 'number' }, gravity: { type: 'number', description: 'Normally -9.81' }, joystick: { type: 'boolean' }, jump: { type: 'boolean' }, fire: { type: 'boolean' }, look: { type: 'boolean' }, scene }, [], { destructiveHint: true, idempotentHint: true }),
  tool('manage_scene', 'Manage scenes', 'Adds, renames or deletes a scene.', { action: str('What to do', ['add', 'rename', 'delete']), name: str('Scene name'), new_name: str('For rename') }, ['action', 'name'], { destructiveHint: true }),
  tool('save_prefab', 'Save a prefab', 'Saves an object and its children as a prefab that can be placed again or made by scripts.', { object: ref, name: str('Prefab name'), scene }, ['object', 'name'], { destructiveHint: true, idempotentHint: true }),
  tool('undo', 'Undo', 'Takes back your last change, if nothing else changed since.', {}, [], { destructiveHint: true }),
  tool('play', 'Play or stop', 'Starts or stops the game in the app. Wait a moment, then use get_console and screenshot to see how it went. The app must be open.', { action: str('What to do', ['play', 'stop']) }, ['action'], { idempotentHint: true }),
  tool('get_console', 'Read the console', 'Shows messages and script errors from the app. The app must be open.', {}, [], READ),
  tool('screenshot', 'Take a picture', 'Shows what the app shows. The app must be open. Check your work with this after building something.', {
    view: str('scene is the editor camera; game is the game camera', ['scene', 'game']), look_at: v3('Point to look at, for the scene view'), distance: { type: 'number', description: 'Metres away' }, yaw: { type: 'number', description: 'Degrees around; 0 looks towards -Z' }, pitch: { type: 'number', description: 'Degrees; -30 looks down' },
  }, [], READ),
];
export const LIVE = ['play', 'get_console', 'screenshot'];
export const INSTRUCTIONS = `Snake Engine is a 3D game maker on the user's phone. You are editing their real project; changes appear in the app right away, or when they next open it.
Start with get_project. Read scripting_guide before writing scripts. Build detailed things out of many parts, grouped with children, with their own materials. Existing prefabs (Bean, Player Bean, Tree, Crate, Coin) save work. Files the user imported in the app (models, pictures, sounds) can be used by name; you cannot add files yourself. A bean is a plain capsule unless the user asks for more.
When the app is open, check your work with screenshot, and with play, get_console and stop after adding scripts. Do not delete or replace things the user did not ask you to change.`;
