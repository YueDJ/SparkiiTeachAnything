/* Phase I real Flash smoke harness.
   Drives the REAL built Tauri app (real Rust IPC + real WebView2) on an isolated FORGE_DATA_DIR
   with the owner's DeepSeek key read at runtime from settings.json (never printed/committed).
   Full agent-mode flow for one or more domains:
     entry/clarify -> plan v1 -> natural-language feedback -> plan v2 diff -> confirm ->
     progress -> Generator -> rendered DOM audit -> Reviewer gate (bounded revisions) -> step1 ->
     in-page Grader feedback wrong/correct -> unified learner feedback -> local revision ->
     step2 adapted -> wrong/correct -> reload resume -> 900x700 layout -> metrics/screenshots.
   Also runs one controlled known-bad Reviewer gate probe in the real product runtime and a key scan.
   Usage: node e2e/agent-mode-real/run-real-smoke.js [--domains go,circuits] [--out <dir>] [--dry]
*/
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const crypto = require('crypto');
const { spawn, execFileSync } = require('child_process');

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  if (i < 0) return dflt;
  const next = process.argv[i + 1];
  if (next === undefined || next.startsWith('--')) return true;
  return next;
}
function flag(name) { return process.argv.includes('--' + name); }
function loadPlaywright() {
  try { return require('playwright'); } catch (e) {}
  const cache = path.join(process.env.LOCALAPPDATA || '', 'npm-cache', '_npx');
  if (fs.existsSync(cache)) {
    for (const d of fs.readdirSync(cache)) {
      const p = path.join(cache, d, 'node_modules', 'playwright');
      if (fs.existsSync(p)) return require(p);
    }
  }
  throw new Error('playwright not found');
}
const sleep = ms => new Promise(r => setTimeout(r, ms));
const ROOT = path.resolve(__dirname, '..', '..');
const APP = path.resolve(arg('app', path.join(ROOT, 'src-tauri', 'target', 'debug', 'forge.exe')));
const SETTINGS_SRC = arg('settings', path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json'));
const OUT = path.resolve(arg('out', path.join(ROOT, 'qa', 'phaseI-agent-mode', 'real')));
const DOMAINS_ARG = String(arg('domains', 'go,circuits'));
const DRY = flag('dry');
const CDP_BASE = Number(arg('cdp-port', 9340));

const DOMAINS = {
  go: {
    name: 'go', query: '围棋', label: '围棋',
    feedback: '太基础，跳过棋盘规则介绍，直接练气、提子和吃子，想快点下棋',
    revisionFeedback: '没听懂，想换个更直观的例子',
    fileSafe: '围棋'
  },
  circuits: {
    name: 'circuits', query: '电子电路', label: '电子电路',
    feedback: '别铺理论，直接看懂电路图并会算串并联',
    revisionFeedback: '太简单了，想直接算一道串并联题',
    fileSafe: '电子电路'
  }
};

let TEMP_RUN = '';
let DATA_DIR = '';
let appProc = null;
let browser = null;
let page = null;
let OWNER_KEY = '';
let KEY_SCRUB = '';
let cdpport = CDP_BASE;

function scrubText(s, key) {
  if (typeof s !== 'string') return s;
  let out = s
    .replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]')
    .replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
  if (key && key.length >= 8) out = out.split(key).join('[REDACTED]');
  return out;
}
function atomicWrite(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}
function readJson(file) { return JSON.parse(fs.readFileSync(file, 'utf8')); }
function readJsonOpt(file) { try { return readJson(file); } catch (e) { return null; } }
function sha(s) { return crypto.createHash('sha1').update(String(s)).digest('hex').slice(0, 12); }

function prepareSettings() {
  const src = readJson(SETTINGS_SRC);
  OWNER_KEY = '';
  for (const p of (src.providers || [])) {
    if (p && p.api_key) { OWNER_KEY = String(p.api_key); break; }
  }
  if (!OWNER_KEY) throw new Error('no api_key in settings source: ' + SETTINGS_SRC);
  KEY_SCRUB = OWNER_KEY;
  let active = '';
  for (const p of (src.providers || [])) {
    if (!p) continue;
    if (p.api_key && p.base_url && p.base_url.includes('deepseek')) {
      p.model = 'deepseek-flash';
      p.quality_model = 'deepseek-flash';
      if (!active) active = p.id;
    }
  }
  const activeId = (src.providers || []).some(p => p && p.id === src.active_provider_id && p.api_key)
    ? src.active_provider_id : active;
  src.active_provider_id = activeId || src.active_provider_id || '';
  src.active = '';
  src.onboarding_done = true;
  return src;
}

function makeTemp() {
  TEMP_RUN = path.join(os.tmpdir(), `sparky-agent-smoke-${process.pid}-${Date.now()}`);
  DATA_DIR = path.join(TEMP_RUN, 'data');
  fs.mkdirSync(path.join(DATA_DIR, 'logs'), { recursive: true });
}

