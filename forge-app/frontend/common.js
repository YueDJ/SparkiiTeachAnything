/* FORGE 前端共用小工具：pet.html / pet-menu.html / panel.html / board.html 共用
   v3 design system: tokens live in tokens.css (linked before common.js). Legacy variable
   aliases are kept so older views continue to read --surface/--line/--accent etc. */
(function () {
  'use strict';

  var css = [
    ':root{',
    '  --surface:var(--sp-surface,rgba(17,24,31,.82));',
    '  --menu-surface:rgba(16,22,29,.92);',
    '  --line:var(--sp-line,rgba(196,212,224,.10));',
    '  --line-strong:var(--sp-line-strong,rgba(196,212,224,.20));',
    '  --text:var(--sp-text,#E6EDF2);',
    '  --muted:var(--sp-muted,#8E9CA9);',
    '  --accent:var(--sp-accent,#9CC6D2);',
    '  --cell:rgba(196,212,224,.18);',
    '  --radius:22px;',
    '  --radius-sm:11px;',
    '  --edge:inset 0 0 0 1px rgba(226,240,250,.075);',
    '  --hi:inset 0 1px 0 rgba(255,255,255,.075);',
    '  --shadow:inset 0 -18px 36px rgba(0,0,0,.10);',
    '  --glass:radial-gradient(120% 90% at 86% -12%, rgba(156,198,210,.09), transparent 62%),',
    '           linear-gradient(180deg, rgba(255,255,255,.045), rgba(255,255,255,0) 160px);',
    '  --board-bg:var(--sp-board-bg,#D8B98C); --board-bg-2:var(--sp-board-bg-2,#C7A377);',
    '  --board-line:var(--sp-board-line,#5A4836); --board-coord:var(--sp-board-coord,#6B5742);',
    '  --ink:var(--sp-ink,#1B2026); --ink-hi:#58616D; --chalk:var(--sp-chalk,#F5F7F8); --chalk-sh:var(--sp-chalk-soft,#C4CBD2);',
    '  --mark:var(--sp-accent,#9CC6D2); --warm:var(--sp-warn,#E8A15D); --pass:var(--sp-pass,#8FC7A8);',
    '  --retry:var(--sp-warn,#E8A15D); --danger:var(--sp-danger,#E07A7A);',
    '}',
    'html,body{margin:0;padding:0;background:transparent;}',
    'body{color:var(--text);font-size:14px;font-weight:400;letter-spacing:.012em;font-variant-numeric:tabular-nums;',
    '  font-family:var(--sp-font,"Segoe UI Variable Text","Segoe UI","Microsoft YaHei UI","Microsoft YaHei","PingFang SC","Noto Sans CJK SC",system-ui,sans-serif);',
    '  -webkit-font-smoothing:antialiased;text-rendering:optimizeLegibility;}',
    '@keyframes forge-emerge{from{opacity:0;transform:translateY(10px) scale(.985);}',
    '  to{opacity:1;transform:none;}}',
    '*{box-sizing:border-box;}',
    'button,input,textarea{font:inherit;color:inherit;}',
    'button{cursor:pointer;}',
    ':focus-visible{outline:none;box-shadow:var(--sp-focus-ring,0 0 0 2px #0B1015,0 0 0 4px rgba(190,227,236,.92));}',
    '::selection{background:rgba(156,198,210,.28);}',
    '::-webkit-scrollbar{width:9px;height:9px;}',
    '::-webkit-scrollbar-thumb{background:rgba(196,212,224,.16);border-radius:8px;border:2px solid transparent;background-clip:content-box;}',
    '::-webkit-scrollbar-track{background:transparent;}',
    '.ic{width:18px;height:18px;display:block;flex:none;fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round;stroke-linejoin:round;}',
    '.ic.sm{width:15px;height:15px;} .ic.xs{width:12px;height:12px;stroke-width:1.8;} .ic.lg{width:22px;height:22px;stroke-width:1.5;}',
    '.sp-btn{display:inline-flex;align-items:center;justify-content:center;gap:7px;height:38px;padding:0 14px;border-radius:11px;',
    '  border:1px solid var(--sp-line-strong);background:transparent;font-size:13.5px;font-weight:500;color:var(--sp-text);white-space:nowrap;',
    '  transition:background var(--sp-dur-fast,120ms),border-color var(--sp-dur-fast,120ms),color var(--sp-dur-fast,120ms);}',
    '.sp-btn:hover{border-color:var(--sp-accent-line);background:var(--sp-surface-hover);}',
    '.sp-btn.primary{background:var(--sp-accent);border-color:transparent;color:var(--sp-accent-ink);font-weight:600;',
    '  box-shadow:inset 0 1px 0 rgba(255,255,255,.28),0 8px 20px rgba(156,198,210,.14);}',
    '.sp-btn.primary:hover{background:var(--sp-accent-hi);}',
    '.sp-btn.soft{background:var(--sp-accent-soft);border-color:var(--sp-accent-line);color:var(--sp-accent-hi);}',
    '.sp-btn.ghost{border-color:transparent;color:var(--sp-muted);} .sp-btn.ghost:hover{color:var(--sp-text);background:var(--sp-surface-hover);}',
    '.sp-btn.sm{height:32px;padding:0 11px;font-size:12.5px;border-radius:9px;} .sp-btn.lg{height:44px;padding:0 20px;font-size:14.5px;border-radius:12px;}',
    '.sp-btn:disabled{opacity:.42;cursor:not-allowed;}',
    '.sp-chip{display:inline-flex;align-items:center;gap:6px;height:26px;padding:0 10px;border-radius:999px;border:1px solid var(--sp-line);',
    '  background:rgba(255,255,255,.02);font-size:12px;color:var(--sp-text-soft);white-space:nowrap;flex:none;}',
    '.sp-chip.accent{color:var(--sp-accent);border-color:var(--sp-accent-line);background:var(--sp-accent-soft);}',
    '.sp-chip.pass{color:var(--sp-pass);border-color:var(--sp-pass-line);background:var(--sp-pass-soft);}',
    '.sp-chip.warn{color:var(--sp-warn);border-color:var(--sp-warn-line);background:var(--sp-warn-soft);}',
    '.sp-chip.plain{color:var(--sp-muted);}',
    '.sp-chip .ic{width:13px;height:13px;}',
    '.sp-dot{width:6px;height:6px;border-radius:50%;background:var(--sp-pass);box-shadow:0 0 0 3px rgba(143,199,168,.14);flex:none;}',
    '.sp-dot.accent{background:var(--sp-accent);box-shadow:0 0 0 3px rgba(156,198,210,.14);}',
    '.sp-dot.warn{background:var(--sp-warn);box-shadow:0 0 0 3px rgba(232,161,93,.14);}',
    '.sp-iconbtn{width:34px;height:34px;border-radius:10px;display:inline-flex;align-items:center;justify-content:center;color:var(--sp-muted);',
    '  border:0;background:transparent;transition:background var(--sp-dur-fast,120ms),color var(--sp-dur-fast,120ms);}',
    '.sp-iconbtn:hover{background:var(--sp-surface-hover);color:var(--sp-text);}',
    '.sp-iconbtn.on{background:var(--sp-surface-active);color:var(--sp-accent-hi);}',
    '.sp-input{width:100%;height:38px;border-radius:10px;border:1px solid var(--sp-line-strong);background:rgba(6,10,14,.38);',
    '  padding:0 11px;font-size:13px;color:var(--sp-text);outline:none;}',
    '.sp-input:focus{border-color:var(--sp-accent-line);box-shadow:0 0 0 3px rgba(156,198,210,.10);}',
    '.f-muted{color:var(--muted);font-size:13px;line-height:1.5;}',
    '.f-label{color:var(--muted);font-size:13px;}',
    '.f-title{color:var(--text);font-size:14px;font-weight:500;}',
    '.f-btn{font-size:14px;font-weight:400;color:var(--text);background:transparent;',
    '  border:1px solid var(--line-strong);border-radius:var(--radius-sm);padding:6px 10px;cursor:pointer;}',
    '.f-btn:hover{border-color:var(--accent);}',
    '.f-input{font-size:14px;font-weight:400;color:var(--text);background:transparent;',
    '  border:1px solid var(--line-strong);border-radius:var(--radius-sm);padding:6px 8px;width:100%;outline:none;}',
    '.f-input:focus{border-color:var(--accent);}',
    '.f-divider{height:1px;background:var(--line);}',
    '.f-cells{display:inline-flex;gap:4px;align-items:center;vertical-align:middle;}',
    '.f-cells i{display:block;width:12px;height:3px;border-radius:2px;background:var(--cell);}',
    '.f-cells i.done{background:var(--accent);opacity:.8;}',
    '.f-cells i.now{background:rgba(147,185,196,.12);box-shadow:inset 0 0 0 1px var(--accent);}',
    '.f-cells.mini{gap:3px;} .f-cells.mini i{width:7px;height:3px;}',
    /* reduced motion: stop decorative loops and zero durations */
    'html[data-sp-reduce-motion="1"] *,html[data-sp-reduce-motion="1"] *::before,html[data-sp-reduce-motion="1"] *::after{',
    '  animation-duration:.001ms !important;animation-iteration-count:1 !important;transition-duration:.001ms !important;}',
    'html[data-sp-reduce-motion="1"] .sp-spin,html[data-sp-reduce-motion="1"] .ag-spinner,html[data-sp-reduce-motion="1"] .sp-wave{animation:none !important;}',
    '@media (prefers-reduced-motion: reduce){',
    '  *,*::before,*::after{animation-duration:.001ms !important;animation-iteration-count:1 !important;transition-duration:.001ms !important;}',
    '  .sp-spin,.ag-spinner,.sp-wave{animation:none !important;}',
    '}'
  ].join('\n');

  var ICONS = {
    spark: '<circle cx="12" cy="12" r="7.6"/><circle cx="12" cy="12" r="2.5" fill="currentColor" stroke="none"/><path d="M12 2.4v2.6M12 19v2.6M2.4 12H5M19 12h2.6"/>',
    check: '<path d="M5 12.5l4.2 4.2L19 7"/>',
    x: '<path d="M6 6l12 12M18 6L6 18"/>',
    'arrow-right': '<path d="M5 12h14M13 6l6 6-6 6"/>',
    'chevron-left': '<path d="M15 6l-6 6 6 6"/>',
    clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3.2 2"/>',
    notebook: '<rect x="5" y="3.5" width="14" height="17" rx="2.5"/><path d="M9 8h6M9 12h6M9 16h4"/>',
    chart: '<path d="M4 20h16M7 16.5v-5M12 16.5V7M17 16.5v-8"/>',
    settings: '<path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="17" r="2"/>',
    more: '<circle cx="5" cy="12" r="1.3" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.3" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.3" fill="currentColor" stroke="none"/>',
    key: '<circle cx="8" cy="15" r="3.6"/><path d="M10.6 12.4L19 4M15.5 7.5l2.5 2.5"/>',
    eye: '<path d="M2.6 12S6.1 5.9 12 5.9 21.4 12 21.4 12 17.9 18.1 12 18.1 2.6 12 2.6 12z"/><circle cx="12" cy="12" r="2.7"/>',
    'eye-off': '<path d="M3 3l18 18M10.6 6.2A10 10 0 0112 5.9c5.9 0 9.4 6.1 9.4 6.1a16 16 0 01-2.8 3.6M6.2 7.3A16 16 0 002.6 12S6.1 18.1 12 18.1c1.4 0 2.6-.3 3.7-.8"/>',
    external: '<path d="M13 5h6v6M19 5l-8 8M11 5H6a1.6 1.6 0 00-1.6 1.6v10.8A1.6 1.6 0 006 19h10.8a1.6 1.6 0 001.6-1.6V13"/>',
    info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.4M12 7.7v.3"/>',
    lock: '<rect x="5" y="10.5" width="14" height="9.5" rx="2.2"/><path d="M8.5 10.5V7.8a3.5 3.5 0 017 0v2.7"/>',
    search: '<circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/>',
    stop: '<rect x="7" y="7" width="10" height="10" rx="2"/>',
    refresh: '<path d="M20 11a8 8 0 10-2.4 6.4M20 4v7h-7"/>',
    layout: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="M3.5 9h17M9 9v10.5"/>',
    play: '<path d="M8 5.2l10.5 6.8L8 18.8z"/>',
    'folder-plus': '<path d="M3.5 7.5a2 2 0 012-2h3.8l2 2h7.2a2 2 0 012 2V17a2 2 0 01-2 2h-13a2 2 0 01-2-2z"/><path d="M12 10.5v5M9.5 13h5"/>',
    power: '<path d="M12 3.5V12"/><path d="M7.4 6.6a7.4 7.4 0 108.8 0"/>',
    pin: '<path d="M9 3.5h6l-1 6 3.5 3v2H6.5v-2L10 9.5z"/><path d="M12 14.5V21"/>',
    expand: '<path d="M8 3H3v5M16 3h5v5M8 21H3v-5M16 21h5v-5"/>',
    focus: '<path d="M4 9V5.5A1.5 1.5 0 015.5 4H9M15 4h3.5A1.5 1.5 0 0120 5.5V9M20 15v3.5a1.5 1.5 0 01-1.5 1.5H15M9 20H5.5A1.5 1.5 0 014 18.5V15"/>',
    message: '<path d="M4 6.5A2.5 2.5 0 016.5 4h11A2.5 2.5 0 0120 6.5v7A2.5 2.5 0 0117.5 16H10l-4.5 3.5V16H6.5A2.5 2.5 0 014 13.5z"/>',
    lightbulb: '<path d="M9 18h6M10 21h4M12 3a6 6 0 00-3.6 10.8c.6.5 1 1.2 1.1 2h5c.1-.8.5-1.5 1.1-2A6 6 0 0012 3z"/>',
    help: '<circle cx="12" cy="12" r="8.5"/><path d="M9.6 9.4a2.5 2.5 0 114 2c-.9.7-1.6 1.2-1.6 2.3M12 16.8v.3"/>',
    send: '<path d="M21 3L10.5 13.5M21 3l-6.8 18-3.7-7.5L3 9.8z"/>',
    'wifi-off': '<path d="M3 3l18 18M8.2 8.4A10.5 10.5 0 0119.5 9M5.2 12.3a8 8 0 013.4-1.9M15.7 12.7a8 8 0 011.1.8M8.8 15.4a4 4 0 016.4 0"/><circle cx="12" cy="19" r="1" fill="currentColor" stroke="none"/>',
    book: '<path d="M4.5 5.5A2.5 2.5 0 017 3h12.5v15.5H7a2.5 2.5 0 00-2.5 2.5z"/><path d="M4.5 5.5v15.5M8 7.5h7"/>',
    bookmark: '<path d="M7 4h10a1 1 0 011 1v15l-6-4-6 4V5a1 1 0 011-1z"/>',
    download: '<path d="M12 4v11M7.5 10.5L12 15l4.5-4.5M5 20h14"/>',
    alert: '<path d="M12 4l8.5 15h-17z"/><path d="M12 9.5v4M12 16.4v.4"/>',
    sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M18.5 5.5l-1.7 1.7M7.2 16.8l-1.7 1.7"/>',
    minus: '<path d="M5 12h14"/>',
    home: '<path d="M4 11.5L12 4l8 7.5M6.5 10v9h11v-9"/>',
    plus: '<path d="M12 5v14M5 12h14"/>'
  };

  function icon(name, cls) {
    var body = ICONS[name] || ICONS.info;
    return '<svg class="ic' + (cls ? ' ' + cls : '') + '" viewBox="0 0 24 24" aria-hidden="true" focusable="false">' + body + '</svg>';
  }

  var escMap = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

  function esc(s) {
    if (s === null || s === undefined) return '';
    return String(s).replace(/[&<>"']/g, function (c) { return escMap[c]; });
  }

  function num(n) {
    var v = Number(n);
    if (!isFinite(v)) v = 0;
    return String(Math.round(v)).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  }

  // 8 细格三态：已过 / 当前 / 未到。total 不等于 8 时按比例折算到 8 格。
  function bar(done, total, mini) {
    var t = Number(total);
    var d = Number(done);
    if (!isFinite(d) || d < 0) d = 0;
    if (!isFinite(t) || t <= 0) t = 0;
    d = t > 0 ? Math.round(d / t * 8) : Math.round(d);
    d = Math.max(0, Math.min(8, d));
    var cells = [];
    for (var i = 0; i < 8; i++) {
      cells.push('<i class="' + (i < d ? 'done' : (i === d ? 'now' : '')) + '"></i>');
    }
    return '<span class="f-cells' + (mini ? ' mini' : '') + '">' + cells.join('') + '</span>';
  }

  // v3 local preferences (settings switches persist on device; defaults from DESIGN.md)
  var PREFS_KEY = 'sparky.prefs.v3';
  var DEFAULT_PREFS = {
    clickNoHide: true, alwaysOnTop: true, snapPet: true,
    reduceMotion: false, autoOffline: true, sizeMode: 'standard'
  };
  function prefsGet() {
    var out = {};
    for (var k in DEFAULT_PREFS) out[k] = DEFAULT_PREFS[k];
    try {
      var raw = window.localStorage && window.localStorage.getItem(PREFS_KEY);
      if (raw) {
        var j = JSON.parse(raw) || {};
        for (var k2 in DEFAULT_PREFS) if (j[k2] !== undefined) out[k2] = j[k2];
      }
    } catch (e) {}
    return out;
  }
  function applyPrefs() {
    try {
      var p = prefsGet();
      if (p.reduceMotion) document.documentElement.setAttribute('data-sp-reduce-motion', '1');
      else document.documentElement.removeAttribute('data-sp-reduce-motion');
    } catch (e) {}
  }
  function prefsSet(patch) {
    var p = prefsGet();
    if (patch) for (var k in patch) p[k] = patch[k];
    try { window.localStorage.setItem(PREFS_KEY, JSON.stringify(p)); } catch (e) {}
    applyPrefs();
    return p;
  }

  var F = {
    css: css,
    esc: esc,
    num: num,
    bar: bar,
    icon: icon,
    icons: ICONS,
    prefsGet: prefsGet,
    prefsSet: prefsSet,
    applyPrefs: applyPrefs,
    // Tauri 2 事件监听（兼容 core.event.listen / event.listen / __TAURI_INTERNALS__）。
    listen: function (name, fn) {
      var wrap = function (ev) {
        var p = ev && ev.payload !== undefined ? ev.payload : ev;
        fn(p);
      };
      var t = window.__TAURI__;
      try {
        if (t && t.event && typeof t.event.listen === 'function') { t.event.listen(name, wrap); return; }
      } catch (e) {}
      try {
        if (t && t.core && t.core.event && typeof t.core.event.listen === 'function') {
          t.core.event.listen(name, wrap); return;
        }
      } catch (e) {}
      try {
        if (t && t.core && typeof t.core.listen === 'function') { t.core.listen(name, wrap); return; }
      } catch (e) {}
      var i = window.__TAURI_INTERNALS__;
      try {
        if (i && i.event && typeof i.event.listen === 'function') i.event.listen(name, wrap);
      } catch (e) {}
    },
    // Tauri 2：优先 core.invoke，退回 __TAURI_INTERNALS__.invoke；args 缺省传空对象。
    invoke: async function (cmd, args) {
      var a = (args === undefined || args === null) ? {} : args;
      var t = window.__TAURI__;
      if (t && t.core && typeof t.core.invoke === 'function') {
        return t.core.invoke(cmd, a);
      }
      var i = window.__TAURI_INTERNALS__;
      if (i && typeof i.invoke === 'function') {
        return i.invoke(cmd, a);
      }
      throw new Error('Tauri 不可用');
    }
  };

  window.F = F;
  var style = document.createElement('style');
  style.textContent = css;
  (document.head || document.documentElement).appendChild(style);
  applyPrefs();
})();
