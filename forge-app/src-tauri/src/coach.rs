//! D1 教练深度：作答前逐级提示（最多 2 级/题）与判后复盘讲解。
//! 预算、逐级顺序、提交前后限制和防泄漏全部由本地代码硬控，模型只负责生成正文。

use std::time::Instant;

use serde_json::Value;

use crate::cancel::CancelToken;
use crate::llm::{self, LlmError};
use crate::state::{self, ProviderConfig};

/// D5 脚手架渐隐策略版本：所有预算/反馈简洁度都由本地 Rust 规则硬控，模型无权修改。
pub const SCAFFOLD_POLICY_VERSION: &str = "scaffold-v1";
/// 兼容旧常量：未学习/在学项默认 2 级提示上限（实际预算看 ScaffoldPolicy）。
pub const MAX_HINT_LEVELS: u32 = 2;
pub const DEFAULT_HINT_BUDGET: u32 = 2;
pub const PASSED_HINT_BUDGET: u32 = 1;
pub const MAX_HINT_CHARS: usize = 80;
pub const MAX_REVIEW_CHARS: usize = 320;

/// D5 反馈简洁度分档：已通过项（预算 ≤1）使用更严格的简明点评上限。
pub const FEEDBACK_TIER_STANDARD: &str = "standard";
pub const FEEDBACK_TIER_CONCISE: &str = "concise";
pub const STANDARD_FEEDBACK_SENTENCES: usize = 3;
pub const STANDARD_FEEDBACK_CHARS: usize = 240;
pub const CONCISE_FEEDBACK_SENTENCES: usize = 2;
pub const CONCISE_FEEDBACK_CHARS: usize = 160;

/// D5 版本化脚手架策略：按地图项状态映射提示预算与反馈简洁度。
/// `[ ]`（未学习）→ 2 级、`[·]`（在学）→ 2 级、`[x]`（已通过）→ 1 级（巩固轮仍允许 1 次提示）。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ScaffoldPolicy {
    pub version: String,
    pub item_state: String,
    pub hint_budget: u32,
    pub feedback_tier: String,
    pub feedback_max_sentences: usize,
    pub feedback_max_chars: usize,
}

impl ScaffoldPolicy {
    pub fn is_concise(&self) -> bool {
        self.feedback_tier == FEEDBACK_TIER_CONCISE
    }
    pub fn feedback_style(&self) -> llm::FeedbackStyle {
        llm::FeedbackStyle {
            tier: if self.is_concise() {
                FEEDBACK_TIER_CONCISE
            } else {
                FEEDBACK_TIER_STANDARD
            },
            max_sentences: self.feedback_max_sentences,
            max_chars: self.feedback_max_chars,
            policy_version: SCAFFOLD_POLICY_VERSION,
        }
    }
}

pub fn policy_for_state(item_state: &str) -> ScaffoldPolicy {
    let st = item_state.trim();
    let passed = st == "x";
    let normalized_state = match st {
        "x" | "·" | "s" => st,
        _ => " ",
    };
    ScaffoldPolicy {
        version: SCAFFOLD_POLICY_VERSION.to_string(),
        item_state: normalized_state.to_string(),
        hint_budget: if passed {
            PASSED_HINT_BUDGET
        } else {
            DEFAULT_HINT_BUDGET
        },
        feedback_tier: if passed {
            FEEDBACK_TIER_CONCISE
        } else {
            FEEDBACK_TIER_STANDARD
        }
        .to_string(),
        feedback_max_sentences: if passed {
            CONCISE_FEEDBACK_SENTENCES
        } else {
            STANDARD_FEEDBACK_SENTENCES
        },
        feedback_max_chars: if passed {
            CONCISE_FEEDBACK_CHARS
        } else {
            STANDARD_FEEDBACK_CHARS
        },
    }
}

/// 从 pending 持久化的策略字段恢复；旧 pending 没有版本/预算时按地图项状态（默认未学过=2 级）。
pub fn policy_from_persisted(version: &str, hint_budget: u32, item_state: &str) -> ScaffoldPolicy {
    if version.trim().is_empty() || hint_budget == 0 {
        return policy_for_state(item_state);
    }
    let mut p = policy_for_state(item_state);
    p.version = version.trim().to_string();
    let budget = hint_budget.min(DEFAULT_HINT_BUDGET);
    p.hint_budget = budget;
    let concise = budget <= PASSED_HINT_BUDGET;
    p.feedback_tier = if concise {
        FEEDBACK_TIER_CONCISE
    } else {
        FEEDBACK_TIER_STANDARD
    }
    .to_string();
    p.feedback_max_sentences = if concise {
        CONCISE_FEEDBACK_SENTENCES
    } else {
        STANDARD_FEEDBACK_SENTENCES
    };
    p.feedback_max_chars = if concise {
        CONCISE_FEEDBACK_CHARS
    } else {
        STANDARD_FEEDBACK_CHARS
    };
    p
}

/// 按策略截断/归一化点评 feedback 字段（不改变结构化归因字段）。
pub fn cap_feedback_for_policy(policy: &ScaffoldPolicy, raw: &str) -> String {
    let flat = flatten_ws(raw);
    if flat.is_empty() {
        return String::new();
    }
    let capped = take_sentences(&flat, policy.feedback_max_sentences);
    cap_chars(&capped, policy.feedback_max_chars)
}

/// 本地策略：每轮/每题按当前地图项策略给出提示预算，只能按 1 → 2 逐级请求、提交后禁用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintBudget {
    pub max: u32,
    pub used: u32,
    pub remaining: u32,
    pub next_level: Option<u32>,
    pub can_hint: bool,
    pub policy_version: String,
    pub feedback_tier: String,
}

pub fn hint_budget(used: u32, submitted: bool) -> HintBudget {
    hint_budget_for(&policy_for_state(" "), used, submitted)
}

