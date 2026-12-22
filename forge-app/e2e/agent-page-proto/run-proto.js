/* Phase G prototype harness: thin contract + style shell + agent-generated interactive pages.
   Stages per domain: research/plan -> incremental negotiation -> step1 page -> "didn't understand"
   revision -> step2 adaptation; plus real-browser render/interaction/sandbox/fallback probes.
   All Pi stages use deepseek/deepseek-flash only; API key stays in env at runtime.
   Usage:
     node e2e/agent-page-proto/run-proto.js --domain go --stage all
     node e2e/agent-page-proto/run-proto.js --domain circuits --stage all --reuse
     node e2e/agent-page-proto/run-proto.js --stage sandbox
*/
'use strict';
const fs = require('fs');
const path = require('path');
const { runPiStage, loadOwnerKey, scrubText, MODEL } = require('./pi-stage');
const { validateSubmission } = require('./validate-page');
const { createRenderer, renderCase, runSandboxProbe } = require('./render-probe');

const ROOT = __dirname;
const REPO = path.resolve(ROOT, '..', '..');
const QA = path.join(REPO, 'qa', 'agent-page-proto');
const CONTRACT_DIR = path.join(ROOT, 'contract');
const PAGE_CONTRACT = fs.readFileSync(path.join(CONTRACT_DIR, 'page-contract.md'), 'utf8');
const PLAN_CONTRACT = fs.readFileSync(path.join(CONTRACT_DIR, 'plan-contract.md'), 'utf8');
const VALIDATE_PAGE_JS = fs.readFileSync(path.join(ROOT, 'validate-page.js'), 'utf8');
const VALIDATE_SUBMISSION_JS = fs.readFileSync(path.join(CONTRACT_DIR, 'validate_submission.js'), 'utf8');
const BUDGET_CAP = 1000000;

const DOMAINS = {
  go: {
    key: 'go', dir: 'go', label: '围棋',
    profile: '完全新手，想能独立下完一盘并懂基本气/提子/死活概念',
    feedback: '太基础了，跳过棋盘介绍，直接从实战死活题/气与提子入手，我想快点能下棋',
    researchHints: '围棋：可用 https://en.wikipedia.org/api/rest_v1/page/summary/Go_(game) 、Sensei\'s Library (https://senseis.xmp.net/) 、British Go Association (https://www.britgo.org/) 等；重点抓取气、提子、打吃/逃子、基本死活、9路/19路规则。',
  },
  circuits: {
    key: 'circuits', dir: 'circuits', label: '电子电路',
    profile: '有初中物理基础，想会看懂电路图并分析串并联电路',
    feedback: '别铺太多理论，直接让我看懂电路图、会算串并联',
    researchHints: '电子电路：可用 https://en.wikipedia.org/api/rest_v1/page/summary/Series_and_parallel_circuits 、All About Circuits (https://www.allaboutcircuits.com/) 、OpenStax (https://openstax.org/) 等；重点抓取串并联识别、电流/电压/电阻规律、电路图符号。',
  },
};

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  if (i < 0) return dflt;
  const next = process.argv[i + 1];
  return (next === undefined || next.startsWith('--')) ? true : next;
}
const REUSE = !!arg('reuse', false);
const OUT_ROOT = path.resolve(arg('out', QA));

function mkdirp(p) { fs.mkdirSync(p, { recursive: true }); }
function readJsonSafe(p) { try { return JSON.parse(fs.readFileSync(p, 'utf8')); } catch (e) { return null; } }
function writeJson(p, obj) { mkdirp(path.dirname(p)); fs.writeFileSync(p, JSON.stringify(obj, null, 2)); }
function copyIfExists(src, dst) { if (fs.existsSync(src)) { mkdirp(path.dirname(dst)); fs.copyFileSync(src, dst); return true; } return false; }

function stableStringify(v) {
  if (Array.isArray(v)) return '[' + v.map(stableStringify).join(',') + ']';
  if (v && typeof v === 'object') return '{' + Object.keys(v).sort().map(k => JSON.stringify(k) + ':' + stableStringify(v[k])).join(',') + '}';
  return JSON.stringify(v);
}
function flattenUnits(plan) {
  const out = [];
  const stages = Array.isArray(plan && plan.stages) ? plan.stages : [];
  stages.forEach((s, si) => (Array.isArray(s && s.units) ? s.units : []).forEach((u, ui) => out.push({ stage_index: si, stage_id: s.id, unit_index: ui, unit: u })));
  return out;
}
function validatePlan(plan) {
  const issues = [];
  if (!plan || typeof plan !== 'object') return { ok: false, issues: ['not an object'] };
  if (plan.schema_version !== 'learn-plan-1') issues.push('schema_version must be learn-plan-1');
  for (const k of ['domain', 'domain_label', 'learner_profile', 'goal']) if (typeof plan[k] !== 'string' || !plan[k].trim()) issues.push('missing ' + k);
  if (!Array.isArray(plan.stages) || plan.stages.length === 0) issues.push('stages must be non-empty array');
  const units = flattenUnits(plan);
  if (units.length < 3) issues.push('plan needs at least 3 units (got ' + units.length + ')');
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
    kept_unit_ids: kept,
    modified_units: modified,
    removed_unit_ids: removed,
    added_units: added,
    reordered,
    order_before: orderA,
    order_after: orderB,
    first_unit_before: ua[0] ? { id: ua[0].unit.id, title: ua[0].unit.title } : null,
    first_unit_after: ub[0] ? { id: ub[0].unit.id, title: ub[0].unit.title } : null,
    unit_counts: { before: ua.length, after: ub.length },
  };
}

function planOutline(plan, maxWhat) {
  const m = maxWhat || 120;
  return {
    goal: plan && plan.goal,
    stages: (plan && plan.stages || []).map(st => ({
      id: st.id, title: st.title,
      units: (st.units || []).map(u => ({ id: u.id, title: u.title, what: String(u.what || '').slice(0, m) })),
    })),
    sources: (plan && plan.sources || []).map(x => ({ title: x.title, url: x.url })),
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

/* Track cumulative token budget from existing meta files + in-memory additions. */
function collectPiMetas(root) {
  const out = [];
  function walk(dir, depth) {
    if (depth > 5) return;
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch (e) { return; }
    for (const e of entries) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p, depth + 1);
      else if (e.name === 'meta.json') {
        const m = readJsonSafe(p);
        if (m && m.tokens && typeof m.tokens.total === 'number') out.push({ file: path.relative(root, p).replace(/\\/g, '/'), stage: m.stage, wall_ms: m.wall_ms, turns: m.turns, tokens: m.tokens, model: m.model, stop_reason: m.stop_reason });
      } else if (e.name === 'grade_usage.jsonl') {
        // handled separately
      }
    }
  }
  walk(root, 0);
  return out;
}
function collectGradeUsage(root) {
  const out = [];
  function walk(dir, depth) {
    if (depth > 5) return;
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch (e) { return; }
    for (const e of entries) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p, depth + 1);
      else if (e.name === 'grade_usage.jsonl') {
        const lines = fs.readFileSync(p, 'utf8').trim().split(/\r?\n/).filter(Boolean);
        for (const l of lines) { const j = JSON.parse(l); if (j.usage) out.push({ file: path.relative(root, p).replace(/\\/g, '/'), model: j.model, usage: j.usage }); }
      }
    }
  }
  walk(root, 0);
  return out;
}
function currentPiTokenTotal() {
  return collectPiMetas(OUT_ROOT).reduce((a, m) => a + (m.tokens.total || 0), 0);
}
function budgetLeft() { return BUDGET_CAP - currentPiTokenTotal(); }
async function callPi(opts) {
  const used = currentPiTokenTotal();
  if (used >= BUDGET_CAP - 5000) throw new Error(`token budget exhausted: used ${used} >= cap ${BUDGET_CAP}`);
  const remaining = BUDGET_CAP - used;
  const capped = { ...opts, maxTokens: Math.min(opts.maxTokens || 50000, Math.max(8000, remaining - 2000)) };
  const t0 = Date.now();
  const res = await callPiStageSafe(capped);
  if (res.tokens && res.tokens.total > 0) {
    console.log(`    [pi] ${opts.stage}: ${res.tokens.total} tok (in ${res.tokens.input}/out ${res.tokens.output}), ${res.turns} turns, ${Date.now() - t0}ms, stop=${res.stop_reason}`);
  }
  return res;
}
async function callPiStageSafe(opts) {
  // never allow any model other than deepseek/deepseek-flash
  const res = await runPiStage(opts);
  if (res.model !== 'deepseek/deepseek-flash') throw new Error('model policy violation: ' + res.model);
  return res;
}

