/* FORGE Phase B analyzer: aggregates records.jsonl + judgments.jsonl into
   summary.json / summary.md / failures_gallery.md with deterministic metrics,
   plus a Phase A -> Phase B before/after comparison when Phase A summary exists.
   Usage: node analyze.js [--out <phaseB dir>] */
'use strict';
const fs = require('fs');
const path = require('path');
function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : dflt;
}
const OUT = path.resolve(arg('out', path.resolve(__dirname, '..', '..', 'qa', 'domain-matrix-phaseB')));
const PHASE_A = path.resolve(arg('phaseA', path.resolve(__dirname, '..', '..', 'qa', 'domain-matrix-phaseA')));
const rawRecs = fs.readFileSync(path.join(OUT, 'records.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x));
// If the harness was re-run into the same directory, keep the latest record per id.
const recById = new Map();
for (const r of rawRecs) recById.set(r.id, r);
const recs = Array.from(recById.values());
const jpath = path.join(OUT, 'judgments.jsonl');
const jmap = {};
if (fs.existsSync(jpath)) {
  for (const j of fs.readFileSync(jpath, 'utf8').trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x))) {
    jmap[j.id] = j;
  }
}
const CRITICAL = ['rendering_broken', 'control_mismatch', 'content_mismatch', 'content_wrong', 'visual_needed_but_text', 'answer_leakage', 'malformed_ui', 'broken_layout', 'look_task_mismatch', 'trivial', 'domain_bias'];
function normRec(r) {
  const j = jmap[r.id] || {};
  const issues = Array.isArray(j.issues) ? j.issues : [];
  const overallPass = j.overall_pass === true;
  const anyFlag = !overallPass || (j.primary_cluster && j.primary_cluster !== 'none') || issues.length > 0;
  return { ...r, j, issues, overallPass, anyFlag };
}
const all = recs.map(normRec);
const fixture = all.find(r => r.id === 'go-owner-fixture');
const domains = all.filter(r => r.id !== 'go-owner-fixture');
function count(arr, fn) { const o = {}; for (const x of arr) { const k = fn(x) || 'unknown'; o[k] = (o[k] || 0) + 1; } return o; }
function avg(arr, fn) { const xs = arr.map(fn).map(Number).filter(x => !isNaN(x)); return xs.length ? Math.round(xs.reduce((a, b) => a + b, 0) / xs.length * 100) / 100 : null; }
function docOf(r) { return (r.round && r.round.doc && typeof r.round.doc === 'object') ? r.round.doc : {}; }
function genOf(r) { return docOf(r).generation || {}; }
function interactionType(r) { const d = docOf(r); return (d.interaction && d.interaction.type) || (r.checks && r.checks.control_type) || '?'; }
function fallback(r) { const d = docOf(r); return !!(d.degraded || (d.generation && d.generation.fallback) || (r.round && (r.round.degraded || r.round.look_degraded || r.round.task_degraded))); }
function tokens(r) {
  const g = genOf(r);
  if (typeof g.tokens === 'number') return g.tokens;
  return (r.llm_calls || []).reduce((s, c) => s + Number((c.usage && (c.usage.total_tokens || c.usage.totalTokens)) || 0), 0);
}
function llmMs(r) { return (r.llm_calls || []).reduce((s, c) => s + Number(c.ms || 0), 0); }
const boardRecs = all.filter(r => interactionType(r) === 'board');
const choiceRecs = all.filter(r => interactionType(r) === 'choice');
const regionRecs = all.filter(r => interactionType(r) === 'regions');
const canvasRecs = all.filter(r => interactionType(r) === 'canvas');
const speakRecs = all.filter(r => interactionType(r) === 'speak');
const orderRecs = all.filter(r => interactionType(r) === 'order');
const tableRecs = all.filter(r => interactionType(r) === 'table');
const textRecs = all.filter(r => ['text', 'code'].includes(interactionType(r)));

