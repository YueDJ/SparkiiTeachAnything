/* Post-render probe injected by the host inside the sandboxed iframe.
   Measures layout/typography/security heuristics and reports via postMessage.
   It is part of the host (QA instrumentation), not part of the page contract. */
(function () {
  'use strict';
  function parseColor(s) {
    if (!s) return null;
    var m = String(s).match(/rgba?\(([^)]+)\)/);
    if (!m) return null;
    var p = m[1].split(',').map(function (x) { return parseFloat(x); });
    if (p.length < 3) return null;
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  }
  function lum(c) {
    var f = function (v) { v = v / 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
  }
  function contrast(a, b) {
    var l1 = lum(a), l2 = lum(b);
    if (l1 < l2) { var t = l1; l1 = l2; l2 = t; }
    return (l1 + 0.05) / (l2 + 0.05);
  }
  function effectiveBg(el) {
    var cur = el;
    while (cur && cur.nodeType === 1) {
      var cs = getComputedStyle(cur);
      if (cs.backgroundImage && cs.backgroundImage !== 'none') return null; // gradient/art background: contrast heuristic not applicable
      var c = parseColor(cs.backgroundColor);
      if (c && c.a > 0.55) {
        // flatten over shell base if semi-transparent
        var base = parseColor(getComputedStyle(document.body).backgroundColor) || { r: 11, g: 16, b: 21 };
        var a = c.a;
        return { r: c.r * a + base.r * (1 - a), g: c.g * a + base.g * (1 - a), b: c.b * a + base.b * (1 - a), a: 1 };
      }
      cur = cur.parentElement;
    }
    var theme = document.documentElement.getAttribute('data-sp-theme');
    return theme === 'light' ? { r: 238, g: 242, b: 245, a: 1 } : { r: 11, g: 16, b: 21, a: 1 };
  }
  function hasDirectText(el) {
    for (var i = 0; i < el.childNodes.length; i++) {
      var n = el.childNodes[i];
      if (n.nodeType === 3 && n.nodeValue && n.nodeValue.trim()) return true;
    }
    return false;
  }
  function isVisible(el, r) {
    if (!r || r.width < 1 || r.height < 1) return false;
    var cs = getComputedStyle(el);
    if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity) === 0) return false;
    return true;
  }
  function probe() {
    if (!document.body) return;
    var vw = window.innerWidth, vh = window.innerHeight;
    var de = document.documentElement, body = document.body;
    var all = Array.prototype.slice.call(body.querySelectorAll('*'));
    var textEls = 0, minFont = 99, tinyFonts = [], lowContrast = [];
    var edgeHugging = [];
    var smallTargets = [];
    var maxRight = 0, minLeft = vw;
    var interactive = 0;
    all.forEach(function (el) {
      var tag = el.tagName.toLowerCase();
      if (['script', 'style', 'svg', 'path', 'defs', 'symbol', 'title', 'desc', 'br', 'meta', 'link'].indexOf(tag) >= 0) {
        if (tag === 'svg') {
          var sr = el.getBoundingClientRect();
          if (isVisible(el, sr)) { maxRight = Math.max(maxRight, sr.right); minLeft = Math.min(minLeft, sr.left); }
        }
        return;
      }
      var r = el.getBoundingClientRect();
      if (!isVisible(el, r)) return;
      var cs = getComputedStyle(el);
      var direct = hasDirectText(el);
      var isInteractive = tag === 'button' || tag === 'a' || tag === 'input' || tag === 'select' || tag === 'textarea' || el.getAttribute('role') === 'button' || el.hasAttribute('onclick');
      if (direct) {
        textEls++;
        var fs = parseFloat(cs.fontSize) || 15;
        if (fs < minFont) minFont = fs;
        if (fs < 13) tinyFonts.push({ tag: tag, px: fs, text: (el.textContent || '').trim().slice(0, 24) });
        var fg = parseColor(cs.color);
        if (fg && fg.a > 0.4) {
          var bg = effectiveBg(el);
          if (bg) {
          var cr = contrast(fg, bg);
          var large = fs >= 18 || (fs >= 16 && parseInt(cs.fontWeight, 10) >= 600);
          if (cr < (large ? 3.0 : 3.6)) lowContrast.push({ tag: tag, ratio: Math.round(cr * 100) / 100, px: fs, color: cs.color, text: (el.textContent || '').trim().slice(0, 24) });
          }
        }
        if (r.width < vw * 0.9) {
          var edge = Math.min(r.left, vw - r.right);
          if (edge < 4) edgeHugging.push({ tag: tag, edge: Math.round(edge), text: (el.textContent || '').trim().slice(0, 24) });
        }
        minLeft = Math.min(minLeft, r.left);
        maxRight = Math.max(maxRight, r.right);
      }
      if (isInteractive) {
        interactive++;
        if (r.width < 26 || r.height < 26) smallTargets.push({ tag: tag, w: Math.round(r.width), h: Math.round(r.height), text: (el.textContent || el.getAttribute('aria-label') || '').trim().slice(0, 20) });
      }
    });
    // horizontal scroll containers inside the page (allowed if intentional, reported)
    var innerScrollX = [];
    all.forEach(function (el) {
      if (el.scrollWidth > el.clientWidth + 4) {
        var cs = getComputedStyle(el);
        if ((cs.overflowX === 'auto' || cs.overflowX === 'scroll') && el.clientWidth > 0) innerScrollX.push({ tag: el.tagName.toLowerCase(), cls: String(el.className || '').slice(0, 40), sw: el.scrollWidth, cw: el.clientWidth });
      }
    });
    // static resource scan
    var external = [];
    Array.prototype.slice.call(document.querySelectorAll('[src],[href]')).forEach(function (el) {
      var u = el.getAttribute('src') || el.getAttribute('href') || '';
      if (/^(https?:)?\/\//i.test(u)) external.push({ tag: el.tagName.toLowerCase(), url: u.slice(0, 160) });
    });
    var styleText = Array.prototype.slice.call(document.querySelectorAll('style')).map(function (s) { return s.textContent || ''; }).join('\n');
    var tokenUses = (styleText.match(/var\(--sp-[a-z0-9-]+/g) || []).length;
    var inlineStyleTokenUses = all.filter(function (el) { return /var\(--sp-/.test(el.getAttribute('style') || ''); }).length;
    var blackPaths = 0, svgCount = document.querySelectorAll('svg').length;
    Array.prototype.slice.call(document.querySelectorAll('path, rect, circle, polygon')).forEach(function (el) {
      var cs = getComputedStyle(el);
      var c = parseColor(cs.fill);
      if (c && c.a > 0.5 && c.r < 12 && c.g < 12 && c.b < 12) {
        var r = el.getBoundingClientRect();
        if (r.width > 60 && r.height > 60) blackPaths++;
      }
    });
    var result = {
      at: Date.now(),
      viewport: { w: vw, h: vh },
      doc: { scrollWidth: de.scrollWidth, clientWidth: de.clientWidth, overflowX: Math.max(0, de.scrollWidth - de.clientWidth), scrollHeight: de.scrollHeight, clientHeight: de.clientHeight },
      body: { scrollWidth: body.scrollWidth, clientWidth: body.clientWidth, paddingLeft: getComputedStyle(body).paddingLeft, fontSize: getComputedStyle(body).fontSize },
      text: { length: (body.innerText || '').trim().length, textEls: textEls, minFont: minFont === 99 ? null : minFont, tinyFonts: tinyFonts.slice(0, 8), tinyFontCount: tinyFonts.length },
      contrast: { lowCount: lowContrast.length, low: lowContrast.slice(0, 6) },
      edges: { minLeft: Math.round(minLeft), maxRight: Math.round(maxRight), edgeHuggingCount: edgeHugging.length, edgeHugging: edgeHugging.slice(0, 6) },
      interactive: { count: interactive, smallTargetCount: smallTargets.length, smallTargets: smallTargets.slice(0, 6) },
      innerScrollX: innerScrollX.slice(0, 6),
      external: external.slice(0, 6),
      styling: { svgCount: svgCount, tokenUses: tokenUses + inlineStyleTokenUses, blackFilledLargeShapes: blackPaths, styleTags: document.querySelectorAll('style').length },
      ready: !!(window.sparky && window.__sparkyBridge && window.__sparkyBridge.state.ready),
      hostMessagesReceived: window.sparky && window.sparky.getHostMessages ? window.sparky.getHostMessages().length : 0,
      title: document.title || ''
    };
    try { window.parent.postMessage({ source: 'sparky-page', type: 'probe', payload: result }, '*'); } catch (e) {}
  }
  var t = null;
  function soon(ms) { clearTimeout(t); t = setTimeout(probe, ms); }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', function () { soon(250); });
  else soon(200);
  window.addEventListener('load', function () { soon(320); });
  window.addEventListener('resize', function () { soon(180); });
  window.addEventListener('message', function (ev) {
    if (ev.data && ev.data.source === 'sparky-host' && ev.data.type === 'probe') soon(40);
  });
})();
