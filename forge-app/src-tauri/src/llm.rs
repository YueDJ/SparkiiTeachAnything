//! 三段提示词 + 一个 OpenAI 兼容的 chat/completions 客户端。
//! HTTP 层支持 429/5xx/网络错误指数退避重试、可取消、类型化错误。
//! 降级只用于 clarify / 出题段；judge 失败返回错误，由上层决定不记轮次。

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::artboard;
use crate::cancel::CancelToken;
use crate::state::{self, ProviderConfig};

pub const PROMPT_VERSION_CLARIFY: &str = "clarify-v2";
pub const PROMPT_VERSION_LOOK: &str = artboard::PROMPT_VERSION_ROUND;
pub const PROMPT_VERSION_TASK: &str = artboard::PROMPT_VERSION_ROUND;
pub const PROMPT_VERSION_JUDGE: &str = "judge-v5";
pub const PROMPT_VERSION_HINT: &str = "hint-v1";
pub const PROMPT_VERSION_REVIEW: &str = "review-v1";
pub const PROMPT_VERSION_REPORT: &str = "report-v1";

pub struct Clarify {
    pub goal: String,
    pub reply: String,
    pub sections: Vec<String>,
    pub map: Vec<String>,
    pub suggested_name: String,
}

pub struct ClarifyResult {
    pub clarify: Clarify,
    pub tokens: u64,
    pub degraded: bool,
    pub error: String,
    /// 本地校验改写入门地图项时的说明（空表示未改写）
    pub map_note: String,
}

pub struct RoundSpec {
    /// Canonical universal artboard document (schema_version = artboard-1).
    pub doc: serde_json::Value,
    /// Legacy mirrors kept for old pending/md/export/UI compatibility.
    pub look_html: String,
    pub task: String,
    pub control: serde_json::Value,
}

pub struct RoundResult {
    pub spec: RoundSpec,
    pub tokens: u64,
    pub look_degraded: bool,
    pub task_degraded: bool,
    pub error: String,
    /// D4：""（普通轮）/ model / retried / fallback
    pub variant: String,
    /// D4：变式透明度说明（重试/兜底时给 UI 与日志看）
    pub variant_note: String,
}

/// D4：变式出题输入（仅题目段使用，板书段绝不接收）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariantInput {
    /// retry-variant / consolidation-variant
    pub kind: String,
    pub previous_task: String,
    pub previous_did: String,
    pub previous_control: String,
}

/// D4：本地去重后最多再强化重试 1 次；仍重复则用带标注的本地兜底变式。
pub const VARIANT_MAX_RETRIES: u32 = 1;
/// D4：题面字频相似度（0–1）阈值；仅在同答案时用于判断原题换皮。
pub const VARIANT_SIMILARITY_THRESHOLD: f64 = 0.78;
/// D4：相邻二字片段（bigram）Dice 相似度阈值。字频相似度对“只改几个词/换语序”的真实
/// 模型换皮不够敏感（实测两题仅 0.77 左右）；同答案时 bigram 相似度超过此阈值也判重。
pub const VARIANT_BIGRAM_THRESHOLD: f64 = 0.58;

impl RoundResult {
    pub fn degraded(&self) -> bool {
        self.look_degraded
            || self.task_degraded
            || self.spec.doc.get("degraded").and_then(|x| x.as_bool()).unwrap_or(false)
    }
}

pub const ATTRIBUTION_STRUCTURED: &str = "structured";
pub const ATTRIBUTION_UNAVAILABLE: &str = "unavailable";
pub const MAX_FEEDBACK_CHARS: usize = 240;
pub const MAX_FEEDBACK_SENTENCES_STANDARD: usize = 3;
pub const MAX_FEEDBACK_CHARS_CONCISE: usize = 160;
pub const MAX_FEEDBACK_SENTENCES_CONCISE: usize = 2;
pub const MAX_ERROR_POINT_CHARS: usize = 80;
pub const MAX_NEXT_FOCUS_CHARS: usize = 80;

/// D5 点评简洁度分档：由本地脚手架策略根据地图项状态选择（standard / concise）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedbackStyle {
    pub tier: &'static str,
    pub max_sentences: usize,
    pub max_chars: usize,
    pub policy_version: &'static str,
}

impl FeedbackStyle {
    pub fn standard() -> Self {
        FeedbackStyle {
            tier: "standard",
            max_sentences: MAX_FEEDBACK_SENTENCES_STANDARD,
            max_chars: MAX_FEEDBACK_CHARS,
            policy_version: "scaffold-v1",
        }
    }
    pub fn concise() -> Self {
        FeedbackStyle {
            tier: "concise",
            max_sentences: MAX_FEEDBACK_SENTENCES_CONCISE,
            max_chars: MAX_FEEDBACK_CHARS_CONCISE,
            policy_version: "scaffold-v1",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Judge {
    pub feedback: String,
    pub passed: bool,
    pub error_point: String,
    pub misconception: String,
    pub next_focus: String,
    /// structured / unavailable（模型旧格式、非 JSON、字段不完整时降级为纯文本）
    pub attribution: String,
}

pub struct JudgeResult {
    pub judge: Judge,
    pub tokens: u64,
}

pub struct LocalVerdictHint {
    pub passed: bool,
    pub reason: String,
    pub verifier: String,
}


// ---------------------------------------------------------------- 类型化错误

#[derive(Clone, Debug)]
pub struct LlmError {
    /// cancelled / no_key / http / network / timeout / parse
    pub kind: &'static str,
    pub status: Option<u16>,
    pub retryable: bool,
    /// 给用户看的简明中文原因（不含上游整段 JSON / 密钥）
    pub message: String,
    /// 只写进 trace 的原始细节（已脱敏，输出时截断到 ≤200 字符）
    pub detail: String,
}

impl LlmError {
    pub fn cancelled() -> Self {
        LlmError {
            kind: "cancelled",
            status: None,
            retryable: false,
            message: "已取消".into(),
            detail: "已取消".into(),
        }
    }
    pub fn no_key() -> Self {
        LlmError {
            kind: "no_key",
            status: None,
            retryable: false,
            message: "还没填密钥".into(),
            detail: "未配置 API Key".into(),
        }
    }
    pub fn parse(message: impl Into<String>) -> Self {
        let m = message.into();
        LlmError {
            kind: "parse",
            status: None,
            retryable: false,
            detail: m.clone(),
            message: m,
        }
    }
    /// 上游返回无法解析/空内容：用户只看到归类后的格式异常，原始细节进 trace。
    pub fn parse_format(detail: impl Into<String>) -> Self {
        LlmError {
            kind: "parse",
            status: None,
            retryable: false,
            message: "模型返回格式异常，请稍后重试或更换模型".into(),
            detail: detail.into(),
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.kind == "cancelled"
    }
    /// 用户可见的简明原因（所有 UI / toast / 结果字段都应使用它）。
    pub fn summary(&self) -> String {
        short(&self.message, 180)
    }
    /// trace 专用原始细节：脱敏 + 截断到 ≤200 字符。
    pub fn trace_detail(&self) -> String {
        let raw = if self.detail.trim().is_empty() {
            self.message.as_str()
        } else {
            self.detail.as_str()
        };
        let sanitized = redact_secret_patterns(raw);
        cap_chars(&sanitized, 200)
    }
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for LlmError {}

#[derive(Clone, Copy)]
pub(crate) struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_total: Duration,
    pub request_timeout: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_retries: 2,
            base_delay: Duration::from_millis(300),
            max_total: Duration::from_secs(50),
            request_timeout: Duration::from_secs(45),
        }
    }
}

fn ping_policy() -> RetryPolicy {
    RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(200),
        max_total: Duration::from_secs(16),
        request_timeout: Duration::from_secs(10),
    }
}

fn cap_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// 脱敏：兜底抹掉 sk-… / Bearer … 形式，避免上游回显或错误串泄漏。
pub(crate) fn redact_secret_patterns(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < chars.len() {
        let rest = &chars[i..];
        let prev_is_token = i > 0
            && (chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '-');
        if !prev_is_token
            && rest.len() >= 3
            && rest[0] == 's'
            && rest[1] == 'k'
            && rest[2] == '-'
        {
            out.push_str("[REDACTED]");
            i += 3;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '-')
            {
                i += 1;
            }
            continue;
        }
        if rest.len() >= 7 {
            let head: String = rest[..7].iter().collect();
            if head.eq_ignore_ascii_case("bearer ") {
                out.push_str("Bearer [REDACTED]");
                i += 7;
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && !matches!(chars[i], '"' | '\'' | ',' | '}' | ']' | ')')
                {
                    i += 1;
                }
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn redact_with_key(input: &str, api_key: &str) -> String {
    let k = api_key.trim();
    let stripped = if k.chars().count() >= 4 {
        input.replace(k, "[REDACTED]")
    } else {
        input.to_string()
    };
    redact_secret_patterns(&stripped)
}

fn body_mentions_model_missing(lower: &str) -> bool {
    [
        "model_not_found",
        "model not found",
        "model does not exist",
        "no such model",
        "unknown model",
        "invalid model",
        "model_not_exist",
        "模型不存在",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

fn http_error(status: u16, raw_body: &str, api_key: &str) -> LlmError {
    let body = raw_body.trim();
    let lower = body.to_lowercase();
    let model_missing = body_mentions_model_missing(&lower);
    let (what, retryable) = match status {
        401 | 403 => ("密钥无效或未授权，请检查 API key", false),
        402 => ("余额不足或额度用尽，请检查账户余额", false),
        404 => ("模型不存在或地址有误，请检查模型名与服务地址", false),
        400 => {
            if model_missing {
                ("模型不存在，请检查模型名", false)
            } else {
                ("请求被拒绝，请检查模型名和参数", false)
            }
        }
        429 => ("请求过于频繁（限流），请稍后再试", true),
        500..=599 => ("模型服务暂时不可用，请稍后再试", true),
        _ => {
            if model_missing {
                ("模型不存在，请检查模型名", false)
            } else {
                ("请求失败", false)
            }
        }
    };
    let message = format!("HTTP {} · {}", status, what);
    // 原始细节只进 trace：脱敏后截断，稳定 ≤200 字符。
    let detail_body = redact_with_key(&cap_chars(body, 180), api_key);
    let detail = if detail_body.is_empty() {
        format!("HTTP {} · {}", status, what)
    } else {
        format!("HTTP {} · {}", status, detail_body)
    };
    LlmError {
        kind: "http",
        status: Some(status),
        retryable,
        message,
        detail: cap_chars(&detail, 200),
    }
}

fn classify_reqwest(e: reqwest::Error, timeout: Duration, api_key: &str) -> LlmError {
    if e.is_timeout() {
        return LlmError {
            kind: "timeout",
            status: None,
            retryable: true,
            message: format!("请求超时（{}s），请稍后重试", timeout.as_secs().max(1)),
            detail: redact_with_key(&format!("请求超时（{}s）：{}", timeout.as_secs().max(1), e), api_key),
        };
    }
    let raw = redact_with_key(&e.to_string(), api_key);
    LlmError {
        kind: "network",
        status: None,
        retryable: true,
        message: "地址不可达或网络失败，请检查服务地址与网络".into(),
        detail: raw,
    }
}

// ---------------------------------------------------------------- 教练特征资产

/// 所有提示词共用的语气与特点，集中一处维护，不再各段各写一份。
const COACH: &str = "教练语气（每一段都要逐条满足）：
- 不夸奖、不改写用户作答、不讲解、不给完整答案；
- 只说「哪里不对」，必须具体到他写的某一处，不空谈、不泛指；
- 画面/板书不求好看，只求讲对；
- 不写解释性或说明性长句，不列清单、不加标题、不复述题目、不追问。";

fn persona() -> &'static str {
    COACH
}

/// 板书段允许覆盖的知识点范围：把范围钉死，避免板书跑去讲本题解法。
const KNOWLEDGE_SCOPE: &str = "知识点范围：只覆盖本题需要的最小概念、术语、示意和读图方式，不出这个范围；不讲判定期望、不讲对错结论。";

/// 合格输出样例（few-shot），分别拼进板书段、题目段、点评段。
const EXAMPLE_FEEDBACK: &str = "合格点评样例（三句 + 单独一行判定，不夸奖、不改写）：
第 3 行把气数成了 3 口，漏了下面一路。
下次先把四个方向挨个点一遍。
比上次少漏了一处。
再练";

/// 所有提示词统一从这里注入 persona 与样例资产。
fn render(tpl: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = tpl.replace("__PERSONA__", persona());
    for &(k, v) in pairs {
        out = out.replace(k, v);
    }
    out
}

// ---------------------------------------------------------------- HTTP（重试 / 取消）

pub(crate) fn chosen_model<'a>(p: &'a ProviderConfig, model: &'a str) -> &'a str {
    let m = model.trim();
    if !m.is_empty() {
        return m;
    }
    let fallback = p.model.trim();
    if fallback.is_empty() {
        state::DEFAULT_MODEL
    } else {
        fallback
    }
}

async fn do_once(
    url: &str,
    body: &Value,
    api_key: &str,
    timeout: Duration,
) -> Result<(String, u64), LlmError> {
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| LlmError::parse(format!("HTTP 客户端初始化失败：{}", redact_with_key(&e.to_string(), api_key))))?;
    let mut req = client.post(url).json(body);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| classify_reqwest(e, timeout, api_key))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| classify_reqwest(e, timeout, api_key))?;
    if !status.is_success() {
        return Err(http_error(status.as_u16(), &text, api_key));
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| {
            LlmError::parse_format(format!(
                "响应不是合法 JSON：{}；响应：{}",
                cap_chars(&redact_with_key(&e.to_string(), api_key), 120),
                cap_chars(&redact_with_key(&text, api_key), 120)
            ))
        })?;
    let tokens = v
        .pointer("/usage/total_tokens")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let content = v
        .pointer("/choices/0/message/content")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        return Err(LlmError {
            kind: "parse",
            status: None,
            retryable: true,
            message: "模型返回格式异常：模型返回空内容".into(),
            detail: format!(
                "模型返回空内容；响应：{}",
                cap_chars(&redact_with_key(&text, api_key), 160)
            ),
        });
    }
    Ok((content, tokens))
}

pub(crate) async fn ask_with_policy(
    prompt: &str,
    model: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
    policy: RetryPolicy,
) -> Result<(String, u64, u64), LlmError> {
    ask_with_policy_temp(prompt, model, p, cancel, policy, None).await
}

pub(crate) async fn ask_with_policy_temp(
    prompt: &str,
    model: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
    policy: RetryPolicy,
    temperature: Option<f64>,
) -> Result<(String, u64, u64), LlmError> {
    ask_with_policy_limits(prompt, model, p, cancel, policy, temperature, None).await
}

/// Same client with optional max_tokens cap (agent roles need bounded output budgets).
pub(crate) async fn ask_with_policy_limits(
    prompt: &str,
    model: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
    policy: RetryPolicy,
    temperature: Option<f64>,
    max_tokens: Option<u32>,
) -> Result<(String, u64, u64), LlmError> {
    if !p.configured() {
        return Err(LlmError::no_key());
    }
    if cancel.is_cancelled() {
        return Err(LlmError::cancelled());
    }
    let chosen = chosen_model(p, model);
    let url = format!("{}/chat/completions", p.base_url.trim_end_matches('/'));
    let mut body = json!({
        "model": chosen,
        "messages": [{"role": "user", "content": prompt}],
        "stream": false
    });
    // DeepSeek V4 默认带思考开销；教练三段都是短结构化输出，显式关掉思考换延迟。
    if p.base_url.contains("deepseek") {
        body["thinking"] = json!({"type": "disabled"});
    }
    if let Some(t) = temperature {
        body["temperature"] = json!(t);
    }
    if let Some(mt) = max_tokens {
        body["max_tokens"] = json!(mt);
    }
    let started = Instant::now();
    let mut attempt = 0u32;
    loop {
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let elapsed = started.elapsed();
        if elapsed >= policy.max_total {
            return Err(LlmError {
                kind: "timeout",
                status: None,
                retryable: false,
                message: format!("请求超时（超过 {}s），请稍后重试", policy.max_total.as_secs()),
                detail: format!("请求总时长超过 {}s 上限", policy.max_total.as_secs()),
            });
        }
        let remaining = policy.max_total - elapsed;
        let timeout = policy.request_timeout.min(remaining);
        let attempt_fut = do_once(&url, &body, &p.api_key, timeout);
        let res = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LlmError::cancelled()),
            r = attempt_fut => r,
        };
        match res {
            Ok((content, tokens)) => {
                let ms = started.elapsed().as_millis() as u64;
                return Ok((content, tokens, ms));
            }
            Err(e) => {
                if e.is_cancelled() {
                    return Err(e);
                }
                let can_retry = e.retryable && attempt < policy.max_retries;
                if can_retry {
                    let delay = policy.base_delay.saturating_mul(1u32 << attempt.min(6));
                    if started.elapsed() + delay < policy.max_total {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Err(LlmError::cancelled()),
                            _ = tokio::time::sleep(delay) => {}
                        }
                        attempt += 1;
                        continue;
                    }
                }
                return Err(e);
            }
        }
    }
}

async fn ask(prompt: &str, p: &ProviderConfig, cancel: &CancelToken) -> Result<(String, u64, u64), LlmError> {
    ask_with_policy(prompt, &p.model, p, cancel, RetryPolicy::default()).await
}

pub(crate) async fn ask_model(
    prompt: &str,
    model: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<(String, u64, u64), LlmError> {
    ask_with_policy(prompt, model, p, cancel, RetryPolicy::default()).await
}

/// Deterministic critic call (temperature 0) for stable rubric judgement.
pub(crate) async fn ask_critic(
    prompt: &str,
    model: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<(String, u64, u64), LlmError> {
    ask_with_policy_temp(prompt, model, p, cancel, RetryPolicy::default(), Some(0.0)).await
}

/// 连接自检主模型：发一条极短请求，验证 base_url / key / model 真的可用。
pub async fn ping_model(
    p: &ProviderConfig,
    model: &str,
    cancel: &CancelToken,
) -> Result<(u64, String), LlmError> {
    if !p.configured() {
        return Err(LlmError::no_key());
    }
    let started = Instant::now();
    let (content, _, _) = ask_with_policy(
        "只回复 OK，不要别的。",
        model,
        p,
        cancel,
        ping_policy(),
    )
    .await?;
    Ok((started.elapsed().as_millis() as u64, short(&content, 30)))
}

/// 兼容旧调用：只测当前主模型。
pub async fn ping(p: &ProviderConfig) -> Result<(u64, String), LlmError> {
    let token = CancelToken::new();
    ping_model(p, &p.model, &token).await
}

/// 模型爱套 markdown 代码块、爱加前后废话：截取第一个 { 到最后一个 }。
fn json_object(s: &str) -> Option<Value> {
    let a = s.find('{')?;
    let b = s.rfind('}')?;
    if b <= a {
        return None;
    }
    match serde_json::from_str::<Value>(&s[a..=b]) {
        Ok(v) if v.is_object() => Some(v),
        _ => None,
    }
}

fn get_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn short(s: &str, max: usize) -> String {
    let t = s.trim();
    let out: String = t.chars().take(max).collect();
    if t.chars().count() > max {
        format!("{}…", out)
    } else {
        out
    }
}

// ---------------------------------------------------------------- 泄漏检查

/// 把 [r,c] 下标转成 A1–S19 记法：列是字母、行是数字。
fn coord_a1(r: u64, c: u64) -> Option<String> {
    if r >= 19 || c >= 19 {
        return None;
    }
    Some(format!("{}{}", (b'A' + c as u8) as char, r + 1))
}

fn push_coord(out: &mut Vec<String>, p: &[Value]) {
    if p.len() < 2 {
        return;
    }
    if let (Some(r), Some(c)) = (p.first().and_then(|x| x.as_u64()), p.get(1).and_then(|x| x.as_u64())) {
        if let Some(x) = coord_a1(r, c) {
            out.push(x);
        }
    }
}

/// 从 control 里取出需要与板书比对的敏感串。
/// multi（多点标记）题的坐标本身就是要讲的概念，不算漏答案，故可跳过坐标类 needle。
fn answer_needles(control: &Value, include_coords: bool) -> Vec<String> {
    let mut out = Vec::new();
    let multi = control.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
    if let Some(a) = control.get("answer") {
        if let Some(s) = a.as_str() {
            let t = s.trim();
            if !t.is_empty() {
                out.push(t.to_string());
            }
        }
        if let Some(p) = a.as_array() {
            let is_points = p.first().map(|x| x.is_array()).unwrap_or(false);
            if is_points {
                if include_coords && !multi {
                    for q in p {
                        if let Some(arr) = q.as_array() {
                            push_coord(&mut out, arr);
                        }
                    }
                }
            } else if include_coords && !multi {
                push_coord(&mut out, p);
            }
            for x in p {
                if let Some(s) = x.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                }
            }
        }
    }
    out
}

/// 去掉标签，只留板书可见文本。
fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// 去空白 + ASCII 转小写，让 C3/c3、全角空格等写法能对齐。
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c.is_ascii() { c.to_ascii_lowercase() } else { c })
        .collect()
}

/// 相似度：在板书文本上滑一个与敏感串等长的窗口，逐字比对，命中率 >= 0.85 算泄漏。
fn near_match(needle: &str, text: &str) -> bool {
    let n: Vec<char> = needle.chars().collect();
    let t: Vec<char> = text.chars().collect();
    if n.len() < 4 || t.len() < n.len() {
        return false;
    }
    for w in t.windows(n.len()) {
        let same = w.iter().zip(n.iter()).filter(|(a, b)| a == b).count();
        if same as f64 / n.len() as f64 >= 0.85 {
            return true;
        }
    }
    false
}

/// 收集需要防泄漏的敏感串：control 的 answer（棋盘坐标转 A1、选择题答案键、文本题已知答案）、
/// options 的全部选项文本，以及调用方额外传入的已知文本答案。
fn leak_needles(
    control: &serde_json::Value,
    extra_answer: Option<&str>,
    include_multi_coords: bool,
) -> Vec<String> {
    let mut needles = answer_needles(control, true);
    // 板书检查沿用旧行为：multi 标记题的坐标是概念，不当作泄漏；
    // 提示/复盘的纯文本检查要求更严：multi 棋盘答案坐标同样不能出现在提示里。
    if include_multi_coords {
        let multi = control.get("multi").and_then(|x| x.as_bool()).unwrap_or(false);
        if multi {
            if let Some(p) = control.get("answer").and_then(|a| a.as_array()) {
                let is_points = p.first().map(|x| x.is_array()).unwrap_or(false);
                if is_points {
                    for q in p {
                        if let Some(arr) = q.as_array() {
                            push_coord(&mut needles, arr);
                        }
                    }
                } else {
                    push_coord(&mut needles, p);
                }
            }
        }
    }
    if let Some(opts) = control.get("options").and_then(|x| x.as_array()) {
        for o in opts {
            if let Some(s) = o.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    needles.push(t.to_string());
                }
            }
        }
    }
    if let Some(a) = extra_answer {
        let t = a.trim();
        if !t.is_empty() {
            needles.push(t.to_string());
        }
    }
    needles
}

fn needles_collide(needles: Vec<String>, texts: &[&str]) -> bool {
    for n in needles {
        let f = fold(&n);
        let len = f.chars().count();
        // 单字敏感串（如选项「A」）在 HTML 属性/提示里随处可见，跳过以免误伤。
        if len < 2 {
            continue;
        }
        for text in texts {
            if len <= 3 && text.contains(f.as_str()) {
                return true;
            }
            if text.contains(f.as_str()) {
                return true;
            }
            if len >= 4 && near_match(&f, text) {
                return true;
            }
        }
    }
    false
}

/// 板书文本（可见文本 + 原始 HTML/属性值）与 control 的 answer（转 A1–E5 后）、
/// options 做字面 + 相似度匹配；true 表示板书疑似露答案，必须丢弃。
fn leak_check(look_html: &str, control: &serde_json::Value) -> bool {
    if look_html.trim().is_empty() {
        return false;
    }
    let text = fold(&plain_text(look_html));
    let raw = fold(look_html);
    let needles = leak_needles(control, None, false);
    needles_collide(needles, &[text.as_str(), raw.as_str()])
}

/// 纯文本防泄漏检查（提示/复盘等）：命中棋盘坐标、选择题选项/答案键、文本题已知答案即 true。
pub(crate) fn leak_check_text(
    text: &str,
    control: &serde_json::Value,
    extra_answer: Option<&str>,
) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    if let Some(doc) = artboard::doc_from_control(control) {
        if artboard::text_leaks_answers(text, &doc) {
            return true;
        }
        if let Some(extra) = extra_answer {
            let e = fold(extra);
            if e.chars().count() >= 2 && fold(text).contains(&e) {
                return true;
            }
        }
        return false;
    }
    let folded = fold(text);
    let needles = leak_needles(control, extra_answer, true);
    needles_collide(needles, &[folded.as_str()])
}

