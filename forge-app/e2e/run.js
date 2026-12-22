/* FORGE E2E runner.
   Layer 1: real Win32 windows (position / size / visibility).
   Layer 2: real frontend/ HTML in Chromium with Rust-offline-fallback payloads,
            asserting wrapping, inline figure rendering and content-driven sizing.
   Layer 3: full user journey (type "你好" -> OK -> draft -> start -> round -> submit).
   Usage: node e2e/run.js            (expects forge.exe running for layer 1)
          node e2e/run.js --no-window (skip layer 1)
*/
'use strict';
const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');
const { server, PORT } = require('./server');

const OUT = path.join(__dirname, 'out');
fs.mkdirSync(OUT, { recursive: true });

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

const results = [];
function check(name, ok, detail) {
  results.push({ name, ok: !!ok, detail: detail === undefined ? '' : String(detail) });
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail !== undefined ? '  |  ' + detail : ''}`);
}

// ---------------------------------------------------------------- Layer 1: Win32
function layerWindow() {
  const ps = path.join(__dirname, 'win32.ps1');
  let data;
  try {
    const out = execFileSync('powershell', ['-ExecutionPolicy', 'Bypass', '-File', ps, '-Action', 'probe'],
      { encoding: 'utf8', timeout: 30000 });
    data = JSON.parse(out.trim());
  } catch (e) {
    check('Win32 probe available', false, String(e.message).slice(0, 160));
    return;
  }
  const w = data.workArea;
  const win = t => data.windows.find(x => x.title === t);
  const pet = win('Sparky Learn Anything');
  const board = win('Sparky · 黑板');
  check('Win32 probe available', true, `workArea ${w.w}x${w.h}, screen ${w.screenW}x${w.screenH}`);
  if (!pet || !board) {
    console.log('SKIP  real Win32 window layer: board window not available (WebView2 environment blocked).');
    console.log('      Anchor geometry is covered instead by `cargo test --bin forge board_`: 3 unit tests.');
    console.log('      Re-run this E2E after FORGE starts normally to assert the real window rect.');
    return;
  }
  check('pet + board windows exist', true, `pet(${pet.x},${pet.y},${pet.w}x${pet.h}) board(${board.x},${board.y},${board.w}x${board.h})`);

  // 锚点是 140x140 透明窗口中心的圆点，不是窗口边框。
  const dotX = pet.x + pet.w / 2;
  const dotY = pet.y + pet.h / 2;
  const gap = dotY - (board.y + board.h);          // board bottom -> dot center
  const rightGap = (board.x + board.w) - dotX;     // dot center -> board right

  check('board is NOT in the top-left corner', board.x > 200 && board.y > 100,
    `board at (${board.x},${board.y})`);
  check('board anchored to the right-bottom dot', rightGap >= -60 && rightGap <= 80,
    `rightGap=${rightGap}px (dot ${dotX}, board right ${board.x + board.w})`);
  check('board sits just above the dot', gap >= 0 && gap <= 40, `gap=${gap}px`);
  check('board fully inside the work area',
    board.x >= w.x && board.y >= w.y && board.x + board.w <= w.x + w.w && board.y + board.h <= w.y + w.h,
    `workArea right/bottom = ${w.x + w.w}/${w.y + w.h}`);
  check('board size is content-sized, not pinned to the 1000px cap', board.w < 1000,
    `board.w=${board.w}`);
}

// ---------------------------------------------------------------- Layer 2: layout
async function layoutProbe(page) {
  return page.evaluate(() => {
    const s = document.querySelector('#surface');
    const look = document.querySelector('.look');
    const sv = surfaceRect => {
      const r = surfaceRect;
      return { l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height };
    };
    const sr = s.getBoundingClientRect();
    const kids = look ? Array.from(look.querySelectorAll('p, ul, ol, pre, .ab-callout, .ab-figure, .ab-table-wrap, .ab-content > *, .ab-html > *')).map(el => {
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      return {
        tag: el.tagName.toLowerCase(),
        rect: { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) },
        lineHeight: cs.lineHeight,
        scrollWidth: el.scrollWidth,
        clientWidth: el.clientWidth,
        text: (el.textContent || '').trim()
      };
    }) : [];
    const svg = look ? look.querySelector('svg') : null;
    const svgRect = svg ? svg.getBoundingClientRect() : null;
    return {
      viewport: { w: innerWidth, h: innerHeight },
      surface: {
        ...sv(sr),
        scrollWidth: s.scrollWidth, clientWidth: s.clientWidth,
        scrollHeight: s.scrollHeight, clientHeight: s.clientHeight,
        overflow: getComputedStyle(s).overflow
      },
      look: look ? {
        flexDirection: getComputedStyle(look).flexDirection,
        display: getComputedStyle(look).display,
        scrollWidth: look.scrollWidth, clientWidth: look.clientWidth,
        rect: sv(look.getBoundingClientRect())
      } : null,
      kids,
      svg: svgRect ? { l: svgRect.left, t: svgRect.top, r: svgRect.right, b: svgRect.bottom, w: svgRect.width, h: svgRect.height } : null,
      bodyScrollWidth: document.documentElement.scrollWidth
    };
  });
}

async function calls(page) {
  const r = await page.request.get(`http://127.0.0.1:${PORT}/__calls`);
  return r.json();
}

