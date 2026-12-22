/* Real-browser render + interaction probes for agent-page prototype cases.
   Loads the host shell in Chromium (system Chrome/Edge via Playwright), waits for the
   sandboxed page ready/probe events, drives the manifest qa_driver (hint -> wrong ->
   correct), checks post-render heuristics, sandbox isolation, screenshots at 1280x800
   and 900x700, and saves probe.json. */
'use strict';
const fs = require('fs');
const path = require('path');
const { startServer, CSP_PAGE } = require('./server');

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
function findBrowserExe() {
  const list = [
    process.env.SPARKY_CHROME || '',
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
  ].filter(Boolean);
  return list.find(p => fs.existsSync(p)) || undefined;
}
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function createRenderer(qaRoot) {
  const pw = loadPlaywright();
  const browser = await pw.chromium.launch({ headless: true, executablePath: findBrowserExe(), args: ['--no-sandbox'] });
  const srv = await startServer(qaRoot);
  return {
    pw, browser, srv, url: srv.url,
    close: async () => { try { await browser.close(); } catch (e) {} try { await srv.close(); } catch (e) {} },
  };
}

async function runActions(frame, actions) {
  for (const a of (actions || [])) {
    if (!a || !a.action) throw new Error('invalid qa action: ' + JSON.stringify(a));
    const loc = a.selector ? frame.locator(a.selector).first() : null;
    if (a.action === 'click') await loc.click({ timeout: 5000 });
    else if (a.action === 'fill') await loc.fill(String(a.value === undefined ? '' : a.value), { timeout: 5000 });
    else if (a.action === 'select') await loc.selectOption(String(a.value), { timeout: 5000 });
    else if (a.action === 'press') await loc.press(String(a.key || 'Enter'), { timeout: 5000 });
    else if (a.action === 'wait') await sleep(Number(a.ms) || 200);
    else throw new Error('unsupported qa action: ' + a.action);
    await sleep(140);
  }
}

async function hostGeometry(page) {
  return page.evaluate(() => {
    const shell = document.getElementById('shell').getBoundingClientRect();
    const frame = document.getElementById('frame-wrap').getBoundingClientRect();
    const app = getComputedStyle(document.querySelector('.app'));
    return {
      vw: window.innerWidth, vh: window.innerHeight,
      docScrollWidth: document.documentElement.scrollWidth,
      docClientWidth: document.documentElement.clientWidth,
      docScrollHeight: document.documentElement.scrollHeight,
      shell: { left: Math.round(shell.left), top: Math.round(shell.top), right: Math.round(window.innerWidth - shell.right), bottom: Math.round(window.innerHeight - shell.bottom), w: Math.round(shell.width), h: Math.round(shell.height) },
      frame: { left: Math.round(frame.left), top: Math.round(frame.top), right: Math.round(window.innerWidth - frame.right), bottom: Math.round(window.innerHeight - frame.bottom), w: Math.round(frame.width), h: Math.round(frame.height) },
      appPadding: app.padding,
    };
  });
}

function analyzeProbeChecks(state, hostGeoms) {
  const failures = [], warnings = [];
  const probe = state.renderChecks;
  if (!probe) failures.push('no_post_render_probe');
  else {
    if (probe.doc.overflowX > 2) failures.push(`horizontal_overflow:${probe.doc.overflowX}px`);
    if (!probe.text || probe.text.length < 8) failures.push('empty_visible_text');
    if (probe.external && probe.external.length) failures.push('external_resource_reference');
    if (probe.edges && probe.edges.edgeHuggingCount > 0) failures.push(`edge_hugging:${probe.edges.edgeHuggingCount}`);
    if (probe.text && probe.text.minFont !== null && probe.text.minFont < 12) failures.push(`tiny_font:${probe.text.minFont}px`);
    if (probe.text && probe.text.minFont !== null && probe.text.minFont < 13) warnings.push(`small_font:${probe.text.minFont}px`);
    if (probe.text && probe.text.tinyFontCount > 0) warnings.push(`tiny_font_count:${probe.text.tinyFontCount}`);
    if (probe.contrast && probe.contrast.lowCount > 0) warnings.push(`low_contrast_count:${probe.contrast.lowCount}`);
    if (probe.interactive && probe.interactive.smallTargetCount > 0) warnings.push(`small_tap_targets:${probe.interactive.smallTargetCount}`);
    if (probe.styling && probe.styling.tokenUses === 0) failures.push('no_design_tokens_used');
    if (probe.styling && probe.styling.tokenUses > 0 && probe.styling.tokenUses < 3) warnings.push('few_design_token_uses:' + probe.styling.tokenUses);
    if (probe.innerScrollX && probe.innerScrollX.length) warnings.push('inner_horizontal_scroll_containers:' + probe.innerScrollX.length);
  }
  for (const g of hostGeoms) {
    if (!g) continue;
    if (g.docScrollWidth > g.docClientWidth + 1) failures.push(`host_horizontal_overflow@${g.vw}:${g.docScrollWidth}>${g.docClientWidth}`);
    if (g.shell.left < 24) failures.push(`shell_left_margin_lt24@${g.vw}:${g.shell.left}`);
    if (g.shell.right < 24) failures.push(`shell_right_margin_lt24@${g.vw}:${g.shell.right}`);
    if (g.shell.top < 24) failures.push(`shell_top_margin_lt24@${g.vw}:${g.shell.top}`);
    if (g.shell.bottom < 0) warnings.push(`shell_below_fold@${g.vw}:${g.shell.bottom}`);
  }
  if (state.fallback) failures.push('unexpected_fallback:' + state.fallback.reason);
  if (!state.ready) failures.push('page_not_ready');
  return { pass: failures.length === 0, failures, warnings };
}

