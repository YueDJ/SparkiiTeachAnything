/* FORGE 前端共用小工具：pet.html / pet-menu.html / panel.html / board.html 共用 */
(function () {
  'use strict';

  // 冷灰体系 + 低权重冷青点睛。各窗口是独立 HTML，不依赖宿主提供的 CSS 变量。
  // 引入 common.js 时自动插入 <style>；窗口本体保持透明，承载面由各页自己铺。
  var css = [
    ':root{',
    '  --surface:rgba(17,22,28,.74);',
    '  --menu-surface:rgba(19,25,31,.84);',
    '  --line:rgba(196,212,224,.075);',
    '  --line-strong:rgba(196,212,224,.14);',
    '  --text:#E2E9EF;',
    '  --muted:#7E8C99;',
    '  --accent:#9CC6D2;',
    '  --cell:#333C45;',
    '  --radius:22px;',
    '  --radius-sm:11px;',
    '  --edge:inset 0 0 0 1px rgba(226,240,250,.075);',
    '  --hi:inset 0 1px 0 rgba(255,255,255,.075);',
    '  --shadow:inset 0 -18px 36px rgba(0,0,0,.10);',
    '  --glass:radial-gradient(120% 90% at 86% -12%, rgba(156,198,210,.10), transparent 62%),',
    '           linear-gradient(180deg, rgba(255,255,255,.045), rgba(255,255,255,0) 150px);',
    // 语义色板：壳保持冷灰克制，教学内容用领域本身的颜色说话。
    '  --board-bg:#D8B98C; --board-bg-2:#C7A377; --board-line:#5A4836; --board-coord:#6B5742;',
    '  --ink:#1B2026; --ink-hi:#58616D; --chalk:#F5F7F8; --chalk-sh:#C4CBD2;',
    '  --mark:#9CC6D2; --warm:#E8A15D; --pass:#8FC7A8; --retry:#E8A15D;',
    '}',
    'html,body{margin:0;padding:0;background:transparent;}',
    'body{color:var(--text);font-size:14px;font-weight:400;letter-spacing:.012em;',
    '  font-family:"Segoe UI","Microsoft YaHei","PingFang SC","Noto Sans CJK SC",system-ui,sans-serif;',
    '  -webkit-font-smoothing:antialiased;text-rendering:optimizeLegibility;}',
    '@keyframes forge-emerge{from{opacity:0;transform:scale(.965) translateY(8px);}',
    '  to{opacity:1;transform:none;}}',
    '*{box-sizing:border-box;}',
    'button,input,textarea{font:inherit;color:inherit;}',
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
    '.f-cells.mini{gap:3px;}',
    '.f-cells.mini i{width:7px;height:3px;}'
  ].join('\n');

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

  var F = {
    css: css,
    esc: esc,
    num: num,
    bar: bar,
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
})();
