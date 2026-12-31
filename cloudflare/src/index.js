// Lets Claude, ChatGPT, Gemini and other AIs work on a Snake Engine project.
// Each app has one secret code, and each code has its own Room with a copy of the project.
import { DurableObject } from 'cloudflare:workers';
import wasm from './core_bg.wasm';
import * as core from './core.js';
import { INSTRUCTIONS, LIVE, TEMPLATES, TOOLS } from './tools.js';

const VERSIONS = ['2025-11-25', '2025-06-18', '2025-03-26', '2024-11-05'];
const CORS = { 'access-control-allow-origin': '*', 'access-control-allow-methods': 'POST, GET, OPTIONS', 'access-control-allow-headers': '*' };
const MAX = 4_000_000, CHUNK = 400_000, KEEP_DAYS = 90, MAX_PROJECTS = 30;
const json = (v, status = 200) => Response.json(v, { status, headers: CORS });

export default {
  async fetch(req, env) {
    const path = new URL(req.url).pathname;
    if (path === '/') return new Response('The Snake Engine server is running. To get your link, open the Snake Engine app and tap Connect AI.\n');
    const m = path.match(/^\/(mcp|app)\/([a-z2-7]{32})\/?$/);
    if (!m) return new Response('Not found', { status: 404, headers: CORS });
    if (req.method === 'OPTIONS') return new Response(null, { status: 204, headers: CORS });
    if (m[1] === 'app' ? req.headers.get('upgrade') !== 'websocket' : req.method !== 'POST') return new Response('Method not allowed', { status: 405, headers: { ...CORS, allow: 'POST' } });
    return env.ROOM.getByName(m[2]).fetch(req);
  },
};

