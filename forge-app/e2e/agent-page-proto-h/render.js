/* Playwright helpers for Phase H: plan/negotiation workbench screenshots, progress states,
   real Chromium page snapshots for the Reviewer, and end-to-end in-page learning interaction. */
'use strict';
const fs = require('fs');
const path = require('path');
const { loadPlaywright, findBrowserExe } = require('../agent-page-proto/render-probe');
const { startServer } = require('./server');

const sleep = ms => new Promise(r => setTimeout(r, ms));

async function launchBrowser() {
  const pw = loadPlaywright();
  return pw.chromium.launch({ headless: true, executablePath: findBrowserExe(), args: ['--no-sandbox'] });
}

async function serveQa(qaRoot, gradeHandler) {
  return startServer(qaRoot, { gradeHandler });
}

async function captureWorkbench(browser, baseUrl, domain, view, outPath, opts) {
  opts = opts || {};
  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  const page = await browser.newPage({ viewport: opts.viewport || { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e && e.message || e).slice(0, 300)));
  try {
    await page.goto(baseUrl + '/workbench.html?view=' + encodeURIComponent(view) + '&domain=' + encodeURIComponent(domain), { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => !document.querySelector('.loading') && !document.querySelector('.error'), null, { timeout: 12000 });
    await sleep(350);
    await page.screenshot({ path: outPath });
    if (opts.fullPage) {
      const full = outPath.replace(/\.png$/i, '-full.png');
      await page.screenshot({ path: full, fullPage: true });
      return { file: outPath, full_file: full, title: await page.title(), errors };
    }
    return { file: outPath, title: await page.title(), errors };
  } finally { await page.close(); }
}

async function captureProgress(browser, baseUrl, domain, outPath, opts) {
  opts = opts || {};
  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  const page = await browser.newPage({ viewport: opts.viewport || { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e && e.message || e).slice(0, 300)));
  try {
    await page.goto(baseUrl + '/progress.html?domain=' + encodeURIComponent(domain), { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => !document.querySelector('.loading'), null, { timeout: 12000 });
    await sleep(350);
    await page.screenshot({ path: outPath });
    return { file: outPath, errors };
  } finally { await page.close(); }
}

function summarizeProbe(probe) {
  if (!probe) return null;
  return {
    viewport: probe.viewport, doc: probe.doc, text: probe.text, edges: probe.edges,
    contrast: probe.contrast, interactive: probe.interactive, styling: probe.styling,
    innerScrollX: probe.innerScrollX, external: probe.external, title: probe.title,
  };
}

async function getFrame(page) { return page.frames().find(f => f !== page.mainFrame()); }

async function frameSnapshot(frame) {
  return frame.evaluate(() => {
    const clone = document.documentElement.cloneNode(true);
    ['#sparky-tokens', '#sparky-bridge', '#sparky-probe'].forEach(sel => { const n = clone.querySelector(sel); if (n) n.remove(); });
    clone.querySelectorAll('meta[http-equiv="Content-Security-Policy"]').forEach(n => n.remove());
    const controls = Array.from(document.querySelectorAll('button,input,select,textarea,a,[role="button"]')).map(el => ({
      tag: el.tagName.toLowerCase(), id: el.id || '', type: el.getAttribute('type') || '',
      text: (el.innerText || el.getAttribute('aria-label') || el.getAttribute('placeholder') || '').trim().slice(0, 80),
      value: el.value !== undefined ? String(el.value).slice(0, 80) : '',
      visible: !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length),
    }));
    const svgs = Array.from(document.querySelectorAll('svg')).map(s => ({
      viewBox: s.getAttribute('viewBox') || '', id: s.id || '',
      lines: s.querySelectorAll('line').length, paths: s.querySelectorAll('path').length,
      rects: s.querySelectorAll('rect').length, circles: s.querySelectorAll('circle').length,
      texts: Array.from(s.querySelectorAll('text')).map(t => (t.textContent || '').trim()).filter(Boolean).slice(0, 30),
    }));
    return {
      title: document.title || '',
      visible_text: (document.body.innerText || '').trim().slice(0, 9000),
      controls,
      svgs,
      rendered_html: clone.outerHTML,
      body_text_length: (document.body.innerText || '').trim().length,
    };
  });
}

async function frameSandboxChecks(frame) {
  return frame.evaluate(async () => {
    const out = {};
    try { void parent.document; out.parentDom = 'accessible'; } catch (e) { out.parentDom = 'blocked:' + e.name; }
    try { void top.location.href; out.topLocation = 'accessible'; } catch (e) { out.topLocation = 'blocked:' + e.name; }
    try { void localStorage.getItem('sparky'); out.localStorage = 'accessible'; } catch (e) { out.localStorage = 'blocked:' + e.name; }
    try { void document.cookie; out.cookie = 'accessible'; } catch (e) { out.cookie = 'blocked:' + e.name; }
    try { out.tauri = typeof window.__TAURI__ + '/' + typeof window.__TAURI_INTERNALS__; } catch (e) { out.tauri = 'error'; }
    try { await fetch('https://example.com/sparky-h-sandbox-probe'); out.fetch = 'ok'; } catch (e) { out.fetch = 'blocked:' + String(e && e.message || e).slice(0, 70); }
    try { out.bridgeReady = !!(window.__sparkyBridge && window.__sparkyBridge.state.ready); } catch (e) {}
    return out;
  });
}

/* Load a case in the Phase H host, wait ready/probe, optionally capture full rendered snapshot.
   Used both for Reviewer gate snapshots and for pre-review render checks. */
async function snapshotCase(browser, baseUrl, caseRel, outDir, prefix) {
  fs.mkdirSync(outDir, { recursive: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const pageErrors = [], consoleErrors = [];
  page.on('pageerror', e => pageErrors.push(String(e && e.message || e).slice(0, 300)));
  page.on('console', m => { if (m.type() === 'error') consoleErrors.push(m.text().slice(0, 240)); });
  const started = Date.now();
  const result = { caseRel, prefix, startedAt: new Date(started).toISOString(), screenshots: [] };
  try {
    await page.goto(baseUrl + '/?case=' + encodeURIComponent(caseRel), { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => {
      const h = window.__sparkyHost; if (!h) return false;
      const s = h.getState(); return !!(s.fallback || (s.ready && s.renderChecks));
    }, null, { timeout: 12000 });
    await sleep(300);
    const state = await page.evaluate(() => window.__sparkyHost.getState());
    result.state = { ready: state.ready, fallback: state.fallback, manifest: state.manifest, validation: state.validation, probeVerdict: state.probeVerdict, renderChecks: summarizeProbe(state.renderChecks) };
    const shot1280 = path.join(outDir, `${prefix}-1280x800-initial.png`);
    await page.screenshot({ path: shot1280 }); result.screenshots.push(path.basename(shot1280));
    await page.setViewportSize({ width: 900, height: 700 }); await sleep(450);
    const shot900 = path.join(outDir, `${prefix}-900x700-initial.png`);
    await page.screenshot({ path: shot900 }); result.screenshots.push(path.basename(shot900));
    await page.setViewportSize({ width: 1280, height: 800 }); await sleep(300);
    const frame = await getFrame(page);
    if (state.fallback) {
      result.fallback = await page.evaluate(() => ({ visible: !document.getElementById('fallback').hidden, text: (document.getElementById('fallback').innerText || '').slice(0, 800) }));
      result.checks = { pass: false, failures: ['unexpected_fallback:' + (state.fallback.reason || '')], warnings: [] };
      return result;
    }
    if (!frame) throw new Error('sandboxed frame not found');
    result.rendered = await frameSnapshot(frame);
    result.pageFrameAttrs = await page.evaluate(() => {
      const f = document.getElementById('page-frame');
      let hostDocAccess = '';
      try { const d = f.contentDocument; hostDocAccess = d ? 'accessible' : 'null'; } catch (e) { hostDocAccess = 'blocked:' + e.name; }
      return { sandbox: f.getAttribute('sandbox'), referrerpolicy: f.getAttribute('referrerpolicy'), hostDocAccess };
    });
    result.sandbox = await frameSandboxChecks(frame);
    result.pageErrors = pageErrors; result.consoleErrors = consoleErrors;
    const failures = [], warnings = [];
    const qa = state.manifest && state.manifest.qa_driver;
    if (qa) {
      const selectors = [];
      for (const key of ['wrong', 'submit', 'correct']) for (const a of (qa[key] || [])) if (a && a.selector && !selectors.includes(a.selector)) selectors.push(a.selector);
      result.qaDriverSelectors = await frame.evaluate(sels => sels.map(sel => {
        let node = null;
        try { node = document.querySelector(sel); } catch (e) {}
        if (!node) return { selector: sel, exists: false, visible: false };
        const r = node.getBoundingClientRect();
        const cs = getComputedStyle(node);
        const visible = cs.display !== 'none' && cs.visibility !== 'hidden' && parseFloat(cs.opacity) !== 0 && r.width > 1 && r.height > 1;
        return { selector: sel, exists: true, visible, w: Math.round(r.width), h: Math.round(r.height) };
      }), selectors);
      for (const x of result.qaDriverSelectors) {
        if (!x.exists) failures.push('qa_driver_selector_missing:' + x.selector);
        else if (!x.visible) failures.push('qa_driver_selector_not_visible:' + x.selector);
      }
    }
    const pv = state.probeVerdict || {};
    if (!pv.ok) failures.push(...(pv.hard || ['probe_failed']));
    warnings.push(...(pv.warnings || []));
    if (!state.ready) failures.push('page_not_ready');
    if (state.fallback) failures.push('fallback:' + state.fallback.reason);
    if (result.pageFrameAttrs.sandbox !== 'allow-scripts') failures.push('iframe_sandbox_not_strict');
    if (result.pageFrameAttrs.hostDocAccess === 'accessible') failures.push('host_can_read_iframe_dom');
    if (!String(result.sandbox.parentDom).startsWith('blocked')) failures.push('parent_dom_not_blocked');
    if (!String(result.sandbox.fetch).startsWith('blocked')) failures.push('external_fetch_not_blocked');
    if (pageErrors.length) failures.push('page_errors:' + pageErrors.length);
    result.checks = { pass: failures.length === 0, failures, warnings };
    result.wallMs = Date.now() - started;
    fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    return result;
  } catch (e) {
    result.error = String(e && e.message || e).slice(0, 500);
    result.pageErrors = pageErrors; result.consoleErrors = consoleErrors;
    result.checks = { pass: false, failures: ['snapshot_exception:' + result.error], warnings: [] };
    result.wallMs = Date.now() - started;
    try { await page.screenshot({ path: path.join(outDir, `${prefix}-1280x800-failure.png`) }); } catch (err) {}
    fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    return result;
  } finally { await page.close(); }
}

async function runQaActions(frame, actions) {
  for (const a of (actions || [])) {
    if (!a || !a.action) throw new Error('invalid qa action: ' + JSON.stringify(a));
    const loc = a.selector ? frame.locator(a.selector).first() : null;
    if (a.action === 'click') await loc.click({ timeout: 6000 });
    else if (a.action === 'fill') await loc.fill(String(a.value === undefined ? '' : a.value), { timeout: 6000 });
    else if (a.action === 'select') await loc.selectOption(String(a.value), { timeout: 6000 });
    else if (a.action === 'press') await loc.press(String(a.key || 'Enter'), { timeout: 6000 });
    else if (a.action === 'wait') await sleep(Number(a.ms) || 200);
    else throw new Error('unsupported qa action: ' + a.action);
    await sleep(160);
  }
}

async function feedbackDom(frame) {
  return frame.evaluate(() => {
    const pick = sel => {
      const el = document.querySelector(sel);
      if (!el) return { exists: false };
      const cs = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      return { exists: true, visible: cs.display !== 'none' && cs.visibility !== 'hidden' && parseFloat(cs.opacity) !== 0 && r.width > 1 && r.height > 1, text: (el.innerText || el.textContent || '').trim().slice(0, 600), w: Math.round(r.width), h: Math.round(r.height) };
    };
    return { pageFeedback: pick('#page-feedback'), feedbackInput: pick('#learner-feedback-input'), feedbackSend: pick('#learner-feedback-send'), bodyText: (document.body.innerText || '').trim().slice(0, 6000) };
  });
}

/* Lightweight interaction preflight before review: drives qa_driver wrong + submit, then correct + submit,
   with /api/grade intercepted locally (NO Grader tokens, NO semantic judgment). Verifies selectors actually
   produce two distinct host submissions and the page stays editable after a wrong verdict. */
async function preflightQaDriver(browser, baseUrl, caseRel, outDir, tag) {
  const result = { caseRel, tag, pass: false, failures: [], errors: [], submissions: [], at: new Date().toISOString() };
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const pageErrors = [];
  page.on('pageerror', e => pageErrors.push(String(e && e.message || e).slice(0, 240)));
  let gradeN = 0;
  await page.route('**/api/grade', async route => {
    gradeN++;
    const body = { ok: true, attempt_id: 'preflight-' + gradeN, verdict: 'retry', correct: false, score: 0, feedback: 'preflight coach note', error_attribution: 'other', next_step: 'preflight next step', source: 'preflight' };
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  });
  try {
    await page.goto(baseUrl + '/?case=' + encodeURIComponent(caseRel), { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => {
      const h = window.__sparkyHost; if (!h) return false;
      const s = h.getState(); return !!(s.fallback || (s.ready && s.renderChecks));
    }, null, { timeout: 12000 });
    await sleep(250);
    const state = await page.evaluate(() => window.__sparkyHost.getState());
    if (state.fallback) throw new Error('unexpected fallback: ' + JSON.stringify(state.fallback));
    const frame = await getFrame(page);
    if (!frame) throw new Error('sandboxed frame not found');
    const qa = state.manifest && state.manifest.qa_driver;
    if (!qa) throw new Error('manifest has no qa_driver');

    await runQaActions(frame, qa.wrong || []);
    await runQaActions(frame, qa.submit || []);
    let wrongSubmitted = true;
    try { await page.waitForFunction(() => window.__sparkyHost.getState().attempts.length >= 1, null, { timeout: 3500 }); }
    catch (e) { wrongSubmitted = false; }
    if (!wrongSubmitted) {
      result.failures.push('qa_driver_wrong_submit_no_host_attempt: wrong action + submit did not reach the host (selector may point to an occupied/disabled intersection or selection was not set / submit did not call sparky.submit)');
    } else {
      await sleep(250);
      const s1 = await page.evaluate(() => window.__sparkyHost.getState());
      result.submissions.push({ phase: 'wrong', payload: s1.attempts[0].payload, verdict: s1.attempts[0].verdict, render_mode: s1.attempts[0].feedback_render_mode });
      await runQaActions(frame, qa.correct || []);
      await runQaActions(frame, qa.submit || []);
      let correctSubmitted = true;
      try { await page.waitForFunction(() => window.__sparkyHost.getState().attempts.length >= 2, null, { timeout: 3500 }); }
      catch (e) { correctSubmitted = false; }
      if (!correctSubmitted) {
        result.failures.push('qa_driver_correct_submit_no_host_attempt: correct action + submit did not reach the host (wrong answer may have locked the form, or correct selector is invalid / selection did not change)');
      } else {
        await sleep(250);
        const s2 = await page.evaluate(() => window.__sparkyHost.getState());
        result.submissions.push({ phase: 'correct', payload: s2.attempts[1].payload, verdict: s2.attempts[1].verdict, render_mode: s2.attempts[1].feedback_render_mode });
        if (JSON.stringify(s2.attempts[0].payload) === JSON.stringify(s2.attempts[1].payload)) {
          result.failures.push('qa_driver_wrong_and_correct_payloads_identical: the correct action did not change the answer payload');
        }
        if (s2.attempts[0].feedback_render_mode !== 'page' || s2.attempts[1].feedback_render_mode !== 'page') {
          result.failures.push('feedback_not_rendered_in_page_during_preflight:' + s2.attempts[0].feedback_render_mode + '/' + s2.attempts[1].feedback_render_mode);
        }
      }
    }
    if (pageErrors.length) result.failures.push('page_errors_during_qa_driver_preflight:' + pageErrors.length);
    result.pass = result.failures.length === 0;
    result.pageErrors = pageErrors;
  } catch (e) {
    result.errors.push(String(e && e.message || e).slice(0, 360));
    result.failures.push('qa_driver_preflight_failed:' + result.errors[0]);
    result.pageErrors = pageErrors;
  } finally {
    try { await page.close(); } catch (e) {}
  }
  try { fs.mkdirSync(outDir, { recursive: true }); fs.writeFileSync(path.join(outDir, 'qa-driver-preflight.json'), JSON.stringify(result, null, 2)); } catch (e) {}
  return result;
}

/* Real end-to-end learning flow in Chromium: initial -> hint/theme -> wrong submit (Grader verdict
   rendered in-page) -> correct submit (in-page) -> optional in-page learner feedback event. */
async function renderLearningFlow(browser, baseUrl, caseRel, outDir, prefix, opts) {
  opts = opts || {};
  fs.mkdirSync(outDir, { recursive: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const pageErrors = [], consoleErrors = [];
  page.on('pageerror', e => pageErrors.push(String(e && e.message || e).slice(0, 300)));
  page.on('console', m => { if (m.type() === 'error') consoleErrors.push(m.text().slice(0, 240)); });
  const started = Date.now();
  const result = { caseRel, prefix, startedAt: new Date(started).toISOString(), screenshots: [], attempts: [], feedbackChecks: [], errors: [] };
  const shot = async name => { const f = path.join(outDir, name); await page.screenshot({ path: f }); result.screenshots.push(name); return f; };
  try {
    await page.goto(baseUrl + '/?case=' + encodeURIComponent(caseRel), { waitUntil: 'domcontentloaded', timeout: 20000 });
    await page.waitForFunction(() => {
      const h = window.__sparkyHost; if (!h) return false;
      const s = h.getState(); return !!(s.fallback || (s.ready && s.renderChecks));
    }, null, { timeout: 12000 });
    await sleep(350);
    let state = await page.evaluate(() => window.__sparkyHost.getState());
    if (state.fallback) throw new Error('unexpected fallback: ' + JSON.stringify(state.fallback));
    const frame = await getFrame(page);
    if (!frame) throw new Error('sandboxed frame not found');

    await shot(`${prefix}-1280x800-initial.png`);
    await page.setViewportSize({ width: 900, height: 700 }); await sleep(450);
    await shot(`${prefix}-900x700-initial.png`);
    await page.setViewportSize({ width: 1280, height: 800 }); await sleep(350);

    // Optional hint overlay check
    const hints = (state.manifest && state.manifest.hints) || [];
    result.hint = { available: hints.length > 0, checked: false };
    if (hints.length) {
      await page.click('#btn-hint'); await sleep(220);
      result.hint.checked = true;
      result.hint.visible = await page.isVisible('#hint-panel');
      result.hint.text = (await page.textContent('#hint-panel') || '').trim().replace(/\s+/g, ' ').slice(0, 240);
      await page.click('#hint-close'); await sleep(100);
    }

    const qa = state.manifest && state.manifest.qa_driver;
    if (!qa) throw new Error('manifest has no qa_driver');
    // --- wrong answer
    await runQaActions(frame, qa.wrong);
    await runQaActions(frame, qa.submit);
    await page.waitForFunction(() => {
      const s = window.__sparkyHost.getState();
      return s.attempts.length >= 1 && s.attempts[0].feedback_render_mode !== 'pending';
    }, null, { timeout: 45000 });
    await sleep(500);
    state = await page.evaluate(() => window.__sparkyHost.getState());
    result.attempts.push(state.attempts[0]);
    let fdom = await feedbackDom(frame);
    result.feedbackChecks.push({ phase: 'wrong', attempt_id: state.attempts[0].attempt_id, render_mode: state.attempts[0].feedback_render_mode, pageFeedback: fdom.pageFeedback, feedbackInput: fdom.feedbackInput, feedbackSend: fdom.feedbackSend });
    try { await frame.locator('#page-feedback').scrollIntoViewIfNeeded({ timeout: 2000 }); } catch (e) {}
    await sleep(250);
    await shot(`${prefix}-1280x800-wrong-feedback.png`);

    // --- correct answer (page must stay editable after wrong)
    await runQaActions(frame, qa.correct);
    await runQaActions(frame, qa.submit);
    await page.waitForFunction(() => {
      const s = window.__sparkyHost.getState();
      return s.attempts.length >= 2 && s.attempts[1].feedback_render_mode !== 'pending';
    }, null, { timeout: 45000 });
    await sleep(500);
    state = await page.evaluate(() => window.__sparkyHost.getState());
    result.attempts.push(state.attempts[1]);
    fdom = await feedbackDom(frame);
    result.feedbackChecks.push({ phase: 'correct', attempt_id: state.attempts[1].attempt_id, render_mode: state.attempts[1].feedback_render_mode, pageFeedback: fdom.pageFeedback, feedbackInput: fdom.feedbackInput, feedbackSend: fdom.feedbackSend });
    try { await frame.locator('#page-feedback').scrollIntoViewIfNeeded({ timeout: 2000 }); } catch (e) {}
    await sleep(250);
    await shot(`${prefix}-1280x800-correct-feedback.png`);
    await page.setViewportSize({ width: 900, height: 700 }); await sleep(450);
    await shot(`${prefix}-900x700-correct-feedback.png`);
    await page.setViewportSize({ width: 1280, height: 800 }); await sleep(300);

    // --- in-page unified learner feedback channel
    result.learnerFeedback = { sent: false };
    if (opts.sendLearnerFeedback) {
      const fb = opts.sendLearnerFeedback;
      try {
        await frame.locator('#learner-feedback-input').scrollIntoViewIfNeeded({ timeout: 2500 });
        await frame.locator('#learner-feedback-input').fill(fb);
        await sleep(180);
        await frame.locator('#learner-feedback-send').click({ timeout: 4000 });
        await page.waitForFunction(() => window.__sparkyHost.getState().learnerFeedback.length >= 1, null, { timeout: 6000 });
        await sleep(350);
        state = await page.evaluate(() => window.__sparkyHost.getState());
        result.learnerFeedback = { sent: true, event: state.learnerFeedback[state.learnerFeedback.length - 1], hostStatus: await page.textContent('#status-text') };
        const afterDom = await feedbackDom(frame);
        result.learnerFeedback.inPageConfirmation = afterDom.bodyText.slice(-500);
        await shot(`${prefix}-1280x800-learner-feedback.png`);
      } catch (e) {
        result.learnerFeedback = { sent: false, error: String(e && e.message || e).slice(0, 240) };
        result.errors.push('learner_feedback_failed:' + result.learnerFeedback.error);
      }
    }

    // --- sandbox checks
    result.sandbox = await frameSandboxChecks(frame);
    result.pageFrameAttrs = await page.evaluate(() => {
      const f = document.getElementById('page-frame');
      let hostDocAccess = '';
      try { const d = f.contentDocument; hostDocAccess = d ? 'accessible' : 'null'; } catch (e) { hostDocAccess = 'blocked:' + e.name; }
      return { sandbox: f.getAttribute('sandbox'), hostDocAccess };
    });
    state = await page.evaluate(() => window.__sparkyHost.getState());
    result.state = { ready: state.ready, fallback: state.fallback, manifest: state.manifest, probeVerdict: state.probeVerdict, renderChecks: summarizeProbe(state.renderChecks), attempts: state.attempts, feedbackAcks: state.feedbackAcks, learnerFeedback: state.learnerFeedback, hintsRevealed: state.hintsRevealed, hostMessagesSent: state.hostMessagesSent, pageEvents: state.pageEvents };
    result.pageErrors = pageErrors; result.consoleErrors = consoleErrors;

    // --- checks
    const failures = [], warnings = [];
    const pv = state.probeVerdict || {};
    if (!pv.ok) failures.push(...(pv.hard || ['probe_failed']));
    warnings.push(...(pv.warnings || []));
    if (!state.ready) failures.push('page_not_ready');
    if (state.fallback) failures.push('fallback:' + state.fallback.reason);
    const a0 = result.attempts[0], a1 = result.attempts[1];
    if (!a0) failures.push('missing_wrong_attempt');
    else {
      if (a0.verdict === 'pass' || a0.correct) failures.push('wrong_attempt_marked_pass');
      if (!a0.error_attribution || a0.error_attribution === 'none') failures.push('wrong_attempt_missing_attribution');
      if (a0.feedback_render_mode !== 'page') failures.push('wrong_feedback_not_rendered_in_page:' + a0.feedback_render_mode);
      if (!result.feedbackChecks[0].pageFeedback.exists || !result.feedbackChecks[0].pageFeedback.visible) failures.push('page_feedback_area_not_visible');
      if (result.feedbackChecks[0].pageFeedback.text && a0.feedback && !result.feedbackChecks[0].pageFeedback.text.includes(a0.feedback.slice(0, 12))) warnings.push('page_feedback_text_mismatch');
    }
    if (!a1) failures.push('missing_correct_attempt');
    else {
      if (a1.verdict !== 'pass' || !a1.correct) failures.push('correct_attempt_not_pass:' + a1.verdict);
      if (a1.feedback_render_mode !== 'page') failures.push('correct_feedback_not_rendered_in_page:' + a1.feedback_render_mode);
    }
    if (!result.feedbackChecks[0].feedbackInput.exists || !result.feedbackChecks[0].feedbackInput.visible) warnings.push('learner_feedback_input_not_visible_initial');
    if (!result.feedbackChecks[0].feedbackSend.exists) failures.push('learner_feedback_send_missing');
    if (opts.sendLearnerFeedback && !result.learnerFeedback.sent) failures.push('learner_feedback_send_failed');
    if (result.pageFrameAttrs.sandbox !== 'allow-scripts') failures.push('iframe_sandbox_not_strict');
    if (result.pageFrameAttrs.hostDocAccess === 'accessible') failures.push('host_can_read_iframe_dom');
    if (!String(result.sandbox.parentDom).startsWith('blocked')) failures.push('parent_dom_not_blocked');
    if (!String(result.sandbox.fetch).startsWith('blocked')) failures.push('external_fetch_not_blocked');
    if (result.sandbox.localStorage === 'accessible') failures.push('localStorage_accessible');
    if (result.sandbox.tauri && !String(result.sandbox.tauri).startsWith('undefined/undefined')) failures.push('tauri_exposed');
    if (pageErrors.length) failures.push('page_errors:' + pageErrors.length);
    result.checks = { pass: failures.length === 0, failures, warnings };
    result.wallMs = Date.now() - started;
    fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    return result;
  } catch (e) {
    result.error = String(e && e.message || e).slice(0, 600);
    result.errors.push(result.error);
    result.pageErrors = pageErrors; result.consoleErrors = consoleErrors;
    result.checks = { pass: false, failures: ['flow_exception:' + result.error], warnings: [] };
    result.wallMs = Date.now() - started;
    try { await page.screenshot({ path: path.join(outDir, `${prefix}-1280x800-failure.png`) }); } catch (err) {}
    fs.writeFileSync(path.join(outDir, `${prefix}-probe.json`), JSON.stringify(result, null, 2));
    return result;
  } finally { await page.close(); }
}

module.exports = {
  launchBrowser, serveQa, captureWorkbench, captureProgress, snapshotCase, renderLearningFlow, preflightQaDriver,
  frameSnapshot, feedbackDom, launch: launchBrowser,
};