function domainOut(cfg, sub) { return path.join(OUT_ROOT, cfg.dir, sub); }

// ---------------------------------------------------------------- stage: research + plan
async function stagePlan(cfg) {
  const outDir = domainOut(cfg, '01-research');
  const planPath = path.join(outDir, 'plan.v1.json');
  const researchPath = path.join(outDir, 'research.md');
  if (REUSE && fs.existsSync(planPath) && fs.existsSync(researchPath)) {
    console.log(`  [${cfg.dir}] reuse plan.v1.json`);
    return readJsonSafe(planPath);
  }
  mkdirp(outDir);
  const systemPrompt = PLAN_CONTRACT + `\n\nCURRENT STAGE: Research + learning plan. Network research is ENABLED. You MUST fetch at least 2 real sources via bash curl and cite them; never fabricate URLs. Domain hint: ${cfg.researchHints}\nEFFICIENCY: run at most 3 curl commands (each piped through \`head -c 2000\` to keep context small); do NOT explore/ls the directory or read SYSTEM.md; after research immediately write research.md then plan.json. Finish within ~6 turns. Output files: research.md and plan.json (do not print full JSON in chat).`;
  const prompt = [
    `领域：${cfg.label}（domain key: ${cfg.key}）`,
    `学习者画像：${cfg.profile}`,
    '',
    '任务：先做真实联网调研，再产出这份领域的学习计划。',
    '1) 最多用 3 条 bash 命令执行 curl（每条加 -m 20 并用 head -c 2000 截断输出），抓取 2–3 个可靠来源（按上面的 domain hint），把关键事实、定义、规则/公式和真实 URL 写入 research.md；不要编造没抓到的来源。',
    '2) 基于调研写出完整 plan.json（schema 见系统提示）。要求：',
    '   - research.network_used / fallback_to_model_knowledge 如实填写；如果 curl 全部失败，则 fallback=true 并在 research.md 顶部清楚标注“网络不可用，回退到模型知识”。',
    '   - 1–2 个阶段，共 4–7 个单元，从画像到目标循序渐进；每个单元都是一步可教、可练、可用一个自包含互动页面验证的内容。',
    '   - 第一单元直接切入对这位学习者最有用的实操（不要“认识棋盘/什么是电路”这类空泛介绍）。',
    '   - 每个单元包含 id/title/what/why/prerequisites/acceptance_criteria/teaching_approach/materials/estimated_minutes/sources；sources 用你实际抓取的 URL。',
    '   - 顶层 sources 汇总真实来源；每个单元至少 1 条来源（如确实无对应网页可标注通用来源，但需真实抓取过）。',
    '   - 效率（重要）：第 1 条 assistant 回复并行执行 2 条 curl（每条 head -c 2000）；第 2 条回复并行 write research.md 和 plan.json（一次性写完整，不要先读文件/ls）；第 3 条回复如需校验 JSON 则校验后立刻 DONE。最多 4 回合。',
    '输出 research.md 与 plan.json，然后简短 DONE。',
  ].join('\n');
  const res = await callPi({
    stage: `${cfg.dir}-plan`, network: true, outDir, outputs: ['research.md', 'plan.json'],
    files: { 'input.json': JSON.stringify({ domain: cfg.key, domain_label: cfg.label, learner_profile: cfg.profile }, null, 2) },
    systemPrompt, prompt, maxTokens: 30000, maxTurns: 4, timeoutMs: 150000,
  });
  let plan = readJsonSafe(path.join(outDir, 'plan.json'));
  let val = validatePlan(plan);
  if (!val.ok) {
    console.log(`  [${cfg.dir}] plan validation issues: ${val.issues.join('; ')} -> one repair`);
    const repairDir = path.join(outDir, 'repair-1');
    const files = {};
    for (const n of ['research.md', 'plan.json']) { const p = path.join(outDir, n); if (fs.existsSync(p)) files[n] = fs.readFileSync(p, 'utf8'); }
    files['input.json'] = JSON.stringify({ domain: cfg.key, learner_profile: cfg.profile }, null, 2);
    const missing = !files['plan.json'];
    await callPi({
      stage: `${cfg.dir}-plan-repair`, network: true, outDir: repairDir, outputs: ['research.md', 'plan.json'],
      files, systemPrompt,
      prompt: missing
        ? `上一次运行在写出文件前就结束了（${res.stop_reason}，没有 plan.json/research.md）。本次不要再长时间调研：最多用 2 条 bash curl（加 head -c 2000）确认 2 个可靠来源后，立刻 write research.md 与完整 plan.json（schema 见系统提示）。领域：${cfg.label}（${cfg.domain_label || cfg.label}），学习者画像：${cfg.profile}。来源线索：${cfg.researchHints} 若网络失败则设置 fallback_to_model_knowledge=true 并在 research.md 标注。写完后简短 DONE。`
        : `上一次输出的 plan.json 未通过结构检查，问题：\n- ${val.issues.join('\n- ')}\n请修正 plan.json（保留已抓取的真实来源与 research.md；如需要可再 curl 补充，但不要编造），确保 schema 完整，然后输出 plan.json 与 research.md，简短 DONE。`,
      maxTokens: 24000, maxTurns: 3, timeoutMs: 120000,
    });
    for (const n of ['research.md', 'plan.json']) copyIfExists(path.join(repairDir, n), path.join(outDir, n));
    plan = readJsonSafe(path.join(outDir, 'plan.json'));
    val = validatePlan(plan);
  }
  writeJson(path.join(outDir, 'stage-summary.json'), {
    stage: 'research+plan', ok: !!val.ok, plan_validation: val, research_bytes: fs.existsSync(researchPath) ? fs.statSync(researchPath).size : 0,
    units: flattenUnits(plan).map(x => ({ id: x.unit.id, title: x.unit.title })), sources_count: Array.isArray(plan && plan.sources) ? plan.sources.length : 0,
    pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms, stop_reason: res.stop_reason },
  });
  if (!val.ok) throw new Error(`plan invalid for ${cfg.dir}: ${val.issues.join('; ')}`);
  fs.copyFileSync(path.join(outDir, 'plan.json'), planPath);
  return plan;
}

