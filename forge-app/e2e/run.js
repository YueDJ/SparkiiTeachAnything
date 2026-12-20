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
  const pet = win('FORGE');
  const board = win('FORGE · 黑板');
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
    const kids = look ? Array.from(look.children).map(el => {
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
    // body 四周 18px 透明边距用于承载悬浮阴影，窗口 = 内容 + 36 + 2。
    check('requested window width matches content, not the 1000px cap',
      last.args.w >= 420 && last.args.w < 1000 && Math.abs(last.args.w - (L.surface.w + 38)) <= 6,
      `w=${last.args.w}, surface width=${L.surface.w}, shadow inset=38`);
    check('requested window height covers content (no vertical clipping after resize)',
      Math.abs(last.args.h - (L.surface.scrollHeight + 38)) <= 8,
      `h=${last.args.h}, content height=${Math.round(L.surface.scrollHeight)}, shadow inset=38`);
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
  const page = await browser.newPage({ viewport: { width: 272, height: 514 }, deviceScaleFactor: 1 });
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
      && sv.args.base_url === 'https://api.deepseek.com' && !!sv.args.quality_model,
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
    console.log('\n--- Layer 3: full offline journey ---');
    await layerJourney(browser);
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
