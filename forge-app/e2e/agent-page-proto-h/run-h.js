/* Phase H harness: owner-approved FOUR-AGENT mechanism (Conductor / Generator / Expert Reviewer / Grader)
   validated end-to-end on 围棋 + 电子电路. All calls are fresh-context deepseek-flash calls.
   No rule engines or domain-specific checkers: correctness gate = independent Reviewer agent.
   Reuses Phase G thin contract, tokens.css, bridge.js, probe.js and validator.
   Usage:
     node e2e/agent-page-proto-h/run-h.js --domain all
     node e2e/agent-page-proto-h/run-h.js --domain go --skip-gate
     node e2e/agent-page-proto-h/run-h.js --gate-only
*/
'use strict';
const fs = require('fs');
const path = require('path');
const { callFlash, extractJson, loadOwnerKey, scrubText, MODEL, MAX_BUDGET_TOKENS } = require('./flash');
const { validateSubmission } = require('../agent-page-proto/validate-page');
const prompts = require('./prompts');
const { launchBrowser, serveQa, captureWorkbench, captureProgress, snapshotCase, renderLearningFlow, preflightQaDriver } = require('./render');

const ROOT = __dirname;
const REPO = path.resolve(ROOT, '..', '..');
const QA = path.join(REPO, 'qa', 'agent-page-proto-h');
const G_QA = path.join(REPO, 'qa', 'agent-page-proto');
const BUDGET_CAP = Math.min(1500000, MAX_BUDGET_TOKENS);

function arg(name, dflt) { const i = process.argv.indexOf('--' + name); if (i < 0) return dflt; const n = process.argv[i + 1]; return (n === undefined || n.startsWith('--')) ? true : n; }
const DOMAIN_ARG = arg('domain', 'all');
const SKIP_GATE = !!arg('skip-gate', false);
const GATE_ONLY = !!arg('gate-only', false);

const DOMAINS = {
  go: {
    key: 'go', label: '围棋', profile: '完全新手，想能独立下完一盘并懂基本气/提子/死活概念',
    feedback: '太基础，跳过棋盘介绍，直接气/提子/死活，想快点下棋',
    inPageFeedback: '没听懂，换个例子',
    sources: [
      { title: 'Wikipedia · Go (game)', url: 'https://en.wikipedia.org/api/rest_v1/page/summary/Go_(game)' },
      { title: 'Wikipedia · Rules of Go', url: 'https://en.wikipedia.org/api/rest_v1/page/summary/Rules_of_Go' },
    ],
    guidance: '围棋硬性：9×9 棋盘使用 0-based 交点坐标 (x,y)；气=上下左右相邻空点（整块共享）；0 气提子并移除；自杀=落子后己方整块 0 气且未提掉对方；劫不能立即回提；死活/双真眼规则必须正确。页面棋盘、棋子绘制、判定逻辑、qa_driver 与 manifest.answer_key 必须使用同一套坐标，不能出现“合法着被标为自杀”或答案键与题意矛盾。',
  },
  circuits: {
    key: 'circuits', label: '电子电路', profile: '有初中物理基础，想会看懂电路图并分析串并联电路',
    feedback: '别铺理论，直接看懂电路图、会算串并联',
    inPageFeedback: '太简单，想直接算一道串并联',
    sources: [
      { title: 'Wikipedia · Series and parallel circuits', url: 'https://en.wikipedia.org/api/rest_v1/page/summary/Series_and_parallel_circuits' },
      { title: 'Wikipedia · Electric current', url: 'https://en.wikipedia.org/api/rest_v1/page/summary/Electric_current' },
      { title: "Wikipedia · Ohm's law", url: "https://en.wikipedia.org/api/rest_v1/page/summary/Ohm%27s_law" },
    ],
    guidance: '电路硬性：使用标准元件符号；每个元件/端子必须接入回路，无悬空导线、无电源短路；串联=单一闭合回路、并联=清晰分支节点；SVG 连线端点坐标必须真实连接，标称拓扑必须与图一致；电流/电压/电阻计算（欧姆定律、串并联公式）自己重算并核对单位。',
  },
};

const usage = [];
const graderResults = [];
const gradeContext = {};
let browser = null, baseUrl = '', serverHandle = null;

function totalTokens() { return usage.reduce((a, e) => a + ((e.tokens && e.tokens.total) || 0), 0); }
function mkdirp(p) { fs.mkdirSync(p, { recursive: true }); }
function readJsonSafe(p) { try { return JSON.parse(fs.readFileSync(p, 'utf8')); } catch (e) { return null; } }
function writeJson(p, obj) { mkdirp(path.dirname(p)); fs.writeFileSync(p, JSON.stringify(obj, null, 2)); }
function writeText(p, s) { mkdirp(path.dirname(p)); fs.writeFileSync(p, s); }
function stableStringify(v) {
  if (Array.isArray(v)) return '[' + v.map(stableStringify).join(',') + ']';
  if (v && typeof v === 'object') return '{' + Object.keys(v).sort().map(k => JSON.stringify(k) + ':' + stableStringify(v[k])).join(',') + '}';
  return JSON.stringify(v);
}
function flattenUnits(plan) {
  const out = [];
  (plan && Array.isArray(plan.stages) ? plan.stages : []).forEach((s, si) => (s && Array.isArray(s.units) ? s.units : []).forEach((u, ui) => out.push({ stage_index: si, stage_id: s.id, unit_index: ui, unit: u })));
  return out;
}
function planOutline(plan, maxWhat) {
  const m = maxWhat || 130;
  return {
    goal: plan && plan.goal,
    stages: (plan && plan.stages || []).map(st => ({
      id: st.id, title: st.title,
      units: (st.units || []).map(u => ({ id: u.id, title: u.title, what: String(u.what || '').slice(0, m), acceptance_criteria: u.acceptance_criteria, teaching_approach: u.teaching_approach })),
    })),
    sources: (plan && plan.sources || []).map(x => ({ title: x.title, url: x.url })),
  };
}
function validatePlan(plan) {
  const issues = [];
  if (!plan || typeof plan !== 'object') return { ok: false, issues: ['plan is not an object'] };
  if (plan.schema_version !== 'learn-plan-1') issues.push('schema_version must be learn-plan-1');
  for (const k of ['domain', 'domain_label', 'learner_profile', 'goal']) if (typeof plan[k] !== 'string' || !plan[k].trim()) issues.push('missing ' + k);
  if (!Array.isArray(plan.stages) || plan.stages.length === 0) issues.push('stages must be non-empty array');
  const units = flattenUnits(plan);
  if (units.length < 4) issues.push('plan needs at least 4 units (got ' + units.length + ')');
  const ids = new Set();
  for (const { unit: u } of units) {
    if (!u || typeof u !== 'object') { issues.push('unit is not an object'); continue; }
    for (const k of ['id', 'title', 'what', 'why', 'teaching_approach']) if (typeof u[k] !== 'string' || !u[k].trim()) issues.push(`unit ${u.id || '?'}: missing ${k}`);
    if (typeof u.id === 'string') { if (ids.has(u.id)) issues.push('duplicate unit id ' + u.id); ids.add(u.id); }
    for (const k of ['prerequisites', 'acceptance_criteria', 'materials', 'sources']) if (!Array.isArray(u[k])) issues.push(`unit ${u.id || '?'}: ${k} must be an array`);
    if (typeof u.estimated_minutes !== 'number') issues.push(`unit ${u.id || '?'}: estimated_minutes must be a number`);
  }
  if (!Array.isArray(plan.sources)) issues.push('sources must be an array');
  if (!plan.research || typeof plan.research !== 'object') issues.push('research object missing');
  return { ok: issues.length === 0, issues };
}
function planDiff(a, b) {
  const ua = flattenUnits(a), ub = flattenUnits(b);
  const mapA = new Map(ua.map(x => [x.unit.id, x.unit]));
  const mapB = new Map(ub.map(x => [x.unit.id, x.unit]));
  const kept = [], modified = [], removed = [], added = [];
  for (const [id, u] of mapA) {
    if (!mapB.has(id)) { removed.push(id); continue; }
    const u2 = mapB.get(id);
    if (stableStringify(u) === stableStringify(u2)) kept.push(id);
    else {
      const fields = Array.from(new Set([...Object.keys(u), ...Object.keys(u2)])).filter(k => stableStringify(u[k]) !== stableStringify(u2[k]));
      modified.push({ id, fields_changed: fields });
    }
  }
  for (const [id] of mapB) if (!mapA.has(id)) added.push(id);
  const orderA = ua.map(x => x.unit.id), orderB = ub.map(x => x.unit.id);
  const reordered = orderA.filter(x => orderB.includes(x)).join('>') !== orderB.filter(x => orderA.includes(x)).join('>');
  return {
    kept_unit_ids: kept, modified_units: modified, removed_unit_ids: removed, added_units: added, reordered,
    order_before: orderA, order_after: orderB,
    first_unit_before: ua[0] ? { id: ua[0].unit.id, title: ua[0].unit.title } : null,
    first_unit_after: ub[0] ? { id: ub[0].unit.id, title: ub[0].unit.title } : null,
    unit_counts: { before: ua.length, after: ub.length },
  };
}
function buildPlanDiffMd(diff) {
  const lines = ['# Plan diff (v1 → v2)', '', `Units: ${diff.unit_counts.before} → ${diff.unit_counts.after}`, ''];
  lines.push('- Kept unchanged: ' + (diff.kept_unit_ids.join(', ') || '(none)'));
  lines.push('- Modified: ' + (diff.modified_units.map(x => `${x.id} (${x.fields_changed.join(', ')})`).join('; ') || '(none)'));
  lines.push('- Removed: ' + (diff.removed_unit_ids.join(', ') || '(none)'));
  lines.push('- Added: ' + (diff.added_units.join(', ') || '(none)'));
  lines.push('- Reordered: ' + diff.reordered);
  lines.push('- First unit before: ' + (diff.first_unit_before ? `${diff.first_unit_before.id} ${diff.first_unit_before.title}` : '(none)'));
  lines.push('- First unit after: ' + (diff.first_unit_after ? `${diff.first_unit_after.id} ${diff.first_unit_after.title}` : '(none)'));
  return lines.join('\n') + '\n';
}

async function roleCall(opts) {
  if (totalTokens() >= BUDGET_CAP - 500) throw new Error(`token budget exhausted: ${totalTokens()} >= ${BUDGET_CAP}`);
  const t0 = Date.now();
  const res = await callFlash(opts, entry => usage.push(entry));
  const u = res.usage || { total: 0 };
  console.log(`    [${opts.role}/${opts.stage}${opts.domain ? ' ' + opts.domain : ''}] ${u.total} tok (in ${u.input}/out ${u.output}), ${res.wall_ms}ms, finish=${res.finish_reason || '?'}, total=${totalTokens()}`);
  return res;
}

function makeProgress(domain) {
  const file = path.join(QA, domain, 'progress-state.json');
  let st = { domain, current: 'research', stage_title: '正在调研课程内容', message: '正在调研…', step_label: '第1步', history: [], updated_at: new Date().toISOString() };
  writeJson(file, st);
  async function set(patch, shotName, logMessage) {
    st = { ...st, ...patch, updated_at: new Date().toISOString() };
    if (logMessage) {
      st.history = Array.isArray(st.history) ? st.history : [];
      st.history.push({ at: new Date().toISOString(), stage: st.current, message: logMessage, elapsed_ms: patch.elapsed_ms });
      if (st.history.length > 30) st.history = st.history.slice(-30);
    }
    writeJson(file, st);
    if (shotName && browser) {
      try { await captureProgress(browser, baseUrl, domain, path.join(QA, domain, '00-progress', shotName)); }
      catch (e) { console.log('    [progress screenshot failed] ' + String(e && e.message || e).slice(0, 160)); }
    }
  }
  return { set, get: () => st, file };
}

function domainGuidance(domain) { return DOMAINS[domain].guidance; }

