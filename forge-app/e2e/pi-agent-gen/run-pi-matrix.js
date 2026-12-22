/* Phase F Pi-agent generation harness.
   For each fixed small-set record (inputs fixed from Phase E saved records):
     1) run Pi headlessly in a temp workdir with validate/compute helpers
        (deepseek/deepseek-flash only, wall/token/turn caps, kill on budget)
     2) write the resulting ArtboardDoc to FORGE_PI_EVAL_DOC
     3) drive the real app create_direction -> get_round (deterministic
        normalize/validate/render_check acceptance + safe fallback, no LLM calls)
     4) real WebView2 render/DOM probe/interaction/screenshot, same checks as baseline.
   Never touches the owner's real data dir and never logs API keys.
   Usage: node run-pi-matrix.js --out <dir> [--only a,b] [--limit N]
          [--pi-max-tokens 32000] [--pi-max-turns 8] [--pi-timeout 150000]
*/
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const { spawn, execFileSync } = require('child_process');
const { runPiRound } = require('./run-pi-agent');
const RM_ROOT = path.resolve(__dirname, '..', 'real-domain-matrix');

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
const ROOT = __dirname;
const APP = arg('app', path.resolve(ROOT, '..', '..', 'src-tauri', 'target', 'debug', 'forge.exe'));
const SETTINGS_SRC = arg('settings', path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json'));
const OUT = path.resolve(arg('out', path.resolve(ROOT, '..', '..', 'qa', 'domain-matrix-phaseF', 'pi-agent1')));
const FIXED_RECORDS = path.resolve(arg('fixed-records', path.resolve(ROOT, '..', '..', 'qa', 'domain-matrix-phaseE', 'after1', 'records.jsonl')));
const CDP_PORT = Number(arg('cdp-port', 9333));
const PROXY_PORT = Number(arg('proxy-port', 8799));
const WITH_SECOND = flag('with-second-round');
const PI_MAX_TOKENS = Number(arg('pi-max-tokens', 32000));
const PI_MAX_TURNS = Number(arg('pi-max-turns', 8));
const PI_TIMEOUT_MS = Number(arg('pi-timeout', 150000));
const PI_EVAL_DOC = 'pending_eval_doc.json';
const OUT_SCREEN = path.join(OUT, 'screenshots');
const OUT_RECORDS = path.join(OUT, 'records');

function scrubText(s, key) {
  if (typeof s !== 'string') return s;
  let out = s
    .replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]')
    .replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
  if (key && key.length >= 8) out = out.split(key).join('[REDACTED]');
  return out;
}
function scrubDeep(v, key) {
  if (typeof v === 'string') return scrubText(v, key);
  if (Array.isArray(v)) return v.map(x => scrubDeep(x, key));
  if (v && typeof v === 'object') {
    const o = {};
    for (const k of Object.keys(v)) {
      if (/^(api_key|authorization)$/i.test(k)) continue;
      o[k] = scrubDeep(v[k], key);
    }
    return o;
  }
  return v;
}
function readJson(file) {
  return JSON.parse(fs.readFileSync(file, 'utf8'));
}
function atomicWrite(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}
async function postMark(label) {
  const r = await fetch(`http://127.0.0.1:${PROXY_PORT}/__mark`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ label })
  });
  return await r.json();
}
function readProxyCallsBetween(startSeq, endSeq) {
  const logFile = path.join(TEMP_RUN, 'capture.jsonl');
  if (!fs.existsSync(logFile)) return [];
  const lines = fs.readFileSync(logFile, 'utf8').split(/\r?\n/).filter(Boolean);
  const out = [];
  for (const line of lines) {
    try {
      const o = JSON.parse(line);
      if (o.kind === 'llm' && o.seq > startSeq && o.seq < endSeq) out.push(o);
    } catch (e) {}
  }
  return out;
}
function readTraceDelta(beforeLines) {
  const f = path.join(DATA_DIR, 'trace.jsonl');
  if (!fs.existsSync(f)) return [];
  const lines = fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean);
  const delta = lines.slice(beforeLines);
  const out = [];
  for (const ln of delta) {
    try { out.push(JSON.parse(ln)); } catch (e) {}
  }
  return out;
}
function traceLineCount() {
  const f = path.join(DATA_DIR, 'trace.jsonl');
  if (!fs.existsSync(f)) return 0;
  return fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean).length;
}

let TEMP_RUN = '';
let DATA_DIR = '';
let proxyProc = null;
let appProc = null;
let browser = null;
let page = null;
let OWNER_KEY = '';

function startProxy() {
  const log = path.join(TEMP_RUN, 'capture.jsonl');
  proxyProc = spawn(process.execPath, [
    path.join(RM_ROOT, 'capture-proxy.js'),
    '--port', String(PROXY_PORT), '--upstream', 'https://api.deepseek.com', '--log', log
  ], { stdio: ['ignore', 'pipe', 'pipe'] });
  proxyProc.stdout.on('data', d => process.stdout.write('[proxy] ' + d));
  proxyProc.stderr.on('data', d => process.stderr.write('[proxy-err] ' + d));
  return sleep(400);
}

