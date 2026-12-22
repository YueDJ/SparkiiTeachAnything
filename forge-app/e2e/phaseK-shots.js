/* Phase K v3 UI screenshot capture against the REAL frontend via the E2E mock server.
   Saves 1280x800 and 900x700 captures for every screen in qa/phaseK-v3-ui/screenshots/.
   Usage: node e2e/phaseK-shots.js */
'use strict';
const fs = require('fs');
const path = require('path');
process.env.E2E_PORT = process.env.E2E_PORT || '8795';
const { server, PORT } = require('./server');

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
const OUT = path.resolve(__dirname, '..', 'qa', 'phaseK-v3-ui', 'screenshots');
fs.mkdirSync(OUT, { recursive: true });
const DESKTOP_CSS = 'html{background:radial-gradient(1100px 700px at 84% -14%,rgba(156,198,210,.10),transparent 62%),radial-gradient(900px 620px at 4% 112%,rgba(232,161,93,.055),transparent 66%),linear-gradient(160deg,#080C11 0%,#0B1015 52%,#070A0E 100%) !important;}';

async function reset(page, query) {
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?${query}`);
}
async function backdrop(page) {
  await page.addStyleTag({ content: DESKTOP_CSS }).catch(() => {});
}
async function shot(page, name) {
  await page.waitForTimeout(180);
  await page.screenshot({ path: path.join(OUT, name) }).catch(e => console.log('shot fail', name, e.message));
  console.log('shot', name);
}
async function startPlan(page) {
  await page.waitForSelector('input[data-field=ask]', { timeout: 15000 });
  await page.locator('input[data-field=ask]').fill('电子电路');
  await page.locator('[data-agent-act="start-plan"]').click();
}
async function waitPlan(page) {
  await page.waitForSelector('[data-agent-plan-status]', { timeout: 20000 });
  await page.waitForTimeout(120);
}
async function confirmToStep(page) {
  await page.locator('[data-agent-act="confirm-plan"]').click();
  await page.waitForSelector('#agent-frame', { timeout: 30000 });
  const fl = page.frameLocator('#agent-frame');
  await fl.locator('#exercise').waitFor({ timeout: 30000 });
  await page.waitForFunction(() => document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden, null, { timeout: 30000 });
  await page.waitForTimeout(250);
}

async function screensFor(browser, w, h, suffix) {
  const vp = { width: w, height: h };
  // 01 onboarding
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=entry&onboarding=1');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.b-onboarding', { timeout: 10000 });
    await backdrop(page);
    await shot(page, `01-onboarding_${suffix}.png`);
    await page.close();
  }
  // 02 entry
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&agent_delay=30');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-entry]', { timeout: 12000 });
    await backdrop(page);
    await shot(page, `02-entry_${suffix}.png`);
    await page.close();
  }
  // 03 research progress
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&agent_delay=1200');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startPlan(page);
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    await backdrop(page);
    await page.waitForTimeout(250);
    await shot(page, `03-research_${suffix}.png`);
    await page.close();
  }
  // 04 plan + diff + 05 lesson progress + 06/07/08/09 lesson states
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&agent_delay=60');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startPlan(page);
    await waitPlan(page);
    await backdrop(page);
    await shot(page, `04-plan-v1_${suffix}.png`);
    await page.locator('#agent-plan-feedback-input').fill('太基础，跳过入门，直接练串并联');
    await page.locator('[data-agent-act="send-plan-feedback"]').click();
    await page.waitForSelector('[data-agent-diff]', { timeout: 12000 });
    await page.waitForTimeout(320);
    await shot(page, `04-plan-diff_${suffix}.png`);
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('#agent-frame', { timeout: 30000 });
    const fl = page.frameLocator('#agent-frame');
    await fl.locator('#exercise').waitFor({ timeout: 30000 });
    await page.waitForFunction(() => document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden, null, { timeout: 30000 });
    await page.waitForTimeout(250);
    await shot(page, `06-lesson_${suffix}.png`);
    // wrong feedback
    await fl.locator('#choice-A').click();
    await fl.locator('#answer-num').fill('9');
    await fl.locator('#submit-btn').click();
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('1 次提交') >= 0, null, { timeout: 12000 });
    await fl.locator('#page-feedback .sp-fb-card.wrong').waitFor({ timeout: 8000 });
    await page.waitForTimeout(300);
    await shot(page, `07-grade-wrong_${suffix}.png`);
    // correct feedback
    await fl.locator('#choice-B').click();
    await fl.locator('#answer-num').fill('10');
    await fl.locator('#submit-btn').click();
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('2 次提交') >= 0 && !document.querySelector('#ag-next-btn').disabled, null, { timeout: 12000 });
    await fl.locator('#page-feedback .sp-fb-card.correct').waitFor({ timeout: 8000 });
    await page.waitForTimeout(300);
    await shot(page, `08-grade-correct_${suffix}.png`);
    // local revision sheet
    await page.locator('[data-agent-act="revise"]').click();
    await page.waitForSelector('#ag-rev-sheet:not([hidden])', { timeout: 6000 });
    await shot(page, `09-local-revision_${suffix}.png`);
    await page.close();
  }
  // 05 lesson generation progress (slow generation so the calm progress view is visible)
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&agent_delay=900');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startPlan(page);
    await waitPlan(page);
    await backdrop(page);
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    await page.waitForTimeout(180);
    await shot(page, `05-lesson-progress_${suffix}.png`);
    await page.close();
  }
  // 10 archive / notebook + 11 report
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=round&d2=1&history=5&providers=1');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(300);
    await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
    await page.waitForSelector('.b-log.sp-archive', { timeout: 10000 });
    await backdrop(page);
    await shot(page, `10-archive_${suffix}.png`);
    // notebook section
    await page.locator('[data-act="log-tab"][data-tab="notebook"]').click();
    await page.waitForTimeout(400);
    await shot(page, `10-error-book_${suffix}.png`);
    // report tab
    await page.locator('[data-act="log-tab"][data-tab="report"]').click();
    await page.waitForTimeout(350);
    await page.locator('[data-act="generate-report"]').click();
    await page.waitForSelector('[data-report-panel]', { timeout: 10000 });
    await page.waitForTimeout(300);
    await page.locator('[data-act="log-tab"][data-tab="report"]').click();
    await page.waitForTimeout(300);
    await shot(page, `11-report_${suffix}.png`);
    await page.close();
  }
  // 12 settings
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=entry&providers=1');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(300);
    await page.locator('[data-act="open-providers"]').click();
    await page.waitForSelector('.b-providers.sp-settings', { timeout: 10000 });
    await backdrop(page);
    await shot(page, `12-settings_${suffix}.png`);
    await page.close();
  }
  // 15 offline
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&offline=1&directions=1');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-offline]', { timeout: 12000 });
    await backdrop(page);
    await shot(page, `15-offline_${suffix}.png`);
    await page.close();
  }
  // 16 error state
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=agent&agent_delay=10&fail=agent_start');
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startPlan(page);
    await page.waitForSelector('.sp-state-card[role="alert"]', { timeout: 12000 });
    await backdrop(page);
    await shot(page, `16-error_${suffix}.png`);
    await page.close();
  }
  // 13/14 menus at desktop viewport with right-aligned actual menu windows
  {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(page, 'scenario=round&directions=2&providers=1');
    await page.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.m-quit', { timeout: 8000 });
    await backdrop(page);
    await page.addStyleTag({ content: '#menu{width:292px !important;left:auto !important;right:24px !important;top:24px !important;min-height:0 !important;}' });
    await shot(page, `14-tray-menu_${suffix}.png`);
    await page.close();
    const pm = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await reset(pm, 'scenario=round&directions=2');
    await pm.goto(`http://127.0.0.1:${PORT}/pet-menu.html`, { waitUntil: 'networkidle' });
    await pm.waitForSelector('.m-quit', { timeout: 8000 });
    await backdrop(pm);
    await pm.addStyleTag({ content: '#menu{width:292px !important;left:auto !important;right:24px !important;top:auto !important;bottom:24px !important;min-height:0 !important;}' });
    await shot(pm, `13-pet-menu_${suffix}.png`);
    await pm.close();
  }
}

(async () => {
  await new Promise(r => server.listen(PORT, '127.0.0.1', r));
  const { chromium } = loadPlaywright();
  const sysChrome = [
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'
  ].find(p => fs.existsSync(p));
  const browser = await chromium.launch({ headless: true, executablePath: sysChrome, args: ['--no-sandbox'] });
  try {
    await screensFor(browser, 1280, 800, '1280x800');
    await screensFor(browser, 900, 700, '900x700');
    // pet orb actual window size
    {
      const pet = await browser.newPage({ viewport: { width: 140, height: 140 }, deviceScaleFactor: 1 });
      await pet.goto(`http://127.0.0.1:${PORT}/pet.html`, { waitUntil: 'networkidle' });
      await backdrop(pet);
      await pet.waitForTimeout(200);
      await shot(pet, '17-pet-orb_140x140.png');
      await pet.close();
    }
  } finally {
    await browser.close();
    server.close();
  }
})().catch(e => { console.error(e); server.close(); process.exit(1); });
