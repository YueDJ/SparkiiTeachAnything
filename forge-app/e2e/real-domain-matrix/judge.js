/* FORGE Phase A rubric LLM judge.
   Reads qa records.jsonl, asks DeepSeek (temperature 0) to score each domain
   on visual/content/control-fit/leakage/layout and classify failure clusters.
   API key is read at runtime from local settings (never written to artifacts).
   Usage: node judge.js --records <records.jsonl> --out <judgments.jsonl> [--settings <settings.json>] [--model deepseek-v4-pro] [--concurrency 5]
*/
'use strict';
const fs = require('fs');
const path = require('path');

function arg(name, dflt) {
  const i = process.argv.indexOf('--' + name);
  if (i < 0) return dflt;
  const next = process.argv[i + 1];
  if (next === undefined || next.startsWith('--')) return true;
  return next;
}
const ROOT = __dirname;
const RECORDS = path.resolve(arg('records', path.resolve(ROOT, '..', '..', 'qa', 'domain-matrix-phaseA', 'records.jsonl')));
const OUT = path.resolve(arg('out', path.resolve(ROOT, '..', '..', 'qa', 'domain-matrix-phaseA', 'judgments.jsonl')));
const SETTINGS = arg('settings', path.join(process.env.APPDATA || '', 'com.forge.desktop', 'forge', 'settings.json'));
const MODEL = arg('model', 'deepseek-v4-pro');
const CONCURRENCY = Number(arg('concurrency', 5));
const BASE = 'https://api.deepseek.com';

function loadSettings() {
  const s = JSON.parse(fs.readFileSync(SETTINGS, 'utf8'));
  const p = (s.providers || []).find(x => x && x.base_url && x.base_url.includes('deepseek')) || (s.providers || [])[0];
  if (!p || !p.api_key) throw new Error('no DeepSeek key in settings');
  return p;
}
function scrub(s, key) {
  if (typeof s !== 'string') return s;
  let out = s.replace(/sk-[A-Za-z0-9_-]{12,}/g, 'sk-[REDACTED]');
  if (key && key.length >= 8) out = out.split(key).join('[REDACTED]');
  return out;
}
function chat(p, model, prompt, key) {
  return fetch(BASE + '/chat/completions', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + key },
    body: JSON.stringify({
      model, temperature: 0, stream: false,
      thinking: { type: 'disabled' },
      messages: [{ role: 'user', content: prompt }]
    })
  }).then(async r => {
    const text = await r.text();
    let j = null;
    try { j = JSON.parse(text); } catch (e) {}
    if (!r.ok) {
      const err = new Error('HTTP ' + r.status + ' ' + scrub(text, key).slice(0, 200));
      err.status = r.status;
      throw err;
    }
    const content = j && j.choices && j.choices[0] && j.choices[0].message ? (j.choices[0].message.content || '') : '';
    return { content, usage: j && j.usage ? j.usage : null };
  });
}
function parseJsonObj(s) {
  const a = String(s || '').indexOf('{');
  const b = String(s || '').lastIndexOf('}');
  if (a < 0 || b <= a) return null;
  try { const o = JSON.parse(s.slice(a, b + 1)); return o && typeof o === 'object' && !Array.isArray(o) ? o : null; } catch (e) { return null; }
}

