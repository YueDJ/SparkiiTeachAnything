/* E2E server: serve the REAL frontend/ files, inject a Tauri-shaped mock
   whose payloads mirror the Rust backend. Records every invoke call so tests can
   assert UI wiring without launching WebView2. */
'use strict';
const http = require('http');
const fs = require('fs');
const path = require('path');
const F = require('./fixtures');

const FRONT = path.resolve(__dirname, '..', 'frontend');
const PORT = Number(process.env.E2E_PORT || 8792);

let S = null;

const MOCK = `(() => {
  window.__FORGE_LISTENERS = {};
  window.__FORGE_PHASES = [];
  const emit = (n,p) => {
    if (n === 'forge-phase') window.__FORGE_PHASES.push(p);
    (window.__FORGE_LISTENERS[n]||[]).forEach(f=>f({payload:p}));
  };
  const PHASE = {clarify:'译文', get_round:'板书 · 题', submit_round:'判定', redraw_map:'重画地图',
    request_hint:'提示', request_review:'复盘'};
  const invoke = async (cmd, a={}) => {
    if (PHASE[cmd]) emit('forge-phase', PHASE[cmd]);
    const r = await fetch('/__invoke', {method:'POST', headers:{'Content-Type':'application/json'},
      body: JSON.stringify({cmd, args:a})});
    const j = await r.json();
    if (j.error) { if (PHASE[cmd]) emit('forge-phase',''); throw new Error(j.error); }
    if (PHASE[cmd]) setTimeout(()=>emit('forge-phase',''), 30);
    if (j.view) emit('forge-view', j.view);
    return j.data === undefined ? {} : j.data;
  };
  window.__FORGE_EMIT = emit;
  const currentWin = {
    startDragging: () => invoke('plugin:window|start_dragging', {label:'board'}),
    startResizeDragging: (value) => invoke('plugin:window|start_resize_dragging', {label:'board', value}),
    maximize: () => invoke('plugin:window|maximize', {label:'board'}),
    unmaximize: () => invoke('plugin:window|unmaximize', {label:'board'})
  };
  window.__TAURI__ = {core:{invoke}, event:{listen:(n,f)=>{
    (window.__FORGE_LISTENERS[n]=window.__FORGE_LISTENERS[n]||[]).push(f);
    return Promise.resolve(()=>{});
  }}, window:{getCurrentWindow:()=>currentWin}};
  window.__TAURI_INTERNALS__ = {invoke};
  // Mirror Tauri 2 window/scripts/drag.js so E2E can assert drag-region wiring.
  (() => {
    const CLICKABLE = new Set(['A','BUTTON','INPUT','SELECT','TEXTAREA','LABEL','SUMMARY']);
    const ROLES = new Set(['button','link','menuitem','tab','checkbox','radio','switch','option']);
    const clickable = el => CLICKABLE.has(el.tagName) || (el.hasAttribute('contenteditable') && el.getAttribute('contenteditable') !== 'false') || (el.hasAttribute('tabindex') && el.getAttribute('tabindex') !== '-1') || ROLES.has(el.getAttribute('role'));
    const isRegion = path => {
      for (const el of path) {
        if (!(el instanceof HTMLElement)) continue;
        const attr = el.getAttribute('data-tauri-drag-region');
        if (clickable(el) && attr === null) return false;
        if (attr === null) continue;
        if (attr === 'false') return false;
        if (attr === 'deep') return true;
        if (attr === '' || attr === 'true') return el === path[0];
      }
      return false;
    };
    document.addEventListener('mousedown', e => {
      if (e.button !== 0 || !(e.detail === 1 || e.detail === 2) || !isRegion(e.composedPath())) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      invoke('plugin:window|' + (e.detail === 2 ? 'internal_toggle_maximize' : 'start_dragging'));
    });
  })();
})();`;

function providerKind(base) {
  const b = String(base || '').toLowerCase();
  if (b.includes('deepseek')) return 'DeepSeek';
  if (b.includes('openai.com')) return 'OpenAI';
  if (b.includes('127.0.0.1') || b.includes('localhost')) return '本地';
  return '自定义';
}

function clone(x) { return JSON.parse(JSON.stringify(x)); }

