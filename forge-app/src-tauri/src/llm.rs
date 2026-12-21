//! 三段提示词 + 一个 OpenAI 兼容的 chat/completions 客户端。
//! HTTP 层支持 429/5xx/网络错误指数退避重试、可取消、类型化错误。
//! 降级只用于 clarify / 出题段；judge 失败返回错误，由上层决定不记轮次。

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::cancel::CancelToken;
use crate::state::{self, ProviderConfig};

pub const PROMPT_VERSION_CLARIFY: &str = "clarify-v2";
pub const PROMPT_VERSION_LOOK: &str = "look-v1";
pub const PROMPT_VERSION_TASK: &str = "task-v5";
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
        self.look_degraded || self.task_degraded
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
fn redact_secret_patterns(input: &str) -> String {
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
const EXAMPLE_BOARD: &str = "合格板书样例（只给最小概念，不求好看，不含解法）：
<p>气：紧邻棋子的空点。数气只看上下左右四口。</p><svg viewBox=\"0 0 120 40\"><text x=\"8\" y=\"24\">四口</text></svg>";

const EXAMPLE_TASK: &str = "合格题干样例（一句话、不讲解、不列清单）：
落一子，把这一块连成两口气。";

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
            retryable: false,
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
            "练习「{}」：写出 3 条判断依据并说明理由（已改为可练习项）",
            cap_chars(&core, 14)
        )
    } else {
        "写出这件事要准备的 3 条判断依据并说明理由（已改为可练习项）".to_string()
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

fn boardish(item: &str, goal: &str) -> bool {
    ["棋", "落子", "棋盘", "局面"].iter().any(|k| item.contains(*k) || goal.contains(*k))
}

/// 题目要求在图上标东西时，控件必须是可点的棋盘，不能退化成纯文字。
fn marking_task(item: &str, goal: &str) -> bool {
    ["标出", "圈出", "摆出", "标记", "星位", "天元", "落子", "着点"]
        .iter()
        .any(|k| item.contains(*k) || goal.contains(*k))
}

const BOARD_SIZES: [u64; 4] = [5, 9, 13, 19];

fn nearest_size(n: u64) -> u64 {
    BOARD_SIZES
        .iter()
        .copied()
        .min_by_key(|s| s.abs_diff(n))
        .unwrap_or(5)
}

fn fallback_control(item: &str, goal: &str) -> Value {
    if marking_task(item, goal) {
        json!({"type": "board", "size": 19, "stones": [], "answer": [], "multi": true})
    } else if boardish(item, goal) {
        json!({
            "type": "board", "size": 5, "multi": false,
            "stones": [[1, 2], [2, 3], [3, 2]],
            "answer": [[2, 2]]
        })
    } else {
        json!({"type": "text"})
    }
}

fn valid_points(v: Option<&Value>, size: u64) -> Vec<Value> {
    v.and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_array())
                .filter_map(|p| {
                    let r = p.first()?.as_u64()?;
                    let c = p.get(1)?.as_u64()?;
                    if r < size && c < size {
                        Some(json!([r, c]))
                    } else {
                        None
                    }
                })
                .collect::<Vec<Value>>()
        })
        .unwrap_or_default()
}

/// 把模型的 control 收敛到前端认识的三种，并补齐 size / multi / 多点 answer。
/// 控件由代码决定，模型只给建议：凡是要「标出」的题，一律给可交互棋盘。
fn normalize_control(v: Value, item: &str, goal: &str) -> Value {
    let kind = get_str(&v, "type");
    match kind.as_str() {
        "text" => {
            if marking_task(item, goal) {
                fallback_control(item, goal)
            } else {
                json!({"type": "text"})
            }
        }
        "choice" => {
            let options = strings(&v, "options");
            if options.is_empty() || marking_task(item, goal) {
                fallback_control(item, goal)
            } else {
                let mut out = json!({"type": "choice", "options": options});
                // 显式答案键：交给确定性判定；无法解析的答案键不保留（回退 LLM）。
                if let Some(raw) = v.get("answer") {
                    if let Some(ans) = crate::verifier::resolve_choice_answer(
                        out.get("options").and_then(|x| x.as_array()).map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str())
                                .map(|x| x.to_string())
                                .collect::<Vec<_>>()
                        }).unwrap_or_default().as_slice(),
                        raw,
                    ) {
                        out["answer"] = json!(ans);
                    }
                }
                out
            }
        }
        "board" => {
            let size = nearest_size(v.get("size").and_then(|x| x.as_u64()).unwrap_or(5));
            let stones = valid_points(v.get("stones"), size);
            let raw = v.get("answer");
            let is_points = raw
                .and_then(|x| x.as_array())
                .and_then(|a| a.first())
                .map(|x| x.is_array())
                .unwrap_or(false);
            let mut answer = if is_points {
                valid_points(raw, size)
            } else {
                raw.and_then(|x| x.as_array())
                    .and_then(|p| {
                        let r = p.first()?.as_u64()?;
                        let c = p.get(1)?.as_u64()?;
                        if r < size && c < size { Some(vec![json!([r, c])]) } else { None }
                    })
                    .unwrap_or_default()
            };
            if answer.len() > 64 {
                answer.truncate(64);
            }
            let multi = v.get("multi").and_then(|x| x.as_bool()).unwrap_or(answer.len() > 1)
                || marking_task(item, goal);
            json!({"type": "board", "size": size, "stones": stones, "answer": answer, "multi": multi})
        }
        _ => fallback_control(item, goal),
    }
}