// ---------------------------------------------------------------- stage: negotiation
async function stageNegotiate(cfg, planV1) {
  const outDir = domainOut(cfg, '02-negotiation');
  const v2Path = path.join(outDir, 'plan.v2.json');
  const diffPath = path.join(outDir, 'plan.diff.json');
  if (REUSE && fs.existsSync(v2Path) && fs.existsSync(diffPath) && fs.existsSync(path.join(outDir, 'negotiation.md'))) {
    console.log(`  [${cfg.dir}] reuse negotiation plan.v2.json`);
    return readJsonSafe(v2Path);
  }
  mkdirp(outDir);
  const systemPrompt = PLAN_CONTRACT + `\n\nCURRENT STAGE: Incremental plan negotiation. Offline (no network needed). Keep confirmed unit objects unchanged unless the feedback directly requires changing them. Output plan.json + negotiation.md + changes.json.`;
  const basePrompt = [
    `领域：${cfg.label}（domain key: ${cfg.key}）`,
    `学习者画像：${cfg.profile}`,
    '',
    '用户对当前学习计划给出以下反馈（自然语言）：',
    `「${cfg.feedback}」`,
    '',
    '原计划 plan.v1.json 已在工作目录，内容如下：',
    '```json',
    JSON.stringify(planV1, null, 2),
    '```',
    '',
    '请做增量修订（incremental revision），不要重写无关部分：',
    '- 保留已确认的单元：未涉及反馈的单元保持 id、顺序与字段完全不变（可直接复用原对象）。',
    '- 对反馈做实质响应：删除/跳过用户嫌太基础或被拒绝的内容，重排/新增用户明确要求的内容；新的第一单元必须直接体现反馈。',
    '- 保留原目标与领域准确性；保留 sources 与真实 URL。',
    '- 效率（重要）：第 1 条回复直接并行 write plan.json（完整修订版）、negotiation.md、changes.json（不要 read/ls/探索目录，完整原计划已在上面）；最多 1 次修正；2-3 回合内完成。',
    '- 输出：plan.json（完整修订版 learn-plan-1，含 negotiation_history: [{round:1, feedback:"...", confirmed:true, kept:[...], changed:[...]}]）；negotiation.md（中文自然语言回复：保留了什么/改了什么/为什么/新顺序）；changes.json（kept_unit_ids / modified_units / removed_unit_ids / added_units / reordered / summary）。',
    '完成后简短 DONE。',
  ].join('\n');
  let res = await callPi({
    stage: `${cfg.dir}-negotiate`, network: false, outDir, outputs: ['plan.json', 'negotiation.md', 'changes.json'],
    files: { 'plan.v1.json': JSON.stringify(planV1, null, 2), 'feedback.txt': cfg.feedback + '\n', 'input.json': JSON.stringify({ domain: cfg.key, feedback: cfg.feedback }, null, 2) },
    systemPrompt, prompt: basePrompt, maxTokens: 32000, maxTurns: 4, timeoutMs: 150000,
  });
  let planV2 = readJsonSafe(path.join(outDir, 'plan.json'));
  let diff = planDiff(planV1, planV2 || {});
  const changed = diff.added_units.length + diff.removed_unit_ids.length + diff.modified_units.length + (diff.reordered ? 1 : 0) + (stableStringify(diff.first_unit_before) !== stableStringify(diff.first_unit_after) ? 1 : 0);
  if (!changed) {
    console.log(`  [${cfg.dir}] plan unchanged after feedback -> strict retry`);
    const retryDir = path.join(outDir, 'retry-1');
    await callPi({
      stage: `${cfg.dir}-negotiate-retry`, network: false, outDir: retryDir, outputs: ['plan.json', 'negotiation.md', 'changes.json'],
      files: {
        'plan.v1.json': JSON.stringify(planV1, null, 2),
        'feedback.txt': cfg.feedback + '\n',
        'input.json': JSON.stringify({ domain: cfg.key, feedback: cfg.feedback }, null, 2),
      },
      systemPrompt,
      prompt: basePrompt + '\n\n注意：上一次修订没有产生任何实质变化。这次必须按反馈改：删除/跳过用户拒绝的单元，新增或提前用户要求的内容，并更新第一个单元。',
      maxTokens: 28000, maxTurns: 4, timeoutMs: 150000,
    });
    for (const n of ['plan.json', 'negotiation.md', 'changes.json']) copyIfExists(path.join(retryDir, n), path.join(outDir, n));
    planV2 = readJsonSafe(path.join(outDir, 'plan.json'));
    diff = planDiff(planV1, planV2 || {});
    res = { ...res, tokens: res.tokens };
  }
  fs.copyFileSync(path.join(outDir, 'plan.json'), v2Path);
  writeJson(diffPath, diff);
  fs.writeFileSync(path.join(outDir, 'plan.diff.md'), buildPlanDiffMd(diff));
  writeJson(path.join(outDir, 'confirmation.json'), {
    confirmed: true, confirmed_by: 'owner-simulation', confirmed_at: new Date().toISOString(),
    feedback: cfg.feedback, plan_file: 'plan.v2.json', note: 'Owner feedback round completed; harness treats revised plan as confirmed final plan for generation.',
  });
  const pv = validatePlan(planV2);
  writeJson(path.join(outDir, 'stage-summary.json'), {
    stage: 'negotiation', ok: pv.ok && (diff.added_units.length + diff.removed_unit_ids.length + diff.modified_units.length + (diff.reordered ? 1 : 0) > 0 || stableStringify(diff.first_unit_before) !== stableStringify(diff.first_unit_after)),
    plan_validation: pv, feedback: cfg.feedback, diff,
    pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms, stop_reason: res.stop_reason },
  });
  if (!pv.ok) throw new Error(`revised plan invalid for ${cfg.dir}: ${pv.issues.join('; ')}`);
  return planV2;
}

// ---------------------------------------------------------------- submission helpers
async function runRepairLoop({ cfg, outDir, stageTag, prefix, caseRel, renderer, manifest, html, notes, issues, renderInfo }) {
  const history = [];
  let repaired = false;
  for (let attempt = 1; attempt <= 2; attempt++) {
    const repairDir = path.join(outDir, `repair-${attempt}`);
    const files = {
      'page.html': html || '',
      'manifest.json': JSON.stringify(manifest || {}, null, 2),
      'notes.md': notes || '',
      'validate-page.js': VALIDATE_PAGE_JS,
      'validate_submission.js': VALIDATE_SUBMISSION_JS,
      'issues.json': JSON.stringify({ issues, render: renderInfo || null }, null, 2),
    };
    const systemPrompt = PAGE_CONTRACT + `\n\nCURRENT STAGE: Repair. The generated page/manifest failed static validation or real-browser render/interaction checks. Fix ONLY the listed issues; keep the teaching design, content and visual style; keep the thin contract. EFFICIENCY: do NOT run grep/ls/explore loops; directly edit page.html/manifest.json with the edit/write tool, run the validator once, output page.html/manifest.json/notes.md. Finish within 2-4 turns.`;
    const prompt = [
      `阶段：${stageTag}（${cfg.label}）`,
      '当前 page.html / manifest.json / notes.md 在工作目录。它们未通过检查，问题如下：',
      ...issues.map(x => '- ' + String(x).slice(0, 400)),
      renderInfo ? '\n渲染/交互观测（摘要）：\n```json\n' + JSON.stringify(renderInfo, null, 2).slice(0, 4000) + '\n```' : '',
      '',
      '请做针对性修复（不要整页重做，不要改变题目的教学目标或答案；如 qa_driver 选择器失效请改成实际存在的选择器；如布局溢出/字号/边距问题请调整 CSS；如为判分不一致请同步 answer_key 与 verifier.spec 并确保 page.html 提交的 payload 正确）。',
      '直接修改 page.html / manifest.json（不要用 bash 反复 grep/sed 探索；不要排查 issues.json 以外的宿主代码）。',
      '修好后运行 `node validate_submission.js manifest.json page.html` 确认 ok:true，然后输出 page.html、manifest.json、notes.md，简短 DONE。',
    ].join('\n');
    const res = await callPi({
      stage: `${stageTag}-repair-${attempt}`, network: false, outDir: repairDir, outputs: ['page.html', 'manifest.json', 'notes.md'],
      files, systemPrompt, prompt, maxTokens: 22000, maxTurns: 3, timeoutMs: 110000,
    });
    const np = path.join(repairDir, 'page.html'), nm = path.join(repairDir, 'manifest.json'), nn = path.join(repairDir, 'notes.md');
    if (!fs.existsSync(np) || !fs.existsSync(nm)) {
      history.push({ attempt, ok: false, error: 'repair did not write page.html/manifest.json', tokens: res.tokens });
      continue;
    }
    const newHtml = fs.readFileSync(np, 'utf8');
    const newManifest = readJsonSafe(nm);
    const newNotes = fs.existsSync(nn) ? fs.readFileSync(nn, 'utf8') : notes;
    const val = validateSubmission(newManifest, newHtml);
    if (!val.ok) {
      history.push({ attempt, ok: false, phase: 'static', issues: val.issues, tokens: res.tokens });
      issues = val.issues.slice();
      html = newHtml; manifest = newManifest; notes = newNotes;
      continue;
    }
    html = newHtml; manifest = newManifest; notes = newNotes;
    fs.writeFileSync(path.join(outDir, 'page.html'), html);
    writeJson(path.join(outDir, 'manifest.json'), manifest);
    fs.writeFileSync(path.join(outDir, 'notes.md'), notes || '');
    if (renderer && caseRel && prefix) {
      try { fs.rmSync(path.join(outDir, 'attempts.jsonl'), { force: true }); } catch (e) {}
      const render = await renderCase(renderer, { caseRel, outDir, prefix });
      if (!render.checks || !render.checks.pass) {
        const rinfo = summarizeRenderForRepair(render);
        history.push({ attempt, ok: false, phase: 'render', failures: render.checks ? render.checks.failures : ['render failed'], tokens: res.tokens });
        issues = (render.checks && render.checks.failures || ['render failed']);
        renderInfo = rinfo;
        continue;
      }
      history.push({ attempt, ok: true, tokens: res.tokens, renderChecks: render.checks });
      repaired = true;
      return { ok: true, manifest, html, notes, render, history, repaired: true };
    }
    history.push({ attempt, ok: true, tokens: res.tokens });
    repaired = true;
    return { ok: true, manifest, html, notes, history, repaired: true };
  }
  return { ok: false, manifest, html, notes, history, repaired, render: null };
}

