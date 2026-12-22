/* Prototype host for the thin agent-page contract.
   Responsibilities: shell + tokens, sandboxed iframe, postMessage bridge, local grading,
   hint/feedback overlays, attempt recording, post-render checks and ArtboardDoc fallback. */
(function () {
  'use strict';
  const $ = id => document.getElementById(id);
  const params = new URLSearchParams(location.search);
  const caseRel = params.get('case') || '';
  const forceFallback = params.has('forceFallback');
  const VERIFIER_TYPES = ['board', 'numeric', 'choice', 'regions', 'match', 'order', 'text', 'code', 'rubric'];

  const state = {
    case: caseRel,
    ready: false,
    fallback: null,
    manifest: null,
    renderChecks: null,
    probeVerdict: null,
    attempts: [],
    feedback: null,
    hintsShown: 0,
    hintsRevealed: 0,
    hostMessagesSent: [],
    pageEvents: [],
    pageResize: null,
    theme: 'dark',
    gradeRequests: 0,
    startedAt: Date.now(),
  };
  let session = null;
  let tokensCss = '', bridgeJs = '', probeJs = '';
  let readyTimer = null;
  let onMessageBound = false;

  // ------------------------------------------------------------ utils
  function el(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text !== undefined && text !== null) n.textContent = String(text);
    return n;
  }
  function normStr(x) {
    return String(x === undefined || x === null ? '' : x).trim().toLowerCase().replace(/\s+/g, ' ');
  }
  function asArray(x) {
    if (x === undefined || x === null) return [];
    return Array.isArray(x) ? x.slice() : [x];
  }
  function uniq(arr) { return Array.from(new Set(arr)); }
  function setEq(a, b) {
    const A = uniq(a.map(normStr)).sort(), B = uniq(b.map(normStr)).sort();
    return A.length === B.length && A.every((v, i) => v === B[i]);
  }
  function cspSafeQuote(s) { return String(s).replace(/"/g, '&quot;'); }

  // ------------------------------------------------------------ session / manifest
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
      if (!session.validation || !session.validation.ok) {
        fallback('validation_failed', (session.validation && session.validation.issues) || ['manifest/page validation failed']);
        return;
      }
      mountPage();
    } catch (e) {
      fallback('session_load_failed', String(e && e.message || e));
    }
  }

  function applyManifest() {
    const m = (session && session.manifest) || {};
    const doc = (session && session.fallbackDoc) || {};
    const title = m.title || (doc.design && doc.design.title) || '未命名学习步骤';
    $('title').textContent = title;
    $('task').textContent = m.task || doc.task || '';
    $('badge-domain').textContent = m.domain || '—';
    $('badge-step').textContent = [m.unit_id, m.step_id].filter(Boolean).join(' · ') || '—';
    const mode = ['compact', 'standard', 'fullscreen'].includes(m.size_mode) ? m.size_mode : 'standard';
    $('badge-size').textContent = mode;
    const shell = $('shell');
    shell.className = 'shell size-' + mode;
    shell.dataset.size = mode;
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

  // ------------------------------------------------------------ iframe mount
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
    else if (d.type === 'resize') { state.pageResize = d.payload || {}; }
    else if (d.type === 'event') { state.pageEvents.push({ at: Date.now(), name: d.payload && d.payload.name, payload: d.payload && d.payload.payload }); }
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

  function setStatus(kind, text) {
    const badge = $('badge-status');
    badge.classList.remove('warn', 'ready');
    if (kind === 'ready') badge.classList.add('ready');
    if (kind === 'warn') badge.classList.add('warn');
    badge.textContent = kind === 'ready' ? '就绪' : (kind === 'warn' ? '已降级' : '加载中');
    const dot = $('status-dot');
    dot.className = 'dot' + (kind === 'ready' ? ' ready' : (kind === 'warn' ? ' warn' : ''));
    $('status-text').textContent = text;
  }

  // ------------------------------------------------------------ post-render checks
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
    if (probe.styling && probe.styling.tokenUses === 0) warnings.push('no_token_usage_detected');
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
    if (!verdict.ok && !state.fallback) {
      fallback('render_check_failed', verdict.hard);
    }
  }

  // ------------------------------------------------------------ grading
  function gradeLocal(manifest, payload) {
    const ak = manifest.answer_key || {};
    const spec = (manifest.verifier && manifest.verifier.spec) || {};
    const vt = manifest.verifier.type;
    const value = payload.value;
    const fail = (attr, msg, detail) => ({ pass: false, error_attribution: attr, message: msg, detail: detail || {}, source: 'local' });
    const pass = (msg, detail) => ({ pass: true, error_attribution: 'none', message: msg, detail: detail || {}, source: 'local' });

    if (vt === 'board') {
      const expected = asArray(ak.points !== undefined ? ak.points : spec.points);
      let raw = value && typeof value === 'object' && !Array.isArray(value) ? value.points : value;
      raw = asArray(raw);
      if (!raw.length) return fail('empty', '还没有放置棋子或标记，先操作棋盘再提交。', { expected_count: expected.length, got_count: 0 });
      const exp = expected.map(p => ({
        x: Number(p.x), y: Number(p.y),
        side: p.side !== undefined && p.side !== null ? normStr(p.side) : (p.color !== undefined ? normStr(p.color) : null),
      }));
      const got = raw.map(p => ({
        x: Number(p.x !== undefined ? p.x : p.col), y: Number(p.y !== undefined ? p.y : p.row),
        side: p && (p.side !== undefined && p.side !== null) ? normStr(p.side) : (p && p.color !== undefined ? normStr(p.color) : null),
      })).filter(p => isFinite(p.x) && isFinite(p.y));
      if (!got.length) return fail('empty', '提交里没有有效的棋子坐标。', { got_count: 0 });
      const used = new Array(got.length).fill(false);
      const missing = [], wrongSide = [];
      for (const e of exp) {
        let idx = -1;
        for (let i = 0; i < got.length; i++) {
          if (used[i]) continue;
          if (got[i].x === e.x && got[i].y === e.y) { idx = i; break; }
        }
        if (idx < 0) { missing.push({ x: e.x, y: e.y }); continue; }
        used[idx] = true;
        const sideOk = !e.side || got[idx].side === e.side;
        if (!sideOk) wrongSide.push({ x: e.x, y: e.y, expected_side: e.side, got_side: got[idx].side });
      }
      const extra = got.filter((_, i) => !used[i]).map(p => ({ x: p.x, y: p.y }));
      const detail = { expected_count: exp.length, got_count: got.length, missing, extra, wrong_side: wrongSide };
      if (!missing.length && !extra.length && !wrongSide.length) return pass('位置与棋子颜色都正确。', detail);
      if (wrongSide.length) return fail('wrong_side', '位置对了，但棋子颜色/方不对，注意黑棋还是白棋。', detail);
      if (missing.length && !extra.length) return fail('wrong_point', `还差 ${missing.length} 个正确位置，再检查一下棋形或气。`, detail);
      if (!missing.length && extra.length) return fail('extra_point', '多放了棋子或标记，题目要求的位置数量要刚好。', detail);
      return fail('wrong_point', '位置还不完全正确，再对照棋盘检查一次。', detail);
    }

    if (vt === 'numeric') {
      const expected = Number(ak.value !== undefined ? ak.value : spec.expected);
      const tol = Number(spec.tolerance !== undefined ? spec.tolerance : 1e-9);
      let raw = value;
      if (value && typeof value === 'object') raw = value.value !== undefined ? value.value : value.answer;
      if (raw === '' || raw === null || raw === undefined) return fail('empty', '还没有填写计算结果。');
      const got = Number(raw);
      if (!isFinite(got)) return fail('wrong_value', '填写的不是有效数字，请只填数值。', { got: String(raw).slice(0, 40) });
      const diff = Math.abs(got - expected);
      const detail = { expected, got, tolerance: tol, unit: spec.unit || '' };
      if (diff <= tol + 1e-9) return pass(`计算正确：${got}${spec.unit || ''}。`, detail);
      return fail(diff <= Math.max(tol * 5, 0.5) ? 'off_by_tolerance' : 'wrong_value', '结果还不对，再按串/并联公式检查一遍计算过程。', detail);
    }

    if (vt === 'choice') {
      let exp = spec.expected !== undefined ? spec.expected : (ak.choices !== undefined ? ak.choices : ak.choice);
      exp = asArray(exp);
      let got = value;
      if (value && typeof value === 'object') got = value.choices !== undefined ? value.choices : value.choice;
      got = asArray(got).filter(x => x !== undefined && x !== null && String(x).trim() !== '');
      if (!got.length) return fail('empty', '还没有选择答案。');
      const detail = { expected_count: exp.length, got_count: got.length };
      if (setEq(exp, got)) return pass('选择正确。', detail);
      return fail('wrong_choice', '选项不对，再仔细读题排除一下。', detail);
    }

    if (vt === 'regions') {
      const exp = asArray(ak.regions !== undefined ? ak.regions : spec.regions);
      let got = value;
      if (value && typeof value === 'object') got = value.regions !== undefined ? value.regions : value.value;
      got = asArray(got).filter(x => x !== undefined && x !== null && String(x).trim() !== '');
      if (!got.length) return fail('empty', '还没有选择/标记区域。');
      const detail = { expected_count: exp.length, got_count: got.length };
      if (setEq(exp, got)) return pass('区域选择正确。', detail);
      return fail('wrong_region', '标记的区域不对，再对照图形检查。', detail);
    }

    if (vt === 'match') {
      const exp = asArray(ak.pairs !== undefined ? ak.pairs : spec.pairs).map(p => normStr(p.left) + '=>' + normStr(p.right));
      let gotRaw = value;
      if (value && typeof value === 'object') gotRaw = value.pairs !== undefined ? value.pairs : value.value;
      gotRaw = asArray(gotRaw).filter(p => p && p.left !== undefined && p.right !== undefined);
      if (!gotRaw.length) return fail('empty', '还没有完成配对。');
      const got = gotRaw.map(p => normStr(p.left) + '=>' + normStr(p.right));
      const detail = { expected_count: exp.length, got_count: got.length };
      if (setEq(exp, got)) return pass('配对正确。', detail);
      return fail('missing_pair', '配对还不正确，再检查左右对应关系。', detail);
    }

    if (vt === 'order') {
      const exp = asArray(ak.order !== undefined ? ak.order : spec.order).map(normStr);
      let gotRaw = value;
      if (value && typeof value === 'object') gotRaw = value.order !== undefined ? value.order : value.value;
      gotRaw = asArray(gotRaw).filter(x => x !== undefined && x !== null);
      if (!gotRaw.length) return fail('empty', '还没有排列顺序。');
      const got = gotRaw.map(normStr);
      const detail = { expected_count: exp.length, got_count: got.length };
      if (exp.length === got.length && exp.every((v, i) => v === got[i])) return pass('顺序正确。', detail);
      return fail('wrong_order', '顺序不对，再检查先后关系。', detail);
    }

    if (vt === 'text') {
      const any = asArray(ak.accept_any !== undefined ? ak.accept_any : spec.accept_any).map(normStr).filter(Boolean);
      const kw = asArray(ak.keywords !== undefined ? ak.keywords : spec.keywords).map(normStr).filter(Boolean);
      let raw = value;
      if (value && typeof value === 'object') raw = value.text !== undefined ? value.text : value.answer;
      const text = normStr(raw);
      if (!text) return fail('empty', '还没有填写答案。');
      if (any.length && any.includes(text)) return pass('答案正确。', { matched: 'accept_any' });
      if (kw.length) {
        const missing = kw.filter(k => !text.includes(k));
        if (!missing.length) return pass('答案覆盖了关键要点。', { matched: 'keywords' });
        return fail('wrong_keywords', '答案还缺少关键要点，再补充一下。', { missing_count: missing.length });
      }
      return fail('wrong_answer', '答案还不匹配，再检查一下。', {});
    }

    return fail('wrong_type', '不支持的判分类型。');
  }

  async function grade(manifest, payload) {
    const vt = manifest.verifier && manifest.verifier.type;
    if (!payload || typeof payload !== 'object') return { pass: false, error_attribution: 'wrong_type', message: '提交内容不是有效对象。', detail: {} };
    if (!payload.type || !VERIFIER_TYPES.includes(payload.type)) return { pass: false, error_attribution: 'wrong_type', message: '提交内容缺少有效的 type。', detail: {} };
    if (payload.type !== vt) return { pass: false, error_attribution: 'wrong_type', message: `提交类型 ${payload.type} 与题目要求 ${vt} 不一致。`, detail: { payload_type: payload.type, expected_type: vt } };
    if (vt === 'rubric' || vt === 'code') {
      state.gradeRequests++;
      try {
        const r = await fetch('/api/grade', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ case: caseRel, manifest, payload }) });
        const j = await r.json();
        return {
          pass: !!j.pass,
          error_attribution: j.error_attribution || (j.pass ? 'none' : 'rubric_incorrect'),
          message: j.feedback || (j.pass ? '回答通过。' : '回答还需要改进。'),
          detail: { score: j.score, llm_model: j.model || 'deepseek-flash' },
          source: 'llm-flash',
        };
      } catch (e) {
        return { pass: false, error_attribution: 'wrong_type', message: '评分服务暂不可用：' + String(e && e.message || e).slice(0, 80), detail: {}, source: 'llm-flash' };
      }
    }
    return gradeLocal(manifest, payload);
  }

  async function onSubmit(payload) {
    if (state.fallback) return;
    const manifest = state.manifest;
    if (!manifest || !manifest.verifier) return;
    const result = await grade(manifest, payload);
    const attempt = {
      ts: new Date().toISOString(),
      step_id: manifest.step_id,
      unit_id: manifest.unit_id,
      verifier: manifest.verifier.type,
      payload,
      correct: !!result.pass,
      error_attribution: result.error_attribution || (result.pass ? 'none' : 'wrong_answer'),
      detail: result.detail || {},
      message: result.message || '',
      source: result.source || 'local',
      hints_used: state.hintsRevealed,
      attempt_index: state.attempts.length + 1,
    };
    state.attempts.push(attempt);
    const last = state.attempts[state.attempts.length - 1];
    $('attempt-text').textContent = `已提交 ${state.attempts.length} 次 · 最近：` + (last.correct ? '正确' : '待改进');
    showFeedback(attempt);
    sendHost('feedback', { correct: last.correct, error_attribution: last.error_attribution, message: last.message });
    try {
      fetch('/api/record', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ case: caseRel, attempt }) }).catch(() => {});
    } catch (e) {}
  }

  function showFeedback(attempt) {
    const box = $('feedback');
    box.innerHTML = '';
    box.hidden = false;
    box.dataset.correct = attempt.correct ? '1' : '0';
    box.appendChild(el('span', 'fb-icon', attempt.correct ? '✓' : '!'));
    box.appendChild(el('strong', 'fb-title', attempt.correct ? '答对了' : '再想一想'));
    box.appendChild(el('span', 'fb-msg', attempt.message || (attempt.correct ? '这步完成了。' : '还没完全正确。')));
    if (!attempt.correct) box.appendChild(el('span', 'fb-attr', attempt.error_attribution));
    document.body.classList.add('has-feedback');
    state.feedback = { correct: attempt.correct, error_attribution: attempt.error_attribution, message: attempt.message, at: attempt.ts };
  }

  // ------------------------------------------------------------ hints / theme / reset
  function renderHints() {
    const hints = (state.manifest && Array.isArray(state.manifest.hints)) ? state.manifest.hints : [];
    const list = $('hint-list');
    list.innerHTML = '';
    if (!hints.length) {
      list.appendChild(el('li', '', '本步骤没有配置提示。'));
      $('hint-progress').textContent = '0 / 0';
      $('hint-next').disabled = true;
      return;
    }
    for (let i = 0; i < state.hintsRevealed; i++) list.appendChild(el('li', '', hints[i]));
    $('hint-progress').textContent = `已显示 ${state.hintsRevealed} / ${hints.length}`;
    $('hint-next').disabled = false;
    $('hint-next').textContent = state.hintsRevealed >= hints.length ? '从头显示' : '下一条';
  }

  function revealHint() {
    const hints = (state.manifest && Array.isArray(state.manifest.hints)) ? state.manifest.hints : [];
    state.hintsShown++;
    if (!hints.length) {
      state.hintsRevealed = 0;
      renderHints();
      $('hint-panel').hidden = false;
      return;
    }
    if (state.hintsRevealed >= hints.length) state.hintsRevealed = 1;
    else state.hintsRevealed++;
    renderHints();
    $('hint-panel').hidden = false;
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
    $('feedback').hidden = true;
    $('feedback').innerHTML = '';
    $('feedback').dataset.correct = '';
    document.body.classList.remove('has-feedback');
    $('hint-panel').hidden = true;
    state.feedback = null;
    state.hintsRevealed = 0;
    sendHost('reset', {});
    sendHost('probe', {});
  }

  // ------------------------------------------------------------ fallback (ArtboardDoc simple page)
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
    const box = $('fallback');
    box.hidden = false;
    box.innerHTML = '';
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
    if (hints.length) {
      const ul = el('ul');
      hints.forEach(h => ul.appendChild(el('li', '', h)));
      box.appendChild(ul);
    }
    box.appendChild(el('div', 'fb-placeholder', '降级页面仅展示题目与提示（不加载页面脚本）'));
    box.appendChild(el('p', 'fb-reason', '原因：' + reason + (issues.length ? ' · ' + issues.join(' ; ') : '')));
    setStatus('warn', '页面未通过检查，已降级为 ArtboardDoc 简单题');
  }

  // ------------------------------------------------------------ debug API for QA harness
  window.__sparkyHost = {
    getState() {
      const m = state.manifest || {};
      return JSON.parse(JSON.stringify({
        case: state.case,
        ready: state.ready,
        fallback: state.fallback,
        manifest: {
          domain: m.domain, unit_id: m.unit_id, step_id: m.step_id, title: m.title, task: m.task,
          size_mode: m.size_mode, verifier: m.verifier, answer_key: m.answer_key, hints: m.hints,
          sources: m.sources, teaching_approach: m.teaching_approach, qa_driver: m.qa_driver,
        },
        validation: session && session.validation,
        renderChecks: state.renderChecks,
        probeVerdict: state.probeVerdict,
        attempts: state.attempts,
        feedback: state.feedback,
        hintsShown: state.hintsShown,
        hintsRevealed: state.hintsRevealed,
        hostMessagesSent: state.hostMessagesSent,
        pageEvents: state.pageEvents,
        pageResize: state.pageResize,
        theme: state.theme,
        gradeRequests: state.gradeRequests,
        startedAt: state.startedAt,
      }));
    },
    sendHost,
    requestProbe() { sendHost('probe', {}); },
    getSession() { return { fallbackDoc: session && session.fallbackDoc, csp: session && session.csp }; },
  };

  boot();
})();
