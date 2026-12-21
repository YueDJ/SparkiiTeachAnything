//! Batch-5 真机真 key 验收：真实 DeepSeek 端到端测试（默认 ignored）。
//!
//! 运行：在 forge-app/src-tauri 下设置 FORGE_API_KEY 后执行
//!   cargo test --bin forge deepseek_live_validation -- --ignored --nocapture
//! 密钥只从环境变量读取，绝不写入日志/报告/测试输出；所有状态写入临时隔离目录。
//! 可用 FORGE_BASE_URL / FORGE_MODEL / FORGE_QUALITY_MODEL 覆盖模型设置。

use std::time::Instant;

use serde_json::{json, Value};
use tauri::async_runtime::block_on;

use crate::cancel::CancelToken;
use crate::{coach, commands, llm, report, state, verifier};

struct Harness {
    results: Vec<(String, bool, String)>,
    key: String,
}

impl Harness {
    fn new(key: String) -> Self {
        Harness {
            results: Vec::new(),
            key,
        }
    }
    fn redact(&self, s: &str) -> String {
        let mut out = s.replace(&self.key, "[REDACTED]");
        // 兜底：任何形如 sk-xxxx 的串都脱敏，避免未知密钥泄漏。
        let mut clean = String::new();
        let mut chars = out.chars().peekable();
        while let Some(c) = chars.next() {
            if c == 's' && chars.peek() == Some(&'k') {
                clean.push(c);
                clean.push(chars.next().unwrap());
                if chars.peek() == Some(&'-') {
                    clean.push(chars.next().unwrap());
                    let mut consumed = String::new();
                    while let Some(&n) = chars.peek() {
                        if n.is_ascii_alphanumeric() || n == '_' || n == '-' {
                            chars.next();
                            consumed.push(n);
                        } else {
                            break;
                        }
                    }
                    if consumed.len() >= 8 {
                        clean.push_str("[REDACTED]");
                    } else {
                        clean.push_str(&consumed);
                    }
                }
            } else {
                clean.push(c);
            }
        }
        out = clean;
        out
    }
    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        let d = self.redact(detail);
        println!("LIVE {} {} | {}", if ok { "PASS" } else { "FAIL" }, name, d);
        self.results.push((name.to_string(), ok, d));
    }
    fn info(&self, name: &str, detail: &str) {
        println!("LIVE INFO {} | {}", name, self.redact(detail));
    }
    fn failed(&self) -> Vec<String> {
        self.results
            .iter()
            .filter(|r| !r.1)
            .map(|r| format!("{} ({})", r.0, r.2))
            .collect()
    }
}

fn sentence_count(s: &str) -> usize {
    s.chars()
        .filter(|c| matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';'))
        .count()
}

fn control_desc(c: &Value) -> String {
    let kind = c.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "board" => format!(
            "board size={} multi={} stones={} answer={}",
            c.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
            c.get("multi").and_then(|x| x.as_bool()).unwrap_or(false),
            c.get("stones").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            c.get("answer").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0)
        ),
        "choice" => format!(
            "choice options={} answer_present={}",
            c.get("options").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0),
            c.get("answer").and_then(|x| x.as_str()).map(|x| !x.trim().is_empty()).unwrap_or(false)
        ),
        "text" => "text".into(),
        other => format!("unknown({})", other),
    }
}

fn answer_text(c: &Value) -> String {
    let kind = c.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "board" => {
            let size = c.get("size").and_then(|x| x.as_u64()).unwrap_or(5);
            let mut pts = Vec::new();
            if let Some(arr) = c.get("answer").and_then(|x| x.as_array()) {
                for p in arr {
                    if let Some(a) = p.as_array() {
                        if let (Some(r), Some(col)) = (
                            a.first().and_then(|x| x.as_u64()),
                            a.get(1).and_then(|x| x.as_u64()),
                        ) {
                            if col < 26 && r < size && col < size {
                                pts.push(format!("{}{}", (b'A' + col as u8) as char, r + 1));
                            }
                        }
                    }
                }
            }
            if pts.is_empty() {
                "A1".into()
            } else {
                // 故意漏掉最后一个点，制造可判定的“未全对”作答。
                if pts.len() > 1 {
                    pts[..pts.len() - 1].join(" ")
                } else {
                    "A1".into()
                }
            }
        }
        "choice" => c
            .get("options")
            .and_then(|x| x.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
            .unwrap_or("我选第一个")
            .to_string(),
        _ => "我会先做一版最小的，再对照要求检查一处。".into(),
    }
}