function summarizeRenderForRepair(render) {
  const st = render.state || {};
  return {
    checks: render.checks,
    probe: st.renderChecks ? {
      doc: st.renderChecks.doc, text: st.renderChecks.text, edges: st.renderChecks.edges,
      contrast: st.renderChecks.contrast, interactive: st.renderChecks.interactive,
      styling: st.renderChecks.styling, external: st.renderChecks.external,
    } : null,
    interaction: render.interaction,
    attempts: (render.attempts || []).map(a => ({ correct: a.correct, error_attribution: a.error_attribution, message: a.message, detail: a.detail })),
    hint: render.hint, theme: render.theme, reset: render.reset,
    sandbox: render.sandbox ? { parentDom: render.sandbox.parentDom, fetch: render.sandbox.fetch, localStorage: render.sandbox.localStorage } : null,
    pageErrors: render.pageErrors || [],
    error: render.error || '',
    failureFiles: render.screenshots || [],
  };
}

/* Generate or revise/step2 page with validation + render + bounded repair. */
async function generatePageWithChecks({ cfg, outDir, stageTag, prefix, caseRel, renderer, systemExtra, files, prompt, maxTokens, maxTurns, timeoutMs, outputs }) {
  mkdirp(outDir);
  const outNames = outputs || ['page.html', 'manifest.json', 'notes.md'];
  const res = await callPi({
    stage: stageTag, network: false, outDir, outputs: outNames,
    files, systemPrompt: PAGE_CONTRACT + (systemExtra || ''), prompt, maxTokens: maxTokens || 34000, maxTurns: maxTurns || 4, timeoutMs: timeoutMs || 160000,
  });
  let html = fs.existsSync(path.join(outDir, 'page.html')) ? fs.readFileSync(path.join(outDir, 'page.html'), 'utf8') : '';
  let manifest = readJsonSafe(path.join(outDir, 'manifest.json'));
  let notes = fs.existsSync(path.join(outDir, 'notes.md')) ? fs.readFileSync(path.join(outDir, 'notes.md'), 'utf8') : '';
  let val = validateSubmission(manifest, html);
  let render = null, repairHistory = [];
  if (!val.ok) {
    console.log(`  [${cfg.dir}] ${stageTag} static issues (${val.issues.length}) -> repair`);
    const rep = await runRepairLoop({ cfg, outDir, stageTag, prefix, caseRel, renderer, manifest, html, notes, issues: val.issues, renderInfo: null });
    repairHistory = rep.history;
    if (!rep.ok) {
      writeJson(path.join(outDir, 'stage-summary.json'), { stage: stageTag, ok: false, validation: validateSubmission(rep.manifest, rep.html), repair_history: rep.history, pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms } });
      throw new Error(`${stageTag} failed static validation + repair for ${cfg.dir}`);
    }
    manifest = rep.manifest; html = rep.html; notes = rep.notes; render = rep.render || render;
    if (render) {
      // repair loop already rendered and passed
      val = validateSubmission(manifest, html);
      writeJson(path.join(outDir, 'stage-summary.json'), {
        stage: stageTag, ok: true, validation: val, render_checks: render.checks, repaired: true, repair_history: repairHistory,
        pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms, stop_reason: res.stop_reason },
      });
      return { manifest, html, notes, render, repairHistory, validation: val, piResult: res };
    }
  }
  try { fs.rmSync(path.join(outDir, 'attempts.jsonl'), { force: true }); } catch (e) {}
  render = await renderCase(renderer, { caseRel, outDir, prefix });
  if (!render.checks || !render.checks.pass) {
    console.log(`  [${cfg.dir}] ${stageTag} render issues (${(render.checks && render.checks.failures || []).slice(0, 4).join('; ')}) -> repair`);
    const rep = await runRepairLoop({ cfg, outDir, stageTag, prefix, caseRel, renderer, manifest, html, notes, issues: (render.checks && render.checks.failures) || ['render failed'], renderInfo: summarizeRenderForRepair(render) });
    repairHistory = rep.history;
    manifest = rep.manifest; html = rep.html; notes = rep.notes; render = rep.render || render;
    if (!rep.ok) {
      writeJson(path.join(outDir, 'stage-summary.json'), { stage: stageTag, ok: false, validation: validateSubmission(manifest, html), render_checks: render && render.checks, repair_history: rep.history, pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms } });
      throw new Error(`${stageTag} failed render checks + repair for ${cfg.dir}: ${(render && render.checks && render.checks.failures || []).join('; ')}`);
    }
  }
  val = validateSubmission(manifest, html);
  writeJson(path.join(outDir, 'stage-summary.json'), {
    stage: stageTag, ok: val.ok && !!(render && render.checks && render.checks.pass), validation: val,
    render_checks: render.checks, repaired: repairHistory.length > 0, repair_history: repairHistory,
    pi: { tokens: res.tokens, turns: res.turns, wall_ms: res.wall_ms, stop_reason: res.stop_reason },
  });
  return { manifest, html, notes, render, repairHistory, validation: val, piResult: res };
}