pub fn hint_budget_for(policy: &ScaffoldPolicy, used: u32, submitted: bool) -> HintBudget {
    let max = policy.hint_budget;
    let used = used.min(max);
    let remaining = if submitted {
        0
    } else {
        max.saturating_sub(used)
    };
    let next_level = if !submitted && used < max {
        Some(used + 1)
    } else {
        None
    };
    HintBudget {
        max,
        used,
        remaining,
        next_level,
        can_hint: next_level.is_some(),
        policy_version: policy.version.clone(),
        feedback_tier: policy.feedback_tier.clone(),
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HintEntry {
    pub level: u32,
    pub text: String,
    /// model / offline / filtered
    pub source: String,
    pub offline: bool,
    pub leak_filtered: bool,
}

/// 请求提示前的硬校验（默认未学习项 2 级策略；保留旧调用兼容）。
pub fn validate_hint_request(
    level: u32,
    delivered: &[HintEntry],
    submitted: bool,
) -> Result<(), String> {
    validate_hint_request_for(&policy_for_state(" "), level, delivered, submitted)
}

/// 请求提示前的硬校验：已提交、超当前项预算、跳级/重复级都直接拒绝；模型与 UI 无权改预算。
pub fn validate_hint_request_for(
    policy: &ScaffoldPolicy,
    level: u32,
    delivered: &[HintEntry],
    submitted: bool,
) -> Result<(), String> {
    if submitted {
        return Err("本题已提交，不能再要提示".into());
    }
    let max = policy.hint_budget;
    if level == 0 {
        return Err(format!("提示等级不合法：应为 1 到 {}（收到 {}）", max, level));
    }
    if level > max {
        if max <= PASSED_HINT_BUDGET && policy.item_state == "x" {
            return Err(format!(
                "已通过的地图项提示上限为 {} 级（策略 {}），不能请求第 {} 级提示",
                max, policy.version, level
            ));
        }
        return Err(format!(
            "提示次数已用完（当前项最多 {} 级，策略 {}），不能请求第 {} 级提示",
            max, policy.version, level
        ));
    }
    if delivered.len() as u32 >= max {
        return Err(format!(
            "提示次数已用完（当前项最多 {} 级，策略 {}）",
            max, policy.version
        ));
    }
    let expected = delivered.len() as u32 + 1;
    if level != expected {
        if delivered.iter().any(|h| h.level == level) {
            return Err(format!("{} 级提示已经给过，请按顺序请求下一级", level));
        }
        return Err(format!("提示等级不合法：当前应先请求 {} 级", expected));
    }
    Ok(())
}

/// 复盘只能在已提交并判定的轮次请求。
pub fn validate_review_ready(has_judged_round: bool) -> Result<(), String> {
    if has_judged_round {
        Ok(())
    } else {
        Err("本题还未提交，不能复盘".into())
    }
}

#[derive(Clone, Debug)]
pub struct HintOutcome {
    pub text: String,
    pub tokens: u64,
    /// model / offline / filtered
    pub source: String,
    pub offline: bool,
    pub leak_filtered: bool,
    pub degraded: bool,
    pub error: String,
}

/// 判后复盘需要的本轮已判定信息（仅保存在进程内存；md 日志仍为学习真相）。
#[derive(Clone, Debug)]
pub struct JudgedRound {
    pub direction: String,
    pub goal: String,
    pub task: String,
    pub did: String,
    pub feedback: String,
    pub verdict: String,
    pub passed: bool,
    pub verifier: String,
    pub control: Value,
    pub hint_count: u32,
}

#[derive(Clone, Debug)]
pub struct ReviewOutcome {
    pub text: String,
    pub tokens: u64,
    /// model / offline
    pub source: String,
    pub offline: bool,
    pub degraded: bool,
    pub error: String,
}

// ---------------------------------------------------------------- 文本清洗 / 防泄漏 / 离线模板

fn cap_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    let count = t.chars().count();
    if count <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn take_sentences(s: &str, max_sentences: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for ch in s.chars() {
        out.push(ch);
        if matches!(ch, '。' | '！' | '？' | '!' | '?' | '；' | ';') {
            count += 1;
            if count >= max_sentences {
                break;
            }
        }
    }
    out.trim().to_string()
}

fn flatten_ws(raw: &str) -> String {
    raw.replace("```", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 提示正文清洗：去掉 markdown 围栏/多余空白，最多 2 句，硬上限 80 字。
pub fn clean_hint_text(raw: &str) -> Option<String> {
    let flat = flatten_ws(raw);
    let trimmed = flat
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '“' || c == '”')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    let two = take_sentences(trimmed, 2);
    let capped = cap_hint_chars(&two, MAX_HINT_CHARS);
    if capped.trim().is_empty() {
        None
    } else {
        Some(capped)
    }
}

/// 提示超长时尽量在句末截断（不把半句话截成「…而不…」）；没有句末再退而求其次找逗号/顿号，
/// 都没有才硬截并加省略号。
fn cap_hint_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= max {
        return t.to_string();
    }
    let limit = max.saturating_sub(1).max(1).min(chars.len());
    // 1) 最近的句末标点（保留标点本身，不需要省略号）。
    if let Some(i) = (0..limit).rev().find(|&i| matches!(chars[i], '。' | '！' | '？' | '；' | '!' | '?' | ';')) {
        let out: String = chars[..=i].iter().collect();
        if out.chars().count() >= max / 3 {
            return out.trim().to_string();
        }
    }
    // 2) 没有合适句末时，在较靠后的逗号/顿号/冒号处截断并加省略号。
    if let Some(i) = (0..limit)
        .rev()
        .find(|&i| matches!(chars[i], '，' | ',' | '、' | '：' | ':') && i + 1 >= max / 2)
    {
        let mut out: String = chars[..=i].iter().collect();
        out = out.trim().to_string();
        out.push('…');
        return out;
    }
    cap_chars(t, max)
}

/// 复盘正文清洗：压平空白、去围栏/引号，硬上限 320 字。
pub fn clean_review_text(raw: &str) -> Option<String> {
    let flat = flatten_ws(raw);
    let mut t = flat
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '“' || c == '”')
        .trim()
        .to_string();
    for prefix in ["复盘讲解：", "复盘：", "讲解："] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest.trim().to_string();
            break;
        }
    }
    if t.is_empty() {
        return None;
    }
    Some(cap_chars(&t, MAX_REVIEW_CHARS))
}

fn offline_hint_with_context(level: u32, goal: &str, task: &str) -> String {
    let task_trim = task.trim();
    let focus_src = if !task_trim.is_empty() { task_trim } else { goal.trim() };
    let focus = llm::short(focus_src, 22);
    if level <= 1 {
        format!(
            "先抓住题目「{}」要你交出的东西，再想第一步该先确认哪一处。",
            focus
        )
    } else {
        format!(
            "对照题目「{}」逐项核对你打算提交的内容，重点检查最容易漏掉的条件。",
            focus
        )
    }
}