#[test]
#[ignore]
fn deepseek_live_validation() {
    let key = match std::env::var("FORGE_API_KEY") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => {
            println!("LIVE SKIP: FORGE_API_KEY 未设置");
            return;
        }
    };
    let base = std::env::var("FORGE_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state::DEFAULT_BASE_URL.to_string());
    let model = std::env::var("FORGE_MODEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state::DEFAULT_MODEL.to_string());
    let quality = std::env::var("FORGE_QUALITY_MODEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| model.clone());

    // 隔离数据目录，避免触碰真实用户数据。
    let dir = std::env::temp_dir().join(format!(
        "sparky-live-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    state::init(dir.clone());

    let mut h = Harness::new(key.clone());
    h.info("isolated data dir", &dir.to_string_lossy());
    h.info(
        "provider",
        &format!("base={} model={} quality_model={}", base, model, quality),
    );

    // 通过真实 settings 路径保存 provider（隔离目录内），供 test_connection 使用。
    let saved = state::upsert_provider(
        None,
        "DeepSeek",
        &base,
        &model,
        &quality,
        Some(&key),
        false,
        true,
    )
    .expect("隔离 settings 写入失败");
    let provider_id = saved.active_provider_id.clone();
    let p = state::settings()
        .active_provider()
        .cloned()
        .expect("应能读回刚保存的 provider");

    // ---------------------------------------------------------------- 1) test_connection / 模型名接受度
    let t0 = Instant::now();
    let ping = block_on(commands::test_connection(None, None, None, None, Some(provider_id.clone())));
    let ping_ms = t0.elapsed().as_millis() as u64;
    h.check(
        "test_connection(saved provider)",
        ping.ok && ping.main_ok && ping.quality_ok && ping.message.contains("已连通"),
        &format!(
            "ok={} main={} quality={} ms={} msg={} main_msg={} quality_msg={}",
            ping.ok,
            ping.main_ok,
            ping.quality_ok,
            ping_ms,
            ping.message,
            ping.main_message,
            ping.quality_message
        ),
    );
    let ping_form = block_on(commands::test_connection(
        Some(key.clone()),
        Some(base.clone()),
        Some(model.clone()),
        Some(quality.clone()),
        None,
    ));
    h.check(
        "test_connection(unsaved form values)",
        ping_form.ok,
        &format!("ok={} msg={}", ping_form.ok, ping_form.message),
    );

    // 模型名接受度探测：主模型/质量模型必须通过；官方提示质量模型仅作观察。
    let mut probed: Vec<String> = Vec::new();
    for m in [model.as_str(), quality.as_str(), state::QUALITY_MODEL_HINT] {
        if probed.iter().any(|x| x == m) {
            continue;
        }
        probed.push(m.to_string());
        let token = CancelToken::new();
        let t = Instant::now();
        let r = block_on(llm::ping_model(&p, m, &token));
        let ms = t.elapsed().as_millis() as u64;
        match r {
            Ok((ms_model, reply)) => {
                h.info(
                    &format!("model acceptance [{}]", m),
                    &format!("accepted ok reply={} ping={}ms total={}ms", reply, ms_model, ms),
                );
                if m == model || m == quality {
                    h.check(
                        &format!("model accepted [{}]", m),
                        true,
                        &format!("reply={} {}ms", reply, ms),
                    );
                }
            }
            Err(e) => {
                h.info(
                    &format!("model acceptance [{}]", m),
                    &format!("REJECTED by endpoint: {}", e.summary()),
                );
                if m == model || m == quality {
                    h.check(
                        &format!("model accepted [{}]", m),
                        false,
                        &format!("{}", e.summary()),
                    );
                } else {
                    h.check(
                        &format!("suggested QUALITY_MODEL_HINT accepted [{}]", m),
                        false,
                        &format!("{}", e.summary()),
                    );
                }
            }
        }
    }

    // ---------------------------------------------------------------- 2) 两个领域的完整链路
    let domains: [(&str, bool); 2] = [("想学围棋", true), ("想学 AI Agent", false)];
    let mut report_direction = String::new();
    let mut report_goal = String::new();
    let mut control_types = Vec::new();

    for (idx, (input, expect_board)) in domains.into_iter().enumerate() {
        let cancel = CancelToken::new();
        let tag = format!("domain{}[{}]", idx + 1, input);

        // clarify（地图生成）
        let t0 = Instant::now();
        let cr = block_on(llm::clarify(input, &p));
        let clarify_ms = t0.elapsed().as_millis() as u64;
        match cr {
            Ok(r) => {
                let fb_goal = r.clarify.goal.contains("能独立把「");
                h.check(
                    &format!("{} clarify (map generation)", tag),
                    !r.degraded
                        && r.tokens > 0
                        && r.clarify.map.len() >= 6
                        && r.clarify.map.len() <= 12
                        && !r.clarify.goal.trim().is_empty()
                        && !r.clarify.reply.trim().is_empty()
                        && !r.clarify.sections.is_empty()
                        && !r.clarify.suggested_name.trim().is_empty()
                        && !fb_goal,
                    &format!(
                        "{}ms tokens={} degraded={} goal={} map_len={} suggested={} sections={} err={}",
                        clarify_ms,
                        r.tokens,
                        r.degraded,
                        r.clarify.goal,
                        r.clarify.map.len(),
                        r.clarify.suggested_name,
                        r.clarify.sections.len(),
                        r.error
                    ),
                );
                let direction = format!("{}-live", r.clarify.suggested_name.trim());
                let direction = if direction.trim() == "-live" {
                    format!("方向{}-live", idx + 1)
                } else {
                    direction
                };
                let goal = r.clarify.goal.clone();
                let map = r.clarify.map.clone();
                if state::ensure_direction(&direction, &goal, &map).is_err() {
                    h.check(&format!("{} ensure_direction", tag), false, "写入方向失败");
                    continue;
                }
                state::set_current(&direction);

                // 选择练习题：围棋挑带棋/标出/星位的项，知识领域取第 1 项。
                let item = if expect_board {
                    map.iter()
                        .find(|m| {
                            m.contains("星位") || m.contains("标出") || m.contains("棋盘") || m.contains("落子")
                        })
                        .cloned()
                        .unwrap_or_else(|| map[0].clone())
                } else {
                    map[0].clone()
                };
                h.info(&format!("{} item", tag), &item);

                // get_round 等价路径：look_html + task + control
                let t0 = Instant::now();
                let rr = block_on(llm::make_round_cancellable_with_context(
                    &goal, &item, "", "", &p, &cancel,
                ));
                let round_ms = t0.elapsed().as_millis() as u64;
                let rr = match rr {
                    Ok(v) => v,
                    Err(e) => {
                        h.check(
                            &format!("{} get_round", tag),
                            false,
                            &format!("Err {}", e.summary()),
                        );
                        continue;
                    }
                };
                let ctype = rr
                    .spec
                    .control
                    .get("type")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                control_types.push(ctype.clone());
                let html_ok = rr.spec.look_html.contains('<') && rr.spec.look_html.trim().len() > 20;
                let fallback_marker = rr.spec.look_html.contains("下图是这一轮的顺序");
                let type_ok = matches!(ctype.as_str(), "text" | "choice" | "board");
                let board_ok = !expect_board || (ctype == "board" && {
                    let sz = rr.spec.control.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
                    [5, 9, 13, 19].contains(&sz)
                });
                h.check(
                    &format!("{} get_round (look_html+task+control)", tag),
                    !rr.look_degraded
                        && !rr.task_degraded
                        && rr.tokens > 0
                        && html_ok
                        && !fallback_marker
                        && !rr.spec.task.trim().is_empty()
                        && rr.spec.task.chars().count() <= 200
                        && type_ok
                        && board_ok,
                    &format!(
                        "{}ms tokens={} look_len={} look_degraded={} task_degraded={} task={} control=[{}] err={}",
                        round_ms,
                        rr.tokens,
                        rr.spec.look_html.len(),
                        rr.look_degraded,
                        rr.task_degraded,
                        rr.spec.task,
                        control_desc(&rr.spec.control),
                        rr.error
                    ),
                );
                if expect_board && ctype != "board" {
                    h.check(
                        &format!("{} board control for board domain", tag),
                        false,
                        &format!("expected board, got {}", control_desc(&rr.spec.control)),
                    );
                }

                // 把本轮写入 pending，后续 submit_core/regenerate_review_core 走真实命令路径。
                let pending = state::PendingRound {
                    direction: direction.clone(),
                    item_index: 0,
                    task: rr.spec.task.clone(),
                    look_html: rr.spec.look_html.clone(),
                    control: rr.spec.control.clone(),
                    look_degraded: rr.look_degraded,
                    task_degraded: rr.task_degraded,
                    degraded: rr.degraded(),
                    error: rr.error.clone(),
                    policy_version: coach::SCAFFOLD_POLICY_VERSION.to_string(),
                    hint_budget: coach::DEFAULT_HINT_BUDGET,
                    item_state: " ".into(),
                    feedback_tier: coach::FEEDBACK_TIER_STANDARD.into(),
                    ..Default::default()
                };
                if let Err(e) = state::save_pending(&pending) {
                    h.check(&format!("{} save pending", tag), false, &e);
                }

                // request_hint：1 级、2 级；防泄漏与逐级预算硬控
                let policy = coach::policy_for_state(" ");
                let mut delivered: Vec<coach::HintEntry> = Vec::new();
                let mut hint_texts: Vec<String> = Vec::new();
                for level in [1u32, 2u32] {
                    let guard = coach::validate_hint_request_for(&policy, level, &delivered, false);
                    let t0 = Instant::now();
                    let out = match block_on(coach::generate_hint_with_policy(
                        &goal,
                        &rr.spec.task,
                        level,
                        &rr.spec.control,
                        &p,
                        &cancel,
                        &policy,
                    )) {
                        Ok(o) => o,
                        Err(e) => {
                            h.check(
                                &format!("{} hint level {}", tag, level),
                                false,
                                &format!("Err {}", e.summary()),
                            );
                            continue;
                        }
                    };
                    let ms = t0.elapsed().as_millis() as u64;
                    let leaked = llm::leak_check_text(&out.text, &rr.spec.control, None);
                    let chars = out.text.chars().count();
                    h.check(
                        &format!("{} hint level {} (leak check)", tag, level),
                        guard.is_ok()
                            && out.tokens > 0
                            && !out.offline
                            && !out.leak_filtered
                            && !leaked
                            && !out.text.trim().is_empty()
                            && chars <= coach::MAX_HINT_CHARS,
                        &format!(
                            "{}ms tokens={} source={} leak_filtered={} leaked_now={} chars={} text={} err={}",
                            ms,
                            out.tokens,
                            out.source,
                            out.leak_filtered,
                            leaked,
                            chars,
                            out.text,
                            out.error
                        ),
                    );
                    hint_texts.push(out.text.clone());
                    delivered.push(coach::HintEntry {
                        level,
                        text: out.text,
                        source: out.source,
                        offline: out.offline,
                        leak_filtered: out.leak_filtered,
                    });
                }
                h.check(
                    &format!("{} hint level 2 differs from level 1", tag),
                    hint_texts.len() == 2 && hint_texts[0] != hint_texts[1],
                    &format!("l1={} | l2={}", hint_texts.first().cloned().unwrap_or_default(), hint_texts.get(1).cloned().unwrap_or_default()),
                );
                let reject3 = coach::validate_hint_request_for(&policy, 3, &delivered, false);
                h.check(
                    &format!("{} hint budget rejects level 3", tag),
                    reject3.is_err(),
                    &format!("{:?}", reject3.err()),
                );

                // submit_round（真实命令核心）：棋盘走本地 verifier + LLM 解释；文本走 LLM 判定
                let did = answer_text(&rr.spec.control);
                let local_expected = verifier::verify(&rr.spec.control, &did).map(|v| v.passed);
                let t0 = Instant::now();
                let token = CancelToken::new();
                let fb = block_on(commands::submit_core(
                    &direction,
                    &rr.spec.task,
                    &did,
                    "",
                    Some(rr.spec.control.clone()),
                    &token,
                ));
                let submit_ms = t0.elapsed().as_millis() as u64;
                match fb {
                    Ok(v) => {
                        let local_ok = match local_expected {
                            Some(exp) => v.passed == exp && v.verdict.contains("本地判定"),
                            None => true,
                        };
                        let attribution_ok = if local_expected.is_some() {
                            // 模型仍应返回结构化归因；即使降级也不改变本地 passed。
                            v.attribution == "structured" || v.attribution == "unavailable"
                        } else {
                            v.attribution == "structured"
                        };
                        let caps_ok = v.feedback.chars().count() <= llm::MAX_FEEDBACK_CHARS
                            && v.error_point.chars().count() <= llm::MAX_ERROR_POINT_CHARS
                            && v.next_focus.chars().count() <= llm::MAX_NEXT_FOCUS_CHARS
                            && v.misconception.chars().count() <= state::MAX_TAG_CHARS;
                        h.check(
                            &format!("{} submit_round (judge-v4 + verifier)", tag),
                            v.status == "ok"
                                && !v.degraded
                                && !v.feedback.trim().is_empty()
                                && local_ok
                                && caps_ok
                                && v.judge_failed == false,
                            &format!(
                                "{}ms passed={} local_expected={:?} verifier={} verdict={} attribution={} attr=({}/{}/{}) feedback_len={} feedback={} err={}",
                                submit_ms,
                                v.passed,
                                local_expected,
                                v.verifier,
                                v.verdict,
                                v.attribution,
                                v.error_point,
                                v.misconception,
                                v.next_focus,
                                v.feedback.chars().count(),
                                v.feedback,
                                v.error
                            ),
                        );
                        h.check(
                            &format!("{} structured judge attribution", tag),
                            v.attribution == "structured" && attribution_ok,
                            &format!(
                                "attribution={} misconception={} error_point={} next_focus={}",
                                v.attribution, v.misconception, v.error_point, v.next_focus
                            ),
                        );
                        // 判后复盘：先直接调用生成，再走命令核心 regenerate_review_core
                        let judged = coach::JudgedRound {
                            direction: direction.clone(),
                            goal: goal.clone(),
                            task: rr.spec.task.clone(),
                            did: did.clone(),
                            feedback: v.feedback.clone(),
                            verdict: v.verdict.clone(),
                            passed: v.passed,
                            verifier: v.verifier.clone(),
                            control: rr.spec.control.clone(),
                            hint_count: 2,
                        };
                        let t0 = Instant::now();
                        match block_on(coach::generate_review(&judged, &p, &token)) {
                            Ok(rv) => {
                                let ms = t0.elapsed().as_millis() as u64;
                                h.check(
                                    &format!("{} generate_review", tag),
                                    rv.tokens > 0
                                        && !rv.offline
                                        && rv.source == "model"
                                        && !rv.text.trim().is_empty()
                                        && rv.text.chars().count() <= coach::MAX_REVIEW_CHARS,
                                    &format!(
                                        "{}ms tokens={} source={} chars={} text={} err={}",
                                        ms,
                                        rv.tokens,
                                        rv.source,
                                        rv.text.chars().count(),
                                        rv.text,
                                        rv.error
                                    ),
                                );
                            }
                            Err(e) => h.check(
                                &format!("{} generate_review", tag),
                                false,
                                &format!("Err {}", e.summary()),
                            ),
                        }
                        let t0 = Instant::now();
                        match block_on(commands::regenerate_review_core(&direction, &rr.spec.task, &token)) {
                            Ok(rv) => {
                                let ms = t0.elapsed().as_millis() as u64;
                                h.check(
                                    &format!("{} regenerate_review (command core)", tag),
                                    rv.regenerated
                                        && !rv.kept_previous
                                        && !rv.offline
                                        && !rv.degraded
                                        && rv.source == "model"
                                        && !rv.text.trim().is_empty()
                                        && rv.text.chars().count() <= coach::MAX_REVIEW_CHARS,
                                    &format!(
                                        "{}ms source={} regenerated={} kept_previous={} chars={} text={} err={} regen_err={}",
                                        ms,
                                        rv.source,
                                        rv.regenerated,
                                        rv.kept_previous,
                                        rv.text.chars().count(),
                                        rv.text,
                                        rv.error,
                                        rv.regenerate_error
                                    ),
                                );
                            }
                            Err(e) => h.check(
                                &format!("{} regenerate_review (command core)", tag),
                                false,
                                &format!("Err {}", e),
                            ),
                        }
                    }
                    Err(e) => {
                        h.check(&format!("{} submit_round", tag), false, &format!("Err {}", e));
                    }
                }

                // 变式轮（task-v4 + 本地去重）
                let vi = llm::VariantInput {
                    kind: state::ROUND_KIND_RETRY.to_string(),
                    previous_task: rr.spec.task.clone(),
                    previous_did: did.clone(),
                    previous_control: state::control_summary(&rr.spec.control),
                };
                let t0 = Instant::now();
                match block_on(llm::make_round_cancellable_with_variant(
                    &goal,
                    &item,
                    "",
                    "",
                    Some(&vi),
                    &p,
                    &cancel,
                )) {
                    Ok(vr) => {
                        let ms = t0.elapsed().as_millis() as u64;
                        let dup = llm::is_duplicate_variant(
                            &vi.previous_task,
                            &vi.previous_control,
                            &vr.spec.task,
                            &vr.spec.control,
                        );
                        let valid_ctrl = matches!(
                            vr.spec.control.get("type").and_then(|x| x.as_str()),
                            Some("text") | Some("choice") | Some("board")
                        );
                        h.check(
                            &format!("{} variant round (dedupe + task-v4)", tag),
                            vr.tokens > 0
                                && !vr.degraded()
                                && !vr.spec.task.trim().is_empty()
                                && valid_ctrl
                                && matches!(vr.variant.as_str(), "model" | "retried")
                                && !dup,
                            &format!(
                                "{}ms tokens={} variant={} note={} dup={} task={} control=[{}] err={}",
                                ms,
                                vr.tokens,
                                vr.variant,
                                vr.variant_note,
                                dup,
                                vr.spec.task,
                                control_desc(&vr.spec.control),
                                vr.error
                            ),
                        );
                        if vr.variant == state::VARIANT_FALLBACK {
                            h.check(
                                &format!("{} variant not fallback", tag),
                                false,
                                &vr.variant_note,
                            );
                        }
                        let dup_local = llm::is_duplicate_variant(
                            &vr.spec.task,
                            &state::control_summary(&vr.spec.control),
                            &vr.spec.task,
                            &vr.spec.control,
                        );
                        h.check(
                            &format!("{} local duplicate detector catches identical task", tag),
                            dup_local,
                            &format!("dup_local={}", dup_local),
                        );
                    }
                    Err(e) => h.check(
                        &format!("{} variant round", tag),
                        false,
                        &format!("Err {}", e.summary()),
                    ),
                }

                // 选择题 verifier 专项（仅在知识领域做一次真实 LLM 调用，验证本地优先）
                if !expect_board {
                    let choice_control = json!({
                        "type": "choice",
                        "options": ["先写最小可运行版本", "直接追求完美", "跳过验证"],
                        "answer": "先写最小可运行版本"
                    });
                    let choice_did = "直接追求完美";
                    let local = verifier::verify(&choice_control, choice_did);
                    h.check(
                        &format!("{} choice local verifier", tag),
                        local.as_ref().map(|x| !x.passed && x.verifier == verifier::VERIFIER_CHOICE).unwrap_or(false),
                        &format!("{:?}", local),
                    );
                    let hint = llm::LocalVerdictHint {
                        passed: false,
                        reason: "选错了：你选 直接追求完美，应为 先写最小可运行版本".into(),
                        verifier: verifier::VERIFIER_CHOICE.into(),
                    };
                    let t0 = Instant::now();
                    match block_on(llm::judge_cancellable_with_style(
                        &goal,
                        "下面哪一项最符合 AI Agent 的第一步？",
                        choice_did,
                        "",
                        &p,
                        Some(&hint),
                        llm::FeedbackStyle::standard(),
                        &CancelToken::new(),
                    )) {
                        Ok(jr) => {
                            let ms = t0.elapsed().as_millis() as u64;
                            h.check(
                                &format!("{} judge verifier precedence (choice retry)", tag),
                                jr.tokens > 0
                                    && !jr.judge.passed
                                    && jr.judge.feedback.chars().count() <= llm::MAX_FEEDBACK_CHARS
                                    && !jr.judge.feedback.trim().is_empty(),
                                &format!(
                                    "{}ms tokens={} passed={} attribution={} chars={} feedback={}",
                                    ms,
                                    jr.tokens,
                                    jr.judge.passed,
                                    jr.judge.attribution,
                                    jr.judge.feedback.chars().count(),
                                    jr.judge.feedback
                                ),
                            );
                        }
                        Err(e) => h.check(
                            &format!("{} judge verifier precedence (choice retry)", tag),
                            false,
                            &format!("Err {}", e.summary()),
                        ),
                    }
                }

                // 结构化 judge 专项：无本地判定 + 本地 pass/retry 优先级 + concise 上限
                let judge_task = if expect_board {
                    rr.spec.task.clone()
                } else {
                    "用一句话说明你会怎样开始一个小任务。".into()
                };
                let judge_did = if expect_board {
                    "我标了 D4 和 D10 两个点。".to_string()
                } else {
                    "我会先写清楚目标，再做一个最小版本。".to_string()
                };
                let t0 = Instant::now();
                match block_on(llm::judge(&goal, &judge_task, &judge_did, "", &p, None)) {
                    Ok(jr) => {
                        let ms = t0.elapsed().as_millis() as u64;
                        let chars = jr.judge.feedback.chars().count();
                        let sents = sentence_count(&jr.judge.feedback);
                        h.check(
                            &format!("{} judge-v4 structured JSON", tag),
                            jr.tokens > 0
                                && !jr.judge.feedback.trim().is_empty()
                                && chars <= llm::MAX_FEEDBACK_CHARS
                                && sents <= llm::MAX_FEEDBACK_SENTENCES_STANDARD
                                && jr.judge.attribution == llm::ATTRIBUTION_STRUCTURED
                                && jr.judge.error_point.chars().count() <= llm::MAX_ERROR_POINT_CHARS
                                && jr.judge.next_focus.chars().count() <= llm::MAX_NEXT_FOCUS_CHARS
                                && jr.judge.misconception.chars().count() <= state::MAX_TAG_CHARS,
                            &format!(
                                "{}ms tokens={} passed={} attribution={} chars={} sents={} ep=[{}] mc=[{}] nf=[{}] feedback={}",
                                ms,
                                jr.tokens,
                                jr.judge.passed,
                                jr.judge.attribution,
                                chars,
                                sents,
                                jr.judge.error_point,
                                jr.judge.misconception,
                                jr.judge.next_focus,
                                jr.judge.feedback
                            ),
                        );
                    }
                    Err(e) => h.check(
                        &format!("{} judge-v4 structured JSON", tag),
                        false,
                        &format!("Err {}", e.summary()),
                    ),
                }
                let local_retry = llm::LocalVerdictHint {
                    passed: false,
                    reason: "本地判定测试：未通过".into(),
                    verifier: "board-v1".into(),
                };
                match block_on(llm::judge_cancellable_with_style(
                    &goal,
                    &judge_task,
                    &judge_did,
                    "",
                    &p,
                    Some(&local_retry),
                    llm::FeedbackStyle::standard(),
                    &CancelToken::new(),
                )) {
                    Ok(jr) => h.check(
                        &format!("{} judge local retry precedence", tag),
                        !jr.judge.passed && jr.tokens > 0,
                        &format!(
                            "passed={} attribution={} feedback={}",
                            jr.judge.passed, jr.judge.attribution, jr.judge.feedback
                        ),
                    ),
                    Err(e) => h.check(
                        &format!("{} judge local retry precedence", tag),
                        false,
                        &format!("Err {}", e.summary()),
                    ),
                }
                let local_pass = llm::LocalVerdictHint {
                    passed: true,
                    reason: "本地判定测试：通过".into(),
                    verifier: "choice-v1".into(),
                };
                match block_on(llm::judge_cancellable_with_style(
                    &goal,
                    &judge_task,
                    &judge_did,
                    "",
                    &p,
                    Some(&local_pass),
                    llm::FeedbackStyle::concise(),
                    &CancelToken::new(),
                )) {
                    Ok(jr) => {
                        let chars = jr.judge.feedback.chars().count();
                        let sents = sentence_count(&jr.judge.feedback);
                        h.check(
                            &format!("{} judge local pass + concise cap", tag),
                            jr.judge.passed
                                && jr.tokens > 0
                                && chars <= llm::MAX_FEEDBACK_CHARS_CONCISE
                                && sents <= llm::MAX_FEEDBACK_SENTENCES_CONCISE,
                            &format!(
                                "passed={} attribution={} chars={} sents={} feedback={}",
                                jr.judge.passed, jr.judge.attribution, chars, sents, jr.judge.feedback
                            ),
                        );
                    }
                    Err(e) => h.check(
                        &format!("{} judge local pass + concise cap", tag),
                        false,
                        &format!("Err {}", e.summary()),
                    ),
                }

                if report_direction.is_empty() {
                    report_direction = direction.clone();
                    report_goal = goal.clone();
                }
            }
            Err(e) => h.check(
                &format!("{} clarify", tag),
                false,
                &format!("{}ms Err {}", clarify_ms, e.summary()),
            ),
        }
    }
    h.info("control types seen", &control_types.join(","));

    // ---------------------------------------------------------------- 3) 报告：模型润色 + 本地模板
    if !report_direction.is_empty() {
        let cancel = CancelToken::new();
        let t0 = Instant::now();
        match block_on(report::generate_report(&report_direction, &p, &cancel)) {
            Ok(out) => {
                let ms = t0.elapsed().as_millis() as u64;
                let md = &out.view.markdown;
                h.check(
                    "report report-v1 model polish",
                    out.tokens > 0
                        && out.view.polished
                        && out.view.label == report::REPORT_TYPE_POLISHED
                        && !out.view.degraded
                        && out.view.error.trim().is_empty()
                        && md.contains("## 六、模型润色")
                        && md.contains("## 一、")
                        && !md.contains("模型润色未生成"),
                    &format!(
                        "{}ms tokens={} label={} polished={} offline={} degraded={} error={} md_len={}",
                        ms,
                        out.tokens,
                        out.view.label,
                        out.view.polished,
                        out.view.offline,
                        out.view.degraded,
                        out.view.error,
                        md.chars().count()
                    ),
                );
                let loaded = report::load_report(&report_direction);
                h.check(
                    "report persisted & reloadable",
                    loaded
                        .as_ref()
                        .map(|v| v.polished && v.markdown == out.view.markdown && v.prompt_version == "report-v1")
                        .unwrap_or(false),
                    &format!("dir={} loaded={}", report_direction, loaded.is_some()),
                );
                // 报告文件不得包含 API key。
                let report_text = state::report_path(&report_direction)
                    .and_then(|path| std::fs::read_to_string(path).ok())
                    .unwrap_or_default();
                h.check(
                    "report file redacts key",
                    !report_text.contains(&key),
                    "key absent in report markdown",
                );
            }
            Err(e) => h.check(
                "report report-v1 model polish",
                false,
                &format!("Err {} (goal={})", e, report_goal),
            ),
        }

        // 本地模板（未配置模型路径）
        let offline = state::ProviderConfig {
            id: "offline".into(),
            name: "offline".into(),
            base_url: state::DEFAULT_BASE_URL.into(),
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::DEFAULT_MODEL.into(),
            api_key: String::new(),
        };
        let t0 = Instant::now();
        match block_on(report::generate_report(&report_direction, &offline, &CancelToken::new())) {
            Ok(out) => {
                let ms = t0.elapsed().as_millis() as u64;
                h.check(
                    "report local template (no key)",
                    out.tokens == 0
                        && out.view.offline
                        && !out.view.polished
                        && out.view.label == report::REPORT_TYPE_LOCAL
                        && out.view.markdown.contains("未生成（未配置模型）")
                        && out.view.markdown.contains("## 一、"),
                    &format!(
                        "{}ms tokens={} label={} offline={} error={}",
                        ms, out.tokens, out.view.label, out.view.offline, out.view.error
                    ),
                );
            }
            Err(e) => h.check("report local template (no key)", false, &format!("Err {}", e)),
        }
    } else {
        h.check("report stages", false, "没有成功创建方向");
    }

    // ---------------------------------------------------------------- 4) trace/usage/redaction 核对
    let trace_text = std::fs::read_to_string(dir.join("trace.jsonl")).unwrap_or_default();
    let mut trace_tokens = 0u64;
    let mut trace_models: Vec<String> = Vec::new();
    let mut trace_prompts: Vec<String> = Vec::new();
    let mut trace_lines = 0usize;
    for line in trace_text.lines() {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            trace_lines += 1;
            trace_tokens += v.get("tokens").and_then(|x| x.as_u64()).unwrap_or(0);
            if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                if !m.trim().is_empty() && !trace_models.iter().any(|x| x == m) {
                    trace_models.push(m.to_string());
                }
            }
            if let Some(pv) = v.get("prompt_version").and_then(|x| x.as_str()) {
                if !pv.trim().is_empty() && !trace_prompts.iter().any(|x| x == pv) {
                    trace_prompts.push(pv.to_string());
                }
            }
            println!(
                "LIVE TRACE {} result={} tokens={} ms={} model={} prompt={} error={}",
                v.get("stage").and_then(|x| x.as_str()).unwrap_or(""),
                v.get("result").and_then(|x| x.as_str()).unwrap_or(""),
                v.get("tokens").and_then(|x| x.as_u64()).unwrap_or(0),
                v.get("duration_ms").and_then(|x| x.as_u64()).unwrap_or(0),
                v.get("model").and_then(|x| x.as_str()).unwrap_or(""),
                v.get("prompt_version").and_then(|x| x.as_str()).unwrap_or(""),
                v.get("error").and_then(|x| x.as_str()).unwrap_or(""),
            );
        }
    }
    h.check(
        "trace records real model names, prompt versions and token usage",
        trace_lines > 0
            && trace_tokens > 0
            && trace_prompts.iter().any(|x| x == "judge-v4")
            && trace_prompts.iter().any(|x| x == "report-v1")
            && trace_prompts.iter().any(|x| x == "task-v4")
            && trace_models.iter().all(|m| m == &p.model || m == &p.quality_model),
        &format!(
            "lines={} total_tokens={} models={} prompts={}",
            trace_lines,
            trace_tokens,
            trace_models.join(","),
            trace_prompts.join(",")
        ),
    );
    h.check(
        "trace/usage/logs/settings-export never contain key",
        !trace_text.contains(&key)
            && !std::fs::read_to_string(dir.join("usage.json"))
                .unwrap_or_default()
                .contains(&key)
            && dir
                .join("logs")
                .read_dir()
                .map(|rd| {
                    rd.flatten().all(|e| {
                        std::fs::read_to_string(e.path())
                            .map(|t| !t.contains(&key))
                            .unwrap_or(true)
                    })
                })
                .unwrap_or(true),
        "redaction scan on isolated data dir",
    );
    let export_ok = state::export_entries()
        .map(|entries| {
            let bytes = crate::zipmini::write_zip(&entries).unwrap_or_default();
            !String::from_utf8_lossy(&bytes).contains(&key)
        })
        .unwrap_or(false);
    h.check("export zip redacts key", export_ok, "key absent in export zip");

    // ---------------------------------------------------------------- 汇总
    let passed = h.results.iter().filter(|r| r.1).count();
    let failed = h.failed();
    println!(
        "LIVE SUMMARY: {}/{} checks passed, {} failed",
        passed,
        h.results.len(),
        failed.len()
    );
    if !failed.is_empty() {
        for f in &failed {
            println!("LIVE FAILED: {}", h.redact(f));
        }
        panic!("live validation failures: {}", failed.len());
    }
    // 清理隔离目录（保留失败时便于排查；这里成功才删）。
    let _ = std::fs::remove_dir_all(&dir);
}
