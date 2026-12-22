/* Sparky page bridge v1. Injected by the host at the top of the sandboxed iframe,
   before the generated page's own scripts. Exposes window.sparky. */
(function () {
  'use strict';
  var handlers = [];
  var state = { ready: false, hostMessages: [], submitted: [] };
  function post(type, payload) {
    try {
      window.parent.postMessage({ source: 'sparky-page', type: type, payload: payload === undefined ? {} : payload }, '*');
    } catch (e) {}
  }
  window.addEventListener('message', function (ev) {
    var d = ev.data;
    if (!d || typeof d !== 'object' || d.source !== 'sparky-host') return;
    state.hostMessages.push({ type: d.type, payload: d.payload, at: Date.now() });
    if (d.type === 'theme' && d.payload && d.payload.theme) {
      document.documentElement.setAttribute('data-sp-theme', String(d.payload.theme));
    }
    if (d.type === 'init' && d.payload && d.payload.theme) {
      document.documentElement.setAttribute('data-sp-theme', String(d.payload.theme));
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
    getHostMessages: function () { return state.hostMessages.slice(); }
  };
  window.__sparkyBridge = { state: state, handlers: handlers };
})();