// ---------------------------------------------------------------- stage: step1
async function stageStep1(cfg, planFinal, renderer) {
  const outDir = domainOut(cfg, '03-step1');
  const caseRel = `${cfg.dir}/03-step1`;
  const manifestPath = path.join(outDir, 'manifest.json');
  const summaryPath = path.join(outDir, 'stage-summary.json');
  if (REUSE && fs.existsSync(manifestPath) && fs.existsSync(path.join(outDir, 'page.html')) && fs.existsSync(path.join(outDir, 'step1-probe.json'))) {
    const sm = readJsonSafe(summaryPath);
    if (sm && sm.ok) {
      console.log(`  [${cfg.dir}] reuse step1`);
      return { manifest: readJsonSafe(manifestPath), html: fs.readFileSync(path.join(outDir, 'page.html'), 'utf8'), render: readJsonSafe(path.join(outDir, 'step1-probe.json')) };
    }
  }
  const units = flattenUnits(planFinal);
  const first = units[0];
  const systemExtra = `\n\nCURRENT STAGE: Generate step 1 page + manifest. Domain: ${cfg.label}. Use the first unit of the confirmed plan. HARD: all visible/SVG text >=12px, no horizontal overflow, after wrong submit the page stays editable (can reselect + resubmit). EFFICIENCY: in your FIRST assistant reply, write page.html, manifest.json and notes.md in parallel (one complete write each, no ls/read/explore). Then run the validator once, make at most one concise fix if needed, and finish within 3-4 turns.`;
  const prompt = [
    `领域：${cfg.label}（domain: ${cfg.key}）`,
    `学习者画像：${cfg.profile}`,
    '确认计划概要（完整 plan.v2.json 也在工作目录，不需要读）：',
    '```json',
    JSON.stringify(planOutline(planFinal, 160), null, 2),
    '```',
    `本次第一个单元完整定义：\n\`\`\`json\n${JSON.stringify(first.unit, null, 2)}\n\`\`\``,
    '',
    `本次生成：step 1 —— 确认计划的第一个单元（unit_id: ${first.unit.id}，${first.unit.title}）。`,
    `step_id 请用 "${first.unit.id}-s1"。`,
    '',
    '设计要求：',
    '- 围绕这个单元设计一个自包含、可交互的教学页面（内联 HTML/CSS/SVG/JS），鼓励最适合该知识点的教学方式，不要套模板。',
    '- 页面必须真实可操作、视觉专业、与深色玻璃风格协调（使用 --sp-* tokens）；务必让核心教学图/交互在 1280×800 与 900×700 内不横向溢出、不贴边、正文 >=14px。',
    '- 题目/交互动作必须与本单元 acceptance_criteria 对齐，且答案/规则/图形/数值必须正确（可自己用 node -e 重算校验）。',
    '- 必须调用 window.sparky.ready() 与 window.sparky.submit({type,value})；manifest 里写好 verifier/answer_key/hints/sources/teaching_approach/qa_driver。',
    '- qa_driver 要能先做错一次（wrong），再在错误状态上改成正确答案（correct）并再次提交；确保选择/输入可替换（如再点另一个交点移动棋子/重填输入框）。',
    `- 来源可复用计划中该单元的 sources（真实 URL）。`,
    '- 效率：第一条回复直接并行写出完整 page.html、manifest.json、notes.md（不要先 ls/读文件），然后运行一次 validate，最多一次修复；3-4 回合内 DONE。',
    '- 写完后运行 `node validate_submission.js manifest.json page.html` 直到 ok:true。输出 page.html、manifest.json、notes.md，然后简短 DONE。',
  ].join('\n');
  const files = {
    'plan.v2.json': JSON.stringify(planFinal, null, 2),
    'input.json': JSON.stringify({ domain: cfg.key, learner_profile: cfg.profile, unit: first.unit, stage: 'step1' }, null, 2),
    'validate-page.js': VALIDATE_PAGE_JS,
    'validate_submission.js': VALIDATE_SUBMISSION_JS,
  };
  return generatePageWithChecks({ cfg, outDir, stageTag: `${cfg.dir}-step1`, prefix: 'step1', caseRel, renderer, systemExtra, files, prompt, maxTokens: 34000, maxTurns: 4, timeoutMs: 160000 });
}

// ---------------------------------------------------------------- stage: revision ("没听懂/换个例子")
function lineDiffSummary(a, b) {
  const la = a.split(/\r?\n/), lb = b.split(/\r?\n/);
  let pre = 0;
  while (pre < la.length && pre < lb.length && la[pre] === lb[pre]) pre++;
  let suf = 0;
  while (suf < la.length - pre && suf < lb.length - pre && la[la.length - 1 - suf] === lb[lb.length - 1 - suf]) suf++;
  const removed = la.length - pre - suf, added = lb.length - pre - suf;
  const total = Math.max(1, la.length + lb.length);
  return {
    before_bytes: Buffer.byteLength(a, 'utf8'), after_bytes: Buffer.byteLength(b, 'utf8'),
    before_lines: la.length, after_lines: lb.length,
    changed_region: { start_line: pre + 1, removed_lines: removed, added_lines: added },
    similarity: Math.round((1 - (removed + added) / total) * 1000) / 1000,
    changed: a !== b,
  };
}

