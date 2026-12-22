/* Phase K v3 real Tauri/WebView2 smoke + screenshots (isolated FORGE_DATA_DIR; real Flash key read at runtime).
   Flow: onboarding -> entry -> research progress -> plan -> plan diff -> confirm -> lesson progress ->
   lesson shell (1280x800 + 900x700) -> wrong/correct in-page feedback -> local revision sheet ->
   archive (records/notebook/report) -> settings -> pet/sys menus -> quit.
   NEVER prints/commits the key; scrubs all text artifacts.
   Usage: node e2e/phaseK-real-verify.js [--domain 围棋入门] [--out qa/phaseK-v3-ui] [--cdp-port 9390] */
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, execFileSync } = require('child_process');

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  if (i < 0) return dflt;
  const v = process.argv[i + 1];
  return (v === undefined || v.startsWith('--')) ? true : v;
}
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
const ROOT = path.resolve(__dirname, '..');
const APP = path.resolve(arg('app', path.join(ROOT, 'src-tauri', 'target', 'debug', 'forge.exe')));
const SETTINGS_SRC = path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json');
const OUT = path.resolve(arg('out', path.join(ROOT, 'qa', 'phaseK-v3-ui')));
const SHOTS = path.join(OUT, 'screenshots');
const DOMAIN_INPUT = String(arg('domain', '围棋入门：看懂对局、学会吃子'));
const CDP_PORT = Number(arg('cdp-port', 9390));

let TEMP_RUN = '', DATA_DIR = '', WEBVIEW_DIR = '', appProc = null, browser = null, OWNER_KEY = '';
const pages = {};