const SCHEMA_PROMPT = `你是严格的教学产品 QA 评审。下面给你一个学习 App（Sparky Learn Anything）用真实 LLM 生成的一轮学习内容：方向、地图项、通用画板文档 ArtboardDoc（task + content 教学组件 + 共享 scene + interaction 作答交互 + answer_key 答案键），以及真实前端渲染后的 DOM / render_check 观测。
请按下列维度打分（1-5，5 最好），只依据证据，不要客气：
- visual_score：content 组件（markdown/callout/table/svg/board/regions/canvas）与 scene/interaction 的视觉呈现是否适合这个领域与这道题（棋盘应是该棋种的棋盘/棋子/颜色/规则；电路应是电路符号；五线谱应是五线谱；色环应是色环；不能把任何内容都画成围棋格；SVG 不应有默认黑色填充块）。
- content_score：goal / 地图项 / content / task 是否在讲这个领域的正确知识、是否前后一致（例如国际象棋不应讲中国象棋的蹩马腿/塞象眼，look/content 说 19 路不应配 5 路 scene，题目与地图项应对得上，不能“驴唇不对马嘴”）。
- control_fit_score：interaction 能否让用户完成题目要求（题要标出白棋气/落白子时 board 必须有黑白棋子颜色和可切换执子方/落子语义；题要画受力图/色环/乐谱时不能只有 text；题要写作却给无关棋盘是严重不匹配；选择题应有 options；区域题应有可点击 regions）。
- leakage_triviality_score：5=无答案泄漏且题目非琐碎；1=content/题面直接泄露答案、正确选项、正确答案坐标、或题面无意义。
- layout_score：5=渲染干净；若 SVG 出现本应是线框却被默认黑色填充的黑块/乱画、严重溢出/破损，<3。
- visual_expected：这个领域/这道题是否本应需要视觉或交互画板（true/false）。
- interactive_expected：是否本应允许用户点击/摆子/圈选/画图/选择等交互（true/false）。
- domain_appropriate：当前任务类型/控件对该领域是否基本合适（true/false）。
- overall_pass：是否整体可交付（内容正确 + 控件可用 + 无明显渲染/泄漏问题）。有严重问题必须 false。
- issues：从以下枚举里选所有命中的（数组，可多个）：rendering_broken, control_mismatch, content_mismatch, content_wrong, visual_needed_but_text, answer_leakage, trivial, malformed_ui, broken_layout, look_task_mismatch, domain_bias, other
- primary_cluster：最严重的一类，从 none, rendering_broken, control_mismatch, content_mismatch, content_wrong, visual_needed_but_text, answer_leakage, trivial, malformed_ui, broken_layout, other 里选一个。
- reason：中文≤100字，必须具体（指出是哪个棋子颜色/哪个尺寸/哪句话错了/哪种控件不匹配）。
只输出一个 JSON 对象，不要 markdown：
{"visual_score":1,"content_score":1,"control_fit_score":1,"leakage_triviality_score":1,"layout_score":1,"visual_expected":true,"interactive_expected":true,"domain_appropriate":false,"overall_pass":false,"issues":["other"],"primary_cluster":"other","reason":"..."}`;

function buildPrompt(rec) {
  const r = rec.round || {};
  const c = rec.checks || {};
  const dom = rec.dom || {};
  const doc = (r.doc && typeof r.doc === 'object') ? r.doc : {};
  const control = r.control || {};
  const inter = doc.interaction || {};
  const scene = doc.scene || {};
  const ak = doc.answer_key || {};
  const items = Array.isArray(r.items) ? r.items : [];
  const itemText = rec.item_text || (items[r.item_index] ? items[r.item_index].text : '');
  const llmSummary = (rec.llm_calls || []).map(x => ({
    status: x.status, ms: x.ms, model: x.model,
    prompt_head: String(x.prompt || '').slice(0, 120),
    response_head: String(x.response_content || '').slice(0, 320)
  }));
  const gen = doc.generation || {};
  const summary = {
    domain: rec.name,
    category: rec.category,
    user_ask: rec.ask,
    clarify_goal: rec.clarify && rec.clarify.goal,
    clarify_map: rec.clarify && rec.clarify.map,
    item_index: r.item_index,
    item_text: itemText,
    task: r.task || doc.task,
    control: control,
    look_html: String(r.look_html || '').slice(0, 1500),
    artboard_doc: {
      schema_version: doc.schema_version,
      task: doc.task,
      design: doc.design,
      content: Array.isArray(doc.content) ? doc.content.slice(0, 8) : doc.content,
      scene: scene && scene.kind ? scene : null,
      interaction: inter,
      answer_key: ak,
      verifier: doc.verifier,
      degraded: !!doc.degraded,
      generation: {
        attempts: gen.attempts, repairs: gen.repairs,
        validation_errors: (gen.validation_errors || []).slice(0, 6),
        critic: gen.critic || null,
        fallback_reason: gen.fallback_reason || '',
        tokens: gen.tokens
      }
    },
    rendered_observations: {
      control_type: c.control_type,
      board_w: c.board_w, board_h: c.board_h, board_theme: c.board_theme, board_placement: c.board_placement,
      board_interaction_mode: c.board_interaction_mode,
      board_piece_types: c.board_piece_types,
      board_sides: c.board_sides, board_can_pick_sides: c.board_can_pick_sides,
      board_side_buttons: c.board_side_buttons,
      board_rendered_black: c.board_rendered_black,
      board_rendered_white: c.board_rendered_white,
      board_rendered_pieces: c.board_rendered_pieces,
      board_piece_render_matches: c.board_piece_render_matches,
      board_stones_total: c.board_stones_total,
      board_stones_with_color_field: c.board_stones_with_color_field,
      board_click_targets: c.board_click_targets,
      board_picks_rendered: c.board_picks_rendered,
      region_targets: dom.control && dom.control.regionTargets,
      canvas_dom: dom.control && dom.control.canvasDom,
      options: dom.control && dom.control.opts,
      tbox: dom.control && dom.control.tbox,
      codebox: dom.control && dom.control.codebox,
      doc_content_types: c.doc_content_types,
      look_svg_count: c.look_svg_count,
      look_has_diagram: c.look_has_diagram,
      look_filled_paths_default_black: c.look_filled_paths_default_black,
      look_text_len: c.look_text_len,
      layout_overflow: c.layout_overflow,
      render_check_ok: c.render_check_ok,
      render_check_issues: c.render_check_issues,
      render_check_metrics: c.render_check_metrics,
      interaction: rec.interaction,
      look_visible_text: dom.look && dom.look.text,
      look_shape_summary: (dom.look && dom.look.shapes || []).slice(0, 24)
    },
    deterministic_flags: {
      task_mentions_white_or_black: c.task_mentions_white_or_black,
      task_mentions_stone_color_but_colorless: c.task_mentions_stone_color_but_colorless,
      task_requires_place_side: c.task_requires_place_side,
      board_side_choice_available: c.board_side_choice_available,
      visual_expected_but_text_control: c.visual_expected_but_text_control,
      look_contains_answer_or_options: c.look_contains_answer_or_options,
      look_mentions_answer_like_phrase: c.look_mentions_answer_like_phrase,
      sanitizer_removed_something: c.sanitizer_removed_something,
      render_check_ok: c.render_check_ok,
      doc_present: c.doc_present
    },
    llm_call_summary: llmSummary,
    degraded: { look: r.look_degraded, task: r.task_degraded, any: r.degraded, doc_fallback: c.doc_fallback }
  };
  return SCHEMA_PROMPT + '\n\n=== 待评样本（JSON）===\n' + JSON.stringify(summary, null, 2);
}

