/* E2E server: serve the REAL frontend/ files, inject a Tauri-shaped mock
   whose payloads are the Rust offline fallbacks. Records every resize_board
   call so the test can assert content-driven auto-sizing. */
'use strict';
const http = require('http');
const fs = require('fs');
const path = require('path');
const F = require('./fixtures');

const FRONT = path.resolve(__dirname, '..', 'frontend');
const PORT = Number(process.env.E2E_PORT || 8792);

let S = {
  hasDirection: false, calls: [], emits: [], submitted: false, lookOverride: null,
  model: 'deepseek-flash', baseUrl: 'https://api.deepseek.com', key: '',
  board19: false, delay: 0, fail: ''
};

const MOCK = `(() => {
  window.__FORGE_LISTENERS = {};
  window.__FORGE_PHASES = [];
  const emit = (n,p) => {
    if (n === 'forge-phase') window.__FORGE_PHASES.push(p);
    (window.__FORGE_LISTENERS[n]||[]).forEach(f=>f({payload:p}));
  };
  const PHASE = {clarify:'译文', get_round:'板书 · 题', submit_round:'点评'};
  const invoke = async (cmd, a={}) => {
    // 与 Rust 一致：请求一开始就报阶段，不是等响应回来才报。
    if (PHASE[cmd]) emit('forge-phase', PHASE[cmd]);
    const r = await fetch('/__invoke', {method:'POST', headers:{'Content-Type':'application/json'},
      body: JSON.stringify({cmd, args:a})});
    const j = await r.json();
    if (j.error) { if (PHASE[cmd]) emit('forge-phase',''); throw new Error(j.error); }
    if (PHASE[cmd]) setTimeout(()=>emit('forge-phase',''), 30);
    if (j.view) emit('forge-view', j.view);
    return j.data === undefined ? {} : j.data;
  };
  window.__FORGE_EMIT = emit;
  window.__TAURI__ = {core:{invoke}, event:{listen:(n,f)=>{
    (window.__FORGE_LISTENERS[n]=window.__FORGE_LISTENERS[n]||[]).push(f);
    return Promise.resolve(()=>{});
  }}};
  window.__TAURI_INTERNALS__ = {invoke};
})();`;

function handle(cmd, args) {
  S.calls.push({ cmd, args });
  switch (cmd) {
    case 'get_state': return { data: F.stateView(S.hasDirection) };
    case 'get_round': {
      if (!S.hasDirection) return { data: {}, error: 'no direction' };
      const r = F.roundView();
      if (S.lookOverride) r.look_html = S.lookOverride;
      if (S.board19) {
        r.task = '在19路棋盘上标出九个星位与天元，并口述中国规则终局计点步骤。';
        r.control = { type: 'board', size: 19, stones: [], answer: [[3,3],[3,9],[9,9]], multi: true };
      }
      if (S.boardStones) {
        r.task = '白棋三子只剩一口气，落下最后一子。';
        r.control = { type: 'board', size: 9, multi: false,
          stones: [[2,2,'w'],[2,3,'w'],[3,2,'b'],[4,4,'b']], answer: [[2,4]] };
      }
      return { data: r, phase: '板书 · 题', delay: S.delay };
    }
    case 'clarify': return { data: F.clarify(args.text), phase: '译文' };
    case 'create_direction': S.hasDirection = true; S.submitted = false; return { data: F.stateView(true), view: 'round' };
    case 'submit_round':
      if (S.fail === 'submit_round') return { error: 'command deserialization failed: self_note' };
      S.submitted = true;
      return { data: { feedback: args.self_note || 'D4 不是星位，星位在四线交叉点。', passed: false, left: 8, done: 0, total: 8, items: F.stateView(true).items }, phase: '点评' };
    case 'resize_board': case 'resize_menu': return { data: {} };
    case 'switch_direction': return { data: F.stateView(S.hasDirection) };
    case 'new_direction':
      S.hasDirection = false;
      return { data: F.stateView(false), view: 'entry' };
    case 'show_board': case 'open_board': return { data: {}, view: 'round' };
    case 'show_log_view': return { data: {}, view: 'log' };
    case 'set_settings':
      if (args.model) S.model = args.model;
      if (args.base_url) S.baseUrl = args.base_url;
      if (args.api_key) S.key = args.api_key;
      return { data: handle('system', {}).data };
    case 'test_connection':
      return { data: { ok: true, message: '已连通 · 218ms · OK', ms: 218 } };
    case 'system': return { data: {
      directions: S.hasDirection ? [{ name: '你好', goal: F.clarify('你好').goal, done: 0, total: 8, last_note: '', active: true }] : [],
      active: S.hasDirection ? '你好' : '',
      total_tokens: 12480, calls: 7, month_tokens: 12480, month: '2026-12',
      model: S.model, base_url: S.baseUrl, has_key: !!S.key,
      logs_path: 'C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\logs',
      pet_hidden: false, quality_model: S.model,
      quality_model_hint: 'deepseek-v4-pro', provider: 'DeepSeek'
    } };
    default: return { data: {} };
  }
}

const server = http.createServer((req, res) => {
  const u = new URL(req.url, 'http://localhost');
  if (u.pathname === '/__reset') {
    S = {
      hasDirection: u.searchParams.get('scenario') === 'round',
      calls: [], emits: [], submitted: false,
      model: 'deepseek-flash', baseUrl: 'https://api.deepseek.com', key: '',
      board19: u.searchParams.get('case') === 'board19',
      boardStones: u.searchParams.get('case') === 'boardStones',
      delay: Number(u.searchParams.get('delay') || 0),
      fail: u.searchParams.get('fail') || '',
      lookOverride: u.searchParams.get('case') === 'image' ? F.IMAGE_HTML : null
    };
    res.writeHead(200, { 'Content-Type': 'application/json' }); res.end('{"ok":true}'); return;
  }
  if (u.pathname === '/__calls') {
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify({ calls: S.calls, state: { hasDirection: S.hasDirection, submitted: S.submitted } }));
    return;
  }
  if (u.pathname === '/__invoke' && req.method === 'POST') {
    let body = ''; req.on('data', c => body += c);
    req.on('end', () => {
      let out;
      try {
        const q = JSON.parse(body || '{}');
        out = handle(q.cmd || '', q.args || {});
      } catch (e) { out = { data: {}, error: String(e) }; }
      const send = () => { res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' }); res.end(JSON.stringify(out)); };
      if (out.delay) setTimeout(send, out.delay); else send();
    });
    return;
  }
  if (u.pathname === '/__e2e.js') {
    res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8', 'Cache-Control': 'no-store' });
    res.end(MOCK); return;
  }
  const name = u.pathname === '/' ? 'board.html' : u.pathname.replace(/^\//, '');
  const file = path.join(FRONT, name);
  if (!file.startsWith(FRONT) || !fs.existsSync(file)) { res.writeHead(404); res.end('not found'); return; }
  let text = fs.readFileSync(file, 'utf8');
  if (file.endsWith('.html')) text = text.replace(/<head>/i, '<head>\n<script src="/__e2e.js"></script>');
  res.writeHead(200, {
    'Content-Type': (file.endsWith('.js') ? 'application/javascript' : 'text/html') + '; charset=utf-8',
    'Cache-Control': 'no-store'
  });
  res.end(text);
});

if (require.main === module) server.listen(PORT, '127.0.0.1', () => console.log(`E2E server: http://127.0.0.1:${PORT}/`));
module.exports = { server, PORT };
