/* Aggregate Phase H artifact files into metrics.json / grader-quality.json.
   Scans final per-role call artifacts across both domains (+ archived Reviewer gate iteration 2),
   and combines them with the all-runs experiment ledger (failed attempts, prompt iterations, debug)
   so the experiment spend is reported honestly against the ~1.5M cap.
   Usage: node e2e/agent-page-proto-h/aggregate.js */
'use strict';
const fs = require('fs');
const path = require('path');
const { MODEL, MAX_BUDGET_TOKENS } = require('./flash');
const { scanKeys } = require('./run-h');

const ROOT = __dirname;
const REPO = path.resolve(ROOT, '..', '..');
const QA = path.join(REPO, 'qa', 'agent-page-proto-h');
const readJson = p => { try { return JSON.parse(fs.readFileSync(p, 'utf8')); } catch (e) { return null; } };
const writeJson = (p, o) => { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, JSON.stringify(o, null, 2)); };
const listFiles = (dir, re, depth) => {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) { if ((depth || 0) < 4) out.push(...listFiles(p, re, (depth || 0) + 1)); }
    else if (re.test(e.name)) out.push(p);
  }
  return out;
};
const coarse = s => /step1/.test(s) ? 'step1' : (/revision/.test(s) ? 'revision' : (/step2/.test(s) ? 'step2' : s));
const normTokens = t => ({ input: Number(t && (t.input || t.prompt_tokens) || 0), output: Number(t && (t.output || t.completion_tokens) || 0), total: Number(t && (t.total || t.total_tokens) || 0) });

const calls = [];
function addCall(o) {
  const t = normTokens(o.tokens);
  calls.push({
    role: o.role, stage: o.stage, domain: o.domain || '(gate)', source: o.source || '',
    tokens: t, wall_ms: Number(o.wall_ms || 0), model: o.model || MODEL, finish_reason: o.finish_reason || '',
  });
}

for (const domain of ['go', 'circuits']) {
  const dRoot = path.join(QA, domain);
  if (!fs.existsSync(dRoot)) continue;
  // Conductor calls
  for (const rel of ['01-research/conductor-call.json', '02-negotiation/conductor-call.json']) {
    const j = readJson(path.join(dRoot, rel));
    if (j) addCall({ role: 'Conductor', stage: rel.startsWith('01-') ? 'research+plan' : 'negotiate-plan', domain, tokens: j.tokens, wall_ms: j.wall_ms, model: j.model, source: rel });
  }
  const fb = readJson(path.join(dRoot, '04-revision/conductor-feedback.json'));
  if (fb) addCall({ role: 'Conductor', stage: 'handle-feedback', domain, tokens: fb.usage, wall_ms: fb.wall_ms, model: fb.model, source: '04-revision/conductor-feedback.json' });
  const ns = readJson(path.join(dRoot, '05-step2/conductor-next-step.json'));
  if (ns) addCall({ role: 'Conductor', stage: 'decide-next-step', domain, tokens: ns.usage, wall_ms: ns.wall_ms, model: ns.model, source: '05-step2/conductor-next-step.json' });
  // Generator calls
  for (const f of listFiles(dRoot, /^generator-call-.*\.json$/)) {
    const j = readJson(f);
    if (j) addCall({ role: 'Generator', stage: coarse(j.stage || f), domain, tokens: j.tokens, wall_ms: j.wall_ms, model: j.model, finish_reason: j.finish_reason, source: path.relative(QA, f).replace(/\\/g, '/') });
  }
  // Reviewer verdict files (exclude reviewer-verdict.json copy)
  for (const f of listFiles(dRoot, /^reviewer-verdict-.+\.json$/)) {
    const j = readJson(f);
    if (j && j.usage) addCall({ role: 'Reviewer', stage: coarse(j.tag || f), domain, tokens: j.usage, wall_ms: j.wall_ms, model: j.model, finish_reason: j.finish_reason, source: path.relative(QA, f).replace(/\\/g, '/') });
  }
  // Grader attempts
  for (const f of listFiles(dRoot, /^grader-attempt-.*\.json$/)) {
    const j = readJson(f);
    if (j && j.usage) addCall({ role: 'Grader', stage: coarse(path.basename(path.dirname(f))), domain, tokens: j.usage, wall_ms: j.wall_ms, model: j.model, finish_reason: j.finish_reason, source: path.relative(QA, f).replace(/\\/g, '/') });
  }
}