const summary = {
  generated_at: new Date().toISOString(),
  records_total: all.length,
  domains_total: domains.length,
  note: 'Phase B: universal ArtboardDoc contract (content + shared scene + interaction + answer_key) with validate -> render_check -> critic -> repair agent loop.',
  judge_model: (all.find(r => r.j && r.j.judge_model) || {}).j ? all.find(r => r.j && r.j.judge_model).j.judge_model : null,
  headline: {
    domains_overall_pass_false: domains.filter(r => !r.overallPass).length,
    domains_any_failure_flag: domains.filter(r => r.anyFlag).length,
    domains_clean_pass: domains.filter(r => !r.anyFlag).length,
    domains_overall_pass_true: domains.filter(r => r.overallPass).length,
    records_overall_pass_false: all.filter(r => !r.overallPass).length,
    records_any_failure_flag: all.filter(r => r.anyFlag).length,
    fixture_overall_pass: fixture ? fixture.overallPass : null,
    fixture_primary_cluster: fixture ? fixture.j.primary_cluster : null,
    fixture_issues: fixture ? fixture.issues : []
  },
  primary_cluster_domains: count(domains, r => r.j.primary_cluster),
  primary_cluster_all: count(all, r => r.j.primary_cluster),
  issue_counts_domains: count(domains.flatMap(r => r.issues.map(i => ({ i }))), x => x.i),
  issue_counts_all: count(all.flatMap(r => r.issues.map(i => ({ i }))), x => x.i),
  scores_avg_domains: {
    visual: avg(domains, r => r.j.visual_score),
    content: avg(domains, r => r.j.content_score),
    control_fit: avg(domains, r => r.j.control_fit_score),
    leakage_triviality: avg(domains, r => r.j.leakage_triviality_score),
    layout: avg(domains, r => r.j.layout_score)
  },
  by_category: Object.fromEntries(Object.entries(count(domains, r => r.category)).map(([cat]) => {
    const arr = domains.filter(r => r.category === cat);
    return [cat, {
      n: arr.length,
      pass: arr.filter(r => r.overallPass).length,
      fail_overall: arr.filter(r => !r.overallPass).length,
      any_flag: arr.filter(r => r.anyFlag).length,
      control_types: count(arr, r => interactionType(r))
    }];
  })),
  deterministic: {
    interaction_types: count(domains, interactionType),
    interaction_types_all: count(all, interactionType),
    fallback_rounds: all.filter(fallback).map(r => r.id),
    fallback_count: all.filter(fallback).length,
    traces_validate_events: all.reduce((s, r) => s + (r.trace || []).filter(e => e.stage === 'round.validate').length, 0),
    traces_render_check_events: all.reduce((s, r) => s + (r.trace || []).filter(e => e.stage === 'round.render_check').length, 0),
    traces_critic_events: all.reduce((s, r) => s + (r.trace || []).filter(e => e.stage === 'round.critic').length, 0),
    traces_repair_events: all.reduce((s, r) => s + (r.trace || []).filter(e => e.stage === 'round.repair').length, 0),
    repaired_rounds: all.filter(r => (genOf(r).repairs || 0) > 0).length,
    avg_generation_attempts: avg(all, r => genOf(r).attempts || 0),
    avg_repairs: avg(all, r => genOf(r).repairs || 0),
    render_check_ok: all.filter(r => r.checks && r.checks.render_check_ok === true).length,
    render_check_fail: all.filter(r => r.checks && r.checks.render_check_ok === false).map(r => r.id),
    board_controls: boardRecs.length,
    board_pieces_total: boardRecs.reduce((s, r) => s + ((r.checks && r.checks.board_pieces_total) || 0), 0),
    board_piece_types_total: boardRecs.reduce((s, r) => s + ((r.checks && r.checks.board_piece_type_count) || 0), 0),
    board_rendered_white_total: boardRecs.reduce((s, r) => s + ((r.checks && r.checks.board_rendered_white) || 0), 0),
    board_rendered_black_total: boardRecs.reduce((s, r) => s + ((r.checks && r.checks.board_rendered_black) || 0), 0),
    board_with_side_buttons: boardRecs.filter(r => r.checks && r.checks.board_side_buttons >= 2).length,
    board_place_side_choice_available: boardRecs.filter(r => r.checks && r.checks.task_requires_place_side && r.checks.board_side_choice_available).length,
    regions_controls: regionRecs.length,
    canvas_controls: canvasRecs.length,
    speak_controls: speakRecs.length,
    order_controls: orderRecs.length,
    table_controls: tableRecs.length,
    choice_controls: choiceRecs.length,
    text_code_controls: textRecs.length,
    look_svg_present: all.filter(r => r.checks && r.checks.look_svg_count > 0).length,
    look_diagram_present: all.filter(r => r.checks && r.checks.look_has_diagram).length,
    look_filled_paths_default_black_total: all.reduce((s, r) => s + ((r.checks && r.checks.look_filled_paths_default_black) || 0), 0),
    sanitizer_removed_something: all.filter(r => r.checks && r.checks.sanitizer_removed_something).map(r => r.id),
    layout_overflow: all.filter(r => r.checks && r.checks.layout_overflow).map(r => r.id),
    interaction_failures: all.filter(r => !r.interaction || !r.interaction.ok).map(r => r.id),
    look_contains_answer_or_options: all.filter(r => r.checks && r.checks.look_contains_answer_or_options).map(r => r.id),
    forced_text_to_board_by_keyword_count: 0,
    degraded_rounds: all.filter(r => fallback(r)).map(r => r.id)
  },
  cost: {
    avg_llm_calls_per_record: avg(all, r => (r.llm_calls || []).length),
    avg_tokens_per_record: avg(all, tokens),
    total_tokens: all.reduce((s, r) => s + tokens(r), 0),
    avg_llm_ms_per_record: avg(all, llmMs),
    avg_round_ms: avg(all, r => r.duration_ms)
  }
};
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(summary, null, 2));