function prepareIsolatedDir() {
  const modelOverride = arg('model', '');
  const qualityOverride = arg('quality-model', '');
  const forceCriticModel = arg('critic-model', '');
  TEMP_RUN = path.join(os.tmpdir(), `sparky-domain-matrix-${process.pid}-${Date.now()}`);
  DATA_DIR = path.join(TEMP_RUN, 'data');
  fs.mkdirSync(path.join(DATA_DIR, 'logs'), { recursive: true });
  const src = readJson(SETTINGS_SRC);
  OWNER_KEY = '';
  for (const p of (src.providers || [])) {
    if (p && p.api_key) { OWNER_KEY = String(p.api_key); break; }
  }
  if (!OWNER_KEY) throw new Error('no api_key found in settings source: ' + SETTINGS_SRC);
  for (const p of (src.providers || [])) {
    if (p && p.base_url && p.base_url.includes('deepseek')) {
      p.base_url = `http://127.0.0.1:${PROXY_PORT}`;
      // Default all QA model roles to deepseek-flash (all-Flash policy). Explicit overrides remain allowed.
      p.model = modelOverride || 'deepseek-flash';
      p.quality_model = forceCriticModel || qualityOverride || 'deepseek-flash';
    }
  }
  src.active = '';
  src.onboarding_done = true;
  atomicWrite(path.join(DATA_DIR, 'settings.json'), JSON.stringify(src, null, 2));
  // Do not copy logs/pending or personal learning data.
}