async function stageRevise(cfg, planFinal, step1, renderer) {
  const outDir = domainOut(cfg, '04-revision');
  const caseRel = `${cfg.dir}/04-revision`;
  const summaryPath = path.join(outDir, 'stage-summary.json');
  if (REUSE && fs.existsSync(path.join(outDir, 'page.html')) && fs.existsSync(path.join(outDir, 'manifest.json')) && fs.existsSync(path.join(outDir, 'revised-probe.json'))) {
    const sm = readJsonSafe(summaryPath);
    if (sm && sm.ok) {
      console.log(`  [${cfg.dir}] reuse revision`);
      return { manifest: readJsonSafe(path.join(outDir, 'manifest.json')), html: fs.readFileSync(path.join(outDir, 'page.html'), 'utf8'), render: readJsonSafe(path.join(outDir, 'revised-probe.json')), summary: sm };
    }
  }
  mkdirp(outDir);
  // save before snapshots
  if (!fs.existsSync(path.join(outDir, 'before-page.html'))) {
    fs.writeFileSync(path.join(outDir, 'before-page.html'), step1.html);
    writeJson(path.join(outDir, 'before-manifest.json'), step1.manifest);
    if (step1.notes) fs.writeFileSync(path.join(outDir, 'before-notes.md'), step1.notes);
  }
  const beforeHtml = fs.readFileSync(path.join(outDir, 'before-page.html'), 'utf8');
  const beforeManifest = readJsonSafe(path.join(outDir, 'before-manifest.json'));
  // current page/manifest as input for Pi
  fs.writeFileSync(path.join(outDir, 'page.html'), beforeHtml);
  writeJson(path.join(outDir, 'manifest.json'), beforeManifest);
  fs.writeFileSync(path.join(outDir, 'notes.md'), fs.existsSync(path.join(outDir, 'before-notes.md')) ? fs.readFileSync(path.join(outDir, 'before-notes.md'), 'utf8') : (step1.notes || ''));
  const learnerFeedback = '我没听懂，换个例子。';
  const systemExtra = `\n\nCURRENT STAGE: Revision after learner says "我没听懂/换个例子". Make a MINIMAL targeted change to the existing page: keep the overall structure, theme, task and verifier working, but add/change the explanation and a fresh concrete example (or clearer visual) that addresses the confusion. Do not rewrite the whole page if a targeted edit suffices. HARD: all new SVG/visible text >=12px, keep #ids/qa_driver working, after wrong submit page stays editable. EFFICIENCY (save context): do NOT read the full page.html or manifest.json. Use bash once to inspect only the '<title>' and '</body>' region and key ids if needed, then insert a self-contained expandable '换个例子' panel (own inline CSS using --sp-* tokens + own JS; all text >=12px) right before '</body>' via a small node script or edit; do not change existing ids/qa_driver/verifier. Write revision.md. Validate once. 2-3 turns. Output updated page.html (manifest unchanged) + revision.md.`;
  const prompt = [
    `领域：${cfg.label}（domain: ${cfg.key}）`,
    `学习者画像：${cfg.profile}`,
    '',
    '刚生成的 step 1 页面（page.html / manifest.json / notes.md 在工作目录）学生已经做过一次（先错后对），现在给出反馈：',
    `「${learnerFeedback}」`,
    '',
    '请基于原页面做最小必要的定向修改，让学生换个具体例子/更直观的解释就能懂：',
    '- 不要 read page.html 全文（节省上下文）：用 bash 只查看 </body> 附近或少量片段，然后在 </body> 前追加一个独立的可展开“换个例子”面板（自带 CSS/JS，不依赖原页面内部变量；使用 --sp-* tokens；所有文字/SVG text >=12px；不要改原 id/qa_driver/verifier）。',
    '- 保留原页面整体布局、视觉风格、题目目标与判分逻辑；用最小改动，而不是整页重写。',
    '- 具体改进：增加/替换为学生更容易懂的新例子、分步提示或更清晰的图示/高亮（例如在原有示例旁加一个对比示例或“为什么”说明），不要只改颜色或标题。',
    '- 不要泄露答案；仍然要调用 window.sparky.ready/submit；qa_driver 选择器与行为继续有效（若改了 DOM 请同步更新 qa_driver）。',
    '- 硬性样式要求：所有可见文字（包括新增 SVG 里的 <text>、图例、标签）字号 >= 12px，不要新增 9px/10px/11px 文字；不要新增外部资源；不要改动原 #pt-x-y 选择器。',
    '- 写 revision.md：列出你改了哪些地方（中文，简短具体）。',
    '- 效率：第 1 回合用一条 bash 查看 </body> 位置（不要 read 全文）；第 2 回合插入独立换例面板并 write revision.md；第 3 回合 validate 后结束；最多 3 回合。',
    '- 运行 `node validate_submission.js manifest.json page.html` 确认 ok:true。输出 page.html、manifest.json、revision.md，简短 DONE。',
  ].join('\n');
  const files = {
    'page.html': beforeHtml,
    'manifest.json': JSON.stringify(beforeManifest, null, 2),
    'notes.md': step1.notes || '',
    'plan.v2.json': JSON.stringify(planFinal, null, 2),
    'input.json': JSON.stringify({ domain: cfg.key, feedback: learnerFeedback, stage: 'revision' }, null, 2),
    'validate-page.js': VALIDATE_PAGE_JS,
    'validate_submission.js': VALIDATE_SUBMISSION_JS,
  };
  const gen = await generatePageWithChecks({
    cfg, outDir, stageTag: `${cfg.dir}-revise`, prefix: 'revised', caseRel, renderer, systemExtra,
    files, prompt, maxTokens: 21000, maxTurns: 4, timeoutMs: 150000,
    outputs: ['page.html', 'manifest.json', 'revision.md'],
  });
  const afterHtml = fs.readFileSync(path.join(outDir, 'page.html'), 'utf8');
  const diffSummary = lineDiffSummary(beforeHtml, afterHtml);
  writeJson(path.join(outDir, 'revision.diff.json'), { learner_feedback: learnerFeedback, ...diffSummary });
  if (!diffSummary.changed) console.log(`  [${cfg.dir}] WARNING: revision page unchanged`);
  // adapt stage summary (generatePageWithChecks wrote one) -> add diff info
  const sm = readJsonSafe(summaryPath) || {};
  sm.revision_diff = diffSummary;
  sm.learner_feedback = learnerFeedback;
  const notesPath = path.join(outDir, 'revision.md');
  sm.revision_notes = fs.existsSync(notesPath) ? fs.readFileSync(notesPath, 'utf8').slice(0, 1200) : '';
  writeJson(summaryPath, sm);
  return { manifest: gen.manifest, html: afterHtml, notes: gen.notes, render: gen.render, summary: sm, before: { manifest: beforeManifest, html: beforeHtml } };
}

// ---------------------------------------------------------------- learner state + step2
function buildLearnerState(cfg, step1, revision) {
  const attempts1 = ((step1.render && step1.render.attempts) || []).map(a => ({
    attempt_index: a.attempt_index, correct: a.correct, error_attribution: a.error_attribution,
    payload: a.payload, hints_used: a.hints_used, message: a.message, detail: a.detail,
  }));
  const wrong = attempts1.find(a => !a.correct);
  const weakPoints = [];
  if (wrong) {
    weakPoints.push(`first_attempt_wrong:${wrong.error_attribution}`);
    if (wrong.detail && wrong.detail.missing && wrong.detail.missing.length) weakPoints.push('missed_target_points:' + JSON.stringify(wrong.detail.missing));
    if (wrong.detail && wrong.detail.wrong_side && wrong.detail.wrong_side.length) weakPoints.push('confused_stone_side_or_choice');
    if (wrong.detail && wrong.detail.got !== undefined) weakPoints.push(`computed_${wrong.detail.got}_expected_${wrong.detail.expected}`);
  }
  const hintsUsed = (step1.render && step1.render.state && step1.render.state.hintsRevealed) || (attempts1[0] && attempts1[0].hints_used) || 0;
  const revDiff = (revision.summary && revision.summary.revision_diff) || (revision.render && {});
  return {
    schema_version: 'learner-state-1',
    domain: cfg.key, domain_label: cfg.label, generated_at: new Date().toISOString(),
    profile: cfg.profile,
    step1: {
      unit_id: step1.manifest.unit_id, step_id: step1.manifest.step_id, title: step1.manifest.title, task: step1.manifest.task,
      verifier: step1.manifest.verifier.type, teaching_approach: step1.manifest.teaching_approach,
      attempts: attempts1, hints_used: hintsUsed, weak_points: weakPoints,
      learner_feedback: '我没听懂，换个例子。',
      revision: revision.summary ? {
        changed_lines: (revDiff.changed_region ? revDiff.changed_region.removed_lines + revDiff.changed_region.added_lines : null),
        similarity: revDiff.similarity, notes: (revision.summary.revision_notes || '').slice(0, 500),
      } : null,
    },
    signals_for_next_step: [
      'step1 首次作答错误（见 weak_points 与 error_attribution）',
      `step1 使用了 ${hintsUsed} 条提示后才答对`,
      '学生反馈“我没听懂，换个例子”并查看过修订后的换例解释',
      '下一步应体现自适应：针对薄弱点调整脚手架/提示或难度，并在新情境中复现同一核心概念',
    ],
  };
}