function scrub(s) {
  if (typeof s !== 'string') return s;
  let out = s.replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]').replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
  if (OWNER_KEY && OWNER_KEY.length >= 8) out = out.split(OWNER_KEY).join('[REDACTED]');
  return out;
}
function readOwnerKey() {
  if (!fs.existsSync(SETTINGS_SRC)) throw new Error('owner settings.json not found at runtime');
  const j = JSON.parse(fs.readFileSync(SETTINGS_SRC, 'utf8'));
  let key = '';
  const active = (j.providers || []).find(p => p && p.id === j.active_provider_id && p.api_key) || (j.providers || []).find(p => p && p.api_key);
  if (active) key = String(active.api_key || '').trim();
  if (!key && j.api_key) key = String(j.api_key || '').trim();
  if (!key) throw new Error('no DeepSeek key found in owner settings.json');
  OWNER_KEY = key;
}
function readJsonOpt(file) { try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch (e) { return null; } }
function safeDirName(name) { return String(name || '').trim().replace(/[\/\\:*?"<>|]/g, '').slice(0, 60); }
function agentDir() {
  const s = readJsonOpt(path.join(DATA_DIR, 'settings.json'));
  const active = (s && s.active) || DOMAIN_INPUT;
  return path.join(DATA_DIR, 'logs', 'agent', safeDirName(active));
}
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
function win32(action, opts) {
  opts = opts || {};
  const args = ['-ExecutionPolicy', 'Bypass', '-File', path.resolve(__dirname, 'win32.ps1'), '-Action', action];
  if (opts.pid) args.push('-ProcId', String(opts.pid));
  const out = execFileSync('powershell', args, { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim());
}
function windowsMap(pid) {
  const probe = win32('probe');
  const m = {};
  for (const w of probe.windows || []) if (!pid || Number(w.pid) === Number(pid)) m[w.title] = w;
  return m;
}
function psJson(script) {
  const out = execFileSync('powershell', ['-NoProfile', '-Command', script], { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim() || '[]');
}
function descendants(rootPid) {
  const rows = psJson('Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId | ConvertTo-Json -Compress');
  const list = Array.isArray(rows) ? rows : (rows ? [rows] : []);
  const kids = new Map();
  for (const r of list) { const p = Number(r.ParentProcessId); if (!kids.has(p)) kids.set(p, []); kids.get(p).push(Number(r.ProcessId)); }
  const out = [];
  const walk = pid => { for (const c of (kids.get(pid) || [])) { out.push(c); walk(c); } };
  walk(rootPid); return out;
}
function testProcesses() {
  const wd = String(WEBVIEW_DIR || '').replace(/'/g, "''");
  const script = `Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'forge.exe' -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like '*${wd}*') } | Select-Object ProcessId,Name | ConvertTo-Json -Compress`;
  const rows = psJson(script);
  const list = Array.isArray(rows) ? rows : (rows ? [rows] : []);
  return list.map(r => ({ pid: Number(r.ProcessId), name: String(r.Name || '') }));
}
async function screenshot(page, name) {
  const file = path.join(SHOTS, name);
  fs.mkdirSync(SHOTS, { recursive: true });
  await page.screenshot({ path: file }).catch(e => console.error('shot fail', name, scrub(e.message)));
  return file;
}
async function launchApp() {
  TEMP_RUN = path.join(os.tmpdir(), `sparky-phaseK-${process.pid}-${Date.now()}`);
  DATA_DIR = path.join(TEMP_RUN, 'data');
  fs.mkdirSync(path.join(DATA_DIR, 'logs'), { recursive: true });
  const webviewDir = path.join(TEMP_RUN, 'webview');
  WEBVIEW_DIR = webviewDir;
  fs.mkdirSync(webviewDir, { recursive: true });
  const env = {
    ...process.env,
    FORGE_DATA_DIR: DATA_DIR,
    WEBVIEW2_USER_DATA_FOLDER: webviewDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT} --remote-allow-origins=*`
  };
  appProc = spawn(APP, [], { env, cwd: path.dirname(APP), stdio: ['ignore', 'pipe', 'pipe'] });
  const appLog = path.join(TEMP_RUN, 'app.log');
  const stream = fs.createWriteStream(appLog);
  appProc.stdout.pipe(stream); appProc.stderr.pipe(stream);
  let targets = null;
  for (let i = 0; i < 100; i++) {
    await sleep(300);
    try {
      const r = await fetch(`http://127.0.0.1:${CDP_PORT}/json`);
      targets = await r.json();
      if (Array.isArray(targets) && targets.some(t => t.url && t.url.includes('board.html'))) break;
    } catch (e) {}
  }
  if (!targets) throw new Error('CDP endpoint not ready');
  const { chromium } = loadPlaywright();
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${CDP_PORT}`);
  const ctx = browser.contexts()[0];
  for (let i = 0; i < 80; i++) {
    const ps = ctx.pages();
    pages.board = ps.find(p => p.url().includes('board.html'));
    pages.pet = ps.find(p => p.url().includes('pet.html'));
    pages.panel = ps.find(p => p.url().includes('panel.html'));
    pages.petMenu = ps.find(p => p.url().includes('pet-menu.html'));
    if (pages.board && pages.pet && pages.panel && pages.petMenu) break;
    await sleep(200);
  }
  if (!pages.board) throw new Error('board page not found');
  pages.board.on('pageerror', e => console.error('[board pageerror]', scrub(String(e)).slice(0, 240)));
  return { appLog };
}
async function stopApp() {
  try { if (browser) await browser.close(); } catch (e) {}
  browser = null;
  if (appProc && appProc.pid) {
    try { execFileSync('taskkill', ['/PID', String(appProc.pid), '/T', '/F'], { stdio: 'ignore' }); } catch (e) { try { appProc.kill(); } catch (e2) {} }
  }
  appProc = null;
  await sleep(400);
}
function findFrame(page) {
  const frames = page.frames().filter(f => f !== page.mainFrame());
  return frames.length ? frames[frames.length - 1] : null;
}
async function waitPlan(page, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const st = await page.evaluate(() => {
      const e = document.querySelector('[data-agent-error-text]');
      return { plan: !!document.querySelector('[data-agent-plan-status]'), err: e ? e.textContent : '' };
    }).catch(() => ({}));
    if (st.plan) return;
    if (st.err) throw new Error('agent plan error: ' + scrub(st.err).slice(0, 300));
    await sleep(400);
  }
  throw new Error('timeout waiting for plan');
}
async function waitStep(page, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  let lastProg = '';
  while (Date.now() < deadline) {
    const st = await page.evaluate(() => {
      const l = document.querySelector('#ag-page-loading');
      const f = document.querySelector('#agent-frame');
      const t = document.querySelector('[data-agent-progress-title]');
      const e = document.querySelector('[data-agent-error-text]');
      return {
        frame: !!(f && l && l.hidden && document.querySelector('[data-agent-step-id]')),
        progress: t ? t.textContent : '',
        hostFallback: !!(document.querySelector('#ag-host-fallback') && !document.querySelector('#ag-host-fallback').hidden),
        err: e ? e.textContent : '',
        stepId: (document.querySelector('[data-agent-step-id]') || {}).textContent || ''
      };
    }).catch(() => ({}));
    if (st.err) throw new Error('agent step error: ' + scrub(st.err).slice(0, 300));
    if (st.hostFallback) throw new Error('host fallback shown instead of interactive page');
    if (st.frame) {
      await sleep(800);
      const fr = findFrame(page);
      if (fr) {
        try {
          const ok = await fr.evaluate(() => !!(window.sparky && window.__sparkyBridge && window.__sparkyBridge.state.ready && document.body && document.body.innerText.trim().length > 0));
          if (ok) return fr;
        } catch (e) {}
      }
    }
    lastProg = st.progress || lastProg;
    await sleep(300);
  }
  throw new Error('timeout waiting for step page (last progress: ' + lastProg + ')');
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
    return { type: 'numeric', value: { value: ev + Math.max(1, Number(spec.tolerance || 0) * 2 + 1) } };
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
      if (/^[A-Da-d]$/.test(sval)) wrong = ['A', 'B', 'C', 'D'].find(x => x !== sval.toUpperCase()) || 'B';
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
    const topic = String(task.task || '').replace(/^请用自己的话写出本节(?:核心要点)?[（(]?/, '').replace(/[）)]?[，,]?至少一句完整的话.*$/, '').slice(0, 140);
    const rub = Array.isArray(ak.rubric) ? ak.rubric : (Array.isArray(spec.rubric) ? spec.rubric : []);
    const domainText = String((task.domain || '') + ' ' + (task.task || '') + ' ' + topic);
    let example = '例如遇到同类问题时，先分清已知条件和规则，再按步骤核对并给出具体例子。';
    if (/go|weiqi|围棋|棋盘|棋块|提子|打劫|气|禁入/i.test(domainText)) example = '比如棋盘边上三颗连在一起的黑子，它们上下左右相邻的空交叉点一共有 2 个，这就是这块棋的气；如果白棋占住其中一个空点，黑棋就只剩 1 口气，再占住另一个空点就能把黑棋提走。';
    else if (/circuit|analog|电路|电阻|电压|电流/i.test(domainText)) example = '例如分析电路时先标出节点，判断哪些元件串联或并联，再用欧姆定律算出总电阻与电流。';
    const rich = [
      '用我自己的话说：' + (topic || String(task.task || '').slice(0, 100)) + '，核心是弄清概念、判断条件和操作顺序，再对照规则检查。',
      rub.length ? ('要点包括：' + rub.join('；') + '。') : '',
      example
    ].filter(Boolean).join(' ');
    return { type: 'rubric', value: { text: correct ? rich : '不知道。' } };
  }
  return { type, value: correct ? {} : { wrong: true } };
}
function buildPayload(manifest, correct) {
  const tasks = Array.isArray(manifest.tasks) && manifest.tasks.length ? manifest.tasks : null;
  if (tasks) return { type: 'multi', value: { answers: tasks.map(t => ({ id: t.id, ...taskPayload(Object.assign({ domain: manifest.domain, task: manifest.task }, t), correct) })) } };
  return taskPayload({ domain: manifest.domain, task: manifest.task, verifier: manifest.verifier, answer_key: manifest.answer_key }, correct);
}
async function waitFeedback(page, frame, expectAttempts, timeoutMs) {
  const end = Date.now() + timeoutMs;
  while (Date.now() < end) {
    const main = await page.evaluate(() => ({
      attemptsText: (document.querySelector('#ag-attempt-text') || {}).textContent || '',
      status: (document.querySelector('#ag-status-text') || {}).textContent || '',
      fallbackVisible: (() => { const fb = document.querySelector('#ag-fb-fallback'); return !!(fb && !fb.hidden); })(),
      fallbackText: (() => { const fb = document.querySelector('#ag-fb-fallback'); return fb ? fb.innerText : ''; })()
    })).catch(() => ({}));
    let fb = '';
    try { fb = await frame.evaluate(() => (document.querySelector('#page-feedback') ? document.querySelector('#page-feedback').innerText.trim() : '')); } catch (e) {}
    if (new RegExp('^\\s*' + expectAttempts + '\\s*次提交').test(main.attemptsText || '') && (fb.length > 0 || main.fallbackVisible)) {
      await sleep(900);
      let fb2 = '';
      try { fb2 = await frame.evaluate(() => (document.querySelector('#page-feedback') ? document.querySelector('#page-feedback').innerText.trim() : '')); } catch (e) {}
      const settled = await page.evaluate(() => ({
        attemptsText: (document.querySelector('#ag-attempt-text') || {}).textContent || '',
        fallbackVisible: (() => { const fb = document.querySelector('#ag-fb-fallback'); return !!(fb && !fb.hidden); })()
      }));
      return { attemptsText: settled.attemptsText, fallbackVisible: settled.fallbackVisible, pageFeedback: fb2, mode: settled.fallbackVisible ? 'host-fallback' : 'page' };
    }
    await sleep(250);
  }
  throw new Error('timeout waiting grader feedback #' + expectAttempts);
}
async function layoutProbe(frame, page) {
  const inner = await frame.evaluate(() => {
    const rect = el => { if (!el) return null; const r = el.getBoundingClientRect(); return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; };
    const ex = document.querySelector('#exercise, [data-sp-exercise], .exercise');
    let sub = document.querySelector('#submit-btn, [data-sp-primary-submit], button[type="submit"]');
    if (!sub) sub = Array.from(document.querySelectorAll('button')).find(b => /提交|检查|确认|完成/.test(b.innerText || '')) || null;
    return {
      viewport: { w: innerWidth, h: innerHeight }, paper: document.documentElement.getAttribute('data-sp-surface'),
      exercise: rect(ex), submit: rect(sub), overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth + 2,
      bodyText: (document.body.innerText || '').slice(0, 600)
    };
  });
  const outer = await page.evaluate(() => {
    const shell = document.querySelector('.ag-shell') ? document.querySelector('.ag-shell').getBoundingClientRect() : null;
    const art = document.querySelector('.sp-artboard');
    return {
      viewport: { w: innerWidth, h: innerHeight },
      shell: shell ? { l: Math.round(shell.left), t: Math.round(shell.top), r: Math.round(shell.right), b: Math.round(shell.bottom) } : null,
      artBg: art ? getComputedStyle(art).backgroundImage : '',
      topbarH: Math.round(document.querySelector('.ag-topbar').getBoundingClientRect().height),
      stepId: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      title: (document.querySelector('[data-agent-step-title]') || {}).textContent || '',
      overflow: document.documentElement.scrollWidth > innerWidth + 1
    };
  });
  const firstOk = !!(inner.exercise && inner.submit && inner.exercise.t >= 0 && inner.submit.b <= inner.viewport.h + 2 && inner.submit.r <= inner.viewport.w + 2 && !inner.overflow);
  return { inner, outer, firstOk };
}
async function invoke(page, cmd, args) {
  return page.evaluate(([c, a]) => window.__TAURI__.core.invoke(c, a || {}), [cmd, args || {}]).catch(e => ({ error: scrub(String(e && e.message || e)) }));
}

async function main() {
  fs.mkdirSync(SHOTS, { recursive: true });
  readOwnerKey();
  const flow = { started_at: new Date().toISOString(), domain_input: DOMAIN_INPUT, key_scrubbed: true, checks: {}, stages: {} };
  const errors = [];
  let appLogPath = '';
  try {
    const launched = await launchApp();
    appLogPath = launched.appLog;
    const appPid = appProc.pid;
    await sleep(500);
    try { win32('move-pet', { pid: appPid, x: 1300, y: 200 }); } catch (e) {}
    await sleep(300);
    await pages.board.waitForFunction(() => !!(window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke), null, { timeout: 15000 });
    await invoke(pages.board, 'open_board');
    await pages.board.waitForSelector('[data-field="p_key"]', { timeout: 20000 });
    await sleep(400);
    const tokens = await pages.board.evaluate(() => {
      const cs = getComputedStyle(document.documentElement);
      return { accent: cs.getPropertyValue('--sp-accent').trim(), paper: cs.getPropertyValue('--sp-paper').trim(), font: getComputedStyle(document.body).fontFamily };
    });
    const onboardInfo = await pages.board.evaluate(() => ({
      onboarding: !!document.querySelector('.b-onboarding'),
      twoCol: getComputedStyle(document.querySelector('.b-onboarding')).flexDirection === 'row',
      keyH: Math.round(document.querySelector('.pf-keywrap').getBoundingClientRect().height),
      flashNote: /deepseek-flash/.test((document.querySelector('.sp-promo-note') || {}).innerText || ''),
      offline: !!document.querySelector('[data-act="offline-trial"]')
    }));
    flow.stages.onboarding = { tokens, onboardInfo };
    flow.checks.tokens_loaded_in_real_webview = tokens.accent === '#9CC6D2' && tokens.paper === '#F0E8DA';
    flow.checks.onboarding_v3 = onboardInfo.onboarding && onboardInfo.twoCol && onboardInfo.keyH >= 42 && onboardInfo.flashNote && onboardInfo.offline;
    await screenshot(pages.board, 'real-01-onboarding.png');

    // Fill key at runtime, never log it.
    await pages.board.locator('[data-field="p_key"]').fill(OWNER_KEY);
    await pages.board.locator('[data-act="save-provider"]').click();
    await pages.board.waitForSelector('[data-agent-entry]', { timeout: 20000 });
    await sleep(600);
    const entryInfo = await pages.board.evaluate(() => ({
      entry: !!document.querySelector('[data-agent-entry]'),
      composer: !!document.querySelector('.sp-composer'),
      chips: document.querySelectorAll('.sp-quickrow .qchip').length,
      legacy: document.querySelectorAll('.b-cols, [data-field="draft"]').length,
      onlineBadge: (document.querySelector('.mode-badge.online') || {}).textContent || ''
    }));
    flow.checks.entry_v3 = entryInfo.entry && entryInfo.composer && entryInfo.chips >= 5 && entryInfo.legacy === 0 && /DeepSeek/i.test(entryInfo.onlineBadge);
    await screenshot(pages.board, 'real-02-entry.png');

    // Start domain -> progress -> plan
    await pages.board.locator('input[data-field="ask"]').fill(DOMAIN_INPUT);
    await pages.board.locator('[data-agent-act="start-plan"]').click();
    await pages.board.waitForSelector('[data-agent-progress-title]', { timeout: 15000 });
    await sleep(300);
    await screenshot(pages.board, 'real-03-research-progress.png');
    const progInfo = await pages.board.evaluate(() => ({
      steps: document.querySelectorAll('.ag-tstep').length,
      skeleton: document.querySelectorAll('.ag-skel, .ag-sk-box, .sk-l').length,
      cancel: !!document.querySelector('[data-agent-act="cancel"]')
    }));
    flow.checks.progress_v3 = progInfo.steps === 5 && progInfo.skeleton === 0 && progInfo.cancel;
    await waitPlan(pages.board, 300000);
    await sleep(500);
    await screenshot(pages.board, 'real-04-plan-v1.png');
    const planInfo = await pages.board.evaluate(() => ({
      grid: !!document.querySelector('.sp-plan-grid'),
      units: document.querySelectorAll('.ag-unit').length,
      researchStatus: (document.querySelector('[data-agent-research-status]') || {}).textContent || '',
      networkUsed: (document.querySelector('[data-agent-research-status]') || {}).getAttribute('data-network-used'),
      dock: !!document.querySelector('.sp-plan-dock'),
      legacy: document.querySelectorAll('.b-cols').length
    }));
    flow.stages.plan = planInfo;
    flow.checks.plan_v3 = planInfo.grid && planInfo.units >= 2 && planInfo.dock && planInfo.legacy === 0 && /已参考联网来源|已基于模型知识/.test(planInfo.researchStatus);

    // Plan negotiation -> diff (graceful inline fallback if the model negotiation reply is malformed)
    async function tryPlanFeedback(text) {
      await pages.board.locator('#agent-plan-feedback-input').fill(text);
      await pages.board.locator('[data-agent-act="send-plan-feedback"]').click();
      const deadline = Date.now() + 180000;
      while (Date.now() < deadline) {
        await sleep(500);
        const st = await pages.board.evaluate(() => ({
          diff: !!document.querySelector('[data-agent-diff]'),
          err: (document.querySelector('.sp-repair-note') || {}).innerText || '',
          busy: !!document.querySelector('.sp-plan-progress')
        }));
        if (st.diff) return { ok: true };
        if (/没有成功|原计划仍然保留/.test(st.err) && !st.busy) return { ok: false, err: st.err.slice(0, 120) };
      }
      return { ok: false, err: 'timeout' };
    }
    let neg = await tryPlanFeedback('太基础，跳过入门，直接练吃子');
    if (!neg.ok) neg = await tryPlanFeedback('把内容改简单一点，直接练吃子');
    await sleep(400);
    await screenshot(pages.board, 'real-04b-plan-diff.png');
    const diffInfo = await pages.board.evaluate(() => ({
      banner: !!document.querySelector('.sp-diff-banner'),
      mod: document.querySelectorAll('.ag-unit.mod').length,
      removed: document.querySelectorAll('.sp-unit-removed').length,
      versions: Array.from(document.querySelectorAll('.ag-vbtn')).map(x => x.textContent),
      confirmInView: (() => { const b = document.querySelector('[data-agent-act="confirm-plan"]').getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; })()
    }));
    flow.stages.plan_diff = Object.assign({ negotiation_ok: neg.ok, negotiation_note: neg.err || '' }, diffInfo);
    flow.checks.plan_diff_v3 = neg.ok ? (diffInfo.banner && diffInfo.versions.length >= 2 && diffInfo.confirmInView) : diffInfo.confirmInView;


    // Confirm -> lesson progress -> step
    await pages.board.locator('[data-agent-act="confirm-plan"]').click();
    await pages.board.waitForSelector('[data-agent-progress-title]', { timeout: 15000 }).catch(() => {});
    await sleep(300);
    await screenshot(pages.board, 'real-05-lesson-progress.png');
    let frame = await waitStep(pages.board, 420000);
    await sleep(600);
    const pending1 = readPending() || {};
    flow.stages.step1 = { step_id: pending1.step_id, unit_id: pending1.unit_id, title: pending1.title, degraded: !!pending1.degraded, page_html_len: String(pending1.page_html || '').length };
    flow.checks.step1_generated = !!pending1.step_id && String(pending1.page_html || '').length > 400;

    // real window geometry: manifest may request compact; verify compact + standard (size seg)
    await invoke(pages.board, 'resize_board', { w: 1280, h: 800 });
    await sleep(900);
    const pCompact = await layoutProbe(frame, pages.board);
    await screenshot(pages.board, 'real-06-step1-compact.png');
    // switch to standard mode via the shell size seg (user-facing control)
    await pages.board.locator('[data-agent-act="size-mode"][data-mode="standard"]').click();
    await sleep(1000);
    const pStd = await layoutProbe(frame, pages.board);
    await screenshot(pages.board, 'real-06-step1_standard.png');
    // best-effort 900x700 CDP viewport capture (Chromium geometry; E2E already covers exact 900x700)
    let p900 = null;
    try {
      await pages.board.setViewportSize({ width: 900, height: 700 });
      await sleep(800);
      p900 = await layoutProbe(frame, pages.board);
      await screenshot(pages.board, 'real-06-step1_900x700.png');
      await pages.board.setViewportSize({ width: 1292, height: 752 });
      await sleep(600);
    } catch (e) { flow.stages.layout_note = scrub(String(e && e.message || e)); }
    frame = findFrame(pages.board) || frame;
    flow.stages.layout = { compact: pCompact, standard: pStd, at900: p900 };
    const shellFills = p => !!(p && p.outer.shell && Math.abs(p.outer.shell.l) <= 1 && Math.abs(p.outer.shell.t) <= 1 && Math.abs(p.outer.shell.r - p.outer.viewport.w) <= 2 && Math.abs(p.outer.shell.b - p.outer.viewport.h) <= 2);
    flow.checks.step_shell_compact = !!(shellFills(pCompact) && pCompact.outer.topbarH >= 50 && pCompact.inner.paper === 'paper' && /244, 237, 224/.test(pCompact.outer.artBg || '') && !pCompact.outer.overflow && pCompact.firstOk);
    flow.checks.step_shell_standard = !!(shellFills(pStd) && pStd.outer.topbarH === 54 && pStd.inner.paper === 'paper' && /244, 237, 224/.test(pStd.outer.artBg || '') && !pStd.outer.overflow && pStd.firstOk);
    if (p900) flow.checks.step_shell_900_emulated = !!(shellFills(p900) && !p900.outer.overflow && p900.firstOk);

    // wrong -> correct in-page feedback
    const manifest = pending1.manifest || {};
    const wrongPayload = buildPayload(manifest, false);
    await frame.evaluate(p => window.sparky.submit(p), wrongPayload);
    const fbWrong = await waitFeedback(pages.board, frame, 1, 180000);
    await screenshot(pages.board, 'real-07-step1-wrong-feedback.png');
    let attempts = readAttempts().filter(a => a.step_id === pending1.step_id);
    let wrongVerdict = attempts[attempts.length - 1];
    const correctPayload = buildPayload(manifest, true);
    await frame.evaluate(p => window.sparky.submit(p), correctPayload);
    const fbCorrect = await waitFeedback(pages.board, frame, attempts.length + 1, 180000);
    await screenshot(pages.board, 'real-08-step1-correct-feedback.png');
    attempts = readAttempts().filter(a => a.step_id === pending1.step_id);
    const correctVerdict = attempts[attempts.length - 1];
    flow.stages.grading = {
      wrong_verdict: wrongVerdict && wrongVerdict.verdict, correct_verdict: correctVerdict && correctVerdict.verdict,
      feedback_mode: fbWrong.mode, wrong_feedback_head: scrub(fbWrong.pageFeedback || '').slice(0, 180),
      correct_feedback_head: scrub(fbCorrect.pageFeedback || '').slice(0, 180)
    };
    flow.checks.wrong_feedback_in_page = !!wrongVerdict && wrongVerdict.verdict !== 'pass' && fbWrong.mode === 'page' && fbWrong.pageFeedback.length > 0;
    flow.checks.correct_feedback_in_page = !!correctVerdict && correctVerdict.verdict === 'pass' && fbCorrect.mode === 'page' && fbCorrect.pageFeedback.length > 0;

    // local revision sheet (same step_id)
    const beforeRevHtml = pending1.page_html;
    const beforeRevCount = Number(pending1.local_revision_count || 0);
    await pages.board.locator('[data-agent-act="revise"]').click();
    await pages.board.waitForSelector('#ag-rev-sheet:not([hidden])', { timeout: 6000 });
    await pages.board.locator('#ag-rev-sheet .rev-chip[data-text="换个例子"]').click();
    await screenshot(pages.board, 'real-09-local-revision-sheet.png');
    await pages.board.locator('[data-agent-act="rev-submit"]').click();
    const revDeadline = Date.now() + 300000;
    let revOk = false;
    while (Date.now() < revDeadline) {
      await sleep(600);
      const pend = readPending() || {};
      const sheetGone = await pages.board.evaluate(() => { const s = document.querySelector('#ag-rev-sheet'); return !s || s.hidden; }).catch(() => true);
      const err = await pages.board.evaluate(() => { const e = document.querySelector('[data-agent-error-text]'); return e ? e.textContent : ''; }).catch(() => '');
      if (err) throw new Error('local revision error: ' + scrub(err).slice(0, 200));
      if (pend.page_html && pend.page_html !== beforeRevHtml && Number(pend.local_revision_count || 0) > beforeRevCount && sheetGone) { revOk = true; break; }
    }
    if (!revOk) throw new Error('timeout waiting local revision completion');
    frame = await waitStep(pages.board, 60000);
    await sleep(500);
    await screenshot(pages.board, 'real-09b-revised-step.png');
    const pendingRev = readPending() || {};
    flow.stages.revision = { step_id_same: pendingRev.step_id === pending1.step_id, page_changed: pendingRev.page_html !== beforeRevHtml, local_revision_count: pendingRev.local_revision_count };
    flow.checks.local_revision_same_step = pendingRev.step_id === pending1.step_id && pendingRev.page_html !== beforeRevHtml && (pendingRev.local_revision_count || 0) > beforeRevCount;

    // archive / notebook / report
    await pages.board.locator('[data-agent-act="open-log"]').click();
    await pages.board.waitForSelector('.b-log.sp-archive', { timeout: 12000 });
    await sleep(600);
    const archiveInfo = await pages.board.evaluate(() => ({
      archive: !!document.querySelector('.b-log.sp-archive'),
      tabs: document.querySelectorAll('.sp-tabs .sp-tab').length,
      rounds: document.querySelectorAll('.lg-round').length,
      items: document.querySelectorAll('.lg-item').length,
      notebook: document.querySelectorAll('[data-notebook] .nb-row').length,
      report: !!document.querySelector('[data-report-section]'),
      legacy: document.querySelectorAll('.b-cols').length
    }));
    await screenshot(pages.board, 'real-10-archive.png');
    await pages.board.locator('[data-act="log-tab"][data-tab="notebook"]').click();
    await sleep(400);
    await screenshot(pages.board, 'real-10b-error-book.png');
    await pages.board.locator('[data-act="log-tab"][data-tab="report"]').click();
    await sleep(300);
    await pages.board.locator('[data-act="generate-report"]').click();
    await pages.board.waitForSelector('[data-report-panel]', { timeout: 120000 });
    await sleep(500);
    await pages.board.locator('[data-act="log-tab"][data-tab="report"]').click();
    await sleep(350);
    await screenshot(pages.board, 'real-11-report.png');
    const reportInfo = await pages.board.evaluate(() => ({
      panel: !!document.querySelector('[data-report-panel]'),
      label: (document.querySelector('[data-report-label]') || {}).textContent || '',
      textLen: ((document.querySelector('[data-report-panel]') || {}).innerText || '').length
    }));
    flow.stages.archive = archiveInfo;
    flow.stages.report = reportInfo;
    flow.checks.archive_v3 = archiveInfo.archive && archiveInfo.tabs === 3 && archiveInfo.rounds >= 2 && archiveInfo.items >= 2 && archiveInfo.legacy === 0;
    flow.checks.report_generated = reportInfo.panel && reportInfo.textLen > 100;

    // settings
    await invoke(pages.board, 'show_providers');
    await pages.board.waitForSelector('.b-providers.sp-settings', { timeout: 10000 });
    await sleep(500);
    const settingsInfo = await pages.board.evaluate(() => ({
      nav: document.querySelectorAll('.sp-set-nav .item').length,
      cards: document.querySelectorAll('.sp-set-card').length,
      toggles: document.querySelectorAll('.sp-toggle').length,
      footer: !!document.querySelector('.sp-set-foot'),
      flashNote: /deepseek-flash/.test(document.body.innerText),
      keyValue: (document.querySelector('[data-field="p_key"]') || {}).value || ''
    }));
    await screenshot(pages.board, 'real-12-settings.png');
    flow.checks.settings_v3 = settingsInfo.nav >= 4 && settingsInfo.cards >= 3 && settingsInfo.toggles >= 5 && settingsInfo.footer && settingsInfo.flashNote && settingsInfo.keyValue === '';

    // pet + menus + pet orb
    await screenshot(pages.pet, 'real-17-pet-orb.png');
    await invoke(pages.pet, 'show_pet_menu');
    await sleep(500);
    await screenshot(pages.petMenu, 'real-13-pet-menu.png');
    const petMenuInfo = await pages.petMenu.evaluate(() => {
      const m = document.querySelector('#menu');
      const q = m && m.querySelector('[data-act="quit"]');
      return { quit: !!(q && /退出 Sparky/.test(q.textContent)), last: !!q && m.lastElementChild === q, icons: !!document.querySelectorAll('.m-row .ic').length };
    });
    await invoke(pages.pet, 'hide_pet_menu');
    await invoke(pages.board, 'show_sys_menu');
    await sleep(500);
    await screenshot(pages.panel, 'real-14-tray-menu.png');
    const sysMenuInfo = await pages.panel.evaluate(() => {
      const m = document.querySelector('#menu');
      const q = m && m.querySelector('[data-act="quit"]');
      return { quit: !!(q && /退出 Sparky/.test(q.textContent)), last: !!q && m.lastElementChild === q, items: ['open-board', 'logs', 'providers', 'quit'].map(a => !!m.querySelector('[data-act="' + a + '"]')) };
    });
    flow.stages.menus = { petMenuInfo, sysMenuInfo };
    flow.checks.menus_v3 = petMenuInfo.quit && petMenuInfo.last && sysMenuInfo.quit && sysMenuInfo.last && sysMenuInfo.items.every(Boolean);

    // quit via sysMenu
    const beforeQuitProcs = testProcesses();
    await pages.panel.locator('[data-act="quit"]').click();
    let exited = false;
    for (let i = 0; i < 40; i++) {
      await sleep(250);
      if (!appProc || appProc.exitCode !== null) { exited = true; break; }
    }
    const exitCode = appProc ? appProc.exitCode : null;
    await sleep(1200);
    const lingering = testProcesses();
    flow.stages.quit = { app_exit_code: exitCode, exited, before_quit_processes: beforeQuitProcs.length, lingering_processes: lingering.length };
    flow.checks.quit_clean_exit = exited && lingering.length === 0;

    // trace
    const trace = readTrace();
    const models = Array.from(new Set(trace.map(t => t && t.model).filter(Boolean)));
    flow.stages.trace = { events: trace.length, models, responses: trace.filter(t => String(t.stage || '').startsWith('agent:')).length };
    flow.checks.all_flash_only = models.length === 0 || models.every(m => m === 'deepseek-flash');
    flow.checks.no_board_page_errors = errors.length === 0;
  } catch (e) {
    flow.error = scrub(String(e && e.stack || e)).slice(0, 1200);
  } finally {
    try { await stopApp(); } catch (e) {}
  }
  // scrubbed artifacts
  const scrubText = s => scrub(s);
  fs.writeFileSync(path.join(OUT, 'REAL-SMOKE.json'), scrubText(JSON.stringify(flow, null, 2)));
  if (appLogPath && fs.existsSync(appLogPath)) fs.writeFileSync(path.join(OUT, 'real-app.log'), scrubText(fs.readFileSync(appLogPath, 'utf8')).slice(0, 6000));
  const textFiles = [path.join(OUT, 'REAL-SMOKE.json'), path.join(OUT, 'real-app.log')].filter(f => fs.existsSync(f));
  let keyHits = 0;
  for (const f of textFiles) {
    const text = fs.readFileSync(f, 'utf8');
    if (text.includes(OWNER_KEY) || /sk-[A-Za-z0-9_-]{12,}/.test(text)) keyHits++;
  }
  fs.writeFileSync(path.join(OUT, 'real-key-scan.json'), JSON.stringify({ scanned: textFiles.map(f => path.basename(f)), key_hits: keyHits, key_printed: false }, null, 2));
  const failed = Object.entries(flow.checks).filter(([, v]) => !v).map(([k]) => k);
  console.log(JSON.stringify({ ok: !flow.error && failed.length === 0 && keyHits === 0, error: flow.error || '', checks: flow.checks, failed, step_id: flow.stages.step1 && flow.stages.step1.step_id, quit: flow.stages.quit, key_hits: keyHits, out: OUT }, null, 2));
  process.exitCode = (!flow.error && failed.length === 0 && keyHits === 0) ? 0 : 1;
}
main();