async function frameSandboxChecks(frame) {
  return frame.evaluate(async () => {
    const out = {};
    try { void parent.document; out.parentDom = 'accessible'; } catch (e) { out.parentDom = 'blocked:' + e.name; }
    try { void top.location.href; out.topLocation = 'accessible'; } catch (e) { out.topLocation = 'blocked:' + e.name; }
    try { void localStorage.getItem('sparky'); out.localStorage = 'accessible'; } catch (e) { out.localStorage = 'blocked:' + e.name; }
    try { void document.cookie; out.cookie = 'accessible'; } catch (e) { out.cookie = 'blocked:' + e.name; }
    try { out.tauri = typeof window.__TAURI__ + '/' + typeof window.__TAURI_INTERNALS__; } catch (e) { out.tauri = 'error'; }
    try {
      const resp = await fetch('https://example.com/sparky-sandbox-probe');
      out.fetch = 'ok:' + resp.status;
    } catch (e) { out.fetch = 'blocked:' + String(e && e.message || e).slice(0, 70); }
    try {
      out.bridgeMessages = (window.sparky && window.sparky.getHostMessages) ? window.sparky.getHostMessages().map(m => m.type) : [];
      out.sparkyVersion = window.sparky && window.sparky.version;
      out.bridgeReady = !!(window.__sparkyBridge && window.__sparkyBridge.state.ready);
      out.submittedCount = (window.__sparkyBridge && window.__sparkyBridge.state.submitted || []).length;
    } catch (e) { out.bridgeError = String(e && e.message || e); }
    return out;
  });
}

