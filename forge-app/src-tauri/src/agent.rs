//! Bounded agent tool-loop for round generation (Phase E experiment).
//!
//! The model emits one strict JSON action per turn:
//!   {"type":"tool","tool":"validate_artboard","args":{"doc":{...}}}
//!   {"type":"tool","tool":"check_leak","args":{}}
//!   {"type":"tool","tool":"run_js","args":{"code":"console.log(1+1)"}}
//!   {"type":"tool","tool":"critic_feedback","args":{}}
//!   {"type":"final","doc":{...}}   (doc may be omitted when the current candidate is clean)
//! Rust parses/validates the action, executes deterministic tools locally, feeds a
//! compact observation back, and loops under hard step/token/wall-clock bounds.
//! Output/verification boundary stays the existing ArtboardDoc v1 contract.
//!
//! Safety for run_js: temporary directory, 2s wall timeout + kill, 4k char code cap,
//! 2k char output cap, child env cleared to a minimal whitelist (no API keys),
//! Node heap capped to 64MB, stdout/stderr scrubbed for `sk-`/Bearer patterns.
//! This is bounded local execution, not an OS-level sandbox.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::artboard;
use crate::cancel::CancelToken;
use crate::llm::{self, RetryPolicy, VariantInput};
use crate::state::{self, ProviderConfig};

pub const PROMPT_VERSION_AGENT: &str = "artboard-agent-v1";
pub const AGENT_MAX_STEPS: usize = 8;
/// Per-round token cap (generation + agent tools + critic calls).
pub const AGENT_MAX_ROUND_TOKENS: u64 = 28_000;
pub const AGENT_WALL_TIMEOUT: Duration = Duration::from_secs(120);
pub const RUN_JS_TIMEOUT: Duration = Duration::from_millis(2000);
pub const RUN_JS_MAX_CODE_CHARS: usize = 4000;
pub const RUN_JS_MAX_OUTPUT_CHARS: usize = 2000;
pub const AGENT_TOOLS: &[&str] = &["validate_artboard", "check_leak", "run_js", "critic_feedback"];