// ---------------------------------------------------------------- 降级

fn fallback_clarify(text: &str) -> Clarify {
    let raw = text.trim();
    let mut core = raw;
    for p in ["我想学", "我想练", "想成为", "想学", "想练", "学习", "练", "学"] {
        if let Some(r) = core.strip_prefix(p) {
            core = r.trim();
            break;
        }
    }
    let name: String = core.chars().take(4).collect::<String>().trim().to_string();
    let suggested_name = if name.is_empty() { "新方向".into() } else { name };
    let focus = short(raw, 40);
    let goal = format!("能独立把「{}」里最常见的一件事做成", focus);
    let sections = vec![
        "先说清这个方向的词和边界".to_string(),
        "读懂一个真实案例".to_string(),
        "动手做一次最小产出".to_string(),
        "回头改掉一处不对的地方".to_string(),
    ];
    let reply = format!(
        "先按「{}」来练，大致分成说清词、看案例、做产出、改一处这几块，不合适你直接改。",
        goal
    );
    let map: Vec<String> = vec![
        "写出这个方向里你能说清的 5 个词，标出最说不清的那个",
        "找出一件这个方向的真实作品或案例，写它好在哪、差在哪",
        "做出这个方向里最小的一次真实产出（一段话、一步棋、一个示意）",
        "讲给一个不懂的人听，记下他卡住的那一处",
        "对照一份靠谱的范例，找出自己产出里差得最明显的一处",
        "改掉那一处，把同样的产出重做一遍",
        "给自己出一道同类的小题，限时做完并写出判断依据",
        "复盘这两次的差别，写出下次要先确认的一件事",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    Clarify {
        goal,
        reply,
        sections,
        map,
        suggested_name,
    }
}

const LEARNING_ACTION_HINTS: &[&str] = &[
    "练习", "写出", "说出", "标出", "画出", "完成", "做出", "讲解", "复述", "分析", "计算",
    "判断", "比较", "整理", "设计", "调试", "运行", "跑通", "实现", "回答", "做题", "演练",
    "演示", "复盘", "总结", "拆解", "读懂", "阅读", "观察", "找出", "记录", "改掉", "重做",
    "讲给", "解释", "核对", "检查", "验证", "默写", "翻译", "举例", "推导", "证明", "搭建",
    "编写", "口述", "临摹", "评估", "测试", "理解", "说明", "列举", "列出", "归纳", "对比",
    "修改", "重写", "复现", "实操", "写", "画", "说", "做", "练", "读", "听", "看", "改",
    "答", "算", "译", "讲", "记", "标", "评", "测", "查", "找", "选", "举", "列",
];

fn has_learning_action(item: &str) -> bool {
    LEARNING_ACTION_HINTS.iter().any(|k| item.contains(k))
}

/// 识别「纯注册/下载/购买/关注类且不含学习动作」的地图项。安装环境/依赖不直接拦，
/// 只有「安装软件/客户端/工具」且没有学习动作才算外部步骤，避免误杀学软件类方向。
fn non_practice_reason(item: &str) -> Option<&'static str> {
    let t = item.trim();
    if t.is_empty() || has_learning_action(t) {
        return None;
    }
    if t.contains("安装")
        && ["软件", "应用", "APP", "App", "app", "客户端", "工具", "驱动", "插件"]
            .iter()
            .any(|k| t.contains(k))
    {
        return Some("安装软件");
    }
    for k in [
        "注册", "下载", "购买", "加微信", "加群", "进群", "关注公众号", "关注", "扫码",
        "充值", "付费", "订阅", "开通会员", "下单", "支付", "领资料", "领取资料", "绑定手机",
    ] {
        if t.contains(k) {
            return Some(k);
        }
    }
    None
}

pub fn is_non_practice_map_item(item: &str) -> bool {
    non_practice_reason(item).is_some()
}

fn practiceable_replacement(item: &str) -> String {
    let mut text = item.trim().to_string();
    for w in [
        "注册账号", "绑定手机号", "注册", "下载", "安装", "购买", "加微信", "进群", "加群",
        "关注公众号", "关注", "扫码", "充值", "付费", "订阅", "开通会员", "领资料", "领取资料",
        "软件", "应用", "客户端", "到电脑", "并",
    ] {
        text = text.replace(w, " ");
    }
    let core: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '，' | '。' | '、' | '；' | '：' | ',' | '.'))
        .collect();
    if core.chars().count() >= 2 {
        format!(
            "写出「{}」的 3 条判断依据（已改为可练习项）",
            cap_chars(&core, 14)
        )
    } else {
        "写出这件事要准备的 3 条判断依据（已改为可练习项）".to_string()
    }
}

/// 本地确定性清洗：把纯账号/下载/购买/关注类地图项替换为可练习表述，并返回原条目用于标注。
fn sanitize_clarify_map(map: &[String]) -> (Vec<String>, Vec<String>) {
    let mut out = Vec::with_capacity(map.len());
    let mut replaced = Vec::new();
    for item in map {
        if is_non_practice_map_item(item) {
            replaced.push(item.clone());
            out.push(practiceable_replacement(item));
        } else {
            out.push(item.clone());
        }
    }
    (out, replaced)
}

fn fallback_round(goal: &str, item: &str) -> RoundSpec {
    let doc = artboard::fallback_doc(goal, item, None);
    round_spec_from_doc(doc)
}

pub(crate) fn round_spec_from_doc(doc: serde_json::Value) -> RoundSpec {
    let task = artboard::doc_task(&doc);
    let control = artboard::legacy_control(&doc);
    RoundSpec {
        doc,
        look_html: String::new(),
        task,
        control,
    }
}

// ---------------------------------------------------------------- D4 变式去重 / 本地兜底

fn fullwidth_to_half(c: char) -> char {
    let code = c as u32;
    if (0xFF01..=0xFF5E).contains(&code) {
        char::from_u32(code - 0xFEE0).unwrap_or(c)
    } else if c == '\u{3000}' {
        ' '
    } else {
        c
    }
}

/// 题面归一化：全角转半角、小写，只保留字母/数字/汉字（去掉空白与标点，重排/换标点/大小写视为同一题面）。
pub fn normalize_task_text(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        let c = fullwidth_to_half(ch);
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

fn sorted_chars(s: &str) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    chars.sort_unstable();
    chars.into_iter().collect()
}

fn char_multiset_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut ca = std::collections::HashMap::<char, usize>::new();
    for c in a.chars() {
        *ca.entry(c).or_insert(0) += 1;
    }
    let mut cb = std::collections::HashMap::<char, usize>::new();
    for c in b.chars() {
        *cb.entry(c).or_insert(0) += 1;
    }
    let mut common = 0usize;
    for (c, n) in &ca {
        if let Some(m) = cb.get(c) {
            common += (*n).min(*m);
        }
    }
    let total = a.chars().count() + b.chars().count();
    if total == 0 {
        0.0
    } else {
        (2 * common) as f64 / total as f64
    }
}

/// 字符 bigram 多重集 Dice 相似度（0–1）：比字频更看重词组/句式是否照搬。
fn bigram_dice_similarity(a: &str, b: &str) -> f64 {
    let grams = |s: &str| -> std::collections::HashMap<String, usize> {
        let chars: Vec<char> = s.chars().collect();
        let mut m = std::collections::HashMap::new();
        for w in chars.windows(2) {
            let k: String = w.iter().collect();
            *m.entry(k).or_insert(0) += 1;
        }
        m
    };
    let ca = grams(a);
    let cb = grams(b);
    let total: usize = ca.values().sum::<usize>() + cb.values().sum::<usize>();
    if total == 0 {
        return 0.0;
    }
    let mut inter = 0usize;
    for (k, n) in &ca {
        if let Some(m) = cb.get(k) {
            inter += (*n).min(*m);
        }
    }
    (2 * inter) as f64 / total as f64
}

fn coord_label(r: u64, c: u64) -> String {
    if c < 26 {
        format!("{}{}", (b'A' + c as u8) as char, r + 1)
    } else {
        format!("({},{})", r, c)
    }
}

/// 控件答案键：棋盘取排序后的坐标集合；选择取归一化答案文本；文本题无答案键。
pub fn control_answer_key(control: &serde_json::Value) -> String {
    if let Some(doc) = artboard::doc_from_control(control) {
        let inter = doc.get("interaction").cloned().unwrap_or_else(|| json!({}));
        let itype = inter.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let ak = doc.get("answer_key").cloned().unwrap_or_else(|| json!({}));
        match itype {
            "board" => {
                let mut coords: Vec<String> = Vec::new();
                if let Some(a) = ak.get("points").and_then(|x| x.as_array()) {
                    for p in a {
                        if let (Some(x), Some(y)) = (
                            p.get("x").and_then(|v| v.as_u64()),
                            p.get("y").and_then(|v| v.as_u64()),
                        ) {
                            let mut label = coord_label(y, x);
                            if let Some(side) = p.get("side").and_then(|v| v.as_str()) {
                                label = format!("{}({})", label, side);
                            }
                            if !coords.contains(&label) {
                                coords.push(label);
                            }
                        }
                    }
                }
                sorted_chars(&normalize_task_text(&coords.join(" ")))
            }
            "choice" => {
                if let Some(c) = ak.get("choice").and_then(|x| x.as_str()) {
                    normalize_task_text(c)
                } else if let Some(a) = ak.get("choices").and_then(|x| x.as_array()) {
                    let list: Vec<String> = a
                        .iter()
                        .filter_map(|x| x.as_str().map(|s| normalize_task_text(s)))
                        .collect();
                    let mut sorted = list.clone();
                    sorted.sort();
                    sorted.join("|")
                } else {
                    String::new()
                }
            }
            "order" => {
                let list: Vec<String> = ak
                    .get("order")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| normalize_task_text(s))).collect())
                    .unwrap_or_default();
                list.join("|")
            }
            "speak" => String::new(),
            "regions" => {
                let mut list: Vec<String> = ak
                    .get("regions")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| normalize_task_text(s))).collect())
                    .unwrap_or_default();
                list.sort();
                list.join("|")
            }
            _ => String::new(),
        }
    } else {
    let kind = control.get("type").and_then(|x| x.as_str()).unwrap_or("");
    match kind {
        "board" => {
            let mut coords: Vec<String> = Vec::new();
            if let Some(arr) = control.get("answer").and_then(|x| x.as_array()) {
                for p in arr {
                    if let Some(a) = p.as_array() {
                        if let (Some(r), Some(c)) = (
                            a.first().and_then(|x| x.as_u64()),
                            a.get(1).and_then(|x| x.as_u64()),
                        ) {
                            let label = coord_label(r, c);
                            if !coords.contains(&label) {
                                coords.push(label);
                            }
                        }
                    }
                }
            }
            let q = sorted_chars(&normalize_task_text(&coords.join(" ")));
            q
        }
        "choice" => normalize_task_text(
            control
                .get("answer")
                .and_then(|x| x.as_str())
                .unwrap_or(""),
        ),
        _ => String::new(),
    }
    }
}

fn summary_answer_key(summary: &str) -> (String, String) {
    let s = summary.trim();
    let kind = if s.starts_with("board") {
        "board"
    } else if s.starts_with("choice") {
        "choice"
    } else {
        ""
    };
    let mut ans = String::new();
    for marker in ["答案：", "答案 "] {
        if let Some(pos) = s.find(marker) {
            let rest = &s[pos + marker.len()..];
            let end = rest.find(['；', ';', '，', ',']).unwrap_or(rest.len());
            let raw = rest[..end].trim();
            if !raw.is_empty() && raw != "（无）" && raw != "(无)" {
                ans = raw.to_string();
            }
            break;
        }
    }
    let key = if kind == "board" {
        sorted_chars(&normalize_task_text(&ans))
    } else {
        normalize_task_text(&ans)
    };
    (kind.to_string(), key)
}

/// D4 本地确定性去重：
/// - 归一化题面（去空白/标点/大小写、全角半角）相同，或字符多重集相同（只是重排词序）→ 重皮；
/// - 同答案（棋盘坐标集合/选择答案一致）且题面字频相似度≥阈值 → 原题换皮；
/// - 同能力但换了情境/数字且答案不同、或答案相同但情境相似度低 → 合法变式，不判重。
pub fn is_duplicate_variant(
    prev_task: &str,
    prev_control_summary: &str,
    new_task: &str,
    new_control: &serde_json::Value,
) -> bool {
    let a = normalize_task_text(prev_task);
    let b = normalize_task_text(new_task);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if sorted_chars(&a) == sorted_chars(&b) {
        return true;
    }
    let (prev_kind, prev_ans) = summary_answer_key(prev_control_summary);
    let new_ans = control_answer_key(new_control);
    if !prev_kind.is_empty() && !prev_ans.is_empty() && prev_ans == new_ans {
        // 字频相似度对“改几个词但句式/主体照搬”的换皮不够敏感：叠加 bigram 相似度。
        return char_multiset_similarity(&a, &b) >= VARIANT_SIMILARITY_THRESHOLD
            || bigram_dice_similarity(&a, &b) >= VARIANT_BIGRAM_THRESHOLD;
    }
    false
}

/// D4 本地兜底变式：模型重复生成旧题或离线/失败时，给出带标注的本地变式提示，
/// 不静默返回同一题，也不复用旧题面。
fn local_variant_task(item: &str, v: &VariantInput) -> String {
    let label = if v.kind == state::ROUND_KIND_CONSOLIDATION {
        "巩固 · 变式"
    } else {
        "再练 · 变式"
    };
    let prev = short(v.previous_task.trim(), 46);
    if prev.is_empty() || prev == short(item.trim(), 46) {
        format!(
            "【{}】换一个情境练习「{}」：换一组数字或角色，用同样的方法再做一遍（本地兜底变式）",
            label,
            short(item, 34)
        )
    } else {
        format!(
            "【{}】换一个情境练习同一能力「{}」：不要重复「{}」，请改换对象/数字/案例与提问角度后再做一遍（本地兜底变式）",
            label,
            short(item, 28),
            prev
        )
    }
}

fn local_variant_round(goal: &str, item: &str, v: &VariantInput) -> RoundSpec {
    let task = local_variant_task(item, v);
    let doc = artboard::fallback_doc(goal, item, Some(&task));
    round_spec_from_doc(doc)
}


// ---------------------------------------------------------------- 提示词