fn offline_hint_generic(level: u32) -> String {
    if level <= 1 {
        "先把题目要求拆成目标、约束和判断依据，再决定第一步先确认哪一条。".to_string()
    } else {
        "对照题目的每一项要求检查你的做法，优先核对最容易忽略的限制条件。".to_string()
    }
}

/// 静态离线提示（无 key / 模型失败 / 内容被过滤时使用）；永远不含答案。
pub fn fallback_hint(level: u32, goal: &str, task: &str, control: &Value) -> String {
    let with_ctx = offline_hint_with_context(level, goal, task);
    let text = if llm::leak_check_text(&with_ctx, control, None) {
        offline_hint_generic(level)
    } else {
        with_ctx
    };
    cap_chars(&take_sentences(&text, 2), MAX_HINT_CHARS)
}

#[derive(Clone, Debug)]
pub struct SanitizedHint {
    pub text: String,
    pub leak_filtered: bool,
    /// 模型返回为空/不可用（由调用方标注失败原因）。
    pub empty: bool,
}

/// 模型提示的后处理：清洗/限长，命中答案/选项/坐标就替换成静态安全提示。
pub fn sanitize_hint_output(
    raw: &str,
    level: u32,
    goal: &str,
    task: &str,
    control: &Value,
    extra_answer: Option<&str>,
) -> SanitizedHint {
    let cleaned = clean_hint_text(raw);
    match cleaned {
        None => SanitizedHint {
            text: fallback_hint(level, goal, task, control),
            leak_filtered: false,
            empty: true,
        },
        Some(c) if llm::leak_check_text(&c, control, extra_answer) => SanitizedHint {
            text: fallback_hint(level, goal, task, control),
            leak_filtered: true,
            empty: false,
        },
        Some(c) => SanitizedHint {
            text: c,
            leak_filtered: false,
            empty: false,
        },
    }
}

fn coord_text(r: u64, c: u64) -> String {
    if c < 26 {
        format!("{}{}", (b'A' + c as u8) as char, r + 1)
    } else {
        format!("({},{})", r, c)
    }
}

fn control_points(v: &Value) -> Vec<(u64, u64)> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    let nested = arr.first().map(|x| x.is_array()).unwrap_or(false);
    let mut out = Vec::new();
    if nested {
        for p in arr {
            if let Some(a) = p.as_array() {
                if let (Some(r), Some(c)) = (
                    a.first().and_then(|x| x.as_u64()),
                    a.get(1).and_then(|x| x.as_u64()),
                ) {
                    out.push((r, c));
                }
            }
        }
    } else if let (Some(r), Some(c)) = (
        arr.first().and_then(|x| x.as_u64()),
        arr.get(1).and_then(|x| x.as_u64()),
    ) {
        out.push((r, c));
    }
    out
}

/// 从 control 里提取可用于离线复盘 / 模型讲解的参考要点。
pub fn reference_points(control: &Value) -> Option<String> {
    if let Some(doc) = crate::artboard::doc_from_control(control) {
        return crate::artboard::reference_summary(&doc);
    }
    let kind = control.get("type").and_then(|x| x.as_str()).unwrap_or("");
    let answer = control.get("answer");
    match kind {
        "board" => {
            let pts = control_points(answer?);
            if pts.is_empty() {
                None
            } else {
                let list = pts
                    .iter()
                    .map(|&(r, c)| coord_text(r, c))
                    .collect::<Vec<_>>()
                    .join(" ");
                Some(format!("参考坐标：{}", list))
            }
        }
        "choice" => {
            let a = answer.and_then(|x| x.as_str()).unwrap_or("").trim();
            if a.is_empty() {
                None
            } else {
                Some(format!("正确选项：{}", a))
            }
        }
        _ => {
            let a = answer.and_then(|x| x.as_str()).unwrap_or("").trim();
            if a.is_empty() {
                None
            } else {
                Some(format!("参考答案：{}", a))
            }
        }
    }
}

/// 离线 / 模型失败时的复盘降级文案（明确标注未调用模型，附参考要点）。
pub fn fallback_review(judged: &JudgedRound, error: Option<&str>) -> String {
    let reference = reference_points(&judged.control)
        .unwrap_or_else(|| "题目未提供本地答案键，请对照题目要求核对你的作答。".to_string());
    let reference = reference.trim_end_matches('。');
    let text = match error {
        None => format!(
            "离线复盘（未调用模型）：{}。你的原作答和上方点评保持不变。",
            reference
        ),
        Some(e) => format!(
            "复盘未生成（模型调用失败，已降级为本地参考要点，非模型讲解）：{}。{}。你的原作答和上方点评保持不变。",
            llm::short(e, 80),
            reference
        ),
    };
    cap_chars(&text, MAX_REVIEW_CHARS)
}

// ---------------------------------------------------------------- 专用提示词

fn prompt_hint(goal: &str, task: &str, level: u32) -> String {
    let level_rule = if level <= 1 {
        "这是第 1 级（方向性提示）：只指出思考方向或下一步先确认什么，不给具体结论。"
    } else {
        "这是第 2 级（更具体线索）：给更窄的线索（该检查哪一处/哪类条件/哪一步），但仍不能说出结论。"
    };
    format!(
        "他想练「{}」。当前题目：{}\n请只给第 {} 级提示。\n{}\n硬约束：绝对不能包含本题的完整答案、正确选项文字、正确坐标/落子点，或任何可直接照抄的结论；不要写「答案是」「选」「落在某点」。只写 1–2 句，总长不超过 {} 字；不夸奖、不复述题目、不列清单、不写标题。\n只输出提示正文，不要 JSON、不要 markdown、不要引号。",
        goal.trim(),
        task.trim(),
        level,
        level_rule,
        MAX_HINT_CHARS.saturating_sub(10)
    )
}

