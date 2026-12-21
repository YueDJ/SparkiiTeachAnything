/* FORGE Phase A real-model domain matrix harness.
   Runs the REAL current Rust command layer inside a real Tauri/WebView2 app
   (isolated FORGE_DATA_DIR + local capture proxy in front of the real LLM),
   one learning direction per domain:
     clarify -> create_direction -> get_round -> real page reload/render -> DOM probe + screenshot.
   Never touches the owner's real data dir and never logs API keys.
   Usage:
     node run-matrix.js --app <forge.exe> --settings <settings.json> [options]
   Options:
     --out <dir>            artifact dir (default ../../qa/domain-matrix-phaseA)
     --domains <file>       domains.json (default ./domains.json)
     --only id1,id2         only these domain ids
     --limit N              first N domains (after --only)
     --cdp-port 9333 --proxy-port 8799
     --with-second-round    after submit_round, request fresh next round too
     --owner-go             also run owner Go fixture (fixed direction/map item)
     --keep-temp            keep isolated temp data dir
*/
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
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
const ROOT = __dirname;
const APP = arg('app', path.resolve(ROOT, '..', '..', 'src-tauri', 'target', 'debug', 'forge.exe'));
const SETTINGS_SRC = arg('settings', path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json'));
const OUT = path.resolve(arg('out', path.resolve(ROOT, '..', '..', 'qa', 'domain-matrix-phaseA')));
const DOMAINS_FILE = path.resolve(arg('domains', path.join(ROOT, 'domains.json')));
const CDP_PORT = Number(arg('cdp-port', 9333));
const PROXY_PORT = Number(arg('proxy-port', 8799));
const WITH_SECOND = flag('with-second-round');
const OWNER_GO = flag('owner-go');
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
    path.join(ROOT, 'capture-proxy.js'),
    '--port', String(PROXY_PORT), '--upstream', 'https://api.deepseek.com', '--log', log
  ], { stdio: ['ignore', 'pipe', 'pipe'] });
  proxyProc.stdout.on('data', d => process.stdout.write('[proxy] ' + d));
  proxyProc.stderr.on('data', d => process.stderr.write('[proxy-err] ' + d));
  return sleep(400);
}

function prepareIsolatedDir() {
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

async function domProbe(rawLook, control, task) {
  return await page.evaluate(({ rawLook, control, task }) => {
    const q = s => document.querySelector(s);
    const qa = s => Array.from(document.querySelectorAll(s));
    const content = q('#content');
    const surface = q('#surface');
    const lookEl = q('.look');
    const ctrlEl = q('.ctrl');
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
      for (const el of Array.from(lookEl.children)) {
        const r = el.getBoundingClientRect();
        if (r.right > lr.right + 2 || r.left < lr.left - 2) {
          overflowKids.push({ tag: el.tagName.toLowerCase(), right: Math.round(r.right), lookRight: Math.round(lr.right) });
        }
      }
    }
    return {
      viewport: { w: innerWidth, h: innerHeight },
      surface: sr ? {
        x: Math.round(sr.x), y: Math.round(sr.y), w: Math.round(sr.width), h: Math.round(sr.height),
        scrollWidth: surface.scrollWidth, clientWidth: surface.clientWidth,
        scrollHeight: surface.scrollHeight, clientHeight: surface.clientHeight
      } : null,
      bodyScrollWidth: document.documentElement.scrollWidth,
      look: lookEl ? {
        text: lookText.slice(0, 2000),
        textLen: lookText.length,
        htmlLen: lookHtml.length,
        rect: lookRect ? { w: Math.round(lookRect.width), h: Math.round(lookRect.height) } : null,
        svgCount: lookEl.querySelectorAll('svg').length,
        imgCount: lookEl.querySelectorAll('img').length,
        svgHasViewBox: lookSvg ? !!lookSvg.getAttribute('viewBox') : false,
        shapes: lookShapes.slice(0, 80),
        filledPaths: lookShapes.filter(s => s.tag === 'path' && s.fill && s.fill !== 'none' && s.stroke && s.stroke !== 'none').length,
        rawFlags, renderedFlags,
        overflowKids
      } : null,
      taskPresent: !!q('.task'),
      taskText: (q('.task') ? q('.task').innerText : '').slice(0, 600),
      control: {
        rawType: control && control.type,
        boardDom: !!q('#goWrap'),
        boardSvg: !!boardSvg,
        boardCells: qa('[data-act="cell"]').length,
        boardCircles: circles.length,
        circleStats,
        goCap: q('#goCap') ? q('#goCap').innerText.trim() : '',
        opts: qa('.opt').length,
        choiceOn: qa('.opt.on').length,
        tbox: !!q('textarea.tbox'),
        submitDisabled: q('#submitBtn') ? q('#submitBtn').disabled : null
      },
      hintsBtn: !!q('[data-act="hint"]'),
      clickableActs: qa('[data-act]').reduce((acc, el) => {
        const a = el.getAttribute('data-act');
        acc[a] = (acc[a] || 0) + 1;
        return acc;
      }, {}),
      feedbackPresent: !!q('.b-foot'),
      degradedBadge: q('.degrade-badge') ? q('.degrade-badge').innerText : '',
      contentTextPreview: content ? (content.innerText || '').slice(0, 800) : ''
    };
  }, { rawLook, control, task });
}