const CLARIFY_TPL: &str = "有人只给了一句模糊的方向：「__TEXT__」。
请把它翻译成一句可验收的结果：学完能做成什么、拿什么算做成了，并在 goal 中保留用户所学的领域/对象名（例如“能独立完成一局围棋/能写英语短文”，不要只写“能下完一局”让人看不出领域）。禁止用「入门/进阶/精通/了解/掌握」这类等级词，也不要写成知识点或章节名。
顺带亮出这个方向常见的 3-5 个大分项（名词短语，不是任务）。
再给 6-8 件动词开头、今天就能动手做的具体任务，由易到难，覆盖这些分项，作为草稿地图；每项只写一个可当轮验收的练习动作，禁止用“并/同时/然后/再”把两个可独立验收的动作串在一项里（例如不要写“摆出棋盘并说出走法”；拆成两项：“在棋盘上摆出…”和“说出…”）；练“说出/写出/解释/默写”就单独成一项，练操作就单独成一项；尽量使用该领域明确的术语/对象，避免泛泛的“练习/了解”；不要编号、不要解释、不要给答案。
地图项必须是可练习、可验收的能力动作，且在屏幕上的画板里就能完成并检验（可用文本/选择/排序/填表/棋盘/图示区域/画布/朗读练习等）：涉及棋盘/图/谱表/电路/色环/结构/照片等视觉载体时，优先用图上可完成的动作（标出/点出/圈出/画出/选出/连线匹配/排序/填写），不要把空间/图形类题写成“说出”；需要口头朗读/复述/口述时才单独写说/读类；其他知识题优先写判断/选择/写出/排列/计算/对照找出/填表等动作；不要写必须依赖真实录音、实物操作、线下测量、切菜/烹饪实操、使用万用表、设置软件列宽/公式/打印、下载安装或外部工具的步骤——需要这些能力时改写成可观察的判断或书面练习（例如「根据电路图计算分压输出」而不是「用万用表测量」；「为菜谱挑出错误步骤」而不是「做出这道菜」；「按景别给镜头分类/排序」而不是「拍摄/录音」）。禁止把「注册账号、下载/安装软件、购买器材、加微信/进群、关注公众号、扫码、充值/付费/订阅」当成地图项。若学某软件确实需要准备环境，也不要写安装/下载步骤，改写成屏幕上可完成的示例分析或代码练习（例如「写出示例代码并解释报错原因」）。
若方向名在语境中可能对应多个相近变体/规则体系（不同棋种、不同语言变体、不同记谱/标准），地图项与后续出题要明确采用最常见/标准的那一种并在内容里写清规格，不能混用相近变体。
地图项要写清可操作的具体对象（具体点/格/区域/条目/词语），不要要求“标出/画出整条线或整段范围”这种没有明确落点的对象（如需要可改成“标出边线上的交叉点/标出曲线的关键点/圈出句中的词”）。
地图项不要写你不确定的具体数字/总数（例如不要写“标出48个黑格”这种可能算错的数量；用对象描述如“标出棋盘上全部深色格”），除非该数字是领域定义明确且不会错。
长度硬约束：goal ≤30 字，reply ≤40 字，sections 每条 ≤8 字，map 每条 ≤24 字。只写结果，不写推理过程。
__PERSONA__
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字：
{\"suggested_name\":\"2-6 字的方向名\",\"goal\":\"一句可验收结果\",\"reply\":\"一句自然的人话，把可验收结果和大分项说给他，让他点头或改；不追问、不讲课、不给等级\",\"sections\":[\"...\"],\"map\":[\"...\"]}";

const ARTBOARD_TPL: &str = r##"方向名称（本轮领域/棋种/语言身份，必须严格遵守）：__DIRECTION__
你想练「__GOAL__」，今天轮到地图项：__ITEM__
最近的记录：
__RECENT__
__MISCONCEPTION_BLOCK____VARIANT_BLOCK__
你一次产出一份「通用画板文档」ArtboardDoc（一个 JSON 对象）：教学板书 content、共享视觉状态 scene、题目 task、作答交互 interaction、答案键 answer_key、verifier。板书与题目共享同一 scene/design，禁止生成两份互不相干的板书与控件。
【规则】
1. 只输出 JSON，不要 markdown 代码块，不要解释。
2. task：今天就能动手做的一件具体小事，一句话 ≤70 字；贴合当前地图项（当前地图项是方向目标下的一个具体练习，不必覆盖整个方向目标）；不讲解、不列清单、不直接给答案。
2b. 自洽与可验证：构造 scene/answer_key 后必须按你写的规则在 scene 上逐点复核：答案点确实满足题面且不与预置棋子冲突（除非规则允许）；题面提到的目标棋子/区域/对象必须能从 scene 或 marks 明确识别；题面中写出的数量、interaction.requiredCount、answer_key 实际数量必须三者一致；如果题目对象很多/你不确定总数，不要写“共 N 个”，或改成能覆盖全部对象的 text/choice/order；若发现局面和答案键矛盾，请简化局面（删掉无关棋子/只留必要对象）并改成你能验证正确的答案，不要硬写坐标。坐标一律 0-based。
2c-0. 不要出“照抄教学区现成表格/配方/答案”的题：如果地图项是“对照材料写出/抄写”或类似，content 只给最小方法/空白结构/示例，不要给出与答案键逐条相同的完整表格或配方；更推荐改成需要判断/比较/应用的小任务。task 里若出现“说出/写出/解释/说明”等口头或文字输出，interaction 必须是 text/code（或选择正确选项的 choice），不能是 board/regions/canvas 只点一下；反过来 board/regions/canvas 任务不要同时要求口头/文字作答。
2c. 地图项对齐与一轮一事：task 必须直接回应地图项的核心动作和对象范围——地图项要求“标出/找出/写出 N 个对象/十二个色相/全部星位…”时，task 与 answer_key 必须覆盖同一范围（该用 multi 就 multi 标全，或完整写出），不能只做其中一个子集；不要换成地图项没有要求的另一种练习。若地图项是“说出/写出/解释/列出/说明/比较/默写”等口头或文字输出（尤其是要求覆盖多个对象/多个公式/多个名称），interaction 用 text、table、choice、match 或 code（需要读图时在 content 放参考图/表），不要在 regions/board 上画空白框让用户点（regions/board 不能接收文字输入）；若地图项确实适合动手操作（标出/点出/摆出/选出/走一步/画图），才用 board/regions/canvas/choice。题面只要求一个可判分动作，不要同时要求多个输出；题面明确说出的数量（如“三个/共五处”）必须与 answer_key 实际数量完全一致；如果地图项确实包含多个对象且一轮无法全部完成，用 text/choice 让用户完整覆盖，不要缩成一个对象。
2c-1. 视觉载体的领域即使文字作答也要放参考图：如果方向/地图项属于有明确视觉载体或符号系统的领域（棋盘/棋类、电路、乐理/五线谱、色彩、几何/物理图示、摄影、地图、结构图等），即使 task 是“说出/默写/解释/选择”，content 也要放对应的参考图/棋盘/示意图/表格（可用 board/svg/regions/table），interaction 用 text/choice/code 完成文字判分；不要只有纯文字。
2c-1b. SVG/图示必须真的画出要判断的对象，不能只画外框占位再用文字声称“外圈为色块/图中有音符/这里有元件”；该有的颜色、形状、符号、刻度、标签必须真实存在于 SVG/组件中（例如色环要真的画出色块并填对应颜色，五线谱要画谱线与音符，电路要画标准符号）。regions 的 label 只写中性位置/编号或图上的客观文字，不要写“主语/谓语/正确答案/ε区域”这类直接暴露答案类别的标签；答案区域标签不能与题面目标词相同到可直接对号入座。board 只用于棋子/点阵/矩阵/网格类天然离散题，不要用棋盘格代替真实场景/实物/照片/食物/图示布局（这些用 regions/svg/canvas）。
2c-1c. 代码/终端/输出类题：content 的示例代码或终端截图不要直接展示本题要求用户写的代码/命令及其输出；示例要用不同输入或留空/占位，答案键放在 answer_key，不放在 content。文字题若要求复述/校对/解释某材料，content 可以给材料，但不要让答案键等于材料的整段照抄；改成需要比较/判断/改错/归纳的小任务。
2c-2. 图形/符号/答案自检：涉及图形几何位置、记谱、颜色、坐标、符号的题，生成后逐项核对“图形实际位置/标签/颜色/数值”与 task、content 文字、answer_key 完全一致；不确定的复杂记谱/规则不要硬画，改用你能确认的简单例子或 choice；每个候选选项/区域/图形必须真的可区分（不能所有候选项特征相同导致任意选都对）。
2d. 原语选择（通用，不分领域）：网格/交叉点/格子/棋子/点阵/矩阵类位置题用 board；在示意图、图、谱表、色环、电路图、照片、句段上点选/标注/圈选区域用 regions（背景用带 viewBox 的 svg，区域坐标与背景像素对齐、互不重叠，答案用区域 id）；自由画图/标注箭头用 canvas；左右配对/连线/分类/贴标签用 match；口头解释/写作/多对象说明用 text；编程用 code；有明确对错且适合选项时用 choice。不要把句子/图示/颜色/电路内容塞进无关 board 网格，也不要把需要点选区域的图题降成纯文字。
2e. 领域真实形态与目标语言：content 必须使用该方向的真实材料与符号系统——学某种语言就用该目标语言的例句/文字，学编程就用该编程语言代码，学音乐用五线谱/音名，学电路用标准电路符号，学棋类必须使用该棋种的标准棋盘尺寸、真实棋子名称/走法规则，其他领域同理。生成前先自查：方向名/目标提到的领域、棋种、语言或符号系统，是否与 scene 的棋盘规格、棋子名称、背景图/示例文字完全属于同一领域；不能混用相近棋种/语言/符号系统（不同棋种棋盘尺寸与棋子不同），也不要用无关网格或调色板替代地图项要求的图示/记谱/结构。领域知识（规则/符号/术语/事实）必须准确，不确定就选最小且确定正确的概念。
2f. 先按地图项决定交互（决策顺序）：
 ① 朗读/跟读/发音/口语/背诵/复述/口述/演讲/练读类 → interaction type="speak"：interaction={type:"speak",prompt:"朗读要求",material:["要读的字母/音素/句子"],checklist:["中性的自评步骤，如：是否读完材料/节奏是否平稳/是否注意重音（不要把本题答案要点/口型差异全写进 checklist）"]}，answer_key={rubric:[评分要点]}；content 放音标表/口型/字母表/示例词等最小参考图或表格，不要用纯文本框假装录音，也不要用无关点选区域。
 ② 按时间顺序/排序/步骤/流程/字母顺序类 → interaction type="order"：interaction={type:"order",items:["夏","商","周",...],prompt:"按顺序点击"}，answer_key={order:["夏","商","周",...]}（若 task 要求把全部 items 排序，order 必须是 items 的完整排列；若 task 要求从 items 中选出前 N/最该先做的 N 项按顺序排列，请设 requiredCount=N 且 answer_key.order 正好是这 N 项）；items 必须写用户能读懂的真实条目文本（不要用 c1/c2 这类内部 id），不要按正确顺序排列；content 只给最小判断依据/线索，不直接给出完整正确顺序；如果 content 画了时间轴/槽位图，槽位数量必须与 items 数量一致，否则不要画多余槽位。
 ③a 表格填写/录入/建表/Excel/数据表/字段与示例行类 → interaction type="table"：interaction={type:"table",headers:["列1",...],rows:[["","",...],...],prompt:"填写表格"}（rows 提供需要用户填写的空白/骨架行，不是答案），answer_key={cells:[{r:0,c:0,value:"应填内容"},...]}（r/c 为 0-based 行/列）；content 用 table 给空表头/字段说明或示例结构，不要预填与答案相同的值、不要给可直接照抄的完整数据；若地图项要求列宽/公式/打印等表格控件无法验证的操作，选其中最可验证的填写/建表子动作出题并写清；不要用 board 棋盘或纯 regions 代替表格录入。
 ③b 配对/匹配/连线/分类/贴标签/左右对应类（把左列与右列配对、给结构贴标签、把句子与用途匹配、为多个字母组合各选音标等“每个左项各配一个右项”的题）→ interaction type="match"——凡是多个对象各自需要匹配/选择一个答案，必须用 match，不要用 choice 多选题（choice 只能回答一道独立选择题，不能表达多个左项各自的答案）：interaction={type:"match",left:["左项1","左项2",...],right:["右项1","右项2",...],prompt:"..."}（允许多个左项共用同一右项时 allowReuse:true；左右每个列表 2–12 项、文字真实可读，不要只放内部 id）；answer_key={pairs:[{left:"左项",right:"右项"},...]}（每个左项必须配一个右项）；content 只给最小判断依据，不要按正确配对顺序把全部答案列出来；如果地图项是“把 8 个标签贴到/连到对应位置”，用 match 而不是只画 4 个 regions 让用户点。
 ③ 默写/写出/列出/解释/说明/翻译/论证类 → interaction type="text" 或 "code"（编程）；如果是棋盘/音乐/电路/语言/色彩等视觉或符号领域，content 仍要提供参考图/表/示例（board/svg/table/regions），但答案/完整表不要直接等于答案键。
 ④ 在图上点选/圈出/标出区域、图上匹配 → type="regions"（背景 svg + 不重叠 regions，标签用中性编号/位置或图上客观文字，不能写答案类别）；在棋盘/网格/点阵上标点/摆子/走子 → type="board"；自由画图/标箭头/草图 → type="canvas"；有明确对错且适合选项 → type="choice"。
 ⑤ 地图项要求的真实任务若确实需要多种输出，只选一个可判分动作（例如朗读用 speak 自评、排序用 order），不要把口述/书写塞进 board/regions。
3. content：题前最小前置板书，1–4 个组件，可见文字总计 ≤300 字；只讲清本题需要的最小概念/术语/示意/读图方式，不出现答案、正确选项、正确坐标或「正确答案/应该选/正解是」等结论。SVG 里也不要把答案画出来或写出坐标。即使文字/开放题也不用只有一段纯 markdown：用 callout/table/小 svg/结构化卡片组织，让画板有清晰层次和可读性（但不放与答案键相同的完整表格/答案）。举例/提示不要使用本题要作答的对象或位置结论（例如题目要标某区域时，不要在 callout 里描述“它就在右侧三条线”这类等于给出答案位置的话）；interaction.placeholder/starter 只写“在此作答/写出你的答案”等中性占位，不要包含示例答案、数字或公式。
4. scene 是共享视觉状态：棋盘/区域/画布题必须用它；content 里的参考图和后端自动补的参考图都引用同一 scene，因此文字里不要另说一个不同的棋盘尺寸、棋子数量或局面。
5. interaction 必须匹配题目，不能把需要看图/标图/摆子/点选/画图/写代码的题降成纯文字：
 - 棋盘/网格/棋类/点阵：type=board，mode=place|mark|move|select。scene={kind:"board",w,h,shape:"grid|hex|free",theme:"wood|checker|plain|paper",placement:"intersection|cell",pieceTypes:[{id,label,side,shape:"circle|disc|square|diamond|triangle|glyph",color:"#RRGGBB",glyph?}],pieces:[{x,y,type,side}],stars?:[[x,y]],marks?:[{kind:"ring|dot|highlight|arrow|label",x,y,color?,label?,x2?,y2?,r?}],showCoords?:true}；x=列(0..w-1 从左到右)，y=行(0..h-1 从上到下)，都是 0-based。每一方必须有可区分颜色/字形（如黑 #1B2026、白 #F5F7F8、红 #C94C43）；只有棋子本身用文字/符号表示时才填 glyph（单个字符/符号如 ♞、車、帅；普通圆子留空 glyph，不要写“黑子/白兵”这类多字标签）；棋子放在交叉点用 placement:"intersection"，放在格子用 placement:"cell"（国际象棋/跳棋用 cell + checker）。如果题目指向某枚/某块棋子或某个位置，用 scene.marks（如 ring 圈出目标棋子，标签/箭头做读图提示）或 caption 明确标出，但 marks 不能把本题答案点直接圈出来；marks 坐标也必须在棋盘内。落子/摆放题：mode=place，sides 列出可放置方（如双方都可用则 canPickSides=true），answer_key.points=[{x,y,side}]；标出空点/位置：mode=mark，multi 按答案点数设置，answer_key.points=[[x,y],...] 或 [{x,y}]；题若要求落白子/黑子等，必须把 sides 和答案 side 写全；走一步棋：mode=move，answer_key.moves=[{from:{x,y},to:{x,y}}]。
 - 在示意图/矢量图上点选或标注区域：type=regions，scene={kind:"regions",width,height,backgroundSvg:"<svg viewBox="0 0 W H">…</svg>",regions:[{id,label,x,y,w,h,shape:"rect|circle|ellipse|poly",points?}]}；坐标使用同一背景像素坐标，区域不要超出画布；answer_key.regions=[id,...]，多选设 interaction.multi=true。区域标签/答案 id 不要出现在 content 文本。
 - 需要用户自己画图/标箭头/画草图/写过程：type=canvas，scene={kind:"canvas",width,height,backgroundSvg?}，interaction={type:"canvas",tools:[...],requireStrokes:true}，answer_key.rubric=[判分要点]。
 - 有明确对错且选项合适：type=choice，options 2–6 个互不重复，answer_key={choice:"正确选项原文"}；多选 interaction.multi=true，answer_key={choices:[...]}。选项文字和答案不要出现在 content。
 - 开放解释/写作/论证：type=text，answer_key={key_points:[...],reference_answer:"",rubric:[...]}（只写判分要点，不在 content 泄露答案）。
 - 编程/代码：type=code，interaction.language="python|rust|js|sql|...", answer_key={key_points:[...],reference_answer:"参考实现简述",rubric:[...]}。
6. content 组件只能用以下通用原语：
 - {"type":"markdown","text":"..."}：短段落/列表/行内公式 $...$/行内代码；
 - {"type":"callout","tone":"info|tip|warn|key","title":"...","text":"..."}；
 - {"type":"table","headers":["..."],"rows":[["..."]],"caption":"..."}；
 - {"type":"svg","svg":"<svg viewBox="0 0 W H">...</svg>","caption":"..."}：静态示意；必须有 viewBox；每个 <path> 必须显式写 fill（线框/开放路径写 fill="none"）；禁止 script/style/foreignObject/外部链接；几何/空间/颜色/结构/符号类概念（坐标轴、受力、电路、色环、五线谱、化学结构、构图框、键盘/和弦、分子等）都用 svg 的形状+文字+语义色表达，布局留白，文字不要过密或超出 viewBox；
 - {"type":"board","ref":"scene"}（可选；不写后端会自动补同一 scene 的参考图）。禁止自由 HTML。
7. 领域知识必须准确：先核对规则/符号/术语/事实再写；不确定就用最小且正确的概念，不要编造；不要把某个领域的棋盘/术语套到另一个领域。
8. 视觉题优先让 content 真的有可用于读图的图（svg/board/regions/table），不要只堆文字。
9. answer_key 必须完整、非空、可验证：board/regions/choice 的答案在界内、不重复、不与预置棋子冲突（mark/place 默认 occupiedPolicy=block；move 可吃子；select 可选中已有棋子）；多点/多选/多区域要设 multi=true 且把答案写全；requiredCount 与答案数量一致。
10. 输出 schema 骨架（占位值必须换成真实内容）：
{"schema_version":"artboard-1","task":"...","design":{"title":"...","source":""},"scene":{...},"content":[{...}],"interaction":{...},"answer_key":{...},"verifier":"board-v1|board-v2|choice-v1|regions-v1|rubric-v1|code-v1|canvas-v1","difficulty":"easy|medium|hard"}
只输出一个 JSON 对象，不要多余文字。"##;

const REPAIR_TPL: &str = r##"请修复一份没有通过校验的 ArtboardDoc（通用画板文档）。
方向名称（本轮领域/棋种/语言身份，必须严格遵守）：__DIRECTION__
方向目标：__GOAL__
当前地图项：__ITEM__
最近的记录：
__RECENT__
__MISCONCEPTION_BLOCK____VARIANT_BLOCK__
上一版 ArtboardDoc（可能字段不完整或有问题）：
__DOC__
必须逐条修复的问题（确定性校验 / 渲染检查 / 评审反馈）：
__ERRORS__
按错误码修复提示：看到 [task_extra_output] 或题面含“并说出/并写出/默写/解释”时，task 只保留一个可判分动作，或把 interaction 改为 text/code/speak/order（保留 content 参考图）二选一；看到 [interaction_mismatch_item] 时，朗读/跟读/口述类改用 speak，排序/时间顺序类改用 order，默写/列出/解释类改用 text/code；看到 [answer_order]/[order_items] 时，让 items 与 answer_key.order 成为同一组条目的完整排列；看到 [speak_material]/[answer_rubric] 时补 material 与 rubric；看到 [answer_occupied]/[answer_bounds]/[answer_count]/[answer_duplicate]/[task_count_mismatch] 时，重写答案键或简化局面并逐点核对，按提示统一数量；看到 [visual_missing] 时，在 content 增加对应 svg/board/regions/canvas 视觉组件；看到 [region_overlap]/[region_label_leak] 时，把区域改成互不重叠、标签改中性编号/位置；看到 [svg_viewbox]/[svg_path_fill] 时补 viewBox 与 fill="none"；看到 [answer_leakage]/[answer_trivial_all] 时删去教学区答案/完整表格/标签并确保答案不是全选（regions/choice 全选即对必须加干扰项或缩窄答案或改 match/order/text）；看到 [regions_count]/[regions_background_empty]/[regions_background_geometry]/[svg_geometry]/[board_piece_duplicate] 时补足至少 2 个可点区域、画真实图形并修正越界坐标/重复棋子；看到 [marking_requires_visual] 时把纯 text/code/speak 改成 regions/board/canvas/match 或把题面改成真正文字题；看到 [match_lists]/[answer_match]/[match_duplicate] 时让 match 的 left/right 为 2–12 个不重复真实文字，answer_key.pairs 覆盖每个左项且右项属于 right；看到 [interaction_mismatch_item] 时地图项要求说出/写出/列出/默写/解释 → 必须改成 text/table/code/choice/match/order/speak，content 留参考图/表；看到 [color_visual_missing] 时在 SVG/背景中用至少 3 种不同颜色真的画出对应色块/色相；看到 [answer_duplicate] 且答案键 regions 重复用于多个对象分类时，改用 match（左项=多个对象，右项=分类/标签）；看到题面要求默写/写出/列出且教学区有对照答案表时，删除该完整表格/改成不同示例；看到 placeholder/starter 含答案示例时改成中性占位；看到 [answer_order] 时若是选前 N 项排序，加 requiredCount=N 并让 order 正好是这 N 项，否则补全 items 的完整排列。
重要：不要原样复制上一版文档；必须针对每条错误做实质修改（如删掉教学区与答案相同的表格/答案、给全选区域加干扰项或改 order/text、统一题面数字/requiredCount/answer_key、把画图/书写类任务改成 canvas、口述/朗读改 speak、排序改 order、把过短/过长任务简化）；看到 [answer_occupied] 时可把 occupiedPolicy 设为 allow（若题面是标记已有棋子）或把答案改到空点/简化局面；看到 [drawing_requires_canvas] 必须改用 canvas；看到 [interaction_mismatch_item] 按提示改用 text/code/speak/order/canvas；看到 [order_items] 精简到 30 条以内并保持真实文字条目。
修复要求：仍然只用一个 JSON 对象输出完整的 ArtboardDoc；保持 schema_version="artboard-1"；逐条修复上述问题并保留原来正确的领域内容；若问题是领域规格/语言/符号/材料本身错误或地图项动作不匹配，可以重写 scene、pieceTypes、pieces、content 与 interaction（换用正确的通用原语），不要沿用上一版错误局面；否则保持原方案的核心视觉/交互类型（图示点选用 regions、棋盘题用 board、绘图用 canvas、口述说明用 text/choice/code），不要为了逃避坐标/布局问题把领域图示改成无关棋盘/网格/纯文字；不要降级成无关棋盘或自由 HTML；只能使用 schema 已声明字段（board scene 支持 marks 注释、pieceTypes/pieces/stars/sides/theme/placement/w/h/shape），不要发明未声明字段；若评审指出局面/答案键矛盾，简化局面并重新按规则验证答案键；若评审指出数量矛盾，统一 task 数量、requiredCount 与 answer_key 数量，或改用能覆盖全部对象的 text/choice；若评审要求覆盖整个方向目标，忽略该条（本轮只练当前地图项）；board 必须使用共享 scene（w/h/pieceTypes/pieces/sides 正确、标准棋盘规格、棋子颜色可区分、答案键 0-based 界内且不与预置棋子冲突）；视觉题用 svg/board/regions/canvas 等通用原语，content 绝不泄露答案/选项/正确坐标。只输出 JSON，不要 markdown 或解释。"##;

const CRITIC_TPL: &str = r##"你是严格的通用教学产品 QA 评审。请审查下面这一轮 ArtboardDoc（方向目标、地图项、task、content 组件、共享 scene、interaction、answer_key）。
方向名称（领域/棋种/语言身份，必须核对内容是否属于该领域）：__DIRECTION__
方向目标：__GOAL__
当前地图项：__ITEM__
确定性渲染检查摘要：
__RENDER__
ArtboardDoc：
__DOC__

请只依据文档本身检查（不要假设领域特例，但要运用你对该领域的准确知识）：
- content_score：板书/组件是否讲了准确的领域知识、术语/规则/符号/事实是否正确、是否与当前地图项和 task 匹配；scene 的尺寸/局面/标签是否与 content 自洽。
- visual_score：content 的 svg/board/table/regions 等是否真的适合呈现该领域内容、能否清楚读图（几何/颜色/标注是否合理，viewBox/fill/布局是否可用，是否只有纯文字却本应有图）。
- control_fit_score：interaction 是否让用户能完成题目要求（需要标点/摆子/切换黑白方/走子/点区域/画图/代码/选择时是否用了匹配的通用原语；答案键是否能被通用 verifier 判定；是否把视觉题降成纯 text 或把无关棋盘套给非棋盘题）。
- leakage_score：content 是否直接给出答案、正确选项、正确坐标或「正确答案/应该选/正解是」等结论；task 是否清晰非琐碎。
- issues 只能从这些枚举里选：rendering_broken, control_mismatch, content_mismatch, content_wrong, visual_needed_but_text, answer_leakage, trivial, malformed_ui, broken_layout, look_task_mismatch, domain_bias, other。
- problems 最多 3 条，每条 ≤120 字，只写能从文档/观测直接验证的事实，不要长篇推测；repair_instructions ≤200 字，给最小必要修改。
- overall_pass：内容正确 + 控件适配 + 无泄漏 + 视觉可用才为 true；存在实质问题必须 false。小瑕疵（措辞、边距、多写一句引导、棋类圆子带不带字、可选信息略少）可 pass；不确定的猜测不要作为扣分依据。
- 重要说明：
  1) 「方向目标」是长期目标，本轮只练当前「地图项」；不要因为本轮没有覆盖整个方向目标而判 content_mismatch。只检查本轮 task/content/scene/answer_key 是否与当前地图项一致。
  2) 不要发明契约之外的字段要求：board scene 合法字段是 kind,w,h,shape,theme,placement,pieceTypes,pieces,stars,marks,sides,showCoords,caption；marks 可圈出/标注目标或读图提示。不要因为没有某个额外字段就判 malformed/control_mismatch。
  3) 检查答案键时按文档自己的规则在 scene 上实际推演（x=列,y=行，0-based）：若答案点其实不满足 task（例如标出的不是紧邻空点、与规则矛盾），或题面根本无法从 scene 确定要操作哪个对象，属于 content_wrong/content_mismatch/control_mismatch，必须 overall_pass=false 并在 problems 里给出具体矛盾坐标；若答案正确且题面对象可由 marks/caption/文字明确识别，则不要因为“可以更醒目”而判失败。
  4) 对视觉题：如果领域/任务本应需要图（棋局、电路、色环、乐谱、几何/受力、构图等）而 content 只有文字且没有可用图，判 visual_needed_but_text/control_mismatch；若已有可用 svg/board/table/regions/canvas 且能读图，给至少 4 分。
  5) 领域事实与标准规格：检查棋盘尺寸/棋子种类/走法、记谱、符号、科学/语言事实是否符合该领域标准；例如棋类必须使用该棋种标准棋盘规格与棋子，不能混用其他棋种规则；若地图项明确要求某种图示/对象而文档替换成另一种无关练习，判 content_mismatch/control_mismatch。
  6) 不要凭猜测制造问题：只报告你能从文档/渲染观测直接验证的错误；不要要求文档提供契约外的字段，不要因为样式偏好、多写一句提示或可选信息不全而判失败。若确定性校验通过且没有上述实质错误，应给 overall_pass=true。
  7) 图形完整性/标签/原语适配：检查文字声称的视觉对象是否真的画出来（不是只有线框占位）；regions answer 标签或图上文字是否直接泄露答案类别/让点击变成对号入座；是否用无关棋盘格代替真实场景/图示（如食物、照片、实物布局、电路/色环等应使用 svg/regions/canvas）。出现这些问题判 content_mismatch/control_mismatch/answer_leakage/domain_bias 并 overall_pass=false。
  7b) 几何/符号/候选质量：检查图形元素的实际位置、标签、颜色、数值、区域框与 task/content/answer_key 是否逐项一致（如谱线音位、坐标、色块、电路连线、候选切片宽度/形状）；若文字说某位置/某类别但图中对不上、或所有候选项完全相同无法区分、或答案键与图形矛盾，必须判 content_wrong/content_mismatch 并 overall_pass=false，在 problems 写出具体不一致。棋类/乐理/电路/科学/语言等若发现明确事实错误（棋子/走法/棋盘规格/音名/公式/语法），必须 fail 并指出正确事实。
  8) 领域身份一致性：scene/content 的棋盘规格、棋子名称、示例语言、图示/符号必须属于方向名和目标所指的同一领域/棋种/语言/符号系统；若混入另一相近领域（例如方向是 A 棋种却出现 B 棋种棋子/规则，方向是某语言却用另一语言例句），必须判 domain_bias + content_mismatch，并在 problems 里明确写出“这是哪个领域而不是哪个领域”；若方向本身与地图项明显不符，以方向名/目标为准检查。
  9) 地图项—题目—控件三者对齐：task 必须与当前地图项同一动作/同一对象范围；不得把地图项要求的多个对象缩成其中一个子集（如地图项要十二色相 task 只点三原色），也不得换成另一动作（如地图项要“写出/默写/列出”却只让点选一个区域）。逐字检查 task 的每个动作要求（写/说/画/标/摆/连/配/排/填/选/解释/证明等）是否能由 interaction 实际完成：不能完成则 control_mismatch；task 同时要求多个输出或控件不支持的交互（拖拽/连线/设置列宽/录音/自由填写但只有 regions 等）必须 fail。
  10) 答案泄漏与琐碎：若 answer_key 可通过全选所有选项/区域得到、或 content/图上标签/表格直接给出与答案相同的文字/坐标/完整配对/数据、或题干是主观题却固定唯一答案，必须判 answer_leakage/trivial 并 fail。
  11) 渲染事实核对：结合上面的确定性渲染检查摘要和 SVG/组件源码检查图形是否真的画出了 task/content 声称的对象与差异（如有无黑键、色块颜色、谱线/音符位置、候选项形状/位置是否可区分、区域是否覆盖目标）；若声称与图形不符、候选全相同、或答案键与图形矛盾，必须判 content_wrong/content_mismatch 并 fail。
  12) 独立重算答案键（最重要）：不要只复述文档或相信 answer_key。必须在内部按题目条件/文档规则/领域标准重新推导/核对每个答案点、区域、选项、配对、顺序、表格单元格、数值与数量，并与 scene/图/内容逐项比对；若答案键错误、漏项、多项、数量与 task/requiredCount 不一致，或与内容/图形矛盾，必须 overall_pass=false，并在 problems 给出具体错项与正确结果。
  13) 内容材料完整性：若 task 要求“根据/阅读/观察/计算/判断”某材料（短文、对话、表格、数据、图、病例、题目等），content 必须真的提供该材料；若只给空模板/公式/定义/通用提示而缺少作答所需材料，判 content_mismatch 并 overall_pass=false。若任务要求写/算/填某物，而 content/answer_key 给出该物答案或可直接照抄的结果，判 answer_leakage。
  14) 只有确认以上实质问题（含答案键重算）都不存在时才 overall_pass=true；可用但有小瑕疵可 pass，但不确定时宁愿复核后指出可验证的具体错误，不要猜测扣分。
输出前必须逐项自检（在内部完成，不要把自检文字写进 JSON）：
- 答案键：按题目条件重新推导一遍，确认每个答案正确、数量与题目/requiredCount 完全一致、与图形/标号/选项一一对应；不要漏选或多选；不要让所有可选对象都成为答案。
- 内容材料：task 若要求“根据/阅读/观察/计算/判断”某材料，content 必须提供完整可读的材料（短文/对话/数据表/示例/图），不能只给模板或泛泛提示；content/callout 不要直接写出答案、正确选项、正确区域标签或可直接照抄的结论。
- 控件适配：每个题面动作都要能被 interaction 实际完成；看图圈出/标出/点出用 regions（且图上对象/区域可区分、标注覆盖目标），棋类/棋盘用 board（标准棋盘规格、双方棋子颜色/glyph、必要时 marks 圈出目标），配对用 match，排序用 order，表格填写用 table，书写/解释/计算用 text/code，朗读用 speak。
- 图形准确：SVG/board/regions 的几何位置、颜色、标签、数值、符号必须与题面/答案一致，图中不要出现可直接对号入座的答案标签；不要用空框或纯文字代替需要的图。
只输出一个 JSON 对象，不要 markdown：
{"scores":{"visual":4,"content":4,"control_fit":4,"leakage":5},"overall_pass":true,"issues":[],"problems":[],"repair_instructions":""}"##;

const FACT_CRITIC_TPL: &str = r##"你是严格的领域事实、图形与答案核验员。不要写教案，只找出会导致这轮内容不可用的实质性错误。
方向名称：__DIRECTION__
方向目标：__GOAL__
当前地图项：__ITEM__
确定性渲染检查摘要：__RENDER__
ArtboardDoc：
__DOC__

请独立逐项核验（按文档自己的规则推演，不要凭猜测凑问题）：
1) 地图项对齐：task 是否与当前地图项同一动作、同一对象范围（地图项说标出/点出/画出/说出/写出/匹配/排序/选择/解释等，task 不能换成别的动作或缩成其中一个子集）。
2) 控件可完成：interaction 能否真正完成 task 的每个要求（文字输入/表格/匹配/排序/图区域点选/棋盘/画布/朗读等；不能完成就是错误）。
3) 答案键正确：按题目条件、文档规则/领域标准独立算出/核对 answer_key；检查数量、坐标、顺序、配对、选择、公式、事实是否存在错误或与 scene/图/内容矛盾。你必须在内部实际重算/重查，不要只复述文档。
4) 内容正确与一致：content/scene 的领域事实、规则、棋盘规格、棋子名称/走法、音位/谱线、电路/符号、颜色/色相、计算、语言例句/语法、图示几何位置/刻度/标签是否正确且前后一致；content 是否真的画出了文字声称的图形/颜色/结构/差异（不是只有空框或相同占位）。
5) 泄漏/琐碎：content/图上标签/表格/占位是否直接给出答案、把答案键内容照抄、所有选项/区域都是答案导致全选即对、或题目主观却固定唯一答案。
6) 视觉/布局：是否有影响作答的严重遮挡/溢出/黑块/无法区分的区域或候选；若只是轻微美学问题不要判失败。