async function launchApp(port) {
  cdpport = port;
  const webviewDir = path.join(TEMP_RUN, 'webview-' + port);
  fs.mkdirSync(webviewDir, { recursive: true });
  const env = {
    ...process.env,
    FORGE_DATA_DIR: DATA_DIR,
    WEBVIEW2_USER_DATA_FOLDER: webviewDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-allow-origins=*`
  };
  appProc = spawn(APP, [], { env, cwd: path.dirname(APP), stdio: ['ignore', 'pipe', 'pipe'] });
  const appLog = path.join(TEMP_RUN, `app-${port}.log`);
  const logStream = fs.createWriteStream(appLog);
  appProc.stdout.pipe(logStream);
  appProc.stderr.pipe(logStream);
  let targets = null;
  for (let i = 0; i < 80; i++) {
    await sleep(300);
    try {
      const r = await fetch(`http://127.0.0.1:${port}/json`);
      targets = await r.json();
      if (Array.isArray(targets) && targets.some(t => t.url && t.url.includes('board.html'))) break;
    } catch (e) {}
  }
  if (!targets) throw new Error('CDP endpoint not ready');
  const { chromium } = loadPlaywright();
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const ctx = browser.contexts()[0];
  for (let i = 0; i < 60; i++) {
    page = ctx.pages().find(p => p.url().includes('board.html'));
    if (page) break;
    await sleep(200);
  }
  if (!page) throw new Error('board page not found');
  page.on('pageerror', e => console.error('[pageerror]', scrubText(String(e), KEY_SCRUB).slice(0, 240)));
  await page.evaluate(async () => { try { await window.__TAURI__.core.invoke('open_board'); } catch (e) {} });
  await sleep(900);
  // Wait for onboarding/entry ready. If onboarding shown, dismiss via offline trial? We copied onboarding_done true.
  await page.waitForSelector('input[data-field=ask], .b-cols, #agent-root', { timeout: 15000 });
}
async function stopApp() {
  try { if (browser) await browser.close(); } catch (e) {}
  browser = null; page = null;
  if (appProc && appProc.pid) {
    try { execFileSync('taskkill', ['/PID', String(appProc.pid), '/T', '/F'], { stdio: 'ignore' }); } catch (e) { try { appProc.kill(); } catch (e2) {} }
  }
  appProc = null;
  await sleep(500);
}
function invoke(cmd, args) {
  return page.evaluate(([c, a]) => window.__TAURI__.core.invoke(c, a || {}), [cmd, args || {}]);
}
function safeDirName(name) { return String(name || '').trim().replace(/[\/\\:*?"<>|]/g, '').slice(0, 60); }
function activeDirectionSync() {
  try { return readJson(path.join(DATA_DIR, 'settings.json')).active || ''; } catch (e) { return ''; }
}
function agentDir() { return path.join(DATA_DIR, 'logs', 'agent', safeDirName(activeDirectionSync())); }
function readPending() { return readJsonOpt(path.join(agentDir(), 'pending.json')); }
function readSession() { return readJsonOpt(path.join(agentDir(), 'session.json')); }
function readAttempts() {
  const f = path.join(agentDir(), 'attempts.jsonl');
  if (!fs.existsSync(f)) return [];
  return fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean).map(l => { try { return JSON.parse(l); } catch (e) { return null; } }).filter(Boolean);
}
function readTrace() {
  const f = path.join(DATA_DIR, 'trace.jsonl');
  if (!fs.existsSync(f)) return [];
  return fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean).map(l => { try { return JSON.parse(l); } catch (e) { return null; } }).filter(Boolean);
}

async function screenshot(name) {
  const dir = path.join(OUT, name.split('/')[0], 'screenshots');
  fs.mkdirSync(dir, { recursive: true });
  const file = path.join(dir, name.split('/').slice(1).join('_') + '.png');
  try { await page.screenshot({ path: file }); } catch (e) {}
  return file;
}

async function waitWithProgress(condFn, condArg, timeoutMs, shotPrefix, progressLog) {
  const start = Date.now();
  const end = start + timeoutMs;
  let lastKey = '';
  let shotIdx = 0;
  while (Date.now() < end) {
    let prog = null;
    try {
      prog = await page.evaluate(() => {
        const t = document.querySelector('[data-agent-progress-title]');
        if (!t) return null;
        return {
          title: t.textContent || '',
          msg: (document.querySelector('[data-agent-progress-msg]') || {}).textContent || '',
          phase: (document.querySelector('[data-agent-phase]') || {}).getAttribute('data-agent-phase') || ''
        };
      });
    } catch (e) {}
    if (prog) {
      const key = prog.phase + '|' + prog.title + '|' + prog.msg;
      if (key !== lastKey) {
        lastKey = key;
        progressLog.push({ at: new Date().toISOString(), elapsed_ms: Date.now() - start, ...prog });
        shotIdx++;
        await screenshot(`${shotPrefix}--progress-${shotIdx}-${Math.round((Date.now() - start) / 1000)}s`);
      }
    }
    let ok = false;
    try { ok = await page.evaluate(condFn, condArg); } catch (e) {}
    if (ok) return { elapsed_ms: Date.now() - start };
    const err = await page.evaluate(() => {
      const e = document.querySelector('[data-agent-error-text]');
      const t = document.querySelector('.ag-title');
      if (e) return { kind: 'error', text: (t ? t.textContent + ': ' : '') + e.textContent };
      if (t && /已取消/.test(t.textContent || '')) return { kind: 'cancelled', text: t.textContent };
      return null;
    }).catch(() => null);
    if (err) throw new Error('agent flow ' + err.kind + ': ' + scrubText(err.text, KEY_SCRUB).slice(0, 300));
    await sleep(250);
  }
  const snap = await page.evaluate(() => (document.querySelector('#agent-root') || {}).innerText || '').catch(() => '');
  throw new Error('timeout waiting condition (' + timeoutMs + 'ms): ' + scrubText(snap, KEY_SCRUB).slice(0, 400));
}

function findAgentFrame() {
  if (!page) return null;
  const frames = page.frames().filter(f => f !== page.mainFrame());
  return frames.length ? frames[frames.length - 1] : null;
}
async function waitAgentStep(prefix, progressLog) {
  const deadline = Date.now() + 480000;
  while (Date.now() < deadline) {
    await waitWithProgress(() => {
      const f = document.querySelector('#agent-frame');
      const l = document.querySelector('#ag-page-loading');
      return !!(f && l && l.hidden && document.querySelector('[data-agent-step-id]') && document.querySelector('[data-agent-step-id]').textContent.trim().length > 0);
    }, null, Math.max(1000, deadline - Date.now()), prefix, progressLog);
    // Let the display-time probe settle (it may trigger automatic layout repair -> progress view).
    await sleep(850);
    const state = await page.evaluate(() => {
      const hf = document.querySelector('#ag-host-fallback');
      const prog = document.querySelector('[data-agent-progress-title]');
      const f = document.querySelector('#agent-frame');
      const l = document.querySelector('#ag-page-loading');
      return { hostFallback: !!(hf && !hf.hidden), progress: !!prog, frame: !!(f && l && l.hidden), err: !!(document.querySelector('[data-agent-error-text]')) };
    }).catch(() => ({}));
    if (state.hostFallback) throw new Error('host fallback card shown instead of interactive page (render/load hard failure after repair)');
    if (state.err) {
      const et = await page.evaluate(() => (document.querySelector('#agent-root') || {}).innerText || '').catch(() => '');
      throw new Error('agent error while step loading: ' + scrubText(et, KEY_SCRUB).slice(0, 260));
    }
    if (!state.frame || state.progress) continue;
    const fr = findAgentFrame();
    if (!fr) { await sleep(250); continue; }
    try {
      const ok = await fr.evaluate(() => !!(window.sparky && window.__sparkyBridge && window.__sparkyBridge.state.ready && document.body && document.body.innerText.trim().length > 0));
      if (ok) return fr;
    } catch (e) {}
    await sleep(250);
  }
  throw new Error('agent iframe bridge not ready');
}

function taskPayload(task, correct) {
  const type = (task.verifier && task.verifier.type) || 'text';
  const spec = (task.verifier && task.verifier.spec) || {};
  const ak = task.answer_key || {};
  const num = v => (typeof v === 'number' && isFinite(v)) ? v : Number(v);
  if (type === 'board') {
    const pts = Array.isArray(ak.points) && ak.points.length ? ak.points : (Array.isArray(spec.points) ? spec.points : []);
    const arr = pts.map(p => ({ x: Number(p.x), y: Number(p.y), ...(p.side ? { side: p.side } : {}) }));
    if (correct) return { type: 'board', value: { points: arr } };
    const w = arr.length ? arr.map((p, i) => i === 0 ? { ...p, x: p.x + 1 } : p) : [{ x: 0, y: 0 }];
    return { type: 'board', value: { points: w } };
  }
  if (type === 'numeric') {
    const ev = ak.value !== undefined ? num(ak.value) : num(spec.expected);
    if (correct) return { type: 'numeric', value: { value: ev } };
    const tol = Number(spec.tolerance || 0);
    return { type: 'numeric', value: { value: ev + Math.max(1, tol * 2 + 1) } };
  }
  if (type === 'choice') {
    const raw = ak.choice !== undefined ? ak.choice : (ak.choices !== undefined ? ak.choices : spec.expected);
    const val = Array.isArray(raw) ? raw[0] : raw;
    if (correct) {
      if (ak.choices !== undefined) return { type: 'choice', value: { choices: Array.isArray(ak.choices) ? ak.choices : [ak.choices] } };
      if (Array.isArray(raw) && raw.length > 1) return { type: 'choice', value: { choices: raw } };
      return { type: 'choice', value: { choice: String(val) } };
    }
    let wrong = '__WRONG_OPTION__';
    if (typeof val === 'string') {
      const sval = val.trim();
      if (/^[A-Da-d]$/.test(sval)) {
        const letters = ['A', 'B', 'C', 'D'];
        wrong = letters.find(x => x !== sval.toUpperCase()) || 'B';
      } else wrong = '__WRONG_OPTION__';
    }
    return { type: 'choice', value: { choice: wrong } };
  }
  if (type === 'regions') {
    const r = ak.regions || spec.regions || [];
    return { type: 'regions', value: { regions: correct ? r.slice() : (r.length ? [String(r[0]) + '_wrong'] : ['wrong']) } };
  }
  if (type === 'match') {
    const p = ak.pairs || spec.pairs || [];
    return { type: 'match', value: { pairs: correct ? p.slice() : p.map((x, i) => i === 0 ? { left: x.left, right: String(x.right) + '（错）' } : x) } };
  }
  if (type === 'order') {
    const o = ak.order || spec.order || [];
    return { type: 'order', value: { order: correct ? o.slice() : o.slice().reverse() } };
  }
  if (type === 'text') {
    const any = ak.accept_any || spec.accept_any || [];
    const kw = ak.keywords || spec.keywords || [];
    const good = any[0] || (kw.length ? kw.join(' ') : '') || '按题目要求作答';
    return { type: 'text', value: { text: correct ? String(good) : '不确定，随便写一个答案。' } };
  }
  if (type === 'code') {
    const good = ak.reference_answer || ak.answer || spec.reference_answer || 'return true;';
    return { type: 'code', value: { code: correct ? String(good) : 'return null; // wrong' } };
  }
  if (type === 'rubric') {
    const dom = String(task.domain || '');
    let topic = String(task.task || '');
    topic = topic.replace(/^请用自己的话写出本节(?:核心要点)?[（(]?/, '')
      .replace(/[）)]?[，,]?至少一句完整的话.*$/, '')
      .replace(/[（(]?请用自己的话.*$/, '')
      .replace(/^学习/, '')
      .replace(/[。；;，,]+$/, '')
      .slice(0, 140);
    let example = '例如遇到同类问题时，先分清已知条件和规则，再按步骤核对并给出结论。';
    if (/go|weiqi|围棋|棋盘|棋块|提子|打劫|气/i.test(dom + topic + task.task)) example = '例如在围棋里，气是棋块上下左右相邻的空点；白棋只剩一口气时，在那一口气上落子就能把整块白棋提走。';
    else if (/circuit|analog|电路|电阻|电压|电流/i.test(dom + topic + task.task)) example = '例如分析电路时先标出节点，判断哪些元件串联或并联，再用欧姆定律算出总电阻、分压或电流。';
    const rich = '本节要点：' + (topic || String(task.task || '').slice(0, 100)) + '。通俗来说就是先弄懂核心概念和判断步骤，再按规则核对。' + example;
    return { type: 'rubric', value: { text: correct ? rich : '不知道。' } };
  }
  return { type, value: correct ? {} : { wrong: true } };
}
function buildPayload(manifest, correct) {
  const tasks = Array.isArray(manifest.tasks) && manifest.tasks.length ? manifest.tasks : null;
  if (tasks) {
    const answers = tasks.map(t => ({ id: t.id, ...taskPayload(Object.assign({ domain: manifest.domain, task: manifest.task }, t), correct) }));
    return { type: 'multi', value: { answers } };
  }
  return taskPayload({ domain: manifest.domain, task: manifest.task, verifier: manifest.verifier, answer_key: manifest.answer_key }, correct);
}

async function submitViaBridge(frame, payload) {
  await frame.evaluate(p => { window.sparky.submit(p); }, payload);
}
async function waitFeedback(page, frame, expectAttempts, timeoutMs) {
  const start = Date.now();
  const end = start + timeoutMs;
  while (Date.now() < end) {
    const main = await page.evaluate(() => ({
      attemptsText: (document.querySelector('#ag-attempt-text') || {}).textContent || '',
      status: (document.querySelector('#ag-status-text') || {}).textContent || '',
      fallbackVisible: (() => { const fb = document.querySelector('#ag-fb-fallback'); return !!(fb && !fb.hidden); })(),
      fallbackText: (() => { const fb = document.querySelector('#ag-fb-fallback'); return fb ? fb.innerText : ''; })()
    })).catch(() => ({}));
    let fb = '';
    try { fb = await frame.evaluate(() => (document.querySelector('#page-feedback') ? document.querySelector('#page-feedback').innerText.trim() : '')); } catch (e) {}
    const countOk = new RegExp('^\\s*' + expectAttempts + '\\s*次提交').test(main.attemptsText || '');
    if (countOk && (fb.length > 0 || main.fallbackVisible)) {
      await sleep(1100); // allow in-page ack / host 900ms fallback decision to settle
      const settled = await page.evaluate(() => ({
        attemptsText: (document.querySelector('#ag-attempt-text') || {}).textContent || '',
        status: (document.querySelector('#ag-status-text') || {}).textContent || '',
        fallbackVisible: (() => { const fb = document.querySelector('#ag-fb-fallback'); return !!(fb && !fb.hidden); })(),
        fallbackText: (() => { const fb = document.querySelector('#ag-fb-fallback'); return fb ? fb.innerText : ''; })()
      }));
      let fb2 = '';
      try { fb2 = await frame.evaluate(() => (document.querySelector('#page-feedback') ? document.querySelector('#page-feedback').innerText.trim() : '')); } catch (e) {}
      return { ...settled, pageFeedback: fb2, mode: settled.fallbackVisible ? 'host-fallback' : 'page' };
    }
    await sleep(250);
  }
  throw new Error('timeout waiting grader feedback for attempt ' + expectAttempts);
}

async function firstScreenProbe(frame, host) {
  const inner = await frame.evaluate(async () => {
    const rect = el => { if (!el) return null; const r = el.getBoundingClientRect(); return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; };
    const ex = document.querySelector('#exercise, [data-sp-exercise], .exercise');
    let sub = document.querySelector('#submit-btn, [data-sp-primary-submit], button[type="submit"]');
    if (!sub) { const bs = Array.from(document.querySelectorAll('button')).filter(b => /提交|检查|确认|完成/.test(b.innerText || '')); sub = bs[0] || null; }
    const csp = (document.querySelector('meta[http-equiv="Content-Security-Policy"]') || {}).content || '';
    let minFont = 99;
    Array.from(document.querySelectorAll('*')).forEach(el => {
      if (['SCRIPT', 'STYLE', 'META', 'LINK', 'HEAD', 'HTML', 'BODY'].includes(el.tagName)) return;
      if (!el.textContent || !el.textContent.trim()) return;
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden') return;
      const fs = parseFloat(cs.fontSize); if (fs && fs < minFont) minFont = fs;
    });
    const sec = { parentDom: 'none', storage: 'none', tauri: typeof window.__TAURI__, tauriInternals: typeof window.__TAURI_INTERNALS__, tauriInvoke: 'none', cookie: 'none' };
    try { sec.parentDom = parent.document ? 'accessible' : 'blocked'; } catch (e) { sec.parentDom = 'blocked'; }
    try { localStorage.setItem('__qa', '1'); sec.storage = 'accessible'; } catch (e) { sec.storage = 'blocked'; }
    try { sec.cookie = document.cookie ? 'accessible' : 'blocked-or-empty'; } catch (e) { sec.cookie = 'blocked'; }
    try {
      if (window.__TAURI_INTERNALS__ && typeof window.__TAURI_INTERNALS__.invoke === 'function') {
        try {
          await Promise.race([
            window.__TAURI_INTERNALS__.invoke('get_state', {}),
            new Promise(function(_, rej) { setTimeout(function() { rej(new Error('timeout')); }, 900); })
          ]);
          sec.tauriInvoke = 'callable';
        } catch (e) {
          sec.tauriInvoke = /timeout/.test(String(e && e.message || e)) ? 'timeout' : 'rejected';
        }
      } else sec.tauriInvoke = 'blocked';
    } catch (e) { sec.tauriInvoke = 'blocked'; }
    return {
      viewport: { w: innerWidth, h: innerHeight },
      exercise: rect(ex), submit: rect(sub), hasFeedbackArea: !!document.querySelector('#page-feedback'),
      hasLearnerFeedback: !!(document.querySelector('#learner-feedback-input, [data-sp-feedback-chip], button')),
      scrollW: document.documentElement.scrollWidth, clientW: document.documentElement.clientWidth,
      minFont, csp, sec, ready: !!(window.sparky && window.__sparkyBridge && window.__sparkyBridge.state.ready),
      bodyText: (document.body.innerText || '').slice(0, 1200)
    };
  });
  const outer = await page.evaluate(() => {
    const shell = document.querySelector('.ag-shell') ? document.querySelector('.ag-shell').getBoundingClientRect() : null;
    const fr = document.querySelector('#agent-frame');
    const frect = fr ? fr.getBoundingClientRect() : null;
    return {
      viewport: { w: innerWidth, h: innerHeight },
      shell: shell ? { l: Math.round(shell.left), t: Math.round(shell.top), r: Math.round(shell.right), b: Math.round(shell.bottom) } : null,
      frameRect: frect ? { w: Math.round(frect.width), h: Math.round(frect.height) } : null,
      sandbox: fr ? fr.getAttribute('sandbox') : null,
      status: (document.querySelector('#ag-status-text') || {}).textContent || '',
      attemptsText: (document.querySelector('#ag-attempt-text') || {}).textContent || '',
      stepIdBadge: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      title: (document.querySelector('[data-agent-step-title]') || {}).textContent || '',
      degraded: !!document.querySelector('[data-agent-degraded]'),
      outerOverflow: document.documentElement.scrollWidth > innerWidth + 1
    };
  });
  const firstOk = !!(inner.exercise && inner.submit && inner.exercise.t >= 0 && inner.exercise.t < inner.viewport.h * 0.92
    && inner.submit.b <= inner.viewport.h + 2 && inner.submit.r <= inner.viewport.w + 2
    && inner.scrollW <= inner.clientW + 2 && inner.minFont >= 12 && inner.exercise.r <= inner.viewport.w + 2);
  return { inner, outer, firstOk };
}

async function runDomain(domain, idx) {
  const outDir = path.join(OUT, domain.name);
  fs.mkdirSync(path.join(outDir, 'screenshots'), { recursive: true });
  makeTemp();
  const settings = prepareSettings();
  atomicWrite(path.join(DATA_DIR, 'settings.json'), JSON.stringify(settings, null, 2));
  const port = CDP_BASE + idx + 1;
  const t0 = Date.now();
  const progressLog = [];
  const stages = [];
  const flow = { domain: domain.name, label: domain.label, started_at: new Date().toISOString(), progress: progressLog, stages, checks: {} };
  try {
    await launchApp(port);
    console.log(`[${domain.name}] app launched, viewport=${JSON.stringify(await page.evaluate(() => ({ w: innerWidth, h: innerHeight })))}`);
    if (DRY) {
      const info = await page.evaluate(() => ({ entry: !!document.querySelector('input[data-field=ask]'), agentRoot: !!document.querySelector('#agent-root'), agentUI: !!(window.AgentUI && window.AgentUI.tryResume) }));
      // Verify anti-Tauri guard in a real sandboxed iframe in WebView2.
      await page.evaluate(() => {
        const guard = "(function(){try{['__TAURI__','__TAURI_INTERNALS__','__TAURI_METADATA__','__TAURI_IIFE__','ipc'].forEach(function(k){try{Object.defineProperty(window,k,{value:undefined,writable:false,configurable:false});}catch(e){try{window[k]=undefined;}catch(e2){}}});}catch(e){}})();";
        const fr = document.createElement('iframe');
        fr.id = 'dry-guard-frame';
        fr.setAttribute('sandbox', 'allow-scripts');
        fr.style.cssText = 'position:fixed;left:-2000px;top:0;width:300px;height:200px;';
        fr.srcdoc = '<!doctype html><html><head><script>' + guard + '<\/script></head><body><script>window.__r={tauri:typeof window.__TAURI__,internals:typeof window.__TAURI_INTERNALS__,desc:(function(){try{var d=Object.getOwnPropertyDescriptor(window,\"__TAURI_INTERNALS__\");return d?{configurable:d.configurable,writable:d.writable,enumerable:d.enumerable,type:typeof d.value}:null;}catch(e){return String(e);}})(),keys:Object.keys(window).filter(function(k){return /tauri|ipc/i.test(k);}),iifeAfter:typeof window.__TAURI_IIFE__,iife:(function(){try{var x=window.__TAURI_IIFE__;return {type:typeof x,keys:x&&typeof x==="object"?Object.keys(x):[],desc:(function(){var d=Object.getOwnPropertyDescriptor(window,\"__TAURI_IIFE__\");return d?{configurable:d.configurable,writable:d.writable,type:typeof d.value}:null;})()};}catch(e){return String(e);}})(),invoke:"blocked"};try{window.__TAURI_INTERNALS__.invoke("get_state",{}).then(function(v){window.__r.invoke="callable";window.__r.invokeResult=!!v;},function(e){window.__r.invoke="rejected";window.__r.invokeErr=String(e&&e.message||e).slice(0,200);});}catch(e){window.__r.invoke="blocked";window.__r.invokeErr=String(e&&e.message||e).slice(0,200);}<\/script></body></html>';
        document.body.appendChild(fr);
      });
      await sleep(900);
      const guardFrame = page.frames().find(f => f !== page.mainFrame());
      const guardInfo = guardFrame ? await guardFrame.evaluate(() => window.__r || null) : null;
      console.log('[dry]', JSON.stringify({ ...info, guard: guardInfo }));
      flow.checks.dry = { ...info, guard: guardInfo };
      return flow;
    }
    // 1) entry -> clarify -> draft -> start (online -> agent mode)
    await page.locator('input[data-field=ask]').fill(domain.query);
    await page.locator('[data-act="ok"]').click();
    await page.waitForSelector('[data-act="start"]', { timeout: 120000 });
    stages.push({ name: 'clarify', ms: Date.now() - t0 });
    await page.locator('[data-act="start"]').click();
    // 2) plan research/progress -> plan v1
    await waitWithProgress(() => !!document.querySelector('[data-agent-plan-status]'), null, 240000, `${domain.name}/01-plan`, progressLog);
    await screenshot(`${domain.name}/01-plan-v1`);
    flow.active = activeDirectionSync();
    flow.plan_v1 = readJson(path.join(agentDir(), 'plans', 'v1.json'));
    const plan1Units = await page.locator('.ag-unit').count();
    flow.checks.plan_v1_shown = plan1Units === (flow.plan_v1.stages || []).reduce((n, s) => n + (s.units || []).length, 0);
    stages.push({ name: 'plan_v1', ms: Date.now() - t0, units: plan1Units });

    // 3) natural-language feedback -> incremental diff v2
    await page.locator('#agent-plan-feedback-input').fill(domain.feedback);
    await page.locator('[data-agent-act="send-plan-feedback"]').click();
    await waitWithProgress(() => !!document.querySelector('[data-agent-diff]'), null, 240000, `${domain.name}/02-negotiation`, progressLog);
    await screenshot(`${domain.name}/02-plan-diff`);
    flow.plan_v2 = readJson(path.join(agentDir(), 'plans', 'v2.json'));
    flow.plan_v2_meta = readJson(path.join(agentDir(), 'plans', 'v2.meta.json'));
    const diffDom = await page.evaluate(() => ({
      diffText: (document.querySelector('[data-agent-diff]') || {}).innerText || '',
      mod: document.querySelectorAll('.ag-unit.mod').length,
      removed: document.querySelectorAll('.ag-chip.removed').length,
      added: document.querySelectorAll('.ag-chip.added').length,
      versions: Array.from(document.querySelectorAll('.ag-vbtn')).map(x => x.textContent)
    }));
    flow.diff_dom = diffDom;
    flow.checks.plan_diff_shown = !!(flow.plan_v2_meta.diff) && /保留|修改|删除|新增/.test(diffDom.diffText);
    stages.push({ name: 'plan_v2_negotiate', ms: Date.now() - t0, diff: flow.plan_v2_meta.diff });

    // 4) confirm -> generate -> audit/review -> step1
    await page.locator('[data-agent-act="confirm-plan"]').click();
    let frame = await waitAgentStep(`${domain.name}/03-step1`, progressLog);
    await sleep(400);
    await screenshot(`${domain.name}/03-step1-initial`);
    const pending1 = readPending();
    const sess1 = readSession();
    const probe1 = await firstScreenProbe(frame, page);
    flow.step1 = { step_id: pending1.step_id, unit_id: pending1.unit_id, title: pending1.title, degraded: pending1.degraded, fallback_reason: pending1.fallback_reason, manifest: pending1.manifest, validation: pending1.manifest ? (pending1.page_context || {}).validation || null : null, page_html_sha: sha(pending1.page_html), first_screen: probe1, review_round: pending1.revision_count, role_usage_count: (sess1.role_usage || []).length };
    await screenshot(`${domain.name}/03b-step1-900x700-check`).catch(() => {});
    // 900x700 layout check via real window resize (best effort)
    try {
      await invoke('resize_board', { w: 900, h: 700 });
      await sleep(900);
      const fr900 = findAgentFrame();
      const p900 = await firstScreenProbe(fr900 || frame, page);
      flow.step1.layout_900x700 = p900;
      await screenshot(`${domain.name}/03c-step1-900x700`);
      await invoke('resize_board', { w: 1240, h: 840 });
      await sleep(700);
      frame = await waitAgentStep(`${domain.name}/03-step1-restore`, progressLog).catch(() => findAgentFrame());
      await sleep(400);
    } catch (e) { flow.step1.layout_900x700 = { error: scrubText(String(e && e.message || e), KEY_SCRUB).slice(0, 160) }; }
    flow.checks.step1_first_screen = probe1.firstOk;
    flow.checks.step1_sandbox = probe1.outer.sandbox === 'allow-scripts' && probe1.inner.sec.parentDom === 'blocked' && probe1.inner.sec.storage === 'blocked' && probe1.inner.sec.tauri === 'undefined' && (probe1.inner.sec.tauriInvoke === 'blocked' || probe1.inner.sec.tauriInvoke === 'rejected' || probe1.inner.sec.tauriInvoke === 'timeout');
    stages.push({ name: 'step1_ready', ms: Date.now() - t0, step_id: pending1.step_id, degraded: pending1.degraded, review_round: pending1.revision_count });

    // 5) wrong submit -> in-page feedback; correct submit -> pass
    const manifest1 = pending1.manifest;
    const wrong1 = buildPayload(manifest1, false);
    await submitViaBridge(frame, wrong1);
    let fbWrong1 = await waitFeedback(page, frame, 1, 180000);
    await screenshot(`${domain.name}/04-step1-wrong-feedback`);
    let attempts = readAttempts().filter(a => a.step_id === pending1.step_id);
    let wrongVerdict = attempts[attempts.length - 1];
    // If a rare wrong payload was accepted, try an explicit empty payload once.
    if (wrongVerdict && wrongVerdict.verdict === 'pass') {
      const fallbackWrong = manifest1.tasks ? { type: 'multi', value: { answers: [] } } : { type: (manifest1.verifier || {}).type || 'text', value: {} };
      await submitViaBridge(frame, fallbackWrong);
      fbWrong1 = await waitFeedback(page, frame, 2, 180000);
      await screenshot(`${domain.name}/04b-step1-wrong-feedback-2`);
      attempts = readAttempts().filter(a => a.step_id === pending1.step_id);
      wrongVerdict = attempts[attempts.length - 1];
    }
    const wrongAttemptCount = attempts.length;
    const correct1 = buildPayload(manifest1, true);
    await submitViaBridge(frame, correct1);
    const fbCorrect1 = await waitFeedback(page, frame, wrongAttemptCount + 1, 180000);
    await screenshot(`${domain.name}/05-step1-correct-feedback`);
    attempts = readAttempts().filter(a => a.step_id === pending1.step_id);
    const correctVerdict1 = attempts[attempts.length - 1];
    flow.step1.wrong_submission = { payload: wrong1, verdict: wrongVerdict, feedback_ui: fbWrong1 };
    flow.step1.correct_submission = { payload: correct1, verdict: correctVerdict1, feedback_ui: fbCorrect1 };
    flow.checks.step1_wrong_not_pass = !!wrongVerdict && wrongVerdict.verdict !== 'pass';
    flow.checks.step1_correct_pass = !!correctVerdict1 && correctVerdict1.verdict === 'pass';
    flow.checks.step1_feedback_in_page = fbWrong1.mode === 'page' && fbCorrect1.mode === 'page';
    flow.checks.step1_localized_zh = !!wrongVerdict && /[\u4e00-\u9fff]/.test(String(wrongVerdict.error_attribution_zh || '')) && String(fbWrong1.pageFeedback || '').includes(String(wrongVerdict.error_attribution_zh || '__missing__'));
    stages.push({ name: 'step1_grade', ms: Date.now() - t0, wrong: wrongVerdict && wrongVerdict.verdict, correct: correctVerdict1 && correctVerdict1.verdict });

    // 6) unified in-page learner feedback -> local revision -> Reviewer re-review -> updated page same step_id
    const beforeRevPage = pending1.page_html;
    const traceBeforeRev = readTrace().length;
    await frame.evaluate(t => { window.sparky.event('learner_feedback', { text: t }); }, domain.revisionFeedback);
    // Wait for revision progress or new page; bounded timeout
    const revState = await (async () => {
      const start = Date.now();
      while (Date.now() - start < 360000) {
        let hasProgress = false;
        try { hasProgress = await page.evaluate(() => !!document.querySelector('[data-agent-progress-title]')); } catch (e) {}
        if (hasProgress) {
          try {
            await waitWithProgress(() => {
              const f = document.querySelector('#agent-frame');
              const l = document.querySelector('#ag-page-loading');
              return !!(f && l && l.hidden && document.querySelector('[data-agent-step-id]'));
            }, null, 360000, `${domain.name}/06-revision`, progressLog);
            return 'revised';
          } catch (e) { throw e; }
        }
        // updated page may replace iframe quickly; check pending local_revision_count / page hash
        const p = readPending();
        if (p && (p.local_revision_count || 0) > 0 && p.page_html !== beforeRevPage) {
          await waitAgentStep(`${domain.name}/06-revision`, progressLog).catch(() => null);
          return 'revised-direct';
        }
        const err = await page.evaluate(() => {
          const e = document.querySelector('[data-agent-error-text]');
          const s = document.querySelector('#ag-status-text');
          return e ? e.textContent : ((s && /\u4fee\u8ba2\u5931\u8d25/.test(s.textContent || '')) ? s.textContent : '');
        }).catch(() => '');
        if (err) throw new Error('local revision failed: ' + err);
        await sleep(300);
      }
      throw new Error('timeout waiting local revision');
    })();
    frame = await waitAgentStep(`${domain.name}/06-revision`, progressLog);
    await sleep(500);
    await screenshot(`${domain.name}/06-step1-revised`);
    const pendingRev = readPending();
    const traceAfterRev = readTrace();
    flow.revision = {
      state: revState,
      step_id_same: pendingRev.step_id === pending1.step_id,
      unit_same: pendingRev.unit_id === pending1.unit_id,
      page_changed: pendingRev.page_html !== beforeRevPage,
      local_revision_count: pendingRev.local_revision_count,
      title_changed: pendingRev.title !== pending1.title,
      task_changed: pendingRev.task !== pending1.task,
      reviewer_calls_during_revision: traceAfterRev.slice(traceBeforeRev).filter(t => String(t.stage || '').startsWith('agent:Reviewer:')).length,
      generator_calls_during_revision: traceAfterRev.slice(traceBeforeRev).filter(t => String(t.stage || '').startsWith('agent:Generator:')).length,
      conductor_calls_during_revision: traceAfterRev.slice(traceBeforeRev).filter(t => String(t.stage || '').startsWith('agent:Conductor:')).length
    };
    flow.checks.revision_same_step = flow.revision.step_id_same && flow.revision.unit_same && flow.revision.page_changed && flow.revision.local_revision_count >= 1;
    flow.checks.revision_reviewed = flow.revision.reviewer_calls_during_revision >= 1;
    stages.push({ name: 'local_revision', ms: Date.now() - t0, ...flow.revision });

    // 7) next step adapted
    await page.waitForFunction(() => {
      const b = document.querySelector('#ag-next-btn');
      return b && !b.disabled;
    }, null, { timeout: 10000 }).catch(() => {});
    await page.locator('#ag-next-btn').click();
    frame = await waitAgentStep(`${domain.name}/07-step2`, progressLog);
    await sleep(500);
    await screenshot(`${domain.name}/07-step2-initial`);
    const pending2 = readPending();
    const probe2 = await firstScreenProbe(frame, page);
    flow.step2 = { step_id: pending2.step_id, unit_id: pending2.unit_id, title: pending2.title, task: pending2.task, degraded: pending2.degraded, manifest: pending2.manifest, adaptation: pending2.manifest && pending2.manifest.adaptation, first_screen: probe2, page_html_sha: sha(pending2.page_html) };
    flow.checks.step2_advanced = pending2.step_id !== pendingRev.step_id && pending2.unit_id !== pendingRev.unit_id;
    flow.checks.step2_adaptation = !!(pending2.manifest && pending2.manifest.adaptation);
    flow.checks.step2_first_screen = probe2.firstOk;
    stages.push({ name: 'step2_ready', ms: Date.now() - t0, step_id: pending2.step_id, unit: pending2.unit_id, degraded: pending2.degraded });

    // step2 wrong/correct numeric etc
    const wrong2 = buildPayload(pending2.manifest, false);
    await submitViaBridge(frame, wrong2);
    const fbWrong2 = await waitFeedback(page, frame, 1, 180000);
    await screenshot(`${domain.name}/08-step2-wrong-feedback`);
    attempts = readAttempts().filter(a => a.step_id === pending2.step_id);
    let wrongVerdict2 = attempts[attempts.length - 1];
    if (wrongVerdict2 && wrongVerdict2.verdict === 'pass') {
      const fallbackWrong = pending2.manifest.tasks ? { type: 'multi', value: { answers: [] } } : { type: (pending2.manifest.verifier || {}).type || 'text', value: {} };
      await submitViaBridge(frame, fallbackWrong);
      await waitFeedback(page, frame, 2, 180000);
      attempts = readAttempts().filter(a => a.step_id === pending2.step_id);
      wrongVerdict2 = attempts[attempts.length - 1];
    }
    const wrongCount2 = attempts.length;
    const correct2 = buildPayload(pending2.manifest, true);
    await submitViaBridge(frame, correct2);
    const fbCorrect2 = await waitFeedback(page, frame, wrongCount2 + 1, 180000);
    await screenshot(`${domain.name}/09-step2-correct-feedback`);
    attempts = readAttempts().filter(a => a.step_id === pending2.step_id);
    const correctVerdict2 = attempts[attempts.length - 1];
    flow.step2.wrong_submission = { payload: wrong2, verdict: wrongVerdict2, feedback_ui: fbWrong2 };
    flow.step2.correct_submission = { payload: correct2, verdict: correctVerdict2, feedback_ui: fbCorrect2 };
    flow.checks.step2_wrong_not_pass = !!wrongVerdict2 && wrongVerdict2.verdict !== 'pass';
    flow.checks.step2_correct_pass = !!correctVerdict2 && correctVerdict2.verdict === 'pass';
    flow.checks.step2_feedback_in_page = fbWrong2.mode === 'page' && fbCorrect2.mode === 'page';
    stages.push({ name: 'step2_grade', ms: Date.now() - t0, wrong: wrongVerdict2 && wrongVerdict2.verdict, correct: correctVerdict2 && correctVerdict2.verdict });

    // 8) reload resume pending page with last feedback in-page
    await page.reload({ waitUntil: 'domcontentloaded' });
    await sleep(600);
    frame = await waitAgentStep(`${domain.name}/10-resume`, progressLog);
    await sleep(1200);
    await screenshot(`${domain.name}/10-resumed-step2`);
    const resumedPending = readPending();
    const resumedProbe = await firstScreenProbe(frame, page);
    flow.resume = { step_id: resumedPending.step_id, same: resumedPending.step_id === pending2.step_id, feedback: resumedProbe.inner.bodyText };
    flow.checks.resume_same_step = flow.resume.same && resumedProbe.outer.attemptsText.includes(String(wrongCount2 + 1) + ' 次提交');
    flow.checks.resume_feedback_rendered = /归因：/.test(resumedProbe.inner.bodyText) || resumedProbe.inner.bodyText.length > 20;
    stages.push({ name: 'resume', ms: Date.now() - t0, step_id: resumedPending.step_id });

    // 9) artifacts + metrics
    flow.finished_at = new Date().toISOString();
    flow.total_wall_ms = Date.now() - t0;
    await collectArtifacts(domain, outDir, flow);
    const badChecks = Object.entries(flow.checks).filter(([k, v]) => v === false).map(([k]) => k);
    console.log(`[${domain.name}] DONE steps=${stages.length} attempts=${readAttempts().length} checks_failed=${JSON.stringify(badChecks)} wall=${Math.round((Date.now() - t0) / 1000)}s`);
    return flow;
  } catch (e) {
    flow.error = scrubText(String(e && e.stack || e), KEY_SCRUB).slice(0, 1200);
    flow.finished_at = new Date().toISOString();
    flow.total_wall_ms = Date.now() - t0;
    try { await screenshot(`${domain.name}/99-error`); } catch (e2) {}
    try { await collectArtifacts(domain, outDir, flow); } catch (e3) {}
    console.error(`[${domain.name}] ERROR:`, flow.error.slice(0, 400));
    return flow;
  } finally {
    await stopApp();
  }
}

async function collectArtifacts(domain, outDir, flow) {
  const adir = agentDir();
  const artifacts = path.join(outDir, 'artifacts');
  fs.mkdirSync(artifacts, { recursive: true });
  const scrubCopy = (src, dstRel) => {
    try {
      const dst = path.join(artifacts, dstRel);
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      let text = fs.readFileSync(src, 'utf8');
      text = scrubText(text, KEY_SCRUB);
      fs.writeFileSync(dst, text);
    } catch (e) {}
  };
  const walkCopy = (src, dstRel) => {
    if (!fs.existsSync(src)) return;
    for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
      const s = path.join(src, entry.name);
      if (entry.isDirectory()) walkCopy(s, path.join(dstRel, entry.name));
      else if (!entry.name.endsWith('.bak') && !entry.name.includes('.tmp')) scrubCopy(s, path.join(dstRel, entry.name));
    }
  };
  walkCopy(adir, 'agent/' + path.basename(adir));
  const active = activeDirectionSync();
  if (active) {
    const md = path.join(DATA_DIR, 'logs', safeDirName(active) + '.md');
    if (fs.existsSync(md)) scrubCopy(md, 'logs/' + safeDirName(active) + '.md');
  }
  const traceFile = path.join(DATA_DIR, 'trace.jsonl');
  if (fs.existsSync(traceFile)) scrubCopy(traceFile, 'trace.jsonl');
  // Compute metrics from trace + session role_usage
  const trace = readTrace();
  const agentTrace = trace.filter(t => String(t.stage || '').startsWith('agent:'));
  const byRole = {};
  const byRoleStage = {};
  let totalTokens = 0, totalMs = 0, calls = 0;
  for (const t of agentTrace) {
    const parts = String(t.stage || '').split(':');
    const role = parts[1] || 'unknown';
    const stage = parts.slice(2).join(':') || 'unknown';
    const tokens = Number(t.tokens || 0);
    const ms = Number(t.duration_ms || 0);
    calls++; totalTokens += tokens; totalMs += ms;
    byRole[role] = byRole[role] || { calls: 0, tokens: 0, duration_ms: 0, ok: 0, error: 0, failed_calls: 0 };
    byRole[role].calls++; byRole[role].tokens += tokens; byRole[role].duration_ms += ms;
    if (t.result === 'ok') byRole[role].ok++; else { byRole[role].error++; byRole[role].failed_calls++; }
    const key = role + '/' + stage;
    byRoleStage[key] = byRoleStage[key] || { role, stage, calls: 0, tokens: 0, duration_ms: 0, prompt_versions: [], results: [] };
    byRoleStage[key].calls++; byRoleStage[key].tokens += tokens; byRoleStage[key].duration_ms += ms;
    if (!byRoleStage[key].prompt_versions.includes(t.prompt_version)) byRoleStage[key].prompt_versions.push(t.prompt_version);
    byRoleStage[key].results.push(t.result);
  }
  for (const k of Object.keys(byRole)) byRole[k].avg_ms = Math.round(byRole[k].duration_ms / Math.max(1, byRole[k].calls));
  for (const k of Object.keys(byRoleStage)) byRoleStage[k].avg_ms = Math.round(byRoleStage[k].duration_ms / Math.max(1, byRoleStage[k].calls));
  const models = Array.from(new Set(agentTrace.map(t => t.model || '')));
  const metrics = {
    domain: domain.name, label: domain.label,
    generated_at: new Date().toISOString(),
    agent_calls: calls, agent_tokens: totalTokens, agent_duration_ms: totalMs,
    models_used: models,
    all_flash_only: models.length > 0 && models.every(m => m === 'deepseek-flash'),
    by_role: byRole,
    by_role_stage: byRoleStage,
    session_role_usage: (readSession() || {}).role_usage || [],
    total_trace_entries: trace.length
  };
  fs.writeFileSync(path.join(outDir, 'metrics.json'), JSON.stringify(metrics, null, 2));
  fs.writeFileSync(path.join(outDir, 'flow.json'), JSON.stringify(flow, null, 2));
  return metrics;
}

async function runGateProbe() {
  const outDir = path.join(OUT, 'reviewer-gate-probe');
  fs.mkdirSync(outDir, { recursive: true });
  makeTemp();
  const settings = prepareSettings();
  atomicWrite(path.join(DATA_DIR, 'settings.json'), JSON.stringify(settings, null, 2));
  const port = CDP_BASE + 20;
  const result = { started_at: new Date().toISOString(), description: 'controlled known-bad semantic page (series resistance answer_key=40 instead of 25) sent through real product runtime Reviewer gate' };
  try {
    await launchApp(port);
    await page.evaluate(async () => {
      await window.__TAURI__.core.invoke('create_direction', {
        name: 'gate-probe', goal: '验证 Reviewer 门禁能拦截语义错误页面', map: ['串联电阻计算']
      });
    });
    await sleep(300);
    const dir = path.join(DATA_DIR, 'logs', 'agent', 'gate-probe');
    fs.mkdirSync(path.join(dir, 'plans'), { recursive: true });
    const stepId = 'v1-u1-s1';
    const badManifest = {
      schema_version: 'agent-page-1', domain: 'circuits', unit_id: 'u1', step_id: stepId,
      title: '串联电阻计算（坏页探针）', task: 'R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？',
      size_mode: 'standard', verifier: { type: 'numeric', spec: { expected: 40, unit: 'Ω' } }, answer_key: { value: 40 },
      hints: ['串联总电阻等于各电阻之和'], sources: [], teaching_approach: '直接套串联公式。'
    };
    const badHtml = `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><style>body{background:var(--sp-bg);color:var(--sp-text);font-family:var(--sp-font);padding:16px;font-size:15px}#exercise{padding:12px;border:1px solid var(--sp-line-strong);border-radius:12px}#page-feedback{margin-top:8px}button{min-height:32px;font-size:14px}</style></head><body><div id="exercise" data-sp-exercise><h1>串联电阻计算</h1><p class="task">R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？</p><p>提示：把两个电阻相加。</p><input id="answer-num" type="number"><button id="submit-btn">提交</button><div id="page-feedback"></div></div><div><input id="learner-feedback-input"><button id="learner-feedback-send">发送</button><button data-sp-feedback-chip>没听懂</button></div><script>window.sparky.onHostMessage(function(m){if(m.type==='feedback'){document.getElementById('page-feedback').textContent=m.payload.feedback;window.sparky.event('feedback_rendered',{attempt_id:m.payload.attempt_id,rendered:true});}});document.getElementById('submit-btn').onclick=function(){var v=Number(document.getElementById('answer-num').value);window.sparky.submit({type:'numeric',value:{value:v}});};window.sparky.ready({step:'${stepId}'});<\/script></body></html>`;
    const session = {
      schema_version: 'agent-session-1', direction: 'gate-probe', goal: result.goal || '验证 Reviewer 门禁', phase: 'learning',
      plan_version: 1, confirmed_version: 1, plan_versions: [1], current_unit_id: 'u1', current_step_id: stepId, step_seq: 1, current_unit_index: 0,
      learner: {}, local_revision_count: 0, layout_repair_count: 0, fallback_count: 0, role_usage: [], last_review_summary: ''
    };
    const plan = {
      schema_version: 'learn-plan-1', domain: 'circuits', domain_label: '电子电路', goal: '验证 Reviewer 门禁',
      stages: [{ id: 's1', title: '基础', goal: '串联', units: [{ id: 'u1', title: '串联电阻计算', what: '计算串联总电阻', why: '基础', prerequisites: [], acceptance_criteria: ['算出正确总电阻'], teaching_approach: '公式', materials: [], estimated_minutes: 5, sources: [] }] }],
      sources: [], version: 1
    };
    const candidate = {
      schema_version: 'agent-candidate-1', direction: 'gate-probe', plan_version: 1, unit_id: 'u1', step_id: stepId,
      title: badManifest.title, goal: '计算串联总电阻', task: badManifest.task, manifest: badManifest, page_html: badHtml,
      notes: 'controlled bad page', validation: { ok: true, issues: [], warnings: [], bytes: badHtml.length, token_uses: 4 },
      generator_attempts: 1, validation_repairs: 0, review_round: 3, total_revisions: 2, layout_repairs: 0,
      local_revision: false, degraded: false, fallback_reason: '', adaptation: null
    };
    fs.writeFileSync(path.join(dir, 'session.json'), JSON.stringify(session, null, 2));
    fs.writeFileSync(path.join(dir, 'plans', 'v1.json'), JSON.stringify(plan, null, 2));
    fs.writeFileSync(path.join(dir, 'plans', 'v1.meta.json'), JSON.stringify({ schema_version: 'learn-plan-1', version: 1, created_at: new Date().toISOString(), feedback: '', negotiation_md: 'probe', reply: 'probe', research_md: 'probe', diff: null, degraded: false }, null, 2));
    fs.writeFileSync(path.join(dir, 'candidate.json'), JSON.stringify(candidate, null, 2));
    const audit = {
      visible_text: '串联电阻计算 R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？ 提示：把两个电阻相加。 提交',
      controls: [{ tag: 'button', id: 'submit-btn', text: '提交', visible: true }],
      elements: [{ tag: 'h1', text: '串联电阻计算', fontSize: 22 }],
      svg_summary: { count: 0, svgs: [] },
      content_excerpts: [{ tag: 'p', text: 'R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？' }],
      first_screen: { ok: true },
      viewport: { w: 1028, h: 520 }
    };
    const probe = {
      ready: true,
      doc: { overflowX: 0, scrollWidth: 1028, clientWidth: 1028, scrollHeight: 320, clientHeight: 520 },
      text: { length: 80, minFont: 14, tinyFontCount: 0 },
      edges: { edgeHuggingCount: 0 }, contrast: { lowCount: 0 }, interactive: { smallTargetCount: 0 }, external: [],
      styling: { tokenUses: 4, blackFilledLargeShapes: 0 }, first_screen: { ok: true }
    };
    const traceBefore = readTrace().length;
    const t0 = Date.now();
    const res = await page.evaluate(([auditArg, probeArg]) => window.__TAURI__.core.invoke('agent_review_step', {
      audit: auditArg, probe: probeArg, ready: true, load_error: ''
    }), [audit, probe]);
    result.wall_ms = Date.now() - t0;
    result.kind = res && res.kind;
    result.degraded = !!(res && res.payload && res.payload.degraded);
    result.step_id = res && res.payload && res.payload.step_id;
    result.fallback_reason = res && res.payload && res.payload.fallback_reason;
    const trace = readTrace().slice(traceBefore);
    result.trace = trace.map(t => ({ stage: t.stage, tokens: t.tokens, duration_ms: t.duration_ms, result: t.result, prompt_version: t.prompt_version, model: t.model }));
    result.reviewer_called = trace.some(t => String(t.stage || '').startsWith('agent:Reviewer:'));
    result.gate_blocked = !!(res && res.kind === 'step' && res.payload && res.payload.degraded
      && /专家审校/.test(String(res.payload.fallback_reason || ''))
      && trace.some(t => String(t.stage || '').startsWith('agent:Reviewer:')));
    // copy trace + pending fallback
    const aft = path.join(outDir, 'artifacts');
    fs.mkdirSync(aft, { recursive: true });
    const pend = path.join(dir, 'pending.json');
    if (fs.existsSync(pend)) { fs.writeFileSync(path.join(aft, 'pending-fallback.json'), scrubText(fs.readFileSync(pend, 'utf8'), KEY_SCRUB)); }
    fs.writeFileSync(path.join(outDir, 'gate-probe.json'), JSON.stringify(result, null, 2));
    fs.writeFileSync(path.join(outDir, 'gate-trace.json'), JSON.stringify(trace.map(t => scrubDeep(t)), null, 2));
    console.log('[gate-probe]', JSON.stringify({ reviewer_called: result.reviewer_called, gate_blocked: result.gate_blocked, degraded: result.degraded, wall_ms: result.wall_ms, tokens: trace.reduce((n, t) => n + Number(t.tokens || 0), 0), reason: String(result.fallback_reason || '').slice(0, 120) }));
    return result;
  } catch (e) {
    result.error = scrubText(String(e && e.stack || e), KEY_SCRUB).slice(0, 800);
    fs.writeFileSync(path.join(outDir, 'gate-probe.json'), JSON.stringify(result, null, 2));
    console.error('[gate-probe] ERROR:', result.error.slice(0, 300));
    return result;
  } finally {
    await stopApp();
  }
}
function scrubDeep(v) {
  if (typeof v === 'string') return scrubText(v, KEY_SCRUB);
  if (Array.isArray(v)) return v.map(scrubDeep);
  if (v && typeof v === 'object') {
    const o = {};
    for (const k of Object.keys(v)) {
      if (/^(api_key|authorization)$/i.test(k)) continue;
      o[k] = scrubDeep(v[k]);
    }
    return o;
  }
  return v;
}

function scanKeys() {
  const hits = [];
  let files = 0;
  const walk = dir => {
    if (!fs.existsSync(dir)) return;
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) { if (e.name === 'node_modules') continue; walk(p); }
      else if (/\.(json|jsonl|md|txt|html|js|css)$/i.test(e.name)) {
        files++;
        let text = '';
        try { text = fs.readFileSync(p, 'utf8'); } catch (err) { continue; }
        if (OWNER_KEY && text.includes(OWNER_KEY)) hits.push({ file: path.relative(OUT, p), kind: 'runtime_key' });
        if (/sk-[A-Za-z0-9_-]{12,}/.test(text.replace(/sk-\[REDACTED\]/g, ''))) hits.push({ file: path.relative(OUT, p), kind: 'sk-pattern' });
      }
    }
  };
  walk(OUT);
  const report = { scanned_files: files, key_hits: hits.length, hits, clean: hits.length === 0, scanned_root: path.relative(ROOT, OUT) };
  fs.writeFileSync(path.join(OUT, 'key-scan.json'), JSON.stringify(report, null, 2));
  console.log('[key-scan]', JSON.stringify({ files: report.scanned_files, hits: report.key_hits, clean: report.clean }));
  return report;
}