/// Opt-in switch for the bounded agent loop (QA/experiment). Legacy pipeline remains
/// the default until the small-set experiment demonstrates a clear win.
pub fn agent_loop_enabled() -> bool {
    match std::env::var("FORGE_AGENT_LOOP") {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        ),
        Err(_) => false,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AgentLimits {
    pub max_steps: usize,
    pub max_tokens: u64,
    pub wall_timeout: Duration,
}

impl Default for AgentLimits {
    fn default() -> Self {
        AgentLimits {
            max_steps: AGENT_MAX_STEPS,
            max_tokens: AGENT_MAX_ROUND_TOKENS,
            wall_timeout: AGENT_WALL_TIMEOUT,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AgentStep {
    Tool { tool: String, args: Value },
    Final { doc: Option<Value> },
}

/// Strict action parser. Also accepts a bare ArtboardDoc object as `Final{doc}`
/// for resilience on flash models (still validated deterministically afterwards).
pub fn parse_step(content: &str) -> Result<AgentStep, String> {
    let s = content.trim();
    let a = s.find('{').ok_or_else(|| "没有找到 JSON 对象（请只输出一个严格 JSON 对象）".to_string())?;
    let b = s.rfind('}').ok_or_else(|| "JSON 对象不完整".to_string())?;
    if b <= a {
        return Err("没有找到完整 JSON 对象".into());
    }
    let v: Value = serde_json::from_str(&s[a..=b])
        .map_err(|e| format!("JSON 解析失败：{}", artboard::short(&e.to_string(), 140)))?;
    let obj = v.as_object().ok_or_else(|| "顶层必须是 JSON 对象".to_string())?;
    let typ = obj.get("type").and_then(|x| x.as_str()).unwrap_or("").trim();
    if typ.is_empty() {
        let looks_doc = obj.get("schema_version").is_some()
            || (obj.get("content").is_some() && obj.get("interaction").is_some());
        if looks_doc {
            return Ok(AgentStep::Final { doc: Some(v) });
        }
        return Err("缺少 type 字段：必须是 {\"type\":\"tool\",...} 或 {\"type\":\"final\",...}".into());
    }
    match typ {
        "tool" => {
            let tool = obj
                .get("tool")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if tool.is_empty() {
                return Err("tool 调用缺少非空 tool 名称".into());
            }
            let args = match obj.get("args") {
                None | Some(Value::Null) => json!({}),
                Some(Value::Object(_)) => obj.get("args").cloned().unwrap_or_else(|| json!({})),
                Some(_) => return Err("args 必须是 JSON 对象".into()),
            };
            Ok(AgentStep::Tool { tool, args })
        }
        "final" => {
            let doc = match obj.get("doc") {
                None | Some(Value::Null) => None,
                Some(Value::Object(_)) => obj.get("doc").cloned(),
                Some(_) => return Err("final.doc 必须是完整 ArtboardDoc JSON 对象".into()),
            };
            Ok(AgentStep::Final { doc })
        }
        // Flash sometimes emits the shorthand `{"type":"run_js","args":{...}}`
        // (tool name in `type` instead of `tool`). Accept known tool names as tool
        // calls instead of wasting a full step on a parse error; unknown names still
        // get a strict error observation.
        other if AGENT_TOOLS.contains(&other) => {
            let args = match obj.get("args") {
                None | Some(Value::Null) => json!({}),
                Some(Value::Object(_)) => obj.get("args").cloned().unwrap_or_else(|| json!({})),
                Some(_) => return Err("args 必须是 JSON 对象".into()),
            };
            Ok(AgentStep::Tool {
                tool: other.to_string(),
                args,
            })
        }
        other => Err(format!(
            "未知 type「{}」：只支持 tool / final",
            artboard::short(other, 24)
        )),
    }
}

pub struct AgentOutcome {
    pub final_doc: Option<Value>,
    pub tokens: u64,
    pub steps: u32,
    pub tool_counts: BTreeMap<String, u32>,
    pub stop_reason: String,
    pub variant_retried: bool,
    pub variant_forced_fallback: bool,
    pub validation_errors: Vec<String>,
    pub errors_all: Vec<String>,
    pub last_critic: Value,
    pub render_meta: Value,
    pub wall_ms: u64,
    pub limits: AgentLimits,
}

const AGENT_PROTOCOL: &str = r##"
【Agent 工具循环协议（本轮必须遵守；上面的 ArtboardDoc 规则全部仍然有效）】
你不必一次就交卷，可以在有限步数内用工具验证并修正。每次只输出一个严格 JSON 对象（不要 markdown、不要解释），二选一：
1) 工具调用：{"type":"tool","tool":"<工具名>","args":{...}}
   可用工具（通用、确定性优先）：
   - validate_artboard：args={"doc":{完整 ArtboardDoc}}（首次提交草稿时传 doc；省略 doc 表示检查你最近一次提交的文档）。运行确定性 schema/坐标/答案键/泄漏校验 + render_check，返回结构化 errors、render_summary、leak 报告。
   - check_leak：args={} 或 {"doc":{...},"student_view":true}。返回学生可见内容（content/task/占位/区域标签）是否泄漏答案及命中项。
   - run_js：args={"code":"console.log(...)"}。在本地 Node 运行 ≤4000 字符 JS（2 秒超时）用于精确计算/核对几何、逻辑、棋类气/合法性、数值与答案键；只返回 stdout/stderr。不要在里面访问外部网络或密钥。
   - critic_feedback：args={} 或 {"doc":{...}}。调用独立 QA 评审返回 {overall_pass,issues,problems,repair_instructions,scores}；会消耗模型预算（约 5k tokens）。注意：final 时系统会自动调用一次独立评审并把问题返回给你，通常不需要手动调用 critic_feedback（除非你要提前自查）。
   省略 doc 参数表示检查你最近一次提交的候选文档。
2) 最终提交：{"type":"final","doc":{完整 ArtboardDoc}}；如果最近一次提交的文档已通过 validate_artboard 且 critic_feedback overall_pass=true，可直接输出 {"type":"final"}（不要重复整份文档）。
【工作方式（建议，控制在预算内）】
- 第 1 步：直接给出完整 ArtboardDoc 草稿，用 validate_artboard 提交（或直接 final；但推荐先 validate 看清错误）。
- 按观测修正：有 errors 必须逐条修；数学/几何/答案键/领域事实不要只靠心算，优先 run_js 独立计算核对（例如答案坐标/数量/角度/音位/棋气/公式）；怀疑泄漏可 check_leak。
- 答案键/事实自检（必须）：只要题目含可核对的答案键/数值/坐标/区域/配对/顺序/公式/棋盘/乐理/几何/图形位置，在 final 前必须至少调用一次 run_js 独立重算或核对（脚本里比较你的答案与规则并输出 PASS/FAIL 及正确结果）；若不一致先修正文档再 final。纯开放文字/朗读题可跳过。
- 确定性校验通过（且已按需 run_js 自检）后直接 final：系统会自动调用一次独立评审；若评审返回 problems，按问题做最小必要修改后再 validate_artboard/final（不要整篇无关重写，也不要因小瑕疵反复震荡）。
- 最多 8 步 / 每轮 28000 tokens / 120 秒；预算耗尽时会采用最近一次通过确定性校验的候选，若没有则使用通用安全兜底。
- 禁止输出与当前地图项无关的棋盘/练习；任务只练当前地图项；区域/答案不得泄漏；不确定的复杂领域知识改用最小且可验证的题。
"##;

fn emit_agent_trace(
    stage: &str,
    result: &str,
    tokens: u64,
    dur_ms: u64,
    model: &str,
    error: &str,
    note: &str,
) {
    state::trace_event(
        state::TraceEvent::new(stage, result, tokens, error)
            .duration(dur_ms)
            .model(model)
            .prompt(PROMPT_VERSION_AGENT)
            .note(note),
    );
}

fn normalize_candidate(raw: &Value, direction: &str, goal: &str, item: &str) -> (Value, Vec<String>) {
    let mut norm = artboard::normalize_doc(raw);
    if !norm.get("design").map(|d| d.is_object()).unwrap_or(false) {
        norm["design"] = json!({});
    }
    norm["design"]["item"] = json!(item);
    norm["design"]["goal"] = json!(goal);
    if !direction.trim().is_empty() {
        norm["design"]["direction"] = json!(direction);
    }
    let mut extra = Vec::new();
    if norm.get("task").and_then(|x| x.as_str()).unwrap_or("").trim().is_empty() {
        norm["task"] = json!(artboard::short(item, 200));
        extra.push("[task_empty] task 不能为空".to_string());
    }
    (norm, extra)
}

/// Finalize a candidate like the legacy pipeline: deterministic auto-redaction safety
/// net, then validate_doc + render_check. Returns Some(clean doc) only if valid.
fn finalize_doc(doc: &Value, extra: &[String]) -> Option<Value> {
    if !extra.is_empty() {
        return None;
    }
    let mut d = doc.clone();
    if let Some(redacted) = artboard::auto_redact_leak(&d) {
        d = redacted;
    }
    let issues = artboard::validate_doc(&d);
    let rc = artboard::render_check(&d);
    let leak = artboard::leak_report(&d, true);
    if issues.is_empty() && rc.ok && leak["leak"].as_bool() != Some(true) {
        Some(d)
    } else {
        None
    }
}

fn doc_key(doc: &Value) -> String {
    let s = serde_json::to_string(doc).unwrap_or_default();
    let mut h: u64 = 1469598103934665603;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    format!("{:016x}", h)
}

fn issue_rows(doc: &Value, extra: &[String]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for e in extra {
        let (code, msg) = if let Some(rest) = e.strip_prefix('[') {
            if let Some(pos) = rest.find(']') {
                (&rest[..pos], rest[pos + 1..].trim())
            } else {
                ("issue", e.as_str())
            }
        } else {
            ("issue", e.as_str())
        };
        out.push(json!({"code": code, "message": artboard::short(msg, 180)}));
    }
    for i in artboard::validate_doc(doc) {
        out.push(json!({"code": i.code, "message": artboard::short(&i.message, 180)}));
    }
    out
}

struct ValidationSnapshot {
    raw_ok: bool,
    clean: Option<Value>,
    render_meta: Value,
}

fn validate_current(
    doc: &Value,
    extra: &[String],
    model: &str,
    direction_note: &str,
) -> (Value, ValidationSnapshot) {
    let issues = issue_rows(doc, extra);
    let rc = artboard::render_check(doc);
    let leak = artboard::leak_report(doc, true);
    let raw_ok = issues.is_empty() && rc.ok && leak["leak"].as_bool() != Some(true);
    let clean = finalize_doc(doc, extra);

    let err_text = issues
        .iter()
        .map(|i| format!("[{}] {}", i["code"].as_str().unwrap_or(""), i["message"].as_str().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("；");
    emit_agent_trace(
        "round.validate",
        if issues.is_empty() { "ok" } else { "error" },
        0,
        0,
        model,
        &artboard::short(&err_text, 600),
        &format!("{};issues={}", direction_note, issues.len()),
    );
    emit_agent_trace(
        "round.render_check",
        if rc.ok { "ok" } else { "error" },
        0,
        0,
        model,
        &artboard::short(&rc.issues.join("；"), 400),
        &artboard::short(&serde_json::to_string(&rc.summary).unwrap_or_default(), 500),
    );

    let obs = json!({
        "ok": raw_ok,
        "error_count": issues.len(),
        "errors": issues.iter().take(12).cloned().collect::<Vec<_>>(),
        "render_ok": rc.ok,
        "render_issues": rc.issues.iter().take(8).map(|x| artboard::short(x, 160)).collect::<Vec<_>>(),
        "render_summary": rc.summary,
        "leak": leak,
        "next": if raw_ok {
            "确定性校验通过：可调用 check_leak/run_js 复核，或 critic_feedback 获取评审；确认后输出 {\"type\":\"final\"}（当前候选已保留，可省略 doc）"
        } else {
            "请逐条修正 errors（若 leak.leak=true 也要删改学生可见的答案/标签/占位）后，用 validate_artboard 或 final 提交修正后的完整 ArtboardDoc；省略 doc 只检查当前候选，不会修改它"
        }
    });
    (
        obs,
        ValidationSnapshot {
            raw_ok,
            clean,
            render_meta: rc.summary,
        },
    )
}

fn resolve_doc(
    args: &Value,
    current: &mut Option<Value>,
    current_extra: &mut Vec<String>,
    direction: &str,
    goal: &str,
    item: &str,
) -> Result<Value, String> {
    if let Some(raw) = args.get("doc") {
        if !raw.is_object() {
            return Err("args.doc 必须是完整 ArtboardDoc JSON 对象".into());
        }
        let (norm, extra) = normalize_candidate(raw, direction, goal, item);
        *current = Some(norm.clone());
        *current_extra = extra;
        Ok(norm)
    } else {
        current
            .clone()
            .ok_or_else(|| "当前还没有候选文档；请在 args.doc 中提供完整 ArtboardDoc".to_string())
    }
}

async fn invoke_critic(
    direction: &str,
    goal: &str,
    item: &str,
    doc: &Value,
    p: &ProviderConfig,
    cancel: &CancelToken,
) -> Result<(Option<(bool, Vec<String>, Value)>, u64), llm::LlmError> {
    let rc = artboard::render_check(doc);
    let render_note = serde_json::to_string(&rc.summary).unwrap_or_default();
    let prompt = llm::prompt_critic(direction, goal, item, doc, &render_note);
    let (ctext, ct, _) = llm::ask_critic(&prompt, &p.quality_model, p, cancel).await?;
    Ok((llm::parse_critic(&ctext), ct))
}

fn clamp_obs(v: &Value, max_chars: usize) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string());
    if s.chars().count() <= max_chars {
        s
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(14)).collect();
        out.push_str("…(truncated)");
        out
    }
}

pub struct RunJsResult {
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub truncated: bool,
}

fn cap_text(s: &str, max: usize) -> (String, bool) {
    let cleaned = llm::redact_secret_patterns(s);
    let n = cleaned.chars().count();
    if n <= max {
        (cleaned, false)
    } else {
        let mut out: String = cleaned.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        (out, true)
    }
}

fn read_limited(path: &std::path::Path, max_bytes: u64) -> String {
    let Ok(mut f) = fs::File::open(path) else {
        return String::new();
    };
    let _ = f.seek(SeekFrom::Start(0));
    let mut buf = Vec::new();
    let _ = f.take(max_bytes).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).to_string()
}

