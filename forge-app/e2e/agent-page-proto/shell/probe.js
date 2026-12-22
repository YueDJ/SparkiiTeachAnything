/* Post-render probe injected by the host inside the sandboxed iframe.
   Measures layout/typography/security heuristics and reports via postMessage.
   It is part of the host (QA instrumentation), not part of the page contract. */
(function () {
  'use strict';
  var __spErrs = [];
  window.addEventListener('error', function (e) { try { __spErrs.push(String(e.message || e.error || 'script error').slice(0, 200)); } catch (_) {} }, true);
  window.addEventListener('unhandledrejection', function (e) { try { __spErrs.push('unhandledrejection: ' + String(e.reason).slice(0, 160)); } catch (_) {} });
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
        var base = parseColor(getComputedStyle(document.body).backgroundColor); if (!base || base.a < 0.5) { var sf = document.documentElement.getAttribute('data-sp-surface'); base = (document.documentElement.getAttribute('data-sp-theme') === 'light' || sf === 'paper') ? { r: 240, g: 232, b: 218, a: 1 } : { r: 11, g: 16, b: 21, a: 1 }; }
        var a = c.a;
        return { r: c.r * a + base.r * (1 - a), g: c.g * a + base.g * (1 - a), b: c.b * a + base.b * (1 - a), a: 1 };
      }
      cur = cur.parentElement;
    }
    var theme = document.documentElement.getAttribute('data-sp-theme');
    var surf = document.documentElement.getAttribute('data-sp-surface');
    return theme === 'light' ? { r: 238, g: 242, b: 245, a: 1 } : (surf === 'paper' ? { r: 240, g: 232, b: 218, a: 1 } : { r: 11, g: 16, b: 21, a: 1 });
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

    // ---- Product DOM audit (Phase I): rendered text, controls, SVG summary, element geometry ----
    function __spRect(r) { return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; }
    function __spVisible(el) {
      if (!el) return false;
      var r = el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) return false;
      var cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || parseFloat(cs.opacity) === 0) return false;
      return true;
    }
    var __visibleText = (body.innerText || '').replace(/\s+/g, ' ').trim().slice(0, 12000);
    var __controls = [];
    Array.prototype.slice.call(document.querySelectorAll('button,input,select,textarea,a[href],[role="button"]')).forEach(function (el) {
      if (!__spVisible(el)) return;
      if (__controls.length >= 40) return;
      var r = el.getBoundingClientRect();
      __controls.push({
        tag: el.tagName.toLowerCase(), id: el.id || '', type: el.getAttribute('type') || '',
        text: ((el.innerText || el.value || el.getAttribute('aria-label') || el.getAttribute('placeholder') || '') + '').trim().slice(0, 60),
        disabled: !!el.disabled, rect: __spRect(r), inViewport: r.top >= -1 && r.left >= -1 && r.bottom <= (window.innerHeight + 2) && r.right <= (window.innerWidth + 2)
      });
    });
    var __elements = [];
    Array.prototype.slice.call(body.querySelectorAll('*')).forEach(function (el) {
      if (__elements.length >= 120) return;
      var tag = el.tagName.toLowerCase();
      if (['script','style','meta','link','br','defs','title','desc'].indexOf(tag) >= 0) return;
      if (!__spVisible(el)) return;
      if (!hasDirectText(el) && ['svg','img','canvas','button','input','select','textarea'].indexOf(tag) < 0) return;
      var r = el.getBoundingClientRect();
      var cs = getComputedStyle(el);
      __elements.push({
        tag: tag, id: el.id || '', cls: String(el.className || '').slice(0, 40),
        text: (el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 80),
        rect: __spRect(r), fontSize: parseFloat(cs.fontSize) || 0,
        scrollWidth: el.scrollWidth, clientWidth: el.clientWidth,
        overflowX: cs.overflowX, visible: true
      });
    });
    var __svgs = [];
    Array.prototype.slice.call(document.querySelectorAll('svg')).forEach(function (svg) {
      if (!__spVisible(svg) || __svgs.length >= 4) return;
      var sr = svg.getBoundingClientRect();
      var texts = Array.prototype.slice.call(svg.querySelectorAll('text')).slice(0, 24).map(function (t) {
        var tr = t.getBoundingClientRect();
        return { text: (t.textContent || '').trim().slice(0, 40), rect: __spRect(tr), fontSize: parseFloat(getComputedStyle(t).fontSize) || 0 };
      });
      var paths = Array.prototype.slice.call(svg.querySelectorAll('path,line,polyline,polygon,rect,circle')).slice(0, 40).map(function (p) {
        var tag = p.tagName.toLowerCase();
        var item = { tag: tag };
        if (tag === 'path') item.d = String(p.getAttribute('d') || '').slice(0, 180);
        if (tag === 'line') { item.x1 = p.getAttribute('x1'); item.y1 = p.getAttribute('y1'); item.x2 = p.getAttribute('x2'); item.y2 = p.getAttribute('y2'); }
        if (tag === 'circle') { item.cx = p.getAttribute('cx'); item.cy = p.getAttribute('cy'); item.r = p.getAttribute('r'); }
        if (tag === 'rect') { item.x = p.getAttribute('x'); item.y = p.getAttribute('y'); item.w = p.getAttribute('width'); item.h = p.getAttribute('height'); }
        if (tag === 'polyline' || tag === 'polygon') item.points = String(p.getAttribute('points') || '').slice(0, 160);
        var cs = getComputedStyle(p);
        item.stroke = cs.stroke; item.fill = cs.fill; item.strokeWidth = cs.strokeWidth;
        return item;
      });
      __svgs.push({ rect: __spRect(sr), viewBox: svg.getAttribute('viewBox') || '', texts: texts, shapes: paths, textCount: svg.querySelectorAll('text').length });
    });
    var __excerpts = [];
    Array.prototype.slice.call(document.querySelectorAll('h1,h2,h3,p,li,[data-sp-excerpt]')).forEach(function (el) {
      if (__excerpts.length >= 18 || !__spVisible(el)) return;
      var t = (el.innerText || '').trim().replace(/\s+/g, ' ');
      if (t.length >= 4) __excerpts.push({ tag: el.tagName.toLowerCase(), text: t.slice(0, 160), rect: __spRect(el.getBoundingClientRect()) });
    });
    // First-screen hard check: main exercise container + submit control reachable without scrolling.
    var __fsWarn = [];
    var __exEl = document.querySelector('#exercise, [data-sp-exercise], .exercise, main');
    var __submitEl = document.querySelector('#submit-btn, [data-sp-primary-submit], button[type="submit"]');
    if (!__submitEl) {
      var __btns = Array.prototype.slice.call(document.querySelectorAll('button')).filter(__spVisible);
      __submitEl = __btns.find(function (b) { return /提交|检查|确认|完成|发送答案|检查答案/.test(b.innerText || ''); }) || null;
    }
    if (!__submitEl) {
      var __ins = Array.prototype.slice.call(document.querySelectorAll('input,textarea,select')).filter(__spVisible);
      __submitEl = __ins[0] || null;
    }
    var __exRect = __exEl ? __exEl.getBoundingClientRect() : null;
    var __subRect = __submitEl ? __submitEl.getBoundingClientRect() : null;
    var __exInFirst = !!(__exRect && __exRect.width > 0 && __exRect.height > 0 && __exRect.top < vh * 0.90 && __exRect.bottom > 0);
    var __subInFirst = !!(__subRect && __subRect.width > 0 && __subRect.height > 0 && __subRect.top >= -1 && __subRect.left >= -1 && __subRect.bottom <= vh + 2 && __subRect.right <= vw + 2 && __spVisible(__submitEl));
    var __fsOk = true;
    var __fsReason = '';
    if (!__submitEl) { __fsWarn.push('no_submit_control'); __fsReason = '未找到提交控件'; }
    if (!__exEl) { __fsWarn.push('no_exercise_marker'); }
    if (__exEl && !__exInFirst) { __fsOk = false; __fsReason = '主练习容器未在首屏可见（top=' + Math.round(__exRect.top) + ', vh=' + vh + '）'; }
    if (__submitEl && !__subInFirst) { __fsOk = false; __fsReason = __fsReason || ('提交控件未在首屏可见（bottom=' + Math.round(__subRect.bottom) + ', vh=' + vh + '）'); }
    var __firstScreen = {
      ok: __fsOk, viewport: { w: vw, h: vh },
      exercise: __exEl ? { found: true, rect: __spRect(__exRect), inFirst: __exInFirst } : { found: false },
      submit: __submitEl ? { found: true, rect: __spRect(__subRect), inFirst: __subInFirst, text: (__submitEl.innerText || __submitEl.value || '').trim().slice(0, 30) } : { found: false },
      reason: __fsReason, warnings: __fsWarn
    };
    result.js_errors = __spErrs.slice(0, 8);
    result.first_screen = __firstScreen;
    result.audit = {
      visible_text: __visibleText,
      controls: __controls,
      elements: __elements,
      svg_summary: { count: __svgs.length, svgs: __svgs },
      content_excerpts: __excerpts,
      first_screen: __firstScreen,
      viewport: { w: vw, h: vh },
      dom: { scrollWidth: de.scrollWidth, clientWidth: de.clientWidth, scrollHeight: de.scrollHeight, clientHeight: de.clientHeight }
    };
    result.firstScreen = __firstScreen;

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