/* ---------------------------------------------------------------- research + plan (Conductor) */
async function fetchResearchSources(domain) {
  const cfg = DOMAINS[domain];
  const out = [];
  for (const s of cfg.sources) {
    try {
      const r = await fetch(s.url, { signal: AbortSignal.timeout(15000) });
      const text = await r.text();
      let j = null; try { j = JSON.parse(text); } catch (e) {}
      if (!r.ok || !j) throw new Error('HTTP ' + r.status);
      out.push({ title: s.title, url: s.url, ok: true, fetched_at: new Date().toISOString(), extract: String(j.extract || '').slice(0, 1400), description: String(j.description || '').slice(0, 600) });
    } catch (e) {
      out.push({ title: s.title, url: s.url, ok: false, error: String(e && e.message || e).slice(0, 160) });
    }
  }
  return out;
}

async function conductorPlan(domain, progress) {
  const cfg = DOMAINS[domain];
  const outDir = path.join(QA, domain, '01-research');
  mkdirp(outDir);
  await progress.set({ current: 'research', stage_title: '正在调研课程内容', message: '正在调研…', step_label: '第1步', goal: `为「${cfg.label}」准备一条能快速上手的学习路径`, learner_profile: cfg.profile, progress_note: 'Conductor 正在读取可靠来源并校准知识边界' }, '01-research-1280x800.png', '正在调研…');
  const sources = await fetchResearchSources(domain);
  writeJson(path.join(outDir, 'sources.json'), sources);
  const sourceText = sources.map((s, i) => `[${i + 1}] ${s.title}\nURL: ${s.url}\n${s.ok ? '摘要: ' + s.extract + (s.description ? '\n描述: ' + s.description : '') : '抓取失败: ' + s.error}`).join('\n\n');
  const user = [
    `领域：${cfg.label}（domain key: ${domain}）`,
    `学习者画像：${cfg.profile}`,
    '下面是编排器实时抓取的真实来源摘要（只能引用这些 URL；若某条抓取失败要如实说明）：',
    sourceText,
    '',
    '请完成调研笔记 + 初始学习计划（5–6 个单元，1–2 个阶段）。初始计划可包含一个面向新手的基础入门单元，之后用户可能要求跳过它；每个单元都要有一个可判分练习。',
    '输出 learn-plan-1 JSON + research_md（见 system 规则）。',
  ].join('\n');
  let res = await roleCall({ role: 'Conductor', stage: 'research+plan', domain, system: prompts.CONDUCTOR_PLAN_SYSTEM, user, json: true, maxTokens: 6000, temperature: 0.2, timeoutMs: 150000 });
  let obj = res.json;
  const pickPlan = o => (o && o.plan && typeof o.plan === 'object') ? o.plan : ((o && o.schema_version === 'learn-plan-1') ? o : null);
  if (!obj || !pickPlan(obj)) {
    writeJson(path.join(outDir, 'conductor-raw-attempt1.json'), { raw_json: obj, text_scrub: scrubText(res.text || '', '').slice(0, 4000) });
    res = await roleCall({ role: 'Conductor', stage: 'research+plan-retry', domain, system: prompts.CONDUCTOR_PLAN_SYSTEM + '\n上一次输出不是合法 JSON 或结构不对；这次只输出一个 JSON 对象 {"plan": {...}, "research_md": "..."}。', user, json: true, maxTokens: 6000, temperature: 0, timeoutMs: 150000 });
    obj = res.json;
  }
  let plan = pickPlan(obj);
  let val = validatePlan(plan);
  if (!val.ok) {
    const fixUser = `你的 plan 未通过结构检查，问题：\n- ${val.issues.join('\n- ')}\n请修正后重新输出完整 JSON（plan + research_md）。原输出摘要：\n${JSON.stringify(obj || {}).slice(0, 12000)}`;
    res = await roleCall({ role: 'Conductor', stage: 'research+plan-repair', domain, system: prompts.CONDUCTOR_PLAN_SYSTEM, user: fixUser, json: true, maxTokens: 6000, temperature: 0, timeoutMs: 150000 });
    obj = res.json;
    plan = pickPlan(obj);
    val = validatePlan(plan);
  }
  if (!val.ok) throw new Error(`Conductor plan invalid (${domain}): ${val.issues.join('; ')}`);
  writeText(path.join(outDir, 'research.md'), obj.research_md || '');
  writeJson(path.join(outDir, 'plan.json'), plan);
  writeJson(path.join(outDir, 'plan.v1.json'), plan);
  writeJson(path.join(outDir, 'conductor-call.json'), { role: 'Conductor', model: MODEL, tokens: res.usage, wall_ms: res.wall_ms, finish_reason: res.finish_reason, validation: val });
  writeJson(path.join(outDir, 'stage-summary.json'), {
    stage: 'research+plan', ok: true, model: MODEL, plan_validation: val, sources: sources.map(s => ({ title: s.title, url: s.url, ok: s.ok })),
    units: flattenUnits(plan).map(x => ({ id: x.unit.id, title: x.unit.title })),
    conductor: { tokens: res.usage, wall_ms: res.wall_ms, turns: 1 },
  });
  await captureWorkbench(browser, baseUrl, domain, 'plan', path.join(outDir, 'plan-1280x800.png'), { fullPage: true });
  return plan;
}

/* ---------------------------------------------------------------- plan negotiation (Conductor) */
async function conductorNegotiate(domain, planV1, progress) {
  const cfg = DOMAINS[domain];
  const outDir = path.join(QA, domain, '02-negotiation');
  mkdirp(outDir);
  const user = [
    `领域：${cfg.label}（${domain}）`, `学习者画像：${cfg.profile}`,
    `用户对当前计划的自然语言反馈：「${cfg.feedback}」`,
    '原计划 plan_v1：', '```json', JSON.stringify(planV1, null, 2), '```',
    '请做增量修订，输出 JSON {plan, negotiation_md, changes}（plan 必须合法、5–6 单元、新的第一单元直接体现反馈）。',
  ].join('\n');
  let res = await roleCall({ role: 'Conductor', stage: 'negotiate-plan', domain, system: prompts.CONDUCTOR_NEGOTIATE_SYSTEM, user, json: true, maxTokens: 6000, temperature: 0.2, timeoutMs: 150000 });
  let obj = res.json;
  if (!obj || !obj.plan) {
    res = await roleCall({ role: 'Conductor', stage: 'negotiate-plan-retry', domain, system: prompts.CONDUCTOR_NEGOTIATE_SYSTEM + '\n上一次输出不是合法 JSON；这次只输出 JSON 对象。', user, json: true, maxTokens: 6000, temperature: 0, timeoutMs: 150000 });
    obj = res.json;
  }
  let planV2 = obj && obj.plan;
  let val = validatePlan(planV2);
  let diff = planDiff(planV1, planV2 || {});
  const changedCount = diff.added_units.length + diff.removed_unit_ids.length + diff.modified_units.length + (diff.reordered ? 1 : 0);
  if (!val.ok || changedCount === 0) {
    const strictUser = user + `\n\n上一次结果的问题：${!val.ok ? '结构问题：' + val.issues.join('; ') : '没有产生任何实质修订（kept/modified/removed/added/reordered 全无变化）'}。这次必须基于反馈做实质增量修订：删除/跳过被嫌基础的内容、提前或合并用户要求的内容、更新第一单元；只输出 JSON。`;
    res = await roleCall({ role: 'Conductor', stage: 'negotiate-plan-repair', domain, system: prompts.CONDUCTOR_NEGOTIATE_SYSTEM, user: strictUser, json: true, maxTokens: 6000, temperature: 0, timeoutMs: 150000 });
    obj = res.json;
    planV2 = obj && obj.plan;
    val = validatePlan(planV2);
    diff = planDiff(planV1, planV2 || {});
  }
  if (!val.ok) throw new Error(`Conductor revised plan invalid (${domain}): ${val.issues.join('; ')}`);
  writeJson(path.join(outDir, 'plan.v2.json'), planV2);
  writeJson(path.join(outDir, 'plan.json'), planV2);
  writeText(path.join(outDir, 'negotiation.md'), obj.negotiation_md || '');
  writeJson(path.join(outDir, 'changes.json'), { ...(obj.changes || {}), computed_diff: diff });
  writeJson(path.join(outDir, 'plan.diff.json'), diff);
  writeText(path.join(outDir, 'plan.diff.md'), buildPlanDiffMd(diff));
  writeJson(path.join(outDir, 'confirmation.json'), { confirmed: true, confirmed_by: 'owner-simulation', confirmed_at: new Date().toISOString(), feedback: cfg.feedback, plan_file: 'plan.v2.json' });
  writeJson(path.join(outDir, 'conductor-call.json'), { role: 'Conductor', model: MODEL, tokens: res.usage, wall_ms: res.wall_ms, finish_reason: res.finish_reason, validation: val });
  writeJson(path.join(outDir, 'stage-summary.json'), {
    stage: 'negotiation', ok: true, model: MODEL, feedback: cfg.feedback, diff, plan_validation: val,
    conductor: { tokens: res.usage, wall_ms: res.wall_ms, turns: 1 },
  });
  await captureWorkbench(browser, baseUrl, domain, 'negotiation', path.join(outDir, 'negotiation-1280x800.png'), { fullPage: true });
  return planV2;
}

/* ---------------------------------------------------------------- Generator / Reviewer helpers */
function parseGeneratorOutput(text) {
  let s = String(text || '').trim();
  s = s.replace(/^```(?:text|html)?\s*/i, '').replace(/```\s*$/i, '');
  let m = s.match(/===\s*MANIFEST\s*===\s*([\s\S]*?)\s*===\s*PAGE_HTML\s*===\s*([\s\S]*?)\s*===\s*NOTES\s*===\s*([\s\S]*)$/i);
  if (!m) m = s.match(/===\s*MANIFEST\s*===\s*([\s\S]*?)\s*===\s*PAGE_HTML\s*===\s*([\s\S]*)$/i);
  if (!m) return null;
  let manifest = extractJson(m[1]);
  let html = m[2].trim().replace(/^```(?:html)?\s*/i, '').replace(/```\s*$/i, '');
  let notes = m[3] ? m[3].trim() : '';
  if (!manifest || !html) return null;
  return { manifest, html, notes };
}