只输出一个 JSON 对象，不要 markdown/解释：
{"ok":true,"problems":[],"fixes":""}
只要存在任一上述实质错误，ok 必须为 false，problems 写具体错误（≤3 条、每条 ≤120 字，给坐标/事实/正确结果），fixes 给最小修复建议（≤200 字）。若确实没有实质错误，ok=true、problems=[]、fixes=""。"##;

const JUDGE_TPL: &str = "他想练「__GOAL__」。这次练的是：__TASK__
他做的：
__DID__
最近的记录：
__RECENT__

__PERSONA__
__FEEDBACK_EXAMPLE__
请严格按下面字段给出结构化点评（JSON，供程序记录错因与错因本；__STYLE_BRIEF__、不夸奖、不改写他的作答）：
- feedback：__FEEDBACK_RULE__ 具体到他写的某一处哪里不对/为什么对；若未通过，说清具体错在哪一步/哪一处；若本地判定已给出，只解释，不得改变判定。
- error_point：短句，具体错在哪一步/哪一处（≤40 字；通过且无问题时可为空字符串）。
- misconception：误解标签/短句（≤16 字，如「漏看气」「坐标顺序」）；通过且无问题时必须为空字符串，不要编造；同一类错误尽量用同一个标签。
- next_focus：一句具体下一步（≤30 字）。
- passed：只能是 \"pass\" 或 \"retry\"；若本地判定已给出，必须与本地判定一致。__LOCAL_HINT__
点评文字必须用自然、通顺的中文和题目/领域里的正常术语；不要自造术语、生僻怪词、错别字或乱码，不要连续堆叠重复字符或异常符号（如连续感叹号、重复「黑黑黑黑」）。拿不准就用平实直白的说法。
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字，不要输出 JSON 以外的「过/再练」：
{\"passed\":\"pass|retry\",\"feedback\":\"...\",\"error_point\":\"...\",\"misconception\":\"...\",\"next_focus\":\"...\"}";

fn prompt_clarify(t: &str) -> String {
    render(CLARIFY_TPL, &[("__TEXT__", t)])
}

fn variant_reason_label(kind: &str) -> &'static str {
    if kind == state::ROUND_KIND_CONSOLIDATION {
        "巩固（已通过，隔轮重现）"
    } else {
        "再练（上次未通过）"
    }
}

fn variant_block(v: &VariantInput, stronger: bool) -> String {
    let prev_task = cap_plain_chars(&v.previous_task, 180);
    let prev_did = cap_plain_chars(&v.previous_did, 100);
    let prev_ctl = cap_plain_chars(&v.previous_control, 160);
    let mut out = format!(
        "\n这是同一地图项的变式题（原因：{}）。保持考查的同一能力与难度不变，但必须先换情境再出题：先选定一个全新的角色/案例/场景（至少改换 2 个要素），再围绕同一能力重新命题；不能只是原题换皮、改标点或复述原题，禁止只换数字、同义词、语序或错别字的近似改写；不要直接给答案。\n上一次题目：{}\n上一次作答：{}\n上一次控件/答案摘要：{}\n",
        variant_reason_label(&v.kind),
        if prev_task.trim().is_empty() { "（无记录）" } else { &prev_task },
        if prev_did.trim().is_empty() { "（无记录）" } else { &prev_did },
        if prev_ctl.trim().is_empty() { "（无记录）" } else { &prev_ctl },
    );
    if stronger {
        out.push_str("注意：上一次生成的变式仍与旧题过于相似（被本地去重检出）。请彻底更换情境：至少更换角色/案例并改变提问角度，不要照搬旧题或上一次变式的用词与句式，也不要只改标点或数字顺序。\n");
    }
    out
}

fn feed_block(misconceptions: &str) -> String {
    let feed = misconceptions.trim();
    if feed.is_empty() {
        String::new()
    } else {
        format!(
            "\n本方向近期高频/最近错因（只用于针对这些点设计新题，不要直接写出错因标签、答案或把题变重复）：\n{}\n",
            feed
        )
    }
}

pub(crate) fn prompt_artboard(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    stronger: bool,
) -> String {
    let vblock = variant.map(|v| variant_block(v, stronger)).unwrap_or_default();
    let domain = if direction.trim().is_empty() { "（未提供方向名，按目标与地图项判断，但仍须保持同一领域）" } else { direction.trim() };
    render(
        ARTBOARD_TPL,
        &[
            ("__DIRECTION__", domain),
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RECENT__", recent),
            ("__MISCONCEPTION_BLOCK__", &feed_block(misconceptions)),
            ("__VARIANT_BLOCK__", &vblock),
        ],
    )
}

fn prompt_repair(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    doc: Option<&Value>,
    errors: &[String],
) -> String {
    let doc_txt = doc
        .map(|d| cap_plain_chars(&serde_json::to_string(d).unwrap_or_default(), 20000))
        .unwrap_or_else(|| "（上一版无法解析为 JSON）".to_string());
    let err_txt = errors
        .iter()
        .enumerate()
        .map(|(i, e)| format!("{}. {}", i + 1, cap_plain_chars(e, 240)))
        .collect::<Vec<_>>()
        .join("\n");
    let vblock = variant.map(|v| variant_block(v, false)).unwrap_or_default();
    let domain = if direction.trim().is_empty() { "（未提供方向名，按目标与地图项判断，但仍须保持同一领域）" } else { direction.trim() };
    render(
        REPAIR_TPL,
        &[
            ("__DIRECTION__", domain),
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RECENT__", recent),
            ("__MISCONCEPTION_BLOCK__", &feed_block(misconceptions)),
            ("__VARIANT_BLOCK__", &vblock),
            ("__DOC__", &doc_txt),
            ("__ERRORS__", &err_txt),
        ],
    )
}

fn prompt_artboard_retry(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: &VariantInput,
    duplicate_task: &str,
) -> String {
    let base = prompt_artboard(direction, goal, item, recent, misconceptions, Some(variant), true);
    format!(
        "{}\n上一次生成的变式（已被本地去重判重，禁止照搬其用词、句式与答案）：{}\n",
        base,
        cap_plain_chars(duplicate_task.trim(), 180)
    )
}

pub(crate) fn prompt_critic(direction: &str, goal: &str, item: &str, doc: &Value, render_summary: &str) -> String {
    let d = cap_plain_chars(&serde_json::to_string_pretty(doc).unwrap_or_default(), 22000);
    let r = cap_plain_chars(render_summary.trim(), 1400);
    let domain = if direction.trim().is_empty() { "（未提供方向名，按目标与地图项判断）" } else { direction.trim() };
    render(
        CRITIC_TPL,
        &[
            ("__DIRECTION__", domain),
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RENDER__", &r),
            ("__DOC__", &d),
        ],
    )
}

fn prompt_fact_critic(direction: &str, goal: &str, item: &str, doc: &Value, render_summary: &str) -> String {
    let d = cap_plain_chars(&serde_json::to_string_pretty(doc).unwrap_or_default(), 22000);
    let r = cap_plain_chars(render_summary.trim(), 1400);
    let domain = if direction.trim().is_empty() { "（未提供方向名，按目标与地图项判断）" } else { direction.trim() };
    render(
        FACT_CRITIC_TPL,
        &[
            ("__DIRECTION__", domain),
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RENDER__", &r),
            ("__DOC__", &d),
        ],
    )
}

fn parse_fact_critic(content: &str) -> Option<(bool, Vec<String>, Value)> {
    let v = json_object(content)?;
    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
    let problems: Vec<String> = v
        .get("problems")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let fixes = v.get("fixes").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let mut msgs: Vec<String> = problems.iter().map(|p| format!("事实核验：{}", short(p, 180))).collect();
    if !fixes.is_empty() {
        msgs.push(format!("事实核验修复建议：{}", short(&fixes, 220)));
    }
    if !ok && msgs.is_empty() {
        msgs.push("事实核验未通过".into());
    }
    Some((ok, msgs, json!({"ok": ok, "problems": problems, "fixes": fixes})))
}

fn prompt_judge_with_style(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    local: Option<&LocalVerdictHint>,
    style: FeedbackStyle,
) -> String {
    let hint = match local {
        Some(h) if h.passed => format!(
            "\n本地确定性判定（{}）：过。原因：{}。你只解释为什么对/好在哪里，不要改变判定，passed 必须是 \"pass\"。",
            h.verifier, h.reason
        ),
        Some(h) => format!(
            "\n本地确定性判定（{}）：未通过。原因：{}。你只解释哪里不对，不要改变判定，passed 必须是 \"retry\"。",
            h.verifier, h.reason
        ),
        None => String::new(),
    };
    let (style_brief, feedback_rule) = if style.tier == "concise" {
        (
            format!(
                "本次是已通过项的简明点评，最多 {} 句且不超过 {} 字",
                style.max_sentences, style.max_chars
            ),
            format!(
                "≤{} 句、总计不超过 {} 字，更简洁直接、不展开举例，",
                style.max_sentences, style.max_chars
            ),
        )
    } else {
        (
            format!("仍保持 {} 句以内", style.max_sentences),
            format!(
                "≤{} 句（总计不超过 {} 字），",
                style.max_sentences, style.max_chars
            ),
        )
    };
    render(
        JUDGE_TPL,
        &[
            ("__GOAL__", goal),
            ("__TASK__", task),
            ("__DID__", did),
            ("__RECENT__", recent),
            ("__FEEDBACK_EXAMPLE__", EXAMPLE_FEEDBACK),
            ("__LOCAL_HINT__", &hint),
            ("__STYLE_BRIEF__", &style_brief),
            ("__FEEDBACK_RULE__", &feedback_rule),
        ],
    )
}

fn prompt_judge(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    local: Option<&LocalVerdictHint>,
) -> String {
    prompt_judge_with_style(goal, task, did, recent, local, FeedbackStyle::standard())
}

// ---------------------------------------------------------------- 结构化点评解析 / 归一化 / 降级

fn cap_plain_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn take_sentences_plain(s: &str, max_sentences: usize) -> String {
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

/// 轻量清洗模型输出：去掉控制/零宽/替换字符，折叠异常重复符号（≥3）与重复字符（≥4）。
fn sanitize_model_text(raw: &str) -> String {
    let mut filtered = String::with_capacity(raw.len());
    for c in raw.chars() {
        let code = c as u32;
        let drop = c == '\u{FFFD}'
            || c == '\u{FEFF}'
            || ((code < 32) && !matches!(c, '\n' | '\r' | '\t'))
            || code == 0x7F
            || (0x200B..=0x200F).contains(&code)
            || (0x202A..=0x202E).contains(&code)
            || (0x2060..=0x2064).contains(&code)
            || (0xE000..=0xF8FF).contains(&code);
        if !drop {
            filtered.push(c);
        }
    }
    let chars: Vec<char> = filtered.chars().collect();
    let mut out = String::with_capacity(filtered.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        let mut j = i + 1;
        while j < chars.len() && chars[j] == c {
            j += 1;
        }
        let run = j - i;
        let punct = !c.is_alphanumeric() && !c.is_whitespace();
        if punct && run > 2 {
            if matches!(c, '.' | '。' | '…') {
                out.push('…');
            } else {
                out.push(c);
            }
        } else if !punct && run >= 4 {
            out.push(c);
        } else {
            for _ in 0..run {
                out.push(c);
            }
        }
        i = j;
    }
    out
}

/// 仅在棋类上下文修正明显的领域怪词（如把「棋盘」写成「黑盘」）。
fn repair_judge_terms(j: &mut Judge, goal: &str, task: &str) {
    let ctx = format!("{} {}", goal, task);
    if !ctx.contains('棋') {
        return;
    }
    for field in [
        &mut j.feedback,
        &mut j.error_point,
        &mut j.misconception,
        &mut j.next_focus,
    ] {
        if field.contains("黑盘") {
            *field = field.replace("黑盘", "棋盘");
        }
        if field.contains("白盘") {
            *field = field.replace("白盘", "棋盘");
        }
    }
}

fn normalize_feedback_with_style(raw: &str, style: FeedbackStyle) -> String {
    let cleaned = sanitize_model_text(raw);
    let flat = cleaned
        .replace("```", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = flat
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”'))
        .trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let capped = take_sentences_plain(trimmed, style.max_sentences);
    cap_plain_chars(&capped, style.max_chars)
}


fn clean_attr_field(raw: &str, max: usize) -> String {
    let cleaned = sanitize_model_text(raw);
    let flat = cleaned
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = flat
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '“' | '”' | '[' | ']'))
        .trim();
    if matches!(trimmed, "无" | "（无）" | "(无)" | "none" | "N/A" | "n/a" | "-" | "—") {
        return String::new();
    }
    cap_plain_chars(trimmed, max)
}

/// 旧纯文本格式：从末行提取「过/再练」判定并去掉该行。
fn strip_trailing_verdict(raw: &str) -> (String, Option<bool>) {
    let mut lines: Vec<&str> = raw.lines().collect();
    let mut passed = None;
    if let Some(last) = lines.last() {
        let t = last.trim();
        if t == "过" || t == "再练" {
            passed = Some(t == "过");
            lines.pop();
        } else if t.ends_with("过") && !t.ends_with("再练") {
            passed = Some(true);
        }
    }
    (lines.join("\n").trim().to_string(), passed)
}

/// JSON 字符串字段：缺键 -> Ok(None)；null -> Ok(Some(""))；非字符串 -> Err(())（视为部分字段/不合规）。
fn json_str_field(v: &Value, key: &str) -> Result<Option<String>, ()> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Null) => Ok(Some(String::new())),
        _ => Err(()),
    }
}

fn parse_passed_value(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase();
            match t.as_str() {
                "pass" | "passed" | "过" | "true" | "ok" | "yes" => Some(true),
                "retry" | "fail" | "failed" | "再练" | "false" | "no" | "未通过" => Some(false),
                _ => None,
            }
        }
        _ => None,
    }
}

/// 解析判分输出：结构化 JSON 正常归一化；旧格式/非 JSON/部分字段 -> 不报错，降级纯文本点评，
/// attribution=unavailable。本地确定性判定（local）永远优先，模型不得覆盖 passed。
pub fn parse_judge_output(
    content: &str,
    local: Option<&LocalVerdictHint>,
) -> Result<Judge, LlmError> {
    parse_judge_output_with_style(content, local, FeedbackStyle::standard())
}

/// 按本地反馈简洁度分档解析点评：只截断/归一化 feedback 字段，结构化归因字段仍照常解析。
pub fn parse_judge_output_with_style(
    content: &str,
    local: Option<&LocalVerdictHint>,
    style: FeedbackStyle,
) -> Result<Judge, LlmError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(LlmError::parse("模型返回空点评"));
    }
    if let Some(v) = json_object(trimmed) {
        let fb_field = json_str_field(&v, "feedback");
        let fb_present = v.get("feedback").is_some();
        let fb_raw = match &fb_field {
            Ok(Some(s)) => s.clone(),
            _ => String::new(),
        };
        let ep = json_str_field(&v, "error_point");
        let mc = json_str_field(&v, "misconception");
        let nf = json_str_field(&v, "next_focus");
        let passed_field = v.get("passed").and_then(parse_passed_value);
        let all_present = matches!(&ep, Ok(Some(_)))
            && matches!(&mc, Ok(Some(_)))
            && matches!(&nf, Ok(Some(_)));
        let structured = all_present && passed_field.is_some();
        let feedback = normalize_feedback_with_style(&fb_raw, style);
        let ep_raw = ep.as_ref().ok().and_then(|x| x.clone()).unwrap_or_default();
        let ep_s = clean_attr_field(&ep_raw, MAX_ERROR_POINT_CHARS);
        let nf_raw = nf.as_ref().ok().and_then(|x| x.clone()).unwrap_or_default();
        let nf_s = clean_attr_field(&nf_raw, MAX_NEXT_FOCUS_CHARS);
        if structured {
            let mc_raw = mc.as_ref().ok().and_then(|x| x.clone()).unwrap_or_default();
            let mc_clean = sanitize_model_text(&mc_raw);
            let (error_point, misconception, next_focus, attribution) = (
                ep_s,
                crate::state::normalize_tag(&mc_clean),
                nf_s,
                ATTRIBUTION_STRUCTURED.to_string(),
            );
            let fallback_feedback = if !error_point.is_empty() {
                error_point.clone()
            } else if !next_focus.is_empty() {
                next_focus.clone()
            } else {
                "模型未返回具体点评，已保留判定。".to_string()
            };
            let feedback = if feedback.is_empty() {
                cap_plain_chars(&fallback_feedback, style.max_chars)
            } else {
                feedback
            };
            let mut passed = passed_field
                .unwrap_or_else(|| strip_trailing_verdict(&fb_raw).1.unwrap_or(false));
            if let Some(l) = local {
                passed = l.passed;
            }
            return Ok(Judge {
                feedback,
                passed,
                error_point,
                misconception,
                next_focus,
                attribution,
            });
        }
        if !feedback.is_empty() && matches!(&fb_field, Ok(Some(_))) {
            let mut passed = passed_field
                .unwrap_or_else(|| strip_trailing_verdict(&fb_raw).1.unwrap_or(false));
            if let Some(l) = local {
                passed = l.passed;
            }
            return Ok(Judge {
                feedback,
                passed,
                error_point: String::new(),
                misconception: String::new(),
                next_focus: String::new(),
                attribution: ATTRIBUTION_UNAVAILABLE.to_string(),
            });
        }
        if fb_present {
            // JSON 点评字段为空或字段不完整：回退到可用归因字段或自然中文提示，
            // 绝不把整段 JSON 当点评展示给用户。
            let fallback_feedback = if !ep_s.is_empty() {
                ep_s
            } else if !nf_s.is_empty() {
                nf_s
            } else {
                "模型未返回具体点评，请稍后重试。".to_string()
            };
            let mut passed = passed_field.unwrap_or(false);
            if let Some(l) = local {
                passed = l.passed;
            }
            return Ok(Judge {
                feedback: cap_plain_chars(&fallback_feedback, style.max_chars),
                passed,
                error_point: String::new(),
                misconception: String::new(),
                next_focus: String::new(),
                attribution: ATTRIBUTION_UNAVAILABLE.to_string(),
            });
        }
    }
    // 旧纯文本格式 / 非 JSON / JSON 不完整：降级为纯文本点评，不报错。
    let (rest, verdict) = strip_trailing_verdict(trimmed);
    let feedback = normalize_feedback_with_style(&rest, style);
    if feedback.is_empty() {
        return Err(LlmError::parse("点评为空"));
    }
    let mut passed = verdict.unwrap_or(false);
    if let Some(l) = local {
        passed = l.passed;
    }
    Ok(Judge {
        feedback,
        passed,
        error_point: String::new(),
        misconception: String::new(),
        next_focus: String::new(),
        attribution: ATTRIBUTION_UNAVAILABLE.to_string(),
    })
}

// ---------------------------------------------------------------- clarify 地图项通用约束
/// Generic, non-domain checklist for map items: each item must be a single
/// screen-verifiable practice action (no physical tools/recording/compound actions).
fn map_item_issue(item: &str) -> Option<String> {
    let t = item.trim();
    if t.is_empty() {
        return Some("空条目".into());
    }
    if t.chars().count() > 34 {
        return Some(format!("过长（{}字 > 34 字）", t.chars().count()));
    }
    // Physical / external operations that cannot be completed & verified in one on-screen round.
    let external = [
        "录音", "录下", "用万用表", "万用表测", "实测", "实际测量", "实物操作", "实操", "拍摄",
        "切菜", "切出", "下锅", "烹饪做", "烘焙", "种植", "浇水", "施肥", "组装家具", "打印",
        "设置列宽", "公式填充", "安装软件", "下载软件", "注册账号", "购买器材", "加微信",
        "进群", "关注公众号", "扫码", "充值", "订阅", "安装",
    ];
    if let Some(k) = external.iter().find(|k| t.contains(**k)) {
        return Some(format!("依赖屏幕外操作「{}」", k));
    }
    let compound = ["同时", "然后", "并说", "并写", "并标", "并画", "并解释", "并说明", "并列出", "并判断", "并比较", "并指出", "并读", "并回答", "并完成", "并配", "并填", "并连", "并排"];
    if let Some(k) = compound.iter().find(|k| t.contains(**k)) {
        return Some(format!("复合动作「{}」", k));
    }
    let verbs = [
        "说出", "写出", "标出", "画出", "点出", "指出", "找出", "圈出", "列出", "默写", "朗读",
        "跟读", "背诵", "复述", "口述", "排序", "排列", "填写", "填出", "补全", "连线", "匹配",
        "分类", "编号", "判断", "选择", "选出", "计算", "算出", "推导", "证明", "解释", "说明",
        "比较", "对照", "分析", "拆解", "总结", "归纳", "复盘", "修改", "改错", "翻译", "转换",
        "设计", "绘制", "描述", "回答", "完成", "读出", "念出", "摆出", "走出", "落子", "操作",
        "实现", "跑通", "写出", "下完", "标出", "点选", "填入", "书写", "临摹", "品鉴", "鉴赏",
        "数清", "数出", "数一数", "摆好", "落一子", "记谱", "解出", "求解", "看出", "认出", "排出", "排好", "选出", "挑出", "找出", "完成", "记录", "推演", "演练",
        "识别", "辨析", "区分", "整理", "归类", "配对", "搭建", "配置", "运行", "调试", "测试",
        "排查", "修复", "优化", "重构", "编写", "补全", "验算", "估算", "口算", "心算", "换算",
        "列式", "解方程", "讲给", "讲出", "说出", "写出", "画出", "标出",
    ];
    let mut found: Vec<&str> = Vec::new();
    for v in verbs {
        if t.contains(v) && !found.contains(&v) {
            // avoid substring double-counting (e.g. 找出/指出 vs 出)
            found.push(v);
        }
    }
    // Collapse overlapping verb matches: if one verb contains another (点出/指出/找出/圈出 vs 出),
    // prefer the longest matches.
    let mut distinct: Vec<&str> = Vec::new();
    for v in &found {
        if found.iter().any(|w| w != v && w.len() > v.len() && w.contains(v)) {
            continue;
        }
        distinct.push(v);
    }
    if distinct.is_empty() {
        // Soft issue: valid items may use domain-specific verbs not enumerated.
        return None;
    }
    if distinct.len() >= 2 {
        return Some(format!("包含多个动作（{}）", distinct.join("+")));
    }
    None
}

fn clarify_map_issues(map: &[String]) -> Vec<String> {
    let mut issues = Vec::new();
    if map.len() < 3 {
        issues.push(format!("地图项过少（{} 项，应 6-8 项）", map.len()));
    }
    for (i, item) in map.iter().enumerate() {
        if let Some(reason) = map_item_issue(item) {
            issues.push(format!("第 {} 项「{}」：{}", i + 1, short(item, 24), reason));
        }
    }
    issues
}

fn prompt_clarify_retry(text: &str, map: &[String], issues: &[String]) -> String {
    format!(
        "{}\n\n上一次输出的地图项不符合通用约束，请只重写 map 为 6-8 个合规条目（其余字段保持同样 JSON 结构）：\n问题：\n{}\n上一次 map：{}\n硬约束：每项只含一个可在屏幕画板里一次作答验收的动作（写出/说出/标出/点出/圈出/画出/选出/填写/排序/连线匹配/判断/计算/解释等之一），禁止两个动作并列（不要并说/并写/并说明/同时/然后），禁止录音、实际操作、外部测量、下载安装、设置软件列宽/公式/打印等屏幕外步骤；仍然保留 6-8 项、由易到难、覆盖该方向。只输出完整 JSON 对象。",
        prompt_clarify(text),
        issues.iter().enumerate().map(|(i, x)| format!("{}. {}", i + 1, x)).collect::<Vec<_>>().join("\n"),
        short(&map.join(" / "), 240)
    )
}

// ---------------------------------------------------------------- 三个入口

pub async fn clarify(text: &str, p: &ProviderConfig) -> Result<ClarifyResult, LlmError> {
    let cancel = CancelToken::new();
    clarify_cancellable(text, p, &cancel).await
}