/// Bounded local JS execution via Node (see module docs for safety bounds).
pub fn run_js_bounded(code: &str, timeout: Duration, max_output_chars: usize) -> RunJsResult {
    let started = Instant::now();
    if code.trim().is_empty() {
        return RunJsResult {
            ok: false,
            exit_code: None,
            stdout: String::new(),
            stderr: "code 不能为空".into(),
            timed_out: false,
            duration_ms: 0,
            truncated: false,
        };
    }
    if code.chars().count() > RUN_JS_MAX_CODE_CHARS {
        return RunJsResult {
            ok: false,
            exit_code: None,
            stdout: String::new(),
            stderr: format!("code 过长（上限 {} 字符）", RUN_JS_MAX_CODE_CHARS),
            timed_out: false,
            duration_ms: 0,
            truncated: false,
        };
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("forge-agent-js-{}-{}", std::process::id(), nonce));
    if let Err(e) = fs::create_dir_all(&dir) {
        return RunJsResult {
            ok: false,
            exit_code: None,
            stdout: String::new(),
            stderr: format!("无法创建临时目录：{}", e),
            timed_out: false,
            duration_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        };
    }
    let script = dir.join("snippet.js");
    let out_file = dir.join("stdout.txt");
    let err_file = dir.join("stderr.txt");
    if let Err(e) = fs::write(&script, code) {
        let _ = fs::remove_dir_all(&dir);
        return RunJsResult {
            ok: false,
            exit_code: None,
            stdout: String::new(),
            stderr: format!("无法写入脚本：{}", e),
            timed_out: false,
            duration_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        };
    }
    let out_handle = fs::File::create(&out_file);
    let err_handle = fs::File::create(&err_file);
    let (Ok(out_h), Ok(err_h)) = (out_handle, err_handle) else {
        let _ = fs::remove_dir_all(&dir);
        return RunJsResult {
            ok: false,
            exit_code: None,
            stdout: String::new(),
            stderr: "无法创建输出文件".into(),
            timed_out: false,
            duration_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        };
    };
    let node_bin = std::env::var("NODE").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "node".into());
    let mut cmd = Command::new(node_bin);
    cmd.arg("--max-old-space-size=64")
        .arg(&script)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_h))
        .stderr(Stdio::from(err_h))
        .env_clear();
    // Minimal whitelist: never pass API keys or arbitrary parent env.
    for k in ["PATH", "PATHEXT", "SYSTEMROOT", "WINDIR", "TEMP", "TMP", "LANG", "LC_ALL"] {
        if let Ok(v) = std::env::var(k) {
            cmd.env(k, v);
        }
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            return RunJsResult {
                ok: false,
                exit_code: None,
                stdout: String::new(),
                stderr: format!("无法启动 node：{}", e),
                timed_out: false,
                duration_ms: started.elapsed().as_millis() as u64,
                truncated: false,
            };
        }
    };
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let mut status: Option<std::process::ExitStatus> = None;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                status = Some(st);
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    let raw_out = read_limited(&out_file, (max_output_chars as u64) * 8 + 64);
    let raw_err = read_limited(&err_file, (max_output_chars as u64) * 8 + 64);
    let (stdout, trunc1) = cap_text(raw_out.trim_end(), max_output_chars);
    let (stderr, trunc2) = cap_text(raw_err.trim_end(), max_output_chars);
    let _ = fs::remove_dir_all(&dir);
    let exit_code = status.and_then(|s| s.code());
    RunJsResult {
        ok: !timed_out && exit_code == Some(0),
        exit_code,
        stdout,
        stderr,
        timed_out,
        duration_ms: started.elapsed().as_millis() as u64,
        truncated: trunc1 || trunc2,
    }
}