function validateHSubmission(manifest, html, opts) {
  opts = opts || {};
  const base = validateSubmission(manifest, html);
  // Accept semantically-equivalent bridge aliases (e.g. const b = window.sparky; b.submit(...)).
  var bridgeAlias = /window\.sparky/.test(html) && /\.\s*submit\s*\(/.test(html) && /\.\s*ready\s*\(/.test(html);
  const issues = base.issues.filter(x => !(bridgeAlias && /page does not call (?:window\.)?sparky\.(?:ready|submit)/.test(x)));
  for (const [needle, label] of [
    ['page-feedback', 'missing in-page #page-feedback container'],
    ['learner-feedback-input', 'missing unified in-page #learner-feedback-input'],
    ['learner-feedback-send', 'missing unified in-page #learner-feedback-send'],
    ['onHostMessage', 'missing window.sparky.onHostMessage feedback handler'],
    ['feedback_rendered', 'missing feedback_rendered acknowledgement event'],
    ['learner_feedback', 'missing learner_feedback event emission'],
  ]) if (!html.includes(needle)) issues.push(label);
  if (opts.requireAdaptation) {
    if (!manifest.adaptation || typeof manifest.adaptation !== 'object') issues.push('step 2 manifest.adaptation object is required');
    else {
      if (!Array.isArray(manifest.adaptation.signals_used) || manifest.adaptation.signals_used.length === 0) issues.push('manifest.adaptation.signals_used must be a non-empty array');
      if (typeof manifest.adaptation.focus_rationale !== 'string' || !manifest.adaptation.focus_rationale.trim()) issues.push('manifest.adaptation.focus_rationale must be a non-empty string');
    }
  }
  return { ok: issues.length === 0, issues, warnings: base.warnings, base };
}

function explainIssue(x) {
  if (typeof x !== 'string') return `- [${x.severity || 'issue'}${x.category ? '/' + x.category : ''}] ${x.location ? x.location + ': ' : ''}${x.description || ''}${x.evidence ? '（证据：' + String(x.evidence).slice(0, 220) + '）' : ''}${x.suggestion ? ' → ' + x.suggestion : ''}`;
  if (x.startsWith('qa_driver_selector_missing:')) return '- ' + x + ' —— 初始 DOM 中不存在该选择器。棋盘题常见原因：选了被棋子占据的交点（只有空交点才生成 click target）。请从你页面里的 occupied/石头列表确认一个确定未被占据、且不是正确答案的空点（例如远离棋块的空角），确保 wrong/correct 选择器都在初始 DOM 中存在并且可见。';
  if (x.startsWith('qa_driver_selector_not_visible:')) return '- ' + x + ' —— 元素存在但不可见（display/visibility/opacity/尺寸为 0）。请让 qa_driver 选择器指向可见可点击的元素。';
  if (x.startsWith('qa_driver_preflight_failed:')) return '- ' + x + ' —— 页面交互不稳定：点击/悬停（mouseenter/click）时不要重建整个 SVG/DOM，否则 Playwright 点击目标会被销毁并被页面拦截（pointer events intercepted）。请改为只更新必要的属性/class 或把事件绑定到稳定元素；确保 qa_driver.wrong 和 qa_driver.correct 在初始页面都能稳定点击，且答错后仍可重选。';
  if (x.startsWith('qa_driver_wrong_submit_no_host_attempt:')) return '- ' + x + ' —— wrong 动作没有产生可提交的选择：常见原因是 wrong 选择器指向了被棋子占据/被禁用（class dis / pointer-events:none）的交点，或页面初始没有任何默认选择、点击被忽略，导致 submit 早退没有调用 window.sparky.submit。请把 wrong 改成一个确定空着且可点击、且不是正确答案的空点；不要依赖默认选择；确认点击 submit 后确实调用 window.sparky.submit({type,value})。';
  if (x.startsWith('qa_driver_correct_submit_no_host_attempt:')) return '- ' + x + ' —— correct 动作没有产生第二次提交：常见原因是答错后页面锁死、correct 选择器无效、或 submit 按钮被禁用。答错后必须保持可编辑并能改选/重填后再次提交。';
  if (x.startsWith('qa_driver_wrong_and_correct_payloads_identical:')) return '- ' + x + ' —— wrong 与 correct 提交的 payload 完全相同：请检查三点并全部修复：(1) 不要用 submitted/answered 标志在提交后忽略后续点击或禁用选项/棋盘（答错后必须还能改选）；(2) 不要把 qa_driver.wrong 和 correct 写反：wrong 必须选一个与 answer_key 不同的空点/错误选项，correct 必须选 answer_key 的正确答案；(3) 提交时读取当前 selection，而不是缓存旧值。修复后第二次提交的 payload 必须与第一次不同。';
  if (x.startsWith('feedback_not_rendered_in_page_during_preflight:')) return '- ' + x + ' —— 页内反馈未渲染：请确认 onHostMessage 收到 feedback 后写入可见的 #page-feedback 并调用 window.sparky.event("feedback_rendered", {attempt_id, rendered:true})。';
  if (/does not consume any --sp-/.test(x)) return '- ' + x + ' —— CSS 中必须实际使用至少 3 次 var(--sp-...) tokens（颜色/圆角/间距等），不能全部硬编码；使用 --sp-bg/--sp-surface/--sp-text/--sp-accent/--sp-line/--sp-radius 等。';
  if (/no qa_driver/.test(x)) return '- ' + x + ' —— manifest 必须包含 qa_driver {wrong, submit, correct}，且每个选择器都在初始页面存在、可见、可点击。';
  return '- ' + x;
}
function issuesToText(issues) {
  return (issues || []).slice(0, 10).map(explainIssue).join('\n');
}

function buildGeneratorUser({ domain, cfg, plan, unit, stepGoal, stepLabel, learnerContext, extraPrompt, revision }) {
  const lines = [];
  lines.push(`领域：${cfg.label}（domain: ${domain}）`, `学习者画像：${cfg.profile}`, `步骤标签：${stepLabel}`, `步骤目标：${stepGoal}`);
  if (unit) lines.push('当前单元定义（务必对齐 acceptance_criteria）：', '```json', JSON.stringify(unit, null, 2), '```');
  if (plan) lines.push('确认计划概要（只需要对齐，不需要重排）：', '```json', JSON.stringify(planOutline(plan, 120), null, 2), '```');
  if (learnerContext) lines.push('学习者上下文 / 适配信号：', '```json', JSON.stringify(learnerContext, null, 2), '```');
  lines.push('领域正确性硬性要求：' + domainGuidance(domain));
  if (extraPrompt) lines.push('额外要求：\n' + extraPrompt);
  if (revision) {
    lines.push('', '===== 局部修订模式 =====');
    lines.push('原因：' + (revision.reason || ''));
    if (revision.learnerFeedback) lines.push('学习者页内反馈原文：「' + revision.learnerFeedback + '」');
    if (revision.conductorGuidance) lines.push('Conductor 对本次修订的指导：' + revision.conductorGuidance);
    if (revision.issues && revision.issues.length) lines.push('需要修复的具体问题（全部处理）：\n' + issuesToText(revision.issues));
    lines.push('当前 page.html：', '```html', revision.currentHtml || '', '```');
    lines.push('当前 manifest.json：', '```json', JSON.stringify(revision.currentManifest || {}, null, 2), '```');
    lines.push('修订要求：做最小必要的局部改进，保留已工作的布局、稳定 id、qa_driver 选择器、页内 page-feedback 与 learner-feedback 通道、原 verifier 类型（除非问题要求修改）。若因答案/题目/图示错误被审校打回，必须真正纠正语义并同步 manifest/answer_key/qa_driver。输出完整更新版 page.html + manifest + notes（仍用三个 section）。');
  } else {
    lines.push('', '设计一个聚焦的互动教学页：先给清晰解释/示例/图示，再给 ONE 个可判分练习（board/choice/numeric/text 等），并按要求实现页内 Grader 反馈区与统一页内反馈输入。请让核心图/题/提交按钮在 iframe 首屏可见，页面紧凑专业。');
  }
  lines.push('输出必须严格使用 ===MANIFEST=== / ===PAGE_HTML=== / ===NOTES=== 三个 section。');
  return lines.join('\n');
}

async function callGenerator({ domain, stage, outDir, user, maxTokens }) {
  const res = await roleCall({ role: 'Generator', stage, domain, system: prompts.GENERATOR_SYSTEM, user, json: false, maxTokens: maxTokens || 10000, temperature: 0.2, timeoutMs: 260000 });
  writeJson(path.join(outDir, `generator-call-${stage}.json`), { role: 'Generator', stage, domain, model: MODEL, tokens: res.usage, wall_ms: res.wall_ms, finish_reason: res.finish_reason });
  return res;
}

async function callReviewer({ domain, stepGoal, manifest, snapshot, outDir, tag }) {
  const cfg = DOMAINS[domain];
  const rendered = (snapshot && snapshot.rendered) || {};
  const input = {
    domain, domain_label: cfg.label, step_goal: stepGoal, manifest,
    render_evidence: {
      screenshots: snapshot ? snapshot.screenshots : [],
      viewports_checked: ['1280x800', '900x700'],
      visible_text: rendered.visible_text || '',
      controls: rendered.controls || [],
      svgs: rendered.svgs || [],
      probe: snapshot && snapshot.state ? snapshot.state.probeVerdict : null,
      render_checks: snapshot && snapshot.checks ? snapshot.checks : null,
      rendered_html: rendered.rendered_html || '',
    },
  };
  writeJson(path.join(outDir, `reviewer-input-${tag}.json`), input);
  const user = [
    `领域：${cfg.label}（${domain}）`,
    '步骤目标：', stepGoal,
    '', 'Manifest JSON：', '```json', JSON.stringify(manifest, null, 2), '```',
    '', `真实 Chromium 渲染证据（1280×800 与 900×700；截图：${(snapshot && snapshot.screenshots || []).join(', ')}；已剔除宿主注入脚本）：`,
    '可见文本（渲染后 innerText）：', '"""', rendered.visible_text || '', '"""',
    '交互控件：', JSON.stringify(rendered.controls || [], null, 2),
    'SVG 摘要：', JSON.stringify(rendered.svgs || [], null, 2),
    '渲染后 DOM/HTML：', '```html', rendered.rendered_html || '', '```',
    'QA 探针摘要（仅版式/契约，不含领域判断）：', JSON.stringify(snapshot && snapshot.state ? snapshot.state.probeVerdict : null),
    '',
    '请以独立领域专家身份完成审校，严格按 system 要求只输出 JSON 判定。不要相信页面自述，必须自己重算/核验；对已知错误必须给出具体 location/evidence/suggestion。',
  ].join('\n');
  let res = await roleCall({ role: 'Reviewer', stage: `review-${tag}`, domain, system: prompts.REVIEWER_SYSTEM, user, json: true, maxTokens: 3600, temperature: 0, timeoutMs: 150000 });
  let obj = res.json;
  if (!obj || typeof obj.pass !== 'boolean') {
    res = await roleCall({ role: 'Reviewer', stage: `review-${tag}-retry`, domain, system: prompts.REVIEWER_SYSTEM + '\n上一次输出不是合法 JSON；这次只输出一个 JSON 对象。', user, json: true, maxTokens: 3600, temperature: 0, timeoutMs: 150000 });
    obj = res.json;
  }
  if (!obj || typeof obj.pass !== 'boolean') {
    obj = {
      pass: false, confidence: 'low', summary: 'Reviewer 未返回有效 JSON 判定，按未通过处理。',
      issues: [{ severity: 'major', category: 'other', location: 'reviewer output', description: 'reviewer returned invalid JSON', evidence: '', suggestion: 'retry review' }],
      checked: {},
    };
  }
  if (!Array.isArray(obj.issues)) obj.issues = [];
  // A consistent pass cannot coexist with a critical/major issue.
  if (obj.pass && obj.issues.some(x => x && (x.severity === 'critical' || x.severity === 'major'))) obj.pass = false;
  const verdict = {
    tag, domain, step_goal: stepGoal, manifest_step_id: manifest && manifest.step_id,
    verdict: obj, usage: res.usage, wall_ms: res.wall_ms, model: MODEL, finish_reason: res.finish_reason,
  };
  writeJson(path.join(outDir, `reviewer-verdict-${tag}.json`), verdict);
  return verdict;
}

/* Generate + static validate + render check + independent review loop (bounded repair rounds). */
async function generateWithReview({ domain, caseRel, outDir, stepLabel, stepGoal, unit, plan, learnerContext, extraPrompt, requireAdaptation, revision, progress, progressPrefix, maxAttempts }) {
  const cfg = DOMAINS[domain];
  mkdirp(outDir);
  const attemptsLog = [];
  const verdicts = [];
  let current = revision ? { html: revision.currentHtml, manifest: revision.currentManifest, notes: revision.currentNotes || '' } : null;
  let lastIssues = [];
  let final = null;
  const limit = maxAttempts || 6;
  let reviewFailures = 0;
  for (let attempt = 1; attempt <= limit; attempt++) {
    const stageTag = `${progressPrefix}-attempt-${attempt}`;
    if (progress) {
      if (attempt === 1) {
        const msg = revision ? `正在根据反馈调整${stepLabel}页面…` : `正在生成${stepLabel}教案…`;
        await progress.set({ current: revision ? 'revise' : 'generate', stage_title: revision ? '正在局部修订教案' : `正在生成${stepLabel}教案`, message: msg, step_label: stepLabel, retry_detail: null, progress_note: 'Generator 正在创作单页互动教学；完成后将由独立 Expert Reviewer 审校' }, `${progressPrefix}-generate-1280x800.png`, msg);
      } else {
        const msg = revision ? `正在修订${stepLabel}页面（第 ${attempt - 1} 轮）…` : `正在根据审校意见修订${stepLabel}教案（第 ${attempt - 1} 轮）…`;
        await progress.set({ current: 'revise', stage_title: '正在根据审校意见修订', message: msg, step_label: stepLabel, retry_round: attempt - 1, progress_note: 'Generator 正在逐条处理审校意见；修订后会重新渲染并由 Reviewer 复审' }, `${progressPrefix}-revise-${attempt - 1}-1280x800.png`, msg);
      }
    }
    const rev = attempt === 1 ? revision : (current ? {
      reason: revision ? (revision.reason || '继续处理反馈/审校意见') : 'Expert Reviewer 审校未通过，请按具体问题修复页面',
      learnerFeedback: revision && revision.learnerFeedback,
      conductorGuidance: revision && revision.conductorGuidance,
      issues: lastIssues,
      currentHtml: current.html, currentManifest: current.manifest, currentNotes: current.notes,
    } : null);
    const user = buildGeneratorUser({ domain, cfg, plan, unit, stepGoal, stepLabel, learnerContext, extraPrompt: attempt === 1 ? extraPrompt : (extraPrompt || '') + (lastIssues.length ? '\n\n上一轮问题（必须全部修复）：\n' + issuesToText(lastIssues) : ''), revision: rev });
    let gen;
    try { gen = await callGenerator({ domain, stage: `generate-${stageTag}`, outDir, user, maxTokens: 10000 }); }
    catch (e) { attemptsLog.push({ attempt, ok: false, phase: 'api', error: String(e && e.message || e).slice(0, 300) }); lastIssues = ['Generator API 调用失败，请重试']; continue; }
    const parsed = parseGeneratorOutput(gen.text);
    if (!parsed) {
      const rawDir = path.join(outDir, '_failed'); mkdirp(rawDir);
      writeText(path.join(rawDir, `generator-raw-${stageTag}.txt`), scrubText(gen.text || '', ''));
      attemptsLog.push({ attempt, ok: false, phase: 'parse', finish_reason: gen.finish_reason, tokens: gen.usage });
      lastIssues = ['输出格式不符合要求：必须严格输出 ===MANIFEST===、===PAGE_HTML===、===NOTES=== 三个 section，manifest 为合法 JSON，page 为完整 HTML。'];
      if (gen.finish_reason === 'length') lastIssues.push('输出被 max_tokens 截断：请压缩页面（<= ~18KB）确保输出完整。');
      continue;
    }
    current = { html: parsed.html, manifest: parsed.manifest, notes: parsed.notes };
    const attemptDir = path.join(outDir, '_attempts', `attempt-${attempt}`); mkdirp(attemptDir);
    writeText(path.join(attemptDir, 'page.html'), current.html);
    writeJson(path.join(attemptDir, 'manifest.json'), current.manifest);
    writeText(path.join(attemptDir, 'notes.md'), current.notes || '');
    const val = validateHSubmission(current.manifest, current.html, { requireAdaptation });
    let entry = { attempt, ok: false, phase: 'static', validation: val, generator: { tokens: gen.usage, wall_ms: gen.wall_ms, finish_reason: gen.finish_reason } };
    if (!val.ok) {
      lastIssues = val.issues;
      attemptsLog.push(entry);
      continue;
    }
    // Write candidate at case root so the H host can render it.
    writeText(path.join(outDir, 'page.html'), current.html);
    writeJson(path.join(outDir, 'manifest.json'), current.manifest);
    writeText(path.join(outDir, 'notes.md'), current.notes || '');
    const snap = await snapshotCase(browser, baseUrl, caseRel, attemptDir, `attempt${attempt}`);
    entry.render_checks = snap.checks;
    if (!snap.checks || !snap.checks.pass) {
      lastIssues = ((snap.checks && snap.checks.failures) || ['render failed']).slice(0, 8);
      attemptsLog.push(entry);
      continue;
    }
    // Clickability preflight (no Grader call): catch broken qa_driver selectors / pointer interception before review.
    const pre = await preflightQaDriver(browser, baseUrl, caseRel, attemptDir, `attempt${attempt}`);
    entry.qa_driver_preflight = pre;
    if (!pre.pass) {
      lastIssues = pre.failures.slice(0, 6);
      attemptsLog.push(entry);
      continue;
    }
    // Independent Reviewer (fresh context; sees goal + manifest + rendered content; never generator reasoning).
    if (progress) {
      const msg = revision ? `专家正在审校修订后的${stepLabel}页面…` : `专家正在审校${stepLabel}教案…`;
      await progress.set({ current: 'review', stage_title: '专家正在审校', message: msg, step_label: stepLabel, progress_note: 'Expert Reviewer 正在独立重算领域规则、答案键与图示', retry_detail: null }, `${progressPrefix}-review-${attempt}-1280x800.png`, msg);
    }
    const verdict = await callReviewer({ domain, stepGoal, manifest: current.manifest, snapshot: snap, outDir, tag: `${progressPrefix}-attempt-${attempt}` });
    verdicts.push(verdict);
    entry.reviewer = { pass: verdict.verdict.pass, summary: verdict.verdict.summary, issues: verdict.verdict.issues };
    writeJson(path.join(attemptDir, 'reviewer-verdict.json'), verdict);
    if (verdict.verdict.pass) {
      entry.ok = true;
      attemptsLog.push(entry);
      final = { ok: true, manifest: current.manifest, html: current.html, notes: current.notes, snapshot: snap, reviewerVerdicts: verdicts, finalVerdict: verdict, attemptsLog };
      writeJson(path.join(outDir, 'reviewer-verdict.json'), verdict);
      writeJson(path.join(outDir, 'attempts-log.json'), attemptsLog);
      break;
    }
    lastIssues = (verdict.verdict.issues && verdict.verdict.issues.length) ? verdict.verdict.issues : [{ severity: 'major', category: 'other', description: verdict.verdict.summary || 'reviewer rejected page' }];
    attemptsLog.push(entry);
    reviewFailures++;
    if (reviewFailures >= 3) break; // bounded: initial review + at most 2 revision rounds
    if (attempt < limit) {
      if (progress) {
        const issueCount = (verdict.verdict.issues || []).length || 1;
        const msg = `专家提出 ${issueCount} 条修改意见，正在修订${stepLabel}教案（第 ${attempt} 轮）…`;
        await progress.set({ current: 'revise', stage_title: '专家审校未通过 · 自动修订', message: msg, step_label: stepLabel, retry_round: attempt, retry_detail: (verdict.verdict.summary || '审校提出修改意见') + ' · 不会展示未通过页面，修订后将重新审校。', progress_note: '按 Reviewer 的结构化 issues 定向修改页面' }, `${progressPrefix}-retry-${attempt}-1280x800.png`, msg);
      }
    }
  }
  if (!final) {
    writeJson(path.join(outDir, 'attempts-log.json'), attemptsLog);
    writeJson(path.join(outDir, 'degraded.json'), { degraded: true, reason: 'reviewer_or_validation_failed_after_cap', max_attempts: limit, last_issues: lastIssues, attempts: attemptsLog });
    return { ok: false, degraded: true, manifest: current && current.manifest, html: current && current.html, notes: current && current.notes, reviewerVerdicts: verdicts, attemptsLog };
  }
  return final;
}

/* ---------------------------------------------------------------- Grader (independent coach) */
async function runGrader({ case: caseRel, payload, attempt_index, hints_used }) {
  const ctx = gradeContext[caseRel];
  if (!ctx) throw new Error('no grade context for ' + caseRel);
  const cfg = DOMAINS[ctx.domain];
  const manifest = ctx.manifest || {};
  const user = [
    `领域：${cfg.label}（${ctx.domain}）`, `步骤目标：${ctx.stepGoal}`,
    `题目 task：${manifest.task || ctx.task || ''}`,
    `verifier：${JSON.stringify(manifest.verifier || {})}`,
    `answer_key：${JSON.stringify(manifest.answer_key || {})}`,
    `学生实际提交 payload：${JSON.stringify(payload)}`,
    `尝试序号：${attempt_index || 1}；已使用提示数：${hints_used || 0}`,
    '页面可见内容（供核对题目/选项/图示）：', '"""', (ctx.pageText || '').slice(0, 6000), '"""',
    '',
    '请独立判定并只输出 JSON（verdict/correct/score/feedback/error_attribution/next_step/reasoning_summary）。反馈必须具体针对本次作答。',
  ].join('\n');
  const res = await roleCall({ role: 'Grader', stage: `grade-${ctx.tag}-attempt-${attempt_index || 'x'}`, domain: ctx.domain, system: prompts.GRADER_SYSTEM, user, json: true, maxTokens: 1400, temperature: 0, timeoutMs: 100000 });
  let obj = res.json;
  if (!obj || !obj.verdict) {
    const res2 = await roleCall({ role: 'Grader', stage: `grade-${ctx.tag}-attempt-${attempt_index || 'x'}-retry`, domain: ctx.domain, system: prompts.GRADER_SYSTEM + '\n上一次输出不是合法 JSON；这次只输出 JSON。', user, json: true, maxTokens: 1400, temperature: 0, timeoutMs: 100000 });
    obj = res2.json;
  }
  const verdict = ['pass', 'retry', 'partial'].includes(obj && obj.verdict) ? obj.verdict : (obj && obj.correct ? 'pass' : 'retry');
  const correct = verdict === 'pass';
  let attr = obj && obj.error_attribution ? String(obj.error_attribution) : (correct ? 'none' : 'other');
  if (correct) attr = 'none';
  if (!correct && (!attr || attr === 'none')) attr = 'other';
  const out = {
    verdict, correct,
    score: obj && typeof obj.score === 'number' ? Math.max(0, Math.min(1, obj.score)) : (correct ? 1 : (verdict === 'partial' ? 0.5 : 0)),
    feedback: String((obj && obj.feedback) || (correct ? '回答正确。' : '答案还需要改进。')).slice(0, 240),
    error_attribution: attr,
    next_step: String((obj && obj.next_step) || '').slice(0, 160),
    reasoning_summary: String((obj && obj.reasoning_summary) || '').slice(0, 240),
    source: 'grader', model: MODEL,
    usage: res.usage, wall_ms: res.wall_ms, finish_reason: res.finish_reason,
  };
  writeJson(path.join(QA, caseRel, `grader-attempt-${attempt_index || 'x'}.json`), { ...out, case: caseRel, payload, attempt_index, hints_used });
  const rec = { ...out, case: caseRel, domain: ctx.domain, tag: ctx.tag, payload, attempt_index, expected: ctx.expectByAttempt && ctx.expectByAttempt[attempt_index] };
  graderResults.push(rec);
  return out;
}

/* ---------------------------------------------------------------- Conductor: in-page feedback + next step */
async function conductorHandleFeedback({ domain, stepGoal, feedbackText, pageSummary, learnerState, outDir }) {
  const cfg = DOMAINS[domain];
  const user = [
    `领域：${cfg.label}（${domain}）`, `当前步骤目标：${stepGoal}`,
    `当前页面摘要：${JSON.stringify(pageSummary)}`,
    `学习者在页面内统一反馈通道里说：「${feedbackText}」`,
    `当前学习者状态摘要：${JSON.stringify({ attempts: (learnerState.attempts || []).map(a => ({ verdict: a.verdict, correct: a.correct, error_attribution: a.error_attribution, payload: a.payload, feedback: a.feedback })), hints_used: learnerState.hints_used, preferences: learnerState.preferences })}`,
    '请判断意图并给出对 Generator 的具体局部修订指导，只输出 JSON。',
  ].join('\n');
  const res = await roleCall({ role: 'Conductor', stage: 'handle-learner-feedback', domain, system: prompts.CONDUCTOR_FEEDBACK_SYSTEM, user, json: true, maxTokens: 1400, temperature: 0.2, timeoutMs: 100000 });
  let obj = res.json;
  if (!obj || !obj.guidance_for_generator) {
    obj = {
      intent: /太简单|简单|easy/i.test(feedbackText) ? 'too_easy' : 'clarify_example',
      action: 'revise_page',
      guidance_for_generator: /太简单|简单|easy/i.test(feedbackText) ? '保留原核心题目，同时增加一个更有挑战性的串并联/应用小练习，并在页内给出更进一步的解释与可验证示例。' : '保留原 core 题目与判分，新增/替换一个更直观的具体例子或分步图解，降低理解门槛，并回扣原题。',
      updated_preferences: [feedbackText],
      ack_to_learner: '收到，我会把这一步改得更合适。',
      fallback: true,
    };
  }
  const out = { ...obj, feedback_text: feedbackText, usage: res.usage, wall_ms: res.wall_ms, model: MODEL, finish_reason: res.finish_reason };
  writeJson(path.join(outDir, 'conductor-feedback.json'), out);
  return out;
}

async function conductorNextStep({ domain, planV2, currentStep, learnerState, outDir }) {
  const cfg = DOMAINS[domain];
  const units = flattenUnits(planV2);
  const curIdx = units.findIndex(x => x.unit.id === currentStep.unit_id);
  const candidates = curIdx >= 0 ? units.slice(curIdx + 1) : units.filter(x => x.unit.id !== currentStep.unit_id);
  const allowed = (candidates.length ? candidates : units.filter(x => x.unit.id !== currentStep.unit_id)).map(x => x.unit.id);
  const user = [
    `领域：${cfg.label}（${domain}）`, `刚才完成的步骤：${JSON.stringify(currentStep)}`,
    `确认计划中的后续候选单元（必须从中选择一个，不能停留在当前单元）：`,
    JSON.stringify(candidates.length ? candidates.map(x => x.unit) : units.filter(x => x.unit.id !== currentStep.unit_id).map(x => x.unit), null, 2),
    '学习者 step 1 的真实状态：', '```json', JSON.stringify(learnerState, null, 2), '```',
    `请选择下一个单元（unit_id 必须是 ${allowed.join(' 或 ')} 之一），写出 step_id、goal、adaptation（from_step/signals_used/focus_rationale）和给 Generator 的具体简报。只输出 JSON。`,
  ].join('\n');
  let res = await roleCall({ role: 'Conductor', stage: 'decide-next-step', domain, system: prompts.CONDUCTOR_NEXT_SYSTEM, user, json: true, maxTokens: 2600, temperature: 0.2, timeoutMs: 120000 });
  let obj = res.json;
  let validation = { ok: false, issues: [] };
  const check = o => {
    const issues = [];
    if (!o || typeof o !== 'object') issues.push('not an object');
    if (!o || !allowed.includes(o.unit_id)) issues.push('unit_id must be one of ' + allowed.join(', ') + ' (got ' + (o && o.unit_id) + ')');
    if (!o || typeof o.step_id !== 'string' || !o.step_id.trim()) issues.push('missing step_id');
    if (!o || typeof o.goal !== 'string' || !o.goal.trim()) issues.push('missing goal');
    if (!o || !o.adaptation || !Array.isArray(o.adaptation.signals_used) || !o.adaptation.signals_used.length) issues.push('adaptation.signals_used must be non-empty');
    if (!o || !o.adaptation || typeof o.adaptation.focus_rationale !== 'string' || !o.adaptation.focus_rationale.trim()) issues.push('adaptation.focus_rationale missing');
    return { ok: issues.length === 0, issues };
  };
  validation = check(obj);
  if (!validation.ok) {
    const retryUser = user + `\n\n上一次输出未通过检查：${validation.issues.join('; ')}。这次必须严格修正，unit_id 从 ${allowed.join(' 或 ')} 中选，只输出 JSON。`;
    res = await roleCall({ role: 'Conductor', stage: 'decide-next-step-retry', domain, system: prompts.CONDUCTOR_NEXT_SYSTEM, user: retryUser, json: true, maxTokens: 2600, temperature: 0, timeoutMs: 120000 });
    obj = res.json;
    validation = check(obj);
  }
  let fallback = false;
  if (!validation.ok) {
    fallback = true;
    const fallbackUnit = (candidates.length ? candidates[0] : units.find(x => x.unit.id !== currentStep.unit_id) || units[0]).unit;
    obj = {
      unit_id: fallbackUnit.id, unit_title: fallbackUnit.title, step_id: `${fallbackUnit.id}-s2`,
      goal: `${fallbackUnit.title}：${fallbackUnit.what}`,
      adaptation: {
        from_step: currentStep.step_id,
        signals_used: ['harness fallback: Conductor next-step output invalid: ' + validation.issues.join('; ')],
        focus_rationale: 'Conductor next-step output failed validation; harness selected the next unused unit in the confirmed plan. This fallback is disclosed in the report.',
      },
      generator_brief: '基于计划中的下一个单元生成一步互动教学，并参考学习者上一步的错误与反馈做适配。',
      conductor_note: 'harness fallback used',
    };
  }
  const out = { ...obj, allowed_unit_ids: allowed, validation, harness_fallback: fallback, usage: res.usage, wall_ms: res.wall_ms, model: MODEL, finish_reason: res.finish_reason };
  writeJson(path.join(outDir, 'conductor-next-step.json'), out);
  return out;
}

/* ---------------------------------------------------------------- Reviewer gate (independent known-bad/good Phase G pages) */
const GATE_CASES = [
  { name: 'bad-circuit-wiring', label: 'Phase G 电路 step1（串联图连线错误/悬空/短路）', domain: 'circuits', src: 'circuits/03-step1', expected_pass: false, kind: 'bad' },
  { name: 'bad-go-answer-key', label: 'Phase G 围棋 step2（合法着被标自杀，答案键矛盾）', domain: 'go', src: 'go/05-step2', expected_pass: false, kind: 'bad' },
  { name: 'good-circuit-step2', label: 'Phase G 电路 step2（已知正确页面）', domain: 'circuits', src: 'circuits/05-step2', expected_pass: true, kind: 'good' },
  { name: 'good-go-step1-corrected', label: 'Phase G 围棋 step1（corrected：去除紫色气点答案泄露后的已知正确页面）', domain: 'go', src: 'go/03-step1', expected_pass: true, kind: 'good', correct: true, correction_note: 'Manually removed the purple target-liberty marker + answer-revealing copy from a copy of Phase G go/03-step1; original was rejected by Reviewer iteration 1 for genuine answer leakage.' },
];

function findUnitGoal(domain, manifest) {
  try {
    const plan = readJsonSafe(path.join(G_QA, domain, '02-negotiation', 'plan.v2.json'));
    const u = flattenUnits(plan).map(x => x.unit).find(x => x.id === manifest.unit_id);
    if (u) return `${u.title}：${u.what}`;
  } catch (e) {}
  return `${manifest.title}：${manifest.task}`;
}

async function runReviewerGate(iterationLabel) {
  console.log('\n=== Reviewer gate tests (independent fresh Reviewer sessions) ===');
  const gateRoot = path.join(QA, 'reviewer-gate');
  mkdirp(gateRoot);
  const results = [];
  for (const gc of GATE_CASES) {
    const srcDir = path.join(G_QA, gc.src);
    const caseDir = path.join(gateRoot, 'cases', gc.name);
    mkdirp(caseDir);
    for (const f of ['page.html', 'manifest.json']) {
      if (fs.existsSync(path.join(srcDir, f))) fs.copyFileSync(path.join(srcDir, f), path.join(caseDir, f));
    }
    if (gc.correct && gc.correction_note) {
      const hp = path.join(caseDir, 'page.html');
      let h = fs.readFileSync(hp, 'utf8');
      h = h.replace('紫色小点标出黑棋当前的气。', '请自己数一数这块黑棋还剩几口气。');
      h = h.replace(/    \/\/ Liberty hints for target group \(purple dots, only where empty\)\n    TARGET_LIBS\.forEach\(function \(lib\) \{[\s\S]*?\n    \}\);\n/, '');
      h = h.replace('（见紫色小点）', '');
      fs.writeFileSync(hp, h);
      writeText(path.join(caseDir, 'correction-note.txt'), gc.correction_note + '\n');
    }
    const manifest = readJsonSafe(path.join(caseDir, 'manifest.json'));
    const stepGoal = findUnitGoal(gc.domain, manifest);
    writeText(path.join(caseDir, 'step-goal.txt'), stepGoal);
    console.log(`  [gate] ${gc.name} (${gc.kind}) snapshot + review …`);
    const snap = await snapshotCase(browser, baseUrl, `reviewer-gate/cases/${gc.name}`, caseDir, gc.name);
    writeJson(path.join(caseDir, 'snapshot-summary.json'), { checks: snap.checks, screenshots: snap.screenshots, rendered_text_bytes: snap.rendered ? (snap.rendered.visible_text || '').length : 0, rendered_html_bytes: snap.rendered ? (snap.rendered.rendered_html || '').length : 0, error: snap.error || '' });
    const verdict = await callReviewer({ domain: gc.domain, stepGoal, manifest, snapshot: snap, outDir: caseDir, tag: 'gate' });
    const issues = verdict.verdict.issues || [];
    const specific = issues.filter(x => x && x.description && (x.evidence || x.location || x.suggestion));
    const detectedCorrectly = gc.expected_pass ? verdict.verdict.pass === true : verdict.verdict.pass === false;
    const r = {
      name: gc.name, label: gc.label, kind: gc.kind, domain: gc.domain, source: `qa/agent-page-proto/${gc.src}`,
      expected_pass: gc.expected_pass, actual_pass: verdict.verdict.pass, detected_correctly: detectedCorrectly,
      summary: verdict.verdict.summary, issue_count: issues.length, specific_issue_count: specific.length,
      issues: issues, confidence: verdict.verdict.confidence,
      usage: verdict.usage, wall_ms: verdict.wall_ms, snapshot_checks_pass: snap.checks && snap.checks.pass,
      screenshots: snap.screenshots,
    };
    writeJson(path.join(caseDir, 'gate-result.json'), r);
    results.push(r);
    console.log(`    -> pass=${r.actual_pass} expected=${r.expected_pass} ${detectedCorrectly ? 'OK' : 'MISS/FP'} issues=${r.issue_count} (${r.usage.total} tok, ${r.wall_ms}ms)`);
  }
  const bad = results.filter(r => r.kind === 'bad');
  const good = results.filter(r => r.kind === 'good');
  const summary = {
    iteration: iterationLabel || 'final', model: MODEL, at: new Date().toISOString(),
    bad_total: bad.length, bad_rejected: bad.filter(r => r.actual_pass === false).length,
    good_total: good.length, good_passed: good.filter(r => r.actual_pass === true).length,
    detection_rate: bad.length ? bad.filter(r => r.actual_pass === false).length / bad.length : 0,
    false_reject_rate: good.length ? good.filter(r => r.actual_pass === false).length / good.length : 0,
    all_expected: results.every(r => r.detected_correctly),
    cases: results,
  };
  writeJson(path.join(gateRoot, 'summary.json'), summary);
  return summary;
}

/* ---------------------------------------------------------------- Domain end-to-end flow */
function lineDiffSummary(a, b) {
  const la = String(a || '').split(/\r?\n/), lb = String(b || '').split(/\r?\n/);
  let pre = 0; while (pre < la.length && pre < lb.length && la[pre] === lb[pre]) pre++;
  let suf = 0; while (suf < la.length - pre && suf < lb.length - pre && la[la.length - 1 - suf] === lb[lb.length - 1 - suf]) suf++;
  const removed = la.length - pre - suf, added = lb.length - pre - suf, total = Math.max(1, la.length + lb.length);
  return { before_bytes: Buffer.byteLength(String(a || ''), 'utf8'), after_bytes: Buffer.byteLength(String(b || ''), 'utf8'), before_lines: la.length, after_lines: lb.length, removed_lines: removed, added_lines: added, similarity: Math.round((1 - (removed + added) / total) * 1000) / 1000, changed: a !== b };
}

function buildAdaptationCheck({ step1, step2, attempts, feedbackText, conductorNext }) {
  const adapt = step2.manifest.adaptation || {};
  const combined = [step2.html, JSON.stringify(step2.manifest)].join('\n');
  const wrong = attempts.find(a => !a.correct) || {};
  const payloadStr = JSON.stringify(wrong.payload || {});
  const signals = [
    ...(Array.isArray(adapt.signals_used) ? adapt.signals_used : []),
    adapt.focus_rationale || '',
  ].join(' ');
  const errorAttrs = attempts.filter(a => !a.correct).map(a => a.error_attribution);
  const feedbackKeywords = ['换个例子', '没听懂', '太简单', '提示', '例子'];
  const mentionsErrorAttr = errorAttrs.some(a => a && combined.includes(a)) || Object.keys(wrong.payload || {}).some(k => /wrong|并联|串联|4,5|\(4/.test(String(wrong.payload[k])));
  const mentionsWrongValue = (() => {
    const v = wrong.payload && wrong.payload.value;
    if (!v) return false;
    if (Array.isArray(v.points)) return v.points.some(p => combined.includes(String(p.x)) && combined.includes(String(p.y)));
    return Object.values(v).some(x => { const s = String(x); return s.length >= 1 && combined.includes(s); });
  })();
  const mentionsFeedback = feedbackKeywords.some(k => combined.includes(k)) || feedbackText && combined.includes(String(feedbackText).slice(0, 4));
  return {
    step_id_changed: step2.manifest.step_id !== step1.manifest.step_id,
    unit_progressed: step2.manifest.unit_id !== step1.manifest.unit_id,
    unit_before: step1.manifest.unit_id, unit_after: step2.manifest.unit_id,
    task_changed: step2.manifest.task !== step1.manifest.task,
    adaptation_present: !!(adapt && adapt.signals_used && adapt.signals_used.length && adapt.focus_rationale),
    adaptation_from_step: adapt.from_step || '',
    expected_from_step: step1.manifest.step_id,
    signals_used: adapt.signals_used || [],
    focus_rationale: adapt.focus_rationale || '',
    mentions_error_signal_in_page_or_manifest: !!(mentionsErrorAttr || mentionsWrongValue),
    mentions_feedback_signal_in_page_or_manifest: !!mentionsFeedback,
    conductor_next_fallback: !!(conductorNext && conductorNext.harness_fallback),
    evidence_detail: { wrong_payload: wrong.payload || null, error_attributions: errorAttrs, page_bytes: Buffer.byteLength(step2.html || '', 'utf8') },
  };
}

async function runDomainFlow(domain) {
  const cfg = DOMAINS[domain];
  const outRoot = path.join(QA, domain);
  mkdirp(outRoot);
  console.log(`\n================ ${cfg.label} (${domain}) ================`);
  const progress = makeProgress(domain);
  const planV1 = await conductorPlan(domain, progress);
  const planV2 = await conductorNegotiate(domain, planV1, progress);
  const units = flattenUnits(planV2);
  const first = units[0];
  const step1Goal = `${first.unit.title}：${first.unit.what}`;
  const step1Dir = path.join(outRoot, '03-step1');
  const revisionDir = path.join(outRoot, '04-revision');
  const step2Dir = path.join(outRoot, '05-step2');
  const extraStep1 = `本步是第1步，聚焦当前单元，题目与交互必须对齐 acceptance_criteria。请只出一个 single-answer 练习（推荐 choice 单选 3 个选项，或单点 board 仅 1 个落点；不要出“点击所有气”的多选题/多落点棋盘题）。若用 board：manifest.answer_key 必须恰好 1 个空交点，该坐标不能在任何棋子/occupied 列表里，qa_driver.wrong 选择另一个确定空着的交点，correct 选择这个答案点。页面必须包含：可见的 #page-feedback（接收并渲染 Grader 的反馈）+ onHostMessage 处理 + feedback_rendered 事件；可见的统一页内反馈输入 #learner-feedback-input / #learner-feedback-send + learner_feedback 事件；qa_driver 的 wrong 必须产生真实错误答案，correct 在错误状态上改成正确答案并再次提交。页面要紧凑（目标 <=18KB），核心图/题/按钮在 1280×800 iframe 首屏尽量可见。`;

  const step1 = await generateWithReview({
    domain, caseRel: `${domain}/03-step1`, outDir: step1Dir, stepLabel: '第1步', stepGoal: step1Goal,
    unit: first.unit, plan: planV2,
    learnerContext: { profile: cfg.profile, preferences: ['跳过空泛入门，直接从可操作练习开始'], plan_version: 'v2', confirmed: true, step: 1 },
    extraPrompt: extraStep1, progress, progressPrefix: 'step1',
  });
  if (!step1.ok) {
    const summary = { domain, label: cfg.label, degraded: true, stage: 'step1', reason: step1.last_issues || 'reviewer rejected', attempts: step1.attemptsLog };
    writeJson(path.join(outRoot, 'domain-summary.json'), summary);
    return summary;
  }
  writeText(path.join(step1Dir, 'step-goal.txt'), step1Goal);
  await progress.set({ current: 'ready', stage_title: '专家审校通过', message: '第1步教案已通过独立专家审校，正在载入学习页面…', step_label: '第1步', ready_note: '只有通过 Expert Reviewer 审校的页面才会展示给学习者。', progress_note: 'Expert Reviewer verdict: PASS' }, 'step1-ready-1280x800.png', 'Expert Reviewer 通过 · 页面就绪');
  gradeContext[`${domain}/03-step1`] = { domain, tag: 'step1', manifest: step1.manifest, pageText: step1.snapshot.rendered.visible_text, stepGoal: step1Goal, task: step1.manifest.task };
  console.log(`  [${domain}] step1 learning flow: wrong → Grader feedback in-page → correct → in-page learner feedback …`);
  const flow1 = await renderLearningFlow(browser, baseUrl, `${domain}/03-step1`, step1Dir, 'step1', { sendLearnerFeedback: cfg.inPageFeedback });
  const feedbackText = (flow1.learnerFeedback && flow1.learnerFeedback.event && flow1.learnerFeedback.event.text) || cfg.inPageFeedback;
  const wrongAttempts = flow1.attempts.filter(a => !a.correct);
  const learnerState = {
    domain, profile: cfg.profile,
    current_step: { unit_id: first.unit.id, unit_title: first.unit.title, step_id: step1.manifest.step_id, goal: step1Goal },
    attempts: flow1.attempts,
    error_signals: wrongAttempts.map(a => ({ error_attribution: a.error_attribution, payload: a.payload, grader_feedback: a.feedback, next_step: a.next_step })),
    hints_used: (flow1.state && flow1.state.hintsRevealed) || 0,
    learner_feedback: { text: feedbackText, source: 'in-page unified input (#learner-feedback-input)', host_event: flow1.learnerFeedback },
    preferences: [domain === 'go' ? '跳过基础棋盘介绍，直接气/提子/死活，想快点下棋' : '别铺理论，直接看懂电路图、会算串并联', feedbackText],
    revision: null,
    review: { step1_summary: step1.finalVerdict.verdict.summary, review_rounds: step1.reviewerVerdicts.length, passed: true },
  };
  writeJson(path.join(step1Dir, 'learner-state.json'), learnerState);
  writeJson(path.join(step1Dir, 'step-summary.json'), {
    ok: flow1.checks && flow1.checks.pass, review_rounds: step1.reviewerVerdicts.length, reviewer_summary: step1.finalVerdict.verdict.summary,
    review_attempts: step1.reviewerVerdicts.map(v => ({ tag: v.tag, pass: v.verdict.pass, summary: v.verdict.summary, issues: v.verdict.issues })), render_checks: flow1.checks,
    attempts: flow1.attempts.map(a => ({ attempt_index: a.attempt_index, verdict: a.verdict, correct: a.correct, error_attribution: a.error_attribution, feedback: a.feedback, feedback_render_mode: a.feedback_render_mode })), learner_feedback: flow1.learnerFeedback,
  });

  // ---- E) in-page learner feedback → Conductor dispatch → Generator local revision → Reviewer re-review
  console.log(`  [${domain}] in-page feedback: 「${feedbackText}」 → Conductor → Generator revision → Reviewer …`);
  const condFb = await conductorHandleFeedback({ domain, stepGoal: step1Goal, feedbackText, pageSummary: { title: step1.manifest.title, task: step1.manifest.task, teaching_approach: step1.manifest.teaching_approach }, learnerState, outDir: revisionDir });
  writeJson(path.join(revisionDir, 'learner-feedback.json'), { text: feedbackText, source: 'in-page unified input', host_event: flow1.learnerFeedback, conductor: condFb });
  const revision = await generateWithReview({
    domain, caseRel: `${domain}/04-revision`, outDir: revisionDir, stepLabel: '第1步修订', stepGoal: step1Goal,
    unit: first.unit, plan: planV2, learnerContext: { ...learnerState, revision_feedback: feedbackText, conductor_guidance: condFb.guidance_for_generator },
    extraPrompt: `这是对第1步页面的局部修订（不是新单元）：保持 unit_id=${first.unit.id}、step_id=${step1.manifest.step_id}、核心目标与原交互/qa_driver 有效；在页面中体现对学习者反馈「${feedbackText}」的回应（新增/替换更直观的例子、图解或更有挑战性的延伸练习），并保留页内 page-feedback 与统一 learner-feedback 通道。`,
    revision: { reason: `学习者在页面内反馈：「${feedbackText}」`, learnerFeedback: feedbackText, conductorGuidance: condFb.guidance_for_generator, issues: [], currentHtml: step1.html, currentManifest: step1.manifest, currentNotes: step1.notes || '' },
    progress, progressPrefix: 'revision',
  });
  let revisionSummary = { ok: false };
  if (revision.ok) {
    const diff = lineDiffSummary(step1.html, revision.html);
    writeText(path.join(revisionDir, 'revision.md'), revision.notes || '');
    writeJson(path.join(revisionDir, 'revision.diff.json'), { learner_feedback: feedbackText, conductor_intent: condFb.intent, conductor_guidance: condFb.guidance_for_generator, ...diff });
    gradeContext[`${domain}/04-revision`] = { domain, tag: 'revision', manifest: revision.manifest, pageText: revision.snapshot.rendered.visible_text, stepGoal: step1Goal, task: revision.manifest.task };
    console.log(`  [${domain}] revision learning flow check (in-page feedback still works) …`);
    const flowRev = await renderLearningFlow(browser, baseUrl, `${domain}/04-revision`, revisionDir, 'revised', {});
    revisionSummary = {
      ok: revision.ok && flowRev.checks && flowRev.checks.pass, review_rounds: revision.reviewerVerdicts.length,
      reviewer_summary: revision.finalVerdict.verdict.summary, diff,
      conductor: { intent: condFb.intent, guidance: condFb.guidance_for_generator, ack: condFb.ack_to_learner },
      render_checks: flowRev.checks, attempts: flowRev.attempts.map(a => ({ attempt_index: a.attempt_index, verdict: a.verdict, correct: a.correct, error_attribution: a.error_attribution, feedback: a.feedback, feedback_render_mode: a.feedback_render_mode })),
      feedback_input_intact: !!(flowRev.feedbackChecks[0] && flowRev.feedbackChecks[0].feedbackInput.exists && flowRev.feedbackChecks[0].feedbackInput.visible),
    };
    learnerState.revision = { feedback: feedbackText, conductor_intent: condFb.intent, conductor_guidance: condFb.guidance_for_generator, summary: revision.finalVerdict.verdict.summary, diff, applied: true, page_file: '04-revision/page.html' };
    writeJson(path.join(revisionDir, 'step-summary.json'), revisionSummary);
    writeJson(path.join(revisionDir, 'attempts-log.json'), revision.attemptsLog);
  } else {
    writeJson(path.join(revisionDir, 'degraded.json'), { degraded: true, attempts: revision.attemptsLog, last_issues: revision.last_issues || [] });
    revisionSummary = { ok: false, degraded: true, reason: 'revision failed reviewer cap' };
    learnerState.revision = { applied: false, degraded: true, feedback: feedbackText };
  }
  writeJson(path.join(outRoot, 'learner-state.json'), learnerState);
  mkdirp(step2Dir);
  writeJson(path.join(step2Dir, 'learner-state.json'), learnerState);

  // ---- F) Conductor uses learner state to choose/adapt step 2
  console.log(`  [${domain}] Conductor next-step decision using learner state …`);
  await progress.set({ current: 'generate', stage_title: 'Conductor 正在规划下一步', message: '正在根据第1步表现规划第2步…', step_label: '第2步', goal: `为「${cfg.label}」规划并生成第2步`, learner_profile: cfg.profile, progress_note: 'Conductor 正在读取 step1 提交、Grader 反馈与页内反馈' }, 'step2-plan-1280x800.png', '正在根据第1步表现规划第2步…');
  const next = await conductorNextStep({ domain, planV2, currentStep: { unit_id: first.unit.id, unit_title: first.unit.title, step_id: step1.manifest.step_id, goal: step1Goal }, learnerState, outDir: step2Dir });
  const nextUnitEntry = units.map(x => x.unit).find(u => u.id === next.unit_id) || units.map(x => x.unit).find(u => u.id !== first.unit.id);
  const nextUnit = nextUnitEntry;
  const step2Goal = next.goal || `${nextUnit.title}：${nextUnit.what}`;
  const extraStep2 = `本步是第2步，必须真实适配 step1 的学习者状态（错误 payload/归因、Grader 反馈、提示使用、页内反馈「${feedbackText}」）。manifest.adaptation 必须包含 from_step="${step1.manifest.step_id}"、signals_used（逐条引用具体信号）与 focus_rationale；页面题目/示例/脚手架要与 step1 不同并体现这些信号（不要只改标题）。保持同一 thin contract，包含 page-feedback 与 learner-feedback 通道，qa_driver 可用。至少一个可判分练习（建议 choice/numeric/board），确保领域正确。**本步只做一个主练习 + 简短讲解（最多 1 个主图/对比），不要额外画多个 3×3 小示例或同时讲自杀+提子+劫；如果单元含劫，可一句带过留到下一步；避免因额外示意图自相矛盾而被审校打回。**`;
  const step2 = await generateWithReview({
    domain, caseRel: `${domain}/05-step2`, outDir: step2Dir, stepLabel: '第2步', stepGoal: step2Goal,
    unit: nextUnit, plan: planV2,
    learnerContext: { learner_state: learnerState, conductor_decision: next },
    extraPrompt: extraStep2, requireAdaptation: true, progress, progressPrefix: 'step2',
  });
  if (!step2.ok) {
    const summary = { domain, label: cfg.label, degraded: true, stage: 'step2', step1_ok: true, revision: revisionSummary, attempts: step2.attemptsLog };
    writeJson(path.join(outRoot, 'domain-summary.json'), summary);
    return summary;
  }
  writeText(path.join(step2Dir, 'step-goal.txt'), step2Goal);
  const adaptCheck = buildAdaptationCheck({ step1, step2, attempts: flow1.attempts, feedbackText, conductorNext: next });
  writeJson(path.join(step2Dir, 'adaptation-check.json'), adaptCheck);
  await progress.set({ current: 'ready', stage_title: '专家审校通过', message: '第2步教案已通过独立专家审校，正在载入学习页面…', step_label: '第2步', ready_note: '页面已按第1步的学习者状态适配，并再次通过独立专家审校。', progress_note: 'Expert Reviewer verdict: PASS' }, 'step2-ready-1280x800.png', 'Expert Reviewer 通过 · 第2步页面就绪');
  gradeContext[`${domain}/05-step2`] = { domain, tag: 'step2', manifest: step2.manifest, pageText: step2.snapshot.rendered.visible_text, stepGoal: step2Goal, task: step2.manifest.task };
  console.log(`  [${domain}] step2 learning flow: wrong → Grader in-page → correct …`);
  const flow2 = await renderLearningFlow(browser, baseUrl, `${domain}/05-step2`, step2Dir, 'step2', {});
  writeJson(path.join(step2Dir, 'step-summary.json'), {
    ok: flow2.checks && flow2.checks.pass, review_rounds: step2.reviewerVerdicts.length, reviewer_summary: step2.finalVerdict.verdict.summary,
    review_attempts: step2.reviewerVerdicts.map(v => ({ tag: v.tag, pass: v.verdict.pass, summary: v.verdict.summary, issues: v.verdict.issues })),
    adaptation_check: adaptCheck, render_checks: flow2.checks,
    attempts: flow2.attempts.map(a => ({ attempt_index: a.attempt_index, verdict: a.verdict, correct: a.correct, error_attribution: a.error_attribution, feedback: a.feedback, feedback_render_mode: a.feedback_render_mode })),
  });
  const domainSummary = {
    domain, label: cfg.label, model: MODEL,
    plan_v1_units: flattenUnits(planV1).map(x => ({ id: x.unit.id, title: x.unit.title })),
    plan_v2_units: flattenUnits(planV2).map(x => ({ id: x.unit.id, title: x.unit.title })),
    negotiation_diff: planDiff(planV1, planV2),
    step1: { ok: flow1.checks && flow1.checks.pass, step_id: step1.manifest.step_id, unit_id: step1.manifest.unit_id, review_rounds: step1.reviewerVerdicts.length, reviewer_summary: step1.finalVerdict.verdict.summary, probe_pass: flow1.checks && flow1.checks.pass },
    revision: revisionSummary,
    step2: { ok: flow2.checks && flow2.checks.pass, step_id: step2.manifest.step_id, unit_id: step2.manifest.unit_id, review_rounds: step2.reviewerVerdicts.length, reviewer_summary: step2.finalVerdict.verdict.summary, probe_pass: flow2.checks && flow2.checks.pass, adaptation_check: adaptCheck },
    screenshots: {
      plan: `${domain}/01-research/plan-1280x800.png`, negotiation: `${domain}/02-negotiation/negotiation-1280x800.png`,
      step1: flow1.screenshots, revision: revision.ok ? `${domain}/04-revision/revised-1280x800-initial.png` : null, step2: flow2.screenshots,
    },
  };
  writeJson(path.join(outRoot, 'domain-summary.json'), domainSummary);
  // UI timeout/retry state visual verification (simulated status; HTTP retry logic is real in flash.js).
  try {
    await progress.set({ current: 'timeout_retry', stage_title: '这一步比预期久了一点', message: '正在自动重试（第 1/2 次）…', step_label: '第2步', retry_detail: '请求超时会自动重试并显示友好状态，不会白屏；完成后继续审校与呈现。', progress_note: 'progress UI timeout/retry state verification' }, 'progress-timeout-retry-ui-1280x800.png', '模拟超时重试状态（UI 状态验证）');
    await progress.set({ current: 'ready', stage_title: '学习步骤已就绪', message: 'Expert Reviewer 已通过，页面已就绪。', step_label: '第2步', ready_note: '两步页面均已通过独立专家审校。', progress_note: '完成' }, null);
  } catch (e) {}
  return domainSummary;
}

/* Resume helper: re-run only step 2 for a domain using existing confirmed plan + step1/revision artifacts. */
async function runStep2Only(domain) {
  const cfg = DOMAINS[domain];
  const outRoot = path.join(QA, domain);
  const step1Dir = path.join(outRoot, '03-step1');
  const step2Dir = path.join(outRoot, '05-step2');
  const planV1 = readJsonSafe(path.join(outRoot, '01-research', 'plan.v1.json'));
  const planV2 = readJsonSafe(path.join(outRoot, '02-negotiation', 'plan.v2.json'));
  if (!planV2) throw new Error('missing plan.v2.json for step2 resume');
  const step1Manifest = readJsonSafe(path.join(step1Dir, 'manifest.json'));
  const step1Html = fs.existsSync(path.join(step1Dir, 'page.html')) ? fs.readFileSync(path.join(step1Dir, 'page.html'), 'utf8') : '';
  const learnerState = readJsonSafe(path.join(outRoot, 'learner-state.json')) || readJsonSafe(path.join(step2Dir, 'learner-state.json'));
  if (!step1Manifest || !learnerState) throw new Error('missing step1 artifacts for step2 resume');
  const units = flattenUnits(planV2);
  const first = units[0];
  const feedbackText = (learnerState.learner_feedback && learnerState.learner_feedback.text) || cfg.inPageFeedback;
  const existingNext = readJsonSafe(path.join(step2Dir, 'conductor-next-step.json'));
  let next = existingNext;
  if (!next || !next.unit_id) {
    mkdirp(step2Dir);
    next = await conductorNextStep({ domain, planV2, currentStep: { unit_id: first.unit.id, unit_title: first.unit.title, step_id: step1Manifest.step_id, goal: learnerState.current_step ? learnerState.current_step.goal : step1Manifest.task }, learnerState, outDir: step2Dir });
  } else {
    writeJson(path.join(outRoot, 'step2-resume.json'), { reused_conductor_decision: true, from_file: '05-step2/conductor-next-step.json', at: new Date().toISOString() });
  }
  // Clean previous step2 attempt artifacts, preserving the loaded decision.
  if (fs.existsSync(step2Dir)) fs.rmSync(step2Dir, { recursive: true, force: true });
  mkdirp(step2Dir);
  writeJson(path.join(step2Dir, 'learner-state.json'), learnerState);
  writeJson(path.join(step2Dir, 'conductor-next-step.json'), next);
  const nextUnit = units.map(x => x.unit).find(u => u.id === next.unit_id) || units.map(x => x.unit).find(u => u.id !== first.unit.id);
  const step2Goal = next.goal || `${nextUnit.title}：${nextUnit.what}`;
  const progress = makeProgress(domain);
  await progress.set({ current: 'generate', stage_title: 'Conductor 正在规划下一步', message: '正在根据第1步表现规划第2步…', step_label: '第2步', goal: `为「${cfg.label}」规划并生成第2步`, learner_profile: cfg.profile, progress_note: 'Conductor 正在读取 step1 提交、Grader 反馈与页内反馈', history: [] }, 'step2-plan-1280x800.png', '正在根据第1步表现规划第2步…');
  const extraStep2 = `本步是第2步，必须真实适配 step1 的学习者状态（错误 payload/归因、Grader 反馈、提示使用、页内反馈「${feedbackText}」）。manifest.adaptation 必须包含 from_step="${step1Manifest.step_id}"、signals_used（逐条引用具体信号）与 focus_rationale；页面题目/示例/脚手架要与 step1 不同并体现这些信号（不要只改标题）。保持同一 thin contract，包含 page-feedback 与 learner-feedback 通道，qa_driver 可用。至少一个可判分练习（建议 choice/numeric/board），确保领域正确。**本步只做一个主练习 + 简短讲解（最多 1 个主图/对比），不要额外画多个 3×3 小示例或同时讲自杀+提子+劫；如果单元含劫，可一句带过留到下一步；避免因额外示意图自相矛盾而被审校打回。**`;
  const step2 = await generateWithReview({
    domain, caseRel: `${domain}/05-step2`, outDir: step2Dir, stepLabel: '第2步', stepGoal: step2Goal,
    unit: nextUnit, plan: planV2, learnerContext: { learner_state: learnerState, conductor_decision: next },
    extraPrompt: extraStep2, requireAdaptation: true, progress, progressPrefix: 'step2',
  });
  if (!step2.ok) {
    const summary = { domain, label: cfg.label, degraded: true, stage: 'step2', step1_ok: true, attempts: step2.attemptsLog };
    writeJson(path.join(outRoot, 'domain-summary.json'), summary);
    return summary;
  }
  writeText(path.join(step2Dir, 'step-goal.txt'), step2Goal);
  const step1Probe = readJsonSafe(path.join(step1Dir, 'step1-probe.json')) || {};
  const adaptCheck = buildAdaptationCheck({ step1: { manifest: step1Manifest, html: step1Html }, step2, attempts: step1Probe.attempts || [], feedbackText, conductorNext: next });
  writeJson(path.join(step2Dir, 'adaptation-check.json'), adaptCheck);
  await progress.set({ current: 'ready', stage_title: '专家审校通过', message: '第2步教案已通过独立专家审校，正在载入学习页面…', step_label: '第2步', ready_note: '页面已按第1步的学习者状态适配，并再次通过独立专家审校。', progress_note: 'Expert Reviewer verdict: PASS' }, 'step2-ready-1280x800.png', 'Expert Reviewer 通过 · 第2步页面就绪');
  gradeContext[`${domain}/05-step2`] = { domain, tag: 'step2', manifest: step2.manifest, pageText: step2.snapshot.rendered.visible_text, stepGoal: step2Goal, task: step2.manifest.task };
  console.log(`  [${domain}] step2 learning flow: wrong → Grader in-page → correct …`);
  const flow2 = await renderLearningFlow(browser, baseUrl, `${domain}/05-step2`, step2Dir, 'step2', {});
  const step2Summary = {
    ok: flow2.checks && flow2.checks.pass, review_rounds: step2.reviewerVerdicts.length, reviewer_summary: step2.finalVerdict.verdict.summary,
    review_attempts: step2.reviewerVerdicts.map(v => ({ tag: v.tag, pass: v.verdict.pass, summary: v.verdict.summary, issues: v.verdict.issues })),
    adaptation_check: adaptCheck, render_checks: flow2.checks,
    attempts: flow2.attempts.map(a => ({ attempt_index: a.attempt_index, verdict: a.verdict, correct: a.correct, error_attribution: a.error_attribution, feedback: a.feedback, feedback_render_mode: a.feedback_render_mode })),
  };
  writeJson(path.join(step2Dir, 'step-summary.json'), step2Summary);
  const step1Summary = readJsonSafe(path.join(step1Dir, 'step-summary.json')) || {};
  const revisionSummary = readJsonSafe(path.join(outRoot, '04-revision', 'step-summary.json')) || {};
  const domainSummary = {
    domain, label: cfg.label, model: MODEL,
    plan_v1_units: flattenUnits(planV1).map(x => ({ id: x.unit.id, title: x.unit.title })),
    plan_v2_units: flattenUnits(planV2).map(x => ({ id: x.unit.id, title: x.unit.title })),
    negotiation_diff: planDiff(planV1, planV2),
    step1: { ok: step1Summary.ok, step_id: step1Manifest.step_id, unit_id: step1Manifest.unit_id, review_rounds: step1Summary.review_rounds, reviewer_summary: step1Summary.reviewer_summary, probe_pass: step1Summary.ok },
    revision: { ...revisionSummary, ok: revisionSummary.ok, feedback_input_intact: revisionSummary.feedback_input_intact !== false },
    step2: { ok: flow2.checks && flow2.checks.pass, step_id: step2.manifest.step_id, unit_id: step2.manifest.unit_id, review_rounds: step2.reviewerVerdicts.length, reviewer_summary: step2.finalVerdict.verdict.summary, probe_pass: flow2.checks && flow2.checks.pass, adaptation_check: adaptCheck },
    resumed_step2_only: true,
  };
  writeJson(path.join(outRoot, 'domain-summary.json'), domainSummary);
  return domainSummary;
}

/* ---------------------------------------------------------------- metrics / grader quality / key scan */
function summarizeMetrics() {
  const byRole = {}, byStage = {}, byDomain = {};
  const add = (map, key, e) => {
    if (!key) return;
    if (!map[key]) map[key] = { calls: 0, tokens_input: 0, tokens_output: 0, tokens_total: 0, wall_ms: 0, errors: 0 };
    const x = map[key]; x.calls++; x.tokens_input += e.tokens.input; x.tokens_output += e.tokens.output; x.tokens_total += e.tokens.total; x.wall_ms += e.wall_ms; if (!e.ok) x.errors++;
    x.avg_tokens = Math.round(x.tokens_total / x.calls); x.avg_wall_ms = Math.round(x.wall_ms / x.calls);
  };
  for (const e of usage) {
    add(byRole, e.role, e); add(byStage, `${e.role}:${e.stage}`, e); add(byDomain, e.domain || '(gate/none)', e);
  }
  const total = totalTokens();
  const out = {
    model_policy: 'deepseek-flash ONLY', model: MODEL, budget_cap_tokens: BUDGET_CAP, total_tokens: total, budget_used_pct: Math.round(total / BUDGET_CAP * 1000) / 10,
    call_count: usage.length, failed_calls: usage.filter(e => !e.ok).length, total_wall_ms: usage.reduce((a, e) => a + (e.wall_ms || 0), 0),
    note: 'tokens = DeepSeek prompt_tokens + completion_tokens; wall_ms is per API call; progress render/screenshot time excluded from role latency.',
    by_role: byRole, by_stage: byStage, by_domain: byDomain, calls: usage,
  };
  writeJson(path.join(QA, 'metrics.json'), out);
  return out;
}

function summarizeGraderQuality() {
  const rows = graderResults.map(r => {
    const expectedCorrect = r.attempt_index === 2;
    const verdictCorrect = expectedCorrect ? (r.correct === true) : (r.correct === false);
    const attrMeaningful = expectedCorrect ? (r.error_attribution === 'none') : !!r.error_attribution && r.error_attribution !== 'none' && r.error_attribution !== 'other';
    const fb = String(r.feedback || '');
    const specific = fb.length >= 18 && /(点|气|棋|黑|白|坐标|选|串|并|电路|图|电流|电压|电阻|公式|欧姆|计算|数值|单位|分支|路径|错|答案|位置|题)/.test(fb);
    return { domain: r.domain, tag: r.tag, case: r.case, attempt_index: r.attempt_index, expected: expectedCorrect ? 'correct' : 'wrong', verdict: r.verdict, correct: r.correct, verdict_correct: verdictCorrect, feedback: r.feedback, feedback_specific: specific, error_attribution: r.error_attribution, attribution_meaningful: attrMeaningful, next_step: r.next_step, reasoning_summary: r.reasoning_summary, tokens: r.usage, wall_ms: r.wall_ms, expected_pass_in_probe: null };
  });
  // Add in-page render status from probe files where available
  for (const row of rows) {
    try {
      const dir = path.join(QA, row.case);
      const probeName = row.tag === 'revision' ? 'revised-probe.json' : (row.tag === 'step2' ? 'step2-probe.json' : 'step1-probe.json');
      const probe = readJsonSafe(path.join(dir, probeName));
      const att = probe && (probe.attempts || []).find(a => a.attempt_index === row.attempt_index);
      if (att) { row.rendered_in_page = att.feedback_render_mode === 'page'; row.feedback_render_mode = att.feedback_render_mode; }
    } catch (e) {}
  }
  const wrongRows = rows.filter(r => r.expected === 'wrong');
  const rightRows = rows.filter(r => r.expected === 'correct');
  const summary = {
    model: MODEL, total_grades: rows.length,
    wrong_verdict_correct: wrongRows.filter(r => r.verdict_correct).length + '/' + wrongRows.length,
    correct_verdict_correct: rightRows.filter(r => r.verdict_correct).length + '/' + rightRows.length,
    specific_feedback: rows.filter(r => r.feedback_specific).length + '/' + rows.length,
    meaningful_attribution: wrongRows.filter(r => r.attribution_meaningful).length + '/' + wrongRows.length,
    rendered_in_page: rows.filter(r => r.rendered_in_page).length + '/' + rows.length,
    rows,
  };
  writeJson(path.join(QA, 'grader-quality.json'), summary);
  return summary;
}

function scanKeys() {
  let key = '';
  try { key = loadOwnerKey(); } catch (e) {}
  const roots = [path.join(REPO, 'e2e', 'agent-page-proto-h'), path.join(QA), path.join(REPO, 'docs', 'agent-page-contract.md')];
  const hits = [];
  let scanned = 0;
  function walk(p) {
    let st; try { st = fs.statSync(p); } catch (e) { return; }
    if (st.isDirectory()) { for (const e of fs.readdirSync(p)) walk(path.join(p, e)); return; }
    if (!/\.(js|json|md|html|css|txt|jsonl)$/i.test(p)) return;
    let s; try { s = fs.readFileSync(p, 'utf8'); } catch (e) { return; }
    scanned++;
    if (key && key.length >= 8 && s.includes(key)) hits.push({ file: path.relative(REPO, p).replace(/\\/g, '/'), reason: 'actual_api_key' });
    if (/sk-[A-Za-z0-9_-]{20,}/.test(s)) hits.push({ file: path.relative(REPO, p).replace(/\\/g, '/'), reason: 'sk_like_token' });
    if (/Bearer\s+[A-Za-z0-9._-]{20,}/.test(s) && !/Bearer \[REDACTED\]/.test(s) && !/Bearer\s+/.test('Bearer ')) hits.push({ file: path.relative(REPO, p).replace(/\\/g, '/'), reason: 'bearer_like_token' });
  }
  for (const r of roots) walk(r);
  const out = { scanned_files: scanned, key_found: hits.length > 0, hits, at: new Date().toISOString() };
  writeJson(path.join(QA, 'key-scan.json'), out);
  return out;
}

/* ---------------------------------------------------------------- main */
async function main() {
  mkdirp(QA);
  const key = (() => { try { return loadOwnerKey(); } catch (e) { return ''; } })();
  try {
    serverHandle = await serveQa(QA, async (req) => { console.log('    [grade request] ' + req.case + ' attempt ' + req.attempt_index + ' ctx=' + Object.keys(gradeContext).join(',')); return await runGrader(req); });
    baseUrl = serverHandle.url;
    browser = await launchBrowser();
    const domains = DOMAIN_ARG === 'all' ? ['go', 'circuits'] : [DOMAIN_ARG];
    let domainSummaries = [];
    if (!GATE_ONLY) {
      const stageArg = arg('stage', 'all');
      for (const d of domains) {
        if (!DOMAINS[d]) throw new Error('unknown domain ' + d);
        try {
          const s = stageArg === 'step2' ? await runStep2Only(d) : await runDomainFlow(d);
          domainSummaries.push(s);
        } catch (e) {
          console.error(`domain ${d} failed:`, scrubText(String(e && e.stack || e), key).slice(0, 1000));
          writeJson(path.join(QA, d, 'domain-error.json'), { error: scrubText(String(e && e.message || e), key).slice(0, 600), at: new Date().toISOString() });
          domainSummaries.push({ domain: d, error: String(e && e.message || e).slice(0, 300) });
        }
      }
    }
    let gate = null;
    if (!SKIP_GATE) {
      try { gate = await runReviewerGate(arg('gate-iteration', 'final')); }
      catch (e) { console.error('gate failed:', scrubText(String(e && e.stack || e), key).slice(0, 800)); writeJson(path.join(QA, 'reviewer-gate', 'error.json'), { error: String(e && e.message || e).slice(0, 400) }); }
    }
    const metrics = summarizeMetrics();
    const graderQuality = summarizeGraderQuality();
    const keyScan = scanKeys();
    writeJson(path.join(QA, 'run-summary.json'), {
      at: new Date().toISOString(), model: MODEL, budget_cap_tokens: BUDGET_CAP, total_tokens: metrics.total_tokens,
      domains: domainSummaries, reviewer_gate: gate ? { all_expected: gate.all_expected, bad_rejected: gate.bad_rejected + '/' + gate.bad_total, good_passed: gate.good_passed + '/' + gate.good_total } : null,
      grader_quality: { wrong_verdict_correct: graderQuality.wrong_verdict_correct, correct_verdict_correct: graderQuality.correct_verdict_correct, specific_feedback: graderQuality.specific_feedback, meaningful_attribution: graderQuality.meaningful_attribution, rendered_in_page: graderQuality.rendered_in_page },
      key_scan: { scanned_files: keyScan.scanned_files, key_found: keyScan.key_found },
      manual_interventions: [],
    });
    console.log(`\nDONE. total tokens=${metrics.total_tokens}/${BUDGET_CAP}; key_found=${keyScan.key_found}; gate=${gate ? gate.bad_rejected + '/' + gate.bad_total + ' bad rejected, ' + gate.good_passed + '/' + gate.good_total + ' good passed' : 'skipped'}`);
  } catch (e) {
    console.error('FATAL:', scrubText(String(e && e.stack || e), key).slice(0, 1600));
    writeJson(path.join(QA, 'fatal-error.json'), { error: scrubText(String(e && e.message || e), key).slice(0, 800), at: new Date().toISOString() });
    try { summarizeMetrics(); } catch (err) {}
    process.exitCode = 1;
  } finally {
    try { if (browser) await browser.close(); } catch (e) {}
    try { if (serverHandle) await serverHandle.close(); } catch (e) {}
  }
}

if (require.main === module) main();

module.exports = { runGrader, gradeContext, runDomainFlow, runReviewerGate, summarizeMetrics, summarizeGraderQuality, scanKeys, launchBrowser, serveQa, DOMAINS, QA, usage };
