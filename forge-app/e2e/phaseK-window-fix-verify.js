/* Phase K2 real Tauri/WebView2 verification for the desktop window fixes:
   - Rounded borderless window over a desktop-colored backdrop with NO square shadow/backing
     (raw alpha capture + pixel analysis + composited screenshots)
   - Drag region attribute + 8 resize handles wired in the real WebView
   - Programmatic resize/move via Win32 + min-size clamp via resize_board
   - Window geometry persistence across an app restart (isolated FORGE_DATA_DIR)
   - Responsive layout probes at 760x600 / 900x700 / 1100x760 / 1280x800 / 1400x900
   Never touches the owner's data dir; never uses a real API key.
   Usage: node e2e/phaseK-window-fix-verify.js */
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
const OUT = path.resolve(arg('out', path.join(ROOT, 'qa', 'phaseK-v3-ui', 'window-fix')));
const SHOTS = path.join(OUT, 'screenshots');
const CDP_PORT = Number(arg('cdp-port', 9410));
const SIZES = [[760, 600], [900, 700], [1100, 760], [1280, 800], [1400, 900]];

let TEMP_RUN = '', DATA_DIR = '', WEBVIEW_DIR = '', appProc = null, browser = null, page = null;

function scrub(s) {
  if (typeof s !== 'string') return s;
  return s.replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]').replace(/Bearer\s+[A-Za-z0-9._-]{8,}/gi, 'Bearer [REDACTED]');
}
function win32(action, opts) {
  opts = opts || {};
  const args = ['-ExecutionPolicy', 'Bypass', '-File', path.resolve(__dirname, 'win32.ps1'), '-Action', action];
  if (opts.pid) args.push('-ProcId', String(opts.pid));
  if (opts.hwnd) args.push('-Hwnd', String(opts.hwnd));
  if (opts.x !== undefined) args.push('-X', String(opts.x));
  if (opts.y !== undefined) args.push('-Y', String(opts.y));
  if (opts.w !== undefined) args.push('-W', String(opts.w));
  if (opts.h !== undefined) args.push('-H', String(opts.h));
  const out = execFileSync('powershell', args, { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim());
}
function probeWindows(pid) {
  const probe = win32('probe');
  const wins = (probe.windows || []).filter(w => !pid || Number(w.pid) === Number(pid));
  const board = wins.find(w => String(w.title || '').includes('黑板')) || null;
  return { workArea: probe.workArea, wins, board };
}
function psJson(script) {
  const out = execFileSync('powershell', ['-NoProfile', '-Command', script], { encoding: 'utf8', timeout: 30000 });
  return JSON.parse(out.trim() || '[]');
}
function testProcesses() {
  const wd = String(WEBVIEW_DIR || '').replace(/'/g, "''");
  const script = `Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'forge.exe' -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -like '*${wd}*') } | Select-Object ProcessId,Name | ConvertTo-Json -Compress`;
  const rows = psJson(script);
  const list = Array.isArray(rows) ? rows : (rows ? [rows] : []);
  return list.map(r => ({ pid: Number(r.ProcessId), name: String(r.Name || '') }));
}
async function launch(dataDir, webviewDir, port) {
  fs.mkdirSync(path.join(dataDir, 'logs'), { recursive: true });
  fs.mkdirSync(webviewDir, { recursive: true });
  const env = {
    ...process.env,
    FORGE_DATA_DIR: dataDir,
    WEBVIEW2_USER_DATA_FOLDER: webviewDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-allow-origins=*`
  };
  appProc = spawn(APP, [], { env, cwd: path.dirname(APP), stdio: ['ignore', 'pipe', 'pipe'] });
  const logPath = path.join(TEMP_RUN, `app-${Date.now()}.log`);
  const stream = fs.createWriteStream(logPath);
  appProc.stdout.pipe(stream); appProc.stderr.pipe(stream);
  let targets = null;
  for (let i = 0; i < 100; i++) {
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
  page = null;
  for (let i = 0; i < 80; i++) {
    page = ctx.pages().find(p => p.url().includes('board.html'));
    if (page) break;
    await sleep(200);
  }
  if (!page) throw new Error('board page not found');
  page.on('pageerror', e => console.error('[board pageerror]', scrub(String(e)).slice(0, 220)));
  await page.waitForFunction(() => !!(window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke), null, { timeout: 20000 });
  return logPath;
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
async function invoke(cmd, args) {
  return page.evaluate(([c, a]) => window.__TAURI__.core.invoke(c, a || {}), [cmd, args || {}]);
}
async function waitInner(w, h, timeoutMs) {
  const end = Date.now() + (timeoutMs || 4000);
  let cur = null;
  while (Date.now() < end) {
    cur = await page.evaluate(() => ({ w: innerWidth, h: innerHeight }));
    if (Math.abs(cur.w - w) <= 2 && Math.abs(cur.h - h) <= 2) return cur;
    await sleep(120);
  }
  return cur;
}
async function resizeBoardTo(pid, w, h, x, y) {
  const cur = probeWindows(pid);
  if (!cur.board) throw new Error('board window not found');
  const px = x === undefined ? cur.board.x : x;
  const py = y === undefined ? cur.board.y : y;
  win32('set-rect', { hwnd: cur.board.hwnd, x: px, y: py, w, h });
  await sleep(220);
  let inner = await waitInner(w, h, 2500);
  if (Math.abs(inner.w - w) > 2 || Math.abs(inner.h - h) > 2) {
    // Account for any outer/inner difference (should be 0 for borderless shadowless window).
    const r = probeWindows(pid).board;
    win32('set-rect', { hwnd: r.hwnd, x: px, y: py, w: w + (w - inner.w), h: h + (h - inner.h) });
    await sleep(200);
    inner = await waitInner(w, h, 2500);
  }
  return { inner, win: probeWindows(pid).board };
}
async function layoutProbe(selector) {
  return page.evaluate((sel) => {
    const el = document.querySelector(sel);
    const r = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    const body = getComputedStyle(document.body);
    const top = document.querySelector('.sp-topbar, .ag-topbar, .b-rail');
    const handles = Array.from(document.querySelectorAll('[data-resize-dir]'));
    const inp = document.querySelector('input[data-field=ask], .pf-keywrap');
    const cta = document.querySelector('[data-act="save-provider"], [data-agent-act="start-plan"]');
    const ir = inp ? inp.getBoundingClientRect() : null;
    const cr = cta ? cta.getBoundingClientRect() : null;
    return {
      viewport: { w: innerWidth, h: innerHeight },
      shell: { l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) },
      radius: parseFloat(cs.borderTopLeftRadius),
      shadow: cs.boxShadow || '',
      bodyBg: body.backgroundColor,
      bodyPad: body.padding,
      overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1,
      drag: top ? top.getAttribute('data-tauri-drag-region') : null,
      handles: handles.length,
      controlsIn: !!(ir && cr && ir.left >= -1 && ir.right <= innerWidth + 1 && cr.left >= -1 && cr.right <= innerWidth + 1),
      dpr: window.devicePixelRatio || 1
    };
  }, selector);
}
const onlyInset = css => !css || css === 'none' || css.split(/,(?![^(]*\))/).every(part => /inset/.test(part));
async function captureDesktopShot(name, dpr) {
  const rawPath = path.join(SHOTS, name.replace(/\.png$/, '.raw.png'));
  const outPath = path.join(SHOTS, name);
  await page.screenshot({ path: rawPath, omitBackground: true });
  const ps = execFileSync('powershell', [
    '-ExecutionPolicy', 'Bypass', '-File', path.resolve(__dirname, 'window-fix-shots.ps1'),
    '-Raw', rawPath, '-Out', outPath, '-Radius', String(22 * dpr)
  ], { encoding: 'utf8', timeout: 30000 });
  const stats = JSON.parse(ps.trim());
  fs.unlinkSync(rawPath);
  return stats;
}
async function verifySizeSequence(pid, label, selector) {
  const results = [];
  for (const [w, h] of SIZES) {
    const res = await resizeBoardTo(pid, w, h, 100, 80);
    const probe = await layoutProbe(selector);
    const stats = await captureDesktopShot(`desktop-${label}_${w}x${h}.png`, probe.dpr);
    const fills = Math.abs(probe.shell.l) <= 1 && Math.abs(probe.shell.t) <= 1 && Math.abs(probe.shell.w - w) <= 2 && Math.abs(probe.shell.h - h) <= 2;
    const cornersClean = stats.corners_alpha.every(a => a <= 2);
    // Window surface is glass (alpha ~0.9), so edge pixels are translucent but clearly present.
    const edgesOpaque = stats.edges_alpha.every(a => a >= 180);
    const noSquare = stats.corner_outside_max_alpha <= 2 && stats.corner_outside_opaque_px === 0;
    results.push({
      size: `${w}x${h}`, inner: res.inner, win: res.win,
      shell: probe.shell, overflow: probe.overflow, controlsIn: probe.controlsIn,
      radius: probe.radius, shadow: probe.shadow, drag: probe.drag, handles: probe.handles,
      dpr: probe.dpr, shot: path.relative(ROOT, path.join(SHOTS, `desktop-${label}_${w}x${h}.png`)),
      alpha: { corners: stats.corners_alpha, edges: stats.edges_alpha, outsideMax: stats.corner_outside_max_alpha, outsideOpaque: stats.corner_outside_opaque_px },
      ok: !!(
        Math.abs(res.inner.w - w) <= 2 && Math.abs(res.inner.h - h) <= 2 &&
        fills && probe.radius >= 20 && onlyInset(probe.shadow) && probe.bodyBg === 'rgba(0, 0, 0, 0)' &&
        !probe.overflow && probe.controlsIn && probe.drag === 'deep' && probe.handles === 8 &&
        cornersClean && edgesOpaque && noSquare
      )
    });
  }
  return results;
}

async function main() {
  fs.mkdirSync(SHOTS, { recursive: true });
  TEMP_RUN = path.join(os.tmpdir(), `sparky-windowfix-${process.pid}-${Date.now()}`);
  DATA_DIR = path.join(TEMP_RUN, 'data');
  const report = {
    started_at: new Date().toISOString(),
    app: path.relative(ROOT, APP),
    data_dir_isolated: true,
    assertions: {}, stages: {}, failures: []
  };
  let logPath = '';
  try {
    WEBVIEW_DIR = path.join(TEMP_RUN, 'webview1');
    logPath = await launch(DATA_DIR, WEBVIEW_DIR, CDP_PORT);
    const pid = appProc.pid;
    await invoke('open_board');
    await page.waitForSelector('.b-onboarding', { timeout: 20000 });
    await sleep(500);

    const winInfo = probeWindows(pid);
    report.stages.initial = { workArea: winInfo.workArea, board: winInfo.board };
    report.assertions.window_visible_and_min_size = !!(winInfo.board && winInfo.board.w >= 760 && winInfo.board.h >= 600 && winInfo.board.visible);
    report.assertions.tauri_window_flags = await page.evaluate(async () => {
      const w = window.__TAURI__.window.getCurrentWindow();
      return { resizable: await w.isResizable(), decorated: await w.isDecorated() };
    }).then(r => r.resizable === true && r.decorated === false).catch(() => false);

    // A) onboarding over desktop backdrop at all sizes
    const obSizes = await verifySizeSequence(pid, 'onboarding', '#surface');
    report.stages.onboarding = obSizes;
    report.assertions.onboarding_no_square_shadow_and_layout = obSizes.every(s => s.ok);

    // Save a dummy local provider (isolated data dir only) so the Agent entry view can be captured too.
    await page.locator('[data-field="p_key"]').fill('qa-window-fix-local-key-not-real');
    await page.locator('[data-act="save-provider"]').click();
    await page.waitForSelector('[data-agent-entry]', { timeout: 20000 });
    await sleep(500);
    const entrySizes = await verifySizeSequence(pid, 'entry', '.ag-shell');
    report.stages.entry = entrySizes;
    report.assertions.entry_no_square_shadow_and_layout = entrySizes.every(s => s.ok);

    // B) real Tauri resize_board min-size clamp (760x600 floor)
    await invoke('resize_board', { w: 300, h: 200 });
    await sleep(500);
    const afterClamp = await page.evaluate(() => ({ w: innerWidth, h: innerHeight }));
    report.stages.min_size_clamp = afterClamp;
    report.assertions.min_size_clamp_760x600 = afterClamp.w >= 760 && afterClamp.h >= 600;

    // C) move/resize + persistence across restart
    const wa = winInfo.workArea;
    const targetW = Math.max(760, Math.min(980, wa.w - 240));
    const targetH = Math.max(600, Math.min(680, wa.h - 220));
    const targetX = wa.x + 120;
    const targetY = wa.y + 90;
    const moved = await resizeBoardTo(pid, targetW, targetH, targetX, targetY);
    await sleep(500);
    const geomFile = path.join(DATA_DIR, 'window-board.json');
    // Force-save via hide (also verifies hide keeps the saved geometry).
    await invoke('hide_board');
    await sleep(500);
    const savedGeom = fs.existsSync(geomFile) ? JSON.parse(fs.readFileSync(geomFile, 'utf8')) : null;
    report.stages.geometry = { target: { x: targetX, y: targetY, w: targetW, h: targetH }, actual: moved.win, saved: savedGeom };
    const geomSane = !!savedGeom && savedGeom.w >= 760 && savedGeom.h >= 600 &&
      Math.abs(savedGeom.x - moved.win.x) <= 6 && Math.abs(savedGeom.y - moved.win.y) <= 6 &&
      Math.abs(savedGeom.w - targetW) <= 6 && Math.abs(savedGeom.h - targetH) <= 6;
    report.assertions.geometry_saved_on_move_resize = geomSane;

    // quit cleanly, relaunch with same data dir, verify restored geometry
    await invoke('quit').catch(() => {});
    for (let i = 0; i < 50; i++) { await sleep(200); if (!appProc || appProc.exitCode !== null) break; }
    const exit1 = appProc ? appProc.exitCode : null;
    await stopApp();
    await sleep(300);
    WEBVIEW_DIR = path.join(TEMP_RUN, 'webview2');
    logPath = await launch(DATA_DIR, WEBVIEW_DIR, CDP_PORT + 1);
    const pid2 = appProc.pid;
    await invoke('open_board');
    await page.waitForSelector('[data-agent-entry]', { timeout: 20000 });
    await sleep(700);
    const restored = probeWindows(pid2).board;
    const restoredProbe = await layoutProbe('.ag-shell');
    const restoredShot = await captureDesktopShot('desktop-restored-entry.png', restoredProbe.dpr);
    report.stages.restart = { exit_code: exit1, restored_window: restored, probe: restoredProbe, alpha: restoredShot.alpha };
    report.assertions.geometry_restored_after_restart = !!restored && !!moved.win &&
      Math.abs(restored.x - moved.win.x) <= 6 && Math.abs(restored.y - moved.win.y) <= 6 &&
      Math.abs(restored.w - targetW) <= 6 && Math.abs(restored.h - targetH) <= 6;
    report.assertions.restored_window_rounded_no_shadow = restoredShot.corners_alpha.every(a => a <= 2) &&
      restoredShot.corner_outside_max_alpha <= 2 && restoredShot.corner_outside_opaque_px === 0 && onlyInset(restoredProbe.shadow);
    report.assertions.restored_layout_no_overflow = !restoredProbe.overflow &&
      Math.abs(restoredProbe.shell.w - targetW) <= 2 && Math.abs(restoredProbe.shell.h - targetH) <= 2;

    // D) Tauri drag region + resize handle DOM in the real WebView
    const chrome = await page.evaluate(() => {
      const top = document.querySelector('.ag-topbar');
      const handles = Array.from(document.querySelectorAll('[data-resize-dir]'));
      const expected = { North: 'ns-resize', South: 'ns-resize', East: 'ew-resize', West: 'ew-resize', NorthEast: 'nesw-resize', SouthWest: 'nesw-resize', NorthWest: 'nwse-resize', SouthEast: 'nwse-resize' };
      return {
        drag: top ? top.getAttribute('data-tauri-drag-region') : null,
        topCursor: top ? getComputedStyle(top).cursor : '',
        handles: handles.map(el => ({ dir: el.getAttribute('data-resize-dir'), cursor: getComputedStyle(el).cursor, pe: getComputedStyle(el).pointerEvents })),
        cursorsOk: handles.length === 8 && handles.every(el => expected[el.getAttribute('data-resize-dir')] === getComputedStyle(el).cursor && getComputedStyle(el).pointerEvents === 'auto'),
        tauriWindowApi: !!(window.__TAURI__ && window.__TAURI__.window && typeof window.__TAURI__.window.getCurrentWindow === 'function')
      };
    });
    report.stages.chrome = chrome;
    report.assertions.real_webview_drag_region_and_8_handles = chrome.drag === 'deep' && /grab/.test(chrome.topCursor) &&
      chrome.handles.length === 8 && chrome.cursorsOk && chrome.tauriWindowApi;

    // quit at the end
    const beforeQuit = testProcesses();
    await invoke('quit').catch(() => {});
    for (let i = 0; i < 50; i++) { await sleep(200); if (!appProc || appProc.exitCode !== null) break; }
    await sleep(900);
    const lingering = testProcesses();
    report.stages.quit = { before: beforeQuit.length, lingering: lingering.length, exit_code: appProc ? appProc.exitCode : null };
    report.assertions.quit_clean = lingering.length === 0;
  } catch (e) {
    report.error = scrub(String(e && e.stack || e)).slice(0, 1200);
  } finally {
    try { await stopApp(); } catch (e) {}
  }
  report.failures = Object.entries(report.assertions).filter(([, v]) => !v).map(([k]) => k);
  report.ok = !report.error && report.failures.length === 0;
  fs.mkdirSync(OUT, { recursive: true });
  fs.writeFileSync(path.join(OUT, 'WINDOW-FIX-VERIFY.json'), scrub(JSON.stringify(report, null, 2)));
  if (logPath && fs.existsSync(logPath)) {
    fs.writeFileSync(path.join(OUT, 'window-fix-app.log'), scrub(fs.readFileSync(logPath, 'utf8')).slice(0, 6000));
  }
  console.log(JSON.stringify({
    ok: report.ok, error: report.error || '', assertions: report.assertions, failures: report.failures,
    sizes_checked: SIZES.map(s => s.join('x')), out: OUT
  }, null, 2));
  process.exitCode = report.ok ? 0 : 1;
}
main();