fn build_agent_base(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    stronger: bool,
) -> String {
    let rules = llm::prompt_artboard(direction, goal, item, recent, misconceptions, variant, stronger);
    format!("{}{}", rules, AGENT_PROTOCOL)
}

fn step_prompt(base: &str, last_obs: &str, first: bool) -> String {
    if first {
        format!(
            "{}\n\n开始：请只输出下一步严格 JSON（建议先用 validate_artboard 提交完整 ArtboardDoc 草稿；或直接 final）。",
            base
        )
    } else {
        format!(
            "{}\n\n【上一步观测（工具/校验结果）】\n{}\n\n请根据观测只输出下一步严格 JSON（tool 或 final）。",
            base, last_obs
        )
    }
}

fn action_summary(kind: &str, tool: &str, args: &Value) -> String {
    if kind == "tool" {
        let mut extra = String::new();
        if args.get("doc").is_some() {
            extra.push_str(";doc=provided");
        }
        if tool == "run_js" {
            let code = args.get("code").and_then(|x| x.as_str()).unwrap_or("");
            extra.push_str(&format!(";code_chars={}", code.chars().count()));
        }
        format!("tool:{}", tool) + &extra
    } else {
        let doc = args.get("doc").map(|d| !d.is_null()).unwrap_or(false);
        format!("final;doc={}", if doc { "provided" } else { "current" })
    }
}