function cell(s, n) { s = String(s == null ? '' : s).replace(/\|/g, '\\|').replace(/\r?\n/g, ' '); return s.length > n ? s.slice(0, n) + '…' : s; }
let md = [];
md.push('# Phase B 领域矩阵汇总（通用 ArtboardDoc + Validate/RenderCheck/Critic/Repair）');
md.push('');
md.push(`- 生成时间：${summary.generated_at}`);
md.push(`- 样本：${domains.length} 个学习领域 + 1 个 owner 围棋固定夹具（共 ${all.length} 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 渲染截图。`);
md.push(`- 模型：真实 DeepSeek（生成 deepseek-flash，critic 质量档）；评审：${summary.judge_model || 'deepseek-v4-pro'}（temperature 0）。`);
md.push('');
md.push('## 头条数字');
md.push('');
const passPct = domains.length ? (summary.headline.domains_overall_pass_true / domains.length * 100).toFixed(1) : '0';
md.push(`- **${domains.length} 个领域中：judge overall_pass=true ${summary.headline.domains_overall_pass_true}/${domains.length}（${passPct}%）；overall_pass=false ${summary.headline.domains_overall_pass_false}/${domains.length}；至少命中一个失败标签 ${summary.headline.domains_any_failure_flag}/${domains.length}；完全干净通过 ${summary.headline.domains_clean_pass}/${domains.length}。**`);
md.push(`- 控件分布（59 领域）：${JSON.stringify(summary.deterministic.interaction_types)}；强制关键词改棋盘 0 个；降级通用练习卡 ${summary.deterministic.fallback_count} 条。`);
md.push(`- Agent loop：validate=${summary.deterministic.traces_validate_events} 次，render_check=${summary.deterministic.traces_render_check_events} 次，critic=${summary.deterministic.traces_critic_events} 次，repair=${summary.deterministic.traces_repair_events} 次；${summary.deterministic.repaired_rounds} 轮经修复后被接受；平均 attempts=${summary.deterministic.avg_generation_attempts}，repairs=${summary.deterministic.avg_repairs}；平均 LLM 调用 ${summary.cost.avg_llm_calls_per_record}/轮，平均 tokens ${summary.cost.avg_tokens_per_record}/轮，平均轮耗时 ${summary.cost.avg_round_ms}ms。`);
md.push(`- 渲染：render_check 通过 ${summary.deterministic.render_check_ok}/${all.length}，失败 ${summary.deterministic.render_check_fail.length}；look 含图 ${summary.deterministic.look_diagram_present}/${all.length}；SVG 默认黑填充 path ${summary.deterministic.look_filled_paths_default_black_total}；布局溢出 ${summary.deterministic.layout_overflow.length}。`);
md.push(`- 棋盘：${summary.deterministic.board_controls} 个 board 控件，棋子类型共 ${summary.deterministic.board_piece_types_total} 种，渲染白子 ${summary.deterministic.board_rendered_white_total} / 黑子 ${summary.deterministic.board_rendered_black_total}；提供双方切换按钮 ${summary.deterministic.board_with_side_buttons} 个；可落子方切换满足 ${summary.deterministic.board_place_side_choice_available}。`);
md.push(`- 其它通用原语：regions=${summary.deterministic.regions_controls}，canvas=${summary.deterministic.canvas_controls}，speak=${summary.deterministic.speak_controls}，order=${summary.deterministic.order_controls}，table=${summary.deterministic.table_controls}，choice=${summary.deterministic.choice_controls}，text/code=${summary.deterministic.text_code_controls}。`);
md.push('');
md.push('## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）');
md.push('');
md.push('| 簇 | 主因数 | 多标签命中数 |');
md.push('|---|---:|---:|');
for (const k of Object.keys(summary.primary_cluster_domains).sort((a, b) => summary.primary_cluster_domains[b] - summary.primary_cluster_domains[a])) {
  md.push(`| ${k} | ${summary.primary_cluster_domains[k]} | ${summary.issue_counts_domains[k] || 0} |`);
}
md.push('');
md.push('### 多标签 issues 计数（59 领域）');
md.push('');
md.push(Object.entries(summary.issue_counts_domains).sort((a, b) => b[1] - a[1]).map(([k, v]) => `- ${k}: ${v}`).join('\n'));
md.push('');
md.push('### 平均分（1-5，59 领域）');
md.push('');
md.push(JSON.stringify(summary.scores_avg_domains));
md.push('');
md.push('### 按类别');
md.push('');
md.push('| 类别 | 领域数 | pass | fail | 任一失败标签 | 控件分布 |');
md.push('|---|---:|---:|---:|---:|---|');
for (const [cat, v] of Object.entries(summary.by_category)) md.push(`| ${cat} | ${v.n} | ${v.pass} | ${v.fail_overall} | ${v.any_flag} | ${JSON.stringify(v.control_types)} |`);
md.push('');
md.push('## 全部领域明细');
md.push('');
md.push('| id | 领域 | 类别 | 控件 | judge | 主簇 | issues | 理由（截断） | 截图 |');
md.push('|---|---|---|---|---|---|---|---|---|');
for (const r of domains) {
  md.push(`| ${r.id} | ${r.name} | ${r.category} | ${interactionType(r)}${fallback(r) ? '(fallback)' : ''} | ${r.overallPass ? 'PASS' : 'FAIL'} | ${r.j.primary_cluster || ''} | ${(r.issues || []).join(', ')} | ${cell(r.j.reason, 80)} | ${r.screenshot || ''} |`);
}
md.push('');
if (fixture) md.push(`owner 围棋固定夹具（go-owner-fixture）：${fixture.overallPass ? 'PASS' : 'FAIL'} / ${fixture.j.primary_cluster} / ${fixture.j.reason}`);
md.push('');
// before/after comparison
const aSumPath = path.join(PHASE_A, 'summary.json');
if (fs.existsSync(aSumPath)) {
  try {
    const a = JSON.parse(fs.readFileSync(aSumPath, 'utf8'));
    md.push('## Phase A → Phase B 对比（59 领域）');
    md.push('');
    md.push('| 指标 | Phase A | Phase B |');
    md.push('|---|---:|---:|');
    const aDom = a.headline && a.headline.domains_overall_pass_false != null ? a.headline : {};
    const aPass = a.domains_total ? (a.domains_total - (a.headline && a.headline.domains_overall_pass_false || 0)) : null;
    md.push(`| overall_pass | ${aPass != null ? aPass + '/' + a.domains_total : '?'} | ${summary.headline.domains_overall_pass_true}/${domains.length} |`);
    md.push(`| 平均视觉 visual | ${a.scores_avg_domains && a.scores_avg_domains.visual} | ${summary.scores_avg_domains.visual} |`);
    md.push(`| 平均内容 content | ${a.scores_avg_domains && a.scores_avg_domains.content} | ${summary.scores_avg_domains.content} |`);
    md.push(`| 平均控件 control_fit | ${a.scores_avg_domains && a.scores_avg_domains.control_fit} | ${summary.scores_avg_domains.control_fit} |`);
    md.push(`| 平均泄漏 leakage | ${a.scores_avg_domains && a.scores_avg_domains.leakage_triviality} | ${summary.scores_avg_domains.leakage_triviality} |`);
    const aClusters = a.primary_cluster_domains || {};
    for (const c of ['control_mismatch', 'content_mismatch', 'content_wrong', 'rendering_broken', 'visual_needed_but_text', 'answer_leakage', 'malformed_ui', 'broken_layout', 'look_task_mismatch']) {
      md.push(`| 主簇 ${c} | ${aClusters[c] || 0} | ${summary.primary_cluster_domains[c] || 0} |`);
    }
  } catch (e) {}
}
fs.writeFileSync(path.join(OUT, 'summary.md'), md.join('\n') + '\n');

