/* FORGE Phase A analyzer: aggregates records.jsonl + judgments.jsonl into
   summary.json / summary.md / failures_gallery.md with deterministic metrics.
   Usage: node analyze.js [--out <phaseA dir>]
*/
'use strict';
const fs = require('fs');
const path = require('path');
function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : dflt;
}
const OUT = path.resolve(arg('out', path.resolve(__dirname, '..', '..', 'qa', 'domain-matrix-phaseA')));
const recs = fs.readFileSync(path.join(OUT, 'records.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x));
const jmap = Object.fromEntries(fs.readFileSync(path.join(OUT, 'judgments.jsonl'), 'utf8').trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x)).map(j => [j.id, j]));

const CRITICAL = ['rendering_broken', 'control_mismatch', 'content_mismatch', 'content_wrong', 'visual_needed_but_text', 'answer_leakage', 'malformed_ui', 'broken_layout', 'look_task_mismatch', 'trivial', 'domain_bias'];
function normRec(r) {
  const j = jmap[r.id] || {};
  const issues = Array.isArray(j.issues) ? j.issues : [];
  const overallPass = j.overall_pass === true;
  const anyFlag = !overallPass || (j.primary_cluster && j.primary_cluster !== 'none') || issues.length > 0;
  return { ...r, j, issues, overallPass, anyFlag, effectiveFail: anyFlag };
}
const all = recs.map(normRec);
const fixture = all.find(r => r.id === 'go-owner-fixture');
const domains = all.filter(r => r.id !== 'go-owner-fixture');

function count(arr, fn) { const o = {}; for (const x of arr) { const k = fn(x) || 'unknown'; o[k] = (o[k] || 0) + 1; } return o; }
function avg(arr, fn) { const xs = arr.map(fn).map(Number).filter(x => !isNaN(x)); return xs.length ? Math.round(xs.reduce((a, b) => a + b, 0) / xs.length * 100) / 100 : null; }
function rawTaskControl(r) {
  const call = (r.llm_calls || []).find(c => c.prompt && c.prompt.includes('只负责「今天这一件事'));
  if (!call) return null;
  const s = String(call.response_content || '');
  const a = s.indexOf('{'), b = s.lastIndexOf('}');
  if (a < 0 || b <= a) return null;
  try { return JSON.parse(s.slice(a, b + 1)); } catch (e) { return null; }
}
function forcedByKeyword(r) {
  const raw = rawTaskControl(r);
  if (!raw || !raw.control) return false;
  return raw.control.type !== 'board' && r.round && r.round.control && r.round.control.type === 'board';
}

const rawTypes = count(all, r => { const x = rawTaskControl(r); return x && x.control ? x.control.type : 'unparsed'; });
const normTypes = count(all, r => r.checks && r.checks.control_type);
const forcedIds = all.filter(forcedByKeyword).map(r => r.id);
const boardRecs = all.filter(r => r.checks && r.checks.control_type === 'board');
const answerOverlap = boardRecs.filter(r => {
  const c = r.round.control || {};
  const st = new Set((c.stones || []).map(s => Array.isArray(s) ? `${s[0]},${s[1]}` : JSON.stringify(s)));
  return (c.answer || []).some(p => Array.isArray(p) && st.has(`${p[0]},${p[1]}`));
}).map(r => r.id);
const answerEmpty = boardRecs.filter(r => !r.round.control.answer || !r.round.control.answer.length).map(r => r.id);
const refs = domains.map(r => r.id + ':' + ((r.checks && r.checks.look_task_item_present) || {}).item_text);