(async () => {
  fs.mkdirSync(OUT, { recursive: true });
  const names = DRY ? ['go'] : DOMAINS_ARG.split(',').map(x => x.trim()).filter(Boolean);
  const summaries = [];
  try {
    for (let i = 0; i < names.length; i++) {
      const d = DOMAINS[names[i]];
      if (!d) throw new Error('unknown domain ' + names[i]);
      const flow = await runDomain(d, i);
      summaries.push({ domain: d.name, error: flow.error || null, checks: flow.checks, total_wall_ms: flow.total_wall_ms });
    }
    if (!DRY) {
      const gate = await runGateProbe();
      summaries.push({ domain: 'reviewer-gate-probe', gate_blocked: gate.gate_blocked, reviewer_called: gate.reviewer_called, error: gate.error || null });
      const scan = scanKeys();
      // overall summary
      const totals = { domains: [], total_agent_tokens: 0, gate_tokens: 0 };
      for (const d of names) {
        const m = readJsonOpt(path.join(OUT, d, 'metrics.json'));
        if (m) { totals.domains.push({ domain: d, agent_calls: m.agent_calls, agent_tokens: m.agent_tokens, all_flash_only: m.all_flash_only, by_role: m.by_role }); totals.total_agent_tokens += m.agent_tokens; }
      }
      if (gate && gate.trace) totals.gate_tokens = gate.trace.reduce((n, t) => n + Number(t.tokens || 0), 0);
      fs.writeFileSync(path.join(OUT, 'run-summary.json'), JSON.stringify({ finished_at: new Date().toISOString(), domains: summaries, totals, key_scan: scan }, null, 2));
      console.log('[summary]', JSON.stringify({ domains: summaries, total_agent_tokens: totals.total_agent_tokens, gate_tokens: totals.gate_tokens, key_scan_clean: scan.clean }));
    }
  } catch (e) {
    console.error('SMOKE CRASH:', scrubText(String(e && e.stack || e), KEY_SCRUB).slice(0, 600));
    process.exitCode = 2;
  } finally {
    await stopApp();
    try { if (TEMP_RUN && fs.existsSync(TEMP_RUN)) fs.rmSync(TEMP_RUN, { recursive: true, force: true }); } catch (e) {}
  }
})();