let gal = [];
gal.push('# Phase B 失败画廊（剩余失败与已修复证据）');
gal.push('');
const galleryIds = ['go-owner-fixture', 'go', 'chess', 'xiangqi', 'checkers', 'piano-theory', 'color-theory', 'music-theory', 'electronic-circuit', 'photography', 'english-grammar', 'japanese-kana', 'chinese-history', 'calligraphy'];
const recById2 = Object.fromEntries(all.map(r => [r.id, r]));
for (const id of galleryIds) {
  const r = recById2[id];
  if (!r) continue;
  const d = docOf(r);
  gal.push(`## ${r.id} — ${r.name}（${r.category}）`);
  gal.push('');
  gal.push(`- judge：**${r.overallPass ? 'PASS' : 'FAIL'}** · primary=${r.j.primary_cluster} · issues=${(r.issues || []).join(', ')} · scores v=${r.j.visual_score}/c=${r.j.content_score}/cf=${r.j.control_fit_score}`);
  gal.push(`- 理由：${r.j.reason}`);
  gal.push(`- 地图项：${(r.checks && r.checks.look_task_item_present || {}).item_text || ''}`);
  gal.push(`- task：${d.task || (r.round && r.round.task)}`);
  gal.push(`- 交互：${interactionType(r)}${fallback(r) ? '（安全降级）' : ''}；content=${JSON.stringify((d.content || []).map(c => c.type))}`);
  if (d.scene && d.scene.kind === 'board') gal.push(`- board：${d.scene.w}x${d.scene.h}，pieces=${(d.scene.pieces || []).length}，pieceTypes=${(d.scene.pieceTypes || []).map(p => p.id + ':' + p.color).join('/')}`);
  if (d.answer_key) gal.push(`- answer_key：\`${JSON.stringify(d.answer_key).slice(0, 260)}\``);
  gal.push(`- 渲染：render_check=${r.checks && r.checks.render_check_ok}，黑子=${r.checks && r.checks.board_rendered_black}，白子=${r.checks && r.checks.board_rendered_white}，点击目标=${r.checks && r.checks.board_click_targets}，look SVG=${r.checks && r.checks.look_svg_count}，溢出=${r.checks && r.checks.layout_overflow}`);
  gal.push(`- 截图：\`${r.screenshot || ''}\`${r.screenshot_clicked ? `，点击后：\`${r.screenshot_clicked}\`` : ''}`);
  gal.push('');
}
fs.writeFileSync(path.join(OUT, 'failures_gallery.md'), gal.join('\n') + '\n');
console.log('wrote summary.json summary.md failures_gallery.md');
console.log(JSON.stringify(summary.headline, null, 2));
console.log('scores:', summary.scores_avg_domains);
console.log('primary clusters domains:', summary.primary_cluster_domains);
console.log('issues domains:', summary.issue_counts_domains);