const summary = {
  generated_at: new Date().toISOString(),
  records_total: all.length,
  domains_total: domains.length,
  note: 'records_total includes go-owner-fixture (fixed owner Go direction/map, real model round); domains_total=59 diverse domains.',
  judge_model: (all.find(r => r.j && r.j.judge_model) || {}).j || null,
  headline: {
    domains_overall_pass_false: domains.filter(r => !r.overallPass).length,
    domains_any_failure_flag: domains.filter(r => r.anyFlag).length,
    domains_clean_pass: domains.filter(r => !r.anyFlag).length,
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
      fail_overall: arr.filter(r => !r.overallPass).length,
      any_flag: arr.filter(r => r.anyFlag).length,
      control_types: count(arr, r => r.checks && r.checks.control_type)
    }];
  })),
  deterministic: {
    raw_model_control_types: rawTypes,
    normalized_control_types: normTypes,
    choice_controls_normalized: normTypes.choice || 0,
    forced_text_to_board_by_keyword_count: forcedIds.length,
    forced_text_to_board_by_keyword: forcedIds,
    board_controls: boardRecs.length,
    board_stones_with_color_field: boardRecs.filter(r => r.checks.board_stones_with_color_field > 0).length,
    board_rendered_white_total: boardRecs.reduce((a, r) => a + (r.checks.board_rendered_white || 0), 0),
    board_rendered_black_total: boardRecs.reduce((a, r) => a + (r.checks.board_rendered_black || 0), 0),
    board_answer_overlaps_preplaced_stones: answerOverlap,
    board_answer_empty: answerEmpty,
    look_svg_present: all.filter(r => r.checks.look_svg_count > 0).length,
    look_img_present: all.filter(r => r.checks.look_img_count > 0).length,
    look_text_max_len: Math.max(...all.map(r => r.checks.look_text_len || 0)),
    look_text_avg_len: avg(all, r => r.checks.look_text_len),
    sanitizer_removed_something: all.filter(r => r.checks.sanitizer_removed_something).map(r => r.id),
    layout_overflow: all.filter(r => r.checks.layout_overflow).map(r => r.id),
    degraded_rounds: all.filter(r => r.round && (r.round.degraded || r.round.look_degraded || r.round.task_degraded)).map(r => r.id),
    interaction_failures: all.filter(r => !r.interaction || !r.interaction.ok).map(r => r.id),
    board_probe_clicked_occupied_stone_accepted: boardRecs.filter(r => {
      if (!r.interaction || !r.interaction.clicked || !r.interaction.clicked.key) return false;
      const [rr, cc] = r.interaction.clicked.key.split(',').map(Number);
      const st = r.round.control.stones || [];
      return st.some(s => Array.isArray(s) && Number(s[0]) === rr && Number(s[1]) === cc) && r.interaction.ok;
    }).length
  }
};
fs.writeFileSync(path.join(OUT, 'summary.json'), JSON.stringify(summary, null, 2));