async function interactionProbe(control) {
  try {
    if (control && control.type === 'board') {
      const before = await page.evaluate(() => {
        const cap = document.querySelector('#goCap');
        return { cap: cap ? cap.innerText.trim() : '', picks: document.querySelectorAll('#goWrap svg circle[stroke="#9CC6D2"]').length };
      });
      const clicked = await page.evaluate(() => {
        const cells = Array.from(document.querySelectorAll('#goWrap svg circle[data-act="cell"]'));
        if (!cells.length) return null;
        const pick = cells[Math.floor(cells.length / 2)];
        const key = pick.getAttribute('data-r') + ',' + pick.getAttribute('data-c');
        pick.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, view: window }));
        return { key };
      });
      await sleep(200);
      const after = await page.evaluate(() => {
        const cap = document.querySelector('#goCap');
        const svg = document.querySelector('#goWrap svg');
        const circles = svg ? Array.from(svg.querySelectorAll('circle')) : [];
        const picks = circles.filter(c => (c.getAttribute('stroke') || '') === '#9CC6D2').length;
        return { cap: cap ? cap.innerText.trim() : '', picks, submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null };
      });
      return { kind: 'board', clicked, before, after, ok: !!clicked && after.cap !== before.cap && after.cap.length > 0 };
    }
    if (control && control.type === 'choice') {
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
    const before = await page.evaluate(() => ({ tbox: !!document.querySelector('textarea.tbox') }));
    const typed = await page.evaluate(() => {
      const el = document.querySelector('textarea.tbox');
      if (!el) return false;
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
      setter.call(el, 'QA 测试作答');
      el.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    });
    await sleep(100);
    const after = await page.evaluate(() => ({
      value: document.querySelector('textarea.tbox') ? document.querySelector('textarea.tbox').value : '',
      submitDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
    }));
    return { kind: 'text', typed, before, after, ok: typed && after.value.length > 0 };
  } catch (e) {
    return { kind: control && control.type, error: String(e && e.message || e) };
  }
}