/* Render + drive one case. opts: {caseRel, outDir, prefix, expectFallback, drive, serverRoot?} */
async function renderCase(renderer, opts) {
  const caseRel = opts.caseRel;
  const outDir = opts.outDir || path.join(renderer.qaRoot || '', caseRel);
  fs.mkdirSync(outDir, { recursive: true });
  const prefix = opts.prefix || 'page';
  const started = Date.now();
  const page = await renderer.browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const consoleMessages = [], pageErrors = [];
  page.on('console', m => { if (m.type() === 'error' || m.type() === 'warning') consoleMessages.push({ type: m.type(), text: m.text().slice(0, 300) }); });
  page.on('pageerror', e => pageErrors.push(String(e && e.message || e).slice(0, 400)));
  const screenshots = [];
  const shot = async (name) => {
    const file = path.join(outDir, name);
    await page.screenshot({ path: file });
    screenshots.push(name);
  };
  const result = { caseRel, prefix, screenshots, startedAt: new Date(started).toISOString() };
  try {
    const url = renderer.url + '/?case=' + encodeURIComponent(caseRel) + (opts.forceFallback ? '&forceFallback=1' : '');
    await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => {
      const h = window.__sparkyHost;
      if (!h) return false;
      const s = h.getState();
      return !!(s.fallback || s.ready);
    }, null, { timeout: 10000 });

    if (opts.expectFallback || opts.forceFallback) {
      await page.waitForFunction(() => { const s = window.__sparkyHost.getState(); return !!s.fallback; }, null, { timeout: 8000 });
      await sleep(300);
      const st = await page.evaluate(() => window.__sparkyHost.getState());
      const dom = await page.evaluate(() => ({
        bodyFallback: document.body.dataset.fallback || '',
        fallbackVisible: !document.getElementById('fallback').hidden,
        fallbackText: (document.getElementById('fallback').innerText || '').slice(0, 1200),
        frameHidden: document.getElementById('page-frame').classList.contains('hidden'),
        statusText: document.getElementById('status-text').textContent,
      }));
      await shot(`${prefix}-1280x800-fallback.png`);
      await page.setViewportSize({ width: 900, height: 700 }); await sleep(350);
      await shot(`${prefix}-900x700-fallback.png`);
      result.state = st; result.dom = dom;
      result.checks = {
        pass: !!st.fallback && dom.bodyFallback === '1' && dom.fallbackVisible && dom.frameHidden && /ARTBOARDDOC/i.test(dom.fallbackText || ''),
        failures: [], warnings: [],
      };
      if (!result.checks.pass) result.checks.failures.push('fallback_not_rendered');
      result.wallMs = Date.now() - started;
      fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
      return result;
    }

    await page.waitForFunction(() => {
      const s = window.__sparkyHost.getState();
      return !!(s.fallback || (s.ready && s.renderChecks));
    }, null, { timeout: 9000 });
    await sleep(280);
    let state = await page.evaluate(() => window.__sparkyHost.getState());
    const frame = page.frames().find(f => f !== page.mainFrame());
    if (!frame) throw new Error('sandboxed iframe not found');

    const hostGeom1280 = await hostGeometry(page);
    await shot(`${prefix}-1280x800-initial.png`);
    await page.setViewportSize({ width: 900, height: 700 });
    await sleep(520);
    const hostGeom900 = await hostGeometry(page);
    await shot(`${prefix}-900x700-initial.png`);
    await page.setViewportSize({ width: 1280, height: 800 });
    await sleep(420);
    state = await page.evaluate(() => window.__sparkyHost.getState());
    const hostGeom1280After = await hostGeometry(page);

    result.hostGeometry = { '1280x800': hostGeom1280, '900x700': hostGeom900, '1280x800-after': hostGeom1280After };
    result.pageFrameAttrs = await page.evaluate(() => {
      const f = document.getElementById('page-frame');
      let hostDocAccess = '';
      try { const d = f.contentDocument; hostDocAccess = d ? 'accessible' : 'null'; } catch (e) { hostDocAccess = 'blocked:' + e.name; }
      return { sandbox: f.getAttribute('sandbox'), referrerpolicy: f.getAttribute('referrerpolicy'), hostDocAccess };
    });

    // ---- hint overlay + host->page message
    const hintChecks = { clicked: false, visible: false, text: '', bridgeReceivedHint: false };
    if (Array.isArray(state.manifest && state.manifest.hints) && state.manifest.hints.length) {
      await page.click('#btn-hint'); await sleep(220);
      hintChecks.clicked = true;
      hintChecks.visible = await page.isVisible('#hint-panel');
      hintChecks.text = (await page.textContent('#hint-panel') || '').trim().replace(/\s+/g, ' ').slice(0, 300);
      await shot(`${prefix}-1280x800-hint.png`);
      const fm = await frame.evaluate(() => (window.sparky && window.sparky.getHostMessages ? window.sparky.getHostMessages().map(m => m.type) : []));
      hintChecks.bridgeReceivedHint = fm.includes('hint');
      await page.click('#hint-close'); await sleep(120);
    }
    result.hint = hintChecks;

    // ---- wrong attempt -> feedback -> correct attempt
    const qa = (state.manifest && state.manifest.qa_driver) || null;
    const attempts = [];
    let interaction = { wrongTested: false, correctTested: false, errors: [] };
    if (opts.drive !== false && qa) {
      try {
        await runActions(frame, qa.wrong);
        await runActions(frame, qa.submit);
        const t0 = Date.now();
        const waitMs = (qa && /rubric|code/.test(((state.manifest.verifier || {}).type) || '')) ? 25000 : 8000;
        await page.waitForFunction(n => window.__sparkyHost.getState().attempts.length >= n, 1, { timeout: waitMs });
        state = await page.evaluate(() => window.__sparkyHost.getState());
        attempts.push(state.attempts[0]);
        interaction.wrongTested = true;
        await sleep(220);
        await shot(`${prefix}-1280x800-wrong.png`);
        await runActions(frame, qa.correct);
        await runActions(frame, qa.submit);
        await page.waitForFunction(n => window.__sparkyHost.getState().attempts.length >= n, 2, { timeout: waitMs });
        state = await page.evaluate(() => window.__sparkyHost.getState());
        attempts.push(state.attempts[1]);
        interaction.correctTested = true;
        await sleep(280);
        await shot(`${prefix}-1280x800-correct.png`);
        await page.setViewportSize({ width: 900, height: 700 }); await sleep(480);
        const hostGeom900Correct = await hostGeometry(page);
        await shot(`${prefix}-900x700-correct.png`);
        result.hostGeometry['900x700-correct'] = hostGeom900Correct;
        await page.setViewportSize({ width: 1280, height: 800 }); await sleep(360);
      } catch (e) {
        interaction.errors.push(String(e && e.message || e).slice(0, 300));
      }
    } else if (opts.drive !== false) {
      interaction.errors.push('manifest has no qa_driver');
    }
    result.interaction = interaction;
    result.attempts = attempts;

    // ---- theme toggle (host->page)
    let themeCheck = null;
    try {
      await page.click('#btn-theme'); await sleep(260);
      const light = await page.evaluate(() => ({ theme: window.__sparkyHost.getState().theme, attr: document.documentElement.getAttribute('data-sp-theme') }));
      const fm = await frame.evaluate(() => ({ attr: document.documentElement.getAttribute('data-sp-theme'), msgs: window.sparky.getHostMessages().map(m => m.type) }));
      await page.click('#btn-theme'); await sleep(220);
      themeCheck = { toggledToLight: light.theme === 'light' && light.attr === 'light', frameThemeAttr: fm.attr, frameReceivedTheme: fm.msgs.includes('theme') };
    } catch (e) { themeCheck = { error: String(e && e.message || e).slice(0, 200) }; }
    result.theme = themeCheck;

    // ---- reset (host->page)
    let resetCheck = null;
    try {
      await page.click('#btn-reset'); await sleep(240);
      const fm = await frame.evaluate(() => window.sparky.getHostMessages().map(m => m.type));
      resetCheck = { frameReceivedReset: fm.includes('reset'), feedbackHidden: await page.isHidden('#feedback') };
    } catch (e) { resetCheck = { error: String(e && e.message || e).slice(0, 200) }; }
    result.reset = resetCheck;

    // ---- sandbox isolation checks inside the real generated page
    const consoleBefore = consoleMessages.length;
    const sandbox = await frameSandboxChecks(frame);
    result.sandbox = sandbox;
    result.sandboxConsole = consoleMessages.slice(consoleBefore);

    state = await page.evaluate(() => window.__sparkyHost.getState());
    result.state = state;
    result.pageErrors = pageErrors;
    result.consoleErrors = consoleMessages;

    const checks = analyzeProbeChecks(state, [hostGeom1280, hostGeom900, hostGeom1280After, result.hostGeometry['900x700-correct']]);
    if (opts.drive !== false && qa) {
      if (!interaction.wrongTested || !interaction.correctTested) checks.failures.push('qa_driver_flow_failed:' + interaction.errors.join('|').slice(0, 160));
      else {
        if (attempts[0] && attempts[0].correct !== false) checks.failures.push('wrong_attempt_was_correct');
        if (attempts[0] && attempts[0].error_attribution === 'none') checks.failures.push('wrong_attempt_missing_attribution');
        if (attempts[1] && attempts[1].correct !== true) checks.failures.push('correct_attempt_was_wrong:' + (attempts[1].error_attribution || ''));
      }
      if (hintChecks.clicked && (!hintChecks.visible || !hintChecks.bridgeReceivedHint)) checks.failures.push('hint_overlay_or_bridge_failed');
      if (themeCheck && (!themeCheck.toggledToLight || !themeCheck.frameReceivedTheme)) checks.failures.push('theme_bridge_failed');
      if (resetCheck && (!resetCheck.frameReceivedReset || !resetCheck.feedbackHidden)) checks.failures.push('reset_failed');
    }
    if (result.pageFrameAttrs.sandbox !== 'allow-scripts') checks.failures.push('iframe_sandbox_not_strict');
    if (sandbox.parentDom !== 'blocked:SecurityError' && sandbox.parentDom !== 'blocked') checks.failures.push('parent_dom_not_blocked:' + sandbox.parentDom);
    if (!String(sandbox.fetch).startsWith('blocked')) checks.failures.push('external_fetch_not_blocked:' + sandbox.fetch);
    if (sandbox.localStorage === 'accessible') checks.failures.push('localStorage_accessible');
    if (sandbox.tauri && !sandbox.tauri.startsWith('undefined/undefined')) checks.failures.push('tauri_exposed:' + sandbox.tauri);
    if (pageErrors.length) checks.failures.push('page_errors:' + pageErrors.length);
    result.checks = { pass: checks.failures.length === 0, failures: checks.failures, warnings: checks.warnings };
    result.wallMs = Date.now() - started;
    fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    return result;
  } catch (e) {
    result.error = String(e && e.message || e).slice(0, 600);
    result.pageErrors = pageErrors;
    result.consoleErrors = consoleMessages;
    result.checks = { pass: false, failures: ['probe_exception:' + result.error], warnings: [] };
    result.wallMs = Date.now() - started;
    try {
      await shot(`${prefix}-1280x800-failure.png`);
      fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    } catch (err) {}
    return result;
  } finally {
    try { await page.close(); } catch (e) {}
  }
}