pub async fn run_agent_loop(
    direction: &str,
    goal: &str,
    item: &str,
    recent: &str,
    misconceptions: &str,
    variant: Option<&VariantInput>,
    p: &ProviderConfig,
    cancel: &CancelToken,
    limits: AgentLimits,
) -> Result<AgentOutcome, llm::LlmError> {
    let model = llm::chosen_model(p, &p.model).to_string();
    let started = Instant::now();
    let mut tokens = 0u64;
    let mut steps = 0u32;
    let mut tool_counts: BTreeMap<String, u32> = BTreeMap::new();
    let mut current: Option<Value> = None;
    let mut current_extra: Vec<String> = Vec::new();
    let mut best_valid: Option<Value> = None;
    let mut accepted: Option<Value> = None;
    let mut validate_errors: Vec<String> = Vec::new();
    let mut errors_all: Vec<String> = Vec::new();
    let mut last_critic = Value::Null;
    let mut render_meta = Value::Null;
    let mut critic_ok_key: Option<String> = None;
    let mut variant_retried = false;
    let mut variant_forced_fallback = false;
    let mut stop_reason = "max_steps".to_string();
    let mut last_obs = String::new();
    let mut base = build_agent_base(direction, goal, item, recent, misconceptions, variant, false);
    let mut first = true;

    while (steps as usize) < limits.max_steps {
        if cancel.is_cancelled() {
            return Err(llm::LlmError::cancelled());
        }
        if tokens >= limits.max_tokens {
            stop_reason = "token_budget".into();
            break;
        }
        if started.elapsed() >= limits.wall_timeout {
            stop_reason = "wall_timeout".into();
            break;
        }
        let prompt = step_prompt(&base, &last_obs, first);
        first = false;
        let t0 = Instant::now();
        let res = llm::ask_with_policy_temp(
            &prompt,
            &p.model,
            p,
            cancel,
            RetryPolicy::default(),
            Some(0.2),
        )
        .await;
        let call_dur = t0.elapsed().as_millis() as u64;
        let (content, call_tokens) = match res {
            Ok((c, t, _)) => {
                tokens = tokens.saturating_add(t);
                steps += 1;
                (c, t)
            }
            Err(e) if e.is_cancelled() => {
                return Err(llm::LlmError::cancelled());
            }
            Err(e) => {
                stop_reason = format!("model_error: {}", e.summary());
                emit_agent_trace(
                    "round.agent.step",
                    "error",
                    0,
                    call_dur,
                    &model,
                    &e.trace_detail(),
                    &format!("step={};error=model_call", steps + 1),
                );
                break;
            }
        };

        let parsed = parse_step(&content);
        let (action, obs_value, accept_doc, stop_now): (String, Value, Option<Value>, Option<String>) =
            match parsed {
                Err(perr) => {
                    emit_agent_trace(
                        "round.agent.step",
                        "degraded",
                        call_tokens,
                        call_dur,
                        &model,
                        &artboard::short(&perr, 300),
                        &format!("step={};action=parse_error", steps),
                    );
                    (
                        "parse_error".into(),
                        json!({
                            "ok": false,
                            "error": artboard::short(&perr, 300),
                            "next": "只输出一个严格 JSON 对象：{\"type\":\"tool\",...} 或 {\"type\":\"final\",...}"
                        }),
                        None,
                        None,
                    )
                }
                Ok(AgentStep::Tool { tool, args }) => {
                    if tool_counts.contains_key(&tool) {
                        *tool_counts.get_mut(&tool).unwrap() += 1;
                    } else {
                        tool_counts.insert(tool.clone(), 1);
                    }
                    let obs = match tool.as_str() {
                        "validate_artboard" => {
                            match resolve_doc(&args, &mut current, &mut current_extra, direction, goal, item) {
                                Ok(doc) => {
                                    let (o, snap) = validate_current(
                                        &doc,
                                        &current_extra,
                                        &model,
                                        &format!("agent_step={};tool=validate", steps),
                                    );
                                    if let Some(clean) = snap.clean {
                                        best_valid = Some(clean);
                                    }
                                    render_meta = snap.render_meta;
                                    if !snap.raw_ok {
                                        let rows = issue_rows(&doc, &current_extra);
                                        for r in rows {
                                            let s = format!(
                                                "[{}] {}",
                                                r["code"].as_str().unwrap_or(""),
                                                r["message"].as_str().unwrap_or("")
                                            );
                                            if !validate_errors.contains(&s) {
                                                validate_errors.push(s);
                                            }
                                        }
                                    }
                                    o
                                }
                                Err(e) => json!({"ok": false, "error": e}),
                            }
                        }
                        "check_leak" => {
                            match resolve_doc(&args, &mut current, &mut current_extra, direction, goal, item) {
                                Ok(doc) => {
                                    let student_view = args
                                        .get("student_view")
                                        .and_then(|x| x.as_bool())
                                        .unwrap_or(true);
                                    let report = artboard::leak_report(&doc, student_view);
                                    json!({
                                        "ok": true,
                                        "student_view": student_view,
                                        "report": report,
                                        "note": "只检查学生可见内容；answer_key 本身不算泄漏。student_view=false 当前与 true 一致。"
                                    })
                                }
                                Err(e) => json!({"ok": false, "error": e}),
                            }
                        }
                        "run_js" => {
                            let code = args
                                .get("code")
                                .or_else(|| args.get("script"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            if code.trim().is_empty() {
                                json!({
                                    "ok": false,
                                    "error": "run_js 需要 args.code（JS 字符串，≤4000 字符）"
                                })
                            } else {
                                let r = run_js_bounded(code, RUN_JS_TIMEOUT, RUN_JS_MAX_OUTPUT_CHARS);
                                let mut v = json!({
                                    "ok": r.ok,
                                    "exit_code": r.exit_code,
                                    "timed_out": r.timed_out,
                                    "duration_ms": r.duration_ms,
                                    "stdout": r.stdout,
                                    "stderr": r.stderr,
                                    "truncated": r.truncated
                                });
                                if r.timed_out {
                                    v["note"] = json!(format!(
                                        "执行超过 {}ms 已终止；请简化循环/输出",
                                        RUN_JS_TIMEOUT.as_millis()
                                    ));
                                }
                                v
                            }
                        }
                        "critic_feedback" => {
                            match resolve_doc(&args, &mut current, &mut current_extra, direction, goal, item) {
                                Ok(doc) => {
                                    if tokens + 2500 > limits.max_tokens
                                        || started.elapsed() >= limits.wall_timeout
                                    {
                                        json!({
                                            "ok": false,
                                            "error": "budget_exhausted",
                                            "next": "预算不足再调用 critic；若当前候选已通过确定性校验，请直接 final"
                                        })
                                    } else {
                                        let tc = Instant::now();
                                        let cres = invoke_critic(
                                            direction, goal, item, &doc, p, cancel,
                                        )
                                        .await;
                                        let cdur = tc.elapsed().as_millis() as u64;
                                        match cres {
                                            Ok((parsed, ct)) => {
                                                tokens = tokens.saturating_add(ct);
                                                match parsed {
                                                    Some((pass, msgs, meta)) => {
                                                        last_critic = meta.clone();
                                                        let key = doc_key(&doc);
                                                        if pass {
                                                            critic_ok_key = Some(key);
                                                        }
                                                        emit_agent_trace(
                                                            "round.critic",
                                                            if pass { "ok" } else { "degraded" },
                                                            ct,
                                                            cdur,
                                                            &llm::chosen_model(p, &p.quality_model).to_string(),
                                                            &artboard::short(&msgs.join("；"), 500),
                                                            &artboard::short(
                                                                &serde_json::to_string(&meta).unwrap_or_default(),
                                                                700,
                                                            ),
                                                        );
                                                        if !pass {
                                                            for m in &msgs {
                                                                if !validate_errors.contains(m) {
                                                                    validate_errors.push(m.clone());
                                                                }
                                                                if !errors_all.contains(m) {
                                                                    errors_all.push(m.clone());
                                                                }
                                                            }
                                                        }
                                                        json!({
                                                            "ok": true,
                                                            "overall_pass": pass,
                                                            "issues": meta.get("issues").cloned().unwrap_or_else(|| json!([])),
                                                            "problems": msgs.iter().take(5).map(|m| artboard::short(m, 180)).collect::<Vec<_>>(),
                                                            "repair_instructions": meta.get("repair_instructions").cloned().unwrap_or_else(|| json!("")),
                                                            "scores": meta.get("scores").cloned().unwrap_or_else(|| json!({})),
                                                            "next": if pass { "评审通过：可直接输出 {\"type\":\"final\"}" } else { "请按 problems/repair_instructions 做最小必要修改，再用 validate_artboard 或 final 提交修正后的完整 ArtboardDoc" }
                                                        })
                                                    }
                                                    None => {
                                                        emit_agent_trace(
                                                            "round.critic",
                                                            "degraded",
                                                            ct,
                                                            cdur,
                                                            &llm::chosen_model(p, &p.quality_model).to_string(),
                                                            "评审 JSON 无法解析",
                                                            "",
                                                        );
                                                        json!({
                                                            "ok": false,
                                                            "error": "critic 输出无法解析为 JSON；请稍后重试或直接 final 当前候选"
                                                        })
                                                    }
                                                }
                                            }
                                            Err(e) if e.is_cancelled() => {
                                                return Err(llm::LlmError::cancelled());
                                            }
                                            Err(e) => json!({
                                                "ok": false,
                                                "error": format!("critic 调用失败：{}", e.summary())
                                            }),
                                        }
                                    }
                                }
                                Err(e) => json!({"ok": false, "error": e}),
                            }
                        }
                        other => json!({
                            "ok": false,
                            "error": format!(
                                "未知工具「{}」；可用工具：{}",
                                artboard::short(other, 40),
                                AGENT_TOOLS.join(", ")
                            )
                        }),
                    };
                    let action = action_summary("tool", &tool, &args);
                    let obs_s = clamp_obs(&obs, 1600);
                    emit_agent_trace(
                        "round.agent.step",
                        "ok",
                        call_tokens,
                        call_dur,
                        &model,
                        "",
                        &format!(
                            "step={};action={};obs={}",
                            steps,
                            action,
                            artboard::short(&obs_s, 780)
                        ),
                    );
                    (action, obs, None, None)
                }
                Ok(AgentStep::Final { doc: doc_arg }) => {
                    let mut is_err_obs = false;
                    let mut obs = Value::Null;
                    let mut cand_for_accept: Option<Value> = None;
                    let mut stop_reason_now: Option<String> = None;
                    if let Some(raw) = doc_arg.as_ref() {
                        if !raw.is_object() {
                            obs = json!({"ok": false, "error": "final.doc 必须是完整 ArtboardDoc JSON 对象"});
                            is_err_obs = true;
                        } else {
                            let (norm, extra) = normalize_candidate(raw, direction, goal, item);
                            let key_changed = current.as_ref().map(|c| doc_key(c)) != Some(doc_key(&norm));
                            if key_changed {
                                critic_ok_key = None;
                            }
                            current = Some(norm);
                            current_extra = extra;
                        }
                    }
                    if is_err_obs {
                        // keep error obs
                    } else if current.is_none() {
                        obs = json!({
                            "ok": false,
                            "error": "还没有候选文档；final 需要 args.doc 或先 validate_artboard 提交草稿"
                        });
                    } else {
                        let doc_now = current.clone().unwrap();
                        let extra_now = current_extra.clone();
                        // Report raw deterministic issues if not auto-fixable; if clean after
                        // finalize, proceed to critic gate.
                        let clean = finalize_doc(&doc_now, &extra_now);
                        if clean.is_none() {
                            let (o, snap) = validate_current(
                                &doc_now,
                                &extra_now,
                                &model,
                                &format!("agent_step={};final_check", steps),
                            );
                            if let Some(best) = snap.clean {
                                best_valid = Some(best);
                            }
                            render_meta = snap.render_meta;
                            let rows = issue_rows(&doc_now, &extra_now);
                            for r in rows {
                                let s = format!(
                                    "[{}] {}",
                                    r["code"].as_str().unwrap_or(""),
                                    r["message"].as_str().unwrap_or("")
                                );
                                if !validate_errors.contains(&s) {
                                    validate_errors.push(s);
                                }
                            }
                            obs = o;
                        } else {
                            let clean_doc = clean.unwrap();
                            let rc = artboard::render_check(&clean_doc);
                            render_meta = rc.summary.clone();
                            emit_agent_trace(
                                "round.validate",
                                "ok",
                                0,
                                0,
                                &model,
                                "",
                                &format!("agent_step={};final_check;issues=0", steps),
                            );
                            emit_agent_trace(
                                "round.render_check",
                                if rc.ok { "ok" } else { "error" },
                                0,
                                0,
                                &model,
                                &artboard::short(&rc.issues.join("；"), 400),
                                &artboard::short(
                                    &serde_json::to_string(&rc.summary).unwrap_or_default(),
                                    500,
                                ),
                            );
                            best_valid = Some(clean_doc.clone());

                            // Variant duplicate guard (same semantics as legacy pipeline).
                            let mut duplicate = false;
                            if let Some(vi) = variant {
                                let prev_task = if vi.previous_task.trim().is_empty() {
                                    item
                                } else {
                                    vi.previous_task.as_str()
                                };
                                let ctl = artboard::legacy_control(&clean_doc);
                                duplicate = llm::is_duplicate_variant(
                                    prev_task,
                                    &vi.previous_control,
                                    &artboard::doc_task(&clean_doc),
                                    &ctl,
                                );
                            }
                            if duplicate {
                                if !variant_retried {
                                    variant_retried = true;
                                    emit_agent_trace(
                                        "round.variant",
                                        "retry",
                                        0,
                                        0,
                                        &model,
                                        "",
                                        "agent_loop: duplicate variant; stronger retry",
                                    );
                                    base = build_agent_base(
                                        direction, goal, item, recent, misconceptions, variant, true,
                                    );
                                    obs = json!({
                                        "ok": false,
                                        "error": "变式与旧题过于相似/重复（被本地去重检出）",
                                        "next": "请彻底更换情境（至少更换角色/案例并改变提问角度），重新输出完整 ArtboardDoc 的 final 或 validate_artboard"
                                    });
                                } else {
                                    variant_forced_fallback = true;
                                    stop_reason_now = Some("variant_duplicate".into());
                                    obs = json!({"ok": false, "error": "变式连续重复，改用本地兜底变式"});
                                }
                            } else {
                                // Critic gate: reuse a pass for the same doc hash; otherwise call once.
                                let key = doc_key(&clean_doc);
                                if critic_ok_key.as_deref() == Some(key.as_str()) {
                                    cand_for_accept = Some(clean_doc);
                                } else if tokens + 2500 > limits.max_tokens
                                    || started.elapsed() >= limits.wall_timeout
                                {
                                    // Graceful budget stop: accept best deterministic-valid candidate.
                                    cand_for_accept = Some(clean_doc);
                                    stop_reason_now = Some("final_without_critic_budget".into());
                                } else {
                                    let tc = Instant::now();
                                    let cres = invoke_critic(
                                        direction, goal, item, &clean_doc, p, cancel,
                                    )
                                    .await;
                                    let cdur = tc.elapsed().as_millis() as u64;
                                    match cres {
                                        Ok((parsed, ct)) => {
                                            tokens = tokens.saturating_add(ct);
                                            match parsed {
                                                Some((pass, msgs, meta)) => {
                                                    last_critic = meta.clone();
                                                    emit_agent_trace(
                                                        "round.critic",
                                                        if pass { "ok" } else { "degraded" },
                                                        ct,
                                                        cdur,
                                                        &llm::chosen_model(p, &p.quality_model).to_string(),
                                                        &artboard::short(&msgs.join("；"), 500),
                                                        &artboard::short(
                                                            &serde_json::to_string(&meta).unwrap_or_default(),
                                                            700,
                                                        ),
                                                    );
                                                    if pass {
                                                        critic_ok_key = Some(key);
                                                        cand_for_accept = Some(clean_doc);
                                                    } else {
                                                        for m in &msgs {
                                                            if !validate_errors.contains(m) {
                                                                validate_errors.push(m.clone());
                                                            }
                                                            if !errors_all.contains(m) {
                                                                errors_all.push(m.clone());
                                                            }
                                                        }
                                                        obs = json!({
                                                            "ok": false,
                                                            "overall_pass": false,
                                                            "issues": meta.get("issues").cloned().unwrap_or_else(|| json!([])),
                                                            "problems": msgs.iter().take(6).map(|m| artboard::short(m, 180)).collect::<Vec<_>>(),
                                                            "repair_instructions": meta.get("repair_instructions").cloned().unwrap_or_else(|| json!("")),
                                                            "scores": meta.get("scores").cloned().unwrap_or_else(|| json!({})),
                                                            "next": "请按评审问题对当前 ArtboardDoc 做最小必要修改，再用 validate_artboard 或 final 提交修正后的完整文档"
                                                        });
                                                    }
                                                }
                                                None => {
                                                    emit_agent_trace(
                                                        "round.critic",
                                                        "degraded",
                                                        ct,
                                                        cdur,
                                                        &llm::chosen_model(p, &p.quality_model).to_string(),
                                                        "评审 JSON 无法解析，按确定性校验结果放行",
                                                        "",
                                                    );
                                                    cand_for_accept = Some(clean_doc);
                                                }
                                            }
                                        }
                                        Err(e) if e.is_cancelled() => {
                                            return Err(llm::LlmError::cancelled());
                                        }
                                        Err(e) => {
                                            emit_agent_trace(
                                                "round.critic",
                                                "degraded",
                                                0,
                                                cdur,
                                                &llm::chosen_model(p, &p.quality_model).to_string(),
                                                &e.trace_detail(),
                                                "",
                                            );
                                            cand_for_accept = Some(clean_doc);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let action = action_summary(
                        "final",
                        "",
                        &doc_arg.map(|_| json!({"doc": true})).unwrap_or_else(|| json!({})),
                    );
                    let obs_s = clamp_obs(&obs, 1600);
                    let err_note = if is_err_obs {
                        artboard::short(&obs_s, 300)
                    } else {
                        String::new()
                    };
                    emit_agent_trace(
                        "round.agent.step",
                        if is_err_obs { "degraded" } else { "ok" },
                        call_tokens,
                        call_dur,
                        &model,
                        &err_note,
                        &format!(
                            "step={};action={};accepted={};obs={}",
                            steps,
                            action,
                            cand_for_accept.is_some(),
                            artboard::short(&obs_s, 700)
                        ),
                    );
                    (action, obs, cand_for_accept, stop_reason_now)
                }
            };

        last_obs = clamp_obs(&obs_value, 1800);
        if let Some(stop_now) = stop_now {
            stop_reason = stop_now;
        }
        if let Some(doc) = accept_doc {
            accepted = Some(doc);
            stop_reason = "final".into();
            break;
        }
        if stop_reason == "variant_duplicate" {
            break;
        }
        let _ = action;
    }

    let final_doc = accepted.or_else(|| best_valid.clone());
    let outcome = AgentOutcome {
        final_doc,
        tokens,
        steps,
        tool_counts,
        stop_reason: stop_reason.clone(),
        variant_retried,
        variant_forced_fallback,
        validation_errors: validate_errors,
        errors_all,
        last_critic,
        render_meta,
        wall_ms: started.elapsed().as_millis() as u64,
        limits,
    };
    emit_agent_trace(
        "round.agent.done",
        if outcome.final_doc.is_some() { "ok" } else { "degraded" },
        outcome.tokens,
        outcome.wall_ms,
        &model,
        "",
        &format!(
            "steps={};stop={};final={};tools={}",
            outcome.steps,
            outcome.stop_reason,
            outcome.final_doc.is_some(),
            outcome
                .tool_counts
                .iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect::<Vec<_>>()
                .join(",")
        ),
    );
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tauri::async_runtime::block_on;

    fn test_provider(base: &str) -> ProviderConfig {
        ProviderConfig {
            id: "p".into(),
            name: "mock".into(),
            base_url: base.into(),
            model: "deepseek-flash".into(),
            quality_model: "deepseek-flash".into(),
            api_key: "sk-test-key".into(),
        }
    }

    fn mock_server(responses: Vec<String>) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for content in responses {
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
                let body = json!({
                    "choices": [{"message": {"content": content}}],
                    "usage": {"total_tokens": 42}
                })
                .to_string();
                let out = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(out.as_bytes());
            }
        });
        (format!("http://127.0.0.1:{}", port), rx)
    }

    fn valid_text_doc() -> Value {
        json!({
            "schema_version": "artboard-1",
            "task": "写出一个具体步骤",
            "content": [
                {"type": "callout", "tone": "info", "text": "先分清目标与约束。"},
                {"type": "markdown", "text": "用你自己的话写出下一步。"}
            ],
            "interaction": {"type": "text", "placeholder": "写出你的作答"},
            "answer_key": {"key_points": ["给出具体步骤"], "reference_answer": "", "rubric": ["步骤可检查"]}
        })
    }

    fn critic_pass() -> String {
        json!({
            "scores": {"visual": 4, "content": 4, "control_fit": 4, "leakage": 5},
            "overall_pass": true, "issues": [], "problems": [], "repair_instructions": ""
        })
        .to_string()
    }

    #[test]
    fn parse_step_handles_tools_final_and_errors() {
        let s = parse_step(r#"{"type":"tool","tool":"validate_artboard","args":{"doc":{"a":1}}}"#).unwrap();
        match s {
            AgentStep::Tool { tool, args } => {
                assert_eq!(tool, "validate_artboard");
                assert_eq!(args["doc"]["a"], 1);
            }
            _ => panic!("expected tool"),
        }
        match parse_step(r#"{"type":"final","doc":{"schema_version":"artboard-1"}}"#).unwrap() {
            AgentStep::Final { doc } => assert!(doc.is_some()),
            _ => panic!("expected final"),
        }
        match parse_step(r#"{"type":"final"}"#).unwrap() {
            AgentStep::Final { doc } => assert!(doc.is_none()),
            _ => panic!("expected final without doc"),
        }
        // Flash shorthand: tool name in `type` (observed in Phase E run) is accepted.
        match parse_step(r#"{"type":"run_js","args":{"code":"1"}}"#).unwrap() {
            AgentStep::Tool { tool, args } => {
                assert_eq!(tool, "run_js");
                assert_eq!(args["code"], "1");
            }
            _ => panic!("expected shorthand tool"),
        }
        // Bare ArtboardDoc is accepted as final for resilience.
        match parse_step(&valid_text_doc().to_string()).unwrap() {
            AgentStep::Final { doc } => assert!(doc.is_some()),
            _ => panic!("expected bare doc final"),
        }
        assert!(parse_step("not json").is_err());
        assert!(parse_step(r#"{"type":"tool","tool":"x","args":[]}"#).is_err());
        assert!(parse_step(r#"{"type":"final","doc":"nope"}"#).is_err());
        assert!(parse_step(r#"{"type":"other"}"#).is_err());
    }

    #[test]
    fn run_js_is_bounded_and_executes_stdout() {
        let r = run_js_bounded("console.log(2 + 3 * 4); console.error('warn');", Duration::from_millis(800), 2000);
        assert!(r.ok, "stderr={}", r.stderr);
        assert_eq!(r.stdout, "14");
        assert_eq!(r.stderr, "warn");
        assert!(!r.timed_out);
        // timeout kills long loops quickly
        let t0 = Instant::now();
        let slow = run_js_bounded("const t=Date.now(); while(Date.now()-t < 5000) {}", Duration::from_millis(250), 2000);
        assert!(slow.timed_out);
        assert!(!slow.ok);
        assert!(t0.elapsed() < Duration::from_millis(1800), "timeout took {:?}", t0.elapsed());
        // code cap
        let huge = "a".repeat(RUN_JS_MAX_CODE_CHARS + 1);
        let capped = run_js_bounded(&huge, Duration::from_millis(400), 2000);
        assert!(!capped.ok);
        assert!(capped.stderr.contains("过长"));
        // secrets in output are scrubbed
        let secret = run_js_bounded("console.log('sk-' + 'abcdefghijklmnop123456')", Duration::from_millis(800), 2000);
        assert!(!secret.stdout.contains("abcdefghijklmnop"));
        assert!(secret.stdout.contains("[REDACTED]"));
    }

    #[test]
    fn agent_loop_validate_then_final_accepts_clean_doc_and_traces() {
        let (_g, d) = state::test_root("agent-validate-final");
        let doc = valid_text_doc();
        let responses = vec![
            json!({"type":"tool","tool":"validate_artboard","args":{"doc":doc}}).to_string(),
            json!({"type":"tool","tool":"check_leak","args":{}}).to_string(),
            json!({"type":"tool","tool":"run_js","args":{"code":"console.log(1+1)"}}).to_string(),
            json!({"type":"tool","tool":"critic_feedback","args":{}}).to_string(),
            critic_pass(),
            r#"{"type":"final"}"#.to_string(),
        ];
        let (base, _rx) = mock_server(responses);
        let p = test_provider(&base);
        let limits = AgentLimits {
            max_steps: 8,
            max_tokens: 100_000,
            wall_timeout: Duration::from_secs(20),
        };
        let out = block_on(run_agent_loop(
            "写作",
            "能写清步骤",
            "写出一个具体步骤",
            "",
            "",
            None,
            &p,
            &CancelToken::new(),
            limits,
        ))
        .unwrap();
        assert_eq!(out.stop_reason, "final");
        assert!(out.final_doc.is_some());
        assert!(out.tokens >= 42 * 5);
        assert_eq!(out.tool_counts.get("validate_artboard"), Some(&1));
        assert_eq!(out.tool_counts.get("check_leak"), Some(&1));
        assert_eq!(out.tool_counts.get("run_js"), Some(&1));
        assert_eq!(out.tool_counts.get("critic_feedback"), Some(&1));
        assert_eq!(out.last_critic["overall_pass"], true);
        let trace = std::fs::read_to_string(d.join("trace.jsonl")).unwrap_or_default();
        let events: Vec<Value> = trace
            .trim()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect();
        assert!(events.iter().any(|e| e["stage"] == "round.agent.step"
            && e["note"].as_str().unwrap_or("").contains("action=tool:validate_artboard")));
        assert!(events.iter().any(|e| e["stage"] == "round.agent.step"
            && e["note"].as_str().unwrap_or("").contains("action=tool:run_js")));
        assert!(events.iter().any(|e| e["stage"] == "round.agent.done"
            && e["note"].as_str().unwrap_or("").contains("stop=final")));
        assert!(events.iter().any(|e| e["stage"] == "round.validate"));
        assert!(events.iter().any(|e| e["stage"] == "round.critic"));
    }

    #[test]
    fn agent_loop_budget_enforced_and_graceful_on_bad_protocol() {
        let (_g, _d) = state::test_root("agent-budget");
        // Always return a tool action; token cap should stop after 2 calls (42 tokens each) and fallback to None.
        let responses = vec![
            r#"{"type":"tool","tool":"validate_artboard","args":{"doc":{"schema_version":"artboard-1","task":"t","content":[],"interaction":{"type":"text"},"answer_key":{}}}}"#.to_string(),
            r#"{"type":"tool","tool":"run_js","args":{"code":"console.log(1)"}}"#.to_string(),
            r#"{"type":"tool","tool":"run_js","args":{"code":"console.log(2)"}}"#.to_string(),
        ];
        let (base, _rx) = mock_server(responses);
        let p = test_provider(&base);
        let limits = AgentLimits {
            max_steps: 8,
            max_tokens: 50,
            wall_timeout: Duration::from_secs(20),
        };
        let out = block_on(run_agent_loop(
            "",
            "g",
            "it",
            "",
            "",
            None,
            &p,
            &CancelToken::new(),
            limits,
        ))
        .unwrap();
        assert_eq!(out.stop_reason, "token_budget");
        assert_eq!(out.tokens, 84, "tokens={}", out.tokens);
        assert_eq!(out.steps, 2, "third call should not be made once tokens>=cap");
        // No valid candidate -> wrapper will fall back to safe generic card.
        assert!(out.final_doc.is_none());
    }

    #[test]
    fn agent_loop_invalid_final_gets_observation_then_safe_fallback_on_wall_budget() {
        let (_g, _d) = state::test_root("agent-bad-final");
        let responses = vec![
            r#"{"type":"final","doc":{"schema_version":"artboard-1","task":"t","content":[],"interaction":{"type":"board","mode":"mark"},"answer_key":{"points":[[99,99]]}}}"#.to_string(),
            r#"not json at all"#.to_string(),
            r#"{"type":"final"}"#.to_string(),
        ];
        let (base, _rx) = mock_server(responses);
        let p = test_provider(&base);
        let limits = AgentLimits {
            max_steps: 3,
            max_tokens: 100_000,
            wall_timeout: Duration::from_secs(20),
        };
        let out = block_on(run_agent_loop(
            "",
            "g",
            "it",
            "",
            "",
            None,
            &p,
            &CancelToken::new(),
            limits,
        ))
        .unwrap();
        assert_eq!(out.steps, 3);
        assert!(out.final_doc.is_none(), "no valid candidate should mean fallback");
        assert!(!out.validation_errors.is_empty());
    }
}