function deterministicChecks(rec, dom, probe) {
  const r = rec.round || {};
  const control = r.control || {};
  const rawLook = String(r.look_html || '');
  const task = String(r.task || '');
  const items = Array.isArray(r.items) ? r.items : [];
  const itemText = items[r.item_index] ? (items[r.item_index].text || '') : '';
  const stones = Array.isArray(control.stones) ? control.stones : [];
  const stoneEntriesWithColor = stones.filter(s => Array.isArray(s) ? s.length >= 3 : (s && typeof s === 'object'));
  const answers = Array.isArray(control.answer) ? control.answer : [];
  const lookText = (dom.look && dom.look.text) || '';
  const rawLower = rawLook.toLowerCase();
  const c = {};
  c.clarify_ok = !!(rec.clarify && !rec.clarify.degraded && Array.isArray(rec.clarify.map) && rec.clarify.map.length >= 3);
  c.round_ok = !!(r.look_html && r.task && control && ['text', 'choice', 'board'].includes(control.type) && !r.degraded && !r.look_degraded && !r.task_degraded && !r.error);
  c.control_type = control.type || '';
  c.control_matches_dom = probe && ((control.type === 'board' && probe.boardDom) || (control.type === 'choice' && probe.opts > 0) || (control.type === 'text' && probe.tbox));
  c.board_cells = probe ? probe.boardCells : 0;
  c.board_size = control.size || null;
  c.board_stones_total = stones.length;
  c.board_stones_with_color_field = stoneEntriesWithColor.length;
  c.board_stones_colorless = Math.max(0, stones.length - stoneEntriesWithColor.length);
  const renderedCircleStats = (probe && probe.circleStats) || {};
  let whiteRendered = 0, blackRendered = 0, transparentHits = 0, picksRendered = 0;
  for (const [k, n] of Object.entries(renderedCircleStats)) {
    if (k.includes('fill=#F5F7F8')) whiteRendered += n;
    else if (k.includes('fill=transparent')) transparentHits += n;
    else if (k.includes('fill=#1B2026')) {
      if (k.includes('stroke=#9CC6D2')) picksRendered += n;
      else blackRendered += n;
    }
  }
  c.board_rendered_black = blackRendered;
  c.board_rendered_white = whiteRendered;
  c.board_click_targets = transparentHits;
  c.task_mentions_white_or_black = /白子|白棋|黑子|黑棋|白方|黑方/.test(task);
  c.task_mentions_stone_color_but_colorless = c.task_mentions_white_or_black && c.board_stones_colorless > 0 && stones.length > 0;
  c.look_filled_paths_default_black = dom.look ? dom.look.filledPaths : 0;
  c.look_svg_count = dom.look ? dom.look.svgCount : 0;
  c.look_img_count = dom.look ? dom.look.imgCount : 0;
  c.look_text_len = dom.look ? dom.look.textLen : 0;
  c.sanitizer_removed_something = !!(dom.look && Object.keys(dom.look.rawFlags).some(k => dom.look.rawFlags[k] && !dom.look.renderedFlags[k]));
  c.look_raw_flags = dom.look ? dom.look.rawFlags : {};
  c.look_rendered_flags = dom.look ? dom.look.renderedFlags : {};
  c.layout_overflow = !!(dom.surface && (dom.surface.scrollWidth > dom.surface.clientWidth + 2)) || !!(dom.look && dom.look.overflowKids && dom.look.overflowKids.length > 0) || (dom.bodyScrollWidth > dom.viewport.w + 2);
  // basic answer leakage check on visible look text
  let leak = false;
  if (control.type === 'choice' && Array.isArray(control.options)) {
    leak = control.options.some(o => o && String(o).length >= 2 && lookText.includes(String(o).trim()));
  }
  if (control.type === 'board' && answers.length && control.multi !== true) {
    for (const p of answers) {
      if (Array.isArray(p) && p.length >= 2) {
        const label = String.fromCharCode(65 + Number(p[1])) + (Number(p[0]) + 1);
        if (lookText.toUpperCase().includes(label)) { leak = true; break; }
      }
    }
  }
  c.look_contains_answer_or_options = leak;
  c.look_mentions_answer_like_phrase = /正确答案|应该下|应该选|正确落子|正解是/.test(lookText);
  const taskNeedsVisual = /标出|圈出|摆出|画出|画出|选择|连出|排列|填图|标注|画出|画一|棋盘|电路图|图表|坐标|数轴/.test(task);
  const lookWantsVisual = /(棋盘|电路|图|示意|透视|构图|和弦|五线谱|数轴|坐标|分子|结构)/.test(itemText + task);
  c.task_heuristic_needs_visual = taskNeedsVisual || lookWantsVisual;
  c.control_is_text = control.type === 'text';
  c.visual_expected_but_text_control = c.control_is_text && (rec.category === 'board' || rec.category === 'arts' || taskNeedsVisual);
  c.interaction_ok = rec.interaction ? !!rec.interaction.ok : false;
  c.look_task_item_present = {
    goal: String(r.goal || ''),
    item_index: r.item_index,
    item_text: itemText,
    task
  };
  // domain independent "white/black pieces possibly expected" flag
  c.task_mentions_color = /白|黑/.test(task);
  c.all_ok_basic = c.clarify_ok && c.round_ok && c.control_matches_dom && !c.layout_overflow;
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
    const m1 = await postMark('start:' + id);
    startSeq = m1.seq;
    let clarify = null;
    let round = null;
    let stateInfo = null;
    if (entry.fixtureGo) {
      const fx = readJson(path.join(ROOT, 'fixtures', 'go-owner.json'));
      // clarify is still real to capture what clarify says for 围棋; then use owner's actual map.
      clarify = await page.evaluate(async (ask) => {
        return await window.__TAURI__.core.invoke('clarify', { text: ask });
      }, entry.ask || '我想学围棋');
      const st = await page.evaluate(async ({ direction, goal, map }) => {
        return await window.__TAURI__.core.invoke('create_direction', { name: direction, goal, map });
      }, { direction: fx.direction, goal: fx.goal, map: fx.map });
      stateInfo = { active: st.active, goal: st.goal, needs_onboarding: st.needs_onboarding };
      round = await page.evaluate(async () => await window.__TAURI__.core.invoke('get_round', {}));
    } else {
      clarify = await page.evaluate(async (ask) => {
        return await window.__TAURI__.core.invoke('clarify', { text: ask });
      }, entry.ask);
      if (!clarify || !Array.isArray(clarify.map) || !clarify.map.length) throw new Error('clarify returned no map');
      const directionName = entry.name;
      const st = await page.evaluate(async ({ name, goal, map }) => {
        return await window.__TAURI__.core.invoke('create_direction', { name, goal, map });
      }, { name: directionName, goal: clarify.goal, map: clarify.map });
      stateInfo = { active: st.active, goal: st.goal, needs_onboarding: st.needs_onboarding };
      round = await page.evaluate(async () => await window.__TAURI__.core.invoke('get_round', {}));
    }
    rec.clarify = clarify;
    rec.direction = { name: stateInfo && stateInfo.active, goal: stateInfo && stateInfo.goal };
    rec.round = round;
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
    const dom = await domProbe(rawLook, control, task);
    rec.dom = dom;
    const shotFile = path.join(OUT_SCREEN, `${id}.png`);
    await page.screenshot({ path: shotFile });
    rec.screenshot = path.relative(OUT, shotFile).replace(/\\/g, '/');
    const inter = await interactionProbe(control);
    rec.interaction = inter;
    // Extra screenshot for interactions that changed UI meaningfully (board picks).
    if (control && control.type === 'board' && inter.ok) {
      const shot2 = path.join(OUT_SCREEN, `${id}--clicked.png`);
      await page.screenshot({ path: shot2 });
      rec.screenshot_clicked = path.relative(OUT, shot2).replace(/\\/g, '/');
    }
    rec.checks = deterministicChecks(rec, dom, dom.control);
    rec.item_text = (round && Array.isArray(round.items) && round.items[round.item_index]) ? round.items[round.item_index].text : '';
    rec.duration_ms = Date.now() - started;

    if (WITH_SECOND) {
      try {
        const ctl = control || {};
        let did = '';
        if (ctl.type === 'board' && Array.isArray(ctl.answer) && ctl.answer[0] && Array.isArray(ctl.answer[0])) {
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
  const domainsDoc = readJson(DOMAINS_FILE);
  let list = domainsDoc.domains.slice();
  if (OWNER_GO) {
    const fx = readJson(path.join(ROOT, 'fixtures', 'go-owner.json'));
    list.unshift({ id: 'go-owner-fixture', category: 'board', name: fx.direction, ask: '我想学围棋', fixtureGo: true });
  }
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
    app: APP, model: 'configured real provider via capture proxy', domains: list.length,
    with_second_round: WITH_SECOND, records: all.map(r => ({ id: r.id, category: r.category, name: r.name, error: r.error || '', screenshot: r.screenshot || '' }))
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