fn prompt_review(goal: &str, judged: &JudgedRound) -> String {
    let reference = reference_points(&judged.control)
        .unwrap_or_else(|| "题目未提供本地答案键，请依据题面与已有点评讲解。".to_string());
    let verifier = if judged.verifier.trim().is_empty() {
        String::new()
    } else {
        format!("（{}）", judged.verifier.trim())
    };
    format!(
        "你是一位讲解型教练。学生已提交本题并得到了判定；现在只做「判后复盘讲解」，不是重新判分。\n方向：{}\n目标：{}\n题目：{}\n学生原作答：{}\n已有点评（保持原样，不要改写）：{}\n判定：{}{}\n参考要点/答案键：{}\n本轮已用提示：{} 级\n请输出一段简短复盘（最多 4 句，总长不超过 {} 字）：1) 针对学生这次作答说清具体错因或亮点（为什么对/错在哪）；2) 给出参考要点/正确思路，说明下次要注意什么。\n硬约束：不要输出新的「过/再练」判定，不要覆盖或改写学生原作答，不要变成聊天或追问，不要标题和列表，不写 markdown。\n只输出复盘正文，不要 JSON。",
        judged.direction.trim(),
        goal.trim(),
        judged.task.trim(),
        judged.did.trim(),
        judged.feedback.trim(),
        judged.verdict.trim(),
        verifier,
        reference,
        judged.hint_count,
        MAX_REVIEW_CHARS
    )
}

// ---------------------------------------------------------------- 入口

fn offline_hint_outcome(goal: &str, task: &str, level: u32, control: &Value) -> HintOutcome {
    HintOutcome {
        text: fallback_hint(level, goal, task, control),
        tokens: 0,
        source: "offline".into(),
        offline: true,
        leak_filtered: false,
        degraded: true,
        error: "未配置模型".into(),
    }
}

/// 生成一级提示（默认未学习项策略；保留旧调用兼容）。
pub async fn generate_hint(
    goal: &str,
    task: &str,
    level: u32,
    control: &Value,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<HintOutcome, LlmError> {
    let policy = policy_for_state(" ");
    generate_hint_with_policy(goal, task, level, control, p, cancel, &policy).await
}

/// 生成一级提示：cheap 模型档；离线/失败给静态离线提示；命中答案自动替换；trace 记录策略版本与预算。
pub async fn generate_hint_with_policy(
    goal: &str,
    task: &str,
    level: u32,
    control: &Value,
    p: &ProviderConfig,
    cancel: &CancelToken,
    policy: &ScaffoldPolicy,
) -> Result<HintOutcome, LlmError> {
    let started = Instant::now();
    let model = llm::chosen_model(p, &p.model).to_string();
    let note = format!(
        "level={};state={};budget={};policy={}",
        level, policy.item_state, policy.hint_budget, policy.version
    );
    if !p.configured() {
        state::trace_event(
            state::TraceEvent::new("hint", "degraded", 0, "未配置模型，使用离线提示")
                .duration(started.elapsed().as_millis() as u64)
                .model(&model)
                .prompt(llm::PROMPT_VERSION_HINT)
                .note(&note),
        );
        return Ok(offline_hint_outcome(goal, task, level, control));
    }
    let result = llm::ask_model(&prompt_hint(goal, task, level), &p.model, p, cancel).await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let (content, tokens, _) = match result {
        Ok(v) => v,
        Err(e) => {
            let res = if e.is_cancelled() { "cancelled" } else { "degraded" };
            let trace_msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.trace_detail()
            };
            let user_msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.summary()
            };
            state::trace_event(
                state::TraceEvent::new("hint", res, 0, &trace_msg)
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(llm::PROMPT_VERSION_HINT)
                    .note(&note),
            );
            if e.is_cancelled() {
                return Err(e);
            }
            let mut out = offline_hint_outcome(goal, task, level, control);
            out.error = user_msg;
            return Ok(out);
        }
    };
    let sanitized = sanitize_hint_output(&content, level, goal, task, control, None);
    if sanitized.leak_filtered {
        state::trace_event(
            state::TraceEvent::new(
                "hint",
                "degraded",
                tokens,
                "提示命中答案/选项/坐标，已替换为通用提示",
            )
            .duration(duration_ms)
            .model(&model)
            .prompt(llm::PROMPT_VERSION_HINT)
            .note(&note),
        );
        return Ok(HintOutcome {
            text: sanitized.text,
            tokens,
            source: "filtered".into(),
            offline: false,
            leak_filtered: true,
            degraded: true,
            error: "提示含答案/选项，已替换为通用提示".into(),
        });
    }
    if sanitized.empty {
        state::trace_event(
            state::TraceEvent::new("hint", "degraded", tokens, "模型返回空提示，使用离线提示")
                .duration(duration_ms)
                .model(&model)
                .prompt(llm::PROMPT_VERSION_HINT)
                .note(&note),
        );
        return Ok(HintOutcome {
            text: sanitized.text,
            tokens,
            source: "offline".into(),
            offline: true,
            leak_filtered: false,
            degraded: true,
            error: "模型返回空提示".into(),
        });
    }
    state::trace_event(
        state::TraceEvent::new("hint", "ok", tokens, "")
            .duration(duration_ms)
            .model(&model)
            .prompt(llm::PROMPT_VERSION_HINT)
            .note(&note),
    );
    Ok(HintOutcome {
        text: sanitized.text,
        tokens,
        source: "model".into(),
        offline: false,
        leak_filtered: false,
        degraded: false,
        error: String::new(),
    })
}

fn offline_review_outcome(judged: &JudgedRound, error: Option<&str>) -> ReviewOutcome {
    let text = fallback_review(judged, error);
    ReviewOutcome {
        text,
        tokens: 0,
        source: "offline".into(),
        offline: true,
        degraded: true,
        error: error.unwrap_or("未配置模型").to_string(),
    }
}