async function stageStep2(cfg, planFinal, step1, revision, renderer) {
  const outDir = domainOut(cfg, '05-step2');
  const caseRel = `${cfg.dir}/05-step2`;
  mkdirp(outDir);
  const learnerState = buildLearnerState(cfg, step1, revision);
  writeJson(path.join(outDir, 'learner-state.json'), learnerState);
  const summaryPath = path.join(outDir, 'stage-summary.json');
  if (REUSE && fs.existsSync(path.join(outDir, 'page.html')) && fs.existsSync(path.join(outDir, 'manifest.json')) && fs.existsSync(path.join(outDir, 'step2-probe.json'))) {
    const sm = readJsonSafe(summaryPath);
    if (sm && sm.ok) {
      console.log(`  [${cfg.dir}] reuse step2`);
      return { manifest: readJsonSafe(path.join(outDir, 'manifest.json')), html: fs.readFileSync(path.join(outDir, 'page.html'), 'utf8'), render: readJsonSafe(path.join(outDir, 'step2-probe.json')), summary: sm, learnerState };
    }
  }
  const units = flattenUnits(planFinal);
  const idx = units.findIndex(x => x.unit.id === step1.manifest.unit_id);
  const next = idx >= 0 && units[idx + 1] ? units[idx + 1] : null;
  const nextSpec = next
    ? `确认计划中的下一个单元（unit_id: ${next.unit.id}，${next.unit.title}）；step_id 用 "${next.unit.id}-s1"（或 "${next.unit.id}-s2" 如需第二步）。`
    : `确认计划中已无更多单元：请在同一单元 ${step1.manifest.unit_id} 内生成难度更高的第 2 步，step_id 用 "${step1.manifest.unit_id}-s2"。`;
  const systemExtra = `\n\nCURRENT STAGE: Step 2 adaptation. Use the learner state from step 1 (attempts, wrong error attribution, hints usage, "没听懂/换个例子" feedback) to adapt step 2's difficulty/focus/hints; follow the confirmed plan. Add manifest.adaptation = { from_step, signals_used:[...], focus_rationale } and explain adaptation in notes.md. HARD: all visible/SVG text >=12px, no horizontal overflow, after wrong submit the page stays editable (can reselect + resubmit). EFFICIENCY: in your FIRST assistant reply write page.html, manifest.json and notes.md in parallel (complete new page; do NOT read prev files or explore); then validate once and finish within 3-4 turns.`;
  const prompt = [
    `领域：${cfg.label}（domain: ${cfg.key}）`,
    `学习者画像：${cfg.profile}`,
    '',
    '确认计划概要：',
    '```json',
    JSON.stringify(planOutline(planFinal, 140), null, 2),
    '```',
    next ? `下一单元完整定义：\n\`\`\`json\n${JSON.stringify(next.unit, null, 2)}\n\`\`\`` : `本单元完整定义：\n\`\`\`json\n${JSON.stringify(units.find(x => x.unit.id === step1.manifest.unit_id).unit, null, 2)}\n\`\`\``,
    '',
    'Step 1 manifest 摘要：',
    '```json',
    JSON.stringify({ unit_id: step1.manifest.unit_id, step_id: step1.manifest.step_id, title: step1.manifest.title, task: step1.manifest.task, verifier_type: step1.manifest.verifier && step1.manifest.verifier.type, teaching_approach: step1.manifest.teaching_approach, hints: step1.manifest.hints }, null, 2),
    '```',
    '学习者状态（精简；完整文件 learner-state.json 在工作目录，无需读取）：',
    '```json',
    JSON.stringify({ step1: { attempts: learnerState.step1.attempts.map(a => ({ attempt_index: a.attempt_index, correct: a.correct, error_attribution: a.error_attribution, hints_used: a.hints_used, detail: a.detail ? { missing: a.detail.missing, extra: a.detail.extra, wrong_side: a.detail.wrong_side, got: a.detail.got, expected: a.detail.expected } : null })), hints_used: learnerState.step1.hints_used, weak_points: learnerState.step1.weak_points, learner_feedback: learnerState.step1.learner_feedback, revision: learnerState.step1.revision }, signals_for_next_step: learnerState.signals_for_next_step }, null, 2),
    '```',
    '',
    `本次生成：step 2 —— ${nextSpec}`,
    '',
    '自适应要求：',
    '- 必须根据 learner state 做可观察的调整：例如针对首次错因（weak_points / error_attribution）选择更合适的脚手架或更难的变式，在新情境中再练核心概念；提示语/hints 也体现针对性。',
    '- 不能只是 step 1 的相同题目换皮；题目类型/情境/难度或焦点应随计划推进，并与本步骤单元的教学目标一致。',
    '- 保持与 step 1 相同的视觉体系与薄契约（--sp-* tokens、window.sparky.ready/submit、qa_driver、manifest verifier/answer_key 等）。',
    '- 在 manifest.adaptation 写入 from_step、signals_used、focus_rationale；在 notes.md 说明你如何根据学习者状态做了调整。',
    '- 正确性自检（规则/数值/图形）；写完后运行 `node validate_submission.js manifest.json page.html` 直到 ok:true；期望 qa_driver 可先错后对。',
    '- 效率：第一条回复直接并行写出完整 page.html、manifest.json、notes.md（不要读 prev-page.html、不要 ls/探索目录），然后运行一次 validate，最多一次修复；3-4 回合内完成。',
    '输出 page.html、manifest.json、notes.md，简短 DONE。',
  ].join('\n');
  const files = {
    'plan.v2.json': JSON.stringify(planFinal, null, 2),
    'learner-state.json': JSON.stringify(learnerState, null, 2),
    'prev-manifest.json': JSON.stringify({ unit_id: step1.manifest.unit_id, step_id: step1.manifest.step_id, title: step1.manifest.title, task: step1.manifest.task, teaching_approach: step1.manifest.teaching_approach, hints: step1.manifest.hints }, null, 2),
    'input.json': JSON.stringify({ domain: cfg.key, learner_state: learnerState, next_unit: next ? next.unit : null, stage: 'step2' }, null, 2),
    'validate-page.js': VALIDATE_PAGE_JS,
    'validate_submission.js': VALIDATE_SUBMISSION_JS,
  };
  const gen = await generatePageWithChecks({
    cfg, outDir, stageTag: `${cfg.dir}-step2`, prefix: 'step2', caseRel, renderer, systemExtra,
    files, prompt, maxTokens: 26000, maxTurns: 4, timeoutMs: 160000,
  });
  const m2 = gen.manifest;
  const notes = gen.notes || '';
  const evidenceText = [notes, m2.teaching_approach || '', m2.adaptation ? JSON.stringify(m2.adaptation) : ''].join('\n');
  const weakSignals = learnerState.step1.weak_points.concat([learnerState.step1.attempts.find(a => !a.correct) ? learnerState.step1.attempts.find(a => !a.correct).error_attribution : '']);
  const signalHits = weakSignals.filter(s => s && (evidenceText.includes(s) || String(s).includes('wrong') && /错|错因|wrong/i.test(evidenceText)));
  const adaptationChecks = {
    step_id_changed: m2.step_id !== step1.manifest.step_id,
    task_changed: m2.task !== step1.manifest.task,
    unit_progressed: next ? m2.unit_id === next.unit.id : m2.unit_id === step1.manifest.unit_id,
    verifier: { step1: step1.manifest.verifier.type, step2: m2.verifier.type },
    manifest_adaptation_present: !!(m2.adaptation && typeof m2.adaptation === 'object'),
    learner_signal_mentioned: /错|提示|反馈|没听懂|weak|wrong|error|attempt|adapt|针对/i.test(evidenceText) || signalHits.length > 0,
    signal_hits: signalHits,
    page_bytes: { step1: Buffer.byteLength(step1.html, 'utf8'), step2: Buffer.byteLength(gen.html, 'utf8') },
    hints: { step1: step1.manifest.hints || [], step2: m2.hints || [] },
  };
  adaptationChecks.pass = adaptationChecks.step_id_changed && adaptationChecks.task_changed && adaptationChecks.unit_progressed && adaptationChecks.learner_signal_mentioned;
  const summary = readJsonSafe(summaryPath) || {};
  summary.adaptation = adaptationChecks;
  writeJson(summaryPath, summary);
  writeJson(path.join(outDir, 'adaptation.json'), adaptationChecks);
  return { manifest: m2, html: gen.html, render: gen.render, summary, learnerState };
}