fn fallback_html() -> String {
    concat!(
        "<p style=\"line-height:1.8\">动手前先分清三样东西：<b>目标</b>（交出什么才算做完）、",
        "<b>约束</b>（哪些条件不能变）、<b>判断依据</b>（拿什么说自己对了）。",
        "把题目里对应的词圈出来，比急着写答案更省时间。下图是这一轮的顺序，不是本题的解法。</p>",
        "<svg viewBox=\"0 0 440 96\" width=\"100%\" height=\"96\" xmlns=\"http://www.w3.org/2000/svg\">",
        "<rect x=\"6\" y=\"16\" width=\"120\" height=\"60\" rx=\"8\" fill=\"#1B222C\" stroke=\"#2A323D\"/>",
        "<rect x=\"160\" y=\"16\" width=\"120\" height=\"60\" rx=\"8\" fill=\"#1B222C\" stroke=\"#2A323D\"/>",
        "<rect x=\"314\" y=\"16\" width=\"120\" height=\"60\" rx=\"8\" fill=\"#1B222C\" stroke=\"#2A323D\"/>",
        "<text x=\"66\" y=\"50\" fill=\"#E8EDF3\" font-size=\"13\" text-anchor=\"middle\">看清题目</text>",
        "<text x=\"220\" y=\"50\" fill=\"#E8EDF3\" font-size=\"13\" text-anchor=\"middle\">做一版最小的</text>",
        "<text x=\"374\" y=\"50\" fill=\"#E8EDF3\" font-size=\"13\" text-anchor=\"middle\">对照找一处</text>",
        "<path d=\"M130 46 H156 M284 46 H310\" stroke=\"#E8A15D\" stroke-width=\"2\" fill=\"none\"/>",
        "<path d=\"M156 46 l-7 -4 v8 z M310 46 l-7 -4 v8 z\" fill=\"#E8A15D\"/>",
        "</svg>",
        "<ul style=\"line-height:1.9\"><li>先用自己的话复述这道题要你交出什么；</li>",
        "<li>只做一版最小的，别一次做完；</li>",
        "<li>留一处明显能改的地方，方便下一轮对照。</li></ul>"
    )
    .to_string()
}