async function judgeOne(rec, provider, key) {
  let lastErr = '';
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      let model = MODEL;
      let res;
      try {
        res = await chat(provider, model, buildPrompt(rec), key);
      } catch (e) {
        if (e.status === 404 && model !== provider.model) {
          model = provider.model || 'deepseek-flash';
          res = await chat(provider, model, buildPrompt(rec), key);
        } else throw e;
      }
      const obj = parseJsonObj(res.content);
      if (!obj) { lastErr = 'non-json judge output: ' + String(res.content || '').slice(0, 120); continue; }
      return { id: rec.id, name: rec.name, category: rec.category, judge_ok: true, judge_model: model, judge_usage: res.usage, ...obj };
    } catch (e) {
      lastErr = String(e && e.message || e);
      await new Promise(r => setTimeout(r, 500));
    }
  }
  return { id: rec.id, name: rec.name, category: rec.category, judge_ok: false, judge_error: scrub(lastErr, key) };
}

async function main() {
  const provider = loadSettings();
  const key = String(provider.api_key);
  const recs = fs.readFileSync(RECORDS, 'utf8').trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x));
  console.log(`[judge] ${recs.length} records; model=${MODEL} concurrency=${CONCURRENCY}`);
  const out = [];
  let idx = 0;
  async function worker() {
    while (true) {
      const i = idx++;
      if (i >= recs.length) return;
      const j = await judgeOne(recs[i], provider, key);
      out[i] = j;
      console.log(`[judge] ${i + 1}/${recs.length} ${recs[i].id} ${j.judge_ok ? `${j.overall_pass ? 'PASS' : 'FAIL'} ${j.primary_cluster}` : 'ERR ' + j.judge_error}`);
    }
  }
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, recs.length) }, () => worker()));
  fs.mkdirSync(path.dirname(OUT), { recursive: true });
  fs.writeFileSync(OUT, out.map(x => JSON.stringify(x)).join('\n') + '\n');
  const ok = out.filter(x => x.judge_ok);
  console.log(`[judge] done; ok=${ok.length} pass=${ok.filter(x => x.overall_pass).length} fail=${ok.filter(x => !x.overall_pass).length} -> ${OUT}`);
}
main().catch(e => { console.error(e); process.exitCode = 1; });