pub async fn clarify_cancellable(
    text: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<ClarifyResult, LlmError> {
    let started = Instant::now();
    let model = chosen_model(p, &p.model).to_string();
    if !p.configured() {
        state::trace_event(
            state::TraceEvent::new("clarify", "degraded", 0, "未配置模型，使用离线译文")
                .model(&model)
                .prompt(PROMPT_VERSION_CLARIFY),
        );
        return Ok(ClarifyResult {
            clarify: fallback_clarify(text),
            tokens: 0,
            degraded: true,
            error: "未配置模型".into(),
            map_note: String::new(),
        });
    }
    let res = ask(&prompt_clarify(text), p, cancel).await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let (content, tokens) = match res {
        Ok((content, tokens, _)) => (content, tokens),
        Err(e) => {
            if e.is_cancelled() {
                state::trace_event(
                    state::TraceEvent::new("clarify", "cancelled", 0, "已取消")
                        .duration(duration_ms)
                        .model(&model)
                        .prompt(PROMPT_VERSION_CLARIFY),
                );
                return Err(e);
            }
            state::trace_event(
                state::TraceEvent::new("clarify", "degraded", 0, &e.trace_detail())
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(PROMPT_VERSION_CLARIFY),
            );
            return Ok(ClarifyResult {
                clarify: fallback_clarify(text),
                tokens: 0,
                degraded: true,
                error: e.summary(),
                map_note: String::new(),
            });
        }
    };
    let c = json_object(&content).and_then(|v| {
        let goal = get_str(&v, "goal");
        let reply = get_str(&v, "reply");
        let sections = strings(&v, "sections");
        let map = strings(&v, "map");
        let suggested_name = short(&get_str(&v, "suggested_name"), 12);
        if goal.is_empty() || map.is_empty() {
            None
        } else {
            let fb = fallback_clarify(text);
            Some(Clarify {
                goal,
                reply: if reply.is_empty() { fb.reply } else { reply },
                sections: if sections.is_empty() { fb.sections } else { sections },
                map: if map.len() > 12 { map[..12].to_vec() } else { map },
                suggested_name: if suggested_name.is_empty() {
                    fb.suggested_name
                } else {
                    suggested_name
                },
            })
        }
    });
    match c {
        Some(mut c) => {
            let (cleaned_map, replaced) = sanitize_clarify_map(&c.map);
            c.map = cleaned_map;
            let mut total_tokens = tokens;
            let mut map_repair_note = String::new();
            let mut issues = clarify_map_issues(&c.map);
            if !issues.is_empty() && !cancel.is_cancelled() {
                let retry_prompt = prompt_clarify_retry(text, &c.map, &issues);
                if let Ok((content2, t2, _)) = ask(&retry_prompt, p, cancel).await {
                    total_tokens = total_tokens.saturating_add(t2);
                    if let Some(v2) = json_object(&content2) {
                        let map2 = strings(&v2, "map");
                        if !map2.is_empty() {
                            let (cleaned2, replaced2) = sanitize_clarify_map(&map2);
                            let issues2 = clarify_map_issues(&cleaned2);
                            if issues2.len() <= issues.len() {
                                c.map = cleaned2;
                                issues = issues2;
                                map_repair_note = if issues.is_empty() {
                                    format!("地图项重写 {} 条", replaced2.len() + 1)
                                } else {
                                    format!("地图项重写后仍余 {} 条提醒", issues.len())
                                };
                            }
                            let _ = replaced2;
                        }
                    }
                }
            }
            state::trace_event(
                state::TraceEvent::new(
                    "clarify.map_lint",
                    if issues.is_empty() { "ok" } else { "degraded" },
                    0,
                    &short(&issues.join("；"), 300),
                )
                .model(&model)
                .prompt(PROMPT_VERSION_CLARIFY)
                .note(&format!("items={};issues={};{}", c.map.len(), issues.len(), map_repair_note)),
            );
            let map_note = if replaced.is_empty() {
                issues.first().map(|x| format!("地图项提醒：{}", short(x, 40))).unwrap_or_default()
            } else {
                format!(
                    "已把 {} 个非练习地图项改写为可练习表述：{}",
                    replaced.len(),
                    replaced
                        .iter()
                        .map(|x| short(x, 18))
                        .collect::<Vec<_>>()
                        .join("、")
                )
            };
            state::trace_event(
                state::TraceEvent::new("clarify", "ok", total_tokens, "")
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(PROMPT_VERSION_CLARIFY)
                    .note(&if map_note.is_empty() {
                        String::new()
                    } else {
                        format!("map_cleaned={} items={}", replaced.len(), replaced.join(" / "))
                    }),
            );
            Ok(ClarifyResult {
                clarify: c,
                tokens: total_tokens,
                degraded: false,
                error: String::new(),
                map_note,
            })
        }
        None => {
            state::trace_event(
                state::TraceEvent::new("clarify", "degraded", tokens, "模型 JSON/schema 不合规，降级")
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(PROMPT_VERSION_CLARIFY),
            );
            Ok(ClarifyResult {
                clarify: fallback_clarify(text),
                tokens,
                degraded: true,
                error: "模型 JSON/schema 不合规".into(),
                map_note: String::new(),
            })
        }
    }
}

/// Phase F experiment-only acceptance path: load a pre-generated ArtboardDoc
/// from a local file (e.g. produced by the external Pi agent loop), run the same
/// normalize/design/auto-redact/validate/render-check acceptance as the legacy
/// pipeline, and safely fall back if invalid. Only called when get_round sees
/// FORGE_PI_EVAL_DOC set; default product behavior is untouched.
pub(crate) fn accept_eval_doc(
    path: &str,
    direction: &str,
    goal: &str,
    item: &str,
    p: &ProviderConfig,
) -> Result<RoundResult, LlmError> {
    let model = chosen_model(p, &p.model).to_string();
    let raw_text = std::fs::read_to_string(path)
        .map_err(|e| LlmError::parse(format!("读取 Pi 评测文档失败: {}", e)))?;
    let raw: Value = serde_json::from_str(&raw_text)
        .map_err(|e| LlmError::parse(format!("Pi 评测文档不是合法 JSON: {}", e)))?;
    let raw_doc = if raw.get("schema_version").is_some() || raw.get("content").is_some() {
        raw.clone()
    } else if let Some(d) = raw.get("doc") {
        d.clone()
    } else {
        raw.clone()
    };
    let mut doc = artboard::normalize_doc(&raw_doc);
    if !doc.get("design").map(|d| d.is_object()).unwrap_or(false) {
        doc["design"] = json!({});
    }
    doc["design"]["item"] = json!(item);
    doc["design"]["goal"] = json!(goal);
    if !direction.trim().is_empty() {
        doc["design"]["direction"] = json!(direction);
    }
    if doc.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
        doc["task"] = json!(short(item, 200));
    }
    let mut auto_redacted = false;
    if let Some(redacted) = artboard::auto_redact_leak(&doc) {
        doc = redacted;
        auto_redacted = true;
        if !doc.get("design").map(|d| d.is_object()).unwrap_or(false) {
            doc["design"] = json!({});
        }
        doc["design"]["item"] = json!(item);
        doc["design"]["goal"] = json!(goal);
        if !direction.trim().is_empty() {
            doc["design"]["direction"] = json!(direction);
        }
    }
    let vissues = artboard::validate_doc(&doc);
    let rc = artboard::render_check(&doc);
    let v_errs: Vec<String> = vissues
        .iter()
        .map(|i| format!("[{}] {}", i.code, i.message))
        .collect();
    let mut rc_errs: Vec<String> = Vec::new();
    if !rc.ok {
        rc_errs = rc.issues.iter().map(|x| format!("[render_check] {}", x)).collect();
    }
    let mut errors_all: Vec<String> = Vec::new();
    errors_all.extend(v_errs.clone());
    errors_all.extend(rc_errs.clone());
    state::trace_event(
        state::TraceEvent::new(
            "round.validate",
            if v_errs.is_empty() { "ok" } else { "error" },
            0,
            &short(&v_errs.join("；"), 700),
        )
        .model(&model)
        .prompt("pi-eval-v1")
        .note(&format!("issues={}", v_errs.len())),
    );
    state::trace_event(
        state::TraceEvent::new(
            "round.render_check",
            if rc.ok { "ok" } else { "error" },
            0,
            &short(&rc.issues.join("；"), 500),
        )
        .model(&model)
        .prompt("pi-eval-v1")
        .note(&short(&serde_json::to_string(&rc.summary).unwrap_or_default(), 500)),
    );
    let accepted = errors_all.is_empty();
    let mut fallback_reason = String::new();
    let mut used_fallback = false;
    let mut final_doc = doc.clone();
    if !accepted {
        used_fallback = true;
        fallback_reason = "Pi 生成的 ArtboardDoc 未通过确定性校验/渲染检查，已使用安全降级通用练习卡".to_string();
        final_doc = artboard::fallback_doc(goal, item, None);
        state::trace_event(
            state::TraceEvent::new("round.fallback", "degraded", 0, &short(&fallback_reason, 500))
                .model(&model)
                .prompt("pi-eval-v1"),
        );
    }
    let (mut spec, variant_status) = (round_spec_from_doc(final_doc), String::new());
    let generation = json!({
        "prompt_version": artboard::PROMPT_VERSION_ROUND,
        "final_prompt_version": "pi-eval-v1",
        "attempts": 1,
        "repairs": 0,
        "validation_errors": v_errs,
        "render_check": rc.summary,
        "critic": Value::Null,
        "fact_critic": Value::Null,
        "tokens": 0,
        "degraded": used_fallback,
        "fallback": used_fallback,
        "fallback_reason": fallback_reason,
        "variant": variant_status,
        "pi_eval": {
            "source": "pi-agent",
            "accepted": accepted,
            "auto_redacted": auto_redacted,
            "doc_path": path
        }
    });
    spec.doc["generation"] = generation;
    spec.task = artboard::doc_task(&spec.doc);
    spec.control = artboard::legacy_control(&spec.doc);
    Ok(RoundResult {
        spec,
        tokens: 0,
        look_degraded: used_fallback,
        task_degraded: used_fallback,
        error: errors_all.join("；"),
        variant: variant_status,
        variant_note: String::new(),
    })
}

/// Phase E bounded agent tool-loop round generation (opt-in via FORGE_AGENT_LOOP=1).
/// Output contract / variant / safe fallback semantics mirror the legacy pipeline.
async fn make_round_via_agent(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<RoundResult, LlmError> {
    let model = chosen_model(p, &p.model).to_string();
    let limits = crate::agent::AgentLimits::default();
    let out = crate::agent::run_agent_loop(
        direction,
        goal,
        item,
        recent,
        misconceptions,
        variant,
        p,
        cancel,
        limits,
    )
    .await?;
    let validate_errors = out.validation_errors.clone();
    let errors_all = out.errors_all.clone();
    let render_meta = out.render_meta.clone();
    let critic_meta = out.last_critic.clone();
    let mut variant_status = String::new();
    let mut variant_note = String::new();
    let mut used_fallback = false;
    let mut fallback_reason = String::new();
    let mut final_doc = out.final_doc.clone();
    if out.variant_forced_fallback && variant.is_some() {
        final_doc = None;
    }
    let mut spec = if let Some(doc) = final_doc.take() {
        if let Some(_vi) = variant {
            if out.variant_retried {
                variant_status = state::VARIANT_RETRIED.to_string();
                variant_note = "首次变式与旧题重复，已重试 1 次生成".into();
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=retried")
                        .prompt(crate::agent::PROMPT_VERSION_AGENT),
                );
            } else {
                variant_status = state::VARIANT_MODEL.to_string();
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=model")
                        .prompt(crate::agent::PROMPT_VERSION_AGENT),
                );
            }
        }
        round_spec_from_doc(doc)
    } else if let Some(vi) = variant {
        used_fallback = true;
        variant_status = state::VARIANT_FALLBACK.to_string();
        if out.variant_forced_fallback {
            variant_note = "连续 2 次模型变式仍与旧题重复，已改用本地兜底变式（未复用原题）".into();
            fallback_reason = "变式重复：已使用本地兜底变式".into();
        } else {
            variant_note = "题目生成/校验未通过，已改用本地兜底变式".into();
            fallback_reason = format!(
                "agent loop 未产出可用候选（{}）；已改用本地兜底变式",
                out.stop_reason
            );
        }
        state::trace_event(
            state::TraceEvent::new("round.variant", "degraded", 0, "")
                .model(&model)
                .note("fallback=local")
                .prompt(crate::agent::PROMPT_VERSION_AGENT),
        );
        local_variant_round(goal, item, vi)
    } else {
        used_fallback = true;
        fallback_reason = format!(
            "agent loop 未产出可用候选（{}），使用安全降级通用练习卡",
            out.stop_reason
        );
        state::trace_event(
            state::TraceEvent::new(
                "round.fallback",
                "degraded",
                0,
                &short(&fallback_reason, 500),
            )
            .model(&model)
            .prompt(crate::agent::PROMPT_VERSION_AGENT),
        );
        let fb = artboard::fallback_doc(goal, item, None);
        round_spec_from_doc(fb)
    };
    let doc_degraded = spec
        .doc
        .get("degraded")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let fallback = doc_degraded || used_fallback;
    let has_agent_doc = out.final_doc.is_some() && !out.variant_forced_fallback;
    let generation = json!({
        "prompt_version": artboard::PROMPT_VERSION_ROUND,
        "final_prompt_version": crate::agent::PROMPT_VERSION_AGENT,
        "critic_prompt_version": artboard::PROMPT_VERSION_CRITIC,
        "attempts": out.steps,
        "repairs": 0,
        "max_repairs": 0,
        "validation_errors": validate_errors,
        "render_check": render_meta,
        "critic": critic_meta,
        "fact_critic": Value::Null,
        "tokens": out.tokens,
        "degraded": fallback,
        "fallback": fallback,
        "fallback_reason": fallback_reason,
        "variant": variant_status,
        "agent": {
            "enabled": true,
            "steps": out.steps,
            "max_steps": out.limits.max_steps,
            "token_budget": out.limits.max_tokens,
            "wall_timeout_ms": out.limits.wall_timeout.as_millis() as u64,
            "wall_ms": out.wall_ms,
            "stop_reason": out.stop_reason,
            "tool_counts": out.tool_counts,
            "tools": crate::agent::AGENT_TOOLS,
            "final_doc": has_agent_doc
        }
    });
    spec.doc["generation"] = generation;
    spec.task = artboard::doc_task(&spec.doc);
    spec.control = artboard::legacy_control(&spec.doc);
    Ok(RoundResult {
        spec,
        tokens: out.tokens,
        look_degraded: fallback,
        task_degraded: fallback,
        error: errors_all.join("；"),
        variant: variant_status,
        variant_note,
    })
}

pub async fn make_round(
    goal: &str,
    item: &str,
    recent: &str,
    p: &ProviderConfig,
) -> Result<RoundResult, LlmError> {
    let cancel = CancelToken::new();
    make_round_cancellable(goal, item, recent, p, &cancel).await
}

pub async fn make_round_cancellable(
    goal: &str,
    item: &str,
    recent: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<RoundResult, LlmError> {
    make_round_cancellable_with_context(goal, item, recent, "", p, cancel).await
}

/// 带方向错因摘要（feed-forward）的出题入口；离线/无 key 时仍走原降级模板。
pub async fn make_round_with_context(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    p: &ProviderConfig,
) -> Result<RoundResult, LlmError> {
    let cancel = CancelToken::new();
    make_round_cancellable_with_context(goal, item, recent, misconceptions, p, &cancel).await
}

pub async fn make_round_cancellable_with_context(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<RoundResult, LlmError> {
    make_round_cancellable_with_variant(goal, item, recent, misconceptions, None, p, cancel).await
}

/// D4：带变式输入（上一次题面/作答/控件摘要）的出题入口。
/// 板书段仍只接收 goal + item，绝不接收上一次答案；题目段带变式说明。
pub(crate) fn parse_critic(content: &str) -> Option<(bool, Vec<String>, Value)> {
    let v = json_object(content)?;
    let scores = v.get("scores").cloned().unwrap_or_else(|| json!({}));
    let overall = v
        .get("overall_pass")
        .and_then(|x| x.as_bool())
        .or_else(|| {
            v.get("overall_pass")
                .and_then(|x| x.as_str())
                .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "pass" | "true" | "yes" | "ok"))
        })
        .unwrap_or(false);
    let issues: Vec<String> = v
        .get("issues")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let problems: Vec<String> = v
        .get("problems")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let repair = v.get("repair_instructions").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let serious = [
        "rendering_broken",
        "control_mismatch",
        "content_mismatch",
        "content_wrong",
        "visual_needed_but_text",
        "answer_leakage",
        "look_task_mismatch",
        "malformed_ui",
        "domain_bias",
    ];
    let _has_serious = issues.iter().any(|i| serious.iter().any(|s| i == s));
    let numeric_low = ["visual", "content", "control_fit", "leakage"].iter().any(|k| {
        scores
            .get(*k)
            .and_then(|x| x.as_f64())
            .map(|n| n < 3.0)
            .unwrap_or(false)
    });
    // The critic prompt requires substantive evidence before overall_pass=false;
    // rely on its overall decision plus any severe (<3) score, not on every label.
    let fail = !overall || numeric_low;
    let mut msgs: Vec<String> = Vec::new();
    if !issues.is_empty() {
        msgs.push(format!("评审问题分类：{}", issues.join(", ")));
    }
    for p in problems {
        msgs.push(format!("评审问题：{}", short(&p, 180)));
    }
    if !repair.is_empty() {
        msgs.push(format!("修复建议：{}", short(&repair, 220)));
    }
    if !overall && msgs.is_empty() {
        msgs.push("评审 overall_pass=false".into());
    }
    let meta = json!({
        "overall_pass": overall,
        "scores": scores,
        "issues": issues,
        "problems": v.get("problems").cloned().unwrap_or_else(|| json!([])),
        "repair_instructions": repair
    });
    Some((!fail, msgs, meta))
}

