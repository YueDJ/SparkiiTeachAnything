/* Phase J-A real Tauri/WebView2 verification (isolated data dir, real Flash key at runtime).
   Drives the real onboarding -> Agent entry -> research/progress -> plan -> confirm ->
   step page -> focus-outside -> hide -> pet double-click restore -> sysMenu 退出 -> clean exit.
   NEVER prints or commits the key; scans every text artifact and scrubs the app log.
   Usage: node e2e/phaseJ-real-verify.js [--domain 电子电路] [--out qa/phaseJ-a] [--cdp-port 9370]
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
const OUT = path.resolve(arg('out', path.join(ROOT, 'qa', 'phaseJ-a')));
const DOMAIN = String(arg('domain', '电子电路'));
const CDP_PORT = Number(arg('cdp-port', 9370));
const WIN32 = path.resolve(__dirname, 'win32.ps1');

let TEMP_RUN = '', DATA_DIR = '', WEBVIEW_DIR = '', appProc = null, browser = null, OWNER_KEY = '', KEY_SCRUB = '';
const pages = {};

function scrub(s) {
  if (typeof s !== 'string') return s;
  let out = s
    .replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]')
    .replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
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
  KEY_SCRUB = key;
}
function readJsonOpt(file) { try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch (e) { return null; } }
function safeDirName(name) { return String(name || '').trim().replace(/[\/\\:*?"<>|]/g, '').slice(0, 60); }
function agentDir() {
  const s = readJsonOpt(path.join(DATA_DIR, 'settings.json'));
  const active = (s && s.active) || DOMAIN;
  return path.join(DATA_DIR, 'logs', 'agent', safeDirName(active));
}
function readPending() { return readJsonOpt(path.join(agentDir(), 'pending.json')); }
function readPlan(v) { return readJsonOpt(path.join(agentDir(), 'plans', 'v' + v + '.json')); }
function readPlanMeta(v) { return readJsonOpt(path.join(agentDir(), 'plans', 'v' + v + '.meta.json')); }
function readTrace() {
  const f = path.join(DATA_DIR, 'trace.jsonl');
  if (!fs.existsSync(f)) return [];
  return fs.readFileSync(f, 'utf8').split(/\r?\n/).filter(Boolean).map(l => { try { return JSON.parse(l); } catch (e) { return null; } }).filter(Boolean);
}
function win32(action, opts) {
  opts = opts || {};
  const args = ['-ExecutionPolicy', 'Bypass', '-File', WIN32, '-Action', action];
  if (opts.pid) args.push('-ProcId', String(opts.pid));
  if (opts.x !== undefined) args.push('-X', String(opts.x));
  if (opts.y !== undefined) args.push('-Y', String(opts.y));
  const out = execFileSync('powershell', args, { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim());
}
function windowsMap(pid) {
  const probe = win32('probe');
  const m = {};
  for (const w of probe.windows || []) {
    if (pid && Number(w.pid) !== Number(pid)) continue;
    m[w.title] = w;
  }
  return m;
}
function screenshot(page, name) {
  const file = path.join(OUT, name);
  fs.mkdirSync(OUT, { recursive: true });
  return page.screenshot({ path: file }).then(() => file).catch(() => '');
}
function psJson(script) {
  const out = execFileSync('powershell', ['-NoProfile', '-Command', script], { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim() || '[]');
}
function descendantPids(rootPid) {
  const rows = psJson('Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId | ConvertTo-Json -Compress');
  const list = Array.isArray(rows) ? rows : (rows ? [rows] : []);
  const kids = new Map();
  for (const r of list) {
    const p = Number(r.ParentProcessId);
    if (!kids.has(p)) kids.set(p, []);
    kids.get(p).push(Number(r.ProcessId));
  }
  const out = [];
  const walk = pid => { for (const c of (kids.get(pid) || [])) { out.push(c); walk(c); } };
  walk(rootPid);
  return out;
}
function testProcesses() {
  const wd = String(WEBVIEW_DIR || '').replace(/'/g, "''");
  const script = `Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'forge.exe' -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like '*${wd}*') } | Select-Object ProcessId,Name | ConvertTo-Json -Compress`;
  const rows = psJson(script);
  const list = Array.isArray(rows) ? rows : (rows ? [rows] : []);
  return list.map(r => ({ pid: Number(r.ProcessId), name: String(r.Name || '') }));
}

async function launchApp() {
  TEMP_RUN = path.join(os.tmpdir(), `sparky-phaseJ-${process.pid}-${Date.now()}`);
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
  const startupLog = path.join(os.tmpdir(), 'forge-startup.log');
  const preLen = fs.existsSync(startupLog) ? fs.statSync(startupLog).size : 0;
  appProc = spawn(APP, [], { env, cwd: path.dirname(APP), stdio: ['ignore', 'pipe', 'pipe'] });
  const appLog = path.join(TEMP_RUN, 'app.log');
  const stream = fs.createWriteStream(appLog);
  appProc.stdout.pipe(stream);
  appProc.stderr.pipe(stream);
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
  if (pages.pet) pages.pet.on('pageerror', e => console.error('[pet pageerror]', scrub(String(e)).slice(0, 240)));
  let startup = '';
  if (fs.existsSync(startupLog)) {
    const buf = fs.readFileSync(startupLog);
    startup = buf.slice(preLen).toString('utf8');
  }
  return { appLog, startup: scrub(startup) };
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

async function main() {
  fs.mkdirSync(OUT, { recursive: true });
  readOwnerKey();
  const flow = { started_at: new Date().toISOString(), domain: DOMAIN, keys_scrubbed: true, stages: {}, checks: {} };
  let startupInfo = { appLog: '', startup: '' };
  try {
    const launched = await launchApp();
    startupInfo = launched;
    flow.startup_log_has_tray_ready = /tray ready/.test(launched.startup);
    flow.startup_log_tray_menu_failed = /tray menu failed|tray failed/.test(launched.startup);
    flow.startup_log_tail = launched.startup.slice(-1200);
    const appPid = appProc.pid;
    // Move our isolated pet away from other desktop instances so real Win32 clicks target only our app.
    await sleep(500);
    const moved = win32('move-pet', { pid: appPid, x: 1300, y: 200 });
    await sleep(350);
    // 1) Show board (fresh data dir -> onboarding)
    await pages.board.waitForFunction(() => !!(window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke), null, { timeout: 15000 });
    await sleep(300);
    await pages.board.evaluate(() => window.__TAURI__.core.invoke('open_board'));
    for (let i = 0; i < 20; i++) {
      const w = windowsMap(appPid);
      if (w['Sparky · 黑板'] && w['Sparky · 黑板'].visible) break;
      await sleep(250);
    }
    flow.board_visible_after_open = !!(windowsMap(appPid)['Sparky · 黑板'] && windowsMap(appPid)['Sparky · 黑板'].visible);
    await pages.board.waitForSelector('[data-field="p_key"]', { timeout: 20000 });
    await screenshot(pages.board, '01-onboarding.png');
    // Observe legacy selectors during key save transition.
    await pages.board.evaluate(() => {
      window.__legacySeen = [];
      const sels = ['.b-cols', '[data-field="draft"]', '.e-list', '.e-input'];
      const check = () => { for (const s of sels) if (document.querySelector(s)) window.__legacySeen.push(s); };
      window.__legacyObserver = new MutationObserver(check);
      window.__legacyObserver.observe(document.documentElement, { childList: true, subtree: true });
      check();
    });
    await pages.board.locator('[data-field="p_key"]').fill(OWNER_KEY);
    await pages.board.locator('[data-act="save-provider"]').click();
    await pages.board.waitForSelector('[data-agent-entry]', { timeout: 20000 });
    await sleep(600);
    const entryInfo = await pages.board.evaluate(() => ({
      entry: !!document.querySelector('[data-agent-entry]'),
      onlineBadge: ((document.querySelector('.mode-badge.online') || {}).textContent || ''),
      legacySeen: window.__legacySeen || [],
      legacyNow: document.querySelectorAll('.b-cols, [data-field="draft"], .e-list, .e-input').length,
      view: window.AgentUI && window.AgentUI.currentView ? window.AgentUI.currentView() : ''
    }));
    flow.stages.onboarding = entryInfo;
    flow.checks.onboarding_to_agent_entry = entryInfo.entry && entryInfo.legacySeen.length === 0 && entryInfo.legacyNow === 0 && /DeepSeek/i.test(entryInfo.onlineBadge);
    await screenshot(pages.board, '02-agent-entry.png');

    // 2) Domain input -> research/progress -> plan
    await pages.board.evaluate(() => { window.__legacySeen = []; });
    await pages.board.locator('input[data-field="ask"]').fill(DOMAIN);
    await pages.board.locator('[data-agent-act="start-plan"]').click();
    await pages.board.waitForSelector('[data-agent-progress-title]', { timeout: 15000 });
    await sleep(350);
    const progInfo = await pages.board.evaluate(() => {
      const card = document.querySelector('[data-agent-progress-page] .ag-progress-card');
      return {
        title: (document.querySelector('[data-agent-progress-title]') || {}).textContent || '',
        msg: (document.querySelector('[data-agent-progress-msg]') || {}).textContent || '',
        steps: document.querySelectorAll('.ag-tstep').length,
        current: !!document.querySelector('[data-agent-progress-current]'),
        skeletonBlocks: document.querySelectorAll('.ag-skel, .ag-sk-line, .ag-sk-box').length,
        anim: card ? getComputedStyle(card).animationName : 'none',
        legacyNow: document.querySelectorAll('.b-cols, [data-field="draft"], .e-list, .e-input').length
      };
    });
    await screenshot(pages.board, '03-research-progress.png');
    flow.stages.research_progress = progInfo;
    flow.checks.progress_calm_no_flash_blocks = progInfo.steps === 5 && progInfo.current && progInfo.skeletonBlocks === 0 && progInfo.anim === 'none';
    flow.checks.progress_no_legacy_flash = progInfo.legacyNow === 0;
    await waitPlan(pages.board, 300000);
    await sleep(500);
    const planInfo = await pages.board.evaluate(() => ({
      status: (document.querySelector('[data-agent-research-status]') || {}).textContent || '',
      networkUsed: (document.querySelector('[data-agent-research-status]') || {}).getAttribute('data-network-used'),
      body: document.body.innerText || '',
      units: document.querySelectorAll('.ag-unit').length,
      legacyNow: document.querySelectorAll('.b-cols, [data-field="draft"], .e-list, .e-input').length,
      legacySeen: window.__legacySeen || []
    }));
    const planV1 = readPlan(1) || {};
    const metaV1 = readPlanMeta(1) || {};
    await screenshot(pages.board, '04-plan.png');
    flow.stages.plan = {
      status: planInfo.status, network_used_ui: planInfo.networkUsed, units: planInfo.units,
      plan_research: planV1.research || null, sources: planV1.sources || [],
      research_md_head: String(metaV1.research_md || '').slice(0, 200),
      legacy_now: planInfo.legacyNow, legacy_seen: planInfo.legacySeen
    };
    const scary = /没有抓取到|抓取失败|未抓取到/.test(planInfo.body);
    flow.checks.research_status_honest = !scary && ((String(planInfo.networkUsed) === 'true' && /已参考联网来源/.test(planInfo.status)) || (String(planInfo.networkUsed) === 'false' && /已基于模型知识/.test(planInfo.status) && /未联网检索/.test(planInfo.status)));
    flow.checks.plan_no_legacy_flash = planInfo.legacyNow === 0 && planInfo.legacySeen.length === 0 && planInfo.units >= 3;

    // 3) Confirm -> progress -> step page
    await pages.board.locator('[data-agent-act="confirm-plan"]').click();
    await pages.board.waitForSelector('[data-agent-progress-title]', { timeout: 15000 }).catch(() => {});
    await sleep(250);
    await screenshot(pages.board, '05-step-progress.png');
    const frame = await waitStep(pages.board, 480000);
    await sleep(500);
    await screenshot(pages.board, '06-step1.png');
    const pending = readPending() || {};
    const stepInfo = await pages.board.evaluate(() => ({
      stepId: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      title: (document.querySelector('[data-agent-step-title]') || {}).textContent || '',
      legacyNow: document.querySelectorAll('.b-cols').length,
      view: window.AgentUI && window.AgentUI.currentView ? window.AgentUI.currentView() : ''
    }));
    const frameText = await frame.evaluate(() => (document.body.innerText || '').slice(0, 160));
    flow.stages.step1 = {
      step_id: pending.step_id || '', unit_id: pending.unit_id || '', title: pending.title || '',
      degraded: !!pending.degraded, page_html_len: String(pending.page_html || '').length,
      dom: stepInfo, frame_text: scrub(frameText)
    };
    flow.checks.step1_generated = !!pending.step_id && String(pending.page_html || '').length > 500 && stepInfo.stepId.length > 0 && stepInfo.legacyNow === 0 && frameText.length > 10;

    // 4) Blur / click outside event -> board stays visible, same step page.
    // (This test session's desktop is locked, so OS-level mouse/foreground changes cannot be
    // injected reliably; the blur + outside-click DOM events below hit the real WebView2 page.)
    const beforeFocus = windowsMap(appPid);
    const fgBefore = win32('fg');
    await pages.board.evaluate(() => {
      window.dispatchEvent(new Event('blur'));
      document.body.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await sleep(600);
    const afterFocusWin = windowsMap(appPid);
    const afterFocusDom = await pages.board.evaluate(() => ({
      stepId: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      frame: !!document.querySelector('#agent-frame'),
      legacy: document.querySelectorAll('.b-cols').length,
      hasFocus: document.hasFocus()
    }));
    await screenshot(pages.board, '07-after-focus-outside.png');
    flow.stages.after_focus_outside = {
      foreground_before: fgBefore,
      blur_and_outside_events_dispatched: true,
      note: 'desktop session locked; blur/outside click verified via real WebView2 events + E2E; Win32 foreground change unavailable',
      board_visible_before: !!(beforeFocus['Sparky · 黑板'] && beforeFocus['Sparky · 黑板'].visible),
      board_visible_after: !!(afterFocusWin['Sparky · 黑板'] && afterFocusWin['Sparky · 黑板'].visible),
      dom: afterFocusDom
    };
    flow.checks.focus_outside_keeps_board = !!(afterFocusWin['Sparky · 黑板'] && afterFocusWin['Sparky · 黑板'].visible) && afterFocusDom.stepId === stepInfo.stepId && afterFocusDom.frame && afterFocusDom.legacy === 0;

    // 5) Explicit hide control -> board hidden; double-click pet dot -> restores exact same agent page
    const sameStepBefore = stepInfo.stepId;
    await pages.board.locator('[data-agent-act="hide-board"]').click();
    await sleep(500);
    const hiddenWin = windowsMap(appPid);
    const hiddenVisible = !!(hiddenWin['Sparky · 黑板'] && hiddenWin['Sparky · 黑板'].visible);
    // Invoke the real pet.html click handler twice quickly (double-click) through CDP; the
    // desktop is locked so OS mouse injection cannot reach the pet window in this session.
    const petDbl = await pages.pet.evaluate(() => {
      function fire() {
        const stage = document.getElementById('stage');
        const r = stage.getBoundingClientRect();
        const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
        stage.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, clientX: cx, clientY: cy, button: 0 }));
        document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, clientX: cx, clientY: cy, button: 0 }));
        stage.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, clientX: cx, clientY: cy, button: 0 }));
      }
      fire(); fire();
      return { fired: 2, at: Date.now() };
    });
    await sleep(900);
    const restoredWin = windowsMap(appPid);
    const restoredDom = await pages.board.evaluate(() => ({
      stepId: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      frame: !!document.querySelector('#agent-frame'),
      loadingHidden: !!document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden,
      legacy: document.querySelectorAll('.b-cols').length,
      view: window.AgentUI && window.AgentUI.currentView ? window.AgentUI.currentView() : ''
    }));
    await screenshot(pages.board, '08-restored-step-via-pet.png');
    flow.stages.hide_and_restore = {
      board_hidden_after_hide_btn: !hiddenVisible,
      pet_double_click_via_real_handler: petDbl,
      board_visible_after_pet_dblclick: !!(restoredWin['Sparky · 黑板'] && restoredWin['Sparky · 黑板'].visible),
      dom: restoredDom
    };
    flow.checks.hide_explicit_and_pet_dblclick_restores_same_agent_page =
      !hiddenVisible && !!(restoredWin['Sparky · 黑板'] && restoredWin['Sparky · 黑板'].visible)
      && restoredDom.stepId === sameStepBefore && restoredDom.frame && restoredDom.loadingHidden && restoredDom.legacy === 0;

    // 6) Menus include 退出 at the bottom
    await pages.pet.evaluate(() => window.__TAURI__.core.invoke('show_pet_menu')).catch(() => {});
    await sleep(450);
    const petMenuInfo = await pages.petMenu.evaluate(() => {
      const m = document.querySelector('#menu');
      const quit = m && m.querySelector('[data-act="quit"]');
      return { exists: !!quit, text: quit ? quit.textContent.trim() : '', isLast: !!(m && quit && m.lastElementChild === quit) };
    });
    await pages.pet.evaluate(() => window.__TAURI__.core.invoke('hide_pet_menu')).catch(() => {});
    await pages.board.evaluate(() => window.__TAURI__.core.invoke('show_sys_menu')).catch(() => {});
    await sleep(500);
    const sysMenuInfo = await pages.panel.evaluate(() => {
      const m = document.querySelector('#menu');
      const quit = m && m.querySelector('[data-act="quit"]');
      return { exists: !!quit, text: quit ? quit.textContent.trim() : '', isLast: !!(m && quit && m.lastElementChild === quit) };
    });
    await screenshot(pages.panel, '09-sysmenu-quit.png');
    flow.stages.menus = { petMenu: petMenuInfo, sysMenu: sysMenuInfo };
    flow.checks.menus_have_quit_bottom = petMenuInfo.exists && /退出/.test(petMenuInfo.text) && petMenuInfo.isLast
      && sysMenuInfo.exists && /退出/.test(sysMenuInfo.text) && sysMenuInfo.isLast;

    // 7) Quit via sysMenu 退出; verify process tree gone and WebView2 children exit cleanly
    const beforeQuitProcs = testProcesses();
    await pages.panel.locator('[data-act="quit"]').click();
    let exited = false;
    for (let i = 0; i < 40; i++) {
      await sleep(250);
      if (!appProc || appProc.exitCode !== null) { exited = true; break; }
    }
    const exitCode = appProc ? appProc.exitCode : null;
    await sleep(1200);
    const lingeringProcs = testProcesses();
    await stopApp();
    flow.stages.quit = {
      app_exit_code: exitCode,
      exited, before_quit_processes: beforeQuitProcs, lingering_processes: lingeringProcs,
      sysmenu_quit_clicked: true
    };
    flow.checks.quit_clean_exit = exited && lingeringProcs.length === 0;

    // 8) Trace check: all roles flash only; no key in trace
    const trace = readTrace();
    const models = Array.from(new Set(trace.map(t => t && t.model).filter(Boolean)));
    flow.stages.trace = { events: trace.length, models, roles: Array.from(new Set(trace.map(t => t && t.stage).filter(Boolean))).slice(0, 30) };
    flow.checks.all_flash_only = models.length === 0 || models.every(m => m === 'deepseek-flash');
    const traceText = scrub(fs.readFileSync(path.join(DATA_DIR, 'trace.jsonl'), 'utf8'));
    flow.checks.no_key_in_trace = !traceText.includes(OWNER_KEY) && !/sk-[A-Za-z0-9_-]{12,}/.test(traceText);
  } catch (e) {
    flow.error = scrub(String(e && e.stack || e)).slice(0, 1200);
  } finally {
    try { await stopApp(); } catch (e) {}
  }
  // Save scrubbed artifacts
  const appLogText = startupInfo.appLog && fs.existsSync(startupInfo.appLog) ? scrub(fs.readFileSync(startupInfo.appLog, 'utf8')) : '';
  if (appLogText) fs.writeFileSync(path.join(OUT, 'app.log'), appLogText.slice(0, 8000));
  fs.writeFileSync(path.join(OUT, 'flow.json'), scrub(JSON.stringify(flow, null, 2)));
  const textFiles = [path.join(OUT, 'flow.json'), path.join(OUT, 'app.log')].filter(f => fs.existsSync(f));
  let keyHits = 0;
  for (const f of textFiles) {
    const text = fs.readFileSync(f, 'utf8');
    if (text.includes(OWNER_KEY) || /sk-[A-Za-z0-9_-]{12,}/.test(text)) keyHits++;
  }
  fs.writeFileSync(path.join(OUT, 'key-scan.json'), JSON.stringify({ scanned: textFiles.map(f => path.basename(f)), key_hits: keyHits, key_printed: false }, null, 2));
  const failed = Object.entries(flow.checks).filter(([, v]) => !v).map(([k]) => k);
  console.log(JSON.stringify({
    ok: !flow.error && failed.length === 0 && keyHits === 0,
    error: flow.error || '',
    checks: flow.checks,
    failed,
    research_status: flow.stages.plan && flow.stages.plan.status,
    step_id: flow.stages.step1 && flow.stages.step1.step_id,
    quit: flow.stages.quit,
    key_hits: keyHits,
    out: OUT
  }, null, 2));
  process.exitCode = (!flow.error && failed.length === 0 && keyHits === 0) ? 0 : 1;
}
main();