// ---------------------------------------------------------------- sandbox + fallback tests
async function stageSandbox(renderer, domainKeys) {
  const outDir = path.join(OUT_ROOT, 'sandbox-probe');
  mkdirp(outDir);
  const sandbox = await runSandboxProbe(renderer, outDir);

  // broken case: invalid manifest + external script page -> host must safe-fallback
  const brokenDir = path.join(outDir, 'broken-case');
  mkdirp(brokenDir);
  fs.writeFileSync(path.join(brokenDir, 'page.html'), `<!doctype html><html><head><script src="https://example.com/evil.js"></script></head><body><h1>broken</h1></body></html>`);
  writeJson(path.join(brokenDir, 'manifest.json'), { schema_version: 'wrong-version', domain: 'broken', title: '坏页面降级测试', task: '这个页面故意引用外部脚本且缺少 sparky 协议，应该触发安全降级。', hints: ['这是降级测试提示'] });
  const brokenRes = await renderCase(renderer, { caseRel: 'sandbox-probe/broken-case', outDir, prefix: 'broken-validation', expectFallback: true, drive: false });

  // forced fallback on the first available valid step1 case
  let forcedRes = null;
  const validCase = domainKeys.map(k => `${DOMAINS[k].dir}/03-step1`).find(rel => fs.existsSync(path.join(OUT_ROOT, rel, 'page.html')));
  if (validCase) {
    const foDir = path.join(outDir, 'forced-fallback');
    forcedRes = await renderCase(renderer, { caseRel: validCase, outDir: foDir, prefix: 'forced-fallback', forceFallback: true, expectFallback: true, drive: false });
  }
  const summary = {
    sandbox_probe: { pass: sandbox.pass, file: 'sandbox-probe/sandbox-probe.json' },
    broken_validation_fallback: { pass: !!(brokenRes.checks && brokenRes.checks.pass), file: 'sandbox-probe/broken-validation-probe.json' },
    forced_fallback: forcedRes ? { pass: !!(forcedRes.checks && forcedRes.checks.pass), file: 'sandbox-probe/forced-fallback/forced-fallback-probe.json', source_case: validCase } : null,
  };
  writeJson(path.join(outDir, 'summary.json'), summary);
  return summary;
}

// ---------------------------------------------------------------- metrics
function buildMetrics() {
  const piMetas = collectPiMetas(OUT_ROOT);
  const grade = collectGradeUsage(OUT_ROOT);
  const byStage = {};
  for (const m of piMetas) {
    const key = m.stage || 'unknown';
    if (!byStage[key]) byStage[key] = { tokens: { input: 0, output: 0, total: 0 }, turns: 0, wall_ms: 0, runs: 0, stop_reasons: {} };
    byStage[key].tokens.input += m.tokens.input || 0;
    byStage[key].tokens.output += m.tokens.output || 0;
    byStage[key].tokens.total += m.tokens.total || 0;
    byStage[key].turns += m.turns || 0;
    byStage[key].wall_ms += m.wall_ms || 0;
    byStage[key].runs += 1;
    byStage[key].stop_reasons[m.stop_reason || '?'] = (byStage[key].stop_reasons[m.stop_reason || '?'] || 0) + 1;
  }
  const piTotal = piMetas.reduce((a, m) => a + (m.tokens.total || 0), 0);
  const gradeTotal = grade.reduce((a, g) => a + Number(g.usage.total_tokens || ((g.usage.prompt_tokens || 0) + (g.usage.completion_tokens || 0)) || 0), 0);
  const metrics = {
    generated_at: new Date().toISOString(),
    model_policy: { pi: MODEL, grader_server: 'deepseek-flash', judge: 'deepseek-flash', v4_pro_used: false },
    budget_cap_tokens: BUDGET_CAP,
    totals: { pi_tokens: piTotal, rubric_grade_tokens: gradeTotal, all_tokens: piTotal + gradeTotal, remaining_under_cap: BUDGET_CAP - (piTotal + gradeTotal) },
    pi_runs: piMetas.length,
    piggyback_meta: piMetas,
    rubric_grade_calls: grade.length,
  };
  writeJson(path.join(OUT_ROOT, 'metrics.json'), metrics);
  return metrics;
}

// ---------------------------------------------------------------- main
async function main() {
  const stage = String(arg('stage', 'all'));
  const domainArg = String(arg('domain', 'both'));
  const domains = domainArg === 'both' ? ['go', 'circuits'] : domainArg.split(',').map(s => s.trim()).filter(Boolean);
  for (const d of domains) if (!DOMAINS[d]) throw new Error('unknown domain: ' + d);
  mkdirp(OUT_ROOT);
  const needPi = stage !== 'sandbox';
  const needRenderer = ['all', 'step1', 'revise', 'step2', 'sandbox'].includes(stage);
  let renderer = null;
  if (needRenderer) {
    renderer = await createRenderer(OUT_ROOT);
    renderer.qaRoot = OUT_ROOT;
  }
  try {
    if (stage === 'sandbox') {
      const keys = domainArg === 'both' ? ['go', 'circuits'] : domains;
      const res = await stageSandbox(renderer, keys);
      console.log(JSON.stringify(res, null, 2));
      buildMetrics();
      return;
    }
    for (const d of domains) {
      const cfg = DOMAINS[d];
      console.log(`\n=== domain: ${cfg.label} (${cfg.key}) ===`);
      let planV1 = null, planV2 = null, step1 = null, revision = null;
      if (['all', 'plan'].includes(stage)) {
        planV1 = await stagePlan(cfg);
        console.log(`  plan: ${flattenUnits(planV1).length} units, ${(planV1.sources || []).length} sources`);
      } else {
        planV1 = readJsonSafe(domainOut(cfg, '01-research/plan.v1.json'));
      }
      if (['all', 'negotiate'].includes(stage)) {
        planV2 = await stageNegotiate(cfg, planV1);
        console.log(`  negotiation: revised plan ${flattenUnits(planV2).length} units`);
      } else {
        planV2 = readJsonSafe(domainOut(cfg, '02-negotiation/plan.v2.json')) || planV1;
      }
      if (['all', 'step1', 'revise', 'step2'].includes(stage)) {
        step1 = await stageStep1(cfg, planV2, renderer);
        console.log(`  step1: manifest ok, render pass=${step1.render && step1.render.checks && step1.render.checks.pass}`);
      }
      if (['all', 'revise'].includes(stage)) {
        revision = await stageRevise(cfg, planV2, step1, renderer);
        console.log(`  revision: changed=${revision.summary && revision.summary.revision_diff && revision.summary.revision_diff.changed}, render pass=${revision.render && revision.render.checks && revision.render.checks.pass}`);
      } else if (stage === 'step2') {
        const revPage = domainOut(cfg, '04-revision/page.html');
        const revMan = readJsonSafe(domainOut(cfg, '04-revision/manifest.json'));
        const revSum = readJsonSafe(domainOut(cfg, '04-revision/stage-summary.json'));
        if (fs.existsSync(revPage) && revMan) {
          revision = { manifest: revMan, html: fs.readFileSync(revPage, 'utf8'), summary: revSum, render: readJsonSafe(domainOut(cfg, '04-revision/revised-probe.json')) };
        } else {
          revision = await stageRevise(cfg, planV2, step1, renderer);
        }
      }
      if (['all', 'step2'].includes(stage)) {
        const step2 = await stageStep2(cfg, planV2, step1, revision, renderer);
        console.log(`  step2: render pass=${step2.render && step2.render.checks && step2.render.checks.pass}, adaptation pass=${step2.summary && step2.summary.adaptation && step2.summary.adaptation.pass}`);
      }
    }
    if (stage === 'all') {
      const sb = await stageSandbox(renderer, domains);
      console.log('  sandbox/fallback:', JSON.stringify(sb));
    }
    const metrics = buildMetrics();
    console.log(`\nmetrics: pi=${metrics.totals.pi_tokens} rubric=${metrics.totals.rubric_grade_tokens} total=${metrics.totals.all_tokens} (cap ${BUDGET_CAP})`);
  } finally {
    if (renderer) await renderer.close();
  }
}

main().catch(e => { console.error(e); process.exit(1); });