/// 生成判后复盘：quality 模型档；离线/失败给明确标注的离线参考要点。
pub async fn generate_review(
    judged: &JudgedRound,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<ReviewOutcome, LlmError> {
    let started = Instant::now();
    let model = llm::chosen_model(p, &p.quality_model).to_string();
    let note = format!("hints={};passed={}", judged.hint_count, judged.passed);
    if !p.configured() {
        state::trace_event(
            state::TraceEvent::new("review", "degraded", 0, "未配置模型，使用离线复盘")
                .duration(started.elapsed().as_millis() as u64)
                .model(&model)
                .prompt(llm::PROMPT_VERSION_REVIEW)
                .note(&note),
        );
        return Ok(offline_review_outcome(judged, None));
    }
    let result = llm::ask_model(
        &prompt_review(&judged.goal, judged),
        &p.quality_model,
        p,
        cancel,
    )
    .await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let (content, tokens, _) = match result {
        Ok(v) => v,
        Err(e) => {
            let res = if e.is_cancelled() { "cancelled" } else { "degraded" };
            let trace_msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.trace_detail()
            };
            let user_msg = if e.is_cancelled() {
                "已取消".to_string()
            } else {
                e.summary()
            };
            state::trace_event(
                state::TraceEvent::new("review", res, 0, &trace_msg)
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(llm::PROMPT_VERSION_REVIEW)
                    .note(&note),
            );
            if e.is_cancelled() {
                return Err(e);
            }
            return Ok(offline_review_outcome(judged, Some(&user_msg)));
        }
    };
    match clean_review_text(&content) {
        Some(text) => {
            state::trace_event(
                state::TraceEvent::new("review", "ok", tokens, "")
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(llm::PROMPT_VERSION_REVIEW)
                    .note(&note),
            );
            Ok(ReviewOutcome {
                text,
                tokens,
                source: "model".into(),
                offline: false,
                degraded: false,
                error: String::new(),
            })
        }
        None => {
            state::trace_event(
                state::TraceEvent::new("review", "degraded", tokens, "模型返回空复盘，使用离线复盘")
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(llm::PROMPT_VERSION_REVIEW)
                    .note(&note),
            );
            Ok(offline_review_outcome(judged, Some("模型返回空复盘")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tauri::async_runtime::block_on;

    fn offline_provider() -> ProviderConfig {
        ProviderConfig {
            id: "t".into(),
            name: "test".into(),
            base_url: "https://api.openai.com/v1".into(),
            model: "cheap".into(),
            quality_model: "quality".into(),
            api_key: String::new(),
        }
    }

    fn online_provider(base: String) -> ProviderConfig {
        ProviderConfig {
            id: "t".into(),
            name: "test".into(),
            base_url: base,
            model: "cheap".into(),
            quality_model: "quality".into(),
            api_key: "sk-forge-e2e".into(),
        }
    }

    fn mock_http(responses: Vec<(&'static str, String)>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf);
                let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
                let out = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    body.len(),
                    body
                );
                let _ = stream.write_all(out.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{}", port), rx)
    }

    fn openai_ok(content: &str) -> String {
        json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"total_tokens": 37}
        })
        .to_string()
    }

    #[test]
    fn hint_budget_allows_1_then_2_and_rejects_3rd_and_after_submit() {
        assert_eq!(MAX_HINT_LEVELS, 2);
        let b0 = hint_budget(0, false);
        assert_eq!((b0.max, b0.used, b0.remaining), (2, 0, 2));
        assert_eq!(b0.next_level, Some(1));
        assert!(b0.can_hint);

        let mut delivered: Vec<HintEntry> = Vec::new();
        assert!(validate_hint_request(1, &delivered, false).is_ok());
        delivered.push(HintEntry {
            level: 1,
            text: "方向提示".into(),
            source: "model".into(),
            offline: false,
            leak_filtered: false,
        });
        let b1 = hint_budget(1, false);
        assert_eq!(b1.remaining, 1);
        assert_eq!(b1.next_level, Some(2));
        assert!(validate_hint_request(2, &delivered, false).is_ok());
        delivered.push(HintEntry {
            level: 2,
            text: "更具体线索".into(),
            source: "model".into(),
            offline: false,
            leak_filtered: false,
        });
        let e3 = validate_hint_request(3, &delivered, false).unwrap_err();
        assert!(e3.contains("用完") || e3.contains("最多"), "{}", e3);
        assert!(validate_hint_request(1, &delivered, false).is_err());
        let b2 = hint_budget(2, false);
        assert_eq!(b2.remaining, 0);
        assert_eq!(b2.next_level, None);
        assert!(!b2.can_hint);

        // 未用过提示但已提交：同样硬拒绝。
        let es = validate_hint_request(1, &[], true).unwrap_err();
        assert!(es.contains("已提交"), "{}", es);
        let bs = hint_budget(0, true);
        assert_eq!(bs.remaining, 0);
        assert!(!bs.can_hint);
        assert_eq!(bs.next_level, None);

        // 跳级 / 非法等级 / 重复等级
        assert!(validate_hint_request(2, &[], false).is_err());
        assert!(validate_hint_request(0, &[], false).is_err());
        let dup1 = validate_hint_request(
            1,
            &[HintEntry {
                level: 1,
                text: "x".into(),
                source: "model".into(),
                offline: false,
                leak_filtered: false,
            }],
            false,
        )
        .unwrap_err();
        assert!(dup1.contains("已经给过"), "{}", dup1);
    }

    #[test]
    fn long_model_hint_cuts_at_sentence_not_mid_phrase() {
        let raw = "先固定三步的顺序与状态传递：把第 1 步的拆解结果作为变量传给第 2 步，第 2 步再传给第 3 步，并在每步后各打印一行。注意打印应发生在每步完成之后，而不遗漏任何一步输出。";
        let cleaned = clean_hint_text(raw).unwrap();
        assert!(cleaned.chars().count() <= MAX_HINT_CHARS, "{}", cleaned);
        assert!(cleaned.ends_with('。'), "应在句末截断而非截成半句: {}", cleaned);
        assert!(!cleaned.contains("而不"), "{}", cleaned);
        // 只有逗号没有句末时，在逗号处截断并加省略号。
        let comma = "这是一段没有任何句号但很长的提示内容，先看第一步的条件与输入格式，再看第二步的条件和中间结果，最后核对第三步的条件与边界情况以及需要保留的全部输出，并把每一步的结果都写清楚以免遗漏";
        assert!(comma.chars().count() > MAX_HINT_CHARS);
        let c2 = clean_hint_text(comma).unwrap();
        assert!(c2.chars().count() <= MAX_HINT_CHARS);
        assert!(c2.ends_with("…"), "{}", c2);
    }

    #[test]
    fn review_rejected_before_submission() {
        let e = validate_review_ready(false).unwrap_err();
        assert!(e.contains("提交"), "{}", e);
        assert!(validate_review_ready(true).is_ok());
    }

    #[test]
    fn hint_leak_filter_blocks_board_choice_and_text_answers() {
        let board = json!({"type":"board","size":5,"answer":[[2,2]]});
        let s = sanitize_hint_output("正确落子是 C3，照着下就行。", 1, "围棋", "落子", &board, None);
        assert!(s.leak_filtered);
        assert!(!s.text.to_lowercase().contains("c3"), "{}", s.text);
        assert!(s.text.chars().count() <= MAX_HINT_CHARS);
        // multi 多选题的答案坐标同样不能出现在提示里。
        let multi = json!({"type":"board","size":19,"multi":true,"answer":[[3,3],[9,9]]});
        let sm = sanitize_hint_output("把 D4 和 J10 都标上。", 2, "围棋", "标出星位", &multi, None);
        assert!(sm.leak_filtered, "multi 棋盘坐标命中应被过滤");
        assert!(!sm.text.contains("D4") && !sm.text.contains("J10"), "{}", sm.text);
        // 正常不泄露的方向提示保留模型输出。
        let ok = sanitize_hint_output(
            "先数一数这块棋的气，再从最紧的一边找。",
            1,
            "围棋",
            "落子",
            &board,
            None,
        );
        assert!(!ok.leak_filtered);
        assert_eq!(ok.text, "先数一数这块棋的气，再从最紧的一边找。");

        let choice = json!({"type":"choice","options":["一路扳","二路爬","脱先"],"answer":"二路爬"});
        let s2 = sanitize_hint_output("这题选二路爬就对了。", 2, "围棋", "选一手", &choice, None);
        assert!(s2.leak_filtered, "选项/答案键命中应被过滤");
        assert!(!s2.text.contains("二路爬"), "{}", s2.text);
        let s3 = sanitize_hint_output("先排除明显不对的那几个选项。", 2, "围棋", "选一手", &choice, None);
        assert!(!s3.leak_filtered && !s3.text.contains("二路"));

        let text_ctl = json!({"type":"text","answer":"1984"});
        let s4 = sanitize_hint_output("答案是 1984。", 1, "文学", "写出年份", &text_ctl, None);
        assert!(s4.leak_filtered);
        assert!(!s4.text.contains("1984"), "{}", s4.text);
        // 额外传入的已知文本答案同样受检。
        let s5 = sanitize_hint_output(
            "结果就是 42。",
            1,
            "数学",
            "算结果",
            &json!({"type":"text"}),
            Some("42"),
        );
        assert!(s5.leak_filtered);
        assert!(!s5.text.contains("42"));
    }

    #[test]
    fn hint_sanitizer_caps_sentences_and_length() {
        let long = format!("{}。{}。{}。", "甲".repeat(70), "乙".repeat(70), "丙".repeat(70));
        let out = clean_hint_text(&long).unwrap();
        assert!(out.chars().count() <= MAX_HINT_CHARS);
        assert!(out.matches('。').count() <= 2);
        assert!(!out.contains("丙"));
        assert!(clean_hint_text("   \n  ").is_none());
    }

    #[test]
    fn offline_hint_and_review_are_labelled_and_traced() {
        let (_g, d) = state::test_root("coach-offline");
        let p = offline_provider();
        let control = json!({"type":"board","size":5,"answer":[[2,2]]});
        let cancel = CancelToken::new();
        let h = block_on(generate_hint("围棋", "落子", 1, &control, &p, &cancel)).unwrap();
        assert!(h.offline && h.degraded && h.source == "offline");
        assert!(h.error.contains("未配置模型"), "{}", h.error);
        assert!(!h.text.is_empty() && h.text.chars().count() <= MAX_HINT_CHARS);
        assert!(h.tokens == 0);

        let judged = JudgedRound {
            direction: "围棋".into(),
            goal: "能下完一盘".into(),
            task: "落子".into(),
            did: "C3".into(),
            feedback: "原点评保持不动".into(),
            verdict: "再练（本地判定 board-v1）".into(),
            passed: false,
            verifier: "board-v1".into(),
            control: control.clone(),
            hint_count: 1,
        };
        let r = block_on(generate_review(&judged, &p, &cancel)).unwrap();
        assert!(r.offline && r.degraded && r.source == "offline");
        assert!(r.text.contains("离线复盘（未调用模型）"), "{}", r.text);
        assert!(r.text.contains("C3"), "离线复盘应给出参考要点: {}", r.text);
        assert_eq!(judged.feedback, "原点评保持不动", "复盘不得改写原点评");
        assert_eq!(judged.did, "C3", "复盘不得改写用户作答");
        assert_eq!(judged.passed, false, "复盘不得改写判定");

        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let lines: Vec<Value> = trace
            .trim()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let hint_ev = lines.iter().find(|e| e["stage"] == "hint").unwrap();
        assert_eq!(hint_ev["result"], "degraded");
        assert_eq!(hint_ev["prompt_version"], llm::PROMPT_VERSION_HINT);
        assert!(hint_ev["note"].as_str().unwrap_or("").contains("level=1"));
        let review_ev = lines.iter().find(|e| e["stage"] == "review").unwrap();
        assert_eq!(review_ev["result"], "degraded");
        assert_eq!(review_ev["prompt_version"], llm::PROMPT_VERSION_REVIEW);
        assert!(review_ev["error"].as_str().unwrap_or("").contains("未配置模型"));

        // 参考要点提取覆盖棋盘 / 选择 / 文本。
        assert_eq!(
            reference_points(&json!({"type":"choice","options":["甲","乙"],"answer":"乙"})).as_deref(),
            Some("正确选项：乙")
        );
        assert_eq!(
            reference_points(&json!({"type":"text","answer":"1984"})).as_deref(),
            Some("参考答案：1984")
        );
        assert_eq!(reference_points(&json!({"type":"text"})), None);
    }

    #[test]
    fn model_hint_leak_is_replaced_and_non_leak_kept_with_trace() {
        let (_g, d) = state::test_root("coach-hint-http");
        let control = json!({"type":"board","size":5,"answer":[[2,2]]});
        let (base, rx) = mock_http(vec![( "200 OK", openai_ok("正确落子是 C3，照着下就行。"))]);
        let p = online_provider(base);
        let cancel = CancelToken::new();
        let h = block_on(generate_hint("围棋", "落子", 1, &control, &p, &cancel)).unwrap();
        assert!(h.leak_filtered && h.degraded && h.source == "filtered");
        assert!(!h.text.to_lowercase().contains("c3"));
        assert_eq!(h.tokens, 37);
        let req = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(req.contains("\"model\":\"cheap\""), "提示应走便宜档模型: {}", req);
        assert!(req.contains("第 1 级"), "提示词应带级数指令");
        assert!(req.contains("完整答案"), "提示词应禁止完整答案");
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "hint");
        assert_eq!(last["result"], "degraded");
        assert_eq!(last["tokens"], 37);
        assert_eq!(last["prompt_version"], llm::PROMPT_VERSION_HINT);
        assert!(last["error"].as_str().unwrap_or("").contains("答案"));

        // 不泄露的模型提示保留，trace ok。
        let (base2, _rx2) = mock_http(vec![("200 OK", openai_ok("先数清目标附近的气，再看哪边最紧。"))]);
        let p2 = online_provider(base2);
        let ok = block_on(generate_hint("围棋", "落子", 2, &control, &p2, &cancel)).unwrap();
        assert!(ok.source == "model" && !ok.degraded && !ok.leak_filtered);
        assert!(ok.text.contains("气"));
        // 提示词里不应把 answer/options 直接送给模型。
        let req2 = _rx2.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(!req2.contains("C3"), "提示词不应包含答案坐标: {}", req2);
        assert!(req2.contains("第 2 级"));
    }

    #[test]
    fn model_review_uses_quality_tier_and_traces_ok() {
        let (_g, d) = state::test_root("coach-review-http");
        let judged = JudgedRound {
            direction: "围棋".into(),
            goal: "能下完一盘".into(),
            task: "标星位".into(),
            did: "D4".into(),
            feedback: "漏了 J10".into(),
            verdict: "再练（本地判定 board-v1）".into(),
            passed: false,
            verifier: "board-v1".into(),
            control: json!({"type":"board","size":19,"answer":[[3,3],[9,9]]}),
            hint_count: 1,
        };
        let (base, rx) = mock_http(vec![("200 OK", openai_ok("复盘：你漏掉了 J10，参考思路是按行列逐点核对，下次先列坐标再提交。"))]);
        let p = online_provider(base);
        let cancel = CancelToken::new();
        let out = block_on(generate_review(&judged, &p, &cancel)).unwrap();
        assert!(out.source == "model" && !out.offline && !out.degraded);
        assert_eq!(out.tokens, 37);
        assert!(out.text.contains("J10"), "{}", out.text);
        assert_eq!(judged.feedback, "漏了 J10", "复盘不得改写原点评");
        assert_eq!(judged.did, "D4", "复盘不得改写用户作答");
        assert_eq!(judged.passed, false, "复盘不得改写判定");
        let req = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(req.contains("\"model\":\"quality\""), "复盘应走质量档: {}", req);
        assert!(req.contains("D4 J10"), "prompt 应包含参考要点");
        assert!(req.contains("不要输出新的"));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "review");
        assert_eq!(last["result"], "ok");
        assert_eq!(last["tokens"], 37);
        assert_eq!(last["prompt_version"], llm::PROMPT_VERSION_REVIEW);
        assert_eq!(last["model"], "quality");
    }

    #[test]
    fn model_failure_hint_and_review_fall_back_with_offline_labels() {
        let (_g, _d) = state::test_root("coach-fail");
        let control = json!({"type":"choice","options":["甲","乙"],"answer":"乙"});
        let (base, _rx) = mock_http(vec![("401 Unauthorized", "{\"error\":\"bad key\"}".into())]);
        let p = online_provider(base);
        let cancel = CancelToken::new();
        let h = block_on(generate_hint("围棋", "选一手", 1, &control, &p, &cancel)).unwrap();
        assert!(h.offline && h.degraded && h.source == "offline");
        assert!(!h.error.is_empty());
        let judged = JudgedRound {
            direction: "围棋".into(),
            goal: "下棋".into(),
            task: "选一手".into(),
            did: "甲".into(),
            feedback: "再练".into(),
            verdict: "再练".into(),
            passed: false,
            verifier: "choice-v1".into(),
            control,
            hint_count: 0,
        };
        let (base2, _rx2) = mock_http(vec![("401 Unauthorized", "{\"error\":\"bad key\"}".into())]);
        let p2 = online_provider(base2);
        let r = block_on(generate_review(&judged, &p2, &cancel)).unwrap();
        assert!(r.offline && r.degraded);
        assert!(r.text.contains("复盘未生成"), "{}", r.text);
        assert!(r.text.contains("非模型讲解"), "{}", r.text);
        assert!(r.text.contains("正确选项：乙"), "{}", r.text);
    }

    #[test]
    fn dedicated_prompts_instruct_progressive_hint_and_post_judge_review() {
        let h1 = prompt_hint("能下完一盘", "数气", 1);
        let h2 = prompt_hint("能下完一盘", "数气", 2);
        assert!(h1.contains("第 1 级") && h1.contains("方向性提示") && h1.contains("完整答案"));
        assert!(h2.contains("第 2 级") && h2.contains("更具体线索") && h2.contains("不能说出结论"));
        assert_ne!(h1, h2);
        assert!(h1.contains("1–2 句"));
        assert!(!h1.contains("C3"));

        let judged = JudgedRound {
            direction: "围棋".into(),
            goal: "能下完一盘".into(),
            task: "标星位".into(),
            did: "D4".into(),
            feedback: "漏了 J10".into(),
            verdict: "再练（本地判定 board-v1）".into(),
            passed: false,
            verifier: "board-v1".into(),
            control: json!({"type":"board","size":19,"answer":[[3,3],[9,9]]}),
            hint_count: 1,
        };
        let pr = prompt_review("能下完一盘", &judged);
        assert!(pr.contains("判后复盘讲解") && pr.contains("不是重新判分"));
        assert!(pr.contains("不要输出新的「过/再练」判定"));
        assert!(pr.contains("不要覆盖或改写学生原作答"));
        assert!(pr.contains("D4 J10"));
        assert!(pr.contains("参考要点"));
    }

    #[test]
    fn d5_policy_maps_item_states_to_budget_and_feedback_tier() {
        let un = policy_for_state(" ");
        assert_eq!(un.version, SCAFFOLD_POLICY_VERSION);
        assert_eq!((un.hint_budget, un.feedback_tier.as_str()), (2, "standard"));
        assert_eq!(un.feedback_max_sentences, 3);
        assert_eq!(un.feedback_max_chars, 240);

        let doing = policy_for_state("·");
        assert_eq!((doing.hint_budget, doing.feedback_tier.as_str()), (2, "standard"));

        let passed = policy_for_state("x");
        assert_eq!(passed.version, "scaffold-v1");
        assert_eq!((passed.hint_budget, passed.feedback_tier.as_str()), (1, "concise"));
        assert_eq!(passed.feedback_max_sentences, 2);
        assert_eq!(passed.feedback_max_chars, 160);

        // 其他状态/空状态按未完成处理（2 级）。
        assert_eq!(policy_for_state("s").hint_budget, 2);
        assert_eq!(policy_for_state("").hint_budget, 2);

        // 预算边界：passed=1 只能 1 级；未完成=2 级。
        let b0 = hint_budget_for(&un, 0, false);
        assert_eq!((b0.max, b0.used, b0.remaining), (2, 0, 2));
        assert_eq!(b0.next_level, Some(1));
        let b1 = hint_budget_for(&un, 1, false);
        assert_eq!((b1.remaining, b1.next_level), (1, Some(2)));
        let b2 = hint_budget_for(&un, 2, false);
        assert_eq!((b2.remaining, b2.next_level, b2.can_hint), (0, None, false));

        let p0 = hint_budget_for(&passed, 0, false);
        assert_eq!((p0.max, p0.used, p0.remaining), (1, 0, 1));
        assert_eq!(p0.next_level, Some(1));
        assert!(p0.can_hint);
        assert_eq!(p0.policy_version, "scaffold-v1");
        let p1 = hint_budget_for(&passed, 1, false);
        assert_eq!((p1.max, p1.used, p1.remaining, p1.next_level), (1, 1, 0, None));
        assert!(!p1.can_hint);
        let ps = hint_budget_for(&passed, 0, true);
        assert_eq!((ps.max, ps.remaining, ps.can_hint), (1, 0, false));

        // 持久化策略与旧数据兼容。
        let restored = policy_from_persisted("scaffold-v1", 1, "x");
        assert_eq!((restored.hint_budget, restored.feedback_tier.as_str()), (1, "concise"));
        let legacy_un = policy_from_persisted("", 0, " ");
        assert_eq!((legacy_un.hint_budget, legacy_un.feedback_tier.as_str()), (2, "standard"));
        let legacy_passed = policy_from_persisted("", 0, "x");
        assert_eq!(legacy_passed.hint_budget, 1);
    }

    #[test]
    fn d5_passed_item_hard_rejects_level2_exhaustion_and_after_submit() {
        let passed = policy_for_state("x");
        let e2 = validate_hint_request_for(&passed, 2, &[], false).unwrap_err();
        assert!(e2.contains("已通过") && e2.contains("上限为 1 级") && e2.contains("scaffold-v1"), "{}", e2);
        assert!(validate_hint_request_for(&passed, 1, &[], false).is_ok());

        let one = vec![HintEntry {
            level: 1,
            text: "方向提示".into(),
            source: "model".into(),
            offline: false,
            leak_filtered: false,
        }];
        let exh = validate_hint_request_for(&passed, 2, &one, false).unwrap_err();
        assert!(exh.contains("已通过") || exh.contains("用完"), "{}", exh);
        let dup = validate_hint_request_for(&passed, 1, &one, false).unwrap_err();
        assert!(dup.contains("已经给过") || dup.contains("用完"), "{}", dup);
        let sub = validate_hint_request_for(&passed, 1, &[], true).unwrap_err();
        assert!(sub.contains("已提交"), "{}", sub);

        // 未完成项：3 级与用完后的请求硬拒。
        let un = policy_for_state(" ");
        let two = vec![
            HintEntry { level: 1, text: "a".into(), source: "model".into(), offline: false, leak_filtered: false },
            HintEntry { level: 2, text: "b".into(), source: "model".into(), offline: false, leak_filtered: false },
        ];
        let e3 = validate_hint_request_for(&un, 3, &two, false).unwrap_err();
        assert!(e3.contains("用完") && e3.contains("最多 2 级"), "{}", e3);
        let e3b = validate_hint_request_for(&un, 3, &[], false).unwrap_err();
        assert!(e3b.contains("用完") || e3b.contains("最多 2 级"), "{}", e3b);
        assert!(validate_hint_request_for(&un, 2, &[], false).is_err());
        assert!(validate_hint_request_for(&un, 0, &[], false).is_err());
    }

    #[test]
    fn d5_feedback_cap_hint_leak_check_and_trace_policy() {
        let passed = policy_for_state("x");
        let long = format!("{}。{}。{}。", "甲".repeat(90), "乙".repeat(90), "丙".repeat(40));
        let capped = cap_feedback_for_policy(&passed, &long);
        assert!(capped.chars().count() <= 160, "{}", capped);
        assert!(capped.matches('。').count() <= 2);
        assert!(!capped.contains('丙'));

        let un = policy_for_state(" ");
        let four = "一。二。三。四。";
        let std_cap = cap_feedback_for_policy(&un, four);
        assert_eq!(std_cap, "一。二。三。");

        // 提示正文即使模型给出完整答案也必须被过滤。
        let choice = json!({"type":"choice","options":["一路扳","二路爬","脱先"],"answer":"二路爬"});
        let leak = sanitize_hint_output("正确答案是二路爬，照着选。", 1, "围棋", "选一手", &choice, None);
        assert!(leak.leak_filtered);
        assert!(!leak.text.contains("二路爬"), "{}", leak.text);
        assert!(leak.text.chars().count() <= MAX_HINT_CHARS);
        let text_ctl = json!({"type":"text","answer":"完整答案内容"});
        let leak2 = sanitize_hint_output("完整答案内容就是它。", 1, "写作", "写结尾", &text_ctl, None);
        assert!(leak2.leak_filtered);
        assert!(!leak2.text.contains("完整答案内容"), "{}", leak2.text);

        // trace 记录策略版本与预算（提示生成走离线分支也记录）。
        let (_g, d) = state::test_root("d5-hint-trace");
        let p = offline_provider();
        let cancel = CancelToken::new();
        let h = block_on(generate_hint_with_policy(
            "围棋", "选一手", 1, &choice, &p, &cancel, &passed,
        ))
        .unwrap();
        assert!(h.offline && h.text.chars().count() <= MAX_HINT_CHARS);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let ev: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        let note = ev["note"].as_str().unwrap_or("");
        assert!(note.contains("level=1"), "{}", note);
        assert!(note.contains("policy=scaffold-v1"), "{}", note);
        assert!(note.contains("budget=1"), "{}", note);
        assert!(note.contains("state=x"), "{}", note);
    }
}
