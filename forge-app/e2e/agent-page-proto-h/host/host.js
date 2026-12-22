/* Phase H host shell.
   - Sandboxed iframe + tokens/bridge/probe injection (same thin contract as Phase G).
   - All question/answer/feedback UI lives inside the generated page. On submit the host
     calls the independent Grader role and sends the structured verdict back into the SAME
     page via postMessage('feedback'); the page renders it in its own layout and emits
     window.sparky.event('feedback_rendered'). If the page does not acknowledge, a fallback
     card is rendered inside the same artboard frame area (never a side panel / top banner).
   - In-page unified learner feedback input emits event('learner_feedback'). */
(function () {
  'use strict';
  const $ = id => document.getElementById(id);
  const params = new URLSearchParams(location.search);
  const caseRel = params.get('case') || '';
  const forceFallback = params.has('forceFallback');
  const VERIFIER_TYPES = ['board', 'numeric', 'choice', 'regions', 'match', 'order', 'text', 'code', 'rubric'];
  const state = {
    case: caseRel, ready: false, fallback: null, manifest: null, renderChecks: null, probeVerdict: null,
    attempts: [], feedbackAcks: [], learnerFeedback: [], hintsShown: 0, hintsRevealed: 0,
    hostMessagesSent: [], pageEvents: [], pageResize: null, theme: 'dark', gradeRequests: 0,
    startedAt: Date.now(), pendingAttempt: null,
  };
  let session = null, tokensCss = '', bridgeJs = '', probeJs = '';
  let readyTimer = null, ackTimer = null, onMessageBound = false;

  function el(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined && text !== null) n.textContent = String(text);
    return n;
  }
  function normStr(x) { return String(x === undefined || x === null ? '' : x).trim().toLowerCase().replace(/\s+/g, ' '); }
  function asArray(x) { return x === undefined || x === null ? [] : (Array.isArray(x) ? x.slice() : [x]); }
  function uniq(a) { return Array.from(new Set(a)); }
  function setEq(a, b) { const A = uniq(a.map(normStr)).sort(), B = uniq(b.map(normStr)).sort(); return A.length === B.length && A.every((v, i) => v === B[i]); }
  function cspSafeQuote(s) { return String(s).replace(/"/g, '&quot;'); }

  async function boot() {
    bindUi();
    try {
      const res = await fetch('/api/session?case=' + encodeURIComponent(caseRel));
      session = await res.json();
      if (!session || session.error) throw new Error((session && session.error) || 'session load failed');
      state.manifest = session.manifest || null;
      tokensCss = await (await fetch('/tokens.css')).text();
      bridgeJs = await (await fetch('/bridge.js')).text();
      probeJs = await (await fetch('/probe.js')).text();
      applyManifest();
      if (forceFallback) { fallback('forced_by_qa', 'QA 强制触发降级路径以验证安全回退'); return; }
      if (!session.validation || !session.validation.ok) { fallback('validation_failed', (session.validation && session.validation.issues) || ['validation failed']); return; }
      mountPage();
    } catch (e) { fallback('session_load_failed', String(e && e.message || e)); }
  }

  function applyManifest() {
    const m = (session && session.manifest) || {};
    const doc = (session && session.fallbackDoc) || {};
    $('title').textContent = m.title || (doc.design && doc.design.title) || '未命名学习步骤';
    $('task').textContent = m.task || doc.task || '';
    $('badge-domain').textContent = m.domain || '—';
    $('badge-step').textContent = [m.unit_id, m.step_id].filter(Boolean).join(' · ') || '—';
    const mode = ['compact', 'standard', 'fullscreen'].includes(m.size_mode) ? m.size_mode : 'standard';
    $('badge-size').textContent = mode;
    $('shell').className = 'shell size-' + mode;
    $('shell').dataset.size = mode;
    state.manifest = m;
  }

  function bindUi() {
    if (onMessageBound) return;
    onMessageBound = true;
    window.addEventListener('message', onPageMessage);
    $('btn-hint').addEventListener('click', () => revealHint());
    $('hint-next').addEventListener('click', () => revealHint());
    $('hint-close').addEventListener('click', () => { $('hint-panel').hidden = true; });
    $('btn-theme').addEventListener('click', toggleTheme);
    $('btn-reset').addEventListener('click', resetPage);
  }

  function buildSrcdoc(html) {
    const tokensSafe = tokensCss.replace(/<\/style/gi, '<\\/style');
    const bridgeSafe = bridgeJs.replace(/<\/script/gi, '<\\/script');
    const probeSafe = probeJs.replace(/<\/script/gi, '<\\/script');
    const inject = [
      `<meta http-equiv="Content-Security-Policy" content="${cspSafeQuote(session.csp || "default-src 'none'")}">`,
      `<style id="sparky-tokens">${tokensSafe}</style>`,
      `<script id="sparky-bridge">${bridgeSafe}<\/script>`,
      `<script id="sparky-probe">${probeSafe}<\/script>`,
    ].join('\n');
    let out = String(html || '');
    if (/<head[^>]*>/i.test(out)) return out.replace(/<head[^>]*>/i, m => m + '\n' + inject);
    if (/<html[^>]*>/i.test(out)) return out.replace(/<html[^>]*>/i, m => m + '\n<head>' + inject + '</head>');
    return '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">' + inject + '</head><body>' + out + '</body></html>';
  }

  function mountPage() {
    const frame = $('page-frame');
    $('loading').classList.remove('hidden');
    readyTimer = setTimeout(() => {
      if (!state.ready && !state.fallback) fallback('page_ready_timeout', '页面在 6 秒内没有发送 ready 消息（脚本错误或未调用 window.sparky.ready()）');
    }, 6000);
    frame.srcdoc = buildSrcdoc(session.pageHtml);
  }

  function onPageMessage(ev) {
    const frame = $('page-frame');
    if (!frame || !frame.contentWindow || ev.source !== frame.contentWindow) return;
    const d = ev.data;
    if (!d || typeof d !== 'object' || d.source !== 'sparky-page') return;
    if (d.type === 'ready') onReady(d.payload || {});
    else if (d.type === 'submit') onSubmit(d.payload || {});
    else if (d.type === 'probe') onProbe(d.payload || {});
    else if (d.type === 'resize') state.pageResize = d.payload || {};
    else if (d.type === 'event') onPageEvent(d.payload || {});
  }

  function sendHost(type, payload) {
    const frame = $('page-frame');
    state.hostMessagesSent.push({ type, at: Date.now() });
    if (state.fallback || !frame || !frame.contentWindow) return;
    try { frame.contentWindow.postMessage({ source: 'sparky-host', type, payload: payload || {} }, '*'); } catch (e) {}
  }

  function onReady() {
    if (state.ready || state.fallback) return;
    state.ready = true;
    if (readyTimer) clearTimeout(readyTimer);
    $('loading').classList.add('hidden');
    setStatus('ready', '页面已就绪');
    sendHost('init', { theme: state.theme, contract: 'agent-page-1' });
    sendHost('probe', {});
  }

  function onPageEvent(p) {
    const name = p && p.name;
    const payload = (p && p.payload) || {};
    state.pageEvents.push({ at: Date.now(), name, payload });
    if (name === 'feedback_rendered') {
      if (ackTimer) { clearTimeout(ackTimer); ackTimer = null; }
      state.feedbackAcks.push({ at: Date.now(), ...payload });
      $('artboard-feedback-fallback').hidden = true;
      if (state.pendingAttempt) {
        state.pendingAttempt.rendered_in_page = payload.rendered !== false;
        state.pendingAttempt.feedback_render_mode = payload.rendered !== false ? 'page' : 'host-fallback';
        state.pendingAttempt = null;
      }
    } else if (name === 'learner_feedback') {
      const text = String(payload.text || '').trim().slice(0, 300);
      if (text) {
        state.learnerFeedback.push({ at: Date.now(), text });
        $('status-text').textContent = '已收到你的反馈，正在调整本页…';
      }
    }
  }

  function setStatus(kind, text) {
    const badge = $('badge-status');
    badge.classList.remove('warn', 'ready');
    if (kind === 'ready') badge.classList.add('ready');
    if (kind === 'warn') badge.classList.add('warn');
    badge.textContent = kind === 'ready' ? '就绪' : (kind === 'warn' ? '已降级' : '加载中');
    $('status-dot').className = 'dot' + (kind === 'ready' ? ' ready' : (kind === 'warn' ? ' warn' : ''));
    $('status-text').textContent = text;
  }

  function evaluateProbe(probe) {
    const hard = [], warnings = [];
    if (!probe || typeof probe !== 'object') return { ok: false, hard: ['probe_missing'], warnings, probe: null };
    if (probe.doc && probe.doc.overflowX > 2) hard.push('horizontal_overflow:' + probe.doc.overflowX + 'px');
    if (probe.text && probe.text.length < 8) hard.push('empty_page');
    if (probe.external && probe.external.length) hard.push('external_resource_reference');
    if (probe.edges && probe.edges.edgeHuggingCount > 0) hard.push('edge_hugging:' + probe.edges.edgeHuggingCount);
    if (probe.text && probe.text.minFont !== null && probe.text.minFont !== undefined && probe.text.minFont < 12) hard.push('tiny_font:' + probe.text.minFont + 'px');
    if (probe.text && probe.text.tinyFontCount > 0) warnings.push('small_font_count:' + probe.text.tinyFontCount);
    if (probe.contrast && probe.contrast.lowCount > 0) warnings.push('low_contrast_count:' + probe.contrast.lowCount);
    if (probe.interactive && probe.interactive.smallTargetCount > 0) warnings.push('small_tap_targets:' + probe.interactive.smallTargetCount);
    if (probe.styling && probe.styling.tokenUses === 0) hard.push('no_design_tokens_used');
    if (probe.styling && probe.styling.tokenUses > 0 && probe.styling.tokenUses < 3) warnings.push('few_design_token_uses:' + probe.styling.tokenUses);
    if (probe.styling && probe.styling.blackFilledLargeShapes > 0) warnings.push('large_black_shapes:' + probe.styling.blackFilledLargeShapes);
    return { ok: hard.length === 0, hard, warnings, probe };
  }

  function onProbe(probe) {
    state.renderChecks = probe;
    const verdict = evaluateProbe(probe);
    state.probeVerdict = verdict;
    const pt = $('probe-text');
    if (verdict.ok) pt.textContent = '渲染检查通过' + (verdict.warnings.length ? `（${verdict.warnings.length} 项提示）` : '');
    else pt.textContent = '渲染检查未通过：' + verdict.hard.join(', ');
    if (!verdict.ok && !state.fallback) fallback('render_check_failed', verdict.hard);
  }

  async function onSubmit(payload) {
    if (state.fallback) return;
    const manifest = state.manifest;
    if (!manifest || !manifest.verifier) return;
    state.gradeRequests++;
    $('artboard-feedback-fallback').hidden = true;
    const attemptIndex = state.attempts.length + 1;
    let result;
    try {
      const r = await fetch('/api/grade', {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ case: caseRel, payload, attempt_index: attemptIndex, hints_used: state.hintsRevealed }),
      });
      const j = await r.json();
      if (!j || !j.ok) throw new Error((j && j.error) || 'grader request failed');
      result = j;
    } catch (e) {
      console.error('[grader request failed]', e && e.message || e);
      result = {
        ok: true, verdict: 'retry', correct: false, score: 0,
        feedback: '评分教练暂时没有响应，请稍后再试一次。', error_attribution: 'wrong_type', grader_error: String(e && e.message || e).slice(0, 120),
        next_step: '检查答案后再提交一次。', source: 'error-fallback',
      };
    }
    const verdict = result.verdict || (result.correct ? 'pass' : 'retry');
    const attempt = {
      ts: new Date().toISOString(),
      attempt_id: result.attempt_id || ('a' + attemptIndex),
      step_id: manifest.step_id, unit_id: manifest.unit_id,
      verifier: manifest.verifier.type,
      payload,
      verdict, correct: verdict === 'pass' || !!result.correct,
      score: result.score === undefined ? (verdict === 'pass' ? 1 : 0) : result.score,
      error_attribution: result.error_attribution || (verdict === 'pass' ? 'none' : 'other'),
      feedback: result.feedback || '',
      next_step: result.next_step || '',
      detail: result.detail || {},
      source: result.source || 'grader',
      hints_used: state.hintsRevealed,
      attempt_index: attemptIndex,
      rendered_in_page: false,
      feedback_render_mode: 'pending',
    };
    state.attempts.push(attempt);
    state.pendingAttempt = attempt;
    const last = state.attempts[state.attempts.length - 1];
    $('attempt-text').textContent = `已提交 ${state.attempts.length} 次 · 最近：` + (attempt.correct ? '通过' : (verdict === 'partial' ? '部分正确' : '待改进'));
    sendHost('feedback', {
      attempt_id: attempt.attempt_id, verdict: attempt.verdict, correct: attempt.correct,
      feedback: attempt.feedback, error_attribution: attempt.error_attribution,
      next_step: attempt.next_step, score: attempt.score,
    });
    // Fallback only if the page does not acknowledge in-page rendering within 900ms.
    if (ackTimer) clearTimeout(ackTimer);
    ackTimer = setTimeout(() => {
      if (state.pendingAttempt === attempt && !attempt.rendered_in_page) {
        showArtboardFallbackFeedback(attempt);
        attempt.rendered_in_page = true;
        attempt.feedback_render_mode = 'host-fallback';
        state.pendingAttempt = null;
      }
    }, 900);
    try {
      fetch('/api/record', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ case: caseRel, attempt: last }) }).catch(() => {});
    } catch (e) {}
  }

  // Same-artboard fallback: only used if a page ignores the feedback message.
  function showArtboardFallbackFeedback(attempt) {
    const box = $('artboard-feedback-fallback');
    box.innerHTML = '';
    box.hidden = false;
    box.dataset.verdict = attempt.verdict || 'retry';
    box.appendChild(el('div', 'afb-title', '教练反馈 · ' + (attempt.verdict === 'pass' ? '通过' : (attempt.verdict === 'partial' ? '部分正确' : '再试一次'))));
    box.appendChild(el('div', 'afb-msg', attempt.feedback || (attempt.correct ? '回答正确。' : '回答还不正确，请修改后再提交。')));
    if (attempt.next_step) box.appendChild(el('div', 'afb-meta', '下一步：' + attempt.next_step));
  }

  function renderHints() {
    const hints = (state.manifest && Array.isArray(state.manifest.hints)) ? state.manifest.hints : [];
    const list = $('hint-list');
    list.innerHTML = '';
    if (!hints.length) { list.appendChild(el('li', '', '本步骤没有配置提示。')); $('hint-progress').textContent = '0 / 0'; $('hint-next').disabled = true; return; }
    for (let i = 0; i < state.hintsRevealed; i++) list.appendChild(el('li', '', hints[i]));
    $('hint-progress').textContent = `已显示 ${state.hintsRevealed} / ${hints.length}`;
    $('hint-next').disabled = false;
    $('hint-next').textContent = state.hintsRevealed >= hints.length ? '从头显示' : '下一条';
  }
  function revealHint() {
    const hints = (state.manifest && Array.isArray(state.manifest.hints)) ? state.manifest.hints : [];
    state.hintsShown++;
    if (!hints.length) { state.hintsRevealed = 0; renderHints(); $('hint-panel').hidden = false; return; }
    if (state.hintsRevealed >= hints.length) state.hintsRevealed = 1; else state.hintsRevealed++;
    renderHints(); $('hint-panel').hidden = false;
    sendHost('hint', { index: state.hintsRevealed - 1, text: hints[state.hintsRevealed - 1], total: hints.length });
  }
  function toggleTheme() {
    state.theme = state.theme === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-sp-theme', state.theme);
    sendHost('theme', { theme: state.theme });
    setTimeout(() => sendHost('probe', {}), 90);
  }
  function resetPage() {
    if (state.fallback) return;
    $('hint-panel').hidden = true;
    $('artboard-feedback-fallback').hidden = true;
    if (ackTimer) { clearTimeout(ackTimer); ackTimer = null; }
    state.hintsRevealed = 0;
    state.pendingAttempt = null;
    sendHost('reset', {});
    sendHost('probe', {});
  }

  function fallback(reason, detail) {
    if (state.fallback) return;
    if (readyTimer) clearTimeout(readyTimer);
    const issues = Array.isArray(detail) ? detail.map(String) : [String(detail || '')].filter(Boolean);
    state.fallback = { enabled: true, reason, detail: issues, at: new Date().toISOString() };
    document.body.dataset.fallback = '1';
    const frame = $('page-frame');
    frame.classList.add('hidden');
    try { frame.srcdoc = '<!doctype html><html><body></body></html>'; } catch (e) {}
    $('loading').classList.add('hidden');
    $('hint-panel').hidden = true;
    $('artboard-feedback-fallback').hidden = true;
    const box = $('fallback');
    box.hidden = false; box.innerHTML = '';
    const doc = (session && session.fallbackDoc) || {};
    box.appendChild(el('span', 'fb-kicker', 'SAFE FALLBACK · ARTBOARDDOC 简单题'));
    box.appendChild(el('h2', '', (doc.design && doc.design.title) || (state.manifest && state.manifest.title) || '学习步骤'));
    box.appendChild(el('p', 'fb-task', doc.task || (state.manifest && state.manifest.task) || '请阅读题目并作答。'));
    const card = el('div', 'fb-card');
    card.appendChild(el('h3', '', '题目说明 / 提示'));
    const texts = (doc.content || []).map(c => c && (c.text || '')).filter(Boolean);
    card.appendChild(el('p', '', texts.length ? texts.join('；') : '当前步骤的交互页面触发了安全降级，仅展示简单题信息。'));
    box.appendChild(card);
    const hints = (state.manifest && Array.isArray(state.manifest.hints)) ? state.manifest.hints : [];
    if (hints.length) { const ul = el('ul'); hints.forEach(h => ul.appendChild(el('li', '', h))); box.appendChild(ul); }
    box.appendChild(el('p', 'fb-reason', '原因：' + reason + (issues.length ? ' · ' + issues.join(' ; ') : '')));
    setStatus('warn', '页面未通过检查，已降级为 ArtboardDoc 简单题');
  }

  window.__sparkyHost = {
    getState() {
      const m = state.manifest || {};
      return JSON.parse(JSON.stringify({
        case: state.case, ready: state.ready, fallback: state.fallback,
        manifest: {
          domain: m.domain, unit_id: m.unit_id, step_id: m.step_id, title: m.title, task: m.task,
          size_mode: m.size_mode, verifier: m.verifier, answer_key: m.answer_key, hints: m.hints,
          sources: m.sources, teaching_approach: m.teaching_approach, adaptation: m.adaptation,
          qa_driver: m.qa_driver,
        },
        validation: session && session.validation,
        renderChecks: state.renderChecks, probeVerdict: state.probeVerdict,
        attempts: state.attempts, feedbackAcks: state.feedbackAcks, learnerFeedback: state.learnerFeedback,
        hintsShown: state.hintsShown, hintsRevealed: state.hintsRevealed,
        hostMessagesSent: state.hostMessagesSent, pageEvents: state.pageEvents, pageResize: state.pageResize,
        theme: state.theme, gradeRequests: state.gradeRequests, startedAt: state.startedAt,
      }));
    },
    sendHost,
    requestProbe() { sendHost('probe', {}); },
    getSession() { return { fallbackDoc: session && session.fallbackDoc, csp: session && session.csp }; },
  };
  boot();
})();
