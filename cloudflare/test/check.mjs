// Starts the server locally and talks to it like an AI and like the app. Run: npm test
import { spawn } from 'node:child_process';
import assert from 'node:assert/strict';
const port = 8799, code = Array.from({ length: 32 }, () => 'abcdefghijklmnopqrstuvwxyz234567'[Math.floor(Math.random() * 32)]).join('');
const s = spawn('npx', ['wrangler', 'dev', '--port', port, '--persist-to', `/tmp/snake-check-${process.pid}`], { env: { ...process.env, CI: '1', WRANGLER_SEND_METRICS: 'false' }, detached: true });
let log = ''; s.stdout.on('data', (d) => (log += d)); s.stderr.on('data', (d) => (log += d));
const url = `http://localhost:${port}`, wait = (n) => new Promise((r) => setTimeout(r, n));
try {
  for (let i = 0; i < 80 && !(await fetch(url).then((r) => r.ok, () => false)); i++) await wait(500);
  const post = (body, c = code) => fetch(`${url}/mcp/${c}`, { method: 'POST', body: JSON.stringify(body), headers: { 'content-type': 'application/json', accept: 'application/json, text/event-stream' } });
  let n = 0;
  const rpc = async (method, params, c) => (await (await post({ jsonrpc: '2.0', id: ++n, method, params }, c)).json());
  const call = async (name, args = {}, c) => (await rpc('tools/call', { name, arguments: args }, c)).result;
  assert.match(await (await fetch(url)).text(), /running/);
  assert.equal((await fetch(`${url}/index.html`)).status, 404);
  assert.equal((await fetch(`${url}/.well-known/oauth-protected-resource/mcp/${code}`)).status, 404);
  assert.equal((await post({}, 'short')).status, 404);
  assert.equal((await fetch(`${url}/mcp/${code}`)).status, 405);
  assert.equal((await rpc('initialize', { protocolVersion: '2025-06-18' })).result.protocolVersion, '2025-06-18');
  assert.equal((await post({ jsonrpc: '2.0', method: 'notifications/initialized' })).status, 202);
  const tools = (await rpc('tools/list')).result.tools;
  assert.ok(tools.length > 15 && tools.every((t) => t.inputSchema.type === 'object'));
  assert.ok((await call('get_project')).isError);
  assert.ok(!(await call('new_project', { name: 'Test', template: 'Bean World' })).isError);
  const add = await call('add_objects', { objects: [{ name: 'Tower', shape: 'Cube', scale: [1, 5, 1], position: [0, 2.5, 0], children: [{ name: 'Top', shape: 'Cone' }] }] });
  assert.equal(JSON.parse(add.content[0].text).added.length, 2);
  assert.match((await call('get_objects', { search: 'tower' })).content[0].text, /Tower/);
  assert.match((await call('write_script', { name: 'A', code: 'fn update(dt) { let = 1 }' })).content[0].text, /Line 1/);
  assert.match((await call('screenshot')).content[0].text, /not open/);
  // Another code sees nothing of this.
  assert.equal(JSON.parse((await call('list_projects', {}, code.split('').reverse().join(''))).content[0].text).projects.length, 0);
  // The app joins, gets the new project, changes it, and sees what the AI does next.
  const ws = new WebSocket(`${url.replace('http', 'ws')}/app/${code}`), got = [];
  ws.onmessage = (e) => { if (e.data !== 'pong') got.push(JSON.parse(e.data)); };
  await new Promise((r) => (ws.onopen = r));
  const send = (m) => ws.send(JSON.stringify(m)), next = async (t) => { for (let i = 0; i < 60; i++) { const k = got.findIndex((m) => m.t === t); if (k >= 0) return got.splice(k, 1)[0]; await wait(50); } throw new Error(`no ${t}: ${JSON.stringify(got).slice(0, 300)}`); };
  send({ t: 'hello', known: [] });
  const p = await next('project');
  assert.ok(p.open && p.project.scenes[0].objects.some((o) => o.name === 'Tower'));
  send({ t: 'got', uid: p.uid });
  p.project.scenes[0].objects.find((o) => o.name === 'Tower').name = 'Castle';
  send({ t: 'save', uid: p.uid, base: p.rev, scene: 0, project: p.project });
  const ack = await next('ack');
  assert.equal(ack.rev, p.rev + 1);
  assert.match((await call('get_objects', { objects: ['Castle'] })).content[0].text, /Castle/);
  await call('set_material', { name: 'Lava', color: [1, 0.2, 0], emission: 2 });
  assert.ok((await next('project')).project.materials.some((m) => m.name === 'Lava'));
  send({ t: 'save', uid: p.uid, base: ack.rev, scene: 0, project: p.project });
  assert.equal((await next('project')).rev, ack.rev + 1, 'an old save must not win');
  assert.ok(!(await call('undo')).isError);
  assert.ok(!(await next('project')).project.materials.some((m) => m.name === 'Lava'));
  const shot = call('screenshot'), c = await next('call');
  send({ t: 'result', id: c.id, text: 'ok', image: 'aGk=' });
  assert.equal((await shot).content[1].type, 'image');
  console.log('All server checks passed.');
} catch (e) {
  console.error(e, log.slice(-3000));
  process.exitCode = 1;
} finally {
  process.kill(-s.pid);
}
setTimeout(() => process.exit(), 300);