function isLocalBase(url) {
  const b = String(url || '').trim().toLowerCase().replace(/^https?:\/\//, '');
  const auth = b.split('/')[0].split('@').pop();
  const host = auth.charAt(0) === '[' ? auth.slice(1).split(']')[0] : auth.split(':')[0];
  return host === 'localhost' || host === '127.0.0.1' || host === '0.0.0.0' || host === '::1' || host.indexOf('127.') === 0;
}
function providerOnline(p) {
  return !!(p && (p.api_key || p.has_key || isLocalBase(p.base_url)));
}

function makeItems(n, states) {
  const out = [];
  for (let i = 0; i < n; i++) {
    out.push({
      text: i === 0 ? F.MAP[0] : `第 ${i + 1} 项练习任务`,
      state: states && states[i] !== undefined ? states[i] : (i === 0 ? '·' : ' ')
    });
  }
  return out;
}

function makeState(params) {
  const scenario = params.get('scenario') || '';
  const legacyCompat = params.get('newflow') !== '1' && (scenario === 'round' || scenario === 'entry');
  const onboard = params.get('onboarding') === '1';
  const providerFlag = params.get('providers') === '1';
  const dirCount = Number(params.get('directions') || 0);
  const histCount = Number(params.get('history') || 0);
  const offline = params.get('offline') === '1';
  const isAgent = scenario === 'agent' || params.get('agent') === '1';
  const hasRound = scenario === 'round' || scenario === 'offline' || scenario === 'judge_fail' || scenario === 'history' || (isAgent && false);
  const s = {
    calls: [], emits: [], submitted: false, legacyCompat: legacyCompat,
    researchMode: params.get('research_mode') || 'network', quitCalls: 0,
    model: 'deepseek-flash', baseUrl: 'https://api.deepseek.com', qualityModel: 'deepseek-flash', key: '',
    providers: [], activeProviderId: '', onboardingDone: !onboard,
    offlineFlag: offline,
    isAgent: isAgent,
    board19: params.get('case') === 'board19',
    boardStones: params.get('case') === 'boardStones',
    boardChoice: params.get('case') === 'choice',
    artGo: params.get('case') === 'artboard-go',
    artRegions: params.get('case') === 'artboard-regions',
    artCanvas: params.get('case') === 'artboard-canvas',
    artCode: params.get('case') === 'artboard-code',
    artOrder: params.get('case') === 'artboard-order',
    artSpeak: params.get('case') === 'artboard-speak',
    artTable: params.get('case') === 'artboard-table',
    artMatch: params.get('case') === 'artboard-match',
    delay: Number(params.get('delay') || 0),
    fail: params.get('fail') || '',
    lookOverride: params.get('case') === 'image' ? F.IMAGE_HTML : null,
    judgeFail: params.get('judge_fail') === '1',
    pingFail: params.get('ping_fail') === '1',
    offlineLocal: params.get('offline_local') === '1',
    d2: params.get('d2') === '1',
    unstructured: params.get('unstructured') === '1',
    degradedFlag: offline || params.get('degraded') === '1',
    hasDirection: hasRound || dirCount > 0,
    dirs: [], itemsMap: {}, roundsMap: {}, goalMap: {}, mergesMap: {}, removedMap: {},
    exported: null, cancelCalls: 0, providerSeq: 10,
    hintUsed: 0, hints: [], hintSubmitted: false, review: null, reviewCalls: 0,
    reviewDelay: Number(params.get('review_delay') || 0),
    reviewFail: params.get('review_fail') === '1',
    reviewRegenFail: params.get('review_regen_fail') === '1',
    reviewRegenOffline: params.get('review_regen_offline') === '1',
    reviewRegenDelay: Number(params.get('review_regen_delay') || 0),
    pendingMap: {}, backupPath: '', lastBackup: null,
    reportsMap: {}, reportCalls: 0,
    reportDelay: Number(params.get('report_delay') || 0),
    exportPathDelay: Number(params.get('export_path_delay') || 0),
    reportFail: params.get('report_fail') === '1',
    reportPolishFail: params.get('report_polish_fail') === '1',
    d4: params.get('d4') === '1',
    d4Duplicate: params.get('d4_duplicate') || '',
    d4FirstRetry: params.get('d4_first_retry') === '1',
    d4Pass: params.get('pass') === '1',
    d4Seed: params.get('d4_seed') || '',
    d4SubmitCount: 0,
    d4Retries: 0,
    d4Fallbacks: 0,
    agent: null,
    agentDelay: Number(params.get('agent_delay') || 120),
    agentRejectOnce: params.get('agent_reject_once') === '1',
    agentLayoutBadOnce: params.get('agent_layout_bad_once') === '1',
    agentNoAck: params.get('agent_no_ack') === '1',
    agentLocalRev: params.get('agent_local_rev') === '1',
    agentTaskCount: 0
  };
  if (dirCount > 0) {
    for (let i = 0; i < dirCount; i++) {
      const name = `方向${i}`;
      s.dirs.push({ name, goal: `目标 ${i}`, done: 1, total: 5, last_note: i === 0 ? '上次点评' : '', active: i === 0 });
      s.itemsMap[name] = makeItems(5, ['x', ' ', ' ', ' ', ' ']);
      s.roundsMap[name] = i === 0 && histCount
        ? (s.d2 ? F.d2Rounds().slice(0, histCount) : F.historyRounds(histCount)) : [];
      s.goalMap[name] = `目标 ${i}`;
      s.mergesMap[name] = []; s.removedMap[name] = [];
      s.reportsMap[name] = null;
    }
  } else if (hasRound) {
    s.dirs.push({ name: '你好', goal: F.clarify('你好').goal, done: 0, total: 8, last_note: '', active: true });
    s.itemsMap['你好'] = s.d4 ? makeItems(8, [' ', ' ', ' ', ' ', ' ', ' ', ' ', ' ']) : F.stateView(true).items;
    s.roundsMap['你好'] = histCount
      ? (s.d2 ? F.d2Rounds().slice(0, histCount) : F.historyRounds(histCount)) : [];
    s.goalMap['你好'] = F.clarify('你好').goal;
    s.mergesMap['你好'] = []; s.removedMap['你好'] = [];
    s.reportsMap['你好'] = null;
    if (s.d4 && s.d4Seed === 'consolidation') {
      s.itemsMap['你好'][0].state = 'x';
      s.itemsMap['你好'][1].state = 'x';
      s.itemsMap['你好'][2].state = 'x';
      s.roundsMap['你好'] = [
        { ts: '2026-12-01 10:00', task: F.MAP[0], did: '答0', feedback: '第 1 轮过', verdict: '过（模型判定）', verifier: 'llm-v1', item_index: 0, item_text: F.MAP[0], round_kind: '', variant: '', variant_prompt: '', control_summary: 'text；开放作答' },
        { ts: '2026-12-01 10:05', task: F.MAP[1], did: '答1', feedback: '第 2 轮过', verdict: '过（模型判定）', verifier: 'llm-v1', item_index: 1, item_text: F.MAP[1], round_kind: '', variant: '', variant_prompt: '', control_summary: 'text；开放作答' },
        { ts: '2026-12-01 10:10', task: F.MAP[2], did: '答2', feedback: '第 3 轮过', verdict: '过（模型判定）', verifier: 'llm-v1', item_index: 2, item_text: F.MAP[2], round_kind: '', variant: '', variant_prompt: '', control_summary: 'text；开放作答' }
      ];
    }
  }
  if (providerFlag) {
    s.providers = [
      { id: 'p1', name: 'DeepSeek', base_url: 'https://api.deepseek.com', model: 'deepseek-flash', quality_model: 'deepseek-flash', api_key: 'sk-saved', provider: 'DeepSeek', has_key: true },
      { id: 'p2', name: '本地 (Ollama)', base_url: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:7b', quality_model: 'qwen2.5:7b', api_key: 'ollama', provider: '本地', has_key: true }
    ];
    s.activeProviderId = 'p1';
    s.key = 'sk-saved';
    s.model = 'deepseek-flash';
    s.baseUrl = 'https://api.deepseek.com';
    s.qualityModel = 'deepseek-flash';
  }
  if (isAgent) {
    s.key = 'sk-mock-agent';
    s.onboardingDone = true;
    s.offlineFlag = offline;
  }
  return s;
}

function activeProvider() {
  if (S.providers.length) {
    return S.providers.find(p => p.id === S.activeProviderId) || S.providers[0];
  }
  if (!S.onboardingDone) return null;
  return {
    id: 'default', name: providerKind(S.baseUrl) === '本地' ? '本地 (Ollama)' : 'DeepSeek',
    base_url: S.baseUrl, model: S.model,
    quality_model: S.qualityModel, api_key: S.key, provider: providerKind(S.baseUrl),
    local_endpoint: isLocalBase(S.baseUrl),
    has_key: !!S.key
  };
}

function syncActiveToLegacy() {
  const p = activeProvider();
  if (!p) return;
  S.key = p.api_key || '';
  S.model = p.model || S.model;
  S.baseUrl = p.base_url || S.baseUrl;
  S.qualityModel = p.quality_model || p.model || S.model;
}

function listProviders() {
  if (S.providers.length) return S.providers.map(p => ({ ...p }));
  if (!S.onboardingDone) return [];
  const p = activeProvider();
  return p ? [{ ...p }] : [];
}

function activeDir() {
  if (!S.hasDirection) return null;
  return S.dirs.find(d => d.active) || S.dirs[0] || null;
}

function pendingFor(name) {
  if (!S.pendingMap[name]) {
    S.pendingMap[name] = { hints: [], hintUsed: 0, hintSubmitted: false, review: null, feedback: null, did: '', d4Round: null,
      policyVersion: '', hintBudget: 0, itemState: '', feedbackTier: '' };
  }
  return S.pendingMap[name];
}
function savePendingGlobals(name) {
  if (!name) return;
  const p = pendingFor(name);
  p.hints = S.hints.map(h => ({ ...h }));
  p.hintUsed = S.hintUsed;
  p.hintSubmitted = S.hintSubmitted;
  p.review = S.review ? clone(S.review) : null;
}
function loadPendingGlobals(name) {
  const p = name ? S.pendingMap[name] : null;
  if (!p) {
    S.hints = []; S.hintUsed = 0; S.hintSubmitted = false; S.review = null;
    return false;
  }
  S.hints = (p.hints || []).map(h => ({ ...h }));
  S.hintUsed = p.hintUsed || 0;
  S.hintSubmitted = !!p.hintSubmitted;
  S.review = p.review ? clone(p.review) : null;
  return true;
}
function snapshotState() {
  return clone({
    dirs: S.dirs, itemsMap: S.itemsMap, roundsMap: S.roundsMap, goalMap: S.goalMap,
    mergesMap: S.mergesMap, removedMap: S.removedMap, reportsMap: S.reportsMap,
    pendingMap: S.pendingMap,
    hasDirection: S.hasDirection, activeProviderId: S.activeProviderId,
    providers: S.providers, key: S.key, model: S.model, baseUrl: S.baseUrl,
    qualityModel: S.qualityModel, onboardingDone: S.onboardingDone, offlineFlag: S.offlineFlag,
    d4SubmitCount: S.d4SubmitCount, d4Retries: S.d4Retries, d4Fallbacks: S.d4Fallbacks
  });
}

function normTag(raw) {
  let t = String(raw == null ? '' : raw).replace(/\s+/g, ' ').trim();
  t = t.replace(/^["'`“”「」【】\[\]《》]+|["'`“”「」【】\[\]《》]+$/g, '').trim();
  t = t.replace(/[。；;，,.！!？?]+$/g, '').trim();
  const low = t.toLowerCase();
  if (['', '无', '没有', '无错因', '无误解', 'none', 'n/a', 'na', 'null', '-', '—'].includes(low)) return '';
  return t.length > 24 ? t.slice(0, 23) + '…' : t;
}

function notebookOverrides(name) {
  return {
    merges: S.mergesMap[name] || [],
    removed: (S.removedMap[name] || []).slice()
  };
}

function resolveTag(tag, ov) {
  let cur = normTag(tag);
  for (let i = 0; i < 16; i++) {
    let next = '';
    for (let j = ov.merges.length - 1; j >= 0; j--) {
      if (ov.merges[j][0] === cur) { next = normTag(ov.merges[j][1]); break; }
    }
    if (!next || next === cur) break;
    cur = next;
  }
  return cur;
}

function deriveNotebook(name) {
  const ov = notebookOverrides(name);
  const removed = ov.removed.map(normTag).filter(Boolean);
  const rounds = S.roundsMap[name] || [];
  const map = new Map();
  for (const r of rounds) {
    const raw = normTag(r.misconception);
    if (!raw) continue;
    const tag = resolveTag(raw, ov);
    if (!tag || removed.includes(tag)) continue;
    const ep = String(r.error_point || '').trim();
    if (!map.has(tag)) {
      map.set(tag, { tag, count: 0, last_error_point: '', error_points: [], last_seen: '' });
    }
    const e = map.get(tag);
    e.count++;
    if (r.ts) e.last_seen = r.ts;
    if (ep) {
      e.last_error_point = ep;
      e.error_points = [ep].concat(e.error_points.filter(x => x !== ep)).slice(0, 3);
    }
  }
  return Array.from(map.values()).sort((a, b) =>
    b.count - a.count || String(b.last_seen).localeCompare(String(a.last_seen)) || a.tag.localeCompare(b.tag));
}

function deriveCurrentPoints(name) {
  const ov = notebookOverrides(name);
  const removed = ov.removed.map(normTag).filter(Boolean);
  const rounds = (S.roundsMap[name] || []).slice().reverse();
  const out = [];
  for (const r of rounds) {
    const ep = String(r.error_point || '').trim();
    if (!ep) continue;
    const tag = r.misconception ? resolveTag(r.misconception, ov) : '';
    if (tag && removed.includes(tag)) continue;
    out.push({ ts: r.ts || '', tag, error_point: ep });
    if (out.length >= 5) break;
  }
  return out;
}

function verdictPassed(v) {
  const t = String(v || '').trim();
  if (!t) return null;
  if (t.startsWith('过')) return true;
  if (t.startsWith('再练')) return false;
  if (t.includes('离线自评') || t.includes('未计入进度')) return null;
  return null;
}

function directionContext(name) {
  const items = S.itemsMap[name] || [];
  const rounds = S.roundsMap[name] || [];
  const dir = S.dirs.find(d => d.name === name) || null;
  const done = items.filter(i => i.state === 'x').length;
  const total = items.length;
  const cur = items.find(i => i.state === ' ' || i.state === '·');
  const currentItem = cur ? String(cur.text || '') : '';
  const cap = (s, n) => { s = String(s || ''); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
  const progress = total === 0 ? '进度 0/0 · 暂无地图'
    : (currentItem ? `进度 ${done}/${total} · 当前：${cap(currentItem, 28)}`
      : (done >= total ? `进度 ${done}/${total} · 地图已完成` : `进度 ${done}/${total} · 暂无可开始的地图项`));
  const last = rounds[rounds.length - 1];
  const lastNote = String((dir && dir.last_note) || '').trim();
  let lastStall = '';
  let lastTs = '';
  if (last) {
    lastTs = String(last.ts || '');
    const tag = String(last.misconception || '').trim();
    const ep = String(last.error_point || '').trim();
    let raw = '';
    if (tag && ep) raw = `[${tag}] ${ep}`;
    else if (tag) raw = tag;
    else if (ep) raw = ep;
    else if (String(last.verdict || '').trim().startsWith('过')) raw = '本轮无明显卡点（判定：过）';
    else if (String(last.feedback || '').trim()) raw = String(last.feedback).trim();
    else if (String(last.task || '').trim()) raw = `最近练习：${last.task.trim()}`;
    lastStall = cap(raw, 56);
  } else if (lastNote) {
    lastStall = cap(lastNote, 56);
  }
  const hasHistory = rounds.length > 0 || !!lastNote;
  const summary = hasHistory
    ? `上次卡点：${lastStall || '暂无记录'} · 当前进度：${progress}`
    : `上次卡点：还没有记录（先完成第一轮） · 当前进度：${progress}`;
  return {
    has_history: hasHistory, summary, last_stall: lastStall, progress,
    current_item: currentItem, done, total, last_round_ts: lastTs
  };
}

function misconceptionFeed(name) {
  const entries = deriveNotebook(name).slice(0, 3);
  const lines = [];
  let total = 0;
  for (const e of entries) {
    let line = `- ${e.tag}（错 ${e.count} 次）`;
    if (e.last_error_point) line += `：${e.last_error_point}`;
    if (total + line.length + (lines.length ? 1 : 0) > 180) break;
    total += line.length + (lines.length ? 1 : 0);
    lines.push(line);
  }
  return lines.join('\n');
}

function stateData() {
  const dirs = S.dirs.map(d => ({ ...d }));
  const a = activeDir();
  const items = a ? (S.itemsMap[a.name] || []) : [];
  const rounds = a ? (S.roundsMap[a.name] || []) : [];
  const done = items.filter(i => i.state === 'x').length;
  const total = items.length;
  const p = activeProvider();
  const hasKey = providerOnline(p);
  const localEndpoint = !!(p && isLocalBase(p.base_url));
  return {
    has_direction: !!a,
    active: a ? a.name : '',
    goal: a ? (S.goalMap[a.name] || a.goal || '') : '',
    directions: dirs,
    items,
    recent: [],
    rounds,
    notebook: a ? deriveNotebook(a.name) : [],
    removed_misconceptions: a ? (S.removedMap[a.name] || []).map(normTag).filter(Boolean) : [],
    current_error_points: a ? deriveCurrentPoints(a.name) : [],
    context: a ? directionContext(a.name) : { has_history: false, summary: '', last_stall: '', progress: '', current_item: '', done: 0, total: 0, last_round_ts: '' },
    report: a ? (S.reportsMap[a.name] || null) : null,
    done,
    total: a ? total : 0,
    last_note: a ? a.last_note : '',
    has_key: hasKey,
    offline: S.offlineFlag || !hasKey,
    provider_name: p ? (p.provider || p.name || 'DeepSeek') : 'DeepSeek',
    local_endpoint: localEndpoint,
    needs_onboarding: !S.onboardingDone
  };
}

function systemData() {
  const providers = listProviders().map(p => ({
    id: p.id, name: p.name, base_url: p.base_url, model: p.model,
    quality_model: p.quality_model, has_key: !!(p.api_key || p.has_key),
    local_endpoint: isLocalBase(p.base_url),
    provider: p.provider || providerKind(p.base_url), active: p.id === S.activeProviderId
  }));
  const p = activeProvider();
  if (p && !providers.some(x => x.id === p.id)) {
    providers.push({
      id: p.id, name: p.name, base_url: p.base_url, model: p.model,
      quality_model: p.quality_model, has_key: !!(p.api_key || p.has_key),
      local_endpoint: isLocalBase(p.base_url),
      provider: p.provider || providerKind(p.base_url), active: true
    });
  }
  const hasKey = providerOnline(p);
  const model = p ? p.model : S.model;
  const baseUrl = p ? p.base_url : S.baseUrl;
  const quality = p ? (p.quality_model || p.model) : S.qualityModel;
  const a = activeDir();
  return {
    directions: S.dirs.map(d => ({ ...d })),
    active: a ? a.name : '',
    total_tokens: 12480, calls: 7, month_tokens: 12480, month: '2026-12',
    model, base_url: baseUrl, has_key: hasKey,
    logs_path: 'C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\logs',
    pet_hidden: false, quality_model: quality,
    quality_model_hint: 'deepseek-flash',
    provider: p ? (p.provider || p.name || 'DeepSeek') : providerKind(baseUrl),
    providers,
    active_provider_id: p ? p.id : '',
    onboarding_done: S.onboardingDone,
    offline: S.offlineFlag || !hasKey,
    local_endpoint: !!(p && isLocalBase(p.base_url))
  };
}

const SCAFFOLD_POLICY_VERSION = 'scaffold-v1';

function policyForState(state) {
  const st = String(state == null ? ' ' : state).trim();
  const passed = st === 'x';
  return {
    version: SCAFFOLD_POLICY_VERSION,
    itemState: passed ? 'x' : ((st === '·' || st === 's') ? st : ' '),
    hintBudget: passed ? 1 : 2,
    feedbackTier: passed ? 'concise' : 'standard',
    feedbackMaxSentences: passed ? 2 : 3,
    feedbackMaxChars: passed ? 160 : 240
  };
}

function currentSelection(name) {
  const items = S.itemsMap[name] || [];
  if (!items.length) return { index: 0, state: ' ' };
  if (S.d4) {
    const sel = d4Select(name);
    if (sel) {
      const it = items[sel.index];
      return { index: sel.index, state: it ? it.state : ' ' };
    }
  }
  let idx = items.findIndex(i => i.state === ' ');
  if (idx < 0) idx = items.findIndex(i => i.state === '·');
  if (idx < 0) idx = 0;
  return { index: idx, state: items[idx] ? items[idx].state : ' ' };
}

function policyForRound(name) {
  if (!name) return policyForState(' ');
  const pend = S.pendingMap[name];
  if (pend && pend.policyVersion && pend.hintBudget) {
    const base = policyForState(pend.itemState || ' ');
    const budget = Math.max(1, Math.min(2, Number(pend.hintBudget) || 2));
    const concise = budget <= 1;
    return {
      version: pend.policyVersion,
      itemState: pend.itemState || base.itemState,
      hintBudget: budget,
      feedbackTier: concise ? 'concise' : 'standard',
      feedbackMaxSentences: concise ? 2 : 3,
      feedbackMaxChars: concise ? 160 : 240
    };
  }
  const sel = currentSelection(name);
  return policyForState(sel.state);
}

function capFeedbackByPolicy(policy, raw) {
  const text = String(raw == null ? '' : raw).replace(/```/g, ' ').replace(/\s+/g, ' ').trim();
  if (!text) return '';
  const maxS = (policy && policy.feedbackMaxSentences) || 3;
  const maxC = (policy && policy.feedbackMaxChars) || 240;
  let out = '';
  let count = 0;
  for (const ch of text) {
    out += ch;
    if ('。！？!?；;'.includes(ch)) {
      count++;
      if (count >= maxS) break;
    }
  }
  out = out.trim();
  if (out.length > maxC) out = out.slice(0, maxC - 1) + '…';
  return out;
}

function roundData() {
  const a = activeDir();
  const r = F.roundView();
  if (a) {
    r.active = a.name;
    r.goal = S.goalMap[a.name] || a.goal || r.goal;
    r.items = (S.itemsMap[a.name] || []).map(x => ({ ...x }));
    r.total = r.items.length || 8;
    r.done = r.items.filter(i => i.state === 'x').length;
  }
  if (S.lookOverride) r.look_html = S.lookOverride;
  if (S.board19) {
    r.task = '在19路棋盘上标出九个星位与天元，并口述中国规则终局计点步骤。';
    r.control = { type: 'board', size: 19, stones: [], answer: [[3, 3], [9, 9], [15, 15]], multi: true };
  }
  if (S.boardStones) {
    r.task = '白棋三子只剩一口气，落下最后一子。';
    r.control = { type: 'board', size: 9, multi: false,
      stones: [[2, 2, 'w'], [2, 3, 'w'], [3, 2, 'b'], [4, 4, 'b']], answer: [[2, 4]] };
  }
  if (S.boardChoice) {
    r.task = '选出正确的一手。';
    r.control = { type: 'choice', options: ['一路扳', '二路爬', '脱先'], answer: '二路爬' };
  }
  if (S.artGo) {
    r.task = F.goDoc().task;
    r.look_html = '';
    r.doc = F.goDoc();
    r.control = { type: 'board', size: 9, stones: [[2,2,'w'],[2,3,'w'],[3,2,'b'],[3,3,'b']], answer: [[4,4]], multi: false, interaction: { type: 'board', mode: 'place', sides: ['black', 'white'], canPickSides: true, defaultSide: 'black' } };
  }
  if (S.artRegions) {
    r.task = F.regionsDoc().task;
    r.look_html = '';
    r.doc = F.regionsDoc();
    r.control = { type: 'text' };
  }
  if (S.artCanvas) {
    r.task = F.canvasDoc().task;
    r.look_html = '';
    r.doc = F.canvasDoc();
    r.control = { type: 'text' };
  }
  if (S.artCode) {
    r.task = F.codeDoc().task;
    r.look_html = '';
    r.doc = F.codeDoc();
    r.control = { type: 'text' };
  }
  if (S.artOrder) { r.task = F.orderDoc().task; r.look_html = ''; r.doc = F.orderDoc(); r.control = { type: 'text' }; }
  if (S.artSpeak) { r.task = F.speakDoc().task; r.look_html = ''; r.doc = F.speakDoc(); r.control = { type: 'text' }; }
  if (S.artTable) { r.task = F.tableDoc().task; r.look_html = ''; r.doc = F.tableDoc(); r.control = { type: 'text' }; }
  if (S.artMatch) { r.task = F.matchDoc().task; r.look_html = ''; r.doc = F.matchDoc(); r.control = { type: 'text' }; }
  if (S.degradedFlag) {
    r.look_degraded = true;
    r.task_degraded = true;
    r.degraded = true;
    r.error = '未配置模型';
  }
  const pol = a ? policyForRound(a.name) : policyForState(' ');
  const sel = a ? currentSelection(a.name) : { index: 0, state: ' ' };
  r.item_index = sel.index;
  r.item_state = pol.itemState;
  r.policy_version = pol.version;
  r.feedback_tier = pol.feedbackTier;
  r.hint_used = S.hintUsed;
  r.hint_max = pol.hintBudget;
  r.hint_remaining = S.hintSubmitted ? 0 : Math.max(0, pol.hintBudget - S.hintUsed);
  r.hint_submitted = S.hintSubmitted;
  r.hints = S.hints.slice();
  r.misconception_feed = a ? misconceptionFeed(a.name) : '';
  if (S.d4 && a) applyD4Round(r, a.name);
  return r;
}

function mockControlSummary(control) {
  const c = control || {};
  if (c.type === 'board') {
    const size = c.size || 5;
    const coords = (c.answer || []).map(p => String.fromCharCode(65 + (p[1] || 0)) + ((p[0] || 0) + 1));
    return `board ${size} 路；答案 ${coords.length ? coords.join(' ') : '（无）'}；${c.multi ? '多选' : '单选'}`;
  }
  if (c.type === 'choice') {
    return `choice；选项：${(c.options || []).join(' / ')}；答案：${c.answer || '（无）'}`;
  }
  return 'text；开放作答';
}

function d4LastRound(rounds, idx, itemText) {
  for (let i = rounds.length - 1; i >= 0; i--) {
    const r = rounds[i];
    if (r.item_index !== idx) continue;
    if (r.item_text && r.item_text !== itemText) continue;
    return { r, pos: i };
  }
  return null;
}

function d4Select(name) {
  const items = S.itemsMap[name] || [];
  const rounds = S.roundsMap[name] || [];
  if (!items.length) return null;
  const anyUnlearned = items.some(i => i.state === ' ');
  const last = rounds[rounds.length - 1];
  const lastWasDue = !!(last && (last.round_kind === 'retry-variant' || last.round_kind === 'consolidation-variant'));
  const allowDue = !anyUnlearned || !lastWasDue;
  if (allowDue) {
    const gaps = [2, 5];
    const due = [];
    items.forEach((it, idx) => {
      if (it.state !== 'x') return;
      const lr = d4LastRound(rounds, idx, String(it.text || ''));
      if (!lr) return;
      const consDone = rounds.filter(r => r.round_kind === 'consolidation-variant' && r.item_index === idx
        && (!r.item_text || r.item_text === it.text)).length;
      const gap = gaps[consDone];
      if (gap === undefined) return;
      const since = rounds.length - (lr.pos + 1);
      if (since >= gap) due.push({ idx, since, stage: consDone });
    });
    due.sort((a, b) => b.since - a.since || a.idx - b.idx);
    if (due.length) return { index: due[0].idx, text: items[due[0].idx].text, kind: 'consolidation-variant', stage: due[0].stage };
    const ri = items.findIndex(i => i.state === '·');
    if (ri >= 0) return { index: ri, text: items[ri].text, kind: 'retry-variant', stage: 0 };
  }
  const ui = items.findIndex(i => i.state === ' ');
  if (ui >= 0) return { index: ui, text: items[ui].text, kind: '', stage: 0 };
  const ri = items.findIndex(i => i.state === '·');
  if (ri >= 0) return { index: ri, text: items[ri].text, kind: 'retry-variant', stage: 0 };
  return null;
}

function applyD4Round(r, name) {
  const sel = d4Select(name);
  if (!sel) return;
  const prev = d4LastRound(S.roundsMap[name] || [], sel.index, sel.text);
  r.item_index = sel.index;
  r.round_kind = sel.kind || '';
  r.variant = '';
  r.variant_note = '';
  r.variant_prompt = '';
  if (sel.kind) {
    r.variant_prompt = 'task-v5';
    const label = sel.kind === 'consolidation-variant' ? '巩固 · 变式' : '再练 · 变式';
    let status = 'model';
    let note = '';
    if (S.d4Duplicate === 'once') {
      S.d4Retries++;
      status = 'retried';
      note = '首次变式与旧题重复，已重试生成';
    } else if (S.d4Duplicate === 'always') {
      S.d4Retries++;
      S.d4Fallbacks++;
      status = 'fallback';
      note = '模型变式仍与旧题重复，已改用本地兜底变式（未复用原题）';
    }
    r.variant = status;
    r.variant_note = note;
    const prevTask = prev && prev.r.task ? prev.r.task : sel.text;
    r.task = status === 'fallback'
      ? `【${label}｜本地兜底】换一组对象或数字，用同样方法再练「${sel.text}」（不复用旧题）`
      : `【${label}】${sel.text}（换一个情境：不要重复「${prevTask}」）`;
  } else {
    r.task = sel.text;
  }
}

function ptA1(p) { return String.fromCharCode(65 + p[1]) + (p[0] + 1); }

function coordLabelMock(x, y) {
  let col = Math.round(x), s = '';
  if (col < 26) s = String.fromCharCode(65 + col);
  else s = String.fromCharCode(65 + Math.floor(col / 26) - 1) + String.fromCharCode(65 + (col % 26));
  return s + (Math.round(y) + 1);
}
function mockVerifyDoc(doc, did) {
  if (!doc || doc.schema_version !== 'artboard-1') return null;
  const inter = doc.interaction || {};
  const ak = doc.answer_key || {};
  if (inter.type === 'board') {
    const expected = (ak.points || []).map(p => ({
      lab: coordLabelMock(p.x, p.y), side: p.side || ''
    }));
    const raw = String(did || '').trim();
    const got = [];
    const re = /([A-Za-z]+\d+)(?:\(([^)]+)\))?/g;
    let m;
    while ((m = re.exec(raw))) got.push({ lab: m[1].toUpperCase(), side: m[2] || '' });
    const missing = expected.filter(e => !got.some(g => g.lab === e.lab && (!e.side || g.side.toLowerCase() === String(e.side).toLowerCase())));
    const extra = got.filter(g => !expected.some(e => e.lab === g.lab && (!e.side || g.side.toLowerCase() === String(e.side).toLowerCase())));
    const passed = got.length > 0 && missing.length === 0 && extra.length === 0;
    return {
      passed, verifier: doc.verifier || 'board-v1',
      reason: passed
        ? ('答对了：' + expected.map(e => e.lab + (e.side ? '(' + e.side + ')' : '')).join(' '))
        : ('未全对：应 ' + expected.map(e => e.lab + (e.side ? '(' + e.side + ')' : '')).join(' ') + '，你 ' + got.map(g => g.lab + (g.side ? '(' + g.side + ')' : '')).join(' '))
    };
  }
  if (inter.type === 'choice') {
    if (inter.multi) {
      const exp = (ak.choices || []).map(String);
      const got = String(did || '').split(/[、,，;；\s]+/).filter(Boolean);
      const passed = exp.length === got.length && exp.every(x => got.includes(x));
      return { passed, verifier: doc.verifier || 'choice-v1', reason: passed ? ('选对了：' + exp.join('、')) : ('选错了：应为 ' + exp.join('、')) };
    }
    const exp = String(ak.choice || '');
    const passed = String(did || '').trim() === exp;
    return { passed, verifier: doc.verifier || 'choice-v1', reason: passed ? ('选对了：' + exp) : ('选错了：应为 ' + exp) };
  }
  if (inter.type === 'match') {
    let got = [];
    try { got = JSON.parse(String(did || '{}')).pairs || []; } catch (e) {}
    const exp = ak.pairs || [];
    const norm = s => String(s || '').replace(/\s+/g, '').toLowerCase();
    const missing = exp.filter(e => !got.some(g => norm(g.left) === norm(e.left) && norm(g.right) === norm(e.right)));
    const passed = missing.length === 0 && got.length === exp.length;
    return { passed, verifier: doc.verifier || 'match-v1', reason: passed ? ('配对正确（' + exp.length + ' 对）') : ('还差/配错 ' + missing.length + ' 对') };
  }
  if (inter.type === 'order') {
    const exp = (ak.order || []).map(String);
    const got = String(did || '').split('→').map(s => s.trim()).filter(Boolean);
    const passed = exp.length === got.length && exp.every((x, i) => x === got[i]);
    return { passed, verifier: doc.verifier || 'order-v1', reason: passed ? ('顺序正确：' + exp.join(' → ')) : ('顺序不对：你排的是 ' + got.join(' → ')) };
  }
  if (inter.type === 'table') {
    let got = [];
    try { got = JSON.parse(String(did || '{}')).cells || []; } catch (e) {}
    const exp = ak.cells || [];
    const missing = exp.filter(e => !got.some(g => Number(g.r) === Number(e.r) && Number(g.c) === Number(e.c) && String(g.value || '').trim() === String(e.value || '').trim()));
    const passed = missing.length === 0;
    return { passed, verifier: doc.verifier || 'table-v1', reason: passed ? ('表格填写正确（' + exp.length + ' 格）') : ('还差/填错 ' + missing.length + ' 格') };
  }
  if (inter.type === 'speak') return null;
  if (inter.type === 'regions') {
    const exp = (ak.regions || []).map(String);
    const got = String(did || '').split(/[\s,，、;；]+/).filter(Boolean);
    const passed = exp.length === got.length && exp.every(x => got.includes(x));
    return { passed, verifier: doc.verifier || 'regions-v1', reason: passed ? ('选对了区域：' + exp.join('、')) : ('未全对：应 ' + exp.join('、') + '，你 ' + got.join('、')) };
  }
  return null;
}
function mockVerify(control, did) {
  const c = control || {};
  if (c.type === 'board') {
    const expected = (c.answer || []).map(ptA1);
    const got = String(did || '').toUpperCase().split(/[\s,，、;]+/).filter(Boolean);
    const missing = expected.filter(x => !got.includes(x));
    const extra = got.filter(x => !expected.includes(x));
    const passed = missing.length === 0 && extra.length === 0 && got.length > 0;
    return {
      passed,
      verifier: 'board-v1',
      reason: passed ? `标对了：${expected.join(' ')}` : `漏标/多标（应 ${expected.join(' ')}，你 ${got.join(' ')}）`
    };
  }
  if (c.type === 'choice') {
    const passed = String(did || '').trim() === String(c.answer || '').trim();
    return { passed, verifier: 'choice-v1', reason: passed ? `选对了：${c.answer}` : `选错了：应为 ${c.answer}` };
  }
  return null;
}

function buildMockReportView(name, opts) {
  const items = S.itemsMap[name] || [];
  const rounds = S.roundsMap[name] || [];
  const ctx = directionContext(name);
  const nb = deriveNotebook(name);
  const ov = notebookOverrides(name);
  const removed = ov.removed.map(normTag).filter(Boolean);
  const refs = [];
  rounds.forEach((r, i) => {
    const raw = normTag(r.misconception);
    if (!raw) return;
    const tag = resolveTag(raw, ov);
    if (!tag || removed.includes(tag)) return;
    let e = refs.find(x => x.tag === tag);
    if (!e) { e = { tag, rounds: [] }; refs.push(e); }
    e.rounds.push(i + 1);
  });
  const cap = (s, n) => { s = String(s || ''); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
  const cites = rounds.map((r, i) => {
    const passed = verdictPassed(r.verdict);
    const tag = String(r.misconception || '').trim();
    const ep = String(r.error_point || '').trim();
    let attrText = '归因：未记录';
    if (tag || ep) attrText = '错因：' + (tag ? `[${tag}] ` : '') + ep;
    else if (r.attribution === 'structured') attrText = '错因：无（结构化归因未发现明显误解）';
    else if (r.attribution === 'offline') attrText = '归因：离线未归因';
    else if (r.attribution === 'unavailable') attrText = '归因：未结构化';
    return {
      index: i + 1, ts: String(r.ts || ''), task: String(r.task || ''),
      verdict: String(r.verdict || ''), passed, verifier: String(r.verifier || ''),
      feedback: String(r.feedback || ''), attrText
    };
  });
  const pass = cites.filter(c => c.passed === true).length;
  const retry = cites.filter(c => c.passed === false).length;
  const unknown = cites.length - pass - retry;
  let trendLabel = '数据不足';
  let trendDetail = '还没有逐轮判定记录，无法判断进步或退步。';
  if (cites.length) {
    const judged = cites.filter(c => c.passed !== null);
    if (!judged.length) {
      trendDetail = '现有轮次没有明确判定（可能为离线自评或旧格式），暂不判断进步或退步。';
    } else if (judged.length < 4) {
      const recent = judged[judged.length - 1];
      trendDetail = `仅 ${judged.length} 轮有明确判定（${judged.filter(c => c.passed).length} 过 / ${judged.filter(c => !c.passed).length} 再练，最近：第 ${recent.index} 轮${recent.passed ? '过' : '再练'}）；至少 4 轮才比较前后变化，暂不判断进步或退步。`;
    } else {
      const mid = Math.floor(judged.length / 2);
      const early = judged.slice(0, mid);
      const late = judged.slice(mid);
      const ep = early.filter(c => c.passed).length;
      const lp = late.filter(c => c.passed).length;
      trendLabel = lp * early.length > ep * late.length ? '进步' : (lp * early.length < ep * late.length ? '退步' : '持平');
      const recent = judged[judged.length - 1];
      trendDetail = `前半（第 ${early[0].index}–${early[early.length - 1].index} 轮）${ep}/${early.length} 过 → 后半（第 ${late[0].index}–${late[late.length - 1].index} 轮）${lp}/${late.length} 过（最近：第 ${recent.index} 轮${recent.passed ? '过' : '再练'}）`;
    }
  }
  const verifiers = [];
  cites.forEach(c => {
    const key = c.verifier.trim() || '未记录';
    let v = verifiers.find(x => x.verifier === key);
    if (!v) { v = { verifier: key, total: 0, pass: 0, retry: 0, unknown: 0, rounds: [] }; verifiers.push(v); }
    v.total++; if (c.passed === true) v.pass++; else if (c.passed === false) v.retry++; else v.unknown++;
    v.rounds.push(c.index);
  });
  const suggestions = [];
  if (nb.length) {
    const top = nb[0];
    const r = refs.find(x => x.tag === top.tag);
    const src = r && r.rounds.length ? '来源：' + r.rounds.map(n => `第 ${n} 轮`).join('、') : '见错因本';
    suggestions.push(`优先攻克反复出现的错因「${top.tag}」（错 ${top.count} 次，${src}）：下次先做到「${cap(top.last_error_point || '对照错点再检查一次', 36)}」。`);
  }
  if (ctx.current_item) suggestions.push(`继续当前地图项：${cap(ctx.current_item, 30)}（进度 ${ctx.done}/${ctx.total}）。`);
  else if (ctx.total > 0 && ctx.done >= ctx.total) suggestions.push('地图项已全部完成，可以重画更进阶的地图，或隔天做一次综合复盘。');
  if (!suggestions.length) suggestions.push(cites.length ? '继续保持当前节奏，完成下一轮练习后再回来复盘。' : '先完成第一轮练习并记录，再回来生成阶段复盘。');

  let md = `# 阶段复盘 · ${name}\n\n`;
  md += `- 生成时间：2026-12-03 10:00\n`;
  md += `- 报告类型：${opts.label}\n`;
  md += `- 模型润色状态：${opts.status}\n`;
  md += `- 提示词版本：report-v1\n`;
  md += `- 数据来源：${name}.md（共 ${cites.length} 轮记录；地图 ${ctx.done}/${ctx.total}）\n\n`;
  md += `## 一、做过的项与进度（本地统计版）\n\n`;
  md += `进度：${ctx.done}/${ctx.total}；当前：${ctx.current_item ? cap(ctx.current_item, 40) : (ctx.done >= ctx.total && ctx.total > 0 ? '地图已完成' : '暂无')}。\n`;
  items.forEach(it => {
    const st = it.state === 'x' ? '[x]' : (it.state === '·' ? '[·]' : (it.state === 's' ? '[s]' : '[ ]'));
    const lb = it.state === 'x' ? '已完成' : (it.state === '·' ? '进行中' : (it.state === 's' ? '已跳过' : '待开始'));
    md += `- ${st} ${it.text}（${lb}）\n`;
  });
  if (!items.length) md += '暂无地图项。\n';
  md += `\n## 二、反复出现的错因（本地统计版：错因本聚合）\n\n`;
  if (!nb.length) md += '错因本暂无聚合错因（通过、离线未归因、未结构化或已移除的标签不进入错因本）。\n';
  else nb.slice(0, 5).forEach(e => {
    const r = refs.find(x => x.tag === e.tag);
    const src = r && r.rounds.length ? r.rounds.map(n => `第 ${n} 轮`).join('、') : '错因本聚合';
    md += `- 「${e.tag}」×${e.count} · 来源：${src} · 最近错点：${cap(e.last_error_point || '未记录具体错点', 48)}\n`;
  });
  md += `\n## 三、判分结果与变化（本地统计版）\n\n`;
  md += `轮次统计：共 ${cites.length} 轮；过 ${pass} 次 / 再练 ${retry} 次 / 无明确判定 ${unknown} 次。\n`;
  if (!verifiers.length) md += '- verifier：暂无记录。\n';
  else verifiers.forEach(v => {
    md += `- verifier ${v.verifier}：${v.total} 次（过 ${v.pass} / 再练 ${v.retry} / 无明确判定 ${v.unknown}）· 来源：${v.rounds.map(n => `第 ${n} 轮`).join('、')}\n`;
  });
  md += `- 判分变化：${trendLabel} — ${trendDetail}\n`;
  if (cites.length) {
    const recent = cites.slice(-3).map(c => `第 ${c.index} 轮 ${c.passed === true ? '过' : (c.passed === false ? '再练' : '无明确判定')}（${c.verifier || 'verifier 未记录'}）`).join('；');
    md += `- 最近判定：${recent}\n`;
  }
  md += `\n## 四、下一步建议（本地统计版）\n\n`;
  suggestions.slice(0, 2).forEach((s, i) => { md += `${i + 1}. ${s}\n`; });
  md += `\n## 五、来源轮次（可核对）\n\n`;
  if (!cites.length) md += '还没有逐轮记录。\n';
  else cites.slice(-20).forEach(c => {
    md += `- 第 ${c.index} 轮 · ${c.ts || '时间未记录'} · 题：${cap(c.task, 36)} · 判定：${c.verdict || '未记录'} · verifier：${c.verifier || '未记录'} · ${c.attrText} · 点评：${cap(c.feedback, 60)}\n`;
  });
  md += '\n';
  if (opts.polished) {
    const polish = nb.length
      ? `从记录看，「${nb[0].tag}」出现 ${nb[0].count} 次；下一步先按已有轮次的错点逐项核对，再完成当前地图项。`
      : (cites.length ? '从记录看，当前节奏稳定；下一步先完成当前地图项，再回来看判定变化。' : '目前记录还少，先完成当前地图项，再回来复盘。');
    md += `## 六、模型润色（模型补充，不改变以上统计与判定）\n\n${polish}\n`;
  } else {
    md += `## 六、模型润色\n\n模型润色未生成（${opts.status}）；以上为本地统计版。\n`;
  }
  return {
    markdown: md,
    path: `C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\logs\\reviews\\${name}.md`,
    generated_at: '2026-12-03 10:00',
    label: opts.label,
    polished: !!opts.polished,
    offline: !!opts.offline,
    degraded: !opts.polished,
    error: opts.polished ? '' : opts.status,
    prompt_version: 'report-v1'
  };
}


// ---------------------------------------------------------------- Phase I agent mode mock
const AGENT_PAGE_CSS = 'body{background:transparent;color:var(--sp-paper-ink,#1E252B);font-family:var(--sp-font);font-size:15px;line-height:1.6;padding:20px 24px;margin:0}#exercise{background:rgba(255,252,245,.62);border:1px solid var(--sp-paper-line,rgba(73,54,32,.16));border-radius:14px;padding:16px 18px;max-width:960px;margin:0 auto;box-shadow:0 2px 6px rgba(73,54,32,.12)}h1{font-size:22px;font-weight:650;margin:0 0 6px;color:var(--sp-paper-ink,#1E252B)}.task{font-size:14.5px;line-height:1.65;margin:0 0 8px;color:var(--sp-paper-soft,#4C4237)}.row{display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin:8px 0}.opt,button{min-height:36px;font-size:13.5px;padding:6px 14px;border-radius:10px;border:1px solid rgba(73,54,32,.24);background:rgba(255,252,245,.62);color:var(--sp-paper-ink,#1E252B);cursor:pointer}.opt.on{border-color:#2E6F84;color:#2E6F84;background:rgba(46,111,132,.08)}input{min-height:36px;font-size:14px;padding:6px 10px;border-radius:10px;border:1px solid rgba(73,54,32,.24);background:rgba(255,254,250,.92);color:var(--sp-paper-ink,#1E252B);width:112px}#page-feedback{margin-top:8px;font-size:13.5px;line-height:1.55;color:var(--sp-paper-soft,#4C4237)}.fb-meta{font-size:12.5px;color:var(--sp-paper-muted,#6B5B47)}.note{font-size:12.5px;color:var(--sp-paper-muted,#6B5B47)}.diagram{display:inline-block;vertical-align:middle;margin-left:8px;background:rgba(255,252,245,.5);border-radius:10px}';

function agentResearch() {
  if (S.researchMode === 'model') {
    return { network_used: false, fallback_to_model_knowledge: true, summary: '已基于模型知识整理电路图符号与串并联规律（未联网检索）。', sources_used: [] };
  }
  if (S.researchMode === 'scary') {
    return { network_used: false, fallback_to_model_knowledge: true, summary: '没有抓取到网上的信息，已基于模型知识整理。', sources_used: [] };
  }
  return { network_used: true, fallback_to_model_knowledge: false, summary: '已参考维基百科来源整理串并联规律。', sources_used: [{ title: 'Series and parallel circuits', url: 'https://en.wikipedia.org/wiki/Series_and_parallel_circuits', used_for: '串并联规律参考' }] };
}
function agentPlanFor(goal) {
  const g = goal || '看懂电路图并会算串并联';
  const r = agentResearch();
  return {
    schema_version: 'learn-plan-1', domain: 'circuits', domain_label: '电子电路',
    learner_profile: '有初中物理基础，想直接看懂电路图并会算串并联', goal: g,
    research: r,
    stages: [{ id: 's1', title: '电路图与计算', goal: '读图判断串并联并完成基础计算', units: [
      { id: 'u1', title: '电路图速读：一眼判断串并联', what: '看懂电路图符号并判断串/并联，同时读出总电阻思路', why: '读图是计算和故障判断的前提', prerequisites: [], acceptance_criteria: ['正确判断图中串并联并说明理由', '写出对应总电阻关系'], teaching_approach: '图示 + 选择 + 数值两问同页提交', materials: ['电路示意图'], estimated_minutes: 8, sources: [] },
      { id: 'u2', title: '串联电阻计算', what: '用 R总=R1+R2 计算串联总电阻', why: '掌握串联计算', prerequisites: ['u1'], acceptance_criteria: ['正确算出串联总电阻'], teaching_approach: '一题数值练习与反馈', materials: [], estimated_minutes: 6, sources: [] },
      { id: 'u3', title: '并联电阻估算', what: '用并联分流规律估算总电阻', why: '区分串并联计算', prerequisites: ['u2'], acceptance_criteria: ['正确区分并计算'], teaching_approach: '图示 + 选择', materials: [], estimated_minutes: 8, sources: [] }
    ] }],
    sources: r.sources_used && r.sources_used.length ? clone(r.sources_used) : [],
    negotiation_history: [], version: 1
  };
}
function agentPlan2(base) {
  const p = clone(base);
  p.stages[0].units = [
    { id: 'u1', title: '电路图速读：直接判断串并联', what: '跳过符号铺陈，直接读图判断串并联并说出依据', why: '响应用户：别铺理论', prerequisites: [], acceptance_criteria: ['正确判断图中串并联并说明理由', '写出对应总电阻关系'], teaching_approach: '图示 + 两问同页提交', materials: ['电路示意图'], estimated_minutes: 7, sources: [] },
    { id: 'u2', title: '串联电阻计算（速算）', what: '直接套 R总=R1+R2 计算串联总电阻', why: '响应用户：会算串并联', prerequisites: ['u1'], acceptance_criteria: ['正确算出串联总电阻'], teaching_approach: '一题数值练习与反馈', materials: [], estimated_minutes: 5, sources: [] }
  ];
  p.negotiation_history = [{ round: 2, feedback: '', confirmed: false, kept: [], changed: ['u1', 'u2'] }];
  p.version = 2;
  return p;
}
function agentPlanDiff(oldP, newP) {
  const oldU = {}, newU = {};
  (oldP.stages||[]).forEach(st=>(st.units||[]).forEach(u=>oldU[u.id]=u));
  (newP.stages||[]).forEach(st=>(st.units||[]).forEach(u=>newU[u.id]=u));
  const kept=[], mod=[], rem=[], add=[];
  Object.keys(oldU).forEach(id=>{ if(!newU[id]) rem.push(id); else if(JSON.stringify(oldU[id])!==JSON.stringify(newU[id])) mod.push({id,title:newU[id].title,reason:'内容/标题调整'}); else kept.push(id); });
  Object.keys(newU).forEach(id=>{ if(!oldU[id]) add.push({id,title:newU[id].title,reason:'新增单元'}); });
  return { kept_unit_ids: kept, modified_units: mod, removed_unit_ids: rem, added_units: add, reordered: false,
    summary: '保留 ' + kept.length + ' 个，修改 ' + mod.length + ' 个，删除 ' + rem.length + ' 个，新增 ' + add.length + ' 个' };
}
function agentPageHtml(kind, stepId, opts) {
  opts = opts || {};
  const rev = opts.revision ? '（修订版：换了一个更直观的例子）' : '';
  const badCss = opts.badLayout ? 'body{padding:0;margin:0}h1{font-size:10px}#exercise{margin-left:40px;width:1600px}' : '';
  const noAck = opts.noAck ? '/* no ack */' : '';
  if (kind === 'u2') {
    return '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><style>' + AGENT_PAGE_CSS + badCss + '</style></head><body>'
      + '<div id="exercise" data-sp-exercise data-step="' + escAttr(stepId) + '"><h1>串联电阻计算 ' + escAttr(stepId) + rev + '</h1><p class="task">R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？</p>'
      + '<div class="row"><input id="answer-num" type="number" placeholder="总电阻 Ω"><button id="submit-btn" type="button">提交</button><span id="status" class="note">' + (opts.revision ? '已按你的反馈更新本页（step_id 保持不变）' : '可反复修改提交') + '</span></div>'
      + '<div id="page-feedback"></div>'
      + '<div id="learner-feedback"><div class="row"><button class="lf-chip" type="button" data-sp-feedback-chip>没听懂</button><button class="lf-chip" type="button" data-sp-feedback-chip>换个例子</button><button class="lf-chip" type="button" data-sp-feedback-chip>太简单</button></div>'
      + '<div class="row"><input id="learner-feedback-input" placeholder="没听懂/换个例子/太简单…"><button id="learner-feedback-send" type="button">发送</button><span id="lf-note" class="note"></span></div></div></div>'
      + '<script>var fb=document.getElementById("page-feedback");function setFb(p){if(window.sparky&&window.sparky.renderFeedback){window.sparky.renderFeedback(p);}else{fb.setAttribute("data-verdict",p.verdict||"retry");fb.textContent=p.feedback||"";}' + noAck + 'if(!' + (opts.noAck ? 'true' : 'false') + '){window.sparky.event("feedback_rendered",{attempt_id:p.attempt_id||"",rendered:true});}}'
      + 'window.sparky.onHostMessage(function(m){if(!m)return;if(m.type==="feedback"){setFb(m.payload||{});}else if(m.type==="reset"){document.getElementById("answer-num").value="";fb.innerHTML="";fb.removeAttribute("data-verdict");}else if(m.type==="hint"&&m.payload&&m.payload.text){document.getElementById("status").textContent="提示："+m.payload.text;}});'
      + 'document.getElementById("submit-btn").onclick=function(){var v=Number(document.getElementById("answer-num").value);window.sparky.submit({type:"numeric",value:{value:v}});};'
      + 'function lf(t){t=String(t||"").trim();if(!t)return;window.sparky.event("learner_feedback",{text:t});document.getElementById("lf-note").textContent="已发送，老师会据此调整本页";}'
      + 'document.getElementById("learner-feedback-send").onclick=function(){lf(document.getElementById("learner-feedback-input").value);document.getElementById("learner-feedback-input").value="";};'
      + 'var chips=document.querySelectorAll("[data-sp-feedback-chip]");for(var i=0;i<chips.length;i++){chips[i].onclick=function(e){lf(e.currentTarget.textContent);};}'
      + 'window.sparky.ready({step:"' + escAttr(stepId) + '"});</script></body></html>';
  }
  // u1 multi-task: choice + numeric
  return '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><style>' + AGENT_PAGE_CSS + badCss + '</style></head><body>'
    + '<div id="exercise" data-sp-exercise data-step="' + escAttr(stepId) + '"><h1>电路图速读：判断串并联 ' + escAttr(stepId) + rev + '</h1>'
    + '<p class="task">图中开关 S 闭合后两灯如何连接？并写出两灯串联时的总电阻（R1=4Ω, R2=6Ω, 单位 Ω）。</p>'
    + '<div class="row"><button id="choice-A" class="opt" type="button">A 串联</button><button id="choice-B" class="opt" type="button">B 并联</button>'
    + '<input id="answer-num" type="number" placeholder="总电阻 Ω"><button id="submit-btn" type="button">提交</button>'
    + '<svg class="diagram" width="130" height="54" viewBox="0 0 130 54" aria-hidden="true"><rect x="2" y="6" width="126" height="42" rx="6" fill="none" stroke="var(--sp-accent)" stroke-width="2"/><circle cx="36" cy="27" r="7" fill="none" stroke="var(--sp-text)" stroke-width="2"/><circle cx="86" cy="27" r="7" fill="none" stroke="var(--sp-text)" stroke-width="2"/><line x1="43" y1="27" x2="79" y2="27" stroke="var(--sp-text)" stroke-width="2"/></svg></div>'
    + '<div id="page-feedback"></div>'
    + '<div id="learner-feedback"><div class="row"><button class="lf-chip" type="button" data-sp-feedback-chip>没听懂</button><button class="lf-chip" type="button" data-sp-feedback-chip>换个例子</button><button class="lf-chip" type="button" data-sp-feedback-chip>太简单</button></div>'
    + '<div class="row"><input id="learner-feedback-input" placeholder="没听懂/换个例子/太简单…"><button id="learner-feedback-send" type="button">发送</button><span id="lf-note" class="note">' + (opts.revision ? '老师已按你的反馈调整了例子' : '可修改后再次提交') + '</span></div></div></div>'
    + '<script>var choice="",fb=document.getElementById("page-feedback");'
    + 'function pick(c){choice=c;var a=document.getElementById("choice-A"),b=document.getElementById("choice-B");a.className="opt"+(c==="A"?" on":"");b.className="opt"+(c==="B"?" on":"");}'
    + 'document.getElementById("choice-A").onclick=function(){pick("A");};document.getElementById("choice-B").onclick=function(){pick("B");};'
    + 'function setFb(p){if(window.sparky&&window.sparky.renderFeedback){window.sparky.renderFeedback(p);}else{fb.setAttribute("data-verdict",p.verdict||"retry");fb.textContent=p.feedback||"";}' + noAck + 'if(!' + (opts.noAck ? 'true' : 'false') + '){window.sparky.event("feedback_rendered",{attempt_id:p.attempt_id||"",rendered:true});}}'
    + 'window.sparky.onHostMessage(function(m){if(!m)return;if(m.type==="feedback"){setFb(m.payload||{});}else if(m.type==="reset"){choice="";document.getElementById("answer-num").value="";fb.innerHTML="";fb.removeAttribute("data-verdict");var a=document.getElementById("choice-A"),b=document.getElementById("choice-B");a.className="opt";b.className="opt";}else if(m.type==="hint"&&m.payload&&m.payload.text){document.getElementById("lf-note").textContent="提示："+m.payload.text;}});'
    + 'document.getElementById("submit-btn").onclick=function(){var num=Number(document.getElementById("answer-num").value);var ans=[{id:"t1",type:"choice",value:{choice:choice}},{id:"t2",type:"numeric",value:{value:num}}];window.sparky.submit({type:"multi",value:{answers:ans}});};'
    + 'function lf(t){t=String(t||"").trim();if(!t)return;window.sparky.event("learner_feedback",{text:t});document.getElementById("lf-note").textContent="已发送，老师会据此调整本页";}'
    + 'document.getElementById("learner-feedback-send").onclick=function(){lf(document.getElementById("learner-feedback-input").value);document.getElementById("learner-feedback-input").value="";};'
    + 'var chips=document.querySelectorAll("[data-sp-feedback-chip]");for(var i=0;i<chips.length;i++){chips[i].onclick=function(e){lf(e.currentTarget.textContent);};}'
    + 'window.sparky.ready({step:"' + escAttr(stepId) + '"});</script></body></html>';
}
function escAttr(s){return String(s==null?'':s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));}
function agentManifest(kind, stepId, opts) {
  opts = opts || {};
  const domain = 'circuits';
  if (kind === 'u2') {
    return { schema_version:'agent-page-1', domain: domain, unit_id:'u2', step_id: stepId, title:'串联电阻计算 ' + stepId + (opts.revision?'（修订版）':''), task:'R1=10Ω 与 R2=15Ω 串联，总电阻是多少 Ω？', size_mode:'standard',
      verifier:{type:'numeric',spec:{expected:25,unit:'Ω'}}, answer_key:{value:25}, hints:['串联总电阻 R总=R1+R2','10+15=25'], sources:[], teaching_approach:'读题后直接套串联公式，可在页内修改重试。',
      adaptation: { from_step: 'v1-u1-s1', signals_used: ['step1 错选 A/wrong_choice', '提示使用 1 级', '页内反馈：太基础，想直接算'], focus_rationale: '进入串联计算并给出数值练习' } };
  }
  return { schema_version:'agent-page-1', domain: domain, unit_id:'u1', step_id: stepId, title:'电路图速读：判断串并联 ' + stepId + (opts.revision?'（修订版）':''), task:'判断图中两灯连接方式，并写出串联总电阻（R1=4Ω,R2=6Ω）', size_mode:'standard',
    tasks:[
      { id:'t1', prompt:'图中两灯连接方式', verifier:{type:'choice',spec:{expected:['B']}}, answer_key:{choice:'B'} },
      { id:'t2', prompt:'若两灯串联，总电阻（Ω）', verifier:{type:'numeric',spec:{expected:10,unit:'Ω'}}, answer_key:{value:10} }
    ],
    verifier:{type:'multi',spec:{tasks:['t1','t2']}}, answer_key:{choice:'B',value:10},
    hints:['看电流从电源出发是否分叉','并联分流，串联电流只有一条路'], sources:[], teaching_approach:'图示 + 两问同页提交，答错可修改重试。' };
}
function agentEnsure() {
  if (!S.agent) S.agent = { dir:'', goal:'', planVersion:1, confirmed:false, plans:{}, metas:{}, planOrder:[], plan:null, confirmedVersion:null, pending:null, attempts:[], hintsUsed:0, hintCache:[], review:null, localRevisions:0, layoutRepairs:0, reviewCalls:0, reviewRejected:false, repairedOnce:false, stepSeq:0, currentUnit:'', lastCandidate:null };
  return S.agent;
}
function agentPlanPayload(ver) {
  const ag = agentEnsure();
  const v = Number(ver || ag.planVersion || 1);
  const plan = ag.plans[v] || ag.plan;
  const meta = ag.metas[v] || {};
  const res = agentResearch();
  return {
    plan: clone(plan), version: v, viewing_version: v, latest_version: ag.planVersion, confirmed_version: ag.confirmedVersion, confirmed: ag.confirmedVersion === v,
    versions: ag.planOrder.map(x => ({ version: x, confirmed: ag.confirmedVersion === x, created_at: '2026-12-22 10:00', feedback: (ag.metas[x]||{}).feedback || '', summary: ((ag.metas[x]||{}).diff||{}).summary || '' })),
    research_md: meta.research_md || res.summary, negotiation_md: meta.negotiation_md || '初始计划已生成，请查看并给出反馈或确认。', reply: meta.reply || '初始计划已生成，请查看并给出反馈或确认。', feedback: meta.feedback || '', diff: meta.diff || null, degraded: false,
    sources: plan.sources || res.sources_used || [], goal: plan.goal, domain_label: plan.domain_label
  };
}
function agentStepPayload() {
  const ag = agentEnsure();
  const p = ag.pending;
  if (!p) return null;
  const a = activeDir();
  const items = a ? (S.itemsMap[a.name] || []) : [];
  const done = items.filter(x => x.state === 'x').length;
  const attempts = ag.attempts.filter(x => x.step_id === p.step_id);
  const last = p.last_feedback || null;
  const hints = (p.manifest && p.manifest.hints) || [];
  return {
    direction: p.direction, plan_version: p.plan_version, unit_id: p.unit_id, unit_index: p.unit_index, step_id: p.step_id,
    title: p.title, goal: p.goal, task: p.task, manifest: p.manifest, notes: p.notes || '', page_html: p.page_html,
    degraded: !!p.degraded, fallback_reason: p.fallback_reason || '', layout_warnings: p.layout_warnings || [],
    hints: hints, hints_used: p.hints_used || 0, hints_revealed: p.hints_revealed || 0,
    attempts: attempts, attempts_count: attempts.length, last_feedback: last, last_review: p.last_review || '', can_next: !!(last && (last.verdict === 'pass' || last.correct)),
    revision_count: p.revision_count || 0, local_revision_count: p.local_revision_count || 0, layout_repair_count: p.layout_repair_count || 0,
    progress: { done: done, total: items.length, items: items.map(x => ({ ...x })) }, step_seq: ag.stepSeq
  };
}
function agentStepView(extra) {
  const ag = agentEnsure();
  const payload = agentStepPayload();
  return { data: Object.assign({ exists: true, kind: 'step', direction: ag.dir, goal: ag.goal, phase: 'learning', payload }, extra || {}) };
}
function agentSetPlanItems() {
  const ag = agentEnsure();
  const a = activeDir();
  if (!a) return;
  const plan = ag.plans[ag.confirmedVersion] || ag.plan;
  const units = [];
  (plan.stages || []).forEach(st => (st.units || []).forEach(u => units.push(u)));
  S.itemsMap[a.name] = units.map(u => ({ text: u.title + '：' + (u.what || ''), state: ' ' }));
  const dir = S.dirs.find(d => d.name === a.name);
  if (dir) { dir.total = units.length; dir.done = 0; }
  ag.confirmed = true;
  ag.stepSeq = 0;
  ag.currentUnit = '';
}
function agentBuildCandidate(kind, opts) {
  const ag = agentEnsure();
  opts = opts || {};
  const seq = ag.stepSeq || 1;
  const unitId = kind;
  const planVer = ag.confirmedVersion || ag.planVersion || 1;
  const stepId = 'v' + planVer + '-' + unitId + '-s' + seq;
  const manifest = agentManifest(unitId, stepId, opts);
  const html = agentPageHtml(unitId, stepId, opts);
  return { direction: ag.dir, plan_version: planVer, unit_id: unitId, step_id: stepId, title: manifest.title, goal: manifest.task, task: manifest.task, manifest: manifest, page_html: html, notes: 'mock candidate', validation: { ok: true, issues: [], warnings: [] }, degraded: false, fallback_reason: '', review_round: 0, total_revisions: 0, layout_repairs: 0, local_revision: !!opts.revision, adaptation: manifest.adaptation || null, generator_attempts: 1 };
}
function agentNeedsAudit(candidate, review) {
  const ag = agentEnsure();
  ag.stepSeq = Math.max(ag.stepSeq, 0);
  ag.lastCandidate = candidate;
  return { data: { exists: true, kind: 'needs_audit', direction: ag.dir, goal: ag.goal, phase: 'reviewing', payload: { candidate: clone(candidate), review_round: candidate.review_round || 0, step_seq: ag.stepSeq, review: review || { round: candidate.review_round || 0, total_revisions: candidate.total_revisions || 0, summary: ag.lastReviewSummary || '' } } } };
}
function agentGradeResult(payload) {
  const ag = agentEnsure();
  const p = ag.pending;
  const manifest = p.manifest || {};
  const attemptIndex = (p.attempts_count || 0) + 1;
  let verdict='retry', correct=false, score=0, feedback='', attr='wrong_choice', next='重新读图后再提交。';
  if (p.unit_id === 'u2') {
    const v = Number(payload && payload.value && payload.value.value);
    if (Math.abs(v - 25) < 1e-6) { verdict='pass'; correct=true; score=1; feedback='正确：串联总电阻 R总=10+15=25Ω。'; attr='none'; next='可以进入下一步并联估算。'; }
    else { verdict='retry'; feedback='你算的是 ' + v + 'Ω；串联总电阻等于各电阻之和：10+15=25Ω。'; attr='wrong_value'; next='先写 R总=R1+R2，再代入 10 和 15。'; }
  } else if (p.unit_id === 'u1') {
    const answers = (payload && payload.value && payload.value.answers) || [];
    const t1 = answers.find(x => x.id === 't1'); const t2 = answers.find(x => x.id === 't2');
    const ch = t1 && t1.value && t1.value.choice;
    const num = t2 && t2.value ? Number(t2.value.value) : NaN;
    if (ch === 'B' && num === 10) { verdict='pass'; correct=true; score=1; feedback='两问都正确：两灯并联；若串联则 R总=4+6=10Ω。'; attr='none'; next='下一步练习串联电阻计算。'; }
    else if (ch === 'B' && num !== 10) { verdict='retry'; feedback='第一问判断正确（并联），但第二问把串联总电阻算成了 ' + num + 'Ω；4+6=10Ω。'; attr='wrong_value'; next='把两问分开检查：先判断连接，再算总电阻。'; }
    else if (ch !== 'B') { verdict='retry'; feedback='你选了 ' + (ch || '未选') + '（串联），但图中电流经干路后分成两条支路分别流过两灯，所以是并联，应选 B；若串联总电阻为 4+6=10Ω。'; attr='wrong_choice'; next='用路径法从电源正极出发追踪电流分支。'; }
    else { verdict='retry'; feedback='还缺少数值答案：串联总电阻 4Ω+6Ω=10Ω。'; attr='wrong_value'; next='补上总电阻数值再提交。'; }
  } else if (manifest.verifier && manifest.verifier.type === 'rubric') {
    const txt = String((payload && payload.value && payload.value.text) || '');
    if (txt.trim().length >= 4) { verdict='pass'; correct=true; score=1; feedback='能用自己的话说明核心要点，通过。'; attr='none'; next='继续下一步。'; }
    else { verdict='retry'; feedback='请用自己的话写出至少一句完整解释。'; attr='empty'; next='先写一句核心概念再举例。'; }
  }
  return { attempt_id: p.step_id + '-a' + attemptIndex, attempt_index: attemptIndex, verdict, correct, passed: correct, score, feedback, error_attribution: attr, error_attribution_zh: attr === 'none' ? '无（回答正确）' : (attr === 'wrong_choice' ? '选项错误' : (attr === 'wrong_value' ? '数值错误' : '未作答')), next_step: next, attempts_count: attemptIndex, hints_used: p.hints_used || 0, unit_id: p.unit_id, step_id: p.step_id, can_next: correct, source: 'agent-grader' };
}

function handle(cmd, args) {
  S.calls.push({ cmd, args });
  switch (cmd) {
    case 'get_state': return { data: stateData() };
    case 'system': return { data: systemData() };
    case 'get_round': {
      if (!S.hasDirection) return { data: {}, error: 'no direction' };
      const a = activeDir();
      const name = a ? a.name : '';
      if (args.fresh && name) delete S.pendingMap[name];
      if (!name || !loadPendingGlobals(name)) {
        S.hintUsed = 0; S.hints = []; S.hintSubmitted = false; S.review = null;
        if (name) savePendingGlobals(name);
      }
      const pend = name ? pendingFor(name) : null;
      const r = (S.d4 && !args.fresh && pend && pend.d4Round) ? clone(pend.d4Round) : roundData();
      if (pend && !pend.policyVersion && r.policy_version) {
        pend.policyVersion = r.policy_version;
        pend.hintBudget = r.hint_max;
        pend.itemState = r.item_state || '';
        pend.feedbackTier = r.feedback_tier || '';
      } else if (pend && pend.policyVersion) {
        r.policy_version = pend.policyVersion;
        r.item_state = pend.itemState || r.item_state;
        r.feedback_tier = pend.feedbackTier || r.feedback_tier;
        r.hint_max = Number(pend.hintBudget) || r.hint_max;
      }
      if (pend) {
        r.hint_used = S.hintUsed;
        r.hint_submitted = S.hintSubmitted;
        r.hints = S.hints.slice();
        r.hint_remaining = S.hintSubmitted ? 0 : Math.max(0, (Number(r.hint_max) || 2) - S.hintUsed);
      }
      if (S.d4 && pend && !pend.d4Round) pend.d4Round = clone(r);
      if (pend && pend.hintSubmitted && pend.feedback) {
        r.resumed_feedback = {
          ...pend.feedback, left: Math.max(0, (r.total || 0) - (r.done || 0)), done: r.done || 0,
          total: r.total || 0, items: (r.items || []).map(x => ({ ...x }))
        };
        r.resumed_did = pend.did || '';
        r.resumed_review = pend.review ? clone(pend.review) : null;
      }
      return { data: r, delay: S.delay };
    }
    case 'agent_state': {
      const ag = S.agent;
      if (!ag || !ag.plan) return { data: { exists: false, kind: 'none', direction: '', goal: '', phase: '', payload: {} } };
      if (!ag.confirmed) return { data: { exists: true, kind: 'plan', direction: ag.dir, goal: ag.goal, phase: 'negotiating', payload: agentPlanPayload(ag.planVersion) } };
      if (ag.pending) return agentStepView();
      return { data: { exists: true, kind: 'confirmed', direction: ag.dir, goal: ag.goal, phase: 'learning', payload: agentPlanPayload(ag.confirmedVersion) } };
    }
    case 'agent_start': {
      if (S.fail === 'agent_start') return { error: '模拟：计划生成失败（测试优雅错误态）' };
      const ag = agentEnsure();
      const a = activeDir();
      const dir = a ? a.name : '电子电路';
      const goal = a ? (S.goalMap[a.name] || a.goal || '') : '看懂电路图并会算串并联';
      const ar = agentResearch();
      ag.dir = dir; ag.goal = goal; ag.planVersion = 1; ag.confirmed = false; ag.confirmedVersion = null; ag.planOrder = [1]; ag.metas = { 1: { research_md: ar.summary, negotiation_md: '初始计划已生成，请查看并给出反馈或确认。' } };
      ag.plan = agentPlanFor(goal); ag.plans = { 1: clone(ag.plan) }; ag.pending = null; ag.attempts = []; ag.hintsUsed = 0; ag.review = null;
      ag.planDeferred = S.agentDelay;
      return { data: { exists: true, kind: 'plan', direction: dir, goal: goal, phase: 'negotiating', payload: agentPlanPayload(1) }, delay: S.agentDelay };
    }
    case 'agent_plan_feedback': {
      const ag = agentEnsure();
      const fb = String(args.feedback || '').trim();
      const old = ag.plans[ag.planVersion] || ag.plan;
      const newP = agentPlan2(old);
      const nv = ag.planVersion + 1;
      newP.version = nv;
      if (newP.negotiation_history && newP.negotiation_history[0]) newP.negotiation_history[0].feedback = fb;
      const diff = agentPlanDiff(old, newP);
      ag.plans[nv] = clone(newP); ag.planOrder.push(nv); ag.planVersion = nv; ag.plan = newP;
      ag.metas[nv] = { feedback: fb, diff: diff, negotiation_md: '已按反馈增量修订：删除了原 u3 并联估算，把 u1 改为直接读图判断串并联，u2 改为速算串联总电阻；其他内容保持目标不变。', reply: '已按反馈增量修订：删除了原 u3 并联估算，把 u1 改为直接读图判断串并联，u2 改为速算串联总电阻；其他内容保持目标不变。', research_md: ag.metas[1].research_md };
      return { data: { exists: true, kind: 'plan', direction: ag.dir, goal: ag.goal, phase: 'negotiating', payload: agentPlanPayload(nv) }, delay: S.agentDelay };
    }
    case 'agent_plan_view': {
      const ag = agentEnsure();
      const v = Number(args.version || ag.planVersion || 1);
      if (!ag.plans[v]) return { error: '找不到计划版本 v' + v };
      return { data: { exists: true, kind: 'plan', direction: ag.dir, goal: ag.goal, phase: ag.confirmed ? 'learning' : 'negotiating', payload: agentPlanPayload(v) } };
    }
    case 'agent_plan_confirm': {
      const ag = agentEnsure();
      const v = Number(args.version || ag.planVersion || 1);
      if (!ag.plans[v]) return { error: '找不到计划版本 v' + v };
      ag.confirmedVersion = v; ag.planVersion = v; ag.confirmed = true;
      agentSetPlanItems();
      return { data: { exists: true, kind: 'confirmed', direction: ag.dir, goal: ag.goal, phase: 'learning', payload: agentPlanPayload(v) } };
    }
    case 'agent_generate_step': {
      const ag = agentEnsure();
      const a = activeDir();
      const items = a ? (S.itemsMap[a.name] || []) : [];
      let idx = items.findIndex(i => i.state === ' ' || i.state === '·');
      if (idx < 0) idx = items.findIndex(i => i.state !== 'x');
      if (idx < 0) return { data: { exists: true, kind: 'done', direction: ag.dir, goal: ag.goal, phase: 'done', payload: { progress: { done: items.filter(i=>i.state==='x').length, total: items.length, items: items.map(x=>({...x})) }, summary: '计划内单元已全部完成' } }, delay: S.agentDelay };
      const plan = ag.plans[ag.confirmedVersion] || ag.plan;
      const units = []; (plan.stages || []).forEach(st => (st.units || []).forEach(u => units.push(u)));
      const unit = units[idx] || units[0];
      ag.stepSeq = ag.stepSeq + 1;
      ag.currentUnit = unit.id;
      const bad = S.agentLayoutBadOnce && !ag.repairedOnce;
      let cand = agentBuildCandidate(unit.id, { badLayout: bad, noAck: S.agentNoAck, revision: false });
      if (bad) cand.layout_repairs = 0;
      ag.lastCandidate = cand;
      ag.pending = null;
      return { data: { exists: true, kind: 'needs_audit', direction: ag.dir, goal: ag.goal, phase: 'reviewing', payload: { candidate: clone(cand), review_round: 0, step_seq: ag.stepSeq, review: { round: 0, total_revisions: 0, summary: '' } } }, delay: S.agentDelay };
    }
    case 'agent_review_step': {
      const ag = agentEnsure();
      const cand = ag.lastCandidate;
      if (!cand) return { error: '当前没有待审校页面' };
      ag.reviewCalls++;
      const wantsReject = S.agentRejectOnce && !ag.reviewRejected;
      if (wantsReject) {
        ag.reviewRejected = true;
        const revised = clone(cand);
        revised.review_round = 1; revised.total_revisions = 1;
        revised.page_html = String(revised.page_html).replace('（修订版：换了一个更直观的例子）', '') + '';
        revised.page_html = revised.page_html.replace('<h1>', '<h1>');
        // make a visible minor fix marker in page without changing step_id
        revised.page_html = revised.page_html.replace('可修改后再次提交', '专家审校后已修正版式，可修改后再次提交');
        revised.manifest.title = revised.manifest.title + '（审校修订）';
        ag.lastCandidate = revised;
        ag.lastReviewSummary = '专家提出 1 条修改意见（版式/措辞），正在修订第 1 轮';
        return { data: { exists: true, kind: 'needs_audit', direction: ag.dir, goal: ag.goal, phase: 'reviewing', payload: { candidate: clone(revised), review_round: 1, step_seq: ag.stepSeq, review: { round: 1, total_revisions: 1, issues_count: 1, reviewer_called: true, summary: ag.lastReviewSummary, degraded: false } } }, delay: S.agentDelay };
      }
      // accept: finalize pending
      const manifest = cand.manifest;
      const p = {
        schema_version: 'agent-pending-1', direction: ag.dir, plan_version: cand.plan_version, unit_id: cand.unit_id, unit_index: (() => { const a2 = activeDir(); const its = a2 ? (S.itemsMap[a2.name] || []) : []; return Math.max(0, its.findIndex(x => x.state !== 'x')); })(),
        step_id: cand.step_id, title: cand.title, goal: cand.goal, task: cand.task, manifest: manifest, page_html: cand.page_html,
        notes: cand.notes, degraded: !!cand.degraded, fallback_reason: cand.fallback_reason || '', layout_warnings: [], hints_used: 0, hints_revealed: 0,
        revision_count: cand.review_round || 0, local_revision_count: ag.pending ? (ag.pending.local_revision_count || 0) : 0, layout_repair_count: cand.layout_repairs || 0,
        attempts_count: (ag.pending && ag.pending.step_id === cand.step_id) ? (ag.pending.attempts_count || 0) : 0,
        last_feedback: (ag.pending && ag.pending.step_id === cand.step_id) ? (ag.pending.last_feedback || null) : null,
        last_review: (ag.pending && ag.pending.step_id === cand.step_id) ? (ag.pending.last_review || '') : ''
      };
      ag.pending = p;
      // mark current item in progress state
      const a = activeDir();
      if (a) { const its = S.itemsMap[a.name] || (S.itemsMap[a.name] = []); const idx2 = its.findIndex(i => i.state === ' ' || i.state === '·'); if (idx2 >= 0) { its[idx2].state = '·'; } }
      if (ag.pending.step_id) {
        const dir = S.dirs.find(d => d.name === (a && a.name));
        if (dir) { const its = S.itemsMap[dir.name] || []; dir.done = its.filter(x => x.state === 'x').length; dir.total = its.length; }
      }
      return { data: { exists: true, kind: 'step', direction: ag.dir, goal: ag.goal, phase: 'learning', payload: agentStepPayload() }, delay: S.agentDelay };
    }
    case 'agent_repair_step': {
      const ag = agentEnsure();
      ag.layoutRepairs++;
      ag.repairedOnce = true;
      const cand = ag.lastCandidate;
      if (!cand) return { error: '当前没有待修复页面' };
      const fixed = clone(cand);
      fixed.page_html = agentPageHtml(fixed.unit_id, fixed.step_id, { revision: false, badLayout: false, noAck: S.agentNoAck });
      fixed.layout_repairs = (fixed.layout_repairs || 0) + 1;
      fixed.total_revisions = (fixed.total_revisions || 0) + 1;
      fixed.review_round = (fixed.review_round || 0) + 1;
      ag.lastCandidate = fixed;
      ag.lastReviewSummary = '版式修复完成（第 ' + fixed.layout_repairs + ' 轮），重新渲染检查';
      return { data: { exists: true, kind: 'needs_audit', direction: ag.dir, goal: ag.goal, phase: 'reviewing', payload: { candidate: clone(fixed), review_round: fixed.review_round, step_seq: ag.stepSeq, repair: true, review: { round: fixed.review_round, total_revisions: fixed.total_revisions, issues_count: (args.issues || []).length, reviewer_called: false, summary: ag.lastReviewSummary, degraded: false } } }, delay: S.agentDelay };
    }
    case 'agent_revise_page': {
      const ag = agentEnsure();
      const p = ag.pending;
      if (!p) return { error: '当前没有学习步骤' };
      if ((p.local_revision_count || 0) >= 2) return { error: '本步骤的页内反馈修订次数已用完（上限 2 次）' };
      const fb = String(args.feedback || '').trim();
      const cand = agentBuildCandidate(p.unit_id, { revision: true, noAck: S.agentNoAck });
      cand.step_id = p.step_id; cand.unit_id = p.unit_id; cand.plan_version = p.plan_version;
      cand.manifest.step_id = p.step_id; cand.manifest.unit_id = p.unit_id;
      cand.manifest.title = cand.manifest.title.replace(p.step_id, p.step_id) + '（修订版）';
      cand.page_html = agentPageHtml(p.unit_id, p.step_id, { revision: true, noAck: S.agentNoAck });
      cand.local_revision = true;
      ag.lastCandidate = cand;
      p.local_revision_count = (p.local_revision_count || 0) + 1;
      ag.localRevisions = p.local_revision_count;
      ag.lastReviewSummary = '已收到页内反馈，正在局部修订（保持同一 unit/step）。';
      return { data: { exists: true, kind: 'needs_audit', direction: ag.dir, goal: ag.goal, phase: 'reviewing', payload: { candidate: clone(cand), review_round: 0, step_seq: ag.stepSeq, local_revision: true, intent: /太简单/.test(fb) ? 'too_easy' : 'clarify_example', guidance: '换更直观例子并保留原交互', ack: '已收到你的反馈，正在调整本页（保持本题 step_id 不变）。', updated_preferences: [], review: { round: 0, total_revisions: 0, summary: '正在按反馈局部修订', local_revision: true } } }, delay: S.agentDelay };
    }
    case 'agent_grade': {
      const ag = agentEnsure();
      if (!ag.pending) return { error: '当前没有待批改的学习步骤' };
      const p = ag.pending;
      const res = agentGradeResult(args.payload || {});
      const payload = clone(args.payload || {});
      const attempt = { attempt_id: res.attempt_id, ts: '2026-12-22 10:00', step_id: p.step_id, unit_id: p.unit_id, task: p.task, payload: payload, verdict: res.verdict, correct: res.correct, score: res.score, feedback: res.feedback, error_attribution: res.error_attribution, error_attribution_zh: res.error_attribution_zh, next_step: res.next_step, hints_used: p.hints_used || 0, attempt_index: res.attempt_index, source: 'agent-grader' };
      ag.attempts.push(attempt);
      p.attempts_count = res.attempt_index;
      p.last_feedback = { attempt_id: res.attempt_id, attempt_index: res.attempt_index, verdict: res.verdict, correct: res.correct, score: res.score, feedback: res.feedback, error_attribution: res.error_attribution, error_attribution_zh: res.error_attribution_zh, next_step: res.next_step };
      const a = activeDir();
      const name = a ? a.name : ag.dir;
      S.roundsMap[name] = S.roundsMap[name] || [];
      S.roundsMap[name].push({ ts: '2026-12-22 10:00', task: p.task, did: JSON.stringify(payload).slice(0, 160), feedback: res.feedback, verdict: res.verdict === 'pass' ? '过（Agent Grader）' : '再练（Agent Grader）', verifier: 'agent-grader', attribution: res.correct ? 'structured' : 'structured', error_point: res.correct ? '' : res.feedback, misconception: res.correct ? '' : res.error_attribution_zh, next_focus: res.next_step, item_index: p.unit_index, item_text: p.title, step_id: p.step_id, unit_id: p.unit_id });
      const items = a ? (S.itemsMap[a.name] || []) : [];
      let idx = items.findIndex(x => x.text === p.title || x.text.indexOf(p.title) === 0);
      if (idx < 0) idx = p.unit_index || 0;
      if (items[idx]) items[idx].state = res.correct ? 'x' : (items[idx].state === 'x' ? 'x' : '·');
      const dir = a ? S.dirs.find(d => d.name === a.name) : null;
      if (dir) { dir.done = items.filter(x => x.state === 'x').length; dir.total = items.length; }
      res.progress = { done: items.filter(x => x.state === 'x').length, total: items.length, items: items.map(x => ({ ...x })) };
      res.attempts_count = p.attempts_count;
      res.hints_used = p.hints_used || 0;
      return { data: res, delay: Math.round(S.agentDelay / 2) };
    }
    case 'agent_hint': {
      const ag = agentEnsure();
      const p = ag.pending;
      if (!p) return { error: '当前没有学习步骤' };
      const hints = (p.manifest && p.manifest.hints) || [];
      const idx = Math.max(1, Number(args.index || 1));
      if (idx > hints.length) return { error: '提示次数已用完' };
      p.hints_revealed = Math.max(p.hints_revealed || 0, idx);
      p.hints_used = Math.max(p.hints_used || 0, idx);
      return { data: { index: idx, text: hints[idx - 1], total: hints.length, used: p.hints_used, max: hints.length, remaining: Math.max(0, hints.length - p.hints_used), source: 'manifest', offline: false, label: '本步教案提示（Generator 生成，随步骤保存）', prompt_version: 'manifest-hints-v1' } };
    }
    case 'agent_request_review': {
      const ag = agentEnsure();
      const p = ag.pending;
      if (!p) return { error: '当前没有学习步骤' };
      if (!ag.attempts || !ag.attempts.length) return { error: '提交并判定后才能复盘' };
      const lastA = ag.attempts[ag.attempts.length - 1];
      const text = '复盘：本题关键在' + (p.unit_id === 'u2' ? '串联总电阻等于各电阻之和 R总=R1+R2。' : '先沿电流路径判断是否分叉：分叉为并联，单一路径为串联。') + (lastA.correct ? '你已答对，下一步可做同型变式巩固。' : '你的错因是「' + lastA.error_attribution_zh + '」，' + lastA.next_step);
      ag.review = text;
      p.last_review = text;
      return { data: { text: text, source: 'model', offline: false, degraded: false, error: '', prompt_version: 'agent-conductor-review-v1' }, delay: S.agentDelay };
    }
    case 'clarify': {
      const p = activeProvider();
      const deg = !!S.offlineFlag || !providerOnline(p);
      return { data: { ...F.clarify(args.text), degraded: deg, error: deg ? '未配置模型' : '' } };
    }
    case 'create_direction': {
      const name = String(args.name || '你好');
      if (!S.dirs.some(d => d.name === name)) {
        S.dirs.push({ name, goal: args.goal || F.clarify(name).goal, done: 0, total: (args.map || []).length || 8, last_note: '', active: true });
        S.itemsMap[name] = (args.map && args.map.length ? args.map : F.MAP).map((t, i) => ({ text: String(t), state: i === 0 ? '·' : ' ' }));
        S.roundsMap[name] = [];
        S.goalMap[name] = args.goal || F.clarify(name).goal;
      }
      S.dirs.forEach(d => { d.active = d.name === name; });
      S.hasDirection = true;
      S.submitted = false;
      delete S.pendingMap[name];
      S.hintUsed = 0; S.hints = []; S.hintSubmitted = false; S.review = null; S.reviewCalls = 0;
      savePendingGlobals(name);
      return { data: stateData() };
    }
    case 'submit_round': {
      if (S.fail === 'submit_round') return { error: 'command deserialization failed: self_note' };
      S.hintSubmitted = true; S.review = null; S.reviewCalls = 0;
      const finishSubmit = (data) => {
        const a = activeDir();
        const pol = a ? policyForRound(a.name) : policyForState(' ');
        data.policy_version = data.policy_version || pol.version;
        data.feedback_tier = data.feedback_tier || pol.feedbackTier;
        if (typeof data.feedback === 'string' && !data.judge_failed) {
          data.feedback = capFeedbackByPolicy(pol, data.feedback);
        }
        if (a) {
          const pend0 = pendingFor(a.name);
          if (!pend0.policyVersion) {
            pend0.policyVersion = pol.version;
            pend0.hintBudget = pol.hintBudget;
            pend0.itemState = pol.itemState;
            pend0.feedbackTier = pol.feedbackTier;
          }
          const pend = pendingFor(a.name);
          const curD4 = S.d4 && pend.d4Round ? pend.d4Round : null;
          if (S.d4 && curD4 && !data.judge_failed) {
            const arr = S.itemsMap[a.name] || (S.itemsMap[a.name] = []);
            const idx = Number(curD4.item_index || 0);
            if (arr[idx]) arr[idx].state = data.passed ? 'x' : '·';
            const itemText = arr[idx] ? arr[idx].text : '';
            (S.roundsMap[a.name] = S.roundsMap[a.name] || []).push({
              ts: '2026-12-02 09:00', task: args.task || curD4.task || '', did: args.did || '',
              feedback: data.feedback || '', verdict: data.verdict || '', verifier: data.verifier || '',
              attribution: data.attribution || '', error_point: data.error_point || '',
              misconception: data.misconception || '', next_focus: data.next_focus || '',
              item_index: idx, item_text: itemText, round_kind: curD4.round_kind || '',
              variant: curD4.variant || '', variant_prompt: curD4.variant_prompt || '',
              control_summary: mockControlSummary(args.control, args.doc),
              policy_version: data.policy_version || pol.version, hint_budget: pol.hintBudget,
              hint_count: S.hintUsed, hints: S.hints.map(h => ({ ...h }))
            });
            const dir = S.dirs.find(d => d.name === a.name);
            if (dir) { dir.done = arr.filter(x => x.state === 'x').length; dir.total = arr.length; }
            data.done = arr.filter(x => x.state === 'x').length;
            data.total = arr.length;
            data.left = Math.max(0, data.total - data.done);
            data.items = arr.map(x => ({ ...x }));
          }
          if (S.d4) S.d4SubmitCount++;
          pend.hints = S.hints.map(h => ({ ...h }));
          pend.hintUsed = S.hintUsed;
          pend.hintSubmitted = true;
          pend.review = null;
          pend.did = args.did || '';
          pend.feedback = clone(data);
          if (!data.judge_failed) {
            pend.judged = {
              task: args.task || '', did: args.did || '', feedback: data.feedback || '',
              verdict: data.verdict || '', passed: !!data.passed, verifier: data.verifier || '',
              control: args.control || { type: 'text' }, hint_count: S.hintUsed,
              attribution: data.attribution || '', error_point: data.error_point || '',
              misconception: data.misconception || '', next_focus: data.next_focus || ''
            };
          } else {
            pend.judged = null;
          }
        }
        return { data };
      };
      const a = activeDir();
      const items = a ? (S.itemsMap[a.name] || []) : [];
      const done = items.filter(i => i.state === 'x').length;
      const total = items.length;
      const base = { left: total - done, done, total, items: items.map(x => ({ ...x })) };
      if (S.judgeFail) {
        return finishSubmit({ ...base, feedback: '点评未生成，已保留你的作答', passed: false, status: 'judge_failed',
          degraded: false, verifier: '', verdict: '', judge_failed: true,
          message: 'HTTP 401 · 密钥无效或未授权，请检查 API key', error: 'HTTP 401' });
      }
      if (S.offlineLocal) {
        const v = mockVerifyDoc(args.doc, args.did) || mockVerify(args.control, args.did);
        if (v) {
          const feedback = `离线本地判定（${v.verifier}）：${v.reason}`;
          return finishSubmit({ ...base, feedback, passed: v.passed, status: 'offline', degraded: true,
            verifier: v.verifier, verdict: `${v.passed ? '过' : '再练'}（离线本地判定 ${v.verifier}）`,
            judge_failed: false, message: '', error: '未配置模型',
            attribution: 'offline', error_point: '', misconception: '', next_focus: '' });
        }
      }
      if (S.offlineFlag) {
        const fb = args.self_note ? `离线自评（未调用模型）：${args.self_note}` : '离线模式：点评未生成，已保留你的作答（离线自评，未计入进度）';
        return finishSubmit({ ...base, feedback: fb, passed: false, status: 'offline', degraded: true,
          verifier: 'offline-self', verdict: '离线自评（未计入进度）', judge_failed: false,
          message: '离线自评，未计入进度', error: '未配置模型',
          attribution: 'offline', error_point: '', misconception: '', next_focus: '' });
      }
      S.submitted = true;
      if (S.unstructured) {
        const fb = args.self_note || '这里还差一点，请对照题目再检查。';
        if (a) {
          (S.roundsMap[a.name] = S.roundsMap[a.name] || []).push({
            ts: '2026-12-02 09:00', task: args.task || '', did: args.did || '', feedback: fb,
            verdict: '再练（模型判定）', verifier: 'llm-v1', attribution: 'unavailable',
            error_point: '', misconception: '', next_focus: ''
          });
        }
        return finishSubmit({ ...base, feedback: fb, passed: false,
          status: 'ok', degraded: false, verifier: 'llm-v1', verdict: '再练（模型判定）',
          judge_failed: false, message: '', error: '',
          attribution: 'unavailable', error_point: '', misconception: '', next_focus: '' });
      }
      if (S.d2) {
        const tag = '漏看边界';
        const ep = '把第 3 行漏掉了';
        const nf = '先圈出边界再检查';
        const fb = '第 3 行漏掉了，边界条件没检查到。';
        if (a) {
          (S.roundsMap[a.name] = S.roundsMap[a.name] || []).push({
            ts: '2026-12-02 09:10', task: args.task || '', did: args.did || '', feedback: fb,
            verdict: '再练（模型判定）', verifier: 'llm-v1', attribution: 'structured',
            error_point: ep, misconception: tag, next_focus: nf
          });
        }
        return finishSubmit({ ...base, feedback: fb, passed: false,
          status: 'ok', degraded: false, verifier: 'llm-v1', verdict: '再练（模型判定）',
          judge_failed: false, message: '', error: '',
          attribution: 'structured', error_point: ep, misconception: tag, next_focus: nf });
      }
      const passed = S.d4 ? (S.d4Pass && !(S.d4FirstRetry && S.d4SubmitCount === 0)) : false;
      return finishSubmit({ ...base, feedback: args.self_note || 'D4 不是星位，星位在四线交叉点。', passed,
        status: 'ok', degraded: false, verifier: 'llm-v1',
        verdict: passed ? '过（模型判定）' : '再练（模型判定）',
        judge_failed: false, message: '', error: '' });
    }
    case 'request_hint': {
      if (S.fail === 'request_hint') return { error: '提示生成失败（模拟）' };
      if (S.hintSubmitted) return { error: '本题已提交，不能再要提示' };
      const ha0 = activeDir();
      const pol = ha0 ? policyForRound(ha0.name) : policyForState(' ');
      const max = pol.hintBudget;
      const lvl = Number(args.level || 0);
      if (lvl < 1 || lvl > max) {
        if (lvl > max) {
          if (max <= 1 && pol.itemState === 'x') {
            return { error: `已通过的地图项提示上限为 ${max} 级（策略 ${pol.version}），不能请求第 ${lvl} 级提示` };
          }
          return { error: `提示次数已用完（当前项最多 ${max} 级，策略 ${pol.version}），不能请求第 ${lvl} 级提示` };
        }
        return { error: `提示等级不合法：应为 1 到 ${max}（收到 ${lvl}）` };
      }
      if (S.hintUsed >= max) return { error: `提示次数已用完（当前项最多 ${max} 级，策略 ${pol.version}）` };
      if (lvl !== S.hintUsed + 1) return { error: '提示等级不合法：当前应先请求 ' + (S.hintUsed + 1) + ' 级' };
      const p = activeProvider();
      const offline = S.offlineFlag || !providerOnline(p);
      const text = offline
        ? (lvl === 1 ? '先抓住题目要你交出的东西，再想第一步该确认哪一处。'
          : '对照题目要求逐项检查你的做法，优先核对最容易漏掉的条件。')
        : (lvl === 1 ? '先看清目标与约束，再想要先确认哪一处。'
          : '回到题目条件，逐项核对你打算提交的内容。');
      S.hintUsed++;
      const entry = {
        level: lvl, text,
        source: offline ? 'offline' : 'model',
        offline, leak_filtered: false, degraded: offline,
        error: offline ? '未配置模型' : ''
      };
      S.hints.push(entry);
      const ha = activeDir();
      if (ha) {
        const p0 = pendingFor(ha.name);
        if (!p0.policyVersion) {
          p0.policyVersion = pol.version; p0.hintBudget = max;
          p0.itemState = pol.itemState; p0.feedbackTier = pol.feedbackTier;
        }
        savePendingGlobals(ha.name);
      }
      return { data: {
        ...entry, used: S.hintUsed, max, remaining: Math.max(0, max - S.hintUsed),
        prompt_version: 'hint-v1', policy_version: pol.version
      } };
    }
    case 'generate_report': {
      if (S.reportFail) return { error: '阶段复盘生成失败（模拟）' };
      const a = activeDir();
      const name = String(args.direction || (a && a.name) || '');
      if (!name || !(S.itemsMap[name] || S.roundsMap[name] || S.dirs.some(d => d.name === name))) {
        return { error: '找不到方向日志' };
      }
      const p = activeProvider();
      const offline = S.offlineFlag || !providerOnline(p);
      const polished = !offline && !S.reportPolishFail;
      const status = polished ? '已生成'
        : (offline ? '未生成（未配置模型）' : '未生成（模型调用失败：模拟失败）');
      const label = polished ? '本地统计版 + 模型润色' : '本地统计版';
      const view = buildMockReportView(name, { polished, offline, status, label });
      S.reportCalls++;
      S.reportsMap[name] = view;
      return { data: view, delay: S.reportDelay || undefined };
    }
    case 'request_review': {
      if (!S.hintSubmitted) return { error: '本题还未提交，不能复盘' };
      if (S.reviewFail) return { error: '复盘未生成：模拟失败' };
      if (S.review) {
        return { data: S.review, delay: S.reviewDelay || undefined };
      }
      const p = activeProvider();
      const offline = S.offlineFlag || !providerOnline(p);
      const text = offline
        ? '离线复盘（未调用模型）：参考要点：先复述题目要求，再对照自己的作答找出漏掉的条件。'
        : '复盘：你这次在关键条件上漏看了一处，正确思路是先拆清目标与约束，再逐项核对。';
      const data = {
        text,
        source: offline ? 'offline' : 'model',
        offline, degraded: offline,
        error: offline ? '未配置模型' : '',
        prompt_version: 'review-v1',
        regenerated: false, kept_previous: false, regenerate_error: ''
      };
      S.review = data;
      S.reviewCalls++;
      const ra = activeDir();
      if (ra) savePendingGlobals(ra.name);
      return { data, delay: S.reviewDelay || undefined };
    }
    case 'regenerate_review': {
      if (!S.hintSubmitted) return { error: '本题还未提交，不能复盘' };
      if (S.reviewRegenFail) return { error: '重新生成复盘失败（模拟）' };
      const p = activeProvider();
      const offline = S.offlineFlag || S.reviewRegenOffline || !providerOnline(p);
      if (offline && S.review) {
        const prev = clone(S.review);
        prev.kept_previous = true;
        prev.regenerated = false;
        prev.regenerate_error = '重新生成未成功，已保留上一版复盘：未配置模型';
        return { data: prev, delay: S.reviewRegenDelay || S.reviewDelay || undefined };
      }
      S.reviewCalls++;
      const text = offline
        ? '离线复盘（未调用模型）：参考要点：重新生成的本地参考要点。'
        : ('复盘（重新生成第 ' + S.reviewCalls + ' 版）：你这次在关键条件上漏看了一处，正确思路是先拆清目标与约束，再逐项核对。');
      const data = {
        text,
        source: offline ? 'offline' : 'model',
        offline, degraded: offline,
        error: offline ? '未配置模型' : '',
        prompt_version: 'review-v1',
        regenerated: true, kept_previous: false, regenerate_error: ''
      };
      S.review = data;
      const ra = activeDir();
      if (ra) savePendingGlobals(ra.name);
      return { data, delay: S.reviewRegenDelay || S.reviewDelay || undefined };
    }
    case 'resize_board': case 'resize_menu': return { data: {} };
    case 'plugin:window|start_dragging': case 'plugin:window|start_resize_dragging':
    case 'plugin:window|internal_toggle_maximize': case 'plugin:window|maximize': case 'plugin:window|unmaximize':
      return { data: null };
    case 'switch_direction': {
      const name = String(args.name || '');
      const prev = activeDir();
      if (prev) savePendingGlobals(prev.name);
      const found = S.dirs.find(d => d.name === name);
      if (found) {
        S.dirs.forEach(d => { d.active = d.name === name; });
        S.hasDirection = true;
        if (!loadPendingGlobals(name)) {
          S.hintUsed = 0; S.hints = []; S.hintSubmitted = false; S.review = null;
          savePendingGlobals(name);
        }
      }
      return { data: stateData() };
    }
    case 'new_direction': {
      const prev = activeDir();
      if (prev) delete S.pendingMap[prev.name];
      S.hasDirection = false;
      S.hintUsed = 0; S.hints = []; S.hintSubmitted = false; S.review = null;
      S.dirs.forEach(d => { d.active = false; });
      return { data: stateData(), view: 'entry' };
    }
    case 'show_board': case 'open_board': return { data: {}, view: 'resume' };
    case 'show_log_view': return { data: {}, view: 'log' };
    case 'show_providers': return { data: {}, view: 'providers' };
    case 'set_settings': {
      const p = activeProvider();
      if (args.model) S.model = args.model;
      if (args.base_url) S.baseUrl = args.base_url;
      if (args.quality_model) S.qualityModel = args.quality_model;
      if (args.api_key) S.key = args.api_key;
      if (p && S.providers.length) {
        if (args.model) p.model = args.model;
        if (args.base_url) p.base_url = args.base_url;
        if (args.quality_model) p.quality_model = args.quality_model;
        if (args.api_key) { p.api_key = args.api_key; p.has_key = true; }
      }
      S.onboardingDone = true;
      return { data: systemData() };
    }
    case 'test_connection': {
      let p = null;
      if (args.provider_id) p = S.providers.find(x => x.id === args.provider_id) || null;
      if (!p) p = activeProvider();
      const base = args.base_url || (p && p.base_url) || S.baseUrl;
      const key = (args.api_key !== undefined) ? args.api_key : ((p && p.api_key) || S.key || '');
      if (!key && !isLocalBase(base)) {
        const msg = '未配置 API Key：请填写密钥后再测试连接';
        return { data: { ok: false, message: msg, ms: 0, main_ok: false, quality_ok: false,
          main_message: msg, quality_message: msg } };
      }
      if (S.pingFail || /sk-bad/.test(key)) {
        const msg = 'HTTP 401 · 密钥无效或未授权，请检查 API key';
        return { data: { ok: false, message: msg, ms: 0, main_ok: false, quality_ok: false,
          main_message: msg, quality_message: msg } };
      }
      return { data: { ok: true, message: '已连通 · 主模型 12ms · 质量模型 18ms', ms: 12,
        main_ok: true, quality_ok: true, main_message: '已连通 · 12ms', quality_message: '已连通 · 18ms' } };
    }
    case 'save_provider': {
      let id = args.id || '';
      let found = S.providers.find(p => p.id === id);
      if (!found) {
        id = id || ('p' + (++S.providerSeq));
        found = { id, name: '', base_url: '', model: '', quality_model: '', api_key: '', provider: '' };
        S.providers.push(found);
      }
      if (args.name !== undefined && args.name !== '') found.name = args.name;
      if (args.base_url) found.base_url = args.base_url;
      if (args.model) found.model = args.model;
      if (args.quality_model) found.quality_model = args.quality_model;
      if (args.clear_key) found.api_key = '';
      else if (args.api_key) found.api_key = args.api_key;
      found.provider = providerKind(found.base_url);
      found.local_endpoint = isLocalBase(found.base_url);
      found.has_key = !!found.api_key;
      if (!found.name) found.name = found.provider;
      if (!found.quality_model) found.quality_model = found.model;
      if (args.make_active || !S.activeProviderId) S.activeProviderId = id;
      syncActiveToLegacy();
      S.onboardingDone = true;
      return { data: systemData() };
    }
    case 'delete_provider': {
      S.providers = S.providers.filter(p => p.id !== args.id);
      if (S.activeProviderId === args.id) {
        S.activeProviderId = S.providers[0] ? S.providers[0].id : '';
      }
      syncActiveToLegacy();
      if (!S.providers.length) { S.key = ''; }
      return { data: systemData() };
    }
    case 'set_active_provider': {
      if (S.providers.some(p => p.id === args.id)) S.activeProviderId = args.id;
      syncActiveToLegacy();
      S.offlineFlag = false;
      return { data: systemData() };
    }
    case 'clear_provider_key': {
      const p = S.providers.find(x => x.id === args.id);
      if (p) { p.api_key = ''; p.has_key = false; }
      syncActiveToLegacy();
      return { data: systemData() };
    }
    case 'dismiss_onboarding': {
      S.onboardingDone = true;
      return { data: stateData() };
    }
    case 'rename_direction': {
      const oldName = String(args.old_name || '');
      const newName = String(args.new_name || '').trim();
      const d = S.dirs.find(x => x.name === oldName);
      if (!d) return { error: '原方向不存在' };
      if (!newName) return { error: '方向名不能为空' };
      d.name = newName;
      S.itemsMap[newName] = S.itemsMap[oldName] || [];
      S.roundsMap[newName] = S.roundsMap[oldName] || [];
      S.goalMap[newName] = S.goalMap[oldName] || d.goal;
      if (S.reportsMap[oldName]) S.reportsMap[newName] = S.reportsMap[oldName];
      if (S.pendingMap[oldName]) { S.pendingMap[newName] = S.pendingMap[oldName]; delete S.pendingMap[oldName]; }
      if (S.mergesMap[oldName]) { S.mergesMap[newName] = S.mergesMap[oldName]; delete S.mergesMap[oldName]; }
      if (S.removedMap[oldName]) { S.removedMap[newName] = S.removedMap[oldName]; delete S.removedMap[oldName]; }
      delete S.itemsMap[oldName]; delete S.roundsMap[oldName]; delete S.goalMap[oldName];
      delete S.reportsMap[oldName];
      return { data: stateData() };
    }
    case 'delete_direction': {
      const name = String(args.name || '');
      S.dirs = S.dirs.filter(d => d.name !== name);
      delete S.itemsMap[name]; delete S.roundsMap[name]; delete S.goalMap[name];
      delete S.reportsMap[name]; delete S.pendingMap[name];
      delete S.mergesMap[name]; delete S.removedMap[name];
      S.hasDirection = false;
      return { data: stateData() };
    }
    case 'set_item_state': {
      const name = String(args.name || '');
      const items = S.itemsMap[name] || [];
      const idx = Number(args.index);
      if (items[idx]) items[idx].state = String(args.state);
      if (activeDir() && activeDir().name === name) delete S.pendingMap[name];
      const d = S.dirs.find(x => x.name === name);
      if (d) { d.done = items.filter(i => i.state === 'x').length; d.total = items.length; }
      return { data: stateData() };
    }
    case 'rename_misconception': {
      const a = activeDir();
      const name = args.direction || (a && a.name) || '';
      const oldTag = normTag(args.old_tag);
      const newTag = normTag(args.new_tag);
      if (!name) return { error: '还没有方向' };
      if (!oldTag) return { error: '原错因标签无效' };
      if (!newTag) return { error: '新错因标签不能为空' };
      const entries = deriveNotebook(name);
      if (!entries.some(e => e.tag === oldTag)) return { error: '错因本中没有这个标签' };
      if (oldTag === newTag) return { data: stateData() };
      const ov = notebookOverrides(name);
      if (resolveTag(newTag, ov) === oldTag) return { error: '不能合并成循环' };
      const merges = ov.merges.filter(m => m[0] !== oldTag);
      merges.push([oldTag, newTag]);
      S.mergesMap[name] = merges;
      S.removedMap[name] = (S.removedMap[name] || []).filter(t => normTag(t) !== newTag && normTag(t) !== oldTag);
      return { data: stateData() };
    }
    case 'remove_misconception': {
      const a = activeDir();
      const name = args.direction || (a && a.name) || '';
      const tag = normTag(args.tag);
      if (!name) return { error: '还没有方向' };
      if (!tag) return { error: '错因标签无效' };
      const entries = deriveNotebook(name);
      if (!entries.some(e => e.tag === tag)) return { error: '错因本中没有这个标签' };
      const removed = (S.removedMap[name] || []).filter(t => normTag(t) !== tag);
      removed.push(tag);
      S.removedMap[name] = removed;
      return { data: stateData() };
    }
    case 'restore_misconception': {
      const a = activeDir();
      const name = args.direction || (a && a.name) || '';
      const tag = normTag(args.tag);
      if (!name) return { error: '还没有方向' };
      if (!tag) return { error: '错因标签无效' };
      const removed = S.removedMap[name] || [];
      if (!removed.some(t => normTag(t) === tag)) return { error: '错因本中没有这个被移除的标签' };
      S.removedMap[name] = removed.filter(t => normTag(t) !== tag);
      return { data: stateData() };
    }
    case 'redraw_map': {
      const name = String(args.name || (activeDir() && activeDir().name) || '');
      if (!name) return { error: '还没有方向' };
      S.itemsMap[name] = F.MAP.slice(0, 5).map((t, i) => ({ text: t, state: ' ' }));
      delete S.pendingMap[name];
      const d = S.dirs.find(x => x.name === name);
      if (d) { d.total = 5; d.done = 0; }
      return { data: stateData() };
    }
    case 'default_export_path': {
      return { data: 'C:\\Users\\YDJ\\Downloads\\sparky-export-20261203-100000.zip', delay: S.exportPathDelay || undefined };
    }
    case 'default_import_path': {
      return { data: 'C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\forge-export.zip' };
    }
    case 'export_data': {
      const snap = snapshotState();
      snap.providers.forEach(p => { p.api_key = ''; p.has_key = false; });
      snap.key = '';
      S.exported = snap;
      const target = args.path || 'C:\\Users\\YDJ\\Downloads\\sparky-export-20261203-100000.zip';
      S.lastExportPath = target;
      return { data: { ok: true, path: target, message: `已导出 ${S.dirs.length} 个方向（不含密钥）：${target}` } };
    }
    case 'import_preview': {
      if (!S.exported) return { error: '读不到导出包：找不到备份 zip' };
      const e = S.exported;
      const dirs = (e.dirs || []).map(d => d.name);
      const existing = S.dirs.map(d => d.name);
      const replace = dirs.filter(n => existing.includes(n));
      const added = dirs.filter(n => !existing.includes(n));
      const roundCount = dirs.reduce((n, name) => n + ((e.roundsMap[name] || []).length), 0);
      const reportCount = Object.values(e.reportsMap || {}).filter(Boolean).length;
      return { data: {
        path: args.path || 'C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\forge-export.zip',
        exported_at: '2026-12-03T10:00:00Z',
        direction_count: dirs.length, round_count: roundCount,
        report_count: reportCount, pending_count: Object.keys(e.pendingMap || {}).length,
        directions: dirs, replace_directions: replace, new_directions: added,
        will_replace_existing: replace.length > 0
      } };
    }
    case 'import_data': {
      if (args.confirm !== true) return { error: '导入需要先预览并确认；未确认时不会改动本地数据' };
      if (!S.exported) return { error: '找不到导出包' };
      const e = S.exported;
      const before = snapshotState();
      before.providers.forEach(p => { p.api_key = ''; p.has_key = false; });
      before.key = '';
      S.lastBackup = before;
      S.backupPath = 'C:\\Users\\YDJ\\AppData\\Roaming\\com.forge.desktop\\forge\\backups\\sparky-import-backup-20261203-100001.zip';
      const existing = S.dirs.map(d => d.name);
      const dirs = (e.dirs || []).map(d => d.name);
      const replaced = dirs.filter(n => existing.includes(n));
      const added = dirs.filter(n => !existing.includes(n));
      const roundCount = dirs.reduce((n, name) => n + ((e.roundsMap[name] || []).length), 0);
      const reportCount = Object.values(e.reportsMap || {}).filter(Boolean).length;
      S.dirs = clone(e.dirs); S.itemsMap = clone(e.itemsMap); S.roundsMap = clone(e.roundsMap);
      S.goalMap = clone(e.goalMap); S.mergesMap = clone(e.mergesMap || {});
      S.removedMap = clone(e.removedMap || {}); S.reportsMap = clone(e.reportsMap || {});
      S.pendingMap = clone(e.pendingMap || {});
      S.hasDirection = e.hasDirection;
      S.activeProviderId = e.activeProviderId; S.providers = clone(e.providers);
      S.key = e.key; S.model = e.model; S.baseUrl = e.baseUrl; S.qualityModel = e.qualityModel;
      S.onboardingDone = e.onboardingDone; S.offlineFlag = e.offlineFlag;
      S.hintUsed = 0; S.hints = []; S.hintSubmitted = false; S.review = null;
      const a = activeDir();
      if (a) loadPendingGlobals(a.name);
      let msg = `已导入 ${dirs.length} 个方向 / ${roundCount} 轮记录`;
      if (replaced.length) msg += `；替换现有方向 ${replaced.length} 个（${replaced.join('、')}）`;
      if (added.length) msg += `；新增方向 ${added.length} 个（${added.join('、')}）`;
      msg += `；导入前已备份原日志到：${S.backupPath}`;
      return { data: {
        ...stateData(), backup_path: S.backupPath, message: msg,
        direction_count: dirs.length, round_count: roundCount, report_count: reportCount,
        replaced_directions: replaced, added_directions: added
      } };
    }
    case 'cancel_request': { S.cancelCalls++; return { data: true }; }
    case 'quit': { S.quitCalls++; return { data: true }; }
    case 'hide_board': return { data: {} };
    default: return { data: {} };
  }
}

const server = http.createServer((req, res) => {
  const u = new URL(req.url, 'http://localhost');
  if (u.pathname === '/__reset') {
    S = makeState(u.searchParams);
    res.writeHead(200, { 'Content-Type': 'application/json' }); res.end('{"ok":true}'); return;
  }
  if (u.pathname === '/__calls') {
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify({
      calls: S.calls,
      state: {
        hasDirection: S.hasDirection, submitted: S.submitted,
        cancelCalls: S.cancelCalls,
        providers: S.providers.map(p => ({ id: p.id, name: p.name, api_key: p.api_key })),
        dirs: S.dirs.map(d => d.name),
        exported: !!S.exported,
        hintUsed: S.hintUsed, hints: S.hints.map(h => ({ ...h })),
        hintSubmitted: S.hintSubmitted, reviewCalls: S.reviewCalls, review: S.review,
        notebook: activeDir() ? deriveNotebook(activeDir().name) : [],
        feed: activeDir() ? misconceptionFeed(activeDir().name) : '',
        reportCalls: S.reportCalls,
        report: activeDir() ? (S.reportsMap[activeDir().name] || null) : null,
        backupPath: S.backupPath,
        hasBackup: !!S.lastBackup,
        pending: activeDir() ? clone(S.pendingMap[activeDir().name] || null) : null,
        context: activeDir() ? directionContext(activeDir().name) : null,
        itemsMap: clone(S.itemsMap), roundsMap: clone(S.roundsMap),
        d4SubmitCount: S.d4SubmitCount, d4Retries: S.d4Retries, d4Fallbacks: S.d4Fallbacks,
        quitCalls: S.quitCalls || 0,
        legacyCompat: !!S.legacyCompat,
        agent: S.agent ? { dir: S.agent.dir, goal: S.agent.goal, planVersion: S.agent.planVersion, confirmed: S.agent.confirmed, confirmedVersion: S.agent.confirmedVersion, stepSeq: S.agent.stepSeq, currentUnit: S.agent.currentUnit, attempts: clone(S.agent.attempts || []), pendingStepId: S.agent.pending ? S.agent.pending.step_id : null, pendingUnit: S.agent.pending ? S.agent.pending.unit_id : null, pendingPage: S.agent.pending ? S.agent.pending.page_html : null, pendingManifest: S.agent.pending ? S.agent.pending.manifest : null, localRevisions: S.agent.localRevisions || 0, reviewCalls: S.agent.reviewCalls || 0, reviewRejected: !!S.agent.reviewRejected, layoutRepairs: S.agent.layoutRepairs || 0, review: S.agent.review || null, lastCandidatePage: S.agent.lastCandidate ? S.agent.lastCandidate.page_html : null, lastReviewSummary: S.agent.lastReviewSummary || '' } : null
      }
    }));
    return;
  }
  if (u.pathname === '/__invoke' && req.method === 'POST') {
    let body = ''; req.on('data', c => body += c);
    req.on('end', () => {
      let out;
      try {
        const q = JSON.parse(body || '{}');
        out = handle(q.cmd || '', q.args || {});
      } catch (e) { out = { data: {}, error: String(e) }; }
      const send = () => { res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' }); res.end(JSON.stringify(out)); };
      if (out.delay) setTimeout(send, out.delay); else send();
    });
    return;
  }
  if (u.pathname === '/__e2e.js') {
    res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8', 'Cache-Control': 'no-store' });
    res.end('window.__FORGE_E2E_LEGACY__ = ' + (S && S.legacyCompat ? 'true' : 'false') + ';\n' + MOCK); return;
  }
  const name = u.pathname === '/' ? 'board.html' : u.pathname.replace(/^\//, '');
  const file = path.join(FRONT, name);
  if (!file.startsWith(FRONT) || !fs.existsSync(file)) { res.writeHead(404); res.end('not found'); return; }
  let text = fs.readFileSync(file, 'utf8');
  if (file.endsWith('.html')) text = text.replace(/<head>/i, '<head>\n<script src="/__e2e.js"></script>');
  res.writeHead(200, {
    'Content-Type': (file.endsWith('.js') ? 'application/javascript' : (file.endsWith('.css') ? 'text/css' : 'text/html')) + '; charset=utf-8',
    'Cache-Control': 'no-store'
  });
  res.end(text);
});

if (require.main === module) server.listen(PORT, '127.0.0.1', () => console.log(`E2E server: http://127.0.0.1:${PORT}/`));
module.exports = { server, PORT };