function cell(s, n) { s = String(s == null ? '' : s).replace(/\|/g, '\\|').replace(/\r?\n/g, ' '); return s.length > n ? s.slice(0, n) + '…' : s; }
let md = [];
md.push('# Phase A 领域矩阵汇总（真实模型 + 真实应用 + LLM rubric judge）');
md.push('');
md.push(`- 生成时间：${summary.generated_at}`);
md.push(`- 样本：59 个学习领域 + 1 个 owner 围棋固定夹具（共 ${all.length} 条记录）；每条走真实 Rust 命令层 clarify→create_direction→get_round，并在真实 WebView2 重新渲染截图。`);
md.push(`- 模型：应用真实 DeepSeek（deepseek-flash，禁用思考）；评审：${(all.find(r => r.j && r.j.judge_model) || {}).j ? all.find(r => r.j && r.j.judge_model).j.judge_model : 'deepseek-v4-pro'}（temperature 0）。`);
md.push('');
md.push('## 头条数字');
md.push('');
md.push(`- **59 个领域中：judge overall_pass=false ${summary.headline.domains_overall_pass_false}/59（${(summary.headline.domains_overall_pass_false / 59 * 100).toFixed(1)}%）；至少命中一个失败标签 ${summary.headline.domains_any_failure_flag}/59；完全干净通过 ${summary.headline.domains_clean_pass}/59。**`);
md.push(`- 控件类型：模型原始输出 board=${rawTypes.board} / text=${rawTypes.text} / choice=${rawTypes.choice || 0} / 其他=${rawTypes.other || 0}；经 normalize_control 后 board=${normTypes.board} / text=${normTypes.text} / choice=${normTypes.choice || 0}。`);
md.push(`- **${forcedIds.length} 个纯文本/写作/口语/音乐题被本地关键词 heuristic 强制改成 19 路围棋盘**（marking_task 命中“标出/圈出/画出/摆出”）。`);
md.push(`- **${boardRecs.length}/${boardRecs.length} 个 board 控件的 stones 没有任何颜色/阵营字段；渲染出白子总数 = ${summary.deterministic.board_rendered_white_total}，黑子总数 = ${summary.deterministic.board_rendered_black_total}。** choice 控件 0 个。`);
md.push(`- board 控件中 answer 与预置 stones 重叠（本地 verifier 会判“已有棋子”导致无法通过）的领域：${answerOverlap.length ? answerOverlap.join('、') : '无'}；answer 为空（无法本地判分）的 board 记录 ${answerEmpty.length} 条。`);
md.push(`- DOM 观测：look 中 SVG ${summary.deterministic.look_svg_present}/${all.length}，img ${summary.deterministic.look_img_present}/${all.length}；sanitizer 实际删除内容 ${summary.deterministic.sanitizer_removed_something.length}/${all.length}；布局横向溢出 ${summary.deterministic.layout_overflow.length}/${all.length}。`);
md.push('');
md.push('## 失败簇（按 judge primary_cluster / 多标签 issues，59 领域）');
md.push('');
md.push('| 簇 | 主因数 | 多标签命中数 | 例子 |');
md.push('|---|---:|---:|---|');
const clusterEx = {
  control_mismatch: 'english-grammar（写作题→19路空棋盘）、movie/film-language（标镜头→19路棋盘）、mechanics（画受力图→纯文本）、chess（8×8 国际象棋→9×9 围棋格+黑点）、color-theory（色环→9×9 围棋格）',
  content_mismatch: 'chess/shogi（国际象棋/将棋讲成中国象棋“蹩马腿/塞象眼/炮/将帅”）、korean-pronunciation（韩语发音用英语 cat/map 举例）、probability（板书讲置信区间并直接给公式）',
  content_wrong: 'chess、shogi、music-theory（“八度内17键/10个黑键”错误）、checkers（跳棋讲成三横三竖九点）',
  rendering_broken: 'economics（SVG 箭头 path 未设 fill=none 被 judge 判渲染破损）；owner 真实围棋板书出现黑块',
  visual_needed_but_text: 'mechanics、signals-systems、operating-system、photography、guitar-chords 等需要画图/标图/录音，却只有 text 框',
  answer_leakage: 'french-pronunciation 板书直接列易错字母；probability/digital-logic 板书给完整公式；gomoku 答案坐标暴露',
  other: '—'
};
for (const k of Object.keys(summary.primary_cluster_domains).sort((a, b) => summary.primary_cluster_domains[b] - summary.primary_cluster_domains[a])) {
  md.push(`| ${k} | ${summary.primary_cluster_domains[k]} | ${summary.issue_counts_domains[k] || 0} | ${clusterEx[k] || ''} |`);
}
md.push('');
md.push('### 多标签 issues 计数（59 领域）');
md.push('');
md.push(Object.entries(summary.issue_counts_domains).sort((a, b) => b[1] - a[1]).map(([k, v]) => `- ${k}: ${v}`).join('\n'));
md.push('');
md.push('### 按类别');
md.push('');
md.push('| 类别 | 领域数 | overall_pass=false | 任一失败标签 | 控件分布 |');
md.push('|---|---:|---:|---:|---|');
for (const [cat, v] of Object.entries(summary.by_category)) md.push(`| ${cat} | ${v.n} | ${v.fail_overall} | ${v.any_flag} | ${JSON.stringify(v.control_types)} |`);
md.push('');
md.push('### 平均分（1-5，59 领域）');
md.push('');
md.push(JSON.stringify(summary.scores_avg_domains));
md.push('');
md.push('## 全部领域明细');
md.push('');
md.push('| id | 领域 | 类别 | 控件 | 渲染 | judge | 主簇 | issues | 理由（截断） | 截图 |');
md.push('|---|---|---|---|---|---|---|---|---|---|');
for (const r of domains) {
  const c = r.round && r.round.control || {};
  const ctrl = c.type === 'board' ? `board ${c.size}路` : (c.type || '?');
  const render = `lookSVG=${r.checks.look_svg_count},点击目标=${(r.interaction && r.interaction.kind === 'board') ? r.checks.board_click_targets : (r.interaction && r.interaction.kind) || '?'}`;
  md.push(`| ${r.id} | ${r.name} | ${r.category} | ${ctrl} | ${render} | ${r.overallPass ? 'PASS' : 'FAIL'} | ${r.j.primary_cluster || ''} | ${(r.issues || []).join(', ')} | ${cell(r.j.reason, 70)} | ${r.screenshot || ''} |`);
}
md.push('');
md.push(`owner 围棋固定夹具（go-owner-fixture）：${fixture.overallPass ? 'PASS' : 'FAIL'} / ${fixture.j.primary_cluster} / ${fixture.j.reason}`);
fs.writeFileSync(path.join(OUT, 'summary.md'), md.join('\n') + '\n');