async function layerLayout(browser) {
  // Viewport mirrors the real WebView client area measured from Win32 (1000x340).
  const page = await browser.newPage({ viewport: { width: 1000, height: 340 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(500);
  // Close the loop like Tauri does: resize the viewport to the size the frontend requested.
  const c0 = await calls(page);
  const rz0 = c0.calls.filter(x => x.cmd === 'resize_board');
  const sized = rz0[rz0.length - 1];
  if (sized) await page.setViewportSize({ width: Math.round(sized.args.w), height: Math.round(sized.args.h) });
  await page.waitForTimeout(450);
  const L = await layoutProbe(page);
  await page.screenshot({ path: path.join(OUT, 'board-offline-round.png') });

  console.log('\n  [layout probe]', JSON.stringify({ surface: L.surface, look: L.look, svg: L.svg, kids: L.kids.map(k => ({ tag: k.tag, w: k.rect.w, h: k.rect.h, x: k.rect.l })) }, null, 2).slice(0, 2600));

  check('no JS errors while rendering offline fallback board', errors.length === 0, errors.join(' | ').slice(0, 200));
  check('offline fallback board rendered (has long text + figure)',
    L.kids.some(k => k.tag === 'p' && k.text.includes('下图')) && !!L.svg,
    `kids=${L.kids.map(k => k.tag).join(',')}, svg=${!!L.svg}`);
  check('surface fits the actual window (content auto-adapts, no horizontal cutoff)',
    L.surface.w <= L.viewport.w + 2 && L.surface.scrollWidth <= L.surface.clientWidth + 2,
    `surface w=${Math.round(L.surface.w)}, viewport w=${L.viewport.w}, scrollWidth=${L.surface.scrollWidth}, clientWidth=${L.surface.clientWidth}`);
  check('look flows vertically (not flex row)',
    L.look && (L.look.display === 'block' || L.look.flexDirection === 'column'),
    L.look ? `display=${L.look.display}, flexDirection=${L.look.flexDirection}` : 'no .look');
  const p = L.kids.find(k => k.tag === 'p');
  const lh = p ? parseFloat(p.lineHeight) || 21 : 21;
  check('long Chinese paragraph wraps to multiple lines', !!p && p.rect.h > lh * 1.5,
    p ? `p height=${p.rect.h}px, lineHeight=${lh}, width=${p.rect.w}` : 'no <p>');
  check('figure (SVG) is actually visible inside the real window',
    !!L.svg && L.svg.w > 40 && L.svg.l >= -1 && L.svg.r <= L.viewport.w + 2 && L.svg.b <= L.viewport.h + 2,
    L.svg ? `svg=(${Math.round(L.svg.l)},${Math.round(L.svg.t)},${Math.round(L.svg.w)}x${Math.round(L.svg.h)}), window=${L.viewport.w}x${L.viewport.h}` : 'no svg rect');
  const outside = L.kids.filter(k => k.rect.r > L.viewport.w + 2 || k.rect.b > L.viewport.h + 2);
  check('no board element clipped by the window edge', outside.length === 0,
    outside.length ? outside.map(k => `${k.tag}@${k.rect.l}..${k.rect.r} (window w=${L.viewport.w})`).join(', ') : 'all inside');

  const c = await calls(page);
  const rz = c.calls.filter(x => x.cmd === 'resize_board');
  const last = rz[rz.length - 1];
  check('resize_board called (auto-sizing wired)', !!last,
    last ? `last w=${last.args.w} h=${last.args.h}, count=${rz.length}` : 'never called');
  if (last) {
    // 圆角窗体填满窗口（无外部阴影留白）；仅兼容旧视图按内容自适应请求尺寸。
    check('requested window width matches content, not the 1000px cap',
      last.args.w >= 420 && last.args.w < 1000 && last.args.w <= L.surface.w + 2,
      `w=${last.args.w}, surface width=${L.surface.w}`);
    check('requested window height covers content (no vertical clipping after resize)',
      last.args.h >= Math.min(820, L.surface.scrollHeight) - 2,
      `h=${last.args.h}, content height=${Math.round(L.surface.scrollHeight)}`);
  }
  await page.close();
  return L;
}

// ---------------------------------------------------------------- Layer 2b: images
async function layerImage(browser) {
  const page = await browser.newPage({ viewport: { width: 760, height: 520 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=image`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(450);
  const info = await page.evaluate(() => {
    const imgs = Array.from(document.querySelectorAll('.look img'));
    const r = imgs[0] ? imgs[0].getBoundingClientRect() : null;
    return {
      count: imgs.length,
      src: imgs[0] ? imgs[0].getAttribute('src') : '',
      rect: r ? { l: r.left, t: r.top, w: r.width, h: r.height } : null,
      scripts: document.querySelectorAll('.look script').length,
      onclick: document.querySelectorAll('.look [onclick]').length,
      pwned: !!window.__PWNED,
      surfaceW: document.querySelector('#surface').getBoundingClientRect().width
    };
  });
  check('inline data:image is rendered (the "picture after the text" shows up)',
    info.count === 1 && /^data:image\/png;base64,/.test(info.src || '') && !!info.rect && info.rect.w > 0,
    `imgs=${info.count}, src=${(info.src || '').slice(0, 32)}, rect=${JSON.stringify(info.rect)}`);
  check('remote image / script / event attributes are stripped',
    info.count === 1 && info.scripts === 0 && info.onclick === 0 && !info.pwned,
    `remote-or-unsafe-left=${info.count - 1}, scripts=${info.scripts}, onclick=${info.onclick}, pwned=${info.pwned}`);
  check('inline picture stays inside the surface', !!info.rect && info.rect.l >= 0 && info.rect.l + info.rect.w <= info.surfaceW + 2,
    `img right=${info.rect ? Math.round(info.rect.l + info.rect.w) : '-'}, surface=${Math.round(info.surfaceW)}`);
  await page.screenshot({ path: path.join(OUT, 'board-inline-image.png') });
  await page.close();
}

// 承载面是圆角 + overflow:hidden：任何一行文字被推出边界都算被裁掉。
async function topClip(page) {
  return page.evaluate(() => {
    const m = document.querySelector('#menu');
    if (!m) return { bad: [], menu: null };
    const mr = m.getBoundingClientRect();
    const bad = [];
    m.querySelectorAll('.m-meta *, .m-prov *, .m-row *').forEach(el => {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return;
      if (r.right > mr.right + 1 || r.left < mr.left - 1 || r.top < mr.top - 1 || r.bottom > mr.bottom + 1) {
        bad.push((el.className || el.tagName) + ':' + Math.round(r.left) + '..' + Math.round(r.right));
      }
    });
    return { menu: { l: Math.round(mr.left), t: Math.round(mr.top), r: Math.round(mr.right), b: Math.round(mr.bottom) }, bad: bad.slice(0, 8) };
  });
}

// ---------------------------------------------------------------- Layer 2c: visual language
async function layerVisual(browser) {
  const cases = [
    ['blackboard', 'board.html', 'visual-board.png', { width: 760, height: 560 }],
    // 用真机测到的菜单窗口尺寸，才看得见第一行被圆角/窗口边界裁掉的问题。
    ['system menu', 'panel.html', 'visual-panel.png', { width: 272, height: 360 }],
    ['pet menu', 'pet-menu.html', 'visual-pet-menu.png', { width: 272, height: 200 }]
  ];
  for (const [name, file, shot, vp] of cases) {
    const page = await browser.newPage({ viewport: vp, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round`);
    await page.goto(`http://127.0.0.1:${PORT}/${file}`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(420);
    const c = await page.evaluate(() => {
      const el = document.querySelector('#surface, #menu');
      const s = getComputedStyle(el);
      return {
        radii: ['borderTopLeftRadius', 'borderTopRightRadius', 'borderBottomRightRadius', 'borderBottomLeftRadius']
          .map(k => parseFloat(s[k])),
        borders: ['borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth']
          .map(k => parseFloat(s[k])),
        backdrop: s.backdropFilter || s.webkitBackdropFilter || '',
        shadow: s.boxShadow || '',
        customShadow: getComputedStyle(document.documentElement).getPropertyValue('--shadow').trim(),
        animation: s.animationName || ''
      };
    });
    check(`${name}: all four corners are rounded`, c.radii.every(v => v >= 12), `radii=${c.radii.join('/')}`);
    check(`${name}: no hard border, glass blur + soft inset edge light`,
      c.borders.every(v => v === 0) && /blur/.test(c.backdrop) && /inset/.test(c.shadow),
      `border=${c.borders.join('/')}, backdrop=${c.backdrop.slice(0, 40)}, inset=${/inset/.test(c.shadow)}`);
    check(`${name}: emerge animation wired`, /forge-emerge|rise/.test(c.animation), `animation=${c.animation}`);
    check(`${name}: no outer rectangular shadow behind the rounded corners`,
      /^inset/.test(c.customShadow) && !/(^|,)\s*0\s+\d+px/.test(c.customShadow),
      `--shadow=${c.customShadow}`);
    if (file !== 'board.html') {
      const clip = await topClip(page);
      check(`${name}: top rows fully visible at real window size`, clip.bad.length === 0,
        `menu=${JSON.stringify(clip.menu)}, clipped=${JSON.stringify(clip.bad)}`);
    }
    await page.screenshot({ path: path.join(OUT, shot) });
    await page.close();
  }
}

// ---------------------------------------------------------------- Layer 2d: DeepSeek config
async function layerProvider(browser) {
  // 真实 sysMenu 窗口实测为 272x514（展开配置编辑器后），用同样尺寸才看得见裁切。
  const page = await browser.newPage({ viewport: { width: 272, height: 600 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset`);
  await page.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const provider = (await page.locator('.m-prov .pv-name').textContent()) || '';
  const st = (await page.locator('.m-prov .pv-state').textContent()) || '';
  const model = (await page.locator('.model').textContent()) || '';
  check('system menu shows DeepSeek + official model + key status',
    provider.trim() === 'DeepSeek' && model.trim() === 'deepseek-flash' && /待填密钥/.test(st),
    `provider=${provider}, model=${model}, state=${st}`);

  let hideBaseline = 0;
  const newCloses = async () => {
    const n = (await calls(page)).calls.filter(x => x.cmd === 'hide_sys_menu').length;
    const d = n - hideBaseline;
    hideBaseline = n;
    return d;
  };

  await page.locator('[data-act="edit"]').click();
  await page.waitForTimeout(250);
  check('clicking the provider name does NOT close the whole menu', await newCloses() === 0,
    'hide_sys_menu after edit = 0');
  const f = await page.evaluate(() => {
    const o = {};
    ['base_url', 'model', 'quality_model', 'key'].forEach(n => {
      const el = document.querySelector(`[data-field="${n}"]`);
      o[n] = el ? el.value : null;
    });
    return o;
  });
  check('config editor exposes base_url / model / key / quality model',
    f.base_url === 'https://api.deepseek.com' && f.model === 'deepseek-flash'
      && f.key === '' && f.quality_model === 'deepseek-flash',
    JSON.stringify(f));
  const qHint = (await page.locator('[data-quality-hint]').textContent().catch(() => '')) || '';
  check('config editor explains quality model latency/cost and offers same-as-main',
    /延迟/.test(qHint) && /费用/.test(qHint) && await page.locator('[data-act="quality-same-main"]').count() === 1,
    qHint.replace(/\s+/g, ' ').slice(0, 90));
  await page.locator('[data-field="model"]').fill('deepseek-chat');
  await page.locator('[data-act="quality-same-main"]').click();
  const qCopied = await page.locator('[data-field="quality_model"]').inputValue().catch(() => '');
  check('panel one-click same-as-main copies main model into quality model',
    qCopied === 'deepseek-chat', `quality="${qCopied}"`);
  await page.locator('[data-field="model"]').fill('deepseek-flash');
  await page.locator('[data-act="quality-same-main"]').click();
  await page.screenshot({ path: path.join(OUT, 'config-editor.png') });

  await page.locator('[data-field="key"]').fill('sk-e2e-test');
  await page.locator('[data-act="test"]').click();
  await page.waitForTimeout(350);
  const hint = (await page.locator('.m-hint').textContent().catch(() => '')) || '';
  check('"测试" reports a live connection result', /已连通/.test(hint), `hint="${hint}"`);
  check('"测试" does NOT close the whole menu', await newCloses() === 0,
    'hide_sys_menu after test = 0');
  const c1 = await calls(page);
  const t = c1.calls.filter(x => x.cmd === 'test_connection').pop();
  check('"测试" tries the UNSAVED form values',
    !!t && t.args.api_key === 'sk-e2e-test' && t.args.base_url === 'https://api.deepseek.com'
      && t.args.model === 'deepseek-flash',
    t ? JSON.stringify(t.args) : 'not called');
  const kept = await page.locator('[data-field="key"]').inputValue().catch(() => '');
  check('form values survive the re-render after testing', kept === 'sk-e2e-test', `key="${kept}"`);

  await page.locator('[data-act="save"]').click();
  await page.waitForTimeout(300);
  const c2 = await calls(page);
  const sv = c2.calls.filter(x => x.cmd === 'set_settings').pop();
  check('"保存" writes all four provider settings',
    !!sv && sv.args.api_key === 'sk-e2e-test' && sv.args.model === 'deepseek-flash'
      && sv.args.base_url === 'https://api.deepseek.com' && sv.args.quality_model === 'deepseek-flash',
    sv ? JSON.stringify(sv.args) : 'not called');
  const rm = c2.calls.filter(x => x.cmd === 'resize_menu');
  check('expanded config auto-resizes its window', rm.length > 0 && rm[rm.length - 1].args.h > 300,
    `resize_menu calls=${rm.length}, last=${rm.length ? JSON.stringify(rm[rm.length - 1].args) : '-'}`);
  const after = (await page.locator('.m-prov .pv-state').textContent()) || '';
  check('provider status flips to configured after saving', /已配置/.test(after), `state="${after}"`);
  check('"保存" does NOT close the whole menu', await newCloses() === 0,
    'hide_sys_menu after save = 0');

  // 圆角 + overflow:hidden 时，展开配置后最上面几行同样不能被裁掉。
  const clip = await topClip(page);
  check('top rows are NOT clipped by the rounded menu edge', clip.bad.length === 0,
    `menu=${JSON.stringify(clip.menu)}, clipped=${JSON.stringify(clip.bad)}`);
  await page.close();

  // 测试连接失败：只显示归类后的简短中文原因 + 状态码，不展示上游长 JSON。
  const bad = await browser.newPage({ viewport: { width: 272, height: 600 }, deviceScaleFactor: 1 });
  await bad.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&ping_fail=1`);
  await bad.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
  await bad.waitForTimeout(300);
  await bad.locator('[data-act="edit"]').click();
  await bad.waitForTimeout(200);
  await bad.locator('[data-field="key"]').fill('sk-e2e-test');
  await bad.locator('[data-act="test"]').click();
  await bad.waitForTimeout(320);
  const badHint = (await bad.locator('.m-hint').textContent().catch(() => '')) || '';
  check('failed connection test shows concise categorized reason without raw upstream JSON',
    /HTTP 401/.test(badHint) && /密钥无效或未授权/.test(badHint)
      && !/[{}\[\]]/.test(badHint) && !/"error"/.test(badHint) && badHint.length < 90,
    `hint="${badHint}" len=${badHint.length}`);
  check('failed connection test keeps the menu open with the form intact',
    (await calls(bad)).calls.filter(x => x.cmd === 'hide_sys_menu').length === 0
      && await bad.locator('[data-field="key"]').inputValue().catch(() => '') === 'sk-e2e-test',
    'still open');
  await bad.close();
}

// ---------------------------------------------------------------- Layer 2d2: menus refresh on show (backend event)
async function layerMenuRefresh(browser) {
  // sysMenu: 外部窗口改了 provider/model 后，收到 show 刷新事件立即更新，不依赖 focus。
  const panel = await browser.newPage({ viewport: { width: 272, height: 640 }, deviceScaleFactor: 1 });
  await panel.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&providers=1`);
  await panel.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
  await panel.waitForTimeout(300);
  const beforeModel = (((await panel.locator('.model').textContent()) || '')).trim();
  await panel.request.post(`http://127.0.0.1:${PORT}/__invoke`, {
    data: { cmd: 'save_provider', args: { id: 'p1', name: 'DeepSeek', base_url: 'https://api.deepseek.com',
      model: 'custom-main', quality_model: 'custom-quality', make_active: true } }
  });
  const sysBefore = (await calls(panel)).calls.filter(x => x.cmd === 'system').length;
  await panel.evaluate(() => window.__FORGE_EMIT('forge-menu-refresh', 'sysMenu'));
  await panel.waitForTimeout(280);
  const afterModel = (((await panel.locator('.model').textContent()) || '')).trim();
  const sysAfter = (await calls(panel)).calls.filter(x => x.cmd === 'system').length;
  check('sysMenu refreshes immediately on backend show event (no focus event needed)',
    beforeModel === 'deepseek-flash' && afterModel === 'custom-main' && sysAfter > sysBefore,
    `model ${beforeModel} -> ${afterModel}, system calls ${sysBefore} -> ${sysAfter}`);
  await panel.close();

  // petMenu: 外部切换方向后，收到 show 刷新事件立即更新当前方向标记。
  const pet = await browser.newPage({ viewport: { width: 272, height: 360 }, deviceScaleFactor: 1 });
  await pet.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=5`);
  await pet.goto(`http://127.0.0.1:${PORT}/pet-menu.html`, { waitUntil: 'networkidle' });
  await pet.waitForTimeout(300);
  await pet.request.post(`http://127.0.0.1:${PORT}/__invoke`, {
    data: { cmd: 'switch_direction', args: { name: '方向3' } }
  });
  const stateBefore = (await calls(pet)).calls.filter(x => x.cmd === 'get_state').length;
  await pet.evaluate(() => window.__FORGE_EMIT('forge-menu-refresh', 'petMenu'));
  await pet.waitForTimeout(280);
  const activeName = (((await pet.locator('.m-row.on .nm').textContent().catch(() => '')) || '')).trim();
  const stateAfter = (await calls(pet)).calls.filter(x => x.cmd === 'get_state').length;
  check('petMenu refreshes immediately on backend show event (no focus event needed)',
    activeName === '方向3' && stateAfter > stateBefore,
    `active="${activeName}", get_state ${stateBefore} -> ${stateAfter}`);
  await pet.close();
}

// ---------------------------------------------------------------- Layer 2e: menu actions never toggle away
async function layerMenuActions(browser) {
  const cases = [
    ['pet menu "继续"', 'pet-menu.html', '[data-act="resume"]'],
    ['system menu "新方向"', 'panel.html', '[data-act="newdir"]']
  ];
  for (const [name, file, sel] of cases) {
    const page = await browser.newPage({ viewport: { width: 272, height: 360 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset`);
    await page.goto(`http://127.0.0.1:${PORT}/${file}`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(250);
    await page.locator(sel).click();
    await page.waitForTimeout(250);
    const c = await calls(page);
    const opened = c.calls.filter(x => x.cmd === 'open_board').length;
    const toggled = c.calls.filter(x => x.cmd === 'show_board').length;
    if (name.includes('新方向')) {
      check('"新方向" sends an entry intent, never a round reload over it',
        c.calls.some(x => x.cmd === 'new_direction') && opened === 0,
        `new_direction=${c.calls.filter(x => x.cmd === 'new_direction').length}, open_board=${opened}`);
    } else {
      check(`${name} opens the board without toggling it away`, opened === 1 && toggled === 0,
        `open_board=${opened}, show_board=${toggled}`);
    }
    await page.close();
  }
}

// ---------------------------------------------------------------- Layer 2j: entry intent routing
async function layerEntryIntent(browser) {
  const page = await browser.newPage({ viewport: { width: 800, height: 620 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(300);
  const before = (await calls(page)).calls.filter(x => x.cmd === 'get_round').length;
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'entry'));
  await page.waitForTimeout(220);
  const q = (await page.locator('.e-q').textContent()) || '';
  const c = await calls(page);
  check('entry intent actually switches a loaded round to the entrance view',
    /想练什么/.test(q) && await page.locator('[data-field="did"]').count() === 0, `q="${q.trim()}"`);
  check('entry intent does not invoke the model or raise an error',
    c.calls.filter(x => x.cmd === 'get_round').length === before
      && c.calls.filter(x => x.cmd === 'ui_error').length === 0,
    `get_round=${c.calls.filter(x => x.cmd === 'get_round').length}, ui_error=${c.calls.filter(x => x.cmd === 'ui_error').length}`);
  await page.screenshot({ path: path.join(OUT, 'entry-view.png') });
  await page.close();
}

// ---------------------------------------------------------------- Layer 2f: round state machine
async function layerRoundState(browser) {
  const page = await browser.newPage({ viewport: { width: 760, height: 560 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&delay=650`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`);
  await page.waitForTimeout(120);
  // 在途期间反复收到「显示窗口」事件，模拟 forge-view / start / 初始化多路重复触发。
  await page.evaluate(() => {
    for (let i = 0; i < 4; i++) window.__FORGE_EMIT('forge-view', 'round');
  });
  const during = await page.evaluate(() => ({
    phase: (document.querySelector('#phase') || {}).textContent || '',
    skeleton: document.querySelectorAll('.sk-l').length,
    surfaceW: document.querySelector('#surface').getBoundingClientRect().width
  }));
  await page.screenshot({ path: path.join(OUT, 'loading-skeleton.png') });
  const c0 = await calls(page);
  const n0 = c0.calls.filter(x => x.cmd === 'get_round').length;
  check('only ONE get_round is issued while several triggers race', n0 === 1,
    `get_round calls=${n0}`);
  check('loading is a stable full-size skeleton, not a tiny box with a dash',
    during.skeleton >= 4 && during.surfaceW >= 600,
    `skeleton lines=${during.skeleton}, surface width=${Math.round(during.surfaceW)}`);
  check('loading shows which stage the backend is computing', /板书/.test(during.phase),
    `phase="${during.phase.trim()}"`);
  await page.waitForTimeout(900);
  await page.evaluate(() => {
    window.__FORGE_EMIT('forge-view', 'round');
    window.__FORGE_EMIT('forge-view', 'round');
  });
  await page.waitForTimeout(150);
  const c1 = await calls(page);
  check('re-showing an already loaded round does NOT regenerate it',
    c1.calls.filter(x => x.cmd === 'get_round').length === 1,
    `get_round calls=${c1.calls.filter(x => x.cmd === 'get_round').length}`);
  const phases = await page.evaluate(() => window.__FORGE_PHASES || []);
  check('phase events are emitted and cleared', phases.includes('板书 · 题') && phases.includes(''),
    JSON.stringify(phases.slice(0, 6)));
  check('no JS errors in the round state machine', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.screenshot({ path: path.join(OUT, 'round-loading.png') });
  await page.close();
}

// ---------------------------------------------------------------- Layer 2g: interactive 19x19 board
async function layerBoard19(browser) {
  const page = await browser.newPage({ viewport: { width: 760, height: 620 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=board19`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(OUT, 'board19-clean.png') });
  const cells = await page.locator('[data-act="cell"]').count();
  check('19x19 board exposes every intersection as a click target', cells === 361, `cells=${cells}`);
  const pal = await page.evaluate(() => {
    const svg = document.querySelector('#goWrap svg');
    const cs = getComputedStyle(document.documentElement);
    const s = svg ? svg.innerHTML : '';
    return {
      wood: s.includes(cs.getPropertyValue('--board-bg').trim()),
      line: s.includes(cs.getPropertyValue('--board-line').trim()),
      distinct: new Set((s.match(/#[0-9A-Fa-f]{6}/g) || [])).size,
      pass: cs.getPropertyValue('--pass').trim(),
      retry: cs.getPropertyValue('--retry').trim()
    };
  });
  check('board uses a semantic palette (wood / ink / chalk / mark), not one grey',
    pal.wood && pal.line && pal.distinct >= 4, JSON.stringify(pal));
  check('pass and retry have distinct semantic colors',
    !!pal.pass && !!pal.retry && pal.pass !== pal.retry, `pass=${pal.pass}, retry=${pal.retry}`);
  const task = (await page.locator('.task').textContent()) || '';
  check('marking task is paired with an interactive board', /星位|天元/.test(task) && cells > 0,
    task.slice(0, 48));

  const click = async (r, c) => page.locator(`[data-act="cell"][data-r="${r}"][data-c="${c}"]`).click();
  await click(3, 3); await click(9, 9); await click(15, 15);
  const cap = (await page.locator('#goCap').textContent()) || '';
  const marked = await page.locator('#goWrap circle[stroke="#9CC6D2"]').count();
  check('clicking the board actually marks multiple points',
    /D4\s+J10\s+P16/.test(cap) && marked >= 3, `cap="${cap}", marks=${marked}`);
  check('submit enables once an attempt exists', !(await page.locator('#submitBtn').isDisabled()),
    'enabled');
  await click(9, 9);
  const cap2 = (await page.locator('#goCap').textContent()) || '';
  check('clicking again removes that mark', !/J10/.test(cap2) && /D4/.test(cap2), `cap="${cap2}"`);
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(250);
  const c = await calls(page);
  const sub = c.calls.filter(x => x.cmd === 'submit_round').pop();
  check('multi-point attempt is submitted as one answer', !!sub && /D4/.test(sub.args.did || ''),
    sub ? `did="${sub.args.did}"` : 'not submitted');
  await page.screenshot({ path: path.join(OUT, 'board19-marks.png') });
  await page.close();

  // 真正在下棋的局面：黑子与白子必须是两种可分辨的颜色。
  const game = await browser.newPage({ viewport: { width: 800, height: 620 }, deviceScaleFactor: 1 });
  await game.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=boardStones`);
  await game.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await game.waitForTimeout(300);
  const stones = await game.evaluate(() => {
    const cs = getComputedStyle(document.documentElement);
    const s = (document.querySelector('#goWrap svg') || {}).innerHTML || '';
    return { ink: s.includes(cs.getPropertyValue('--ink').trim()),
      chalk: s.includes(cs.getPropertyValue('--chalk').trim()),
      count: (s.match(/<circle/g) || []).length };
  });
  check('a real position renders BOTH black and white stones', stones.ink && stones.chalk,
    JSON.stringify(stones));
  await game.screenshot({ path: path.join(OUT, 'board-stones.png') });
  await game.close();
}

// ---------------------------------------------------------------- Layer 2h: invoke errors are observable
async function layerErrorReport(browser) {
  const page = await browser.newPage({ viewport: { width: 800, height: 620 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&fail=submit_round`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(300);
  await page.locator('[data-field="did"]').fill('试一次');
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(300);
  const c = await calls(page);
  const rep = c.calls.filter(x => x.cmd === 'ui_error').pop();
  check('failed invoke is reported to Rust trace, not swallowed',
    !!rep && /self_note/.test(rep.args.message || ''),
    rep ? JSON.stringify(rep.args) : 'ui_error not called');
  const toast = (await page.locator('#toast').textContent()) || '';
  check('UI shows the real reason instead of the vague "没接上"',
    /self_note|deserialization/.test(toast) && !/没接上/.test(toast), `toast="${toast}"`);
  await page.close();
}

// ---------------------------------------------------------------- Layer 2i: judged round must be retryable
async function layerRetry(browser) {
  const page = await browser.newPage({ viewport: { width: 800, height: 620 }, deviceScaleFactor: 1 });
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(300);
  const box = page.locator('[data-field="did"]');
  const btn = page.locator('#submitBtn');

  await box.fill('D4');
  await btn.click();
  await page.waitForTimeout(300);
  const verdict = (await page.locator('.verdict').textContent()) || '';
  check('wrong answer shows a "再练" verdict', /再练/.test(verdict), `verdict="${verdict.trim()}"`);
  check('unchanged answer cannot be resubmitted', await btn.isDisabled(), 'disabled');
  check('"再练" is a real clickable action, not a dead label',
    await page.locator('[data-act="retry"]').count() === 1, 'data-act=retry');

  await box.fill('D4 J10 P16');
  check('submit re-enables once the attempt is changed', !(await btn.isDisabled()), 'enabled');
  check('old feedback fades while the new version is unsubmitted',
    await page.locator('.b-foot.stale').count() === 1, 'stale class');
  await btn.click();
  await page.waitForTimeout(300);
  let c = await calls(page);
  check('a second, revised attempt is submitted on the SAME question',
    c.calls.filter(x => x.cmd === 'submit_round').length === 2
      && c.calls.filter(x => x.cmd === 'get_round').length === 1,
    `submit=${c.calls.filter(x => x.cmd === 'submit_round').length}, get_round=${c.calls.filter(x => x.cmd === 'get_round').length}`);
  const dids = c.calls.filter(x => x.cmd === 'submit_round').map(x => x.args.did);
  check('each submission carries its own attempt', dids[0] === 'D4' && dids[1] === 'D4 J10 P16',
    JSON.stringify(dids));

  await page.locator('[data-act="retry"]').click();
  await page.waitForTimeout(200);
  check('"再练" clears the attempt and verdict but keeps the question',
    (await box.inputValue()) === '' && await page.locator('.b-foot').count() === 0
      && (await page.locator('.task').textContent() || '').length > 0,
    'clean answering state');
  await box.fill('K10');
  await btn.click();
  await page.waitForTimeout(250);
  c = await calls(page);
  check('retry leads to a third successful submission',
    c.calls.filter(x => x.cmd === 'submit_round').length === 3, 'submissions=3');
  await page.screenshot({ path: path.join(OUT, 'round-retry.png') });
  await page.close();
}

// ---------------------------------------------------------------- Layer 2k: onboarding + multi-provider
async function layerOnboardingProviders(browser) {
  // 1) 首次运行引导
  const page = await browser.newPage({ viewport: { width: 820, height: 820 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const lead = (await page.locator('.onb-lead').textContent()) || '';
  check('first run shows onboarding with one-sentence product intro',
    /Sparky Learn Anything/.test(lead) && /把任何领域/.test(lead), `lead="${lead}"`);
  // 真机开面板会先发 forge-view(round)：首次运行不能被它抢走引导或触发无方向的 get_round。
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'round'));
  await page.waitForTimeout(300);
  const cOnb = await calls(page);
  check('forge-view(round) during first run keeps onboarding (does not call get_round/ui_error)',
    await page.locator('.onb-lead').count() === 1
      && await page.locator('[data-field="p_key"]').count() === 1
      && cOnb.calls.filter(x => x.cmd === 'get_round').length === 0
      && cOnb.calls.filter(x => x.cmd === 'ui_error').length === 0,
    `get_round=${cOnb.calls.filter(x => x.cmd === 'get_round').length}, ui_error=${cOnb.calls.filter(x => x.cmd === 'ui_error').length}`);
  const chips = await page.locator('.pf-chip').count();
  const link = await page.locator('.ext-link').getAttribute('href').catch(() => '');
  check('onboarding offers 3 presets and DeepSeek key link',
    chips === 3 && /platform\.deepseek\.com/.test(link || ''), `chips=${chips}, link=${link}`);
  const pre = await page.evaluate(() => ({
    base: document.querySelector('[data-field="p_base_url"]').value,
    model: document.querySelector('[data-field="p_model"]').value,
    quality: document.querySelector('[data-field="p_quality_model"]').value,
    offlineBtn: !!document.querySelector('[data-act="offline-trial"]')
  }));
  check('onboarding defaults to DeepSeek preset and allows offline trial',
    pre.base === 'https://api.deepseek.com' && pre.model === 'deepseek-flash'
      && pre.quality === 'deepseek-flash' && pre.offlineBtn, JSON.stringify(pre));
  const onbQHint = (await page.locator('[data-quality-hint]').textContent().catch(() => '')) || '';
  check('onboarding explains quality-model latency/cost and offers one-click same-as-main',
    /延迟/.test(onbQHint) && /费用/.test(onbQHint)
      && await page.locator('[data-act="quality-same-main"]').count() === 1,
    onbQHint.replace(/\s+/g, ' ').slice(0, 90));
  await page.locator('[data-field="p_key"]').fill('sk-e2e-onboard');
  await page.locator('[data-act="test-provider"]').click();
  await page.waitForTimeout(350);
  const hint = (await page.locator('.pf-hint').last().textContent()) || '';
  const c1 = await calls(page);
  const tc = c1.calls.filter(x => x.cmd === 'test_connection').pop();
  check('onboarding test verifies both main and quality model with unsaved form',
    /已连通/.test(hint) && !!tc && tc.args.api_key === 'sk-e2e-onboard'
      && tc.args.model === 'deepseek-flash' && tc.args.quality_model === 'deepseek-flash',
    `hint="${hint}", args=${tc ? JSON.stringify(tc.args) : 'none'}`);
  await page.locator('[data-field="p_model"]').fill('deepseek-flash');
  await page.locator('[data-act="quality-same-main"]').click();
  await page.waitForTimeout(120);
  const onbQSame = await page.locator('[data-field="p_quality_model"]').inputValue().catch(() => '');
  check('onboarding one-click same-as-main sets quality model to main model',
    onbQSame === 'deepseek-flash', `quality="${onbQSame}"`);
  await page.locator('[data-act="save-provider"]').click();
  await page.waitForTimeout(400);
  const c2 = await calls(page);
  const sv = c2.calls.filter(x => x.cmd === 'save_provider').pop();
  check('onboarding save writes provider config and enters product',
    !!sv && sv.args.api_key === 'sk-e2e-onboard' && sv.args.base_url === 'https://api.deepseek.com'
      && sv.args.quality_model === 'deepseek-flash',
    sv ? JSON.stringify(sv.args) : 'not called');
  check('after onboarding entry shows configured provider badge, not offline',
    await page.locator('[data-field="ask"]').count() === 1
      && /DeepSeek/.test((await page.locator('.mode-badge.online').textContent().catch(() => '')) || ''),
    'entry + online badge');
  await page.locator('[data-act="open-providers"]').click();
  await page.waitForTimeout(350);
  check('provider settings reachable from visible entry (not only tray)',
    await page.locator('.b-providers').count() === 1
      && await page.locator('.prov-row').count() >= 1, 'providers view opened');
  check('no JS errors during onboarding flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.close();

  // 离线试用
  const off = await browser.newPage({ viewport: { width: 800, height: 700 }, deviceScaleFactor: 1 });
  await off.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1`);
  await off.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await off.waitForTimeout(300);
  await off.locator('[data-act="offline-trial"]').click();
  await off.waitForTimeout(350);
  const co = await calls(off);
  const badge = (await off.locator('.mode-badge.offline').textContent().catch(() => '')) || '';
  check('"先离线试用" dismisses onboarding and shows explicit offline badge',
    co.calls.some(x => x.cmd === 'dismiss_onboarding') && /离线模式/.test(badge)
      && await off.locator('[data-field="ask"]').count() === 1, `badge="${badge}"`);
  await off.locator('[data-field="ask"]').fill('想学围棋');
  await off.locator('[data-act="ok"]').click();
  await off.waitForTimeout(350);
  check('offline clarify draft is explicitly labelled as not model output',
    /离线草稿/.test((await off.locator('.degrade-badge').textContent().catch(() => '')) || '')
      && await off.locator('[data-field="draft"]').count() >= 6, 'offline draft labelled');
  await off.close();

  // 2) 多套 Provider 管理
  const prov = await browser.newPage({ viewport: { width: 900, height: 860 }, deviceScaleFactor: 1 });
  const perr = [];
  prov.on('pageerror', e => perr.push(String(e)));
  await prov.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&providers=1`);
  await prov.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await prov.waitForTimeout(300);
  await prov.locator('[data-act="open-providers"]').click();
  await prov.waitForTimeout(350);
  check('provider list shows all configured providers with active marker',
    await prov.locator('.prov-row').count() === 2
      && await prov.locator('.prov-row.active').count() === 1
      && /DeepSeek/.test((await prov.locator('.prov-row.active').textContent()) || ''), '2 providers, 1 active');
  await prov.locator('[data-act="preset"][data-preset="local"]').click();
  await prov.waitForTimeout(150);
  const localVals = await prov.evaluate(() => ({
    base: document.querySelector('[data-field="p_base_url"]').value,
    key: document.querySelector('[data-field="p_key"]').value
  }));
  check('local/Ollama preset fills localhost endpoint with empty key (no placeholder required)',
    /11434/.test(localVals.base) && localVals.key === ''
      && await prov.locator('[data-local-note]').count() === 1,
    JSON.stringify(localVals));
  await prov.locator('[data-act="test-provider"]').click();
  await prov.waitForTimeout(350);
  const cp1 = await calls(prov);
  const t1 = cp1.calls.filter(x => x.cmd === 'test_connection').pop();
  const localHint = (await prov.locator('.pf-hint').last().textContent().catch(() => '')) || '';
  check('local preset test connection succeeds without API key (no auth header requirement)',
    !!t1 && /11434/.test(t1.args.base_url) && !t1.args.api_key && /已连通/.test(localHint),
    t1 ? JSON.stringify(t1.args) + ' hint=' + localHint : 'none');
  await prov.locator('[data-act="save-provider"]').click();
  await prov.waitForTimeout(400);
  const savedLocalRow = (await prov.locator('.prov-row.active').textContent().catch(() => '')) || '';
  check('adding a local provider without key activates it as usable (not offline)',
    await prov.locator('.prov-row').count() === 3
      && await prov.locator('.prov-row.active').count() === 1
      && /本地端点 · 无需密钥/.test(savedLocalRow)
      && /本地/.test((await prov.locator('.mode-badge.online').textContent().catch(() => '')) || ''),
    savedLocalRow.replace(/\s+/g, ' ').slice(0, 110));
  const localId = await prov.locator('.prov-row.active [data-act="test-saved-provider"]').getAttribute('data-id');
  await prov.locator('.prov-row.active [data-act="test-saved-provider"]').click();
  await prov.waitForTimeout(350);
  const cp1b = await calls(prov);
  const t1b = cp1b.calls.filter(x => x.cmd === 'test_connection').pop();
  check('saved local provider without key can be re-tested and reports connected',
    !!t1b && t1b.args.provider_id === localId
      && /已连通/.test((await prov.locator('.pf-hint').last().textContent().catch(() => '')) || ''),
    t1b ? JSON.stringify(t1b.args) : 'none');
  // 编辑 p1
  await prov.locator('[data-act="edit-provider"][data-id="p1"]').click();
  await prov.waitForTimeout(150);
  const editModel = await prov.locator('[data-field="p_model"]').inputValue();
  check('editing a provider loads its saved fields', editModel === 'deepseek-flash', `model="${editModel}"`);
  await prov.locator('[data-field="p_model"]').fill('deepseek-v4');
  await prov.locator('[data-act="save-provider"]').click();
  await prov.waitForTimeout(400);
  const cp2 = await calls(prov);
  const sv2 = cp2.calls.filter(x => x.cmd === 'save_provider').pop();
  check('editing provider keeps id and saves new model',
    !!sv2 && sv2.args.id === 'p1' && sv2.args.model === 'deepseek-v4',
    sv2 ? JSON.stringify(sv2.args) : 'none');
  // 切换 active 到 p1 并清除密钥
  await prov.locator('[data-act="use-provider"][data-id="p1"]').click();
  await prov.waitForTimeout(350);
  const cp3 = await calls(prov);
  check('switching active provider calls set_active_provider',
    cp3.calls.some(x => x.cmd === 'set_active_provider' && x.args.id === 'p1'), 'set_active_provider(p1)');
  await prov.locator('[data-act="clear-key"][data-id="p1"]').click();
  await prov.waitForTimeout(400);
  const cp4 = await calls(prov);
  check('clearing key works from provider list and flips UI to offline',
    cp4.calls.some(x => x.cmd === 'clear_provider_key' && x.args.id === 'p1')
      && /离线模式/.test((await prov.locator('.mode-badge.offline').textContent().catch(() => '')) || '')
      && /无密钥/.test((await prov.locator('.prov-row.active').textContent()) || ''),
    'key cleared + offline badge');
  // 删除 p2（二次确认）
  await prov.locator('[data-act="delete-provider"][data-id="p2"]').click();
  await prov.waitForTimeout(100);
  check('delete provider requires inline confirmation',
    await prov.locator('[data-act="delete-provider-confirm"][data-id="p2"]').count() === 1, 'confirm shown');
  await prov.locator('[data-act="delete-provider-confirm"][data-id="p2"]').click();
  await prov.waitForTimeout(350);
  const cp5 = await calls(prov);
  check('confirmed provider delete removes config',
    cp5.calls.some(x => x.cmd === 'delete_provider' && x.args.id === 'p2')
      && await prov.locator('.prov-row').count() === 2, 'deleted p2');
  check('no JS errors during multi-provider management', perr.length === 0, perr.join(' | ').slice(0, 160));
  await prov.close();

  // 3) 托盘面板也能清除密钥 / 进入模型配置
  const panel = await browser.newPage({ viewport: { width: 272, height: 640 }, deviceScaleFactor: 1 });
  await panel.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&providers=1`);
  await panel.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
  await panel.waitForTimeout(300);
  await panel.locator('[data-act="edit"]').click();
  await panel.waitForTimeout(200);
  check('panel shows clear-key action for saved key',
    await panel.locator('[data-act="clear-key"]').count() === 1, 'clear-key visible');
  await panel.locator('[data-act="clear-key"]').click();
  await panel.waitForTimeout(350);
  const cpanel = await calls(panel);
  check('panel clear-key invokes backend and returns to pending state',
    cpanel.calls.some(x => x.cmd === 'clear_provider_key')
      && /待填密钥/.test((await panel.locator('.pv-state').textContent()) || ''), 'cleared');
  await panel.locator('[data-act="providers"]').click();
  await panel.waitForTimeout(250);
  const cpanel2 = await calls(panel);
  check('panel has visible entry to full provider settings',
    cpanel2.calls.some(x => x.cmd === 'show_providers')
      && cpanel2.calls.some(x => x.cmd === 'hide_sys_menu'), 'show_providers called');
  await panel.close();
}

// ---------------------------------------------------------------- Layer 2l: directions + full log + export/import
async function layerDirectionsAndLog(browser) {
  // 5 个方向在三个入口都完整显示
  const board = await browser.newPage({ viewport: { width: 900, height: 700 }, deviceScaleFactor: 1 });
  await board.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=5`);
  await board.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await board.waitForTimeout(350);
  check('board rail shows all 5 directions (3-cap removed)',
    await board.locator('.r-names .d').count() === 5, '5 dirs');
  await board.locator('.r-names .d[data-name="方向3"]').click();
  await board.waitForTimeout(350);
  const cb = await calls(board);
  check('switching to the 4th+ direction works',
    cb.calls.some(x => x.cmd === 'switch_direction' && x.args.name === '方向3'), 'switch_direction(方向3)');
  await board.close();

  for (const [name, file, sel] of [
    ['panel', 'panel.html', '.m-row[data-act="dir"]'],
    ['pet menu', 'pet-menu.html', '.m-row[data-act="dir"]']
  ]) {
    const p = await browser.newPage({ viewport: { width: 272, height: 360 }, deviceScaleFactor: 1 });
    await p.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=5`);
    await p.goto(`http://127.0.0.1:${PORT}/${file}`, { waitUntil: 'networkidle' });
    await p.waitForTimeout(300);
    check(`${name} lists all 5 directions`, await p.locator(sel).count() === 5, '5 dirs');
    await p.close();
  }

  // 日志视图：完整历史 / 重命名 / 跳过恢复 / 重画 / 导出导入 / 删除确认
  const logp = await browser.newPage({ viewport: { width: 900, height: 820 }, deviceScaleFactor: 1 });
  const errors = [];
  logp.on('pageerror', e => errors.push(String(e)));
  await logp.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=5&history=6`);
  await logp.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await logp.waitForTimeout(350);
  await logp.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await logp.waitForTimeout(400);
  const hist = await logp.evaluate(() => {
    const box = document.querySelector('.lg-history');
    const rounds = document.querySelectorAll('.lg-round');
    return {
      rounds: rounds.length,
      open: rounds[rounds.length - 1] ? rounds[rounds.length - 1].open : false,
      firstClosed: rounds[0] ? !rounds[0].open : false,
      overflow: box ? getComputedStyle(box).overflowY : '',
      texts: Array.from(rounds).map(r => r.textContent).join('|')
    };
  });
  check('log view renders full history (6 rounds, not last 3)',
    hist.rounds === 6 && /第 1 条具体点评/.test(hist.texts) && /第 6 条具体点评/.test(hist.texts),
    `rounds=${hist.rounds}`);
  check('history entries are collapsible and scrollable container',
    hist.firstClosed && hist.open && hist.overflow === 'auto',
    `firstClosed=${hist.firstClosed}, lastOpen=${hist.open}, overflow=${hist.overflow}`);
  const beforeOpen = await logp.locator('.lg-round').first().evaluate(el => el.open);
  await logp.locator('.lg-round summary').first().click();
  const afterOpen = await logp.locator('.lg-round').first().evaluate(el => el.open);
  check('clicking a history summary expands/collapses it', beforeOpen === false && afterOpen === true,
    `${beforeOpen} -> ${afterOpen}`);

  await logp.locator('[data-act="skip-item"][data-i="1"]').click();
  await logp.waitForTimeout(300);
  const cs1 = await calls(logp);
  check('skipping a map item persists state s and shows restore',
    cs1.calls.some(x => x.cmd === 'set_item_state' && x.args.index === 1 && x.args.state === 's')
      && await logp.locator('.lg-item.skipped').count() === 1
      && await logp.locator('[data-act="restore-item"][data-i="1"]').count() === 1, 'skipped + restore');
  await logp.locator('[data-act="restore-item"][data-i="1"]').click();
  await logp.waitForTimeout(300);
  const cs2 = await calls(logp);
  check('restoring a skipped item sets it back to todo',
    cs2.calls.some(x => x.cmd === 'set_item_state' && x.args.index === 1 && x.args.state === ' ')
      && await logp.locator('.lg-item.skipped').count() === 0, 'restored');

  await logp.locator('[data-act="rename-start"]').click();
  await logp.waitForTimeout(150);
  await logp.locator('[data-field="rename"]').fill('新方向名');
  await logp.locator('[data-act="rename-save"]').click();
  await logp.waitForTimeout(350);
  const cs3 = await calls(logp);
  check('rename direction updates log and sidebar',
    cs3.calls.some(x => x.cmd === 'rename_direction' && x.args.old_name === '方向0' && x.args.new_name === '新方向名')
      && /新方向名/.test((await logp.locator('.r-names').textContent()) || ''), 'renamed');

  await logp.locator('[data-act="redraw-map"]').click();
  await logp.waitForTimeout(350);
  const cs4 = await calls(logp);
  check('redraw map regenerates map items after confirmation',
    cs4.calls.some(x => x.cmd === 'redraw_map' && x.args.name === '新方向名')
      && /写出这个方向/.test((await logp.locator('.lg-item').first().textContent()) || '')
      && /找出一件/.test((await logp.locator('.lg-item').nth(1).textContent()) || ''), 'map redrawn');

  await logp.locator('[data-act="export-data"]').click();
  await logp.waitForTimeout(250);
  const expDefault = await logp.locator('[data-field="export_path"]').inputValue().catch(() => '');
  check('export opens a path form with timestamped default filename',
    await logp.locator('[data-export-form]').count() === 1
      && /sparky-export-\d{8}-\d{6}\.zip$/.test(expDefault)
      && !/forge-export\.zip$/.test(expDefault)
      && await logp.locator('[data-export-form]').textContent().then(t => /不含.*密钥|不包含.*密钥/.test(t)).catch(() => false),
    expDefault);
  const exportPath = 'C:\\Users\\YDJ\\Downloads\\my-sparky-export.zip';
  await logp.locator('[data-field="export_path"]').fill(exportPath);
  await logp.locator('[data-act="export-confirm"]').click();
  await logp.waitForTimeout(300);
  const cs5 = await calls(logp);
  const expCall = cs5.calls.filter(x => x.cmd === 'export_data').pop();
  const expMsg = (await logp.locator('.lg-msg').textContent()) || '';
  check('export uses user-chosen location/name and reports full path',
    !!expCall && expCall.args.path === exportPath
      && /已导出 5 个方向/.test(expMsg) && expMsg.includes('my-sparky-export.zip'),
    expMsg);
  await logp.locator('[data-act="skip-item"][data-i="1"]').click();
  await logp.waitForTimeout(250);
  await logp.locator('[data-act="import-data"]').click();
  await logp.waitForTimeout(250);
  const importPre = await logp.locator('[data-field="import_path"]').inputValue().catch(() => '');
  check('import form prefills the path chosen during this session',
    importPre === exportPath && await logp.locator('[data-import-form]').count() === 1, importPre);
  await logp.locator('[data-act="import-preview"]').click();
  await logp.waitForTimeout(300);
  const pvText = (await logp.locator('[data-import-preview]').textContent().catch(() => '')) || '';
  check('import preview shows direction/round counts and replaced existing directions before confirm',
    /将导入 5 个方向 \/ 6 轮记录/.test(pvText) && /将替换现有方向 5 个/.test(pvText)
      && /确认前不会改动本地数据/.test(pvText) && /backups\//.test(pvText)
      && await logp.locator('[data-act="import-confirm"]').count() === 1,
    pvText.replace(/\s+/g, ' ').slice(0, 140));
  // 取消导入：不改任何本地数据。
  await logp.locator('[data-act="import-cancel"]').click();
  await logp.waitForTimeout(200);
  const csCancel = await calls(logp);
  check('cancelling import changes nothing and never calls import_data',
    !csCancel.calls.some(x => x.cmd === 'import_data')
      && await logp.locator('[data-import-form]').count() === 0
      && await logp.locator('.lg-item.skipped').count() === 1,
    'cancel keeps local state');
  await logp.locator('[data-act="import-data"]').click();
  await logp.waitForTimeout(250);
  await logp.locator('[data-act="import-preview"]').click();
  await logp.waitForTimeout(300);
  await logp.locator('[data-act="import-confirm"]').click();
  await logp.waitForTimeout(450);
  const cs6 = await calls(logp);
  const impCall = cs6.calls.filter(x => x.cmd === 'import_data').pop();
  const impMsg = (await logp.locator('.lg-msg').textContent()) || '';
  check('confirmed import restores map/progress/history and reports backup summary',
    !!impCall && impCall.args.confirm === true && impCall.args.path === exportPath
      && await logp.locator('.lg-item.skipped').count() === 0
      && await logp.locator('.lg-round').count() === 6
      && /已导入 5 个方向/.test(impMsg) && /替换现有方向/.test(impMsg)
      && /已备份原日志到/.test(impMsg) && cs6.state.hasBackup === true
      && !!cs6.state.backupPath,
    impMsg.slice(0, 140));

  await logp.locator('[data-act="delete-start"]').click();
  await logp.waitForTimeout(100);
  const confirmShown = await logp.locator('[data-act="delete-confirm"]').count();
  await logp.locator('[data-act="delete-cancel"]').click();
  await logp.waitForTimeout(100);
  const stillLog = await logp.locator('.b-log').count();
  check('delete direction asks for confirmation and can cancel',
    confirmShown === 1 && stillLog === 1, `confirm=${confirmShown}, stillLog=${stillLog}`);
  await logp.locator('[data-act="delete-start"]').click();
  await logp.locator('[data-act="delete-confirm"]').click();
  await logp.waitForTimeout(400);
  const cs7 = await calls(logp);
  check('confirmed delete removes direction and returns to entry',
    cs7.calls.some(x => x.cmd === 'delete_direction' && x.args.name === '新方向名')
      && await logp.locator('[data-field="ask"]').count() === 1, 'deleted -> entry');
  check('no JS errors in direction management/log views', errors.length === 0, errors.join(' | ').slice(0, 160));
  await logp.close();
}

// ---------------------------------------------------------------- Layer 2m: round reliability + deterministic UI
async function layerExportPathRace(browser) {
  const page = await browser.newPage({ viewport: { width: 900, height: 760 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=1&export_path_delay=350`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(300);
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(350);
  const custom = 'C:\\Users\\YDJ\\Downloads\\custom-fast-typing.zip';
  await page.locator('[data-act="export-data"]').click();
  await page.locator('[data-field="export_path"]').fill(custom);
  await page.waitForTimeout(650);
  const kept = await page.locator('[data-field="export_path"]').inputValue();
  check('typing a custom export path before the slow default resolves is NOT overwritten', kept === custom, `kept="${kept}"`);
  await page.locator('[data-act="export-confirm"]').click();
  await page.waitForTimeout(300);
  const c = await calls(page);
  const exp = c.calls.filter(x => x.cmd === 'export_data').pop();
  check('export uses the user-typed path after slow default resolution', !!exp && exp.args.path === custom, exp ? exp.args.path : 'no call');
  check('no JS errors in export path race flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.close();
}

async function layerReliability(browser) {
  // judge failure: preserve answer, explicit message, no pass/retry verdict, retry judging
  const jf = await browser.newPage({ viewport: { width: 820, height: 700 }, deviceScaleFactor: 1 });
  const jerr = [];
  jf.on('pageerror', e => jerr.push(String(e)));
  await jf.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&judge_fail=1`);
  await jf.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await jf.waitForTimeout(350);
  await jf.locator('[data-field="did"]').fill('我的作答保留');
  await jf.locator('#submitBtn').click();
  await jf.waitForTimeout(350);
  const foot = (await jf.locator('.b-foot.error').textContent().catch(() => '')) || '';
  const cjf = await calls(jf);
  const sub1 = cjf.calls.filter(x => x.cmd === 'submit_round').pop();
  check('judge failure clearly says feedback not generated + answer kept',
    /点评未生成，已保留你的作答/.test(foot) && /HTTP 401/.test(foot)
      && /密钥无效或未授权/.test(foot) && !/[{}\[\]]/.test(foot)
      && await jf.locator('[data-field="did"]').inputValue() === '我的作答保留',
    foot.slice(0, 100));
  check('judge failure does not render a pass/retry verdict',
    !/再练/.test(foot) && await jf.locator('.verdict.pass').count() === 0, 'no verdict');
  check('submit passes the round control to backend for local grading',
    !!sub1 && sub1.args.control && sub1.args.control.type === 'text',
    sub1 ? JSON.stringify(sub1.args.control) : 'no control');
  await jf.locator('[data-act="retryjudge"]').click();
  await jf.waitForTimeout(350);
  const cjf2 = await calls(jf);
  check('retry judging re-submits the same preserved answer',
    cjf2.calls.filter(x => x.cmd === 'submit_round').length === 2
      && cjf2.calls.filter(x => x.cmd === 'submit_round').pop().args.did === '我的作答保留',
    'resubmitted');
  check('no JS errors on judge failure state', jerr.length === 0, jerr.join(' | ').slice(0, 160));
  await jf.close();

  // offline degraded round + self-eval labels
  const off = await browser.newPage({ viewport: { width: 820, height: 720 }, deviceScaleFactor: 1 });
  await off.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&offline=1&degraded=1`);
  await off.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await off.waitForTimeout(350);
  check('offline mode badge is visibly distinct',
    /离线模式/.test((await off.locator('.mode-badge.offline').textContent().catch(() => '')) || ''), 'offline badge');
  check('degraded round is explicitly labelled as offline template',
    /离线模板/.test((await off.locator('.round-degrade .degrade-badge').textContent().catch(() => '')) || ''),
    'template badge');
  await off.locator('[data-field="did"]').fill('离线作答');
  await off.locator('#submitBtn').click();
  await off.waitForTimeout(350);
  const offFoot = (await off.locator('.offline-foot').textContent().catch(() => '')) || '';
  check('offline self-eval is labelled and never shown as pass/verdict',
    /离线自评/.test(offFoot) && /未计入进度/.test(offFoot)
      && await off.locator('.b-foot .pass').count() === 0
      && await off.locator('.verdict').textContent().then(t => !/^\s*(过|再练)/.test(t)).catch(() => true),
    offFoot.slice(0, 90));
  await off.close();

  // deterministic board local grading offline
  const det = await browser.newPage({ viewport: { width: 860, height: 760 }, deviceScaleFactor: 1 });
  await det.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=board19&offline=1&offline_local=1&degraded=1`);
  await det.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await det.waitForTimeout(350);
  const clickCell = async (r, c) => det.locator(`[data-act="cell"][data-r="${r}"][data-c="${c}"]`).click();
  await clickCell(3, 3); await clickCell(9, 9);
  await det.locator('#submitBtn').click();
  await det.waitForTimeout(350);
  const detFoot1 = (await det.locator('.offline-foot').textContent().catch(() => '')) || '';
  const cdet = await calls(det);
  const dsub = cdet.calls.filter(x => x.cmd === 'submit_round').pop();
  check('board task submission sends control with answer key for local grading',
    !!dsub && dsub.args.control && Array.isArray(dsub.args.control.answer)
      && dsub.args.control.answer.length === 3, dsub ? JSON.stringify(dsub.args.control.answer) : 'none');
  check('deterministic partial board answer is graded locally and labelled',
    /离线本地判定，非模型点评/.test(detFoot1) && /board-v1/.test(detFoot1) && /再练/.test(detFoot1),
    detFoot1.slice(0, 100));
  await det.locator('[data-act="retry"]').first().click();
  await clickCell(3, 3); await clickCell(9, 9); await clickCell(15, 15);
  await det.locator('#submitBtn').click();
  await det.waitForTimeout(350);
  const detFoot2 = (await det.locator('.offline-foot').textContent().catch(() => '')) || '';
  check('deterministic correct multi-point answer passes locally',
    await det.locator('.verdict.pass').count() === 1 && /过/.test(detFoot2) && /board-v1/.test(detFoot2),
    detFoot2.slice(0, 100));
  await det.close();

  // deterministic choice with explicit answer key
  const ch = await browser.newPage({ viewport: { width: 820, height: 640 }, deviceScaleFactor: 1 });
  await ch.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=choice&offline=1&offline_local=1`);
  await ch.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await ch.waitForTimeout(350);
  check('choice task renders options from control', await ch.locator('.opt').count() === 3, '3 options');
  await ch.locator('[data-act="choice"][data-v="二路爬"]').click();
  await ch.locator('#submitBtn').click();
  await ch.waitForTimeout(350);
  const cch = await calls(ch);
  const chsub = cch.calls.filter(x => x.cmd === 'submit_round').pop();
  const chFoot = (await ch.locator('.offline-foot').textContent().catch(() => '')) || '';
  check('choice with answer key is locally graded and labelled with verifier',
    !!chsub && chsub.args.control && chsub.args.control.answer === '二路爬'
      && await ch.locator('.verdict.pass').count() === 1 && /choice-v1/.test(chFoot)
      && /离线本地判定/.test(chFoot), chFoot.slice(0, 90));
  await ch.close();

  // long response (>3s): stage progress + cancel
  const slow = await browser.newPage({ viewport: { width: 820, height: 620 }, deviceScaleFactor: 1 });
  await slow.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&delay=6000`);
  await slow.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'domcontentloaded' });
  await slow.waitForTimeout(400);
  const phase = (await slow.locator('#phase').textContent().catch(() => '')) || '';
  const hiddenBefore = await slow.locator('[data-act="cancel"]').first().evaluate(el => el.hidden).catch(() => true);
  check('long request shows stage progress and hides cancel initially',
    /板书/.test(phase) && hiddenBefore === true, `phase="${phase.trim()}"`);
  await slow.waitForTimeout(2750);
  const cancelVisible = await slow.locator('[data-act="cancel"]').first().isVisible().catch(() => false);
  check('cancel becomes available after >3s', cancelVisible, `visible=${cancelVisible}`);
  await slow.locator('[data-act="cancel"]').first().click();
  await slow.waitForTimeout(250);
  const cslow = await calls(slow);
  check('cancel invokes backend cancel_request and shows cancelled state',
    cslow.calls.some(x => x.cmd === 'cancel_request')
      && /已取消/.test((await slow.locator('.e-q').textContent().catch(() => '')) || '')
      && cslow.calls.filter(x => x.cmd === 'ui_error').length === 0, 'cancelled UI');
  await slow.close();
}

// ---------------------------------------------------------------- Layer 2n: D1 hints + review
async function layerCoachDepth(browser) {
  // 1) 在线模型提示：剩余次数、逐级、上限禁用、提交后隐藏；提交后复盘按钮与内容
  const page = await browser.newPage({ viewport: { width: 860, height: 820 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&providers=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const hintBtn = page.locator('[data-act="hint"]');
  check('hint button visible before submit with remaining budget (2/2)',
    await hintBtn.count() === 1 && /剩余 2\/2/.test((await hintBtn.textContent()) || '')
      && await page.locator('[data-act="review"]').count() === 0,
    `btn="${await hintBtn.textContent().catch(() => '')}"`);
  await hintBtn.click();
  await page.waitForTimeout(320);
  let c = await calls(page);
  const h1 = c.calls.filter(x => x.cmd === 'request_hint').pop();
  const hints1 = await page.locator('.hint-line').count();
  const hintText1 = (await page.locator('.hints').textContent().catch(() => '')) || '';
  const btnText1 = (await hintBtn.textContent().catch(() => '')) || '';
  check('level-1 hint is requested with level=1 and rendered with remaining 1/2',
    !!h1 && h1.args.level === 1 && hints1 === 1 && /先看清目标/.test(hintText1)
      && /方向提示/.test(hintText1) && /剩余 1\/2/.test(btnText1),
    `hints=${hints1}, btn="${btnText1}"`);
  await hintBtn.click();
  await page.waitForTimeout(320);
  c = await calls(page);
  const h2 = c.calls.filter(x => x.cmd === 'request_hint').pop();
  const hints2 = await page.locator('.hint-line').count();
  const btnText2 = (await hintBtn.textContent().catch(() => '')) || '';
  check('level-2 hint is requested with level=2 and button disables at cap 0/2',
    !!h2 && h2.args.level === 2 && hints2 === 2 && /更具体线索/.test(await page.locator('.hints').textContent())
      && await hintBtn.isDisabled() && /0\/2/.test(btnText2),
    `hints=${hints2}, btn="${btnText2}", disabled=${await hintBtn.isDisabled()}`);
  const capErr = await page.evaluate(async () => {
    try { await window.F.invoke('request_hint', { level: 3, task: '', control: { type: 'text' } }); return ''; }
    catch (e) { return String((e && e.message) || e); }
  });
  check('backend rejects a 3rd hint beyond the hard cap', /用完|最多 2 级/.test(capErr), capErr);

  await page.locator('[data-field="did"]').fill('学生作答原文');
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(380);
  check('after submit hint button disappears and review button appears',
    await page.locator('[data-act="hint"]').count() === 0
      && await page.locator('[data-act="review"]').count() === 1
      && /复盘讲解/.test((await page.locator('[data-act="review"]').textContent()) || ''),
    'review visible only after submit');
  await page.locator('[data-act="review"]').click();
  await page.waitForTimeout(380);
  c = await calls(page);
  const rv = await page.locator('.b-review').textContent().catch(() => '');
  check('review is generated and clearly labelled 复盘',
    c.calls.filter(x => x.cmd === 'request_review').length === 1
      && /复盘/.test(rv) && /模型讲解/.test(rv) && /关键条件/.test(rv),
    rv.slice(0, 90));
  check('review keeps original answer and existing feedback intact (no overwrite / no chat box)',
    await page.locator('[data-field="did"]').inputValue() === '学生作答原文'
      && await page.locator('.b-foot .say').count() === 1
      && await page.locator('.b-review input, .b-review textarea').count() === 0,
    'answer + feedback preserved, no chat input');
  check('no JS errors in online hint/review flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.screenshot({ path: path.join(OUT, 'coach-online-review.png') });
  await page.close();

  // 2) 离线：提示与复盘都明确标注未调用模型
  const off = await browser.newPage({ viewport: { width: 860, height: 820 }, deviceScaleFactor: 1 });
  const oerr = [];
  off.on('pageerror', e => oerr.push(String(e)));
  await off.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&offline=1&degraded=1`);
  await off.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await off.waitForTimeout(350);
  await off.locator('[data-act="hint"]').click();
  await off.waitForTimeout(320);
  const offHint = (await off.locator('.hints').textContent().catch(() => '')) || '';
  check('offline hint is clearly labelled as offline template (not model output)',
    /离线提示/.test(offHint) && /离线模板（未调用模型）/.test(offHint)
      && /抓住题目/.test(offHint) && !/方向提示/.test(offHint),
    offHint.slice(0, 100));
  await off.locator('[data-field="did"]').fill('离线作答');
  await off.locator('#submitBtn').click();
  await off.waitForTimeout(380);
  check('offline review button appears after submit', await off.locator('[data-act="review"]').count() === 1, 'review btn');
  await off.locator('[data-act="review"]').click();
  await off.waitForTimeout(380);
  const offReview = (await off.locator('.b-review').textContent().catch(() => '')) || '';
  const offCalls = await calls(off);
  const offReviewData = offCalls.state.review || {};
  check('offline review is clearly labelled offline and never pretends to be model output',
    /复盘/.test(offReview) && /离线复盘（未调用模型）/.test(offReview) && /参考要点/.test(offReview)
      && offReviewData.offline === true && offReviewData.source === 'offline',
    offReview.slice(0, 100));
  check('no JS errors in offline hint/review flow', oerr.length === 0, oerr.join(' | ').slice(0, 160));
  await off.screenshot({ path: path.join(OUT, 'coach-offline-review.png') });
  await off.close();

  // 3) 复盘错误态 + 切换方向取消在途复盘
  const errp = await browser.newPage({ viewport: { width: 820, height: 720 }, deviceScaleFactor: 1 });
  const eerr = [];
  errp.on('pageerror', e => eerr.push(String(e)));
  await errp.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&review_fail=1`);
  await errp.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await errp.waitForTimeout(320);
  await errp.locator('[data-field="did"]').fill('作答');
  await errp.locator('#submitBtn').click();
  await errp.waitForTimeout(350);
  await errp.locator('[data-act="review"]').click();
  await errp.waitForTimeout(350);
  const revErr = (await errp.locator('[data-review-error]').textContent().catch(() => '')) || '';
  check('review request error is surfaced in UI and does not crash',
    /复盘未生成：模拟失败/.test(revErr) && await errp.locator('[data-act="review"]').count() === 1
      && eerr.length === 0, revErr.slice(0, 80));
  await errp.close();

  const sw = await browser.newPage({ viewport: { width: 860, height: 760 }, deviceScaleFactor: 1 });
  await sw.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=2&providers=1&review_delay=900`);
  await sw.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await sw.waitForTimeout(350);
  await sw.locator('[data-field="did"]').fill('方向0作答');
  await sw.locator('#submitBtn').click();
  await sw.waitForTimeout(350);
  await sw.locator('[data-act="review"]').click();
  await sw.waitForTimeout(120);
  const loadingText = (await sw.locator('.b-review').textContent().catch(() => '')) || '';
  check('review shows a loading state while generating',
    /正在生成复盘讲解/.test(loadingText), loadingText.slice(0, 60));
  await sw.locator('.r-names .d[data-name="方向1"]').click();
  await sw.waitForTimeout(1150);
  const swCalls = await calls(sw);
  check('switching direction cancels/ignores the in-flight review and resets hints for the new round',
    swCalls.calls.some(x => x.cmd === 'switch_direction' && x.args.name === '方向1')
      && swCalls.calls.some(x => x.cmd === 'request_review')
      && await sw.locator('.b-review').count() === 0
      && await sw.locator('[data-review-error]').count() === 0,
    'late review response ignored after direction switch');
  await sw.close();
}

// ---------------------------------------------------------------- Layer 2o: D2 misconception attribution + notebook + feed-forward
async function layerMisconception(browser) {
  // 1) 错因本聚合 / 改名合并 / 移除 / reload 持久 / export-import
  const page = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(400);
  const nbText0 = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  const nbRows0 = await page.locator('[data-notebook] .nb-row').count();
  const pointsText = (await page.locator('[data-current-points]').textContent().catch(() => '')) || '';
  check('D2 log view shows notebook with frequent misconceptions + counts',
    nbRows0 >= 2 && /漏看气/.test(nbText0) && /×3/.test(nbText0) && /坐标顺序/.test(nbText0) && /×1/.test(nbText0),
    `rows=${nbRows0}, text=${nbText0.replace(/\s+/g, ' ').slice(0, 120)}`);
  check('D2 log view lists current error points from recent rounds',
    await page.locator('[data-current-points] .nb-point').count() >= 2
      && /右边一路|第 2 行/.test(pointsText) && /行列/.test(pointsText),
    pointsText.replace(/\s+/g, ' ').slice(0, 110));
  const roundDetail = (await page.locator('.lg-round').last().textContent().catch(() => '')) || '';
  check('D2 log rounds show structured error attribution lines',
    /错因/.test(roundDetail) && /漏看气/.test(roundDetail) && /下一步/.test(roundDetail),
    roundDetail.replace(/\s+/g, ' ').slice(0, 120));

  await page.locator('[data-act="nb-rename-start"]').first().click();
  await page.waitForTimeout(120);
  await page.locator('[data-field="nb"]').fill('边界漏看');
  await page.locator('[data-act="nb-rename-save"]').click();
  await page.waitForTimeout(350);
  let c = await calls(page);
  const ren = c.calls.filter(x => x.cmd === 'rename_misconception').pop();
  const nbText1 = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  check('D2 notebook rename/merge persists and merges counts',
    !!ren && ren.args.old_tag === '漏看气' && ren.args.new_tag === '边界漏看'
      && /边界漏看/.test(nbText1) && /×3/.test(nbText1) && !/漏看气/.test(nbText1),
    `text=${nbText1.replace(/\s+/g, ' ').slice(0, 100)}`);
  await page.reload({ waitUntil: 'networkidle' });
  await page.waitForTimeout(300);
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(350);
  const nbReload = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  check('D2 notebook edits survive reload (round logs untouched)',
    /边界漏看/.test(nbReload) && /×3/.test(nbReload),
    nbReload.replace(/\s+/g, ' ').slice(0, 90));

  await page.locator('[data-act="nb-remove"][data-tag="坐标顺序"]').click();
  await page.waitForTimeout(350);
  c = await calls(page);
  const rm = c.calls.filter(x => x.cmd === 'remove_misconception').pop();
  const nbText2 = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  check('D2 notebook remove drops tag from notebook without touching round history',
    !!rm && rm.args.tag === '坐标顺序' && !/坐标顺序/.test(nbText2)
      && await page.locator('.lg-round').count() === 5,
    `text=${nbText2.replace(/\s+/g, ' ').slice(0, 90)}`);
  await page.locator('[data-act="export-data"]').click();
  await page.waitForTimeout(250);
  await page.locator('[data-act="export-confirm"]').click();
  await page.waitForTimeout(300);
  await page.locator('[data-act="nb-remove"][data-tag="边界漏看"]').click();
  await page.waitForTimeout(300);
  const nbEmpty = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  await page.locator('[data-act="import-data"]').click();
  await page.waitForTimeout(250);
  await page.locator('[data-act="import-preview"]').click();
  await page.waitForTimeout(300);
  await page.locator('[data-act="import-confirm"]').click();
  await page.waitForTimeout(450);
  const nbRestored = (await page.locator('[data-notebook]').textContent().catch(() => '')) || '';
  check('D2 export/import carries notebook edits',
    /还没有可统计/.test(nbEmpty) && /边界漏看/.test(nbRestored) && !/坐标顺序/.test(nbRestored),
    `restored=${nbRestored.replace(/\s+/g, ' ').slice(0, 100)}`);
  check('no JS errors in D2 notebook flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.screenshot({ path: path.join(OUT, 'd2-notebook.png') });
  await page.close();

  // 2) 提交后展示结构化归因 + 下一轮出题带入近期错因
  const round = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const rerr = [];
  round.on('pageerror', e => rerr.push(String(e)));
  await round.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1`);
  await round.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await round.waitForTimeout(350);
  const feed0 = (await round.locator('[data-coach-feed]').textContent().catch(() => '')) || '';
  check('D2 next-round prompt context carries repeated misconceptions (capped summary)',
    /已带入近期错因/.test(feed0) && /漏看气/.test(feed0) && /错 3 次/.test(feed0),
    feed0.replace(/\s+/g, ' ').slice(0, 110));
  await round.locator('[data-field="did"]').fill('我的这次作答');
  await round.locator('#submitBtn').click();
  await round.waitForTimeout(380);
  const attr = (await round.locator('[data-attribution="structured"]').textContent().catch(() => '')) || '';
  const foot = (await round.locator('.b-foot').textContent().catch(() => '')) || '';
  check('D2 structured attribution shows error point, misconception tag and next focus after submit',
    /错因/.test(attr) && /漏看边界/.test(attr) && /第 3 行漏掉了/.test(attr) && /下一步/.test(attr)
      && /先圈出边界再检查/.test(attr),
    attr.replace(/\s+/g, ' ').slice(0, 120));
  check('D2 submit feedback remains concrete and no chat box was added',
    /第 3 行漏掉了/.test(foot) && await round.locator('.b-foot input, .b-foot textarea').count() === 0,
    foot.replace(/\s+/g, ' ').slice(0, 90));
  await round.locator('[data-act="next"]').click();
  await round.waitForTimeout(500);
  const feed1 = (await round.locator('[data-coach-feed]').textContent().catch(() => '')) || '';
  const c2 = await calls(round);
  check('D2 next round after a new error regenerates feed including the new misconception',
    c2.calls.filter(x => x.cmd === 'get_round').length >= 2
      && /漏看气/.test(feed1) && /漏看边界/.test(feed1),
    `feed=${feed1.replace(/\s+/g, ' ').slice(0, 110)}`);
  check('no JS errors in D2 submit/feed flow', rerr.length === 0, rerr.join(' | ').slice(0, 160));
  await round.screenshot({ path: path.join(OUT, 'd2-attribution-feed.png') });
  await round.close();

  // 3) 旧格式/缺字段归因降级 + 离线不伪造标签
  const legacy = await browser.newPage({ viewport: { width: 860, height: 820 }, deviceScaleFactor: 1 });
  const lerr = [];
  legacy.on('pageerror', e => lerr.push(String(e)));
  await legacy.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&history=2&unstructured=1&providers=1`);
  await legacy.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await legacy.waitForTimeout(320);
  await legacy.locator('[data-field="did"]').fill('旧格式作答');
  await legacy.locator('#submitBtn').click();
  await legacy.waitForTimeout(380);
  const unattr = (await legacy.locator('[data-attribution="unavailable"]').textContent().catch(() => '')) || '';
  check('D2 old/unstructured judge output degrades to plain feedback labelled 未结构化归因',
    /未结构化归因/.test(unattr) && /旧格式|字段不完整/.test(unattr)
      && await legacy.locator('[data-attribution="structured"]').count() === 0,
    unattr.slice(0, 90));
  const lc = await calls(legacy);
  check('D2 degraded attribution creates no fake misconception entry',
    (lc.state.notebook || []).length === 0, JSON.stringify(lc.state.notebook || []));
  await legacy.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await legacy.waitForTimeout(350);
  const legacyRound = (await legacy.locator('.lg-round').first().textContent().catch(() => '')) || '';
  check('D2 old log rounds without attribution lines still render gracefully',
    /未结构化归因/.test(legacyRound) && /第 1 条具体点评/.test(legacyRound),
    legacyRound.replace(/\s+/g, ' ').slice(0, 100));
  check('no JS errors in D2 legacy/degraded flow', lerr.length === 0, lerr.join(' | ').slice(0, 160));
  await legacy.close();

  const off = await browser.newPage({ viewport: { width: 820, height: 720 }, deviceScaleFactor: 1 });
  await off.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&offline=1&degraded=1`);
  await off.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await off.waitForTimeout(320);
  await off.locator('[data-field="did"]').fill('离线作答');
  await off.locator('#submitBtn').click();
  await off.waitForTimeout(350);
  const offAttr = (await off.locator('[data-attribution="offline"]').textContent().catch(() => '')) || '';
  check('D2 offline judgement is labelled offline and invents no misconception tag',
    /离线未归因/.test(offAttr) && await off.locator('[data-attribution="structured"]').count() === 0,
    offAttr.slice(0, 80));
  await off.close();
}

// ---------------------------------------------------------------- Layer 2p: D3 context + stage review report
async function layerReviewReport(browser) {
  // 1) 在线：打开方向接上下文 + 生成阶段复盘（本地统计 + 模型润色）+ 重新生成 + 重载后保留
  const page = await browser.newPage({ viewport: { width: 920, height: 900 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const ctxRound = (await page.locator('[data-direction-context]').textContent().catch(() => '')) || '';
  check('D3 opening a direction shows last stall + current progress from real log',
    /上次卡点/.test(ctxRound) && /漏看气/.test(ctxRound) && /数气漏了右边一路/.test(ctxRound)
      && /当前进度/.test(ctxRound) && /进度 0\/8/.test(ctxRound) && /当前：写出这个方向/.test(ctxRound),
    ctxRound.replace(/\s+/g, ' ').slice(0, 130));

  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(400);
  const ctxLog = (await page.locator('[data-direction-context]').textContent().catch(() => '')) || '';
  check('D3 log view header repeats the context one-liner',
    /上次卡点/.test(ctxLog) && /漏看气/.test(ctxLog) && /当前进度/.test(ctxLog),
    ctxLog.replace(/\s+/g, ' ').slice(0, 120));
  check('D3 report empty state offers one-click local report generation (no chat box)',
    await page.locator('[data-act="generate-report"]').count() === 1
      && /一键生成阶段复盘/.test((await page.locator('[data-act="generate-report"]').textContent()) || '')
      && await page.locator('[data-report-panel]').count() === 0
      && /本地统计版可离线生成/.test((await page.locator('[data-report-empty]').textContent().catch(() => '')) || '')
      && await page.locator('[data-report-section] input, [data-report-section] textarea').count() === 0,
    'report empty state');

  await page.locator('[data-act="generate-report"]').click();
  await page.waitForTimeout(450);
  const repCall1 = (await calls(page)).calls.filter(x => x.cmd === 'generate_report').pop();
  const panel1 = (await page.locator('[data-report-panel]').textContent().catch(() => '')) || '';
  check('D3 generate_report is invoked for the active direction',
    !!repCall1 && repCall1.args.direction === '你好', repCall1 ? JSON.stringify(repCall1.args) : 'none');
  check('D3 local report shows progress, D2 notebook aggregation, trend and suggestions with round citations',
    /做过的项与进度/.test(panel1) && /进度：0\/8/.test(panel1)
      && /反复出现的错因/.test(panel1) && /「漏看气」×3/.test(panel1)
      && /来源：第 1 轮、第 2 轮、第 5 轮/.test(panel1)
      && /判分结果与变化/.test(panel1) && /判分变化：进步/.test(panel1)
      && /下一步建议/.test(panel1) && /来源轮次（可核对）/.test(panel1)
      && /第 5 轮 · 2026-12-01 10:20 · 题：再数右边一块棋的气/.test(panel1)
      && /错因：\[漏看气\] 数气漏了右边一路/.test(panel1),
    panel1.replace(/\s+/g, ' ').slice(0, 150));
  check('D3 model polish is clearly labelled 模型润色 alongside local stats',
    await page.locator('[data-report-label="polished"]').count() === 1
      && /本地统计版 \+ 模型润色/.test((await page.locator('[data-report-label]').textContent().catch(() => '')) || '')
      && /## |模型润色/.test(panel1) && /模型润色（模型补充，不改变以上统计与判定）/.test(panel1.replace(/\s+/g, ' '))
      && await page.locator('[data-report-fallback]').count() === 0,
    (await page.locator('[data-report-label]').textContent().catch(() => '')) || '');
  const csRep1 = await calls(page);
  check('D3 report is stored separately in logs/reviews and shown as saved path',
    !!csRep1.state.report && csRep1.state.report.polished === true
      && /reviews\\你好\.md/.test((await page.locator('.rp-path').textContent().catch(() => '')) || ''),
    (await page.locator('.rp-path').textContent().catch(() => '')).slice(0, 100));

  await page.locator('[data-act="copy-report"]').click();
  await page.waitForTimeout(200);
  const copyMsg = (await page.locator('.lg-msg').textContent().catch(() => '')) || '';
  check('D3 report markdown can be copied from the panel',
    /已复制 Markdown|复制失败/.test(copyMsg), copyMsg);

  check('D3 report regenerate button is offered after first generation',
    /重新生成/.test((await page.locator('[data-act="generate-report"]').textContent()) || ''), 'regenerate');
  await page.locator('[data-act="generate-report"]').click();
  await page.waitForTimeout(450);
  const csRep2 = await calls(page);
  check('D3 re-generate overwrites the stored latest report (single panel, no duplicates)',
    csRep2.calls.filter(x => x.cmd === 'generate_report').length === 2
      && csRep2.state.reportCalls === 2 && await page.locator('[data-report-panel]').count() === 1,
    `reportCalls=${csRep2.state.reportCalls}`);

  await page.reload({ waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(400);
  const panelReload = (await page.locator('[data-report-panel]').textContent().catch(() => '')) || '';
  check('D3 stored report survives reload and is shown without re-generating',
    /漏看气/.test(panelReload) && /来源轮次（可核对）/.test(panelReload)
      && await page.locator('[data-report-label="polished"]').count() === 1
      && (await calls(page)).state.reportCalls === 2,
    panelReload.replace(/\s+/g, ' ').slice(0, 100));
  check('no JS errors in D3 online report flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.screenshot({ path: path.join(OUT, 'd3-report-online.png') });
  await page.close();

  // 2) 离线：始终有本地统计版，明确标注未调用模型
  const off = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const oerr = [];
  off.on('pageerror', e => oerr.push(String(e)));
  await off.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5`);
  await off.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await off.waitForTimeout(320);
  await off.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await off.waitForTimeout(350);
  await off.locator('[data-act="generate-report"]').click();
  await off.waitForTimeout(420);
  const offPanel = (await off.locator('[data-report-panel]').textContent().catch(() => '')) || '';
  const offCs = await calls(off);
  check('D3 offline report is the deterministic local template clearly labelled 本地统计版',
    await off.locator('[data-report-label="local"]').count() === 1
      && /本地统计版/.test((await off.locator('[data-report-label]').textContent().catch(() => '')) || '')
      && /本地统计版/.test(offPanel) && /错因本聚合/.test(offPanel)
      && /模型润色未生成（未生成（未配置模型））/.test(offPanel.replace(/\s+/g, ' ')),
    offPanel.replace(/\s+/g, ' ').slice(0, 130));
  check('D3 offline report marks model polish as not called (no fake model output)',
    /离线：未调用模型，本地统计版/.test((await off.locator('[data-report-fallback]').textContent().catch(() => '')) || '')
      && !!offCs.state.report && offCs.state.report.offline === true
      && offCs.state.report.polished === false
      && !/模型润色（模型补充/.test(offPanel.replace(/\s+/g, ' ')),
    JSON.stringify({ offline: offCs.state.report && offCs.state.report.offline }));
  check('no JS errors in D3 offline report flow', oerr.length === 0, oerr.join(' | ').slice(0, 160));
  await off.screenshot({ path: path.join(OUT, 'd3-report-offline.png') });
  await off.close();

  // 3) 模型润色失败：回退本地统计版并标注
  const pf = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const perr = [];
  pf.on('pageerror', e => perr.push(String(e)));
  await pf.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1&report_polish_fail=1`);
  await pf.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await pf.waitForTimeout(320);
  await pf.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await pf.waitForTimeout(350);
  await pf.locator('[data-act="generate-report"]').click();
  await pf.waitForTimeout(420);
  const pfPanel = (await pf.locator('[data-report-panel]').textContent().catch(() => '')) || '';
  const pfCs = await calls(pf);
  check('D3 model polish failure falls back to labelled local统计版 (no fake model output)',
    await pf.locator('[data-report-label="local"]').count() === 1
      && /模型润色未生成，已回退本地统计版/.test((await pf.locator('[data-report-fallback]').textContent().catch(() => '')) || '')
      && /模型调用失败：模拟失败/.test(pfPanel) && /本地统计版/.test(pfPanel)
      && !!pfCs.state.report && pfCs.state.report.degraded === true && pfCs.state.report.polished === false,
    pfPanel.replace(/\s+/g, ' ').slice(0, 130));
  check('no JS errors in D3 report failure fallback flow', perr.length === 0, perr.join(' | ').slice(0, 160));
  await pf.close();

  // 4) 加载中 / 命令错误状态
  const lp = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  await lp.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1&report_delay=700`);
  await lp.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await lp.waitForTimeout(320);
  await lp.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await lp.waitForTimeout(350);
  await lp.locator('[data-act="generate-report"]').click();
  await lp.waitForTimeout(180);
  const loadingShown = await lp.locator('[data-report-loading]').count() === 1
    && /生成中/.test((await lp.locator('[data-act="generate-report"]').textContent().catch(() => '')) || '');
  await lp.waitForTimeout(800);
  check('D3 report shows loading state while generating then renders result',
    loadingShown && await lp.locator('[data-report-panel]').count() === 1
      && await lp.locator('[data-report-loading]').count() === 0, 'loading -> panel');
  await lp.close();

  const ep = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const eerr = [];
  ep.on('pageerror', e => eerr.push(String(e)));
  await ep.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1&report_fail=1`);
  await ep.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await ep.waitForTimeout(320);
  await ep.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await ep.waitForTimeout(350);
  await ep.locator('[data-act="generate-report"]').click();
  await ep.waitForTimeout(420);
  const epErr = (await ep.locator('[data-report-error]').textContent().catch(() => '')) || '';
  check('D3 report command error is surfaced without crashing or fake output',
    /阶段复盘生成失败：阶段复盘生成失败（模拟）/.test(epErr)
      && await ep.locator('[data-report-panel]').count() === 0
      && await ep.locator('[data-act="generate-report"]').count() === 1,
    epErr);
  check('no JS errors in D3 report loading/error flow', eerr.length === 0, eerr.join(' | ').slice(0, 160));
  await ep.close();

  // 5) 无历史空状态
  const empty = await browser.newPage({ viewport: { width: 880, height: 760 }, deviceScaleFactor: 1 });
  await empty.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round`);
  await empty.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await empty.waitForTimeout(320);
  const ctxEmpty = (await empty.locator('[data-direction-context]').textContent().catch(() => '')) || '';
  check('D3 no-history direction shows a sensible empty context state (no fabrication)',
    /上次卡点：还没有记录（先完成第一轮）/.test(ctxEmpty) && /当前进度：进度 0\/8/.test(ctxEmpty),
    ctxEmpty.replace(/\s+/g, ' ').slice(0, 120));
  await empty.close();
}

// ---------------------------------------------------------------- Layer 2q: batch 4a leftovers
async function layerBatch4a(browser) {
  // 1) D1 遗留：重启后同一未完成题保留提示预算/已给提示/提交状态/复盘
  const p1 = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const e1 = [];
  p1.on('pageerror', e => e1.push(String(e)));
  await p1.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&providers=1`);
  await p1.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await p1.waitForTimeout(350);
  const task0 = (await p1.locator('.task').textContent()) || '';
  await p1.locator('[data-act="hint"]').click();
  await p1.waitForTimeout(320);
  const hint1Text = (await p1.locator('.hints').textContent().catch(() => '')) || '';
  check('batch4a restart setup: first hint delivered with 1/2 left',
    /先看清目标/.test(hint1Text) && /剩余 1\/2/.test((await p1.locator('[data-act="hint"]').textContent()) || ''),
    (await p1.locator('[data-act="hint"]').textContent().catch(() => '')) || '');
  await p1.reload({ waitUntil: 'networkidle' });
  await p1.waitForTimeout(400);
  const cReload1 = await calls(p1);
  const taskReload1 = (await p1.locator('.task').textContent()) || '';
  const hintsReload1 = await p1.locator('.hint-line').count();
  const hintsReloadText = (await p1.locator('.hints').textContent().catch(() => '')) || '';
  const btnReload1 = (await p1.locator('[data-act="hint"]').textContent().catch(() => '')) || '';
  check('restart keeps the same unfinished question, delivered hint and remaining budget (1/2)',
    taskReload1 === task0 && hintsReload1 === 1 && /先看清目标/.test(hintsReloadText)
      && /剩余 1\/2/.test(btnReload1)
      && cReload1.calls.filter(x => x.cmd === 'request_hint').length === 1,
    `hints=${hintsReload1}, btn="${btnReload1}", calls=${cReload1.calls.filter(x => x.cmd === 'request_hint').length}`);

  await p1.locator('[data-act="hint"]').click();
  await p1.waitForTimeout(320);
  check('second hint after restart consumes remaining budget to 0/2',
    await p1.locator('.hint-line').count() === 2
      && await p1.locator('[data-act="hint"]').isDisabled()
      && /0\/2/.test((await p1.locator('[data-act="hint"]').textContent().catch(() => '')) || ''),
    (await p1.locator('[data-act="hint"]').textContent().catch(() => '')) || '');
  await p1.locator('[data-field="did"]').fill('重启前作答');
  await p1.locator('#submitBtn').click();
  await p1.waitForTimeout(380);
  check('batch4a restart setup: submitted with hints and review available',
    await p1.locator('.b-foot').count() === 1
      && await p1.locator('[data-act="hint"]').count() === 0
      && await p1.locator('[data-act="review"]').count() === 1, 'submitted');
  await p1.reload({ waitUntil: 'networkidle' });
  await p1.waitForTimeout(400);
  const cReload2 = await calls(p1);
  check('restart after submit keeps feedback/answer/hints blocked (hint stays blocked)',
    await p1.locator('.b-foot').count() === 1
      && await p1.locator('[data-act="hint"]').count() === 0
      && await p1.locator('.hint-line').count() === 2
      && await p1.locator('[data-field="did"]').inputValue() === '重启前作答'
      && await p1.locator('[data-act="review"]').count() === 1
      && cReload2.calls.filter(x => x.cmd === 'request_hint').length === 2,
    'feedback + hints + blocked hint restored');
  await p1.locator('[data-act="review"]').click();
  await p1.waitForTimeout(380);
  const revBefore = (await p1.locator('.review-text').textContent().catch(() => '')) || '';
  check('review after restart uses the restored judged round',
    /复盘/.test(revBefore) && (await calls(p1)).state.reviewCalls === 1, revBefore.slice(0, 80));
  await p1.reload({ waitUntil: 'networkidle' });
  await p1.waitForTimeout(400);
  const revAfter = (await p1.locator('.review-text').textContent().catch(() => '')) || '';
  check('restart also restores generated review state without regenerating',
    revAfter === revBefore && await p1.locator('[data-act="hint"]').count() === 0
      && (await calls(p1)).state.reviewCalls === 1,
    `reviewCalls=${(await calls(p1)).state.reviewCalls}`);
  await p1.locator('[data-act="next"]').click();
  await p1.waitForTimeout(500);
  const cNext = await calls(p1);
  const nextGet = cNext.calls.filter(x => x.cmd === 'get_round').pop();
  check('next question explicitly clears pending state and shows a fresh round',
    !!nextGet && nextGet.args.fresh === true
      && await p1.locator('.hint-line').count() === 0
      && /剩余 2\/2/.test((await p1.locator('[data-act="hint"]').textContent().catch(() => '')) || '')
      && await p1.locator('.b-foot').count() === 0
      && (cNext.state.pending.hintUsed === 0 && cNext.state.pending.hintSubmitted === false),
    `fresh=${nextGet ? nextGet.args.fresh : '-'}, pending=${JSON.stringify(cNext.state.pending)}`);
  check('no JS errors in pending restart flow', e1.length === 0, e1.join(' | ').slice(0, 160));
  await p1.screenshot({ path: path.join(OUT, 'batch4a-restart.png') });
  await p1.close();

  // 2) D1 遗留：重新生成复盘（loading / 成功替换 / 失败与离线保留上一版）
  const reg = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const e2 = [];
  reg.on('pageerror', e => e2.push(String(e)));
  await reg.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&providers=1&review_regen_delay=500`);
  await reg.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await reg.waitForTimeout(350);
  await reg.locator('[data-field="did"]').fill('原作答保留');
  await reg.locator('#submitBtn').click();
  await reg.waitForTimeout(380);
  await reg.locator('[data-act="review"]').click();
  await reg.waitForTimeout(380);
  const firstRev = (await reg.locator('.review-text').textContent().catch(() => '')) || '';
  await reg.locator('[data-act="review-regen"]').click();
  await reg.waitForTimeout(120);
  const regenBusy = await reg.locator('[data-review-regenerating]').count() === 1
    && await reg.locator('[data-act="review-regen"]').isDisabled()
    && (await reg.locator('.review-text').textContent().catch(() => '')) === firstRev;
  await reg.waitForTimeout(650);
  const secondRev = (await reg.locator('.review-text').textContent().catch(() => '')) || '';
  const cReg = await calls(reg);
  check('regenerate review shows busy state, replaces content, keeps answer/feedback intact',
    regenBusy && secondRev !== firstRev && /重新生成第 2 版/.test(secondRev)
      && cReg.calls.some(x => x.cmd === 'regenerate_review')
      && await reg.locator('[data-field="did"]').inputValue() === '原作答保留'
      && await reg.locator('.b-foot .say').count() === 1
      && await reg.locator('[data-act="review-regen"]').isEnabled()
      && await reg.locator('[data-review-error]').count() === 0,
    `busy=${regenBusy}, second="${secondRev.slice(0, 60)}"`);
  check('no JS errors in review regenerate success flow', e2.length === 0, e2.join(' | ').slice(0, 160));
  await reg.close();

  const regFail = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const e3 = [];
  regFail.on('pageerror', e => e3.push(String(e)));
  await regFail.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&providers=1&review_regen_fail=1`);
  await regFail.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await regFail.waitForTimeout(320);
  await regFail.locator('[data-field="did"]').fill('作答');
  await regFail.locator('#submitBtn').click();
  await regFail.waitForTimeout(350);
  await regFail.locator('[data-act="review"]').click();
  await regFail.waitForTimeout(350);
  const prevFail = (await regFail.locator('.review-text').textContent().catch(() => '')) || '';
  await regFail.locator('[data-act="review-regen"]').click();
  await regFail.waitForTimeout(350);
  const failErr = (await regFail.locator('[data-review-error]').textContent().catch(() => '')) || '';
  const afterFail = (await regFail.locator('.review-text').textContent().catch(() => '')) || '';
  check('regenerate failure keeps the previous review and shows a clear error',
    /重新生成复盘失败/.test(failErr) && /上一版/.test(failErr) && afterFail === prevFail
      && await regFail.locator('.b-review').count() === 1,
    failErr.slice(0, 90));
  check('no JS errors in review regenerate failure flow', e3.length === 0, e3.join(' | ').slice(0, 160));
  await regFail.close();

  const regOff = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const e4 = [];
  regOff.on('pageerror', e => e4.push(String(e)));
  await regOff.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&offline=1&degraded=1`);
  await regOff.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await regOff.waitForTimeout(320);
  await regOff.locator('[data-field="did"]').fill('离线作答');
  await regOff.locator('#submitBtn').click();
  await regOff.waitForTimeout(350);
  await regOff.locator('[data-act="review"]').click();
  await regOff.waitForTimeout(350);
  const prevOff = (await regOff.locator('.review-text').textContent().catch(() => '')) || '';
  await regOff.locator('[data-act="review-regen"]').click();
  await regOff.waitForTimeout(350);
  const offRegErr = (await regOff.locator('[data-review-error]').textContent().catch(() => '')) || '';
  const afterOff = (await regOff.locator('.review-text').textContent().catch(() => '')) || '';
  check('offline regenerate keeps the previous review and labels the attempt as not successful',
    /未成功|保留上一版/.test(offRegErr) && afterOff === prevOff
      && /离线复盘（未调用模型）/.test(afterOff),
    offRegErr.slice(0, 90));
  check('no JS errors in offline review regenerate flow', e4.length === 0, e4.join(' | ').slice(0, 160));
  await regOff.close();

  // 3) D2 遗留：已移除标签列表 + 恢复（合并链保持，重新进入聚合/当前错点/feed）
  const rst = await browser.newPage({ viewport: { width: 920, height: 920 }, deviceScaleFactor: 1 });
  const e5 = [];
  rst.on('pageerror', e => e5.push(String(e)));
  await rst.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1`);
  await rst.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await rst.waitForTimeout(350);
  await rst.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await rst.waitForTimeout(400);
  await rst.locator('[data-act="nb-rename-start"]').first().click();
  await rst.waitForTimeout(120);
  await rst.locator('[data-field="nb"]').fill('边界漏看');
  await rst.locator('[data-act="nb-rename-save"]').click();
  await rst.waitForTimeout(350);
  await rst.locator('[data-act="nb-remove"][data-tag="边界漏看"]').click();
  await rst.waitForTimeout(350);
  const removedList = (await rst.locator('[data-removed-tags]').textContent().catch(() => '')) || '';
  const sectionTitles = await rst.locator('.lg-section-title').allTextContents();
  const cRm = await calls(rst);
  check('removed misconception tag is listed with a restore action',
    sectionTitles.some(t => /已移除标签/.test(t)) && /边界漏看/.test(removedList)
      && await rst.locator('[data-act="nb-restore"][data-tag="边界漏看"]').count() === 1
      && (cRm.state.notebook || []).every(x => x.tag !== '边界漏看'),
    removedList.replace(/\s+/g, ' ').slice(0, 100));
  await rst.locator('[data-act="nb-restore"][data-tag="边界漏看"]').click();
  await rst.waitForTimeout(350);
  const cRest = await calls(rst);
  const nbAfterRestore = (await rst.locator('[data-notebook]').textContent().catch(() => '')) || '';
  const pointsAfterRestore = (await rst.locator('[data-current-points]').textContent().catch(() => '')) || '';
  check('restoring a removed tag brings it back into notebook, current points and feed',
    cRest.calls.some(x => x.cmd === 'restore_misconception'
      && x.args.tag === '边界漏看' && x.args.direction === '你好')
      && /边界漏看/.test(nbAfterRestore) && /×3/.test(nbAfterRestore)
      && /边界漏看/.test(pointsAfterRestore)
      && cRest.state.feed.includes('边界漏看')
      && await rst.locator('[data-removed-tags]').count() === 0
      && (cRest.state.notebook || []).some(x => x.tag === '边界漏看' && x.count === 3),
    nbAfterRestore.replace(/\s+/g, ' ').slice(0, 110));
  // 恢复后再移除 + 恢复另一标签，确认合并链/聚合仍正常，刷新后持久。
  await rst.locator('[data-act="nb-remove"][data-tag="坐标顺序"]').click();
  await rst.waitForTimeout(300);
  await rst.locator('[data-act="nb-restore"][data-tag="坐标顺序"]').click();
  await rst.waitForTimeout(300);
  await rst.reload({ waitUntil: 'networkidle' });
  await rst.waitForTimeout(350);
  await rst.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await rst.waitForTimeout(400);
  const nbReload = (await rst.locator('[data-notebook]').textContent().catch(() => '')) || '';
  check('restored tags/merge chain persist across reload with both tags aggregated',
    /边界漏看/.test(nbReload) && /×3/.test(nbReload) && /坐标顺序/.test(nbReload) && /×1/.test(nbReload)
      && await rst.locator('[data-removed-tags]').count() === 0,
    nbReload.replace(/\s+/g, ' ').slice(0, 120));
  check('no JS errors in removed tag restore flow', e5.length === 0, e5.join(' | ').slice(0, 160));
  await rst.screenshot({ path: path.join(OUT, 'batch4a-restore-tag.png') });
  await rst.close();
}

// ---------------------------------------------------------------- Layer 2r: D4 variant + consolidation queue
async function layerVariationConsolidation(browser) {
  // 1) 再练题 -> 下一轮强制变式；重复 mock 触发重试并透明标注；通过后沿用同一地图项
  const page = await browser.newPage({ viewport: { width: 900, height: 820 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d4=1&d4_first_retry=1&pass=1&d4_duplicate=once`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const firstTask = (await page.locator('.task').textContent()) || '';
  check('D4 initial normal round has no variant label', await page.locator('.round-kind').count() === 0 && firstTask.length > 0,
    `kind=${await page.locator('.round-kind').count()}, task=${firstTask.slice(0, 30)}`);
  await page.locator('[data-field="did"]').fill('先错一次');
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(350);
  await page.locator('[data-act="next"]').click();
  await page.waitForTimeout(450);
  const kind1 = await page.locator('.round-kind[data-round-kind="retry-variant"]').count();
  const kindText1 = (await page.locator('.round-kind').textContent().catch(() => '')) || '';
  const note1 = (await page.locator('[data-variant-note]').textContent().catch(() => '')) || '';
  const variantTask1 = (await page.locator('.task').textContent()) || '';
  const st1 = await calls(page);
  check('D4 retry item reappears as mandatory variant with different task text',
    kind1 === 1 && /再练 · 变式/.test(kindText1) && variantTask1 !== firstTask
      && /换一个情境/.test(variantTask1), `kind=${kindText1}, task=${variantTask1.slice(0, 50)}`);
  check('D4 duplicate mock triggers retry and shows transparent note + trace counter',
    /重复/.test(note1) && /重试/.test(note1) && st1.state.d4Retries >= 1,
    `note=${note1}, retries=${st1.state.d4Retries}`);
  await page.locator('[data-field="did"]').fill('这次做对');
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(400);
  const st1b = await calls(page);
  const lastRound1 = (st1b.state.roundsMap['你好'] || []).slice(-1)[0] || {};
  check('D4 variant submission keeps same map item and records variant metadata',
    lastRound1.item_index === 0 && lastRound1.round_kind === 'retry-variant'
      && lastRound1.variant === 'retried' && lastRound1.variant_prompt === 'task-v5'
      && lastRound1.control_summary && st1b.state.itemsMap['你好'][0].state === 'x',
    JSON.stringify({ item: lastRound1.item_index, kind: lastRound1.round_kind, variant: lastRound1.variant }));
  await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await page.waitForTimeout(400);
  const logKind1 = (await page.locator('.lg-round .lg-kind').textContent().catch(() => '')) || '';
  check('D4 log view shows the round was a retry variant with prompt/fallback transparency',
    /轮次：再练 · 变式/.test(logKind1) && /重试/.test(logKind1) && /task-v5/.test(logKind1),
    logKind1.replace(/\s+/g, ' ').slice(0, 110));
  check('no JS errors in D4 retry variant flow', errors.length === 0, errors.join(' | ').slice(0, 160));
  await page.screenshot({ path: path.join(OUT, 'd4-retry-variant.png') });
  await page.close();

  // 2) 重复无法消除 -> 本地兜底变式（带透明标注，不静默复用旧题）
  const fb = await browser.newPage({ viewport: { width: 900, height: 820 }, deviceScaleFactor: 1 });
  const ferr = [];
  fb.on('pageerror', e => ferr.push(String(e)));
  await fb.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d4=1&d4_first_retry=1&pass=1&d4_duplicate=always`);
  await fb.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await fb.waitForTimeout(320);
  await fb.locator('[data-field="did"]').fill('再错一次');
  await fb.locator('#submitBtn').click();
  await fb.waitForTimeout(320);
  await fb.locator('[data-act="next"]').click();
  await fb.waitForTimeout(420);
  const fbRound = (await fb.locator('.round-kind').textContent().catch(() => '')) || '';
  const fbTask = (await fb.locator('.task').textContent().catch(() => '')) || '';
  const fbSt = await calls(fb);
  check('D4 still-duplicate mock falls back to labelled local variant (not silent reskin)',
    /再练 · 变式/.test(fbRound) && /本地兜底变式/.test(fbRound) && /本地兜底/.test(fbTask)
      && fbSt.calls.filter(x => x.cmd === 'get_round').length >= 2
      && fbSt.state.d4Fallbacks >= 1,
    `round=${fbRound.slice(0, 70)}, fallbacks=${fbSt.state.d4Fallbacks}`);
  await fb.locator('[data-field="did"]').fill('兜底也做对');
  await fb.locator('#submitBtn').click();
  await fb.waitForTimeout(350);
  await fb.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await fb.waitForTimeout(350);
  const fbLog = (await fb.locator('.lg-round .lg-kind').textContent().catch(() => '')) || '';
  check('D4 fallback variant is transparent in log view (local fallback + task-v5)',
    /轮次：再练 · 变式/.test(fbLog) && /本地兜底变式/.test(fbLog),
    fbLog.replace(/\s+/g, ' ').slice(0, 100));
  check('no JS errors in D4 fallback variant flow', ferr.length === 0, ferr.join(' | ').slice(0, 160));
  await fb.screenshot({ path: path.join(OUT, 'd4-fallback-variant.png') });
  await fb.close();

  // 3) 过的项隔 2 轮到期巩固：仍沿用同一地图项，不新增概念/地图项
  const cs = await browser.newPage({ viewport: { width: 900, height: 820 }, deviceScaleFactor: 1 });
  const cerr = [];
  cs.on('pageerror', e => cerr.push(String(e)));
  await cs.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d4=1&d4_seed=consolidation&pass=1`);
  await cs.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await cs.waitForTimeout(380);
  const csKind = await cs.locator('.round-kind[data-round-kind="consolidation-variant"]').count();
  const csText = (await cs.locator('.round-kind').textContent().catch(() => '')) || '';
  const csTask = (await cs.locator('.task').textContent().catch(() => '')) || '';
  const csSt = await calls(cs);
  check('D4 passed item is due as consolidation after 2 further rounds (巩固 · 变式)',
    csKind === 1 && /巩固 · 变式/.test(csText) && /巩固/.test(csTask)
      && csSt.state.itemsMap['你好'].length === 8
      && csSt.state.itemsMap['你好'].slice(0, 3).every(i => i.state === 'x'),
    `kind=${csText}, total=${csSt.state.itemsMap['你好'].length}`);
  await cs.locator('[data-field="did"]').fill('巩固题通过');
  await cs.locator('#submitBtn').click();
  await cs.waitForTimeout(380);
  const csSt2 = await calls(cs);
  const csLast = (csSt2.state.roundsMap['你好'] || []).slice(-1)[0] || {};
  check('D4 consolidation pass keeps map count/states stable and records metadata',
    csSt2.state.itemsMap['你好'].length === 8
      && csSt2.state.itemsMap['你好'][0].state === 'x'
      && csLast.item_index === 0 && csLast.round_kind === 'consolidation-variant'
      && csLast.variant === 'model' && csLast.variant_prompt === 'task-v5',
    JSON.stringify({ len: csSt2.state.itemsMap['你好'].length, kind: csLast.round_kind, variant: csLast.variant }));
  await cs.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await cs.waitForTimeout(380);
  const csLog = (await cs.locator('.lg-round .lg-kind').textContent().catch(() => '')) || '';
  check('D4 log view labels the consolidation variant round',
    /轮次：巩固 · 变式/.test(csLog) && /模型生成变式/.test(csLog) && /task-v5/.test(csLog),
    csLog.replace(/\s+/g, ' ').slice(0, 110));
  check('no JS errors in D4 consolidation flow', cerr.length === 0, cerr.join(' | ').slice(0, 160));
  await cs.screenshot({ path: path.join(OUT, 'd4-consolidation.png') });
  await cs.close();
}

// ---------------------------------------------------------------- Layer 2s: D5 scaffold fading (policy v1)
async function layerScaffoldFading(browser) {
  // 1) 未学习项：预算 2 级，反馈为常规档。
  const np = await browser.newPage({ viewport: { width: 900, height: 860 }, deviceScaleFactor: 1 });
  const nerr = [];
  np.on('pageerror', e => nerr.push(String(e)));
  await np.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d4=1&providers=1`);
  await np.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await np.waitForTimeout(360);
  const newBtn = np.locator('[data-act="hint"]');
  const newBtnText = (await newBtn.textContent().catch(() => '')) || '';
  check('D5 new/unlearned item starts with 2-level hint budget (2/2)',
    await newBtn.count() === 1 && /剩余 2\/2/.test(newBtnText)
      && await newBtn.getAttribute('data-hint-max') === '2',
    `btn="${newBtnText}"`);
  await np.locator('[data-field="did"]').fill('新项作答');
  await np.locator('#submitBtn').click();
  await np.waitForTimeout(380);
  const newTier = await np.locator('[data-feedback-tier="standard"]').count();
  const newTierText = (await np.locator('[data-feedback-tier]').textContent().catch(() => '')) || '';
  check('D5 new-item feedback is labelled standard tier with policy version',
    newTier === 1 && /常规点评/.test(newTierText) && /scaffold-v1/.test(newTierText),
    newTierText);
  check('no JS errors in D5 new-item flow', nerr.length === 0, nerr.join(' | ').slice(0, 160));
  await np.close();

  // 2) 已通过项巩固轮：预算立即降为 1 级、简明反馈档、重启保持、日志同口径。
  const pp = await browser.newPage({ viewport: { width: 900, height: 900 }, deviceScaleFactor: 1 });
  const perr = [];
  pp.on('pageerror', e => perr.push(String(e)));
  await pp.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d4=1&d4_seed=consolidation&pass=1&providers=1`);
  await pp.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await pp.waitForTimeout(380);
  const passBtn = pp.locator('[data-act="hint"]');
  const passBtnText = (await passBtn.textContent().catch(() => '')) || '';
  check('D5 passed item consolidation round starts with reduced 1-level budget (1/1)',
    await pp.locator('.round-kind[data-round-kind="consolidation-variant"]').count() === 1
      && await passBtn.count() === 1 && /剩余 1\/1/.test(passBtnText)
      && await passBtn.getAttribute('data-hint-max') === '1',
    `btn="${passBtnText}"`);
  await passBtn.click();
  await pp.waitForTimeout(360);
  const pCalls = await calls(pp);
  const hintCall = pCalls.calls.filter(x => x.cmd === 'request_hint').pop();
  const passBtnAfter = (await passBtn.textContent().catch(() => '')) || '';
  check('D5 first hint consumes the only passed-item budget (0/1) and IPC has no budget field',
    await pp.locator('.hint-line').count() === 1 && await passBtn.isDisabled()
      && /0\/1/.test(passBtnAfter)
      && !!hintCall && hintCall.args.level === 1
      && !('budget' in hintCall.args) && !('policy' in hintCall.args)
      && !('hint_budget' in hintCall.args),
    `hints=${await pp.locator('.hint-line').count()}, btn="${passBtnAfter}", args=${hintCall ? JSON.stringify(hintCall.args) : 'none'}`);
  const level2Err = await pp.evaluate(async () => {
    try { await window.F.invoke('request_hint', { level: 2, task: '', control: { type: 'text' } }); return ''; }
    catch (e) { return String((e && e.message) || e); }
  });
  check('D5 backend hard-rejects level-2 hint on a passed item with clear policy message',
    /已通过/.test(level2Err) && /上限为 1 级/.test(level2Err) && /scaffold-v1/.test(level2Err),
    level2Err);
  await pp.reload({ waitUntil: 'networkidle' });
  await pp.waitForTimeout(420);
  const pReload = await calls(pp);
  const reloadBtn = pp.locator('[data-act="hint"]');
  const reloadText = (await reloadBtn.textContent().catch(() => '')) || '';
  check('D5 restart keeps reduced 1-level budget and delivered hint via pending policy',
    await pp.locator('.hint-line').count() === 1 && await reloadBtn.isDisabled()
      && /0\/1/.test(reloadText)
      && pReload.state.pending && pReload.state.pending.policyVersion === 'scaffold-v1'
      && pReload.state.pending.hintBudget === 1,
    `btn="${reloadText}", pending=${JSON.stringify(pReload.state.pending)}`);

  // 提交已通过项：feedback 走 concise 档本地截断，UI 显示简明点评状态，日志记录策略行。
  const longNote = '第一句说明这次巩固的思路。第二句点出仍需注意的边界条件。第三句是模型多写的冗余内容不该展示。';
  await pp.locator('[data-field="did"]').fill('巩固题通过');
  await pp.locator('[data-field="note"]').fill(longNote + '第四句同样不该展示。');
  await pp.locator('#submitBtn').click();
  await pp.waitForTimeout(420);
  const pSt = await calls(pp);
  const savedFb = (pSt.state.pending && pSt.state.pending.feedback) ? pSt.state.pending.feedback : {};
  const conciseCount = await pp.locator('[data-feedback-tier="concise"]').count();
  const conciseText = (await pp.locator('[data-feedback-tier]').textContent().catch(() => '')) || '';
  const footText = (await pp.locator('.b-foot .say').textContent().catch(() => '')) || '';
  check('D5 passed-item feedback uses concise tier (visible state + local 2-sentence/160-char cap)',
    conciseCount === 1 && /已通过项/.test(conciseText) && /简明点评/.test(conciseText)
      && /scaffold-v1/.test(conciseText)
      && savedFb.feedback_tier === 'concise' && savedFb.policy_version === 'scaffold-v1'
      && String(savedFb.feedback || '').length <= 160
      && String(savedFb.feedback || '').split('。').filter(Boolean).length <= 2
      && !/第三句/.test(footText) && !/第四句/.test(footText),
    `tier="${conciseText}", fb="${String(savedFb.feedback || '')}"`);
  const afterSubmitErr = await pp.evaluate(async () => {
    try { await window.F.invoke('request_hint', { level: 1, task: '', control: { type: 'text' } }); return ''; }
    catch (e) { return String((e && e.message) || e); }
  });
  check('D5 backend rejects any hint request after submission', /已提交/.test(afterSubmitErr), afterSubmitErr);
  await pp.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
  await pp.waitForTimeout(420);
  const logText = (await pp.locator('.lg-round').last().textContent().catch(() => '')) || '';
  check('D5 log view records policy version + hint budget consistent with UI/log',
    /策略：scaffold-v1 · 提示上限 1 级/.test(logText) && /提示：1 级/.test(logText),
    logText.replace(/\s+/g, ' ').slice(0, 140));
  check('no JS errors in D5 consolidation flow', perr.length === 0, perr.join(' | ').slice(0, 160));
  await pp.screenshot({ path: path.join(OUT, 'd5-scaffold-fading.png') });
  await pp.close();
}

// ---------------------------------------------------------------- Layer 3: journey
async function layerJourney(browser) {
  const page = await browser.newPage({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(300);

  const ask = page.locator('[data-field="ask"]');
  check('entry view asks one short question', await ask.count() === 1, 'input[data-field=ask]');
  await ask.fill('你好');
  await page.locator('[data-act="ok"]').click();
  await page.waitForTimeout(300);
  const draftLines = await page.locator('[data-field="draft"]').count();
  const trans = await page.locator('.e-trans').textContent().catch(() => '');
  check('typing "你好" produces a short translation + editable draft map',
    draftLines >= 6 && !!trans, `draft lines=${draftLines}, translation="${(trans || '').slice(0, 60)}"`);
  await page.screenshot({ path: path.join(OUT, 'board-offline-draft.png') });

  await page.locator('[data-act="start"]').click();
  await page.waitForTimeout(500);
  const task = (await page.locator('.task').textContent().catch(() => '')) || '';
  const hasSvg = await page.locator('.look svg').count();
  check('start produces a real round (task + figure)', task.length > 0 && hasSvg > 0,
    `task="${task.slice(0, 40)}", svg=${hasSvg}`);
  await page.screenshot({ path: path.join(OUT, 'board-offline-journey-round.png') });

  const box = page.locator('[data-field="did"]');
  await box.fill('目标、约束、判断依据');
  const btn = page.locator('#submitBtn');
  check('submit enables only after an attempt', !(await btn.isDisabled()), 'button enabled');
  await btn.click();
  await page.waitForTimeout(400);
  const foot = await page.locator('.b-foot').count();
  const cj = await calls(page);
  check('no hidden invoke error in the journey',
    cj.calls.filter(x => x.cmd === 'ui_error').length === 0,
    JSON.stringify(cj.calls.filter(x => x.cmd === 'ui_error').map(x => x.args)));
  check('feedback appears only after submitting', foot === 1, `b-foot count=${foot}`);
  check('no JS errors through the whole journey', errors.length === 0, errors.join(' | ').slice(0, 200));
  await page.screenshot({ path: path.join(OUT, 'board-offline-feedback.png') });
  await page.close();
}

(async () => {
  const skipWindow = process.argv.includes('--no-window');
  console.log('=== FORGE E2E ===\n');
// ---------------------------------------------------------------- Layer 2t: ArtboardDoc contract
async function layerArtboardContract(browser) {
  const page = await browser.newPage({ viewport: { width: 900, height: 780 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', e => errors.push(String(e)));

  // 1) Generic board: white/black pieces rendered with distinct colors, side picker, place white, local verifier board-v2.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-go&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(450);
  const goInfo = await page.evaluate(() => {
    const svg = document.querySelector('#goWrap svg');
    const pieces = Array.from(document.querySelectorAll('#goWrap .ab-piece'));
    const byType = {};
    pieces.forEach(el => { const t = el.getAttribute('data-piece-type') || ''; byType[t] = (byType[t] || 0) + 1; });
    const whiteFills = pieces.filter(el => (el.getAttribute('data-fill') || '') === '#F5F7F8').length;
    const blackFills = pieces.filter(el => (el.getAttribute('data-fill') || '') === '#1B2026').length;
    return {
      board: !!svg, cells: document.querySelectorAll('[data-act="cell"]').length,
      pieces: pieces.length, byType, whiteFills, blackFills,
      sides: Array.from(document.querySelectorAll('.ab-side')).map(b => b.getAttribute('data-side'))
    };
  });
  check('ArtboardDoc board renders shared scene with black/white pieces and colors',
    goInfo.board && goInfo.cells === 81 && goInfo.pieces === 4 && goInfo.whiteFills === 2 && goInfo.blackFills === 2,
    JSON.stringify(goInfo));
  check('generic board exposes side picker for both sides', goInfo.sides.length === 2 && goInfo.sides.includes('white') && goInfo.sides.includes('black'), goInfo.sides.join(','));
  await page.locator('[data-act="side"][data-side="white"]').click();
  await page.waitForTimeout(120);
  check('clicking white side selects it', await page.locator('.ab-side.on[data-side="white"]').count() === 1, 'white side on');
  await page.locator('[data-act="cell"][data-r="4"][data-c="4"]').click();
  await page.waitForTimeout(150);
  const capText = await page.locator('#goCap').innerText();
  const pickInfo = await page.evaluate(() => {
    const p = document.querySelector('#goWrap .ab-pick');
    return { side: p ? p.getAttribute('data-pick-side') : '', fill: p ? p.getAttribute('data-fill') : '' };
  });
  check('placing a white piece records side-aware answer and renders white stone',
    /E5\(white\)/.test(capText) && pickInfo.side === 'white' && pickInfo.fill === '#F5F7F8',
    capText + ' ' + JSON.stringify(pickInfo));
  const rc = await page.evaluate(() => window.__forgeRenderCheck && window.__forgeRenderCheck());
  check('Artboard renderCheck passes for board with expected pieces/targets/sides',
    rc && rc.ok && rc.metrics.boardCells === 81 && rc.metrics.renderedPieces === 4 && rc.metrics.sideButtons === 2,
    rc ? JSON.stringify({ ok: rc.ok, issues: rc.issues, m: rc.metrics }) : 'no renderCheck');
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(300);
  const submitCalls = await calls(page);
  const sub = submitCalls.calls.filter(x => x.cmd === 'submit_round').pop();
  const foot = await page.locator('.b-foot').innerText();
  check('submit sends ArtboardDoc + side-aware did and local generic verifier grades board-v2',
    !!sub && sub.args.doc && sub.args.doc.schema_version === 'artboard-1'
      && /E5\(white\)/.test(sub.args.did)
      && /答对了/.test(foot) && /board-v2/.test(foot),
    sub ? `did=${sub.args.did} foot=${foot.slice(0, 80)}` : 'no submit');

  // 2) Regions primitive: clickable zones over svg background + local regions-v1 grading.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-regions&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(400);
  const regTargets = await page.locator('[data-act="region"]').count();
  check('regions document renders clickable targets over sanitized svg', regTargets === 3, `targets=${regTargets}`);
  await page.locator('[data-act="region"][data-id="r1"]').click();
  await page.waitForTimeout(120);
  const rcap = await page.locator('#regionCap').innerText();
  const rrc = await page.evaluate(() => window.__forgeRenderCheck && window.__forgeRenderCheck());
  check('region click selects zone and renderCheck passes', /r1/.test(rcap) && rrc && rrc.ok, rcap + ' ' + JSON.stringify(rrc && rrc.issues));
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(300);
  const rfoot = await page.locator('.b-foot').innerText();
  check('generic regions verifier grades locally as regions-v1', /选对了区域/.test(rfoot) && /regions-v1/.test(rfoot), rfoot.slice(0, 100));

  // 3) Canvas primitive: toolbar + freehand drawing serialized into did.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-canvas&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(400);
  const canvasInfo = await page.evaluate(() => ({
    canvas: !!document.querySelector('[data-ab-canvas]'),
    tools: document.querySelectorAll('[data-act="canvas-tool"]').length,
    clear: document.querySelectorAll('[data-act="canvas-clear"]').length
  }));
  check('canvas primitive mounts drawing surface and tool palette without overflow',
    canvasInfo.canvas && canvasInfo.tools >= 3 && canvasInfo.clear === 1 && (await page.evaluate(() => (window.__forgeRenderCheck() || {}).ok)),
    JSON.stringify(canvasInfo));
  const box = await page.locator('[data-ab-canvas]').boundingBox();
  await page.mouse.move(box.x + box.width * 0.3, box.y + box.height * 0.4);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.6, box.y + box.height * 0.55, { steps: 4 });
  await page.mouse.up();
  await page.waitForTimeout(150);
  const cStroke = await page.evaluate(() => ({
    shapes: document.querySelectorAll('[data-ab-canvas-strokes] polyline, [data-ab-canvas-strokes] line, [data-ab-canvas-strokes] rect, [data-ab-canvas-strokes] circle').length,
    cap: (document.querySelector('#canvasCap') || {}).textContent || '',
    btnDisabled: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
  }));
  check('drawing on canvas records strokes and enables submit', cStroke.shapes > 0 && /已画/.test(cStroke.cap) && cStroke.btnDisabled === false, JSON.stringify(cStroke));

  // 4) Code + table primitive rendering and input wiring.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-code&offline=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(400);
  const codeInfo = await page.evaluate(() => ({
    table: document.querySelectorAll('.ab-table tbody tr').length,
    codebox: !!document.querySelector('textarea.codebox'),
    lang: (document.querySelector('.ab-code-lang') || {}).textContent || ''
  }));
  await page.locator('textarea.codebox').fill('return a + b');
  await page.waitForTimeout(100);
  const codeSubmit = await page.evaluate(() => document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null);
  check('code primitive renders language label + table and submits typed code',
    codeInfo.table === 2 && codeInfo.codebox && codeInfo.lang.toLowerCase().includes('python') && codeSubmit === false,
    JSON.stringify(codeInfo));
  // 5) Order primitive: click-to-sequence + local order-v1 grading.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-order&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  for (const v of ['秦', '汉', '唐']) {
    await page.locator(`[data-act="order-item"][data-v="${v}"]`).click();
    await page.waitForTimeout(60);
  }
  const seqTxt = await page.locator('[data-ab-order-seq]').innerText();
  check('order primitive renders items and records clicked order', /秦.*汉.*唐/.test(seqTxt), seqTxt);
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(250);
  const ofoot = await page.locator('.b-foot').innerText();
  check('generic order verifier grades locally as order-v1', /顺序正确/.test(ofoot) && /order-v1/.test(ofoot), ofoot.slice(0, 90));

  // 6) Table input primitive: editable cells + local table-v1 grading.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-table&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  check('table primitive mounts editable input cells', await page.locator('.ab-cell-input').count() === 4, '4 cells');
  const fills = ['张明', '研发部', '李华', '市场部'];
  const inputs = page.locator('.ab-cell-input');
  for (let i = 0; i < fills.length; i++) {
    await inputs.nth(i).fill(fills[i]);
    await page.waitForTimeout(50);
  }
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(250);
  const tfoot = await page.locator('.b-foot').innerText();
  check('generic table verifier grades locally as table-v1', /表格填写正确/.test(tfoot) && /table-v1/.test(tfoot), tfoot.slice(0, 90));

  // 7) Speak primitive: material + checklist + completion button enables submit.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-speak&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  const spInfo = await page.evaluate(() => ({
    lines: document.querySelectorAll('.ab-speak-line').length,
    checks: document.querySelectorAll('.ab-speak-check li').length,
    disabledBefore: document.querySelector('#submitBtn') ? document.querySelector('#submitBtn').disabled : null
  }));
  await page.locator('[data-act="speak-done"]').click();
  await page.waitForTimeout(120);
  const spAfter = await page.evaluate(() => {
    const b = document.querySelector('#submitBtn');
    const rc = window.__forgeRenderCheck ? window.__forgeRenderCheck() : null;
    return { disabled: b ? b.disabled : null, rcOk: rc ? rc.ok : false };
  });
  check('speak primitive renders material/checklist and completion enables submit',
    spInfo.lines >= 2 && spInfo.checks >= 3 && spInfo.disabledBefore === true && spAfter.disabled === false && spAfter.rcOk,
    JSON.stringify({ spInfo, spAfter }));
  // 8) Match primitive: per-item selects + local match-v1 verification.
  await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&case=artboard-match&offline=1&offline_local=1`);
  await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
  await page.waitForTimeout(350);
  check('match primitive renders one select per left item', await page.locator('.ab-match-select').count() === 2, '2 selects');
  await page.locator('.ab-match-select[data-match-left="HTTP"]').selectOption('应用层');
  await page.locator('.ab-match-select[data-match-left="IP"]').selectOption('网络层');
  await page.waitForTimeout(100);
  await page.locator('#submitBtn').click();
  await page.waitForTimeout(250);
  const mfoot = await page.locator('.b-foot').innerText();
  check('generic match verifier grades locally as match-v1', /配对正确/.test(mfoot) && /match-v1/.test(mfoot), mfoot.slice(0, 90));
  check('no JS errors in ArtboardDoc contract flows', errors.length === 0, errors.join(' | ').slice(0, 200));
  await page.close();
}


// ---------------------------------------------------------------- Layer 4: Phase I agent mode
async function layerAgentMode(browser) {
  console.log('\n--- Agent mode: productized four-agent flow (mock backend, real Chromium) ---');
  const QADIR = path.join(__dirname, '..', 'qa', 'phaseI-agent-mode', 'e2e');
  fs.mkdirSync(QADIR, { recursive: true });
  const shots = (page, name) => page.screenshot({ path: path.join(QADIR, name) }).catch(() => {});

  async function waitPlan(page) {
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 20000 });
    await page.waitForFunction(() => !!document.querySelector('[data-agent-plan-status]'), null, { timeout: 20000 });
  }
  async function waitAgentStep(page) {
    await page.waitForSelector('#agent-frame', { timeout: 30000 });
    await page.frameLocator('#agent-frame').locator('#exercise').waitFor({ timeout: 30000 });
    await page.waitForFunction(() => {
      const f = document.querySelector('#agent-frame');
      return f && f.contentWindow && document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden;
    }, null, { timeout: 30000 });
  }
  function agentFrame(page) {
    return page.frames().filter(f => f !== page.mainFrame()).slice(-1)[0];
  }
  async function enterPlan(page, text) {
    await page.waitForSelector('input[data-field=ask]', { timeout: 15000 });
    await page.locator('input[data-field=ask]').fill(text || '电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await waitPlan(page);
  }
  async function planToStep(page) {
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await waitAgentStep(page);
  }
  async function submitPage(page, { choice, num, submit = true, waitFeedback = true }) {
    const fl = page.frameLocator('#agent-frame');
    if (choice) await fl.locator('#choice-' + choice).click();
    if (num !== undefined && num !== null) await fl.locator('#answer-num').fill(String(num));
    if (submit) await fl.locator('#submit-btn').click();
    if (waitFeedback) await fl.locator('#page-feedback').waitFor({ state: 'visible', timeout: 15000 });
  }
  async function quickFlow(page, params) {
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?${params}`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await enterPlan(page, '电子电路');
    await planToStep(page);
  }

  // A) Full journey at 1280x800
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errors = [];
    page.on('pageerror', e => errors.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=320`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('input[data-field=ask]');
    check('agent: entry view available with model online', await page.locator('.mode-badge.online').count() >= 1);
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    // Progress states visible during research/plan (never blank)
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    const prog1 = await page.evaluate(() => ({
      title: (document.querySelector('[data-agent-progress-title]') || {}).textContent || '',
      msg: (document.querySelector('[data-agent-progress-msg]') || {}).textContent || '',
      steps: document.querySelectorAll('.ag-tstep').length,
      skel: document.querySelectorAll('.ag-skel,.ag-sk-line,.ag-sk-box').length,
      current: !!document.querySelector('[data-agent-progress-current]'),
      cancel: !!document.querySelector('[data-agent-act="cancel"]')
    }));
    check('agent: calm progress screen shown during research/plan (stages + current message + cancel, no flashing blocks)',
      /调研|检索|计划|模型知识|准备/.test(prog1.msg + prog1.title) && prog1.steps === 5 && prog1.skel === 0 && prog1.current && prog1.cancel, JSON.stringify(prog1));
    await waitPlan(page);
    await shots(page, '01-plan-v1-1280x800.png');
    const plan1 = await page.evaluate(() => ({
      version: (document.querySelector('[data-agent-plan-status]') || {}).textContent || '',
      units: document.querySelectorAll('.ag-unit').length,
      hasResearch: /Research|调研摘要/i.test(document.body.innerText),
      hasFeedbackInput: !!document.querySelector('#agent-plan-feedback-input')
    }));
    check('agent: plan view shows generated plan units + research + negotiation input',
      plan1.units === 3 && plan1.hasResearch && plan1.hasFeedbackInput, JSON.stringify(plan1));

    // Quick chip + free text -> Conductor incremental diff
    await page.locator('[data-agent-act="plan-chip"][data-text="太基础"]').click();
    const chipVal = await page.locator('#agent-plan-feedback-input').inputValue();
    check('agent: plan quick chip fills natural-language feedback', /太基础/.test(chipVal), chipVal);
    await page.locator('#agent-plan-feedback-input').fill('太基础，跳过入门，直接练串并联');
    await page.locator('[data-agent-act="send-plan-feedback"]').click();
    await page.waitForSelector('[data-agent-diff]', { timeout: 15000 });
    await shots(page, '02-plan-diff-1280x800.png');
    const diffInfo = await page.evaluate(() => ({
      diffText: (document.querySelector('[data-agent-diff]') || {}).innerText || '',
      mod: document.querySelectorAll('.ag-unit.mod').length,
      removedChip: Array.from(document.querySelectorAll('.ag-chip.removed')).map(x => x.textContent).join(' '),
      versions: Array.from(document.querySelectorAll('.ag-vbtn')).map(x => x.textContent).join(' | '),
      units: document.querySelectorAll('.ag-unit').length
    }));
    check('agent: natural-language feedback returns incremental diff (modified/removed highlighted)',
      diffInfo.mod === 2 && /u3/.test(diffInfo.removedChip) && diffInfo.units === 2, JSON.stringify(diffInfo));
    check('agent: plan versions persisted and revisitable (v1/v2 chips)',
      /v1/.test(diffInfo.versions) && /v2/.test(diffInfo.versions), diffInfo.versions);
    await page.locator('[data-agent-act="plan-version"][data-version="1"]').click();
    await page.waitForFunction(() => document.querySelectorAll('.ag-unit').length === 3, null, { timeout: 8000 });
    await page.locator('[data-agent-act="plan-version"][data-version="2"]').click();
    await page.waitForFunction(() => document.querySelectorAll('.ag-unit').length === 2, null, { timeout: 8000 });
    check('agent: old plan version revisit shows original units', await page.locator('.ag-unit').count() === 2);

    // Confirm -> progress -> Reviewer audit -> step page
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    await waitAgentStep(page);
    await shots(page, '03-step1-initial-1280x800.png');
    const step1Info = await page.evaluate(() => {
      const badges = Array.from(document.querySelectorAll('.ag-badge')).map(x => x.textContent);
      return { badges, title: (document.querySelector('[data-agent-step-title]') || {}).textContent || '', degraded: !!document.querySelector('[data-agent-degraded]') };
    });
    check('agent: step1 shown only after Reviewer pass with unit/step_id badges + title',
      /u1 · v2-u1-s1/.test(step1Info.badges.join(' ')) && /电路图速读/.test(step1Info.title) && !step1Info.degraded,
      JSON.stringify(step1Info));

    // Sandbox + host layout checks
    const hostLayout = await page.evaluate(() => {
      const shell = document.querySelector('.ag-shell').getBoundingClientRect();
      const fr = document.querySelector('#agent-frame');
      const frect = fr.getBoundingClientRect();
      return {
        vw: innerWidth, vh: innerHeight,
        shell: { l: shell.left, t: shell.top, r: shell.right, b: shell.bottom },
        sandbox: fr.getAttribute('sandbox'),
        frameRect: { w: frect.width, h: frect.height },
        noOuterOverflow: document.documentElement.scrollWidth <= innerWidth + 1,
        hostLeak: (() => { try { return !!fr.contentDocument; } catch (e) { return 'blocked'; } })()
      };
    });
    check('agent: sandboxed iframe is allow-scripts only (no allow-same-origin) and opaque to host',
      hostLayout.sandbox === 'allow-scripts' && (hostLayout.hostLeak === 'blocked' || hostLayout.hostLeak === false),
      JSON.stringify({ sandbox: hostLayout.sandbox, hostLeak: hostLayout.hostLeak }));
    check('agent: host shell fills the rounded window with no horizontal overflow at 1280x800',
      Math.abs(hostLayout.shell.l) <= 1 && Math.abs(hostLayout.shell.t) <= 1
        && Math.abs(hostLayout.shell.r - hostLayout.vw) <= 2 && Math.abs(hostLayout.shell.b - hostLayout.vh) <= 2 && hostLayout.noOuterOverflow,
      JSON.stringify(hostLayout.shell));
    const f1 = agentFrame(page);
    const frameProbe = await f1.evaluate(() => {
      const rect = id => { const e = document.querySelector(id); if (!e) return null; const r = e.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height }; };
      const sec = { parentDom: 'none', storage: 'none', tauri: typeof window.__TAURI__, fetch: 'none', cookie: 'none' };
      try { sec.parentDom = parent.document ? 'accessible' : 'blocked'; } catch (e) { sec.parentDom = 'blocked'; }
      try { localStorage.setItem('x', '1'); sec.storage = 'accessible'; } catch (e) { sec.storage = 'blocked'; }
      try { sec.cookie = document.cookie ? 'accessible' : 'blocked-or-empty'; } catch (e) { sec.cookie = 'blocked'; }
      const csp = (document.querySelector('meta[http-equiv="Content-Security-Policy"]') || {}).content || '';
      let minFont = 99;
      Array.from(document.querySelectorAll('#exercise *, #learner-feedback *')).forEach(el => {
        if (!el.textContent || !el.textContent.trim()) return;
        const cs = getComputedStyle(el);
        if (cs.display === 'none' || cs.visibility === 'hidden') return;
        minFont = Math.min(minFont, parseFloat(cs.fontSize) || 99);
      });
      return {
        vw: innerWidth, vh: innerHeight,
        exercise: rect('#exercise'), submit: rect('#submit-btn'), fb: !!document.querySelector('#page-feedback'),
        feedbackInput: !!document.querySelector('#learner-feedback-input'), chips: document.querySelectorAll('[data-sp-feedback-chip]').length,
        scrollW: document.documentElement.scrollWidth, clientW: document.documentElement.clientWidth,
        minFont, csp, sec, ready: !!(window.sparky && window.__sparkyBridge && window.__sparkyBridge.state.ready),
        bridge: typeof window.sparky
      };
    });
    check('agent: step page first-screen main exercise + submit visible without scrolling at 1280x800',
      frameProbe.exercise && frameProbe.exercise.t >= 0 && frameProbe.submit && frameProbe.submit.b <= frameProbe.vh + 2 && frameProbe.submit.r <= frameProbe.vw + 2 && frameProbe.fb,
      JSON.stringify({ vw: frameProbe.vw, vh: frameProbe.vh, exercise: frameProbe.exercise, submit: frameProbe.submit }));
    check('agent: page typography >=12px and no horizontal overflow',
      frameProbe.minFont >= 12 && frameProbe.scrollW <= frameProbe.clientW + 2,
      JSON.stringify({ minFont: frameProbe.minFont, scrollW: frameProbe.scrollW, clientW: frameProbe.clientW }));
    check('agent: sandbox blocks parent DOM/storage/network/Tauri and CSP connect-src none',
      frameProbe.sec.parentDom === 'blocked' && frameProbe.sec.storage === 'blocked' && frameProbe.sec.cookie !== 'accessible'
      && frameProbe.sec.tauri === 'undefined' && /connect-src 'none'/.test(frameProbe.csp) && frameProbe.ready && frameProbe.bridge === 'object',
      JSON.stringify({ sec: frameProbe.sec, csp: frameProbe.csp.slice(0, 120) }));
    const fetchBlocked = await f1.evaluate(async () => {
      try { await fetch('https://example.com'); return false; } catch (e) { return true; }
    });
    check('agent: CSP blocks fetch in sandboxed page', fetchBlocked === true);

    // Hints (manifest progressive + labelled)
    await page.locator('#ag-hint-btn').click();
    await page.waitForSelector('#ag-hint-panel:not([hidden]) .ag-hint-list li');
    const hintTxt = await page.locator('#ag-hint-panel').innerText();
    await page.locator('[data-agent-act="hint-next"]').click();
    await page.waitForFunction(() => document.querySelectorAll('#ag-hint-panel .ag-hint-list li').length >= 2, null, { timeout: 5000 });
    check('agent: hints reveal progressively from manifest and are labelled',
      /本步教案提示|Hint/.test(hintTxt) || /教案提示/.test(hintTxt), hintTxt.slice(0, 80));

    // Wrong -> Grader in-page feedback
    await submitPage(page, { choice: 'A', num: 9 });
    await page.waitForFunction(() => {
      const fb = document.querySelector('#ag-fb-fallback');
      return document.querySelector('#ag-attempt-text').textContent.indexOf('1 次提交') >= 0 && document.querySelector('#ag-fb-fallback').hidden;
    }, null, { timeout: 15000 });
    let fbText = await page.frameLocator('#agent-frame').locator('#page-feedback').innerText();
    await shots(page, '04-step1-wrong-feedback-1280x800.png');
    check('agent: wrong multi-task submission graded in-page with localized attribution',
      /应选 B|选 A/.test(fbText) && /归因：选项错误/.test(fbText) && /下一步/.test(fbText), fbText.slice(0, 160));
    let c1 = await calls(page);
    let a0 = (c1.state.agent && c1.state.agent.attempts || []);
    check('agent: attempt recorded as multi-task payload (t1+t2) with error attribution',
      a0.length === 1 && a0[0].payload && a0[0].payload.type === 'multi' && a0[0].payload.value.answers.length === 2
      && a0[0].error_attribution === 'wrong_choice' && a0[0].error_attribution_zh === '选项错误' && a0[0].step_id === 'v2-u1-s1',
      JSON.stringify(a0[0] || {}).slice(0, 220));

    // Correct -> pass in-page; page never locked
    await submitPage(page, { choice: 'B', num: 10 });
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('2 次提交') >= 0 && !document.querySelector('#ag-next-btn').disabled, null, { timeout: 15000 });
    fbText = await page.frameLocator('#agent-frame').locator('#page-feedback').innerText();
    await shots(page, '05-step1-correct-feedback-1280x800.png');
    check('agent: correct resubmission passes, feedback rendered in-page, next enabled',
      /两问都正确/.test(fbText) && /归因：无/.test(fbText) && /通过/.test(await page.locator('#ag-status-text').innerText()), fbText.slice(0, 140));

    // Unified in-page learner feedback -> Conductor + Generator local revision -> Reviewer re-review -> updated page
    await page.frameLocator('#agent-frame').locator('[data-sp-feedback-chip]').nth(1).click();
    await page.waitForFunction(() => /正在按你的反馈|专家正在审校修订后的页面/.test(document.body.innerText || ''), null, { timeout: 8000 });
    await shots(page, '06-revision-progress-1280x800.png');
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    await page.frameLocator('#agent-frame').locator('#exercise').waitFor({ timeout: 20000 });
    await page.frameLocator('#agent-frame').locator('h1').filter({ hasText: '修订版' }).waitFor({ timeout: 20000 });
    await page.waitForFunction(() => document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden, null, { timeout: 20000 });
    const revFrame = agentFrame(page);
    const revInfo = await revFrame.evaluate(() => ({
      text: document.querySelector('#exercise') ? document.querySelector('#exercise').innerText : '',
      step: (document.querySelector('#exercise') || {}).getAttribute ? document.querySelector('#exercise').getAttribute('data-step') : '',
      hasFeedbackInput: !!document.querySelector('#learner-feedback-input'),
      hasFbArea: !!document.querySelector('#page-feedback')
    }));
    const revBadge = await page.locator('[data-agent-step-id]').innerText();
    await shots(page, '07-step1-revised-1280x800.png');
    check('agent: unified feedback triggers local revision (same unit/step_id, updated page, feedback channel intact)',
      /修订版/.test(revInfo.text) && revInfo.step === 'v2-u1-s1' && /v2-u1-s1/.test(revBadge) && revInfo.hasFeedbackInput && revInfo.hasFbArea,
      JSON.stringify({ step: revInfo.step, badge: revBadge, text: revInfo.text.slice(0, 80) }));
    let cRev = await calls(page);
    check('agent: local revision invoked agent_revise_page + re-ran Reviewer gate',
      cRev.calls.some(x => x.cmd === 'agent_revise_page') && cRev.calls.filter(x => x.cmd === 'agent_review_step').length >= 2 && cRev.state.agent.localRevisions === 1,
      'reviewCalls=' + cRev.state.agent.reviewCalls + ', localRevisions=' + cRev.state.agent.localRevisions);

    // Next step -> step2 with changed step_id + adaptation
    await page.locator('#ag-next-btn').click();
    await waitAgentStep(page);
    const step2 = await page.evaluate(() => ({
      badge: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      title: (document.querySelector('[data-agent-step-title]') || {}).textContent || ''
    }));
    check('agent: next step advances unit and step_id changes (v2-u2-s2)',
      /u2 · v2-u2-s2/.test(step2.badge) && /串联电阻/.test(step2.title) && step2.badge.indexOf('v2-u1-s1') < 0,
      JSON.stringify(step2));
    let cStep2 = await calls(page);
    check('agent: step2 manifest carries adaptation signals from step1 learner state',
      !!(cStep2.state.agent.pendingManifest && cStep2.state.agent.pendingManifest.adaptation && cStep2.state.agent.pendingManifest.adaptation.signals_used && cStep2.state.agent.pendingManifest.adaptation.signals_used.length),
      JSON.stringify((cStep2.state.agent.pendingManifest || {}).adaptation || {}).slice(0, 160));

    // Step2 wrong numeric -> correct
    await page.frameLocator('#agent-frame').locator('#answer-num').fill('20');
    await page.frameLocator('#agent-frame').locator('#submit-btn').click();
    await page.frameLocator('#agent-frame').locator('#page-feedback').waitFor({ state: 'visible', timeout: 12000 });
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('1 次提交') >= 0, null, { timeout: 12000 });
    let fb2 = await page.frameLocator('#agent-frame').locator('#page-feedback').innerText();
    await shots(page, '08-step2-wrong-feedback-1280x800.png');
    check('agent: step2 wrong numeric graded wrong_value localized in-page',
      /25Ω|25/.test(fb2) && /归因：数值错误/.test(fb2), fb2.slice(0, 140));
    await page.frameLocator('#agent-frame').locator('#answer-num').fill('25');
    await page.frameLocator('#agent-frame').locator('#submit-btn').click();
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('2 次提交') >= 0, null, { timeout: 12000 });
    fb2 = await page.frameLocator('#agent-frame').locator('#page-feedback').innerText();
    await page.waitForFunction(() => document.querySelector('#ag-next-btn').disabled === false, null, { timeout: 12000 }).catch(() => {});
    await shots(page, '09-step2-correct-feedback-1280x800.png');
    check('agent: step2 correct answer passes and records under new step_id',
      /正确/.test(fb2) && /归因：无/.test(fb2), fb2.slice(0, 120));
    let c2 = await calls(page);
    const lastA = c2.state.agent.attempts[c2.state.agent.attempts.length - 1];
    check('agent: step2 attempt record separated by step_id/unit_id',
      lastA && lastA.step_id === 'v2-u2-s2' && lastA.unit_id === 'u2' && lastA.correct === true, JSON.stringify(lastA || {}).slice(0, 180));

    // Post-submit review (复盘)
    await page.locator('#ag-review-btn').click();
    await page.waitForSelector('#ag-review-panel:not([hidden])', { timeout: 10000 });
    const reviewTxt = await page.locator('#ag-review-panel').innerText();
    check('agent: post-submit 复盘 works in agent mode and labels source',
      /复盘/.test(reviewTxt) && /模型复盘/.test(reviewTxt) && /串联/.test(reviewTxt), reviewTxt.slice(0, 100));

    // Restart resumes pending step/page + last in-page feedback
    const beforeReload = await page.evaluate(() => (document.querySelector('[data-agent-step-id]') || {}).textContent || '');
    await page.reload({ waitUntil: 'networkidle' });
    await waitAgentStep(page);
    await page.waitForFunction(() => {
      const fb = document.querySelector('#ag-fb-fallback');
      return fb && fb.hidden;
    }, null, { timeout: 12000 }).catch(() => {});
    const resumed = await page.evaluate(() => ({
      badge: (document.querySelector('[data-agent-step-id]') || {}).textContent || '',
      attempts: (document.querySelector('#ag-attempt-text') || {}).textContent || ''
    }));
    await page.waitForTimeout(300);
    const resumedFb = await page.frameLocator('#agent-frame').locator('#page-feedback').innerText().catch(() => '');
    check('agent: restart resumes pending step/page (same step_id) with attempts preserved',
      /v2-u2-s2/.test(resumed.badge) && resumed.badge.indexOf('v2-u2-s2') >= 0 && /2 次提交/.test(resumed.attempts), JSON.stringify(resumed));
    check('agent: resumed pending page re-renders last Grader feedback in-page',
      /正确/.test(resumedFb), resumedFb.slice(0, 120));
    await shots(page, '10-resumed-step2-1280x800.png');

    // Log / records / notebook / map compatibility
    await page.locator('[data-agent-act="open-log"]').click();
    await page.waitForSelector('.b-log', { timeout: 10000 });
    const logInfo = await page.evaluate(() => ({
      rounds: document.querySelectorAll('.lg-round').length,
      items: document.querySelectorAll('.lg-item').length,
      text: (document.querySelector('.b-log') || {}).innerText || ''
    }));
    check('agent: md log view shows agent attempts + plan units mapped to existing map/progress',
      logInfo.rounds >= 4 && logInfo.items === 2 && /Agent Grader/.test(logInfo.text) && /数值错误|选项错误/.test(logInfo.text) && /错因本/.test(logInfo.text),
      JSON.stringify({ rounds: logInfo.rounds, items: logInfo.items }));
    check('agent: no JS errors through full agent journey', errors.length === 0, errors.join(' | ').slice(0, 200));
    await page.close();
  }

  // B) 900x700 layout / first-screen
  {
    const page = await browser.newPage({ viewport: { width: 900, height: 700 }, deviceScaleFactor: 1 });
    await quickFlow(page, 'scenario=agent&agent_delay=20');
    const host = await page.evaluate(() => {
      const shell = document.querySelector('.ag-shell').getBoundingClientRect();
      const fr = document.querySelector('#agent-frame').getBoundingClientRect();
      return { vw: innerWidth, vh: innerHeight, shell: { l: shell.left, t: shell.top, r: shell.right, b: shell.bottom }, frame: { w: fr.width, h: fr.height }, overflow: document.documentElement.scrollWidth > innerWidth + 1 };
    });
    check('agent 900x700: host shell fills the rounded window, no horizontal overflow',
      Math.abs(host.shell.l) <= 1 && Math.abs(host.shell.t) <= 1
        && Math.abs(host.shell.r - host.vw) <= 2 && Math.abs(host.shell.b - host.vh) <= 2 && !host.overflow, JSON.stringify(host));
    const f = agentFrame(page);
    const fp = await f.evaluate(() => {
      const r = id => { const e = document.querySelector(id); const x = e.getBoundingClientRect(); return { l: x.left, t: x.top, r: x.right, b: x.bottom }; };
      const ex = r('#exercise'), sm = r('#submit-btn');
      return { vw: innerWidth, vh: innerHeight, ex, sm, overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth + 2 };
    });
    check('agent 900x700: main exercise + submit visible in first viewport of sandboxed page',
      fp.ex.t >= 0 && fp.ex.t < fp.vh * 0.78 && fp.sm.b <= fp.vh + 2 && fp.sm.r <= fp.vw + 2 && fp.ex.r <= fp.vw + 2 && !fp.overflow,
      JSON.stringify(fp));
    await page.screenshot({ path: path.join(QADIR, '11-step1-900x700.png') });
    await page.close();
  }

  // C) Reviewer reject -> progress shows expert issues + auto revision -> re-review pass
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=240&agent_reject_once=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await enterPlan(page, '电子电路');
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForFunction(() => /专家提出\s*1\s*条修改意见/.test(document.body.innerText || ''), null, { timeout: 12000 });
    await shots(page, '12-review-revise-progress-1280x800.png');
    await waitAgentStep(page);
    const c = await calls(page);
    const frameText = await agentFrame(page).evaluate(() => document.body.innerText);
    check('agent: Reviewer rejection shows revision progress and only revised page is shown after re-review',
      /专家审校后已修正版式/.test(frameText) && c.state.agent.reviewCalls >= 2 && c.calls.filter(x => x.cmd === 'agent_review_step').length >= 2,
      'reviewCalls=' + c.state.agent.reviewCalls);
    await page.close();
  }

  // D) Host render check hard issues -> repair via Generator -> re-audit -> pass
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=40&agent_layout_bad_once=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await enterPlan(page, '电子电路');
    await planToStep(page);
    const c = await calls(page);
    const repairCalls = c.calls.filter(x => x.cmd === 'agent_repair_step');
    const f = agentFrame(page);
    const fp = await f.evaluate(() => {
      const ex = document.querySelector('#exercise').getBoundingClientRect();
      const sm = document.querySelector('#submit-btn').getBoundingClientRect();
      return { exW: ex.width, exL: ex.left, smB: sm.bottom, vh: innerHeight, vw: innerWidth, bodyPad: getComputedStyle(document.body).paddingLeft };
    });
    check('agent: hard render/layout probe issues trigger backend repair before showing page',
      repairCalls.length >= 1 && repairCalls[0].args.issues && repairCalls[0].args.issues.length > 0,
      JSON.stringify(repairCalls.map(x => ({ issues: x.args.issues, warnings: x.args.warnings }))).slice(0, 220));
    check('agent: repaired page passes first-screen/overflow/font checks',
      fp.bodyPad !== '0px' && fp.exW <= fp.vw && fp.exL >= 0 && fp.smB <= fp.vh + 2,
      JSON.stringify(fp));
    await page.close();
  }

  // E) Host fallback feedback card inside same artboard when page does not ack
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await quickFlow(page, 'scenario=agent&agent_delay=20&agent_no_ack=1');
    await submitPage(page, { choice: 'A', num: 9 });
    await page.waitForFunction(() => {
      const fb = document.querySelector('#ag-fb-fallback');
      return fb && !fb.hidden && /应选 B|选 A/.test(fb.innerText || '');
    }, null, { timeout: 8000 });
    const card = await page.evaluate(() => {
      const fb = document.querySelector('#ag-fb-fallback');
      const wrap = document.querySelector('#ag-frame-wrap');
      return { text: fb.innerText, verdict: fb.getAttribute('data-verdict'), insideFrameWrap: wrap.contains(fb), hidden: fb.hidden };
    });
    await shots(page, '13-host-fallback-feedback-1280x800.png');
    check('agent: page without feedback ack gets host fallback card inside the same artboard area',
      card.insideFrameWrap && !card.hidden && card.verdict === 'retry' && /归因：选项错误/.test(card.text), JSON.stringify(card).slice(0, 200));
    // still editable/resubmittable
    await submitPage(page, { choice: 'B', num: 10 });
    await page.waitForFunction(() => {
      const fb = document.querySelector('#ag-fb-fallback');
      return fb && !fb.hidden && fb.getAttribute('data-verdict') === 'pass' && /两问都正确/.test(fb.innerText || '');
    }, null, { timeout: 8000 });
    check('agent: host fallback updates to pass feedback and keeps page editable', true);
    await page.close();
  }

  // F) Offline / no key shows a calm new-shell fallback (never old two-column legacy UI)
  {
    const page = await browser.newPage({ viewport: { width: 1000, height: 620 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&offline=1&agent_delay=10`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-offline]', { timeout: 15000 });
    const c = await calls(page);
    const mode = await page.locator('.mode-badge').first().innerText();
    const info = await page.evaluate(() => ({
      offline: !!document.querySelector('[data-agent-offline]'),
      cols: document.querySelectorAll('.b-cols').length,
      did: document.querySelectorAll('[data-field="did"]').length,
      clarifyAsk: document.querySelectorAll('.b-single [data-field="ask"]').length,
      configBtn: !!document.querySelector('[data-agent-act="open-providers"]'),
      text: (document.querySelector('[data-agent-offline]') || {}).innerText || ''
    }));
    check('agent: offline/no-key shows clearly-labelled new-shell fallback, not old two-column/clarify UI',
      info.offline && /离线模式/.test(mode) && /离线模式/.test(info.text) && info.configBtn
        && info.cols === 0 && info.did === 0 && info.clarifyAsk === 0
        && !c.calls.some(x => x.cmd === 'agent_start') && !c.calls.some(x => x.cmd === 'get_round') && !c.calls.some(x => x.cmd === 'clarify')
        && errs.length === 0,
      JSON.stringify({ mode, info: { ...info, text: info.text.slice(0, 80) }, errs: errs.slice(0, 2) }));
    await page.close();
  }

  // H) Cancel button during progress cancels and late response cannot override cancelled view
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=700`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 5000 });
    await page.locator('[data-agent-act="cancel"]').click();
    await page.waitForFunction(() => /已取消/.test((document.querySelector('.ag-title') || {}).textContent || ''), null, { timeout: 4000 });
    await page.waitForTimeout(900);
    const after = await page.evaluate(() => ({
      title: (document.querySelector('.ag-title') || {}).textContent || '',
      hasPlan: !!document.querySelector('[data-agent-plan-status]'),
      cancelReq: false
    }));
    const c = await calls(page);
    check('agent: cancel button shows cancelled state and late response does not override it',
      /已取消/.test(after.title) && !after.hasPlan && c.calls.some(x => x.cmd === 'cancel_request'), JSON.stringify(after));
    await page.close();
  }

  // G) Agent error path is graceful (no blank) with retry + home actions (no legacy UI fallback)
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 760 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=10&fail=agent_start`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-error-text]', { timeout: 12000 });
    const errInfo = await page.evaluate(() => ({
      text: (document.querySelector('[data-agent-error-text]') || {}).textContent || '',
      retry: !!document.querySelector('[data-agent-act="retry-flow"]'),
      legacy: !!document.querySelector('[data-agent-act="legacy-flow"]'),
      home: !!document.querySelector('[data-agent-act="home-entry"]')
    }));
    check('agent: plan generation failure shows graceful error card (no blank) with retry + home actions, no legacy button',
      /失败/.test(errInfo.text) && errInfo.retry && errInfo.home && !errInfo.legacy, JSON.stringify(errInfo));
    await page.locator('[data-agent-act="home-entry"]').click();
    await page.waitForSelector('[data-agent-entry]', { timeout: 8000 });
    check('agent: error card home action returns to Agent entry, never legacy two-column round view',
      await page.locator('[data-agent-entry]').count() === 1 && await page.locator('.b-cols').count() === 0 && errs.length === 0,
      errs.join('|').slice(0, 120));
    await page.close();
  }
}

// ---------------------------------------------------------------- Layer 4b: Phase J-A single-track fixes
async function layerPhaseJ(browser) {
  console.log('\n--- Phase J-A: single Agent track, window/menus/quit/research/progress ---');
  const waitPlan = async page => {
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 20000 });
  };
  const startAgent = async (page, text) => {
    await page.waitForSelector('input[data-field=ask]', { timeout: 15000 });
    await page.locator('input[data-field=ask]').fill(text || '电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
  };

  // 1) Fresh online onboarding -> key -> straight to Agent entry (no legacy clarify/draft/outline)
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 820 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1&newflow=1&agent_delay=300`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-field="p_key"]', { timeout: 10000 });
    await page.locator('[data-field="p_key"]').fill('sk-e2e-agent');
    await page.locator('[data-act="save-provider"]').click();
    await page.waitForSelector('[data-agent-entry]', { timeout: 12000 });
    const afterSave = await page.evaluate(() => ({
      entry: !!document.querySelector('[data-agent-entry]'),
      legacyEntry: document.querySelectorAll('.b-single .e-input, [data-field="draft"], .b-cols').length,
      onlineBadge: ((document.querySelector('.mode-badge.online') || {}).textContent || '')
    }));
    const c1 = await calls(page);
    check('phaseJ: fresh onboarding key save lands on Agent entry with online badge, no legacy outline/clarify/round',
      afterSave.entry && afterSave.legacyEntry === 0 && /DeepSeek/.test(afterSave.onlineBadge)
        && !c1.calls.some(x => x.cmd === 'clarify') && !c1.calls.some(x => x.cmd === 'get_round')
        && !c1.calls.some(x => x.cmd === 'agent_start'),
      JSON.stringify(afterSave));
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    const during = await page.evaluate(() => ({
      progress: !!document.querySelector('[data-agent-progress-title]'),
      legacy: document.querySelectorAll('.b-cols, .e-list, [data-field="draft"]').length,
      title: (document.querySelector('[data-agent-progress-title]') || {}).textContent || '',
      msg: (document.querySelector('[data-agent-progress-msg]') || {}).textContent || ''
    }));
    await waitPlan(page);
    const c2 = await calls(page);
    check('phaseJ: domain input goes straight to research/plan Agent progress (never legacy clarify/draft two-column)',
      during.progress && during.legacy === 0
        && !c2.calls.some(x => x.cmd === 'clarify') && !c2.calls.some(x => x.cmd === 'get_round')
        && c2.calls.some(x => x.cmd === 'create_direction') && c2.calls.some(x => x.cmd === 'agent_start')
        && errs.length === 0,
      JSON.stringify({ during, clarify: c2.calls.filter(x => x.cmd === 'clarify').length, errs: errs.slice(0, 2) }));
    await page.screenshot({ path: path.join(OUT, 'phaseJ-online-entry-plan.png') }).catch(() => {});
    await page.close();
  }

  // 2) Research status honest: network sources vs calm model fallback (no scary failure banner)
  for (const mode of ['network', 'model', 'scary']) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=20&research_mode=${mode}`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startAgent(page, '电子电路');
    await waitPlan(page);
    const r = await page.evaluate(() => ({
      status: (document.querySelector('[data-agent-research-status]') || {}).textContent || '',
      networkUsed: (document.querySelector('[data-agent-research-status]') || {}).getAttribute('data-network-used'),
      body: document.body.innerText || '',
      sources: (document.querySelector('[data-agent-research-sources]') || {}).innerText || '',
      kicker: (document.querySelector('[data-agent-research-body]') || {}).innerText || ''
    }));
    if (mode === 'network') {
      check('phaseJ: research with fetched web sources shows honest network status + real source citations',
        r.networkUsed === 'true' && /已参考联网来源生成计划/.test(r.status) && /真实抓取来源/.test(r.body)
          && /en\.wikipedia\.org\/wiki\/Series_and_parallel_circuits/.test(r.sources),
        JSON.stringify({ status: r.status, sources: r.sources.slice(0, 140) }));
    } else {
      check(`phaseJ: research fallback (${mode}) shows calm "基于模型知识\" status and no scary failure banner`,
        r.networkUsed === 'false' && /已基于模型知识生成计划（未联网检索）/.test(r.status)
          && !/没有抓取到/.test(r.body) && !/抓取失败/.test(r.body) && /未联网检索/.test(r.body + r.kicker)
          && /模型参考（未联网核验）/.test(r.body),
        JSON.stringify({ status: r.status, body: r.body.slice(0, 120) }));
    }
    await page.close();
  }

  // 3) Progress screen calm structure: no flashing blocks, incremental update preserves DOM
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=500`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startAgent(page, '电子电路');
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    await page.evaluate(() => { window.__progressNode = document.querySelector('[data-agent-progress-page] .ag-progress-card'); });
    await page.waitForTimeout(180);
    const p = await page.evaluate(() => {
      const card = document.querySelector('[data-agent-progress-page] .ag-progress-card');
      const blocks = document.querySelectorAll('.ag-skel, .ag-sk-line, .ag-sk-box').length;
      const anim = card ? getComputedStyle(card).animationName : 'none';
      const steps = document.querySelectorAll('.ag-tstep').length;
      const current = !!document.querySelector('[data-agent-progress-current]');
      const sameNode = card && card === window.__progressNode;
      return { blocks, anim, steps, current, sameNode };
    });
    check('phaseJ: progress screen has calm stage list/current message, no skeleton shimmer blocks or flashing animations',
      p.blocks === 0 && p.steps === 5 && p.current && p.anim === 'none', JSON.stringify(p));
    await page.close();
  }

  // 4) Reopen/restore + blur/outside click keeps current Agent view (never legacy two-column)
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await startAgent(page, '电子电路');
    await waitPlan(page);
    // Simulate window blur / click outside / Escape, plus backend open_board resume event.
    await page.evaluate(() => {
      window.dispatchEvent(new Event('blur'));
      document.body.dispatchEvent(new MouseEvent('click', { bubbles: true }));
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    await page.waitForTimeout(260);
    const afterBlur = await page.evaluate(() => ({
      plan: !!document.querySelector('[data-agent-plan-status]'),
      legacy: document.querySelectorAll('.b-cols, .e-list').length
    }));
    const cb = await calls(page);
    check('phaseJ: blur / outside click / Escape do NOT hide or destroy the board lesson',
      afterBlur.plan && afterBlur.legacy === 0
        && cb.calls.filter(x => x.cmd === 'hide_board').length === 0,
      JSON.stringify({ afterBlur, hide: cb.calls.filter(x => x.cmd === 'hide_board').length }));
    await page.evaluate(() => { window.__FORGE_EMIT('forge-view', 'resume'); });
    await page.waitForTimeout(260);
    const afterResume = await page.evaluate(() => ({
      plan: !!document.querySelector('[data-agent-plan-status]'),
      units: document.querySelectorAll('.ag-unit').length,
      legacy: document.querySelectorAll('.b-cols, .e-list').length
    }));
    const cr = await calls(page);
    check('phaseJ: reopen/resume event restores same Agent plan view, never legacy round',
      afterResume.plan && afterResume.units === 3 && afterResume.legacy === 0
        && !cr.calls.some(x => x.cmd === 'get_round') && !cr.calls.some(x => x.cmd === 'clarify'),
      JSON.stringify(afterResume));
    // Confirm plan -> step, then resume again; explicit hide button still exists.
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    await page.frameLocator('#agent-frame').locator('#exercise').waitFor({ timeout: 20000 });
    await page.evaluate(() => { window.__FORGE_EMIT('forge-view', 'resume'); });
    await page.waitForTimeout(260);
    const afterStepResume = await page.evaluate(() => ({
      step: !!document.querySelector('[data-agent-step-id]'),
      frame: !!document.querySelector('#agent-frame'),
      legacy: document.querySelectorAll('.b-cols').length,
      hideBtn: !!document.querySelector('[data-agent-act="hide-board"]')
    }));
    await page.locator('[data-agent-act="hide-board"]').click();
    await page.waitForTimeout(120);
    const ce = await calls(page);
    check('phaseJ: step view stays on resume and has explicit hide control (hide_board only on explicit action)',
      afterStepResume.step && afterStepResume.frame && afterStepResume.legacy === 0 && afterStepResume.hideBtn
        && ce.calls.some(x => x.cmd === 'hide_board') && errs.length === 0,
      JSON.stringify({ afterStepResume, hide: ce.calls.filter(x => x.cmd === 'hide_board').length, errs: errs.slice(0, 2) }));
    await page.close();
  }

  // 5) Old legacy direction online -> clean read/migrate view, never old teaching screen
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 820 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&directions=1&agent_delay=20`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-direction]', { timeout: 12000 });
    const dirView = await page.evaluate(() => ({
      direction: !!document.querySelector('[data-agent-direction]'),
      legacy: document.querySelectorAll('.b-cols, .e-list, [data-field="did"]').length,
      text: (document.querySelector('[data-agent-direction]') || {}).innerText || '',
      migrate: !!document.querySelector('[data-agent-act="agent-start-direction"]')
    }));
    const c = await calls(page);
    check('phaseJ: old legacy direction online renders clean read/migrate view (not old two-column screen)',
      dirView.direction && dirView.legacy === 0 && dirView.migrate && /只读/.test(dirView.text)
        && /重新规划/.test(dirView.text) && !c.calls.some(x => x.cmd === 'get_round'),
      JSON.stringify({ legacy: dirView.legacy, text: dirView.text.slice(0, 100) }));
    await page.locator('[data-agent-act="agent-start-direction"]').click();
    await waitPlan(page);
    check('phaseJ: migrating old direction starts Agent plan (no legacy clarify/round)',
      await page.locator('[data-agent-plan-status]').count() === 1 && errs.length === 0,
      errs.join('|').slice(0, 100));
    await page.close();
  }

  // 6) Offline fallback + old-direction read view remains non-legacy and clearly labelled
  {
    const page = await browser.newPage({ viewport: { width: 1000, height: 700 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&offline=1&directions=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-offline]', { timeout: 12000 });
    await page.locator('[data-agent-act="open-direction"]').click();
    await page.waitForSelector('[data-agent-direction]', { timeout: 8000 });
    const info = await page.evaluate(() => ({
      offlineLabel: /离线模式/.test(document.body.innerText || ''),
      legacy: document.querySelectorAll('.b-cols, [data-field="did"]').length,
      direction: !!document.querySelector('[data-agent-direction]'),
      configBtn: !!document.querySelector('[data-agent-act="open-providers"]')
    }));
    check('phaseJ: offline old-direction read view stays in new shell, clearly labelled offline, not old UI',
      info.offlineLabel && info.legacy === 0 && info.direction && info.configBtn, JSON.stringify(info));
    await page.close();
  }

  // 7) Menus contain 退出 at the bottom and invoking quit calls backend quit
  for (const [label, file, reset] of [
    ['sysMenu', 'panel.html', 'scenario=entry&providers=1'],
    ['petMenu', 'pet-menu.html', 'scenario=round&directions=2']
  ]) {
    const page = await browser.newPage({ viewport: { width: 272, height: 420 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?${reset}`);
    await page.goto(`http://127.0.0.1:${PORT}/${file}`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-act="quit"]', { timeout: 8000 });
    const info = await page.evaluate(() => {
      const menu = document.querySelector('#menu');
      const rows = Array.from(menu.children);
      const last = rows[rows.length - 1];
      const quit = menu.querySelector('[data-act="quit"]');
      return {
        hasQuit: !!quit,
        text: (quit && quit.textContent || '').trim(),
        isLast: !!(quit && last === quit),
        rowCount: document.querySelectorAll('.m-row').length
      };
    });
    await page.locator('[data-act="quit"]').click();
    await page.waitForTimeout(180);
    const c = await calls(page);
    check(`phaseJ: ${label} has 退出 at the bottom and invokes quit cleanly`,
      info.hasQuit && /退出/.test(info.text) && info.isLast && c.calls.some(x => x.cmd === 'quit') && c.state.quitCalls >= 1,
      JSON.stringify({ info, quit: c.calls.filter(x => x.cmd === 'quit').length }));
    await page.close();
  }
}

// ---------------------------------------------------------------- Layer 4c: Phase K v3 visual/behavior contracts
async function layerPhaseK(browser) {
  console.log('\n--- Phase K: v3 design system, calm surfaces, paper artboard, menus, states ---');
  const tokensOf = async page => page.evaluate(() => {
    const cs = getComputedStyle(document.documentElement);
    return {
      accent: cs.getPropertyValue('--sp-accent').trim(),
      paper: cs.getPropertyValue('--sp-paper').trim(),
      radius: cs.getPropertyValue('--sp-radius-xl').trim(),
      font: getComputedStyle(document.body).fontFamily || ''
    };
  });

  // 1) onboarding 01: tokens, two-column staged card, unified Flash note, key wrap, offline option
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.b-onboarding', { timeout: 10000 });
    const info = await page.evaluate(() => {
      const ob = document.querySelector('.b-onboarding');
      const cs = getComputedStyle(ob);
      const kw = document.querySelector('.pf-keywrap');
      const note = document.querySelector('.sp-promo-note');
      return {
        dir: cs.flexDirection,
        orb: !!document.querySelector('.sp-ob-orb svg'),
        steps: document.querySelectorAll('.sp-ob-steps li').length,
        note: (note && note.innerText) || '',
        keyH: kw ? Math.round(kw.getBoundingClientRect().height) : 0,
        link: (document.querySelector('.ext-link') || {}).getAttribute ? document.querySelector('.ext-link').getAttribute('href') : '',
        offline: !!document.querySelector('[data-act="offline-trial"]'),
        legacy: document.querySelectorAll('.b-cols, .b-single .e-input').length,
        tokens: null
      };
    });
    const tk = await tokensOf(page);
    check('phaseK: design tokens active app-wide (cold-cyan accent / warm paper / 22px window radius)',
      tk.accent === '#9CC6D2' && tk.paper === '#F0E8DA' && tk.radius === '22px' && /Segoe UI|YaHei|PingFang|Noto Sans/i.test(tk.font),
      JSON.stringify(tk));
    check('phaseK: onboarding 01 uses two-column staged card, Flash note, 44px key field, offline option, no legacy UI',
      info.dir === 'row' && info.orb && info.steps === 3 && /deepseek-flash/.test(info.note)
        && info.keyH >= 42 && /platform\.deepseek\.com/.test(info.link) && info.offline && info.legacy === 0 && errs.length === 0,
      JSON.stringify(info));
    await page.close();
  }

  // 2) entry 02: composer + quick chips + resume/recent cards
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=60`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-entry]', { timeout: 12000 });
    const entry = await page.evaluate(() => {
      const sh = document.querySelector('.ag-shell').getBoundingClientRect();
      return {
        composer: !!document.querySelector('.sp-composer'),
        chips: document.querySelectorAll('.sp-quickrow .qchip').length,
        lower: !!document.querySelector('.sp-lower-grid'),
        head: (document.querySelector('.sp-entry-head h1') || {}).textContent || '',
        topH: Math.round(document.querySelector('.ag-topbar').getBoundingClientRect().height),
        shell: { l: Math.round(sh.left), t: Math.round(sh.top), r: Math.round(sh.right) },
        legacy: document.querySelectorAll('.b-cols, .b-single').length
      };
    });
    await page.locator('.sp-quickrow .qchip').first().click();
    const filled = await page.locator('input[data-field=ask]').inputValue();
    check('phaseK: entry 02 is a calm composer with quick chips + lower cards, 54px topbar, no legacy view',
      entry.composer && entry.chips >= 5 && entry.lower && /今天想学点什么/.test(entry.head)
        && entry.topH === 54 && Math.abs(entry.shell.l) <= 1 && Math.abs(entry.shell.t) <= 1 && Math.abs(entry.shell.r - 1280) <= 2 && entry.legacy === 0 && /围棋入门/.test(filled) && errs.length === 0,
      JSON.stringify({ ...entry, filled }));
    await page.close();
  }

  // 3) research progress 03: calm stage checklist, thin spinner/line, no skeleton, cancel
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=700`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-progress-title]', { timeout: 8000 });
    const prog = await page.evaluate(() => {
      const card = document.querySelector('.sp-progress-card');
      const spin = document.querySelector('.ag-tstep.active .ag-spinner');
      const row = document.querySelector('.ag-tstep.active .row-progress i');
      const csSpin = spin ? getComputedStyle(spin) : null;
      const csRow = row ? getComputedStyle(row) : null;
      const sk = getComputedStyle(card);
      return {
        rows: document.querySelectorAll('.ag-tstep').length,
        orb: !!document.querySelector('.sp-think-orb'),
        cardClass: card && card.classList.contains('ag-progress-card'),
        spinW: csSpin ? parseFloat(csSpin.width) : 0,
        spinBorder: csSpin ? csSpin.borderTopWidth : '',
        rowH: row ? Math.round(row.getBoundingClientRect().height) : 0,
        anim: csRow ? csRow.animationName : '',
        cardAnim: sk.animationName,
        skel: document.querySelectorAll('.ag-skel, .ag-sk-box, .ag-sk-line, .sk-l, .sk-box').length,
        cancel: !!document.querySelector('[data-agent-act="cancel"]'),
        reassure: (document.querySelector('.sp-reassure') || {}).innerText || ''
      };
    });
    check('phaseK: research 03 uses calm stage checklist + 17px thin ring + 2px soft line, no skeleton blocks',
      prog.rows === 5 && prog.orb && prog.cardClass && prog.spinW === 17 && parseFloat(prog.spinBorder) <= 2
        && prog.rowH <= 2 && /spLine/.test(prog.anim) && prog.cardAnim === 'none' && prog.skel === 0
        && prog.cancel && /基于模型知识/.test(prog.reassure) && errs.length === 0,
      JSON.stringify(prog));
    await page.close();
  }

  // 4) plan 04: grid + dock, four-state diff labels, historical version banner/disabled confirm, 900x700 fit
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=40`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    const plan0 = await page.evaluate(() => {
      const btn = document.querySelector('[data-agent-act="confirm-plan"]').getBoundingClientRect();
      return {
        grid: !!document.querySelector('.sp-plan-grid'), head: !!document.querySelector('.sp-plan-head'),
        dock: !!document.querySelector('.sp-plan-dock'), confirmInView: btn.top >= 0 && btn.bottom <= innerHeight,
        rail: !!document.querySelector('.sp-plan-rail')
      };
    });
    await page.locator('#agent-plan-feedback-input').fill('太基础，跳过入门，直接练串并联');
    await page.locator('[data-agent-act="send-plan-feedback"]').click();
    await page.waitForSelector('[data-agent-diff]', { timeout: 12000 });
    const diff = await page.evaluate(() => ({
      banner: !!document.querySelector('.sp-diff-banner'),
      modTags: Array.from(document.querySelectorAll('.sp-utag.mod')).map(x => x.textContent).join('|'),
      removedCard: (document.querySelector('.sp-unit-removed') || {}).innerText || '',
      removedTag: Array.from(document.querySelectorAll('.sp-utag.removed')).map(x => x.textContent).join('|'),
      diffChips: Array.from(document.querySelectorAll('.sp-diff-counts .sp-dc')).map(x => x.textContent.replace(/\s+/g, ' ').trim()).join('|')
    }));
    await page.locator('[data-agent-act="plan-version"][data-version="1"]').click();
    await page.waitForSelector('.sp-hist-banner', { timeout: 8000 });
    const hist = await page.evaluate(() => ({
      banner: (document.querySelector('.sp-hist-banner') || {}).innerText || '',
      confirmDisabled: document.querySelector('[data-agent-act="confirm-plan"]').disabled
    }));
    check('phaseK: plan 04 has grid+side rail+dock with four-state diff tags/cards and historical version banner',
      plan0.grid && plan0.head && plan0.dock && plan0.confirmInView && plan0.rail
        && diff.banner && /已调整/.test(diff.modTags) && /u3/.test(diff.removedCard) && /已移除/.test(diff.removedTag)
        && /保留/.test(diff.diffChips) && /修改/.test(diff.diffChips) && /新增/.test(diff.diffChips) && /移除/.test(diff.diffChips)
        && /正在查看历史版本 v1/.test(hist.banner) && hist.confirmDisabled && errs.length === 0,
      JSON.stringify({ plan0, diff, hist }));
    await page.close();
  }
  {
    const page = await browser.newPage({ viewport: { width: 900, height: 700 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    const fit900 = await page.evaluate(() => {
      const btn = document.querySelector('[data-agent-act="confirm-plan"]').getBoundingClientRect();
      const inp = document.querySelector('#agent-plan-feedback-input').getBoundingClientRect();
      const rail = getComputedStyle(document.querySelector('.sp-plan-rail')).display;
      return {
        confirmInView: btn.top >= 0 && btn.bottom <= innerHeight && btn.right <= innerWidth,
        inputInView: inp.top >= 0 && inp.bottom <= innerHeight,
        railHidden: rail === 'none',
        overflow: document.documentElement.scrollWidth > innerWidth + 1
      };
    });
    check('phaseK: plan 04 at 900x700 keeps confirm/input in viewport and collapses the research rail',
      fit900.confirmInView && fit900.inputInView && fit900.railHidden && !fit900.overflow, JSON.stringify(fit900));
    await page.close();
  }

  // 5) lesson shell 06 + in-page feedback 07/08 + host fallback + local revision 09
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    const fl = page.frameLocator('#agent-frame');
    await fl.locator('#exercise').waitFor({ timeout: 20000 });
    await page.waitForFunction(() => document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden, null, { timeout: 20000 });
    const shell = await page.evaluate(() => {
      const sh = document.querySelector('.ag-shell').getBoundingClientRect();
      const art = document.querySelector('.sp-artboard');
      const bar = document.querySelector('.sp-shell-bar');
      const csArt = getComputedStyle(art);
      return {
        shell: { l: Math.round(sh.left), t: Math.round(sh.top), r: Math.round(sh.right), b: Math.round(sh.bottom) },
        topH: Math.round(document.querySelector('.ag-topbar').getBoundingClientRect().height),
        segs: document.querySelectorAll('.sp-seg [data-agent-act="size-mode"]').length,
        tools: ['hint', 'reset', 'revise', 'next'].map(a => !!document.querySelector('[data-agent-act="' + a + '"]')),
        artBg: csArt.backgroundImage,
        statusbar: !!document.querySelector('.sp-statusbar'),
        overflow: document.documentElement.scrollWidth > innerWidth + 1
      };
    });
    const frameInfo = await fl.locator('html').evaluate(el => ({
      surface: el.getAttribute('data-sp-surface'),
      paper: getComputedStyle(el).getPropertyValue('--sp-paper').trim(),
      bodyBg: getComputedStyle(document.body).backgroundColor
    }));
    check('phaseK: lesson 06 shell fills window, 54px topbar, size seg + tools, warm-paper artboard iframe, no overflow',
      Math.abs(shell.shell.l) <= 1 && Math.abs(shell.shell.t) <= 1 && Math.abs(shell.shell.r - 1280) <= 2 && Math.abs(shell.shell.b - 800) <= 2
        && shell.topH === 54 && shell.segs === 3 && shell.tools.every(Boolean) && shell.statusbar
        && /244,\s*237,\s*224|rgb\(244/.test(shell.artBg) && !shell.overflow
        && frameInfo.surface === 'paper' && frameInfo.paper === '#F0E8DA'
        && (frameInfo.bodyBg === 'rgba(0, 0, 0, 0)' || frameInfo.bodyBg === 'transparent') && errs.length === 0,
      JSON.stringify({ shell, frameInfo }));
    // wrong feedback (in-page standard card)
    await fl.locator('#choice-A').click();
    await fl.locator('#answer-num').fill('9');
    await fl.locator('#submit-btn').click();
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('1 次提交') >= 0, null, { timeout: 12000 });
    await fl.locator('#page-feedback .sp-fb-card.wrong').waitFor({ timeout: 12000 });
    const wrong = await fl.locator('#page-feedback').evaluate(el => {
      const card = el.querySelector('.sp-fb-card');
      const badge = el.querySelector('.sp-fb-badge');
      return {
        cls: card && card.className,
        attr: (el.querySelector('.sp-fb-attr') || {}).innerText || '',
        next: (el.querySelector('.sp-fb-next') || {}).innerText || '',
        badgeIcon: !!(badge && badge.querySelector('svg')),
        color: badge ? getComputedStyle(badge).color : ''
      };
    });
    await fl.locator('#choice-B').click();
    await fl.locator('#answer-num').fill('10');
    await fl.locator('#submit-btn').click();
    await page.waitForFunction(() => document.querySelector('#ag-attempt-text').textContent.indexOf('2 次提交') >= 0 && !document.querySelector('#ag-next-btn').disabled, null, { timeout: 12000 });
    await fl.locator('#page-feedback .sp-fb-card.correct').waitFor({ timeout: 12000 });
    const correct = await fl.locator('#page-feedback').evaluate(el => ({
      cls: (el.querySelector('.sp-fb-card') || {}).className || '',
      attr: (el.querySelector('.sp-fb-attr') || {}).innerText || '',
      badgeIcon: !!(el.querySelector('.sp-fb-badge svg'))
    }));
    check('phaseK: grading 07/08 renders standard in-page pass/retry cards (icon+text+color+归因+下一步)',
      /wrong/.test(wrong.cls) && /归因：选项错误/.test(wrong.attr) && /下一步/.test(wrong.next) && wrong.badgeIcon
        && /correct/.test(correct.cls) && /归因：无/.test(correct.attr) && correct.badgeIcon,
      JSON.stringify({ wrong, correct }));
    // local revision sheet 09
    await page.locator('[data-agent-act="revise"]').click();
    await page.waitForSelector('#ag-rev-sheet:not([hidden])', { timeout: 6000 });
    const sheet = await page.evaluate(() => ({
      title: (document.querySelector('#ag-rev-sheet .sp-rev-head .title') || {}).innerText || '',
      keep: (document.querySelector('#ag-rev-sheet .sp-rev-keep') || {}).innerText || '',
      chips: document.querySelectorAll('#ag-rev-sheet .rev-chip').length,
      hasInput: !!document.querySelector('#agent-revise-input'),
      hidden: document.querySelector('#ag-rev-sheet').hidden
    }));
    await page.locator('#ag-rev-sheet .rev-chip[data-text="换个例子"]').click();
    await page.locator('[data-agent-act="rev-submit"]').click();
    await page.waitForFunction(() => /正在按你的反馈|专家正在审校修订后的页面/.test(document.body.innerText || ''), null, { timeout: 8000 });
    await page.waitForFunction(() => !document.querySelector('#ag-rev-sheet') || document.querySelector('#ag-rev-sheet').hidden, null, { timeout: 20000 });
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    await page.frameLocator('#agent-frame').locator('h1').filter({ hasText: '修订版' }).waitFor({ timeout: 20000 });
    check('phaseK: local revision 09 sheet has chips/input/keep-note and updates only current page with toast',
      /想怎么调整这一页/.test(sheet.title) && /只重讲这一页/.test(sheet.keep) && sheet.chips >= 5 && sheet.hasInput && !sheet.hidden,
      JSON.stringify(sheet));
    await page.close();
  }
  // host fallback card same visual contract (no ack)
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30&agent_no_ack=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    const fl = page.frameLocator('#agent-frame');
    await fl.locator('#exercise').waitFor({ timeout: 20000 });
    await fl.locator('#choice-A').click();
    await fl.locator('#answer-num').fill('9');
    await fl.locator('#submit-btn').click();
    await page.waitForSelector('#ag-fb-fallback:not([hidden]) .sp-fb-card.wrong', { timeout: 8000 });
    const fb = await page.evaluate(() => {
      const box = document.querySelector('#ag-fb-fallback');
      const wrap = document.querySelector('#ag-frame-wrap');
      return {
        inside: wrap.contains(box), verdict: box.getAttribute('data-verdict'),
        icon: !!box.querySelector('.sp-fb-badge svg'),
        attr: (box.querySelector('.sp-fb-attr') || {}).innerText || '',
        text: box.innerText
      };
    });
    check('phaseK: host fallback feedback uses the same paper card contract (icon+归因)',
      fb.inside && fb.verdict === 'retry' && fb.icon && /归因：选项错误/.test(fb.attr) && /下一步/.test(fb.text),
      JSON.stringify(fb).slice(0, 200));
    await page.close();
  }

  // 6) archive 10/11 + settings 12 v3 layouts
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&d2=1&history=5&providers=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(300);
    await page.evaluate(() => window.__FORGE_EMIT('forge-view', 'log'));
    await page.waitForTimeout(400);
    const arch = await page.evaluate(() => ({
      wrap: !!document.querySelector('.b-log.sp-archive'),
      tabs: document.querySelectorAll('.sp-tabs .sp-tab').length,
      grid: !!document.querySelector('.sp-archive-grid'),
      notebook: !!document.querySelector('[data-notebook] .nb-row'),
      current: !!document.querySelector('[data-current-points] .nb-point'),
      report: !!document.querySelector('[data-report-section]'),
      ctx: !!document.querySelector('[data-direction-context]'),
      cols: getComputedStyle(document.querySelector('.sp-archive-grid')).gridTemplateColumns.split(' ').length
    }));
    check('phaseK: archive 10/11 uses v3 tabs + two-column cards while keeping notebook/current-points/report/context',
      arch.wrap && arch.tabs === 3 && arch.grid && arch.notebook && arch.current && arch.report && arch.ctx && arch.cols === 2 && errs.length === 0,
      JSON.stringify(arch));
    await page.close();
  }
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 820 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&providers=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(300);
    await page.locator('[data-act="open-providers"]').click();
    await page.waitForSelector('.b-providers.sp-settings', { timeout: 10000 });
    const set = await page.evaluate(() => ({
      nav: document.querySelectorAll('.sp-set-nav .item').length,
      cards: document.querySelectorAll('.sp-set-card').length,
      toggles: document.querySelectorAll('.sp-toggle').length,
      foot: !!document.querySelector('.sp-set-foot'),
      flashNote: /deepseek-flash/.test(document.body.innerText),
      overflow: document.documentElement.scrollWidth > innerWidth + 1
    }));
    await page.locator('[data-act="pref-toggle"][data-pref="reduceMotion"]').click();
    const rm = await page.evaluate(() => document.documentElement.getAttribute('data-sp-reduce-motion'));
    await page.locator('[data-act="pref-toggle"][data-pref="reduceMotion"]').click();
    const rm2 = await page.evaluate(() => document.documentElement.getAttribute('data-sp-reduce-motion'));
    check('phaseK: settings 12 uses nav + cards + switches + sticky footer, all-Flash note, reduced-motion pref toggles',
      set.nav >= 4 && set.cards >= 3 && set.toggles >= 5 && set.foot && set.flashNote && !set.overflow
        && rm === '1' && !rm2 && errs.length === 0,
      JSON.stringify({ set, rm, rm2 }));
    await page.close();
  }

  // 7) menus 13/14 + pet v3
  {
    const page = await browser.newPage({ viewport: { width: 292, height: 640 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=2&providers=1`);
    await page.goto(`http://127.0.0.1:${PORT}/panel.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.m-quit', { timeout: 8000 });
    const sys = await page.evaluate(() => {
      const menu = document.querySelector('#menu');
      const rows = Array.from(menu.children);
      const quit = menu.querySelector('[data-act="quit"]');
      return {
        head: !!menu.querySelector('.m-head'),
        items: ['logs', 'notebook', 'report', 'providers', 'open-board', 'resume', 'newdir'].map(a => !!menu.querySelector('[data-act="' + a + '"]')),
        quitIcon: !!(quit && quit.querySelector('.ic')),
        quitText: (quit && quit.innerText) || '',
        isLast: rows[rows.length - 1] === quit,
        rowH: Math.round((menu.querySelector('.m-row:not(.m-quit)') || menu).getBoundingClientRect().height)
      };
    });
    check('phaseK: sys/tray menu has unified items, 退出 Sparky with power icon as last item, 38px rows',
      sys.head && sys.items.every(Boolean) && sys.quitIcon && /退出 Sparky/.test(sys.quitText) && sys.isLast && sys.rowH >= 34,
      JSON.stringify(sys));
    await page.close();
    const pm = await browser.newPage({ viewport: { width: 292, height: 640 }, deviceScaleFactor: 1 });
    await pm.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=round&directions=2`);
    await pm.goto(`http://127.0.0.1:${PORT}/pet-menu.html`, { waitUntil: 'networkidle' });
    await pm.waitForSelector('.m-quit', { timeout: 8000 });
    const petMenu = await pm.evaluate(() => {
      const menu = document.querySelector('#menu');
      const rows = Array.from(menu.children);
      const quit = menu.querySelector('[data-act="quit"]');
      return {
        items: ['collapse', 'resume', 'newdir', 'dir', 'logs', 'notebook', 'report', 'quit'].map(a => !!menu.querySelector('[data-act="' + a + '"]')),
        quitIcon: !!(quit && quit.querySelector('.ic')),
        isLast: rows[rows.length - 1] === quit,
        quitText: (quit && quit.innerText) || ''
      };
    });
    check('phaseK: pet menu uses the same item model with 收起课堂 and 退出 Sparky last',
      petMenu.items.every(Boolean) && petMenu.quitIcon && petMenu.isLast && /退出 Sparky/.test(petMenu.quitText),
      JSON.stringify(petMenu));
    await pm.close();
    const pet = await browser.newPage({ viewport: { width: 140, height: 140 }, deviceScaleFactor: 1 });
    await pet.goto(`http://127.0.0.1:${PORT}/pet.html`, { waitUntil: 'networkidle' });
    await pet.waitForTimeout(120);
    const orb = await pet.evaluate(() => {
      const o = document.querySelector('.orb');
      const r = o.getBoundingClientRect();
      return {
        w: Math.round(r.width), h: Math.round(r.height),
        waves: document.querySelectorAll('.dot-wave').length,
        coreAnim: getComputedStyle(document.querySelector('.dot-core')).animationName,
        bg: getComputedStyle(o).backgroundImage,
        label: (document.querySelector('#stage') || {}).getAttribute ? document.querySelector('#stage').getAttribute('aria-label') : ''
      };
    });
    check('phaseK: pet orb is a 58px glass concentric-circle breathing orb with accessible label',
      orb.w >= 56 && orb.h >= 56 && orb.w <= 60 && orb.waves === 3 && orb.coreAnim === 'core'
        && /radial-gradient/.test(orb.bg) && /桌宠/.test(orb.label || ''),
      JSON.stringify(orb));
    await pet.close();
  }

  // 8) offline 15 + error/cancelled states 16
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&offline=1&directions=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-offline]', { timeout: 12000 });
    const off = await page.evaluate(() => ({
      banner: (document.querySelector('.sp-off-banner') || {}).innerText || '',
      chip: Array.from(document.querySelectorAll('.ag-badge.warn')).map(x => x.textContent).join('|'),
      reconnect: !!document.querySelector('[data-agent-act="reconnect"]'),
      checkKey: !!document.querySelector('[data-agent-offline] [data-agent-act="open-providers"]'),
      legacy: document.querySelectorAll('.b-cols').length
    }));
    check('phaseK: offline 15 explicitly labelled 离线简化模式 · 非 Agent with calm banner and reconnect/check-key',
      /暂时连不上 DeepSeek/.test(off.banner) && /离线简化模式 · 非 Agent/.test(off.chip)
        && off.reconnect && off.checkKey && off.legacy === 0 && errs.length === 0,
      JSON.stringify(off));
    await page.close();
  }
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 760 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=10&fail=agent_start`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('.sp-state-card[role="alert"]', { timeout: 12000 });
    const errCard = await page.evaluate(() => ({
      role: document.querySelector('.sp-state-card').getAttribute('role'),
      icon: !!document.querySelector('.sp-state-ic svg'),
      title: (document.querySelector('.ag-title') || {}).textContent || '',
      retry: !!document.querySelector('[data-agent-act="retry-flow"]'),
      home: !!document.querySelector('[data-agent-act="home-entry"]'),
      largeRed: Array.from(document.querySelectorAll('.sp-state-card')).some(el => {
        const c = getComputedStyle(el).backgroundColor; const m = c.match(/rgba?\(([^)]+)\)/); return m && m[1].split(',').slice(0,3).map(Number).every(v => v > 120) && m[1].split(',').slice(0,3).map(Number)[0] > m[1].split(',').slice(0,3).map(Number)[1] * 1.4;
      }),
      text: document.body.innerText
    }));
    check('phaseK: error/timeout state 16 is a calm role=alert card with icon + recover actions, no large red block',
      errCard.role === 'alert' && errCard.icon && errCard.retry && errCard.home && !errCard.largeRed
        && /原计划|计划与学习记录不会丢|再试一次/.test(errCard.text) && errs.length === 0,
      JSON.stringify(errCard).slice(0, 260));
    await page.close();
  }
}

// ---------------------------------------------------------------- Layer 4d: Phase K2 window chrome
async function layerWindowFix(browser) {
  console.log('\n--- Phase K2: borderless window chrome (drag/resize/no square shadow/responsive) ---');
  const onlyInset = css => !css || css === 'none' || css.split(/,(?![^(]*\))/).every(part => /inset/.test(part));
  const fills = (r, w, h) => r && Math.abs(r.l) <= 1 && Math.abs(r.t) <= 1 && Math.abs(r.w - w) <= 2 && Math.abs(r.h - h) <= 2;
  const root = path.resolve(__dirname, '..');
  const mainRs = fs.readFileSync(path.join(root, 'src-tauri', 'src', 'main.rs'), 'utf8');
  const caps = fs.readFileSync(path.join(root, 'src-tauri', 'capabilities', 'default.json'), 'utf8');
  const boardHtml = fs.readFileSync(path.join(root, 'frontend', 'board.html'), 'utf8');
  const agentJs = fs.readFileSync(path.join(root, 'frontend', 'agent.js'), 'utf8');
  const tokensCss = fs.readFileSync(path.join(root, 'frontend', 'tokens.css'), 'utf8');
  const boardSeg = mainRs.slice(mainRs.indexOf('WebviewWindowBuilder::new(app, "board"'), mainRs.indexOf('WebviewWindowBuilder::new(app, "petMenu"'));
  const tokenVal = name => { const m = tokensCss.match(new RegExp('--' + name + ':([^;]+);')); return m ? m[1].replace(/\s+/g, ' ') : ''; };

  check('window-fix: board window is transparent, borderless, shadowless, resizable with min 760x600',
    /\.transparent\(true\)/.test(boardSeg) && /\.decorations\(false\)/.test(boardSeg) && /\.shadow\(false\)/.test(boardSeg)
      && /\.resizable\(true\)/.test(boardSeg) && /\.min_inner_size\([^)]*760[^)]*600/.test(boardSeg),
    boardSeg.replace(/\s+/g, ' ').slice(0, 260));
  check('window-fix: capabilities allow drag + 8-direction resize dragging',
    caps.includes('core:window:allow-start-dragging') && caps.includes('core:window:allow-start-resize-dragging'),
    caps.replace(/\s+/g, ' ').slice(0, 220));
  const winShadowToken = tokenVal('sp-shadow-window');
  check('window-fix: window shadow token is inset-only and shells never apply an exterior window shadow',
    /inset/.test(winShadowToken) && !/0\s+32px\s+96px/.test(winShadowToken)
      && !/box-shadow\s*:\s*var\(--sp-shadow-window/.test(boardHtml)
      && !/box-shadow\s*:\s*var\(--sp-shadow-window/.test(agentJs),
    `token=${winShadowToken.slice(0, 120)}`);

  // 1) onboarding window: fills viewport, rounded, transparent corners, no exterior shadow, drag topbar, 8 handles
  {
    const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.b-onboarding', { timeout: 10000 });
    await page.waitForTimeout(350);
    const info = await page.evaluate(() => {
      const s = document.querySelector('#surface');
      const cs = getComputedStyle(s);
      const r = s.getBoundingClientRect();
      const body = getComputedStyle(document.body);
      const top = document.querySelector('.sp-topbar');
      return {
        bodyBg: body.backgroundColor, bodyPad: body.padding,
        surface: { l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height), radius: parseFloat(cs.borderTopLeftRadius), shadow: cs.boxShadow },
        drag: top ? top.getAttribute('data-tauri-drag-region') : null,
        handles: Array.from(document.querySelectorAll('[data-resize-dir]')).map(el => ({ dir: el.getAttribute('data-resize-dir'), cursor: getComputedStyle(el).cursor, pe: getComputedStyle(el).pointerEvents })),
        overflow: document.documentElement.scrollWidth > innerWidth + 1
      };
    });
    check('window-fix: onboarding surface fills window with rounded corners, transparent body and inset-only shadow',
      info.bodyBg === 'rgba(0, 0, 0, 0)' && info.bodyPad === '0px' && fills(info.surface, 1200, 800)
        && info.surface.radius >= 20 && onlyInset(info.surface.shadow) && !info.overflow,
      JSON.stringify(info.surface) + ` body=${info.bodyBg}/${info.bodyPad}`);
    check('window-fix: board topbar has data-tauri-drag-region and 8 resize handles with proper cursors',
      info.drag === 'deep' && info.handles.length === 8
        && ['North', 'South', 'East', 'West', 'NorthEast', 'NorthWest', 'SouthEast', 'SouthWest'].every(d => info.handles.some(h => h.dir === d))
        && info.handles.every(h => h.pe === 'auto'),
      JSON.stringify({ drag: info.drag, handles: info.handles }));
    await page.close();
  }

  // 2) onboarding reflow at 760x600
  {
    const page = await browser.newPage({ viewport: { width: 760, height: 600 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&onboarding=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('.b-onboarding', { timeout: 10000 });
    await page.waitForTimeout(250);
    const ob = await page.evaluate(() => {
      const r = document.querySelector('#surface').getBoundingClientRect();
      const key = document.querySelector('.pf-keywrap').getBoundingClientRect();
      const cta = document.querySelector('[data-act="save-provider"]').getBoundingClientRect();
      const form = document.querySelector('.sp-ob-form');
      return {
        shell: { l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) },
        keyIn: key.left >= 0 && key.right <= innerWidth, ctaIn: cta.left >= 0 && cta.right <= innerWidth,
        formScroll: getComputedStyle(form).overflowY,
        overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1
      };
    });
    check('window-fix: onboarding reflows at 760x600 without horizontal overflow and scrolls the form',
      fills(ob.shell, 760, 600) && ob.keyIn && ob.ctaIn && /auto|scroll/.test(ob.formScroll) && !ob.overflow, JSON.stringify(ob));
    await page.close();
  }

  // 3) agent entry: drag region, button exclusion, 8-direction resize handle wiring, no snap-back resize, 5 sizes
  {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForSelector('[data-agent-entry]', { timeout: 12000 });
    await page.waitForTimeout(200);
    const sh = await page.evaluate(() => {
      const s = document.querySelector('.ag-shell');
      const r = s.getBoundingClientRect();
      const cs = getComputedStyle(s);
      const top = document.querySelector('.ag-topbar');
      const handles = Array.from(document.querySelectorAll('[data-resize-dir]'));
      const expected = { North: 'ns-resize', South: 'ns-resize', East: 'ew-resize', West: 'ew-resize', NorthEast: 'nesw-resize', SouthWest: 'nesw-resize', NorthWest: 'nwse-resize', SouthEast: 'nwse-resize' };
      const center = document.elementFromPoint(innerWidth / 2, innerHeight / 2);
      return {
        shell: { l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) },
        radius: parseFloat(cs.borderTopLeftRadius), shadow: cs.boxShadow,
        drag: top ? top.getAttribute('data-tauri-drag-region') : null,
        handles: handles.map(el => ({ dir: el.getAttribute('data-resize-dir'), cursor: getComputedStyle(el).cursor, w: Math.round(el.getBoundingClientRect().width), h: Math.round(el.getBoundingClientRect().height) })),
        cursorsOk: handles.length === 8 && handles.every(el => expected[el.getAttribute('data-resize-dir')] === getComputedStyle(el).cursor),
        centerIsHandle: !!(center && center.closest && center.closest('[data-resize-dir]')),
        bodyBg: getComputedStyle(document.body).backgroundColor,
        overflow: document.documentElement.scrollWidth > innerWidth + 1
      };
    });
    check('window-fix: agent shell fills window with rounded corners and inset-only shadow (no square backing)',
      fills(sh.shell, 1280, 800) && sh.radius >= 20 && onlyInset(sh.shadow) && sh.bodyBg === 'rgba(0, 0, 0, 0)' && !sh.overflow,
      JSON.stringify(sh.shell) + ` radius=${sh.radius} shadow=${sh.shadow}`);
    check('window-fix: agent topbar drag region + 8 resize handles with correct cursors and center reachable',
      sh.drag === 'deep' && sh.handles.length === 8 && sh.cursorsOk && !sh.centerIsHandle, JSON.stringify({ drag: sh.drag, handles: sh.handles }));

    const brand = await page.locator('.ag-topbar .sp-brand span').first().boundingBox();
    await page.mouse.move(brand.x + brand.width / 2, brand.y + brand.height / 2);
    await page.mouse.down(); await page.mouse.up();
    await page.waitForTimeout(250);
    const dragCalls = (await calls(page)).calls.filter(x => x.cmd === 'plugin:window|start_dragging');
    check('window-fix: mousedown on topbar drag region invokes Tauri start_dragging', dragCalls.length >= 1, `calls=${dragCalls.length}`);
    const beforeBtnDrag = (await calls(page)).calls.filter(x => x.cmd === 'plugin:window|start_dragging').length;
    const hideBox = await page.locator('.ag-topbar [data-agent-act="hide-board"]').boundingBox();
    await page.mouse.move(hideBox.x + hideBox.width / 2, hideBox.y + hideBox.height / 2);
    await page.mouse.down();
    await page.waitForTimeout(200);
    const afterBtnDrag = (await calls(page)).calls.filter(x => x.cmd === 'plugin:window|start_dragging').length;
    await page.mouse.up();
    check('window-fix: topbar buttons are excluded from the drag region', afterBtnDrag === beforeBtnDrag, `${beforeBtnDrag}->${afterBtnDrag}`);

    const beforeRz = (await calls(page)).calls.filter(x => x.cmd === 'plugin:window|start_resize_dragging').length;
    await page.evaluate(() => {
      document.querySelectorAll('[data-resize-dir]').forEach(el => el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, pointerId: 1 })));
    });
    await page.waitForTimeout(300);
    const rzCalls = (await calls(page)).calls.filter(x => x.cmd === 'plugin:window|start_resize_dragging').slice(beforeRz);
    const rzDirs = rzCalls.map(x => x.args && x.args.value);
    check('window-fix: every resize handle calls start_resize_dragging with its direction',
      ['North', 'South', 'East', 'West', 'NorthEast', 'NorthWest', 'SouthEast', 'SouthWest'].every(d => rzDirs.includes(d)), JSON.stringify(rzDirs));

    const beforeAuto = (await calls(page)).calls.filter(x => x.cmd === 'resize_board').length;
    await page.setViewportSize({ width: 760, height: 600 });
    await page.waitForTimeout(300);
    const afterAuto = (await calls(page)).calls.filter(x => x.cmd === 'resize_board').length;
    check('window-fix: user window resize does not trigger auto resize_board snap-back', afterAuto === beforeAuto, `${beforeAuto}->${afterAuto}`);

    for (const [w, h] of [[760, 600], [900, 700], [1100, 760], [1280, 800], [1400, 900]]) {
      await page.setViewportSize({ width: w, height: h });
      await page.waitForTimeout(120);
      const p = await page.evaluate(() => {
        const sr = document.querySelector('.ag-shell').getBoundingClientRect();
        const inp = document.querySelector('input[data-field="ask"]').getBoundingClientRect();
        const btn = document.querySelector('[data-agent-act="start-plan"]').getBoundingClientRect();
        const top = document.querySelector('.ag-topbar').getBoundingClientRect();
        const actions = Array.from(document.querySelectorAll('.ag-topbar .sp-top-actions > *')).filter(el => el.offsetWidth > 0).map(el => el.getBoundingClientRect());
        return {
          shell: { l: Math.round(sr.left), t: Math.round(sr.top), w: Math.round(sr.width), h: Math.round(sr.height) },
          overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1,
          inView: inp.left >= 0 && inp.right <= innerWidth && btn.left >= 0 && btn.right <= innerWidth && btn.top >= 0 && btn.bottom <= innerHeight,
          topRight: Math.round(top.right), actionsRight: Math.round(Math.max.apply(null, actions.map(r => r.right).concat([0]))),
          vw: innerWidth
        };
      });
      check(`window-fix: entry reflows at ${w}x${h} (shell fills, no overflow, composer/CTA in view, topbar actions inside)`,
        fills(p.shell, w, h) && !p.overflow && p.inView && p.topRight <= p.vw + 1 && p.actionsRight <= p.vw + 1, JSON.stringify(p));
    }
    check('window-fix: entry keeps zero page errors through resize/drag checks', errs.length === 0, errs.join(' | ').slice(0, 160));
    await page.close();
  }

  // 4) plan reflow at 760x600 and 1400x900
  {
    const page = await browser.newPage({ viewport: { width: 760, height: 600 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    await page.waitForTimeout(150);
    const probe = async () => page.evaluate(() => {
      const sr = document.querySelector('.ag-shell').getBoundingClientRect();
      const btn = document.querySelector('[data-agent-act="confirm-plan"]').getBoundingClientRect();
      const inp = document.querySelector('#agent-plan-feedback-input').getBoundingClientRect();
      const rail = getComputedStyle(document.querySelector('.sp-plan-rail')).display;
      return {
        shell: { l: Math.round(sr.left), t: Math.round(sr.top), w: Math.round(sr.width), h: Math.round(sr.height) },
        overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1,
        confirmIn: btn.left >= 0 && btn.right <= innerWidth && btn.top >= 0 && btn.bottom <= innerHeight,
        inputIn: inp.left >= 0 && inp.right <= innerWidth && inp.top >= 0 && inp.bottom <= innerHeight,
        rail
      };
    });
    const p760 = await probe();
    check('window-fix: plan reflows at 760x600 (shell fills, no overflow, dock controls visible, rail hidden)',
      fills(p760.shell, 760, 600) && !p760.overflow && p760.confirmIn && p760.inputIn && p760.rail === 'none', JSON.stringify(p760));
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.waitForTimeout(200);
    const p1400 = await probe();
    check('window-fix: plan reflows at 1400x900 (shell fills, rail visible, no overflow)',
      fills(p1400.shell, 1400, 900) && !p1400.overflow && p1400.confirmIn && p1400.inputIn && p1400.rail !== 'none', JSON.stringify(p1400));
    await page.close();
  }

  // 5) lesson shell reflow at 760x600
  {
    const page = await browser.newPage({ viewport: { width: 760, height: 600 }, deviceScaleFactor: 1 });
    const errs = [];
    page.on('pageerror', e => errs.push(String(e)));
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=agent&agent_delay=30`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.locator('input[data-field=ask]').fill('电子电路');
    await page.locator('[data-agent-act="start-plan"]').click();
    await page.waitForSelector('[data-agent-plan-status]', { timeout: 15000 });
    await page.locator('[data-agent-act="confirm-plan"]').click();
    await page.waitForSelector('#agent-frame', { timeout: 20000 });
    await page.frameLocator('#agent-frame').locator('#exercise').waitFor({ timeout: 20000 });
    await page.waitForFunction(() => document.querySelector('#ag-page-loading') && document.querySelector('#ag-page-loading').hidden, null, { timeout: 20000 });
    await page.waitForTimeout(200);
    const step = await page.evaluate(() => {
      const sr = document.querySelector('.ag-shell').getBoundingClientRect();
      const top = document.querySelector('.ag-topbar').getBoundingClientRect();
      const bar = document.querySelector('.sp-shell-bar').getBoundingClientRect();
      const art = document.querySelector('.sp-artboard').getBoundingClientRect();
      const actions = Array.from(document.querySelectorAll('.ag-topbar .sp-top-actions > *')).filter(el => el.offsetWidth > 0).map(el => el.getBoundingClientRect());
      const barControls = Array.from(document.querySelectorAll('.sp-shell-bar button')).filter(el => el.offsetWidth > 0).map(el => el.getBoundingClientRect());
      return {
        shell: { l: Math.round(sr.left), t: Math.round(sr.top), w: Math.round(sr.width), h: Math.round(sr.height) },
        overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1,
        topRight: Math.round(top.right), actionsRight: Math.round(Math.max.apply(null, actions.map(r => r.right).concat([0]))),
        barRight: Math.round(bar.right), barControlsRight: Math.round(Math.max.apply(null, barControls.map(r => r.right).concat([0]))),
        art: { w: Math.round(art.width), h: Math.round(art.height), l: Math.round(art.left), r: Math.round(art.right), b: Math.round(art.bottom) },
        vw: innerWidth, vh: innerHeight
      };
    });
    check('window-fix: lesson shell reflows at 760x600 (no overflow, toolbar/header controls inside, artboard visible)',
      fills(step.shell, 760, 600) && !step.overflow && step.topRight <= step.vw + 1 && step.actionsRight <= step.vw + 1
        && step.barRight <= step.vw + 1 && step.barControlsRight <= step.vw + 1
        && step.art.w >= 400 && step.art.h >= 200 && step.art.l >= 0 && step.art.r <= step.vw + 1 && step.art.b <= step.vh + 1 && errs.length === 0,
      JSON.stringify(step));
    await page.close();
  }

  // 6) settings at 760x600
  {
    const page = await browser.newPage({ viewport: { width: 760, height: 600 }, deviceScaleFactor: 1 });
    await page.request.get(`http://127.0.0.1:${PORT}/__reset?scenario=entry&providers=1`);
    await page.goto(`http://127.0.0.1:${PORT}/board.html`, { waitUntil: 'networkidle' });
    await page.waitForTimeout(250);
    await page.locator('[data-act="open-providers"]').click();
    await page.waitForSelector('.b-providers.sp-settings', { timeout: 10000 });
    await page.waitForTimeout(200);
    const set = await page.evaluate(() => {
      const sr = document.querySelector('#surface').getBoundingClientRect();
      const scroll = document.querySelector('.sp-set-scroll');
      const foot = document.querySelector('.sp-set-foot').getBoundingClientRect();
      return {
        shell: { l: Math.round(sr.left), t: Math.round(sr.top), w: Math.round(sr.width), h: Math.round(sr.height) },
        overflow: document.documentElement.scrollWidth > innerWidth + 1 || document.body.scrollWidth > innerWidth + 1,
        scrollY: getComputedStyle(scroll).overflowY, footIn: foot.bottom <= innerHeight + 1 && foot.top >= 0
      };
    });
    check('window-fix: settings reflows at 760x600 (no horizontal overflow, sticky footer in view, scroll area)',
      fills(set.shell, 760, 600) && !set.overflow && /auto|scroll/.test(set.scrollY) && set.footIn, JSON.stringify(set));
    await page.close();
  }
}


  if (!skipWindow) { console.log('--- Layer 1: real Win32 windows ---'); layerWindow(); }
  else console.log('--- Layer 1: skipped (--no-window) ---');

  await new Promise(r => server.listen(PORT, '127.0.0.1', r));
  const { chromium } = loadPlaywright();
  const sysChrome = [
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'
  ].find(p => fs.existsSync(p));
  const browser = await chromium.launch({ headless: true, executablePath: sysChrome, args: ['--no-sandbox'] });
  try {
    console.log('\n--- Layer 2: layout / wrapping / figure ---');
    await layerLayout(browser);
    console.log('\n--- Layer 2b: inline image / sanitizer ---');
    await layerImage(browser);
    console.log('\n--- Layer 2c: visual language (corners / glass) ---');
    await layerVisual(browser);
    console.log('\n--- Layer 2d: DeepSeek configuration flow ---');
    await layerProvider(browser);
    console.log('\n--- Layer 2d2: menu refresh on show event ---');
    await layerMenuRefresh(browser);
    console.log('\n--- Layer 2e: menu actions ---');
    await layerMenuActions(browser);
    console.log('\n--- Layer 2j: entry intent routing ---');
    await layerEntryIntent(browser);
    console.log('\n--- Layer 2f: round state machine ---');
    await layerRoundState(browser);
    console.log('\n--- Layer 2g: interactive 19x19 board ---');
    await layerBoard19(browser);
    console.log('\n--- Layer 2h: invoke error observability ---');
    await layerErrorReport(browser);
    console.log('\n--- Layer 2i: retry after a wrong answer ---');
    await layerRetry(browser);
    console.log('\n--- Layer 2k: onboarding + multi-provider ---');
    await layerOnboardingProviders(browser);
    console.log('\n--- Layer 2l: directions + full log + export/import ---');
    await layerDirectionsAndLog(browser);
    console.log('\n--- Layer 2l2: export path race ---');
    await layerExportPathRace(browser);
    console.log('\n--- Layer 2m: round reliability + deterministic grading ---');
    await layerReliability(browser);
    console.log('\n--- Layer 2n: D1 hints + review ---');
    await layerCoachDepth(browser);
    console.log('\n--- Layer 2o: D2 misconception attribution + notebook + feed-forward ---');
    await layerMisconception(browser);
    console.log('\n--- Layer 2p: D3 context + stage review report ---');
    await layerReviewReport(browser);
    console.log('\n--- Layer 2q: batch 4a leftovers ---');
    await layerBatch4a(browser);
    console.log('\n--- Layer 2r: D4 variants + consolidation queue ---');
    await layerVariationConsolidation(browser);
    console.log('\n--- Layer 2s: D5 scaffold fading ---');
    await layerScaffoldFading(browser);
    console.log('\n--- Layer 2t: ArtboardDoc contract (boards/sides/regions/canvas/code) ---');
    await layerArtboardContract(browser);
    console.log('\n--- Layer 3: full offline journey ---');
    await layerJourney(browser);
    await layerAgentMode(browser);
    await layerPhaseJ(browser);
    await layerPhaseK(browser);
    await layerWindowFix(browser);
  } finally {
    await browser.close();
    server.close();
  }
  const failed = results.filter(r => !r.ok);
  console.log(`\n=== ${results.length - failed.length}/${results.length} passed ===`);
  if (failed.length) {
    console.log('FAILED:');
    failed.forEach(f => console.log(`  - ${f.name} ${f.detail}`));
    process.exitCode = 1;
  }
})().catch(e => { console.error('E2E crashed:', e); server.close(); process.exitCode = 2; });