// Reviewer gate iteration 2 (official gate result used in report)
const gateSummary = readJson(path.join(QA, 'reviewer-gate', 'summary.json'));
if (gateSummary && Array.isArray(gateSummary.cases)) {
  for (const c of gateSummary.cases) addCall({ role: 'Reviewer', stage: 'gate', domain: c.domain, tokens: c.usage, wall_ms: c.wall_ms, model: MODEL, source: 'reviewer-gate/' + c.name });
}

function rollup(list) {
  const byRole = {}, byStage = {}, byDomain = {}, byRoleStage = {};
  const add = (map, key, c) => {
    if (!map[key]) map[key] = { calls: 0, tokens_input: 0, tokens_output: 0, tokens_total: 0, wall_ms_total: 0, wall_ms_avg: 0, tokens_avg: 0 };
    const x = map[key]; x.calls++; x.tokens_input += c.tokens.input; x.tokens_output += c.tokens.output; x.tokens_total += c.tokens.total; x.wall_ms_total += c.wall_ms;
    x.tokens_avg = Math.round(x.tokens_total / x.calls); x.wall_ms_avg = Math.round(x.wall_ms_total / x.calls);
  };
  for (const c of list) {
    add(byRole, c.role, c); add(byStage, `${c.role}:${c.stage}`, c); add(byDomain, c.domain, c); add(byRoleStage, `${c.role}:${c.stage}@${c.domain}`, c);
  }
  return { calls: list.length, total_tokens: list.reduce((a, c) => a + c.tokens.total, 0), total_wall_ms: list.reduce((a, c) => a + c.wall_ms, 0), by_role: byRole, by_stage: byStage, by_domain: byDomain, by_role_stage: byRoleStage };
}
const finalRollup = rollup(calls);

// Experiment ledger (all runs including failed attempts, gate iterations, debug calls)
const ledgerPath = path.join(QA, 'experiment-ledger.json');
let ledger = readJson(ledgerPath);
if (!ledger) {
  ledger = { note: 'All model calls during Phase H development/validation, including failed attempts, prompt iterations and debug calls. Some superseded artifacts were overwritten by resumable reruns.', runs: [] };
}
const ledgerTotal = (ledger.runs || []).reduce((a, r) => a + Number(r.tokens_total || 0), 0);
const budgetCap = Math.min(1500000, MAX_BUDGET_TOKENS);
const metrics = {
  model_policy: 'deepseek-flash ONLY (no v4-pro, no other model)', model: MODEL,
  budget_cap_tokens: budgetCap,
  final_artifacts: {
    note: 'Calls reconstructed from final persisted artifacts for both domains (including persisted failed/repaired attempts) + Reviewer gate iteration 2. One Responder JSON-parse retry (circuits step1 Reviewer, 9,361 tok) and superseded runs are counted in experiment_history.',
    ...finalRollup,
    calls_detail: calls,
  },
  experiment_history: {
    note: ledger.note,
    total_tokens_all_runs: ledgerTotal,
    budget_cap_tokens: budgetCap,
    budget_used_pct: Math.round(ledgerTotal / budgetCap * 1000) / 10,
    remaining_tokens: budgetCap - ledgerTotal,
    runs: ledger.runs || [],
  },
  reviewer_gate: gateSummary ? {
    iteration: gateSummary.iteration, bad_rejected: `${gateSummary.bad_rejected}/${gateSummary.bad_total}`, good_passed: `${gateSummary.good_passed}/${gateSummary.good_total}`,
    detection_rate: gateSummary.detection_rate, false_reject_rate: gateSummary.false_reject_rate, all_expected: gateSummary.all_expected,
    cases: (gateSummary.cases || []).map(c => ({ name: c.name, kind: c.kind, expected_pass: c.expected_pass, actual_pass: c.actual_pass, summary: c.summary, issue_count: c.issue_count, specific_issue_count: c.specific_issue_count })),
  } : null,
  artifacts: {
    screenshots_count: listFiles(QA, /\.png$/).length,
    pages: ['go/03-step1', 'go/04-revision', 'go/05-step2', 'circuits/03-step1', 'circuits/04-revision', 'circuits/05-step2'].map(c => ({ case: c, page_exists: fs.existsSync(path.join(QA, c, 'page.html')), manifest_exists: fs.existsSync(path.join(QA, c, 'manifest.json')) })),
  },
  at: new Date().toISOString(),
};
writeJson(path.join(QA, 'metrics.json'), metrics);