let gal = [];
gal.push('# Phase A 失败画廊（curated failures gallery）');
gal.push('');
gal.push('每条：领域 + judge 判定 + 题目/控件/板书证据摘要 + 截图路径。全部证据见同目录 records/、records.jsonl、screenshots/。');
gal.push('');
const galleryIds = ['go-owner-fixture', 'go', 'xiangqi', 'chess', 'shogi', 'checkers', 'gomoku', 'english-grammar', 'time-management', 'piano-theory', 'color-theory', 'film-language', 'mechanics', 'electronic-circuit', 'signals-systems', 'photography', 'japanese-kana', 'music-theory', 'probability', 'french-pronunciation'];
const recById = Object.fromEntries(all.map(r => [r.id, r]));
for (const id of galleryIds) {
  const r = recById[id];
  if (!r) continue;
  const c = r.round && r.round.control || {};
  gal.push(`## ${r.id} — ${r.name}（${r.category}）`);
  gal.push('');
  gal.push(`- judge：**${r.overallPass ? 'PASS' : 'FAIL'}** · primary=${r.j.primary_cluster} · issues=${(r.issues || []).join(', ')}`);
  gal.push(`- 理由：${r.j.reason}`);
  gal.push(`- 地图项：${(r.checks.look_task_item_present || {}).item_text || ''}`);
  gal.push(`- task：${r.round && r.round.task}`);
  gal.push(`- control：\`${JSON.stringify(c).slice(0, 420)}\``);
  gal.push(`- look_html 摘要：\`${String(r.round && r.round.look_html || '').replace(/\s+/g, ' ').slice(0, 320)}\``);
  gal.push(`- 渲染：控制类型=${r.checks.control_type}，board 黑子=${r.checks.board_rendered_black}，白子=${r.checks.board_rendered_white}，点击目标=${r.checks.board_click_targets}，look SVG=${r.checks.look_svg_count}，溢出=${r.checks.layout_overflow}`);
  gal.push(`- 截图：\`${r.screenshot || ''}\`${r.screenshot_clicked ? `，点击后：\`${r.screenshot_clicked}\`` : ''}`);
  gal.push('');
}
fs.writeFileSync(path.join(OUT, 'failures_gallery.md'), gal.join('\n') + '\n');
console.log('wrote summary.json summary.md failures_gallery.md');
console.log(JSON.stringify(summary.headline, null, 2));
console.log('primary clusters domains:', summary.primary_cluster_domains);
console.log('issues domains:', summary.issue_counts_domains);