export class Room extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.calls = new Map();
    this.turn = Promise.resolve();
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair('ping', 'pong'));
  }
  // Project changes happen one after another.
  alone(f) {
    const r = this.turn.then(f);
    this.turn = r.catch(() => {});
    return r;
  }
  app() {
    return this.ctx.getWebSockets().find((w) => w.readyState === 1 && w.deserializeAttachment() !== 'old');
  }
  tell(m) {
    try { this.app()?.send(JSON.stringify(m)); } catch { /* it just closed */ }
  }

  // ---- storage ----
  async meta() {
    return (await this.ctx.storage.get('meta')) ?? { cur: null, projects: {} };
  }
  async keep(meta) {
    await this.ctx.storage.put('meta', meta);
    if ((await this.ctx.storage.getAlarm() ?? 0) < Date.now() + (KEEP_DAYS - 1) * 864e5) await this.ctx.storage.setAlarm(Date.now() + KEEP_DAYS * 864e5);
  }
  async alarm() {
    await this.ctx.storage.deleteAll();
  }
  async read(key, n) {
    const ks = Array.from({ length: n }, (_, i) => `${key}:${i}`);
    const m = await this.ctx.storage.get(ks);
    return ks.map((k) => m.get(k) ?? '').join('');
  }
  async write(key, s, old = 0) {
    const n = Math.ceil(s.length / CHUNK);
    for (let i = 0; i < n; i++) await this.ctx.storage.put(`${key}:${i}`, s.slice(i * CHUNK, (i + 1) * CHUNK));
    for (let i = n; i < old; i++) await this.ctx.storage.delete(`${key}:${i}`);
    return n;
  }
  async drop(meta, uid) {
    const x = meta.projects[uid];
    await this.write(uid, '', x.n);
    await this.write(`undo-${uid}`, '', x.undoN ?? 0);
    delete meta.projects[uid];
    if (meta.cur === uid) meta.cur = Object.keys(meta.projects)[0] ?? null;
  }

  async fetch(req) {
    if (req.headers.get('upgrade') === 'websocket') {
      for (const w of this.ctx.getWebSockets()) {
        w.serializeAttachment('old');
        try { w.send('{"t":"replaced"}'); w.close(4001, 'replaced'); } catch { /* already gone */ }
      }
      const [client, server] = Object.values(new WebSocketPair());
      this.ctx.acceptWebSocket(server);
      return new Response(null, { status: 101, webSocket: client });
    }
    let body;
    try { body = await req.json(); } catch { return json({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }, 400); }
    const one = async (m) => {
      if (m?.id === undefined || m.id === null || !m.method) return null;
      try { return { jsonrpc: '2.0', id: m.id, result: await this.rpc(m.method, m.params ?? {}) }; } catch (e) {
        return { jsonrpc: '2.0', id: m.id, error: { code: e.code ?? -32603, message: e.code ? e.message : 'Internal error' } };
      }
    };
    if (Array.isArray(body)) {
      const out = [];
      for (const m of body.slice(0, 50)) out.push(await one(m));
      const l = out.filter(Boolean);
      return l.length ? json(l) : new Response(null, { status: 202, headers: CORS });
    }
    const r = await one(body);
    return r ? json(r) : new Response(null, { status: 202, headers: CORS });
  }

  async rpc(method, p) {
    switch (method) {
      case 'initialize': return { protocolVersion: VERSIONS.includes(p.protocolVersion) ? p.protocolVersion : VERSIONS[0], capabilities: { tools: {} }, serverInfo: { name: 'snake-engine', title: 'Snake Engine', version: '0.1.0' }, instructions: INSTRUCTIONS };
      case 'ping': return {};
      case 'tools/list': return { tools: TOOLS };
      case 'tools/call': {
        if (!TOOLS.some((t) => t.name === p.name)) throw Object.assign(new Error(`Unknown tool: ${p.name}`), { code: -32602 });
        try {
          const r = LIVE.includes(p.name) ? await this.live(p.name, p.arguments ?? {}) : await this.alone(() => this.edit(p.name, p.arguments ?? {}));
          return { content: Array.isArray(r) ? r : [{ type: 'text', text: r }] };
        } catch (e) {
          if (!e.shown) console.error(e);
          return { content: [{ type: 'text', text: e.shown ? e.message : 'Something went wrong on the server. Nothing was changed.' }], isError: true };
        }
      }
      default: throw Object.assign(new Error(`Unknown method: ${method}`), { code: -32601 });
    }
  }

  async edit(name, args) {
    const meta = await this.meta();
    const list = () => JSON.stringify({ current: meta.cur, app_open: !!this.app(), projects: Object.entries(meta.projects).map(([id, x]) => ({ id, name: x.name })) });
    if (name === 'list_projects') return list();
    if (name === 'new_project') {
      const title = String(args.name ?? '').trim().slice(0, 60);
      if (!title) throw shown('Give the project a name.');
      if (Object.keys(meta.projects).length >= MAX_PROJECTS) throw shown('There are too many projects here already.');
      const s = this.core().create(title, String(args.template));
      if (!s) throw shown(`Templates: ${TEMPLATES.join(', ')}`);
      const uid = crypto.randomUUID();
      meta.projects[uid] = { name: title, rev: 1, n: await this.write(uid, s), scene: 0, made: true };
      meta.cur = uid;
      await this.keep(meta);
      this.tell({ t: 'project', uid, rev: 1, project: JSON.parse(s), open: true });
      return list();
    }
    if (name === 'open_project') {
      const x = meta.projects[args.id];
      if (!x) throw shown('There is no project with that id. Call list_projects.');
      meta.cur = args.id;
      await this.keep(meta);
      this.tell({ t: 'project', uid: args.id, rev: x.rev, project: JSON.parse(await this.read(args.id, x.n)), open: true });
      return list();
    }
    const uid = meta.cur, x = meta.projects[uid];
    if (!x) throw shown('No project is linked yet. Make one with new_project, or ask the user to open one in Snake Engine with Connect AI turned on.');
    if (name === 'undo') {
      if (!x.undoN || x.undoRev !== x.rev) throw shown('There is nothing of yours to undo.');
      const old = await this.read(`undo-${uid}`, x.undoN);
      x.n = await this.write(uid, old, x.n);
      x.rev++;
      await this.write(`undo-${uid}`, '', x.undoN);
      x.undoN = 0;
      await this.keep(meta);
      this.tell({ t: 'project', uid, rev: x.rev, project: JSON.parse(old), tool: name });
      return 'Undone.';
    }
    const was = await this.read(uid, x.n);
    const r = JSON.parse(this.core().run(was, x.scene, name, JSON.stringify(args)));
    if (r.error) throw shown(r.error);
    if (r.project) {
      if (r.project.length > MAX) throw shown('That would make the project too big.');
      x.undoN = await this.write(`undo-${uid}`, was, x.undoN ?? 0);
      x.n = await this.write(uid, r.project, x.n);
      x.rev++;
      x.undoRev = x.rev;
      await this.keep(meta);
      this.tell({ t: 'project', uid, rev: x.rev, project: JSON.parse(r.project), tool: name });
    }
    return r.text;
  }
  core() {
    core.initSync({ module: wasm });
    return core;
  }

  async live(name, args) {
    await this.turn;
    const w = this.app();
    const closed = 'Snake Engine is not open on the screen right now, so this cannot be done. Building still works without it. To use this, ask the user to open the app.';
    if (!w) throw shown(closed);
    const id = crypto.randomUUID(), { cur } = await this.meta();
    const r = await new Promise((ok) => {
      const t = setTimeout(() => ok(null), 12000);
      this.calls.set(id, (v) => { clearTimeout(t); ok(v); });
      w.send(JSON.stringify({ t: 'call', id, uid: cur, tool: name, args }));
    });
    this.calls.delete(id);
    if (!r) throw shown(closed);
    if (r.error) throw shown(String(r.error));
    return [r.text && { type: 'text', text: String(r.text) }, r.image && { type: 'image', data: r.image, mimeType: 'image/jpeg' }].filter(Boolean);
  }

  // ---- messages from the app ----
  async webSocketMessage(ws, raw) {
    if (ws.deserializeAttachment() === 'old' || typeof raw !== 'string') return;
    let m;
    try { m = JSON.parse(raw); } catch { return; }
    if (m.t === 'result') return void this.calls.get(m.id)?.(m);
    await this.alone(() => this.sync(ws, m));
  }
  async sync(ws, m) {
    const meta = await this.meta(), say = (v) => ws.send(JSON.stringify(v));
    const push = async (uid, x, open) => say({ t: 'project', uid, rev: x.rev, project: JSON.parse(await this.read(uid, x.n)), open });
    if (m.t === 'hello') {
      const known = new Set(Array.isArray(m.known) ? m.known : []);
      for (const [uid, x] of Object.entries(meta.projects)) {
        if (known.has(uid)) continue;
        if (x.made) await push(uid, x, uid === meta.cur);
        else await this.drop(meta, uid);
      }
      if (Object.keys(meta.projects).length || meta.cur) await this.keep(meta);
      return;
    }
    if (typeof m.uid !== 'string' || !/^[\w-]{8,64}$/.test(m.uid)) return;
    const x = meta.projects[m.uid];
    if (m.t === 'got' && x) {
      delete x.made;
    } else if (m.t === 'open') {
      if (!x) return say({ t: 'need', uid: m.uid });
      meta.cur = m.uid;
      x.scene = m.scene | 0;
      if (x.rev !== m.rev) await push(m.uid, x);
      else say({ t: 'ack', uid: m.uid, rev: x.rev });
    } else if (m.t === 'scene' && x) {
      x.scene = m.scene | 0;
    } else if (m.t === 'save') {
      // Someone else changed it first: the app joins both and sends again.
      if (x && x.rev !== m.base) return push(m.uid, x);
      const s = JSON.stringify(m.project ?? null);
      if (s.length > MAX) return say({ t: 'error', text: 'This project is too big to share with an AI.' });
      if (!this.core().valid(s)) return say({ t: 'error', text: 'The server is older than the app. Update it on Cloudflare.' });
      if (!x && Object.keys(meta.projects).length >= MAX_PROJECTS) return say({ t: 'error', text: 'Too many projects are shared with this link.' });
      const y = x ?? { rev: m.base | 0, n: 0 };
      y.n = await this.write(m.uid, s, y.n);
      Object.assign(y, { rev: y.rev + 1, name: String(m.project.name).slice(0, 60), scene: m.scene | 0 });
      delete y.made;
      meta.projects[m.uid] = y;
      meta.cur = m.uid;
      say({ t: 'ack', uid: m.uid, rev: y.rev });
    } else return;
    await this.keep(meta);
  }
  webSocketClose(ws) {
    try { ws.close(); } catch { /* already closed */ }
  }
}
const shown = (m) => Object.assign(new Error(m), { shown: true });
