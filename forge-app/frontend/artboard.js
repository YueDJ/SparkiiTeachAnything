/* Universal Artboard renderer library.
   Draws generic primitives (markdown/callout/table/svg/board/regions/canvas) and
   generic interactions (board/regions/choice/text/code/canvas) from an ArtboardDoc.
   No per-domain branches: every visual decision comes from the document itself. */
(function () {
  'use strict';

  var CSS = [
    '.ab-content{display:flex;flex-direction:column;gap:12px;width:100%;min-width:0;}',
    '.ab-content > *{max-width:100%;}',
    '.ab-content p{margin:0 0 8px;line-height:1.82;font-size:14px;overflow-wrap:anywhere;}',
    '.ab-content p:last-child{margin-bottom:0;}',
    '.ab-content ul,.ab-content ol{margin:0 0 8px;padding-left:20px;line-height:1.8;font-size:14px;}',
    '.ab-content li{margin:2px 0;overflow-wrap:anywhere;}',
    '.ab-content h1,.ab-content h2,.ab-content h3,.ab-content h4{font-size:14px;font-weight:600;margin:4px 0 6px;color:var(--text);}',
    '.ab-content strong{color:var(--text);font-weight:600;}',
    '.ab-content code{font-family:"Cascadia Mono","Consolas","SFMono-Regular",monospace;font-size:12.5px;background:rgba(156,198,210,.10);border:1px solid rgba(156,198,210,.18);border-radius:5px;padding:1px 5px;}',
    '.ab-content pre.ab-code{font-family:"Cascadia Mono","Consolas",monospace;font-size:12.5px;line-height:1.7;background:rgba(9,14,19,.55);border:1px solid var(--line);border-radius:10px;padding:10px 12px;margin:0 0 8px;overflow-x:auto;white-space:pre;}',
    '.ab-math{font-family:"Cambria Math","Times New Roman",serif;font-size:14.5px;color:#DCE7EE;background:rgba(156,198,210,.07);border-radius:5px;padding:1px 5px;}',
    '.ab-callout{border:1px solid var(--line-strong);border-left:3px solid var(--accent);border-radius:10px;padding:10px 12px;background:rgba(156,198,210,.055);line-height:1.72;font-size:13.5px;overflow-wrap:anywhere;}',
    '.ab-callout.tone-warn{border-left-color:var(--warm);background:rgba(232,161,93,.08);}',
    '.ab-callout.tone-tip{border-left-color:var(--pass);background:rgba(143,199,168,.07);}',
    '.ab-callout.tone-key{border-left-color:#E8C26D;background:rgba(232,194,109,.07);}',
    '.ab-callout-title{font-size:12px;letter-spacing:.08em;color:var(--accent);margin-bottom:4px;font-weight:600;}',
    '.ab-callout.tone-warn .ab-callout-title{color:var(--warm);}',
    '.ab-callout-text{font-size:13.5px;line-height:1.75;color:var(--text);overflow-wrap:anywhere;}',
    '.ab-callout-text p{margin:0 0 6px;line-height:1.75;font-size:13.5px;}',
    '.ab-table-wrap{width:100%;overflow-x:auto;border:1px solid var(--line);border-radius:10px;}',
    '.ab-table{border-collapse:collapse;width:100%;font-size:13px;line-height:1.6;}',
    '.ab-table caption{caption-side:top;text-align:left;font-size:12px;color:var(--muted);padding:6px 8px 2px;}',
    '.ab-table th{text-align:left;font-weight:600;color:var(--accent);background:rgba(156,198,210,.07);padding:7px 9px;border-bottom:1px solid var(--line-strong);white-space:nowrap;}',
    '.ab-table td{padding:6px 9px;border-bottom:1px solid var(--line);color:var(--text);vertical-align:top;overflow-wrap:anywhere;}',
    '.ab-table tr:last-child td{border-bottom:0;}',
    '.ab-figure{margin:0;display:flex;flex-direction:column;gap:5px;}',
    '.ab-figure svg{display:block;width:100%;height:auto;border-radius:10px;max-width:100%;}',
    '.ab-figure figcaption{font-size:12px;color:var(--muted);line-height:1.5;overflow-wrap:anywhere;}',
    '.ab-figure.plain svg{border-radius:0;background:transparent;}',
    '.ab-html{font-size:14px;line-height:1.8;overflow-wrap:anywhere;word-break:break-word;}',
    '.ab-html p{margin:0 0 9px;line-height:1.8;}',
    '.ab-html ul,.ab-html ol{padding-left:20px;line-height:1.9;}',
    '.ab-html svg,.ab-html img{display:block;max-width:100%;height:auto;margin:10px 0;}',
    '.ab-html img{border-radius:8px;}',
    '.ab-html h1,.ab-html h2,.ab-html h3,.ab-html h4{font-size:14px;font-weight:500;margin:0 0 8px;}',
    '.ab-board-wrap{display:flex;flex-direction:column;gap:8px;width:100%;}',
    '.ab-board-head{display:flex;align-items:center;justify-content:space-between;gap:10px;flex-wrap:wrap;}',
    '.ab-sides{display:flex;align-items:center;gap:8px;flex-wrap:wrap;}',
    '.ab-side{display:inline-flex;align-items:center;gap:6px;font-size:12.5px;color:var(--muted);border:1px solid var(--line-strong);border-radius:999px;padding:4px 10px;background:transparent;cursor:pointer;transition:color .18s,border-color .18s,background .18s;}',
    '.ab-side:hover{color:var(--text);border-color:var(--accent);}',
    '.ab-side.on{color:var(--text);border-color:var(--accent);background:rgba(156,198,210,.10);}',
    '.ab-swatch{display:inline-block;width:11px;height:11px;border-radius:50%;border:1px solid rgba(255,255,255,.35);flex:none;}',
    '.ab-mode-tag{font-size:11px;letter-spacing:.08em;color:var(--muted);border:1px solid var(--line);border-radius:999px;padding:2px 8px;}',
    '.go{width:100%;max-width:336px;}',
    '.go svg{display:block;width:100%;height:auto;border-radius:10px;box-shadow:0 10px 24px rgba(0,0,0,.30);}',
    '.go-cap{font-size:12.5px;color:var(--muted);letter-spacing:.08em;margin-top:2px;min-height:18px;overflow-wrap:anywhere;}',
    '.ab-board svg .ab-cell{cursor:pointer;}',
    '.ab-board svg .ab-cell:hover{fill:rgba(156,198,210,.08);}',
    '.ab-regions-wrap{width:100%;max-width:336px;}',
    '.ab-regions-svg{display:block;width:100%;height:auto;border-radius:10px;box-shadow:0 10px 24px rgba(0,0,0,.24);}',
    '.ab-region{cursor:pointer;outline:none;}',
    '.ab-region .ab-region-shape{fill:rgba(156,198,210,.03);stroke:rgba(156,198,210,.45);stroke-width:1.4;transition:fill .15s,stroke .15s;}',
    '.ab-region:hover .ab-region-shape,.ab-region:focus .ab-region-shape{fill:rgba(156,198,210,.14);stroke:#9CC6D2;}',
    '.ab-region.on .ab-region-shape{fill:rgba(156,198,210,.24);stroke:#9CC6D2;stroke-width:2;}',
    '.ab-region-label{font-size:11px;fill:#E2E9EF;pointer-events:none;text-anchor:middle;dominant-baseline:middle;font-weight:600;text-shadow:0 1px 2px rgba(0,0,0,.6);}',
    '.ab-choice{display:flex;flex-direction:column;gap:2px;width:100%;max-width:336px;}',
    '.ab-choice .opt{display:flex;align-items:flex-start;gap:10px;padding:8px 10px;border-bottom:1px solid var(--line);border-radius:8px;font-size:14px;color:var(--muted);text-align:left;background:transparent;cursor:pointer;transition:color .18s,background .18s;line-height:1.55;}',
    '.ab-choice .opt:hover{color:var(--text);background:rgba(226,240,250,.035);}',
    '.ab-choice .opt i{width:2px;height:14px;border-radius:2px;background:transparent;flex:none;margin-top:3px;transition:background .18s;}',
    '.ab-choice .opt.on{color:var(--accent);}',
    '.ab-choice .opt.on i{background:var(--accent);}',
    '.ab-choice .opt.multi i{width:12px;height:12px;border:1px solid var(--line-strong);border-radius:3px;background:transparent;margin-top:3px;}',
    '.ab-choice .opt.multi.on i{background:var(--accent);border-color:var(--accent);}',
    '.tbox{width:100%;max-width:336px;min-height:78px;border-bottom:1px solid var(--line-strong);font-size:15px;line-height:1.7;padding:0 0 8px;background:transparent;transition:border-color .2s ease;color:var(--text);}',
    '.tbox:focus{border-bottom-color:var(--accent);}',
    '.tbox.codebox{font-family:"Cascadia Mono","Consolas",monospace;font-size:13px;line-height:1.65;min-height:120px;background:rgba(9,14,19,.42);border:1px solid var(--line);border-radius:10px;padding:10px 12px;resize:vertical;}',
    '.ab-code-lang{font-size:11px;letter-spacing:.1em;color:var(--muted);margin-bottom:4px;text-transform:uppercase;}',
    '.ab-canvas-wrap{display:flex;flex-direction:column;gap:8px;width:100%;max-width:336px;}',
    '.ab-canvas-tools{display:flex;gap:6px;flex-wrap:wrap;align-items:center;}',
    '.ab-tool{font-size:12px;color:var(--muted);border:1px solid var(--line-strong);border-radius:999px;padding:3px 9px;background:transparent;cursor:pointer;}',
    '.ab-tool.on,.ab-tool:hover{color:var(--accent);border-color:var(--accent);}',
    '.ab-canvas-svg{display:block;width:100%;height:auto;border-radius:10px;border:1px solid var(--line-strong);background:rgba(9,14,19,.5);touch-action:none;cursor:crosshair;}',
    '.ab-board-caption{font-size:12px;color:var(--muted);margin-top:2px;line-height:1.5;}',
    '.ab-order{display:flex;flex-direction:column;gap:8px;width:100%;max-width:336px;}',
    '.ab-order-seq{min-height:30px;border:1px dashed var(--line-strong);border-radius:9px;padding:6px 9px;font-size:13px;line-height:1.6;color:var(--accent);overflow-wrap:anywhere;}',
    '.ab-order-items{display:flex;flex-wrap:wrap;gap:6px;}',
    '.ab-order-item{font-size:13px;color:var(--muted);border:1px solid var(--line-strong);border-radius:8px;padding:5px 10px;background:transparent;cursor:pointer;line-height:1.4;}',
    '.ab-order-item:hover{border-color:var(--accent);color:var(--text);}',
    '.ab-order-item.on{color:var(--accent);border-color:var(--accent);background:rgba(156,198,210,.10);}',
    '.ab-order-num{font-size:10px;color:var(--accent);margin-right:5px;}',
    '.ab-order-head{display:flex;align-items:center;justify-content:space-between;gap:8px;font-size:12px;color:var(--muted);}',
    '.ab-speak{display:flex;flex-direction:column;gap:9px;width:100%;max-width:336px;}',
    '.ab-speak-prompt{font-size:12px;color:var(--muted);line-height:1.6;}',
    '.ab-speak-material{border:1px solid var(--line-strong);border-radius:10px;padding:9px 12px;background:rgba(9,14,19,.35);display:flex;flex-direction:column;gap:5px;}',
    '.ab-speak-line{font-size:14px;line-height:1.8;color:var(--text);overflow-wrap:anywhere;}',
    '.ab-speak-check{font-size:12px;color:var(--muted);line-height:1.7;padding-left:18px;margin:0;}',
    '.ab-speak-actions{display:flex;align-items:center;gap:10px;flex-wrap:wrap;}',
    '.ab-speak-btn{font-size:13px;border:1px solid var(--line-strong);border-radius:999px;padding:6px 14px;color:var(--text);background:transparent;cursor:pointer;}',
    '.ab-speak-btn:hover,.ab-speak-btn.on{border-color:var(--accent);color:var(--accent);background:rgba(156,198,210,.08);}',
    '.ab-speak-state{font-size:12px;color:var(--pass);}',
    '.ab-grid-wrap{width:100%;max-width:336px;overflow-x:auto;border:1px solid var(--line-strong);border-radius:10px;}',
    '.ab-grid-input{border-collapse:collapse;width:100%;font-size:12.5px;}',
    '.ab-grid-input th{background:rgba(156,198,210,.08);color:var(--accent);font-weight:600;padding:5px 6px;border:1px solid var(--line);white-space:nowrap;text-align:left;}',
    '.ab-grid-input td{border:1px solid var(--line);padding:0;}',
    '.ab-grid-input td.ab-rowhead{background:rgba(255,255,255,.03);color:var(--muted);padding:4px 6px;text-align:center;font-size:11px;white-space:nowrap;}',
    '.ab-cell-input{width:100%;min-width:64px;border:0;background:transparent;color:var(--text);font-size:12.5px;padding:5px 6px;outline:none;}',
    '.ab-cell-input:focus{background:rgba(156,198,210,.10);box-shadow:inset 0 0 0 1px var(--accent);}',
    '.ab-grid-prompt{font-size:12px;color:var(--muted);line-height:1.6;}',
    '.ab-match{display:flex;flex-direction:column;gap:7px;width:100%;max-width:336px;}',
    '.ab-match-row{display:flex;align-items:center;gap:8px;border-bottom:1px solid var(--line);padding:4px 0;}',
    '.ab-match-left{flex:1;min-width:0;font-size:13px;line-height:1.5;color:var(--text);overflow-wrap:anywhere;}',
    '.ab-match-select{flex:none;max-width:150px;font-size:12.5px;color:var(--text);background:rgba(9,14,19,.45);border:1px solid var(--line-strong);border-radius:7px;padding:4px 6px;outline:none;}',
    '.ab-match-select:focus{border-color:var(--accent);}'
  ].join('\n');

  var escMap = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
  function esc(s) {
    if (s === null || s === undefined) return '';
    return String(s).replace(/[&<>"']/g, function (c) { return escMap[c]; });
  }

  function ensureCss() {
    if (document.getElementById('ab-style')) return;
    var st = document.createElement('style');
    st.id = 'ab-style';
    st.textContent = CSS;
    (document.head || document.documentElement).appendChild(st);
  }

  function clamp(n, a, b) { n = Number(n); if (!isFinite(n)) n = a; return Math.max(a, Math.min(b, n)); }
  function num(v, d) { var n = Number(v); return isFinite(n) ? n : d; }

  var COLOR_NAMES = {
    black: '#1B2026', ink: '#1B2026', white: '#F5F7F8', chalk: '#F5F7F8',
    red: '#C94C43', blue: '#5C8FBF', green: '#6FAF86', yellow: '#D9B44A',
    orange: '#E8A15D', purple: '#9280C4', cyan: '#5FAFBD', teal: '#5FAFBD',
    brown: '#9A6B4A', gray: '#8A94A0', grey: '#8A94A0', gold: '#D8B15C',
    silver: '#C9D2D9', transparent: 'transparent'
  };
  function colorOf(raw, fallback) {
    var t = String(raw == null ? '' : raw).trim();
    var low = t.toLowerCase();
    if (COLOR_NAMES[low]) return COLOR_NAMES[low];
    if (/^#[0-9a-f]{3}$/i.test(t)) {
      return ('#' + t[1] + t[1] + t[2] + t[2] + t[3] + t[3]).toUpperCase();
    }
    if (/^#[0-9a-f]{6}$/i.test(t)) return t.toUpperCase();
    return fallback || '#8A94A0';
  }
  function luminance(hex) {
    var h = String(hex || '').replace('#', '');
    if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
    if (h.length < 6) return 0.5;
    var r = parseInt(h.slice(0, 2), 16) / 255;
    var g = parseInt(h.slice(2, 4), 16) / 255;
    var b = parseInt(h.slice(4, 6), 16) / 255;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  function contrastInk(hex) { return luminance(hex) > 0.58 ? '#1B2026' : '#F5F7F8'; }

  // ---------------------------------------------------------------- sanitize
  function inlineImage(v) {
    return /^data:image\/(png|jpe?g|gif|webp|bmp);[a-z0-9+;=,\/]+$/i.test(String(v || '').trim());
  }
  function sanitizeLegacyHtml(html) {
    try {
      var doc = new DOMParser().parseFromString(String(html || ''), 'text/html');
      var bad = doc.querySelectorAll('script,iframe,object,embed,link,meta,base,form,style,foreignobject,audio,video,source,track,template,noscript');
      for (var k = 0; k < bad.length; k++) bad[k].remove();
      var banned = ['srcset', 'action', 'formaction', 'poster', 'background', 'srcdoc', 'data'];
      var all = doc.body.querySelectorAll('*');
      for (var i = 0; i < all.length; i++) {
        var el = all[i];
        var tag = el.tagName.toLowerCase();
        var imgTag = tag === 'img' || tag === 'image';
        var attrs = Array.prototype.slice.call(el.attributes);
        for (var j = 0; j < attrs.length; j++) {
          var n = attrs[j].name.toLowerCase();
          var v = String(attrs[j].value).trim();
          var lv = v.toLowerCase();
          if (n === 'xmlns') continue;
          if (n === 'src' || n === 'href' || n === 'xlink:href') {
            if (!(imgTag && inlineImage(v))) el.removeAttribute(attrs[j].name);
            continue;
          }
          if (n.indexOf('on') === 0 || n.indexOf('data-') === 0 || banned.indexOf(n) >= 0
            || lv.indexOf('javascript:') === 0 || lv.indexOf('data:') === 0
            || lv.indexOf('http:') === 0 || lv.indexOf('https:') === 0
            || (n === 'style' && (lv.indexOf('url(') >= 0 || lv.indexOf('@import') >= 0))) {
            el.removeAttribute(attrs[j].name);
          }
        }
      }
      var imgs = doc.body.querySelectorAll('img,image');
      for (var m = 0; m < imgs.length; m++) {
        var im = imgs[m];
        if (!im.getAttribute('src') && !im.getAttribute('href') && !im.getAttribute('xlink:href')) im.remove();
      }
      return doc.body.innerHTML;
    } catch (e) { return ''; }
  }

  function sanitizeSvg(raw, fallbackViewBox) {
    var s = String(raw || '').trim();
    if (!s) return '';
    try {
      var doc = new DOMParser().parseFromString('<div id="__ab_root">' + s + '</div>', 'text/html');
      var root = doc.querySelector('#__ab_root');
      if (!root) return '';
      var bad = root.querySelectorAll('script,iframe,object,embed,link,meta,base,form,style,foreignobject,audio,video,source,track,template,noscript');
      for (var k = 0; k < bad.length; k++) bad[k].remove();
      var svg = root.querySelector('svg');
      if (!svg) return '';
      var all = svg.querySelectorAll('*');
      var banned = ['srcset', 'action', 'formaction', 'poster', 'background', 'srcdoc'];
      for (var i = 0; i < all.length; i++) {
        var el = all[i];
        var tag = el.tagName.toLowerCase();
        var attrs = Array.prototype.slice.call(el.attributes);
        for (var j = 0; j < attrs.length; j++) {
          var n = attrs[j].name.toLowerCase();
          var v = String(attrs[j].value).trim();
          var lv = v.toLowerCase();
          if (n === 'xmlns') continue;
          if (n === 'src' || n === 'href' || n === 'xlink:href') {
            if (!/^(#|data:image\/)/i.test(v)) el.removeAttribute(attrs[j].name);
            continue;
          }
          if (n.indexOf('on') === 0 || n.indexOf('data-') === 0 || banned.indexOf(n) >= 0
            || lv.indexOf('javascript:') === 0 || lv.indexOf('http:') === 0 || lv.indexOf('https:') === 0
            || (n === 'style' && (lv.indexOf('url(') >= 0 || lv.indexOf('@import') >= 0))) {
            el.removeAttribute(attrs[j].name);
          }
        }
        if (tag === 'path' && !el.getAttribute('fill')) el.setAttribute('fill', 'none');
        if (el.getAttribute('fill')) {
          var f = el.getAttribute('fill');
          if (f && f !== 'none' && f !== 'currentColor' && f.indexOf('url(') !== 0) {
            el.setAttribute('fill', colorOf(f, f));
          }
        }
        if (el.getAttribute('stroke')) {
          var stv = el.getAttribute('stroke');
          if (stv && stv !== 'none' && stv !== 'currentColor' && stv.indexOf('url(') !== 0) {
            el.setAttribute('stroke', colorOf(stv, stv));
          }
        }
      }
      if (!svg.getAttribute('viewBox')) {
        if (fallbackViewBox) svg.setAttribute('viewBox', fallbackViewBox);
        else {
          var w = svg.getAttribute('width'), h = svg.getAttribute('height');
          if (w && h && /^\d/.test(w) && /^\d/.test(h)) svg.setAttribute('viewBox', '0 0 ' + parseFloat(w) + ' ' + parseFloat(h));
        }
      }
      if (!svg.getAttribute('xmlns')) svg.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
      return svg.outerHTML;
    } catch (e) {
      return '';
    }
  }

  // ---------------------------------------------------------------- markdown (small, safe)
  function inlineMd(s) {
    var t = String(s == null ? '' : s);
    // protect inline code and math before escaping
    var slots = [];
    function stash(html) { slots.push(html); return '\u0000' + (slots.length - 1) + '\u0000'; }
    t = t.replace(/`([^`]+)`/g, function (_, c) { return stash('<code>' + esc(c) + '</code>'); });
    t = t.replace(/\$([^$\n]+)\$/g, function (_, m) { return stash('<span class="ab-math">' + esc(m) + '</span>'); });
    t = t.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    t = esc(t).replace(/\u0000(\d+)\u0000/g, function (_, i) { return slots[+i] || ''; });
    // tolerate a few harmless inline HTML tags emitted inside markdown text
    t = t.replace(/&lt;(\/?)(strong|b|em|i|br)\s*\/?&gt;/gi, function (_, close, tag) {
      if (/^br$/i.test(tag)) return '<br>';
      return '<' + close + (/^strong$/i.test(tag) ? 'strong' : (/^b$/i.test(tag) ? 'b' : (/^em$/i.test(tag) ? 'em' : 'i'))) + '>';
    });
    return t;
  }

  function renderMarkdown(text) {
    var src = String(text == null ? '' : text).replace(/\r\n/g, '\n');
    var lines = src.split('\n');
    var out = [];
    var i = 0;
    while (i < lines.length) {
      var line = lines[i];
      if (/^```/.test(line.trim())) {
        var lang = line.trim().slice(3).trim();
        var buf = [];
        i++;
        while (i < lines.length && !/^```/.test(lines[i].trim())) { buf.push(lines[i]); i++; }
        i++;
        out.push('<pre class="ab-code"' + (lang ? ' data-lang="' + esc(lang) + '"' : '') + '>' + esc(buf.join('\n')) + '</pre>');
        continue;
      }
      if (/^\s*$/.test(line)) { i++; continue; }
      var h = line.match(/^(#{1,4})\s+(.*)$/);
      if (h) {
        var lv = Math.min(4, h[1].length);
        out.push('<h' + lv + '>' + inlineMd(h[2]) + '</h' + lv + '>');
        i++;
        continue;
      }
      if (/^\s*[-*+]\s+/.test(line)) {
        var items = [];
        while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
          items.push('<li>' + inlineMd(lines[i].replace(/^\s*[-*+]\s+/, '')) + '</li>');
          i++;
        }
        out.push('<ul>' + items.join('') + '</ul>');
        continue;
      }
      if (/^\s*\d+[.)]\s+/.test(line)) {
        var oitems = [];
        while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
          oitems.push('<li>' + inlineMd(lines[i].replace(/^\s*\d+[.)]\s+/, '')) + '</li>');
          i++;
        }
        out.push('<ol>' + oitems.join('') + '</ol>');
        continue;
      }
      var para = [line];
      i++;
      while (i < lines.length && !/^\s*$/.test(lines[i]) && !/^```/.test(lines[i].trim()) && !/^(#{1,4})\s+/.test(lines[i]) && !/^\s*[-*+]\s+/.test(lines[i]) && !/^\s*\d+[.)]\s+/.test(lines[i])) {
        para.push(lines[i]);
        i++;
      }
      out.push('<p>' + para.map(inlineMd).join('<br>') + '</p>');
    }
    return out.join('');
  }

  // ---------------------------------------------------------------- board renderer
  var STEP_BY_SIZE = [[8, 36], [10, 32], [13, 24], [16, 20], [19, 16], [21, 15]];
  function boardMetrics(scene) {
    var w = clamp(num(scene.w, 9), 2, 40);
    var h = clamp(num(scene.h, w), 2, 40);
    var maxDim = Math.max(w, h);
    var step = 12;
    for (var i = 0; i < STEP_BY_SIZE.length; i++) {
      if (maxDim <= STEP_BY_SIZE[i][0]) { step = STEP_BY_SIZE[i][1]; break; }
    }
    var placement = scene.placement || (scene.theme === 'checker' ? 'cell' : 'intersection');
    var showCoords = !!scene.showCoords;
    var pad = showCoords ? 22 : 12;
    var side = placement === 'cell'
      ? pad * 2 + Math.max(w, h) * step
      : pad * 2 + Math.max(w - 1, h - 1) * step;
    var x0 = placement === 'cell' ? pad + step / 2 : pad;
    var y0 = placement === 'cell' ? pad + step / 2 : pad;
    return { w: w, h: h, step: step, pad: pad, side: side, placement: placement, showCoords: showCoords, x0: x0, y0: y0 };
  }
  function boardPoint(m, x, y) {
    return { cx: m.x0 + x * m.step, cy: m.y0 + y * m.step };
  }
  function coordLabel(x, y) {
    var s = '';
    var n = Math.round(x);
    if (n < 26) s = String.fromCharCode(65 + n);
    else {
      var base = 26;
      s = String.fromCharCode(65 + Math.floor(n / base) - 1) + String.fromCharCode(65 + (n % base));
    }
    return s + (Math.round(y) + 1);
  }
  function parseCoordLabel(tok, w, h) {
    var mm = String(tok || '').trim().match(/^([A-Za-z]+)(\d+)$/);
    if (!mm) return null;
    var letters = mm[1].toUpperCase();
    var col = 0;
    for (var i = 0; i < letters.length; i++) col = col * 26 + (letters.charCodeAt(i) - 64);
    col -= 1;
    var row = parseInt(mm[2], 10) - 1;
    if (col < 0 || row < 0 || col >= w || row >= h) return null;
    return { x: col, y: row };
  }
  function themePalette(theme) {
    if (theme === 'checker') {
      return { bg1: '#E7E1D4', bg2: '#E7E1D4', cell1: '#EDE7DA', cell2: '#6F7F8C', line: '#4A5560', coord: '#7E8C99', ink: '#1B2026' };
    }
    if (theme === 'plain') {
      return { bg1: '#1B222C', bg2: '#141A21', cell1: '#1B222C', cell2: '#202832', line: '#3C4855', coord: '#9AA8B5', ink: '#DCE4EB' };
    }
    if (theme === 'paper') {
      return { bg1: '#F4EFE4', bg2: '#EAE3D4', cell1: '#F4EFE4', cell2: '#E7DFCE', line: '#8A7A66', coord: '#7C6D5A', ink: '#1B2026' };
    }
    return { bg1: '#D8B98C', bg2: '#C7A377', cell1: '#D8B98C', cell2: '#C7A377', line: '#5A4836', coord: '#6B5742', ink: '#1B2026' };
  }
  function pieceShapeSvg(shape, cx, cy, r, fill, stroke, glyph, textColor) {
    var s = shape || 'circle';
    if (s === 'square' || s === 'rect') {
      return '<rect x="' + (cx - r) + '" y="' + (cy - r) + '" width="' + (2 * r) + '" height="' + (2 * r) + '" rx="' + (r * 0.18) + '" fill="' + fill + '" stroke="' + stroke + '" stroke-width="1.1"/>';
    }
    if (s === 'diamond') {
      return '<path d="M' + cx + ' ' + (cy - r) + ' L' + (cx + r) + ' ' + cy + ' L' + cx + ' ' + (cy + r) + ' L' + (cx - r) + ' ' + cy + ' Z" fill="' + fill + '" stroke="' + stroke + '" stroke-width="1.1"/>';
    }
    if (s === 'triangle') {
      return '<path d="M' + cx + ' ' + (cy - r) + ' L' + (cx + r) + ' ' + (cy + r) + ' L' + (cx - r) + ' ' + (cy + r) + ' Z" fill="' + fill + '" stroke="' + stroke + '" stroke-width="1.1"/>';
    }
    if (s === 'hex') {
      var pts = [];
      for (var i = 0; i < 6; i++) {
        var a = Math.PI / 3 * i - Math.PI / 6;
        pts.push((cx + r * Math.cos(a)).toFixed(1) + ',' + (cy + r * Math.sin(a)).toFixed(1));
      }
      return '<polygon points="' + pts.join(' ') + '" fill="' + fill + '" stroke="' + stroke + '" stroke-width="1.1"/>';
    }
    // circle / disc / round / glyph
    var out = '<circle cx="' + cx + '" cy="' + cy + '" r="' + r + '" fill="' + fill + '" stroke="' + stroke + '" stroke-width="1.1"/>';
    if (!glyph) {
      var lum = luminance(fill);
      out += '<ellipse cx="' + (cx - r * 0.28) + '" cy="' + (cy - r * 0.3) + '" rx="' + (r * 0.34) + '" ry="' + (r * 0.22) + '" fill="' + (lum > 0.55 ? '#FFFFFF' : '#8A96A3') + '" opacity="' + (lum > 0.55 ? '0.55' : '0.35') + '"/>';
    }
    return out;
  }
  function scenePieceType(scene, typeId) {
    var types = Array.isArray(scene.pieceTypes) ? scene.pieceTypes : [];
    for (var i = 0; i < types.length; i++) {
      if (types[i] && types[i].id === typeId) return types[i];
    }
    return null;
  }
  function typeForSide(scene, side) {
    var types = Array.isArray(scene.pieceTypes) ? scene.pieceTypes : [];
    for (var i = 0; i < types.length; i++) {
      if (types[i] && (types[i].side === side || types[i].id === side)) return types[i];
    }
    var color = colorOf(side, side === 'white' ? '#F5F7F8' : '#1B2026');
    return { id: side || 'black', side: side || 'black', label: side || '黑', shape: 'circle', color: color, stroke: luminance(color) > 0.58 ? '#B7C1CA' : '#58616D', glyph: '' };
  }
  function sideLabel(scene, side) {
    var t = typeForSide(scene, side);
    return (t && t.label) ? t.label : side;
  }
  function boardSvg(scene, opts) {
    opts = opts || {};
    var interactive = !!opts.interactive;
    var picks = Array.isArray(opts.picks) ? opts.picks : [];
    var moves = Array.isArray(opts.moves) ? opts.moves : [];
    var moveFrom = opts.moveFrom || null;
    var inter = opts.interaction || {};
    var m = boardMetrics(scene);
    var theme = scene.theme || 'wood';
    var p = themePalette(theme);
    var uid = 'abg' + Math.floor(Math.random() * 1e9);
    var svg = '<svg viewBox="0 0 ' + m.side + ' ' + m.side + '" role="img" aria-label="棋盘" data-ab-board-svg>';
    svg += '<defs><linearGradient id="' + uid + '" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="' + p.bg1 + '"/><stop offset="1" stop-color="' + p.bg2 + '"/></linearGradient></defs>';
    svg += '<rect x="0" y="0" width="' + m.side + '" height="' + m.side + '" rx="10" fill="url(#' + uid + ')"/>';
    if (m.placement === 'cell') {
      var cells = [];
      for (var cy = 0; cy < m.h; cy++) {
        for (var cx = 0; cx < m.w; cx++) {
          var lit = ((cx + cy) % 2 === 1);
          var fill = theme === 'checker' ? (lit ? p.cell2 : p.cell1) : p.cell1;
          cells.push('<rect x="' + (m.pad + cx * m.step) + '" y="' + (m.pad + cy * m.step) + '" width="' + m.step + '" height="' + m.step + '" fill="' + fill + '" stroke="' + p.line + '" stroke-width="0.7"/>');
        }
      }
      svg += cells.join('');
    } else {
      for (var gy = 0; gy < m.h; gy++) {
        var gyv = m.y0 + gy * m.step;
        svg += '<line x1="' + m.x0 + '" y1="' + gyv + '" x2="' + (m.x0 + (m.w - 1) * m.step) + '" y2="' + gyv + '" stroke="' + p.line + '" stroke-width="0.9"/>';
      }
      for (var gx = 0; gx < m.w; gx++) {
        var gxv = m.x0 + gx * m.step;
        svg += '<line x1="' + gxv + '" y1="' + m.y0 + '" x2="' + gxv + '" y2="' + (m.y0 + (m.h - 1) * m.step) + '" stroke="' + p.line + '" stroke-width="0.9"/>';
      }
    }
    var stars = Array.isArray(scene.stars) ? scene.stars : [];
    for (var si = 0; si < stars.length; si++) {
      var sp = stars[si];
      if (!Array.isArray(sp) || sp.length < 2) continue;
      var stx = num(sp[0], -1), sty = num(sp[1], -1);
      if (stx < 0 || sty < 0 || stx >= m.w || sty >= m.h) continue;
      var stp = boardPoint(m, stx, sty);
      svg += '<circle cx="' + stp.cx + '" cy="' + stp.cy + '" r="' + Math.max(1.8, m.step * 0.1) + '" fill="' + p.line + '"/>';
    }
    if (m.showCoords) {
      for (var lx = 0; lx < m.w; lx++) {
        var ptx = boardPoint(m, lx, 0);
        svg += '<text x="' + ptx.cx + '" y="' + (m.pad - 8) + '" fill="' + p.coord + '" font-size="' + Math.min(11, Math.max(8, m.step * 0.55)) + '" text-anchor="middle">' + coordLabel(lx, 0).replace(/\d+$/, '') + '</text>';
      }
      for (var ly = 0; ly < m.h; ly++) {
        var pty = boardPoint(m, 0, ly);
        svg += '<text x="' + (m.pad - 10) + '" y="' + (pty.cy + 3.5) + '" fill="' + p.coord + '" font-size="' + Math.min(11, Math.max(8, m.step * 0.55)) + '" text-anchor="middle">' + (ly + 1) + '</text>';
      }
    }
    // preset pieces
    var pieces = Array.isArray(scene.pieces) ? scene.pieces : [];
    var pr = Math.max(4, m.step * 0.38);
    for (var pi = 0; pi < pieces.length; pi++) {
      var pc = pieces[pi];
      if (!pc) continue;
      var px = num(pc.x, -1), py = num(pc.y, -1);
      if (px < 0 || py < 0 || px >= m.w || py >= m.h) continue;
      var pp = boardPoint(m, px, py);
      var typ = scenePieceType(scene, pc.type) || typeForSide(scene, pc.side || pc.type);
      var fillC = colorOf(typ.color, '#8A94A0');
      var strokeC = colorOf(typ.stroke, luminance(fillC) > 0.58 ? '#B7C1CA' : '#58616D');
      var glyph = typ.glyph || (typ.shape === 'glyph' ? (typ.label || '') : '');
      // Ordinary colored stones should stay clean circles; drop color-word "glyphs" like 黑/白.
      if (glyph && /^(黑|白|红|蓝|绿|黄|橙|紫|黑子|白子|黑棋|白棋|红方|黑方|black|white|red|blue|green|yellow|orange|purple)$/i.test(String(glyph).trim())) {
        glyph = '';
      }
      var radius = glyph ? pr * 1.02 : pr;
      var tc = typ.textColor ? colorOf(typ.textColor) : contrastInk(fillC);
      var extra = glyph ? '<text x="' + pp.cx + '" y="' + (pp.cy + radius * 0.34) + '" text-anchor="middle" font-size="' + (glyph.length > 1 ? radius * 0.9 : radius * 1.12) + '" fill="' + tc + '" font-weight="600" pointer-events="none">' + esc(glyph) + '</text>' : '';
      svg += '<g class="ab-piece" data-piece-type="' + esc(pc.type || '') + '" data-piece-side="' + esc(pc.side || '') + '" data-fill="' + esc(fillC) + '">'
        + pieceShapeSvg(typ.shape, pp.cx, pp.cy, radius, fillC, strokeC, glyph, tc) + extra + '</g>';
    }
    // move indicator source
    if (moveFrom) {
      var mfp = boardPoint(m, moveFrom.x, moveFrom.y);
      svg += '<circle cx="' + mfp.cx + '" cy="' + mfp.cy + '" r="' + (pr * 1.35) + '" fill="none" stroke="#9CC6D2" stroke-width="1.8" stroke-dasharray="3 2"/>';
    }
    // user picks / placed pieces
    for (var ki = 0; ki < picks.length; ki++) {
      var q = picks[ki];
      if (!q) continue;
      var qp = boardPoint(m, q.x, q.y);
      var hasSidePiece = (q.side && String(q.side) !== '' && String(q.side) !== 'mark');
      var ring = '<circle cx="' + qp.cx + '" cy="' + qp.cy + '" r="' + (pr * 1.28) + '" fill="none" stroke="#9CC6D2" stroke-width="1.1" opacity="0.75"/>';
      if (hasSidePiece) {
        var qtyp = typeForSide(scene, q.side);
        if (q.type && scenePieceType(scene, q.type)) qtyp = scenePieceType(scene, q.type);
        var qfill = colorOf(qtyp.color, '#8A94A0');
        var qstroke = colorOf(qtyp.stroke, luminance(qfill) > 0.58 ? '#B7C1CA' : '#58616D');
        var qglyph = qtyp.glyph || '';
        var qr = qglyph ? pr * 1.02 : pr;
        var qtc = qtyp.textColor ? colorOf(qtyp.textColor) : contrastInk(qfill);
        var qextra = qglyph ? '<text x="' + qp.cx + '" y="' + (qp.cy + qr * 0.34) + '" text-anchor="middle" font-size="' + (qglyph.length > 1 ? qr * 0.9 : qr * 1.12) + '" fill="' + qtc + '" font-weight="600" pointer-events="none">' + esc(qglyph) + '</text>' : '';
        svg += '<g class="ab-pick" data-pick-side="' + esc(q.side) + '" data-fill="' + esc(qfill) + '">'
          + pieceShapeSvg(qtyp.shape, qp.cx, qp.cy, qr, qfill, qstroke, qglyph, qtc) + qextra + ring + '</g>';
      } else {
        svg += '<g class="ab-pick"><circle cx="' + qp.cx + '" cy="' + qp.cy + '" r="' + (pr * 0.92) + '" fill="rgba(156,198,210,.22)" stroke="#9CC6D2" stroke-width="1.5"/>' + ring + '</g>';
      }
    }
    // move arrows and destination pieces
    for (var mi = 0; mi < moves.length; mi++) {
      var mv = moves[mi];
      if (!mv || !mv.from || !mv.to) continue;
      var a = boardPoint(m, mv.from.x, mv.from.y);
      var b = boardPoint(m, mv.to.x, mv.to.y);
      svg += '<line x1="' + a.cx + '" y1="' + a.cy + '" x2="' + b.cx + '" y2="' + b.cy + '" stroke="#9CC6D2" stroke-width="2" stroke-linecap="round" opacity="0.8"/>';
      svg += '<circle cx="' + a.cx + '" cy="' + a.cy + '" r="' + (pr * 0.95) + '" fill="rgba(156,198,210,.2)" stroke="#9CC6D2" stroke-width="1.3"/>';
      svg += '<circle cx="' + b.cx + '" cy="' + b.cy + '" r="' + (pr * 1.15) + '" fill="none" stroke="#9CC6D2" stroke-width="1.6"/>';
    }
    // generic annotations/marks (target ring, highlight, arrow, label)
    var marks = Array.isArray(scene.marks) ? scene.marks : [];
    for (var mki = 0; mki < marks.length; mki++) {
      var mk = marks[mki];
      if (!mk) continue;
      var mkx = num(mk.x, -1), mky = num(mk.y, -1);
      if (mkx < 0 || mky < 0 || mkx >= m.w || mky >= m.h) continue;
      var mkp = boardPoint(m, mkx, mky);
      var mkColor = colorOf(mk.color, '#E8A15D');
      var mkKind = mk.kind || 'ring';
      if (mkKind === 'highlight') {
        svg += '<rect x="' + (mkp.cx - m.step * 0.46) + '" y="' + (mkp.cy - m.step * 0.46) + '" width="' + (m.step * 0.92) + '" height="' + (m.step * 0.92) + '" rx="4" fill="' + mkColor + '" opacity="0.20" pointer-events="none"/>';
      } else if (mkKind === 'dot') {
        svg += '<circle cx="' + mkp.cx + '" cy="' + mkp.cy + '" r="' + Math.max(2, m.step * 0.16) + '" fill="' + mkColor + '" pointer-events="none"/>';
      } else if (mkKind === 'arrow') {
        var mkx2 = num(mk.x2, mkx), mky2 = num(mk.y2, mky);
        var mkp2 = boardPoint(m, mkx2, mky2);
        var ang = Math.atan2(mkp2.cy - mkp.cy, mkp2.cx - mkp.cx);
        var ah = Math.max(4, m.step * 0.28);
        var ax1 = mkp2.cx - ah * Math.cos(ang - 0.5), ay1 = mkp2.cy - ah * Math.sin(ang - 0.5);
        var ax2 = mkp2.cx - ah * Math.cos(ang + 0.5), ay2 = mkp2.cy - ah * Math.sin(ang + 0.5);
        svg += '<line x1="' + mkp.cx + '" y1="' + mkp.cy + '" x2="' + mkp2.cx + '" y2="' + mkp2.cy + '" stroke="' + mkColor + '" stroke-width="2" stroke-linecap="round" pointer-events="none"/>';
        svg += '<path d="M' + mkp2.cx + ' ' + mkp2.cy + ' L' + ax1 + ' ' + ay1 + ' L' + ax2 + ' ' + ay2 + ' Z" fill="' + mkColor + '" pointer-events="none"/>';
      } else if (mkKind === 'label') {
        svg += '<text x="' + mkp.cx + '" y="' + (mkp.cy - m.step * 0.56) + '" fill="' + mkColor + '" font-size="' + Math.max(9, m.step * 0.42) + '" text-anchor="middle" font-weight="600" pointer-events="none">' + esc(mk.label || '') + '</text>';
      } else {
        var ringR = num(mk.r, 0) > 0 ? m.step * num(mk.r, 0.42) : Math.max(pr * 1.28, m.step * 0.44);
        svg += '<circle cx="' + mkp.cx + '" cy="' + mkp.cy + '" r="' + ringR + '" fill="none" stroke="' + mkColor + '" stroke-width="2" stroke-dasharray="4 2" pointer-events="none"/>';
        if (mk.label) {
          svg += '<text x="' + mkp.cx + '" y="' + (mkp.cy - ringR - 4) + '" fill="' + mkColor + '" font-size="' + Math.max(9, m.step * 0.4) + '" text-anchor="middle" font-weight="600" pointer-events="none">' + esc(mk.label) + '</text>';
        }
      }
    }
    // click targets last (on top) for interactive board
    if (interactive) {
      var hit = Math.max(4, m.step * 0.44);
      for (var hy = 0; hy < m.h; hy++) {
        for (var hx = 0; hx < m.w; hx++) {
          var hp = boardPoint(m, hx, hy);
          svg += '<circle class="ab-cell" data-act="cell" data-r="' + hy + '" data-c="' + hx + '" cx="' + hp.cx + '" cy="' + hp.cy + '" r="' + hit + '" fill="transparent" style="cursor:pointer"/>';
        }
      }
    }
    return svg + '</svg>';
  }

  // ---------------------------------------------------------------- content components
  function renderBoardComponent(comp, interactive, st) {
    var scene = comp.scene || {};
    var inter = interactive ? (st.interaction || {}) : {};
    var picks = interactive ? (st.picks || []) : [];
    var moves = interactive ? (st.moves || []) : [];
    var body = boardSvg(scene, { interactive: interactive, picks: picks, moves: moves, moveFrom: interactive ? st.moveFrom : null, interaction: inter });
    var caption = comp.caption || scene.caption || '';
    if (!interactive) {
      return '<figure class="ab-figure plain">' + body + (caption ? '<figcaption>' + esc(caption) + '</figcaption>' : '') + '</figure>';
    }
    var sides = Array.isArray(inter.sides) ? inter.sides : [];
    var showSides = (inter.canPickSides || sides.length > 1) && (inter.mode === 'place' || inter.mode === 'select' || inter.mode === 'move');
    var head = '<div class="ab-board-head">';
    if (showSides) {
      head += '<div class="ab-sides" role="group" aria-label="选择落子方">';
      for (var i = 0; i < sides.length; i++) {
        var sd = sides[i];
        var t = typeForSide(scene, sd);
        var col = colorOf(t.color, '#8A94A0');
        var on = (st.side || sides[0]) === sd;
        head += '<button type="button" class="ab-side' + (on ? ' on' : '') + '" data-act="side" data-side="' + esc(sd) + '" aria-pressed="' + (on ? 'true' : 'false') + '" aria-label="选择' + esc(sideLabel(scene, sd)) + '">'
          + '<span class="ab-swatch" style="background:' + col + '"></span>' + esc(sideLabel(scene, sd)) + '</button>';
      }
      head += '</div>';
    }
    if (showSides && inter.mode === 'place') {
      var curSide = st.side || sides[0];
      var sideTypes = pieceTypesForSide(scene, curSide);
      if (sideTypes.length > 1) {
        head += '<div class="ab-sides ab-piece-picker" role="group" aria-label="选择棋子类型">';
        for (var pi = 0; pi < sideTypes.length; pi++) {
          var ptype = sideTypes[pi];
          var pcol = colorOf(ptype.color, '#8A94A0');
          var pon = (st.pieceType || defaultPieceType(scene, curSide)) === ptype.id;
          var pglyph = ptype.glyph || '';
          head += '<button type="button" class="ab-side ab-pick-type' + (pon ? ' on' : '') + '" data-act="piece" data-type="' + esc(ptype.id) + '" data-side="' + esc(curSide) + '" aria-pressed="' + (pon ? 'true' : 'false') + '" aria-label="选择' + esc(ptype.label || ptype.id) + '" style="border-color:' + (pon ? pcol : '') + '">'
            + '<span class="ab-swatch" style="background:' + pcol + ';display:inline-flex;align-items:center;justify-content:center;color:' + contrastInk(pcol) + ';font-size:9px">' + esc(pglyph.slice(0, 1)) + '</span>' + esc(ptype.label || ptype.id) + '</button>';
        }
        head += '</div>';
      }
    }
    var modeLabel = inter.mode === 'place' ? '放置' : (inter.mode === 'move' ? '走子' : (inter.mode === 'select' ? '选择' : '标记'));
    head += '<span class="ab-mode-tag">' + modeLabel + (inter.multi ? ' · 多选' : '') + '</span></div>';
    var didText = didFromState({ interaction: inter, scene: scene, task: '' }, st);
    return '<div class="ab-board-wrap">' + head
      + '<div class="go ab-board" id="goWrap" role="application" aria-label="交互棋盘">' + body + '</div>'
      + '<div class="go-cap" id="goCap">' + esc(didText || '·') + '</div>'
      + (caption ? '<div class="ab-board-caption">' + esc(caption) + '</div>' : '')
      + '</div>';
  }

  function sanitizeSvgInner(svg) {
    // returns inner markup of a sanitized svg + viewBox
    var clean = sanitizeSvg(svg);
    if (!clean) return { inner: '', viewBox: '0 0 360 240' };
    var vb = (clean.match(/viewBox="([^"]+)"/i) || [])[1] || '0 0 360 240';
    var a = clean.indexOf('>');
    var b = clean.lastIndexOf('</svg>');
    var inner = (a >= 0 && b > a) ? clean.slice(a + 1, b) : '';
    return { inner: inner, viewBox: vb };
  }
  function renderRegionsComponent(comp, interactive, st) {
    var scene = comp.scene || {};
    var width = num(scene.width, 360), height = num(scene.height, 240);
    var bg = sanitizeSvgInner(scene.backgroundSvg || '');
    var regions = Array.isArray(scene.regions) ? scene.regions : [];
    var selected = interactive ? (st.regionPicks || []) : [];
    var body = '<svg class="ab-regions-svg" viewBox="0 0 ' + width + ' ' + height + '" role="img" aria-label="' + esc(interactive ? '可点选区域图' : '示意图') + '">';
    body += bg.inner;
    if (!interactive) {
      // static hints only in figure? keep clean diagram without answer ids/selection
      body += regions.map(function (r) {
        return regionShape(r, false, false);
      }).join('');
    } else {
      body += regions.map(function (r) {
        var on = selected.indexOf(r.id) >= 0;
        return regionShape(r, true, on);
      }).join('');
    }
    body += '</svg>';
    if (!interactive) {
      return '<figure class="ab-figure">' + body + (comp.caption ? '<figcaption>' + esc(comp.caption) + '</figcaption>' : '') + '</figure>';
    }
    var didText = (st.regionPicks || []).join(' ');
    return '<div class="ab-regions-wrap">'
      + (comp.caption ? '<div class="ab-board-caption">' + esc(comp.caption) + '</div>' : '')
      + body
      + '<div class="go-cap" id="regionCap">' + esc(didText || '·') + '</div></div>';
  }
  function regionShape(r, interactive, on) {
    var x = num(r.x, 0), y = num(r.y, 0), w = num(r.w, 24), h = num(r.h, 24);
    var shape = r.shape || 'rect';
    var attrs = '';
    if (shape === 'circle' || shape === 'ellipse') {
      attrs = '<ellipse cx="' + (x + w / 2) + '" cy="' + (y + h / 2) + '" rx="' + (w / 2) + '" ry="' + (h / 2) + '"/>';
    } else if (shape === 'poly' && Array.isArray(r.points) && r.points.length >= 3) {
      var pts = r.points.map(function (p) { return Array.isArray(p) ? (p[0] + ',' + p[1]) : (p.x + ',' + p.y); }).join(' ');
      attrs = '<polygon points="' + esc(pts) + '"/>';
    } else {
      attrs = '<rect x="' + x + '" y="' + y + '" width="' + w + '" height="' + h + '" rx="6"/>';
    }
    if (!interactive) {
      return '<g class="ab-region-static" pointer-events="none">' + '<g class="ab-region-shape" style="fill:rgba(156,198,210,.08);stroke:rgba(156,198,210,.55);stroke-width:1.4">' + attrs + '</g>'
        + (r.label ? '<text class="ab-region-label" x="' + (x + w / 2) + '" y="' + (y + h / 2) + '">' + esc(r.label) + '</text>' : '') + '</g>';
    }
    return '<g class="ab-region' + (on ? ' on' : '') + '" data-act="region" data-id="' + esc(r.id) + '" role="button" tabindex="0" aria-label="区域 ' + esc(r.label || r.id) + '" aria-pressed="' + (on ? 'true' : 'false') + '">'
      + '<g class="ab-region-shape">' + attrs + '</g>'
      + (r.label ? '<text class="ab-region-label" x="' + (x + w / 2) + '" y="' + (y + h / 2) + '">' + esc(r.label) + '</text>' : '') + '</g>';
  }

  function renderCanvasComponent(comp, interactive, st) {
    var scene = comp.scene || {};
    var width = num(scene.width, 360), height = num(scene.height, 240);
    var bg = sanitizeSvgInner(scene.backgroundSvg || '');
    if (!interactive) {
      var svg0 = '<svg viewBox="0 0 ' + width + ' ' + height + '"><rect width="' + width + '" height="' + height + '" fill="rgba(9,14,19,.35)"/>' + bg.inner + '</svg>';
      return '<figure class="ab-figure">' + svg0 + (comp.caption ? '<figcaption>' + esc(comp.caption) + '</figcaption>' : '') + '</figure>';
    }
    var tools = (Array.isArray(comp.interactionTools) ? comp.interactionTools : (st.tools || scene.tools || ['pen', 'line', 'rect', 'eraser']));
    var toolNow = (st.canvas && st.canvas.tool) || tools[0];
    var toolLabels = { pen: '画笔', line: '直线', rect: '矩形', eraser: '橡皮', text: '文字' };
    var toolbar = '<div class="ab-canvas-tools" role="toolbar" aria-label="绘图工具">';
    for (var i = 0; i < tools.length; i++) {
      var tl = tools[i];
      toolbar += '<button type="button" class="ab-tool' + (toolNow === tl ? ' on' : '') + '" data-act="canvas-tool" data-tool="' + esc(tl) + '">' + esc(toolLabels[tl] || tl) + '</button>';
    }
    toolbar += '<button type="button" class="ab-tool" data-act="canvas-clear">清空</button></div>';
    var shapes = canvasShapesSvg(st);
    return '<div class="ab-canvas-wrap">' + toolbar
      + '<svg class="ab-canvas-svg" data-ab-canvas viewBox="0 0 ' + width + ' ' + height + '" role="application" aria-label="绘图画布">'
      + '<rect x="0" y="0" width="' + width + '" height="' + height + '" fill="transparent"/>' + bg.inner
      + '<g data-ab-canvas-strokes>' + shapes + '</g></svg>'
      + '<div class="go-cap" id="canvasCap">' + esc(st.canvas && st.canvas.strokes.length ? ('已画 ' + st.canvas.strokes.length + ' 笔') : '在画布上作画') + '</div></div>';
  }
  function canvasShapesSvg(st) {
    var strokes = (st.canvas && Array.isArray(st.canvas.strokes)) ? st.canvas.strokes : [];
    var out = [];
    for (var i = 0; i < strokes.length; i++) {
      var s = strokes[i];
      if (!s) continue;
      var color = s.color || '#9CC6D2';
      var sw = num(s.width, 2.2);
      if (s.tool === 'rect') {
        var xs = Math.min(s.x1, s.x2), ys = Math.min(s.y1, s.y2);
        out.push('<rect x="' + xs + '" y="' + ys + '" width="' + Math.abs(s.x2 - s.x1) + '" height="' + Math.abs(s.y2 - s.y1) + '" fill="none" stroke="' + color + '" stroke-width="' + sw + '" rx="3"/>');
      } else if (s.tool === 'line') {
        out.push('<line x1="' + s.x1 + '" y1="' + s.y1 + '" x2="' + s.x2 + '" y2="' + s.y2 + '" stroke="' + color + '" stroke-width="' + sw + '" stroke-linecap="round"/>');
      } else {
        var pts = Array.isArray(s.points) ? s.points : [];
        if (pts.length === 1) {
          out.push('<circle cx="' + pts[0][0] + '" cy="' + pts[0][1] + '" r="' + (sw / 2) + '" fill="' + color + '"/>');
        } else if (pts.length > 1) {
          out.push('<polyline points="' + pts.map(function (p) { return p[0].toFixed(1) + ',' + p[1].toFixed(1); }).join(' ') + '" fill="none" stroke="' + color + '" stroke-width="' + sw + '" stroke-linecap="round" stroke-linejoin="round"/>');
        }
      }
    }
    return out.join('');
  }

  function renderContent(doc) {
    ensureCss();
    var content = Array.isArray(doc && doc.content) ? doc.content : [];
    var html = '<div class="ab-content">';
    for (var i = 0; i < content.length; i++) {
      var c = content[i] || {};
      switch (c.type) {
        case 'markdown':
          html += renderMarkdown(c.text || '');
          break;
        case 'callout':
          html += '<div class="ab-callout tone-' + esc(c.tone || 'info') + '">'
            + (c.title ? '<div class="ab-callout-title">' + esc(c.title) + '</div>' : '')
            + '<div class="ab-callout-text">' + renderMarkdown(c.text || '') + '</div></div>';
          break;
        case 'table': {
          var headers = Array.isArray(c.headers) ? c.headers : [];
          var rows = Array.isArray(c.rows) ? c.rows : [];
          html += '<div class="ab-table-wrap"><table class="ab-table">'
            + (c.caption ? '<caption>' + esc(c.caption) + '</caption>' : '');
          if (headers.length) {
            html += '<thead><tr>' + headers.map(function (h) { return '<th>' + esc(h) + '</th>'; }).join('') + '</tr></thead>';
          }
          html += '<tbody>' + rows.map(function (row) {
            var cells = Array.isArray(row) ? row : [row];
            return '<tr>' + cells.map(function (x) { return '<td>' + esc(x) + '</td>'; }).join('') + '</tr>';
          }).join('') + '</tbody></table></div>';
          break;
        }
        case 'svg': {
          var cleanSvg = sanitizeSvg(c.svg || '');
          if (cleanSvg) {
            html += '<figure class="ab-figure plain">' + cleanSvg + (c.caption ? '<figcaption>' + esc(c.caption) + '</figcaption>' : '') + '</figure>';
          }
          break;
        }
        case 'board':
          html += renderBoardComponent(c, false, null);
          break;
        case 'regions':
          html += renderRegionsComponent(c, false, null);
          break;
        case 'canvas':
          html += renderCanvasComponent(c, false, null);
          break;
        case 'html':
          // Legacy/static fallback only: sanitize, non-interactive.
          html += '<div class="ab-html">' + sanitizeLegacyHtml(c.html || '') + '</div>';
          break;
        default:
          if (c.text) html += renderMarkdown(c.text);
      }
    }
    return html + '</div>';
  }

  // ---------------------------------------------------------------- interaction state
  function sideDefault(doc) {
    var inter = (doc && doc.interaction) || {};
    var sides = Array.isArray(inter.sides) ? inter.sides : [];
    if (inter.defaultSide) return inter.defaultSide;
    if (sides.length) return sides[0];
    var types = (doc && doc.scene && Array.isArray(doc.scene.pieceTypes)) ? doc.scene.pieceTypes : [];
    return types.length ? (types[0].side || types[0].id || '') : '';
  }
  function pieceTypesForSide(scene, side) {
    var types = (scene && Array.isArray(scene.pieceTypes)) ? scene.pieceTypes : [];
    var list = types.filter(function (t) { return t && (t.side === side || t.id === side); });
    if (!list.length) list = types.slice(0, 1);
    return list;
  }
  function defaultPieceType(scene, side) {
    var list = pieceTypesForSide(scene, side);
    return list.length ? list[0].id : side;
  }
  function newState(doc) {
    var inter = (doc && doc.interaction) || {};
    var tools = Array.isArray(inter.tools) ? inter.tools : ((doc && doc.scene && doc.scene.tools) || ['pen', 'line', 'rect', 'eraser']);
    return {
      interaction: inter,
      side: sideDefault(doc),
      picks: [],
      moves: [],
      moveFrom: null,
      regionPicks: [],
      choices: [],
      text: '',
      code: '',
      canvas: { tool: tools[0] || 'pen', strokes: [], drawing: null },
      pieceType: defaultPieceType(doc && doc.scene, sideDefault(doc)),
      order: [],
      spoken: false,
      tableCells: {},
      match: {},
      did: ''
    };
  }

  function stateForDid(doc, st) {
    var inter = (doc && doc.interaction) || {};
    var scene = (doc && doc.scene) || {};
    if (inter.type === 'board') {
      if (inter.mode === 'move') {
        return (st.moves || []).map(function (m) {
          return coordLabel(m.from.x, m.from.y) + '->' + coordLabel(m.to.x, m.to.y);
        }).join(' ');
      }
      var sides = Array.isArray(inter.sides) ? inter.sides : [];
      return (st.picks || []).map(function (p) {
        var lab = coordLabel(p.x, p.y);
        var withSide = p.side && String(p.side) !== 'mark' && String(p.side) !== '';
        if (withSide && (sides.length > 0 || inter.mode === 'place' || inter.mode === 'select')) {
          var sideTypes = pieceTypesForSide(scene, p.side);
          var multiType = sideTypes.length > 1 && p.type && String(p.type) !== String(p.side);
          return lab + '(' + p.side + (multiType ? ':' + p.type : '') + ')';
        }
        return lab;
      }).join(' ');
    }
    if (inter.type === 'regions') return (st.regionPicks || []).join(' ');
    if (inter.type === 'choice') return (st.choices || []).join('、');
    if (inter.type === 'order') return (st.order || []).join('→');
    if (inter.type === 'match') {
      var mp = st.match || {};
      var pairs = [];
      Object.keys(mp).forEach(function (k) {
        var r = String(mp[k] == null ? '' : mp[k]).trim();
        if (r) pairs.push({ left: k, right: r });
      });
      if (!pairs.length) return '';
      return JSON.stringify({ pairs: pairs });
    }
    if (inter.type === 'table') {
      var cells = [];
      var tc = st.tableCells || {};
      Object.keys(tc).sort().forEach(function (k) {
        var val = String(tc[k] == null ? '' : tc[k]).trim();
        if (!val) return;
        var parts = k.split(',');
        cells.push({ r: Number(parts[0]), c: Number(parts[1]), value: val });
      });
      if (!cells.length) return '';
      return JSON.stringify({ cells: cells });
    }
    if (inter.type === 'speak') {
      if (!st.spoken) return '';
      var mats = Array.isArray(inter.material) ? inter.material : [];
      return '[speak] 已朗读：' + String(mats[0] || '').slice(0, 80);
    }
    if (inter.type === 'code') return st.code || '';
    if (inter.type === 'canvas') {
      var strokes = (st.canvas && st.canvas.strokes) || [];
      if (!strokes.length) return '';
      return '[canvas] ' + JSON.stringify({ strokes: strokes });
    }
    return st.text || '';
  }
  function didFromState(doc, st) {
    return stateForDid(doc, st);
  }

  function cellOccupied(scene, x, y) {
    var pieces = (scene && Array.isArray(scene.pieces)) ? scene.pieces : [];
    for (var i = 0; i < pieces.length; i++) {
      if (pieces[i] && num(pieces[i].x, -1) === x && num(pieces[i].y, -1) === y) return pieces[i];
    }
    return null;
  }

  function click(doc, act, el, st) {
    var inter = (doc && doc.interaction) || {};
    var scene = (doc && doc.scene) || {};
    if (act === 'side') {
      st.side = el.getAttribute('data-side') || '';
      st.pieceType = defaultPieceType(scene, st.side);
      return { changed: true };
    }
    if (act === 'piece') {
      st.pieceType = el.getAttribute('data-type') || '';
      st.side = el.getAttribute('data-side') || st.side || '';
      return { changed: true };
    }
    if (act === 'cell') {
      var r = +el.getAttribute('data-r'), c = +el.getAttribute('data-c');
      var w = num(scene.w, 9), h = num(scene.h, w);
      if (!(r >= 0 && r < h && c >= 0 && c < w)) return { changed: false };
      var x = c, y = r;
      var occ = cellOccupied(scene, x, y);
      var policy = inter.occupiedPolicy || 'block';
      if (inter.mode === 'move') {
        if (!st.moveFrom) {
          if (!occ) return { changed: false, msg: '先点一枚棋子' };
          st.moveFrom = { x: x, y: y };
          return { changed: true };
        }
        if (st.moveFrom.x === x && st.moveFrom.y === y) { st.moveFrom = null; return { changed: true }; }
        if (!st.moves) st.moves = [];
        st.moves.push({ from: { x: st.moveFrom.x, y: st.moveFrom.y }, to: { x: x, y: y } });
        st.moveFrom = null;
        return { changed: true };
      }
      if (inter.mode === 'mark') {
        if (occ && policy !== 'allow') return { changed: false, msg: '该位置已有棋子' };
        if (!st.picks) st.picks = [];
        var idx = -1;
        for (var i = 0; i < st.picks.length; i++) if (st.picks[i].x === x && st.picks[i].y === y) { idx = i; break; }
        if (idx >= 0) {
          if (inter.multi) st.picks.splice(idx, 1);
          else st.picks = [];
        } else {
          var pk = { x: x, y: y, side: '', type: 'mark' };
          if (inter.multi) st.picks.push(pk);
          else st.picks = [pk];
        }
        return { changed: true };
      }
      if (inter.mode === 'place' || inter.mode === 'select') {
        if (occ && policy === 'block') return { changed: false, msg: '该位置已有棋子' };
        if (!st.picks) st.picks = [];
        var idxp = -1;
        for (var j = 0; j < st.picks.length; j++) if (st.picks[j].x === x && st.picks[j].y === y) { idxp = j; break; }
        if (idxp >= 0) {
          if (inter.multi) st.picks.splice(idxp, 1);
          else st.picks = [];
        } else {
          var side = st.side || sideDefault(doc);
          if (inter.mode === 'select' && occ) side = occ.side || occ.type || side;
          var typ = null;
          if (inter.mode === 'select' && occ) typ = occ.type;
          else if (st.pieceType && pieceTypesForSide(scene, side).some(function (t) { return t.id === st.pieceType; })) typ = st.pieceType;
          else {
            var pt = typeForSide(scene, side);
            typ = pt ? pt.id : side;
          }
          if (!typ && side) typ = side;
          var pk2 = { x: x, y: y, side: side, type: typ || side || 'piece' };
          if (inter.multi) st.picks.push(pk2);
          else st.picks = [pk2];
        }
        return { changed: true };
      }
      return { changed: false };
    }
    if (act === 'region') {
      var id = el.getAttribute('data-id') || '';
      if (!st.regionPicks) st.regionPicks = [];
      var at = st.regionPicks.indexOf(id);
      if (at >= 0) st.regionPicks.splice(at, 1);
      else if (inter.multi) st.regionPicks.push(id);
      else st.regionPicks = [id];
      return { changed: true };
    }
    if (act === 'choice') {
      var v = el.getAttribute('data-v') || '';
      if (!st.choices) st.choices = [];
      var ci = st.choices.indexOf(v);
      if (inter.multi) {
        if (ci >= 0) st.choices.splice(ci, 1); else st.choices.push(v);
      } else {
        st.choices = [v];
      }
      return { changed: true };
    }
    if (act === 'canvas-tool') {
      if (!st.canvas) st.canvas = { tool: 'pen', strokes: [], drawing: null };
      st.canvas.tool = el.getAttribute('data-tool') || 'pen';
      return { changed: true };
    }
    if (act === 'canvas-clear') {
      if (!st.canvas) st.canvas = { tool: 'pen', strokes: [], drawing: null };
      st.canvas.strokes = [];
      st.canvas.drawing = null;
      return { changed: true };
    }
    if (act === 'order-item') {
      var val = el.getAttribute('data-v') || '';
      if (!st.order) st.order = [];
      var oi = st.order.indexOf(val);
      if (oi >= 0) st.order.splice(oi, 1);
      else st.order.push(val);
      return { changed: true };
    }
    if (act === 'order-reset') {
      st.order = [];
      return { changed: true };
    }
    if (act === 'speak-done') {
      st.spoken = !st.spoken;
      return { changed: true };
    }
    return { changed: false };
  }

  function renderInteraction(doc, st) {
    ensureCss();
    var inter = (doc && doc.interaction) || {};
    var type = inter.type || 'text';
    if (!st) st = newState(doc);
    if (type === 'board') {
      var comp = { type: 'board', scene: doc.scene || {}, caption: '' };
      return renderBoardComponent(comp, true, Object.assign({}, st, { interaction: inter }));
    }
    if (type === 'regions') {
      var rcomp = { type: 'regions', scene: doc.scene || {}, caption: '' };
      return renderRegionsComponent(rcomp, true, st);
    }
    if (type === 'canvas') {
      var ccomp = { type: 'canvas', scene: doc.scene || {}, caption: '', interactionTools: inter.tools };
      var st2 = Object.assign({}, st);
      st2.tools = Array.isArray(inter.tools) ? inter.tools : ((doc.scene && doc.scene.tools) || ['pen', 'line', 'rect', 'eraser']);
      return renderCanvasComponent(ccomp, true, st2);
    }
    if (type === 'match') {
      var lefts = Array.isArray(inter.left) ? inter.left : [];
      var rights = Array.isArray(inter.right) ? inter.right : [];
      var mm = st.match || {};
      var mh = '<div class="ab-match">';
      if (inter.prompt) mh += '<div class="ab-grid-prompt">' + esc(inter.prompt) + '</div>';
      for (var mli = 0; mli < lefts.length; mli++) {
        var lv = String(lefts[mli] == null ? '' : lefts[mli]);
        var cur = mm[lv] != null ? mm[lv] : '';
        mh += '<div class="ab-match-row"><div class="ab-match-left">' + esc(lv) + '</div>'
          + '<select class="ab-match-select" data-match-left="' + esc(lv) + '" aria-label="为 ' + esc(lv) + ' 选择配对">'
          + '<option value="">请选择</option>';
        for (var mri = 0; mri < rights.length; mri++) {
          var rv = String(rights[mri] == null ? '' : rights[mri]);
          mh += '<option value="' + esc(rv) + '"' + (cur === rv ? ' selected' : '') + '>' + esc(rv) + '</option>';
        }
        mh += '</select></div>';
      }
      return mh + '</div>';
    }
    if (type === 'table') {
      var headers = Array.isArray(inter.headers) ? inter.headers : [];
      var rows = Array.isArray(inter.rows) ? inter.rows : [];
      var ncols = Math.max(headers.length, rows.reduce(function (m, r) { return Math.max(m, Array.isArray(r) ? r.length : 0); }, 0), 1);
      var tcells = st.tableCells || {};
      var th = '<div class="ab-grid-wrap">';
      if (inter.prompt) th += '<div class="ab-grid-prompt" style="padding:6px 8px">' + esc(inter.prompt) + '</div>';
      th += '<table class="ab-grid-input"><thead><tr><th></th>';
      for (var hc = 0; hc < ncols; hc++) {
        var htxt = headers[hc] != null ? String(headers[hc]) : String.fromCharCode(65 + hc);
        th += '<th>' + esc(htxt) + '</th>';
      }
      th += '</tr></thead><tbody>';
      for (var tr = 0; tr < rows.length; tr++) {
        th += '<tr><td class="ab-rowhead">' + (tr + 1) + '</td>';
        var row = Array.isArray(rows[tr]) ? rows[tr] : [];
        for (var tcol = 0; tcol < ncols; tcol++) {
          var key = tr + ',' + tcol;
          var initial = tcells[key] != null ? tcells[key] : (row[tcol] != null ? String(row[tcol]) : '');
          th += '<td><input class="ab-cell-input" data-table-cell="1" data-r="' + tr + '" data-c="' + tcol + '" aria-label="第' + (tr + 1) + '行第' + (tcol + 1) + '列" value="' + esc(initial) + '" spellcheck="false"></td>';
        }
        th += '</tr>';
      }
      return th + '</tbody></table></div>';
    }
    if (type === 'order') {
      var items = Array.isArray(inter.items) ? inter.items : [];
      if (!items.length) return '<textarea class="tbox" data-field="did" spellcheck="false"></textarea>';
      var seq = st.order || [];
      var oh = '<div class="ab-order"><div class="ab-order-head"><span>' + esc(inter.prompt || '按正确顺序依次点击条目') + '</span>'
        + (seq.length ? '<button type="button" class="link" data-act="order-reset">重排</button>' : '') + '</div>'
        + '<div class="ab-order-seq" data-ab-order-seq aria-live="polite">' + (seq.length ? esc(seq.join(' → ')) : '·') + '</div>'
        + '<div class="ab-order-items" role="group" aria-label="可排序条目">';
      for (var oi = 0; oi < items.length; oi++) {
        var it = String(items[oi] == null ? '' : items[oi]);
        var pos = seq.indexOf(it);
        oh += '<button type="button" class="ab-order-item' + (pos >= 0 ? ' on' : '') + '" data-act="order-item" data-v="' + esc(it) + '" aria-pressed="' + (pos >= 0 ? 'true' : 'false') + '">'
          + (pos >= 0 ? '<span class="ab-order-num">' + (pos + 1) + '</span>' : '') + esc(it) + '</button>';
      }
      return oh + '</div></div>';
    }
    if (type === 'speak') {
      var mats = Array.isArray(inter.material) ? inter.material : [];
      var checks = Array.isArray(inter.checklist) ? inter.checklist : [];
      var sh = '<div class="ab-speak">';
      if (inter.prompt) sh += '<div class="ab-speak-prompt">' + esc(inter.prompt) + '</div>';
      sh += '<div class="ab-speak-material" aria-label="朗读材料">';
      if (mats.length) {
        for (var mi = 0; mi < mats.length; mi++) sh += '<div class="ab-speak-line">' + esc(mats[mi]) + '</div>';
      } else {
        sh += '<div class="ab-speak-line">（按题目要求朗读）</div>';
      }
      sh += '</div>';
      if (checks.length) {
        sh += '<ul class="ab-speak-check">' + checks.map(function (c) { return '<li>' + esc(c) + '</li>'; }).join('') + '</ul>';
      }
      sh += '<div class="ab-speak-actions"><button type="button" class="ab-speak-btn' + (st.spoken ? ' on' : '') + '" data-act="speak-done" aria-pressed="' + (st.spoken ? 'true' : 'false') + '">'
        + (st.spoken ? '已完成朗读 · 点击取消' : '完成朗读/口述练习') + '</button>'
        + (st.spoken ? '<span class="ab-speak-state">已标记完成，可以提交</span>' : '<span class="ab-speak-prompt">先按材料朗读，再点完成</span>')
        + '</div></div>';
      return sh;
    }
    if (type === 'choice') {
      var opts = Array.isArray(inter.options) ? inter.options : [];
      if (!opts.length) return '<textarea class="tbox" data-field="did" spellcheck="false">' + esc(st.text || st.did || '') + '</textarea>';
      var h = '<div class="ab-choice" role="' + (inter.multi ? 'group' : 'radiogroup') + '" aria-label="选项">';
      for (var i = 0; i < opts.length; i++) {
        var v = String(opts[i] == null ? '' : opts[i]);
        var on = (st.choices || []).indexOf(v) >= 0;
        h += '<button type="button" class="opt' + (on ? ' on' : '') + (inter.multi ? ' multi' : '') + '" data-act="choice" data-v="' + esc(v) + '" role="' + (inter.multi ? 'checkbox' : 'radio') + '" aria-checked="' + (on ? 'true' : 'false') + '"><i></i><span>' + esc(v) + '</span></button>';
      }
      return h + '</div>';
    }
    if (type === 'code') {
      var lang = inter.language || 'text';
      var val = st.code != null ? st.code : (st.did || inter.starter || '');
      return '<div class="ab-code-lang">' + esc(lang) + '</div><textarea class="tbox codebox" data-field="did" spellcheck="false" placeholder="' + esc(inter.placeholder || '') + '">' + esc(val) + '</textarea>';
    }
    // text
    var tval = st.text != null ? st.text : (st.did || '');
    return '<textarea class="tbox" data-field="did" spellcheck="false" placeholder="' + esc(inter.placeholder || '') + '">' + esc(tval) + '</textarea>';
  }

  // ---------------------------------------------------------------- legacy conversion
  function fromLegacy(lookHtml, control) {
    control = (control && typeof control === 'object') ? control : { type: 'text' };
    var doc = {
      schema_version: 'artboard-1',
      task: '',
      design: { title: '', source: '', difficulty: 'medium' },
      content: [],
      interaction: { type: 'text' },
      answer_key: {},
      verifier: 'rubric-v1',
      _legacy: true
    };
    if (lookHtml && String(lookHtml).trim()) {
      doc.content.push({ type: 'html', html: String(lookHtml), legacy: true });
    }
    var ctype = control.type || 'text';
    if (ctype === 'board') {
      var size = clamp(num(control.size, 5), 2, 19);
      var ptypes = [];
      var pieces = [];
      var stones = Array.isArray(control.stones) ? control.stones : [];
      for (var i = 0; i < stones.length; i++) {
        var s = stones[i];
        if (!Array.isArray(s) || s.length < 2) continue;
        var r = num(s[0], -1), c = num(s[1], -1);
        if (r < 0 || c < 0 || r >= size || c >= size) continue;
        var col = s.length >= 3 ? String(s[2]) : 'b';
        var typ = (col === 'w' || col === 'white') ? 'white' : 'black';
        if (!ptypes.some(function (t) { return t.id === typ; })) {
          ptypes.push({
            id: typ, label: typ === 'white' ? '白' : '黑', side: typ, shape: 'circle',
            color: typ === 'white' ? '#F5F7F8' : '#1B2026',
            stroke: typ === 'white' ? '#B7C1CA' : '#58616D', glyph: ''
          });
        }
        pieces.push({ x: c, y: r, type: typ, side: typ });
      }
      if (!ptypes.length) {
        ptypes.push({ id: 'black', label: '黑', side: 'black', shape: 'circle', color: '#1B2026', stroke: '#58616D', glyph: '' });
      }
      var scene = {
        kind: 'board', w: size, h: size, shape: 'grid', theme: 'wood', placement: 'intersection',
        pieceTypes: ptypes, pieces: pieces, stars: [], sides: [], showCoords: true, caption: ''
      };
      doc.scene = scene;
      doc.content.push({ type: 'board', scene: scene, caption: '' });
      var points = [];
      var ans = control.answer;
      if (Array.isArray(ans)) {
        if (ans.length && Array.isArray(ans[0])) {
          ans.forEach(function (p) {
            if (Array.isArray(p) && p.length >= 2) {
              var rr = num(p[0], -1), cc = num(p[1], -1);
              if (rr >= 0 && cc >= 0 && rr < size && cc < size) points.push({ x: cc, y: rr });
            }
          });
        } else if (ans.length >= 2) {
          var rr2 = num(ans[0], -1), cc2 = num(ans[1], -1);
          if (rr2 >= 0 && cc2 >= 0 && rr2 < size && cc2 < size) points.push({ x: cc2, y: rr2 });
        }
      }
      var multi = !!control.multi || points.length > 1;
      doc.interaction = { type: 'board', mode: 'mark', sides: [], canPickSides: false, defaultSide: '', occupiedPolicy: 'block', multi: multi, requiredCount: points.length };
      doc.answer_key = { points: points };
      doc.verifier = 'board-v1';
    } else if (ctype === 'choice') {
      var opts = Array.isArray(control.options) ? control.options.map(String) : [];
      var multi = Array.isArray(control.answer);
      doc.interaction = { type: 'choice', options: opts, multi: multi };
      if (multi) doc.answer_key = { choices: control.answer.map(String) };
      else doc.answer_key = { choice: String(control.answer == null ? '' : control.answer) };
      doc.verifier = 'choice-v1';
    } else {
      doc.interaction = { type: 'text', placeholder: '', multiline: true };
      doc.answer_key = { key_points: [], reference_answer: '', rubric: [] };
      doc.verifier = 'rubric-v1';
    }
    return doc;
  }

  function normalizeDocFrontend(doc, round) {
    if (doc && typeof doc === 'object' && doc.schema_version === 'artboard-1' && Array.isArray(doc.content) && doc.interaction) {
      return doc;
    }
    return fromLegacy(round && round.look_html, round && round.control);
  }

  // ---------------------------------------------------------------- render self-check (real DOM/geometry)
  function renderCheck(root, doc) {
    ensureCss();
    var issues = [];
    var metrics = {};
    if (!root) {
      return { ok: false, issues: ['missing render root'], metrics: metrics };
    }
    var look = root.querySelector('.look');
    var ctrl = root.querySelector('.ctrl');
    if (look && !look.children.length) issues.push('look region is empty');
    if (ctrl && !ctrl.children.length) issues.push('control region is empty');
    if (look) {
      var svgs = look.querySelectorAll('svg');
      metrics.svgCount = svgs.length;
      svgs.forEach(function (svg) {
        if (!svg.getAttribute('viewBox')) issues.push('svg missing viewBox');
      });
      var paths = look.querySelectorAll('svg path');
      metrics.pathCount = paths.length;
      var defaultBlack = 0;
      paths.forEach(function (p) {
        var f = p.getAttribute('fill');
        if (!f) defaultBlack++;
        var cs = getComputedStyle(p);
        if (cs.fill === 'rgb(0, 0, 0)' && cs.stroke !== 'none' && f !== '#000000' && f !== '#000' && f !== 'black') {
          // open path rendered as black fill is almost always the filled-polyline bug
          defaultBlack++;
        }
      });
      metrics.defaultBlackPaths = defaultBlack;
      if (defaultBlack > 0) issues.push(defaultBlack + ' path(s) may default-fill black');
      var imgs = look.querySelectorAll('img');
      metrics.imgCount = imgs.length;
      var scripts = look.querySelectorAll('script,iframe,object,embed');
      if (scripts.length) issues.push('legacy sanitizer left unsafe tags');
    }
    var inter = (doc && doc.interaction) || {};
    var type = inter.type || 'text';
    metrics.interaction = type;
    if (type === 'board') {
      var board = root.querySelector('#goWrap svg');
      metrics.boardSvg = !!board;
      if (!board) issues.push('board interaction did not mount an svg');
      var cells = root.querySelectorAll('[data-act="cell"]').length;
      metrics.boardCells = cells;
      var scene = (doc && doc.scene) || {};
      var w = num(scene.w, 9), h = num(scene.h, w);
      metrics.boardTargetsExpected = w * h;
      if (cells !== w * h) issues.push('board click targets mismatch: ' + cells + '/' + (w * h));
      var pieces = root.querySelectorAll('#goWrap .ab-piece').length;
      metrics.renderedPieces = pieces;
      metrics.expectedPieces = Array.isArray(scene.pieces) ? scene.pieces.length : 0;
      if (pieces !== metrics.expectedPieces) issues.push('rendered piece count mismatch: ' + pieces + '/' + metrics.expectedPieces);
      var byType = {};
      root.querySelectorAll('#goWrap .ab-piece').forEach(function (el) {
        var t = el.getAttribute('data-piece-type') || '';
        byType[t] = (byType[t] || 0) + 1;
      });
      metrics.renderedPiecesByType = byType;
      var sides = root.querySelectorAll('.ab-side').length;
      metrics.sideButtons = sides;
      if ((inter.canPickSides || (Array.isArray(inter.sides) && inter.sides.length > 1)) && inter.mode === 'place' && sides < 2) {
        issues.push('place task with multiple sides exposes fewer than 2 side buttons');
      }
    } else if (type === 'regions') {
      var regTargets = root.querySelectorAll('[data-act="region"]').length;
      var scene2 = (doc && doc.scene) || {};
      metrics.regionTargets = regTargets;
      metrics.regionExpected = Array.isArray(scene2.regions) ? scene2.regions.length : 0;
      if (regTargets !== metrics.regionExpected || regTargets === 0) issues.push('region click targets mismatch');
      var rsvg = root.querySelector('.ab-regions-svg');
      if (!rsvg || !rsvg.getAttribute('viewBox')) issues.push('regions svg missing');
    } else if (type === 'canvas') {
      var csvg = root.querySelector('[data-ab-canvas]');
      metrics.canvas = !!csvg;
      if (!csvg) issues.push('canvas interaction did not mount');
      var tools = root.querySelectorAll('[data-act="canvas-tool"]').length;
      metrics.canvasTools = tools;
      if (!tools) issues.push('canvas toolbar missing tools');
    } else if (type === 'choice') {
      var opts = root.querySelectorAll('.opt').length;
      metrics.options = opts;
      if (opts < 2) issues.push('choice options < 2');
    } else if (type === 'match') {
      var mselects = root.querySelectorAll('.ab-match-select').length;
      metrics.matchSelects = mselects;
      if (mselects < 2) issues.push('match selects < 2');
    } else if (type === 'table') {
      var tinputs = root.querySelectorAll('.ab-cell-input').length;
      metrics.tableInputs = tinputs;
      if (tinputs < 1) issues.push('table inputs missing');
    } else if (type === 'order') {
      var oitems = root.querySelectorAll('.ab-order-item').length;
      metrics.orderItems = oitems;
      if (oitems < 2) issues.push('order items < 2');
    } else if (type === 'speak') {
      var sline = root.querySelectorAll('.ab-speak-line').length;
      metrics.speakLines = sline;
      if (sline < 1) issues.push('speak material missing');
      if (!root.querySelector('[data-act="speak-done"]')) issues.push('speak completion button missing');
    } else {
      var boxes = root.querySelectorAll('textarea.tbox').length;
      metrics.textboxes = boxes;
      if (boxes !== 1) issues.push('text/code control missing textarea');
    }
    // overflow / clipping against surface & viewport
    var surface = root.closest ? (root.closest('#surface') || root) : root;
    var sr = surface.getBoundingClientRect();
    var overflow = [];
    root.querySelectorAll('.look > *, .ctrl > *').forEach(function (el) {
      var r = el.getBoundingClientRect();
      if (r.right > Math.max(sr.right, window.innerWidth) + 3) overflow.push(el.className || el.tagName);
    });
    metrics.overflow = overflow;
    if (overflow.length) issues.push('content overflows horizontally: ' + overflow.slice(0, 3).join(','));
    return { ok: issues.length === 0, issues: issues, metrics: metrics };
  }

  window.Artboard = {
    ensureCss: ensureCss,
    renderContent: renderContent,
    renderInteraction: renderInteraction,
    renderCheck: renderCheck,
    newState: newState,
    click: click,
    didFromState: didFromState,
    stateForDid: stateForDid,
    fromLegacy: fromLegacy,
    normalizeDoc: normalizeDocFrontend,
    sanitizeSvg: sanitizeSvg,
    sanitizeLegacyHtml: sanitizeLegacyHtml,
    canvasShapesSvg: canvasShapesSvg,
    coordLabel: coordLabel,
    parseCoordLabel: parseCoordLabel,
    colorOf: colorOf
  };
  ensureCss();
})();