pub async fn make_round_cancellable_with_variant(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<RoundResult, LlmError> {
    make_round_cancellable_with_variant_dir("", goal, item, recent, misconceptions, variant, p, cancel).await
}

pub async fn make_round_cancellable_with_variant_dir(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<RoundResult, LlmError> {
    let model = chosen_model(p, &p.model).to_string();
    if !p.configured() {
        let variant_note = if let Some(v) = variant {
            format!("未配置模型，使用本地兜底变式（{}）", variant_reason_label(&v.kind))
        } else {
            String::new()
        };
        let (mut spec, variant_status) = if let Some(v) = variant {
            (local_variant_round(goal, item, v), state::VARIANT_FALLBACK.to_string())
        } else {
            (fallback_round(goal, item), String::new())
        };
        let gen = json!({
            "prompt_version": artboard::PROMPT_VERSION_ROUND,
            "attempts": 0,
            "repairs": 0,
            "validation_errors": [],
            "critic": Value::Null,
            "tokens": 0,
            "degraded": true,
            "fallback": true,
            "fallback_reason": "未配置模型，使用通用练习卡",
            "variant": variant_status
        });
        spec.doc["generation"] = gen;
        spec.control = artboard::legacy_control(&spec.doc);
        state::trace_event(
            state::TraceEvent::new("round.generate", "degraded", 0, "未配置模型，使用安全降级通用练习卡")
                .model(&model)
                .prompt(artboard::PROMPT_VERSION_ROUND),
        );
        if variant.is_some() {
            state::trace_event(
                state::TraceEvent::new("round.variant", "degraded", 0, "未配置模型")
                    .model(&model)
                    .note("variant=fallback；未配置模型")
                    .prompt(artboard::PROMPT_VERSION_ROUND),
            );
        }
        return Ok(RoundResult {
            spec,
            tokens: 0,
            look_degraded: true,
            task_degraded: true,
            error: if variant.is_some() {
                "未配置模型；使用本地兜底变式".to_string()
            } else {
                "未配置模型".to_string()
            },
            variant: variant_status,
            variant_note,
        });
    }

    if crate::agent::agent_loop_enabled() {
        return make_round_via_agent(
            direction,
            goal,
            item,
            recent,
            misconceptions,
            variant,
            p,
            cancel,
        )
        .await;
    }

    let mut tokens = 0u64;
    let mut attempts = 0u32;
    let mut repairs = 0u32;
    let max_repairs = 2u32;
    let mut validate_errors: Vec<String> = Vec::new();
    let mut errors_all: Vec<String> = Vec::new();
    let mut render_meta = Value::Null;
    let mut critic_meta = Value::Null;
    let mut fact_critic_meta = Value::Null;
    let mut final_doc: Option<Value> = None;
    let mut last_doc: Option<Value> = None;
    let mut best_doc: Option<Value> = None;
    let mut last_valid_doc: Option<Value> = None;
    let mut fact_checked = false;
    let mut fallback_reason = String::new();
    let mut variant_forced_fallback = false;
    let mut variant_retried = false;
    let mut variant_note = String::new();
    let mut prompt = prompt_artboard(direction, goal, item, recent, misconceptions, variant, false);
    let mut prompt_version = artboard::PROMPT_VERSION_ROUND;

    loop {
        if cancel.is_cancelled() {
            state::trace_event(
                state::TraceEvent::new("round.generate", "cancelled", 0, "已取消")
                    .model(&model)
                    .prompt(prompt_version),
            );
            return Err(LlmError::cancelled());
        }
        let t0 = Instant::now();
        let is_repair_call = prompt_version == artboard::PROMPT_VERSION_REPAIR;
        let use_quality_for_call = is_repair_call;
        let call_model_for_generate = if use_quality_for_call {
            chosen_model(p, &p.quality_model).to_string()
        } else {
            model.clone()
        };
        let res = ask_with_policy_temp(
            &prompt,
            if use_quality_for_call { &p.quality_model } else { &p.model },
            p,
            cancel,
            RetryPolicy::default(),
            Some(0.2),
        )
        .await;
        let dur = t0.elapsed().as_millis() as u64;
        let (content, call_tokens) = match res {
            Ok((c, t, _)) => {
                tokens = tokens.saturating_add(t);
                attempts += 1;
                (c, t)
            }
            Err(e) if e.is_cancelled() => {
                state::trace_event(
                    state::TraceEvent::new("round.generate", "cancelled", 0, "已取消")
                        .duration(dur)
                        .model(&model)
                        .prompt(prompt_version),
                );
                return Err(LlmError::cancelled());
            }
            Err(e) => {
                fallback_reason = format!("生成调用失败：{}", e.summary());
                state::trace_event(
                    state::TraceEvent::new("round.generate", "error", 0, &e.trace_detail())
                        .duration(dur)
                        .model(&call_model_for_generate)
                        .prompt(prompt_version)
                        .note(&format!("attempt={};repairs={}", attempts, repairs)),
                );
                break;
            }
        };
        state::trace_event(
            state::TraceEvent::new("round.generate", "ok", call_tokens, "")
                .duration(dur)
                .model(&call_model_for_generate)
                .prompt(prompt_version)
                .note(&format!("attempt={};repairs={};repair_model={}", attempts, repairs, is_repair_call)),
        );

        let mut candidate: Option<Value> = None;
        let mut issues: Vec<String> = Vec::new();
        if let Some(raw) = json_object(&content) {
            if raw.get("content").is_none() && raw.get("look_html").is_some() {
                issues.push("输出必须是 ArtboardDoc（需要 content 数组 + interaction + answer_key），不能再用旧的 look_html/control".into());
                let lg = artboard::from_legacy(
                    raw.get("look_html").and_then(|x| x.as_str()).unwrap_or(""),
                    raw.get("control").unwrap_or(&json!({})),
                );
                last_doc = Some(lg);
            } else {
                let mut norm = artboard::normalize_doc(&raw);
                if !norm.get("design").map(|d| d.is_object()).unwrap_or(false) {
                    norm["design"] = json!({});
                }
                norm["design"]["item"] = json!(item);
                norm["design"]["goal"] = json!(goal);
                if !direction.trim().is_empty() {
                    norm["design"]["direction"] = json!(direction);
                }
                if norm.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
                    norm["task"] = json!(short(item, 200));
                    issues.push("[task_empty] task 不能为空".into());
                }
                if let Some(redacted) = artboard::auto_redact_leak(&norm) {
                    norm = redacted;
                    // design fields are preserved by normalize_doc through raw design copies; re-apply for safety
                    if !norm.get("design").map(|d| d.is_object()).unwrap_or(false) { norm["design"] = json!({}); }
                    norm["design"]["item"] = json!(item);
                    norm["design"]["goal"] = json!(goal);
                    if !direction.trim().is_empty() { norm["design"]["direction"] = json!(direction); }
                }
                let vissues = artboard::validate_doc(&norm);
                let rc = artboard::render_check(&norm);
                render_meta = rc.summary.clone();
                let v_errs: Vec<String> = vissues
                    .iter()
                    .map(|i| format!("[{}] {}", i.code, i.message))
                    .collect();
                let mut rc_errs: Vec<String> = Vec::new();
                if !rc.ok {
                    rc_errs = rc
                        .issues
                        .iter()
                        .map(|x| format!("[render_check] {}", x))
                        .collect();
                }
                state::trace_event(
                    state::TraceEvent::new(
                        "round.validate",
                        if v_errs.is_empty() { "ok" } else { "error" },
                        call_tokens,
                        &short(&v_errs.join("；"), 700),
                    )
                    .duration(dur)
                    .model(&model)
                    .prompt(prompt_version)
                    .note(&format!("issues={}", v_errs.len())),
                );
                state::trace_event(
                    state::TraceEvent::new(
                        "round.render_check",
                        if rc.ok { "ok" } else { "error" },
                        0,
                        &short(&rc.issues.join("；"), 500),
                    )
                    .model(&model)
                    .prompt(prompt_version)
                    .note(&short(&serde_json::to_string(&rc.summary).unwrap_or_default(), 500)),
                );
                if v_errs.is_empty() && rc_errs.is_empty() {
                    candidate = Some(norm);
                } else {
                    issues.extend(v_errs);
                    issues.extend(rc_errs);
                    last_doc = Some(norm);
                }
            }
        } else {
            issues.push("模型输出不是合法 JSON 对象（请只输出一个 ArtboardDoc JSON）".into());
        }

        if issues.is_empty() {
            if let Some(doc) = candidate.as_ref() {
                last_valid_doc = Some(doc.clone());
                // Variant duplicate check before spending a critic call.
                let mut duplicate = false;
                if let Some(vi) = variant {
                    let prev_task = if vi.previous_task.trim().is_empty() {
                        item
                    } else {
                        vi.previous_task.as_str()
                    };
                    let ctl = artboard::legacy_control(doc);
                    duplicate = is_duplicate_variant(
                        prev_task,
                        &vi.previous_control,
                        &artboard::doc_task(doc),
                        &ctl,
                    );
                    if duplicate && !variant_retried {
                        variant_retried = true;
                        state::trace_event(
                            state::TraceEvent::new("round.variant", "retry", 0, "")
                                .model(&model)
                                .note("duplicate detected; retry with stronger variant instruction")
                                .prompt(artboard::PROMPT_VERSION_ROUND),
                        );
                        prompt = prompt_artboard_retry(
                            direction,
                            goal,
                            item,
                            recent,
                            misconceptions,
                            vi,
                            &artboard::doc_task(doc),
                        );
                        prompt_version = artboard::PROMPT_VERSION_ROUND;
                        last_doc = Some(doc.clone());
                        continue;
                    }
                    if duplicate && variant_retried {
                        variant_forced_fallback = true;
                        variant_note = "连续 2 次模型变式仍与旧题重复，已改用本地兜底变式（未复用原题）".into();
                        fallback_reason = "变式重复：已使用本地兜底变式".into();
                        state::trace_event(
                            state::TraceEvent::new("round.variant", "degraded", 0, "")
                                .model(&model)
                                .note("duplicate after retries; fallback=local")
                                .prompt(artboard::PROMPT_VERSION_ROUND),
                        );
                        break;
                    }
                }
                // Critic pass (bounded by repair budget; skip only if critic infra fails).
                let render_note = serde_json::to_string(&render_meta).unwrap_or_default();
                let critic_prompt = prompt_critic(direction, goal, item, doc, &render_note);
                let critic_model = chosen_model(p, &p.quality_model).to_string();
                let tc = Instant::now();
                let cres = ask_critic(&critic_prompt, &p.quality_model, p, cancel).await;
                let cdur = tc.elapsed().as_millis() as u64;
                match cres {
                    Ok((ctext, ct, _)) => {
                        tokens = tokens.saturating_add(ct);
                        if let Some((ok, msgs, meta)) = parse_critic(&ctext) {
                            critic_meta = meta;
                            let score_note = serde_json::to_string(&critic_meta).unwrap_or_default();
                            let critic_err = if ok { String::new() } else { short(&msgs.join("；"), 500) };
                            state::trace_event(
                                state::TraceEvent::new(
                                    "round.critic",
                                    if ok { "ok" } else { "degraded" },
                                    ct,
                                    &critic_err,
                                )
                                .duration(cdur)
                                .model(&critic_model)
                                .prompt(artboard::PROMPT_VERSION_CRITIC)
                                .note(&short(&score_note, 700)),
                            );
                            if ok {
                                best_doc = Some(doc.clone());
                                let _ = &fact_checked;
                                final_doc = Some(doc.clone());
                                break;
                            } else {
                                issues.extend(msgs);
                                last_doc = Some(doc.clone());
                            }
                        } else {
                            state::trace_event(
                                state::TraceEvent::new(
                                    "round.critic",
                                    "degraded",
                                    ct,
                                    "评审 JSON 无法解析，按确定性校验结果放行",
                                )
                                .duration(cdur)
                                .model(&critic_model)
                                .prompt(artboard::PROMPT_VERSION_CRITIC),
                            );
                            final_doc = Some(doc.clone());
                            break;
                        }
                    }
                    Err(e) if e.is_cancelled() => {
                        state::trace_event(
                            state::TraceEvent::new("round.critic", "cancelled", 0, "已取消")
                                .duration(cdur)
                                .model(&critic_model)
                                .prompt(artboard::PROMPT_VERSION_CRITIC),
                        );
                        return Err(LlmError::cancelled());
                    }
                    Err(e) => {
                        state::trace_event(
                            state::TraceEvent::new("round.critic", "degraded", 0, &e.trace_detail())
                                .duration(cdur)
                                .model(&critic_model)
                                .prompt(artboard::PROMPT_VERSION_CRITIC),
                        );
                        final_doc = Some(doc.clone());
                        break;
                    }
                }
            }
        }

        if !issues.is_empty() {
            validate_errors.extend(issues.iter().cloned());
            errors_all.extend(issues.iter().cloned());
            if repairs >= max_repairs {
                if let Some(best) = best_doc.take().or_else(|| last_valid_doc.take()) {
                    // Prefer the main-critic-approved doc, then any deterministic-valid doc, then
                    // the last parsed doc: a domain-specific candidate is more useful to the learner
                    // than replacing it with a generic concept card solely because review was strict.
                    state::trace_event(
                        state::TraceEvent::new(
                            "round.critic",
                            "degraded",
                            0,
                            &short(&issues.join("；"), 500),
                        )
                        .model(&model)
                        .prompt("artboard-critic")
                        .note("max_repairs; accept_best_candidate"),
                    );
                    final_doc = Some(best);
                    break;
                }
                fallback_reason = format!(
                    "修复 {} 次后仍未通过校验/评审：{}",
                    repairs,
                    short(&issues.join("；"), 500)
                );
                break;
            }
            repairs += 1;
            prompt_version = artboard::PROMPT_VERSION_REPAIR;
            prompt = prompt_repair(
                direction,
                goal,
                item,
                recent,
                misconceptions,
                variant,
                last_doc.as_ref(),
                &issues,
            );
            state::trace_event(
                state::TraceEvent::new(
                    "round.repair",
                    "retry",
                    0,
                    &short(&issues.join("；"), 500),
                )
                .model(&model)
                .prompt(prompt_version)
                .note(&format!(
                    "repair={}/{};errors={}",
                    repairs,
                    max_repairs,
                    issues.len()
                )),
            );
            continue;
        }
        if candidate.is_some() && final_doc.is_none() {
            final_doc = candidate;
            break;
        }
    }

    let mut variant_status = String::new();
    let mut used_fallback = false;
    let mut spec = if let Some(doc) = final_doc {
        if variant.is_some() {
            if variant_retried {
                variant_status = state::VARIANT_RETRIED.to_string();
                variant_note = "首次变式与旧题重复，已重试 1 次生成".into();
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=retried")
                        .prompt(artboard::PROMPT_VERSION_ROUND),
                );
            } else {
                variant_status = state::VARIANT_MODEL.to_string();
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=model")
                        .prompt(artboard::PROMPT_VERSION_ROUND),
                );
            }
        }
        round_spec_from_doc(doc)
    } else if let Some(vi) = variant {
        used_fallback = true;
        variant_status = state::VARIANT_FALLBACK.to_string();
        if variant_note.is_empty() {
            variant_note = if variant_forced_fallback {
                "连续 2 次模型变式仍与旧题重复，已改用本地兜底变式（未复用原题）".into()
            } else {
                "题目生成/校验未通过，已改用本地兜底变式".into()
            };
        }
        if !variant_forced_fallback {
            fallback_reason = format!(
                "{}；已改用本地兜底变式",
                if fallback_reason.is_empty() { "生成/校验未通过" } else { &fallback_reason }
            );
        }
        state::trace_event(
            state::TraceEvent::new("round.variant", "degraded", 0, "")
                .model(&model)
                .note("fallback=local")
                .prompt(artboard::PROMPT_VERSION_ROUND),
        );
        local_variant_round(goal, item, vi)
    } else {
        if fallback_reason.is_empty() {
            fallback_reason = "生成/校验未通过，使用安全降级通用练习卡".into();
        }
        state::trace_event(
            state::TraceEvent::new(
                "round.fallback",
                "degraded",
                0,
                &short(&fallback_reason, 500),
            )
            .model(&model)
            .prompt(artboard::PROMPT_VERSION_ROUND),
        );
        used_fallback = true;
        let fb = artboard::fallback_doc(goal, item, None);
        round_spec_from_doc(fb)
    };

    let doc_degraded = spec
        .doc
        .get("degraded")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let fallback = doc_degraded || used_fallback;
    let generation = json!({
        "prompt_version": artboard::PROMPT_VERSION_ROUND,
        "final_prompt_version": prompt_version,
        "critic_prompt_version": artboard::PROMPT_VERSION_CRITIC,
        "attempts": attempts,
        "repairs": repairs,
        "max_repairs": max_repairs,
        "validation_errors": validate_errors,
        "render_check": render_meta,
        "critic": critic_meta,
        "fact_critic": fact_critic_meta,
        "tokens": tokens,
        "degraded": fallback,
        "fallback": fallback,
        "fallback_reason": fallback_reason,
        "variant": variant_status
    });
    spec.doc["generation"] = generation;
    if fallback && variant.is_none() {
        // For non-variant safe fallback keep offline-style explicit bounds.
    }
    spec.task = artboard::doc_task(&spec.doc);
    spec.control = artboard::legacy_control(&spec.doc);

    Ok(RoundResult {
        spec,
        tokens,
        look_degraded: fallback,
        task_degraded: fallback,
        error: errors_all.join("；"),
        variant: variant_status,
        variant_note,
    })
}

pub async fn judge(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    p: &ProviderConfig,
    local: Option<&LocalVerdictHint>,
) -> Result<JudgeResult, LlmError> {
    let cancel = CancelToken::new();
    judge_cancellable(goal, task, did, recent, p, local, &cancel).await
}

pub async fn judge_cancellable(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    p: &ProviderConfig,
    local: Option<&LocalVerdictHint>,
    cancel: &CancelToken,
) -> Result<JudgeResult, LlmError> {
    judge_cancellable_with_style(goal, task, did, recent, p, local, FeedbackStyle::standard(), cancel).await
}

pub async fn judge_cancellable_with_style(
    goal: &str,
    task: &str,
    did: &str,
    recent: &str,
    p: &ProviderConfig,
    local: Option<&LocalVerdictHint>,
    style: FeedbackStyle,
    cancel: &CancelToken,
) -> Result<JudgeResult, LlmError> {
    let started = Instant::now();
    let model = chosen_model(p, &p.quality_model).to_string();
    if !p.configured() {
        return Err(LlmError::no_key());
    }
    let res = ask_model(
        &prompt_judge_with_style(goal, task, did, recent, local, style),
        &p.quality_model,
        p,
        cancel,
    )
    .await;
    let duration_ms = started.elapsed().as_millis() as u64;
    let (content, tokens, _) = match res {
        Ok(v) => v,
        Err(e) => {
            let result = if e.is_cancelled() { "cancelled" } else { "error" };
            state::trace_event(
                state::TraceEvent::new("judge", result, 0, &e.trace_detail())
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(PROMPT_VERSION_JUDGE)
                    .verifier(local.map(|l| l.verifier.as_str()).unwrap_or("llm-v1")),
            );
            return Err(e);
        }
    };
    if content.trim().is_empty() {
        let e = LlmError::parse("模型返回空点评");
        state::trace_event(
            state::TraceEvent::new("judge", "error", tokens, &e.trace_detail())
                .duration(duration_ms)
                .model(&model)
                .prompt(PROMPT_VERSION_JUDGE)
                .verifier(local.map(|l| l.verifier.as_str()).unwrap_or("llm-v1")),
        );
        return Err(e);
    }

    // 结构化 JSON / 旧纯文本格式 / 部分字段都在 parse_judge_output_with_style 里归一化；
    // 本地确定性判定优先，模型不得覆盖 passed；反馈简洁度按本地策略截断。
    let mut judge = match parse_judge_output_with_style(&content, local, style) {
        Ok(j) => j,
        Err(e) => {
            state::trace_event(
                state::TraceEvent::new("judge", "error", tokens, &e.trace_detail())
                    .duration(duration_ms)
                    .model(&model)
                    .prompt(PROMPT_VERSION_JUDGE)
                    .verifier(local.map(|l| l.verifier.as_str()).unwrap_or("llm-v1")),
            );
            return Err(e);
        }
    };
    repair_judge_terms(&mut judge, goal, task);
    let note = format!(
        "attribution={};tier={};policy={}",
        judge.attribution, style.tier, style.policy_version
    );
    state::trace_event(
        state::TraceEvent::new("judge", "ok", tokens, "")
            .duration(duration_ms)
            .model(&model)
            .prompt(PROMPT_VERSION_JUDGE)
            .verifier(local.map(|l| l.verifier.as_str()).unwrap_or("llm-v1"))
            .note(&note),
    );
    Ok(JudgeResult { judge, tokens })
}