async function launchAppAndConnect() {
  const webviewDir = path.join(TEMP_RUN, 'webview');
  fs.mkdirSync(webviewDir, { recursive: true });
  const args = flag('no-remote-allow') ? [] : ['--remote-allow-origins=*'];
  const env = {
    ...process.env,
    FORGE_DATA_DIR: DATA_DIR,
    FORGE_PI_EVAL_DOC: path.join(TEMP_RUN, PI_EVAL_DOC),
    WEBVIEW2_USER_DATA_FOLDER: webviewDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${CDP_PORT} ${args.join(' ')}`.trim()
  };
  appProc = spawn(APP, [], { env, cwd: path.dirname(APP), stdio: ['ignore', 'pipe', 'pipe'] });
  const appLog = path.join(TEMP_RUN, 'app.log');
  const logStream = fs.createWriteStream(appLog);
  appProc.stdout.pipe(logStream);
  appProc.stderr.pipe(logStream);
  let targets = null;
  for (let i = 0; i < 60; i++) {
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
  for (let i = 0; i < 40; i++) {
    page = ctx.pages().find(p => p.url().includes('board.html'));
    if (page) break;
    await sleep(200);
  }
  if (!page) throw new Error('board page not found');
  page.on('console', m => {
    if (m.type() === 'error') console.error('[page-console]', m.text().slice(0, 300));
  });
  await page.evaluate(async () => { try { await window.__TAURI__.core.invoke('open_board'); } catch (e) {} });
  await sleep(600);
}

async function domProbe(rawLook, control, task, doc) {
  return await page.evaluate(({ rawLook, control, task, doc }) => {
    const q = s => document.querySelector(s);
    const qa = s => Array.from(document.querySelectorAll(s));
    const content = q('#content');
    const surface = q('#surface');
    const lookEl = q('.look');
    const docInter = (doc && doc.interaction) || {};
    const docScene = (doc && doc.scene) || {};
    const itype = docInter.type || (control && control.type) || '';
    const boardSvg = q('#goWrap svg');
    const circles = boardSvg ? Array.from(boardSvg.querySelectorAll('circle')) : [];
    const circleStats = {};
    for (const c of circles) {
      const fill = c.getAttribute('fill') || '';
      const stroke = c.getAttribute('stroke') || '';
      const r = Math.round(Number(c.getAttribute('r') || 0) * 10) / 10;
      const key = `fill=${fill}|stroke=${stroke}|r=${r}|act=${c.getAttribute('data-act') || ''}`;
      circleStats[key] = (circleStats[key] || 0) + 1;
    }
    const pieceEls = qa('#goWrap .ab-piece');
    const pieceStats = {};
    for (const el of pieceEls) {
      const key = `type=${el.getAttribute('data-piece-type') || ''}|side=${el.getAttribute('data-piece-side') || ''}|fill=${el.getAttribute('data-fill') || ''}`;
      pieceStats[key] = (pieceStats[key] || 0) + 1;
    }
    const pickEls = qa('#goWrap .ab-pick');
    const lookSvg = lookEl ? lookEl.querySelector('svg') : null;
    const lookShapes = [];
    if (lookEl) {
      for (const el of Array.from(lookEl.querySelectorAll('path,rect,circle,ellipse,polygon,polyline,line,text,image,style,script,iframe,form'))) {
        const tag = el.tagName.toLowerCase();
        const cs = getComputedStyle(el);
        const b = el.getBoundingClientRect();
        if (['path', 'rect', 'circle', 'ellipse', 'polygon', 'polyline', 'line'].includes(tag)) {
          lookShapes.push({
            tag,
            fill: cs.fill,
            stroke: cs.stroke,
            fillAttr: el.getAttribute('fill'),
            strokeAttr: el.getAttribute('stroke'),
            w: Math.round(b.width), h: Math.round(b.height)
          });
        } else if (['style', 'script', 'iframe', 'form'].includes(tag)) {
          lookShapes.push({ tag, removedExpected: true });
        }
      }
    }
    const lookText = lookEl ? (lookEl.innerText || '').trim() : '';
    const lookHtml = lookEl ? lookEl.innerHTML : '';
    const raww = rawLook || '';
    const rawFlags = {
      style_tag: /<style[\s>]/i.test(raww),
      script_tag: /<script[\s>]/i.test(raww),
      on_attr: /\son[a-z]+\s*=/i.test(raww),
      data_attr: /\sdata-[a-z0-9_-]+\s*=/i.test(raww),
      url_css: /url\s*\(/i.test(raww),
      external_http: /(?:src|href)\s*=\s*["']https?:/i.test(raww)
    };
    const renderedFlags = {
      style_tag: /<style[\s>]/i.test(lookHtml),
      script_tag: /<script[\s>]/i.test(lookHtml),
      on_attr: /\son[a-z]+\s*=/i.test(lookHtml),
      data_attr: /\sdata-[a-z0-9_-]+\s*=/i.test(lookHtml),
      url_css: /url\s*\(/i.test(lookHtml),
      external_http: /(?:src|href)\s*=\s*["']https?:/i.test(lookHtml)
    };
    const sr = surface ? surface.getBoundingClientRect() : null;
    const lookRect = lookEl ? lookEl.getBoundingClientRect() : null;
    const overflowKids = [];
    if (lookEl) {
      const lr = lookEl.getBoundingClientRect();
      for (const el of Array.from(lookEl.querySelectorAll('.ab-content > *, .ab-html > *, svg, table'))) {
        const r = el.getBoundingClientRect();
        if (r.right > lr.right + 2 || r.left < lr.left - 2) {
          overflowKids.push({ tag: el.tagName.toLowerCase(), right: Math.round(r.right), lookRight: Math.round(lr.right) });
        }
      }
    }
    let rc = null;
    try {
      if (window.__forgeRenderCheck) rc = window.__forgeRenderCheck();
      else if (window.Artboard && window.Artboard.renderCheck) rc = window.Artboard.renderCheck(content, doc);
    } catch (e) { rc = { ok: false, issues: ['renderCheck threw: ' + String(e && e.message || e)] }; }
    const docSvgs = (doc && Array.isArray(doc.content)) ? doc.content.filter(c => c && c.type === 'svg').length : 0;
    const docBoards = (doc && Array.isArray(doc.content)) ? doc.content.filter(c => c && c.type === 'board').length : 0;
    const docTypes = (doc && Array.isArray(doc.content)) ? doc.content.map(c => c && c.type) : [];
    return {
      viewport: { w: innerWidth, h: innerHeight },
      surface: sr ? {
        x: Math.round(sr.x), y: Math.round(sr.y), w: Math.round(sr.width), h: Math.round(sr.height),
        scrollWidth: surface.scrollWidth, clientWidth: surface.clientWidth,
        scrollHeight: surface.scrollHeight, clientHeight: surface.clientHeight
      } : null,
      bodyScrollWidth: document.documentElement.scrollWidth,
      look: lookEl ? {
        text: lookText.slice(0, 3000),
        textLen: lookText.length,
        htmlLen: lookHtml.length,
        rect: lookRect ? { w: Math.round(lookRect.width), h: Math.round(lookRect.height) } : null,
        svgCount: lookEl.querySelectorAll('svg').length,
        imgCount: lookEl.querySelectorAll('img').length,
        svgHasViewBox: lookSvg ? !!lookSvg.getAttribute('viewBox') : false,
        shapes: lookShapes.slice(0, 100),
        filledPaths: lookShapes.filter(s => s.tag === 'path' && s.fill && s.fill !== 'none' && s.fill !== 'rgba(0, 0, 0, 0)' && s.stroke && s.stroke !== 'none').length,
        rawFlags, renderedFlags,
        overflowKids,
        docComponentTypes: docTypes,
        docSvgComponents: docSvgs,
        docBoardComponents: docBoards
      } : null,
      taskPresent: !!q('.task'),
      taskText: (q('.task') ? q('.task').innerText : '').slice(0, 600),
      control: {
        rawType: itype,
        interactionMode: docInter.mode || '',
        interactionSides: Array.isArray(docInter.sides) ? docInter.sides : [],
        canPickSides: !!docInter.canPickSides,
        boardW: docScene.w || null,
        boardH: docScene.h || null,
        boardDom: !!q('#goWrap'),
        boardSvg: !!boardSvg,
        boardCells: qa('[data-act="cell"]').length,
        boardCircles: circles.length,
        circleStats,
        pieceStats,
        pieceCount: pieceEls.length,
        pieceTypes: Array.isArray(docScene.pieceTypes) ? docScene.pieceTypes : [],
        pieceCountDoc: Array.isArray(docScene.pieces) ? docScene.pieces.length : 0,
        sideButtons: qa('[data-act="side"]').length,
        picksRendered: pickEls.length,
        regionTargets: qa('[data-act="region"]').length,
        regionCountDoc: (docScene.regions && docScene.regions.length) || 0,
        canvasDom: !!q('[data-ab-canvas]'),
        canvasTools: qa('[data-act="canvas-tool"]').length,
        goCap: q('#goCap') ? q('#goCap').innerText.trim() : '',
        opts: qa('.opt').length,
        choiceOn: qa('.opt.on').length,
        tbox: !!q('textarea.tbox'),
        codebox: !!q('textarea.codebox'),
        submitDisabled: q('#submitBtn') ? q('#submitBtn').disabled : null
      },
      renderCheck: rc,
      hintsBtn: !!q('[data-act="hint"]'),
      clickableActs: qa('[data-act]').reduce((acc, el) => {
        const a = el.getAttribute('data-act');
        acc[a] = (acc[a] || 0) + 1;
        return acc;
      }, {}),
      feedbackPresent: !!q('.b-foot'),
      degradedBadge: q('.degrade-badge') ? q('.degrade-badge').innerText : '',
      contentTextPreview: content ? (content.innerText || '').slice(0, 1200) : ''
    };
  }, { rawLook, control, task, doc });
}

async function interactionProbe(control, doc) {
  try {
    const docInter = (doc && doc.interaction) || {};
    const type = docInter.type || (control && control.type) || 'text';
    if (type === 'board') {
      const before = await page.evaluate(() => {
        const cap = document.querySelector('#goCap');
        return { cap: cap ? cap.innerText.trim() : '', picks: document.querySelectorAll('#goWrap .ab-pick').length };
      });
      const sideInfo = await page.evaluate(() => {
        const btns = Array.from(document.querySelectorAll('[data-act="side"]'));
        let switched = false;
        if (btns.length >= 2) {
          const target = btns[1];
          target.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, view: window }));
          switched = true;
        }
        return { sides: btns.map(b => b.getAttribute('data-side')), switched };
      });
      await sleep(120);
      const clicked = await page.evaluate((docScene) => {
        const cells = Array.from(document.querySelectorAll('#goWrap [data-act="cell"]'));
        if (!cells.length) return null;
        const occ = new Set((docScene.pieces || []).map(p => p.x + ',' + p.y));
        const pick = cells.find(c => !occ.has(c.getAttribute('data-c') + ',' + c.getAttribute('data-r'))) || cells[Math.floor(cells.length / 2)];
        const key = pick.getAttribute('data-r') + ',' + pick.getAttribute('data-c');
        pick.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, view: window }));
        return { key };
      }, { pieces: (doc && doc.scene && doc.scene.pieces) || [] });
      await sleep(200);
      const after = await page.evaluate(() => {
        const cap = document.querySelector('#goCap');
        return {
          cap: cap ? cap.innerText.trim() : '',
          picks: document.querySelectorAll('#goWrap .ab-pick').length,
          submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
        };
      });
      return { kind: 'board', sideInfo, clicked, before, after, ok: !!clicked && after.cap !== before.cap && after.picks > before.picks };
    }
    if (type === 'speak') {
      const before = await page.evaluate(() => ({
        lines: document.querySelectorAll('.ab-speak-line').length,
        btn: !!document.querySelector('[data-act="speak-done"]'),
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      const clicked = await page.evaluate(() => {
        const btn = document.querySelector('[data-act="speak-done"]');
        if (!btn) return false;
        btn.click();
        return true;
      });
      await sleep(150);
      const after = await page.evaluate(() => ({
        btnOn: !!document.querySelector('[data-act="speak-done"].on'),
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'speak', before, clicked, after, ok: clicked && before.lines > 0 && after.submitDisabled === false };
    }
    if (type === 'order') {
      const answer = (doc && doc.answer_key && Array.isArray(doc.answer_key.order)) ? doc.answer_key.order : [];
      const before = await page.evaluate(() => ({
        items: document.querySelectorAll('[data-act="order-item"]').length,
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      const clicked = await page.evaluate((order) => {
        const btns = Array.from(document.querySelectorAll('[data-act="order-item"]'));
        if (!btns.length) return { clicked: 0 };
        const targets = order.length ? order : btns.map(b => b.getAttribute('data-v'));
        let n = 0;
        for (const val of targets) {
          const el = btns.find(b => b.getAttribute('data-v') === val);
          if (el) { el.click(); n++; }
        }
        return { clicked: n };
      }, answer);
      await sleep(150);
      const after = await page.evaluate(() => ({
        seq: (document.querySelector('[data-ab-order-seq]') || {}).textContent || '',
        selected: document.querySelectorAll('[data-act="order-item"].on').length,
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'order', clicked, before, after, ok: clicked.clicked > 0 && after.selected > 0 && after.submitDisabled === false };
    }
    if (type === 'table') {
      const before = await page.evaluate(() => ({ inputs: document.querySelectorAll('.ab-cell-input').length }));
      const typed = await page.evaluate(() => {
        const el = document.querySelector('.ab-cell-input');
        if (!el) return false;
        const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
        setter.call(el, 'QA');
        el.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
      });
      await sleep(100);
      const after = await page.evaluate(() => ({
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'table', before, typed, after, ok: typed && before.inputs > 0 && after.submitDisabled === false };
    }
    if (type === 'choice') {
      const before = await page.evaluate(() => ({ opts: document.querySelectorAll('.opt').length, on: document.querySelectorAll('.opt.on').length }));
      const clicked = await page.evaluate(() => {
        const el = document.querySelector('.opt');
        if (!el) return false;
        el.click();
        return true;
      });
      await sleep(100);
      const after = await page.evaluate(() => ({
        opts: document.querySelectorAll('.opt').length,
        on: document.querySelectorAll('.opt.on').length,
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'choice', clicked, before, after, ok: clicked && after.on > before.on };
    }
    if (type === 'regions') {
      const before = await page.evaluate(() => ({ targets: document.querySelectorAll('[data-act="region"]').length, cap: (document.querySelector('#regionCap') || {}).innerText || '' }));
      const clicked = await page.evaluate(() => {
        const el = document.querySelector('[data-act="region"]');
        if (!el) return false;
        el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, view: window }));
        return true;
      });
      await sleep(150);
      const after = await page.evaluate(() => ({
        on: document.querySelectorAll('[data-act="region"].on').length,
        cap: (document.querySelector('#regionCap') || {}).innerText || '',
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'regions', clicked, before, after, ok: clicked && after.on > 0 && after.cap.length > 0 };
    }
    if (type === 'canvas') {
      const before = await page.evaluate(() => ({ canvas: !!document.querySelector('[data-ab-canvas]'), tools: document.querySelectorAll('[data-act="canvas-tool"]').length }));
      const drew = await page.evaluate(() => {
        const svg = document.querySelector('[data-ab-canvas]');
        if (!svg) return false;
        const r = svg.getBoundingClientRect();
        const mk = (type, x, y) => {
          try {
            svg.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, pointerId: 1 }));
          } catch (e) {}
        };
        mk('pointerdown', r.left + r.width * 0.3, r.top + r.height * 0.4);
        mk('pointermove', r.left + r.width * 0.55, r.top + r.height * 0.55);
        mk('pointerup', r.left + r.width * 0.55, r.top + r.height * 0.55);
        return true;
      });
      await sleep(150);
      const after = await page.evaluate(() => ({
        shapes: document.querySelectorAll('[data-ab-canvas-strokes] polyline, [data-ab-canvas-strokes] line, [data-ab-canvas-strokes] rect, [data-ab-canvas-strokes] circle').length,
        cap: (document.querySelector('#canvasCap') || {}).textContent || '',
        submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
      }));
      return { kind: 'canvas', before, drew, after, ok: before.canvas && before.tools > 0 && (after.shapes > 0 || after.cap.length > 0) };
    }
    const before = await page.evaluate(() => ({ tbox: !!document.querySelector('textarea.tbox') }));
    const typed = await page.evaluate((kind) => {
      const el = document.querySelector('textarea.tbox');
      if (!el) return false;
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
      setter.call(el, kind === 'code' ? 'return a + b' : 'QA 测试作答');
      el.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    }, type);
    await sleep(100);
    const after = await page.evaluate(() => ({
      value: document.querySelector('textarea.tbox') ? document.querySelector('textarea.tbox').value : '',
      submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
    }));
    return { kind: type, typed, before, after, ok: typed && after.value.length > 0 };
  } catch (e) {
    return { kind: (doc && doc.interaction && doc.interaction.type) || (control && control.type), error: String(e && e.message || e) };
  }
}

function deterministicChecks(rec, dom, probe) {
  const r = rec.round || {};
  const doc = (r.doc && typeof r.doc === 'object') ? r.doc : null;
  const control = r.control || {};
  const inter = (doc && doc.interaction) || {};
  const scene = (doc && doc.scene) || {};
  const ak = (doc && doc.answer_key) || {};
  const rawLook = String(r.look_html || '');
  const task = String(r.task || '');
  const items = Array.isArray(r.items) ? r.items : [];
  const itemText = items[r.item_index] ? (items[r.item_index].text || '') : '';
  const itype = inter.type || control.type || '';
  const pieces = Array.isArray(scene.pieces) ? scene.pieces : [];
  const pieceTypes = Array.isArray(scene.pieceTypes) ? scene.pieceTypes : [];
  const typeColors = {};
  for (const pt of pieceTypes) {
    if (pt && pt.side) typeColors[pt.side] = pt.color || '';
    if (pt && pt.id) typeColors[pt.id] = pt.color || '';
  }
  const stonesWithColor = pieces.filter(p => p && (p.side || p.type) && typeColors[p.side || p.type]);
  const answers = Array.isArray(ak.points) ? ak.points : [];
  const lookText = (dom.look && dom.look.text) || '';
  const rawLower = rawLook.toLowerCase();
  const contentTypes = (doc && Array.isArray(doc.content)) ? doc.content.map(c => c && c.type) : [];
  const c = {};
  c.doc_present = !!doc && doc.schema_version === 'artboard-1';
  c.doc_content_types = contentTypes;
  c.doc_generation = (doc && doc.generation) || null;
  c.doc_critic_scores = (doc && doc.generation && doc.generation.critic && doc.generation.critic.scores) || null;
  c.doc_repairs = (doc && doc.generation && doc.generation.repairs) || 0;
  c.doc_attempts = (doc && doc.generation && doc.generation.attempts) || 0;
  c.doc_fallback = !!(doc && (doc.degraded || (doc.generation && doc.generation.fallback)));
  c.doc_verifier = (doc && doc.verifier) || '';
  c.clarify_ok = !!(rec.clarify && !rec.clarify.degraded && Array.isArray(rec.clarify.map) && rec.clarify.map.length >= 3);
  c.round_ok = !!(c.doc_present && r.task && Array.isArray(doc.content) && doc.content.length > 0
    && itype && ['text', 'choice', 'board', 'regions', 'canvas', 'code'].includes(itype)
    && !r.degraded && !r.look_degraded && !r.task_degraded && !r.error && !c.doc_fallback);
  c.control_type = itype;
  const probeC = dom.control || {};
  c.control_matches_dom = !!probe && (
    (itype === 'board' && probeC.boardDom && probeC.boardCells === (Number(scene.w || 0) * Number(scene.h || 0)))
    || (itype === 'choice' && probeC.opts > 0)
    || (itype === 'regions' && probeC.regionTargets === Number(probeC.regionCountDoc || 0) && probeC.regionTargets > 0)
    || (itype === 'canvas' && probeC.canvasDom)
    || ((itype === 'text' || itype === 'code') && probeC.tbox)
  );
  c.board_cells = probe ? probeC.boardCells : 0;
  c.board_size = scene.w || null;
  c.board_w = scene.w || null;
  c.board_h = scene.h || null;
  c.board_shape = scene.shape || '';
  c.board_theme = scene.theme || '';
  c.board_placement = scene.placement || '';
  c.board_pieces_total = pieces.length;
  c.board_stones_total = pieces.length;
  c.board_stone_types = pieces.map(p => ({ x: p.x, y: p.y, type: p.type, side: p.side }));
  c.board_piece_types = pieceTypes;
  c.board_piece_type_count = pieceTypes.length;
  c.board_distinct_piece_colors = Array.from(new Set(pieceTypes.map(p => p.color).filter(Boolean))).length;
  c.board_sides = Array.isArray(inter.sides) ? inter.sides : (Array.isArray(scene.sides) ? scene.sides : []);
  c.board_can_pick_sides = !!inter.canPickSides;
  c.board_side_buttons = probe ? probeC.sideButtons : 0;
  c.board_interaction_mode = inter.mode || '';
  c.board_stones_with_color_field = stonesWithColor.length;
  c.board_stones_colorless = Math.max(0, pieces.length - stonesWithColor.length);
  const renderedPieces = probe ? probeC.pieceCount : 0;
  let whiteRendered = 0, blackRendered = 0;
  const pieceStats = (probe && probeC.pieceStats) || {};
  for (const [k, n] of Object.entries(pieceStats)) {
    if (k.includes('fill=#F5F7F8')) whiteRendered += n;
    else if (k.includes('fill=#1B2026')) blackRendered += n;
  }
  c.board_rendered_black = blackRendered;
  c.board_rendered_white = whiteRendered;
  c.board_rendered_pieces = renderedPieces;
  c.board_piece_render_matches = renderedPieces === pieces.length;
  c.board_click_targets = probe ? probeC.boardCells : 0;
  c.board_picks_rendered = probe && probeC.picksRendered ? probeC.picksRendered : 0;
  c.task_mentions_white_or_black = /白子|白棋|黑子|黑棋|白方|黑方|白|黑/.test(task);
  c.task_mentions_stone_color_but_colorless = c.task_mentions_white_or_black && pieces.length > 0
    && (c.board_stones_colorless > 0 || (new Set(pieceTypes.map(p => p.color).filter(Boolean)).size < 2 && /白|黑/.test(task)));
  // task asks user to place a specific side -> board must expose side choice and that side
  const placeSideMatch = task.match(/(?:落|放|摆|放置|下一?)(?:一颗|一枚|一个)?(白子|黑子|白棋|黑棋|白方|黑方)/)
    || task.match(/(白方|黑方|白棋|黑棋).{0,8}(?:落子|走子|下)/);
  const wantedSide = placeSideMatch ? (/白/.test(placeSideMatch[0]) ? 'white' : 'black') : '';
  c.task_requires_place_side = wantedSide;
  c.board_side_choice_available = !wantedSide || (inter.mode === 'place' && c.board_sides.some(s => /white|白|black|黑/.test(String(s)) && String(s).toLowerCase().includes(wantedSide === 'white' ? 'white' : 'black'))
    && (c.board_sides.length >= 2 && (inter.canPickSides || c.board_side_buttons >= 2)));
  c.board_renders_white_and_black = whiteRendered > 0 && blackRendered > 0;
  c.look_filled_paths_default_black = dom.look ? dom.look.filledPaths : 0;
  c.look_svg_count = dom.look ? dom.look.svgCount : 0;
  c.look_img_count = dom.look ? dom.look.imgCount : 0;
  c.look_text_len = dom.look ? dom.look.textLen : 0;
  c.look_shape_count = dom.look ? (dom.look.shapes || []).length : 0;
  c.look_has_diagram = c.look_svg_count > 0 || contentTypes.some(t => t === 'svg' || t === 'board' || t === 'regions' || t === 'canvas');
  c.sanitizer_removed_something = !!(dom.look && Object.keys(dom.look.rawFlags).some(k => dom.look.rawFlags[k] && !dom.look.renderedFlags[k]));
  c.look_raw_flags = dom.look ? dom.look.rawFlags : {};
  c.look_rendered_flags = dom.look ? dom.look.renderedFlags : {};
  const rc = dom.renderCheck || null;
  c.render_check_ok = rc ? !!rc.ok : null;
  c.render_check_issues = rc ? (rc.issues || []) : ['missing render_check'];
  c.render_check_metrics = rc ? (rc.metrics || null) : null;
  c.layout_overflow = !!(dom.surface && (dom.surface.scrollWidth > dom.surface.clientWidth + 2))
    || !!(dom.look && dom.look.overflowKids && dom.look.overflowKids.length > 0)
    || (dom.bodyScrollWidth > dom.viewport.w + 2)
    || !!(rc && rc.metrics && rc.metrics.overflow && rc.metrics.overflow.length);
  // generalized answer leakage check on visible look text
  let leak = false;
  const phrases = /正确答案|应该选|正确落子|正解是|答案就是/;
  if (phrases.test(lookText)) leak = true;
  if (itype === 'choice') {
    const opts = Array.isArray(inter.options) ? inter.options : [];
    leak = leak || opts.some(o => o && String(o).length >= 2 && lookText.includes(String(o).trim()));
    if (ak.choice && String(ak.choice).length >= 2 && lookText.includes(String(ak.choice).trim())) leak = true;
  }
  if (itype === 'board' && answers.length) {
    for (const p of answers) {
      if (p && p.x != null && p.y != null) {
        const label = String.fromCharCode(65 + Number(p.x)) + (Number(p.y) + 1);
        if (lookText.toUpperCase().includes(label)) { leak = true; break; }
      }
    }
  }
  if (itype === 'regions' && Array.isArray(ak.regions)) {
    for (const rid of ak.regions) {
      if (rid && String(rid).length >= 2 && lookText.includes(String(rid))) { leak = true; break; }
    }
  }
  if ((itype === 'text' || itype === 'code') && ak.reference_answer && String(ak.reference_answer).length >= 6 && lookText.includes(String(ak.reference_answer))) leak = true;
  c.look_contains_answer_or_options = leak;
  c.look_mentions_answer_like_phrase = phrases.test(lookText);
  const taskNeedsVisual = /标出|圈出|摆出|放|画|选择|连出|排列|填图|标注|棋盘|电路图|图表|坐标|数轴|示意图|指出|圈出|连线/.test(task);
  const lookWantsVisual = /(棋盘|电路|图|示意|透视|构图|和弦|五线谱|数轴|坐标|分子|结构|色环|标|表)/.test(itemText + task);
  c.task_heuristic_needs_visual = taskNeedsVisual || lookWantsVisual;
  c.control_is_text = itype === 'text';
  c.visual_expected_but_text_control = c.control_is_text && (rec.category === 'board' || rec.category === 'arts' || taskNeedsVisual);
  c.interaction_ok = rec.interaction ? !!rec.interaction.ok : false;
  c.look_task_item_present = { goal: String(r.goal || ''), item_index: r.item_index, item_text: itemText, task };
  c.task_mentions_color = /白|黑/.test(task);
  c.all_ok_basic = c.clarify_ok && c.round_ok && c.control_matches_dom && !c.layout_overflow && c.render_check_ok !== false;
  return c;
}

async function runOne(entry, opts = {}) {
  const id = entry.id;
  const started = Date.now();
  let rec = {
    id, category: entry.category || opts.category || '', name: entry.name, ask: entry.ask,
    started_at: new Date().toISOString()
  };
  const traceBefore = traceLineCount();
  let startSeq = 0, endSeq = 0;
  try {
    const fixed = entry.fixedInput;
    rec.fixed_inputs = { direction: fixed.direction, goal: fixed.goal, item: fixed.item, map: fixed.map };
    // 1) Pi agent generates the ArtboardDoc in an isolated temp workdir.
    let pi;
    let piWall;
    if (flag('reuse-pi')) {
      const runDir = path.join(OUT, 'pi_runs', id);
      const prev = readJson(path.join(runDir, 'result.json'));
      pi = { ...prev };
      pi.artboardText = fs.existsSync(path.join(runDir, 'artboard.json')) ? fs.readFileSync(path.join(runDir, 'artboard.json'), 'utf8') : '';
      piWall = prev.wall_ms || 0;
    } else {
      const piStarted = Date.now();
      pi = await runPiRound(fixed, {
        outDir: OUT,
        maxTokens: PI_MAX_TOKENS,
        maxTurns: PI_MAX_TURNS,
        timeoutMs: PI_TIMEOUT_MS,
      });
      piWall = Date.now() - piStarted;
    }
    rec.pi = {
      model: pi.model,
      tokens: pi.tokens,
      wall_ms: pi.wall_ms,
      turns: pi.turns,
      stop_reason: pi.stop_reason,
      exit_code: pi.exit_code,
      tool_counts: pi.tool_counts,
      tool_calls: pi.tool_calls,
      artboard_source: pi.artboard_source,
      validation: pi.validation,
      final_text: pi.final_text,
      events_path: `pi_runs/${id}/events.jsonl`,
    };
    const pendingPath = path.join(TEMP_RUN, PI_EVAL_DOC);
    fs.writeFileSync(pendingPath, pi.artboardText || '{}');
    const m1 = await postMark('start:' + id);
    startSeq = m1.seq;
    // 2) Feed the doc through the real app acceptance path + render.
    const st = await page.evaluate(async ({ name, goal, map }) => {
      return await window.__TAURI__.core.invoke('create_direction', { name, goal, map });
    }, { name: fixed.direction, goal: fixed.goal, map: fixed.map });
    const stateInfo = { active: st.active, goal: st.goal, needs_onboarding: st.needs_onboarding };
    const round = await page.evaluate(async () => await window.__TAURI__.core.invoke('get_round', {}));
    rec.clarify = entry.savedClarify || null;
    rec.direction = { name: stateInfo && stateInfo.active, goal: stateInfo && stateInfo.goal };
    rec.round = round;
    rec.pi_duration_ms = piWall;
    const m2 = await postMark('end:' + id);
    endSeq = m2.seq;
    rec.llm_calls = readProxyCallsBetween(startSeq, endSeq);
    rec.trace = readTraceDelta(traceBefore);

    // Render the real round in the real board window.
    await page.evaluate(async () => { try { await window.__TAURI__.core.invoke('open_board'); } catch (e) {} });
    await page.reload({ waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#content .b-cols', { timeout: 45000 });
    await sleep(500);
    const rawLook = (round && round.look_html) || '';
    const control = (round && round.control) || {};
    const task = (round && round.task) || '';
    const doc = (round && round.doc) || null;
    const dom = await domProbe(rawLook, control, task, doc);
    rec.dom = dom;
    const shotFile = path.join(OUT_SCREEN, `${id}.png`);
    await page.screenshot({ path: shotFile });
    rec.screenshot = path.relative(OUT, shotFile).replace(/\\/g, '/');
    const inter = await interactionProbe(control, doc);
    rec.interaction = inter;
    // Extra screenshot for interactions that changed UI meaningfully (board picks).
    if (control && control.type === 'board' && inter.ok) {
      const shot2 = path.join(OUT_SCREEN, `${id}--clicked.png`);
      await page.screenshot({ path: shot2 });
      rec.screenshot_clicked = path.relative(OUT, shot2).replace(/\\/g, '/');
    }
    rec.checks = deterministicChecks(rec, dom, dom.control);
    rec.item_text = (round && Array.isArray(round.items) && round.items[round.item_index]) ? round.items[round.item_index].text : '';
    rec.app_duration_ms = Date.now() - started;
    rec.duration_ms = rec.app_duration_ms + piWall;

    if (WITH_SECOND) {
      try {
        const ctl = control || {};
        const inter2 = (doc && doc.interaction) || {};
        const ak2 = (doc && doc.answer_key) || {};
        let did = '';
        if (inter2.type === 'board' && Array.isArray(ak2.points) && ak2.points[0]) {
          const p0 = ak2.points[0];
          did = String.fromCharCode(65 + Number(p0.x)) + (Number(p0.y) + 1) + (p0.side ? '(' + p0.side + ')' : '');
        } else if (inter2.type === 'regions' && Array.isArray(ak2.regions) && ak2.regions[0]) {
          did = String(ak2.regions[0]);
        } else if (inter2.type === 'choice') {
          did = ak2.choice ? String(ak2.choice) : (Array.isArray(ak2.choices) && ak2.choices.length ? ak2.choices.join('、') : ((inter2.options && inter2.options[0]) || 'A'));
        } else if (ctl.type === 'board' && Array.isArray(ctl.answer) && ctl.answer[0] && Array.isArray(ctl.answer[0])) {
          const r0 = Number(ctl.answer[0][0]), c0 = Number(ctl.answer[0][1]);
          did = String.fromCharCode(65 + c0) + (r0 + 1);
        } else if (ctl.type === 'choice' && Array.isArray(ctl.options) && ctl.options[0]) {
          did = String(ctl.options[0]);
        } else {
          did = 'QA 测试作答';
        }
        const fb = await page.evaluate(async ({ task, did, control }) => {
          return await window.__TAURI__.core.invoke('submit_round', { task, did, self_note: '', control });
        }, { task, did, control });
        rec.submit = { did, feedback: fb };
        const r2 = await page.evaluate(async () => await window.__TAURI__.core.invoke('get_round', { fresh: true }));
        rec.second_round = r2;
        const m3 = await postMark('end2:' + id);
        rec.llm_calls_second = readProxyCallsBetween(endSeq, m3.seq);
        endSeq = m3.seq;
      } catch (e) {
        rec.submit_error = String(e && e.message || e);
      }
    }
  } catch (e) {
    rec.error = String(e && (e.stack || e.message || e));
    try {
      if (!endSeq) { const m = await postMark('end-error:' + id); endSeq = m.seq; rec.llm_calls = readProxyCallsBetween(startSeq, endSeq); }
    } catch (e2) {}
    rec.trace = readTraceDelta(traceBefore);
    rec.duration_ms = Date.now() - started;
    // capture failure UI if possible
    try {
      const shotFile = path.join(OUT_SCREEN, `${id}--error.png`);
      await page.screenshot({ path: shotFile });
      rec.screenshot = path.relative(OUT, shotFile).replace(/\\/g, '/');
    } catch (e3) {}
  }
  rec = scrubDeep(rec, OWNER_KEY);
  atomicWrite(path.join(OUT_RECORDS, `${id}.json`), JSON.stringify(rec, null, 2));
  return rec;
}

async function main() {
  fs.mkdirSync(OUT_SCREEN, { recursive: true });
  fs.mkdirSync(OUT_RECORDS, { recursive: true });
  const savedList = fs.readFileSync(FIXED_RECORDS, 'utf8').split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x));
  const savedById = {};
  for (const r of savedList) savedById[r.id] = r;
  const fx = readJson(path.join(RM_ROOT, 'fixtures', 'go-owner.json'));
  const order = ['go-owner-fixture', 'negotiation', 'philosophy', 'algorithms', 'film-language', 'piano-theory', 'color-theory', 'junior-math', 'mechanics'];
  let list = order.filter(id => savedById[id]).map(id => {
    const s = savedById[id];
    let fixedInput;
    if (id === 'go-owner-fixture') {
      fixedInput = { id, direction: fx.direction, goal: fx.goal, item: fx.item, map: fx.map };
    } else {
      fixedInput = {
        id,
        direction: s.direction && s.direction.name,
        goal: s.direction && s.direction.goal,
        item: s.item_text || (s.clarify && s.clarify.map && s.clarify.map[0]),
        map: (s.clarify && s.clarify.map) || [],
      };
    }
    return { id, category: s.category || '', name: s.name, ask: s.ask, fixedInput, savedClarify: s.clarify || null };
  });
  const only = arg('only', '');
  if (only) {
    const ids = String(only).split(',').map(s => s.trim()).filter(Boolean);
    list = list.filter(d => ids.includes(d.id));
  }
  const limit = Number(arg('limit', 0));
  if (limit > 0) list = list.slice(0, limit);

  prepareIsolatedDir();
  await startProxy();
  await launchAppAndConnect();
  console.log(`[matrix] app ready; ${list.length} domains; out=${OUT}`);
  const all = [];
  const summaryPath = path.join(OUT, 'records.jsonl');
  for (let i = 0; i < list.length; i++) {
    const entry = list[i];
    process.stdout.write(`[matrix] ${i + 1}/${list.length} ${entry.id} ${entry.name} ... `);
    const rec = await runOne(entry);
    all.push(rec);
    fs.appendFileSync(summaryPath, JSON.stringify(rec) + '\n');
    console.log(rec.error ? `ERROR ${String(rec.error).slice(0, 120)}` : `ok ${rec.duration_ms}ms type=${rec.checks && rec.checks.control_type} look_svg=${rec.checks && rec.checks.look_svg_count} inter=${rec.interaction && rec.interaction.ok}`);
    await sleep(150);
  }
  atomicWrite(path.join(OUT, 'raw_index.json'), JSON.stringify({
    generated_at: new Date().toISOString(),
    app: APP, model: 'pi-agent deepseek/deepseek-flash + deterministic acceptance (no LLM in app path)', domains: list.length,
    with_second_round: WITH_SECOND, records: all.map(r => ({ id: r.id, category: r.category, name: r.name, error: r.error || '', screenshot: r.screenshot || '', pi: r.pi ? { tokens: r.pi.tokens, turns: r.pi.turns, wall_ms: r.pi.wall_ms, stop_reason: r.pi.stop_reason } : null }))
  }, null, 2));
  console.log(`[matrix] done -> ${summaryPath}`);
}

main().catch(e => { console.error(e); process.exitCode = 1; }).finally(async () => {
  try { if (browser) await browser.close(); } catch (e) {}
  try { if (appProc && !appProc.killed) appProc.kill(); } catch (e) {}
  try { if (proxyProc && !proxyProc.killed) proxyProc.kill(); } catch (e) {}
  if (!flag('keep-temp') && TEMP_RUN) {
    try { fs.rmSync(TEMP_RUN, { recursive: true, force: true }); } catch (e) {}
  } else if (TEMP_RUN) {
    console.log('[matrix] kept temp dir:', TEMP_RUN);
  }
});