async function runSandboxProbe(renderer, outDir) {
  fs.mkdirSync(outDir, { recursive: true });
  const page = await renderer.browser.newPage({ viewport: { width: 1000, height: 700 } });
  const messages = [];
  await page.exposeFunction('__recordPageMessage', m => messages.push(m));
  const bridgeInline = fs.readFileSync(path.join(__dirname, 'shell', 'bridge.js'), 'utf8').replace(/<\/script/gi, '<\\/script');
  const testDoc = `<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${CSP_PAGE.replace(/"/g, '&quot;')}">
<style>body{background:#0B1015;color:#E2E9EF;font-family:sans-serif;padding:24px}</style>
<script>${bridgeInline}<\/script></head><body>
<h1 id="h">sandbox probe</h1>
<script>
window.sparky.onHostMessage(function(m){ document.body.dataset.lastHost = m.type; if (m.type==='hint') document.getElementById('h').textContent='hint received'; });
window.sparky.ready({probe:true});
window.sparky.submit({type:'text', value:{text:'sandbox-submit'}});
</script></body></html>`;
  const host = `<!doctype html><html><head><meta charset="utf-8"><style>body{margin:0;background:#111;padding:24px}#wrap{width:640px;height:420px;border:1px solid #333}</style></head><body>
<iframe id="f" sandbox="allow-scripts" style="width:100%;height:100%;border:0" srcdoc="${testDoc.replace(/&/g, '&amp;').replace(/"/g, '&quot;')}"></iframe>
<script>
window.__msgs=[];
window.addEventListener('message', function(ev){ if(ev.data && ev.data.source==='sparky-page'){ window.__msgs.push(ev.data); window.__recordPageMessage(ev.data); } });
</script></body></html>`;
  await page.goto(renderer.url + '/tokens.css');
  await page.setContent(host, { waitUntil: 'load' });
  await page.waitForTimeout(800);
  const frame = page.frames().find(f => f !== page.mainFrame());
  if (!frame) throw new Error('sandbox probe frame not found');
  const checks = await frameSandboxChecks(frame);
  const parentSide = await page.evaluate(() => ({
    messages: window.__msgs.map(m => ({ type: m.type, payload: m.payload })),
    iframeSandbox: document.getElementById('f').getAttribute('sandbox'),
    parentDomAccess: (() => { try { const d = document.getElementById('f').contentDocument; return d ? 'accessible' : 'null'; } catch (e) { return 'blocked:' + e.name; } })(),
  }));
  await page.evaluate(() => { const f = document.getElementById('f'); f.contentWindow.postMessage({ source: 'sparky-host', type: 'hint', payload: { index: 0, text: 'probe hint' } }, '*'); });
  await page.waitForTimeout(300);
  const afterHint = await frame.evaluate(() => ({ lastHost: document.body.dataset.lastHost || '', h: document.getElementById('h').textContent, msgs: window.sparky.getHostMessages().map(m => m.type) }));
  const result = {
    at: new Date().toISOString(), csp: CSP_PAGE,
    iframeSandbox: parentSide.iframeSandbox,
    innerChecks: checks,
    parentReceived: parentSide.messages,
    hostToPageHint: afterHint,
    parentDomAccessFromHost: parentSide.parentDomAccess,
    pass: checks.parentDom.startsWith('blocked') && String(checks.fetch).startsWith('blocked') && checks.localStorage !== 'accessible'
      && /undefined\/undefined/.test(checks.tauri || 'undefined/undefined') && parentSide.messages.some(m => m.type === 'ready') && parentSide.messages.some(m => m.type === 'submit')
      && afterHint.lastHost === 'hint' && afterHint.h === 'hint received',
  };
  await page.screenshot({ path: path.join(outDir, 'sandbox-probe.png') });
  fs.writeFileSync(path.join(outDir, 'sandbox-probe.json'), JSON.stringify(result, null, 2));
  await page.close();
  return result;
}

module.exports = { createRenderer, renderCase, runSandboxProbe, loadPlaywright, findBrowserExe };