// ---------------------------------------------------------------- golden set 回归评测

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tauri::async_runtime::block_on;

    fn provider() -> ProviderConfig {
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
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::QUALITY_MODEL_HINT.into(),
            api_key: "sk-forge-e2e".into(),
        }
    }

    #[test]
    fn golden_leak_check_hits_answer_but_spares_normal_board() {
        let control = json!({"type":"board","size":5,"stones":[[1,2],[2,3]],"answer":[2,2]});
        assert!(leak_check("<p>正确落子是 C3，照着下就行</p>", &control));
        assert!(leak_check("<p>正确落子是 c3</p>", &control));
        assert!(leak_check("<svg><text data-x=\"C3\">示意</text></svg>", &control));
        assert!(!leak_check("<p>先分清目标、约束和判断依据，不写答案</p>", &control));

        let choice = json!({"type":"choice","options":["一路扳","二路爬","脱先"]});
        assert!(leak_check("<p>直接一路扳就对了</p>", &choice));
        assert!(!leak_check("<p>先分清目标、约束和判断依据，不写答案</p>", &choice));
        assert!(!leak_check("", &control));
        assert!(!leak_check("<p>先分清目标、约束和判断依据</p>", &json!({"type":"text"})));
    }

    #[test]
    fn golden_artboard_normalize_removes_keyword_forcing_and_keeps_generic_controls() {
        let tx = artboard::normalize_doc(&json!({
            "task": "判断这个句子的主谓宾并写出理由",
            "content": [{"type": "markdown", "text": "先分清主语和谓语。"}],
            "interaction": {"type": "text"},
            "answer_key": {"key_points": ["标出主语", "标出谓语", "说明理由"]}
        }));
        assert_eq!(tx["interaction"]["type"], "text");
        assert!(tx.get("scene").is_none());
        assert!(artboard::validate_doc(&tx).is_empty(), "{:?}", artboard::validate_doc(&tx));

        let b = artboard::normalize_doc(&json!({
            "task": "在 7x7 点阵棋盘上标出两个交叉点",
            "scene": {
                "kind": "board", "w": 7, "h": 7,
                "pieceTypes": [
                    {"id": "black", "side": "black", "color": "black", "shape": "circle"},
                    {"id": "white", "side": "white", "color": "white", "shape": "circle"}
                ],
                "pieces": [[1, 2, "white"], [3, 3, "black"]]
            },
            "content": [],
            "interaction": {"type": "board", "mode": "mark", "multi": true},
            "answer_key": {"points": [[0, 0], [6, 6]]}
        }));
        assert_eq!(b["scene"]["w"], 7);
        assert_eq!(b["scene"]["h"], 7);
        assert!(b["content"].as_array().unwrap().iter().any(|c| c["type"] == "board"));
        assert!(artboard::validate_doc(&b).is_empty(), "{:?}", artboard::validate_doc(&b));

        let ch = artboard::normalize_doc(&json!({
            "task": "选出正确的一手",
            "content": [{"type": "markdown", "text": "先看概念。"}],
            "interaction": {"type": "choice", "options": ["一路扳", "二路爬"], "answer": "B"},
            "answer_key": {"choice": "B"}
        }));
        assert_eq!(ch["answer_key"]["choice"], "二路爬");
        assert!(artboard::validate_doc(&ch).is_empty(), "{:?}", artboard::validate_doc(&ch));

        assert_eq!(coord_a1(2, 2).as_deref(), Some("C3"));
        assert_eq!(coord_a1(0, 0).as_deref(), Some("A1"));
        assert_eq!(coord_a1(4, 4).as_deref(), Some("E5"));
        assert_eq!(coord_a1(18, 18).as_deref(), Some("S19"));
        assert!(coord_a1(19, 0).is_none());
    }

    #[test]
    fn golden_prompts_use_generic_artboard_contract_without_domain_few_shot() {
        let p = persona();
        for kw in [
            "不夸奖", "不改写", "不讲解", "不给完整答案", "哪里不对", "具体到", "不求好看", "讲对", "解释性",
            "说明性长句",
        ] {
            assert!(p.contains(kw), "persona 缺少 {}", kw);
        }
        let gen = prompt_artboard("", "能下完一盘", "数清气", "", "", None, false);
        assert!(gen.contains("artboard-1") && gen.contains("schema_version"));
        assert!(gen.contains("pieceTypes") && gen.contains("interaction") && gen.contains("answer_key"));
        assert!(gen.contains("markdown") && gen.contains("board") && gen.contains("regions") && gen.contains("canvas"));
        assert!(!gen.contains("气：紧邻棋子"));
        assert!(!gen.contains("落一子，把这一块连成两口气"));
        assert!(!gen.contains("只能从三种里挑"));
        assert!(!gen.contains("look_html"));
        assert!(gen.contains("数清气") && gen.contains("能下完一盘"));

        let critic = prompt_critic("", "能下完一盘", "数清气", &json!({"schema_version":"artboard-1"}), "");
        assert!(critic.contains("content_score") && critic.contains("control_fit_score") && critic.contains("leakage_score"));
        let repair = prompt_repair("", "能下完一盘", "数清气", "", "", None, None, &["错误 A".into()]);
        assert!(repair.contains("错误 A") && repair.contains("artboard-1"));

        let hint = LocalVerdictHint {
            passed: false,
            reason: "漏标 K10".into(),
            verifier: "board-v1".into(),
        };
        let judged = prompt_judge("能下完一盘", "标星位", "D4", "", Some(&hint));
        assert!(judged.contains("board-v1") && judged.contains("未通过") && judged.contains("不要改变判定"));
        assert!(judged.contains(EXAMPLE_FEEDBACK));
    }

    // ---- 本地 mock HTTP 端点 ----
    fn mock_server(responses: Vec<(String, String)>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (response, status) in responses {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut buf: Vec<u8> = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_string();
                        let len = head
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
                            .and_then(|l| l.split(':').nth(1))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if buf.len() >= p + 4 + len {
                            break;
                        }
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
                let out = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    response.len(),
                    response
                );
                let _ = stream.write_all(out.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{}", port), rx)
    }

    fn openai_ok(content: &str) -> String {
        json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"total_tokens": 42}
        })
        .to_string()
    }

    fn fast_policy(max_retries: u32) -> RetryPolicy {
        RetryPolicy {
            max_retries,
            base_delay: Duration::from_millis(5),
            max_total: Duration::from_secs(2),
            request_timeout: Duration::from_secs(1),
        }
    }

    #[test]
    fn deepseek_contract_is_a_real_http_call() {
        let (_g, _d) = state::test_root("llm-contract-http");
        let inner = json!({
            "suggested_name": "围棋",
            "goal": "能独立下完一盘棋并说清依据",
            "reply": "先按能独立下完一盘来练。",
            "sections": ["气", "死活"],
            "map": ["数清一块棋的气", "在棋盘上落一子", "复盘这一手"]
        })
        .to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&inner), "200 OK".into())]);
        let s = online_provider(base);
        let r = block_on(clarify("想学围棋", &s)).unwrap();
        assert_eq!(r.clarify.goal, "能独立下完一盘棋并说清依据");
        assert_eq!(r.clarify.map.len(), 3);
        assert_eq!(r.tokens, 42);
        assert!(!r.degraded);
        let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(req.starts_with("POST /chat/completions HTTP/1.1"), "请求行: {}", req.lines().next().unwrap_or(""));
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-forge-e2e"), "缺少 Bearer 鉴权");
        assert!(req.contains("\"model\":\"deepseek-flash\""), "body: {}", req);
        assert!(req.contains("\"messages\""), "body: {}", req);
    }

    #[test]
    fn deepseek_ping_and_failure_matrix() {
        let (_g, _d) = state::test_root("llm-ping-failure");
        let response = openai_ok("OK");
        let (base, rx) = mock_server(vec![(response, "200 OK".into())]);
        let s = online_provider(base);
        let (_, reply) = block_on(ping(&s)).unwrap();
        assert_eq!(reply, "OK");
        let req = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(req.contains("\"stream\":false"), "ping 应为最小契约: {}", req);
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-forge-e2e"));

        let mut no_key = s.clone();
        no_key.api_key.clear();
        assert!(block_on(ping(&no_key)).is_err(), "无密钥应直接报错");

        let (bad_base, _) = mock_server(vec![("{\"error\":\"invalid key\"}".into(), "401 Unauthorized".into())]);
        let mut bad = s.clone();
        bad.base_url = bad_base;
        let e = block_on(ping(&bad)).unwrap_err();
        assert!(e.to_string().starts_with("HTTP 401"), "{}", e);
        assert!(e.to_string().contains("API key"), "应有可操作提示: {}", e);

        // 端点挂了仍走本地降级，一轮照常可用。
        let mut down = s.clone();
        down.base_url = "http://127.0.0.1:1".into();
        let r = block_on(clarify("想学围棋", &down)).unwrap();
        assert_eq!(r.tokens, 0);
        assert!(r.degraded);
        assert!(r.clarify.map.len() >= 6 && !r.clarify.goal.is_empty());
    }

    #[test]
    fn retry_matrix_retries_429_and_5xx_but_not_4xx() {
        // 429 -> 500 -> 200 成功（最多 2 次重试）
        let inner = json!({
            "suggested_name": "围棋", "goal": "目标", "reply": "回应",
            "sections": ["a"], "map": ["一", "二", "三", "四", "五", "六"]
        }).to_string();
        let (base, rx) = mock_server(vec![
            ("{\"error\":\"rate\"}".into(), "429 Too Many Requests".into()),
            ("{\"error\":\"oops\"}".into(), "500 Internal Server Error".into()),
            (openai_ok(&inner), "200 OK".into()),
        ]);
        let p = online_provider(base);
        let token = CancelToken::new();
        let res = block_on(ask_with_policy("hi", &p.model, &p, &token, fast_policy(2))).unwrap();
        assert_eq!(res.0, inner);
        // 恰好 3 次请求
        for _ in 0..3 {
            assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        }

        // 400 不重试
        let (base400, rx400) = mock_server(vec![
            ("{\"error\":\"bad model\"}".into(), "400 Bad Request".into()),
            (openai_ok("SHOULD NOT BE USED"), "200 OK".into()),
        ]);
        let p400 = online_provider(base400);
        let e = block_on(ask_with_policy("hi", &p400.model, &p400, &token, fast_policy(2))).unwrap_err();
        assert_eq!(e.status, Some(400));
        assert!(e.to_string().contains("模型名"), "{}", e);
        assert!(rx400.recv_timeout(Duration::from_millis(300)).is_ok());
        assert!(rx400.try_recv().is_err(), "400 不允许重试");

        // 401 不重试
        let (base401, rx401) = mock_server(vec![
            ("{\"error\":\"key\"}".into(), "401 Unauthorized".into()),
            (openai_ok("SHOULD NOT BE USED"), "200 OK".into()),
        ]);
        let p401 = online_provider(base401);
        let e = block_on(ask_with_policy("hi", &p401.model, &p401, &token, fast_policy(2))).unwrap_err();
        assert_eq!(e.status, Some(401));
        assert!(e.to_string().contains("API key"), "{}", e);
        assert!(rx401.recv_timeout(Duration::from_millis(300)).is_ok());
        assert!(rx401.try_recv().is_err(), "401 不允许重试");

        // 403 不重试
        let (base403, _) = mock_server(vec![("{\"error\":\"forbidden\"}".into(), "403 Forbidden".into())]);
        let p403 = online_provider(base403);
        let e = block_on(ask_with_policy("hi", &p403.model, &p403, &token, fast_policy(2))).unwrap_err();
        assert_eq!(e.status, Some(403));
        assert!(!e.retryable);

        // 连续 500 最多重试 2 次后失败（共 3 次）
        let (base500, rx500) = mock_server(vec![
            ("{\"error\":\"e1\"}".into(), "500 Internal Server Error".into()),
            ("{\"error\":\"e2\"}".into(), "500 Internal Server Error".into()),
            ("{\"error\":\"e3\"}".into(), "500 Internal Server Error".into()),
        ]);
        let p500 = online_provider(base500);
        let e = block_on(ask_with_policy("hi", &p500.model, &p500, &token, fast_policy(2))).unwrap_err();
        assert_eq!(e.status, Some(500));
        assert!(e.to_string().contains("暂时不可用"), "{}", e);
        for _ in 0..3 {
            assert!(rx500.recv_timeout(Duration::from_secs(2)).is_ok());
        }
    }

    #[test]
    fn cancel_token_aborts_inflight_request() {
        // 服务器接受连接后不回包，取消令牌应让 ask 很快返回 cancelled
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _hold = listener.accept();
            std::thread::sleep(Duration::from_secs(3));
        });
        let p = online_provider(format!("http://127.0.0.1:{}", port));
        let token = CancelToken::new();
        let t2 = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            t2.cancel();
        });
        let started = Instant::now();
        let res = block_on(ask_with_policy(
            "hi",
            &p.model,
            &p,
            &token,
            RetryPolicy {
                max_retries: 2,
                base_delay: Duration::from_millis(5),
                max_total: Duration::from_secs(5),
                request_timeout: Duration::from_secs(5),
            },
        ));
        let err = res.unwrap_err();
        assert!(err.is_cancelled(), "expected cancelled, got {:?}", err);
        assert!(started.elapsed() < Duration::from_secs(2), "取消应立即生效");
    }

    #[test]
    fn judge_failure_returns_error_not_fake_verdict() {
        let (_g, _d) = state::test_root("llm-judge-failure");
        // 500 + 重试耗尽 => Err，不返回 passed 假结果
        let (base, _) = mock_server(vec![
            ("{\"error\":\"e1\"}".into(), "500 Internal Server Error".into()),
            ("{\"error\":\"e2\"}".into(), "500 Internal Server Error".into()),
            ("{\"error\":\"e3\"}".into(), "500 Internal Server Error".into()),
        ]);
        let p = online_provider(base);
        let r = block_on(judge("g", "t", "d", "", &p, None));
        assert!(r.is_err());

        // 模型返回非法/空点评 => Err
        let (base2, _) = mock_server(vec![(openai_ok("再练"), "200 OK".into())]);
        let p2 = online_provider(base2);
        let r2 = block_on(judge("g", "t", "d", "", &p2, None));
        assert!(r2.is_err());

        // 合法点评正常解析
        let (base3, _) = mock_server(vec![(openai_ok("这里写错了。\n过"), "200 OK".into())]);
        let p3 = online_provider(base3);
        let r3 = block_on(judge("g", "t", "d", "", &p3, None)).unwrap();
        assert!(r3.judge.passed);
        assert!(r3.judge.feedback.contains("这里写错了"));
    }

    #[test]
    fn deepseek_defaults_match_official_docs() {
        assert_eq!(state::DEFAULT_BASE_URL, "https://api.deepseek.com");
        assert_eq!(state::DEFAULT_MODEL, "deepseek-flash");
        assert_eq!(state::QUALITY_MODEL_HINT, "deepseek-flash");
        assert_eq!(
            format!("{}/chat/completions", state::DEFAULT_BASE_URL),
            "https://api.deepseek.com/chat/completions"
        );
    }

    /// 真实端点冒烟：FORGE_API_KEY=... cargo test --bin forge deepseek_live_smoke -- --ignored
    /// 默认 ignore，避免常规测试依赖外网；密钥只从环境变量读，不入库。
    #[test]
    #[ignore]
    fn deepseek_live_smoke() {
        let key = match std::env::var("FORGE_API_KEY") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => return,
        };
        let s = ProviderConfig {
            id: "live".into(),
            name: "DeepSeek".into(),
            base_url: state::DEFAULT_BASE_URL.into(),
            model: state::DEFAULT_MODEL.into(),
            quality_model: state::DEFAULT_MODEL.into(),
            api_key: key,
        };
        let (ms, reply) = block_on(ping(&s)).expect("ping 应能连通 DeepSeek");
        assert!(!reply.is_empty());
        println!("ping: {}ms, reply={}", ms, reply);

        let r = block_on(clarify("想学围棋", &s)).unwrap();
        assert!(r.tokens > 0, "真实调用必须记账 token");
        assert!(!r.degraded);
        assert!(!r.clarify.goal.is_empty() && r.clarify.map.len() >= 6);
        assert_ne!(r.clarify.goal, "能独立把「想学围棋」里最常见的一件事做成", "仍是离线降级译文");
        println!("clarify: goal={}, map[0]={}", r.clarify.goal, r.clarify.map[0]);

        let rr = block_on(make_round(&r.clarify.goal, &r.clarify.map[0], "", &s)).unwrap();
        assert!(rr.tokens > 0, "出题必须真实调用");
        assert_eq!(rr.spec.doc["schema_version"], "artboard-1");
        assert!(!rr.degraded(), "真实出题不应降级: {}", rr.spec.doc["generation"]);
        assert!(!artboard::validate_doc(&rr.spec.doc).iter().any(|i| i.code == "answer_leakage"));
        println!("round: task={}, interaction={}", rr.spec.task, rr.spec.doc["interaction"]["type"]);
    }

    #[test]
    fn golden_offline_fallbacks_are_usable_and_labelled() {
        let (_g, _d) = crate::state::test_root("llm-offline-fallback");
        let s = provider();
        let r = block_on(clarify("想学围棋", &s)).unwrap();
        assert_eq!(r.tokens, 0);
        assert!(r.degraded);
        assert!(!r.clarify.goal.is_empty() && !r.clarify.reply.is_empty() && !r.clarify.sections.is_empty());
        assert!(r.clarify.map.len() >= 6 && !r.clarify.suggested_name.is_empty());

        let rr = block_on(make_round(&r.clarify.goal, &r.clarify.map[0], "", &s)).unwrap();
        assert_eq!(rr.tokens, 0);
        assert!(rr.degraded());
        assert_eq!(rr.spec.doc["schema_version"], "artboard-1");
        assert!(rr.spec.doc.get("scene").is_none());
        assert_eq!(rr.spec.doc["interaction"]["type"], "text");
        assert!(artboard::validate_doc(&rr.spec.doc).is_empty());
        assert!(!rr.spec.task.is_empty());

        let j = block_on(judge(&r.clarify.goal, &rr.spec.task, "我的作答", "", &s, None));
        assert!(j.is_err());
    }

    #[test]
    fn structured_judge_json_normalizes_caps_and_empty_pass() {
        let long_fb = "第一句错在这里。第二句说原因。第三句说下一步。第四句不该保留。第五句也不该保留。";
        let long_ep = "错点".repeat(80);
        let long_nf = "下一步".repeat(60);
        let long_tag = "误解标签".repeat(20);
        let raw = json!({
            "passed": "retry",
            "feedback": long_fb,
            "error_point": long_ep,
            "misconception": format!("  [{}]。 ", long_tag),
            "next_focus": long_nf
        })
        .to_string();
        let j = parse_judge_output(&raw, None).unwrap();
        assert_eq!(j.attribution, ATTRIBUTION_STRUCTURED);
        assert!(!j.passed);
        assert!(j.feedback.chars().count() <= MAX_FEEDBACK_CHARS);
        assert!(!j.feedback.contains("第四句"));
        assert!(j.error_point.chars().count() <= MAX_ERROR_POINT_CHARS);
        assert!(j.next_focus.chars().count() <= MAX_NEXT_FOCUS_CHARS);
        assert!(j.misconception.chars().count() <= crate::state::MAX_TAG_CHARS);
        assert!(!j.misconception.contains('['));

        // pass 且无问题：空误解标签合法，保持 structured 可用但不产生错因。
        let pass = json!({
            "passed": "pass",
            "feedback": "这次四个方向都点到了。",
            "error_point": "",
            "misconception": "无",
            "next_focus": "保持逐项数气"
        })
        .to_string();
        let p = parse_judge_output(&pass, None).unwrap();
        assert!(p.passed);
        assert_eq!(p.attribution, ATTRIBUTION_STRUCTURED);
        assert!(p.misconception.is_empty());
        assert!(p.error_point.is_empty());
        assert_eq!(p.next_focus, "保持逐项数气");

        // 兼容 bool passed 与字符串标签归一化。
        let bool_pass = json!({
            "passed": true,
            "feedback": "对了。",
            "error_point": "",
            "misconception": "「漏看气」",
            "next_focus": ""
        })
        .to_string();
        let bp = parse_judge_output(&bool_pass, None).unwrap();
        assert!(bp.passed && bp.attribution == ATTRIBUTION_STRUCTURED);
        assert_eq!(bp.misconception, "漏看气");
    }

    #[test]
    fn judge_degrades_old_invalid_and_partial_output_without_error() {
        let old = parse_judge_output("这里写错了。\n再练", None).unwrap();
        assert_eq!(old.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(!old.passed);
        assert!(old.feedback.contains("这里写错了"));
        assert!(old.misconception.is_empty() && old.error_point.is_empty() && old.next_focus.is_empty());

        let old_pass = parse_judge_output("做对了。\n过", None).unwrap();
        assert!(old_pass.passed && old_pass.attribution == ATTRIBUTION_UNAVAILABLE);

        // 非法 JSON / 截断 JSON：不报错，当纯文本降级。
        let broken = parse_judge_output("{\"feedback\":\"这里漏了一步\",\"passed\":", None).unwrap();
        assert_eq!(broken.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(broken.feedback.contains("这里漏了一步"));
        assert!(broken.misconception.is_empty());

        // 部分字段（缺 error_point/next_focus）：反馈可用，但归因标记为未结构化且不写半截字段。
        let partial = json!({
            "feedback": "漏了一步",
            "passed": "retry",
            "misconception": "漏看气"
        })
        .to_string();
        let pp = parse_judge_output(&partial, None).unwrap();
        assert_eq!(pp.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(!pp.passed);
        assert_eq!(pp.feedback, "漏了一步");
        assert!(pp.misconception.is_empty() && pp.error_point.is_empty() && pp.next_focus.is_empty());

        // 字段类型不对也视为部分/不合规，降级不报错。
        let bad_type = json!({
            "feedback": "漏了一步",
            "passed": true,
            "error_point": "x",
            "misconception": 42,
            "next_focus": "y"
        })
        .to_string();
        let bt = parse_judge_output(&bad_type, None).unwrap();
        assert_eq!(bt.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(bt.misconception.is_empty());

        // 完全空/只有判定行仍然报错（不写假轮次）。
        assert!(parse_judge_output("再练", None).is_err());
        assert!(parse_judge_output("   ", None).is_err());

        // 本地确定性判定永远优先（LLM 说 pass/retry 都不能改）。
        let local_fail = LocalVerdictHint { passed: false, reason: "漏标".into(), verifier: "board-v1".into() };
        let pass_json = json!({
            "passed": "pass", "feedback": "看起来对", "error_point": "",
            "misconception": "", "next_focus": ""
        }).to_string();
        let j1 = parse_judge_output(&pass_json, Some(&local_fail)).unwrap();
        assert!(!j1.passed, "本地判失败时模型 pass 不得覆盖");
        let local_pass = LocalVerdictHint { passed: true, reason: "对了".into(), verifier: "choice-v1".into() };
        let retry_json = json!({
            "passed": "retry", "feedback": "看起来错", "error_point": "x",
            "misconception": "漏看气", "next_focus": "y"
        }).to_string();
        let j2 = parse_judge_output(&retry_json, Some(&local_pass)).unwrap();
        assert!(j2.passed, "本地判通过时模型 retry 不得覆盖");
        assert_eq!(j2.attribution, ATTRIBUTION_STRUCTURED);
    }

    #[test]
    fn judge_http_structured_and_legacy_formats_logged() {
        let (_g, d) = crate::state::test_root("judge-structured-http");
        let structured = json!({
            "passed": "retry",
            "feedback": "第 2 行把气数成 3 口，漏了右边一路。",
            "error_point": "漏数右边一路",
            "misconception": "漏看气",
            "next_focus": "先按四个方向逐点数气"
        })
        .to_string();
        let legacy = "第 3 行漏了一步。\n再练".to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&structured), "200 OK".into()), (openai_ok(&legacy), "200 OK".into())]);
        let p = online_provider(base);
        let r1 = block_on(judge("能下完一盘", "数气", "3 口", "", &p, None)).unwrap();
        assert_eq!(r1.judge.attribution, ATTRIBUTION_STRUCTURED);
        assert_eq!(r1.judge.misconception, "漏看气");
        assert_eq!(r1.judge.error_point, "漏数右边一路");
        let r2 = block_on(judge("能下完一盘", "数气", "3 口", "", &p, None)).unwrap();
        assert_eq!(r2.judge.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(r2.judge.feedback.contains("第 3 行漏了一步"));
        assert!(r2.judge.misconception.is_empty());
        let _ = rx.recv_timeout(Duration::from_secs(2));
        let _ = rx.recv_timeout(Duration::from_secs(2));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace
            .trim()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect();
        let un = events
            .iter()
            .rev()
            .find(|e| e["stage"] == "judge"
                && e["note"].as_str().unwrap_or("").contains("attribution=unavailable"))
            .expect("应有降级 judge trace");
        assert_eq!(un["result"], "ok");
        assert!(un["prompt_version"].as_str().unwrap_or("").contains("judge-v5"));
        assert!(events.iter().any(|e| e["stage"] == "judge"
            && e["note"].as_str().unwrap_or("").contains("attribution=structured")));
    }

    #[test]
    fn round_generation_uses_misconception_feed_and_runs_critic() {
        let plain = prompt_artboard("", "能下完一盘", "数气", "", "", None, false);
        assert!(!plain.contains("近期高频/最近错因"));
        let feed = "- 漏看气（错 3 次）：漏了右边一路";
        let with_feed = prompt_artboard("", "能下完一盘", "数气", "", feed, None, false);
        assert!(with_feed.contains("近期高频/最近错因") && with_feed.contains("漏看气"));

        let (_g, d) = crate::state::test_root("round-feed-http");
        let doc = json!({
            "schema_version": "artboard-1",
            "task": "针对漏看气的新题",
            "content": [{"type": "callout", "tone": "info", "text": "最小概念示意"}],
            "interaction": {"type": "text"},
            "answer_key": {"key_points": ["逐项数气"], "reference_answer": "", "rubric": ["逐项数气"]}
        });
        let critic = json!({
            "scores": {"visual": 4, "content": 4, "control_fit": 4, "leakage": 5},
            "overall_pass": true, "issues": [], "problems": [], "repair_instructions": ""
        });
        let (base, rx) = mock_server(vec![
            (openai_ok(&doc.to_string()), "200 OK".into()),
            (openai_ok(&critic.to_string()), "200 OK".into()),
        ]);
        let p = online_provider(base);
        let rr = block_on(make_round_with_context("能下完一盘", "数气", "", feed, &p)).unwrap();
        assert_eq!(rr.spec.task, "针对漏看气的新题");
        assert_eq!(rr.spec.doc["schema_version"], "artboard-1");
        assert!(!rr.degraded());
        let req1 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let req2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(req1.contains("近期高频/最近错因") && req1.contains("漏看气"));
        assert!(req2.contains("ArtboardDoc"));
        assert!(req1.contains("artboard-1") && req1.contains("content"));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.validate"));
        assert!(events.iter().any(|e| e["stage"] == "round.render_check"));
        assert!(events.iter().any(|e| e["stage"] == "round.critic" && e["result"] == "ok"));
        assert_eq!(events.iter().find(|e| e["stage"] == "round.generate").unwrap()["prompt_version"], "artboard-v1");
        assert_eq!(events.iter().find(|e| e["stage"] == "round.critic").unwrap()["prompt_version"], "critic-v1");

        let off = provider();
        let ro = block_on(make_round_with_context("能下完一盘", "数气", "", feed, &off)).unwrap();
        assert!(ro.degraded() && ro.tokens == 0);
        assert_eq!(ro.spec.doc["interaction"]["type"], "text");
        assert!(ro.spec.doc.get("scene").is_none());
        assert!(artboard::validate_doc(&ro.spec.doc).is_empty());
    }

    #[test]
    fn local_endpoint_without_key_makes_real_request_and_omits_auth() {
        let (_g, _d) = state::test_root("local-no-key-http");
        let (base, rx) = mock_server(vec![(openai_ok("OK"), "200 OK".into())]);
        let p = ProviderConfig {
            id: "local".into(),
            name: "Local".into(),
            base_url: base,
            model: "qwen2.5:7b".into(),
            quality_model: "qwen2.5:7b".into(),
            api_key: String::new(),
        };
        let (_, reply) = block_on(ping(&p)).unwrap();
        assert_eq!(reply, "OK");
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            !req.to_ascii_lowercase().contains("authorization"),
            "本地端点无 key 不应发送 Authorization 头: {}",
            req
        );

        // 迁移兼容：旧的 ollama 占位密钥仍照常发送 Bearer（本地服务会忽略）。
        let (base2, rx2) = mock_server(vec![(openai_ok("OK"), "200 OK".into())]);
        let mut old = p.clone();
        old.base_url = base2;
        old.api_key = "ollama".into();
        let _ = block_on(ping(&old)).unwrap();
        let req2 = rx2.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            req2.to_ascii_lowercase().contains("authorization: bearer ollama"),
            "占位密钥应继续可用: {}",
            req2
        );

        // 远端空 key 仍然直接离线（不发请求）。
        let remote = ProviderConfig {
            base_url: "https://api.deepseek.com".into(),
            api_key: String::new(),
            ..p.clone()
        };
        let e = block_on(ping(&remote)).unwrap_err();
        assert_eq!(e.kind, "no_key", "{}", e);

        // 本地端点失败走正常 HTTP 错误，而不是 no_key/离线。
        let (bad_base, _) = mock_server(vec![("{\"error\":\"bad\"}".into(), "400 Bad Request".into())]);
        let mut bad = p.clone();
        bad.base_url = bad_base;
        let e = block_on(ping(&bad)).unwrap_err();
        assert_ne!(e.kind, "no_key");
        assert_eq!(e.kind, "http", "{}", e);
    }

    // ---- D4 变式生成与本地去重 ----

    #[test]
    fn d4_duplicate_detection_normalization_matrix() {
        let board = json!({"type":"board","size":19,"answer":[[3,3],[9,9]],"multi":true});
        let summary = "board 19 路；答案 D4 J10；多选";
        let prev = "在棋盘上标出九个星位与天元";
        // 同文 / 空白标点 / 大小写全角 / 重排词序，全部视为重皮。
        assert!(is_duplicate_variant(prev, summary, prev, &board));
        assert!(is_duplicate_variant(prev, summary, " 在棋盘上，标出九个星位与天元！ ", &board));
        assert!(is_duplicate_variant("Mark the D4 point", "", "mark the d4 point!", &json!({"type":"text"})));
        assert!(is_duplicate_variant("标出星位与天元九个", "", "九个星位与天元标出", &json!({"type":"text"})));
        // 同答案 + 几乎同题面（原题换皮）→ 判重。
        assert!(is_duplicate_variant(
            "在棋盘上标出九个星位与天元",
            summary,
            "请你在棋盘上标出九个星位和天元",
            &board
        ));
        // 实机 DeepSeek 变式只换几个词的换皮（字频 0.77 + 词组高度相似）也必须判重。
        let nine = json!({"type":"board","size":19,"answer":[[3,3],[3,9],[3,15],[9,3],[9,9],[9,15],[15,3],[15,9],[15,15]],"multi":true});
        assert!(is_duplicate_variant(
            "在空棋盘上标出九个常见开局点，每个点要说明它常在什么局面下使用。",
            "board 19 路；答案 D4 J4 P4 D10 J10 P10 D16 J16 P16；多选",
            "在黑盘上标出九个常见开局点，每个点写得清它常在哪种局面下用。",
            &nine
        ));
        // 同答案但情境已换（字符/词组相似度低）→ 合法变式，不判重。
        assert!(!is_duplicate_variant(
            "计算 9 加 7 等于多少",
            "choice；选项：15 / 16 / 17；答案：16",
            "一共 16 个苹果吃掉 7 个后还剩几个",
            &json!({"type":"choice","options":["7","9","16"],"answer":"16"})
        ));
        // 换了数字/答案，即使问法相似也不判重（变式鼓励换数字）。
        assert!(!is_duplicate_variant(
            "计算 9 加 7 等于多少",
            "choice；选项：15 / 16 / 17；答案：16",
            "计算 8 加 6 等于多少",
            &json!({"type":"choice","options":["13","14","15"],"answer":"14"})
        ));
        // 题面一字不改即使控件答案变了仍是重复题面。
        assert!(is_duplicate_variant(
            prev,
            summary,
            prev,
            &json!({"type":"board","size":19,"answer":[[1,1]],"multi":false})
        ));
    }

    #[test]
    fn d4_variant_prompt_includes_previous_answer_with_single_doc_call() {
        let vi = VariantInput {
            kind: state::ROUND_KIND_RETRY.into(),
            previous_task: "PREV_TASK_MARK".into(),
            previous_did: "PREV_DID_MARK".into(),
            previous_control: "PREV_CTL_MARK".into(),
        };
        let gen = prompt_artboard("", "能下完一盘", "数气", "", "", Some(&vi), false);
        assert!(gen.contains("PREV_TASK_MARK") && gen.contains("PREV_DID_MARK"));
        assert!(gen.contains("PREV_CTL_MARK"));
        assert!(gen.contains("先换情境再出题") && gen.contains("不能只是原题换皮"));
        assert!(gen.contains("禁止只换数字、同义词、语序或错别字"));
        let strong = prompt_artboard("", "能下完一盘", "数气", "", "", Some(&vi), true);
        assert!(strong.contains("彻底更换情境") && strong.contains("本地去重"));
        let plain = prompt_artboard("", "能下完一盘", "数气", "", "", None, false);
        assert!(!plain.contains("这是同一地图项的变式题"));
    }

    fn variant_doc_body(task: &str, points: Value) -> String {
        let v = json!({
            "schema_version": "artboard-1",
            "task": task,
            "scene": {
                "kind": "board", "w": 19, "h": 19,
                "pieceTypes": [
                    {"id": "black", "side": "black", "color": "#1B2026", "shape": "circle"},
                    {"id": "white", "side": "white", "color": "#F5F7F8", "shape": "circle"}
                ],
                "pieces": []
            },
            "content": [{"type": "markdown", "text": "只标空点，不写答案。"}],
            "interaction": {"type": "board", "mode": "mark", "multi": points.as_array().map(|a| a.len() > 1).unwrap_or(false)},
            "answer_key": {"points": points}
        });
        openai_ok(&v.to_string())
    }
    fn critic_pass() -> String {
        openai_ok(&json!({
            "scores": {"visual": 4, "content": 4, "control_fit": 4, "leakage": 5},
            "overall_pass": true, "issues": [], "problems": [], "repair_instructions": ""
        }).to_string())
    }

    #[test]
    fn d4_variant_mock_includes_prev_and_retries_once_on_duplicate() {
        let (_g, d) = state::test_root("d4-variant-retry-http");
        let prev_task = "在棋盘上标出星位与天元";
        let prev_ctl = "board 19x19；无预置子；mark；答案 D4 J10 P16；多选";
        let dup_doc = variant_doc_body(prev_task, json!([[3,3],[9,9],[15,15]]));
        let new_task = "黑棋角上三子被叫吃，请标出做活的两个要点";
        let new_doc = variant_doc_body(new_task, json!([[2,2],[2,3]]));
        let (base, rx) = mock_server(vec![
            (dup_doc, "200 OK".into()),
            (new_doc, "200 OK".into()),
            (critic_pass(), "200 OK".into()),
        ]);
        let p = online_provider(base);
        let vi = VariantInput {
            kind: state::ROUND_KIND_RETRY.into(),
            previous_task: prev_task.into(),
            previous_did: "D4".into(),
            previous_control: prev_ctl.into(),
        };
        let rr = block_on(make_round_cancellable_with_variant(
            "能下完一盘",
            "标星位",
            "",
            "",
            Some(&vi),
            &p,
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(rr.variant, state::VARIANT_RETRIED);
        assert!(rr.variant_note.contains("重试 1 次"));
        assert_eq!(rr.spec.task, new_task);
        assert!(rr.tokens > 0);
        let mut reqs = Vec::new();
        for _ in 0..3 {
            reqs.push(rx.recv_timeout(Duration::from_secs(3)).unwrap());
        }
        let variant_reqs: Vec<&String> = reqs.iter().filter(|r| r.contains("这是同一地图项的变式题") && r.contains("ArtboardDoc")).collect();
        let critic_reqs: Vec<&String> = reqs.iter().filter(|r| r.contains("你是严格的通用教学产品 QA 评审")).collect();
        assert_eq!(variant_reqs.len(), 2, "初次生成 + 变式重试各一次");
        assert_eq!(critic_reqs.len(), 1, "只在修复/重试成功后 critic 一次");
        assert!(variant_reqs.iter().all(|r| r.contains(prev_task) && r.contains(prev_ctl)));
        assert!(variant_reqs.iter().any(|r| r.contains("彻底更换情境")));
        assert!(
            variant_reqs[1].contains("上一次生成的变式") && variant_reqs[1].contains("禁止照搬"),
            "retry prompt should include the duplicate variant text: {}",
            variant_reqs[1]
        );
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "retry"
            && e["prompt_version"].as_str().unwrap_or("").contains("artboard-v1")));
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "ok"
            && e["note"].as_str().unwrap_or("").contains("variant=retried")));
    }

    #[test]
    fn d4_still_duplicate_and_offline_fall_back_to_labelled_local_variant() {
        let (_g, d) = state::test_root("d4-variant-fallback-http");
        let prev_task = "在棋盘上标出星位与天元";
        let prev_ctl = "board 19x19；无预置子；mark；答案 D4 J10 P16；多选";
        let body = variant_doc_body(prev_task, json!([[3,3],[9,9],[15,15]]));
        let (base, _rx) = mock_server(vec![
            (body.clone(), "200 OK".into()),
            (body, "200 OK".into()),
        ]);
        let p = online_provider(base);
        let vi = VariantInput {
            kind: state::ROUND_KIND_RETRY.into(),
            previous_task: prev_task.into(),
            previous_did: "D4".into(),
            previous_control: prev_ctl.into(),
        };
        let rr = block_on(make_round_cancellable_with_variant(
            "能下完一盘",
            "标星位",
            "",
            "",
            Some(&vi),
            &p,
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(rr.variant, state::VARIANT_FALLBACK);
        assert!(rr.variant_note.contains("本地兜底变式"));
        assert!(rr.spec.task.contains("本地兜底变式"));
        assert!(!is_duplicate_variant(prev_task, prev_ctl, &rr.spec.task, &rr.spec.control));
        assert_eq!(rr.spec.doc["interaction"]["type"], "text");
        assert!(artboard::validate_doc(&rr.spec.doc).is_empty());
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "degraded"
            && e["note"].as_str().unwrap_or("").contains("fallback=local")));

        let off = provider();
        let ro = block_on(make_round_cancellable_with_variant(
            "能下完一盘",
            "标星位",
            "",
            "",
            Some(&vi),
            &off,
            &CancelToken::new(),
        ))
        .unwrap();
        assert_eq!(ro.variant, state::VARIANT_FALLBACK);
        assert!(ro.degraded() && ro.tokens == 0);
        assert!(ro.spec.task.contains("本地兜底变式"));
        assert!(!ro.spec.task.contains("PREV_TASK"));
        assert_eq!(ro.spec.doc["interaction"]["type"], "text");
    }

    #[test]
    fn d5_concise_feedback_style_caps_structured_and_plain_fallback() {
        let long_fb = format!(
            "{}。{}。{}。",
            "第一句错了".repeat(12),
            "第二句是原因".repeat(12),
            "第三句不该保留".repeat(12)
        );
        let structured = json!({
            "passed": "retry",
            "feedback": long_fb,
            "error_point": "漏数右边一路",
            "misconception": "漏看气",
            "next_focus": "先按四个方向逐点数"
        })
        .to_string();
        let j = parse_judge_output_with_style(&structured, None, FeedbackStyle::concise()).unwrap();
        assert_eq!(j.attribution, ATTRIBUTION_STRUCTURED);
        assert!(j.feedback.chars().count() <= MAX_FEEDBACK_CHARS_CONCISE, "{}", j.feedback);
        assert!(j.feedback.matches('。').count() <= MAX_FEEDBACK_SENTENCES_CONCISE);
        assert!(!j.feedback.contains("第三句"), "{}", j.feedback);
        // 结构化归因字段不受简洁度截断影响。
        assert_eq!(j.error_point, "漏数右边一路");
        assert_eq!(j.misconception, "漏看气");
        assert_eq!(j.next_focus, "先按四个方向逐点数");

        let plain = format!(
            "{}。{}。{}。\n再练",
            "第一句说明".repeat(14),
            "第二句原因".repeat(14),
            "第三句多余".repeat(14)
        );
        let pj = parse_judge_output_with_style(&plain, None, FeedbackStyle::concise()).unwrap();
        assert_eq!(pj.attribution, ATTRIBUTION_UNAVAILABLE);
        assert!(!pj.passed);
        assert!(pj.feedback.chars().count() <= MAX_FEEDBACK_CHARS_CONCISE, "{}", pj.feedback);
        assert!(pj.feedback.matches('。').count() <= MAX_FEEDBACK_SENTENCES_CONCISE);
        assert!(!pj.feedback.contains("第三句"), "{}", pj.feedback);

        // 常规档仍允许 3 句 / 240 字。
        let std_j = parse_judge_output_with_style(&structured, None, FeedbackStyle::standard()).unwrap();
        assert!(std_j.feedback.chars().count() <= MAX_FEEDBACK_CHARS);
        assert!(std_j.feedback.chars().count() > 0);
    }

    #[test]
    fn d5_concise_judge_prompt_and_trace_record_policy() {
        let (_g, d) = crate::state::test_root("d5-concise-judge");
        let concise_prompt = prompt_judge_with_style(
            "能下完一盘", "选一手", "C3", "", None, FeedbackStyle::concise(),
        );
        assert!(concise_prompt.contains("2 句") && concise_prompt.contains("160"), "{}", concise_prompt);
        assert!(concise_prompt.contains("简明"), "{}", concise_prompt);
        let std_prompt = prompt_judge("能下完一盘", "选一手", "C3", "", None);
        assert!(std_prompt.contains("3 句") && std_prompt.contains("240"));

        let structured = json!({
            "passed": "pass",
            "feedback": "这次对了。仍要继续检查边界。",
            "error_point": "",
            "misconception": "",
            "next_focus": "保持逐项核对"
        })
        .to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&structured), "200 OK".into())]);
        let p = online_provider(base);
        let out = block_on(judge_cancellable_with_style(
            "能下完一盘",
            "选一手",
            "C3",
            "",
            &p,
            None,
            FeedbackStyle::concise(),
            &CancelToken::new(),
        ))
        .unwrap();
        assert!(out.judge.passed);
        assert_eq!(out.judge.attribution, ATTRIBUTION_STRUCTURED);
        assert!(out.judge.feedback.chars().count() <= MAX_FEEDBACK_CHARS_CONCISE);
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(req.contains("160"), "提示词应带简明明细: {}", req);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "judge");
        assert_eq!(last["prompt_version"], PROMPT_VERSION_JUDGE);
        assert_eq!(last["prompt_version"], "judge-v5");
        let note = last["note"].as_str().unwrap_or("");
        assert!(note.contains("attribution=structured"), "{}", note);
        assert!(note.contains("tier=concise"), "{}", note);
        assert!(note.contains("policy=scaffold-v1"), "{}", note);
    }
    // ---- Batch 6：真实模型质量约束、离线回归夹具与错误呈现 ----

    #[test]
    fn real_model_regression_fixtures_cover_variant_clarify_and_judge() {
        let raw = include_str!("../fixtures/real_model_regression.json");
        let fx: Value = serde_json::from_str(raw).expect("fixture json");
        let variants = fx["variant_reskin_samples"].as_array().unwrap();
        assert!(!variants.is_empty());
        for s in variants {
            let id = s["id"].as_str().unwrap_or("");
            let prev = s["previous_task"].as_str().unwrap();
            let summary = s["previous_control_summary"].as_str().unwrap();
            let new_task = s["new_task"].as_str().unwrap();
            let new_control = &s["new_control"];
            assert!(
                is_duplicate_variant(prev, summary, new_task, new_control),
                "fixture variant reskin not detected: {}",
                id
            );
        }
        let map_items = fx["clarify_non_practice_map_items"].as_array().unwrap();
        assert!(!map_items.is_empty());
        for s in map_items {
            let id = s["id"].as_str().unwrap_or("");
            let item = s["item"].as_str().unwrap();
            let should = s["should_reject"].as_bool().unwrap();
            assert_eq!(is_non_practice_map_item(item), should, "fixture {}: {}", id, item);
            if should {
                let (cleaned, replaced) = sanitize_clarify_map(&[item.to_string()]);
                assert_eq!(replaced.len(), 1, "{}", id);
                assert!(cleaned[0].contains("已改为可练习项"), "{} -> {}", id, cleaned[0]);
                assert!(!is_non_practice_map_item(&cleaned[0]), "cleaned still non-practice: {}", cleaned[0]);
            }
        }
        let judges = fx["judge_malformed_samples"].as_array().unwrap();
        assert!(!judges.is_empty());
        for s in judges {
            let id = s["id"].as_str().unwrap_or("");
            let raw = s["raw"].to_string();
            let mut j = parse_judge_output_with_style(&raw, None, FeedbackStyle::standard())
                .expect("fixture should parse");
            let ctx = s["context"].as_str().unwrap_or("");
            let mut parts = ctx.split(" · ");
            if let (Some(g), Some(t)) = (parts.next(), parts.next()) {
                repair_judge_terms(&mut j, g, t);
            }
            assert_eq!(
                j.attribution,
                s["expect_attribution"].as_str().unwrap(),
                "fixture {}",
                id
            );
            for c in s["expect_feedback_contains"].as_array().unwrap() {
                assert!(j.feedback.contains(c.as_str().unwrap()), "fixture {} missing {}: {}", id, c, j.feedback);
            }
            for c in s["expect_feedback_not_contains"].as_array().unwrap() {
                assert!(!j.feedback.contains(c.as_str().unwrap()), "fixture {} leaked {}: {}", id, c, j.feedback);
            }
            assert!(j.feedback.chars().count() <= MAX_FEEDBACK_CHARS);
            assert!(j.error_point.chars().count() <= MAX_ERROR_POINT_CHARS);
        }
    }

    #[test]
    fn phasec_clarify_map_item_single_action_constraints() {
        assert!(map_item_issue("数清一块棋的气").is_none());
        assert!(map_item_issue("在棋盘上摆出三种吃子形状并说出气数").is_some());
        assert!(map_item_issue("跟读五个元音并录下自评").is_some());
        assert!(map_item_issue("在空白棋盘上标出双方底线与兵线").is_none());
        assert!(clarify_map_issues(&["写出五个句子".into(), "判断并说明理由".into(), "用万用表测量电阻".into()]).len() >= 2);
    }

    #[test]
    fn clarify_prompt_and_local_cleaner_guard_non_practice_actions() {
        let prompt = prompt_clarify("想学围棋");
        assert!(prompt.contains("可练习、可验收"), "{}", prompt);
        assert!(prompt.contains("禁止") && prompt.contains("注册账号") && prompt.contains("下载/安装软件"));
        assert!(prompt.contains("屏幕上可完成的示例分析或代码练习"), "需要说明可屏幕验收的替代写法");

        let (_g, d) = state::test_root("clarify-map-clean");
        let inner = json!({
            "suggested_name": "围棋",
            "goal": "能独立下完一盘并说清依据",
            "reply": "先按这几项练。",
            "sections": ["气", "死活"],
            "map": [
                "注册账号并绑定手机号",
                "下载打谱软件并安装到电脑",
                "数清一块棋的气",
                "安装环境并跑通示例"
            ]
        })
        .to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&inner), "200 OK".into())]);
        let p = online_provider(base);
        let r = block_on(clarify("想学围棋", &p)).unwrap();
        assert!(!r.degraded);
        assert!(r.map_note.contains("2 个非练习地图项"), "{}", r.map_note);
        assert!(r.clarify.map[0].contains("已改为可练习项"), "{}", r.clarify.map[0]);
        assert!(r.clarify.map[1].contains("已改为可练习项"), "{}", r.clarify.map[1]);
        assert!(!r.clarify.map[0].contains("注册账号") && !r.clarify.map[1].contains("下载"));
        assert_eq!(r.clarify.map[2], "数清一块棋的气");
        assert_eq!(r.clarify.map[3], "安装环境并跑通示例");
        let req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(req.contains("clarify-v2") || req.contains("可练习、可验收"));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "clarify");
        assert_eq!(last["result"], "ok");
        assert_eq!(last["prompt_version"], "clarify-v2");
        assert!(last["note"].as_str().unwrap_or("").contains("map_cleaned=2"));
    }

    #[test]
    fn judge_v5_prompt_and_malformed_output_are_cleaned() {
        let prompt = prompt_judge("能下完一盘", "在棋盘上数气", "3 口", "", None);
        assert!(prompt.contains("自然、通顺的中文"), "{}", prompt);
        assert!(prompt.contains("不要自造术语") && prompt.contains("乱码"), "{}", prompt);
        assert!(prompt.contains("不要连续堆叠重复字符"), "{}", prompt);

        let (_g, d) = state::test_root("judge-v5-clean");
        let raw = json!({
            "passed": "retry",
            "feedback": "第 2 行把气数成 3 口！！！！！！黑黑黑黑盘漏了右边一路。",
            "error_point": "漏数右边一路",
            "misconception": "漏看气",
            "next_focus": "先按四个方向逐点数气"
        })
        .to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&raw), "200 OK".into())]);
        let p = online_provider(base);
        let out = block_on(judge("能下完一盘", "在棋盘上数气", "3 口", "", &p, None)).unwrap();
        assert_eq!(out.judge.attribution, ATTRIBUTION_STRUCTURED);
        assert!(out.judge.feedback.contains("棋盘"), "{}", out.judge.feedback);
        assert!(!out.judge.feedback.contains("黑盘"), "{}", out.judge.feedback);
        assert!(!out.judge.feedback.contains("！！！！！！"), "{}", out.judge.feedback);
        assert!(!out.judge.feedback.contains("黑黑黑黑"), "{}", out.judge.feedback);
        assert_eq!(out.judge.error_point, "漏数右边一路");
        let _req = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let last: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        assert_eq!(last["stage"], "judge");
        assert_eq!(last["prompt_version"], "judge-v5");
    }

    #[test]
    fn error_messages_are_classified_concisely_and_detail_is_redacted_capped_in_trace() {
        let long_body = format!(
            "{{\"error\":{{\"message\":\"invalid api key\",\"echo\":\"sk-forge-e2e\",\"pad\":\"{}\"}}}}",
            "x".repeat(500)
        );
        let e401 = http_error(401, &long_body, "sk-forge-e2e");
        assert!(e401.summary().starts_with("HTTP 401"), "{}", e401.summary());
        assert!(e401.summary().contains("密钥无效或未授权"), "{}", e401.summary());
        assert!(e401.summary().contains("API key"), "{}", e401.summary());
        assert!(!e401.summary().contains('{') && !e401.summary().contains("invalid api key"));
        let d = e401.trace_detail();
        assert!(d.chars().count() <= 200, "trace detail too long: {}", d.chars().count());
        assert!(d.contains("HTTP 401"));
        assert!(!d.contains("sk-forge-e2e"), "trace detail leaked key: {}", d);
        assert!(d.contains("[REDACTED]"), "trace detail should mark redaction: {}", d);

        // 脱敏只抹掉真正的 sk- token，不要把 prompt 版本名（task-v5）误伤。
        let marker = LlmError {
            kind: "http",
            status: Some(500),
            retryable: false,
            message: "x".into(),
            detail: "task-v5 failed; echo sk-abc12345".into(),
        };
        let md = marker.trace_detail();
        assert!(md.contains("task-v5"), "{}", md);
        assert!(md.contains("[REDACTED]") && !md.contains("sk-abc12345"), "{}", md);

        assert!(http_error(402, "", "sk-x").summary().contains("余额不足"));
        assert!(http_error(404, "", "sk-x").summary().contains("模型不存在"));
        assert!(http_error(400, "{\"error\":{\"code\":\"model_not_found\"}}", "sk-x")
            .summary()
            .contains("模型不存在"));
        assert!(http_error(400, "bad param", "sk-x").summary().contains("模型名"));
        let e429 = http_error(429, "rate limited", "sk-x");
        assert!(e429.summary().contains("限流") && e429.retryable);
        let e500 = http_error(500, "boom", "sk-x");
        assert!(e500.summary().contains("暂时不可用") && e500.retryable);
        assert!(!http_error(403, "forbidden", "sk-x").retryable);

        // 普通请求失败路径：clarify 降级 error 只给简短原因，trace 保留 ≤200 字符脱敏细节。
        let (_g, d) = state::test_root("error-detail-trace");
        let (base, _rx) = mock_server(vec![(long_body, "401 Unauthorized".into())]);
        let p = online_provider(base);
        let r = block_on(clarify("想学围棋", &p)).unwrap();
        assert!(r.degraded && r.tokens == 0);
        assert!(r.error.contains("HTTP 401") && r.error.contains("密钥无效"));
        assert!(!r.error.contains('{') && !r.error.contains("sk-forge-e2e"));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let ev: Value = serde_json::from_str(trace.trim().lines().last().unwrap()).unwrap();
        let ev_err = ev["error"].as_str().unwrap_or("");
        assert!(ev_err.chars().count() <= 200, "{}", ev_err.chars().count());
        assert!(ev_err.contains("HTTP 401") && !ev_err.contains("sk-forge-e2e"));
        assert!(ev_err.contains("[REDACTED]"), "{}", ev_err);

        // 返回格式异常：用户只看到归类原因，原始非 JSON 内容只进 detail。
        let (base2, rx2) = mock_server(vec![("not-json-body-marker".to_string(), "200 OK".into())]);
        let p2 = online_provider(base2);
        let e = block_on(ping(&p2)).unwrap_err();
        assert_eq!(e.kind, "parse");
        assert!(e.summary().contains("格式异常"), "{}", e.summary());
        assert!(!e.summary().contains("not-json-body-marker"));
        assert!(e.trace_detail().contains("not-json-body-marker"));
        let _ = rx2.recv_timeout(Duration::from_secs(3));

        // 地址不可达/网络失败：不把 reqwest 底层英文串给用户。
        let p3 = online_provider("http://127.0.0.1:1".into());
        let e3 = block_on(ping(&p3)).unwrap_err();
        assert_ne!(e3.summary(), "", "{}", e3);
        assert!(e3.trace_detail().chars().count() <= 200);
        if e3.kind == "network" {
            assert!(e3.summary().contains("地址不可达或网络失败"), "{}", e3.summary());
            assert!(!e3.summary().contains("127.0.0.1"), "{}", e3.summary());
        }
    }

    #[test]
    fn phaseb_agent_loop_repair_and_safe_fallback() {
        let (_g, d) = crate::state::test_root("phaseb-repair-loop");
        let valid = json!({
            "schema_version": "artboard-1",
            "task": "写出一个具体步骤",
            "content": [
                {"type": "callout", "tone": "info", "text": "先分清目标与约束。"},
                {"type": "markdown", "text": "用你自己的话写出下一步。"}
            ],
            "interaction": {"type": "text", "placeholder": "写出你的作答"},
            "answer_key": {"key_points": ["给出具体步骤"], "reference_answer": "", "rubric": ["步骤可检查"]}
        });
        let invalid = json!({
            "schema_version": "artboard-1",
            "task": "填一个点",
            "content": [{"type": "markdown", "text": "在棋盘上标出。"}],
            "interaction": {"type": "board", "mode": "mark"},
            "answer_key": {"points": [[99, 99]]}
        });
        let critic_pass = json!({
            "scores": {"visual": 4, "content": 4, "control_fit": 4, "leakage": 5},
            "overall_pass": true, "issues": [], "problems": [], "repair_instructions": ""
        });
        let (base, rx) = mock_server(vec![
            (openai_ok(&invalid.to_string()), "200 OK".into()),
            (openai_ok(&valid.to_string()), "200 OK".into()),
            (openai_ok(&critic_pass.to_string()), "200 OK".into()),
        ]);
        let p = online_provider(base);
        let rr = block_on(make_round("能写清步骤", "写出一个步骤", "", &p)).unwrap();
        assert_eq!(rr.spec.task, "写出一个具体步骤");
        assert!(!rr.degraded());
        let gen = &rr.spec.doc["generation"];
        assert_eq!(gen["repairs"], 1);
        assert!(gen["attempts"].as_u64().unwrap() >= 2);
        assert!(rr.spec.doc["interaction"]["type"] == "text");
        // first request is generation, second is repair prompt, third is critic
        let r1 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let r2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let r3 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(r1.contains("ArtboardDoc") && r2.contains("请修复一份没有通过校验") && r3.contains("QA 评审"));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.repair" && e["result"] == "retry"));
        assert!(events.iter().any(|e| e["stage"] == "round.validate" && e["result"] == "error"));
        assert!(events.iter().any(|e| e["stage"] == "round.critic" && e["result"] == "ok"));

    }

    #[test]
    fn phasee_agent_loop_wrapper_records_meta_and_falls_back_safely() {
        let (_g, d) = crate::state::test_root("phasee-agent-wrapper");
        let invalid = json!({
            "schema_version": "artboard-1",
            "task": "填一个点",
            "content": [{"type": "markdown", "text": "在棋盘上标出。"}],
            "interaction": {"type": "board", "mode": "mark"},
            "answer_key": {"points": [[99, 99]]}
        });
        let body = openai_ok(&invalid.to_string());
        let responses: Vec<(String, String)> = (0..crate::agent::AGENT_MAX_STEPS)
            .map(|_| (body.clone(), "200 OK".into()))
            .collect();
        let (base, rx) = mock_server(responses);
        let p = online_provider(base);
        let rr = block_on(make_round_via_agent(
            "方向",
            "能下完一盘",
            "在棋盘上标出星位",
            "",
            "",
            None,
            &p,
            &CancelToken::new(),
        ))
        .unwrap();
        assert!(rr.degraded());
        assert_eq!(rr.spec.doc["interaction"]["type"], "text");
        assert!(crate::artboard::validate_doc(&rr.spec.doc).is_empty());
        let ag = &rr.spec.doc["generation"]["agent"];
        assert_eq!(ag["enabled"], true);
        assert_eq!(ag["steps"], crate::agent::AGENT_MAX_STEPS as u64);
        assert_eq!(ag["stop_reason"], "max_steps");
        assert_eq!(ag["final_doc"], false);
        assert!(ag["tool_counts"].is_object());
        assert_eq!(rr.spec.doc["generation"]["final_prompt_version"], crate::agent::PROMPT_VERSION_AGENT);
        let mut got = 0;
        while rx.recv_timeout(Duration::from_millis(50)).is_ok() {
            got += 1;
        }
        assert_eq!(got, crate::agent::AGENT_MAX_STEPS);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap_or_default();
        assert!(trace.contains("round.agent.step") && trace.contains("round.agent.done"));
        assert!(trace.contains("round.fallback"));
    }

    #[test]
    fn phaseb_agent_loop_safe_fallback_after_max_repairs() {
        // After max 2 repairs still invalid -> safe degraded generic concept card (never an unrelated board).
        let (_g2, d2) = crate::state::test_root("phaseb-fallback-loop");
        let invalid = json!({
            "schema_version": "artboard-1",
            "task": "填一个点",
            "content": [{"type": "markdown", "text": "在棋盘上标出。"}],
            "interaction": {"type": "board", "mode": "mark"},
            "answer_key": {"points": [[99, 99]]}
        });
        let (base2, _rx2) = mock_server(vec![
            (openai_ok(&invalid.to_string()), "200 OK".into()),
            (openai_ok(&invalid.to_string()), "200 OK".into()),
            (openai_ok(&invalid.to_string()), "200 OK".into()),
        ]);
        let p2 = online_provider(base2);
        let fb = block_on(make_round("能下完一盘", "在棋盘上标出星位", "", &p2)).unwrap();
        assert!(fb.degraded());
        assert_eq!(fb.spec.doc["interaction"]["type"], "text");
        assert!(fb.spec.doc.get("scene").is_none());
        assert!(fb.spec.doc["degraded"].as_bool().unwrap_or(false));
        assert_eq!(fb.spec.doc["generation"]["repairs"], 2);
        assert!(crate::artboard::validate_doc(&fb.spec.doc).is_empty());
        let trace2 = std::fs::read_to_string(d2.join("trace.jsonl")).unwrap();
        let ev2: Vec<Value> = trace2.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(ev2.iter().any(|e| e["stage"] == "round.fallback" && e["result"] == "degraded"));
    }

}
