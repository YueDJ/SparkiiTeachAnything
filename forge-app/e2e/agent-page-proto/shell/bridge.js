/* Sparky page bridge v1. Injected by the host at the top of the sandboxed iframe,
   before the generated page's own scripts. Exposes window.sparky.
   v3: defaults lesson pages to the warm-paper surface and renders the standard
   in-page Grader feedback card (`sparky.renderFeedback`). */
(function () {
  'use strict';
  var handlers = [];
  var state = { ready: false, hostMessages: [], submitted: [] };
  function post(type, payload) {
    try {
      window.parent.postMessage({ source: 'sparky-page', type: type, payload: payload === undefined ? {} : payload }, '*');
    } catch (e) {}
  }
  function esc(s) {
    return String(s == null ? '' : s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }
  function applyPaper() {
    try {
      var de = document.documentElement;
      if (!de) return;
      if (!de.getAttribute('data-sp-surface') && !de.getAttribute('data-sp-theme')) {
        de.setAttribute('data-sp-surface', 'paper');
      }
    } catch (e) {}
  }
  applyPaper();
  var ICON_CHECK = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12.5l4.2 4.2L19 7"/></svg>';
  var ICON_X = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>';
  function renderFeedback(payload) {
    payload = payload || {};
    var host = document.getElementById('page-feedback');
    if (!host) {
      if (!document.body) return;
      host = document.createElement('div');
      host.id = 'page-feedback';
      host.setAttribute('aria-live', 'polite');
      document.body.appendChild(host);
    }
    var verdict = payload.verdict || (payload.correct ? 'pass' : 'retry');
    var isPass = verdict === 'pass' || !!payload.correct;
    var isPartial = verdict === 'partial';
    var cls = isPass ? 'correct' : 'wrong';
    var title = isPass ? '答对了 · 做得不错' : (isPartial ? '再想想 · 差一点' : '再想想 · 还差一点');
    var zh = payload.error_attribution_zh || payload.error_attribution || (isPass ? '无（回答正确）' : '待改进');
    var attempt = payload.attempt_index ? ('第 ' + payload.attempt_index + ' 次提交') : '';
    host.setAttribute('data-verdict', verdict);
    host.innerHTML = '<div class="sp-fb-card ' + cls + '" data-verdict="' + esc(verdict) + '">'
      + '<div class="sp-fb-head"><span class="sp-fb-badge">' + (isPass ? ICON_CHECK : ICON_X) + '</span>'
      + '<span class="sp-fb-verdict">' + esc(title) + '</span>'
      + (attempt ? '<span class="sp-fb-tag">' + esc(attempt) + '</span>' : '') + '</div>'
      + '<div class="sp-fb-attr">归因：<b>' + esc(zh) + '</b></div>'
      + '<div class="sp-fb-body">' + esc(payload.feedback || (isPass ? '回答正确。' : '回答还不正确，请修改后再提交。')) + '</div>'
      + (payload.next_step ? '<div class="sp-fb-next">下一步：' + esc(payload.next_step) + '</div>' : '')
      + '</div>';
    return true;
  }
  window.addEventListener('message', function (ev) {
    var d = ev.data;
    if (!d || typeof d !== 'object' || d.source !== 'sparky-host') return;
    state.hostMessages.push({ type: d.type, payload: d.payload, at: Date.now() });
    if (d.type === 'theme' && d.payload && d.payload.theme) {
      if (d.payload.theme === 'light' || d.payload.theme === 'dark') {
        document.documentElement.setAttribute('data-sp-theme', String(d.payload.theme));
      } else if (d.payload.theme === 'paper') {
        document.documentElement.setAttribute('data-sp-surface', 'paper');
      }
    }
    if (d.type === 'init' && d.payload && d.payload.theme) {
      if (d.payload.theme === 'light' || d.payload.theme === 'dark') {
        document.documentElement.setAttribute('data-sp-theme', String(d.payload.theme));
      } else if (d.payload.theme === 'paper') {
        document.documentElement.setAttribute('data-sp-surface', 'paper');
      }
    }
    if (d.type === 'feedback' && d.payload) {
      // Bridge renders the standard paper feedback card first; a page that wants its
      // own richer markup can still overwrite #page-feedback inside its handler.
      try { if (document.body) renderFeedback(d.payload); } catch (e) {}
    }
    for (var i = 0; i < handlers.length; i++) {
      try { handlers[i](d); } catch (e) {}
    }
  });
  window.sparky = {
    version: '1',
    ready: function (payload) { state.ready = true; post('ready', payload || {}); },
    submit: function (payload) { state.submitted.push(payload); post('submit', payload || {}); },
    resize: function (payload) { post('resize', payload || {}); },
    event: function (name, payload) { post('event', { name: name, payload: payload }); },
    onHostMessage: function (fn) { if (typeof fn === 'function') handlers.push(fn); },
    renderFeedback: renderFeedback,
    getHostMessages: function () { return state.hostMessages.slice(); }
  };
  window.__sparkyBridge = { state: state, handlers: handlers };
})();