fn fallback_round(goal: &str, item: &str) -> RoundSpec {
    RoundSpec {
        look_html: fallback_html(),
        task: item.to_string(),
        control: fallback_control(item, goal),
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
    RoundSpec {
        look_html: fallback_html(),
        task: local_variant_task(item, v),
        control: fallback_control(item, goal),
    }
}


// ---------------------------------------------------------------- 提示词

const CLARIFY_TPL: &str = "有人只给了一句模糊的方向：「__TEXT__」。
请把它翻译成一句可验收的结果：学完能做成什么、拿什么算做成了。禁止用「入门/进阶/精通/了解/掌握」这类等级词，也不要写成知识点或章节名。
顺带亮出这个方向常见的 3-5 个大分项（名词短语，不是任务）。
再给 6-8 件动词开头、今天就能动手做的具体任务，由易到难，覆盖这些分项，作为草稿地图；不要编号、不要解释、不要给答案。
地图项必须是可练习、可验收的能力动作（如说出/写出/标出/画出一张/复盘/对照找出），不能是账号或消费步骤：禁止把「注册账号、下载/安装软件、购买器材、加微信/进群、关注公众号、扫码、充值/付费/订阅」当成地图项。若学某软件确实需要准备环境，要写成可练习的能力动作（例如「安装环境并跑通第一个示例，写出报错原因」），不能只写安装或下载。
长度硬约束：goal ≤30 字，reply ≤40 字，sections 每条 ≤8 字，map 每条 ≤24 字。只写结果，不写推理过程。
__PERSONA__
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字：
{\"suggested_name\":\"2-6 字的方向名\",\"goal\":\"一句可验收结果\",\"reply\":\"一句自然的人话，把可验收结果和大分项说给他，让他点头或改；不追问、不讲课、不给等级\",\"sections\":[\"...\"],\"map\":[\"...\"]}";

/// 板书段：输入只有目标、当前地图项、知识点范围；不含 recent、不含 control/answer/options。
const LOOK_TPL: &str = "他想练「__GOAL__」，今天轮到地图上的这一项：__ITEM__
__SCOPE__
__PERSONA__
__BOARD_EXAMPLE__
只负责「题前最小前置板书」这一段：产出 look_html，HTML 片段（可含 <p>/<svg>/<ul>，允许简单内联样式），只讲清本题需要的最小概念、术语、示意。板书是纯呈现，不要画需要用户点击/落子的棋盘，那由作答控件承担。可见文字 ≤200 字，只写结果不写推理。
示意图形可用语义色（只给图形用，不改文字颜色）：木色 #D8B98C、墨 #1B2026、白 #F5F7F8、冷青 #9CC6D2、暖橙 #E8A15D；背景保持透明，别把画面画成一片灰。
绝对不能包含本题的解法、正确落子点或选项内容，不要写「应该怎么做」「正确答案是」。丑没关系，讲对就行。
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字：
{\"look_html\":\"...\"}";

/// 题目段：产出 task 与 control，与板书段互不传参。
const TASK_TPL: &str = "他想练「__GOAL__」，今天轮到地图上的这一项：__ITEM__
最近的记录：
__RECENT__
__MISCONCEPTION_BLOCK____VARIANT_BLOCK__
__PERSONA__
__TASK_EXAMPLE__
只负责「今天这一件事 + 作答控件」这一段，不要产出板书。
1. task：今天就能动手做的一件具体小事，一句话（≤50 字），比上次稍难一点；不讲解、不给答案、不列清单。
2. control：只能从三种里挑最贴合该领域的：{\"type\":\"text\"}、{\"type\":\"board\",\"size\":5|9|13|19,\"stones\":[[r,c]],\"answer\":[[r,c],...],\"multi\":true|false}（棋盘类领域用，r/c 是 0 到 size-1 的行列下标，stones 是预置子，answer 是一个或多个点，multi 为 true 时可在棋盘上标多个点）、{\"type\":\"choice\",\"options\":[\"...\",\"...\",\"...\"],\"answer\":\"正确选项文本\"}（有明确答案时把正确选项写进 answer，供本地确定性判分；没有把握可省略）。围棋/棋类方向优先用 board。凡题目要求「标出/圈出/摆出」多个位置的，必须用 board 且 multi:true，并把这些点写进 answer；板书段不画可交互棋盘，交互一律由 control 承担。
只输出一个 JSON 对象，不要 markdown 代码块，不要多余文字：
{\"task\":\"...\",\"control\":{...}}";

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

fn prompt_look(goal: &str, item: &str) -> String {
    render(
        LOOK_TPL,
        &[
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__SCOPE__", KNOWLEDGE_SCOPE),
            ("__BOARD_EXAMPLE__", EXAMPLE_BOARD),
        ],
    )
}

fn prompt_task(goal: &str, item: &str, recent: &str) -> String {
    prompt_task_full(goal, item, recent, "", None, false)
}

fn prompt_task_with_misconceptions(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
) -> String {
    prompt_task_full(goal, item, recent, misconceptions, None, false)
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
    let prev_ctl = cap_plain_chars(&v.previous_control, 140);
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

fn prompt_task_full(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    stronger: bool,
) -> String {
    let feed = misconceptions.trim();
    let block = if feed.is_empty() {
        String::new()
    } else {
        format!(
            "\n本方向近期高频/最近错因（只用于针对这些点设计新题，不要直接写出错因标签、答案或把题变重复）：\n{}\n",
            feed
        )
    };
    let variant_block = variant
        .map(|v| variant_block(v, stronger))
        .unwrap_or_default();
    render(
        TASK_TPL,
        &[
            ("__GOAL__", goal),
            ("__ITEM__", item),
            ("__RECENT__", recent),
            ("__MISCONCEPTION_BLOCK__", &block),
            ("__VARIANT_BLOCK__", &variant_block),
            ("__TASK_EXAMPLE__", EXAMPLE_TASK),
        ],
    )
}

/// 变式被判重后的强化重试 prompt：既带上前一次重复生成结果，也保留原题，避免来回换皮。
fn prompt_task_retry(
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    duplicate_task: &str,
) -> String {
    let base = prompt_task_full(goal, item, recent, misconceptions, variant, true);
    let extra = format!(
        "\n上一次生成的变式（已被本地去重判重，禁止照搬其用词、句式与答案）：{}\n",
        cap_plain_chars(duplicate_task.trim(), 180)
    );
    let marker = "只负责「今天这一件事";
    if let Some(pos) = base.find(marker) {
        let mut out = String::with_capacity(base.len() + extra.len());
        out.push_str(&base[..pos]);
        out.push_str(&extra);
        out.push_str(&base[pos..]);
        out
    } else {
        format!("{}{}", base, extra)
    }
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
            let map_note = if replaced.is_empty() {
                String::new()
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
                state::TraceEvent::new("clarify", "ok", tokens, "")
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
                tokens,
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
pub async fn make_round_cancellable_with_variant(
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
        let task_note = if variant.is_some() {
            "variant=fallback；未配置模型，使用本地兜底变式"
        } else {
            "未配置模型，使用离线模板"
        };
        let t = |stage: &str, note: &str| {
            state::trace_event(
                state::TraceEvent::new(stage, "degraded", 0, note)
                    .model(&model)
                    .note(if stage == "round.task" { note } else { "" })
                    .prompt(if stage == "round.look" { PROMPT_VERSION_LOOK } else { PROMPT_VERSION_TASK }),
            )
        };
        t("round.look", "未配置模型，使用离线模板");
        t("round.task", task_note);
        if variant.is_some() {
            state::trace_event(
                state::TraceEvent::new("round.variant", "degraded", 0, "未配置模型")
                    .model(&model)
                    .note("variant=fallback；未配置模型")
                    .prompt(PROMPT_VERSION_TASK),
            );
        }
        let (spec, variant_status) = if let Some(v) = variant {
            (local_variant_round(goal, item, v), state::VARIANT_FALLBACK.to_string())
        } else {
            (fallback_round(goal, item), String::new())
        };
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

    // 板书段与题目段本就互不传参（板书段看不到答案）：并发请求，
    // 共享同一个取消令牌；慢的一段决定整体耗时。
    let look_prompt = prompt_look(goal, item);
    let task_prompt = prompt_task_full(goal, item, recent, misconceptions, variant, false);
    let ((look_res, look_dur), (task_res, task_dur)) = tokio::join!(
        async {
            let t0 = Instant::now();
            let r = ask(&look_prompt, p, cancel).await;
            (r, t0.elapsed().as_millis() as u64)
        },
        async {
            let t0 = Instant::now();
            let r = ask(&task_prompt, p, cancel).await;
            (r, t0.elapsed().as_millis() as u64)
        },
    );

    if cancel.is_cancelled()
        || look_res.as_ref().err().map(|e| e.is_cancelled()).unwrap_or(false)
        || task_res.as_ref().err().map(|e| e.is_cancelled()).unwrap_or(false)
    {
        let ev = |stage: &str, pv: &str, dur: u64| {
            state::trace_event(
                state::TraceEvent::new(stage, "cancelled", 0, "已取消")
                    .duration(dur)
                    .model(&model)
                    .prompt(pv),
            )
        };
        ev("round.look", PROMPT_VERSION_LOOK, look_dur);
        ev("round.task", PROMPT_VERSION_TASK, task_dur);
        if variant.is_some() {
            ev("round.variant", PROMPT_VERSION_TASK, 0);
        }
        return Err(LlmError::cancelled());
    }

    let mut tokens = 0u64;
    let mut look_degraded = false;
    let mut task_degraded = false;
    let mut errors: Vec<String> = Vec::new();

    let mut look_html = match look_res {
        Ok((content, t, _)) => {
            tokens = tokens.saturating_add(t);
            let got = json_object(&content).and_then(|v| {
                let x = get_str(&v, "look_html");
                if x.is_empty() { None } else { Some(x) }
            });
            match got {
                Some(x) => {
                    state::trace_event(
                        state::TraceEvent::new("round.look", "ok", t, "")
                            .duration(look_dur)
                            .model(&model)
                            .prompt(PROMPT_VERSION_LOOK),
                    );
                    x
                }
                None => {
                    look_degraded = true;
                    errors.push("板书段 JSON/schema 失败".into());
                    state::trace_event(
                        state::TraceEvent::new("round.look", "degraded", t, "JSON/schema 失败，本段降级")
                            .duration(look_dur)
                            .model(&model)
                            .prompt(PROMPT_VERSION_LOOK),
                    );
                    fallback_html()
                }
            }
        }
        Err(e) => {
            look_degraded = true;
            errors.push(format!("板书段：{}", e.summary()));
            state::trace_event(
                state::TraceEvent::new("round.look", "degraded", 0, &e.trace_detail())
                    .duration(look_dur)
                    .model(&model)
                    .prompt(PROMPT_VERSION_LOOK),
            );
            fallback_html()
        }
    };

    // 题目段：失败只降级这一段，板书段真实结果照常保留。
    let mut task_tokens = 0u64;
    let mut task_duration = task_dur;
    let mut task_trace_degraded_note: Option<String> = None;
    let (mut task, mut control) = match task_res {
        Ok((content, t, _)) => {
            tokens = tokens.saturating_add(t);
            task_tokens = task_tokens.saturating_add(t);
            let got = json_object(&content).and_then(|v| {
                let task = {
                    let x = get_str(&v, "task");
                    if x.is_empty() { item.to_string() } else { short(&x, 200) }
                };
                let control = v
                    .get("control")
                    .cloned()
                    .map(|c| normalize_control(c, item, goal))
                    .unwrap_or_else(|| fallback_control(item, goal));
                Some((task, control))
            });
            match got {
                Some(v) => v,
                None => {
                    task_degraded = true;
                    errors.push("题目段 JSON/schema 失败".into());
                    task_trace_degraded_note = Some("JSON/schema 失败，本段降级".into());
                    if let Some(vi) = variant {
                        let fb = local_variant_round(goal, item, vi);
                        (fb.task, fb.control)
                    } else {
                        let fb = fallback_round(goal, item);
                        (fb.task, fb.control)
                    }
                }
            }
        }
        Err(e) => {
            task_degraded = true;
            errors.push(format!("题目段：{}", e.summary()));
            task_trace_degraded_note = Some(format!("题目段：{}", e.trace_detail()));
            if let Some(vi) = variant {
                let fb = local_variant_round(goal, item, vi);
                (fb.task, fb.control)
            } else {
                let fb = fallback_round(goal, item);
                (fb.task, fb.control)
            }
        }
    };

    let mut variant_status = String::new();
    let mut variant_note = String::new();
    if let Some(vi) = variant {
        if task_trace_degraded_note.is_none() {
            let prev_task = if vi.previous_task.trim().is_empty() {
                item
            } else {
                vi.previous_task.as_str()
            };
            let mut duplicate = is_duplicate_variant(
                prev_task,
                &vi.previous_control,
                &task,
                &control,
            );
            let mut retries = 0u32;
            let mut retried_ok = false;
            if duplicate {
                state::trace_event(
                    state::TraceEvent::new("round.variant", "retry", 0, "")
                        .model(&model)
                        .note("duplicate detected; retry with stronger variant instruction")
                        .prompt(PROMPT_VERSION_TASK),
                );
                while duplicate && retries < VARIANT_MAX_RETRIES {
                    retries += 1;
                    let duplicate_so_far = task.clone();
                    let strong_prompt = prompt_task_retry(goal, item, recent, misconceptions, variant, &duplicate_so_far);
                    let t0 = Instant::now();
                    let res = ask(&strong_prompt, p, cancel).await;
                    task_duration = task_duration.saturating_add(t0.elapsed().as_millis() as u64);
                    match res {
                        Ok((content2, t2, _)) => {
                            tokens = tokens.saturating_add(t2);
                            task_tokens = task_tokens.saturating_add(t2);
                            let got2 = json_object(&content2).and_then(|v| {
                                let tk = {
                                    let x = get_str(&v, "task");
                                    if x.is_empty() { item.to_string() } else { short(&x, 200) }
                                };
                                let ctl = v
                                    .get("control")
                                    .cloned()
                                    .map(|c| normalize_control(c, item, goal))
                                    .unwrap_or_else(|| fallback_control(item, goal));
                                Some((tk, ctl))
                            });
                            if let Some((tk2, ctl2)) = got2 {
                                task = tk2;
                                control = ctl2;
                                duplicate = is_duplicate_variant(
                                    prev_task,
                                    &vi.previous_control,
                                    &task,
                                    &control,
                                );
                            }
                        }
                        Err(e) => {
                            if e.is_cancelled() {
                                state::trace_event(
                                    state::TraceEvent::new("round.variant", "cancelled", 0, "已取消")
                                        .model(&model)
                                        .note("variant cancelled")
                                        .prompt(PROMPT_VERSION_TASK),
                                );
                                return Err(LlmError::cancelled());
                            }
                            errors.push(format!("变式重试：{}", e.summary()));
                            state::trace_event(
                                state::TraceEvent::new("round.variant", "error", 0, &e.trace_detail())
                                    .duration(task_duration)
                                    .model(&model)
                                    .prompt(PROMPT_VERSION_TASK),
                            );
                        }
                    }
                }
                if !duplicate {
                    retried_ok = true;
                }
            }
            if duplicate {
                let fb = local_variant_round(goal, item, vi);
                task = fb.task;
                control = fb.control;
                variant_status = state::VARIANT_FALLBACK.to_string();
                variant_note = if retries > 0 {
                    format!(
                        "连续 {} 次模型变式仍与旧题重复，已改用本地兜底变式（未复用原题）",
                        retries + 1
                    )
                } else {
                    "模型变式与旧题重复，已改用本地兜底变式（未复用原题）".to_string()
                };
                state::trace_event(
                    state::TraceEvent::new("round.variant", "degraded", 0, "")
                        .duration(task_duration)
                        .model(&model)
                        .note("duplicate after retries; fallback=local")
                        .prompt(PROMPT_VERSION_TASK),
                );
            } else if retried_ok {
                variant_status = state::VARIANT_RETRIED.to_string();
                variant_note = format!("首次变式与旧题重复，已重试 {} 次生成", retries);
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=retried")
                        .prompt(PROMPT_VERSION_TASK),
                );
            } else {
                variant_status = state::VARIANT_MODEL.to_string();
                state::trace_event(
                    state::TraceEvent::new("round.variant", "ok", 0, "")
                        .model(&model)
                        .note("variant=model")
                        .prompt(PROMPT_VERSION_TASK),
                );
            }
        } else {
            variant_status = state::VARIANT_FALLBACK.to_string();
            variant_note = "题目生成失败，已改用本地兜底变式".to_string();
            state::trace_event(
                state::TraceEvent::new("round.variant", "degraded", 0, "")
                    .duration(task_duration)
                    .model(&model)
                    .note("task failed; fallback=local")
                    .prompt(PROMPT_VERSION_TASK),
            );
        }
    }

    // 题目段 trace：带提示词版本与变式状态；变式兜底/失败时标注 degraded。
    let task_trace_note = if let Some(n) = task_trace_degraded_note.as_ref() {
        if variant_status == state::VARIANT_FALLBACK {
            format!("{}；variant=fallback", n)
        } else {
            n.clone()
        }
    } else if variant.is_some() {
        format!("variant={}", variant_status)
    } else {
        String::new()
    };
    let task_trace_result = if task_trace_degraded_note.is_some() {
        "degraded"
    } else if variant_status == state::VARIANT_FALLBACK {
        "degraded"
    } else {
        "ok"
    };
    let task_trace_error = if task_trace_degraded_note.is_some() {
        task_trace_note.as_str()
    } else {
        ""
    };
    state::trace_event(
        state::TraceEvent::new("round.task", task_trace_result, task_tokens, task_trace_error)
            .duration(task_duration)
            .model(&model)
            .note(&task_trace_note)
            .prompt(PROMPT_VERSION_TASK),
    );

    if leak_check(&look_html, &control) {
        look_degraded = true;
        errors.push("板书命中答案/选项，已丢弃改用模板".into());
        state::trace_event(
            state::TraceEvent::new("leak_check", "degraded", 0, "板书命中答案/选项，丢弃改用 fallback_html")
                .model(&model),
        );
        look_html = fallback_html();
    }

    Ok(RoundResult {
        spec: RoundSpec { look_html, task, control },
        tokens,
        look_degraded,
        task_degraded,
        error: errors.join("；"),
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
        assert!(!leak_check(&fallback_html(), &control));

        let choice = json!({"type":"choice","options":["一路扳","二路爬","脱先"]});
        assert!(leak_check("<p>直接一路扳就对了</p>", &choice));
        assert!(!leak_check(&fallback_html(), &choice));
        assert!(!leak_check("", &control));
        assert!(!leak_check(&fallback_html(), &json!({"type":"text"})));
    }

    #[test]
    fn golden_normalize_control_converges_to_three_kinds() {
        let cases = vec![
            normalize_control(json!({"type":"???","answer":[9,9]}), "写 5 个词", "能说清"),
            normalize_control(json!({}), "落子", "围棋"),
            normalize_control(json!({"type":"choice","options":[]}), "落子", "围棋"),
            normalize_control(json!({"type":"board","answer":[9,9],"stones":[[9,9]]}), "落子", "围棋"),
            normalize_control(json!({"type":"text"}), "", ""),
            normalize_control(json!({"type":"choice","options":["甲","乙"]}), "", ""),
        ];
        for v in cases {
            let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
            assert!(matches!(t, "text" | "choice" | "board"), "非法 type: {}", t);
        }
        assert_eq!(coord_a1(2, 2).as_deref(), Some("C3"));
        assert_eq!(coord_a1(0, 0).as_deref(), Some("A1"));
        assert_eq!(coord_a1(4, 4).as_deref(), Some("E5"));
        assert_eq!(coord_a1(18, 18).as_deref(), Some("S19"));
        assert!(coord_a1(19, 0).is_none());

        // 要「标出」的题必须落到可交互棋盘上，而不是退化成纯文字。
        let marked = normalize_control(json!({"type":"text"}), "标出九个星位与天元", "围棋");
        assert_eq!(marked.get("type").and_then(|x| x.as_str()), Some("board"));
        assert_eq!(marked.get("size").and_then(|x| x.as_u64()), Some(19));
        assert_eq!(marked.get("multi").and_then(|x| x.as_bool()), Some(true));

        let multi = normalize_control(
            json!({"type":"board","size":19,"answer":[[3,3],[9,9]],"multi":true}),
            "标出九个星位与天元", "围棋",
        );
        assert_eq!(multi.get("answer").and_then(|x| x.as_array()).unwrap().len(), 2);
        // 多点标记题里，坐标是题目要讲的概念，不该被误判成板书漏答案。
        assert!(!leak_check("<p>星位在 D4、J10 这类交叉点上</p>", &multi));

        // choice 的显式答案键被规范化保留
        let choice = normalize_control(
            json!({"type":"choice","options":["一路扳","二路爬"],"answer":"二路爬"}),
            "选一手", "围棋",
        );
        assert_eq!(choice.get("answer").and_then(|x| x.as_str()), Some("二路爬"));
    }

    #[test]
    fn golden_persona_and_prompts_share_coach_constraints() {
        let p = persona();
        for kw in [
            "不夸奖", "不改写", "不讲解", "不给完整答案", "哪里不对", "具体到", "不求好看", "讲对", "解释性",
            "说明性长句",
        ] {
            assert!(p.contains(kw), "persona 缺少 {}", kw);
        }
        let prompts = vec![
            prompt_clarify("想学围棋"),
            prompt_look("能下完一盘", "数清气"),
            prompt_task("能下完一盘", "数清气", ""),
            prompt_judge("能下完一盘", "数清气", "C3", "", None),
        ];
        for pr in &prompts {
            for kw in ["不夸奖", "不改写", "不讲解", "不给完整答案", "不求好看", "解释性"] {
                assert!(pr.contains(kw), "提示词缺少 {}", kw);
            }
        }
        // 板书段与题目段结构隔离。
        let look = prompt_look("能下完一盘", "数清气");
        assert!(look.contains(EXAMPLE_BOARD));
        assert!(look.contains("look_html"));
        assert!(!look.contains("answer"));
        assert!(!look.contains("options"));
        assert!(!look.contains("control"));
        assert!(!look.contains("最近的记录"));
        let task = prompt_task("能下完一盘", "数清气", "");
        assert!(task.contains(EXAMPLE_TASK));
        assert!(task.contains("control"));
        assert!(task.contains("answer"));
        assert!(!task.contains("look_html"));
        assert!(prompts[3].contains(EXAMPLE_FEEDBACK));

        let hint = LocalVerdictHint {
            passed: false,
            reason: "漏标 K10".into(),
            verifier: "board-v1".into(),
        };
        let judged = prompt_judge("能下完一盘", "标星位", "D4", "", Some(&hint));
        assert!(judged.contains("board-v1") && judged.contains("未通过") && judged.contains("不要改变判定"));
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
        assert_eq!(state::QUALITY_MODEL_HINT, "deepseek-v4-pro");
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
        assert!(rr.tokens > 0, "板书段/题目段必须真实调用");
        assert!(!rr.spec.look_html.is_empty());
        assert!(!rr.spec.look_html.contains("下图是这一轮的顺序"), "板书被 leak_check 换成了降级模板");
        assert!(!rr.spec.task.is_empty());
        println!("round: task={}, look_len={}", rr.spec.task, rr.spec.look_html.len());
    }

    #[test]
    fn golden_offline_fallbacks_are_usable_and_labelled() {
        let (_g, _d) = state::test_root("llm-offline-fallback");
        let s = provider();
        let r = block_on(clarify("想学围棋", &s)).unwrap();
        assert_eq!(r.tokens, 0);
        assert!(r.degraded);
        assert!(!r.clarify.goal.is_empty() && !r.clarify.reply.is_empty() && !r.clarify.sections.is_empty());
        assert!(r.clarify.map.len() >= 6 && !r.clarify.suggested_name.is_empty());

        let rr = block_on(make_round(&r.clarify.goal, &r.clarify.map[0], "", &s)).unwrap();
        assert_eq!(rr.tokens, 0);
        assert!(rr.degraded());
        assert!(!rr.spec.look_html.is_empty() && !rr.spec.task.is_empty());
        assert!(matches!(
            rr.spec.control.get("type").and_then(|x| x.as_str()),
            Some("text") | Some("choice") | Some("board")
        ));
        assert!(!leak_check(&rr.spec.look_html, &rr.spec.control));

        // judge 失败明确返回错误，不再伪装成降级自评
        let j = block_on(judge(&r.clarify.goal, &rr.spec.task, "C3", "", &s, None));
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
    fn task_prompt_and_make_round_inject_misconceptions_capped() {
        let plain = prompt_task("能下完一盘", "数气", "");
        assert!(!plain.contains("近期高频/最近错因"));
        let feed = "- 漏看气（错 3 次）：漏了右边一路";
        let with_feed = prompt_task_with_misconceptions("能下完一盘", "数气", "", feed);
        assert!(with_feed.contains("近期高频/最近错因") && with_feed.contains("漏看气"));
        assert_eq!(prompt_task_with_misconceptions("能下完一盘", "数气", "", "  "), plain);

        let (_g, _d) = crate::state::test_root("round-feed-http");
        let body = json!({
            "look_html": "<p>最小概念示意</p>",
            "task": "针对漏看气的新题",
            "control": {"type": "text"}
        })
        .to_string();
        let (base, rx) = mock_server(vec![(openai_ok(&body), "200 OK".into()), (openai_ok(&body), "200 OK".into())]);
        let p = online_provider(base);
        let rr = block_on(make_round_with_context("能下完一盘", "数气", "", feed, &p)).unwrap();
        assert_eq!(rr.spec.task, "针对漏看气的新题");
        let r1 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let r2 = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let bodies = format!("{} {}", r1, r2);
        let with_feed_count = [&r1, &r2].iter().filter(|r| r.contains("漏看气")).count();
        assert_eq!(with_feed_count, 1, "只有题目 prompt 带错因摘要，板书段不带: {}", bodies);
        assert!(bodies.contains("近期高频/最近错因"));

        // 离线/无 key：不注入、不调用模型，仍降级。
        let off = provider();
        let ro = block_on(make_round_with_context("能下完一盘", "数气", "", feed, &off)).unwrap();
        assert!(ro.degraded() && ro.tokens == 0);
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
    fn d4_variant_prompt_includes_previous_answer_and_look_stays_isolated() {
        let vi = VariantInput {
            kind: state::ROUND_KIND_RETRY.into(),
            previous_task: "PREV_TASK_MARK".into(),
            previous_did: "PREV_DID_MARK".into(),
            previous_control: "PREV_CTL_MARK".into(),
        };
        let task = prompt_task_full("能下完一盘", "数气", "", "", Some(&vi), false);
        assert!(task.contains("PREV_TASK_MARK") && task.contains("PREV_DID_MARK"));
        assert!(task.contains("PREV_CTL_MARK"));
        assert!(task.contains("先换情境再出题") && task.contains("不能只是原题换皮"));
        assert!(task.contains("禁止只换数字、同义词、语序或错别字"));
        assert!(task.contains("不要直接给答案"));
        let strong = prompt_task_full("能下完一盘", "数气", "", "", Some(&vi), true);
        assert!(strong.contains("彻底更换情境") && strong.contains("本地去重"));
        // 板书段绝不接收上一次题面/作答/答案，也不因变式改变。
        let look = prompt_look("能下完一盘", "数气");
        assert!(!look.contains("PREV_TASK_MARK") && !look.contains("PREV_DID_MARK"));
        assert!(!look.contains("PREV_CTL_MARK"));
        assert!(!look.contains("变式"));
        // 普通题目 prompt 不受变式块影响。
        let plain = prompt_task("能下完一盘", "数气", "");
        assert!(!plain.contains("这是同一地图项的变式题"));
    }

    fn variant_body(task: &str, control: Value) -> String {
        let v = json!({"look_html":"<p>最小概念示意</p>","task":task,"control":control});
        openai_ok(&v.to_string())
    }

    #[test]
    fn d4_variant_mock_includes_prev_and_retries_once_on_duplicate() {
        let (_g, d) = state::test_root("d4-variant-retry-http");
        let prev_task = "在棋盘上标出九个星位与天元";
        let prev_ctl = "board 19 路；答案 D4 J10 P16；多选";
        let dup_control = json!({"type":"board","size":19,"answer":[[3,3],[9,9],[15,15]],"multi":true});
        let new_task = "黑棋角上三子被叫吃，请标出做活的两个要点";
        let new_control = json!({"type":"board","size":19,"answer":[[2,2],[2,3]],"multi":true});
        let init_body = variant_body(prev_task, dup_control);
        let retry_body = variant_body(new_task, new_control);
        let (base, rx) = mock_server(vec![
            (init_body.clone(), "200 OK".into()),
            (init_body, "200 OK".into()),
            (retry_body, "200 OK".into()),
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
        let variant_reqs: Vec<&String> = reqs.iter().filter(|r| r.contains("这是同一地图项的变式题")).collect();
        let look_reqs: Vec<&String> = reqs.iter().filter(|r| r.contains("look_html") && !r.contains("这是同一地图项的变式题")).collect();
        assert_eq!(variant_reqs.len(), 2, "题目段初次 + 变式重试各一次");
        assert_eq!(look_reqs.len(), 1, "板书段只调用一次");
        assert!(variant_reqs.iter().all(|r| r.contains(prev_task) && r.contains(prev_ctl)));
        assert!(variant_reqs.iter().any(|r| r.contains("彻底更换情境")));
        assert!(
            variant_reqs[1].contains("上一次生成的变式") && variant_reqs[1].contains("禁止照搬"),
            "mutating retry prompt should include the duplicate variant text: {}",
            variant_reqs[1]
        );
        assert!(!look_reqs[0].contains("D4 J10") && !look_reqs[0].contains(prev_task));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "retry"
            && e["prompt_version"].as_str().unwrap_or("").contains("task-v5")));
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "ok"
            && e["note"].as_str().unwrap_or("").contains("variant=retried")));
        assert!(events.iter().any(|e| e["stage"] == "round.task"
            && e["note"].as_str().unwrap_or("").contains("variant=retried")
            && e["prompt_version"].as_str().unwrap_or("").contains("task-v5")));
    }

    #[test]
    fn d4_still_duplicate_and_offline_fall_back_to_labelled_local_variant() {
        let (_g, d) = state::test_root("d4-variant-fallback-http");
        let prev_task = "在棋盘上标出九个星位与天元";
        let prev_ctl = "board 19 路；答案 D4 J10 P16；多选";
        let dup_control = json!({"type":"board","size":19,"answer":[[3,3],[9,9],[15,15]],"multi":true});
        let body = variant_body(prev_task, dup_control);
        let (base, _rx) = mock_server(vec![
            (body.clone(), "200 OK".into()),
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
        assert!(!leak_check(&rr.spec.look_html, &rr.spec.control));
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.trim().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect();
        assert!(events.iter().any(|e| e["stage"] == "round.variant"
            && e["result"] == "degraded"
            && e["note"].as_str().unwrap_or("").contains("fallback=local")));

        // 离线变式：不发请求，也不静默复用旧题，带明确标注。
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
        assert!(!leak_check(&ro.spec.look_html, &ro.spec.control));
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
    fn clarify_prompt_and_local_cleaner_guard_non_practice_actions() {
        let prompt = prompt_clarify("想学围棋");
        assert!(prompt.contains("可练习、可验收"), "{}", prompt);
        assert!(prompt.contains("禁止") && prompt.contains("注册账号") && prompt.contains("下载/安装软件"));
        assert!(prompt.contains("安装环境并跑通第一个示例"), "安装环境合理场景要保留说明");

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

}