// Grader quality across both final domains
const rows = [];
for (const domain of ['go', 'circuits']) {
  const dRoot = path.join(QA, domain);
  if (!fs.existsSync(dRoot)) continue;
  for (const f of listFiles(dRoot, /^grader-attempt-.*\.json$/)) {
    const j = readJson(f);
    if (!j) continue;
    const dir = path.dirname(f);
    const dirName = path.basename(dir);
    const probeName = dirName === '04-revision' ? 'revised-probe.json' : (dirName === '05-step2' ? 'step2-probe.json' : 'step1-probe.json');
    const probe = readJson(path.join(dir, probeName));
    const att = probe && (probe.attempts || []).find(a => a.attempt_index === j.attempt_index);
    const expectedCorrect = j.attempt_index === 2;
    const fb = String(j.feedback || '');
    const specific = fb.length >= 18 && /(点|气|棋|黑|白|坐标|选|串|并|电路|图|电流|电压|电阻|公式|欧姆|计算|数值|单位|分支|路径|错|答案|位置|题|kΩ|Ω|2000)/.test(fb);
    rows.push({
      domain, tag: dirName === '03-step1' ? 'step1' : (dirName === '04-revision' ? 'revision' : 'step2'), case: `${domain}/${dirName}`,
      attempt_index: j.attempt_index, expected: expectedCorrect ? 'correct' : 'wrong',
      payload: j.payload, verdict: j.verdict, correct: j.correct, score: j.score,
      verdict_correct: expectedCorrect ? j.correct === true : j.correct === false,
      feedback: fb, feedback_specific: specific, error_attribution: j.error_attribution,
      attribution_meaningful: expectedCorrect ? j.error_attribution === 'none' : (!!j.error_attribution && !['none', 'other'].includes(j.error_attribution)),
      next_step: j.next_step || '', reasoning_summary: j.reasoning_summary || '',
      tokens: j.usage ? j.usage.total : 0, wall_ms: j.wall_ms || 0,
      rendered_in_page: !!(att && att.feedback_render_mode === 'page'), feedback_render_mode: att ? att.feedback_render_mode : 'unknown',
    });
  }
}
rows.sort((a, b) => (a.domain + a.tag + a.attempt_index).localeCompare(b.domain + b.tag + b.attempt_index));
const wrongRows = rows.filter(r => r.expected === 'wrong');
const rightRows = rows.filter(r => r.expected === 'correct');
const gradeSummary = {
  model: MODEL, total_grades: rows.length,
  wrong_verdict_correct: wrongRows.filter(r => r.verdict_correct).length + '/' + wrongRows.length,
  correct_verdict_correct: rightRows.filter(r => r.verdict_correct).length + '/' + rightRows.length,
  specific_feedback: rows.filter(r => r.feedback_specific).length + '/' + rows.length,
  meaningful_attribution: wrongRows.filter(r => r.attribution_meaningful).length + '/' + wrongRows.length,
  rendered_in_page: rows.filter(r => r.rendered_in_page).length + '/' + rows.length,
  rows,
  at: new Date().toISOString(),
};
writeJson(path.join(QA, 'grader-quality.json'), gradeSummary);

// Key scan via run-h implementation
const keyScan = scanKeys();
console.log(JSON.stringify({
  final_artifacts_tokens: finalRollup.total_tokens,
  final_artifacts_calls: finalRollup.calls,
  experiment_tokens_all_runs: ledgerTotal,
  budget_cap: budgetCap,
  budget_used_pct: metrics.experiment_history.budget_used_pct,
  grader_quality: { wrong_verdict_correct: gradeSummary.wrong_verdict_correct, correct_verdict_correct: gradeSummary.correct_verdict_correct, specific_feedback: gradeSummary.specific_feedback, meaningful_attribution: gradeSummary.meaningful_attribution, rendered_in_page: gradeSummary.rendered_in_page },
  key_found: keyScan.key_found,
  by_role: Object.fromEntries(Object.entries(finalRollup.by_role).map(([k, v]) => [k, { calls: v.calls, tokens: v.tokens_total, wall_ms_avg: v.wall_ms_avg }])),
  by_role_stage: Object.fromEntries(Object.entries(finalRollup.by_stage).map(([k, v]) => [k, { calls: v.calls, tokens: v.tokens_total, wall_ms_avg: v.wall_ms_avg }])),
}, null, 2));
